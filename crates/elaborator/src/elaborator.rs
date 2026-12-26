use ::ast::*;
use ::cst::*;
use ::symbol::*;

pub struct Elaborator {
    pub symtab: Option<SymbolTable>,
    pub result: Option<AstUnit>,
    pub current_class_sym: Option<String>,
    pub has_error: bool,
    pub err_msg: String,
    pub ns_prefix: String,
    enum_names: std::collections::HashMap<String, String>,
    enum_tags: std::collections::HashSet<String>,
    local_enum_tags: Vec<std::collections::HashSet<String>>,
    active_type_aliases: std::collections::HashSet<String>,
    same_name_value_interfaces: std::collections::HashMap<String, String>,
    value_type_self: Option<String>,
    pub task_cancellation_checkpoints: bool,
    checkpoint_return_type: Option<AstType>,
    in_defer_cleanup: bool,
    /// The `@namespace` blocks seen while flattening, in source order (see
    /// [`AstNamespace`]). They are the one thing flattening drops: a namespace's
    /// members become top-level declarations, the block itself is recorded here
    /// instead of as a wrapper node a lowering pass might not recurse into.
    pub namespaces: Vec<AstNamespace>,
    /// The `@using` declarations seen while flattening, in source order (see
    /// [`AstUsing`]). Recorded for the same reason and the same way: the binder
    /// has already resolved them and no AST declaration represents them.
    pub usings: Vec<AstUsing>,
    current_origin: Option<DeclarationOrigin>,
    pub verbose: bool,
    /// Scope stack of locally-declared variable types. Function/method bodies
    /// push a scope; `convert_dot_expr` uses this to resolve `obj.field` even
    /// when the symbol table lookup is shadowed by a same-named variable in an
    /// inlined library scope (e.g. Foundation's `tmp` vs the user's `tmp`).
    pub local_types: Vec<std::collections::HashMap<String, CstType>>,
}

impl Elaborator {
    pub fn new(symtab: Option<SymbolTable>) -> Self {
        Elaborator {
            symtab,
            result: None,
            current_class_sym: None,
            has_error: false,
            err_msg: String::new(),
            ns_prefix: String::new(),
            enum_names: std::collections::HashMap::new(),
            enum_tags: std::collections::HashSet::new(),
            local_enum_tags: Vec::new(),
            active_type_aliases: std::collections::HashSet::new(),
            same_name_value_interfaces: std::collections::HashMap::new(),
            value_type_self: None,
            task_cancellation_checkpoints: false,
            checkpoint_return_type: None,
            in_defer_cleanup: false,
            namespaces: Vec::new(),
            usings: Vec::new(),
            current_origin: None,
            verbose: false,
            local_types: Vec::new(),
        }
    }

    pub fn has_error(&self) -> bool {
        self.has_error
    }
    pub fn last_error(&self) -> &str {
        &self.err_msg
    }

    fn push_local_scope(&mut self) {
        self.local_types.push(std::collections::HashMap::new());
        self.local_enum_tags.push(std::collections::HashSet::new());
    }

    fn pop_local_scope(&mut self) {
        self.local_types.pop();
        self.local_enum_tags.pop();
    }

    /// Record a locally-declared variable's type into the innermost scope.
    fn register_local_type(&mut self, name: &str, ty: &CstType) {
        if let Some(scope) = self.local_types.last_mut() {
            scope.insert(name.to_string(), ty.clone());
        }
    }

    /// Look up a local variable's declared type (innermost scope first).
    fn lookup_local_type(&self, name: &str) -> Option<&CstType> {
        for scope in self.local_types.iter().rev() {
            if let Some(t) = scope.get(name) {
                return Some(t);
            }
        }
        None
    }

    /// The name a declaration is stored under: what was written, under the
    /// `@namespace` block it sits in.
    ///
    /// Deliberately not [`Self::ns_fqn`], which resolves a *use* of a name and
    /// therefore consults the `@using` list first. A declaration is not named by
    /// the spellings that can refer to it, and naming one through that list
    /// renamed it: with `@using A::Player;` in the file, `@namespace B {
    /// @interface Player }` declared its class as `A::Player` — one class's
    /// methods spread over the other's, and a single `A__Player` emitted.
    fn decl_name(&self, name: &str) -> String {
        if name.contains("::") || self.ns_prefix.is_empty() {
            name.to_string()
        } else {
            format!("{}{}", self.ns_prefix, name)
        }
    }

    fn ns_fqn(&self, name: &str) -> String {
        // Always check alias list first (applies to all @using forms)
        if let Some(ref st) = self.symtab {
            if let Some(entry) = st.find_using(name) {
                if !entry.is_namespace {
                    return entry.fqn.clone();
                }
            }
            // Check @using namespace entries — try <ns>::<name>
            if !name.contains("::") {
                for entry in &st.using_list {
                    if entry.is_namespace {
                        let prefixed = format!("{}::{}", entry.fqn, name);
                        if st.find_class(&prefixed).is_some()
                            || st.find_protocol(&prefixed).is_some()
                        {
                            return prefixed;
                        }
                    }
                }
            }
        }
        // A generic instantiation spelling (`Box<int>`) splits at the `<`:
        // the BASE resolves through the namespace walk and the type-arg list
        // rides along (`Freestanding::Box<int>`). Symbol-table lookups use
        // the base; the returned spelling names the instantiation — which
        // codegen keys the monomorphized clone by.
        let (name_base, name_args) = match name.find('<') {
            Some(lt) => (&name[..lt], &name[lt..]),
            None => (name, ""),
        };
        if name_base.contains("::") || self.ns_prefix.is_empty() {
            format!("{}{}", name_base, name_args)
        } else {
            format!("{}{}{}", self.ns_prefix, name_base, name_args)
        }
    }

    fn resolve_cst_type_name(ct: &mut CstType, ns_prefix: &str, symtab: &Option<SymbolTable>) {
        if let Some(ref name) = ct.name.clone() {
            if !name.contains("::") {
                // Check @using namespace entries first
                if let Some(ref st) = symtab {
                    for entry in &st.using_list {
                        if entry.is_namespace {
                            let fqn = format!("{}::{}", entry.fqn, name);
                            if st.find_type(&fqn).is_some()
                                || st.find_class(&fqn).is_some()
                                || st.find_protocol(&fqn).is_some()
                            {
                                ct.name = Some(fqn);
                                break;
                            }
                        }
                    }
                }
                // Fall back to ns_prefix (set by @namespace blocks)
                if ct.name.as_deref() == Some(name) && !ns_prefix.is_empty() {
                    let fqn = format!("{}{}", ns_prefix, name);
                    if let Some(ref st) = symtab {
                        if st.find_type(&fqn).is_some()
                            || st.find_class(&fqn).is_some()
                            || st.find_protocol(&fqn).is_some()
                        {
                            ct.name = Some(fqn);
                        }
                    }
                }
            }
        }
        if let Some(ref mut sub) = ct.subtype {
            Self::resolve_cst_type_name(sub, ns_prefix, symtab);
        }
        if let Some(ref mut bp) = ct.block_params {
            Self::resolve_cst_type_name(bp, ns_prefix, symtab);
        }
        for ta in &mut ct.type_args {
            Self::resolve_cst_type_name(ta, ns_prefix, symtab);
        }
    }

    /// Render one type argument the way codegen's mangled spellings write
    /// them (`int`, `NPString *`, `Box<int> *`) — enough to rebuild the
    /// `Class<Args>` instantiation name for class_ref.
    fn ast_type_render_args(t: &AstType) -> String {
        let base = t.name.clone().unwrap_or_else(|| match t.prim {
            TypePrim::Void => "void".into(),
            TypePrim::Char => "char".into(),
            TypePrim::Short => "short".into(),
            TypePrim::Int => "int".into(),
            TypePrim::Long => "long".into(),
            TypePrim::LongLong => "long long".into(),
            TypePrim::Float => "float".into(),
            TypePrim::Double => "double".into(),
            TypePrim::Bool => "BOOL".into(),
            TypePrim::Unsigned => "unsigned".into(),
            TypePrim::Id => "id".into(),
            TypePrim::Class => "Class".into(),
            TypePrim::Sel => "SEL".into(),
            TypePrim::Instancetype => "instancetype".into(),
            _ => "int".into(),
        });
        let inner_args = if t.type_args.is_empty() {
            String::new()
        } else {
            let rendered = t
                .type_args
                .iter()
                .map(Self::ast_type_render_args)
                .collect::<Vec<_>>()
                .join(", ");
            format!("<{}>", rendered)
        };
        let stars = if t.is_pointer { " *" } else { "" };
        format!("{}{}{}", base, inner_args, stars)
    }

    // Clang SemaLookup.cpp getIDNS isolates C tag lookup; bare Tuzo types intentionally also bind this tag.
    fn same_name_value_tag(&self, name: &str) -> Option<&str> {
        if self.same_name_value_interfaces.is_empty() {
            return None;
        }
        self.same_name_value_interfaces
            .get_key_value(&self.ns_fqn(name))
            .or_else(|| self.same_name_value_interfaces.get_key_value(name))
            .map(|(tag, _)| tag.as_str())
    }

    fn resolve_value_param_types(&self, params: &mut Option<Box<CstParam>>) {
        let mut next = params.as_deref_mut();
        while let Some(param) = next {
            if let Some(ty) = param.par_type.as_deref_mut() {
                self.resolve_value_type(ty);
            }
            next = param.next.as_deref_mut();
        }
    }

    fn resolve_value_type(&self, ty: &mut CstType) {
        if ty.prim == TypePrim::Named && matches!(ty.tag, TagKind::None | TagKind::Struct) {
            if let Some(tag) = ty
                .name
                .as_deref()
                .and_then(|name| self.same_name_value_tag(name))
            {
                ty.name = Some(tag.to_owned());
                ty.is_struct = true;
                ty.tag = TagKind::Struct;
            }
        }
        for child in [
            &mut ty.subtype,
            &mut ty.block_params,
            &mut ty.next,
            &mut ty.typeof_type,
        ] {
            if let Some(child) = child.as_deref_mut() {
                self.resolve_value_type(child);
            }
        }
        for arg in &mut ty.type_args {
            self.resolve_value_type(arg);
        }
    }

    pub fn convert_type(&mut self, ct: &CstType) -> Option<AstType> {
        let mut at = AstType::new(ct.prim);
        at.is_pointer = ct.is_pointer;
        at.is_const = ct.is_const;
        at.is_volatile = ct.is_volatile;
        at.is_restrict = ct.is_restrict;
        at.is_block = ct.is_block;
        at.is_fn_ptr = ct.is_fn_ptr;
        at.is_function_type = ct.is_function_type;
        at.is_unsigned = ct.is_unsigned;
        at.is_signed_char = ct.is_signed_char;
        at.is_complex = ct.is_complex;
        at.is_long_double = ct.is_long_double;
        at.is_tuzo_bool = ct.is_tuzo_bool;
        at.is_atomic = ct.is_atomic;
        at.is_atomic_type = ct.is_atomic_type;
        at.is_array = ct.is_array;
        at.is_struct = ct.is_struct;
        at.array_size = ct.array_size;
        at.tag = ct.tag;
        at.array_size_name = ct.array_size_name.clone();
        at.array_bound = ct
            .array_bound
            .as_deref()
            .and_then(|bound| self.convert_expr(bound))
            .map(Box::new);
        at.name = ct.name.clone();
        if ct.tag == TagKind::Enum {
            if let Some(name) = &ct.name {
                if !self.local_enum_tags.iter().any(|tags| tags.contains(name)) {
                    let mut scope = self.ns_prefix.trim_end_matches("::");
                    while !scope.is_empty() {
                        let qualified = format!("{scope}::{name}");
                        if self.enum_tags.contains(&qualified) {
                            at.name = Some(qualified);
                            break;
                        }
                        scope = scope.rsplit_once("::").map_or("", |(parent, _)| parent);
                    }
                }
            }
        }
        at.block_name = ct.block_name.clone();
        at.subtype = ct
            .subtype
            .as_ref()
            .and_then(|s| self.convert_type(s))
            .map(Box::new);
        at.next = ct
            .next
            .as_ref()
            .and_then(|n| self.convert_type(n))
            .map(Box::new);
        at.block_params = ct
            .block_params
            .as_ref()
            .and_then(|b| self.convert_type(b))
            .map(Box::new);
        at.protocol_refs = ct.protocols.clone();
        at.type_args = ct
            .type_args
            .iter()
            .filter_map(|a| self.convert_type(a))
            .collect();
        // Nullability annotation, carried purely for the checker. Codegen
        // never reads it, so this costs nothing at runtime.
        at.nulls = ct.nulls;
        // An anonymous inline struct/union body (`static struct { … } t[N];`)
        // travels as raw text so codegen can re-emit the layout verbatim.
        at.anon_struct_body = ct.anon_struct_body.clone();
        at.anon_struct_fields = ct
            .anon_struct_fields
            .iter()
            .filter_map(|field| self.convert_decl(field))
            .collect();
        at.anon_struct_attributes = ct.anon_struct_attributes.clone();
        at.anon_struct_std_attributes = ct.anon_struct_std_attributes.clone();
        at.is_variadic = ct.is_variadic;
        // C23 bit-precise integer identity (width + signedness) must survive
        // elaboration, or every `_BitInt(N)` local collapses to plain `int`.
        at.is_bitint = ct.is_bitint;
        at.bitint_width = ct.bitint_width;
        at.bitint_width_text = ct.bitint_width_text.clone();
        at.typeof_type = ct
            .typeof_type
            .as_deref()
            .and_then(|ty| self.convert_type(ty))
            .map(Box::new);
        at.typeof_expr = ct
            .typeof_expr
            .as_deref()
            .and_then(|expr| self.convert_expr(expr))
            .map(Box::new);
        at.typeof_unqual = ct.typeof_unqual;
        if ct.prim == TypePrim::Named && ct.tag == TagKind::None && ct.subtype.is_none() {
            if let Some(name) = ct.name.as_deref() {
                let target = self
                    .symtab
                    .as_ref()
                    .and_then(|st| st.find_using(name))
                    .and_then(|entry| entry.target_type.clone());
                if let Some(target) = target {
                    if !self.active_type_aliases.insert(name.to_owned()) {
                        self.has_error = true;
                        self.err_msg = format!("cyclic @using type alias `{name}`");
                        return None;
                    }
                    let resolved = self.convert_type(&target);
                    self.active_type_aliases.remove(name);
                    let mut resolved = resolved?;
                    resolved.is_const |= at.is_const;
                    resolved.is_volatile |= at.is_volatile;
                    resolved.is_restrict |= at.is_restrict;
                    resolved.is_atomic |= at.is_atomic;
                    if at.nulls != Nullability::Unspecified {
                        resolved.nulls = at.nulls;
                    }
                    resolved.next = at.next;
                    return Some(resolved);
                }
            }
        }
        // Resolve class/protocol refs from symbol table (like C's convert_type_node)
        if at.prim == TypePrim::Named && matches!(at.tag, TagKind::None | TagKind::Struct) {
            if let Some(tag) = at
                .name
                .as_deref()
                .and_then(|name| self.same_name_value_tag(name))
            {
                at.name = Some(tag.to_owned());
                at.is_struct = true;
                at.tag = TagKind::Struct;
                return Some(at);
            }
        }
        if let Some(ref st) = self.symtab {
            let raw_name = at.name.clone();
            if let Some(ref name) = raw_name {
                if at.prim == TypePrim::Named {
                    // Check if this name is a @using alias with type info
                    // (e.g. `SecTunnel` → `Network::Security::QuantumPacket<...>*`)
                    if let Some(entry) = st.find_using(name) {
                        if !entry.is_namespace {
                            at.name = Some(entry.fqn.clone());
                            at.is_pointer = entry.ptr_level > 0 || ct.is_pointer;
                            // Handle `@using Alias = id<Protocol>` → convert to TypePrim::Id
                            if entry.fqn.starts_with("id<") && entry.fqn.ends_with(">") {
                                let proto = &entry.fqn[3..entry.fqn.len() - 1];
                                at.prim = TypePrim::Id;
                                at.protocol_refs = vec![proto.to_string()];
                                at.name = None;
                            } else if let Some(cls) = st.find_class(&entry.fqn) {
                                at.class_ref = Some(cls.name.clone());
                            }
                        }
                    } else {
                        let fqn = self.ns_fqn(name);
                        // True monomorphization: a receiver typed
                        // `Box<int> *` must carry the INSTANTIATION spelling
                        // (`Box<int>`) in class_ref, because codegen keys the
                        // monomorphized clone by exactly that mangled flat
                        // name (`Box_int`). The parser keeps name and
                        // type_args in SEPARATE fields (`Box` + [int]), so
                        // the mangled spelling is rebuilt here from type_args
                        // rather than parsed out of the name.
                        let args_suffix = if at.type_args.is_empty() {
                            String::new()
                        } else {
                            let rendered = at
                                .type_args
                                .iter()
                                .map(|a| Self::ast_type_render_args(a))
                                .collect::<Vec<_>>()
                                .join(", ");
                            format!("<{}>", rendered)
                        };
                        if !args_suffix.is_empty() {
                            let found = st.find_class(&fqn).or_else(|| st.find_class(name));
                            if let Some(cls) = found {
                                // class_ref carries the INSTANTIATION spelling
                                // (`NPBox<Thing>`) — codegen keys the
                                // monomorphized clone by it. `name` stays the
                                // bare base: the checker's substitution and
                                // every consumer reading `.name` pair it with
                                // `.type_args` themselves. A param-keyed
                                // spelling (`ChainArray<T>` inside ChainBox's
                                // body) bakes the parameter names into the
                                // marker flat (`ChainArray_T`) — the closure
                                // cloner's rewrite anchor: template bodies
                                // dispatch through it (forwarders delegate to
                                // the base), clones rewrite it to the real
                                // specialization.
                                let _ = &cls;
                                at.class_ref = Some(format!("{}{}", cls.name.clone(), args_suffix));
                            }
                        }
                        if at.class_ref.is_none() {
                            if let Some(cls) = st.find_class(&fqn).or_else(|| st.find_class(name)) {
                                at.class_ref = Some(cls.name.clone());
                            }
                        }
                        if let Some(proto) =
                            st.find_protocol(&fqn).or_else(|| st.find_protocol(name))
                        {
                            at.protocol_ref = Some(proto.name.clone());
                        }
                    }
                }
            }
        }
        Some(at)
    }

