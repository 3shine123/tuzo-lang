//! `@defer` — scope-exit execution (Go-style), desugar pass.
//!
//! Design: AGENTS.md `@defer` section (finalized 2026-09-29). Runs at pipeline
//! Step 3.9 — after `-eh checked` desugar (whose `@throw`s are already
//! ordinary returns) and BEFORE ARC, so that:
//!
//! - ARC's scope-end releases are injected at the same exit points but AFTER
//!   the user's defer statements — deferred code runs while objects are
//!   still alive;
//! - `-eh checked` needs no special case: its throws became returns before
//!   this pass ran, and returns are spliced like any other exit.
//!
//! Semantics (M1): a defer registers its body with the innermost enclosing
//! compound block. The body runs at EVERY exit of that block — natural end,
//! any `return` (at any depth), `break`/`continue` that jump OUT of the
//! defers registered between here and the innermost loop/switch, and
//! same-function `@throw` — innermost-block defers first (LIFO). Loop-body
//! blocks re-run their defers every iteration (a block exits once per
//! iteration). Variables are the enclosing scope's own stack slots: no
//! capture, no copy.
//!
//! Two tracked sets (both innermost-first):
//! - `pending`: everything registered so far — fires on `return`/`@throw`
//!   (function-level exits);
//! - `jump`: the subset that fires on `break`/`continue` — the defers
//!   registered between here and the innermost loop/switch. Entering a
//!   loop/switch body resets `jump` to empty; plain blocks accumulate it as
//!   "this block's own defers ++ incoming jump".
//!
//! M1 restrictions: `@defer` must appear directly inside a block; defer
//! bodies must not contain `return`/`break`/`continue`/`@throw`. Cross-
//! function `@throw` (sjlj longjmp past intermediate frames) skips those
//! frames' defers — the same documented limitation as ARC's scope-end
//! releases.
//!
//! Codegen sees ordinary statements afterwards; zero codegen changes.

use ::ast::*;
use cst::TypePrim;
use std::collections::HashMap;

#[derive(Default)]
struct GotoDefers {
    labels: HashMap<String, Vec<usize>>,
    active: Vec<usize>,
    exits: HashMap<usize, Vec<(String, String)>>,
    next_defer: usize,
    next_label: usize,
}

impl GotoDefers {
    fn collect(&mut self, stmt: &AstStmt) {
        match &stmt.data {
            AstStmtData::Compound(stmts) => {
                let floor = self.active.len();
                for stmt in stmts {
                    if matches!(stmt.data, AstStmtData::Defer(_)) {
                        self.register();
                    } else {
                        self.collect(stmt);
                    }
                }
                self.active.truncate(floor);
            }
            AstStmtData::Label(name) => {
                self.labels.insert(name.clone(), self.active.clone());
            }
            AstStmtData::If { then, else_, .. } => {
                self.collect(then);
                if let Some(stmt) = else_ {
                    self.collect(stmt);
                }
            }
            AstStmtData::While { body, .. }
            | AstStmtData::Do { body, .. }
            | AstStmtData::ForIn { body, .. }
            | AstStmtData::Switch { body, .. }
            | AstStmtData::Case { body, .. }
            | AstStmtData::Default(body)
            | AstStmtData::Catch { body, .. }
            | AstStmtData::Finally(body)
            | AstStmtData::Synchronized { body, .. }
            | AstStmtData::Autoreleasepool(body)
            | AstStmtData::NoArc(body) => self.collect(body),
            AstStmtData::SwitchPat {
                arms, default_body, ..
            } => {
                for arm in arms {
                    self.collect(&arm.body);
                }
                if let Some(body) = default_body {
                    self.collect(body);
                }
            }
            AstStmtData::For { init, body, .. } => {
                if let Some(init) = init {
                    self.collect(init);
                }
                self.collect(body);
            }
            AstStmtData::Try {
                try_block,
                catches,
                finally_block,
            } => {
                self.collect(try_block);
                for stmt in catches {
                    self.collect(stmt);
                }
                if let Some(body) = finally_block {
                    self.collect(body);
                }
            }
            AstStmtData::Attributed {
                statement: Some(stmt),
                ..
            } => self.collect(stmt),
            _ => {}
        }
    }

