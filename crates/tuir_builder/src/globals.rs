//! C3c: file-scope objects, static locals and initializer trees.
//!
//! Registration is split from initializer evaluation: every file-scope name
//! gets a `module.globals` index first, so an address constant can name an
//! object declared later in the translation unit.

use std::collections::{BTreeMap, HashMap};

use ast::{AstDecl, AstDeclData, AstDesignator, AstExpr, AstExprData, AstType};
use rustc_apfloat::{ieee::{Double, Quad, Single, X87DoubleExtended}, Float, FloatConvert, Round, Status};
use tuir::{
    ExternGlobal, Function, Global, GlobalData, GlobalItem, GlobalRef, GlobalSymbol, Linkage,
    Operand, Type,
};

use crate::{integer_shape, ArrayBounds, Builder, TypePrim};

#[derive(Clone, Copy)]
pub(crate) struct GlobalEntry {
    pub index: usize,
    pub defined: bool,
    pub initialized: bool,
    volatile: bool,
    pub thread_local: bool,
    constexpr_evaluated: bool,
}

pub(crate) struct PendingGlobalInit {
    pub index: usize,
    pub ty: usize,
    pub expr: AstExpr,
    constexpr_name: Option<String>,
}

/// One level of a C initializer after designated-initializer resolution.
/// `Children` keeps only the subobjects the source mentioned; the
/// materializer fills the rest per C 6.7.9p21.
#[derive(Clone)]
enum InitNode<'e> {
    Expr(&'e AstExpr),
    Constant(ConstantValue, &'e AstExpr),
    Children(BTreeMap<usize, InitNode<'e>>),
    Bytes(Vec<u8>, &'e AstExpr),
    Update(&'e AstExpr, BTreeMap<usize, InitNode<'e>>),
    Patch(BTreeMap<usize, InitNode<'e>>),
}

// Clang ExprConstant.cpp, HandleComplexComplexDiv: normalize before squaring the divisor.
fn complex_wide<F: Float>(op: i32, a: F, b: Option<F>, c: F, d: Option<F>) -> Option<(F, F)> {
    let mul = |x: F, y: F| (x * y).value;
    let add = |x: F, y: F| (x + y).value;
    let sub = |x: F, y: F| (x - y).value;
    let div = |x: F, y: F| (x / y).value;
    Some(match (op, b, d) {
        (4, Some(b), Some(d)) => (add(a, c), add(b, d)),
        (4, Some(b), None) => (add(a, c), b),
        (4, None, Some(d)) => (add(a, c), d),
        (5, Some(b), Some(d)) => (sub(a, c), sub(b, d)),
        (5, Some(b), None) => (sub(a, c), b),
        (5, None, Some(d)) => (sub(a, c), -d),
        (1, Some(b), Some(d)) => (sub(mul(a, c), mul(b, d)), add(mul(a, d), mul(b, c))),
        (1, Some(b), None) => (mul(a, c), mul(b, c)),
        (1, None, Some(d)) => (mul(a, c), mul(a, d)),
        (2, Some(b), None) => (div(a, c), div(b, c)),
        (2, b, Some(d)) => {
            let b = b.unwrap_or(F::ZERO);
            let magnitude = if c.abs() > d.abs() { c.abs() } else { d.abs() };
            if magnitude.is_zero() || ![a, b, c, d].into_iter().all(|v| v.is_finite()) {
                return None;
            }
            let shift = magnitude.ilogb();
            let (c, d) = (c.scalbn(-shift), d.scalbn(-shift));
            let denominator = add(mul(c, c), mul(d, d));
            let component = |x: F, y: F, combine: fn(F, F) -> F| {
                let numerator = |x, y| combine(mul(x, c), mul(y, d));
                let value = numerator(x, y);
                if value.is_finite() {
                    div(value, denominator).scalbn(-shift)
                } else {
                    div(numerator(x.scalbn(-3), y.scalbn(-3)), denominator).scalbn(3 - shift)
                }
            };
            (component(a, b, add), component(b, a, sub))
        }
        _ => return None,
    })
}

#[derive(Clone, Copy)]
pub(super) enum ConstantValue {
    Integer(i128),
    Float(f64),
    Quad(Quad),
    X87(X87DoubleExtended),
    Null,
}

impl ConstantValue {
    fn is_zero(self) -> bool {
        match self {
            Self::Integer(n) => n == 0,
            Self::Float(n) => n == 0.0,
            Self::Quad(n) => n.is_zero(),
            Self::X87(n) => n.is_zero(),
            Self::Null => true,
        }
    }
}

fn integer_mask(bits: u32) -> u128 {
    if bits == 128 {
        u128::MAX
    } else {
        (1u128 << bits) - 1
    }
}

fn integer_bits(value: i128, ty: &Type, model: tuir::DataModel) -> Option<u128> {
    if *ty == Type::Bool {
        return Some(value as u128 & 1);
    }
    let (_, bits, _) = integer_shape(ty, model)?;
    Some(value as u128 & integer_mask(bits))
}

fn integer_from_bits(value: u128, ty: &Type, model: tuir::DataModel) -> Option<i128> {
    if *ty == Type::Bool {
        return Some((value & 1) as i128);
    }
    let (_, bits, unsigned) = integer_shape(ty, model)?;
    let value = value & integer_mask(bits);
    Some(if unsigned {
        value as i128
    } else {
        ((value << (128 - bits)) as i128) >> (128 - bits)
    })
}

fn signed_bounds(bits: u32) -> (i128, i128) {
    if bits == 128 {
        (i128::MIN, i128::MAX)
    } else {
        let half = 1i128 << (bits - 1);
        (-half, half - 1)
    }
}

#[derive(Clone, Copy)]
pub(super) struct ConstantScope<'a> {
    pub names: &'a HashMap<String, tuir::ValueId>,
    pub locals: &'a HashMap<String, (Operand, usize)>,
    pub initializing: Option<&'a str>,
}

impl<'a> Builder<'a> {
    // ── File-scope registration ────────────────────────────────────────────

    pub(crate) fn register_file_globals(&mut self, decls: &[AstDecl]) {
        for decl in decls {
            if matches!(decl.data, AstDeclData::Variable { .. }) {
                self.register_file_decl_chain(decl, None, false);
            } else if !self.emit_c {
                if self.c23
                    && matches!(&decl.data, AstDeclData::Enum { values, underlying, .. }
                        if !values.is_empty()
                            && (underlying.is_some()
                                || values.iter().any(|v| !matches!(v.data, AstExprData::Int(_)))))
                {
                    self.apply_pending_constexpr_globals();
                    self.resolve_enum_values(decl, None);
                }
                self.register_implementation_globals(decl);
            }
        }
    }

    fn register_implementation_globals(&mut self, decl: &AstDecl) {
        match &decl.data {
            AstDeclData::Namespace(children) => {
                for child in children {
                    self.register_implementation_globals(child);
                }
            }
            AstDeclData::Class {
                impl_vars,
                is_implementation: true,
                ..
            } => {
                // SemaDeclObjC.cpp, ActOnFinishObjCImplementation keeps these declarations at file scope.
                for member in impl_vars {
                    if matches!(
                        member.data,
                        AstDeclData::Variable {
                            is_static: true,
                            is_weak: false,
                            ..
                        }
                    ) {
                        self.register_file_decl_chain(member, None, true);
                    }
                }
            }
            _ => {}
        }
    }

    fn register_file_decl_chain(
        &mut self,
        decl: &AstDecl,
        inherited: Option<&AstType>,
        in_implementation: bool,
    ) {
        let AstDeclData::Variable {
            var_type,
            init,
            is_static,
            is_extern,
            next,
            ..
        } = &decl.data
        else {
            return;
        };
        let ty_ast = var_type.as_deref().or(inherited);
        self.register_file_global(
            decl,
            ty_ast,
            init.as_deref(),
            *is_static,
            *is_extern,
            in_implementation,
        );
        if let Some(next) = next {
            self.register_file_decl_chain(next, ty_ast, in_implementation);
        }
    }

    pub(crate) fn register_file_global(
        &mut self,
        decl: &AstDecl,
        ty_ast: Option<&AstType>,
        init: Option<&AstExpr>,
        is_static: bool,
        is_extern: bool,
        in_implementation: bool,
    ) {
        let Some(name) = decl.name.clone() else {
            self.error(
                decl.line,
                decl.col,
                cst::i18n::tuir_file_scope_object_name(),
            );
            return;
        };
        let weak = crate::has_weak_attribute(&decl.attributes, &decl.std_attributes);
        let declares_only = is_extern && init.is_none();
        let mut align = None;
        let mut attributes = decl.attributes.clone();
        if !self.emit_c && !declares_only {
            attributes.retain(|attribute| {
                if crate::attribute_name(attribute) == "aligned" {
                    if let Some(value) = crate::aligned_argument(attribute)
                        .filter(|value| value.is_power_of_two() && *value <= (1 << 29))
                    {
                        align = crate::merge_align(align, value);
                        return false;
                    }
                }
                true
            });
        }
        if !declares_only || weak {
            if let Some(attribute) = crate::definition_attribute_capability(
                &attributes,
                &decl.std_attributes,
                weak && !self.emit_c && !is_static,
            ) {
                self.error(
                    decl.line,
                    decl.col,
                    format!(
                        "file-scope object `{name}` carries attribute {attribute}, which is outside the TUIR C5 capability fence"
                    ),
                );
                return;
            }
        }
        let Some(ty_ast) = ty_ast else {
            self.error(
                decl.line,
                decl.col,
                format!("file-scope object `{name}` requires a type in the TUIR C3c slice"),
            );
            return;
        };
        if ty_ast.is_block {
            self.error(
                decl.line,
                decl.col,
                "block-typed globals are outside the TUIR block slice",
            );
            return;
        }
        // Clang clang/lib/Sema/SemaType.cpp, BuildArrayType: constant bounds determine the fixed layout.
        let fixed_type = if !self.emit_c
            && std::iter::successors(Some(ty_ast), |ty| ty.subtype.as_deref())
                .take_while(|ty| ty.is_array)
                .any(|ty| ty.array_bound.is_some())
        {
            self.apply_pending_constexpr_globals();
            let scope = ConstantScope {
                names: &HashMap::new(),
                locals: &HashMap::new(),
                initializing: None,
            };
            let Some((fixed, runtime)) =
                self.resolve_array_bounds(ty_ast, scope, ArrayBounds::Local)
            else {
                return;
            };
            if let Some(bound) = runtime.first() {
                self.error(
                    bound.line,
                    bound.col,
                    "file-scope array bound must be an integer constant expression",
                );
                return;
            }
            fixed
        } else {
            None
        };
        // clang/lib/Sema/SemaType.cpp, BuildTypeofExprType: use the operand type without evaluating it.
        let ty = if ty_ast.typeof_unqual
            && !ty_ast.is_pointer
            && !ty_ast.is_array
            && !ty_ast.is_atomic
            && !ty_ast.is_volatile
        {
            if let Some(operand) = ty_ast.typeof_expr.as_deref() {
                let names = HashMap::new();
                let locals = HashMap::new();
                self.unevaluated_operand_type(operand, &names, &locals)
                    .map(|ty| self.module.atomic_element(ty).unwrap_or(ty))
            } else {
                None
            }
        } else {
            None
        };
        let Some(ty) = ty.or_else(|| {
            self.object_type_id(
                fixed_type.as_ref().unwrap_or(ty_ast),
                init,
                decl.line,
                decl.col,
            )
        }) else {
            return;
        };
        if in_implementation && self.local_arc && self.class_of_type_id(ty).is_some() {
            self.error(
                decl.line,
                decl.col,
                "ARC ownership for static objects in an implementation is outside the TUIR slice",
            );
            return;
        }
        let reject = match self.module.types.get(ty) {
            Some(Type::Void | Type::Opaque(_) | Type::Block(_)) | None => {
                Some("global object requires a complete, non-function type")
            }
            _ => None,
        };
        if let Some(message) = reject {
            self.error(
                decl.line,
                decl.col,
                format!("file-scope object `{name}`: {message}"),
            );
            return;
        }
        let thread_local = decl
            .attributes
            .iter()
            .any(|attribute| attribute == "__tuzo_thread_local");
        if self.module.atomic_element(ty).is_some()
            && ((is_extern && init.is_none()) || thread_local)
        {
            self.error(
                decl.line,
                decl.col,
                "external declarations and thread-local `_Atomic` objects are outside the TUIR C5c slice",
            );
            return;
        }
        let is_constexpr = matches!(
            decl.data,
            AstDeclData::Variable {
                is_constexpr: true,
                ..
            }
        );
        let linkage = if is_static || is_constexpr {
            Linkage::Internal
        } else if weak {
            Linkage::Weak
        } else {
            Linkage::External
        };
        let origin = Some(self.node_origin(decl.line, decl.col, decl.end_line, decl.end_col));
        let declares_only = is_extern && init.is_none();

        let Some(entry) = self.globals.get(&name).copied() else {
            let data = if declares_only {
                GlobalData::Extern(ExternGlobal {
                    weak,
                    name: name.clone(),
                    ty,
                    thread_local,
                })
            } else {
                GlobalData::Symbol(GlobalSymbol {
                    name: name.clone(),
                    ty,
                    linkage,
                    thread_local,
                    align,
                    init: vec![GlobalItem::Zero],
                })
            };
            self.module.globals.push(Global { data, origin });
            let index = self.module.globals.len() - 1;
            let mut entry = GlobalEntry {
                volatile: !self.emit_c && self.type_is_volatile(ty_ast),
                index,
                defined: !declares_only,
                initialized: false,
                thread_local,
                constexpr_evaluated: false,
            };
            if !declares_only {
                if let Some(init) = init {
                    entry.initialized = true;
                    self.pending_global_inits.push(PendingGlobalInit {
                        index,
                        ty,
                        expr: init.clone(),
                        constexpr_name: is_constexpr.then(|| name.clone()),
                    });
                }
            }
            self.globals.insert(name, entry);
            return;
        };

        let existing_ty = match &self.module.globals[entry.index].data {
            GlobalData::Symbol(symbol) => symbol.ty,
            GlobalData::Extern(symbol) => symbol.ty,
            GlobalData::Bytes(_) | GlobalData::CfString { .. } => ty,
        };
        if existing_ty != ty {
            self.error(
                decl.line,
                decl.col,
                format!("conflicting types for global `{name}`"),
            );
            return;
        }
        let mut entry = entry;
        if thread_local && !entry.thread_local {
            entry.thread_local = true;
            match &mut self.module.globals[entry.index].data {
                GlobalData::Symbol(symbol) => symbol.thread_local = true,
                GlobalData::Extern(symbol) => symbol.thread_local = true,
                GlobalData::Bytes(_) | GlobalData::CfString { .. } => {}
            }
        }
        if weak
            && matches!(&self.module.globals[entry.index].data, GlobalData::Symbol(symbol) if symbol.linkage == Linkage::Internal)
        {
            self.error(
                decl.line,
                decl.col,
                format!("weak global `{name}` requires external linkage"),
            );
            return;
        }
        if declares_only {
            if weak {
                match &mut self.module.globals[entry.index].data {
                    GlobalData::Extern(symbol) => symbol.weak = true,
                    GlobalData::Symbol(symbol) => symbol.linkage = Linkage::Weak,
                    _ => unreachable!(),
                }
            }
            if !entry.defined {
                self.module.globals[entry.index].origin = origin;
            }
            self.globals.insert(name, entry);
            return;
        }
        if entry.defined && entry.initialized && init.is_some() {
            self.error(
                decl.line,
                decl.col,
                format!("redefinition of global `{name}`"),
            );
            return;
        }
        if !entry.defined {
            let thread_local = entry.thread_local;
            let linkage = if self.module.globals[entry.index]
                .extern_symbol()
                .is_some_and(|symbol| symbol.weak)
            {
                if linkage == Linkage::Internal {
                    self.error(
                        decl.line,
                        decl.col,
                        format!("weak global `{name}` requires external linkage"),
                    );
                    return;
                }
                Linkage::Weak
            } else {
                linkage
            };
            self.module.globals[entry.index].data = GlobalData::Symbol(GlobalSymbol {
                name: name.clone(),
                ty,
                linkage,
                thread_local,
                align,
                init: vec![GlobalItem::Zero],
            });
            self.module.globals[entry.index].origin = origin;
            entry.defined = true;
        }
        if let (Some(align), GlobalData::Symbol(symbol)) =
            (align, &mut self.module.globals[entry.index].data)
        {
            symbol.align = crate::merge_align(symbol.align, align);
        }
        if weak {
            if let GlobalData::Symbol(symbol) = &mut self.module.globals[entry.index].data {
                symbol.linkage = Linkage::Weak;
            }
        }
        if let Some(init) = init {
            entry.initialized = true;
            self.pending_global_inits.push(PendingGlobalInit {
                index: entry.index,
                ty,
                expr: init.clone(),
                constexpr_name: is_constexpr.then(|| name.clone()),
            });
        }
        self.globals.insert(name, entry);
    }

    pub(super) fn apply_pending_constexpr_globals(&mut self) {
        let pending = std::mem::take(&mut self.pending_global_inits);
        for init in pending {
            if init.constexpr_name.is_some() {
                self.apply_global_initializer(init);
            } else {
                self.pending_global_inits.push(init);
            }
        }
    }

    pub(crate) fn apply_global_initializers(&mut self) {
        for init in std::mem::take(&mut self.pending_global_inits) {
            self.apply_global_initializer(init);
        }
    }

    fn apply_global_initializer(&mut self, init: PendingGlobalInit) {
        let items = if init.constexpr_name.is_some() {
            self.build_constexpr_initializer(&init.expr, init.ty, None)
        } else {
            self.build_global_initializer(&init.expr, init.ty, true)
        };
        let Some(items) = items else {
            return;
        };
        if let GlobalData::Symbol(symbol) = &mut self.module.globals[init.index].data {
            symbol.init = items;
        }
        if let Some(name) = init.constexpr_name {
            self.globals.get_mut(&name).unwrap().constexpr_evaluated = true;
        }
    }

    /// The type of an object with static storage duration. Unlike a struct
    /// field or parameter it may leave the C leftmost array dimension open
    /// (`int a[] = {1, 2}`), which the initializer then fixes.
    pub(crate) fn object_type_id(
        &mut self,
        ty: &AstType,
        init: Option<&AstExpr>,
        line: usize,
        col: usize,
    ) -> Option<usize> {
        if !ty.is_array {
            return self.storage_type_id(ty, line, col);
        }
        let mut nodes = Vec::new();
        let mut current = ty;
        loop {
            if !current.is_array {
                break;
            }
            if current.is_volatile || current.is_atomic || current.is_atomic_type {
                self.error(
                    line,
                    col,
                    "volatile and _Atomic object initializers are outside the TUIR C3c slice",
                );
                return None;
            }
            nodes.push(current);
            if current.is_fn_ptr {
                // Clang SemaType.cpp, Sema::BuildArrayType and SemaInit.cpp,
                // InitListChecker::CheckArrayType: the array element is a pointer,
                // and the initializer can complete an omitted outer bound.
                let result = self.type_id(current.subtype.as_deref(), line, col)?;
                let element = self.function_type_for_fnptr(current, result, line, col)?;
                return self.wrap_array_declarators(&nodes, element, init, line, col);
            }
            let Some(element) = current.subtype.as_deref() else {
                self.error(
                    line,
                    col,
                    "array type has no element type in the TUIR array slice",
                );
                return None;
            };
            current = element;
        }
        let element = self.type_id(Some(current), line, col)?;
        self.wrap_array_declarators(&nodes, element, init, line, col)
    }

    pub(crate) fn wrap_array_declarators(
        &mut self,
        nodes: &[&AstType],
        mut id: usize,
        init: Option<&AstExpr>,
        line: usize,
        col: usize,
    ) -> Option<usize> {
        if self.variable_rows.contains_key(&id) {
            self.error(
                line,
                col,
                "a variable-length array typedef cannot be used as an array element in TUIR",
            );
            return None;
        }
        let last = nodes.len() - 1;
        for (index, node) in nodes.iter().enumerate() {
            if node.array_size_name.is_some() {
                self.error(
                    line,
                    col,
                    "array length must be a positive integer literal in the TUIR array slice",
                );
                return None;
            }
            let length = if node.array_size > 0 {
                node.array_size as u64
            } else if index == last {
                let Some(init) = init else {
                    self.error(
                        line,
                        col,
                        "array length must be a positive integer literal or inferred from an initializer",
                    );
                    return None;
                };
                let Some(length) = self.infer_array_length(init, id, nodes.len() == 1) else {
                    return None;
                };
                if length == 0 {
                    self.error(
                        line,
                        col,
                        "array length inferred from an empty initializer is outside the TUIR C3c slice",
                    );
                    return None;
                }
                length
            } else {
                self.error(
                    line,
                    col,
                    "array length must be a positive integer literal in the TUIR array slice",
                );
                return None;
            };
            id = self.intern_type(Type::Array {
                element: id,
                length,
            });
        }
        Some(id)
    }

    fn infer_array_length(
        &mut self,
        init: &AstExpr,
        element: usize,
        allow_string: bool,
    ) -> Option<u64> {
        match &init.data {
            AstExprData::String(value) if allow_string && self.is_char_like(element) => {
                Some(ast::decode_string_bytes(value).len() as u64 + 1)
            }
            AstExprData::InitList(items) => {
                // C11 6.7.9p14: a character string literal, optionally in one
                // pair of braces with transparent parentheses, initializes a
                // whole character array; the inferred length includes the
                // terminating NUL (embedded NULs already count). Clang's
                // `InitListChecker::CheckArrayType` / `CheckStringInit`
                // (`clang/lib/Sema/SemaInit.cpp`) strip one brace level there,
                // and `clang/test/Sema/array-init.c` covers the open-bound
                // form and excess elements. This mirrors `build_init_node`'s
                // braced-string rule (same is_char_like gate, same single
                // brace level, same paren stripping), so inference and
                // materialization cannot drift; extra elements fall through
                // to the element count and are rejected there.
                if allow_string && self.is_char_like(element) {
                    if let Some(first) = items.first().filter(|_| items.len() == 1) {
                        let mut item = first;
                        while let AstExprData::Paren(inner) = &item.data {
                            item = inner;
                        }
                        if let AstExprData::String(value) = &item.data {
                            return Some(ast::decode_string_bytes(value).len() as u64 + 1);
                        }
                    }
                }
                let shape = Type::Array {
                    element,
                    length: u64::MAX,
                };
                let children = self.build_aggregate_init_items(items, &shape, None)?;
                Some(
                    children
                        .last_key_value()
                        .map_or(0, |(index, _)| *index as u64 + 1),
                )
            }
            _ => {
                self.error(
                    init.line,
                    init.col,
                    "array length inference requires a braced or string initializer in the TUIR C3c slice",
                );
                None
            }
        }
    }

    // ── Initializer trees ───────────────────────────────────────────────────

    fn build_global_initializer(
        &mut self,
        expr: &AstExpr,
        ty: usize,
        file_scope: bool,
    ) -> Option<Vec<GlobalItem>> {
        let ty = self.module.atomic_element(ty).unwrap_or(ty);
        let node = self.build_init_node(expr, ty, None)?;
        match node {
            InitNode::Bytes(bytes, _) => self.bytes_items(&bytes, ty, expr),
            InitNode::Children(children) => self.top_level_items(&children, ty, expr, file_scope),
            _ => self
                .materialize_item(Some(&node), ty, false, expr, file_scope)
                .map(|item| vec![item]),
        }
    }

    pub(super) fn build_constexpr_initializer(
        &mut self,
        expr: &AstExpr,
        ty: usize,
        scope: Option<ConstantScope<'_>>,
    ) -> Option<Vec<GlobalItem>> {
        if self.is_constexpr_scalar(ty) {
            let value = self.constexpr_initializer(expr, ty, scope)?;
            return Some(vec![self.constexpr_item(value, ty)]);
        }
        let mut node = self.build_init_node(expr, ty, scope)?;
        self.evaluate_constexpr_init_node(&mut node, ty, scope)?;
        match node {
            InitNode::Bytes(bytes, _) => self.bytes_items(&bytes, ty, expr),
            InitNode::Children(children) => self.top_level_items(&children, ty, expr, false),
            _ => unreachable!("aggregate initializer must have subobjects"),
        }
    }

    fn evaluate_constexpr_init_node(
        &mut self,
        node: &mut InitNode<'_>,
        ty: usize,
        scope: Option<ConstantScope<'_>>,
    ) -> Option<()> {
        match node {
            InitNode::Expr(expr) => {
                if let Type::Complex(component) = self.module.types[ty] {
                    let mut parts = BTreeMap::new();
                    if let Some((real, imag, source)) = self.constexpr_complex_parts(expr, scope) {
                        for (index, value) in [Some(real), imag].into_iter().enumerate() {
                            let Some(value) = value else { continue };
                            let Some(value) =
                                self.constexpr_scalar(value, source, component, false)
                            else {
                                self.error(
                                    expr.line,
                                    expr.col,
                                    cst::i18n::tuir_constexpr_initializer_type(),
                                );
                                return None;
                            };
                            parts.insert(index, InitNode::Constant(value, expr));
                        }
                    } else {
                        let real = self.constexpr_initializer(expr, component, scope)?;
                        parts.insert(0, InitNode::Constant(real, expr));
                    }
                    *node = InitNode::Children(parts);
                    return Some(());
                }
                if !self.is_constexpr_scalar(ty) {
                    if matches!(self.module.types[ty], Type::Struct { .. }) {
                        if let Some((item, source_ty)) = self.constexpr_subobject_item(expr, scope)
                        {
                            if let Some(copy) = (source_ty == ty)
                                .then(|| self.constexpr_copy_node(&item, ty, expr))
                                .flatten()
                            {
                                *node = copy;
                                return Some(());
                            }
                        }
                    }
                    self.error(
                        expr.line,
                        expr.col,
                        cst::i18n::tuir_constexpr_aggregate_initializer(),
                    );
                    return None;
                }
                *node = InitNode::Constant(self.constexpr_initializer(expr, ty, scope)?, expr);
            }
            InitNode::Children(children) => match self.module.types[ty].clone() {
                Type::Struct { fields, .. } => {
                    for (index, child) in children {
                        let field = &fields[*index];
                        if let Some(width) = field.bit_width {
                            if let InitNode::Expr(source) = child {
                                let source = *source;
                                let ConstantValue::Integer(value) =
                                    self.constexpr_initializer(source, field.ty, scope)?
                                else {
                                    unreachable!("bit-field must have an integer type");
                                };
                                if !(1..=64).contains(&width) {
                                    self.error(
                                        source.line,
                                        source.col,
                                        cst::i18n::tuir_constexpr_bit_field_width(),
                                    );
                                    return None;
                                }
                                let unsigned = integer_shape(&self.module.types[field.ty], self.data_model)
                                    .is_some_and(|(_, _, unsigned)| unsigned)
                                    || self.module.types[field.ty] == Type::Bool;
                                let shift = 128 - width;
                                let value = if unsigned {
                                    (((value as u128) << shift) >> shift) as i128
                                } else {
                                    (value << shift) >> shift
                                };
                                *child = InitNode::Constant(ConstantValue::Integer(value), source);
                            }
                        } else {
                            self.evaluate_constexpr_init_node(child, field.ty, scope)?;
                        }
                    }
                }
                Type::Array { element, .. } | Type::Complex(element) => {
                    for child in children.values_mut() {
                        self.evaluate_constexpr_init_node(child, element, scope)?;
                    }
                }
                _ => {}
            },
            InitNode::Bytes(..) | InitNode::Constant(..) => {}
            InitNode::Update(expr, changes) => {
                let mut base = InitNode::Expr(expr);
                self.merge_init_changes(&mut base, ty, std::mem::take(changes), scope, true)?;
                *node = base;
                self.evaluate_constexpr_init_node(node, ty, scope)?;
            }
            InitNode::Patch(_) => unreachable!("patch must belong to an update"),
        }
        Some(())
    }

    // Clang ExprConstant.cpp, ComplexExprEvaluator::VisitBinaryOperator: real operands have no imaginary contribution.
    fn constexpr_complex_parts(
        &mut self,
        expr: &AstExpr,
        scope: Option<ConstantScope<'_>>,
    ) -> Option<(ConstantValue, Option<ConstantValue>, usize)> {
        let expr = crate::without_parens(expr);
        if let Some((value, ty)) = self.constant_value_in(expr, scope) {
            return Some((value, None, ty));
        }
        let (real, imag, ty) = match &expr.data {
            // Clang ExprConstant.cpp, ComplexExprEvaluator::VisitCallExpr folds both components.
            AstExprData::FuncCall {
                name, args, callee: None, ..
            } if name == "__builtin_complex" && !self.emit_c => {
                let [real, imaginary] = args.as_slice() else {
                    return None;
                };
                let (real, real_ty) = self.constant_value_in(real, scope)?;
                let (imaginary, imaginary_ty) = self.constant_value_in(imaginary, scope)?;
                if real_ty != imaginary_ty || !self.module.types[real_ty].is_float() {
                    return None;
                }
                return Some((real, Some(imaginary), real_ty));
            }
            AstExprData::FloatRaw(raw) => {
                let (body, suffix) = cst::imaginary_float_parts(raw)?;
                let ty = self.intern_type(match suffix {
                    Some(b'f' | b'F') => Type::CFloat,
                    Some(b'l' | b'L') => Type::CLongDouble,
                    _ => Type::CDouble,
                });
                if suffix.is_some_and(|suffix| matches!(suffix, b'l' | b'L'))
                    && self.data_model.aapcs64
                {
                    let value: Quad = body.parse().ok()?;
                    (ConstantValue::Quad(Quad::ZERO), Some(ConstantValue::Quad(value)), ty)
                } else if self.module.types[ty] == Type::CLongDouble && self.data_model.long_double_x87 {
                    (ConstantValue::X87(X87DoubleExtended::ZERO), Some(ConstantValue::X87(body.parse().ok()?)), ty)
                } else {
                    let (imag, _) = cst::imaginary_float_value(raw)?;
                    (ConstantValue::Float(0.0), Some(ConstantValue::Float(imag)), ty)
                }
            }
            AstExprData::Cast {
                target_type,
                expr: inner,
            } => {
                let target = self.type_id(Some(target_type), expr.line, expr.col)?;
                let Type::Complex(ty) = self.module.types[target] else {
                    return None;
                };
                let (real, rt, imag, it) = if let AstExprData::InitList(items) = &inner.data {
                    let [real, imag] = items.as_slice() else {
                        return None;
                    };
                    let (real, rt) = self.constant_value_in(real, scope)?;
                    let (imag, it) = self.constant_value_in(imag, scope)?;
                    (real, rt, imag, it)
                } else {
                    let (real, imag, source) = self.constexpr_complex_parts(inner, scope)?;
                    (
                        real,
                        source,
                        imag.unwrap_or(ConstantValue::Float(0.0)),
                        source,
                    )
                };
                return Some((
                    self.convert_constant(real, rt, ty)?,
                    Some(self.convert_constant(imag, it, ty)?),
                    ty,
                ));
            }
            AstExprData::Unary {
                op: op @ (5 | 6),
                operand,
                is_postfix: false,
            } => {
                let (real, imag, ty) = self.constexpr_complex_parts(operand, scope)?;
                if *op == 6 {
                    return Some((real, imag, ty));
                }
                let (real, imag) = match (real, imag?) {
                    (ConstantValue::Float(a), ConstantValue::Float(b)) =>
                        (ConstantValue::Float(-a), ConstantValue::Float(-b)),
                    (ConstantValue::Quad(a), ConstantValue::Quad(b)) =>
                        (ConstantValue::Quad(-a), ConstantValue::Quad(-b)),
                    (ConstantValue::X87(a), ConstantValue::X87(b)) =>
                        (ConstantValue::X87(-a), ConstantValue::X87(-b)),
                    _ => return None,
                };
                return Some((real, Some(imag), ty));
            }
            AstExprData::Binary { op, left, right } if matches!(op, 1 | 2 | 4 | 5) => {
                let (a, b, lhs) = self.constexpr_complex_parts(left, scope)?;
                let (c, d, rhs) = self.constexpr_complex_parts(right, scope)?;
                let ty = self.constant_arithmetic_type(lhs, rhs)?;
                if self.module.types[ty] == Type::CLongDouble && self.data_model.aapcs64 {
                    let part = |value, source| match self.convert_constant(value, source, ty)? {
                        ConstantValue::Quad(value) => Some(value),
                        _ => None,
                    };
                    let (a, c) = (part(a, lhs)?, part(c, rhs)?);
                    let b = match b { Some(value) => Some(part(value, lhs)?), None => None };
                    let d = match d { Some(value) => Some(part(value, rhs)?), None => None };
                    let (real, imag) = complex_wide(*op, a, b, c, d)?;
                    return Some((ConstantValue::Quad(real), Some(ConstantValue::Quad(imag)), ty));
                }
                if self.module.types[ty] == Type::CLongDouble && self.data_model.long_double_x87 {
                    let part = |value, source| match self.convert_constant(value, source, ty)? {
                        ConstantValue::X87(value) => Some(value),
                        _ => None,
                    };
                    let (a, c) = (part(a, lhs)?, part(c, rhs)?);
                    let b = match b { Some(value) => Some(part(value, lhs)?), None => None };
                    let d = match d { Some(value) => Some(part(value, rhs)?), None => None };
                    let (real, imag) = complex_wide(*op, a, b, c, d)?;
                    return Some((ConstantValue::X87(real), Some(ConstantValue::X87(imag)), ty));
                }
                let part = |value, source| match self.convert_constant(value, source, ty)? {
                    ConstantValue::Float(value) => Some(value),
                    _ => None,
                };
                let (a, c) = (part(a, lhs)?, part(c, rhs)?);
                let b = b.map(|value| part(value, lhs));
                let d = d.map(|value| part(value, rhs));
                let round = |value: f64| {
                    if self.module.types[ty] == Type::CFloat {
                        f64::from(value as f32)
                    } else {
                        value
                    }
                };
                let (real, imag) = match (op, b, d) {
                    (4, Some(b), Some(d)) => (a + c, b? + d?),
                    (4, Some(b), None) => (a + c, b?),
                    (4, None, Some(d)) => (a + c, d?),
                    (5, Some(b), Some(d)) => (a - c, b? - d?),
                    (5, Some(b), None) => (a - c, b?),
                    (5, None, Some(d)) => (a - c, -d?),
                    (1, Some(b), Some(d)) => {
                        // Clang ExprConstant.cpp, HandleComplexComplexMul: round each product before combining the components.
                        let (b, d) = (b?, d?);
                        (round(a * c) - round(b * d), round(a * d) + round(b * c))
                    }
                    (1, Some(b), None) => (a * c, b? * c),
                    (1, None, Some(d)) => (a * c, a * d?),
                    (2, b, Some(d)) => {
                        let b = match b {
                            Some(b) => b?,
                            None => 0.0,
                        };
                        let d = d?;
                        let magnitude = c.abs().max(d.abs());
                        if magnitude == 0.0 || ![a, b, c, d].into_iter().all(f64::is_finite) {
                            return None;
                        }
                        // Clang ExprConstant.cpp, HandleComplexComplexDiv: scale the divisor before squaring.
                        let exponent = |value: f64| ((value.to_bits() >> 52) as i32 & 0x7ff) - 1023;
                        let shift = if magnitude.is_subnormal() {
                            exponent(magnitude * 4503599627370496.0) - 52
                        } else {
                            exponent(magnitude)
                        };
                        let scale = |value: f64, shift: i32| {
                            let first = shift.clamp(-1022, 1023);
                            value * 2.0_f64.powi(first) * 2.0_f64.powi(shift - first)
                        };
                        let (c, d) = (round(scale(c, -shift)), round(scale(d, -shift)));
                        let divisor = round(round(c * c) + round(d * d));
                        let component = |x, y, subtract| {
                            let numerator = |x, y| {
                                let (left, right) = (round(x * c), round(y * d));
                                round(if subtract { left - right } else { left + right })
                            };
                            let value = numerator(x, y);
                            if value.is_finite() {
                                scale(round(value / divisor), -shift)
                            } else {
                                // Each normalized divisor component is below two in magnitude.
                                let value = numerator(round(x * 0.125), round(y * 0.125));
                                scale(round(value / divisor), 3 - shift)
                            }
                        };
                        (component(a, b, false), component(b, a, true))
                    }
                    (2, Some(b), None) => (a / c, b? / c),
                    _ => return None,
                };
                (
                    ConstantValue::Float(real),
                    Some(ConstantValue::Float(imag)),
                    ty,
                )
            }
            _ => return None,
        };
        let real = self.convert_constant(real, ty, ty)?;
        let imag = self.convert_constant(imag?, ty, ty)?;
        Some((real, Some(imag), ty))
    }

    fn build_init_node<'e>(
        &mut self,
        expr: &'e AstExpr,
        ty: usize,
        scope: Option<ConstantScope<'_>>,
    ) -> Option<InitNode<'e>> {
        let expected = self.module.types.get(ty).cloned()?;
        let expr = crate::without_parens(expr);
        match expected {
            Type::Complex(component) if matches!(&expr.data, AstExprData::InitList(items) if items.len() == 2) =>
            {
                let AstExprData::InitList(items) = &expr.data else {
                    unreachable!()
                };
                // Clang SemaInit.cpp, InitListChecker::CheckComplexType: convert the two components independently.
                let children = items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| {
                        self.build_init_node(item, component, scope)
                            .map(|node| (index, node))
                    })
                    .collect::<Option<_>>()?;
                Some(InitNode::Children(children))
            }
            Type::Struct { .. } => match &expr.data {
                AstExprData::InitList(items) => self
                    .build_aggregate_init_items(items, &expected, scope)
                    .map(InitNode::Children),
                _ => Some(InitNode::Expr(expr)),
            },
            Type::Array { element, length } => {
                let AstExprData::InitList(items) = &expr.data else {
                    if let AstExprData::String(value) = &expr.data {
                        return self
                            .initializer_string_bytes(value, element, length, expr.line, expr.col)
                            .map(|bytes| InitNode::Bytes(bytes, expr));
                    }
                    self.error(
                        expr.line,
                        expr.col,
                        "brace elision is outside the TUIR C3c slice; brace the aggregate subobject",
                    );
                    return None;
                };
                if length == 0 && !items.is_empty() {
                    self.error(
                        expr.line,
                        expr.col,
                        "a flexible array member may only be initialized with zero elements in the TUIR C3d slice",
                    );
                    return None;
                }
                // C11 6.7.9p14 allows a string literal to initialize a character
                // array, with a single pair of braces optional (`{"abcd"}`).
                // Clang strips exactly one brace level in
                // `clang/lib/Sema/SemaInit.cpp` (`InitListChecker::CheckArrayType`
                // / `CheckStringInit`); a second level is a scalar brace
                // ("braces around scalar initializer") and anything after the
                // string is an excess element
                // (`clang/test/Sema/array-init.c` cases `test2`/`test3`/`c3`).
                if self.is_char_like(element) {
                    if let Some(first) = items.first() {
                        // Parentheses around the literal are transparent, as
                        // they are for the unbraced path above.
                        let mut item = first;
                        while let AstExprData::Paren(inner) = &item.data {
                            item = inner;
                        }
                        if let AstExprData::String(value) = &item.data {
                            if items.len() > 1 {
                                self.error(
                                    items[1].line,
                                    items[1].col,
                                    "excess elements in char array initializer",
                                );
                                return None;
                            }
                            return self
                                .initializer_string_bytes(
                                    value, element, length, item.line, item.col,
                                )
                                .map(|bytes| InitNode::Bytes(bytes, expr));
                        }
                    }
                }
                self.build_aggregate_init_items(items, &expected, scope)
                    .map(InitNode::Children)
            }
            _ => {
                if let AstExprData::InitList(items) = &expr.data {
                    return match items.len() {
                        0 => Some(InitNode::Children(BTreeMap::new())),
                        1 => self.build_init_node(&items[0], ty, scope),
                        _ => {
                            self.error(
                                expr.line,
                                expr.col,
                                "excess elements in scalar initializer",
                            );
                            None
                        }
                    };
                }
                Some(InitNode::Expr(expr))
            }
        }
    }

    /// Decode a string literal used to initialize a whole character array,
    /// rejecting non-character targets and over-long literals. The bytes carry
    /// no implicit terminator; callers pad/zero per C 6.7.9p21.
    fn initializer_string_bytes(
        &mut self,
        value: &str,
        element: usize,
        length: u64,
        line: usize,
        col: usize,
    ) -> Option<Vec<u8>> {
        if !self.is_char_like(element) {
            self.error(
                line,
                col,
                "initializer-string requires a char array element in the TUIR C3c slice",
            );
            return None;
        }
        let bytes = ast::decode_string_bytes(value);
        if bytes.len() as u64 > length {
            self.error(line, col, cst::i18n::tuir_initializer_string_length());
            return None;
        }
        Some(bytes)
    }

    fn build_aggregate_init_items<'e>(
        &mut self,
        items: &'e [AstExpr],
        shape: &Type,
        scope: Option<ConstantScope<'_>>,
    ) -> Option<BTreeMap<usize, InitNode<'e>>> {
        let mut children = BTreeMap::new();
        let mut cursor = Self::next_init_child(shape, None).map(|index| vec![index]);
        for item in items {
            let (mut path, expr) = match &item.data {
                AstExprData::DesignatedInit { designators, expr } => (
                    self.initializer_designator_path(designators, expr, shape)?,
                    crate::without_parens(expr),
                ),
                _ => {
                    let Some(path) = cursor.take() else {
                        let message = match shape {
                            Type::Array { .. } => "excess elements in array initializer",
                            Type::Struct { is_union: true, .. } => {
                                "a union initializer may initialize only one member"
                            }
                            _ => "excess elements in struct initializer",
                        };
                        self.error(item.line, item.col, message);
                        return None;
                    };
                    (path, crate::without_parens(item))
                }
            };
            let mut ty = self.initializer_path_type(shape, &path)?;
            // Clang SemaInit.cpp, CheckSubElementType / CheckImplicitInitList:
            // descend only when an initializer cannot consume the whole subobject.
            while !matches!(expr.data, AstExprData::InitList(_)) {
                let target = &self.module.types[ty];
                match target {
                    Type::Array { element, .. }
                        if matches!(expr.data, AstExprData::String(_))
                            && self.is_char_like(*element) =>
                    {
                        break
                    }
                    Type::Struct { .. } => {
                        if self.initializer_expression_type(expr, scope) == Some(ty) {
                            break;
                        }
                    }
                    Type::Array { .. } => {}
                    _ => break,
                }
                let target = &self.module.types[ty];
                let Some(index) = Self::next_init_child(target, None) else {
                    let message = if matches!(target, Type::Array { length: 0, .. }) {
                        "a flexible array member may only be initialized with zero elements in the TUIR C3d slice"
                    } else {
                        "cannot elide braces for an empty aggregate initializer"
                    };
                    self.error(expr.line, expr.col, message);
                    return None;
                };
                path.push(index);
                ty = Self::initializer_child_type(target, index)?;
            }
            let node = self.build_init_node(expr, ty, scope)?;
            if self.emit_c {
                if !insert_node(&mut children, path[0], wrap_path(&path[1..], node)) {
                    self.error(
                        item.line,
                        item.col,
                        "duplicate initializer for the same subobject",
                    );
                    return None;
                }
            } else {
                self.insert_initializer_path(&mut children, shape, &path, node, false);
            }
            cursor = loop {
                let index = path.pop().unwrap();
                let parent = if path.is_empty() {
                    shape
                } else {
                    &self.module.types[self.initializer_path_type(shape, &path)?]
                };
                if let Some(next) = Self::next_init_child(parent, Some(index)) {
                    path.push(next);
                    break Some(path);
                }
                if path.is_empty() {
                    break None;
                }
            };
        }
        Some(children)
    }

    fn insert_initializer_path<'e>(
        &self,
        children: &mut BTreeMap<usize, InitNode<'e>>,
        shape: &Type,
        path: &[usize],
        node: InitNode<'e>,
        patch: bool,
    ) {
        let (&index, rest) = path.split_first().unwrap();
        if matches!(shape, Type::Struct { is_union: true, .. }) {
            children.retain(|member, _| *member == index);
        }
        // Clang SemaInit.cpp, UpdateStructuredListElement: replace the entire designated subobject.
        if rest.is_empty() {
            children.insert(index, node);
            return;
        }
        let entry = children.entry(index).or_insert_with(|| {
            if patch {
                InitNode::Patch(BTreeMap::new())
            } else {
                InitNode::Children(BTreeMap::new())
            }
        });
        // Clang SemaInit.cpp, CheckDesignatedInitializer: preserve the base on a partial override.
        Self::expand_string_init(entry);
        if let InitNode::Expr(base) = *entry {
            *entry = InitNode::Update(base, BTreeMap::new());
        }
        let (nested, patch) = match entry {
            InitNode::Children(children) => (children, false),
            InitNode::Update(_, changes) | InitNode::Patch(changes) => (changes, true),
            _ => unreachable!("designators descend only through aggregates"),
        };
        let ty = Self::initializer_child_type(shape, index).unwrap();
        self.insert_initializer_path(nested, &self.module.types[ty], rest, node, patch);
    }

    fn expand_string_init(node: &mut InitNode<'_>) {
        if let InitNode::Bytes(bytes, source) = node {
            *node = InitNode::Children(
                bytes
                    .iter()
                    .enumerate()
                    .map(|(index, &byte)| {
                        (
                            index,
                            InitNode::Constant(ConstantValue::Integer(i128::from(byte)), source),
                        )
                    })
                    .collect(),
            );
        }
    }

    fn merge_init_changes<'e>(
        &mut self,
        base: &mut InitNode<'e>,
        ty: usize,
        changes: BTreeMap<usize, InitNode<'e>>,
        scope: Option<ConstantScope<'_>>,
        constexpr: bool,
    ) -> Option<()> {
        Self::expand_string_init(base);
        if let InitNode::Expr(expr) = *base {
            if let AstExprData::Cast {
                target_type,
                expr: inner,
            } = &expr.data
            {
                if matches!(inner.data, AstExprData::InitList(_))
                    && self.type_id(Some(target_type), expr.line, expr.col)? == ty
                {
                    *base = self.build_init_node(inner, ty, scope)?;
                }
            }
            if constexpr && matches!(base, InitNode::Expr(_)) {
                self.evaluate_constexpr_init_node(base, ty, scope)?;
            }
            if !matches!(base, InitNode::Children(_)) {
                self.error(
                    expr.line,
                    expr.col,
                    "partial override requires a constant aggregate initializer",
                );
                return None;
            }
        }
        if let InitNode::Update(expr, existing) = base {
            let mut original = InitNode::Expr(expr);
            self.merge_init_changes(
                &mut original,
                ty,
                std::mem::take(existing),
                scope,
                constexpr,
            )?;
            *base = original;
        }
        let InitNode::Children(children) = base else {
            unreachable!("aggregate update base")
        };
        let shape = self.module.types[ty].clone();
        // CGExprConstant.cpp, VisitDesignatedInitUpdateExpr: overlay constants, leaving holes intact.
        for (index, change) in changes {
            if matches!(shape, Type::Struct { is_union: true, .. }) {
                // A partial update of an equally typed union member uses the same storage.
                if let InitNode::Patch(_) = change {
                    if !children.contains_key(&index) {
                        if let Some((previous, previous_init)) = children.pop_first() {
                            if Self::initializer_child_type(&shape, previous)
                                != Self::initializer_child_type(&shape, index)
                            {
                                let source = Self::init_node_source(&previous_init);
                                let (line, col) =
                                    source.map_or((0, 0), |expr| (expr.line, expr.col));
                                self.error(line, col, "constant partial override across differently typed union members is outside the TUIR slice");
                                return None;
                            }
                            children.insert(index, previous_init);
                        }
                    }
                }
                children.retain(|member, _| *member == index);
            }
            if let InitNode::Patch(nested) = change {
                let child_ty = Self::initializer_child_type(&shape, index).unwrap();
                let child = children
                    .entry(index)
                    .or_insert_with(|| InitNode::Children(BTreeMap::new()));
                self.merge_init_changes(child, child_ty, nested, scope, constexpr)?;
            } else {
                children.insert(index, change);
            }
        }
        Some(())
    }

    fn init_node_source<'e>(node: &InitNode<'e>) -> Option<&'e AstExpr> {
        match node {
            InitNode::Expr(expr)
            | InitNode::Constant(_, expr)
            | InitNode::Bytes(_, expr)
            | InitNode::Update(expr, _) => Some(expr),
            InitNode::Children(children) | InitNode::Patch(children) => {
                children.values().find_map(Self::init_node_source)
            }
        }
    }

    fn initializer_expression_type(
        &mut self,
        expr: &AstExpr,
        scope: Option<ConstantScope<'_>>,
    ) -> Option<usize> {
        if let AstExprData::Cast { target_type, .. } = &expr.data {
            return self.type_id(Some(target_type), expr.line, expr.col);
        }
        match scope {
            Some(scope) => self.unevaluated_operand_type(expr, scope.names, scope.locals),
            None => self.unevaluated_operand_type(expr, &HashMap::new(), &HashMap::new()),
        }
    }

    fn next_init_child(shape: &Type, previous: Option<usize>) -> Option<usize> {
        let start = previous.map_or(0, |index| index + 1);
        match shape {
            Type::Array { length, .. } => ((start as u64) < *length).then_some(start),
            Type::Struct {
                fields, is_union, ..
            } if !is_union || previous.is_none() => fields
                .iter()
                .enumerate()
                .skip(start)
                .find(|(_, field)| !field.name.is_empty() || field.bit_width.is_none())
                .map(|(index, _)| index),
            _ => None,
        }
    }

    fn initializer_child_type(shape: &Type, index: usize) -> Option<usize> {
        match shape {
            Type::Array { element, .. } => Some(*element),
            Type::Struct { fields, .. } => Some(fields.get(index)?.ty),
            _ => None,
        }
    }

    fn initializer_path_type(&self, root: &Type, path: &[usize]) -> Option<usize> {
        let (first, rest) = path.split_first()?;
        let mut ty = Self::initializer_child_type(root, *first)?;
        for &index in rest {
            ty = Self::initializer_child_type(self.module.types.get(ty)?, index)?;
        }
        Some(ty)
    }

    fn initializer_designator_path(
        &mut self,
        designators: &[AstDesignator],
        expr: &AstExpr,
        shape: &Type,
    ) -> Option<Vec<usize>> {
        let (path, child_ty) = match (&designators[0], shape) {
            (AstDesignator::Member(name), Type::Struct { .. }) => {
                let ty = self.intern_type(shape.clone());
                let Some(path) = self.member_path(ty, name) else {
                    self.error(
                        expr.line,
                        expr.col,
                        cst::i18n::tuir_struct_missing_field(name),
                    );
                    return None;
                };
                let child_ty = self.path_type(ty, &path)?;
                (path, child_ty)
            }
            (AstDesignator::Index(key), Type::Array { element, length }) => {
                let Some(index) = self.constant_int(key) else {
                    self.error(
                        key.line,
                        key.col,
                        "array designator is not a constant expression in the TUIR C3c slice",
                    );
                    return None;
                };
                if index < 0 || index as u64 >= *length {
                    self.error(
                        key.line,
                        key.col,
                        format!("array designator index {index} is out of bounds"),
                    );
                    return None;
                }
                (vec![index as usize], *element)
            }
            (AstDesignator::Member(_), _) => {
                self.error(
                    expr.line,
                    expr.col,
                    "member designator requires a struct subobject",
                );
                return None;
            }
            (AstDesignator::Index(_), _) => {
                self.error(
                    expr.line,
                    expr.col,
                    "array designator requires an array subobject",
                );
                return None;
            }
        };
        let mut path = path;
        if designators.len() > 1 {
            let child = self.module.types.get(child_ty)?.clone();
            path.extend(self.initializer_designator_path(&designators[1..], expr, &child)?);
        }
        Some(path)
    }

    /// Field-index path for a member name, descending into anonymous
    /// aggregates; `None` when no such member exists.
    pub(super) fn member_path(&self, ty: usize, name: &str) -> Option<Vec<usize>> {
        match self.find_field_path(ty, name) {
            Ok(Some(path)) => Some(path.into_iter().map(|(_, index)| index).collect()),
            _ => None,
        }
    }

    /// Type of the subobject at `path` below `ty`.
    pub(super) fn path_type(&self, ty: usize, path: &[usize]) -> Option<usize> {
        let mut current = ty;
        for index in path {
            let Type::Struct { fields, .. } = self.module.types.get(current)? else {
                return None;
            };
            current = fields.get(*index)?.ty;
        }
        Some(current)
    }

    fn top_level_items(
        &mut self,
        children: &BTreeMap<usize, InitNode<'_>>,
        ty: usize,
        expr: &AstExpr,
        file_scope: bool,
    ) -> Option<Vec<GlobalItem>> {
        match self.module.types.get(ty).cloned()? {
            Type::Struct {
                fields, is_union, ..
            } => {
                if is_union {
                    return self
                        .union_item(children, &fields, expr, file_scope)
                        .map(|item| vec![item]);
                }
                let mut items = Vec::with_capacity(fields.len());
                for (index, field) in fields.iter().enumerate() {
                    let node = children.get(&index);
                    items.push(self.struct_field_item(node, field, expr, file_scope)?);
                }
                Some(items)
            }
            Type::Array { element, length } => {
                let mut items = Vec::with_capacity(length as usize);
                for index in 0..length as usize {
                    items.push(self.materialize_item(
                        children.get(&index),
                        element,
                        true,
                        expr,
                        file_scope,
                    )?);
                }
                Some(items)
            }
            Type::Complex(_) => self
                .materialize_complex_parts(children, ty, expr, file_scope)
                .map(|item| vec![item]),
            _ => {
                if children.is_empty() {
                    return Some(vec![GlobalItem::Zero]);
                }
                self.materialize_item(children.get(&0), ty, false, expr, file_scope)
                    .map(|item| vec![item])
            }
        }
    }

    fn union_item(
        &mut self,
        children: &BTreeMap<usize, InitNode<'_>>,
        fields: &[tuir::StructField],
        expr: &AstExpr,
        file_scope: bool,
    ) -> Option<GlobalItem> {
        if children.len() > 1 {
            self.error(
                expr.line,
                expr.col,
                "a union initializer may initialize only one member",
            );
            return None;
        }
        let Some((&member, node)) = children.first_key_value() else {
            return Some(GlobalItem::Zero);
        };
        let value = self.struct_field_item(Some(node), &fields[member], expr, file_scope)?;
        if member == 0 && !matches!(value, GlobalItem::Union { .. }) {
            Some(value)
        } else {
            Some(GlobalItem::Union {
                member,
                value: Box::new(value),
            })
        }
    }

    fn struct_field_item(
        &mut self,
        node: Option<&InitNode<'_>>,
        field: &tuir::StructField,
        expr: &AstExpr,
        file_scope: bool,
    ) -> Option<GlobalItem> {
        if matches!(
            self.module.types.get(field.ty),
            Some(Type::Array { length: 0, .. })
        ) {
            match node {
                None => return Some(GlobalItem::Zero),
                Some(InitNode::Children(children)) if children.is_empty() => {
                    return Some(GlobalItem::Zero)
                }
                Some(_) => {
                    self.error(
                        expr.line,
                        expr.col,
                        "a flexible array member may only be initialized with zero elements in the TUIR C3d slice",
                    );
                    return None;
                }
            }
        }
        self.materialize_item(node, field.ty, true, expr, file_scope)
    }

    fn materialize_item(
        &mut self,
        node: Option<&InitNode<'_>>,
        ty: usize,
        in_aggregate: bool,
        expr: &AstExpr,
        file_scope: bool,
    ) -> Option<GlobalItem> {
        match node {
            None => Some(GlobalItem::Zero),
            Some(InitNode::Bytes(bytes, _)) => self.materialize_bytes(bytes, ty),
            Some(InitNode::Constant(value, _)) => Some(self.constexpr_item(*value, ty)),
            Some(InitNode::Update(base, changes)) => {
                let mut merged = InitNode::Expr(base);
                self.merge_init_changes(&mut merged, ty, changes.clone(), None, false)?;
                self.materialize_item(Some(&merged), ty, in_aggregate, expr, file_scope)
            }
            Some(InitNode::Patch(_)) => unreachable!("patch must belong to an update"),
            Some(InitNode::Expr(expr)) => {
                if self.is_aggregate_type(ty) {
                    self.error(
                        expr.line,
                        expr.col,
                        "brace elision is outside the TUIR C3c slice; brace the aggregate subobject",
                    );
                    return None;
                }
                self.constant_item(expr, ty, in_aggregate, file_scope)
            }
            Some(InitNode::Children(children)) => {
                if children.is_empty() {
                    return Some(GlobalItem::Zero);
                }
                match self.module.types.get(ty).cloned()? {
                    Type::Struct {
                        fields, is_union, ..
                    } => {
                        if is_union {
                            return self.union_item(children, &fields, expr, file_scope).map(
                                |item| {
                                    if matches!(item, GlobalItem::Union { .. }) {
                                        item
                                    } else {
                                        GlobalItem::Aggregate(vec![item])
                                    }
                                },
                            );
                        }
                        let mut items = Vec::with_capacity(fields.len());
                        for (index, field) in fields.iter().enumerate() {
                            let node = children.get(&index);
                            items.push(self.struct_field_item(node, field, expr, file_scope)?);
                        }
                        Some(GlobalItem::Aggregate(items))
                    }
                    Type::Array { element, length } => {
                        let mut items = Vec::with_capacity(length as usize);
                        for index in 0..length as usize {
                            items.push(self.materialize_item(
                                children.get(&index),
                                element,
                                true,
                                expr,
                                file_scope,
                            )?);
                        }
                        Some(GlobalItem::Aggregate(items))
                    }
                    Type::Complex(_) => {
                        self.materialize_complex_parts(children, ty, expr, file_scope)
                    }
                    _ => {
                        self.materialize_item(children.get(&0), ty, in_aggregate, expr, file_scope)
                    }
                }
            }
        }
    }

    fn materialize_complex_parts(
        &mut self,
        children: &BTreeMap<usize, InitNode<'_>>,
        ty: usize,
        expr: &AstExpr,
        file_scope: bool,
    ) -> Option<GlobalItem> {
        let Type::Complex(component) = self.module.types[ty] else {
            unreachable!()
        };
        if children.is_empty() {
            return Some(GlobalItem::Zero);
        }
        let real = self.materialize_item(children.get(&0), component, true, expr, file_scope)?;
        let imaginary =
            self.materialize_item(children.get(&1), component, true, expr, file_scope)?;
        Some(GlobalItem::Aggregate(vec![real, imaginary]))
    }

    fn materialize_bytes(&mut self, bytes: &[u8], ty: usize) -> Option<GlobalItem> {
        let Some(Type::Array { element, length }) = self.module.types.get(ty).cloned() else {
            return None;
        };
        if !self.is_char_like(element) || bytes.len() as u64 > length {
            return None;
        }
        let mut items = bytes
            .iter()
            .map(|byte| GlobalItem::I32(*byte as i32))
            .collect::<Vec<_>>();
        items.resize(length as usize, GlobalItem::Zero);
        Some(GlobalItem::Aggregate(items))
    }

    fn bytes_items(&mut self, bytes: &[u8], ty: usize, expr: &AstExpr) -> Option<Vec<GlobalItem>> {
        let Some(Type::Array { element, length }) = self.module.types.get(ty).cloned() else {
            self.error(
                expr.line,
                expr.col,
                "initializer-string requires a char array in the TUIR C3c slice",
            );
            return None;
        };
        if !self.is_char_like(element) {
            self.error(
                expr.line,
                expr.col,
                "initializer-string requires a char array element in the TUIR C3c slice",
            );
            return None;
        }
        if bytes.len() as u64 > length {
            self.error(
                expr.line,
                expr.col,
                "initializer-string is too long for the array",
            );
            return None;
        }
        let mut items = bytes
            .iter()
            .map(|byte| GlobalItem::I32(*byte as i32))
            .collect::<Vec<_>>();
        items.resize(length as usize, GlobalItem::Zero);
        Some(items)
    }

    // ── Constant initializers ───────────────────────────────────────────────

    fn constant_item(
        &mut self,
        expr: &AstExpr,
        ty: usize,
        in_aggregate: bool,
        file_scope: bool,
    ) -> Option<GlobalItem> {
        let ty = self.module.atomic_element(ty).unwrap_or(ty);
        let expected = self.module.types.get(ty).cloned()?;
        match expected {
            Type::Complex(component) => {
                if matches!(
                    &crate::without_parens(expr).data,
                    AstExprData::FuncCall {
                        name,
                        callee: None,
                        ..
                    } if name == "__builtin_complex" && !self.emit_c
                ) {
                    let Some((real, Some(imaginary), source)) =
                        self.constexpr_complex_parts(expr, None)
                    else {
                        self.error(
                            expr.line,
                            expr.col,
                            "complex static initializer is not a supported constant expression",
                        );
                        return None;
                    };
                    let real = self.convert_constant(real, source, component)?;
                    let imaginary = self.convert_constant(imaginary, source, component)?;
                    return Some(GlobalItem::Aggregate(vec![
                        self.constexpr_item(real, component),
                        self.constexpr_item(imaginary, component),
                    ]));
                }
                let (literal, negative) = match &crate::without_parens(expr).data {
                    AstExprData::Unary { op: 5, operand, .. } => {
                        (crate::without_parens(operand), true)
                    }
                    _ => (crate::without_parens(expr), false),
                };
                if let AstExprData::FloatRaw(raw) = &literal.data {
                    let (_, suffix) = cst::imaginary_float_parts(raw)?;
                    if (self.data_model.aapcs64 || self.data_model.long_double_x87)
                        && (self.module.types[component] == Type::CLongDouble
                            || matches!(suffix, Some(b'l' | b'L')))
                    {
                        let (real, imag, source) = self.constexpr_complex_parts(expr, None)?;
                        let real = self.convert_constant(real, source, component)?;
                        let imag = self.convert_constant(imag?, source, component)?;
                        return Some(GlobalItem::Aggregate(vec![
                            self.constexpr_item(real, component),
                            self.constexpr_item(imag, component),
                        ]));
                    }
                    let (value, _) = cst::imaginary_float_value(raw)?;
                    // clang/lib/CodeGen/CGExprComplex.cpp, VisitImaginaryLiteral
                    // and VisitUnaryMinus: negate both components, including zero.
                    let (real, imaginary) = if negative {
                        (-0.0, -value)
                    } else {
                        (0.0, value)
                    };
                    let item = |value: f64| {
                        if self.module.types[component] == Type::CFloat {
                            GlobalItem::F32((value as f32).to_bits())
                        } else {
                            GlobalItem::F64(value.to_bits())
                        }
                    };
                    let narrowed = self.module.types[component] == Type::CFloat;
                    if !value.is_finite() || (narrowed && !(value as f32).is_finite()) {
                        self.error(
                            expr.line,
                            expr.col,
                            cst::i18n::tuir_nonfinite_float_initializer(),
                        );
                        return None;
                    }
                    return Some(GlobalItem::Aggregate(vec![item(real), item(imaginary)]));
                }
                if let AstExprData::Cast {
                    target_type,
                    expr: inner,
                } = &crate::without_parens(expr).data
                {
                    if matches!(inner.data, AstExprData::InitList(_)) {
                        let source = self.type_id(Some(target_type), expr.line, expr.col)?;
                        if let Type::Complex(source_component) = self.module.types[source] {
                            if source != ty {
                                let GlobalItem::Aggregate(parts) =
                                    self.constant_item(expr, source, in_aggregate, file_scope)?
                                else {
                                    return Some(GlobalItem::Zero);
                                };
                                let parts = parts.into_iter().map(|part| {
                                    let value = self.constexpr_item_value(&part, source_component)?;
                                    let value = self.convert_constant(value, source_component, component)?;
                                    Some(self.constexpr_item(value, component))
                                }).collect::<Option<Vec<_>>>()?;
                                return Some(GlobalItem::Aggregate(parts));
                            }
                        }
                        if source == ty {
                            let node = self.build_init_node(inner, ty, None)?;
                            return self.materialize_item(
                                Some(&node),
                                ty,
                                in_aggregate,
                                expr,
                                file_scope,
                            );
                        }
                    }
                }
                let real = self.constant_item(expr, component, true, file_scope)?;
                Some(GlobalItem::Aggregate(vec![real, GlobalItem::Zero]))
            }
            Type::Bool => {
                let value = self
                    .constant_value(expr)
                    .and_then(|(value, source)| self.convert_constant(value, source, ty));
                let Some(ConstantValue::Integer(value)) = value else {
                    self.error(
                        expr.line,
                        expr.col,
                        "initializer is not a boolean constant expression",
                    );
                    return None;
                };
                Some(GlobalItem::I32(value as i32))
            }
            Type::CFloat => {
                let (value, source) = self.constant_value(expr)?;
                let ConstantValue::Float(value) = self.convert_constant(value, source, ty)? else {
                    return None;
                };
                let value = value as f32;
                if !value.is_finite() {
                    self.error(
                        expr.line,
                        expr.col,
                        cst::i18n::tuir_nonfinite_float_initializer(),
                    );
                    return None;
                }
                Some(GlobalItem::F32(value.to_bits()))
            }
            Type::CLongDouble if self.data_model.aapcs64 => {
                let (value, source) = self.constant_value(expr)?;
                let ConstantValue::Quad(value) = self.convert_constant(value, source, ty)? else {
                    return None;
                };
                Some(GlobalItem::F128(value.to_bits()))
            }
            Type::CLongDouble if self.data_model.long_double_x87 => {
                let (value, source) = self.constant_value(expr)?;
                let ConstantValue::X87(value) = self.convert_constant(value, source, ty)? else {
                    return None;
                };
                Some(GlobalItem::F80(value.to_bits()))
            }
            Type::CDouble | Type::CLongDouble => {
                let value = self.constant_float(expr)?;
                if !value.is_finite() {
                    self.error(
                        expr.line,
                        expr.col,
                        cst::i18n::tuir_nonfinite_float_initializer(),
                    );
                    return None;
                }
                Some(GlobalItem::F64(value.to_bits()))
            }
            Type::Pointer(_) => self.constant_pointer_item(expr, ty, file_scope),
            Type::Nullptr if self.nullptr_constant(expr) => Some(GlobalItem::Zero),
            Type::Function(_) if in_aggregate && self.emit_c => {
                if self.is_zero_constant(expr) {
                    Some(GlobalItem::Zero)
                } else {
                    self.error(
                        expr.line,
                        expr.col,
                        "function-pointer struct fields are layout-only: only null initialization is in the TUIR C3c slice",
                    );
                    None
                }
            }
            Type::Function(_) => self.constant_pointer_item(expr, ty, file_scope),
            other if other.is_integer() => {
                let value = self
                    .constant_value(expr)
                    .and_then(|(value, source)| self.convert_constant(value, source, ty));
                let Some(ConstantValue::Integer(value)) = value else {
                    self.error(
                        expr.line,
                        expr.col,
                        "initializer is not an integer constant expression in the TUIR C3c slice",
                    );
                    return None;
                };
                Some(integer_item(value, &other, self.data_model))
            }
            _ => {
                self.error(
                    expr.line,
                    expr.col,
                    "aggregate subobject requires a braced initializer in the TUIR C3c slice",
                );
                None
            }
        }
    }

    fn constant_pointer_item(
        &mut self,
        expr: &AstExpr,
        ty: usize,
        file_scope: bool,
    ) -> Option<GlobalItem> {
        if self.is_zero_constant(expr) {
            return Some(GlobalItem::Zero);
        }
        match &expr.data {
            AstExprData::Paren(inner) => self.constant_pointer_item(inner, ty, file_scope),
            AstExprData::Cast {
                target_type,
                expr: inner,
            } => {
                let Some(target) = self.type_id(Some(target_type), expr.line, expr.col) else {
                    return None;
                };
                if !matches!(
                    self.module.types.get(target),
                    Some(Type::Pointer(_) | Type::Function(_))
                ) {
                    self.error(
                        expr.line,
                        expr.col,
                        "pointer initializer cast target is not a pointer type",
                    );
                    return None;
                }
                self.constant_pointer_item(inner, target, file_scope)
            }
            AstExprData::String(value) => {
                let Some(Type::Pointer(pointee)) = self.module.types.get(ty).cloned() else {
                    self.error(
                        expr.line,
                        expr.col,
                        "initializer-string requires a character pointer target",
                    );
                    return None;
                };
                if !self.is_char_like(pointee)
                    && self.module.types.get(pointee) != Some(&Type::Void)
                {
                    self.error(
                        expr.line,
                        expr.col,
                        "initializer-string requires a character pointer target",
                    );
                    return None;
                }
                let global = self.intern_bytes_global(value, expr);
                Some(GlobalItem::Address(GlobalRef::Global(global)))
            }
            AstExprData::FuncCall {
                name,
                callee: None,
                args,
                ..
            } if name == "__builtin___CFStringMakeConstantString" => {
                let (global, pointer) = self.intern_cfstring(expr, args)?;
                if ty != pointer
                    && !matches!(self.module.types.get(ty), Some(Type::Pointer(pointee)) if self.module.types[*pointee] == Type::Void)
                {
                    self.error(
                        expr.line,
                        expr.col,
                        "incompatible CFSTR pointer initializer",
                    );
                    return None;
                }
                Some(GlobalItem::Address(GlobalRef::Global(global)))
            }
            AstExprData::VarRef { name, .. } => self.address_of_name(expr, name, ty, file_scope),
            AstExprData::Unary {
                op: 4,
                operand,
                is_postfix: false,
            } => {
                let mut target = operand.as_ref();
                while let AstExprData::Paren(inner) = &target.data {
                    target = inner;
                }
                match &target.data {
                    AstExprData::VarRef { name, .. } => {
                        self.address_of_name(expr, name, ty, file_scope)
                    }
                    AstExprData::Cast {
                        target_type,
                        expr: init,
                    } if !self.emit_c && matches!(init.data, AstExprData::InitList(_)) => {
                        self.compound_literal_address(target, target_type, init, ty, file_scope)
                    }
                    _ => {
                        self.error(
                            expr.line,
                            expr.col,
                            "address arithmetic and subobject relocations are outside the TUIR C3c slice",
                        );
                        None
                    }
                }
            }
            _ => {
                self.error(
                    expr.line,
                    expr.col,
                    "pointer initializer is not a null pointer constant or a static address in the TUIR C3c slice",
                );
                None
            }
        }
    }

    fn compound_literal_address(
        &mut self,
        expr: &AstExpr,
        target_type: &AstType,
        init: &AstExpr,
        pointer: usize,
        file_scope: bool,
    ) -> Option<GlobalItem> {
        if !file_scope {
            self.error(
                expr.line,
                expr.col,
                "address of a block-scope compound literal is not a static initializer",
            );
            return None;
        }
        let ty = self.object_type_id(target_type, Some(init), expr.line, expr.col)?;
        if self.module.atomic_element(ty).is_some()
            || !matches!(
                self.module.types[pointer], Type::Pointer(pointee)
                    if pointee == ty || self.module.types[pointee] == Type::Void
            )
        {
            self.error(
                expr.line,
                expr.col,
                "incompatible compound literal address for this initializer",
            );
            return None;
        }
        let init = self.build_global_initializer(init, ty, true)?;
        // Clang CGExprConstant.cpp, tryEmitGlobalCompoundLiteral: give the literal
        // its own internal object with a constant initializer and a stable address.
        let index = self.module.globals.len();
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        self.module.globals.push(Global {
            data: GlobalData::Symbol(GlobalSymbol {
                name: format!("__tuzo.compound.{index}"),
                ty,
                linkage: Linkage::Internal,
                thread_local: false,
                align: None,
                init,
            }),
            origin,
        });
        Some(GlobalItem::Address(GlobalRef::Global(index)))
    }

    fn address_of_name(
        &mut self,
        expr: &AstExpr,
        name: &str,
        ty: usize,
        file_scope: bool,
    ) -> Option<GlobalItem> {
        let local = (!file_scope)
            .then(|| self.static_initializer_locals.get(name).copied())
            .flatten();
        let index = if let Some(Some(index)) = local {
            index
        } else if local.is_none() {
            if let Some(callee) = self.function_index(name) {
                return self
                    .check_arc_function_address(callee, expr)
                    .then_some(GlobalItem::Address(GlobalRef::Function(callee)));
            }
            // Header static definitions are lowered lazily in their own scope.
            if self.header_static_functions.contains(name) {
                let scope = std::mem::take(&mut self.static_initializer_locals);
                let callee = self.compile_header_static(name, expr);
                self.static_initializer_locals = scope;
                return Some(GlobalItem::Address(GlobalRef::Function(callee?)));
            }
            if let Some(entry) = self.globals.get(name).copied() {
                entry.index
            } else if self.header_globals.contains_key(name) {
                self.ensure_header_global(name, expr.line, expr.col, expr.end_line, expr.end_col)?
            } else {
                self.error(
                    expr.line,
                    expr.col,
                    format!("`{name}` is not a static object or function address"),
                );
                return None;
            }
        } else {
            self.error(
                expr.line,
                expr.col,
                format!("`{name}` is not a static object or function address"),
            );
            return None;
        };
        let target_ty = match &self.module.globals[index].data {
            GlobalData::Symbol(symbol) => symbol.ty,
            GlobalData::Extern(symbol) => symbol.ty,
            GlobalData::Bytes(_) | GlobalData::CfString { .. } => return None,
        };
        let compatible = match self.module.types.get(ty) {
            Some(Type::Pointer(pointee)) => {
                *pointee == target_ty
                    || self.module.types.get(*pointee) == Some(&Type::Void)
                    || matches!(
                        self.module.types.get(target_ty),
                        Some(Type::Array { element, .. }) if *element == *pointee
                    )
            }
            Some(Type::Function(_)) => false,
            _ => false,
        };
        if !compatible {
            self.error(
                expr.line,
                expr.col,
                format!("`{name}` has an incompatible address for this initializer"),
            );
            return None;
        }
        if self.module.atomic_element(target_ty).is_some() {
            self.error(
                expr.line,
                expr.col,
                "addresses of `_Atomic` objects are not permitted in static initializers",
            );
            return None;
        }
        Some(GlobalItem::Address(GlobalRef::Global(index)))
    }

    /// Address and object type of a file-scope object visible in this TU.
    pub(crate) fn global_lvalue(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        name: &str,
    ) -> Option<(Operand, usize)> {
        let entry = self.globals.get(name).copied()?;
        let ty = match &self.module.globals[entry.index].data {
            GlobalData::Symbol(symbol) => symbol.ty,
            GlobalData::Extern(symbol) => symbol.ty,
            GlobalData::Bytes(_) | GlobalData::CfString { .. } => return None,
        };
        let pointer = self.pointer_type(ty);
        let address =
            self.emit_global_address(function_id, function, entry.index, pointer, expr)?;
        if entry.volatile {
            if let Operand::Value(id) = &address {
                self.volatile_locals.insert(*id);
            }
        }
        Some((address, ty))
    }

    pub(crate) fn ensure_header_global(
        &mut self,
        name: &str,
        line: usize,
        col: usize,
        end_line: usize,
        end_col: usize,
    ) -> Option<usize> {
        if let Some(index) = self.module.globals.iter().position(
            |global| matches!(&global.data, GlobalData::Extern(symbol) if symbol.name == name),
        ) {
            return Some(index);
        }
        let header = self.header_globals.get(name).cloned()?;
        match header {
            crate::HeaderGlobal::Declared {
                ty,
                line,
                col,
                attributes,
            } => {
                if let Some(attribute) = crate::rejected_attribute(&attributes, name) {
                    self.error(
                        line,
                        col,
                        format!(
                            "header object `{name}` carries attribute `{attribute}`, which is outside the TUIR C2 slice"
                        ),
                    );
                    return None;
                }
                let ty = self.type_id(Some(&ty), line, col)?;
                self.module.globals.push(Global {
                    data: GlobalData::Extern(ExternGlobal {
                        weak: false,
                        name: name.to_string(),
                        ty,
                        thread_local: false,
                    }),
                    origin: Some(self.node_origin(line, col, end_line, end_col)),
                });
                Some(self.module.globals.len() - 1)
            }
            crate::HeaderGlobal::Alias { target } => {
                self.ensure_header_global(&target, line, col, end_line, end_col)
            }
            crate::HeaderGlobal::CallDeref { .. } | crate::HeaderGlobal::CastInteger { .. } => {
                self.error(
                    line,
                    col,
                    format!("header macro `{name}` is not a static address"),
                );
                None
            }
            crate::HeaderGlobal::Unsupported { message } => {
                self.error(line, col, message);
                None
            }
        }
    }

    pub(crate) fn intern_bytes_global(&mut self, value: &str, expr: &AstExpr) -> usize {
        let mut bytes = ast::decode_string_bytes(value);
        bytes.push(0);
        if let Some(id) = self
            .module
            .globals
            .iter()
            .position(|global| global.bytes() == Some(&bytes[..]))
        {
            return id;
        }
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        self.module.globals.push(Global {
            data: GlobalData::Bytes(bytes),
            origin,
        });
        self.module.globals.len() - 1
    }

    pub(crate) fn constant_int(&mut self, expr: &AstExpr) -> Option<i64> {
        self.constant_int_in(expr, None)
    }

    pub(super) fn constant_int_in(
        &mut self,
        expr: &AstExpr,
        scope: Option<ConstantScope<'_>>,
    ) -> Option<i64> {
        match self.constant_value_in(expr, scope)?.0 {
            ConstantValue::Integer(value) => i64::try_from(value).ok(),
            ConstantValue::Float(_) | ConstantValue::Quad(_) | ConstantValue::X87(_) | ConstantValue::Null => None,
        }
    }

    fn constant_float(&mut self, expr: &AstExpr) -> Option<f64> {
        let (value, ty) = self.constant_value(expr)?;
        match value {
            ConstantValue::Null => None,
            _ => Some(self.constant_as_float(value, ty)),
        }
    }

    fn constant_as_float(&self, value: ConstantValue, ty: usize) -> f64 {
        match value {
            ConstantValue::Float(value) => value,
            ConstantValue::Quad(value) => {
                let double: Double = value.convert(&mut false).value;
                f64::from_bits(double.to_bits() as u64)
            }
            ConstantValue::X87(value) => {
                let double: Double = value.convert(&mut false).value;
                f64::from_bits(double.to_bits() as u64)
            }
            ConstantValue::Null => 0.0,
            ConstantValue::Integer(value) if self.module.types[ty].is_unsigned_integer_kind() => {
                value as u128 as f64
            }
            ConstantValue::Integer(value) => value as f64,
        }
    }

    pub(super) fn convert_constant(
        &self,
        value: ConstantValue,
        source: usize,
        target: usize,
    ) -> Option<ConstantValue> {
        let ty = &self.module.types[target];
        if matches!(ty, Type::Pointer(_) | Type::Function(_) | Type::Nullptr) {
            return matches!(value, ConstantValue::Null | ConstantValue::Integer(0))
                .then_some(ConstantValue::Null);
        }
        if matches!(value, ConstantValue::Null) && *ty != Type::Bool {
            return None;
        }
        if *ty == Type::CLongDouble && self.data_model.aapcs64 {
            let quad = match value {
                ConstantValue::Quad(value) => value,
                ConstantValue::Float(value) => Double::from_bits(value.to_bits().into()).convert(&mut false).value,
                ConstantValue::Integer(value) if self.module.types[source].is_unsigned_integer_kind() => Quad::from_u128(value as u128).value,
                ConstantValue::Integer(value) => Quad::from_i128(value).value,
                ConstantValue::X87(value) => value.convert(&mut false).value,
                ConstantValue::Null => return None,
            };
            return Some(ConstantValue::Quad(quad));
        }
        if *ty == Type::CLongDouble && self.data_model.long_double_x87 {
            let extended = match value {
                ConstantValue::X87(value) => value,
                ConstantValue::Quad(value) => value.convert(&mut false).value,
                ConstantValue::Float(value) => Double::from_bits(value.to_bits().into()).convert(&mut false).value,
                ConstantValue::Integer(value) if self.module.types[source].is_unsigned_integer_kind() => X87DoubleExtended::from_u128(value as u128).value,
                ConstantValue::Integer(value) => X87DoubleExtended::from_i128(value).value,
                ConstantValue::Null => return None,
            };
            return Some(ConstantValue::X87(extended));
        }
        if ty.is_float() {
            let rounded = match (ty, value) {
                (Type::CFloat, ConstantValue::Integer(n))
                    if self.module.types[source].is_unsigned_integer_kind() =>
                {
                    (n as u128 as f32) as f64
                }
                (Type::CFloat, ConstantValue::Integer(n)) => (n as f32) as f64,
                (Type::CFloat, ConstantValue::Float(n)) => (n as f32) as f64,
                (Type::CFloat, ConstantValue::Quad(n)) => {
                    let single: Single = n.convert(&mut false).value;
                    f32::from_bits(single.to_bits() as u32) as f64
                }
                (Type::CFloat, ConstantValue::X87(n)) => {
                    let single: Single = n.convert(&mut false).value;
                    f32::from_bits(single.to_bits() as u32) as f64
                }
                _ => self.constant_as_float(value, source),
            };
            return Some(ConstantValue::Float(rounded));
        }
        if *ty == Type::Bool {
            return Some(ConstantValue::Integer(i128::from(
                !value.is_zero(),
            )));
        }
        let (_, bits, unsigned) = integer_shape(ty, self.data_model)?;
        let value = match value {
            ConstantValue::Integer(value) => {
                let source_ty = &self.module.types[source];
                let source_bits = integer_bits(value, source_ty, self.data_model)?;
                let numeric = if source_ty.is_unsigned_integer_kind() {
                    source_bits
                } else {
                    integer_from_bits(source_bits, source_ty, self.data_model)? as u128
                };
                integer_from_bits(numeric & integer_mask(bits), ty, self.data_model)?
            }
            ConstantValue::Null => return None,
            ConstantValue::Quad(value) => {
                let mut exact = false;
                let result = if unsigned {
                    value.to_u128_r(bits as usize, Round::TowardZero, &mut exact)
                } else {
                    value.to_i128_r(bits as usize, Round::TowardZero, &mut exact).map(|n| n as u128)
                };
                if result.status.contains(Status::INVALID_OP) {
                    return None;
                }
                integer_from_bits(result.value & integer_mask(bits), ty, self.data_model)?
            }
            ConstantValue::X87(value) => {
                let mut exact = false;
                let result = if unsigned {
                    value.to_u128_r(bits as usize, Round::TowardZero, &mut exact)
                } else {
                    value.to_i128_r(bits as usize, Round::TowardZero, &mut exact).map(|n| n as u128)
                };
                if result.status.contains(Status::INVALID_OP) {
                    return None;
                }
                integer_from_bits(result.value & integer_mask(bits), ty, self.data_model)?
            }
            ConstantValue::Float(value) => {
                let truncated = value.trunc();
                let bound = 2f64.powi(if unsigned { bits } else { bits - 1 } as i32);
                if !value.is_finite()
                    || truncated < if unsigned { 0.0 } else { -bound }
                    || truncated >= bound
                {
                    return None;
                }
                let raw = if unsigned {
                    truncated as u128
                } else {
                    truncated as i128 as u128
                };
                integer_from_bits(raw, ty, self.data_model)?
            }
        };
        Some(ConstantValue::Integer(value))
    }

    pub(super) fn constexpr_initializer(
        &mut self,
        expr: &AstExpr,
        target: usize,
        scope: Option<ConstantScope<'_>>,
    ) -> Option<ConstantValue> {
        let expr = match self.build_init_node(expr, target, scope)? {
            InitNode::Expr(expr) => expr,
            InitNode::Children(_) if self.is_pointer_constant_type(target) => {
                return Some(ConstantValue::Null)
            }
            InitNode::Children(_) if self.module.types[target].is_float() => {
                return Some(ConstantValue::Float(0.0))
            }
            InitNode::Children(_) => return Some(ConstantValue::Integer(0)),
            InitNode::Bytes(..)
            | InitNode::Constant(..)
            | InitNode::Update(..)
            | InitNode::Patch(_) => unreachable!("unresolved scalar initializer"),
        };
        let Some((value, source)) = self.constant_value_in(expr, scope) else {
            self.error(
                expr.line,
                expr.col,
                "constexpr initializer requires a supported constant expression",
            );
            return None;
        };
        let null_constant = if self.is_pointer_constant_type(target) && source != target {
            self.constexpr_integer_zero(expr, scope)
                || self.constexpr_void_null(expr, source, scope)
        } else {
            false
        };
        let value = self.constexpr_scalar(value, source, target, null_constant);
        if value.is_none() {
            self.error(
                expr.line,
                expr.col,
                cst::i18n::tuir_constexpr_initializer_type(),
            );
        }
        value
    }

    pub(super) fn emit_constexpr_value(
        &mut self,
        function_id: usize,
        function: &mut Function,
        value: ConstantValue,
        ty: usize,
        expr: &AstExpr,
    ) -> Option<Operand> {
        match value {
            ConstantValue::Integer(value) if self.module.types[ty] == Type::Bool => {
                Some(Operand::Bool(value != 0))
            }
            ConstantValue::Integer(value) => {
                let kind = &self.module.types[ty];
                let text = if kind.is_unsigned_integer_kind() {
                    integer_bits(value, kind, self.data_model)?.to_string()
                } else {
                    integer_from_bits(integer_bits(value, kind, self.data_model)?, kind, self.data_model)?.to_string()
                };
                self.emit_int_const(function_id, function, ty, text, expr)
            }
            ConstantValue::Float(value) => {
                let magnitude = value.abs();
                let operand = self.emit_float_const(
                    function_id,
                    function,
                    ty,
                    format!("{magnitude:e}"),
                    expr,
                )?;
                if value.is_sign_negative() {
                    self.emit_float_neg(function_id, function, operand, ty, expr)
                } else {
                    Some(operand)
                }
            }
            ConstantValue::Quad(value) => {
                let bits = value.abs().to_bits();
                let exponent = ((bits >> 112) as i32 & 0x7fff) - 16383;
                let fraction = bits & ((1u128 << 112) - 1);
                let magnitude = if exponent == -16383 {
                    format!("0x0.{fraction:028x}p-16382")
                } else if value.is_finite() {
                    format!("0x1.{fraction:028x}p{exponent}")
                } else {
                    return None;
                };
                let operand = self.emit_float_const(function_id, function, ty, magnitude, expr)?;
                if value.is_negative() {
                    self.emit_float_neg(function_id, function, operand, ty, expr)
                } else {
                    Some(operand)
                }
            }
            ConstantValue::X87(value) => {
                if !value.is_finite() {
                    return None;
                }
                let bits = value.abs().to_bits();
                let exponent = ((bits >> 64) as i32 & 0x7fff).max(1) - 16383;
                let significand = bits as u64;
                let magnitude = format!("0x{significand:x}p{}", exponent - 63);
                let operand = self.emit_float_const(function_id, function, ty, magnitude, expr)?;
                if value.is_negative() {
                    self.emit_float_neg(function_id, function, operand, ty, expr)
                } else {
                    Some(operand)
                }
            }
            ConstantValue::Null => self.emit_null_pointer(function_id, function, ty, expr),
        }
    }

    pub(super) fn constexpr_item(&self, value: ConstantValue, ty: usize) -> GlobalItem {
        let kind = &self.module.types[ty];
        match value {
            ConstantValue::Null => GlobalItem::Zero,
            ConstantValue::Integer(value) if *kind == Type::Bool => GlobalItem::I32(value as i32),
            ConstantValue::Integer(value) => integer_item(value, kind, self.data_model),
            ConstantValue::Float(value) if *kind == Type::CFloat => {
                GlobalItem::F32((value as f32).to_bits())
            }
            ConstantValue::Float(value) => GlobalItem::F64(value.to_bits()),
            ConstantValue::Quad(value) => GlobalItem::F128(value.to_bits()),
            ConstantValue::X87(value) => GlobalItem::F80(value.to_bits()),
        }
    }

    fn is_pointer_constant_type(&self, ty: usize) -> bool {
        matches!(
            self.module.types[ty],
            Type::Pointer(_) | Type::Function(_) | Type::Nullptr
        )
    }

    // clang/lib/AST/ExprConstant.cpp, VisitGenericSelectionExpr: evaluate only the selected association.
    fn select_constant_generic<'b>(
        &mut self,
        expr: &'b AstExpr,
        scope: Option<ConstantScope<'_>>,
    ) -> Option<&'b AstExpr> {
        if let Some(scope) = scope {
            self.select_generic(expr, scope.names, scope.locals)
        } else {
            self.select_generic(expr, &HashMap::new(), &HashMap::new())
        }
    }

    fn constexpr_integer_zero(&mut self, expr: &AstExpr, scope: Option<ConstantScope<'_>>) -> bool {
        self.constexpr_integer_operands(expr, scope)
            && matches!(self.constant_value_in(expr, scope), Some((ConstantValue::Integer(0), ty))
                if self.module.types[ty].is_integer() || self.module.types[ty] == Type::Bool)
    }

    pub(super) fn constexpr_integer_operands(
        &mut self,
        expr: &AstExpr,
        scope: Option<ConstantScope<'_>>,
    ) -> bool {
        let expr = crate::without_parens(expr);
        match &expr.data {
            AstExprData::Int(_) => expr.kind == ast::AstExprKind::Int,
            AstExprData::Generic { .. } if !self.emit_c => self
                .select_constant_generic(expr, scope)
                .is_some_and(|selected| self.constexpr_integer_operands(selected, scope)),
            AstExprData::Char(_)
            | AstExprData::Bool(_)
            | AstExprData::Sizeof { .. }
            | AstExprData::Alignof(_) => true,
            AstExprData::FuncCall {
                name, callee: None, ..
            } if name == "__builtin_clzll" && !self.emit_c => {
                self.constant_value_in(expr, scope).is_some()
            }
            AstExprData::VarRef { .. } => matches!(
                self.constant_value_in(expr, scope),
                Some((ConstantValue::Integer(_), _))
            ),
            AstExprData::Cast {
                target_type,
                expr: inner,
            } => {
                self.type_id(Some(target_type), expr.line, expr.col)
                    .is_some_and(|ty| {
                        self.module.types[ty].is_integer() || self.module.types[ty] == Type::Bool
                    })
                    && (matches!(crate::without_parens(inner).data, AstExprData::Float(_))
                        || self.constexpr_integer_operands(inner, scope))
            }
            AstExprData::Unary {
                op: 5..=8,
                operand,
                is_postfix: false,
            } => self.constexpr_integer_operands(operand, scope),
            AstExprData::Binary {
                op: 1..=18,
                left,
                right,
            } => {
                self.constexpr_integer_operands(left, scope)
                    && self.constexpr_integer_operands(right, scope)
            }
            AstExprData::Ternary { cond, then, else_ } => {
                self.constexpr_integer_operands(cond, scope)
                    && self.constexpr_integer_operands(then, scope)
                    && self.constexpr_integer_operands(else_, scope)
            }
            _ => false,
        }
    }

    fn constexpr_void_null(
        &mut self,
        expr: &AstExpr,
        ty: usize,
        scope: Option<ConstantScope<'_>>,
    ) -> bool {
        if !matches!(self.module.types[ty], Type::Pointer(to) if self.module.types[to] == Type::Void)
        {
            return false;
        }
        let expr = crate::without_parens(expr);
        if matches!(expr.data, AstExprData::Generic { .. }) && !self.emit_c {
            return self
                .select_constant_generic(expr, scope)
                .is_some_and(|selected| self.constexpr_void_null(selected, ty, scope));
        }
        let AstExprData::Cast {
            target_type,
            expr: inner,
        } = &expr.data
        else {
            return false;
        };
        !target_type.is_const
            && !target_type.is_volatile
            && self.constexpr_integer_zero(inner, scope)
    }

    fn constexpr_scalar(
        &self,
        value: ConstantValue,
        source: usize,
        target: usize,
        null_constant: bool,
    ) -> Option<ConstantValue> {
        let src = &self.module.types[source];
        let dst = &self.module.types[target];
        if matches!(dst, Type::Pointer(_) | Type::Function(_) | Type::Nullptr)
            && source != target
            && !(null_constant
                || (*src == Type::Nullptr && *dst != Type::Nullptr)
                || matches!((dst, src), (Type::Pointer(to), Type::Pointer(_)) if self.module.types[*to] == Type::Void))
        {
            return None;
        }
        let converted = self.convert_constant(value, source, target)?;
        match (value, converted) {
            (ConstantValue::Quad(_), ConstantValue::Quad(_)) => return Some(converted),
            (ConstantValue::Quad(from), ConstantValue::Float(_)) => {
                let mut loses = false;
                if *dst == Type::CFloat {
                    let _: Single = from.convert(&mut loses).value;
                } else {
                    let _: Double = from.convert(&mut loses).value;
                }
                return (!loses).then_some(converted);
            }
            (ConstantValue::Quad(_), _) => return None,
            (ConstantValue::Float(_), ConstantValue::Quad(_)) => return Some(converted),
            (ConstantValue::Integer(n), ConstantValue::Quad(_)) => {
                let rounded = if src.is_unsigned_integer_kind() {
                    Quad::from_u128(n as u128)
                } else {
                    Quad::from_i128(n)
                };
                return (!rounded.status.contains(Status::INEXACT)).then_some(converted);
            }
            (ConstantValue::X87(_), ConstantValue::X87(_)) => return Some(converted),
            (ConstantValue::X87(from), ConstantValue::Float(_)) => {
                let mut loses = false;
                if *dst == Type::CFloat {
                    let _: Single = from.convert(&mut loses).value;
                } else {
                    let _: Double = from.convert(&mut loses).value;
                }
                return (!loses).then_some(converted);
            }
            (ConstantValue::X87(_), _) => return None,
            (ConstantValue::Float(_), ConstantValue::X87(_)) => return Some(converted),
            (ConstantValue::Integer(n), ConstantValue::X87(_)) => {
                let rounded = if src.is_unsigned_integer_kind() {
                    X87DoubleExtended::from_u128(n as u128)
                } else {
                    X87DoubleExtended::from_i128(n)
                };
                return (!rounded.status.contains(Status::INEXACT)).then_some(converted);
            }
            _ => {}
        }
        use ast::{ConstexprNumber as Number, ConstexprNumericType as NumericType};
        let exact = match (value, converted) {
            (_, ConstantValue::Null) => true,
            (ConstantValue::Null, ConstantValue::Integer(_)) => {
                *src == Type::Nullptr && *dst == Type::Bool
            }
            (value, converted) => {
                if matches!(value, ConstantValue::Float(_))
                    && matches!(converted, ConstantValue::Integer(_))
                {
                    return None;
                }
                let number = match value {
                    ConstantValue::Integer(n) => {
                        let bits = integer_bits(n, src, self.data_model)?;
                        if src.is_unsigned_integer_kind() {
                            Number::Unsigned(bits)
                        } else {
                            Number::Signed(integer_from_bits(bits, src, self.data_model)?)
                        }
                    }
                    ConstantValue::Float(n) => Number::Float(n),
                    ConstantValue::Null | ConstantValue::Quad(_) | ConstantValue::X87(_) => return None,
                };
                let target = match dst {
                    Type::CFloat => NumericType::Float32,
                    Type::CDouble | Type::CLongDouble => NumericType::Float64,
                    Type::Bool => NumericType::Integer {
                        bits: 1,
                        unsigned: true,
                    },
                    _ => {
                        let (_, bits, unsigned) = integer_shape(dst, self.data_model)?;
                        NumericType::Integer { bits, unsigned }
                    }
                };
                number.exactly_representable_in(target)
            }
        };
        exact.then_some(converted)
    }

    pub(super) fn is_constexpr_scalar(&self, ty: usize) -> bool {
        let kind = &self.module.types[ty];
        kind.is_integer()
            || kind.is_float()
            || matches!(
                kind,
                Type::Bool | Type::Pointer(_) | Type::Function(_) | Type::Nullptr
            )
    }

    fn constant_conditional_type(
        &mut self,
        then: &AstExpr,
        else_: &AstExpr,
        scope: ConstantScope<'_>,
    ) -> Option<usize> {
        let lhs = self.constant_operand_type(then, scope)?;
        let rhs = self.constant_operand_type(else_, scope)?;
        if let Some(ty) = self.constant_arithmetic_type(lhs, rhs) {
            return Some(ty);
        }
        let pointer =
            |ty: &Type| matches!(ty, Type::Pointer(_) | Type::Function(_) | Type::Nullptr);
        if lhs == rhs && pointer(&self.module.types[lhs]) {
            return Some(lhs);
        }
        for (ptr, other, expr) in [(lhs, rhs, else_), (rhs, lhs, then)] {
            if pointer(&self.module.types[ptr])
                && self.module.types[ptr] != Type::Nullptr
                && (self.module.types[other] == Type::Nullptr
                    || self.constexpr_void_null(expr, other, Some(scope))
                    || ((self.module.types[other].is_integer()
                        || self.module.types[other] == Type::Bool)
                        && self.constexpr_integer_zero(expr, Some(scope))))
            {
                return Some(ptr);
            }
        }
        if let (Type::Pointer(a), Type::Pointer(b)) =
            (&self.module.types[lhs], &self.module.types[rhs])
        {
            if self.module.types[*a] == Type::Void {
                return Some(lhs);
            }
            if self.module.types[*b] == Type::Void {
                return Some(rhs);
            }
        }
        None
    }

    fn constant_arithmetic_type(&mut self, lhs: usize, rhs: usize) -> Option<usize> {
        let integer = |ty: &Type| ty.is_integer() || *ty == Type::Bool;
        let left = &self.module.types[lhs];
        let right = &self.module.types[rhs];
        match (left.is_float(), right.is_float()) {
            (true, true) => self.common_float_type(lhs, rhs),
            (true, false) if integer(right) => Some(lhs),
            (false, true) if integer(left) => Some(rhs),
            (false, false) if integer(left) && integer(right) => {
                self.usual_arithmetic_type(lhs, rhs)
            }
            _ => None,
        }
    }

    pub(super) fn constant_operand_type(
        &mut self,
        expr: &AstExpr,
        scope: ConstantScope<'_>,
    ) -> Option<usize> {
        match &expr.data {
            AstExprData::Paren(inner) => self.constant_operand_type(inner, scope),
            AstExprData::PropRef {
                obj,
                name,
                is_arrow: false,
                ..
            } => {
                let owner = self.constant_operand_type(obj, scope)?;
                let path = self.member_path(owner, name)?;
                self.path_type(owner, &path)
            }
            AstExprData::Subscript { object, .. } => {
                let owner = self.constant_operand_type(object, scope)?;
                match self.module.types[owner] {
                    Type::Array { element, .. } | Type::Pointer(element) => Some(element),
                    _ => None,
                }
            }
            AstExprData::Ternary { then, else_, .. } => {
                self.constant_conditional_type(then, else_, scope)
            }
            AstExprData::Unary {
                op: 4,
                operand,
                is_postfix: false,
            } => {
                let ty = self.constant_operand_type(operand, scope)?;
                Some(self.pointer_type(ty))
            }
            AstExprData::Binary {
                op: 8..=13 | 17 | 18,
                ..
            } => Some(self.intern_type(Type::CInt)),
            AstExprData::Binary {
                op: 6 | 7, left, ..
            }
            | AstExprData::Unary {
                op: 5..=7,
                operand: left,
                is_postfix: false,
            } => {
                let ty = self.constant_operand_type(left, scope)?;
                Some(self.promote_integer(ty))
            }
            AstExprData::Unary { op: 8, .. } => Some(self.intern_type(Type::CInt)),
            AstExprData::Binary {
                op: 1..=5 | 14..=16,
                left,
                right,
            } => {
                let lhs = self.constant_operand_type(left, scope)?;
                let rhs = self.constant_operand_type(right, scope)?;
                self.constant_arithmetic_type(lhs, rhs)
            }
            AstExprData::Sizeof { .. } | AstExprData::Alignof(_) => {
                Some(self.intern_type(Type::CULong))
            }
            AstExprData::Int(_) if expr.kind == ast::AstExprKind::Nullptr => {
                Some(self.intern_type(Type::Nullptr))
            }
            AstExprData::Int(value) => {
                let fallback = if i32::try_from(*value).is_ok() {
                    Type::CInt
                } else {
                    Type::CLongLong
                };
                self.literal_type(expr, fallback, Type::is_integer)
            }
            AstExprData::VarRef { name, .. }
                if name != "true"
                    && name != "false"
                    && !scope.locals.contains_key(name)
                    && !scope.names.contains_key(name) =>
            {
                if let Some(constant) = self.local_enum_constant(name).cloned() {
                    return self.enum_integer_type(
                        constant.underlying.as_ref(),
                        constant.fallback,
                        expr.line,
                        expr.col,
                    );
                }
                if let Some(entry) = self.globals.get(name) {
                    if let GlobalData::Symbol(symbol) = &self.module.globals[entry.index].data {
                        return Some(symbol.ty);
                    }
                }
                if let Some(constant) = self.enum_constants.get(name).cloned() {
                    return self.enum_integer_type(
                        constant.underlying.as_ref(),
                        constant.fallback,
                        expr.line,
                        expr.col,
                    );
                }
                self.unevaluated_operand_type(expr, scope.names, scope.locals)
            }
            AstExprData::FuncCall {
                name, callee: None, ..
            } if !scope.locals.contains_key(name) && !scope.names.contains_key(name) => {
                if let Some(index) = self.function_index(name) {
                    return Some(self.module.functions[index].signature.result);
                }
                if let Some(ty) = self
                    .header_functions
                    .get(name)
                    .and_then(|prototype| prototype.return_type.clone())
                {
                    return self.type_id(Some(&ty), expr.line, expr.col);
                }
                self.unevaluated_operand_type(expr, scope.names, scope.locals)
            }
            _ => self.unevaluated_operand_type(expr, scope.names, scope.locals),
        }
    }

    fn constexpr_subobject<'e>(
        &mut self,
        expr: &'e AstExpr,
        scope: Option<ConstantScope<'_>>,
        path: &mut Vec<usize>,
    ) -> Option<(&'e str, usize)> {
        match &crate::without_parens(expr).data {
            AstExprData::PropRef {
                obj,
                name,
                is_arrow: false,
                ..
            } => {
                let (root, owner) = self.constexpr_subobject(obj, scope, path)?;
                let member = self.member_path(owner, name)?;
                let ty = self.path_type(owner, &member)?;
                path.extend(member);
                Some((root, ty))
            }
            AstExprData::Subscript { object, key } => {
                let (root, owner) = self.constexpr_subobject(object, scope, path)?;
                let Type::Array { element, length } = self.module.types[owner] else {
                    return None;
                };
                let (ConstantValue::Integer(index), _) = self.constant_value_in(key, scope)? else {
                    return None;
                };
                if index < 0 || index as u64 >= length {
                    return None;
                }
                path.push(index as usize);
                Some((root, element))
            }
            AstExprData::VarRef { name, .. } => {
                if let Some(scope) = scope {
                    if scope.initializing == Some(name) || scope.names.contains_key(name) {
                        return None;
                    }
                    if let Some((_, ty)) = scope.locals.get(name) {
                        return Some((name, *ty));
                    }
                }
                let entry = self.globals.get(name)?;
                let GlobalData::Symbol(symbol) = &self.module.globals[entry.index].data else {
                    return None;
                };
                Some((name, symbol.ty))
            }
            _ => None,
        }
    }

    fn constexpr_subobject_value(
        &mut self,
        expr: &AstExpr,
        scope: Option<ConstantScope<'_>>,
    ) -> Option<(ConstantValue, usize)> {
        let (item, ty) = self.constexpr_subobject_item(expr, scope)?;
        self.constexpr_item_value(&item, ty)
            .map(|value| (value, ty))
    }

    fn constexpr_subobject_item(
        &mut self,
        expr: &AstExpr,
        scope: Option<ConstantScope<'_>>,
    ) -> Option<(GlobalItem, usize)> {
        let mut path = Vec::new();
        let (name, ty) = self.constexpr_subobject(expr, scope, &mut path)?;
        let (mut owner, mut item, mut items) = match scope.and_then(|scope| scope.locals.get(name))
        {
            Some((Operand::Value(id), owner)) => {
                (*owner, self.local_constexpr_aggregates.get(id)?, None)
            }
            Some(_) => return None,
            None => {
                let entry = self
                    .globals
                    .get(name)
                    .filter(|entry| entry.constexpr_evaluated)?;
                let GlobalData::Symbol(symbol) = &self.module.globals[entry.index].data else {
                    return None;
                };
                match symbol.init.as_slice() {
                    [item @ GlobalItem::Union { .. }]
                        if matches!(
                            self.module.types[symbol.ty],
                            Type::Struct { is_union: true, .. }
                        ) =>
                    {
                        (symbol.ty, item, None)
                    }
                    items => (symbol.ty, &GlobalItem::Zero, Some(items)),
                }
            }
        };
        for index in path {
            owner = match &self.module.types[owner] {
                Type::Array { element, .. } => *element,
                Type::Struct {
                    fields, is_union, ..
                } => {
                    if *is_union {
                        let active = match item {
                            GlobalItem::Union { member, .. } => *member,
                            _ => 0,
                        };
                        if index != active {
                            return None;
                        }
                    }
                    fields[index].ty
                }
                _ => return None,
            };
            item = if let Some(children) = items.take() {
                children.get(index)?
            } else {
                match item {
                    GlobalItem::Union { value, .. } => value,
                    GlobalItem::Aggregate(children) => children.get(index)?,
                    GlobalItem::Zero => &GlobalItem::Zero,
                    _ => return None,
                }
            };
        }
        Some((
            items.map_or_else(
                || item.clone(),
                |items| GlobalItem::Aggregate(items.to_vec()),
            ),
            ty,
        ))
    }

    fn constexpr_copy_node<'e>(
        &self,
        item: &GlobalItem,
        ty: usize,
        source: &'e AstExpr,
    ) -> Option<InitNode<'e>> {
        if self.is_constexpr_scalar(ty) {
            return Some(InitNode::Constant(
                self.constexpr_item_value(item, ty)?,
                source,
            ));
        }
        let mut children = BTreeMap::new();
        if let GlobalItem::Aggregate(items) = item {
            for (index, item) in items.iter().enumerate() {
                if matches!(item, GlobalItem::Zero) {
                    continue;
                }
                let child_ty = match &self.module.types[ty] {
                    Type::Struct { fields, .. } => fields.get(index)?.ty,
                    Type::Array { element, .. } => *element,
                    _ => return None,
                };
                children.insert(index, self.constexpr_copy_node(item, child_ty, source)?);
            }
        } else if let GlobalItem::Union { member, value } = item {
            let Type::Struct { fields, .. } = &self.module.types[ty] else {
                return None;
            };
            let node = self.constexpr_copy_node(value, fields[*member].ty, source)?;
            children.insert(*member, node);
        } else if !matches!(item, GlobalItem::Zero) {
            return None;
        }
        Some(InitNode::Children(children))
    }

    pub(super) fn is_evaluated_constexpr_global(&self, name: &str) -> bool {
        self.globals
            .get(name)
            .is_some_and(|entry| entry.constexpr_evaluated)
    }

    fn constexpr_item_value(&self, item: &GlobalItem, ty: usize) -> Option<ConstantValue> {
        let value = match item {
            GlobalItem::Zero if self.is_pointer_constant_type(ty) => ConstantValue::Null,
            GlobalItem::Zero if self.module.types[ty].is_float() => ConstantValue::Float(0.0),
            GlobalItem::Zero => ConstantValue::Integer(0),
            GlobalItem::I32(value) => ConstantValue::Integer(i128::from(*value)),
            GlobalItem::I64(value) => ConstantValue::Integer(*value as i128),
            GlobalItem::I128(value) => ConstantValue::Integer(*value as i128),
            GlobalItem::F32(bits) => ConstantValue::Float(f64::from(f32::from_bits(*bits))),
            GlobalItem::F64(bits) => ConstantValue::Float(f64::from_bits(*bits)),
            GlobalItem::F128(bits) => ConstantValue::Quad(Quad::from_bits(*bits)),
            GlobalItem::F80(bits) => ConstantValue::X87(X87DoubleExtended::from_bits(*bits)),
            _ => return None,
        };
        self.convert_constant(value, ty, ty)
    }

    fn constant_value(&mut self, expr: &AstExpr) -> Option<(ConstantValue, usize)> {
        self.constant_value_in(expr, None)
    }

    pub(super) fn constant_value_in(
        &mut self,
        expr: &AstExpr,
        scope: Option<ConstantScope<'_>>,
    ) -> Option<(ConstantValue, usize)> {
        let (value, ty) = match &expr.data {
            AstExprData::FuncCall {
                name,
                args,
                callee: None,
                ..
            } if name == "__c11_atomic_is_lock_free" && self.supports_atomic_lock_free_query() => {
                let [size] = args.as_slice() else { return None };
                self.atomic_size_is_always_lock_free(size, scope)?;
                (ConstantValue::Integer(1), self.bool_type_id())
            }
            AstExprData::FuncCall {
                name,
                args,
                callee: None,
                ..
            } if name == "__builtin_offsetof" && !self.emit_c => {
                let names = HashMap::new();
                let locals = HashMap::new();
                let scope = scope.unwrap_or(ConstantScope {
                    names: &names,
                    locals: &locals,
                    initializing: None,
                });
                let (mut offset, indices) = self.offset_of(args, expr, scope)?;
                for (index, size) in indices {
                    let (ConstantValue::Integer(value), _) =
                        self.constant_value_in(index, Some(scope))?
                    else {
                        return None;
                    };
                    offset = offset.checked_add(u64::try_from(value).ok()?.checked_mul(size)?)?;
                }
                (
                    ConstantValue::Integer(i128::from(i64::try_from(offset).ok()?)),
                    self.intern_type(Type::CULong),
                )
            }
            AstExprData::FuncCall {
                name,
                args,
                callee: None,
                ..
            } if name == "__builtin_clzll" && !self.emit_c => {
                let [argument] = args.as_slice() else {
                    return None;
                };
                if self.globals.contains_key(name)
                    || scope.is_some_and(|scope| {
                        scope.names.contains_key(name)
                            || scope.locals.contains_key(name)
                            || self.is_block_free_name(scope.names, scope.locals, name)
                    })
                {
                    return None;
                }
                let (value, source_type) = self.constant_value_in(argument, scope)?;
                let kind = &self.module.types[source_type];
                if !(kind.is_integer() || kind.is_float() || *kind == Type::Bool) {
                    return None;
                }
                let target_type = self.intern_type(Type::CULongLong);
                let ConstantValue::Integer(bits) =
                    self.convert_constant(value, source_type, target_type)?
                else {
                    return None;
                };
                if bits == 0 {
                    return None;
                }
                (
                    ConstantValue::Integer(i128::from((bits as u64).leading_zeros())),
                    self.intern_type(Type::CInt),
                )
            }
            AstExprData::FuncCall {
                name,
                args,
                callee: None,
                ..
            } if name == "__builtin_types_compatible_p" && !self.emit_c => {
                let names = HashMap::new();
                let locals = HashMap::new();
                let scope = scope.unwrap_or(ConstantScope {
                    names: &names,
                    locals: &locals,
                    initializing: None,
                });
                let value = self.types_compatible(args, expr, scope.names, scope.locals)?;
                (
                    ConstantValue::Integer(i128::from(value)),
                    self.intern_type(Type::CInt),
                )
            }
            AstExprData::Int(_) if expr.kind == ast::AstExprKind::Nullptr => {
                return Some((ConstantValue::Null, self.intern_type(Type::Nullptr)));
            }
            AstExprData::Generic { .. } if !self.emit_c => {
                let selected = self.select_constant_generic(expr, scope)?;
                return self.constant_value_in(selected, scope);
            }
            AstExprData::Int(value) | AstExprData::Char(value) => {
                let fallback = if i32::try_from(*value).is_ok() {
                    Type::CInt
                } else {
                    Type::CLongLong
                };
                let ty = self.literal_type(expr, fallback, Type::is_integer)?;
                (ConstantValue::Integer(i128::from(*value)), ty)
            }
            AstExprData::Bool(value) => (
                ConstantValue::Integer(i128::from(*value)),
                self.intern_type(Type::Bool),
            ),
            AstExprData::Float(value) => {
                let ty = self.literal_type(expr, Type::CDouble, Type::is_float)?;
                (ConstantValue::Float(*value), ty)
            }
            AstExprData::FloatRaw(raw) if cst::imaginary_float_parts(raw).is_none() => {
                let text = raw.strip_suffix(['l', 'L'])?;
                let ty = self.intern_type(Type::CLongDouble);
                let value = if self.data_model.aapcs64 {
                    ConstantValue::Quad(text.parse().ok()?)
                } else if self.data_model.long_double_x87 {
                    ConstantValue::X87(text.parse().ok()?)
                } else {
                    let value: Double = text.parse().ok()?;
                    ConstantValue::Float(f64::from_bits(value.to_bits() as u64))
                };
                (value, ty)
            }
            AstExprData::Sizeof {
                type_expr,
                expr: operand,
            } => {
                if operand.is_none() && self.array_has_vla_element(type_expr) {
                    return None;
                }
                let empty_names = HashMap::new();
                let empty_locals = HashMap::new();
                let scope = scope.unwrap_or(ConstantScope {
                    names: &empty_names,
                    locals: &empty_locals,
                    initializing: None,
                });
                let fixed_type = if operand.is_none() && type_expr.is_array {
                    let (fixed_type, runtime_bound) =
                        self.resolve_array_bounds(type_expr, scope, ArrayBounds::Local)?;
                    if !runtime_bound.is_empty() {
                        return None;
                    }
                    fixed_type
                } else {
                    None
                };
                let source = self.size_operand_type(
                    operand.as_deref(),
                    fixed_type.as_ref().unwrap_or(type_expr),
                    expr,
                    scope.names,
                    scope.locals,
                )?;
                if self.variable_rows.contains_key(&source) {
                    return None;
                }
                let (size, _) =
                    tuir::type_size_align(&self.module, source, self.data_model)?;
                (
                    ConstantValue::Integer(i128::from(size)),
                    self.intern_type(Type::CULong),
                )
            }
            AstExprData::Alignof(type_expr) => {
                let names = HashMap::new();
                let locals = HashMap::new();
                let scope = scope.unwrap_or(ConstantScope {
                    names: &names,
                    locals: &locals,
                    initializing: None,
                });
                let source = self.alignment_type_id(type_expr, expr.line, expr.col, scope)?;
                let (_, align) =
                    tuir::type_size_align(&self.module, source, self.data_model)?;
                (
                    ConstantValue::Integer(i128::from(align)),
                    self.intern_type(Type::CULong),
                )
            }
            AstExprData::PropRef {
                is_arrow: false, ..
            }
            | AstExprData::Subscript { .. } => {
                return self.constexpr_subobject_value(expr, scope);
            }
            AstExprData::VarRef { name, .. } => {
                if let Some(scope) = scope {
                    if scope.initializing == Some(name) {
                        return None;
                    }
                    if let Some((address, ty)) = scope.locals.get(name) {
                        let Operand::Value(address) = address else {
                            return None;
                        };
                        return Some((*self.local_constants.get(address)?, *ty));
                    }
                    if scope.names.contains_key(name) {
                        return None;
                    }
                }
                if let Some(constant) = self.local_enum_constant(name).cloned() {
                    let ty = self.enum_integer_type(
                        constant.underlying.as_ref(),
                        constant.fallback,
                        expr.line,
                        expr.col,
                    )?;
                    return Some((ConstantValue::Integer(i128::from(constant.value)), ty));
                }
                if let Some(entry) = self.globals.get(name) {
                    if !entry.constexpr_evaluated {
                        return None;
                    }
                    let GlobalData::Symbol(symbol) = &self.module.globals[entry.index].data else {
                        return None;
                    };
                    let [item] = symbol.init.as_slice() else {
                        return None;
                    };
                    return Some((self.constexpr_item_value(item, symbol.ty)?, symbol.ty));
                }
                let constant = self.enum_constants.get(name)?.clone();
                let ty = self.enum_integer_type(
                    constant.underlying.as_ref(),
                    constant.fallback,
                    expr.line,
                    expr.col,
                )?;
                (ConstantValue::Integer(i128::from(constant.value)), ty)
            }
            AstExprData::Paren(inner) => return self.constant_value_in(inner, scope),
            AstExprData::Ternary { cond, then, else_ } => {
                let empty_names = HashMap::new();
                let empty_locals = HashMap::new();
                let operand_scope = scope.unwrap_or(ConstantScope {
                    names: &empty_names,
                    locals: &empty_locals,
                    initializing: None,
                });
                let target = self.constant_conditional_type(then, else_, operand_scope)?;
                let (test, _) = self.constant_value_in(cond, scope)?;
                let selected = if !test.is_zero() {
                    then
                } else {
                    else_
                };
                let (value, source) = self.constant_value_in(selected, scope)?;
                return Some((self.convert_constant(value, source, target)?, target));
            }
            AstExprData::Cast {
                target_type,
                expr: inner,
            } => {
                let (value, source) = self.constant_value_in(inner, scope)?;
                let target = self.type_id(Some(target_type), expr.line, expr.col)?;
                if (self.module.types[target] == Type::Nullptr
                    && self.module.types[source] != Type::Nullptr
                    && !self.constexpr_integer_zero(inner, scope)
                    && !self.constexpr_void_null(inner, source, scope))
                    || (self.is_pointer_constant_type(target)
                        && matches!(value, ConstantValue::Integer(0))
                        && !self.constexpr_integer_zero(inner, scope))
                {
                    return None;
                }
                return Some((self.convert_constant(value, source, target)?, target));
            }
            AstExprData::Unary {
                op,
                operand,
                is_postfix: false,
            } => {
                let (value, source) = self.constant_value_in(operand, scope)?;
                if *op == 8 {
                    return Some((
                        ConstantValue::Integer(i128::from(
                            value.is_zero(),
                        )),
                        self.intern_type(Type::CInt),
                    ));
                }
                let ty = self.promote_integer(source);
                let value = self.convert_constant(value, source, ty)?;
                let value = match (op, value) {
                    (5, ConstantValue::Float(value)) => ConstantValue::Float(-value),
                    (5, ConstantValue::Quad(value)) => ConstantValue::Quad(-value),
                    (5, ConstantValue::X87(value)) => ConstantValue::X87(-value),
                    (5, ConstantValue::Integer(value)) => {
                        if self.module.types[ty].is_unsigned_integer_kind() {
                            ConstantValue::Integer(value.wrapping_neg())
                        } else {
                            let value = value.checked_neg()?;
                            let (_, bits, _) = integer_shape(&self.module.types[ty], self.data_model)?;
                            let (minimum, maximum) = signed_bounds(bits);
                            if !(minimum..=maximum).contains(&value) {
                                return None;
                            }
                            ConstantValue::Integer(value)
                        }
                    }
                    (6, value) => value,
                    (7, ConstantValue::Integer(value)) => ConstantValue::Integer(!value),
                    _ => return None,
                };
                (value, ty)
            }
            AstExprData::Binary { op, left, right } => {
                let (lhs, lhs_ty) = self.constant_value_in(left, scope)?;
                if (*op == 17 && lhs.is_zero())
                    || (*op == 18 && !lhs.is_zero())
                {
                    return Some((
                        ConstantValue::Integer(i128::from(*op == 18)),
                        self.intern_type(Type::CInt),
                    ));
                }
                let (rhs, rhs_ty) = self.constant_value_in(right, scope)?;
                if matches!(*op, 17 | 18) {
                    return Some((
                        ConstantValue::Integer(i128::from(
                            !rhs.is_zero(),
                        )),
                        self.intern_type(Type::CInt),
                    ));
                }
                let ty = if matches!(*op, 6 | 7) {
                    self.promote_integer(lhs_ty)
                } else if self.module.types[lhs_ty].is_float()
                    && self.module.types[rhs_ty].is_float()
                {
                    self.common_float_type(lhs_ty, rhs_ty)?
                } else if self.module.types[lhs_ty].is_float() {
                    lhs_ty
                } else if self.module.types[rhs_ty].is_float() {
                    rhs_ty
                } else {
                    self.usual_arithmetic_type(lhs_ty, rhs_ty)?
                };
                let lhs = self.convert_constant(lhs, lhs_ty, ty)?;
                let rhs_target = if matches!(*op, 6 | 7) {
                    self.promote_integer(rhs_ty)
                } else {
                    ty
                };
                let rhs = self.convert_constant(rhs, rhs_ty, rhs_target)?;
                let comparison = matches!(*op, 8..=13);
                let value = match (lhs, rhs) {
                    (ConstantValue::Quad(a), ConstantValue::Quad(b)) => {
                        if comparison {
                            ConstantValue::Integer(i128::from(match *op {
                                8 => a < b, 9 => a > b, 10 => a <= b, 11 => a >= b,
                                12 => a == b, _ => a != b,
                            }))
                        } else {
                            ConstantValue::Quad(match *op {
                                1 => (a * b).value, 2 => (a / b).value,
                                4 => (a + b).value, 5 => (a - b).value,
                                _ => return None,
                            })
                        }
                    }
                    (ConstantValue::X87(a), ConstantValue::X87(b)) => {
                        if comparison {
                            ConstantValue::Integer(i128::from(match *op {
                                8 => a < b, 9 => a > b, 10 => a <= b, 11 => a >= b,
                                12 => a == b, _ => a != b,
                            }))
                        } else {
                            ConstantValue::X87(match *op {
                                1 => (a * b).value, 2 => (a / b).value,
                                4 => (a + b).value, 5 => (a - b).value,
                                _ => return None,
                            })
                        }
                    }
                    (ConstantValue::Float(a), ConstantValue::Float(b)) => {
                        if comparison {
                            ConstantValue::Integer(i128::from(match *op {
                                8 => a < b,
                                9 => a > b,
                                10 => a <= b,
                                11 => a >= b,
                                12 => a == b,
                                _ => a != b,
                            }))
                        } else {
                            ConstantValue::Float(match *op {
                                1 => a * b,
                                2 => a / b,
                                4 => a + b,
                                5 => a - b,
                                _ => return None,
                            })
                        }
                    }
                    (ConstantValue::Integer(a), ConstantValue::Integer(b)) => {
                        let (_, bits, unsigned) = integer_shape(&self.module.types[ty], self.data_model)?;
                        let a_bits = integer_bits(a, &self.module.types[ty], self.data_model)?;
                        let rhs_ty = &self.module.types[rhs_target];
                        let (_, _, rhs_unsigned) = integer_shape(rhs_ty, self.data_model)?;
                        let b_bits = integer_bits(b, rhs_ty, self.data_model)?;
                        let a_signed = integer_from_bits(a_bits, &self.module.types[ty], self.data_model)?;
                        let b_signed = integer_from_bits(b_bits, rhs_ty, self.data_model)?;
                        let shift = if matches!(*op, 6 | 7) {
                            let count = if rhs_unsigned {
                                b_bits
                            } else {
                                u128::try_from(b_signed).ok()?
                            };
                            if count >= u128::from(bits) {
                                return None;
                            }
                            Some(count as u32)
                        } else {
                            None
                        };
                        let result = match *op {
                            1 if unsigned => a_bits.wrapping_mul(b_bits) & integer_mask(bits),
                            1 => a_signed.checked_mul(b_signed)? as u128,
                            2 if unsigned => a_bits.checked_div(b_bits)?,
                            2 => {
                                if a_signed == signed_bounds(bits).0 && b_signed == -1 {
                                    return None;
                                }
                                a_signed.checked_div(b_signed)? as u128
                            }
                            3 if unsigned => a_bits.checked_rem(b_bits)?,
                            3 => {
                                if a_signed == signed_bounds(bits).0 && b_signed == -1 {
                                    return None;
                                }
                                a_signed.checked_rem(b_signed)? as u128
                            }
                            4 if unsigned => a_bits.wrapping_add(b_bits) & integer_mask(bits),
                            4 => a_signed.checked_add(b_signed)? as u128,
                            5 if unsigned => a_bits.wrapping_sub(b_bits) & integer_mask(bits),
                            5 => a_signed.checked_sub(b_signed)? as u128,
                            6 => {
                                let count = shift?;
                                let mask = integer_mask(bits);
                                // Clang ExprConstant.cpp, handleIntIntBinOp: allow the sign bit, but reject discarded bits for signed operands.
                                if !unsigned && (a_signed < 0 || a_bits > (mask >> count)) {
                                    return None;
                                }
                                (a_bits << count) & mask
                            }
                            7 if unsigned => a_bits >> shift?,
                            7 => (a_signed >> shift?) as u128,
                            8 => {
                                return Some((
                                    ConstantValue::Integer(i128::from(if unsigned {
                                        a_bits < b_bits
                                    } else {
                                        a_signed < b_signed
                                    })),
                                    self.intern_type(Type::CInt),
                                ))
                            }
                            9 => {
                                return Some((
                                    ConstantValue::Integer(i128::from(if unsigned {
                                        a_bits > b_bits
                                    } else {
                                        a_signed > b_signed
                                    })),
                                    self.intern_type(Type::CInt),
                                ))
                            }
                            10 => {
                                return Some((
                                    ConstantValue::Integer(i128::from(if unsigned {
                                        a_bits <= b_bits
                                    } else {
                                        a_signed <= b_signed
                                    })),
                                    self.intern_type(Type::CInt),
                                ))
                            }
                            11 => {
                                return Some((
                                    ConstantValue::Integer(i128::from(if unsigned {
                                        a_bits >= b_bits
                                    } else {
                                        a_signed >= b_signed
                                    })),
                                    self.intern_type(Type::CInt),
                                ))
                            }
                            12 => {
                                return Some((
                                    ConstantValue::Integer(i128::from(a_bits == b_bits)),
                                    self.intern_type(Type::CInt),
                                ))
                            }
                            13 => {
                                return Some((
                                    ConstantValue::Integer(i128::from(a_bits != b_bits)),
                                    self.intern_type(Type::CInt),
                                ))
                            }
                            14 => a_bits & b_bits,
                            15 => a_bits ^ b_bits,
                            16 => a_bits | b_bits,
                            _ => return None,
                        };
                        if !unsigned && matches!(*op, 1..=5) {
                            let result = result as i128;
                            let (minimum, maximum) = signed_bounds(bits);
                            if !(minimum..=maximum).contains(&result) {
                                return None;
                            }
                        }
                        ConstantValue::Integer(integer_from_bits(result, &self.module.types[ty], self.data_model)?)
                    }
                    _ => return None,
                };
                (
                    value,
                    if comparison {
                        self.intern_type(Type::CInt)
                    } else {
                        ty
                    },
                )
            }
            _ => return None,
        };
        Some((self.convert_constant(value, ty, ty)?, ty))
    }

    pub(super) fn atomic_size_is_always_lock_free(
        &mut self,
        size: &AstExpr,
        scope: Option<ConstantScope<'_>>,
    ) -> Option<()> {
        let (value, source) = self.constant_value_in(size, scope)?;
        let ty = &self.module.types[source];
        if !ty.is_integer() && !ty.is_float() && *ty != Type::Bool {
            return None;
        }
        let target = self.intern_type(Type::CULong);
        // clang/lib/AST/ExprConstant.cpp, VisitBuiltinCallExpr: fold target-guaranteed lock-free sizes.
        match self.convert_constant(value, source, target)? {
            ConstantValue::Integer(0 | 1 | 2 | 4 | 8 | 16) => Some(()),
            _ => None,
        }
    }

    pub(super) fn atomic_order_constant(
        &mut self,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<i64> {
        if !self.atomic_order_has_constant_operands(expr, names, locals, false) {
            return None;
        }
        match self.constant_value(expr)? {
            (ConstantValue::Integer(value), _) => i64::try_from(value).ok(),
            _ => None,
        }
    }

    fn atomic_order_has_constant_operands(
        &mut self,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
        allow_float_literal: bool,
    ) -> bool {
        match &expr.data {
            AstExprData::Int(_) => expr.kind == ast::AstExprKind::Int,
            AstExprData::Char(_) | AstExprData::Bool(_) => true,
            AstExprData::Float(_) => allow_float_literal,
            AstExprData::VarRef { name, .. } => {
                !names.contains_key(name)
                    && !locals.contains_key(name)
                    && self.enum_constants.contains_key(name)
            }
            AstExprData::Paren(inner) => {
                self.atomic_order_has_constant_operands(inner, names, locals, allow_float_literal)
            }
            AstExprData::Cast {
                target_type,
                expr: inner,
            } => {
                self.type_id(Some(target_type), expr.line, expr.col)
                    .is_some_and(|ty| self.module.types[ty].is_integer())
                    && self.atomic_order_has_constant_operands(inner, names, locals, true)
            }
            AstExprData::Unary {
                op: 5..=8,
                operand,
                is_postfix: false,
            } => self.atomic_order_has_constant_operands(operand, names, locals, false),
            AstExprData::Binary {
                op: 1..=18,
                left,
                right,
            } => {
                self.atomic_order_has_constant_operands(left, names, locals, false)
                    && self.atomic_order_has_constant_operands(right, names, locals, false)
            }
            _ => false,
        }
    }

    pub(super) fn nullptr_constant(&mut self, expr: &AstExpr) -> bool {
        let expr = crate::without_parens(expr);
        if expr.kind == ast::AstExprKind::Nullptr {
            return true;
        }
        let integer = match &expr.data {
            AstExprData::Cast {
                target_type,
                expr: inner,
            } if target_type.is_pointer && target_type.prim == TypePrim::Void => {
                if target_type.is_const || target_type.is_volatile
                    || !self.type_id(Some(target_type), expr.line, expr.col).is_some_and(|id| {
                        matches!(self.module.types[id], Type::Pointer(to) if self.module.types[to] == Type::Void)
                    })
                {
                    return false;
                }
                inner
            }
            AstExprData::Cast {
                target_type,
                expr: inner,
            } if self.nullptr_type_qualifiers(target_type, 0).is_some() => {
                return self.nullptr_constant(inner);
            }
            _ => expr,
        };
        self.atomic_order_constant(integer, &HashMap::new(), &HashMap::new()) == Some(0)
    }

    pub(crate) fn is_zero_constant(&mut self, expr: &AstExpr) -> bool {
        if matches!(
            expr.kind,
            ast::AstExprKind::Null | ast::AstExprKind::Nullptr | ast::AstExprKind::Nil
        ) {
            return true;
        }
        match &expr.data {
            AstExprData::Paren(inner) => self.is_zero_constant(inner),
            AstExprData::Cast {
                target_type,
                expr: inner,
            } => {
                let Some(target) = self.type_id(Some(target_type), expr.line, expr.col) else {
                    return false;
                };
                if matches!(
                    self.module.types[target],
                    Type::Pointer(_) | Type::Function(_)
                ) {
                    self.is_zero_constant(inner)
                } else {
                    self.constant_int(expr) == Some(0)
                }
            }
            AstExprData::Bool(value) => !*value,
            _ => self.constant_int(expr) == Some(0),
        }
    }

    // ── Static locals and local initializers ────────────────────────────────

    pub(crate) fn build_static_local(
        &mut self,
        function_id: usize,
        function: &mut Function,
        decl: &AstDecl,
        name: &str,
        ty: usize,
        init: Option<&AstExpr>,
        thread_local: bool,
        constexpr_items: Option<Vec<GlobalItem>>,
        align: Option<u64>,
    ) -> Option<Operand> {
        self.static_local_seq += 1;
        let symbol = format!(
            "__tuzo.static.{}.{}.{}",
            function.name, self.static_local_seq, name
        );
        let items = match (constexpr_items, init) {
            (Some(items), _) => items,
            (None, Some(init)) => self.build_global_initializer(init, ty, false)?,
            (None, None) => vec![GlobalItem::Zero],
        };
        let origin = Some(self.node_origin(decl.line, decl.col, decl.end_line, decl.end_col));
        self.module.globals.push(Global {
            data: GlobalData::Symbol(GlobalSymbol {
                name: symbol,
                ty,
                linkage: Linkage::Internal,
                thread_local,
                align,
                init: items,
            }),
            origin,
        });
        let index = self.module.globals.len() - 1;
        let pointer = self.pointer_type(ty);
        let origin_expr = AstExpr {
            kind: ast::AstExprKind::VarRef,
            expr_type: None,
            line: decl.line,
            col: decl.col,
            end_line: decl.end_line,
            end_col: decl.end_col,
            data: AstExprData::VarRef {
                sym: None,
                name: name.to_string(),
            },
        };
        self.emit_global_address(function_id, function, index, pointer, &origin_expr)
    }

    /// Performs declaration-time initialization of an automatic aggregate.
    /// Omitted subobjects are stored as zero (C 6.7.9p21); a null store into a
    /// function-pointer field is initialization, not the layout-only access
    /// forbidden by §8.18.
    pub(crate) fn build_local_initializer(
        &mut self,
        function_id: usize,
        function: &mut Function,
        address: Operand,
        ty: usize,
        init: &AstExpr,
        names: &std::collections::HashMap<String, tuir::ValueId>,
        locals: &std::collections::HashMap<String, (Operand, usize)>,
        constexpr_scope: Option<ConstantScope<'_>>,
    ) -> bool {
        let scope = ConstantScope {
            names,
            locals,
            initializing: None,
        };
        let Some(mut node) = self.build_init_node(
            init,
            self.module.atomic_element(ty).unwrap_or(ty),
            Some(scope),
        ) else {
            return false;
        };
        if let Some(scope) = constexpr_scope {
            let Some(()) = self.evaluate_constexpr_init_node(&mut node, ty, Some(scope)) else {
                return false;
            };
            let Some(item) = self.materialize_item(Some(&node), ty, false, init, false) else {
                return false;
            };
            if let Operand::Value(id) = address {
                self.local_constexpr_aggregates.insert(id, item);
            }
        }
        self.store_init_node(
            function_id,
            function,
            &address,
            ty,
            Some(&node),
            init,
            names,
            locals,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn zero_aggregate_slot(
        &mut self,
        function_id: usize,
        function: &mut Function,
        address: &Operand,
        ty: usize,
        expr: &AstExpr,
    ) -> bool {
        self.store_init_node(
            function_id,
            function,
            address,
            ty,
            None,
            expr,
            &HashMap::new(),
            &HashMap::new(),
        )
    }

    fn store_init_node(
        &mut self,
        function_id: usize,
        function: &mut Function,
        address: &Operand,
        ty: usize,
        node: Option<&InitNode<'_>>,
        expr: &AstExpr,
        names: &std::collections::HashMap<String, tuir::ValueId>,
        locals: &std::collections::HashMap<String, (Operand, usize)>,
    ) -> bool {
        // Clang CGDecl.cpp, EmitAutoVarInit, and CGExprAgg.cpp,
        // VisitInitListExpr distinguish aggregate copies from subobject
        // initialization. Use typed volatile stores for the brace-list slice.
        if self.is_volatile_storage(address)
            && !self.is_aggregate_type(ty)
            && !self.supports_volatile_scalar_access(ty)
            && self.module.atomic_element(ty).is_none()
        {
            self.error(
                expr.line,
                expr.col,
                "unsupported volatile aggregate initializer subobject",
            );
            return false;
        }
        if let Some(InitNode::Update(base, changes)) = node {
            // Clang CGExprAgg.cpp, VisitDesignatedInitUpdateExpr: evaluate the base once,
            // then write only the designated subobjects.
            return self.store_init_node(
                function_id,
                function,
                address,
                ty,
                Some(&InitNode::Expr(base)),
                base,
                names,
                locals,
            ) && self.store_init_patch(
                function_id,
                function,
                address,
                ty,
                changes,
                expr,
                names,
                locals,
            );
        }
        if let Some(InitNode::Patch(changes)) = node {
            return self.store_init_patch(
                function_id,
                function,
                address,
                ty,
                changes,
                expr,
                names,
                locals,
            );
        }
        let Some(shape) = self.module.types.get(ty).cloned() else {
            return false;
        };
        match shape {
            Type::Complex(component)
                if node.is_none() || matches!(node, Some(InitNode::Children(_))) =>
            {
                let children = match node {
                    Some(InitNode::Children(children)) => Some(children),
                    _ => None,
                };
                // Clang CGExprComplex.cpp, ComplexExprEmitter::VisitInitListExpr: emit the real and imaginary values separately.
                for field in 0..2 {
                    let Some(slot) = self.emit_field_address(
                        function_id,
                        function,
                        address.clone(),
                        field,
                        component,
                        expr,
                    ) else {
                        return false;
                    };
                    if !self.store_init_node(
                        function_id,
                        function,
                        &slot,
                        component,
                        children.and_then(|items| items.get(&field)),
                        expr,
                        names,
                        locals,
                    ) {
                        return false;
                    }
                }
                true
            }
            Type::Struct {
                fields, is_union, ..
            } => {
                if let Some(InitNode::Expr(value)) = node {
                    if self.is_volatile_storage(address)
                        || self.aggregate_has_volatile_fields(ty)
                        || self.is_volatile_access(address, value)
                    {
                        self.error(expr.line, expr.col, "volatile whole-aggregate initialization is unsupported; use a brace initializer");
                        return false;
                    }
                    let Some(built) = self.build_expr(function_id, function, value, names, locals)
                    else {
                        return false;
                    };
                    let Some(converted) = self.convert(function_id, function, built, ty, value)
                    else {
                        return false;
                    };
                    self.emit_store(function_id, function, address.clone(), converted, expr);
                    return true;
                }
                let children = match node {
                    Some(InitNode::Children(children)) => Some(children),
                    Some(_) => {
                        self.error(
                            expr.line,
                            expr.col,
                            "brace elision is outside the TUIR C3c slice; brace the aggregate subobject",
                        );
                        return false;
                    }
                    None => None,
                };
                if is_union {
                    if self.is_volatile_storage(address) || self.aggregate_has_volatile_fields(ty) {
                        self.error(
                            expr.line,
                            expr.col,
                            "volatile union initialization is unsupported",
                        );
                        return false;
                    }
                    if children.is_some_and(|children| children.len() > 1) {
                        self.error(
                            expr.line,
                            expr.col,
                            "a union initializer may initialize only one member",
                        );
                        return false;
                    }
                    if !self.zero_object_bytes(function_id, function, address, ty, expr) {
                        return false;
                    }
                    let Some((index, child)) = children.and_then(|children| children.iter().next())
                    else {
                        return true;
                    };
                    let Some(field) = fields.get(*index).cloned() else {
                        return false;
                    };
                    return self.store_struct_field(
                        function_id,
                        function,
                        address,
                        ty,
                        *index,
                        &field,
                        Some(child),
                        expr,
                        names,
                        locals,
                    );
                }
                let mut index = 0;
                while let Some(field) = fields.get(index) {
                    if field.bit_width.is_some_and(|width| width > 0) {
                        let end = (index..fields.len())
                            .find(|&i| !fields[i].bit_width.is_some_and(|width| width > 0))
                            .unwrap_or(fields.len());
                        if self.is_volatile_storage(address)
                            || (index..end).any(|i| self.field_is_volatile(ty, i))
                        {
                            if self
                                .store_volatile_bitfield_run(
                                    function_id,
                                    function,
                                    address,
                                    ty,
                                    index,
                                    &fields[index..end],
                                    children,
                                    expr,
                                    names,
                                    locals,
                                )
                                .is_none()
                            {
                                return false;
                            }
                            index = end;
                            continue;
                        }
                    }
                    let child = children.and_then(|children| children.get(&index));
                    if !self.store_struct_field(
                        function_id,
                        function,
                        address,
                        ty,
                        index,
                        field,
                        child,
                        expr,
                        names,
                        locals,
                    ) {
                        return false;
                    }
                    index += 1;
                }
                true
            }
            Type::Array { element, length } => {
                if let Some(InitNode::Bytes(bytes, _)) = node {
                    let pointer =
                        self.emit_array_decay(function_id, function, expr, address.clone(), ty);
                    let Some(pointer) = pointer else {
                        return false;
                    };
                    let Some(pointer_ty) = self.module.operand_type(&pointer) else {
                        return false;
                    };
                    for index in 0..length as usize {
                        let offset = Operand::I32(index as i32);
                        let Some(slot) = self.emit_ptr_offset(
                            function_id,
                            function,
                            expr,
                            pointer.clone(),
                            pointer_ty,
                            offset,
                        ) else {
                            return false;
                        };
                        if self.is_volatile_storage(address) {
                            self.mark_volatile_storage(&slot);
                        }
                        let value = if index < bytes.len() {
                            let byte = bytes[index];
                            match self.emit_int_const(
                                function_id,
                                function,
                                element,
                                byte.to_string(),
                                expr,
                            ) {
                                Some(value) => value,
                                None => return false,
                            }
                        } else {
                            match self.emit_zero_store_value(function_id, function, element, expr) {
                                Some(value) => value,
                                None => return false,
                            }
                        };
                        self.emit_store(function_id, function, slot, value, expr);
                    }
                    return true;
                }
                let children = match node {
                    Some(InitNode::Children(children)) => Some(children),
                    Some(_) => {
                        self.error(
                            expr.line,
                            expr.col,
                            "brace elision is outside the TUIR C3c slice; brace the aggregate subobject",
                        );
                        return false;
                    }
                    None => None,
                };
                let Some(pointer) =
                    self.emit_array_decay(function_id, function, expr, address.clone(), ty)
                else {
                    return false;
                };
                let Some(pointer_ty) = self.module.operand_type(&pointer) else {
                    return false;
                };
                for index in 0..length as usize {
                    let offset = Operand::I32(index as i32);
                    let Some(slot) = self.emit_ptr_offset(
                        function_id,
                        function,
                        expr,
                        pointer.clone(),
                        pointer_ty,
                        offset,
                    ) else {
                        return false;
                    };
                    if self.is_volatile_storage(address) {
                        self.mark_volatile_storage(&slot);
                    }
                    if !self.store_init_node(
                        function_id,
                        function,
                        &slot,
                        element,
                        children.and_then(|children| children.get(&index)),
                        expr,
                        names,
                        locals,
                    ) {
                        return false;
                    }
                }
                true
            }
            _ => {
                let atomic = self.module.atomic_element(ty);
                let ty = atomic.unwrap_or(ty);
                let value = match node {
                    None | Some(InitNode::Children(_)) => {
                        match self.emit_zero_store_value(function_id, function, ty, expr) {
                            Some(value) => value,
                            None => return false,
                        }
                    }
                    Some(InitNode::Update(..) | InitNode::Patch(_)) => {
                        unreachable!("updates handled above")
                    }
                    Some(InitNode::Bytes(..)) => {
                        self.error(
                            expr.line,
                            expr.col,
                            "initializer-string requires a char array",
                        );
                        return false;
                    }
                    Some(InitNode::Constant(value, source)) => {
                        let Some(value) =
                            self.emit_constexpr_value(function_id, function, *value, ty, source)
                        else {
                            return false;
                        };
                        value
                    }
                    Some(InitNode::Expr(value)) => {
                        let Some(built) =
                            self.build_expr(function_id, function, value, names, locals)
                        else {
                            return false;
                        };
                        let Some(converted) = self.convert(function_id, function, built, ty, value)
                        else {
                            return false;
                        };
                        converted
                    }
                };
                if atomic.is_some() {
                    // Clang CGExprAgg.cpp, VisitInitListExpr: volatile aggregate initialization preserves volatile writes.
                    let volatile = self.is_volatile_storage(address);
                    let origin =
                        Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
                    function.blocks[self.current_block].instructions.push(
                        tuir::Instruction::AtomicInit {
                            volatile,
                            address: address.clone(),
                            value,
                            origin,
                        },
                    );
                } else {
                    self.emit_store(function_id, function, address.clone(), value, expr);
                }
                true
            }
        }
    }

    fn store_init_patch(
        &mut self,
        function_id: usize,
        function: &mut Function,
        address: &Operand,
        ty: usize,
        changes: &BTreeMap<usize, InitNode<'_>>,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> bool {
        match self.module.types[ty].clone() {
            Type::Struct { fields, .. } => changes.iter().all(|(&index, node)| {
                self.store_struct_field(
                    function_id,
                    function,
                    address,
                    ty,
                    index,
                    &fields[index],
                    Some(node),
                    expr,
                    names,
                    locals,
                )
            }),
            Type::Array { element, .. } => {
                let Some(pointer) =
                    self.emit_array_decay(function_id, function, expr, address.clone(), ty)
                else {
                    return false;
                };
                let pointer_ty = self.pointer_type(element);
                changes.iter().all(|(&index, node)| {
                    let Some(slot) = self.emit_ptr_offset(
                        function_id,
                        function,
                        expr,
                        pointer.clone(),
                        pointer_ty,
                        Operand::I32(index as i32),
                    ) else {
                        return false;
                    };
                    self.store_init_node(
                        function_id,
                        function,
                        &slot,
                        element,
                        Some(node),
                        expr,
                        names,
                        locals,
                    )
                })
            }
            _ => unreachable!("patch must target an aggregate"),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn store_volatile_bitfield_run(
        &mut self,
        function_id: usize,
        function: &mut Function,
        address: &Operand,
        owner: usize,
        first: usize,
        fields: &[tuir::StructField],
        children: Option<&BTreeMap<usize, InitNode<'_>>>,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<()> {
        let Some((start, bits, _)) = self.volatile_bitfield_unit(owner, first) else {
            self.error(
                expr.line,
                expr.col,
                "unsupported volatile bit-field initialization unit",
            );
            return None;
        };
        let (slot, unit) = self.volatile_bitfield_unit_address(
            function_id,
            function,
            expr,
            address.clone(),
            start,
            bits,
        )?;
        // Clang CGExprAgg.cpp, VisitInitListExpr: bit-field initialization
        // starts with defined storage. Assemble the new unit in SSA so a
        // fresh automatic object needs no volatile read to preserve neighbors.
        let mut value = self.emit_int_const(function_id, function, unit, "0".into(), expr)?;
        let mut offset = 0;
        for (index, field) in (first..).zip(fields) {
            let width = field.bit_width? as u32;
            if let Some(child) = children.and_then(|items| items.get(&index)) {
                let piece = match child {
                    InitNode::Expr(source) => {
                        let built =
                            self.build_expr(function_id, function, source, names, locals)?;
                        self.convert(function_id, function, built, field.ty, source)?
                    }
                    InitNode::Constant(value, source) => {
                        self.emit_constexpr_value(function_id, function, *value, field.ty, source)?
                    }
                    InitNode::Children(items) if items.is_empty() => {
                        self.emit_zero_store_value(function_id, function, field.ty, expr)?
                    }
                    _ => {
                        self.error(
                            expr.line,
                            expr.col,
                            cst::i18n::tuir_invalid_bit_field_initializer(),
                        );
                        return None;
                    }
                };
                let mut piece = self.convert(function_id, function, piece, unit, expr)?;
                if width < bits {
                    let mask = self.emit_int_const(
                        function_id,
                        function,
                        unit,
                        ((1u64 << width) - 1).to_string(),
                        expr,
                    )?;
                    piece = self.emit_int_bin(
                        function_id,
                        function,
                        tuir::IntBinOp::And,
                        piece,
                        mask,
                        unit,
                        expr,
                    )?;
                }
                if offset != 0 {
                    let shift =
                        self.emit_int_const(function_id, function, unit, offset.to_string(), expr)?;
                    piece = self.emit_int_bin(
                        function_id,
                        function,
                        tuir::IntBinOp::Shl,
                        piece,
                        shift,
                        unit,
                        expr,
                    )?;
                }
                value = self.emit_int_bin(
                    function_id,
                    function,
                    tuir::IntBinOp::Or,
                    value,
                    piece,
                    unit,
                    expr,
                )?;
            }
            offset += width;
        }
        self.emit_store(function_id, function, slot, value, expr);
        Some(())
    }

    fn aggregate_has_volatile_fields(&self, ty: usize) -> bool {
        match &self.module.types[ty] {
            Type::Array { element, .. } => self.aggregate_has_volatile_fields(*element),
            Type::Struct { fields, .. } => fields.iter().enumerate().any(|(index, field)| {
                self.field_is_volatile(ty, index) || self.aggregate_has_volatile_fields(field.ty)
            }),
            _ => false,
        }
    }

    /// Initialize one field of a local aggregate: bit-fields through
    /// `BitfieldStore`, flexible array members only with zero elements, and
    /// ordinary fields recursively (spec §8.20).
    #[allow(clippy::too_many_arguments)]
    fn store_struct_field(
        &mut self,
        function_id: usize,
        function: &mut Function,
        address: &Operand,
        owner: usize,
        index: usize,
        field: &tuir::StructField,
        node: Option<&InitNode<'_>>,
        expr: &AstExpr,
        names: &std::collections::HashMap<String, tuir::ValueId>,
        locals: &std::collections::HashMap<String, (Operand, usize)>,
    ) -> bool {
        if field.name.is_empty() && field.bit_width.is_some() {
            return true;
        }
        if matches!(
            self.module.types.get(field.ty),
            Some(Type::Array { length: 0, .. })
        ) {
            return match node {
                None => true,
                Some(InitNode::Children(children)) if children.is_empty() => true,
                Some(_) => {
                    self.error(
                        expr.line,
                        expr.col,
                        "a flexible array member may only be initialized with zero elements in the TUIR C3d slice",
                    );
                    false
                }
            };
        }
        if let Some(width) = field.bit_width {
            let Some(entry) = tuir::aggregate_layout(&self.module, owner, self.data_model)
                .and_then(|layout| layout.fields.get(index).copied())
            else {
                self.error(expr.line, expr.col, cst::i18n::tuir_bit_field_layout());
                return false;
            };
            let value = match node {
                None | Some(InitNode::Children(_)) => {
                    match self.emit_zero_store_value(function_id, function, field.ty, expr) {
                        Some(value) => value,
                        None => return false,
                    }
                }
                Some(InitNode::Bytes(..) | InitNode::Update(..) | InitNode::Patch(_)) => {
                    self.error(
                        expr.line,
                        expr.col,
                        cst::i18n::tuir_invalid_bit_field_initializer(),
                    );
                    return false;
                }
                Some(InitNode::Constant(value, source)) => {
                    let Some(value) =
                        self.emit_constexpr_value(function_id, function, *value, field.ty, source)
                    else {
                        return false;
                    };
                    value
                }
                Some(InitNode::Expr(value)) => {
                    let Some(built) = self.build_expr(function_id, function, value, names, locals)
                    else {
                        return false;
                    };
                    match self.convert(function_id, function, built, field.ty, value) {
                        Some(value) => value,
                        None => return false,
                    }
                }
            };
            let Some(field_address) = self.emit_field_address(
                function_id,
                function,
                address.clone(),
                index,
                field.ty,
                expr,
            ) else {
                return false;
            };
            return self
                .emit_bitfield_store(
                    function_id,
                    function,
                    expr,
                    field_address,
                    value,
                    field.ty,
                    entry.bit_offset,
                    width as u32,
                )
                .is_some();
        }
        let Some(field_address) = self.emit_field_address(
            function_id,
            function,
            address.clone(),
            index,
            field.ty,
            expr,
        ) else {
            return false;
        };
        if self.is_volatile_storage(address) || self.field_is_volatile(owner, index) {
            self.mark_volatile_storage(&field_address);
        }
        self.store_init_node(
            function_id,
            function,
            &field_address,
            field.ty,
            node,
            expr,
            names,
            locals,
        )
    }

    /// Zero a whole object byte by byte; used for the inactive bytes of a
    /// local union initializer.
    fn zero_object_bytes(
        &mut self,
        function_id: usize,
        function: &mut Function,
        address: &Operand,
        ty: usize,
        expr: &AstExpr,
    ) -> bool {
        let Some((size, _)) = tuir::type_size_align(&self.module, ty, self.data_model)
        else {
            self.error(
                expr.line,
                expr.col,
                cst::i18n::tuir_incomplete_union_layout(),
            );
            return false;
        };
        let byte = self.intern_type(Type::I8);
        let pointer = self.pointer_type(byte);
        let Some(base) = self.emit_ptr_cast(function_id, function, address.clone(), pointer, expr)
        else {
            return false;
        };
        for offset in 0..size {
            let Some(slot) = self.emit_ptr_offset(
                function_id,
                function,
                expr,
                base.clone(),
                pointer,
                Operand::I32(offset as i32),
            ) else {
                return false;
            };
            let Some(zero) = self.emit_zero_store_value(function_id, function, byte, expr) else {
                return false;
            };
            self.emit_store(function_id, function, slot, zero, expr);
        }
        true
    }

    fn emit_zero_store_value(
        &mut self,
        function_id: usize,
        function: &mut Function,
        ty: usize,
        expr: &AstExpr,
    ) -> Option<Operand> {
        if matches!(self.module.types.get(ty), Some(Type::Function(_))) {
            self.emit_null_pointer(function_id, function, ty, expr)
        } else {
            self.zero_value(function_id, function, ty, expr)
        }
    }

    fn is_aggregate_type(&self, ty: usize) -> bool {
        matches!(
            self.module.types.get(ty),
            Some(Type::Struct { .. } | Type::Array { .. })
        )
    }

    fn is_char_like(&self, ty: usize) -> bool {
        matches!(
            self.module.types.get(ty),
            Some(Type::CChar | Type::CSChar | Type::CUChar | Type::I8)
        )
    }
}

fn integer_item(value: i128, ty: &Type, model: tuir::DataModel) -> GlobalItem {
    let width = match ty {
        Type::I8 => 8,
        Type::Bool => 8,
        _ => integer_shape(ty, model).map(|(_, width, _)| width).unwrap_or(64),
    };
    let mask = u128::MAX >> (128 - width);
    let bits = value as u128 & mask;
    let truncated = if ty.is_unsigned_integer_kind() {
        bits as i128
    } else if width == 128 {
        bits as i128
    } else {
        ((bits as i128) << (128 - width)) >> (128 - width)
    };
    if width <= 32 {
        GlobalItem::I32(truncated as i32)
    } else if width <= 64 {
        GlobalItem::I64(truncated as u64)
    } else {
        GlobalItem::I128(bits)
    }
}

fn wrap_path<'a>(path: &[usize], mut node: InitNode<'a>) -> InitNode<'a> {
    for index in path.iter().rev() {
        let mut children = BTreeMap::new();
        children.insert(*index, node);
        node = InitNode::Children(children);
    }
    node
}

fn insert_node<'a>(
    map: &mut BTreeMap<usize, InitNode<'a>>,
    index: usize,
    node: InitNode<'a>,
) -> bool {
    match map.get_mut(&index) {
        None => {
            map.insert(index, node);
            true
        }
        Some(existing) => match (existing, node) {
            (InitNode::Children(existing), InitNode::Children(incoming)) => {
                for (key, value) in incoming {
                    if !insert_node(existing, key, value) {
                        return false;
                    }
                }
                true
            }
            _ => false,
        },
    }
}
