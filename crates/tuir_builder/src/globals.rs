//! C3c: file-scope objects, static locals and initializer trees.
//!
//! Registration is split from initializer evaluation: every file-scope name
//! gets a `module.globals` index first, so an address constant can name an
//! object declared later in the translation unit.

use std::collections::BTreeMap;

use tuir::{
    ExternGlobal, Function, Global, GlobalData, GlobalItem, GlobalRef, GlobalSymbol, Linkage,
    Operand, Type,
};
use tuzo_ast::{AstDecl, AstDeclData, AstDesignator, AstExpr, AstExprData, AstType};

use crate::{integer_shape, Builder};

#[derive(Clone, Copy)]
pub(crate) struct GlobalEntry {
    pub index: usize,
    pub defined: bool,
    pub initialized: bool,
    pub thread_local: bool,
}

pub(crate) struct PendingGlobalInit {
    pub index: usize,
    pub ty: usize,
    pub expr: AstExpr,
}

/// One level of a C initializer after designated-initializer resolution.
/// `Children` keeps only the subobjects the source mentioned; the
/// materializer fills the rest per C 6.7.9p21.
enum InitNode<'e> {
    Expr(&'e AstExpr),
    Children(BTreeMap<usize, InitNode<'e>>),
    Bytes(Vec<u8>),
}

#[derive(Clone, Copy)]
enum ConstantValue {
    Integer(i64),
    Float(f64),
}

impl<'a> Builder<'a> {
    // ── File-scope registration ────────────────────────────────────────────

    pub(crate) fn register_file_globals(&mut self, decls: &[AstDecl]) {
        for decl in decls {
            if matches!(decl.data, AstDeclData::Variable { .. }) {
                self.register_file_decl_chain(decl, None);
            }
        }
    }

    fn register_file_decl_chain(&mut self, decl: &AstDecl, inherited: Option<&AstType>) {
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
        self.register_file_global(decl, ty_ast, init.as_deref(), *is_static, *is_extern);
        if let Some(next) = next {
            self.register_file_decl_chain(next, ty_ast);
        }
    }

    pub(crate) fn register_file_global(
        &mut self,
        decl: &AstDecl,
        ty_ast: Option<&AstType>,
        init: Option<&AstExpr>,
        is_static: bool,
        is_extern: bool,
    ) {
        let Some(name) = decl.name.clone() else {
            self.error(decl.line, decl.col, "file-scope object requires a name");
            return;
        };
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
        let Some(ty) = self.object_type_id(ty_ast, init, decl.line, decl.col) else {
            return;
        };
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
        if matches!(self.module.types.get(ty), Some(Type::Array { .. }))
            && self.array_element_ends_in_function(ty)
        {
            self.error(
                decl.line,
                decl.col,
                "arrays of function pointers are outside the TUIR slice",
            );
            return;
        }
        let thread_local = decl
            .attributes
            .iter()
            .any(|attribute| attribute == "__tuzo_thread_local");
        let linkage = if is_static {
            Linkage::Internal
        } else {
            Linkage::External
        };
        let origin = Some(self.node_origin(
            decl.line,
            decl.col,
            decl.end_line,
            decl.end_col,
        ));
        let declares_only = is_extern && init.is_none();

        let Some(entry) = self.globals.get(&name).copied() else {
            let data = if declares_only {
                GlobalData::Extern(ExternGlobal {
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
                    init: vec![GlobalItem::Zero],
                })
            };
            self.module.globals.push(Global { data, origin });
            let index = self.module.globals.len() - 1;
            let mut entry = GlobalEntry {
                index,
                defined: !declares_only,
                initialized: false,
                thread_local,
            };
            if !declares_only {
                if let Some(init) = init {
                    entry.initialized = true;
                    self.pending_global_inits.push(PendingGlobalInit {
                        index,
                        ty,
                        expr: init.clone(),
                    });
                }
            }
            self.globals.insert(name, entry);
            return;
        };

        let existing_ty = match &self.module.globals[entry.index].data {
            GlobalData::Symbol(symbol) => symbol.ty,
            GlobalData::Extern(symbol) => symbol.ty,
            GlobalData::Bytes(_) => ty,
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
                GlobalData::Bytes(_) => {}
            }
        }
        if declares_only {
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
            self.module.globals[entry.index].data = GlobalData::Symbol(GlobalSymbol {
                name: name.clone(),
                ty,
                linkage,
                thread_local,
                init: vec![GlobalItem::Zero],
            });
            self.module.globals[entry.index].origin = origin;
            entry.defined = true;
        }
        if let Some(init) = init {
            entry.initialized = true;
            self.pending_global_inits.push(PendingGlobalInit {
                index: entry.index,
                ty,
                expr: init.clone(),
            });
        }
        self.globals.insert(name, entry);
    }

    pub(crate) fn apply_global_initializers(&mut self) {
        let pending = std::mem::take(&mut self.pending_global_inits);
        for init in pending {
            let Some(items) = self.build_global_initializer(&init.expr, init.ty) else {
                continue;
            };
            if let GlobalData::Symbol(symbol) = &mut self.module.globals[init.index].data {
                symbol.init = items;
            }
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
            return self.type_id(Some(ty), line, col);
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
            if current.is_fn_ptr {
                self.error(
                    line,
                    col,
                    "arrays of function pointers are outside the TUIR slice",
                );
                return None;
            }
            nodes.push(current);
            let Some(element) = current.subtype.as_deref() else {
                self.error(line, col, "array type has no element type in the TUIR array slice");
                return None;
            };
            current = element;
        }
        let mut id = self.type_id(Some(current), line, col)?;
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
                Some(Self::decode_string_bytes(value).len() as u64 + 1)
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
                            return Some(Self::decode_string_bytes(value).len() as u64 + 1);
                        }
                    }
                }
                let mut cursor = 0u64;
                let mut max = 0u64;
                for item in items {
                    if let AstExprData::DesignatedInit { designators, .. } = &item.data {
                        match designators.first() {
                            Some(AstDesignator::Index(key)) => {
                                let Some(index) = self.constant_int(key) else {
                                    self.error(
                                        key.line,
                                        key.col,
                                        "array designator is not a constant expression in the TUIR C3c slice",
                                    );
                                    return None;
                                };
                                if index < 0 {
                                    self.error(
                                        key.line,
                                        key.col,
                                        "array designator index is negative",
                                    );
                                    return None;
                                }
                                cursor = index as u64;
                            }
                            Some(AstDesignator::Member(_)) => {
                                self.error(
                                    item.line,
                                    item.col,
                                    "array initializer designator requires an index",
                                );
                                return None;
                            }
                            None => {}
                        }
                    }
                    cursor += 1;
                    max = max.max(cursor);
                }
                Some(max)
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
    ) -> Option<Vec<GlobalItem>> {
        let node = self.build_init_node(expr, ty)?;
        match node {
            InitNode::Bytes(bytes) => self.bytes_items(&bytes, ty, expr),
            InitNode::Expr(value) => {
                if self.is_aggregate_type(ty) {
                    self.error(
                        value.line,
                        value.col,
                        "brace elision is outside the TUIR C3c slice; brace the aggregate subobject",
                    );
                    return None;
                }
                Some(vec![self.constant_item(value, ty, false)?])
            }
            InitNode::Children(children) => self.top_level_items(&children, ty, expr),
        }
    }

    fn build_init_node<'e>(&mut self, expr: &'e AstExpr, ty: usize) -> Option<InitNode<'e>> {
        let expected = self.module.types.get(ty).cloned()?;
        if let AstExprData::Paren(inner) = &expr.data {
            return self.build_init_node(inner, ty);
        }
        match expected {
            Type::Struct {
                fields,
                is_union,
                ..
            } => {
                let AstExprData::InitList(items) = &expr.data else {
                    // `struct S s = f();` copies the whole value (C 6.7.9p13);
                    // the type check happens on store (spec §8.22). A
                    // definitely scalar expression here is still brace elision,
                    // but calls are exempt: the checker types every plain call
                    // as `int`, so only the builder's conversion knows better.
                    let scalar = !matches!(expr.data, AstExprData::FuncCall { .. })
                        && expr
                            .expr_type
                            .as_deref()
                            .is_some_and(|ty| !ty.is_struct || ty.is_pointer);
                    if scalar {
                        self.error(
                            expr.line,
                            expr.col,
                            "brace elision is outside the TUIR C3c slice; brace the aggregate subobject",
                        );
                        return None;
                    }
                    return Some(InitNode::Expr(expr));
                };
                if is_union {
                    if items.len() > 1 {
                        self.error(
                            expr.line,
                            expr.col,
                            "a union initializer may initialize only its first member",
                        );
                        return None;
                    }
                    let mut children = BTreeMap::new();
                    if let Some(item) = items.first() {
                        if let AstExprData::DesignatedInit { designators, expr } = &item.data {
                            let (index, node) = self.build_designated(designators, expr, ty)?;
                            children.insert(index, node);
                        } else {
                            let Some(first) = fields.first() else {
                                self.error(item.line, item.col, "union has no first member");
                                return None;
                            };
                            let node = self.build_init_node(item, first.ty)?;
                            children.insert(0, node);
                        }
                    }
                    return Some(InitNode::Children(children));
                }
                let slots = self.aggregate_slots(ty)?;
                let mut children = BTreeMap::new();
                let mut cursor = 0usize;
                for item in items {
                    if let AstExprData::DesignatedInit { designators, expr } = &item.data {
                        let (path, node) = self.build_designated_path(designators, expr, ty)?;
                        let top = path[0];
                        let node = wrap_path(&path[1..], node);
                        if !insert_node(&mut children, top, node) {
                            self.error(
                                item.line,
                                item.col,
                                "duplicate initializer for the same subobject",
                            );
                            return None;
                        }
                        cursor = slots.iter().position(|slot| *slot == path).map_or(cursor + 1, |at| at + 1);
                        continue;
                    }
                    let Some(slot) = slots.get(cursor).cloned() else {
                        self.error(
                            item.line,
                            item.col,
                            "excess elements in struct initializer",
                        );
                        return None;
                    };
                    // A braced item at a promoted slot initializes the
                    // anonymous aggregate as a whole, as in C:
                    // `{ 1, { 2, 3 }, 4 }`. Deeper anonymous levels fall out
                    // of recursing into that aggregate.
                    if slot.len() > 1 && matches!(&item.data, AstExprData::InitList(_)) {
                        let anonymous_ty = self.path_type(ty, &slot[..1])?;
                        let node = self.build_init_node(item, anonymous_ty)?;
                        if !insert_node(&mut children, slot[0], node) {
                            self.error(
                                item.line,
                                item.col,
                                "duplicate initializer for the same subobject",
                            );
                            return None;
                        }
                        while slots
                            .get(cursor)
                            .is_some_and(|next| next.first() == slot.first())
                        {
                            cursor += 1;
                        }
                        continue;
                    }
                    let leaf_ty = self.path_type(ty, &slot)?;
                    if matches!(
                        self.module.types.get(leaf_ty),
                        Some(Type::Array { length: 0, .. })
                    ) {
                        self.error(
                            item.line,
                            item.col,
                            "a flexible array member may only be initialized with zero elements in the TUIR C3d slice",
                        );
                        return None;
                    }
                    let node = self.build_init_node(item, leaf_ty)?;
                    let node = wrap_path(&slot[1..], node);
                    if !insert_node(&mut children, slot[0], node) {
                        self.error(
                            item.line,
                            item.col,
                            "duplicate initializer for the same subobject",
                        );
                        return None;
                    }
                    cursor += 1;
                }
                Some(InitNode::Children(children))
            }
            Type::Array { element, length } => {
                let AstExprData::InitList(items) = &expr.data else {
                    if let AstExprData::String(value) = &expr.data {
                        return self
                            .initializer_string_bytes(value, element, length, expr.line, expr.col)
                            .map(InitNode::Bytes);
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
                                    value,
                                    element,
                                    length,
                                    item.line,
                                    item.col,
                                )
                                .map(InitNode::Bytes);
                        }
                    }
                }
                let mut children = BTreeMap::new();
                let mut cursor = 0u64;
                for item in items {
                    if let AstExprData::DesignatedInit { designators, expr } = &item.data {
                        let (index, node) = self.build_designated(designators, expr, ty)?;
                        if !insert_node(&mut children, index, node) {
                            self.error(
                                item.line,
                                item.col,
                                "duplicate initializer for the same subobject",
                            );
                            return None;
                        }
                        cursor = index as u64 + 1;
                        continue;
                    }
                    if cursor >= length {
                        self.error(
                            item.line,
                            item.col,
                            "excess elements in array initializer",
                        );
                        return None;
                    }
                    let node = self.build_init_node(item, element)?;
                    if !insert_node(&mut children, cursor as usize, node) {
                        self.error(
                            item.line,
                            item.col,
                            "duplicate initializer for the same subobject",
                        );
                        return None;
                    }
                    cursor += 1;
                }
                Some(InitNode::Children(children))
            }
            _ => {
                if let AstExprData::InitList(items) = &expr.data {
                    return match items.len() {
                        0 => Some(InitNode::Children(BTreeMap::new())),
                        1 => self.build_init_node(&items[0], ty),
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
        let bytes = Self::decode_string_bytes(value);
        if bytes.len() as u64 > length {
            self.error(line, col, "initializer-string is too long for the array");
            return None;
        }
        Some(bytes)
    }

    fn build_designated<'e>(
        &mut self,
        designators: &[AstDesignator],
        expr: &'e AstExpr,
        ty: usize,
    ) -> Option<(usize, InitNode<'e>)> {
        let (path, node) = self.build_designated_path(designators, expr, ty)?;
        Some((path[0], wrap_path(&path[1..], node)))
    }

    /// Resolve a designator list to the full promoted-member path (an
    /// anonymous aggregate member contributes its own index) and the
    /// subobject initializer (C3d, spec §8.20).
    fn build_designated_path<'e>(
        &mut self,
        designators: &[AstDesignator],
        expr: &'e AstExpr,
        ty: usize,
    ) -> Option<(Vec<usize>, InitNode<'e>)> {
        let (path, child_ty) = match (&designators[0], self.module.types.get(ty).cloned()) {
            (AstDesignator::Member(name), Some(Type::Struct { .. })) => {
                let Some(path) = self.member_path(ty, name) else {
                    self.error(
                        expr.line,
                        expr.col,
                        format!("struct has no field `{name}`"),
                    );
                    return None;
                };
                if matches!(self.module.types.get(ty), Some(Type::Struct { is_union: true, .. }))
                    && path.first() != Some(&0)
                {
                    self.error(
                        expr.line,
                        expr.col,
                        "a union initializer may initialize only its first member",
                    );
                    return None;
                }
                let child_ty = self.path_type(ty, &path)?;
                (path, child_ty)
            }
            (AstDesignator::Index(key), Some(Type::Array { element, length })) => {
                let Some(index) = self.constant_int(key) else {
                    self.error(
                        key.line,
                        key.col,
                        "array designator is not a constant expression in the TUIR C3c slice",
                    );
                    return None;
                };
                if index < 0 || index as u64 >= length {
                    self.error(
                        key.line,
                        key.col,
                        format!("array designator index {index} is out of bounds"),
                    );
                    return None;
                }
                (vec![index as usize], element)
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
        let node = if designators.len() == 1 {
            self.build_init_node(expr, child_ty)?
        } else {
            let (sub_path, sub_node) = self.build_designated_path(&designators[1..], expr, child_ty)?;
            wrap_path(&sub_path, sub_node)
        };
        Some((path, node))
    }

    /// Field-index path for a member name, descending into anonymous
    /// aggregates; `None` when no such member exists.
    fn member_path(&self, ty: usize, name: &str) -> Option<Vec<usize>> {
        match self.find_field_path(ty, name) {
            Ok(Some(path)) => Some(path.into_iter().map(|(_, index)| index).collect()),
            _ => None,
        }
    }

    /// Type of the subobject at `path` below `ty`.
    fn path_type(&self, ty: usize, path: &[usize]) -> Option<usize> {
        let mut current = ty;
        for index in path {
            let Type::Struct { fields, .. } = self.module.types.get(current)? else {
                return None;
            };
            current = fields.get(*index)?.ty;
        }
        Some(current)
    }

    /// Positional initializer slots: anonymous struct members promote their
    /// fields (C11 6.7.9p9ff), unnamed bit-fields take no item, and a union
    /// takes one slot for its first member.
    fn aggregate_slots(&self, ty: usize) -> Option<Vec<Vec<usize>>> {
        let Type::Struct {
            fields,
            is_union,
            ..
        } = self.module.types.get(ty)?
        else {
            return None;
        };
        if *is_union {
            return Some(if fields.is_empty() {
                Vec::new()
            } else {
                vec![vec![0]]
            });
        }
        let mut slots = Vec::new();
        for (index, field) in fields.iter().enumerate() {
            if field.name.is_empty() && field.bit_width.is_some() {
                continue;
            }
            if field.name.is_empty() && field.bit_width.is_none() {
                if let Some(Type::Struct { is_union: false, .. }) =
                    self.module.types.get(field.ty)
                {
                    for mut slot in self.aggregate_slots(field.ty)? {
                        slot.insert(0, index);
                        slots.push(slot);
                    }
                    continue;
                }
            }
            slots.push(vec![index]);
        }
        Some(slots)
    }

    fn top_level_items(
        &mut self,
        children: &BTreeMap<usize, InitNode<'_>>,
        ty: usize,
        expr: &AstExpr,
    ) -> Option<Vec<GlobalItem>> {
        match self.module.types.get(ty).cloned()? {
            Type::Struct {
                fields, is_union, ..
            } => {
                if is_union {
                    let item = match fields.first() {
                        Some(first) => {
                            self.materialize_item(children.get(&0), first.ty, true, expr)?
                        }
                        None => GlobalItem::Zero,
                    };
                    return Some(vec![item]);
                }
                let mut items = Vec::with_capacity(fields.len());
                for (index, field) in fields.iter().enumerate() {
                    let node = children.get(&index);
                    items.push(self.struct_field_item(node, field, expr)?);
                }
                Some(items)
            }
            Type::Array { element, length } => {
                let mut items = Vec::with_capacity(length as usize);
                for index in 0..length as usize {
                    items.push(self.materialize_item(children.get(&index), element, true, expr)?);
                }
                Some(items)
            }
            _ => {
                if children.is_empty() {
                    return Some(vec![GlobalItem::Zero]);
                }
                self.materialize_item(children.get(&0), ty, false, expr)
                    .map(|item| vec![item])
            }
        }
    }

    /// One static aggregate field: bit-fields and flexible array members have
    /// no constant representation in this slice (spec §8.20).
    fn struct_field_item(
        &mut self,
        node: Option<&InitNode<'_>>,
        field: &tuir::StructField,
        expr: &AstExpr,
    ) -> Option<GlobalItem> {
        if field.bit_width.is_some() {
            if node.is_some() {
                self.error(
                    expr.line,
                    expr.col,
                    "static bit-field initialization is outside the TUIR C3d slice",
                );
                return None;
            }
            return Some(GlobalItem::Zero);
        }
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
        self.materialize_item(node, field.ty, true, expr)
    }

    fn materialize_item(
        &mut self,
        node: Option<&InitNode<'_>>,
        ty: usize,
        in_aggregate: bool,
        expr: &AstExpr,
    ) -> Option<GlobalItem> {
        match node {
            None => Some(GlobalItem::Zero),
            Some(InitNode::Bytes(bytes)) => self.materialize_bytes(bytes, ty),
            Some(InitNode::Expr(expr)) => {
                if self.is_aggregate_type(ty) {
                    self.error(
                        expr.line,
                        expr.col,
                        "brace elision is outside the TUIR C3c slice; brace the aggregate subobject",
                    );
                    return None;
                }
                self.constant_item(expr, ty, in_aggregate)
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
                            let item = match fields.first() {
                                Some(first) => {
                                    self.materialize_item(children.get(&0), first.ty, true, expr)?
                                }
                                None => GlobalItem::Zero,
                            };
                            return Some(GlobalItem::Aggregate(vec![item]));
                        }
                        let mut items = Vec::with_capacity(fields.len());
                        for (index, field) in fields.iter().enumerate() {
                            let node = children.get(&index);
                            items.push(self.struct_field_item(node, field, expr)?);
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
                            )?);
                        }
                        Some(GlobalItem::Aggregate(items))
                    }
                    _ => self.materialize_item(children.get(&0), ty, in_aggregate, expr),
                }
            }
        }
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
    ) -> Option<GlobalItem> {
        let expected = self.module.types.get(ty).cloned()?;
        match expected {
            Type::Bool => {
                let (value, source) = self.constant_value(expr)?;
                let ConstantValue::Integer(value) = self.convert_constant(value, source, ty)? else { return None; };
                Some(GlobalItem::I32(value as i32))
            }
            Type::CFloat => {
                let value = self.constant_float(expr)?;
                let value = value as f32;
                if !value.is_finite() {
                    self.error(expr.line, expr.col, "floating initializer is not finite");
                    return None;
                }
                Some(GlobalItem::F32(value.to_bits()))
            }
            Type::CDouble | Type::CLongDouble => {
                let value = self.constant_float(expr)?;
                if !value.is_finite() {
                    self.error(expr.line, expr.col, "floating initializer is not finite");
                    return None;
                }
                Some(GlobalItem::F64(value.to_bits()))
            }
            Type::Pointer(_) => self.constant_pointer_item(expr, ty),
            Type::Function(_) => {
                if in_aggregate {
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
                } else {
                    self.constant_pointer_item(expr, ty)
                }
            }
            other if other.is_integer() => {
                let value = self.constant_value(expr).and_then(|(value, source)| self.convert_constant(value, source, ty));
                let Some(ConstantValue::Integer(value)) = value else {
                    self.error(
                        expr.line,
                        expr.col,
                        "initializer is not an integer constant expression in the TUIR C3c slice",
                    );
                    return None;
                };
                Some(integer_item(value, &other))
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

    fn constant_pointer_item(&mut self, expr: &AstExpr, ty: usize) -> Option<GlobalItem> {
        if self.is_zero_constant(expr) {
            return Some(GlobalItem::Zero);
        }
        match &expr.data {
            AstExprData::Paren(inner) => self.constant_pointer_item(inner, ty),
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
                self.constant_pointer_item(inner, target)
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
                if !self.is_char_like(pointee) && self.module.types.get(pointee) != Some(&Type::Void)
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
            AstExprData::VarRef { name, .. } => self.address_of_name(expr, name, ty),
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
                    AstExprData::VarRef { name, .. } => self.address_of_name(expr, name, ty),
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

    fn address_of_name(&mut self, expr: &AstExpr, name: &str, ty: usize) -> Option<GlobalItem> {
        if let Some(callee) = self.function_index(name) {
            return Some(GlobalItem::Address(GlobalRef::Function(callee)));
        }
        let index = if let Some(entry) = self.globals.get(name).copied() {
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
        };
        let target_ty = match &self.module.globals[index].data {
            GlobalData::Symbol(symbol) => symbol.ty,
            GlobalData::Extern(symbol) => symbol.ty,
            GlobalData::Bytes(_) => return None,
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
            GlobalData::Bytes(_) => return None,
        };
        let pointer = self.pointer_type(ty);
        let address =
            self.emit_global_address(function_id, function, entry.index, pointer, expr)?;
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
        if let Some(index) = self.module.globals.iter().position(|global| {
            matches!(&global.data, GlobalData::Extern(symbol) if symbol.name == name)
        }) {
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
                if let Some(attribute) = crate::rejected_attribute(&attributes) {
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
            crate::HeaderGlobal::CallDeref { .. } => {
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
        let mut bytes = Self::decode_string_bytes(value);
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
        match self.constant_value(expr)?.0 {
            ConstantValue::Integer(value) => Some(value),
            ConstantValue::Float(_) => None,
        }
    }

    fn constant_float(&mut self, expr: &AstExpr) -> Option<f64> {
        let (value, ty) = self.constant_value(expr)?;
        Some(self.constant_as_float(value, ty))
    }

    fn constant_as_float(&self, value: ConstantValue, ty: usize) -> f64 {
        match value {
            ConstantValue::Float(value) => value,
            ConstantValue::Integer(value) if self.module.types[ty].is_unsigned_integer_kind() => value as u64 as f64,
            ConstantValue::Integer(value) => value as f64,
        }
    }

    fn convert_constant(&self, value: ConstantValue, source: usize, target: usize) -> Option<ConstantValue> {
        let ty = &self.module.types[target];
        if ty.is_float() {
            let value = self.constant_as_float(value, source);
            return Some(ConstantValue::Float(if *ty == Type::CFloat { value as f32 as f64 } else { value }));
        }
        if *ty == Type::Bool {
            return Some(ConstantValue::Integer(i64::from(self.constant_as_float(value, source) != 0.0)));
        }
        let (_, bits, unsigned) = integer_shape(ty)?;
        let value = match value {
            ConstantValue::Integer(value) => value,
            ConstantValue::Float(value) => {
                let bound = 2f64.powi(if unsigned { bits } else { bits - 1 } as i32);
                if !value.is_finite() || value.trunc() < if unsigned { 0.0 } else { -bound } || value.trunc() >= bound {
                    return None;
                }
                if unsigned { value.trunc() as u64 as i64 } else { value.trunc() as i64 }
            }
        };
        let value = if bits == 64 { value } else if unsigned {
            (value as u64 & ((1u64 << bits) - 1)) as i64
        } else {
            (value << (64 - bits)) >> (64 - bits)
        };
        Some(ConstantValue::Integer(value))
    }

    fn constant_value(&mut self, expr: &AstExpr) -> Option<(ConstantValue, usize)> {
        let (value, ty) = match &expr.data {
            AstExprData::Int(value) | AstExprData::Char(value) => {
                let fallback = if i32::try_from(*value).is_ok() { Type::CInt } else { Type::CLongLong };
                let ty = self.literal_type(expr, fallback, Type::is_integer)?;
                (ConstantValue::Integer(*value), ty)
            }
            AstExprData::Bool(value) => (ConstantValue::Integer(i64::from(*value)), self.intern_type(Type::Bool)),
            AstExprData::Float(value) => {
                let ty = self.literal_type(expr, Type::CDouble, Type::is_float)?;
                (ConstantValue::Float(*value), ty)
            }
            AstExprData::VarRef { name, .. } => {
                let constant = self.enum_constants.get(name)?.clone();
                let ty = self.enum_integer_type(constant.underlying.as_ref(), constant.fallback, expr.line, expr.col)?;
                (ConstantValue::Integer(constant.value), ty)
            }
            AstExprData::Paren(inner) => return self.constant_value(inner),
            AstExprData::Cast { target_type, expr: inner } => {
                let (value, source) = self.constant_value(inner)?;
                let target = self.type_id(Some(target_type), expr.line, expr.col)?;
                return Some((self.convert_constant(value, source, target)?, target));
            }
            AstExprData::Unary { op, operand, is_postfix: false } => {
                let (value, source) = self.constant_value(operand)?;
                if *op == 8 {
                    return Some((ConstantValue::Integer(i64::from(self.constant_as_float(value, source) == 0.0)), self.intern_type(Type::CInt)));
                }
                let ty = self.promote_integer(source);
                let value = self.convert_constant(value, source, ty)?;
                let value = match (op, value) {
                    (5, ConstantValue::Float(value)) => ConstantValue::Float(-value),
                    (5, ConstantValue::Integer(value)) => {
                        if self.module.types[ty].is_unsigned_integer_kind() { ConstantValue::Integer(value.wrapping_neg()) }
                        else {
                            let value = value.checked_neg()?;
                            let (_, bits, _) = integer_shape(&self.module.types[ty])?;
                            if (value as i128) < -(1i128 << (bits - 1)) || (value as i128) >= (1i128 << (bits - 1)) { return None; }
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
                let (lhs, lhs_ty) = self.constant_value(left)?;
                if (*op == 17 && self.constant_as_float(lhs, lhs_ty) == 0.0) || (*op == 18 && self.constant_as_float(lhs, lhs_ty) != 0.0) {
                    return Some((ConstantValue::Integer(i64::from(*op == 18)), self.intern_type(Type::CInt)));
                }
                let (rhs, rhs_ty) = self.constant_value(right)?;
                if matches!(*op, 17 | 18) {
                    return Some((ConstantValue::Integer(i64::from(self.constant_as_float(rhs, rhs_ty) != 0.0)), self.intern_type(Type::CInt)));
                }
                let ty = if matches!(*op, 6 | 7) { self.promote_integer(lhs_ty) }
                    else if self.module.types[lhs_ty].is_float() && self.module.types[rhs_ty].is_float() { self.common_float_type(lhs_ty, rhs_ty)? }
                    else if self.module.types[lhs_ty].is_float() { lhs_ty }
                    else if self.module.types[rhs_ty].is_float() { rhs_ty }
                    else { self.usual_arithmetic_type(lhs_ty, rhs_ty)? };
                let lhs = self.convert_constant(lhs, lhs_ty, ty)?;
                let rhs_target = if matches!(*op, 6 | 7) { self.promote_integer(rhs_ty) } else { ty };
                let rhs = self.convert_constant(rhs, rhs_ty, rhs_target)?;
                let comparison = matches!(*op, 8..=13);
                let value = match (lhs, rhs) {
                    (ConstantValue::Float(a), ConstantValue::Float(b)) => {
                        if comparison {
                            ConstantValue::Integer(i64::from(match *op { 8 => a < b, 9 => a > b, 10 => a <= b, 11 => a >= b, 12 => a == b, _ => a != b }))
                        } else { ConstantValue::Float(match *op { 1 => a * b, 2 => a / b, 4 => a + b, 5 => a - b, _ => return None }) }
                    }
                    (ConstantValue::Integer(a), ConstantValue::Integer(b)) => {
                        let (_, bits, unsigned) = integer_shape(&self.module.types[ty])?;
                        let a = if unsigned { a as u64 as i128 } else { a as i128 };
                        let b = if self.module.types[rhs_target].is_unsigned_integer_kind() { b as u64 as i128 } else { b as i128 };
                        let value = match *op {
                            1 if unsigned => (a as u64).wrapping_mul(b as u64) as i128,
                            1 => a.checked_mul(b)?, 2 => a.checked_div(b)?, 3 => a.checked_rem(b)?,
                            4 => a.checked_add(b)?, 5 => a.checked_sub(b)?,
                            6 if b >= 0 && b < bits as i128 => a.checked_shl(b as u32)?,
                            7 if b >= 0 && b < bits as i128 => a >> b,
                            8 => i128::from(a < b), 9 => i128::from(a > b), 10 => i128::from(a <= b), 11 => i128::from(a >= b),
                            12 => i128::from(a == b), 13 => i128::from(a != b),
                            14 => a & b, 15 => a ^ b, 16 => a | b, _ => return None,
                        };
                        if !unsigned && !comparison && (value < -(1i128 << (bits - 1)) || value >= (1i128 << (bits - 1))) { return None; }
                        ConstantValue::Integer(value as i64)
                    }
                    _ => return None,
                };
                (value, if comparison { self.intern_type(Type::CInt) } else { ty })
            }
            _ => return None,
        };
        Some((self.convert_constant(value, ty, ty)?, ty))
    }

    pub(crate) fn is_zero_constant(&mut self, expr: &AstExpr) -> bool {
        if matches!(
            expr.kind,
            tuzo_ast::AstExprKind::Null
                | tuzo_ast::AstExprKind::Nullptr
                | tuzo_ast::AstExprKind::Nil
        ) {
            return true;
        }
        match &expr.data {
            AstExprData::Paren(inner) => self.is_zero_constant(inner),
            AstExprData::Cast { target_type, expr: inner } => {
                let Some(target) = self.type_id(Some(target_type), expr.line, expr.col) else { return false; };
                if matches!(self.module.types[target], Type::Pointer(_) | Type::Function(_)) {
                    self.is_zero_constant(inner)
                } else {
                    self.constant_int(expr) == Some(0)
                }
            },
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
    ) -> Option<Operand> {
        self.static_local_seq += 1;
        let symbol = format!(
            "__tuzo.static.{}.{}.{}",
            function.name, self.static_local_seq, name
        );
        let items = match init {
            Some(init) => self.build_global_initializer(init, ty)?,
            None => vec![GlobalItem::Zero],
        };
        let origin = Some(self.node_origin(
            decl.line,
            decl.col,
            decl.end_line,
            decl.end_col,
        ));
        self.module.globals.push(Global {
            data: GlobalData::Symbol(GlobalSymbol {
                name: symbol,
                ty,
                linkage: Linkage::Internal,
                thread_local,
                init: items,
            }),
            origin,
        });
        let index = self.module.globals.len() - 1;
        let pointer = self.pointer_type(ty);
        let origin_expr = AstExpr {
            kind: tuzo_ast::AstExprKind::VarRef,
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
    ) -> bool {
        let Some(node) = self.build_init_node(init, ty) else {
            return false;
        };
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
        let Some(shape) = self.module.types.get(ty).cloned() else {
            return false;
        };
        match shape {
            Type::Struct {
                fields, is_union, ..
            } => {
                if let Some(InitNode::Expr(value)) = node {
                    let Some(built) =
                        self.build_expr(function_id, function, value, names, locals)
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
                    // The active member is the first one; every other byte of
                    // the union must still be zero (spec §8.20).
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
                for (index, field) in fields.iter().enumerate() {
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
                }
                true
            }
            Type::Array { element, length } => {
                if let Some(InitNode::Bytes(bytes)) = node {
                    let pointer = self.emit_array_decay(
                        function_id,
                        function,
                        expr,
                        address.clone(),
                        ty,
                    );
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
                let value = match node {
                    None | Some(InitNode::Children(_)) => {
                        match self.emit_zero_store_value(function_id, function, ty, expr) {
                            Some(value) => value,
                            None => return false,
                        }
                    }
                    Some(InitNode::Bytes(_)) => {
                        self.error(expr.line, expr.col, "initializer-string requires a char array");
                        return false;
                    }
                    Some(InitNode::Expr(value)) => {
                        let Some(built) =
                            self.build_expr(function_id, function, value, names, locals)
                        else {
                            return false;
                        };
                        let Some(converted) =
                            self.convert(function_id, function, built, ty, value)
                        else {
                            return false;
                        };
                        converted
                    }
                };
                self.emit_store(function_id, function, address.clone(), value, expr);
                true
            }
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
            let Some(entry) = tuir::aggregate_layout(
                &self.module,
                owner,
                tuir::DataModel::host(),
            )
            .and_then(|layout| layout.fields.get(index).copied())
            else {
                self.error(expr.line, expr.col, "bit-field layout entry is missing");
                return false;
            };
            let value = match node {
                None | Some(InitNode::Children(_)) => {
                    match self.emit_zero_store_value(function_id, function, field.ty, expr) {
                        Some(value) => value,
                        None => return false,
                    }
                }
                Some(InitNode::Bytes(_)) => {
                    self.error(expr.line, expr.col, "initializer-string requires a char array");
                    return false;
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
        let Some((size, _)) =
            tuir::type_size_align(&self.module, ty, tuir::DataModel::host())
        else {
            self.error(expr.line, expr.col, "union object has no complete layout");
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

fn integer_item(value: i64, ty: &Type) -> GlobalItem {
    let width = match ty {
        Type::I8 => 8,
        Type::Bool => 8,
        _ => integer_shape(ty).map(|(_, width, _)| width).unwrap_or(64),
    };
    let truncated = if width >= 64 {
        value
    } else if ty.is_unsigned_integer_kind() {
        (value as u64 & ((1u64 << width) - 1)) as i64
    } else {
        (value << (64 - width)) >> (64 - width)
    };
    if width <= 32 {
        GlobalItem::I32(truncated as i32)
    } else {
        GlobalItem::I64(truncated as u64)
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