    fn register(&mut self) {
        self.active.push(self.next_defer);
        self.next_defer += 1;
    }

    fn cleanup_target(
        &mut self,
        label: &str,
        jump: &str,
        line: usize,
        col: usize,
        diags: &mut DeferDiagnostics,
    ) -> Option<String> {
        let destination = self.labels.get(label)?;
        // Clang JumpDiagnostics.cpp, JumpScopeChecker::CheckJump: reject entry past a protected scope.
        if destination.iter().any(|id| !self.active.contains(id)) {
            diags.error(
                line,
                col,
                &format!("{jump} to `{label}` enters an active '@defer' region"),
            );
            return None;
        }
        let exited: Vec<_> = self
            .active
            .iter()
            .copied()
            .filter(|id| !destination.contains(id))
            .collect();
        let mut target = None;
        for id in exited {
            let edge = self.label();
            let next = target
                .replace(edge.clone())
                .unwrap_or_else(|| label.to_owned());
            self.exits.entry(id).or_default().push((edge, next));
        }
        target
    }

    fn label(&mut self) -> String {
        loop {
            let label = format!("__tuzo_defer_{}", self.next_label);
            self.next_label += 1;
            if !self.labels.contains_key(&label) {
                return label;
            }
        }
    }
}

fn desugar_body(stmt: &mut AstStmt, diags: &mut DeferDiagnostics) {
    let mut asm = GotoDefers::default();
    if diags.asm_goto {
        asm.collect(stmt);
    }
    asm.next_defer = 0;
    desugar_stmt(stmt, &[], &[], diags, &mut asm);
}

fn desugar_callable(
    body: &mut AstStmt,
    is_async: bool,
    return_type: Option<&AstType>,
    diags: &mut DeferDiagnostics,
) {
    let was_async = std::mem::replace(&mut diags.in_async_body, is_async);
    let saved_return = std::mem::replace(&mut diags.return_type, return_type.cloned());
    let saved_cleanup = diags.task_cleanup_floor.take();
    desugar_body(body, diags);
    diags.task_cleanup_floor = saved_cleanup;
    diags.return_type = saved_return;
    diags.in_async_body = was_async;
}

pub struct DeferDiagnostics {
    pub errors: Vec<String>,
    asm_goto: bool,
    task_cancellation: bool,
    in_async_body: bool,
    return_type: Option<AstType>,
    next_return: usize,
    task_cleanup_floor: Option<usize>,
}

impl DeferDiagnostics {
    fn error(&mut self, line: usize, col: usize, msg: &str) {
        self.errors.push(format!("{}:{}: {}", line, col, msg));
    }
}

/// Validate + desugar every `@defer` in the unit (in place).
pub fn desugar_unit(unit: &mut AstUnit) -> DeferDiagnostics {
    desugar_unit_with_options(unit, false, false)
}

pub fn desugar_unit_with_options(
    unit: &mut AstUnit,
    asm_goto: bool,
    task_cancellation: bool,
) -> DeferDiagnostics {
    let mut diags = DeferDiagnostics {
        errors: Vec::new(),
        asm_goto,
        task_cancellation,
        in_async_body: false,
        return_type: None,
        next_return: 0,
        task_cleanup_floor: None,
    };
    for decl in &mut unit.decls {
        desugar_decl(decl, &mut diags);
    }
    diags
}

