//! Checked-exception desugar ("Swift scheme", milestone 1).
//!
//! Replaces setjmp/longjmp semantics with ordinary control flow so that ARC
//! scope-end releases on intermediate frames are never skipped (the cross-
//! function leak of the sjlj backend disappears by construction):
//!
//! - `@throw e`      -> `__tuzo_eh_flag = 1; __tuzo_eh_val = (NPObject *)e; return <zero>;`
//! - every call site -> call, then `if (__tuzo_eh_flag) { return <zero>; }`
//! - `@try` body     -> plain code (flag is provably clear on entry)
//! - `@catch (T *e)` -> `if (__tuzo_eh_flag) { e = (T *)__tuzo_eh_val; __tuzo_eh_flag = 0; ... }`
//!                      with isa check for typed catches; non-matching typed
//!                      catch re-arms the flag and falls through.
//! - `@finally`      -> runs on the natural merge point (both paths are
//!                      ordinary control flow).
//!
//! M1 limits (enforced by `check_unit`):
//!   1. `@throw` only as a whole statement (not inside a larger expression).
//!   2. No `@throw` inside a block literal.
//!   3. No `@try` spanning... nothing else: unlike sjlj, everything else works.
//!
//! The desugar must run BEFORE ARC (pipeline Step 4.8 precedent) so the
//! injected early `return`s are ordinary control flow that ARC already
//! handles (releases owned locals before the return).

#![deny(dead_code)]

use ast::{AstDecl, AstDeclData, AstExpr, AstExprData, AstStmt, AstStmtData, AstUnit};
use std::fmt;

// ─── Diagnostics ─────────────────────────────────────────────────────────────

pub struct EhDiagnostics {
    pub errors: Vec<String>,
    pub has_eh_syntax: bool,
}

impl EhDiagnostics {
    fn new() -> Self {
        Self {
            errors: Vec::new(),
            has_eh_syntax: false,
        }
    }
    fn err(&mut self, msg: String) {
        self.errors.push(msg);
    }
}

impl fmt::Debug for EhDiagnostics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.errors)
    }
}

// ─── Check pass (pre-desugar, M1 limits) ─────────────────────────────────────

pub fn check_unit(unit: &AstUnit) -> EhDiagnostics {
    let mut d = EhDiagnostics::new();
    for decl in &unit.decls {
        check_decl(decl, &mut d);
    }
    d
}

fn check_decl(decl: &AstDecl, d: &mut EhDiagnostics) {
    match &decl.data {
        AstDeclData::Function { body, throws, .. } | AstDeclData::Method { body, throws, .. } => {
            d.has_eh_syntax |= throws.is_some();
            if let Some(b) = body {
                check_stmt_top(b, false, d);
            }
        }
        AstDeclData::Class { methods, .. } | AstDeclData::Namespace(methods) => {
            for m in methods {
                check_decl(m, d);
            }
        }
        _ => {}
    }
}

/// `in_block`: inside a block literal — throws are rejected there in M1.
fn check_stmt_top(stmt: &AstStmt, in_block: bool, d: &mut EhDiagnostics) {
    match &stmt.data {
        AstStmtData::Throw(_) => {
            d.has_eh_syntax = true;
            if in_block {
                d.err(format!(
                    "line {}: col {}: @throw inside a block literal is not supported by -eh checked yet",
                    stmt.line, stmt.col
                ));
            }
            // Whole-statement throw: fine. (Expression-position throws are
            // impossible by grammar: @throw is a statement.)
        }
        AstStmtData::Compound(inner) => {
            for s in inner {
                check_stmt_top(s, in_block, d);
            }
        }
        AstStmtData::If { then, else_, .. } => {
            check_stmt_top(then, in_block, d);
            if let Some(el) = else_ {
                check_stmt_top(el, in_block, d);
            }
        }
        AstStmtData::While { body, .. }
        | AstStmtData::Do { body, .. }
        | AstStmtData::Switch { body, .. }
        | AstStmtData::Case { body, .. }
        | AstStmtData::Default(body)
        | AstStmtData::ForIn { body, .. }
        | AstStmtData::Defer(body)
        | AstStmtData::For { body, .. } => {
            check_stmt_top(body, in_block, d);
        }
        AstStmtData::Try {
            try_block,
            catches,
            finally_block,
        } => {
            d.has_eh_syntax = true;
            check_stmt_top(try_block, in_block, d);
            for c in catches {
                if let AstStmtData::Catch { body, .. } = &c.data {
                    check_stmt_top(body, in_block, d);
                }
            }
            if let Some(f) = finally_block {
                check_stmt_top(f, in_block, d);
            }
        }
        AstStmtData::Synchronized { body, .. }
        | AstStmtData::Autoreleasepool(body)
        | AstStmtData::NoArc(body) => {
            check_stmt_top(body, in_block, d);
        }
        AstStmtData::Expr(e) => check_expr_blocks(e, d),
        AstStmtData::Decl(decl) => check_decl_stmt(decl, d),
        AstStmtData::Return(Some(e)) => check_expr_blocks(e, d),
        AstStmtData::Attributed { statement, .. } => {
            if let Some(inner) = statement {
                check_stmt_top(inner, in_block, d);
            }
        }
        _ => {}
    }
}

fn check_expr_blocks(e: &AstExpr, d: &mut EhDiagnostics) {
    if let AstExprData::Block { body: Some(b), .. } = &e.data {
        // Block bodies compile into standalone C functions, and a `@throw`
        // inside one arms the flag exactly like any other arming call site:
        // the invoke returns normally, and the caller's guard tail (every
        // call-bearing statement is guarded) takes over. So throws are ALLOWED
        // here (differential case 06); validate the body like any statement
        // list. The one real boundary — the flag crossing a pure C frame —
        // does not apply: block invokes are tuzo-generated functions whose
        // caller is guarded.
        check_stmt_top(b, false, d);
    }
    for child in expr_children(e) {
        check_expr_blocks(child, d);
    }
}

fn check_decl_stmt(decl: &AstDecl, d: &mut EhDiagnostics) {
    if let AstDeclData::Variable { init: Some(e), .. } = &decl.data {
        check_expr_blocks(e, d);
    }
    if let AstDeclData::Variable { next, .. } = &decl.data {
        if let Some(n) = next {
            check_decl_stmt(n, d);
        }
    }
}

fn expr_children(e: &AstExpr) -> Vec<&AstExpr> {
    match &e.data {
        AstExprData::Unary { operand, .. } | AstExprData::Cast { expr: operand, .. } => {
            vec![operand]
        }
        AstExprData::Binary { left, right, .. }
        | AstExprData::Assign {
            target: left,
            value: right,
            ..
        } => vec![left, right],
        AstExprData::Ternary { cond, then, else_ } => vec![cond, then, else_],
        AstExprData::MsgSend { receiver, args, .. } => {
            let mut v: Vec<&AstExpr> = vec![&**receiver];
            v.extend(args.iter());
            v
        }
        AstExprData::FuncCall { callee, args, .. } => {
            let mut v: Vec<&AstExpr> = args.iter().collect();
            if let Some(c) = callee {
                v.insert(0, &**c);
            }
            v
        }
        AstExprData::Await { inner, .. } => vec![inner],
        _ => Vec::new(),
    }
}

// ─── Desugar pass (pre-ARC) ──────────────────────────────────────────────────
//
// Rewrites (only in units compiled with -eh checked):
//
//   @throw e            ->  __tuzo_eh_flag = 1;
//                           __tuzo_eh_val = (NPObject *)(void *)(e);
//                           return <zero>;
//   <call sites>        ->  call; if (__tuzo_eh_flag) { return <zero>; }
//   @try B C F          ->  B'  (guard-rewritten: statements after the first
//                            throwing call are wrapped in if (flag == 0))
//                           + catch arms as plain if (flag) blocks
//                           + finally at the natural merge point
//
// Everything is ordinary control flow, so ARC (which runs after this pass)
// inserts scope-end releases on ALL paths — the sjlj cross-function leak is
// impossible by construction.

use ast::AstType;
use cst::TypePrim;

/// `NPObject *` type node (for the error value cast).
fn npobject_ptr_type() -> AstType {
    type_from_c_spelling("NPObject *")
}

fn int_expr(n: i64) -> AstExpr {
    AstExpr {
        kind: ast::AstExprKind::Int,
        expr_type: None,
        line: 0,
        col: 0,
        data: AstExprData::Int(n),
        end_line: 0,
        end_col: 0,
    }
}

fn varref(name: &str) -> AstExpr {
    AstExpr {
        kind: ast::AstExprKind::VarRef,
        expr_type: None,
        line: 0,
        col: 0,
        data: AstExprData::VarRef {
            sym: None,
            name: name.into(),
        },
        end_line: 0,
        end_col: 0,
    }
}

fn expr_stmt(e: AstExpr) -> AstStmt {
    AstStmt {
        kind: ast::AstStmtKind::Expr,
        line: 0,
        col: 0,
        data: AstStmtData::Expr(e),
        end_line: 0,
        end_col: 0,
    }
}

fn assign_stmt(target: &str, value: AstExpr) -> AstStmt {
    expr_stmt(AstExpr {
        kind: ast::AstExprKind::Assign,
        expr_type: None,
        line: 0,
        col: 0,
        data: AstExprData::Assign {
            target: Box::new(varref(target)),
            value: Box::new(value),
        },
        end_line: 0,
        end_col: 0,
    })
}

/// `return <zero-of-ret-type>;` — the throwing-early-return. `void` returns
/// bare; scalars, pointers and `id` return 0. Everything else (a named
/// non-pointer type, which may be an aggregate typedef — `NPRange` is
/// `typedef struct {...} NPRange;`) gets a zeroed compound literal `(T){0}`:
/// `return 0;` there is a clang error ("returning 'int' from a function with
/// incompatible result type"). Same shape codegen emits as a nil-messaging
/// fallback.
fn return_zero(ret: &AstType) -> AstStmt {
    let val = if ret.prim == TypePrim::Void && !ret.is_pointer {
        None
    } else if aggregate_zero(ret) {
        Some(Box::new(AstExpr {
            kind: ast::AstExprKind::Cast,
            expr_type: None,
            line: 0,
            col: 0,
            data: AstExprData::Cast {
                target_type: ret.clone(),
                expr: Box::new(AstExpr {
                    kind: ast::AstExprKind::InitList,
                    expr_type: None,
                    line: 0,
                    col: 0,
                    data: AstExprData::InitList(vec![int_expr(0)]),
                    end_line: 0,
                    end_col: 0,
                }),
            },
            end_line: 0,
            end_col: 0,
        }))
    } else {
        Some(Box::new(int_expr(0)))
    };
    AstStmt {
        kind: ast::AstStmtKind::Return,
        line: 0,
        col: 0,
        data: AstStmtData::Return(val),
        end_line: 0,
        end_col: 0,
    }
}

/// True when the return type needs `(T){0}` rather than `0`.
///
/// A `Named` non-pointer type carries only a name, so there is no way to tell
/// an aggregate typedef (`NPRange`) from a scalar one (`size_t`) here — and
/// both take the compound literal: it is the only C99 form valid for the
/// former, and still perfectly valid for the latter. `Sel` joins them because
/// tuzo's `SEL` is a struct, not an integer — and a bare `SEL` has NO name
/// (`TypePrim::Sel` with `name: None`), so it must be matched on the prim
/// alone or the tail guard emits `return 0;` into a struct-returning function
/// (json_editor's `static SEL cmdSel`, clang: "returning 'int' from a
/// function with incompatible result type 'SEL'"). Pointers, `id`, blocks,
/// function pointers, arrays and unsized/named-less types keep `0`.
fn aggregate_zero(t: &AstType) -> bool {
    !t.is_pointer
        && !t.is_block
        && !t.is_fn_ptr
        && !t.is_array
        && (matches!(t.prim, TypePrim::Sel)
            || (t.name.is_some() && matches!(t.prim, TypePrim::Named)))
}

/// Wrap `s` in `if (!__tuzo_eh_flag) { s }`.
fn guard_stmt(s: AstStmt) -> AstStmt {
    // `if (__tuzo_eh_flag == 0) { s }` — Binary op 12 is `==` (codegen
    // op_to_str table, verified in AGENTS.md).
    AstStmt {
        kind: ast::AstStmtKind::If,
        line: 0,
        col: 0,
        data: AstStmtData::If {
            cond: Box::new(AstExpr {
                kind: ast::AstExprKind::Binary,
                expr_type: None,
                line: 0,
                col: 0,
                data: AstExprData::Binary {
                    op: 12,
                    left: Box::new(varref("__tuzo_eh_flag")),
                    right: Box::new(int_expr(0)),
                },
                end_line: 0,
                end_col: 0,
            }),
            then: Box::new(AstStmt {
                kind: ast::AstStmtKind::Compound,
                line: 0,
                col: 0,
                data: AstStmtData::Compound(vec![s]),
                end_line: 0,
                end_col: 0,
            }),
            else_: None,
        },
        end_line: 0,
        end_col: 0,
    }
}

/// `__tuzo_eh_flag == <n>` — the query form used by every guard below.
fn flag_is(n: i64) -> AstExpr {
    AstExpr {
        kind: ast::AstExprKind::Binary,
        expr_type: None,
        line: 0,
        col: 0,
        data: AstExprData::Binary {
            op: 12, // ==
            left: Box::new(varref("__tuzo_eh_flag")),
            right: Box::new(int_expr(n)),
        },
        end_line: 0,
        end_col: 0,
    }
}

/// `__tuzo_eh_flag == 0 && <cond>` — loop conditions. A body that may arm the
/// flag must stop looping (ObjC leaves the loop at the throw), so the condition
/// is only consulted while nothing is in flight.
fn cond_and_flag_clear(cond: AstExpr) -> AstExpr {
    AstExpr {
        kind: ast::AstExprKind::Binary,
        expr_type: None,
        line: 0,
        col: 0,
        data: AstExprData::Binary {
            op: 17, // &&
            left: Box::new(flag_is(0)),
            right: Box::new(cond),
        },
        end_line: 0,
        end_col: 0,
    }
}

/// `<a> || <b>` (op 18) — used to hand a saved in-flight flag back on @try exit.
/// The codegen op table is `17 => "&&", 18 => "||"` (`codegen.rs:766`); op 17
/// here would AND away a freshly raised exception, so an inner @try could not
/// propagate to an enclosing @catch (differential cases 03/04/05).
fn logical_or(a: AstExpr, b: AstExpr) -> AstExpr {
    AstExpr {
        kind: ast::AstExprKind::Binary,
        expr_type: None,
        line: 0,
        col: 0,
        data: AstExprData::Binary {
            op: 18,
            left: Box::new(a),
            right: Box::new(b),
        },
        end_line: 0,
        end_col: 0,
    }
}

/// `name(args...)` — runtime calls injected by the desugar (`tuzo_retain`,
/// `tuzo_autorelease`, `__tuzo_eh_*`).
fn func_call(name: &str, args: Vec<AstExpr>) -> AstExpr {
    AstExpr {
        kind: ast::AstExprKind::FuncCall,
        expr_type: None,
        line: 0,
        col: 0,
        data: AstExprData::FuncCall {
            value_type_receiver: None,
            func: None,
            name: name.into(),
            callee: None,
            args,
        },
        end_line: 0,
        end_col: 0,
    }
}

fn set_eh_origin(origin: AstExpr) -> AstStmt {
    expr_stmt(func_call("__tuzo_eh_set_origin", vec![origin]))
}

fn save_eh_origin(name: &str, line: usize, col: usize) -> AstStmt {
    let mut ty = AstType::new(TypePrim::Named);
    ty.is_pointer = true;
    ty.subtype = Some(Box::new(AstType::new(TypePrim::Char)));
    let mut call = func_call("__tuzo_eh_get_origin", vec![]);
    call.expr_type = Some(Box::new(ty.clone()));
    var_decl(name, ty, Some(call), line, col)
}

/// Monotonic counter for the per-`@try` saved-flag local and the per-arm
/// caught-object local (unique names, no clobbering across nesting).
fn next_seq() -> usize {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    SEQ.fetch_add(1, Ordering::Relaxed)
}

/// A plain `T name = init;` (or bare `T name;`) declaration statement.
fn var_decl(name: &str, ty: AstType, init: Option<AstExpr>, line: usize, col: usize) -> AstStmt {
    AstStmt {
        kind: ast::AstStmtKind::Decl,
        line,
        col,
        data: AstStmtData::Decl(AstDecl {
            kind: ast::AstDeclKind::Variable,
            name: Some(name.into()),
            line,
            col,
            data: AstDeclData::Variable {
                name_span: None,
                var_type: Some(Box::new(ty)),
                init: init.map(Box::new),
                is_static: false,
                is_extern: false,
                is_const: false,
                is_block_qual: false,
                is_weak: false,
                is_constexpr: false,
                next: None,
            },
            attributes: Vec::new(),
            std_attributes: Vec::new(),
            end_line: 0,
            end_col: 0,
        }),
        end_line: 0,
        end_col: 0,
    }
}