    pub fn convert_expr(&mut self, ce: &CstExpr) -> Option<AstExpr> {
        let line = ce.line;
        let col = ce.col;
        // The CST node's own end. Named separately because the arms below arm
        // shadow `ce` with the *converted callee*, and a call's extent is the
        // whole `callee(args)`, not the callee alone.
        let cst_end = (ce.end_line, ce.end_col);
        let ae = match &ce.data {
            CstExprData::Await { inner } => AstExpr {
                kind: AstExprKind::Await,
                expr_type: None,
                line,
                col,
                data: AstExprData::Await {
                    inner: Box::new(self.convert_expr(inner).unwrap_or_else(make_int_expr)),
                    cancel_exit: self.checkpoint_return_type.as_ref().map(|ret| {
                        Box::new(Self::task_cancellation_exit(
                            ret,
                            (line, col, ce.end_line, ce.end_col),
                        ))
                    }),
                },
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::Boxed(inner) => AstExpr {
                kind: AstExprKind::Boxed,
                expr_type: None,
                line,
                col,
                data: AstExprData::Boxed(Box::new(
                    self.convert_expr(inner).unwrap_or_else(make_int_expr),
                )),
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::StmtExpr(body) => AstExpr {
                kind: AstExprKind::StmtExpr,
                expr_type: None,
                line,
                col,
                data: AstExprData::StmtExpr(
                    body.iter().filter_map(|s| self.convert_stmt(s)).collect(),
                ),
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            // C23 `nullptr`: the value payload is 0 so the existing null
            // pointer constant tests still see a null value, while the type
            // stays the distinct `nullptr_t` the checker enforces conversions
            // against (ISO/IEC 9899:2024 6.4.4.6, 6.3.2.3).
            CstExprData::Integer(val) if ce.kind == CstExprKind::Nullptr => AstExpr {
                kind: AstExprKind::Nullptr,
                expr_type: Some(Box::new(AstType::nullptr_t())),
                line,
                col,
                data: AstExprData::Int(*val),
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::Integer(val) => AstExpr {
                kind: AstExprKind::Int,
                expr_type: ce
                    .expr_type
                    .as_ref()
                    .and_then(|t| self.convert_type(t))
                    .map(Box::new),
                line,
                col,
                data: AstExprData::Int(*val),
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::Float(val) => AstExpr {
                kind: AstExprKind::Float,
                expr_type: ce
                    .expr_type
                    .as_ref()
                    .and_then(|t| self.convert_type(t))
                    .map(Box::new),
                line,
                col,
                data: AstExprData::Float(*val),
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::FloatRaw(raw) => AstExpr {
                kind: AstExprKind::Float,
                expr_type: ce
                    .expr_type
                    .as_ref()
                    .and_then(|t| self.convert_type(t))
                    .map(Box::new),
                line,
                col,
                data: AstExprData::FloatRaw(raw.clone()),
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::String(s) => AstExpr {
                kind: AstExprKind::String,
                expr_type: None,
                line,
                col,
                data: AstExprData::String(s.clone()),
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::AtString(s) => AstExpr {
                kind: AstExprKind::AtString,
                expr_type: None,
                line,
                col,
                data: AstExprData::AtString(s.clone()),
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::Char(val) => AstExpr {
                kind: AstExprKind::Char,
                // C23 `u8'c'` arrives pre-typed as `unsigned char`; plain
                // character constants keep the checker's `char` inference.
                expr_type: ce
                    .expr_type
                    .as_ref()
                    .and_then(|t| self.convert_type(t))
                    .map(Box::new),
                line,
                col,
                data: AstExprData::Char(*val),
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::Bool(val) => AstExpr {
                kind: AstExprKind::Bool,
                expr_type: None,
                line,
                col,
                data: AstExprData::Bool(*val),
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::Ident(name) => match ce.kind {
                CstExprKind::Nil => AstExpr {
                    kind: AstExprKind::Nil,
                    expr_type: None,
                    line,
                    col,
                    data: AstExprData::VarRef {
                        sym: None,
                        name: "nil".into(),
                    },
                    end_line: ce.end_line,
                    end_col: ce.end_col,
                },
                CstExprKind::Null => AstExpr {
                    kind: AstExprKind::Null,
                    expr_type: None,
                    line,
                    col,
                    data: AstExprData::VarRef {
                        sym: None,
                        name: "NULL".into(),
                    },
                    end_line: ce.end_line,
                    end_col: ce.end_col,
                },
                CstExprKind::Self_ => AstExpr {
                    kind: AstExprKind::Self_,
                    expr_type: None,
                    line,
                    col,
                    data: AstExprData::VarRef {
                        sym: None,
                        name: "self".into(),
                    },
                    end_line: ce.end_line,
                    end_col: ce.end_col,
                },
                CstExprKind::Super => AstExpr {
                    kind: AstExprKind::Super,
                    expr_type: None,
                    line,
                    col,
                    data: AstExprData::VarRef {
                        sym: None,
                        name: "super".into(),
                    },
                    end_line: ce.end_line,
                    end_col: ce.end_col,
                },
                CstExprKind::Cmd => AstExpr {
                    kind: AstExprKind::VarRef,
                    expr_type: None,
                    line,
                    col,
                    data: AstExprData::VarRef {
                        sym: None,
                        name: "_cmd".into(),
                    },
                    end_line: ce.end_line,
                    end_col: ce.end_col,
                },
                _ => self
                    .convert_ident_expr(line, col, ce.end_line, ce.end_col, name)
                    .unwrap_or_else(|| AstExpr {
                        kind: AstExprKind::VarRef,
                        expr_type: None,
                        line,
                        col,
                        data: AstExprData::VarRef {
                            sym: None,
                            name: name.clone(),
                        },
                        end_line: ce.end_line,
                        end_col: ce.end_col,
                    }),
            },
            CstExprData::Selector(s) => AstExpr {
                kind: AstExprKind::Selector,
                expr_type: None,
                line,
                col,
                data: AstExprData::Selector(s.clone()),
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::Protocol(s) => AstExpr {
                kind: AstExprKind::Selector,
                expr_type: None,
                line,
                col,
                data: AstExprData::Selector(s.clone()),
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::Encode(ty) => AstExpr {
                kind: AstExprKind::Sizeof,
                expr_type: None,
                line,
                col,
                data: AstExprData::Sizeof {
                    type_expr: self
                        .convert_type(ty)
                        .unwrap_or_else(|| AstType::new(TypePrim::Void)),
                    expr: None,
                },
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::Sizeof { type_expr, expr } => AstExpr {
                kind: AstExprKind::Sizeof,
                expr_type: None,
                line,
                col,
                data: AstExprData::Sizeof {
                    type_expr: self
                        .convert_type(type_expr)
                        .unwrap_or_else(|| AstType::new(TypePrim::Void)),
                    expr: expr
                        .as_ref()
                        .map(|e| Box::new(self.convert_expr(e).unwrap_or_else(make_int_expr))),
                },
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::Typeof(ty) => AstExpr {
                kind: AstExprKind::Sizeof,
                expr_type: None,
                line,
                col,
                data: AstExprData::Sizeof {
                    type_expr: self
                        .convert_type(ty)
                        .unwrap_or_else(|| AstType::new(TypePrim::Void)),
                    expr: None,
                },
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::Alignof(ty) => AstExpr {
                kind: AstExprKind::Alignof,
                expr_type: None,
                line,
                col,
                data: AstExprData::Alignof(
                    self.convert_type(ty)
                        .unwrap_or_else(|| AstType::new(TypePrim::Void)),
                ),
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::TypeLiteral(ty) => AstExpr {
                kind: AstExprKind::TypeLiteral,
                expr_type: None,
                line,
                col,
                data: AstExprData::TypeLiteral(
                    self.convert_type(ty)
                        .unwrap_or_else(|| AstType::new(TypePrim::Void)),
                ),
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::Paren(e) => {
                // Keep the grouping: AST `Paren` is re-emitted with parentheses
                // by codegen. Unwrapping here (the old behavior) dropped the
                // user's explicit grouping — `(a = b) != c` miscompiled as
                // `a = b != c`.
                let inner = self.convert_expr(e).unwrap_or_else(make_int_expr);
                AstExpr {
                    kind: ast::AstExprKind::Paren,
                    expr_type: inner.expr_type.clone(),
                    line,
                    col,
                    data: AstExprData::Paren(Box::new(inner)),
                    end_line: ce.end_line,
                    end_col: ce.end_col,
                }
            }
            CstExprData::Generic { control, assocs } => {
                let control_ast = self.convert_expr(control).unwrap_or_else(make_int_expr);
                let assocs_ast: Vec<AstGenericAssoc> = assocs
                    .iter()
                    .map(|a| AstGenericAssoc {
                        type_name: a.type_name.as_ref().and_then(|t| self.convert_type(t)),
                        expr: self.convert_expr(&a.expr).unwrap_or_else(make_int_expr),
                    })
                    .collect();
                AstExpr {
                    kind: AstExprKind::Generic,
                    expr_type: None,
                    line,
                    col,
                    data: AstExprData::Generic {
                        control: Box::new(control_ast),
                        assocs: assocs_ast,
                    },
                    end_line: ce.end_line,
                    end_col: ce.end_col,
                }
            }
            CstExprData::NumberLit(e) => self.convert_expr(e).unwrap_or_else(make_int_expr),
            CstExprData::Message {
                receiver,
                selector,
                args,
            } => {
                let mut is_class_method = false;
                let mut is_super = false;
                let mut super_name = None;
                // Check if receiver is a class name (like C's convert_expr lines 207-216)
                let receiver_class_name = if let Some(ref st) = self.symtab {
                    if let CstExprData::Ident(ref name) = receiver.data {
                        let fqn = self.ns_fqn(name);
                        if st.find_class(&fqn).is_some() {
                            is_class_method = true;
                            Some(fqn)
                        } else if st.find_class(name).is_some() {
                            is_class_method = true;
                            None
                        } else if let Some(lt) = name.find('<') {
                            // Generic type reference like `LogBuffer<LogTool::LogEntry*>`
                            // Strip type args to check if the base class is registered.
                            let base_name = &name[..lt];
                            let args_part = &name[lt..]; // `<LogTool::LogEntry*>`
                            let base_fqn = self.ns_fqn(base_name);
                            if st.find_class(&base_fqn).is_some() {
                                is_class_method = true;
                                Some(format!("{}{}", base_fqn, args_part))
                            } else if st.find_class(base_name).is_some() {
                                is_class_method = true;
                                Some(name.clone())
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let CstExprData::Ident(name) = &receiver.data {
                    if self.lookup_local_type(name).is_none() {
                        let tag = if receiver.kind == CstExprKind::Self_ {
                            self.value_type_self.clone()
                        } else if is_class_method {
                            receiver_class_name
                                .as_ref()
                                .or(Some(name))
                                .filter(|tag| self.same_name_value_interfaces.contains_key(*tag))
                                .cloned()
                        } else {
                            None
                        };
                        if let Some(tag) = tag {
                            // Clang CGExpr.cpp (EmitCallee): a named function is a direct callee.
                            let symbol = Self::value_method_symbol(&tag, selector, true);
                            return Some(AstExpr {
                                kind: AstExprKind::FuncCall,
                                expr_type: None,
                                line,
                                col,
                                data: AstExprData::FuncCall {
                                    value_type_receiver: Some((
                                        (receiver.line, receiver.col),
                                        (receiver.end_line, receiver.end_col),
                                    )),
                                    func: None,
                                    name: symbol,
                                    callee: None,
                                    args: args
                                        .iter()
                                        .filter_map(|a| self.convert_expr(a))
                                        .collect(),
                                },
                                end_line: ce.end_line,
                                end_col: ce.end_col,
                            });
                        }
                    } else if receiver_class_name
                        .as_ref()
                        .or(Some(name))
                        .is_some_and(|tag| self.same_name_value_interfaces.contains_key(tag))
                    {
                        is_class_method = false;
                    }
                }
                let receiver_class_name = if is_class_method {
                    receiver_class_name
                } else {
                    None
                };
                // Handle super receiver (like C's convert_expr lines 217-222)
                if receiver.kind == CstExprKind::Super {
                    is_super = true;
                    if let Some(ref st) = self.symtab {
                        if let Some(ref cls_name) = self.current_class_sym {
                            if let Some(csym) = st.find_class(cls_name) {
                                if let SymbolData::Class { ref superclass, .. } = csym.data {
                                    super_name = superclass.clone();
                                }
                            }
                        }
                    }
                    // If super_name is still None (e.g. @implementation doesn't have superclass),
                    // walk the class hierarchy to find it
                    if super_name.is_none() {
                        if let Some(ref st) = self.symtab {
                            if let Some(ref cls_name) = self.current_class_sym {
                                if let Some(csym) = st.find_class(cls_name) {
                                    if let SymbolData::Class { ref superclass, .. } = csym.data {
                                        super_name = superclass.clone();
                                    }
                                }
                            }
                        }
                    }
                }
                let ae = AstExpr {
                    kind: AstExprKind::MsgSend,
                    expr_type: None,
                    line,
                    col,
                    data: AstExprData::MsgSend {
                        receiver: Box::new(if let Some(ref fqn) = receiver_class_name {
                            // Use the resolved class name (with namespace prefix) for the receiver
                            AstExpr {
                                kind: AstExprKind::VarRef,
                                expr_type: receiver
                                    .expr_type
                                    .as_deref()
                                    .and_then(|ty| self.convert_type(ty))
                                    .map(Box::new),
                                line,
                                col,
                                data: AstExprData::VarRef {
                                    sym: None,
                                    name: fqn.clone(),
                                },
                                end_line: ce.end_line,
                                end_col: ce.end_col,
                            }
                        } else {
                            self.convert_expr(receiver).unwrap_or_else(make_self_expr)
                        }),
                        method: None,
                        vtable_index: -1,
                        is_class_method,
                        is_super,
                        super_name,
                        selector: selector.clone(),
                        args: args.iter().filter_map(|a| self.convert_expr(a)).collect(),
                    },
                    end_line: ce.end_line,
                    end_col: ce.end_col,
                };
                ae
            }
            CstExprData::Dot { object, property } => {
                self.convert_dot_expr(line, col, ce.end_line, ce.end_col, object, property, false)
            }
            CstExprData::Arrow { object, property } => {
                self.convert_dot_expr(line, col, ce.end_line, ce.end_col, object, property, true)
            }
            CstExprData::Unary {
                op,
                operand,
                is_postfix,
            } => AstExpr {
                kind: AstExprKind::Unary,
                expr_type: None,
                line,
                col,
                data: AstExprData::Unary {
                    op: *op,
                    operand: Box::new(self.convert_expr(operand).unwrap_or_else(make_int_expr)),
                    is_postfix: *is_postfix,
                },
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::Assign { target, value } => AstExpr {
                kind: AstExprKind::Assign,
                expr_type: None,
                line,
                col,
                data: AstExprData::Assign {
                    target: Box::new(self.convert_expr(target).unwrap_or_else(make_int_expr)),
                    value: Box::new(self.convert_expr(value).unwrap_or_else(make_int_expr)),
                },
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::Binary { op, left, right } => AstExpr {
                kind: AstExprKind::Binary,
                expr_type: None,
                line,
                col,
                data: AstExprData::Binary {
                    op: *op,
                    left: Box::new(self.convert_expr(left).unwrap_or_else(make_int_expr)),
                    right: Box::new(self.convert_expr(right).unwrap_or_else(make_int_expr)),
                },
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::Ternary {
                cond,
                true_expr,
                false_expr,
            } => AstExpr {
                kind: AstExprKind::Ternary,
                expr_type: None,
                line,
                col,
                data: AstExprData::Ternary {
                    cond: Box::new(self.convert_expr(cond).unwrap_or_else(make_int_expr)),
                    then: Box::new(self.convert_expr(true_expr).unwrap_or_else(make_int_expr)),
                    else_: Box::new(self.convert_expr(false_expr).unwrap_or_else(make_int_expr)),
                },
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::Cast { target_type, expr } => AstExpr {
                kind: AstExprKind::Cast,
                expr_type: None,
                line,
                col,
                data: AstExprData::Cast {
                    target_type: self
                        .convert_type(target_type)
                        .unwrap_or_else(|| AstType::new(TypePrim::Void)),
                    expr: Box::new(self.convert_expr(expr).unwrap_or_else(make_int_expr)),
                },
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::Call { callee, args } => {
                let args_list: Vec<AstExpr> =
                    args.iter().filter_map(|a| self.convert_expr(a)).collect();
                let name = match callee.data {
                    CstExprData::Ident(ref n) => n.clone(),
                    _ => String::new(),
                };
                let converted_callee = self.convert_expr(callee);
                // `(block)(args)` — a Paren-wrapped callee: look through the
                // paren so a parenthesized block literal (or member target)
                // still keeps its callee here. Without this the call loses
                // its target and renders as `(args)` — probe-verified silent
                // miscompile (the block never ran; with args the arg echoed
                // back as the "result", with none it emitted `()`).
                let callee_for_call = converted_callee.map(|ce| match &ce.data {
                    AstExprData::Paren(inner) => inner.as_ref().clone(),
                    _ => ce.clone(),
                });
                if let Some(ref ce) = callee_for_call {
                    // A callee that is not a plain NAME keeps its expression:
                    // the call of a call result (`f(x)(y)`), of a subscript
                    // (`t[i](y)`), of a member (`w.cb(y)`), of a cast, of a
                    // prefix operator, of a block. This used to be an allow-list
                    // enumerating the shapes someone had thought of, and every
                    // shape missing from it was SILENTLY DROPPED: `pick(0)(10, 4)`
                    // rendered as `(10, 4)`, so the inner call and its arguments
                    // vanished and the comma expression's value came back as the
                    // "result" (probe-verified silent miscompile). Invert it: a
                    // plain name goes down the name/symbol path below, anything
                    // else keeps its callee.
                    let mut designator = ce;
                    while let AstExprData::Paren(inner) = &designator.data {
                        designator = inner;
                    }
                    let named_function = match &designator.data {
                        AstExprData::VarRef { name, .. } => self
                            .symtab
                            .as_ref()
                            .filter(|_| self.lookup_local_type(name).is_none())
                            .and_then(|st| st.lookup(name))
                            .filter(|s| s.kind == SymbolKind::Function)
                            .map(|s| s.name.clone()),
                        _ => None,
                    };
                    let callee_is_plain_name =
                        matches!(ce.data, AstExprData::VarRef { .. }) || named_function.is_some();
                    if !callee_is_plain_name {
                        // Keep the callee so codegen emits the call instead of
                        // dropping it.
                        AstExpr {
                            kind: AstExprKind::FuncCall,
                            expr_type: None,
                            line,
                            col,
                            data: AstExprData::FuncCall {
                                value_type_receiver: None,
                                func: None,
                                name,
                                callee: Some(Box::new(ce.clone())),
                                args: args_list,
                            },
                            end_line: cst_end.0,
                            end_col: cst_end.1,
                        }
                    } else {
                        let name = match &designator.data {
                            AstExprData::VarRef { name, .. } => name.clone(),
                            _ => name,
                        };
                        AstExpr {
                            kind: AstExprKind::FuncCall,
                            expr_type: None,
                            line,
                            col,
                            data: AstExprData::FuncCall {
                                value_type_receiver: None,
                                func: named_function,
                                name,
                                callee: None,
                                args: args_list,
                            },
                            end_line: cst_end.0,
                            end_col: cst_end.1,
                        }
                    }
                } else {
                    AstExpr {
                        kind: AstExprKind::FuncCall,
                        expr_type: None,
                        line,
                        col,
                        data: AstExprData::FuncCall {
                            value_type_receiver: None,
                            func: None,
                            name,
                            callee: None,
                            args: args_list,
                        },
                        end_line: cst_end.0,
                        end_col: cst_end.1,
                    }
                }
            }
            CstExprData::Subscript { object, key } => AstExpr {
                kind: AstExprKind::Subscript,
                expr_type: None,
                line,
                col,
                data: AstExprData::Subscript {
                    object: Box::new(self.convert_expr(object).unwrap_or_else(make_int_expr)),
                    key: Box::new(self.convert_expr(key).unwrap_or_else(make_int_expr)),
                },
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::Comma(exprs) => AstExpr {
                kind: AstExprKind::Comma,
                expr_type: None,
                line,
                col,
                data: AstExprData::Comma(
                    exprs.iter().filter_map(|e| self.convert_expr(e)).collect(),
                ),
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::ArrayLit(exprs) => AstExpr {
                kind: AstExprKind::ArrayLit,
                expr_type: None,
                line,
                col,
                data: AstExprData::ArrayLit(
                    exprs.iter().filter_map(|e| self.convert_expr(e)).collect(),
                ),
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::DictLit { keys, values } => AstExpr {
                kind: AstExprKind::DictLit,
                expr_type: None,
                line,
                col,
                data: AstExprData::DictLit {
                    keys: keys.iter().filter_map(|k| self.convert_expr(k)).collect(),
                    values: values.iter().filter_map(|v| self.convert_expr(v)).collect(),
                },
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::Block {
                params,
                return_type,
                body,
                is_async,
                ..
            } => {
                let mut ast_params = Vec::new();
                let mut bp = params.as_ref().map(|p| &**p);
                while let Some(param) = bp {
                    let pt = param
                        .par_type
                        .as_ref()
                        .and_then(|t| self.convert_type(t))
                        .unwrap_or_else(|| AstType::new(TypePrim::Int));
                    let pn = param.name.clone().unwrap_or_else(|| String::new());
                    ast_params.push((pt, pn));
                    bp = param.next.as_ref().map(|n| &**n);
                }
                AstExpr {
                    kind: AstExprKind::BlockLit,
                    expr_type: None,
                    line,
                    col,
                    data: AstExprData::Block {
                        params: ast_params,
                        return_type: return_type
                            .as_ref()
                            .and_then(|t| self.convert_type(t))
                            .map(Box::new),
                        body: body
                            .as_ref()
                            .and_then(|b| {
                                self.convert_callable_body(b, *is_async, return_type.as_deref())
                            })
                            .map(Box::new),
                        is_async: *is_async,
                    },
                    end_line: ce.end_line,
                    end_col: ce.end_col,
                }
            }
            CstExprData::InitList(exprs) => AstExpr {
                kind: AstExprKind::InitList,
                expr_type: None,
                line,
                col,
                data: AstExprData::InitList(
                    exprs.iter().filter_map(|e| self.convert_expr(e)).collect(),
                ),
                end_line: ce.end_line,
                end_col: ce.end_col,
            },
            CstExprData::DesignatedInit { designators, expr } => {
                let conv_d = |d: &CstDesignator| -> AstDesignator {
                    match d {
                        CstDesignator::Member(n) => AstDesignator::Member(n.clone()),
                        CstDesignator::Index(ix) => AstDesignator::Index(Box::new(
                            self.convert_expr(ix).unwrap_or_else(make_int_expr),
                        )),
                    }
                };
                AstExpr {
                    kind: AstExprKind::DesignatedInit,
                    expr_type: None,
                    line,
                    col,
                    data: AstExprData::DesignatedInit {
                        designators: designators.iter().map(conv_d).collect(),
                        expr: Box::new(self.convert_expr(expr).unwrap_or_else(make_int_expr)),
                    },
                    end_line: ce.end_line,
                    end_col: ce.end_col,
                }
            }
        };
        Some(ae)
    }

    fn convert_ivar_ref(
        &mut self,
        line: usize,
        col: usize,
        end_line: usize,
        end_col: usize,
        name: &str,
    ) -> Option<AstExpr> {
        if let Some(ref st) = self.symtab {
            if let Some(ref cls_name) = self.current_class_sym {
                let mut cls = st.find_class(cls_name);
                while let Some(csym) = cls {
                    if let SymbolData::Class { ref ivars, .. } = csym.data {
                        if ivars.contains(&name.to_string()) {
                            return Some(AstExpr {
                                kind: AstExprKind::IvarRef,
                                expr_type: None,
                                line,
                                col,
                                data: AstExprData::IvarRef {
                                    ivar: Some(name.to_string()),
                                    cls: Some(csym.name.clone()),
                                    obj: Box::new(AstExpr {
                                        kind: AstExprKind::Self_,
                                        expr_type: None,
                                        line,
                                        col,
                                        data: AstExprData::VarRef {
                                            sym: None,
                                            name: "self".into(),
                                        },
                                        end_line,
                                        end_col,
                                    }),
                                },
                                end_line,
                                end_col,
                            });
                        }
                    }
                    // Walk superclass chain (like C's elaborator)
                    if let SymbolData::Class { ref superclass, .. } = csym.data {
                        cls = superclass.as_ref().and_then(|s| st.find_class(s));
                    } else {
                        cls = None;
                    }
                }
            }
        }
        None
    }

    fn convert_dot_expr(
        &mut self,
        line: usize,
        col: usize,
        end_line: usize,
        end_col: usize,
        object: &CstExpr,
        property: &str,
        is_arrow: bool,
    ) -> AstExpr {
        // Self/super access (like C's elaborator lines 231-257)
        if object.kind == CstExprKind::Self_ || object.kind == CstExprKind::Super {
            if let Some(st) = &self.symtab {
                if let Some(cls) = &self.current_class_sym {
                    // Walk the superclass chain: a subclass method may reference
                    // an ivar inherited from a base class (`self->_handle` where
                    // `_handle` lives on the base). Without the walk the ivar
                    // fell through to an untyped PropRef and codegen emitted a
                    // bare `self->_handle` with the wrong struct cast (bug #3).
                    let mut cur = st.find_class(cls);
                    let mut owner_cls: Option<String> = None;
                    let mut found_ivar = false;
                    while let Some(csym) = cur {
                        if let SymbolData::Class {
                            ref ivars,
                            ref superclass,
                            ..
                        } = csym.data
                        {
                            if ivars.iter().any(|iv| iv == property) {
                                owner_cls = Some(csym.name.clone());
                                found_ivar = true;
                                break;
                            }
                            cur = superclass.as_ref().and_then(|s| st.find_class(s));
                        } else {
                            break;
                        }
                    }
                    if found_ivar {
                        let owner = owner_cls.unwrap_or_else(|| cls.clone());
                        return AstExpr {
                            kind: AstExprKind::IvarRef,
                            expr_type: None,
                            line,
                            col,
                            data: AstExprData::IvarRef {
                                ivar: Some(property.to_string()),
                                cls: Some(owner),
                                obj: Box::new(AstExpr {
                                    kind: AstExprKind::Self_,
                                    expr_type: None,
                                    line,
                                    col,
                                    data: AstExprData::VarRef {
                                        sym: None,
                                        name: "self".into(),
                                    },
                                    end_line,
                                    end_col,
                                }),
                            },
                            end_line,
                            end_col,
                        };
                    }
                    // Not an ivar — check properties on this class (properties
                    // are not inherited through this path yet).
                    if let Some(csym) = st.find_class(cls) {
                        if let SymbolData::Class { ref properties, .. } = csym.data {
                            for p in properties {
                                if p == property {
                                    // ObjC instances are always `Type *` (pointer to
                                    // struct) in the generated C, so property access
                                    // must emit `->` regardless of source `.`/`->`.
                                    return AstExpr {
                                        kind: AstExprKind::PropRef,
                                        expr_type: None,
                                        line,
                                        col,
                                        data: AstExprData::PropRef {
                                            prop: Some(property.to_string()),
                                            cls: Some(cls.clone()),
                                            obj: Box::new(AstExpr {
                                                kind: AstExprKind::Self_,
                                                expr_type: None,
                                                line,
                                                col,
                                                data: AstExprData::VarRef {
                                                    sym: None,
                                                    name: "self".into(),
                                                },
                                                end_line,
                                                end_col,
                                            }),
                                            name: property.to_string(),
                                            is_arrow: true,
                                        },
                                        end_line,
                                        end_col,
                                    };
                                }
                            }
                        }
                    }
                }
            }
        }
        // Where a dot access lands: an ivar or property declared on the
        // receiver's class OR any ancestor — `(is_ivar, defining class)`.
        // Filled in below (pure symbol-table walk, no `&mut self`), then turned
        // into a node once the symtab borrow is released.
        let mut dot_hit: Option<(bool, Option<String>)> = None;
        // Non-self object access (like C's elaborator lines 259-353)
        if let Some(ref st) = self.symtab {
            if let CstExprData::Ident(ref obj_name) = object.data {
                let mut cls = None;
                // Prefer the current function's LOCAL variable type. The symbol
                // table is unscoped, so a same-named local in an inlined library
                // (e.g. `NPObject *tmp`) can shadow the user's typed variable.
                if let Some(local_ty) = self.lookup_local_type(obj_name).cloned() {
                    let mut t: Option<&CstType> = Some(&local_ty);
                    loop {
                        let (p, is_pt, sub) = match t {
                            Some(tp) => (tp.prim, tp.is_pointer, tp.subtype.as_ref().map(|s| &**s)),
                            None => break,
                        };
                        // A named type that names a class resolves directly.
                        if p == TypePrim::Named || p == TypePrim::Id {
                            if let Some(name) = t.and_then(|tp| tp.name.as_ref()) {
                                if let Some(found_cls) = st.find_class(name) {
                                    cls = Some(found_cls);
                                    break;
                                }
                            }
                            if !is_pt {
                                break;
                            }
                        }
                        if is_pt {
                            if let Some(s) = sub {
                                if let Some(ref sname) = s.name {
                                    if let Some(found_cls) = st.find_class(sname) {
                                        cls = Some(found_cls);
                                        break;
                                    }
                                }
                            }
                            t = sub;
                        } else {
                            break;
                        }
                    }
                }
                // Try symtab lookup for the object variable (only if local type
                // resolution didn't already pin a class).
                if cls.is_none() {
                    if let Some(obj_sym) = st.lookup(obj_name) {
                        match &obj_sym.data {
                            SymbolData::Variable { var_type, .. }
                            | SymbolData::Ivar {
                                ivar_type: var_type,
                                ..
                            } => {
                                let mut t = var_type.as_ref().map(|t| &**t);
                                let mut found = false;
                                while let Some(tp) = t {
                                    if let Some(ref cr) = tp.class_ref {
                                        cls = st.find_class(cr);
                                        found = true;
                                        break;
                                    }
                                    // Fallback: if class_ref is None but name is set, try the name directly
                                    // and also try the ns_fqn-resolved name
                                    if let Some(ref name) = tp.name {
                                        let fqn = self.ns_fqn(name);
                                        if let Some(found_cls) =
                                            st.find_class(&fqn).or_else(|| st.find_class(name))
                                        {
                                            cls = Some(found_cls);
                                            found = true;
                                            break;
                                        }
                                    }
                                    if tp.is_pointer {
                                        t = tp.subtype.as_ref().map(|s| &**s);
                                        continue;
                                    }
                                    break;
                                }
                                // If not found through the type chain, try the original type name
                                if !found {
                                    if let Some(var_type) = var_type {
                                        if let Some(ref name) = var_type.name {
                                            let fqn = self.ns_fqn(name);
                                            if let Some(found_cls) =
                                                st.find_class(&fqn).or_else(|| st.find_class(name))
                                            {
                                                cls = Some(found_cls);
                                            }
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                // Locate the member on the receiver's class OR any ancestor. An
                // inherited `@property` used to miss here, fall through to the
                // untyped PropRef below, and codegen emitted a raw member access
                // (`st.angle` → `st->angle`, "no member named 'angle' in
                // 'struct Sub'"). An ivar wins over a same-named property,
                // matching the self/super path above.
                if let Some(cls_sym) = cls {
                    let mut cur = Some(cls_sym);
                    while let Some(csym) = cur {
                        if let SymbolData::Class {
                            ref ivars,
                            ref properties,
                            ref superclass,
                            ..
                        } = csym.data
                        {
                            if ivars.iter().any(|iv| iv == property) {
                                dot_hit = Some((true, Some(csym.name.clone())));
                                break;
                            }
                            if properties.iter().any(|p| p == property) {
                                dot_hit = Some((false, Some(csym.name.clone())));
                                break;
                            }
                            cur = superclass.as_ref().and_then(|s| st.find_class(s));
                        } else {
                            break;
                        }
                    }
                }
            }
        }
        if let Some((is_ivar, owner)) = dot_hit {
            let obj_ast = self.convert_expr(object).unwrap_or_else(make_self_expr);
            if is_ivar {
                return AstExpr {
                    kind: AstExprKind::IvarRef,
                    expr_type: None,
                    line,
                    col,
                    data: AstExprData::IvarRef {
                        ivar: Some(property.to_string()),
                        cls: owner,
                        obj: Box::new(obj_ast),
                    },
                    end_line,
                    end_col,
                };
            }
            // ObjC instances are always `Type *` in generated C, so force `->`
            // regardless of source `.`/`->`. `cls` is the DEFINING class: an
            // inherited property resolves through its inherited getter.
            return AstExpr {
                kind: AstExprKind::PropRef,
                expr_type: None,
                line,
                col,
                data: AstExprData::PropRef {
                    prop: Some(property.to_string()),
                    cls: owner,
                    obj: Box::new(obj_ast),
                    name: property.to_string(),
                    is_arrow: true,
                },
                end_line,
                end_col,
            };
        }
        let obj_ast = self.convert_expr(object).unwrap_or_else(make_self_expr);
        AstExpr {
            kind: AstExprKind::PropRef,
            expr_type: None,
            line,
            col,
            data: AstExprData::PropRef {
                prop: None,
                cls: None,
                obj: Box::new(obj_ast),
                name: property.to_string(),
                is_arrow,
            },
            end_line,
            end_col,
        }
    }

    fn convert_ident_expr(
        &mut self,
        line: usize,
        col: usize,
        end_line: usize,
        end_col: usize,
        name: &str,
    ) -> Option<AstExpr> {
        // Check if this identifier is an ivar (like C's convert_expr lines 167-196)
        if let Some(ivar_ref) = self.convert_ivar_ref(line, col, end_line, end_col, name) {
            return Some(ivar_ref);
        }
        let mut resolved = name.to_string();
        if !self
            .local_types
            .iter()
            .rev()
            .any(|scope| scope.contains_key(name))
        {
            let mut scope = self.ns_prefix.trim_end_matches("::");
            while !scope.is_empty() {
                if let Some(member) = self.enum_names.get(&format!("{scope}::{name}")) {
                    resolved.clone_from(member);
                    break;
                }
                scope = scope.rsplit_once("::").map_or("", |(parent, _)| parent);
            }
            if let Some(member) = self.enum_names.get(&resolved) {
                resolved.clone_from(member);
            }
            if resolved == name {
                if let Some(st) = &self.symtab {
                    let scoped = self.decl_name(name);
                    if st
                        .lookup(&scoped)
                        .is_some_and(|s| s.kind == SymbolKind::Function)
                    {
                        resolved = scoped;
                    }
                }
            }
        }
        let sym = self.symtab.as_ref().and_then(|st| st.lookup(&resolved));
        let kind = if self
            .lookup_local_type(name)
            .is_some_and(|ty| ty.is_block_qual && ty.is_weak_qual)
        {
            AstExprKind::WeakByrefRef
        } else {
            AstExprKind::VarRef
        };
        Some(AstExpr {
            kind,
            expr_type: None,
            line,
            col,
            data: AstExprData::VarRef {
                sym: sym.map(|s| s.name.clone()),
                name: resolved,
            },
            end_line,
            end_col,
        })
    }

    fn convert_callable_body(
        &mut self,
        body: &CstStmt,
        is_async: bool,
        return_type: Option<&CstType>,
    ) -> Option<AstStmt> {
        let saved = self.checkpoint_return_type.take();
        let saved_cleanup = std::mem::take(&mut self.in_defer_cleanup);
        if self.task_cancellation_checkpoints && is_async {
            self.checkpoint_return_type = Some(
                return_type
                    .and_then(|ty| self.convert_type(ty))
                    .unwrap_or_else(|| AstType::new(TypePrim::Void)),
            );
        }
        let body = self.convert_stmt(body);
        self.checkpoint_return_type = saved;
        self.in_defer_cleanup = saved_cleanup;
        body
    }

    fn task_checkpoint(&self, mut expr: &CstExpr) -> Option<&AstType> {
        let ret = self.checkpoint_return_type.as_ref()?;
        while let CstExprData::Paren(inner) = &expr.data {
            expr = inner;
        }
        let CstExprData::Message {
            receiver,
            selector,
            args,
        } = &expr.data
        else {
            return None;
        };
        let CstExprData::Ident(name) = &receiver.data else {
            return None;
        };
        if name != "NPTask"
            || selector != "checkCancellation"
            || !args.is_empty()
            || self.lookup_local_type(name).is_some()
        {
            return None;
        }
        let qualified = self.ns_fqn(name);
        if qualified != *name
            && self.symtab.as_ref().is_some_and(|symbols| {
                symbols.find_class(&qualified).is_some() || symbols.lookup(&qualified).is_some()
            })
        {
            return None;
        }
        Some(ret)
    }

    fn convert_task_checkpoint(cs: &CstStmt, ret: &AstType, checkpoint: &str) -> AstStmt {
        let (line, col, end_line, end_col) = (cs.line, cs.column, cs.end_line, cs.end_column);
        let cond = AstExpr {
            kind: AstExprKind::FuncCall,
            expr_type: None,
            line,
            col,
            end_line,
            end_col,
            data: AstExprData::FuncCall {
                value_type_receiver: None,
                func: None,
                name: checkpoint.into(),
                callee: None,
                args: Vec::new(),
            },
        };
        let exit = Self::task_cancellation_exit(ret, (line, col, end_line, end_col));
        AstStmt {
            kind: AstStmtKind::If,
            line,
            col,
            end_line,
            end_col,
            data: AstStmtData::If {
                cond: Box::new(cond),
                then: Box::new(exit),
                else_: None,
            },
        }
    }

    fn task_cancellation_exit(
        ret: &AstType,
        (line, col, end_line, end_col): (usize, usize, usize, usize),
    ) -> AstStmt {
        let value = if ret.prim == TypePrim::Void && !ret.is_pointer {
            None
        } else if !ret.is_pointer
            && !ret.is_block
            && !ret.is_fn_ptr
            && !ret.is_array
            && (ret.prim == TypePrim::Sel || (ret.prim == TypePrim::Named && ret.name.is_some()))
        {
            Some(Box::new(AstExpr {
                kind: AstExprKind::Cast,
                expr_type: None,
                line: 0,
                col: 0,
                end_line: 0,
                end_col: 0,
                data: AstExprData::Cast {
                    target_type: ret.clone(),
                    expr: Box::new(AstExpr {
                        kind: AstExprKind::InitList,
                        expr_type: None,
                        line: 0,
                        col: 0,
                        end_line: 0,
                        end_col: 0,
                        data: AstExprData::InitList(vec![make_int_expr()]),
                    }),
                },
            }))
        } else {
            Some(Box::new(make_int_expr()))
        };
        AstStmt {
            kind: AstStmtKind::Return,
            line,
            col,
            end_line,
            end_col,
            data: AstStmtData::Return(value),
        }
    }

    fn convert_stmt(&mut self, cs: &CstStmt) -> Option<AstStmt> {
        let line = cs.line;
        let col = cs.column;
        let as_ = match &cs.data {
            CstStmtData::Expr(ce)
                if self.in_defer_cleanup && self.task_checkpoint(ce).is_some() =>
            {
                make_compound_stmt()
            }
            CstStmtData::Expr(ce) if self.task_checkpoint(ce).is_some() => {
                Self::convert_task_checkpoint(
                    cs,
                    self.task_checkpoint(ce).unwrap(),
                    "__tuzo_task_accept_cancel",
                )
            }
            CstStmtData::Expr(ce) => AstStmt {
                kind: AstStmtKind::Expr,
                line,
                col,
                data: AstStmtData::Expr(self.convert_expr(ce).unwrap_or_else(make_int_expr)),
                end_line: cs.end_line,
                end_col: cs.end_column,
            },
            CstStmtData::Compound(stmts) => {
                self.push_local_scope();
                let mut ast_stmts = Vec::new();
                for s in stmts {
                    if let CstStmtData::Decl(cd) = &s.data {
                        let mut declarations = Vec::new();
                        self.flatten_decls(cd, &mut declarations);
                        ast_stmts.extend(declarations.into_iter().map(|decl| AstStmt {
                            kind: AstStmtKind::Decl,
                            line: decl.line,
                            col: decl.col,
                            end_line: decl.end_line,
                            end_col: decl.end_col,
                            data: AstStmtData::Decl(decl),
                        }));
                    } else if let Some(a) = self.convert_stmt(s) {
                        ast_stmts.push(a);
                    }
                }
                self.pop_local_scope();
                let block = AstStmt {
                    kind: AstStmtKind::Compound,
                    line,
                    col,
                    data: AstStmtData::Compound(ast_stmts),
                    end_line: cs.end_line,
                    end_col: cs.end_column,
                };
                if let Some(ret) = self.checkpoint_return_type.as_ref().filter(|_| {
                    !self.in_defer_cleanup
                        && stmts
                            .iter()
                            .any(|s| matches!(s.data, CstStmtData::Defer(_)))
                }) {
                    let exit =
                        Self::convert_task_checkpoint(cs, ret, "__tuzo_task_accept_cleanup_cancel");
                    AstStmt {
                        kind: AstStmtKind::Compound,
                        line,
                        col,
                        data: AstStmtData::Compound(vec![block, exit]),
                        end_line: cs.end_line,
                        end_col: cs.end_column,
                    }
                } else {
                    block
                }
            }
            CstStmtData::If {
                cond,
                then_branch,
                else_branch,
            } => AstStmt {
                kind: AstStmtKind::If,
                line,
                col,
                data: AstStmtData::If {
                    cond: Box::new(self.convert_expr(cond).unwrap_or_else(make_int_expr)),
                    then: Box::new(
                        self.convert_stmt(then_branch)
                            .unwrap_or_else(make_compound_stmt),
                    ),
                    else_: else_branch
                        .as_ref()
                        .map(|e| Box::new(self.convert_stmt(e).unwrap_or_else(make_compound_stmt))),
                },
                end_line: cs.end_line,
                end_col: cs.end_column,
            },
            CstStmtData::While { cond, body } => AstStmt {
                kind: AstStmtKind::While,
                line,
                col,
                data: AstStmtData::While {
                    cond: Box::new(self.convert_expr(cond).unwrap_or_else(make_int_expr)),
                    body: Box::new(self.convert_stmt(body).unwrap_or_else(make_compound_stmt)),
                },
                end_line: cs.end_line,
                end_col: cs.end_column,
            },
            CstStmtData::For {
                init,
                cond,
                incr,
                body,
            } => AstStmt {
                kind: AstStmtKind::For,
                line,
                col,
                data: AstStmtData::For {
                    init: init
                        .as_ref()
                        .map(|i| Box::new(self.convert_stmt(i).unwrap_or_else(make_compound_stmt))),
                    cond: cond
                        .as_ref()
                        .map(|c| Box::new(self.convert_expr(c).unwrap_or_else(make_int_expr))),
                    incr: incr
                        .as_ref()
                        .map(|i| Box::new(self.convert_expr(i).unwrap_or_else(make_int_expr))),
                    body: Box::new(self.convert_stmt(body).unwrap_or_else(make_compound_stmt)),
                },
                end_line: cs.end_line,
                end_col: cs.end_column,
            },
            CstStmtData::ForIn {
                var,
                binding_type,
                name_span,
                collection,
                body,
            } => {
                let CstExprData::Ident(name) = &var.data else {
                    unreachable!("for-in binding must be an identifier");
                };
                let collection = self.convert_expr(collection).unwrap_or_else(make_int_expr);
                self.push_local_scope();
                if let Some(ty) = binding_type {
                    self.register_local_type(name, ty);
                }
                let body = self.convert_stmt(body).unwrap_or_else(make_compound_stmt);
                self.pop_local_scope();
                AstStmt {
                    kind: AstStmtKind::ForIn,
                    line,
                    col,
                    data: AstStmtData::ForIn {
                        binding_type: binding_type
                            .as_deref()
                            .and_then(|t| self.convert_type(t))
                            .map(Box::new),
                        name_span: name_span.clone(),
                        var: Box::new(AstExpr {
                            kind: AstExprKind::VarRef,
                            expr_type: None,
                            line: var.line,
                            col: var.col,
                            end_line: var.end_line,
                            end_col: var.end_col,
                            data: AstExprData::VarRef {
                                sym: None,
                                name: name.clone(),
                            },
                        }),
                        collection: Box::new(collection),
                        body: Box::new(body),
                    },
                    end_line: cs.end_line,
                    end_col: cs.end_column,
                }
            }
            CstStmtData::Do { body, cond } => AstStmt {
                kind: AstStmtKind::Do,
                line,
                col,
                data: AstStmtData::Do {
                    body: Box::new(self.convert_stmt(body).unwrap_or_else(make_compound_stmt)),
                    cond: Box::new(self.convert_expr(cond).unwrap_or_else(make_int_expr)),
                },
                end_line: cs.end_line,
                end_col: cs.end_column,
            },
            CstStmtData::Switch { expr, body } => AstStmt {
                kind: AstStmtKind::Switch,
                line,
                col,
                data: AstStmtData::Switch {
                    expr: Box::new(self.convert_expr(expr).unwrap_or_else(make_int_expr)),
                    body: Box::new(self.convert_stmt(body).unwrap_or_else(make_compound_stmt)),
                },
                end_line: cs.end_line,
                end_col: cs.end_column,
            },
            CstStmtData::SwitchPat {
                expr,
                arms,
                has_default,
                default_body,
            } => {
                // Each arm gets its own scope, entered BEFORE its guard and body
                // are converted. A type binding (`case NPNumber *n:`) is
                // referenced by both — `when n.intValue > 3` and the body — and
                // neither could resolve it: `lookup_local_type` missed, so
                // `n.intValue` fell through to an untyped PropRef and codegen
                // emitted `n->intValue` against an unresolved struct
                // ("no member named 'intValue' in 'struct NPNumber'").
                //
                // Register the *CST* type (that's what `register_local_type`
                // keys on, and what dot resolution reads back to find the
                // class), marked as a pointer because a bound instance is
                // `T *`. Sequential loop, not `.map()`: the scope push/pop must
                // bracket each arm so an arm never sees a *sibling's* binding.
                let mut conv_arms = Vec::with_capacity(arms.len());
                for a in arms {
                    let bind_cst: Option<(String, CstType)> = match &a.pattern {
                        CstPattern::Bind {
                            ty,
                            name,
                            name_span,
                        } => {
                            let mut rt = (**ty).clone();
                            Self::resolve_cst_type_name(&mut rt, &self.ns_prefix, &self.symtab);
                            let mut pt = rt;
                            pt.is_pointer = true;
                            Some((name.clone(), pt))
                        }
                        _ => None,
                    };
                    self.push_local_scope();
                    if let Some((n, t)) = &bind_cst {
                        self.register_local_type(n, t);
                    }
                    let pattern = match &a.pattern {
                        CstPattern::Const(e) => AstPattern::Const(Box::new(
                            self.convert_expr(e).unwrap_or_else(make_int_expr),
                        )),
                        CstPattern::Cond(e) => AstPattern::Cond(Box::new(
                            self.convert_expr(e).unwrap_or_else(make_int_expr),
                        )),
                        CstPattern::Bind {
                            ty,
                            name,
                            name_span,
                        } => {
                            let mut rt = ty.clone();
                            Self::resolve_cst_type_name(&mut rt, &self.ns_prefix, &self.symtab);
                            let at = self
                                .convert_type(&rt)
                                .unwrap_or_else(|| AstType::new(TypePrim::Id));
                            AstPattern::Bind {
                                ty: Box::new(at),
                                name: name.clone(),
                                name_span: *name_span,
                            }
                        }
                    };
                    let guard = a
                        .guard
                        .as_ref()
                        .map(|g| Box::new(self.convert_expr(g).unwrap_or_else(make_int_expr)));
                    let body = self
                        .convert_stmt(&a.body)
                        .unwrap_or_else(make_compound_stmt);
                    self.pop_local_scope();
                    conv_arms.push(AstArm {
                        pattern,
                        guard,
                        body: Box::new(body),
                        line: a.line,
                        col: a.column,
                        end_line: a.end_line,
                        end_col: a.end_column,
                    });
                }
                AstStmt {
                    kind: AstStmtKind::SwitchPat,
                    line,
                    col,
                    data: AstStmtData::SwitchPat {
                        expr: Box::new(self.convert_expr(expr).unwrap_or_else(make_int_expr)),
                        arms: conv_arms,
                        has_default: *has_default,
                        default_body: default_body.as_ref().map(|b| {
                            Box::new(self.convert_stmt(b).unwrap_or_else(make_compound_stmt))
                        }),
                    },
                    end_line: cs.end_line,
                    end_col: cs.end_column,
                }
            }
            CstStmtData::Case { value, body } => AstStmt {
                kind: AstStmtKind::Case,
                line,
                col,
                data: AstStmtData::Case {
                    value: Box::new(self.convert_expr(value).unwrap_or_else(make_int_expr)),
                    body: Box::new(self.convert_stmt(body).unwrap_or_else(make_compound_stmt)),
                },
                end_line: cs.end_line,
                end_col: cs.end_column,
            },
            CstStmtData::Default(body) => AstStmt {
                kind: AstStmtKind::Default,
                line,
                col,
                data: AstStmtData::Default(Box::new(
                    self.convert_stmt(body).unwrap_or_else(make_compound_stmt),
                )),
                end_line: cs.end_line,
                end_col: cs.end_column,
            },
            CstStmtData::Return(ce) => {
                let ast_kind = match cs.kind {
                    CstStmtKind::Break => AstStmtKind::Break,
                    CstStmtKind::Continue => AstStmtKind::Continue,
                    _ => AstStmtKind::Return,
                };
                AstStmt {
                    kind: ast_kind,
                    line,
                    col,
                    data: AstStmtData::Return(
                        ce.as_ref()
                            .map(|e| Box::new(self.convert_expr(e).unwrap_or_else(make_int_expr))),
                    ),
                    end_line: cs.end_line,
                    end_col: cs.end_column,
                }
            }
            CstStmtData::Goto(label) => AstStmt {
                kind: AstStmtKind::Goto,
                line,
                col,
                data: AstStmtData::Goto(label.clone()),
                end_line: cs.end_line,
                end_col: cs.end_column,
            },
            CstStmtData::Label(label) => AstStmt {
                kind: AstStmtKind::Label,
                line,
                col,
                data: AstStmtData::Label(label.clone()),
                end_line: cs.end_line,
                end_col: cs.end_column,
            },
            CstStmtData::Throw(ce) => AstStmt {
                kind: AstStmtKind::Throw,
                line,
                col,
                data: AstStmtData::Throw(
                    ce.as_ref()
                        .map(|e| Box::new(self.convert_expr(e).unwrap_or_else(make_int_expr))),
                ),
                end_line: cs.end_line,
                end_col: cs.end_column,
            },
            CstStmtData::Try {
                try_block,
                catches,
                finally_block,
            } => {
                let stmt = AstStmt {
                    kind: AstStmtKind::Try,
                    line,
                    col,
                    data: AstStmtData::Try {
                        try_block: Box::new(
                            self.convert_stmt(try_block)
                                .unwrap_or_else(make_compound_stmt),
                        ),
                        catches: catches
                            .iter()
                            .filter_map(|c| self.convert_stmt(c))
                            .collect(),
                        finally_block: finally_block.as_ref().map(|f| {
                            Box::new(self.convert_stmt(f).unwrap_or_else(make_compound_stmt))
                        }),
                    },
                    end_line: cs.end_line,
                    end_col: cs.end_column,
                };
                if let Some(ret) = self
                    .checkpoint_return_type
                    .as_ref()
                    .filter(|_| finally_block.is_some() && !self.in_defer_cleanup)
                {
                    let exit =
                        Self::convert_task_checkpoint(cs, ret, "__tuzo_task_accept_cleanup_cancel");
                    AstStmt {
                        kind: AstStmtKind::Compound,
                        line,
                        col,
                        end_line: cs.end_line,
                        end_col: cs.end_column,
                        data: AstStmtData::Compound(vec![stmt, exit]),
                    }
                } else {
                    stmt
                }
            }
            CstStmtData::Catch { param, body } => {
                let mut resolved_param = param.clone();
                if let Some(ref mut pt) = resolved_param.par_type {
                    Self::resolve_cst_type_name(pt, &self.ns_prefix, &self.symtab);
                }
                AstStmt {
                    kind: AstStmtKind::Catch,
                    line,
                    col,
                    data: AstStmtData::Catch {
                        param: resolved_param,
                        body: Box::new(self.convert_stmt(body).unwrap_or_else(make_compound_stmt)),
                    },
                    end_line: cs.end_line,
                    end_col: cs.end_column,
                }
            }
            CstStmtData::Finally(body) => AstStmt {
                kind: AstStmtKind::Finally,
                line,
                col,
                data: AstStmtData::Finally(Box::new(
                    self.convert_stmt(body).unwrap_or_else(make_compound_stmt),
                )),
                end_line: cs.end_line,
                end_col: cs.end_column,
            },
            CstStmtData::Synchronized { lock, body } => AstStmt {
                kind: AstStmtKind::Synchronized,
                line,
                col,
                data: AstStmtData::Synchronized {
                    lock: Box::new(self.convert_expr(lock).unwrap_or_else(make_int_expr)),
                    body: Box::new(self.convert_stmt(body).unwrap_or_else(make_compound_stmt)),
                },
                end_line: cs.end_line,
                end_col: cs.end_column,
            },
            CstStmtData::Autoreleasepool(body) => AstStmt {
                kind: AstStmtKind::Autoreleasepool,
                line,
                col,
                data: AstStmtData::Autoreleasepool(Box::new(
                    self.convert_stmt(body).unwrap_or_else(make_compound_stmt),
                )),
                end_line: cs.end_line,
                end_col: cs.end_column,
            },
            CstStmtData::NoArc(body) => AstStmt {
                kind: AstStmtKind::NoArc,
                line,
                col,
                data: AstStmtData::NoArc(Box::new(
                    self.convert_stmt(body).unwrap_or_else(make_compound_stmt),
                )),
                end_line: cs.end_line,
                end_col: cs.end_column,
            },
            CstStmtData::Defer(body) => AstStmt {
                kind: AstStmtKind::Defer,
                line,
                col,
                data: AstStmtData::Defer(Box::new({
                    let saved = std::mem::replace(&mut self.in_defer_cleanup, true);
                    let body = self.convert_stmt(body).unwrap_or_else(make_compound_stmt);
                    self.in_defer_cleanup = saved;
                    body
                })),
                end_line: cs.end_line,
                end_col: cs.end_column,
            },
            CstStmtData::Asm {
                is_volatile,
                is_goto,
                template,
                outputs,
                inputs,
                clobbers,
                labels,
            } => {
                let mut conv = |ops: &Vec<CstAsmOperand>| -> Vec<AstAsmOperand> {
                    ops.iter()
                        .map(|op| AstAsmOperand {
                            name: op.name.clone(),
                            constraint: op.constraint.clone(),
                            expr: self.convert_expr(&op.expr).unwrap_or_else(make_int_expr),
                        })
                        .collect()
                };
                AstStmt {
                    kind: AstStmtKind::Asm,
                    line,
                    col,
                    data: AstStmtData::Asm {
                        is_volatile: *is_volatile,
                        is_goto: *is_goto,
                        template: template.clone(),
                        outputs: conv(outputs),
                        inputs: conv(inputs),
                        clobbers: clobbers.clone(),
                        labels: labels.clone(),
                        goto_targets: None,
                    },
                    end_line: cs.end_line,
                    end_col: cs.end_column,
                }
            }
            CstStmtData::Attributed {
                attributes,
                statement,
            } => AstStmt {
                kind: AstStmtKind::Attributed,
                line,
                col,
                data: AstStmtData::Attributed {
                    attributes: attributes.clone(),
                    statement: statement
                        .as_ref()
                        .map(|s| Box::new(self.convert_stmt(s).unwrap_or_else(make_compound_stmt))),
                },
                end_line: cs.end_line,
                end_col: cs.end_column,
            },
            CstStmtData::Decl(cd) => {
                if let Some(ad) = self.convert_decl(cd) {
                    AstStmt {
                        kind: AstStmtKind::Decl,
                        line,
                        col,
                        data: AstStmtData::Decl(ad),
                        end_line: cs.end_line,
                        end_col: cs.end_column,
                    }
                } else {
                    return None;
                }
            }
        };
        Some(as_)
    }

    fn convert_decl(&mut self, cd: &CstDecl) -> Option<AstDecl> {
        self.convert_decl_with_type(cd, None)
    }

    fn convert_decl_with_type(
        &mut self,
        cd: &CstDecl,
        override_type: Option<Box<CstType>>,
    ) -> Option<AstDecl> {
        let line = cd.line;
        let col = cd.column;
        let ad = match &cd.data {
            CstDeclData::Variable {
                name_span,
                var_type,
                initializer,
                is_static,
                is_extern,
                is_const,
                is_constexpr,
                is_block_qual,
                is_weak,
                ..
            } => {
                let effective_type = override_type.or_else(|| var_type.clone());
                // Register local variable types so dot-expr resolution sees the
                // declared type even when the symbol-table lookup is shadowed.
                // (Top-level/static vars have no pushed scope → no-op.)
                if let (Some(ref ty), Some(ref name)) = (effective_type.as_ref(), cd.name.as_ref())
                {
                    let mut local_type = (*ty).clone();
                    local_type.is_block_qual = *is_block_qual;
                    local_type.is_weak_qual = *is_weak;
                    self.register_local_type(name, &local_type);
                }
                let mut base_ad = AstDecl {
                    kind: AstDeclKind::Variable,
                    line,
                    col,
                    name: cd.name.clone(),
                    data: AstDeclData::Variable {
                        name_span: *name_span,
                        var_type: effective_type
                            .as_ref()
                            .and_then(|t| self.convert_type(t))
                            .map(Box::new),
                        init: initializer
                            .as_ref()
                            .map(|i| Box::new(self.convert_expr(i).unwrap_or_else(make_int_expr))),
                        is_static: *is_static,
                        is_extern: *is_extern,
                        is_const: *is_const,
                        is_constexpr: *is_constexpr,
                        is_block_qual: *is_block_qual,
                        is_weak: *is_weak,
                        next: None,
                    },
                    attributes: cd.attributes.clone(),
                    std_attributes: cd.std_attributes.clone(),
                    end_line: cd.end_line,
                    end_col: cd.end_column,
                };
                let mut chain = Vec::new();
                let mut current = cd.next.as_deref();
                while let Some(declarator) = current {
                    let CstDeclData::Variable {
                        name_span,
                        var_type,
                        initializer,
                        ..
                    } = &declarator.data
                    else {
                        break;
                    };
                    let ty = var_type.as_deref().or(effective_type.as_deref());
                    if let (Some(ty), Some(name)) = (ty, &declarator.name) {
                        let mut local_type = ty.clone();
                        local_type.is_block_qual = *is_block_qual;
                        local_type.is_weak_qual = *is_weak;
                        self.register_local_type(name, &local_type);
                    }
                    chain.push(AstDecl {
                        kind: AstDeclKind::Variable,
                        line: declarator.line,
                        col: declarator.column,
                        name: declarator.name.clone(),
                        data: AstDeclData::Variable {
                            name_span: *name_span,
                            var_type: ty.and_then(|ty| self.convert_type(ty)).map(Box::new),
                            init: initializer.as_ref().map(|i| {
                                Box::new(self.convert_expr(i).unwrap_or_else(make_int_expr))
                            }),
                            is_static: *is_static,
                            is_extern: *is_extern,
                            is_const: *is_const,
                            is_constexpr: *is_constexpr,
                            is_block_qual: *is_block_qual,
                            is_weak: *is_weak,
                            next: None,
                        },
                        attributes: cd.attributes.clone(),
                        std_attributes: cd.std_attributes.clone(),
                        end_line: declarator.end_line,
                        end_col: declarator.end_column,
                    });
                    current = declarator.next.as_deref();
                }
                let mut chain_head = None;
                for mut declarator in chain.into_iter().rev() {
                    if let AstDeclData::Variable { next, .. } = &mut declarator.data {
                        *next = chain_head;
                    }
                    chain_head = Some(Box::new(declarator));
                }
                if let AstDeclData::Variable { ref mut next, .. } = base_ad.data {
                    *next = chain_head;
                }
                base_ad
            }
            CstDeclData::Function {
                return_type,
                params,
                has_variadic,
                typed_variadic,
                body,
                throws,
                async_marker,
                is_static,
                is_inline,
                is_extern,
                name_line,
                name_column,
                ..
            } => {
                let function_name = cd.name.as_ref().map(|n| self.decl_name(n));
                let func_sym = function_name
                    .as_ref()
                    .and_then(|n| self.symtab.as_ref()?.lookup(n))
                    .map(|s| s.name.clone());
                let mut params = params.clone();
                self.resolve_value_param_types(&mut params);
                let mut resolved_typed_variadic = typed_variadic.clone();
                if let Some(tail) = resolved_typed_variadic.as_mut() {
                    self.resolve_value_type(&mut tail.par_type);
                }
                let ast_typed_variadic = resolved_typed_variadic.as_ref().and_then(|tail| {
                    self.convert_type(&tail.par_type).map(|par_type| AstTypedVariadicParam {
                        par_type: Box::new(par_type),
                        name: tail.name.clone(),
                        span: tail.span.clone(),
                    })
                });
                let mut param_array_bounds = Vec::new();
                let converted_body = body.as_ref().map(|b| {
                    self.push_local_scope();
                    let mut p = params.as_deref();
                    let mut index = 0;
                    while let Some(param) = p {
                        if let Some(ty) = param.par_type.as_deref() {
                            let mut dimensions = Vec::new();
                            let mut array = if ty.is_pointer && !ty.is_array {
                                ty.subtype.as_deref()
                            } else {
                                Some(ty)
                            };
                            while let Some(node) = array.filter(|node| node.is_array) {
                                dimensions.push(node.array_bound.as_deref());
                                array = node.subtype.as_deref();
                            }
                            if !ty.is_array {
                                dimensions.push(ty.adjusted_param_array_bound.as_deref());
                            }
                            for bound in dimensions.into_iter().rev().flatten() {
                                if let Some(bound) = self.convert_expr(bound) {
                                    param_array_bounds.push((index, bound));
                                }
                            }
                            if let Some(name) = &param.name {
                                self.register_local_type(name, ty);
                            }
                            index += 1;
                        }
                        p = param.next.as_deref();
                    }
                    if let Some(tail) = resolved_typed_variadic.as_ref() {
                        self.register_local_type(&tail.name, &tail.par_type);
                    }
                    let ast = self.convert_callable_body(b, *async_marker, return_type.as_deref());
                    self.pop_local_scope();
                    ast
                });
                AstDecl {
                    kind: AstDeclKind::Function,
                    line,
                    col,
                    name: function_name,
                    data: AstDeclData::Function {
                        func_sym,
                        return_type: return_type
                            .as_ref()
                            .and_then(|t| self.convert_type(t))
                            .map(Box::new),
                        params,
                        body: converted_body.and_then(|b| b.map(Box::new)),
                        param_array_bounds,
                        has_variadic: *has_variadic,
                        typed_variadic: ast_typed_variadic,
                        is_static: *is_static,
                        is_inline: *is_inline,
                        is_extern: *is_extern,
                        name_line: *name_line,
                        name_col: *name_column,
                        throws: throws
                            .as_ref()
                            .and_then(|t| self.convert_type(t))
                            .map(Box::new),
                        async_marker: *async_marker,
                    },
                    attributes: cd.attributes.clone(),
                    std_attributes: cd.std_attributes.clone(),
                    end_line: cd.end_line,
                    end_col: cd.end_column,
                }
            }
            CstDeclData::Class {
                superclass,
                ivars,
                properties,
                methods,
                impl_vars,
                protocols,
                type_params,
                type_bounds,
                category_name,
                ..
            } => {
                // An `@interface` *names* a class, so only the enclosing block
                // qualifies it. An `@implementation` or a category names one
                // that must already exist, so it resolves like a use of that
                // name — starting with the block it sits in, so the class the
                // surrounding `@namespace` declared wins over an import — and
                // only then through the `@using` list (`@implementation GP` for
                // `@using GP = Game::Player;`).
                let written = cd.name.as_deref().unwrap_or("");
                let names_existing_class = matches!(
                    cd.kind,
                    CstDeclKind::ClassImplementation
                        | CstDeclKind::CategoryInterface
                        | CstDeclKind::CategoryImplementation
                );
                let fqn = if names_existing_class {
                    let scoped = self.decl_name(written);
                    let declared_here = self
                        .symtab
                        .as_ref()
                        .map_or(false, |st| st.find_class(&scoped).is_some());
                    if declared_here {
                        scoped
                    } else {
                        self.ns_fqn(written)
                    }
                } else {
                    self.decl_name(written)
                };
                let cls_sym = self
                    .symtab
                    .as_ref()
                    .and_then(|st| st.find_class(&fqn))
                    .map(|s| s.name.clone());
                let cls_sym_clone = cls_sym.clone();
                self.current_class_sym = cls_sym.clone();
                // Inject implicit root class tuzo_root for classes without explicit superclass
                let effective_superclass = superclass.as_ref().map(|s| s.clone()).or_else(|| {
                    if fqn != "tuzo_root" {
                        Some("tuzo_root".to_string())
                    } else {
                        None
                    }
                });
                let sup_name = effective_superclass.as_ref().and_then(|s| {
                    self.symtab
                        .as_ref()
                        .and_then(|st| {
                            st.find_class(s).map(|sym| sym.name.clone()).or_else(|| {
                                let fqn = self.ns_fqn(s);
                                st.find_class(&fqn).map(|sym| sym.name.clone())
                            })
                        })
                        .or_else(|| superclass.clone())
                });
                let mut all_properties = Vec::new();
                for p in properties.iter() {
                    all_properties.push(p.clone());
                    let mut cur = p.next.as_ref().map(|n| n.as_ref());
                    while let Some(np) = cur {
                        all_properties.push(np.clone());
                        cur = np.next.as_ref().map(|n| n.as_ref());
                    }
                }
                let mut ad = AstDecl {
                    kind: AstDeclKind::Class,
                    line,
                    col,
                    name: Some(fqn.clone()),
                    data: AstDeclData::Class {
                        cls_sym: cls_sym_clone,
                        super_name: sup_name,
                        protocols: protocols.clone(),
                        type_params: type_params.clone(),
                        type_bounds: type_bounds.clone(),
                        methods: methods
                            .iter()
                            .filter_map(|m| self.convert_decl(m))
                            .collect(),
                        ivars: ivars
                            .iter()
                            .filter_map(|iv| self.convert_decl(iv))
                            .collect(),
                        properties: all_properties
                            .iter()
                            .filter_map(|p| self.convert_decl(p))
                            .collect(),
                        impl_vars: impl_vars
                            .iter()
                            .filter_map(|v| self.convert_decl(v))
                            .collect(),
                        is_implementation: cd.kind == CstDeclKind::ClassImplementation
                            || cd.kind == CstDeclKind::CategoryImplementation,
                        is_category: category_name.is_some(),
                    },
                    attributes: cd.attributes.clone(),
                    std_attributes: cd.std_attributes.clone(),
                    end_line: cd.end_line,
                    end_col: cd.end_column,
                };
                if let AstDeclData::Class {
                    ref mut methods, ..
                } = ad.data
                {
                    if let Some(ref st) = self.symtab {
                        if let Some(ref cls_name) = cls_sym {
                            if let Some(csym) = st.find_class(cls_name) {
                                if let SymbolData::Class {
                                    methods: ref cls_method_names,
                                    ..
                                } = csym.data
                                {
                                    for m in methods.iter_mut() {
                                        if let AstDeclData::Method {
                                            ref mut method_sym, ..
                                        } = m.data
                                        {
                                            if let Some(ref mname) = m.name {
                                                for cm in cls_method_names {
                                                    if cm == mname {
                                                        *method_sym = Some(cm.clone());
                                                        break;
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                self.current_class_sym = None;
                ad
            }
            CstDeclData::Method {
                is_class_method,
                access,
                return_type,
                params,
                has_variadic,
                typed_variadic,
                body,
                throws,
                async_marker,
            } => {
                // Resolve param type names to FQN for types known in the current namespace
                let mut resolved_params = params.clone();
                self.resolve_value_param_types(&mut resolved_params);
                if !self.ns_prefix.is_empty() {
                    let mut p = resolved_params.as_mut().map(|b| &mut **b);
                    while let Some(param) = p {
                        if let Some(ref mut pt) = param.par_type {
                            Self::resolve_cst_type_name(pt, &self.ns_prefix, &self.symtab);
                        }
                        p = param.next.as_mut().map(|n| &mut **n);
                    }
                }
                // Same FQN resolution for the throws annotation type (e.g. NPError inside
                // a namespace must resolve to its FQN like any named type).
                let mut resolved_throws = throws.clone();
                if !self.ns_prefix.is_empty() {
                    if let Some(ref mut pt) = resolved_throws {
                        Self::resolve_cst_type_name(pt, &self.ns_prefix, &self.symtab);
                    }
                }
                let mut resolved_typed_variadic = typed_variadic.clone();
                if let Some(ref mut tail) = resolved_typed_variadic {
                    self.resolve_value_type(&mut tail.par_type);
                    if !self.ns_prefix.is_empty() {
                        Self::resolve_cst_type_name(
                            &mut tail.par_type,
                            &self.ns_prefix,
                            &self.symtab,
                        );
                    }
                }
                let converted_body = body.as_ref().map(|b| {
                    self.push_local_scope();
                    let mut p = resolved_params.as_ref().map(|b| &**b);
                    while let Some(param) = p {
                        if let Some(ref name) = param.name {
                            if let Some(ref pt) = param.par_type {
                                self.register_local_type(name, pt);
                            }
                        }
                        p = param.next.as_ref().map(|n| &**n);
                    }
                    let saved_self = self.value_type_self.take();
                    if *is_class_method {
                        self.value_type_self = self
                            .current_class_sym
                            .as_ref()
                            .filter(|tag| self.same_name_value_interfaces.contains_key(*tag))
                            .cloned();
                    }
                    let ast = self.convert_callable_body(b, *async_marker, return_type.as_deref());
                    self.value_type_self = saved_self;
                    self.pop_local_scope();
                    ast
                });
                AstDecl {
                    kind: AstDeclKind::Method,
                    line,
                    col,
                    name: cd.name.clone(),
                    data: AstDeclData::Method {
                        method_sym: None,
                        is_class_method: *is_class_method,
                        access: *access,
                        origin: self.current_origin,
                        return_type: return_type
                            .as_ref()
                            .and_then(|t| self.convert_type(t))
                            .map(Box::new),
                        params: resolved_params,
                        has_variadic: *has_variadic,
                        typed_variadic: resolved_typed_variadic.as_ref().and_then(|tail| {
                            self.convert_type(&tail.par_type).map(|par_type| {
                                ast::AstTypedVariadicParam {
                                    par_type: Box::new(par_type),
                                    name: tail.name.clone(),
                                    span: tail.span.clone(),
                                }
                            })
                        }),
                        body: converted_body.and_then(|b| b.map(Box::new)),
                        throws: resolved_throws
                            .as_ref()
                            .and_then(|t| self.convert_type(t))
                            .map(Box::new),
                        async_marker: *async_marker,
                    },
                    attributes: cd.attributes.clone(),
                    std_attributes: cd.std_attributes.clone(),
                    end_line: cd.end_line,
                    end_col: cd.end_column,
                }
            }
            CstDeclData::Ivar {
                ivar_type,
                name_span,
                access,
                is_weak,
                initializer,
                ..
            } => {
                let ivar_sym = cd
                    .name
                    .as_ref()
                    .and_then(|n| self.symtab.as_ref()?.lookup(n))
                    .map(|s| s.name.clone());
                let converted_init = initializer
                    .as_deref()
                    .and_then(|e| self.convert_expr(e))
                    .map(Box::new);
                AstDecl {
                    kind: AstDeclKind::Ivar,
                    line,
                    col,
                    name: cd.name.clone(),
                    data: AstDeclData::Ivar {
                        ivar_sym,
                        name_span: *name_span,
                        ivar_type: ivar_type
                            .as_deref()
                            .and_then(|ty| {
                                let mut ty = ty.clone();
                                Self::resolve_cst_type_name(&mut ty, &self.ns_prefix, &self.symtab);
                                self.convert_type(&ty)
                            })
                            .map(Box::new),
                        access: *access,
                        origin: self.current_origin,
                        is_weak: *is_weak,
                        initializer: converted_init,
                    },
                    attributes: cd.attributes.clone(),
                    std_attributes: cd.std_attributes.clone(),
                    end_line: cd.end_line,
                    end_col: cd.end_column,
                }
            }
            CstDeclData::Property {
                prop_type,
                getter,
                setter,
                is_readonly,
                is_weak,
                is_assign,
                is_retain,
                is_copy,
                is_nonatomic,
                is_dynamic,
                ..
            } => {
                let prop_sym = cd
                    .name
                    .as_ref()
                    .and_then(|n| self.symtab.as_ref()?.lookup(n))
                    .map(|s| s.name.clone());
                AstDecl {
                    kind: AstDeclKind::Property,
                    line,
                    col,
                    name: cd.name.clone(),
                    data: AstDeclData::Property {
                        prop_sym,
                        prop_type: prop_type
                            .as_ref()
                            .and_then(|t| self.convert_type(t))
                            .map(Box::new),
                        getter: getter.clone(),
                        setter: setter.clone(),
                        is_readonly: *is_readonly,
                        is_weak: *is_weak,
                        is_assign: *is_assign,
                        is_retain: *is_retain,
                        is_copy: *is_copy,
                        is_nonatomic: *is_nonatomic,
                        is_dynamic: *is_dynamic,
                    },
                    attributes: cd.attributes.clone(),
                    std_attributes: cd.std_attributes.clone(),
                    end_line: cd.end_line,
                    end_col: cd.end_column,
                }
            }
            CstDeclData::Typedef {
                alias_type,
                struct_fields,
                alias_span,
            } => {
                // Store the fully-qualified name so codegen emits the flat name,
                // making the typedef visible from outside the namespace.
                let ty_fqn = cd
                    .name
                    .as_deref()
                    .map(|n| self.decl_name(n))
                    .unwrap_or_default();
                if let Some(ref mut st) = self.symtab {
                    if !ty_fqn.is_empty() {
                        st.declare(Symbol::new(SymbolKind::Type, &ty_fqn));
                    }
                }
                AstDecl {
                    kind: AstDeclKind::Typedef,
                    line,
                    col,
                    name: Some(ty_fqn.clone())
                        .filter(|s| !s.is_empty())
                        .or_else(|| cd.name.clone()),
                    data: AstDeclData::Typedef {
                        aliased_type: alias_type
                            .as_ref()
                            .and_then(|t| self.convert_type(t))
                            .map(Box::new),
                        struct_fields: struct_fields
                            .iter()
                            .filter_map(|f| self.convert_decl(f))
                            .collect(),
                        alias_span: *alias_span,
                    },
                    attributes: cd.attributes.clone(),
                    std_attributes: cd.std_attributes.clone(),
                    end_line: cd.end_line,
                    end_col: cd.end_column,
                }
            }
            CstDeclData::Aggregate {
                fields,
                is_union,
                is_forward,
            } => {
                let is_union = *is_union;
                let is_forward = *is_forward;
                let name = cd.name.as_ref().map(|name| {
                    let qualified = self.decl_name(name);
                    if !is_union
                        && self.local_types.is_empty()
                        && self.same_name_value_interfaces.contains_key(&qualified)
                    {
                        qualified
                    } else {
                        name.clone()
                    }
                });
                AstDecl {
                    kind: AstDeclKind::Struct,
                    line,
                    col,
                    name,
                    data: AstDeclData::Aggregate {
                        fields: fields.iter().filter_map(|f| self.convert_decl(f)).collect(),
                        is_union,
                        is_forward,
                    },
                    attributes: cd.attributes.clone(),
                    std_attributes: cd.std_attributes.clone(),
                    end_line: cd.end_line,
                    end_col: cd.end_column,
                }
            }
            CstDeclData::Enum {
                members,
                values,
                initializers,
                member_std_attributes,
                underlying,
                is_forward,
                underlying_line,
                underlying_col,
                underlying_end_line,
                underlying_end_col,
            } => {
                let is_forward = *is_forward;
                let in_namespace = !self.ns_prefix.is_empty() && self.local_types.is_empty();
                let tag_name = cd.name.as_ref().map(|tag| {
                    if let Some(tags) = self.local_enum_tags.last_mut() {
                        tags.insert(tag.clone());
                    }
                    if in_namespace {
                        let qualified = self.decl_name(tag);
                        self.enum_tags.insert(qualified.clone());
                        qualified
                    } else {
                        tag.clone()
                    }
                });
                let mut resolved_members = Vec::with_capacity(members.len());
                let mut resolved_values = Vec::with_capacity(values.len());
                let mut resolved_initializers = Vec::with_capacity(members.len());
                for (index, (member, value)) in members.iter().zip(values).enumerate() {
                    resolved_values.extend(self.convert_expr(value));
                    resolved_initializers.push(
                        initializers
                            .get(index)
                            .and_then(Option::as_ref)
                            .and_then(|expr| self.convert_expr(expr)),
                    );
                    let resolved = if in_namespace {
                        let qualified = self.decl_name(member);
                        self.enum_names.insert(qualified.clone(), qualified.clone());
                        // Clang SemaDecl.cpp ActOnEnumConstant preserves enum and enclosing scope lookup.
                        if let Some(tag) = &cd.name {
                            self.enum_names.insert(
                                format!("{}{tag}::{member}", self.ns_prefix),
                                qualified.clone(),
                            );
                        }
                        qualified
                    } else {
                        let int = CstType::new(TypePrim::Int);
                        self.register_local_type(member, underlying.as_deref().unwrap_or(&int));
                        member.clone()
                    };
                    resolved_members.push(resolved);
                }
                AstDecl {
                    kind: AstDeclKind::Enum,
                    line,
                    col,
                    name: tag_name,
                    data: AstDeclData::Enum {
                        members: resolved_members,
                        values: resolved_values,
                        initializers: resolved_initializers,
                        member_std_attributes: member_std_attributes.clone(),
                        underlying: underlying
                            .as_ref()
                            .and_then(|t| self.convert_type(t))
                            .map(Box::new),
                        underlying_line: *underlying_line,
                        underlying_col: *underlying_col,
                        underlying_end_line: *underlying_end_line,
                        underlying_end_col: *underlying_end_col,
                        is_forward,
                    },
                    attributes: cd.attributes.clone(),
                    std_attributes: cd.std_attributes.clone(),
                    end_line: cd.end_line,
                    end_col: cd.end_column,
                }
            }
            CstDeclData::Namespace(decls) => {
                let mut ast_decls = Vec::new();
                for d in decls {
                    self.flatten_decls(d, &mut ast_decls);
                }
                if ast_decls.len() == 1 {
                    return Some(ast_decls.into_iter().next().unwrap());
                } else if ast_decls.is_empty() {
                    return None;
                }
                AstDecl {
                    kind: AstDeclKind::Namespace,
                    line,
                    col,
                    name: None,
                    data: AstDeclData::Namespace(ast_decls),
                    attributes: cd.attributes.clone(),
                    std_attributes: cd.std_attributes.clone(),
                    end_line: cd.end_line,
                    end_col: cd.end_column,
                }
            }
            CstDeclData::Asm {
                is_volatile,
                is_goto,
                template,
                outputs,
                inputs,
                clobbers,
                labels,
            } => {
                let mut conv = |ops: &Vec<CstAsmOperand>| -> Vec<AstAsmOperand> {
                    ops.iter()
                        .map(|op| AstAsmOperand {
                            name: op.name.clone(),
                            constraint: op.constraint.clone(),
                            expr: self.convert_expr(&op.expr).unwrap_or_else(make_int_expr),
                        })
                        .collect()
                };
                AstDecl {
                    kind: AstDeclKind::Asm,
                    line,
                    col,
                    name: cd.name.clone(),
                    data: AstDeclData::Asm {
                        is_volatile: *is_volatile,
                        is_goto: *is_goto,
                        template: template.clone(),
                        outputs: conv(outputs),
                        inputs: conv(inputs),
                        clobbers: clobbers.clone(),
                        labels: labels.clone(),
                    },
                    attributes: cd.attributes.clone(),
                    std_attributes: cd.std_attributes.clone(),
                    end_line: cd.end_line,
                    end_col: cd.end_column,
                }
            }
            CstDeclData::StaticAssert { text, condition } => AstDecl {
                kind: AstDeclKind::RawLine,
                line,
                col,
                name: None,
                data: AstDeclData::StaticAssert {
                    text: text.clone(),
                    condition: Box::new(self.convert_expr(condition)?),
                },
                attributes: Vec::new(),
                std_attributes: Vec::new(),
                end_line: cd.end_line,
                end_col: cd.end_column,
            },
            CstDeclData::RawLine(text) => AstDecl {
                kind: AstDeclKind::RawLine,
                line,
                col,
                name: None,
                data: AstDeclData::RawLine(text.clone()),
                attributes: Vec::new(),
                std_attributes: Vec::new(),
                end_line: cd.end_line,
                end_col: cd.end_column,
            },
            CstDeclData::Forward(names) => {
                let fqns: Vec<String> = names.iter().map(|n| self.ns_fqn(n)).collect();
                AstDecl {
                    kind: AstDeclKind::ForwardClass,
                    line,
                    col,
                    name: None,
                    data: AstDeclData::ForwardClass { names: fqns },
                    attributes: Vec::new(),
                    std_attributes: Vec::new(),
                    end_line: cd.end_line,
                    end_col: cd.end_column,
                }
            }
            CstDeclData::ProtocolData {
                protocols, methods, ..
            } => {
                // Preserve protocol declarations into the AST so codegen can
                // emit the static NPProtocol metadata (D5.2). The binder has
                // already recorded required/optional on the symbol for the
                // checker; here we split the declared methods by the parser's
                // @optional switch position — simplest reliable split: methods
                // the binder marked optional. Re-derive from CST order by
                // reading the method bodies' presence is wrong (both kinds are
                // bodiless), so we reuse the binder's convention: everything
                // before the @optional flip is required. The parser lost that
                // position, so consult the symbol table instead.
                let (req, opt) = match self
                    .symtab
                    .as_ref()
                    .and_then(|st| st.find_protocol(cd.name.as_deref().unwrap_or("")))
                {
                    Some(sym) => match &sym.data {
                        symbol::SymbolData::Protocol {
                            required_methods,
                            optional_methods,
                            ..
                        } => (required_methods.clone(), optional_methods.clone()),
                        _ => (Vec::new(), Vec::new()),
                    },
                    None => (Vec::new(), Vec::new()),
                };
                AstDecl {
                    kind: AstDeclKind::Protocol,
                    line,
                    col,
                    name: cd.name.clone(),
                    data: AstDeclData::Protocol {
                        parents: protocols.clone(),
                        required_methods: req,
                        optional_methods: opt,
                        methods: methods
                            .iter()
                            .filter_map(|m| self.convert_decl(m))
                            .collect(),
                    },
                    attributes: Vec::new(),
                    std_attributes: cd.std_attributes.clone(),
                    end_line: cd.end_line,
                    end_col: cd.end_column,
                }
            }
            CstDeclData::Using { .. } => {
                // @using is handled by the binder; no AST decl needed
                return None;
            }
        };
        Some(ad)
    }

    fn flatten_decls(&mut self, cd: &CstDecl, out: &mut Vec<AstDecl>) {
        match &cd.data {
            CstDeclData::Namespace(decls) => {
                let old = self.ns_prefix.clone();
                if let Some(name) = cd.name.clone() {
                    self.ns_prefix = format!("{old}{name}::");
                    // Record the block before its members, so the list stays in
                    // source order (an inner namespace follows its parent).
                    self.namespaces.push(AstNamespace {
                        name: self.ns_prefix.trim_end_matches("::").to_string(),
                        line: cd.line,
                        col: cd.column,
                        end_line: cd.end_line,
                        end_col: cd.end_column,
                    });
                }
                for d in decls {
                    self.flatten_decls(d, out);
                }
                self.ns_prefix = old;
                return;
            }
            CstDeclData::Using {
                fqn,
                alias,
                target_type,
            } => {
                // `@using` is handled by the binder (it resolves the name and
                // checks it for conflicts); nothing about it changes the
                // namespace prefix or becomes an AST declaration. Record the
                // declaration so a consumer can resolve a name the binder
                // resolved and the AST would otherwise have no trace of.
                let resolved_type = target_type
                    .as_deref()
                    .and_then(|target| self.convert_type(target))
                    .map(Box::new);
                self.usings.push(AstUsing {
                    fqn: fqn.clone(),
                    alias: alias.clone(),
                    resolved_type,
                    line: cd.line,
                    col: cd.column,
                    end_line: cd.end_line,
                    end_col: cd.end_column,
                });
                return;
            }
            _ => {}
        }
        // A typedef declarator list (`typedef int A, B;`) is a chain where
        // every link names a distinct alias — each becomes its own AST
        // declaration. Variable chains are NOT handled here: convert_decl
        // already folds those into `AstDeclData::Variable::next`.
        if matches!(cd.data, CstDeclData::Typedef { .. }) {
            let mut cur = Some(cd);
            while let Some(d) = cur {
                if let Some(ad) = self.convert_decl(d) {
                    out.push(ad);
                }
                cur = d.next.as_deref();
            }
            return;
        }
        if let Some(ad) = self.convert_decl(cd) {
            out.push(ad);
        }
        // An enum declaration group shares the enclosing lexical scope. Its
        // trailing object declarations are siblings, with their variable chain
        // retained by convert_decl in the usual way.
        if matches!(cd.data, CstDeclData::Enum { .. }) {
            if let Some(next) = cd.next.as_deref() {
                self.flatten_decls(next, out);
            }
        }
    }

    fn collect_same_name_value_interfaces(&mut self, decls: &[CstDecl]) {
        for decl in decls {
            if let CstDeclData::Namespace(children) = &decl.data {
                let outer = self.ns_prefix.clone();
                if let Some(name) = &decl.name {
                    self.ns_prefix = format!("{}{name}::", self.ns_prefix);
                }
                self.collect_same_name_value_interfaces(children);
                self.ns_prefix = outer;
            } else if let Some(name) = &decl.name {
                let owner = self.decl_name(name);
                if decl.attributes.iter().any(|attribute| {
                    attribute
                        .strip_prefix("__tuzo_value_receiver=")
                        .is_some_and(|tag| tag == owner)
                }) {
                    let encoded: String = owner.bytes().map(|byte| format!("{byte:02x}")).collect();
                    self.same_name_value_interfaces
                        .insert(owner, format!("__tuzo_value_class_{encoded}"));
                }
            }
        }
    }

    fn value_method_symbol(tag: &str, selector: &str, is_class_method: bool) -> String {
        let encode = |text: &str| text.bytes().map(|b| format!("{b:02x}")).collect::<String>();
        let kind = if is_class_method { "type_" } else { "" };
        format!("__tuzo_value_{kind}{}_{}", encode(tag), encode(selector))
    }

    fn lower_value_methods(&mut self, decls: &mut Vec<AstDecl>) {
        let mut receivers = std::collections::HashMap::new();
        let is_struct_tag = |name: &str| {
            decls.iter().any(|decl| {
                decl.name.as_deref() == Some(name)
                    && matches!(
                        &decl.data,
                        AstDeclData::Aggregate {
                            is_union: false,
                            ..
                        }
                    )
            })
        };
        for decl in decls.iter() {
            let Some(owner) = &decl.name else { continue };
            let value_receiver = decl
                .attributes
                .iter()
                .find_map(|a| a.strip_prefix("__tuzo_value_receiver="));
            let Some(receiver) = value_receiver else {
                continue;
            };
            if !is_struct_tag(receiver) {
                self.has_error = true;
                self.err_msg = format!(
                    "{}:{}: value interface requires a declared struct tag, found '{receiver}'",
                    decl.line, decl.col
                );
            }
            receivers.insert(owner.clone(), receiver.to_owned());
        }
        let mut lowered = Vec::new();
        for mut decl in std::mem::take(decls) {
            if let AstDeclData::ForwardClass { names } = &decl.data {
                if let Some(name) = names
                    .iter()
                    .find(|name| self.same_name_value_interfaces.contains_key(*name))
                {
                    self.has_error = true;
                    self.err_msg = format!(
                        "{}:{}: object forward declaration '{name}' conflicts with its value interface",
                        decl.line, decl.col
                    );
                }
            }
            let mut functions = Vec::new();
            if let AstDeclData::Class {
                methods,
                cls_sym,
                is_category,
                is_implementation,
                ..
            } = &mut decl.data
            {
                let receiver = decl.name.as_ref().and_then(|name| receivers.get(name));
                if receiver.is_some() {
                    decl.attributes
                        .push("__tuzo_value_no_class_metadata".into());
                }
                if let Some((name, internal)) = decl.name.as_ref().and_then(|name| {
                    self.same_name_value_interfaces
                        .get(name)
                        .map(|internal| (name, internal))
                }) {
                    let value_interface = decl
                        .attributes
                        .iter()
                        .any(|a| a.starts_with("__tuzo_value_receiver="));
                    if *is_category || (!*is_implementation && !value_interface) {
                        self.has_error = true;
                        self.err_msg = format!(
                            "{}:{}: object interface '{name}' conflicts with its value interface",
                            decl.line, decl.col
                        );
                    }
                    decl.attributes
                        .push(format!("__tuzo_value_interface_name={name}"));
                    decl.name = Some(internal.clone());
                    *cls_sym = Some(internal.clone());
                }
                decl.attributes
                    .retain(|a| !a.starts_with("__tuzo_value_receiver="));
                methods.retain_mut(|method| {
                    let AstDeclData::Method {
                        is_class_method,
                        return_type,
                        params,
                        body,
                        has_variadic,
                        throws,
                        async_marker,
                        ..
                    } = &mut method.data
                    else {
                        return true;
                    };
                    let readonly = method
                        .attributes
                        .iter()
                        .any(|a| a == "__tuzo_receiver_const");
                    if readonly && *is_class_method {
                        self.has_error = true;
                        self.err_msg = format!(
                            "{}:{}: receiver 'const' requires an instance method",
                            method.line, method.col
                        );
                    }
                    let Some(tag) = receiver else {
                        return true;
                    };
                    let Some(selector) = method.name.as_deref() else {
                        return false;
                    };
                    if *is_category
                        || (!*is_class_method
                            && (*async_marker
                                || *has_variadic
                                || throws.is_some()
                                || method
                                    .attributes
                                    .iter()
                                    .any(|a| a != "__tuzo_receiver_const")))
                    {
                        self.has_error = true;
                        self.err_msg = format!(
                            "{}:{}: unsupported modifier on value method '{selector}'",
                            method.line, method.col
                        );
                        return false;
                    }
                    let mut lowered_params = params.take();
                    if !*is_class_method {
                        let mut ty = CstType::new(TypePrim::Named);
                        ty.name = Some(tag.clone());
                        ty.tag = TagKind::Struct;
                        ty.is_struct = true;
                        ty.is_const = readonly;
                        let mut pointer = CstType::new(TypePrim::Named);
                        pointer.is_pointer = true;
                        pointer.subtype = Some(Box::new(ty));
                        lowered_params = Some(Box::new(CstParam {
                            par_type: Some(Box::new(pointer)),
                            name: Some("self".into()),
                            external_name: None,
                            is_register: false,
                            attributes: Vec::new(),
                            std_attributes: Vec::new(),
                            next: lowered_params.take(),
                        }));
                    }
                    let symbol = Self::value_method_symbol(tag, selector, *is_class_method);
                    let link_name =
                        ::ast::value_method_link_name_for_kind(tag, selector, *is_class_method);
                    let mut attributes = if *is_class_method {
                        method.attributes.clone()
                    } else {
                        Vec::new()
                    };
                    attributes.push(format!("__tuzo_value_method={tag}|{selector}"));
                    if *is_class_method {
                        attributes.push("__tuzo_value_class_method=true".into());
                    }
                    attributes.push(format!("__tuzo_value_link_name={link_name}"));
                    // The lowered function retains the original method's extent.
                    functions.push(AstDecl {
                        kind: AstDeclKind::Function,
                        name: Some(symbol),
                        data: AstDeclData::Function {
                            func_sym: None,
                            return_type: return_type.take(),
                            params: lowered_params,
                            param_array_bounds: Vec::new(),
                            body: body.take(),
                            has_variadic: *has_variadic,
                            typed_variadic: None,
                            is_static: false,
                            is_inline: false,
                            is_extern: false,
                            name_line: method.line,
                            name_col: method.col,
                            throws: throws.take(),
                            async_marker: *async_marker,
                        },
                        attributes,
                        std_attributes: if *is_class_method {
                            method.std_attributes.clone()
                        } else {
                            Vec::new()
                        },
                        ..method.clone()
                    });
                    false
                });
            }
            lowered.push(decl);
            lowered.extend(functions);
        }
        *decls = lowered;
    }

    pub fn run(&mut self, unit: &TranslationUnit) -> i32 {
        self.run_with_interfaces(
            &unit.filename,
            &unit.decls,
            std::iter::empty(),
            None,
            std::collections::HashMap::new(),
        )
    }

    pub fn run_module(&mut self, graph: &ModuleGraph, id: UnitId) -> i32 {
        let unit = graph.unit(id);
        let unit_packages = graph
            .units()
            .map(|(id, unit)| (id, unit.identity.package_name.clone()))
            .collect();
        let interfaces = self.symtab.iter()
            .flat_map(SymbolTable::imported_declarations)
            .map(|export| {
                let origin = graph.declaration_origin(export);
                let (prefix, interface) = graph.export_interface(export);
                (prefix, interface, origin)
            })
            .collect::<Vec<_>>();
        self.run_with_interfaces(
            &unit.filename,
            &unit.decls,
            interfaces.into_iter(),
            Some(id),
            unit_packages,
        )
    }

    fn run_with_interfaces(
        &mut self,
        filename: &str,
        decls: &[CstDecl],
        interfaces: impl Iterator<Item = (String, CstDecl, DeclarationOrigin)>,
        unit_id: Option<UnitId>,
        unit_packages: std::collections::HashMap<UnitId, Option<String>>,
    ) -> i32 {
        // Step 1: @property elaboration on symbol table (like C's elaborator_run lines 1001-1008)
        if let Some(ref mut st) = self.symtab {
            let class_names: Vec<String> = st
                .global
                .symbols
                .iter()
                .filter(|s| s.kind == SymbolKind::Class)
                .map(|s| s.name.clone())
                .collect();
            for cls_name in class_names {
                Self::elaborate_class(st, &cls_name, self.verbose);
            }
        }

        // Step 2: CST → AST conversion with namespace flattening
        self.same_name_value_interfaces.clear();
        self.collect_same_name_value_interfaces(decls);
        let mut ast_decls = Vec::new();
        // Downstream passes still consume a linear AST. Project only direct
        // interfaces here, after binding the separate declaration scopes.
        for (prefix, interface, origin) in interfaces {
            self.ns_prefix = prefix;
            self.current_origin = Some(origin);
            self.flatten_decls(&interface, &mut ast_decls);
        }
        self.ns_prefix.clear();
        self.current_origin = unit_id.map(|defining_unit| DeclarationOrigin { defining_unit });
        for decl in decls {
            self.flatten_decls(decl, &mut ast_decls);
        }
        self.current_origin = None;
        self.lower_value_methods(&mut ast_decls);
        let namespaces = std::mem::take(&mut self.namespaces);
        let usings = std::mem::take(&mut self.usings);
        self.result = Some(AstUnit {
            decls: ast_decls,
            filename: filename.to_owned(),
            unit_id,
            unit_packages,
            namespaces,
            usings,
        });
        if self.has_error { -1 } else { 0 }
    }

    fn elaborate_class(st: &mut SymbolTable, cls_name: &str, verbose: bool) {
        let cls = st.find_class(cls_name);
        let cls = match cls {
            Some(c) => c.clone(),
            None => return,
        };
        let prop_names: Vec<String> = match &cls.data {
            SymbolData::Class { ref properties, .. } => properties.clone(),
            _ => return,
        };
        let cls_name = cls.name.clone();
        for prop_name in &prop_names {
            // Find the property symbol in global scope
            let prop_sym = st
                .global
                .symbols
                .iter()
                .find(|s| s.name == *prop_name && s.kind == SymbolKind::Property);
            if verbose {
                eprintln!(
                    "DBG elaborate_class {:?} prop_name={:?} found_sym={:?}",
                    cls_name,
                    prop_name,
                    prop_sym.is_some()
                );
            }
            let prop_sym = match prop_sym {
                Some(s) => s.clone(),
                None => continue,
            };
            let prop_type = match &prop_sym.data {
                SymbolData::Property {
                    prop_type,
                    is_dynamic,
                    ..
                } => {
                    if *is_dynamic {
                        continue;
                    }
                    prop_type.clone()
                }
                _ => continue,
            };
            // Synthesize ivar: _propName
            let ivar_name = format!("_{}", prop_name);
            {
                let cls = st.find_class(&cls_name);
                if let Some(c) = cls {
                    if let SymbolData::Class { ref ivars, .. } = c.data {
                        if ivars.contains(&ivar_name) {
                            continue;
                        }
                    }
                }
            }
            let ivar_sym = Symbol::new(SymbolKind::Ivar, &ivar_name);
            st.declare(ivar_sym);
            // Add ivar name to class's ivar list
            for sym in st.global.symbols.iter_mut() {
                if sym.name == cls_name && sym.kind == SymbolKind::Class {
                    if let SymbolData::Class { ref mut ivars, .. } = sym.data {
                        ivars.push(ivar_name);
                    }
                    break;
                }
            }
            // Synthesize getter: propName (returns property type)
            let getter_name = prop_name.clone();
            let mut getter_sym = Symbol::new(SymbolKind::Method, &getter_name);
            getter_sym.data = SymbolData::Method {
                is_class_method: false,
                return_type: prop_type.clone(),
                params: None,
                has_body: true,
                vtable_index: -1,
                owner_class: Some(cls_name.clone()),
            };
            st.declare(getter_sym);
            for sym in st.global.symbols.iter_mut() {
                if sym.name == cls_name && sym.kind == SymbolKind::Class {
                    if let SymbolData::Class {
                        ref mut methods, ..
                    } = sym.data
                    {
                        if !methods.contains(&getter_name) {
                            methods.push(getter_name.clone());
                        }
                    }
                    break;
                }
            }
            // Synthesize setter: setPropName: (void return, takes property type)
            if !matches!(
                prop_sym.data,
                SymbolData::Property {
                    is_readonly: true,
                    ..
                }
            ) {
                let setter_name =
                    format!("set{}{}:", prop_name[0..1].to_uppercase(), &prop_name[1..]);
                let mut setter_sym = Symbol::new(SymbolKind::Method, &setter_name);
                let void_type = NpType::new(TypePrim::Void);
                let param = NpParam {
                    par_type: prop_type.clone(),
                    name: Some("value".to_string()),
                    next: None,
                };
                setter_sym.data = SymbolData::Method {
                    is_class_method: false,
                    return_type: Some(Box::new(void_type)),
                    params: Some(Box::new(param)),
                    has_body: true,
                    vtable_index: -1,
                    owner_class: Some(cls_name.clone()),
                };
                st.declare(setter_sym);
                for sym in st.global.symbols.iter_mut() {
                    if sym.name == cls_name && sym.kind == SymbolKind::Class {
                        if let SymbolData::Class {
                            ref mut methods, ..
                        } = sym.data
                        {
                            if !methods.contains(&setter_name) {
                                methods.push(setter_name);
                            }
                        }
                        break;
                    }
                }
            }
        }
    }

    pub fn take_ast(&mut self) -> Option<AstUnit> {
        self.result.take()
    }
}

fn make_int_expr() -> AstExpr {
    AstExpr {
        kind: AstExprKind::Int,
        expr_type: None,
        line: 0,
        col: 0,
        data: AstExprData::Int(0),
        end_line: 0,
        end_col: 0,
    }
}

fn make_self_expr() -> AstExpr {
    AstExpr {
        kind: AstExprKind::Self_,
        expr_type: None,
        line: 0,
        col: 0,
        data: AstExprData::VarRef {
            sym: None,
            name: "self".into(),
        },
        end_line: 0,
        end_col: 0,
    }
}

fn make_compound_stmt() -> AstStmt {
    AstStmt {
        kind: AstStmtKind::Compound,
        line: 0,
        col: 0,
        data: AstStmtData::Compound(Vec::new()),
        end_line: 0,
        end_col: 0,
    }
}