fn desugar_decl(decl: &mut AstDecl, diags: &mut DeferDiagnostics) {
    match &mut decl.data {
        // Function/method bodies are implicit blocks: a defer at their top
        // level runs at every `return` and at the implicit end.
        AstDeclData::Function {
            body: Some(ref mut b),
            async_marker,
            return_type,
            ..
        }
        | AstDeclData::Method {
            body: Some(ref mut b),
            async_marker,
            return_type,
            ..
        } => {
            desugar_callable(b, *async_marker, return_type.as_deref(), diags);
        }
        AstDeclData::Class {
            ref mut methods, ..
        } => {
            for m in methods.iter_mut() {
                desugar_decl(m, diags);
            }
        }
        // Functions declared inside `@namespace` — otherwise their defers
        // would never splice and codegen's catch-all would silently drop them.
        AstDeclData::Namespace(members) => {
            for m in members.iter_mut() {
                desugar_decl(m, diags);
            }
        }
        _ => {}
    }
}

/// Rewrite one statement in place.
///
/// `pending` = all defers registered so far (innermost-first); fires before
/// `return` and same-function `@throw`. `jump` = the subset that fires before
/// `break`/`continue` here (see module docs). Registered bodies are CLONED
/// into exit points and stay registered for further exits.
fn desugar_stmt(
    s: &mut AstStmt,
    pending: &[AstStmt],
    jump: &[AstStmt],
    diags: &mut DeferDiagnostics,
    asm: &mut GotoDefers,
) {
    match &mut s.data {
        AstStmtData::Compound(stmts) => {
            if let [marker, body] = stmts.as_mut_slice() {
                if marker.line == 0 && matches!(&marker.data, AstStmtData::Expr(AstExpr {
                    data: AstExprData::FuncCall { name, .. }, ..
                }) if name == "__tuzo_task_cleanup_body") {
                    let saved = diags.task_cleanup_floor.replace(pending.len());
                    desugar_stmt(body, pending, jump, diags, asm);
                    diags.task_cleanup_floor = saved;
                    return;
                }
            }
            desugar_block(stmts, pending, jump, diags, asm);
        }
        AstStmtData::If { cond, then, else_ } => {
            desugar_expr(cond, pending, diags, asm);
            desugar_stmt(then, pending, jump, diags, asm);
            if let Some(el) = else_ {
                desugar_stmt(el, pending, jump, diags, asm);
            }
        }
        // break/continue bind to the innermost loop/switch: defers registered
        // OUTSIDE it must not fire on them — hence jump=[] for the body.
        // `return` inside the loop still fires everything (pending).
        AstStmtData::While { cond, body } => {
            desugar_expr(cond, pending, diags, asm);
            desugar_stmt(body, pending, &[], diags, asm);
        }
        AstStmtData::Do { body, cond } => {
            desugar_stmt(body, pending, &[], diags, asm);
            desugar_expr(cond, pending, diags, asm);
        }
        AstStmtData::For {
            init,
            cond,
            incr,
            body,
        } => {
            if let Some(i) = init {
                desugar_stmt(i, pending, &[], diags, asm);
            }
            if let Some(c) = cond {
                desugar_expr(c, pending, diags, asm);
            }
            if let Some(x) = incr {
                desugar_expr(x, pending, diags, asm);
            }
            desugar_stmt(body, pending, &[], diags, asm);
        }
        AstStmtData::ForIn {
            var,
            collection,
            body,
            ..
        } => {
            desugar_expr(var, pending, diags, asm);
            desugar_expr(collection, pending, diags, asm);
            desugar_stmt(body, pending, &[], diags, asm);
        }
        AstStmtData::Switch { expr, body } => {
            desugar_expr(expr, pending, diags, asm);
            desugar_stmt(body, pending, &[], diags, asm);
        }
        // Pattern switch arms run before the pattern crate lowers them, but
        // their bodies can register defers like any block.
        AstStmtData::SwitchPat {
            expr,
            arms,
            default_body,
            ..
        } => {
            desugar_expr(expr, pending, diags, asm);
            for arm in arms.iter_mut() {
                if let Some(ref mut g) = arm.guard {
                    desugar_expr(g, pending, diags, asm);
                }
                desugar_stmt(&mut arm.body, pending, &[], diags, asm);
            }
            if let Some(body) = default_body {
                desugar_stmt(body, pending, &[], diags, asm);
            }
        }
        AstStmtData::Case { value, body } => {
            desugar_expr(value, pending, diags, asm);
            desugar_stmt(body, pending, jump, diags, asm);
        }
        AstStmtData::Default(body) => desugar_stmt(body, pending, jump, diags, asm),
        // break/continue also carry `Return` data — the AST distinguishes
        // them by `kind` (see elaborator's Return conversion).
        AstStmtData::Return(value) => {
            if let Some(value) = value {
                desugar_expr(value, pending, diags, asm);
            }
            let is_jump = matches!(s.kind, AstStmtKind::Break | AstStmtKind::Continue);
            if is_jump {
                if !jump.is_empty() {
                    splice_before(s, jump);
                }
            } else if !pending.is_empty() {
                let capture = if diags.task_cancellation && diags.in_async_body {
                    capture_return(value, s.line, s.col, diags)
                } else {
                    None
                };
                splice_before(s, pending);
                if let (Some(capture), AstStmtData::Compound(stmts)) = (capture, &mut s.data) {
                    stmts.insert(0, capture);
                }
            }
        }
        // Same-function `@throw`: run this block's defers before the throw
        // executes (the longjmp happens after the operand evaluates).
        AstStmtData::Throw(value) => {
            if let Some(value) = value {
                desugar_expr(value, pending, diags, asm);
            }
            if !pending.is_empty() {
                splice_before(s, pending);
            }
        }
        AstStmtData::Try {
            try_block,
            catches,
            finally_block,
        } => {
            desugar_stmt(try_block, pending, jump, diags, asm);
            for c in catches.iter_mut() {
                desugar_stmt(c, pending, jump, diags, asm);
            }
            if let Some(f) = finally_block {
                desugar_stmt(f, pending, jump, diags, asm);
            }
        }
        AstStmtData::Catch { body, .. } => desugar_stmt(body, pending, jump, diags, asm),
        AstStmtData::Finally(body) => desugar_stmt(body, pending, jump, diags, asm),
        AstStmtData::Synchronized { lock, body } => {
            desugar_expr(lock, pending, diags, asm);
            desugar_stmt(body, pending, jump, diags, asm);
        }
        AstStmtData::Autoreleasepool(body) => desugar_stmt(body, pending, jump, diags, asm),
        AstStmtData::NoArc(body) => desugar_stmt(body, pending, jump, diags, asm),
        // Reaching a Defer here means it was NOT directly inside a block
        // (e.g. the sole body of an `if`) — M1 rejects; the block-position
        // case is handled by desugar_block, which never lands in this arm.
        AstStmtData::Defer(_) => {
            diags.error(
                s.line,
                s.col,
                "'@defer' must appear directly inside a block — wrap it in '{ }'",
            );
        }
        AstStmtData::Decl(d) => desugar_decl_exprs(d, pending, diags, asm),
        AstStmtData::Expr(e) => desugar_expr(e, pending, diags, asm),
        AstStmtData::Attributed { statement, .. } => {
            if let Some(inner) = statement {
                desugar_stmt(inner, pending, jump, diags, asm);
            }
        }
        AstStmtData::Asm {
            is_goto,
            labels,
            goto_targets,
            inputs,
            outputs,
            ..
        } => {
            for operand in inputs.iter_mut().chain(outputs) {
                desugar_expr(&mut operand.expr, pending, diags, asm);
            }
            if !*is_goto || !diags.asm_goto {
                return;
            }
            let mut targets = labels.clone();
            for (target, label) in targets.iter_mut().zip(labels.iter()) {
                if let Some(edge) = asm.cleanup_target(label, "asm goto", s.line, s.col, diags) {
                    *target = edge;
                }
            }
            if targets != *labels {
                *goto_targets = Some(targets);
            }
        }
        AstStmtData::Goto(target) => {
            if diags.asm_goto {
                if let Some(edge) = asm.cleanup_target(target, "goto", s.line, s.col, diags) {
                    *target = edge;
                }
            }
        }
        AstStmtData::Label(_) => {}
    }
}