pub fn desugar_unit(unit: &mut AstUnit) {
    desugar_unit_inner(unit, false, None);
}

pub fn desugar_unit_for_tuir(unit: &mut AstUnit, task_sources: Option<&cst::SourceMap>) {
    desugar_unit_inner(unit, true, task_sources);
}

fn desugar_unit_inner(unit: &mut AstUnit, tuir: bool, task_sources: Option<&cst::SourceMap>) {
    let mut fx = EffectTable::build(unit);
    fx.tuir = tuir;
    fx.task_cancellation = task_sources.is_some();
    fx.task_sources = task_sources.cloned();
    for decl in &mut unit.decls {
        desugar_decl(decl, &fx);
    }
}

pub fn uses_checked_runtime(unit: &AstUnit) -> bool {
    fn uses_runtime(decl: &AstDecl) -> bool {
        match &decl.data {
            AstDeclData::Function { body, .. } | AstDeclData::Method { body, .. } => {
                body.as_deref().is_some_and(stmt_has_eh_ident)
            }
            AstDeclData::Class { methods, .. } | AstDeclData::Namespace(methods) => {
                methods.iter().any(uses_runtime)
            }
            _ => false,
        }
    }
    unit.decls.iter().any(uses_runtime)
}

/// Legacy (sjlj) backend: make `@finally` run on the early-`return` path.
///
/// The checked backend splices a copy of the finally body in front of every
/// `return` while it rewrites `@try` (see `rewrite_try`). The sjlj backend
/// leaves `@try` to codegen, so the same splice has to happen as its own pass,
/// before ARC (so the ARC-injected cleanup lands after the finally copy, i.e.
/// the finally runs while the locals are still alive).
pub fn splice_finally_exits(unit: &mut AstUnit) {
    for decl in &mut unit.decls {
        splice_finally_decl(decl);
    }
}

fn splice_finally_decl(d: &mut AstDecl) {
    match &mut d.data {
        AstDeclData::Function { body: Some(b), .. } | AstDeclData::Method { body: Some(b), .. } => {
            splice_finally_stmt(b);
        }
        AstDeclData::Class { methods, .. } => {
            for m in methods {
                splice_finally_decl(m);
            }
        }
        AstDeclData::Namespace(members) => {
            for m in members {
                splice_finally_decl(m);
            }
        }
        _ => {}
    }
}

fn splice_finally_stmt(s: &mut AstStmt) {
    match &mut s.data {
        AstStmtData::Compound(v) => {
            for st in v {
                splice_finally_stmt(st);
            }
        }
        AstStmtData::If { then, else_, .. } => {
            splice_finally_stmt(then);
            if let Some(e) = else_ {
                splice_finally_stmt(e);
            }
        }
        AstStmtData::While { body, .. }
        | AstStmtData::Do { body, .. }
        | AstStmtData::For { body, .. }
        | AstStmtData::ForIn { body, .. } => {
            splice_finally_stmt(body);
        }
        AstStmtData::Switch { body, .. }
        | AstStmtData::Case { body, .. }
        | AstStmtData::Default(body) => splice_finally_stmt(body),
        AstStmtData::Synchronized { body, .. }
        | AstStmtData::Autoreleasepool(body)
        | AstStmtData::NoArc(body) => splice_finally_stmt(body),
        AstStmtData::Catch { body, .. } => splice_finally_stmt(body),
        AstStmtData::Finally(b) => splice_finally_stmt(b),
        AstStmtData::Attributed { statement, .. } => {
            if let Some(inner) = statement {
                splice_finally_stmt(inner);
            }
        }
        AstStmtData::Try {
            try_block,
            catches,
            finally_block,
        } => {
            // Inner @try first, so an outer splice lands after the inner copy.
            splice_finally_stmt(try_block);
            for c in catches {
                splice_finally_stmt(c);
            }
            if let Some(f) = finally_block {
                splice_finally_stmt(f);
                let fin = (**f).clone();
                splice_finally_before_exits(try_block, &fin, None);
            }
        }
        _ => {}
    }
}

fn desugar_decl(decl: &mut AstDecl, fx: &EffectTable) {
    match &mut decl.data {
        AstDeclData::Function {
            func_sym,
            return_type,
            body,
            async_marker,
            ..
        } => {
            if let Some(b) = body {
                let rt = return_type
                    .as_ref()
                    .map(|t| t.as_ref().clone())
                    .unwrap_or_else(|| AstType::new(TypePrim::Int));
                // main: an exception escaping it is UNCAUGHT — the tail guard
                // aborts with ObjC wording instead of silently returning zero
                // (differential case 07).
                let is_main = func_sym.as_deref() == Some("main");
                let previous = fx.in_async_body.replace(*async_marker);
                desugar_body(b, &rt, is_main, fx);
                fx.in_async_body.set(previous);
            }
        }
        AstDeclData::Method {
            return_type, body, async_marker, ..
        } => {
            if let Some(b) = body {
                let rt = return_type
                    .as_ref()
                    .map(|t| t.as_ref().clone())
                    .unwrap_or_else(|| AstType::new(TypePrim::Id));
                let previous = fx.in_async_body.replace(*async_marker);
                desugar_body(b, &rt, false, fx);
                fx.in_async_body.set(previous);
            }
        }
        AstDeclData::Class { methods, .. } => {
            for m in methods {
                desugar_decl(m, fx);
            }
        }
        // Namespace members carry functions with bodies too — without this
        // arm their @throw sites were never desugared (defer crate hit the
        // identical silent-drop bug first).
        AstDeclData::Namespace(members) => {
            for m in members {
                desugar_decl(m, fx);
            }
        }
        _ => {}
    }
}

// ─── Already-lowered detection (generated C re-entering the pipeline) ────────

/// True when `name` is a compiler-reserved EH runtime identifier. The checker
/// rejects the `__tuzo_eh_` prefix in user source, so seeing one proves the
/// body was produced by a PREVIOUS EH pass (generated C being re-transpiled).
fn is_eh_ident(name: &str) -> bool {
    name.starts_with("__tuzo_eh_")
}

fn expr_has_eh_ident(e: &ast::AstExpr) -> bool {
    use ast::AstExprData as E;
    match &e.data {
        E::VarRef { name, .. } => is_eh_ident(name),
        E::FuncCall {
            name, callee, args, ..
        } => {
            is_eh_ident(name)
                || callee.as_deref().map(expr_has_eh_ident).unwrap_or(false)
                || args.iter().any(expr_has_eh_ident)
        }
        E::IvarRef { obj, .. }
        | E::PropRef { obj, .. }
        | E::Boxed(obj)
        | E::Await { inner: obj, .. }
        | E::Paren(obj) => expr_has_eh_ident(obj),
        E::MsgSend { receiver, args, .. } => {
            expr_has_eh_ident(receiver) || args.iter().any(expr_has_eh_ident)
        }
        E::Unary { operand, .. } => expr_has_eh_ident(operand),
        E::Binary { left, right, .. } => expr_has_eh_ident(left) || expr_has_eh_ident(right),
        E::Assign { target, value } => expr_has_eh_ident(target) || expr_has_eh_ident(value),
        E::Cast { expr, .. } => expr_has_eh_ident(expr),
        E::ArrayLit(v) | E::InitList(v) | E::Comma(v) => v.iter().any(expr_has_eh_ident),
        E::DesignatedInit { expr, .. } => expr_has_eh_ident(expr),
        E::DictLit { keys, values } => {
            keys.iter().any(expr_has_eh_ident) || values.iter().any(expr_has_eh_ident)
        }
        E::Subscript { object, key } => expr_has_eh_ident(object) || expr_has_eh_ident(key),
        E::Sizeof { expr, .. } => expr.as_deref().map(expr_has_eh_ident).unwrap_or(false),
        E::Block { body, .. } => body.as_deref().map(stmt_has_eh_ident).unwrap_or(false),
        E::Ternary { cond, then, else_ } => {
            expr_has_eh_ident(cond) || expr_has_eh_ident(then) || expr_has_eh_ident(else_)
        }
        E::StmtExpr(stmts) => stmts.iter().any(stmt_has_eh_ident),
        _ => false, // Int/Float/FloatRaw/Char/String/AtString/Bool/Selector/TypeLiteral/Alignof
    }
}

fn var_chain_has_eh_ident(d: &ast::AstDecl) -> bool {
    match &d.data {
        ast::AstDeclData::Variable { init, next, .. } => {
            init.as_deref().map(expr_has_eh_ident).unwrap_or(false)
                || next.as_deref().map(var_chain_has_eh_ident).unwrap_or(false)
        }
        _ => false,
    }
}

fn stmt_has_eh_ident(s: &ast::AstStmt) -> bool {
    use ast::AstStmtData as S;
    match &s.data {
        S::Expr(e) => expr_has_eh_ident(e),
        S::Attributed { statement, .. } => statement
            .as_deref()
            .map_or(false, |inner| stmt_has_eh_ident(inner)),
        S::Compound(v) => v.iter().any(stmt_has_eh_ident),
        S::If { cond, then, else_ } => {
            expr_has_eh_ident(cond)
                || stmt_has_eh_ident(then)
                || else_.as_deref().map(stmt_has_eh_ident).unwrap_or(false)
        }
        S::Switch { expr, body } => expr_has_eh_ident(expr) || stmt_has_eh_ident(body),
        S::SwitchPat { expr, arms, .. } => {
            expr_has_eh_ident(expr)
                || arms.iter().any(|a| {
                    a.guard.as_deref().map(expr_has_eh_ident).unwrap_or(false)
                        || stmt_has_eh_ident(&a.body)
                })
        }
        S::Case { value, body } => expr_has_eh_ident(value) || stmt_has_eh_ident(body),
        S::Default(b) => stmt_has_eh_ident(b),
        S::While { cond, body } | S::Do { body, cond } => {
            expr_has_eh_ident(cond) || stmt_has_eh_ident(body)
        }
        S::For {
            init,
            cond,
            incr,
            body,
        } => {
            init.as_deref().map(stmt_has_eh_ident).unwrap_or(false)
                || cond.as_ref().map(|c| expr_has_eh_ident(c)).unwrap_or(false)
                || incr.as_deref().map(expr_has_eh_ident).unwrap_or(false)
                || stmt_has_eh_ident(body)
        }
        S::ForIn {
            var,
            collection,
            body,
            ..
        } => expr_has_eh_ident(var) || expr_has_eh_ident(collection) || stmt_has_eh_ident(body),
        S::Return(v) | S::Throw(v) => v.as_deref().map(expr_has_eh_ident).unwrap_or(false),
        S::Try {
            try_block,
            catches,
            finally_block,
        } => {
            stmt_has_eh_ident(try_block)
                || catches.iter().any(stmt_has_eh_ident)
                || finally_block
                    .as_deref()
                    .map(stmt_has_eh_ident)
                    .unwrap_or(false)
        }
        S::Catch { body, .. } => stmt_has_eh_ident(body),
        S::Synchronized { lock, body } => expr_has_eh_ident(lock) || stmt_has_eh_ident(body),
        S::Autoreleasepool(b) | S::NoArc(b) | S::Defer(b) | S::Finally(b) => stmt_has_eh_ident(b),
        S::Asm {
            outputs, inputs, ..
        } => outputs
            .iter()
            .chain(inputs.iter())
            .any(|o| expr_has_eh_ident(&o.expr)),
        S::Decl(d) => {
            d.name.as_deref().map(is_eh_ident).unwrap_or(false) || var_chain_has_eh_ident(d)
        }
        _ => false, // Goto/Label carry no identifiers
    }
}

/// Rewrite a function body.
///
/// NOTE: there is deliberately NO `__tuzo_eh_flag = 0;` entry clear. The flag is
/// a *pending exception* global, and the code that runs while an exception is in
/// flight is exactly the cleanup ARC injects (scope-end `tuzo_release` →
/// `dealloc`, itself a tuzo method body). Clearing the flag in every body
/// destroys the pending exception the moment any cleanup runs — the M1.5 bug
/// that made `@catch` never fire in 01/02 (case 01: `middle` releases `m`,
/// `Item_dealloc` clears the flag, `main`'s `@catch` never sees it).
///
/// What leaves the frame instead: a body that may arm the flag gets a tail
/// guard, so an uncaught exception returns `<zero>` to the caller (callers test
/// the flag right after the call). ARC's scope-end releases run *before* that
/// return — the cross-frame cleanup this backend exists for.
fn desugar_body(body: &mut AstStmt, ret: &AstType, is_main: bool, fx: &EffectTable) {
    // Already-EH-lowered bodies (generated C re-entering the pipeline) must not
    // be rewritten again: this pass would read `__tuzo_eh_flag = 1` — a throw
    // marker it emitted earlier — as a fresh throw site and wrap the remaining
    // tail, including the catch dispatch, in a `flag == 0` guard. The catch
    // then tests `flag == 1` inside a block entered only when `flag == 0`:
    // every `@catch` became unreachable after one round-trip (probe:
    // @throw subclass in @try, uncaught → abort). User source can never spell
    // `__tuzo_eh_*` (checker-reserved), so presence ⇒ already lowered.
    if stmt_has_eh_ident(body) {
        return;
    }
    if let AstStmtData::Compound(stmts) = &mut body.data {
        let zero_ret = return_zero(ret);
        rewrite_stmts(stmts, &zero_ret, fx);
        if stmts.iter().any(|st| fx.stmt_may_arm(st)) {
            if is_main {
                // Uncaught exception escaping main: abort with ObjC wording.
                // No return value of ours — the process is dying here.
                stmts.push(AstStmt {
                    kind: ast::AstStmtKind::If,
                    line: 0,
                    col: 0,
                    data: AstStmtData::If {
                        cond: Box::new(flag_is(1)),
                        then: Box::new(AstStmt {
                            kind: ast::AstStmtKind::Compound,
                            line: 0,
                            col: 0,
                            data: AstStmtData::Compound(vec![expr_stmt(func_call(
                                "tuzo_eh_uncaught",
                                vec![],
                            ))]),
                            end_line: 0,
                            end_col: 0,
                        }),
                        else_: None,
                    },
                    end_line: 0,
                    end_col: 0,
                });
                stmts.push(zero_ret.clone());
            } else {
                stmts.push(if_armed_ret(&zero_ret));
                // An unconditional tail return is still required (non-void
                // only; a void function never trips -Wreturn-type and would
                // just gain a spurious `return;`): clang cannot prove
                // `__tuzo_eh_flag ∈ {0,1}`, so after the guarded arm the
                // fall-through edge reads as "may not return a value"
                // (-Wreturn-type; the removed pipeline `-w` used to bury it).
                // Same rationale as the block-literal tail fix: dead for
                // flag==1, identical to the old fall-through for flag==0, and
                // it also papers over a genuinely missing C return.
                if ret.prim != TypePrim::Void || ret.is_pointer {
                    stmts.push(zero_ret.clone());
                }
            }
        }
    }
}

/// `if (__tuzo_eh_flag == 1) { return <zero>; }` — function-tail propagation.
fn if_armed_ret(zero_ret: &AstStmt) -> AstStmt {
    AstStmt {
        kind: ast::AstStmtKind::If,
        line: 0,
        col: 0,
        data: AstStmtData::If {
            cond: Box::new(flag_is(1)),
            then: Box::new(AstStmt {
                kind: ast::AstStmtKind::Compound,
                line: 0,
                col: 0,
                data: AstStmtData::Compound(vec![zero_ret.clone()]),
                end_line: 0,
                end_col: 0,
            }),
            else_: None,
        },
        end_line: 0,
        end_col: 0,
    }
}

/// Rewrite a statement list in place. `zero_ret` is cloned per throw site
/// (cheap AST nodes).
fn rewrite_stmts(stmts: &mut Vec<AstStmt>, zero_ret: &AstStmt, fx: &EffectTable) {
    let mut i = 0;
    while i < stmts.len() {
        // Sequence this statement's own call-bearing subexpressions into
        // preceding temporaries first (differential case 02): the spliced
        // declarations are ordinary arming statements, so the guard chosen
        // below blocks the rest of the *expression*, not just the rest of the
        // statement list. Re-entering at the same index lets the loop rewrite
        // them and build the nested guards.
        let pre = hoist_stmt_calls(&mut stmts[i], fx);
        if !pre.is_empty() {
            for (k, p) in pre.into_iter().enumerate() {
                stmts.insert(i + k, p);
            }
            continue;
        }

        rewrite_stmt(&mut stmts[i], zero_ret, fx);

        // If the rewritten statement can leave the flag armed (a call site
        // or a throw), the WHOLE remaining tail goes into ONE guard block so
        // control falls to the end of the enclosing compound when the flag is
        // set (ARC's scope-end releases must run — a bare early return would
        // skip them, reintroducing the sjlj leak inside loops/nesting).
        //
        // One block, not one guard per statement: per-statement guards would
        // pull each declaration into its own `if` scope, breaking later
        // references (`use of undeclared identifier`). A single block spans
        // exactly the rest of this compound, so lexical scoping is unchanged;
        // nested arming sites create nested guards via the recursion below.
        if !fx.stmt_may_arm(&stmts[i]) {
            i += 1;
            continue;
        }
        let tail: Vec<AstStmt> = stmts.drain(i + 1..).collect();
        if tail.is_empty() {
            return;
        }
        let mut tail_block = AstStmt {
            kind: ast::AstStmtKind::Compound,
            line: 0,
            col: 0,
            data: AstStmtData::Compound(tail),
            end_line: 0,
            end_col: 0,
        };
        if let AstStmtData::Compound(inner) = &mut tail_block.data {
            rewrite_stmts(inner, zero_ret, fx);
        }
        stmts.push(guard_stmt(tail_block));
        return;
    }
}

// ─── Exception effect analysis (stage-3 guard narrowing) ────────────────────
//
// Stage-3 rule set: only calls that can actually arm the error flag get
// guards. Sources of truth:
//   - `throws(T)` annotation  → MayThrow (call sites guard after it)
//   - naked `throws`          → AlwaysThrows (returns zero with the flag
//     armed — the guard is LIVE: it either propagates or falls to a catch arm)
//   - everything else          → NoThrow (the checker's `throws` escape rule
//     forces every escaping throw to be declared, so an absent annotation is
//     a real promise; a body that still contains a bare `@throw` upgrades its
//     own entry to MayThrow for `-fno-checker` builds)
// C runtime primitives / libc are whitelisted. Free functions unknown to this
// TU default to MayThrow (foreign-TU helpers cannot be verified); unannotated
// methods default to NoThrow — methods are the volume path (Foundation sends)
// and the aggressive-but-documented initial cut (dynamic ⇒ MayThrow from the
// spec would re-flood every send).

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Effect {
    NoThrow,
    MayThrow,
    AlwaysThrows,
}

struct EffectTable {
    /// Method effects keyed by selector (normalized: EVERY colon stripped —
    /// symbol-table convention; a trim_end_matches would silently miss
    /// multi-part selectors).
    methods: std::collections::HashMap<String, Effect>,
    /// Free-function effects keyed by name.
    functions: std::collections::HashMap<String, Effect>,
    void_functions: std::collections::HashSet<String>,
    tuir: bool,
    task_cancellation: bool,
    task_sources: Option<cst::SourceMap>,
    in_async_body: std::cell::Cell<bool>,
    in_source_defer: std::cell::Cell<bool>,
}

/// M1 encoding of the bare `throws` form: `Some(Void)` non-pointer.
fn throw_effect(th: &AstType) -> Effect {
    if th.prim == TypePrim::Void && !th.is_pointer {
        Effect::AlwaysThrows
    } else {
        Effect::MayThrow
    }
}

/// C runtime primitives and libc functions that cannot run tuzo code and
/// therefore cannot arm the error flag.
const NOTHROW_C_FUNCS: &[&str] = &[
    "tuzo_retain",
    "tuzo_release",
    "tuzo_autorelease",
    "tuzo_malloc",
    "tuzo_free",
    "tuzo_alloc",
    "tuzo_init",
    "tuzo_stringFromCstr",
    "tuzo_string_from_cstr",
    "tuzo_metaInit",
    "tuzo_meta_init",
    "tuzo_isKindOfClass",
    "tuzo_isKindOf",
    "tuzo_weakRegister",
    "tuzo_weakUnregister",
    "tuzo_weakClearAll",
    "tuzo_syncLock",
    "tuzo_syncUnlock",
    "tuzo_eh_isa",
    "tuzo_eh_uncaught",
    "tuzo_task_create",
    "tuzo_task_resume",
    "tuzo_task_join",
    "printf",
    "fprintf",
    "sprintf",
    "snprintf",
    "puts",
    "putchar",
    "fputs",
    "fwrite",
    "strlen",
    "strcmp",
    "strncmp",
    "memcpy",
    "memset",
    "memmove",
    "abort",
    "exit",
    "calloc",
    "malloc",
    "free",
    "realloc",
    "kputs",
    "kputdec",
    "kputhex",
    "kputc",
    "kprintf",
    "NPLog",
    "__NPLogv",
    "NPPrintf",
    "NPPrintln",
    "NPScanf",
    "tuzo_array_create",
    "tuzo_dictionary_create",
    "va_start",
    "va_arg",
    "va_end",
    "va_copy",
    "__builtin_va_start",
    "__builtin_c23_va_start",
    "__builtin_va_arg",
    "__builtin_va_end",
    "__builtin_va_copy",
];

fn is_nothrow_c_func(name: &str) -> bool {
    NOTHROW_C_FUNCS.iter().any(|f| *f == name)
}

/// Symbol-table selector convention: strip EVERY colon (a `trim_end_matches`
/// would silently miss multi-part selectors — checker subscript-bug precedent).
fn normalize_selector(sel: &str) -> String {
    sel.chars().filter(|c| *c != ':').collect()
}

impl EffectTable {
    fn build(unit: &AstUnit) -> EffectTable {
        let mut t = EffectTable {
            methods: std::collections::HashMap::new(),
            functions: std::collections::HashMap::new(),
            void_functions: std::collections::HashSet::new(),
            tuir: false,
            task_cancellation: false,
            task_sources: None,
            in_async_body: std::cell::Cell::new(false),
            in_source_defer: std::cell::Cell::new(false),
        };
        for decl in &unit.decls {
            t.scan_decl(decl);
        }
        t.propagate(unit);
        t
    }

    fn scan_decl(&mut self, decl: &AstDecl) {
        match &decl.data {
            AstDeclData::Function {
                func_sym,
                body,
                throws,
                return_type,
                ..
            } => {
                if let Some(name) = func_sym {
                    if return_type.as_deref().is_some_and(is_void_type) {
                        self.void_functions.insert(name.clone());
                    }
                    let base = throws.as_deref().map_or(Effect::NoThrow, throw_effect);
                    self.functions.insert(name.clone(), base);
                }
                // A body that still contains a bare `@throw` (unannotated —
                // checker error path, or `-fno-checker`) must not be trusted
                // as NoThrow.
                if throws.is_none() {
                    if let (Some(name), Some(b)) = (func_sym, body) {
                        if self.body_throws(b) {
                            self.functions.insert(name.clone(), Effect::MayThrow);
                        }
                    }
                }
            }
            AstDeclData::Method { body, throws, .. } => {
                if let Some(sel) = decl.name.as_deref() {
                    let key = normalize_selector(sel);
                    if let Some(th) = throws.as_deref() {
                        self.methods.insert(key, throw_effect(th));
                    } else if let Some(b) = body {
                        if self.body_throws(b) {
                            self.methods.insert(key, Effect::MayThrow);
                        }
                    }
                }
            }
            AstDeclData::Class { methods, .. } => {
                for m in methods {
                    self.scan_decl(m);
                }
            }
            AstDeclData::Namespace(members) => {
                for m in members {
                    self.scan_decl(m);
                }
            }
            _ => {}
        }
    }

    /// Does this statement subtree contain a `@throw` statement? (M1: throws
    /// only exist as whole statements — expressions need no walk.)
    fn body_throws(&self, s: &AstStmt) -> bool {
        match &s.data {
            AstStmtData::Throw(_) => true,
            AstStmtData::Compound(inner) => inner.iter().any(|x| self.body_throws(x)),
            AstStmtData::If { then, else_, .. } => {
                self.body_throws(then) || else_.as_ref().map_or(false, |el| self.body_throws(el))
            }
            AstStmtData::While { body, .. } | AstStmtData::Do { body, .. } => {
                self.body_throws(body)
            }
            AstStmtData::For { init, body, .. } => {
                init.as_ref().map_or(false, |i| self.body_throws(i)) || self.body_throws(body)
            }
            AstStmtData::Try {
                try_block,
                catches,
                finally_block,
            } => {
                self.body_throws(try_block)
                    || catches.iter().any(|c| match &c.data {
                        AstStmtData::Catch { body, .. } => self.body_throws(body),
                        _ => false,
                    })
                    || finally_block
                        .as_ref()
                        .map_or(false, |f| self.body_throws(f))
            }
            AstStmtData::Switch { body, .. } => self.body_throws(body),
            AstStmtData::Case { body, .. } | AstStmtData::Default(body) => self.body_throws(body),
            AstStmtData::Synchronized { body, .. } => self.body_throws(body),
            AstStmtData::Autoreleasepool(body) | AstStmtData::NoArc(body) => self.body_throws(body),
            AstStmtData::Attributed { statement, .. } => {
                statement.as_deref().map_or(false, |s| self.body_throws(s))
            }
            _ => false,
        }
    }

    fn effect_of_call(&self, e: &AstExpr) -> Effect {
        match &e.data {
            // An ordinary await can arm checked EH even if evaluating its handle cannot.
            AstExprData::Await { .. } | AstExprData::TaskAwait { .. } => Effect::MayThrow,
            AstExprData::MsgSend { selector, .. } => *self
                .methods
                .get(&normalize_selector(selector))
                .unwrap_or(&Effect::NoThrow),
            AstExprData::FuncCall { name, .. } => {
                if let Some(eff) = self.functions.get(name.as_str()) {
                    *eff
                } else if is_nothrow_c_func(name) {
                    Effect::NoThrow
                } else {
                    Effect::MayThrow
                }
            }
            // Assigning the error flag IS the arming mechanism: the desugared
            // `@throw` compound ends in `__tuzo_eh_flag = 1;` and its helpers
            // (tuzo_retain/tuzo_autorelease) are NoThrow-whitelisted — without
            // this rule the rewritten throw would look harmless and lose the
            // tail guard that routes control to the catch arms / caller.
            AstExprData::Assign { target, .. }
                if matches!(&target.data,
                AstExprData::VarRef { name, .. } if name == "__tuzo_eh_flag") =>
            {
                Effect::MayThrow
            }
            _ => Effect::NoThrow,
        }
    }

    /// Worst effect over an expression node and its subtree.
    fn node_effect(&self, e: &AstExpr) -> Effect {
        if let AstExprData::StmtExpr(stmts) = &e.data {
            if matches!(
                e.kind,
                ast::AstExprKind::CheckedSequence
                    | ast::AstExprKind::CheckedCallArgument
                    | ast::AstExprKind::CheckedDiscard
            ) && stmts.iter().any(|stmt| self.stmt_may_arm(stmt))
            {
                return Effect::MayThrow;
            }
        }
        let mut worst = self.effect_of_call(e);
        if worst == Effect::AlwaysThrows {
            return worst;
        }
        for c in Self::effect_children(e) {
            match self.node_effect(c) {
                Effect::AlwaysThrows => return Effect::AlwaysThrows,
                Effect::MayThrow => worst = Effect::MayThrow,
                Effect::NoThrow => {}
            }
        }
        worst
    }

    /// Children relevant to arming analysis. Block literals are excluded: a
    /// call inside a block body throws in the block's own function at invoke
    /// time, not synchronously at this use site.
    fn effect_children(e: &AstExpr) -> Vec<&AstExpr> {
        match &e.data {
            AstExprData::Unary { operand, .. }
            | AstExprData::Cast { expr: operand, .. }
            | AstExprData::Paren(operand) => vec![operand],
            AstExprData::Binary { left, right, .. }
            | AstExprData::Assign {
                target: left,
                value: right,
            } => vec![left, right],
            AstExprData::Ternary { cond, then, else_ } => vec![cond, then, else_],
            AstExprData::MsgSend { receiver, args, .. } => {
                let mut v: Vec<&AstExpr> = vec![&**receiver];
                v.extend(args.iter());
                v
            }
            AstExprData::FuncCall { callee, args, .. } => {
                let mut v: Vec<&AstExpr> = args.iter().collect();
                if let Some(c) = callee {
                    v.insert(0, &**c);
                }
                v
            }
            AstExprData::Subscript { object, key } => vec![object, key],
            AstExprData::Comma(exprs) => exprs.iter().collect(),
            AstExprData::InitList(items) | AstExprData::ArrayLit(items) => items.iter().collect(),
            AstExprData::DictLit { keys, values } => keys.iter().chain(values).collect(),
            AstExprData::IvarRef { obj, .. } | AstExprData::PropRef { obj, .. } => vec![obj],
            AstExprData::Await { inner, .. } => vec![inner],
            _ => Vec::new(),
        }
    }

    fn expr_may_arm(&self, e: &AstExpr) -> bool {
        self.node_effect(e) != Effect::NoThrow
    }

    fn decl_may_arm(&self, d: &AstDecl) -> bool {
        match &d.data {
            AstDeclData::Variable { init, next, .. } => {
                init.as_ref().map_or(false, |e| self.expr_may_arm(e))
                    || next.as_ref().map_or(false, |n| self.decl_may_arm(n))
            }
            _ => false,
        }
    }

    /// Does this (already rewritten) statement possibly leave the error flag
    /// set when control passes *beyond* it? Transitive: a nested statement
    /// that arms (e.g. `if (c) @throw e;`, or a loop whose body throws) must
    /// guard the tail of the enclosing statement list too.
    fn stmt_may_arm(&self, s: &AstStmt) -> bool {
        match &s.data {
            AstStmtData::Throw(_) => true,
            AstStmtData::Expr(e) => self.expr_may_arm(e),
            AstStmtData::Decl(d) => self.decl_may_arm(d),
            AstStmtData::Return(Some(e)) => self.expr_may_arm(e),
            AstStmtData::If { cond, then, else_ } => {
                self.expr_may_arm(cond)
                    || self.stmt_may_arm(then)
                    || else_.as_ref().map_or(false, |el| self.stmt_may_arm(el))
            }
            AstStmtData::While { cond, body } | AstStmtData::Do { body, cond } => {
                self.expr_may_arm(cond) || self.stmt_may_arm(body)
            }
            AstStmtData::For {
                init,
                cond,
                incr,
                body,
            } => {
                init.as_ref().map_or(false, |i| self.stmt_may_arm(i))
                    || cond.as_ref().map_or(false, |c| self.expr_may_arm(c))
                    || incr.as_ref().map_or(false, |c| self.expr_may_arm(c))
                    || self.stmt_may_arm(body)
            }
            AstStmtData::Compound(inner) => inner.iter().any(|x| self.stmt_may_arm(x)),
            AstStmtData::Try {
                try_block,
                catches,
                finally_block,
            } => {
                self.stmt_may_arm(try_block)
                    || catches.iter().any(|c| match &c.data {
                        AstStmtData::Catch { body, .. } => self.stmt_may_arm(body),
                        _ => false,
                    })
                    || finally_block
                        .as_ref()
                        .map_or(false, |f| self.stmt_may_arm(f))
            }
            AstStmtData::Switch { expr, body } => {
                self.expr_may_arm(expr) || self.stmt_may_arm(body)
            }
            AstStmtData::Case { value, body } => {
                self.expr_may_arm(value) || self.stmt_may_arm(body)
            }
            AstStmtData::Default(body) => self.stmt_may_arm(body),
            AstStmtData::Synchronized { lock, body } => {
                self.expr_may_arm(lock) || self.stmt_may_arm(body)
            }
            AstStmtData::Autoreleasepool(body) | AstStmtData::NoArc(body) => {
                self.stmt_may_arm(body)
            }
            AstStmtData::Attributed { statement, .. } => {
                statement.as_deref().map_or(false, |s| self.stmt_may_arm(s))
            }
            _ => false,
        }
    }

    /// Transitive closure: a function/method that calls a MayThrow callee can
    /// itself return with the flag still armed (its guard tail returns <zero>
    /// without clearing), so its callers must guard after it too. Iterate to
    /// fixpoint — `middle` calling throwing `boom` upgrades middle, which then
    /// upgrades main (differential case 01's cross-frame chain).
    fn propagate(&mut self, unit: &AstUnit) {
        loop {
            let mut upgrades: Vec<(bool, String)> = Vec::new();
            for decl in &unit.decls {
                self.collect_upgrade(decl, &mut upgrades);
            }
            if upgrades.is_empty() {
                break;
            }
            for (is_method, key) in upgrades {
                if is_method {
                    self.methods.insert(key, Effect::MayThrow);
                } else {
                    self.functions.insert(key, Effect::MayThrow);
                }
            }
        }
    }