/// Splice a block's statements: register its `@defer`s, recurse, then append
/// this block's own defers at the natural end (LIFO). `outer` defers stay
/// registered for function-level exits; `jump` passes through plus this
/// block's own defers for break/continue inside.
fn desugar_block(
    stmts: &mut Vec<AstStmt>,
    outer: &[AstStmt],
    jump: &[AstStmt],
    diags: &mut DeferDiagnostics,
    asm: &mut GotoDefers,
) {
    let floor = asm.active.len();
    let mut pending: Vec<AstStmt> = outer.to_vec();
    let mut n_own = 0usize; // defers registered by THIS block (pending[..n_own])
    let mut registrations = Vec::new();
    let mut i = 0;
    while i < stmts.len() {
        if matches!(stmts[i].data, AstStmtData::Defer(_)) {
            let node = std::mem::replace(&mut stmts[i], empty_stmt());
            if let AstStmtData::Defer(mut body) = node.data {
                validate_defer_body(&body, diags);
                // A block literal inside the defer body is its own function:
                // desugar it so ITS defers attach to the literal's body, not
                // to ours.
                let masked = diags.task_cancellation && diags.in_async_body && node.line != 0;
                let saved = std::mem::replace(&mut diags.task_cleanup_floor, masked.then_some(0));
                desugar_body(&mut body, diags);
                diags.task_cleanup_floor = saved;
                if masked {
                    *body = mask_cleanup(*body);
                }
                if diags.asm_goto {
                    registrations.push((i, asm.next_defer));
                }
                asm.register();
                // Prepend: pending[0] is the most recent (innermost) defer.
                pending.insert(0, *body);
                n_own += 1;
            }
            stmts.remove(i);
            continue; // do not advance — the next statement slid into slot i
        }
        // Snapshot semantics: a defer registered LATER in this block must not
        // fire at exits that happen EARLIER, so per statement the jump set is
        // "this block's defers so far ++ incoming jump".
        let mut inner_jump: Vec<AstStmt> = pending[..n_own].to_vec();
        inner_jump.extend(jump.iter().cloned());
        desugar_stmt(&mut stmts[i], &pending, &inner_jump, diags, asm);
        i += 1;
    }
    if n_own > 0 {
        // Natural end of the block: run this block's own defers (LIFO).
        // Outer defers are NOT spliced here — their block will splice them.
        let tail: Vec<AstStmt> = pending[..n_own].to_vec();
        stmts.extend(tail);
    }
    for ((index, id), body) in registrations.into_iter().rev().zip(&pending) {
        if let Some(exits) = asm.exits.remove(&id) {
            stmts.splice(index..index, asm_cleanup_stmts(body, exits, asm.label()));
        }
    }
    asm.active.truncate(floor);
}