    fn collect_upgrade(&self, decl: &AstDecl, out: &mut Vec<(bool, String)>) {
        match &decl.data {
            AstDeclData::Function { func_sym, body, .. } => {
                if let (Some(name), Some(b)) = (func_sym, body) {
                    if self.functions.get(name) == Some(&Effect::NoThrow) && self.stmt_may_arm(b) {
                        out.push((false, name.clone()));
                    }
                }
            }
            AstDeclData::Method { body, .. } => {
                if let (Some(sel), Some(b)) = (decl.name.as_deref(), body) {
                    let key = normalize_selector(sel);
                    if self.methods.get(&key) == Some(&Effect::NoThrow) && self.stmt_may_arm(b) {
                        out.push((true, key));
                    }
                }
            }
            AstDeclData::Class { methods, .. } => {
                for m in methods {
                    self.collect_upgrade(m, out);
                }
            }
            AstDeclData::Namespace(members) => {
                for m in members {
                    self.collect_upgrade(m, out);
                }
            }
            _ => {}
        }
    }
}

/// Selector families whose result the caller owns (`alloc`/`new`/`copy`/
/// `mutableCopy`-prefixed, plus `init`). Ownership in tuzo is decided by method
/// *name* (`crates/ownership/src/ownership.rs`), so hoisting such a call into a
/// temporary would move its +1 away from the binding site ARC accounts for.
fn owns_result(selector: &str) -> bool {
    let head = selector.split(':').next().unwrap_or(selector);
    ["alloc", "new", "init", "copy", "mutableCopy"]
        .iter()
        .any(|p| head.starts_with(p))
}

/// Any call in the expression whose result the caller owns. Such an expression
/// is left exactly as written: hoisting a sibling would reorder it against the
/// owned call.
fn expr_has_owning_call(e: &AstExpr) -> bool {
    match &e.data {
        AstExprData::MsgSend {
            receiver,
            selector,
            args,
            ..
        } => {
            owns_result(selector)
                || expr_has_owning_call(receiver)
                || args.iter().any(expr_has_owning_call)
        }
        AstExprData::FuncCall { args, .. } => args.iter().any(expr_has_owning_call),
        AstExprData::Unary { operand, .. } | AstExprData::Cast { expr: operand, .. } => {
            expr_has_owning_call(operand)
        }
        AstExprData::Binary { left, right, .. }
        | AstExprData::Assign {
            target: left,
            value: right,
        } => expr_has_owning_call(left) || expr_has_owning_call(right),
        AstExprData::Ternary { cond, then, else_ } => {
            expr_has_owning_call(cond) || expr_has_owning_call(then) || expr_has_owning_call(else_)
        }
        AstExprData::IvarRef { obj, .. } | AstExprData::PropRef { obj, .. } => {
            expr_has_owning_call(obj)
        }
        _ => false,
    }
}

/// `__auto_type` — GNU "infer the declared type"; the pass cannot know the type
/// of a hoisted call, and a bare `__auto_type` leaves the bitmap/AST untouched.
fn auto_type() -> AstType {
    let mut t = AstType::new(TypePrim::Named);
    t.name = Some("__auto_type".to_string());
    t
}

/// Split this statement's call-bearing subexpressions into preceding
/// `__auto_type` temporaries, in evaluation order, and return them for the
/// caller to splice *in front of* the statement.
///
/// Why: the checked backend interrupts at statement granularity, but ObjC stops
/// the moment a call throws — the rest of the same expression never runs.
/// Differential case 02 locks this in: `x = [T boom] + [T bar];` must not reach
/// `[T bar]` (clang prints no `bar executed`). After splicing, the temporaries
/// are ordinary arming statements, so the existing guard machinery blocks the
/// remainder of the expression for free.
///
/// Boundaries (deliberate):
///   - the statement's own top-level expression is not hoisted in statement
///     positions where a void result is legal (`[obj foo];`, `return [obj bar];`)
///   - free-function calls are hoisted when the effect table identifies them as throwing
///   - expressions containing an owned call (see `owns_result`) are untouched
fn hoist_stmt_calls(s: &mut AstStmt, fx: &EffectTable) -> Vec<AstStmt> {
    let mut pre: Vec<AstStmt> = Vec::new();
    if let AstStmtData::Attributed {
        statement: Some(inner),
        ..
    } = &mut s.data
    {
        // Temporaries hoisted out of the attributed statement land in front of
        // the attribute wrapper; that is equivalent because the wrapper only
        // annotates its statement.
        return hoist_stmt_calls(inner, fx);
    }
    let (line, col) = (s.line, s.col);
    match &mut s.data {
        AstStmtData::Expr(e) => {
            use ast::AstExprKind::CheckedWeakByrefArgument;
            if fx.tuir
                && weak_byref_argument_rhs(e)
                    .is_some_and(|rhs| fx.expr_may_arm(rhs) && supports_checked_weak_rhs(rhs, fx))
            {
                e.kind = CheckedWeakByrefArgument;
                mark_weak_assignment_rhs(e, fx);
            } else {
                hoist_expr(e, true, &mut pre, line, col, fx);
            }
        }
        AstStmtData::Return(Some(e)) | AstStmtData::Throw(Some(e)) => {
            let top = !fx.tuir
                || !matches!(unparen(e).data, AstExprData::FuncCall { .. })
                || !assignment_call_needs_order(e, fx);
            hoist_expr(e, top, &mut pre, line, col, fx)
        }
        AstStmtData::Decl(d) => {
            if let AstDeclData::Variable { init: Some(e), .. } = &mut d.data {
                // `top = true`: nothing is *replaced* here — a fresh declaration
                // has no earlier value to preserve, and the spliced temporaries
                // are declarations themselves (`top` keeps them from being
                // hoisted again).
                hoist_expr(e, true, &mut pre, line, col, fx);
            }
        }
        AstStmtData::If { cond, .. } => {
            if !fx.tuir || !is_direct_outcome_predicate(cond) || fx.expr_may_arm(cond) {
                hoist_expr(cond, false, &mut pre, line, col, fx);
            }
        }
        AstStmtData::Switch { expr, .. } => hoist_expr(expr, false, &mut pre, line, col, fx),
        AstStmtData::Synchronized { lock, .. } => hoist_expr(lock, false, &mut pre, line, col, fx),
        _ => {}
    }
    pre
}

fn unparen(mut expr: &AstExpr) -> &AstExpr {
    while let AstExprData::Paren(inner) = &expr.data {
        expr = inner;
    }
    expr
}

fn is_direct_outcome_predicate(expr: &AstExpr) -> bool {
    let AstExprData::Binary { op: 12 | 13, left, right } = &unparen(expr).data else { return false };
    [(left.as_ref(), right.as_ref()), (right.as_ref(), left.as_ref())]
        .into_iter()
        .any(|(send, tag)| {
            matches!(&unparen(send).data, AstExprData::MsgSend { receiver, selector, args, .. }
                if selector == "kind" && args.is_empty() && matches!(unparen(receiver).data, AstExprData::VarRef { .. }))
                && matches!(&unparen(tag).data, AstExprData::VarRef { name, .. }
                    if matches!(name.as_str(), "NPTaskSucceeded" | "NPTaskFailed" | "NPTaskCancelled"))
        })
}

fn weak_byref_argument_rhs(arg: &AstExpr) -> Option<&AstExpr> {
    let AstExprData::Assign { target, value } = &unparen(arg).data else {
        return None;
    };
    (unparen(target).kind == ast::AstExprKind::WeakByrefRef).then(|| unparen(value))
}

fn mark_weak_assignment_rhs(mut assignment: &mut AstExpr, fx: &EffectTable) {
    while let AstExprData::Paren(ref mut inner) = assignment.data {
        assignment = inner;
    }
    if let AstExprData::Assign { value, .. } = &mut assignment.data {
        mark_checked_rhs_arguments(value, fx);
    }
}

fn supports_checked_weak_rhs(expr: &AstExpr, fx: &EffectTable) -> bool {
    match &unparen(expr).data {
        AstExprData::FuncCall {
            name, callee, args, ..
        } => {
            !name.starts_with("__builtin_")
                && !name.starts_with("__c11_atomic_")
                && callee.as_deref().is_none_or(|callee| {
                    !fx.expr_may_arm(callee) || supports_checked_weak_rhs(callee, fx)
                })
                && args
                    .iter()
                    .all(|arg| !fx.expr_may_arm(arg) || supports_checked_weak_rhs(arg, fx))
        }
        AstExprData::MsgSend {
            receiver,
            args,
            is_class_method,
            is_super,
            ..
        } => {
            (!fx.expr_may_arm(receiver)
                || (!is_class_method && !is_super && supports_checked_weak_rhs(receiver, fx)))
                && args
                    .iter()
                    .all(|arg| !fx.expr_may_arm(arg) || supports_checked_weak_rhs(arg, fx))
        }
        AstExprData::Ternary { cond, then, else_ } => [cond, then, else_]
            .into_iter()
            .all(|child| !fx.expr_may_arm(child) || supports_checked_weak_rhs(child, fx)),
        AstExprData::Binary {
            op: 17 | 18,
            left,
            right,
        } => [left, right]
            .into_iter()
            .all(|child| !fx.expr_may_arm(child) || supports_checked_weak_rhs(child, fx)),
        AstExprData::ArrayLit(_) | AstExprData::DictLit { .. } => fx.tuir,
        _ => false,
    }
}

fn mark_checked_call_operand(operand: &mut AstExpr, fx: &EffectTable) {
    if !supports_checked_weak_rhs(operand, fx) {
        return;
    }
    if fx.expr_may_arm(operand) {
        mark_checked_rhs_arguments(operand, fx);
        operand.kind = ast::AstExprKind::CheckedCallArgument;
    } else {
        operand.kind = ast::AstExprKind::BorrowedCallArgument;
    }
}

fn mark_collection_entry(entry: &mut AstExpr, fx: &EffectTable) {
    if fx.expr_may_arm(entry) {
        if supports_checked_weak_rhs(entry, fx) {
            mark_checked_rhs_arguments(entry, fx);
        } else {
            sequence_expr(entry, true, fx);
        }
        entry.kind = ast::AstExprKind::CheckedCallArgument;
    }
}

fn mark_checked_rhs_arguments(mut expr: &mut AstExpr, fx: &EffectTable) {
    while let AstExprData::Paren(ref mut inner) = expr.data {
        expr = inner;
    }
    let args = match &mut expr.data {
        AstExprData::FuncCall { callee, args, .. } => {
            if let Some(callee) = callee
                .as_deref_mut()
                .filter(|callee| fx.expr_may_arm(callee))
            {
                mark_checked_call_operand(callee, fx);
            }
            args
        }
        AstExprData::MsgSend {
            receiver,
            args,
            is_class_method,
            is_super,
            ..
        } => {
            if !*is_class_method && !*is_super {
                mark_checked_call_operand(receiver, fx);
            }
            args
        }
        AstExprData::Ternary { cond, then, else_ } => {
            for child in [cond, then, else_] {
                mark_checked_call_operand(child, fx);
            }
            return;
        }
        AstExprData::Binary {
            op: 17 | 18,
            left,
            right,
        } => {
            mark_checked_call_operand(left, fx);
            mark_checked_call_operand(right, fx);
            return;
        }
        AstExprData::ArrayLit(items) => {
            for item in items {
                mark_collection_entry(item, fx);
            }
            return;
        }
        AstExprData::DictLit { keys, values } => {
            for item in keys.iter_mut().chain(values) {
                mark_collection_entry(item, fx);
            }
            return;
        }
        _ => return,
    };
    for arg in args {
        mark_checked_call_operand(arg, fx);
    }
}

fn assignment_call_needs_order(expr: &AstExpr, fx: &EffectTable) -> bool {
    fn property_setter(arg: &AstExpr) -> Option<String> {
        let AstExprData::Assign { target, .. } = &unparen(arg).data else {
            return None;
        };
        let AstExprData::PropRef {
            prop: Some(_),
            name,
            ..
        } = &unparen(target).data
        else {
            return None;
        };
        let mut chars = name.chars();
        Some(format!(
            "set{}{}",
            chars.next()?.to_uppercase(),
            chars.as_str()
        ))
    }

    let AstExprData::FuncCall {
        name, callee, args, ..
    } = &expr.data
    else {
        return EffectTable::effect_children(expr)
            .into_iter()
            .any(|child| assignment_call_needs_order(child, fx));
    };
    if name.starts_with("__builtin_") || name.starts_with("__c11_atomic_") {
        return false;
    }
    let checked_callee = callee.as_deref().filter(|callee| fx.expr_may_arm(callee));
    if checked_callee.is_some_and(|callee| !supports_checked_weak_rhs(callee, fx)) {
        return false;
    }
    let mut saw_assignment = false;
    let mut saw_weak_assignment = false;
    let mut needs_sequence = false;
    for arg in args {
        if let Some(rhs) = weak_byref_argument_rhs(arg) {
            let may_arm = fx.expr_may_arm(rhs);
            if may_arm && !supports_checked_weak_rhs(rhs, fx) {
                return false;
            }
            saw_assignment = true;
            saw_weak_assignment = true;
            needs_sequence |= may_arm;
        } else if let Some(setter) = property_setter(arg) {
            if fx.expr_may_arm(arg)
                || fx
                    .methods
                    .get(&setter)
                    .is_some_and(|&e| e != Effect::NoThrow)
            {
                return false;
            }
            saw_assignment = true;
        } else if fx.expr_may_arm(arg) {
            needs_sequence |= saw_assignment || assignment_call_needs_order(arg, fx);
        }
    }
    if checked_callee.is_some() {
        return saw_weak_assignment;
    }
    needs_sequence || (saw_assignment && fx.effect_of_call(expr) != Effect::NoThrow)
}

fn sequence_assignment_call_arguments(expr: &mut AstExpr, fx: &EffectTable) -> bool {
    if !matches!(expr.data, AstExprData::FuncCall { .. }) || !assignment_call_needs_order(expr, fx)
    {
        return false;
    }
    let AstExprData::FuncCall { callee, args, .. } = &mut expr.data else {
        unreachable!()
    };
    let checked_callee = callee
        .as_deref_mut()
        .filter(|callee| fx.expr_may_arm(callee));
    let preserve_arc_operands = checked_callee.is_some()
        || args
            .iter()
            .any(|arg| weak_byref_argument_rhs(arg).is_some_and(|rhs| fx.expr_may_arm(rhs)));
    if let Some(callee) = checked_callee {
        mark_checked_call_operand(callee, fx);
    }
    for arg in args {
        use ast::AstExprKind::{BorrowedCallArgument, CheckedCallArgument, CheckedSequence};
        if !fx.expr_may_arm(arg) {
            if preserve_arc_operands
                && matches!(
                    unparen(arg).data,
                    AstExprData::FuncCall { .. } | AstExprData::MsgSend { .. }
                )
            {
                arg.kind = BorrowedCallArgument;
            }
            continue;
        }
        if arg.kind == CheckedCallArgument {
            continue;
        }
        if weak_byref_argument_rhs(arg).is_some() {
            arg.kind = ast::AstExprKind::CheckedWeakByrefArgument;
            mark_weak_assignment_rhs(arg, fx);
            continue;
        }
        if preserve_arc_operands && supports_checked_weak_rhs(arg, fx) {
            mark_checked_rhs_arguments(arg, fx);
            arg.kind = CheckedCallArgument;
            continue;
        }
        if arg.kind != CheckedSequence {
            let mut pre = Vec::new();
            hoist_expr(arg, true, &mut pre, arg.line, arg.col, fx);
            let zero = return_zero(&AstType::new(TypePrim::Void));
            for stmt in &mut pre {
                rewrite_stmt(stmt, &zero, fx);
            }
            pre.push(expr_stmt(arg.clone()));
            arg.data = AstExprData::StmtExpr(pre);
        }
        arg.kind = CheckedCallArgument;
    }
    true
}

/// Walk `e` in evaluation order, replacing every hoistable call by a fresh
/// temporary and pushing its declaration onto `pre`. `top` marks the node the
/// statement's own result comes from (kept in place, see `hoist_stmt_calls`).
fn hoist_expr(
    e: &mut AstExpr,
    top: bool,
    pre: &mut Vec<AstStmt>,
    line: usize,
    col: usize,
    fx: &EffectTable,
) {
    if fx.tuir && sequence_assignment_call_arguments(e, fx) {
        if !top {
            let tmp = format!("__tuzo_eh_tmp_{}", next_seq());
            let value = replace_with_temp(e, &tmp);
            pre.push(var_decl(&tmp, auto_type(), Some(value), line, col));
        }
        return;
    }
    if fx.tuir
        && matches!(
            unparen(e).data,
            AstExprData::ArrayLit(_) | AstExprData::DictLit { .. }
        )
    {
        mark_checked_rhs_arguments(e, fx);
        if !top {
            let tmp = format!("__tuzo_eh_tmp_{}", next_seq());
            let value = replace_with_temp(e, &tmp);
            pre.push(var_decl(&tmp, auto_type(), Some(value), line, col));
        }
        return;
    }
    match &mut e.data {
        AstExprData::MsgSend { receiver, args, .. } => {
            hoist_expr(receiver, false, pre, line, col, fx);
            for a in args.iter_mut() {
                hoist_expr(a, false, pre, line, col, fx);
            }
        }
        AstExprData::FuncCall { args, .. } => {
            for a in args.iter_mut() {
                hoist_expr(a, false, pre, line, col, fx);
            }
        }
        AstExprData::Binary {
            op, left, right, ..
        } => {
            hoist_expr(left, false, pre, line, col, fx);
            if *op == 17 || *op == 18 {
                let mut branch = Vec::new();
                if fx.expr_may_arm(right) {
                    hoist_expr(right, false, &mut branch, line, col, fx);
                }
                if !branch.is_empty() {
                    let tmp = format!("__tuzo_eh_bool_{}", next_seq());
                    pre.push(var_decl(
                        &tmp,
                        AstType::new(TypePrim::Int),
                        Some(boolean_value((**left).clone())),
                        line,
                        col,
                    ));
                    branch.push(assign_stmt(&tmp, boolean_value((**right).clone())));
                    let condition = if *op == 17 {
                        varref(&tmp)
                    } else {
                        bool_binary(12, varref(&tmp), int_expr(0))
                    };
                    pre.push(AstStmt {
                        kind: ast::AstStmtKind::If,
                        line,
                        col,
                        data: AstStmtData::If {
                            cond: Box::new(condition),
                            then: Box::new(AstStmt {
                                kind: ast::AstStmtKind::Compound,
                                line,
                                col,
                                data: AstStmtData::Compound(branch),
                                end_line: 0,
                                end_col: 0,
                            }),
                            else_: None,
                        },
                        end_line: 0,
                        end_col: 0,
                    });
                    replace_with_temp(e, &tmp);
                }
            } else {
                hoist_expr(right, false, pre, line, col, fx);
            }
        }
        AstExprData::Comma(items)
            if items.len() > 1 && items.iter().any(|x| fx.expr_may_arm(x)) =>
        {
            let last = items.pop().unwrap();
            for mut item in std::mem::take(items) {
                hoist_expr(&mut item, true, pre, line, col, fx);
                pre.push(expr_stmt(item));
            }
            *e = last;
            hoist_expr(e, top, pre, line, col, fx);
            return;
        }
        AstExprData::Assign { value, .. } => hoist_expr(value, false, pre, line, col, fx),
        AstExprData::Unary { operand, .. } => hoist_expr(operand, false, pre, line, col, fx),
        AstExprData::Paren(inner) => hoist_expr(inner, top, pre, line, col, fx),
        AstExprData::Cast { target_type, expr } => {
            let discards_result = target_type.prim == TypePrim::Void && !target_type.is_pointer;
            hoist_expr(expr, discards_result, pre, line, col, fx);
        }
        AstExprData::Ternary { cond, then, else_ } => {
            let arms_throw =
                fx.expr_may_arm(cond) || fx.expr_may_arm(then) || fx.expr_may_arm(else_);
            hoist_expr(cond, false, pre, line, col, fx);
            if arms_throw {
                sequence_expr(then, true, fx);
                sequence_expr(else_, true, fx);
            }
        }
        AstExprData::IvarRef { obj, .. } | AstExprData::PropRef { obj, .. } => {
            hoist_expr(obj, false, pre, line, col, fx)
        }
        _ => {}
    }

    let hoistable = !top
        && match &e.data {
            AstExprData::MsgSend { receiver, selector, .. } => {
                let mut source = unparen(receiver);
                while let AstExprData::Comma(items) = &source.data {
                    let Some(last) = items.last() else { break };
                    source = unparen(last);
                }
                let observes_task = match &source.data {
                    AstExprData::Await { inner, .. } => matches!(
                        &unparen(inner).data,
                        AstExprData::MsgSend { receiver, selector, .. }
                            if matches!(selector.as_str(), "outcomeOf" | "outcomeOf:")
                                && matches!(&unparen(receiver).data, AstExprData::VarRef { name, .. } if name == "NPTask")
                    ),
                    AstExprData::TaskObserve { .. } => true,
                    _ => false,
                };
                !owns_result(selector) && !observes_task
            },
            AstExprData::Ternary { .. } => fx.expr_may_arm(e) && !is_void_expr(e, fx),
            AstExprData::FuncCall { name, .. } => fx
                .functions
                .get(name)
                .is_some_and(|effect| *effect != Effect::NoThrow),
            _ => false,
        };
    if !hoistable || expr_has_owning_call(e) {
        return;
    }
    let tmp = format!("__tuzo_eh_tmp_{}", next_seq());
    let value = replace_with_temp(e, &tmp);
    pre.push(var_decl(&tmp, auto_type(), Some(value), line, col));
}

fn is_void_type(ty: &AstType) -> bool {
    ty.prim == TypePrim::Void && !ty.is_pointer && !ty.is_fn_ptr && !ty.is_block
}

fn is_void_expr(e: &AstExpr, fx: &EffectTable) -> bool {
    e.expr_type.as_deref().is_some_and(is_void_type)
        || match &e.data {
            AstExprData::Cast { target_type, .. } => is_void_type(target_type),
            AstExprData::FuncCall { name, .. } => fx.void_functions.contains(name),
            AstExprData::Paren(inner) => is_void_expr(inner, fx),
            AstExprData::Comma(items) => items.last().is_some_and(|item| is_void_expr(item, fx)),
            AstExprData::Ternary { then, else_, .. } => {
                is_void_expr(then, fx) || is_void_expr(else_, fx)
            }
            _ => e.kind == ast::AstExprKind::CheckedDiscard,
        }
}

fn sequence_expr(e: &mut AstExpr, value: bool, fx: &EffectTable) {
    let value = value && !is_void_expr(e, fx);
    let mut pre = Vec::new();
    if fx.expr_may_arm(e) {
        hoist_expr(e, true, &mut pre, e.line, e.col, fx);
    }
    if pre.is_empty() && value {
        return;
    }
    let zero = return_zero(&AstType::new(TypePrim::Void));
    for stmt in &mut pre {
        rewrite_stmt(stmt, &zero, fx);
    }
    pre.push(expr_stmt(e.clone()));
    e.kind = if value {
        ast::AstExprKind::CheckedSequence
    } else {
        ast::AstExprKind::CheckedDiscard
    };
    e.data = AstExprData::StmtExpr(pre);
}

fn checked_loop_condition(cond: &mut AstExpr, fx: &EffectTable) {
    let cond_arms = fx.expr_may_arm(cond);
    sequence_expr(cond, true, fx);
    let condition = cond_and_flag_clear(cond.clone());
    *cond = if cond_arms {
        bool_binary(17, condition, flag_is(0))
    } else {
        condition
    };
}

fn replace_with_temp(e: &mut AstExpr, name: &str) -> AstExpr {
    let source = AstExpr {
        line: e.line,
        col: e.col,
        end_line: e.end_line,
        end_col: e.end_col,
        ..varref(name)
    };
    std::mem::replace(e, source)
}

fn bool_binary(op: i32, left: AstExpr, right: AstExpr) -> AstExpr {
    AstExpr {
        kind: ast::AstExprKind::Binary,
        data: AstExprData::Binary {
            op,
            left: Box::new(left),
            right: Box::new(right),
        },
        ..int_expr(0)
    }
}

fn boolean_value(value: AstExpr) -> AstExpr {
    bool_binary(17, int_expr(1), value)
}

/// Structural rewrite of one statement.
fn rewrite_stmt(s: &mut AstStmt, zero_ret: &AstStmt, fx: &EffectTable) {
    match &mut s.data {
        AstStmtData::Throw(_) if fx.in_source_defer.get() => {}
        AstStmtData::Defer(body) if fx.task_cancellation && fx.in_async_body.get() && s.line != 0 => {
            let previous = fx.in_source_defer.replace(true);
            rewrite_stmt(body, zero_ret, fx);
            fx.in_source_defer.set(previous);
            let scoped = AstStmt {
                data: AstStmtData::Compound(vec![
                    expr_stmt(func_call("__tuzo_task_cleanup_body", vec![])),
                    (**body).clone(),
                ]),
                ..(**body).clone()
            };
            let isolated = isolated_block(scoped, s.line, s.col, true);
            body.data = AstStmtData::Compound(vec![
                expr_stmt(func_call("__tuzo_task_defer_eh", vec![])),
                isolated,
            ]);
            body.kind = ast::AstStmtKind::Compound;
        }
        AstStmtData::Throw(expr) => {
            // Ownership mirrors clang's ARC lowering of `@throw`:
            //   NPObject *__tuzo_eh_thrown_N = (NPObject *)(<e>);  /* ARC owns this temp */
            //   __tuzo_eh_val = __tuzo_eh_thrown_N;
            //   tuzo_retain(__tuzo_eh_val);      /* the in-flight exception holds one ref */
            //   tuzo_autorelease(__tuzo_eh_val); /* clang's objc_retainAutorelease: the
            //                                       object dies when the enclosing
            //                                       @autoreleasepool drains */
            //   __tuzo_eh_flag = 1;
            //
            // NO `return <zero>` here: control must reach the end of the
            // enclosing statement list, otherwise a `@catch`/`@finally` in the
            // SAME function would never run (the try body's guard block skips
            // the remaining statements). Outside any @try the function-tail
            // guard `if (flag) return <zero>` does the frame-crossing.
            let n = next_seq();
            let tmp = format!("__tuzo_eh_thrown_{}", n);
            let val_expr: Box<AstExpr> = match expr.take() {
                Some(e) => e,
                None => Box::new(varref("nil")),
            };
            let cast = AstExpr {
                kind: ast::AstExprKind::Cast,
                expr_type: None,
                line: s.line,
                col: s.col,
                data: AstExprData::Cast {
                    target_type: npobject_ptr_type(),
                    expr: val_expr,
                },
                end_line: s.end_line,
                end_col: s.end_col,
            };
            let mut stmts = vec![
                var_decl(&tmp, npobject_ptr_type(), Some(cast), s.line, s.col),
                assign_stmt("__tuzo_eh_val", varref(&tmp)),
                expr_stmt(func_call("tuzo_retain", vec![varref("__tuzo_eh_val")])),
                expr_stmt(func_call("tuzo_autorelease", vec![varref("__tuzo_eh_val")])),
            ];
            if let Some(sm) = &fx.task_sources {
                let (file, line) = sm.locate(s.line);
                let origin = if file.is_empty() {
                    int_expr(0)
                } else {
                    let escaped = file
                        .replace('\\', "\\\\")
                        .replace('"', "\\\"")
                        .replace('\n', "\\n")
                        .replace('\r', "\\r");
                    AstExpr {
                        kind: ast::AstExprKind::String,
                        data: AstExprData::String(format!("{escaped}:{line}")),
                        ..int_expr(0)
                    }
                };
                stmts.push(set_eh_origin(origin));
            }
            stmts.push(assign_stmt("__tuzo_eh_flag", int_expr(1)));
            *s = AstStmt {
                kind: ast::AstStmtKind::Compound,
                line: s.line,
                col: s.col,
                data: AstStmtData::Compound(stmts),
                end_line: s.end_line,
                end_col: s.end_col,
            };
        }
        AstStmtData::Expr(e) => rewrite_expr(e, fx),
        AstStmtData::Decl(d) => rewrite_decl(d, fx),
        AstStmtData::Return(Some(e)) => rewrite_expr(e, fx),
        AstStmtData::If { cond, then, else_ } => {
            rewrite_expr(cond, fx);
            rewrite_stmt(then, zero_ret, fx);
            if let Some(el) = else_ {
                rewrite_stmt(el, zero_ret, fx);
            }
        }
        AstStmtData::While { cond, body } => {
            // Re-testing the flag before every re-entry is only necessary when
            // something inside the loop can ARM it (a may-throw call, `@throw`,
            // a guarded call chain, ...). For a pure loop (`while (i < 5) i++;`)
            // the guard is dead weight on every iteration, so consult the effect
            // table — the same test the `for (;;)` branch below already used.
            let cond_arms = fx.expr_may_arm(cond);
            let arms = cond_arms || fx.stmt_may_arm(body);
            let mut pre = Vec::new();
            if cond_arms {
                hoist_expr(cond, false, &mut pre, cond.line, cond.col, fx);
            }
            if pre.is_empty() {
                rewrite_expr(cond, fx);
                rewrite_stmt(body, zero_ret, fx);
                if arms {
                    let condition = cond_and_flag_clear((**cond).clone());
                    **cond = if cond_arms {
                        bool_binary(17, condition, flag_is(0))
                    } else {
                        condition
                    };
                }
            } else {
                let condition = std::mem::replace(cond, Box::new(flag_is(0)));
                let break_stmt = AstStmt {
                    kind: ast::AstStmtKind::Break,
                    data: AstStmtData::Return(None),
                    line: 0,
                    col: 0,
                    end_line: 0,
                    end_col: 0,
                };
                pre.push(AstStmt {
                    kind: ast::AstStmtKind::If,
                    data: AstStmtData::If {
                        cond: Box::new(bool_binary(12, boolean_value(*condition), int_expr(0))),
                        then: Box::new(break_stmt.clone()),
                        else_: None,
                    },
                    ..break_stmt
                });
                let original_body = std::mem::replace(
                    body,
                    Box::new(AstStmt {
                        kind: ast::AstStmtKind::Compound,
                        data: AstStmtData::Compound(Vec::new()),
                        line: 0,
                        col: 0,
                        end_line: 0,
                        end_col: 0,
                    }),
                );
                pre.push(*original_body);
                rewrite_stmts(&mut pre, zero_ret, fx);
                body.data = AstStmtData::Compound(pre);
            }
        }
        AstStmtData::Do { body, cond } => {
            let arms = fx.expr_may_arm(cond) || fx.stmt_may_arm(body);
            rewrite_stmt(body, zero_ret, fx);
            rewrite_expr(cond, fx);
            if arms {
                checked_loop_condition(cond, fx);
            }
        }
        AstStmtData::For {
            init,
            cond,
            incr,
            body,
        } => {
            // Every clause can arm the flag, so the guard is needed if ANY of
            // them may — including init (it runs before the first condition
            // evaluation) and incr (it runs right before the next one).
            let init_arms = init.as_ref().map_or(false, |i| fx.stmt_may_arm(i));
            let cond_arms = cond.as_ref().map_or(false, |c| fx.expr_may_arm(c));
            let incr_arms = incr.as_ref().map_or(false, |c| fx.expr_may_arm(c));
            let arms = init_arms || cond_arms || incr_arms || fx.stmt_may_arm(body);
            if let Some(init_s) = init.as_mut() {
                if init_arms {
                    match &mut init_s.data {
                        AstStmtData::Expr(e) => sequence_expr(e, false, fx),
                        AstStmtData::Decl(d) => {
                            let mut decl = d;
                            let mut preceding_arms = false;
                            while let AstDeclData::Variable { init, next, .. } = &mut decl.data {
                                if let Some(e) = init {
                                    let arms = fx.expr_may_arm(e);
                                    sequence_expr(e, true, fx);
                                    if preceding_arms && e.kind != ast::AstExprKind::CheckedSequence
                                    {
                                        let tail = expr_stmt(e.as_ref().clone());
                                        e.kind = ast::AstExprKind::CheckedSequence;
                                        e.data = AstExprData::StmtExpr(vec![tail]);
                                    }
                                    preceding_arms |= arms;
                                }
                                let Some(next) = next else { break };
                                decl = next;
                            }
                        }
                        _ => {}
                    }
                }
                rewrite_stmt(init_s, zero_ret, fx);
            }
            if let Some(c) = cond.as_mut() {
                rewrite_expr(c, fx);
                if arms {
                    checked_loop_condition(c, fx);
                }
            } else if arms {
                // `for (;;)` with a throwing body: with no condition at all the
                // loop would spin forever once the flag is armed.
                *cond = Some(Box::new(flag_is(0)));
            }
            if let Some(inc) = incr.as_mut() {
                rewrite_expr(inc, fx);
                if arms {
                    sequence_expr(inc, false, fx);
                }
            }
            rewrite_stmt(body, zero_ret, fx);
        }
        AstStmtData::Try {
            try_block,
            catches,
            finally_block,
        } => {
            let tb = try_block.as_mut();
            let cs = catches;
            let fb: Option<&mut AstStmt> = finally_block.as_deref_mut();
            let line = s.line;
            let col = s.col;
            *s = rewrite_try(tb, cs, fb, zero_ret, fx, line, col);
        }
        AstStmtData::Compound(inner) => rewrite_stmts(inner, zero_ret, fx),
        AstStmtData::Synchronized { body, .. }
        | AstStmtData::Autoreleasepool(body)
        | AstStmtData::NoArc(body) => {
            rewrite_stmt(body, zero_ret, fx);
        }
        AstStmtData::Switch { expr, body } => {
            rewrite_expr(expr, fx);
            rewrite_stmt(body, zero_ret, fx);
        }
        AstStmtData::Case { value, body } => {
            rewrite_expr(value, fx);
            rewrite_stmt(body, zero_ret, fx);
        }
        AstStmtData::Default(body) => rewrite_stmt(body, zero_ret, fx),
        AstStmtData::Attributed { statement, .. } => {
            if let Some(inner) = statement {
                rewrite_stmt(inner, zero_ret, fx);
            }
        }
        // Try/Catch/Finally are handled by rewrite_try below; other leaf
        // statements (Break, Continue, Goto, Label, Asm, bare Return) have
        // no call sites.
        _ => {}
    }
}