fn capture_return(
    value: &mut Option<Box<AstExpr>>,
    line: usize,
    col: usize,
    diags: &mut DeferDiagnostics,
) -> Option<AstStmt> {
    let ty = diags.return_type.clone().or_else(|| value.as_deref()?.expr_type.as_deref().cloned())?;
    let expr = value.take()?;
    if ty.prim == TypePrim::Void && !ty.is_pointer && !ty.is_fn_ptr && !ty.is_block {
        return Some(AstStmt {
            kind: AstStmtKind::Expr,
            data: AstStmtData::Expr(*expr),
            line,
            col,
            end_line: 0,
            end_col: 0,
        });
    }
    let name = format!("__tuzo_defer_return_{}", diags.next_return);
    diags.next_return += 1;
    let declaration = AstDecl {
        kind: AstDeclKind::Variable,
        name: Some(name.clone()),
        line,
        col,
        data: AstDeclData::Variable {
            name_span: None,
            var_type: Some(Box::new(ty.clone())),
            init: Some(expr),
            is_static: false,
            is_extern: false,
            is_const: false,
            is_constexpr: false,
            is_block_qual: false,
            is_weak: false,
            next: None,
        },
        attributes: Vec::new(),
        std_attributes: Vec::new(),
        end_line: 0,
        end_col: 0,
    };
    *value = Some(Box::new(AstExpr {
        kind: AstExprKind::VarRef,
        data: AstExprData::VarRef { sym: None, name },
        expr_type: Some(Box::new(ty)),
        line,
        col,
        end_line: 0,
        end_col: 0,
    }));
    Some(AstStmt {
        kind: AstStmtKind::Decl,
        data: AstStmtData::Decl(declaration),
        line,
        col,
        end_line: 0,
        end_col: 0,
    })
}