/// Rewrite `@try B C* F?` into guard/catch form.
///
///   {
///     <B rewritten: throwing call sites arm the flag; following statements
///      are guarded so control falls through to the end of the block>
///     <catch arms in order>
///     <finally>
///   }
///
/// The flag is provably clear on try entry (propagation returns immediately;
/// a catch takes the flag), so the try body needs no entry check.
/// Wrap a catch parameter declaration: `T name = (T)__tuzo_eh_val;`.
fn catch_param_decl(
    param_type: &str,
    param_name: &str,
    init: AstExpr,
    line: usize,
    col: usize,
) -> AstStmt {
    let vt = type_from_c_spelling(param_type);
    AstStmt {
        kind: ast::AstStmtKind::Decl,
        line,
        col,
        data: AstStmtData::Decl(AstDecl {
            kind: ast::AstDeclKind::Variable,
            name: Some(param_name.into()),
            line,
            col,
            data: AstDeclData::Variable {
                name_span: None,
                var_type: Some(Box::new(vt)),
                init: Some(Box::new(init)),
                is_static: false,
                is_extern: false,
                is_const: false,
                is_block_qual: false,
                is_weak: false,
                is_constexpr: false,
                next: None,
            },
            // A lowered catch parameter retains parameter unused semantics.
            attributes: vec!["unused".into()],
            std_attributes: Vec::new(),
            end_line: 0,
            end_col: 0,
        }),
        end_line: 0,
        end_col: 0,
    }
}

/// Parse a minimal C type spelling back into an AstType (catch params are
/// `id`, `Class *`-style named pointers, or scalars).
fn type_from_c_spelling(s: &str) -> AstType {
    let s = s.trim();
    if s == "id" {
        return AstType::new(TypePrim::Id);
    }
    let mut ty = AstType::new(TypePrim::Named);
    if let Some(pointee) = s.strip_suffix('*') {
        ty.name = Some(pointee.trim().to_string());
        let mut pointer = AstType::new(TypePrim::Named);
        pointer.is_pointer = true;
        pointer.subtype = Some(Box::new(ty));
        pointer
    } else {
        ty.name = Some(s.to_string());
        ty
    }
}

fn rewrite_try(
    try_block: &mut AstStmt,
    catches: &mut Vec<AstStmt>,
    finally_block: Option<&mut AstStmt>,
    zero_ret: &AstStmt,
    fx: &EffectTable,
    line: usize,
    col: usize,
) -> AstStmt {
    //   {
    //       int __tuzo_eh_saved_N = __tuzo_eh_flag;   /* hand in-flight state back on exit */
    //       __tuzo_eh_flag = 0;
    //       [int __tuzo_eh_done_N = 0;]               /* only when there are catches */
    //       <try body: throwing call sites arm the flag, the tail is guarded>
    //       if (__tuzo_eh_flag == 1 && __tuzo_eh_done_N == 0) {
    //           if (__tuzo_eh_isa((NPObject *)__tuzo_eh_val, &TUZO_CLASS_$_T)) {  /* typed only */
    //               __tuzo_eh_done_N = 1;
    //               __tuzo_eh_flag = 0;
    //               T *e = (T *)__tuzo_eh_val;
    //               <body>
    //           }
    //       }
    //       <finally>
    //       __tuzo_eh_flag = __tuzo_eh_saved_N || __tuzo_eh_flag;
    //   }
    //
    // Entry save/clear: the body must not see an exception that was already in
    // flight when the @try was entered (e.g. a @try inside a @finally).
    // Exit restore: an unhandled flag stays visible to the enclosing guard tail
    // and therefore propagates to the caller.
    //
    // `__tuzo_eh_done_N` is the objc_end_catch latch — once an arm has handled
    // the exception its siblings must not, so an exception thrown *by* an arm
    // body (rethrow, case 04) leaves the @try instead of re-entering a sibling.
    let seq = next_seq();
    let saved = format!("__tuzo_eh_saved_{}", seq);
    let done = format!("__tuzo_eh_done_{}", seq);

    let mut out: Vec<AstStmt> = Vec::new();
    out.push(var_decl(
        &saved,
        AstType::new(TypePrim::Int),
        Some(varref("__tuzo_eh_flag")),
        line,
        col,
    ));
    out.push(assign_stmt("__tuzo_eh_flag", int_expr(0)));
    if !catches.is_empty() {
        out.push(var_decl(
            &done,
            AstType::new(TypePrim::Int),
            Some(int_expr(0)),
            line,
            col,
        ));
    }
    // Catch arms are built into their own list first: the same statements are
    // needed both at the tail (the normal path) and spliced in front of every
    // `return` in the try body.
    let mut catch_checks: Vec<AstStmt> = Vec::new();

    // Try body: rewrite; also guard trailing statements after any flag-arming
    // statement (rewrite_stmts handles statement lists; if the body is a
    // single non-compound statement there is no tail to guard).
    // Remember where it landed: the finally pass below splices into it.
    let try_body_idx = out.len();
    if let AstStmtData::Compound(inner) = &mut try_block.data {
        rewrite_stmts(inner, zero_ret, fx);
        out.push(AstStmt {
            kind: ast::AstStmtKind::Compound,
            line: try_block.line,
            col: try_block.col,
            data: AstStmtData::Compound(std::mem::take(inner)),
            end_line: try_block.end_line,
            end_col: try_block.end_col,
        });
    } else {
        rewrite_stmt(try_block, zero_ret, fx);
        out.push(try_block.clone());
    }

    // Catch arms. Each becomes:
    //   if (__tuzo_eh_flag == 1 && __tuzo_eh_done_N == 0) {
    //       [if (__tuzo_eh_isa((NPObject *)val, &class)) {]   /* typed catch only */
    //       __tuzo_eh_done_N = 1;
    //       __tuzo_eh_flag = 0;
    //       <param decl if used>
    //       <body rewritten>
    //       [}]
    //   }
    // A failed isa test leaves flag and `done` untouched, so the next arm — or,
    // when nothing matches, the enclosing guard tail — still sees the
    // exception.
    for c in catches.iter_mut() {
        if let AstStmtData::Catch { param, body } = &mut c.data {
            let param_type = param
                .par_type
                .as_ref()
                .map(|pt| cst_type_to_c_str(pt))
                .unwrap_or_else(|| "id".into());
            let param_name = param.name.clone().unwrap_or_else(|| "exc".into());
            let is_id_catch = param_type == "id" || param_type.contains("NPObject");

            let mut arm: Vec<AstStmt> = vec![
                assign_stmt(&done, int_expr(1)),
                assign_stmt("__tuzo_eh_flag", int_expr(0)),
            ];
            let cast = AstExpr {
                kind: ast::AstExprKind::Cast,
                expr_type: None,
                line,
                col,
                data: AstExprData::Cast {
                    target_type: type_from_c_spelling(&param_type),
                    expr: Box::new(varref("__tuzo_eh_val")),
                },
                end_line: 0,
                end_col: 0,
            };
            arm.push(catch_param_decl(&param_type, &param_name, cast, line, col));
            rewrite_stmt(body, zero_ret, fx);
            arm.push((**body).clone());

            let mut handled = AstStmt {
                kind: ast::AstStmtKind::Compound,
                line,
                col,
                data: AstStmtData::Compound(arm),
                end_line: 0,
                end_col: 0,
            };
            if !is_id_catch {
                handled = AstStmt {
                    kind: ast::AstStmtKind::If,
                    line,
                    col,
                    data: AstStmtData::If {
                        cond: Box::new(isa_test_expr(&param_type, line, col)),
                        then: Box::new(handled),
                        else_: None,
                    },
                    end_line: 0,
                    end_col: 0,
                };
            }

            catch_checks.push(AstStmt {
                kind: ast::AstStmtKind::If,
                line,
                col,
                data: AstStmtData::If {
                    cond: Box::new(AstExpr {
                        kind: ast::AstExprKind::Binary,
                        expr_type: None,
                        line,
                        col,
                        data: AstExprData::Binary {
                            op: 17, // &&
                            left: Box::new(AstExpr {
                                kind: ast::AstExprKind::Binary,
                                expr_type: None,
                                line,
                                col,
                                data: AstExprData::Binary {
                                    op: 12, // ==
                                    left: Box::new(varref("__tuzo_eh_flag")),
                                    right: Box::new(int_expr(1)),
                                },
                                end_line: 0,
                                end_col: 0,
                            }),
                            right: Box::new(AstExpr {
                                kind: ast::AstExprKind::Binary,
                                expr_type: None,
                                line,
                                col,
                                data: AstExprData::Binary {
                                    op: 12, // ==
                                    left: Box::new(varref(&done)),
                                    right: Box::new(int_expr(0)),
                                },
                                end_line: 0,
                                end_col: 0,
                            }),
                        },
                        end_line: 0,
                        end_col: 0,
                    }),
                    then: Box::new(handled),
                    else_: None,
                },
                end_line: 0,
                end_col: 0,
            });
        }
    }

    // Route the try body's `return`s through the checks just built. A `return`
    // inside `@try { … }` used to jump straight out of the function with the
    // flag still armed, making every catch arm below it dead code (the
    // exception then escaped as if there were no `@try`). See
    // `splice_catch_check_before_returns`.
    if !catch_checks.is_empty() {
        if let Some(tb) = out.get_mut(try_body_idx) {
            splice_catch_check_before_returns(tb, &catch_checks, &done, seq, line, col);
        }
        out.extend(catch_checks);
    }

    // Finally: runs with the flag isolated from an exception already in flight
    // (ObjC completes the @finally and only then resumes unwinding), so the
    // body's own guards do not skip its remaining statements. A flag raised
    // *inside* the finally is OR-ed back, so that exception propagates too.
    if let Some(f) = finally_block {
        rewrite_stmt(f, zero_ret, fx);
        if fx.task_cancellation {
            let leave = expr_stmt(func_call("__tuzo_task_leave_cancel_cleanup", vec![]));
            let deferred = AstStmt {
                kind: ast::AstStmtKind::Defer,
                data: AstStmtData::Defer(Box::new(leave.clone())),
                ..leave
            };
            let body = AstStmt {
                kind: ast::AstStmtKind::Compound,
                data: AstStmtData::Compound(vec![
                    expr_stmt(func_call("__tuzo_task_cleanup_body", vec![])),
                    f.clone(),
                ]),
                ..f.clone()
            };
            f.kind = ast::AstStmtKind::Compound;
            f.data = AstStmtData::Compound(vec![
                expr_stmt(func_call("__tuzo_task_enter_cancel_cleanup", vec![])),
                deferred,
                isolated_block(body, line, col, true),
            ]);
        }
        // A `@finally` must also run when the try body leaves through `return`
        // (ObjC semantics). The body is emitted as plain statements above, so a
        // `return` inside it would jump straight past the finally block. Splice
        // a copy of the finally body immediately before every `return` in the
        // try body. Nesting works out because an outer @try splices into the
        // already-spliced inner sequence: its copy lands directly in front of
        // the `return`, i.e. AFTER the inner copy — which is the required order
        // (inner finally first, then outer finally).
        // Catch checks copied into the try body are already visited here.
        for body_or_check in &mut out[try_body_idx..] {
            splice_finally_before_exits(body_or_check, f, fx.task_cancellation.then_some(fx));
        }
        out.push(if fx.task_cancellation {
            f.clone()
        } else {
            isolated_block(f.clone(), line, col, false)
        });
    }

    // Hand the in-flight state back (an unhandled flag must keep propagating).
    out.push(assign_stmt(
        "__tuzo_eh_flag",
        logical_or(varref(&saved), varref("__tuzo_eh_flag")),
    ));

    AstStmt {
        kind: ast::AstStmtKind::Compound,
        line,
        col,
        data: AstStmtData::Compound(out),
        end_line: 0,
        end_col: 0,
    }
}

/// Build the replacement block for a `return <e>;` that sits inside a `@try`
/// body with catch arms:
///
/// ```c
/// { __auto_type __tuzo_eh_ret_N = <e>;   /* evaluating may arm the flag */
///   <catch-check copy>                   /* runs the matching arm */
///   if (__tuzo_eh_done_N != 1) return __tuzo_eh_ret_N; }
/// ```
///
/// Three cases, all decided by the arm latch `__tuzo_eh_done_N` (an arm sets it
/// as its first statement):
///   * no exception      → `done` stays 0 → the value is returned, as before;
///   * an arm handled it → `done` is 1 → the `return` is ABANDONED, which is
///     ObjC: the catch continued after the `@try` instead of returning the
///     thrower's zero value;
///   * nothing matched   → `done` stays 0 and the flag stays armed → the value
///     is returned and the exception keeps propagating to the caller.
fn catch_check_return_block(
    e: &AstExpr,
    checks: &[AstStmt],
    done: &str,
    seq: usize,
    line: usize,
    col: usize,
) -> AstStmt {
    let ret_name = format!("__tuzo_eh_ret_{}", seq);
    let mut body: Vec<AstStmt> = Vec::with_capacity(checks.len() + 2);
    body.push(var_decl(&ret_name, auto_type(), Some(e.clone()), line, col));
    for c in checks {
        body.push(c.clone());
    }
    body.push(AstStmt {
        kind: ast::AstStmtKind::If,
        line,
        col,
        data: AstStmtData::If {
            cond: Box::new(AstExpr {
                kind: ast::AstExprKind::Binary,
                expr_type: None,
                line,
                col,
                data: AstExprData::Binary {
                    op: 13, // !=
                    left: Box::new(varref(done)),
                    right: Box::new(int_expr(1)),
                },
                end_line: 0,
                end_col: 0,
            }),
            then: Box::new(AstStmt {
                kind: ast::AstStmtKind::Return,
                line,
                col,
                data: AstStmtData::Return(Some(Box::new(varref(&ret_name)))),
                end_line: 0,
                end_col: 0,
            }),
            else_: None,
        },
        end_line: 0,
        end_col: 0,
    });
    AstStmt {
        kind: ast::AstStmtKind::Compound,
        line,
        col,
        data: AstStmtData::Compound(body),
        end_line: 0,
        end_col: 0,
    }
}

/// Route every `return` inside a `@try` body through the catch checks.
///
/// WHY: the checked backend turns a `@throw` into "arm the flag, return a zero
/// value" — the thrower RETURNS and the caller's guard tail notices. A `return`
/// in the try body therefore left the function immediately, with the flag still
/// armed: the catch arms emitted *after* the body were dead code, and the
/// exception escaped as if the `@try` had never been written (uncaught →
/// `tuzo_eh_uncaught()`). The `@finally` splice below already handled the
/// finally half of this; this handles the catch half.
///
/// Traversal mirrors [`splice_finally_before_exits`], including the descent into
/// a nested `@try`: the inner block routed its own returns first, so the outer
/// check lands in front of them and nesting stays inner → outer.
fn splice_catch_check_before_returns(
    s: &mut AstStmt,
    checks: &[AstStmt],
    done: &str,
    seq: usize,
    line: usize,
    col: usize,
) {
    match &mut s.data {
        AstStmtData::Compound(v) => {
            let mut rewritten: Vec<AstStmt> = Vec::with_capacity(v.len());
            for mut st in std::mem::take(v) {
                if let AstStmtData::Return(Some(e)) = &st.data {
                    let value = (**e).clone();
                    rewritten.push(catch_check_return_block(
                        &value, checks, done, seq, line, col,
                    ));
                } else {
                    splice_catch_check_before_returns(&mut st, checks, done, seq, line, col);
                    rewritten.push(st);
                }
            }
            *v = rewritten;
        }
        AstStmtData::If { then, else_, .. } => {
            splice_catch_check_before_returns(then, checks, done, seq, line, col);
            if let Some(e) = else_ {
                splice_catch_check_before_returns(e, checks, done, seq, line, col);
            }
        }
        AstStmtData::While { body, .. }
        | AstStmtData::Do { body, .. }
        | AstStmtData::For { body, .. }
        | AstStmtData::ForIn { body, .. } => {
            splice_catch_check_before_returns(body, checks, done, seq, line, col);
        }
        AstStmtData::Switch { body, .. }
        | AstStmtData::Case { body, .. }
        | AstStmtData::Default(body) => {
            splice_catch_check_before_returns(body, checks, done, seq, line, col);
        }
        AstStmtData::Synchronized { body, .. }
        | AstStmtData::Autoreleasepool(body)
        | AstStmtData::NoArc(body) => {
            splice_catch_check_before_returns(body, checks, done, seq, line, col);
        }
        AstStmtData::Try {
            try_block,
            catches,
            finally_block,
        } => {
            splice_catch_check_before_returns(try_block, checks, done, seq, line, col);
            for c in catches {
                splice_catch_check_before_returns(c, checks, done, seq, line, col);
            }
            if let Some(f) = finally_block {
                splice_catch_check_before_returns(f, checks, done, seq, line, col);
            }
        }
        AstStmtData::Catch { body, .. } => {
            splice_catch_check_before_returns(body, checks, done, seq, line, col);
        }
        AstStmtData::Finally(b) => {
            splice_catch_check_before_returns(b, checks, done, seq, line, col);
        }
        AstStmtData::Attributed { statement, .. } => {
            if let Some(inner) = statement {
                splice_catch_check_before_returns(inner, checks, done, seq, line, col);
            }
        }
        _ => {}
    }
}

/// Insert a copy of `fin` immediately before every `return` in `s`.
///
/// Used to give `@finally` its ObjC meaning on the early-return path: the
/// try body is a plain statement list by the time this runs, so without the
/// splice a `return` inside the try would skip the finally entirely. The copy
/// is placed directly in front of the `return`, so when nested @try blocks
/// splice in turn the innermost finally stays closest to the `return` and the
/// order is inner → outer, which is what ObjC specifies.
fn splice_finally_before_exits(s: &mut AstStmt, fin: &AstStmt, task_fx: Option<&EffectTable>) {
    splice_finally(s, (fin, task_fx), false, false);
}

fn splice_finally_expr(
    e: &mut AstExpr,
    fin: (&AstStmt, Option<&EffectTable>),
    local_break: bool,
    local_continue: bool,
) {
    let mut visit = |child: &mut AstExpr| splice_finally_expr(child, fin, local_break, local_continue);
    match &mut e.data {
        AstExprData::Await { inner, cancel_exit } => {
            visit(inner);
            if let Some(exit) = cancel_exit {
                splice_finally(exit, fin, local_break, local_continue);
            }
        }
        AstExprData::StmtExpr(stmts) => {
            for s in stmts {
                splice_finally(s, fin, local_break, local_continue);
            }
        }
        AstExprData::MsgSend { receiver, args, .. } => {
            visit(receiver);
            args.iter_mut().for_each(visit);
        }
        AstExprData::FuncCall { callee, args, .. } => {
            if let Some(callee) = callee { visit(callee); }
            args.iter_mut().for_each(visit);
        }
        AstExprData::Assign { target: left, value: right }
        | AstExprData::Subscript { object: left, key: right }
        | AstExprData::Binary { left, right, .. } => {
            visit(left);
            visit(right);
        }
        AstExprData::Ternary { cond, then, else_ } => {
            visit(cond);
            visit(then);
            visit(else_);
        }
        AstExprData::Paren(inner)
        | AstExprData::Boxed(inner)
        | AstExprData::Cast { expr: inner, .. }
        | AstExprData::Unary { operand: inner, .. }
        | AstExprData::DesignatedInit { expr: inner, .. }
        | AstExprData::IvarRef { obj: inner, .. }
        | AstExprData::PropRef { obj: inner, .. } => visit(inner),
        AstExprData::ArrayLit(items) | AstExprData::InitList(items) | AstExprData::Comma(items) => {
            items.iter_mut().for_each(visit);
        }
        AstExprData::DictLit { keys, values } => keys.iter_mut().chain(values).for_each(visit),
        AstExprData::Generic { assocs, .. } => {
            for assoc in assocs { visit(&mut assoc.expr); }
        }
        _ => {}
    }
}

fn splice_finally(
    s: &mut AstStmt,
    fin: (&AstStmt, Option<&EffectTable>),
    local_break: bool,
    local_continue: bool,
) {
    use ast::AstStmtKind;

    let visit = |e: &mut AstExpr| splice_finally_expr(e, fin, local_break, local_continue);
    match &mut s.data {
        AstStmtData::Decl(d) => {
            let mut decl = d;
            while let AstDeclData::Variable { init, next, .. } = &mut decl.data {
                if let Some(init) = init { visit(init); }
                let Some(next) = next.as_deref_mut() else { break };
                decl = next;
            }
        }
        AstStmtData::Expr(expr) => visit(expr),
        AstStmtData::Return(Some(expr)) | AstStmtData::Throw(Some(expr)) => visit(expr),
        AstStmtData::If { cond, .. }
        | AstStmtData::While { cond, .. }
        | AstStmtData::Do { cond, .. } => visit(cond),
        AstStmtData::For { init, cond, incr, .. } => {
            if let Some(init) = init { splice_finally(init, fin, true, true); }
            for expr in cond.iter_mut().chain(incr) {
                splice_finally_expr(expr, fin, true, true);
            }
        }
        AstStmtData::ForIn { var, collection, .. } => {
            visit(var);
            visit(collection);
        }
        AstStmtData::Switch { expr, .. } | AstStmtData::SwitchPat { expr, .. } => visit(expr),
        AstStmtData::Synchronized { lock, .. } => visit(lock),
        AstStmtData::Asm { inputs, outputs, .. } => {
            for operand in inputs.iter_mut().chain(outputs) { visit(&mut operand.expr); }
        }
        _ => {}
    }

    let exits = match s.kind {
        AstStmtKind::Return => true,
        AstStmtKind::Break => !local_break,
        AstStmtKind::Continue => !local_continue,
        _ => false,
    };
    if exits {
        let mut exit = s.clone();
        let mut body = Vec::new();
        if s.kind == AstStmtKind::Return {
            if let (Some(fx), AstStmtData::Return(value)) = (fin.1, &mut exit.data) {
                if let Some(expr) = value.take() {
                    if is_void_expr(&expr, fx) {
                        body.push(expr_stmt(*expr));
                    } else {
                        let name = format!("__tuzo_eh_ret_{}", next_seq());
                        body.push(var_decl(&name, auto_type(), Some(*expr), s.line, s.col));
                        *value = Some(Box::new(varref(&name)));
                    }
                }
            }
        }
        body.push(fin.0.clone());
        body.push(exit);
        s.kind = AstStmtKind::Compound;
        s.data = AstStmtData::Compound(body);
        return;
    }

    match &mut s.data {
        AstStmtData::Compound(v) => {
            let mut rewritten: Vec<AstStmt> = Vec::with_capacity(v.len() + 1);
            for mut st in std::mem::take(v) {
                // Clang CGCleanup.cpp::EmitBranchThroughCleanup skips cleanup when the destination stays inside its scope.
                let exits = match st.kind {
                    AstStmtKind::Return => true,
                    AstStmtKind::Break => !local_break,
                    AstStmtKind::Continue => !local_continue,
                    _ => false,
                };
                if exits && fin.1.is_none() {
                    if let AstStmtData::Return(Some(expr)) = &mut st.data {
                        visit(expr);
                    }
                    rewritten.push(fin.0.clone());
                } else {
                    splice_finally(&mut st, fin, local_break, local_continue);
                }
                rewritten.push(st);
            }
            *v = rewritten;
        }
        AstStmtData::If { then, else_, .. } => {
            splice_finally(then, fin, local_break, local_continue);
            if let Some(e) = else_ {
                splice_finally(e, fin, local_break, local_continue);
            }
        }
        AstStmtData::While { body, .. }
        | AstStmtData::Do { body, .. }
        | AstStmtData::For { body, .. }
        | AstStmtData::ForIn { body, .. } => splice_finally(body, fin, true, true),
        AstStmtData::Switch { body, .. } => splice_finally(body, fin, true, local_continue),
        AstStmtData::SwitchPat { arms, default_body, .. } => {
            for arm in arms {
                if let Some(guard) = &mut arm.guard { visit(guard); }
                splice_finally(&mut arm.body, fin, true, local_continue);
            }
            if let Some(body) = default_body {
                splice_finally(body, fin, true, local_continue);
            }
        }
        AstStmtData::Case { body, .. }
        | AstStmtData::Default(body)
        | AstStmtData::Synchronized { body, .. }
        | AstStmtData::Autoreleasepool(body)
        | AstStmtData::NoArc(body)
        | AstStmtData::Catch { body, .. }
        | AstStmtData::Finally(body) => splice_finally(body, fin, local_break, local_continue),
        AstStmtData::Try {
            try_block,
            catches,
            finally_block,
        } => {
            splice_finally(try_block, fin, local_break, local_continue);
            for c in catches {
                splice_finally(c, fin, local_break, local_continue);
            }
            if let Some(f) = finally_block {
                splice_finally(f, fin, local_break, local_continue);
            }
        }
        AstStmtData::Attributed { statement, .. } => {
            if let Some(inner) = statement {
                splice_finally(inner, fin, local_break, local_continue);
            }
        }
        _ => {}
    }
}

/// Run a statement with the exception flag isolated from an exception that is
/// already in flight, handing it back afterwards:
fn isolated_block(s: AstStmt, line: usize, col: usize, preserve_value: bool) -> AstStmt {
    let saved = format!("__tuzo_eh_saved_{}", next_seq());
    let saved_origin = format!("{saved}_origin");
    let mut stmts = vec![var_decl(
        &saved,
        AstType::new(TypePrim::Int),
        Some(varref("__tuzo_eh_flag")),
        line,
        col,
    )];
    let exception = format!("{saved}_value");
    if preserve_value {
        let value = AstExpr {
            kind: ast::AstExprKind::Ternary,
            expr_type: Some(Box::new(npobject_ptr_type())),
            line: 0,
            col: 0,
            data: AstExprData::Ternary {
                cond: Box::new(varref(&saved)),
                then: Box::new(varref("__tuzo_eh_val")),
                else_: Box::new(int_expr(0)),
            },
            end_line: 0,
            end_col: 0,
        };
        stmts.push(save_eh_origin(&saved_origin, line, col));
        stmts.push(set_eh_origin(int_expr(0)));
        stmts.push(var_decl(&exception, npobject_ptr_type(), Some(value), line, col));
    }
    stmts.push(assign_stmt("__tuzo_eh_flag", int_expr(0)));
    stmts.push(s);
    if preserve_value {
        stmts.push(expr_stmt(func_call("__tuzo_task_record_cancel_cleanup_exception", vec![])));
        stmts.push(guard_stmt(assign_stmt("__tuzo_eh_val", varref(&exception))));
        stmts.push(guard_stmt(set_eh_origin(varref(&saved_origin))));
    }
    stmts.push(assign_stmt(
        "__tuzo_eh_flag",
        logical_or(varref(&saved), varref("__tuzo_eh_flag")),
    ));
    AstStmt {
        kind: ast::AstStmtKind::Compound,
        line,
        col,
        data: AstStmtData::Compound(stmts),
        end_line: 0,
        end_col: 0,
    }
}

/// isa test for a typed catch, used as the arm's condition:
///   __tuzo_eh_isa((NPObject *)__tuzo_eh_val, &TUZO_CLASS_$_<Flat>)
/// 1 = match, 0 = mismatch (runtime.c). A mismatch is a plain false condition:
/// flag and the arm's `done` latch stay untouched, so the next arm — or the
/// enclosing guard tail — keeps seeing the exception.
fn isa_test_expr(param_type: &str, line: usize, col: usize) -> AstExpr {
    let flat = param_type.trim_end_matches(" *").replace("::", "__");
    func_call(
        "__tuzo_eh_isa",
        vec![
            AstExpr {
                kind: ast::AstExprKind::Cast,
                expr_type: None,
                line,
                col,
                data: AstExprData::Cast {
                    target_type: npobject_ptr_type(),
                    expr: Box::new(varref("__tuzo_eh_val")),
                },
                end_line: 0,
                end_col: 0,
            },
            // &TUZO_CLASS_$_<Flat> — codegen emits the weak class metadata
            // definition (and extern decl) in every TU, so this resolves at link
            // time even for header-only imported classes.
            AstExpr {
                kind: ast::AstExprKind::VarRef,
                expr_type: None,
                line,
                col,
                data: AstExprData::VarRef {
                    sym: None,
                    name: format!("&TUZO_CLASS_$_{}", flat),
                },
                end_line: 0,
                end_col: 0,
            },
        ],
    )
}

/// Recurse into an expression: block literal bodies get the same statement-list
/// rewrite as function bodies (differential case 06 — a `@throw` inside a
/// block arms the flag; the invoke returns normally and the caller's guard
/// tail interrupts). No function-tail `return zero` is added inside the block:
/// the flag must stay armed across the invoke boundary, and the block's own
/// return type is not ours to return from.
fn rewrite_expr(e: &mut AstExpr, fx: &EffectTable) {
    match &mut e.data {
        AstExprData::MsgSend { receiver, args, .. } => {
            rewrite_expr(receiver, fx);
            for arg in args {
                rewrite_expr(arg, fx);
            }
        }
        AstExprData::FuncCall { callee, args, .. } => {
            if let Some(callee) = callee {
                rewrite_expr(callee, fx);
            }
            for arg in args {
                rewrite_expr(arg, fx);
            }
        }
        AstExprData::Assign { target, value }
        | AstExprData::Binary {
            left: target,
            right: value,
            ..
        } => {
            rewrite_expr(target, fx);
            rewrite_expr(value, fx);
        }
        AstExprData::Paren(inner)
        | AstExprData::Cast { expr: inner, .. }
        | AstExprData::Await { inner, .. }
        | AstExprData::Unary { operand: inner, .. } => rewrite_expr(inner, fx),
        AstExprData::Ternary { cond, then, else_ } => {
            rewrite_expr(cond, fx);
            rewrite_expr(then, fx);
            rewrite_expr(else_, fx);
        }
        _ => {}
    }
    if let AstExprData::Block {
        return_type,
        body: Some(b),
        is_async,
        ..
    } = &mut e.data
    {
        if let AstStmtData::Compound(stmts) = &mut b.data {
            let rt = return_type
                .as_ref()
                .map(|t| t.as_ref().clone())
                .unwrap_or_else(|| AstType::new(TypePrim::Id));
            let zero = return_zero(&rt);
            let previous_async = fx.in_async_body.replace(*is_async);
            let previous_defer = fx.in_source_defer.replace(false);
            rewrite_stmts(stmts, &zero, fx);
            fx.in_source_defer.set(previous_defer);
            fx.in_async_body.set(previous_async);
            // A guarded tail can hop over a value `return` (flag armed → the
            // guard falls through its compound end). Function bodies answer
            // that with the `if_armed_ret` tail; a block literal body is its
            // own C function for clang, which makes a missing value on the
            // fallthrough path a hard error — micrit_rogue:
            //   "non-void block does not return a value in all control paths"
            // (errors are not suppressed by -w). Same flag-state semantics as
            // the comment above: with the flag armed no value is consumed —
            // the invoke returns normally and the caller's guard tail takes
            // over — so returning the zero value here is behavior-neutral.
            // Only appended for a DECLARED non-void return type (the
            // parser fills it from the block literal's own spelling).
            // Unconditional on purpose: clang's block analysis cannot prove
            // `__tuzo_eh_flag` only takes {0,1}, so a conditional arm leaves
            // a phantom fallthrough path. `return <zero>` is only reachable
            // when the guard arm (flag==0) did not already return, i.e. the
            // runtime flag is set — where the value is never consumed.
            let decl_non_void = return_type
                .as_ref()
                .map_or(false, |t| t.prim != TypePrim::Void || t.is_pointer);
            if decl_non_void && stmts.iter().any(|st| fx.stmt_may_arm(st)) {
                stmts.push(zero);
            }
        }
    }
}