fn runtime_call(name: &str) -> AstStmt {
    AstStmt {
        kind: AstStmtKind::Expr,
        data: AstStmtData::Expr(AstExpr {
            kind: ast::AstExprKind::FuncCall,
            data: AstExprData::FuncCall {
                value_type_receiver: None,
                func: None,
                name: name.into(),
                callee: None,
                args: Vec::new(),
            },
            expr_type: None,
            line: 0, col: 0, end_line: 0, end_col: 0,
        }),
        line: 0, col: 0, end_line: 0, end_col: 0,
    }
}

fn mask_cleanup(mut body: AstStmt) -> AstStmt {
    let AstStmt { line, col, end_line, end_col, .. } = body;
    let isolated = match &mut body.data {
        AstStmtData::Compound(stmts) if matches!(stmts.as_slice(), [marker, _]
            if marker.line == 0 && matches!(&marker.data, AstStmtData::Expr(AstExpr {
                data: AstExprData::FuncCall { name, .. }, ..
            }) if name == "__tuzo_task_defer_eh")) => stmts.pop(),
        _ => None,
    };
    AstStmt {
        kind: AstStmtKind::Compound,
        line, col, end_line, end_col,
        data: AstStmtData::Compound(vec![
            runtime_call("__tuzo_task_enter_cancel_cleanup"),
            isolated.unwrap_or_else(|| AstStmt {
                kind: AstStmtKind::Compound,
                line, col, end_line, end_col,
                data: AstStmtData::Compound(vec![
                    runtime_call("__tuzo_task_cleanup_body"),
                    body,
                ]),
            }),
            runtime_call("__tuzo_task_leave_cancel_cleanup"),
        ]),
    }
}

fn asm_cleanup_stmts(body: &AstStmt, exits: Vec<(String, String)>, resume: String) -> Vec<AstStmt> {
    let (line, col) = (body.line, body.col);
    let synthetic = |kind, data| AstStmt {
        kind,
        data,
        line,
        col,
        end_line: 0,
        end_col: 0,
    };
    let mut stmts = vec![synthetic(
        AstStmtKind::Goto,
        AstStmtData::Goto(resume.clone()),
    )];
    // Emit at registration so cleanup references keep their original lexical bindings.
    // Clang CGStmt.cpp, AsmConstraintsInfo::EmitAsmStmt: indirect edges may have separate blocks.
    for (edge, target) in exits {
        stmts.push(synthetic(AstStmtKind::Label, AstStmtData::Label(edge)));
        stmts.push(body.clone());
        stmts.push(synthetic(AstStmtKind::Goto, AstStmtData::Goto(target)));
    }
    stmts.push(synthetic(AstStmtKind::Label, AstStmtData::Label(resume)));
    stmts
}

fn splice_before(s: &mut AstStmt, pending: &[AstStmt]) {
    let line = s.line;
    let col = s.col;
    let old = std::mem::replace(s, empty_stmt());
    let mut stmts: Vec<AstStmt> = Vec::with_capacity(pending.len() + 1);
    for d in pending {
        stmts.push(d.clone());
    }
    stmts.push(old);
    *s = AstStmt {
        kind: AstStmtKind::Compound,
        line,
        col,
        data: AstStmtData::Compound(stmts),
        end_line: 0,
        end_col: 0,
    };
}