/// Variable declarations with initializers: recurse so a block literal in the
/// init gets the same body rewrite as anywhere else (differential case 06 —
/// `ThrowerBlock b = ^{ @throw ... };` enters through a declaration).
fn rewrite_decl(d: &mut AstDecl, fx: &EffectTable) {
    if let AstDeclData::Variable {
        init: Some(e),
        next,
        ..
    } = &mut d.data
    {
        rewrite_expr(e, fx);
        if let Some(n) = next {
            rewrite_decl(n, fx);
        }
    }
}

/// Minimal C spelling of a CstType (catch param types only — pointer-to-
/// named, id, or scalar).
fn cst_type_to_c_str(t: &cst::CstType) -> String {
    use cst::TagKind as TK;
    let mut s = String::new();
    if t.is_const {
        s.push_str("const ");
    }
    match t.prim {
        TypePrim::Id => s.push_str("id"),
        TypePrim::Named | TypePrim::Param => {
            match t.tag {
                TK::Struct => s.push_str("struct "),
                TK::Union => s.push_str("union "),
                TK::Enum => s.push_str("enum "),
                TK::None => {}
            }
            s.push_str(t.name.as_deref().unwrap_or("id"));
        }
        TypePrim::Void => s.push_str("void"),
        TypePrim::Char => s.push_str("char"),
        TypePrim::Short => s.push_str("short"),
        TypePrim::Int => s.push_str("int"),
        TypePrim::Long => s.push_str("long"),
        TypePrim::LongLong => s.push_str("long long"),
        TypePrim::Float => s.push_str("float"),
        TypePrim::Double => s.push_str("double"),
        TypePrim::Bool => s.push_str("BOOL"),
        TypePrim::Signed => s.push_str("signed"),
        TypePrim::Unsigned => s.push_str("unsigned"),
        TypePrim::Class => s.push_str("Class"),
        TypePrim::Sel => s.push_str("SEL"),
        TypePrim::Instancetype => s.push_str("instancetype"),
    }
    if t.is_pointer {
        s.push_str(" *");
    }
    s
}

/// Does this statement subtree reference `name` as a VarRef? (dead-store
/// guard precedent: codegen's sjlj catch emission)
// ─── Regression tests (referendum #3 prerequisites) ──────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use ast::AstType;
    use cst::{CstParam, TypePrim};

    /// ③ A bare `SEL` (`TypePrim::Sel` with no name) is a *struct* in tuzo's
    /// runtime, so its tail guard must emit `(SEL){0}`, never `0`. Regression
    /// for json_editor's `static SEL cmdSel` — clang rejected the emitted
    /// `return 0;` ("returning 'int' from a function with incompatible result
    /// type 'SEL'").
    #[test]
    fn hoisted_message_temp_keeps_original_source_span() {
        let mut call = AstExpr {
            kind: ast::AstExprKind::MsgSend,
            expr_type: None,
            line: 17,
            col: 9,
            data: AstExprData::MsgSend {
                receiver: Box::new(varref("p")),
                method: None,
                vtable_index: -1,
                is_class_method: false,
                is_super: false,
                super_name: None,
                selector: "age".into(),
                args: Vec::new(),
            },
            end_line: 17,
            end_col: 17,
        };
        let mut pre = Vec::new();
        let effects = EffectTable {
            methods: Default::default(),
            functions: Default::default(),
            void_functions: Default::default(),
            tuir: false,
            task_cancellation: false,
            task_sources: None,
            in_async_body: std::cell::Cell::new(false),
            in_source_defer: std::cell::Cell::new(false),
        };
        hoist_expr(&mut call, false, &mut pre, 17, 9, &effects);
        assert_eq!(
            (call.line, call.col, call.end_line, call.end_col),
            (17, 9, 17, 17)
        );
        assert!(
            matches!(&call.data, AstExprData::VarRef { name, .. } if name.starts_with("__tuzo_eh_tmp_"))
        );
    }

    #[test]
    fn bare_sel_takes_compound_literal_zero() {
        assert!(
            aggregate_zero(&AstType::new(TypePrim::Sel)),
            "bare SEL must take (SEL){{0}} — its prim alone is decisive, no name required"
        );
    }

    #[test]
    fn named_types_take_compound_literal_but_scalars_do_not() {
        let mut sel_named = AstType::new(TypePrim::Sel);
        sel_named.name = Some("SEL".into());
        assert!(aggregate_zero(&sel_named), "named SEL still takes (T){{0}}");

        let mut range = AstType::new(TypePrim::Named);
        range.name = Some("NPRange".into());
        assert!(
            aggregate_zero(&range),
            "named non-pointer (typedef) takes (T){{0}}"
        );

        assert!(
            !aggregate_zero(&AstType::new(TypePrim::Int)),
            "int keeps return 0;"
        );
        assert!(
            !aggregate_zero(&AstType::new(TypePrim::Void)),
            "void keeps plain form"
        );

        let mut p = AstType::new(TypePrim::Sel);
        p.is_pointer = true;
        assert!(!aggregate_zero(&p), "pointer to SEL keeps 0");
    }

    /// ⑤ The checked desugar must produce ordinary control flow — no `@try`
    /// node may survive, because setjmp/longjmp is emitted *only* by the
    /// codegen `Try` arm (the sjlj backend). If a `Try` survived here, the
    /// checked path would silently depend on the hosted-only setjmp ABI.
    #[test]
    fn checked_desugar_leaves_no_try_node() {
        let throw = AstStmt {
            kind: ast::AstStmtKind::Throw,
            line: 0,
            col: 0,
            data: AstStmtData::Throw(Some(Box::new(int_expr(1)))),
            end_line: 0,
            end_col: 0,
        };
        let try_block = AstStmt {
            kind: ast::AstStmtKind::Compound,
            line: 0,
            col: 0,
            data: AstStmtData::Compound(vec![throw]),
            end_line: 0,
            end_col: 0,
        };
        let catch = AstStmt {
            kind: ast::AstStmtKind::Catch,
            line: 0,
            col: 0,
            data: AstStmtData::Catch {
                param: CstParam {
                    par_type: None,
                    name: Some("e".into()),
                    external_name: None,
                    is_register: false,
                    next: None,
                    attributes: Vec::new(),
                    std_attributes: Vec::new(),
                },
                body: Box::new(AstStmt {
                    kind: ast::AstStmtKind::Compound,
                    line: 0,
                    col: 0,
                    data: AstStmtData::Compound(vec![]),
                    end_line: 0,
                    end_col: 0,
                }),
            },
            end_line: 0,
            end_col: 0,
        };
        let finally = AstStmt {
            kind: ast::AstStmtKind::Finally,
            line: 0,
            col: 0,
            data: AstStmtData::Finally(Box::new(AstStmt {
                kind: ast::AstStmtKind::Compound,
                line: 0,
                col: 0,
                data: AstStmtData::Compound(vec![]),
                end_line: 0,
                end_col: 0,
            })),
            end_line: 0,
            end_col: 0,
        };
        let try_stmt = AstStmt {
            kind: ast::AstStmtKind::Try,
            line: 0,
            col: 0,
            data: AstStmtData::Try {
                try_block: Box::new(try_block),
                catches: vec![catch],
                finally_block: Some(Box::new(finally)),
            },
            end_line: 0,
            end_col: 0,
        };
        let body = AstStmt {
            kind: ast::AstStmtKind::Compound,
            line: 0,
            col: 0,
            data: AstStmtData::Compound(vec![try_stmt]),
            end_line: 0,
            end_col: 0,
        };
        let func = AstDecl {
            kind: ast::AstDeclKind::Function,
            name: Some("probe".into()),
            line: 1,
            col: 1,
            data: AstDeclData::Function {
                param_array_bounds: Vec::new(),
                is_inline: false,
                is_extern: false,
                func_sym: None,
                return_type: Some(Box::new(AstType::new(TypePrim::Int))),
                params: None,
                body: Some(Box::new(body)),
                has_variadic: false,
                typed_variadic: None,
                is_static: false,
                name_line: 0,
                name_col: 0,
                throws: None,
                async_marker: false,
            },
            attributes: Vec::new(),
            std_attributes: Vec::new(),
            end_line: 0,
            end_col: 0,
        };
        let mut unit = AstUnit {
            decls: vec![func],
            filename: "probe.tuzo".into(),
            unit_id: None,
            unit_packages: Default::default(),
            namespaces: Vec::new(),
            usings: Vec::new(),
        };
        desugar_unit(&mut unit);

        assert!(
            !unit_has_try(&unit),
            "checked desugar must rewrite every @try away (else codegen's setjmp arm runs)"
        );
        assert!(
            unit_uses_eh_flag(&unit),
            "checked desugar must arm the __tuzo_eh_flag protocol"
        );
    }

    fn unit_has_try(unit: &AstUnit) -> bool {
        fn stmt_has_try(s: &AstStmt) -> bool {
            match &s.data {
                AstStmtData::Try { .. } => true,
                AstStmtData::Compound(v) => v.iter().any(stmt_has_try),
                AstStmtData::If { then, else_, .. } => {
                    stmt_has_try(then) || else_.as_ref().map_or(false, |e| stmt_has_try(e))
                }
                _ => false,
            }
        }
        unit.decls.iter().any(|d| match &d.data {
            AstDeclData::Function { body, .. } | AstDeclData::Method { body, .. } => {
                body.as_ref().map_or(false, |b| stmt_has_try(b))
            }
            _ => false,
        })
    }

    fn unit_uses_eh_flag(unit: &AstUnit) -> bool {
        // Recursive: the guard condition desugar emits is
        // `__tuzo_eh_flag == 1 && __tuzo_eh_done_N == 0` — a Binary, not a bare
        // VarRef. A top-level-only match silently read every real guard as
        // "no flag" (this test's own bug, not the product's).
        fn expr_uses(e: &AstExpr) -> bool {
            if matches!(&e.data, AstExprData::VarRef { name, .. } if name == "__tuzo_eh_flag") {
                return true;
            }
            EffectTable::effect_children(e).into_iter().any(expr_uses)
        }
        fn stmt_uses(s: &AstStmt) -> bool {
            match &s.data {
                AstStmtData::If { cond, then, else_ } => {
                    expr_uses(cond)
                        || stmt_uses(then)
                        || else_.as_ref().map_or(false, |e| stmt_uses(e))
                }
                AstStmtData::Compound(v) => v.iter().any(stmt_uses),
                AstStmtData::While { cond, body } | AstStmtData::Do { cond, body } => {
                    expr_uses(cond) || stmt_uses(body)
                }
                AstStmtData::For {
                    init,
                    cond,
                    incr,
                    body,
                } => {
                    init.as_ref().map_or(false, |i| stmt_uses(i))
                        || cond.as_ref().map_or(false, |c| expr_uses(c))
                        || incr.as_ref().map_or(false, |c| expr_uses(c))
                        || stmt_uses(body)
                }
                AstStmtData::Try {
                    try_block,
                    catches,
                    finally_block,
                } => {
                    stmt_uses(try_block)
                        || catches.iter().any(stmt_uses)
                        || finally_block.as_ref().map_or(false, |f| stmt_uses(f))
                }
                AstStmtData::Catch { body, .. } => stmt_uses(body),
                AstStmtData::Finally(b) => stmt_uses(b),
                AstStmtData::Synchronized { body, .. }
                | AstStmtData::Autoreleasepool(body)
                | AstStmtData::NoArc(body) => stmt_uses(body),
                AstStmtData::Switch { expr, body } => expr_uses(expr) || stmt_uses(body),
                AstStmtData::Case { value, body } => expr_uses(value) || stmt_uses(body),
                AstStmtData::Default(body) => stmt_uses(body),
                AstStmtData::Expr(e) => expr_uses(e),
                AstStmtData::Return(Some(e)) | AstStmtData::Throw(Some(e)) => expr_uses(e),
                _ => false,
            }
        }
        unit.decls.iter().any(|d| match &d.data {
            AstDeclData::Function { body, .. } | AstDeclData::Method { body, .. } => {
                body.as_ref().map_or(false, |b| stmt_uses(b))
            }
            _ => false,
        })
    }

    /// Guard density: a loop whose body cannot arm the flag must NOT get its
    /// condition wrapped in `(flag == 0) && ...`. The `for (;;)` branch always
    /// consulted `stmt_may_arm`; `while` / `do` / `for`-with-cond armed
    /// unconditionally, so `while (i < 5) i++;` — no call anywhere — still paid
    /// a global flag read on every single iteration.
    #[test]
    fn pure_loop_condition_is_not_wrapped_in_a_flag_guard() {
        let mut unit = unit_with_while(None);
        desugar_unit(&mut unit);
        let cond = while_cond(&unit).expect("probe must contain a while loop");
        assert!(
            !expr_uses_flag(cond),
            "a loop body with nothing throwable must not pay a flag guard"
        );
    }

    /// The mirror image: when the body really can throw, ObjC unwinds out of
    /// the loop, so the flag must still be re-tested before every re-entry.
    /// Narrowing the guard must not silently drop this case.
    #[test]
    fn throwing_loop_condition_keeps_its_flag_guard() {
        let throw = AstStmt {
            kind: ast::AstStmtKind::Throw,
            line: 0,
            col: 0,
            data: AstStmtData::Throw(Some(Box::new(int_expr(1)))),
            end_line: 0,
            end_col: 0,
        };
        let mut unit = unit_with_while(Some(throw));
        desugar_unit(&mut unit);
        let cond = while_cond(&unit).expect("probe must contain a while loop");
        assert!(
            expr_uses_flag(cond),
            "a body that arms the flag must keep the re-entry guard"
        );
    }

    // ── helpers for the two guard-density tests ──────────────────────────────

    fn expr_uses_flag(e: &AstExpr) -> bool {
        if matches!(&e.data, AstExprData::VarRef { name, .. } if name == "__tuzo_eh_flag") {
            return true;
        }
        EffectTable::effect_children(e)
            .into_iter()
            .any(expr_uses_flag)
    }

    fn while_cond(unit: &AstUnit) -> Option<&AstExpr> {
        fn walk(s: &AstStmt) -> Option<&AstExpr> {
            match &s.data {
                AstStmtData::While { cond, .. } => Some(cond),
                AstStmtData::Compound(v) => v.iter().find_map(walk),
                _ => None,
            }
        }
        unit.decls.iter().find_map(|d| match &d.data {
            AstDeclData::Function { body: Some(b), .. }
            | AstDeclData::Method { body: Some(b), .. } => walk(b),
            _ => None,
        })
    }

    /// `int probe(void) { while (1) { 1; [extra] } }` — the condition is a
    /// constant and the body is a bare expression, so the *only* thing that can
    /// put a flag guard on the condition is the effect analysis under test.
    fn unit_with_while(extra: Option<AstStmt>) -> AstUnit {
        let mut items = vec![AstStmt {
            kind: ast::AstStmtKind::Expr,
            line: 0,
            col: 0,
            data: AstStmtData::Expr(int_expr(1)),
            end_line: 0,
            end_col: 0,
        }];
        if let Some(x) = extra {
            items.push(x);
        }
        let while_stmt = AstStmt {
            kind: ast::AstStmtKind::While,
            line: 0,
            col: 0,
            data: AstStmtData::While {
                cond: Box::new(int_expr(1)),
                body: Box::new(AstStmt {
                    kind: ast::AstStmtKind::Compound,
                    line: 0,
                    col: 0,
                    data: AstStmtData::Compound(items),
                    end_line: 0,
                    end_col: 0,
                }),
            },
            end_line: 0,
            end_col: 0,
        };
        let body = AstStmt {
            kind: ast::AstStmtKind::Compound,
            line: 0,
            col: 0,
            data: AstStmtData::Compound(vec![while_stmt]),
            end_line: 0,
            end_col: 0,
        };
        let func = AstDecl {
            kind: ast::AstDeclKind::Function,
            name: Some("probe".into()),
            line: 1,
            col: 1,
            data: AstDeclData::Function {
                param_array_bounds: Vec::new(),
                is_inline: false,
                is_extern: false,
                func_sym: None,
                return_type: Some(Box::new(AstType::new(TypePrim::Int))),
                params: None,
                body: Some(Box::new(body)),
                has_variadic: false,
                typed_variadic: None,
                is_static: false,
                name_line: 0,
                name_col: 0,
                throws: None,
                async_marker: false,
            },
            attributes: Vec::new(),
            std_attributes: Vec::new(),
            end_line: 0,
            end_col: 0,
        };
        AstUnit {
            decls: vec![func],
            filename: "probe.tuzo".into(),
            unit_id: None,
            unit_packages: Default::default(),
            namespaces: Vec::new(),
            usings: Vec::new(),
        }
    }
}