fn empty_stmt() -> AstStmt {
    AstStmt {
        kind: AstStmtKind::Compound,
        line: 0,
        col: 0,
        data: AstStmtData::Compound(Vec::new()),
        end_line: 0,
        end_col: 0,
    }
}

/// M1: a defer body must not contain `return`/`break`/`continue`/`@throw` —
/// they would change or skip the cleanup itself. (Block literals inside the
/// body were already desugared with a fresh scope before validation of the
/// surrounding statements happens; expressions are not walked: a `return`
/// inside a block literal belongs to the literal's function.)
fn validate_defer_body(s: &AstStmt, diags: &mut DeferDiagnostics) {
    // break/continue share the `Return` data variant (see elaborator);
    // tell them apart by statement kind.
    match &s.data {
        AstStmtData::Return(_) => match s.kind {
            AstStmtKind::Break => diags.error(
                s.line,
                s.col,
                "'break' inside an '@defer' body is not supported (M1)",
            ),
            AstStmtKind::Continue => diags.error(
                s.line,
                s.col,
                "'continue' inside an '@defer' body is not supported (M1)",
            ),
            _ => diags.error(
                s.line,
                s.col,
                "'return' inside an '@defer' body is not supported (M1) — restructure the cleanup",
            ),
        },
        // `@throw` in a defer body: the eh desugar (Step 3.85) runs BEFORE
        // this pass, so a checked-mode throw here is never rewritten and
        // would fall through to raw sjlj longjmp — mixing the two backends.
        AstStmtData::Throw(_) => diags.error(
            s.line,
            s.col,
            "'@throw' inside an '@defer' body is not supported (M1) — cleanup code must not throw",
        ),
        AstStmtData::Compound(stmts) => {
            for st in stmts {
                validate_defer_body(st, diags);
            }
        }
        AstStmtData::If { then, else_, .. } => {
            validate_defer_body(then, diags);
            if let Some(el) = else_ {
                validate_defer_body(el, diags);
            }
        }
        AstStmtData::While { body, .. }
        | AstStmtData::Do { body, .. }
        | AstStmtData::For { body, .. }
        | AstStmtData::ForIn { body, .. }
        | AstStmtData::Switch { body, .. }
        | AstStmtData::Case { body, .. }
        | AstStmtData::Default(body)
        | AstStmtData::Synchronized { body, .. }
        | AstStmtData::Autoreleasepool(body)
        | AstStmtData::NoArc(body)
        | AstStmtData::Catch { body, .. }
        | AstStmtData::Finally(body)
        | AstStmtData::Defer(body) => validate_defer_body(body, diags),
        AstStmtData::Try {
            try_block,
            catches,
            finally_block,
        } => {
            validate_defer_body(try_block, diags);
            for c in catches {
                validate_defer_body(c, diags);
            }
            if let Some(f) = finally_block {
                validate_defer_body(f, diags);
            }
        }
        _ => {}
    }
}

/// Walk a declaration chain's initializers (block literals may hold defers).
fn desugar_decl_exprs(
    d: &mut AstDecl,
    pending: &[AstStmt],
    diags: &mut DeferDiagnostics,
    asm: &mut GotoDefers,
) {
    let mut cur: Option<&mut AstDecl> = Some(d);
    while let Some(decl) = cur.take() {
        let mut next_opt: Option<&mut AstDecl> = None;
        if let AstDeclData::Variable { init, next, .. } = &mut decl.data {
            if let Some(e) = init {
                desugar_expr(e, pending, diags, asm);
            }
            next_opt = next.as_deref_mut();
        }
        cur = next_opt;
    }
}

/// Walk an expression tree for block literals — the only expressions that can
/// contain statements. A block literal compiles to its own function, so its
/// defers attach to the literal's body block with a FRESH pending set (outer
/// defers do not fire inside it).
fn desugar_expr(
    e: &mut AstExpr,
    pending: &[AstStmt],
    diags: &mut DeferDiagnostics,
    asm: &mut GotoDefers,
) {
    match &mut e.data {
        AstExprData::Block {
            body: Some(ref mut b),
            is_async,
            return_type,
            ..
        } => {
            desugar_callable(b, *is_async, return_type.as_deref(), diags);
        }
        AstExprData::MsgSend { receiver, args, .. } => {
            desugar_expr(receiver, pending, diags, asm);
            for a in args.iter_mut() {
                desugar_expr(a, pending, diags, asm);
            }
        }
        AstExprData::FuncCall { callee, args, .. } => {
            if let Some(c) = callee {
                desugar_expr(c, pending, diags, asm);
            }
            for a in args.iter_mut() {
                desugar_expr(a, pending, diags, asm);
            }
        }
        AstExprData::Unary { operand, .. } => desugar_expr(operand, pending, diags, asm),
        AstExprData::Binary { left, right, .. } => {
            desugar_expr(left, pending, diags, asm);
            desugar_expr(right, pending, diags, asm);
        }
        AstExprData::Assign { target, value, .. } => {
            desugar_expr(target, pending, diags, asm);
            desugar_expr(value, pending, diags, asm);
        }
        AstExprData::Cast { expr, .. } => desugar_expr(expr, pending, diags, asm),
        AstExprData::ArrayLit(items) | AstExprData::InitList(items) => {
            for x in items.iter_mut() {
                desugar_expr(x, pending, diags, asm);
            }
        }
        AstExprData::DictLit { keys, values } => {
            for k in keys.iter_mut() {
                desugar_expr(k, pending, diags, asm);
            }
            for v in values.iter_mut() {
                desugar_expr(v, pending, diags, asm);
            }
        }
        AstExprData::DesignatedInit { expr, .. } => desugar_expr(expr, pending, diags, asm),
        AstExprData::Subscript { object, key } => {
            desugar_expr(object, pending, diags, asm);
            desugar_expr(key, pending, diags, asm);
        }
        AstExprData::Ternary { cond, then, else_ } => {
            desugar_expr(cond, pending, diags, asm);
            desugar_expr(then, pending, diags, asm);
            desugar_expr(else_, pending, diags, asm);
        }
        AstExprData::Comma(items) => {
            for x in items.iter_mut() {
                desugar_expr(x, pending, diags, asm);
            }
        }
        AstExprData::Paren(inner) => desugar_expr(inner, pending, diags, asm),
        AstExprData::StmtExpr(stmts) => desugar_block(stmts, pending, &[], diags, asm),
        AstExprData::Await { inner, cancel_exit } => {
            desugar_expr(inner, pending, diags, asm);
            if let Some(exit) = cancel_exit {
                desugar_stmt(exit, pending, &[], diags, asm);
                if let Some(floor) = diags.task_cleanup_floor {
                    let active = &pending[..pending.len() - floor];
                    if !active.is_empty() {
                        let original = std::mem::replace(exit.as_mut(), empty_stmt());
                        let cleanup = AstStmt {
                            data: AstStmtData::Compound(active.to_vec()),
                            ..empty_stmt()
                        };
                        **exit = AstStmt {
                            data: AstStmtData::Compound(vec![
                                runtime_call("__tuzo_task_cleanup_wait_exit"),
                                cleanup,
                                original,
                            ]),
                            ..empty_stmt()
                        };
                    }
                }
            }
        }
        AstExprData::Sizeof {
            expr: Some(ref mut x),
            ..
        } => desugar_expr(x, pending, diags, asm),
        AstExprData::IvarRef { obj, .. } | AstExprData::PropRef { obj, .. } => {
            desugar_expr(obj, pending, diags, asm)
        }
        _ => {}
    }
}
