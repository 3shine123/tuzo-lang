//! O1 object-message slice: class model, static vtable dispatch and metadata.
//!
//! The model mirrors the C backend's semantics (docs/plans/tuir_spec.md §8.4):
//! instance sends lower to `isa -> NPClass.vtable -> slot -> call.indirect`
//! behind a nil guard, class sends lower to a direct call of the implementation
//! symbol with the receiver class object as `self`, and owned classes emit
//! strong `NPClass`/`tuzo_vtable` globals. Everything else is an explicit
//! capability error.

use std::collections::{HashMap, HashSet};

use tuir::{
    ExternGlobal, ExternalSymbol, Function, FunctionType, Global, GlobalData, GlobalItem,
    GlobalRef, GlobalSymbol, Instruction, Linkage, SourceOrigin, StructField, Terminator, Type,
    Value, ValueKind,
};
use tuzo_ast::{AstDecl, AstDeclData, AstExpr, AstExprData, AstType};
use tuzo_cst::{CstParam, TypePrim};

use crate::Builder;

/// Inputs the CLI derives from the same pipeline data the C backend uses.
#[derive(Debug, Clone, Default)]
pub struct ObjectOptions {
    /// Frozen slot manifest (precompiled library layout); `None` means no
    /// manifest, i.e. the alphabetical/public-first order.
    pub slots: Option<Vec<String>>,
    /// Colon-stripped selectors declared by imported headers (public segment).
    pub public_methods: HashSet<String>,
    /// Classes whose `@implementation` lives in this TU's main file (R2).
    pub owned_classes: HashSet<String>,
}

#[derive(Debug, Clone)]
struct IvarInfo {
    name: String,
    ty: AstType,
}

#[derive(Debug, Clone)]
struct MethodInfo {
    selector: String,
    key: String,
    is_class: bool,
    return_type: Option<AstType>,
    params: Vec<(AstType, Option<String>)>,
    has_variadic: bool,
    has_body: bool,
    line: usize,
    col: usize,
    end_line: usize,
    end_col: usize,
}

#[derive(Debug, Clone)]
struct ClassInfo {
    name: String,
    super_name: Option<String>,
    ivars: Vec<IvarInfo>,
    methods: Vec<MethodInfo>,
    owned: bool,
    line: usize,
    col: usize,
}

/// A method resolved along a receiver's superclass chain.
#[derive(Debug, Clone)]
struct ResolvedMethod {
    owner: String,
    method: MethodInfo,
}

pub(crate) struct ObjectModel {
    classes: HashMap<String, ClassInfo>,
    /// Class names in inheritance-depth order (parents before children).
    order: Vec<String>,
    slots: Vec<String>,
    slot_of: HashMap<String, usize>,
    class_structs: HashMap<String, usize>,
    npclass_struct: Option<usize>,
    sel_struct: Option<usize>,
    vtable_struct: Option<usize>,
    void_function: Option<usize>,
    class_globals: HashMap<String, usize>,
    vtable_globals: HashMap<String, usize>,
    sel_globals: HashMap<String, usize>,
    method_fns: HashMap<String, usize>,
    owned: HashSet<String>,
}

pub(crate) fn sanitize_selector(selector: &str) -> String {
    selector.replace(':', "_")
}

fn name_flat(fqn: &str) -> String {
    fqn.replace("::", "__")
}

fn class_meta_symbol(name: &str) -> String {
    format!("TUZO_CLASS_$_{}", name_flat(name))
}

fn vtable_meta_symbol(name: &str) -> String {
    format!("TUZO_VTABLE_$_{}", name_flat(name))
}

fn fnv1a_hash(text: &str) -> u32 {
    let mut hash: u32 = 0x811C9DC5;
    for byte in text.bytes() {
        hash ^= byte as u32;
        hash = hash.wrapping_mul(0x01000193);
    }
    hash
}

fn method_symbol(class_name: &str, selector: &str, is_class: bool) -> String {
    let (ns, leaf) = match class_name.rsplit_once("::") {
        Some((ns, leaf)) => (ns, leaf),
        None => ("", class_name),
    };
    let prefix = if ns.is_empty() {
        String::new()
    } else {
        let ns = ns
            .split("::")
            .map(|part| format!("N_{part}"))
            .collect::<Vec<_>>()
            .join("$");
        format!("{ns}$")
    };
    let mut parts = selector.split(':');
    let first = parts.next().unwrap_or("");
    let arity = selector.bytes().filter(|&byte| byte == b':').count();
    let mut symbol = format!(
        "{}T_{}${}_{}$A_{}",
        prefix,
        name_flat(leaf),
        if is_class { "CM" } else { "IM" },
        first,
        arity
    );
    if arity > 0 {
        for label in parts.take(arity - 1) {
            symbol.push_str(&format!("$A_{label}"));
        }
    }
    symbol
}

impl Builder<'_> {
    // ── model collection ────────────────────────────────────────────────────

    pub(crate) fn prepare_objects(
        &mut self,
        unit: &tuzo_ast::AstUnit,
        options: &ObjectOptions,
    ) {
        let mut classes: HashMap<String, ClassInfo> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        collect_classes(
            &unit.decls,
            options,
            self,
            &mut classes,
            &mut order,
        );
        for name in &options.owned_classes {
            if !classes.contains_key(name) {
                self.errors.push(crate::BuildError {
                    file: self.filename.clone(),
                    line: 0,
                    column: 0,
                    message: format!("owned class `{name}` has no declaration in this unit"),
                });
            }
        }
        // Method definitions whose class is not owned mean the TU inlined an
        // implementation it does not own (unity-mode Foundation); O1 targets
        // declaration-only Foundation.
        for name in &order {
            let info = &classes[name];
            if info.owned {
                for method in &info.methods {
                    if method.is_class && method.has_body {
                        self.errors.push(crate::BuildError {
                            file: self.filename.clone(),
                            line: method.line,
                            column: method.col,
                            message: format!(
                                "class method `+{}` implementation is outside the O1 slice",
                                method.selector
                            ),
                        });
                    }
                }
            }
        }
        // Global selector-key collision: two distinct selectors must never
        // share a slot.
        let mut key_selectors: HashMap<String, String> = HashMap::new();
        for name in &order {
            for method in &classes[name].methods {
                if method.is_class {
                    continue;
                }
                if let Some(previous) = key_selectors.get(&method.key) {
                    if previous != &method.selector {
                        self.errors.push(crate::BuildError {
                            file: self.filename.clone(),
                            line: method.line,
                            column: method.col,
                            message: format!(
                                "selectors `{previous}` and `{}` collide on slot key `{}`",
                                method.selector, method.key
                            ),
                        });
                    }
                } else {
                    key_selectors.insert(method.key.clone(), method.selector.clone());
                }
            }
        }

        if classes.is_empty() {
            self.objects = None;
            return;
        }
        // Depth order: parents before children, discovery order otherwise.
        let order = depth_order(&classes, order);
        let slots = build_slot_table(&classes, &order, options);

        self.objects = Some(ObjectModel {
            classes,
            order,
            slots,
            slot_of: HashMap::new(),
            class_structs: HashMap::new(),
            npclass_struct: None,
            sel_struct: None,
            vtable_struct: None,
            void_function: None,
            class_globals: HashMap::new(),
            vtable_globals: HashMap::new(),
            sel_globals: HashMap::new(),
            method_fns: HashMap::new(),
            owned: options.owned_classes.clone(),
        });
        if let Some(model) = self.objects.as_mut() {
            model.slot_of = model
                .slots
                .iter()
                .enumerate()
                .map(|(index, key)| (key.clone(), index))
                .collect();
        }
        // Create the shared struct types and every owned method's function
        // entry up front so later references are order-independent.
        if self.objects.is_some() {
            let _ = self.npclass_struct_type();
            let _ = self.sel_struct_type();
            let _ = self.vtable_struct_type();
            self.declare_owned_methods();
        }
    }

    fn declare_owned_methods(&mut self) {
        let owned: Vec<String> = self
            .objects
            .as_ref()
            .map(|model| model.order.clone())
            .unwrap_or_default();
        for name in owned {
            let is_owned = self
                .objects
                .as_ref()
                .is_some_and(|model| model.owned.contains(&name));
            if !is_owned {
                continue;
            }
            let methods: Vec<MethodInfo> = self
                .objects
                .as_ref()
                .and_then(|model| model.classes.get(&name))
                .map(|info| info.methods.clone())
                .unwrap_or_default();
            for method in methods {
                if method.is_class || !method.has_body {
                    continue;
                }
                let resolved = ResolvedMethod {
                    owner: name.clone(),
                    method,
                };
                let _ = self.method_function(&resolved);
            }
        }
    }

    // ── shared struct types ─────────────────────────────────────────────────

    pub(crate) fn npclass_struct_type(&mut self) -> Option<usize> {
        if let Some(id) = self.objects.as_ref().and_then(|m| m.npclass_struct) {
            return Some(id);
        }
        let i8_ty = self.i8_type()?;
        let ptr_i8 = self.pointer_type(i8_ty);
        let i64_ty = self.i64_type();
        let i32_ty = 1;
        let fields = vec![
            StructField {
                name: "name".into(),
                ty: ptr_i8,
                bit_width: None,
                align: None,
            },
            StructField {
                name: "superclass".into(),
                ty: ptr_i8,
                bit_width: None,
                align: None,
            },
            StructField {
                name: "instance_size".into(),
                ty: i64_ty,
                bit_width: None,
                align: None,
            },
            StructField {
                name: "vtable".into(),
                ty: ptr_i8,
                bit_width: None,
                align: None,
            },
            StructField {
                name: "class_vtable".into(),
                ty: ptr_i8,
                bit_width: None,
                align: None,
            },
            StructField {
                name: "protocols".into(),
                ty: ptr_i8,
                bit_width: None,
                align: None,
            },
            StructField {
                name: "protocol_count".into(),
                ty: i32_ty,
                bit_width: None,
                align: None,
            },
            StructField {
                name: "dealloc".into(),
                ty: ptr_i8,
                bit_width: None,
                align: None,
            },
            StructField {
                name: "kvc_entries".into(),
                ty: ptr_i8,
                bit_width: None,
                align: None,
            },
            StructField {
                name: "init_instance".into(),
                ty: ptr_i8,
                bit_width: None,
                align: None,
            },
        ];
        let id = self.intern_type(Type::Struct {
            name: "NPClass".into(),
            is_union: false,
            packed: false,
            align: None,
            fields,
        });
        if let Some(model) = self.objects.as_mut() {
            model.npclass_struct = Some(id);
        }
        Some(id)
    }

    pub(crate) fn sel_struct_type(&mut self) -> Option<usize> {
        if let Some(id) = self.objects.as_ref().and_then(|m| m.sel_struct) {
            return Some(id);
        }
        let i8_ty = self.i8_type()?;
        let ptr_i8 = self.pointer_type(i8_ty);
        let id = self.intern_type(Type::Struct {
            name: "SEL".into(),
            is_union: false,
            packed: false,
            align: None,
            fields: vec![
                StructField {
                    name: "name".into(),
                    ty: ptr_i8,
                    bit_width: None,
                    align: None,
                },
                StructField {
                    name: "hash".into(),
                    ty: 1,
                    bit_width: None,
                    align: None,
                },
            ],
        });
        if let Some(model) = self.objects.as_mut() {
            model.sel_struct = Some(id);
        }
        Some(id)
    }

    fn void_function_type(&mut self) -> usize {
        if let Some(id) = self.objects.as_ref().and_then(|m| m.void_function) {
            return id;
        }
        let id = self.function_type_id(&FunctionType {
            params: Vec::new(),
            result: 0,
            variadic: false,
        });
        if let Some(model) = self.objects.as_mut() {
            model.void_function = Some(id);
        }
        id
    }

    pub(crate) fn vtable_struct_type(&mut self) -> Option<usize> {
        if let Some(id) = self.objects.as_ref().and_then(|m| m.vtable_struct) {
            return Some(id);
        }
        let i64_ty = self.i64_type();
        let i8_ty = self.i8_type()?;
        let ptr_i8 = self.pointer_type(i8_ty);
        let placeholder = self.void_function_type();
        let slots = self
            .objects
            .as_ref()
            .map(|model| model.slots.len())
            .unwrap_or(0);
        let mut fields = vec![
            StructField {
                name: "__sig".into(),
                ty: i64_ty,
                bit_width: None,
                align: None,
            },
            StructField {
                name: "__layout_sig".into(),
                ty: i64_ty,
                bit_width: None,
                align: None,
            },
            StructField {
                name: "__layout_text".into(),
                ty: ptr_i8,
                bit_width: None,
                align: None,
            },
        ];
        for index in 0..slots {
            fields.push(StructField {
                name: format!("slot{index}"),
                ty: placeholder,
                bit_width: None,
                align: None,
            });
        }
        let id = self.intern_type(Type::Struct {
            name: "tuzo_vtable".into(),
            is_union: false,
            packed: false,
            align: None,
            fields,
        });
        if let Some(model) = self.objects.as_mut() {
            model.vtable_struct = Some(id);
        }
        Some(id)
    }

    // ── class lookup helpers ────────────────────────────────────────────────

    pub(crate) fn class_reference(&self, ty: &AstType) -> Option<String> {
        let model = self.objects.as_ref()?;
        let mut candidate = None;
        if let Some(sub) = ty.subtype.as_deref() {
            if !sub.is_struct {
                candidate = sub.name.clone().or_else(|| sub.class_ref.clone());
            }
        }
        let candidate = candidate.or_else(|| ty.class_ref.clone())?;
        if model.classes.contains_key(&candidate) {
            Some(candidate)
        } else {
            None
        }
    }

    pub(crate) fn class_of_type_id(&self, ty: usize) -> Option<String> {
        let model = self.objects.as_ref()?;
        let Some(Type::Pointer(pointee)) = self.module.types.get(ty) else {
            return None;
        };
        model
            .class_structs
            .iter()
            .find(|(_, id)| *id == pointee)
            .map(|(name, _)| name.clone())
    }

    pub(crate) fn is_object_pointer(&self, ty: usize) -> bool {
        let Some(model) = self.objects.as_ref() else {
            return false;
        };
        let Some(Type::Pointer(pointee)) = self.module.types.get(ty) else {
            return false;
        };
        model.class_structs.values().any(|id| id == pointee)
            || model.npclass_struct == Some(*pointee)
    }

    pub(crate) fn object_pointer_type(&mut self, line: usize, col: usize) -> Option<usize> {
        let root = if self
            .objects
            .as_ref()
            .is_some_and(|model| model.classes.contains_key("NPObject"))
        {
            "NPObject"
        } else if self
            .objects
            .as_ref()
            .is_some_and(|model| model.classes.contains_key("tuzo_root"))
        {
            "tuzo_root"
        } else {
            self.error(
                line,
                col,
                "object pointers require Foundation's root class declaration",
            );
            return None;
        };
        self.class_pointer_type_id(root, line, col)
    }

    pub(crate) fn class_pointer_type_id(
        &mut self,
        name: &str,
        line: usize,
        col: usize,
    ) -> Option<usize> {
        let struct_ty = self.class_struct_id(name, line, col)?;
        Some(self.pointer_type(struct_ty))
    }

    fn class_struct_id(&mut self, name: &str, line: usize, col: usize) -> Option<usize> {
        if let Some(id) = self.objects.as_ref().and_then(|m| m.class_structs.get(name)) {
            return Some(*id);
        }
        let info = self
            .objects
            .as_ref()
            .and_then(|model| model.classes.get(name))
            .cloned();
        let Some(info) = info else {
            self.error(line, col, format!("unknown class `{name}`"));
            return None;
        };
        if name.contains('<') {
            self.error(
                line,
                col,
                format!("generic class `{name}` is outside the O1 slice"),
            );
            return None;
        }
        let npclass = self.npclass_struct_type()?;
        let isa = self.pointer_type(npclass);
        let mut fields = vec![
            StructField {
                name: "isa".into(),
                ty: isa,
                bit_width: None,
                align: None,
            },
            StructField {
                name: "retain_count".into(),
                ty: 1,
                bit_width: None,
                align: None,
            },
        ];
        // Reserve the id first so self-referential ivar types resolve.
        let id = self.module.add_type(Type::Struct {
            name: format!("@class {name}"),
            is_union: false,
            packed: false,
            align: None,
            fields: fields.clone(),
        });
        if let Some(model) = self.objects.as_mut() {
            model.class_structs.insert(name.to_string(), id);
        }
        if info.owned {
            let mut chain = Vec::new();
            let mut current = info.super_name.clone();
            while let Some(super_name) = current {
                let Some(super_info) = self
                    .objects
                    .as_ref()
                    .and_then(|model| model.classes.get(&super_name))
                    .cloned()
                else {
                    self.error(
                        line,
                        col,
                        format!(
                            "class `{name}` inherits from `{super_name}`, which is not declared"
                        ),
                    );
                    return None;
                };
                chain.push(super_info);
                current = self
                    .objects
                    .as_ref()
                    .and_then(|model| model.classes.get(&super_name))
                    .and_then(|info| info.super_name.clone());
            }
            for ancestor in chain.iter().rev() {
                let ancestor_owned = self
                    .objects
                    .as_ref()
                    .is_some_and(|model| model.owned.contains(&ancestor.name));
                if !ancestor_owned {
                    if !ancestor.ivars.is_empty() {
                        self.error(
                            line,
                            col,
                            format!(
                                "class `{name}` inherits non-owned ivars from `{}`; \\
                                 the O1 slice only flattens owned ancestors",
                                ancestor.name
                            ),
                        );
                        return None;
                    }
                    continue;
                }
                for ivar in &ancestor.ivars {
                    if !self.push_class_ivar(&mut fields, ivar, &ancestor.name, name, line, col) {
                        return None;
                    }
                }
            }
            for ivar in &info.ivars.clone() {
                if !self.push_class_ivar(&mut fields, ivar, &info.name, name, line, col) {
                    return None;
                }
            }
        }
        self.module.types[id] = Type::Struct {
            name: format!("@class {name}"),
            is_union: false,
            packed: false,
            align: None,
            fields,
        };
        Some(id)
    }

    fn push_class_ivar(
        &mut self,
        fields: &mut Vec<StructField>,
        ivar: &IvarInfo,
        owner: &str,
        class: &str,
        line: usize,
        col: usize,
    ) -> bool {
        if fields.iter().any(|field| field.name == ivar.name) {
            self.error(
                line,
                col,
                format!("class `{class}` repeats ivar `{}`", ivar.name),
            );
            return false;
        }
        let Some(ty) = self.type_id(Some(&ivar.ty), line, col) else {
            return false;
        };
        if !matches!(
            self.module.types.get(ty),
            Some(
                Type::I32
                    | Type::I8
                    | Type::Bool
                    | Type::Pointer(_)
                    | Type::CChar
                    | Type::CSChar
                    | Type::CUChar
                    | Type::CShort
                    | Type::CUShort
                    | Type::CInt
                    | Type::CUInt
                    | Type::CLong
                    | Type::CULong
                    | Type::CLongLong
                    | Type::CULongLong
                    | Type::CFloat
                    | Type::CDouble
                    | Type::CLongDouble
            )
        ) {
            self.error(
                line,
                col,
                format!(
                    "ivar `{}` of `{owner}` has a type outside the O1 slice",
                    ivar.name
                ),
            );
            return false;
        }
        fields.push(StructField {
            name: ivar.name.clone(),
            ty,
            bit_width: None,
            align: None,
        });
        true
    }

    fn struct_size(&self, struct_ty: usize) -> Option<usize> {
        let Some(Type::Struct { fields, .. }) = self.module.types.get(struct_ty) else {
            return None;
        };
        let mut offset = 0usize;
        let mut align = 1usize;
        for field in fields {
            let (size, field_align) = self.type_layout(field.ty)?;
            align = align.max(field_align);
            offset = (offset + field_align - 1) / field_align * field_align;
            offset += size;
        }
        offset = (offset + align - 1) / align * align;
        Some(offset)
    }

    fn type_layout(&self, ty: usize) -> Option<(usize, usize)> {
        match self.module.types.get(ty)? {
            Type::I8 | Type::Bool | Type::CChar | Type::CSChar | Type::CUChar => Some((1, 1)),
            Type::CShort | Type::CUShort => Some((2, 2)),
            Type::I32 | Type::CInt | Type::CUInt | Type::CFloat => Some((4, 4)),
            Type::I64
            | Type::CLong
            | Type::CULong
            | Type::CLongLong
            | Type::CULongLong
            | Type::CDouble
            | Type::CLongDouble => Some((8, 8)),
            Type::Pointer(_) | Type::Function(_) => Some((8, 8)),
            Type::Struct { .. } => {
                let size = self.struct_size(ty)?;
                let align = self
                    .module
                    .types
                    .get(ty)
                    .and_then(|entry| match entry {
                        Type::Struct { fields, .. } => fields
                            .iter()
                            .filter_map(|field| self.type_layout(field.ty).map(|(_, a)| a))
                            .max(),
                        _ => None,
                    })
                    .unwrap_or(1);
                Some((size, align.max(1)))
            }
            _ => None,
        }
    }

    // ── method resolution ───────────────────────────────────────────────────

    fn resolve_method(
        &self,
        class: &str,
        selector: &str,
        is_class: bool,
    ) -> Option<ResolvedMethod> {
        let model = self.objects.as_ref()?;
        let mut current = Some(class.to_string());
        while let Some(name) = current {
            let info = model.classes.get(&name)?;
            if let Some(method) = info
                .methods
                .iter()
                .find(|method| method.is_class == is_class && method.selector == selector)
            {
                return Some(ResolvedMethod {
                    owner: name,
                    method: method.clone(),
                });
            }
            current = info.super_name.clone();
        }
        None
    }

    fn resolve_method_key(&self, class: &str, key: &str) -> Option<ResolvedMethod> {
        let model = self.objects.as_ref()?;
        let mut current = Some(class.to_string());
        while let Some(name) = current {
            let info = model.classes.get(&name)?;
            if let Some(method) = info
                .methods
                .iter()
                .find(|method| !method.is_class && method.key == key)
            {
                return Some(ResolvedMethod {
                    owner: name,
                    method: method.clone(),
                });
            }
            current = info.super_name.clone();
        }
        None
    }

    fn method_signature(
        &mut self,
        resolved: &ResolvedMethod,
        line: usize,
        col: usize,
    ) -> Option<(Vec<usize>, usize)> {
        let method = &resolved.method;
        if method.has_variadic {
            self.error(
                line,
                col,
                format!(
                    "variadic method `{}` is outside the O1 slice",
                    method.selector
                ),
            );
            return None;
        }
        let self_ty = if method.is_class {
            let npclass = self.npclass_struct_type()?;
            self.pointer_type(npclass)
        } else {
            self.class_pointer_type_id(&resolved.owner, line, col)?
        };
        let sel_ty = self.sel_struct_type()?;
        let mut params = vec![self_ty, sel_ty];
        for (ty, _) in &method.params {
            params.push(self.type_id(Some(ty), line, col)?);
        }
        let result = match &method.return_type {
            Some(ty) => self.type_id(Some(ty), line, col)?,
            None => self.object_pointer_type(line, col)?,
        };
        Some((params, result))
    }

    fn method_symbol_for(resolved: &ResolvedMethod) -> String {
        method_symbol(
            &resolved.owner,
            &resolved.method.selector,
            resolved.method.is_class,
        )
    }

    fn method_function(&mut self, resolved: &ResolvedMethod) -> Option<usize> {
        let symbol = Self::method_symbol_for(resolved);
        if let Some(id) = self
            .objects
            .as_ref()
            .and_then(|model| model.method_fns.get(&symbol))
        {
            return Some(*id);
        }
        let (params, result) = self.method_signature(
            resolved,
            resolved.method.line,
            resolved.method.col,
        )?;
        let signature = FunctionType {
            params,
            result,
            variadic: false,
        };
        let owner_owned = self
            .objects
            .as_ref()
            .is_some_and(|model| model.owned.contains(&resolved.owner));
        if owner_owned && resolved.method.has_body {
            if resolved.method.is_class {
                self.error(
                    resolved.method.line,
                    resolved.method.col,
                    "class method implementations are outside the O1 slice",
                );
                return None;
            }
            self.module.functions.push(Function {
                external: None,
                linkage: tuir::Linkage::Weak,
                name: symbol.clone(),
                signature,
                params: Vec::new(),
                blocks: Vec::new(),
                origin: Some(self.node_origin(
                    resolved.method.line,
                    resolved.method.col,
                    resolved.method.end_line,
                    resolved.method.end_col,
                )),
            });
        } else if owner_owned {
            // Declared in an owned class but never implemented here: the slot
            // stays NULL, so no symbol is referenced from this TU.
            return None;
        } else {
            self.module.functions.push(Function {
                external: Some(ExternalSymbol {
                    domain: "method".into(),
                    link_name: symbol.clone(),
                    calling_convention: "c".into(),
                }),
                linkage: tuir::Linkage::External,
                name: symbol.clone(),
                signature,
                params: Vec::new(),
                blocks: Vec::new(),
                origin: Some(self.node_origin(
                    resolved.method.line,
                    resolved.method.col,
                    resolved.method.end_line,
                    resolved.method.end_col,
                )),
            });
        }
        let id = self.module.functions.len() - 1;
        if let Some(model) = self.objects.as_mut() {
            model.method_fns.insert(symbol, id);
        }
        Some(id)
    }

    // ── globals ────────────────────────────────────────────────────────────

    fn bytes_global(&mut self, bytes: Vec<u8>, origin: Option<SourceOrigin>) -> usize {
        if let Some(id) = self
            .module
            .globals
            .iter()
            .position(|global| global.bytes() == Some(&bytes[..]))
        {
            return id;
        }
        self.module.globals.push(Global {
            data: GlobalData::Bytes(bytes),
            origin,
        });
        self.module.globals.len() - 1
    }

    fn c_string_global(&mut self, text: &str, origin: Option<SourceOrigin>) -> usize {
        let mut bytes = text.as_bytes().to_vec();
        bytes.push(0);
        self.bytes_global(bytes, origin)
    }

    fn class_global(&mut self, name: &str, line: usize, col: usize) -> Option<usize> {
        if let Some(id) = self
            .objects
            .as_ref()
            .and_then(|model| model.class_globals.get(name))
        {
            return Some(*id);
        }
        let npclass = self.npclass_struct_type()?;
        let owned = self
            .objects
            .as_ref()
            .is_some_and(|model| model.owned.contains(name));
        let symbol = class_meta_symbol(name);
        let origin = Some(self.origin(line, col));
        let data = if owned {
            GlobalData::Symbol(GlobalSymbol {
                name: symbol,
                ty: npclass,
                linkage: Linkage::External,
                thread_local: false,
                init: vec![GlobalItem::Zero; 10],
            })
        } else {
            GlobalData::Extern(ExternGlobal {
                name: symbol,
                ty: npclass,
                thread_local: false,
            })
        };
        self.module.globals.push(Global { data, origin });
        let id = self.module.globals.len() - 1;
        if let Some(model) = self.objects.as_mut() {
            model.class_globals.insert(name.to_string(), id);
        }
        Some(id)
    }

    fn vtable_global(&mut self, name: &str, line: usize, col: usize) -> Option<usize> {
        if let Some(id) = self
            .objects
            .as_ref()
            .and_then(|model| model.vtable_globals.get(name))
        {
            return Some(*id);
        }
        let vtable_ty = self.vtable_struct_type()?;
        let slot_count = self.objects.as_ref().map(|m| m.slots.len())?;
        let mut init = vec![
            GlobalItem::I64(0),
            GlobalItem::I64(0),
            GlobalItem::Zero,
        ];
        init.extend(std::iter::repeat(GlobalItem::Zero).take(slot_count));
        self.module.globals.push(Global {
            data: GlobalData::Symbol(GlobalSymbol {
                name: vtable_meta_symbol(name),
                ty: vtable_ty,
                linkage: Linkage::External,
                thread_local: false,
                init,
            }),
            origin: Some(self.origin(line, col)),
        });
        let id = self.module.globals.len() - 1;
        if let Some(model) = self.objects.as_mut() {
            model.vtable_globals.insert(name.to_string(), id);
        }
        Some(id)
    }

    fn sel_global(&mut self, selector: &str, expr: &AstExpr) -> Option<usize> {
        if let Some(id) = self
            .objects
            .as_ref()
            .and_then(|model| model.sel_globals.get(selector))
        {
            return Some(*id);
        }
        let sel_ty = self.sel_struct_type()?;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let text = self.c_string_global(selector, origin.clone());
        let name = format!("__tuzo_sel_{}", sanitize_selector(selector));
        let hash = fnv1a_hash(selector) as i32;
        self.module.globals.push(Global {
            data: GlobalData::Symbol(GlobalSymbol {
                name,
                ty: sel_ty,
                linkage: Linkage::Internal,
                thread_local: false,
                init: vec![GlobalItem::Address(GlobalRef::Global(text)), GlobalItem::I32(hash)],
            }),
            origin,
        });
        let id = self.module.globals.len() - 1;
        if let Some(model) = self.objects.as_mut() {
            model.sel_globals.insert(selector.to_string(), id);
        }
        Some(id)
    }

    fn sel_value(
        &mut self,
        function_id: usize,
        function: &mut Function,
        selector: &str,
        expr: &AstExpr,
    ) -> Option<tuir::Operand> {
        let sel_ty = self.sel_struct_type()?;
        let global = self.sel_global(selector, expr)?;
        let pointer = self.pointer_type(sel_ty);
        let address = self.emit_global_address(function_id, function, global, pointer, expr)?;
        self.emit_load(function_id, function, address, sel_ty, expr)
    }

    // ── message sends ──────────────────────────────────────────────────────

    fn receiver_class(
        &self,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (tuir::Operand, usize)>,
    ) -> Option<String> {
        let model = self.objects.as_ref()?;
        if let AstExprData::VarRef { name, .. } = &expr.data {
            if name == "self" {
                if let Some(class) = &self.current_method_class {
                    return Some(class.clone());
                }
            }
        }
        if let Some(ty) = expr.expr_type.as_deref() {
            if let Some(name) = self.class_reference(ty) {
                return Some(name);
            }
            if matches!(ty.prim, TypePrim::Id | TypePrim::Instancetype) {
                return self.root_class_name();
            }
        }
        match &expr.data {
            AstExprData::VarRef { name, .. } => {
                if model.classes.contains_key(name) {
                    return Some(name.clone());
                }
                if let Some((_, ty)) = locals.get(name) {
                    return self.class_of_type_id(*ty);
                }
                if let Some(value) = names.get(name) {
                    return self.class_of_type_id(self.module.values[*value].ty);
                }
                None
            }
            AstExprData::Paren(inner) => self.receiver_class(inner, names, locals),
            AstExprData::Cast { target_type, .. } => self.class_reference(target_type),
            AstExprData::MsgSend {
                receiver,
                is_class_method,
                selector,
                ..
            } => {
                let inner = self.receiver_class(receiver, names, locals)?;
                let resolved = self.resolve_method(&inner, selector, *is_class_method)?;
                match resolved.method.return_type.as_ref() {
                    Some(ty) => {
                        if ty.prim == TypePrim::Instancetype {
                            return Some(inner);
                        }
                        if let Some(name) = self.class_reference(ty) {
                            return Some(name);
                        }
                        if ty.prim == TypePrim::Id {
                            return self.root_class_name();
                        }
                        None
                    }
                    None => self.root_class_name(),
                }
            }
            _ => None,
        }
    }

    fn root_class_name(&self) -> Option<String> {
        let model = self.objects.as_ref()?;
        ["NPObject", "tuzo_root"]
            .into_iter()
            .find(|name| model.classes.contains_key(*name))
            .map(str::to_string)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn lower_msg_send(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        receiver: &AstExpr,
        selector: &str,
        args: &[AstExpr],
        is_class_method: bool,
        is_super: bool,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (tuir::Operand, usize)>,
        want_value: bool,
    ) -> Option<Option<tuir::Operand>> {
        if self.objects.is_none() {
            self.error(
                expr.line,
                expr.col,
                "message sends require a prepared object model",
            );
            return None;
        }
        if is_super {
            self.error(
                expr.line,
                expr.col,
                "`super` sends are outside the O1 slice",
            );
            return None;
        }
        if is_class_method {
            let Some(class) = self.receiver_class(receiver, names, locals) else {
                self.error(
                    expr.line,
                    expr.col,
                    "class message receiver is not a known class",
                );
                return None;
            };
            return self.lower_class_send(
                function_id, function, expr, &class, selector, args, names, locals, want_value,
            );
        }
        self.lower_instance_send(
            function_id, function, expr, receiver, selector, args, names, locals, want_value,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_class_send(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        class: &str,
        selector: &str,
        args: &[AstExpr],
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (tuir::Operand, usize)>,
        want_value: bool,
    ) -> Option<Option<tuir::Operand>> {
        let Some(resolved) = self.resolve_method(class, selector, true) else {
            self.error(
                expr.line,
                expr.col,
                format!("no visible class method `+{selector}` for `{class}`"),
            );
            return None;
        };
        let (params, result) = self.method_signature(&resolved, expr.line, expr.col)?;
        if result == 0 && want_value {
            self.error(
                expr.line,
                expr.col,
                "void message send cannot be used as a TUIR value",
            );
            return None;
        }
        let class_global = self.class_global(class, expr.line, expr.col)?;
        let npclass = self.npclass_struct_type()?;
        let self_type = self.pointer_type(npclass);
        let self_value =
            self.emit_global_address(function_id, function, class_global, self_type, expr)?;
        let mut operands = vec![self_value];
        let sel_value = self.sel_value(function_id, function, selector, expr)?;
        operands.push(sel_value);
        for (arg, expected) in args.iter().zip(params.iter().skip(2)) {
            let value = self.build_expr(function_id, function, arg, names, locals)?;
            operands.push(self.convert(function_id, function, value, *expected, arg)?);
        }
        let callee = self.method_function(&resolved)?;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let block = self.current_block;
        let result_value = (result != 0).then(|| {
            self.module.add_value(Value {
                ty: result,
                kind: ValueKind::Instruction {
                    function: function_id,
                    block,
                    index: function.blocks[block].instructions.len(),
                },
                origin: origin.clone(),
            })
        });
        function.blocks[block].instructions.push(Instruction::Call {
            result: result_value,
            function: callee,
            args: operands,
            origin,
        });
        Some(result_value.map(tuir::Operand::Value))
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_instance_send(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        receiver: &AstExpr,
        selector: &str,
        args: &[AstExpr],
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (tuir::Operand, usize)>,
        want_value: bool,
    ) -> Option<Option<tuir::Operand>> {
        let receive = self.build_expr(function_id, function, receiver, names, locals)?;
        let Some(class) = self.receiver_class(receiver, names, locals) else {
            self.error(
                expr.line,
                expr.col,
                "receiver static class is required to dispatch in the O1 slice",
            );
            return None;
        };
        let Some(resolved) = self.resolve_method(&class, selector, false) else {
            self.error(
                expr.line,
                expr.col,
                format!("no visible method `-{selector}` for `{class}`"),
            );
            return None;
        };
        let (params, result) = self.method_signature(&resolved, expr.line, expr.col)?;
        if result == 0 && want_value {
            self.error(
                expr.line,
                expr.col,
                "void message send cannot be used as a TUIR value",
            );
            return None;
        }
        if result != 0 && !matches!(
            self.module.types.get(result),
            Some(
                Type::I32
                    | Type::I8
                    | Type::Bool
                    | Type::Pointer(_)
                    | Type::CChar
                    | Type::CSChar
                    | Type::CUChar
                    | Type::CShort
                    | Type::CUShort
                    | Type::CInt
                    | Type::CUInt
                    | Type::CLong
                    | Type::CULong
                    | Type::CLongLong
                    | Type::CULongLong
                    | Type::CFloat
                    | Type::CDouble
                    | Type::CLongDouble
            )
        ) {
            self.error(
                expr.line,
                expr.col,
                "method result type is outside the O1 slice",
            );
            return None;
        }
        let recv = self.convert(function_id, function, receive, params[0], receiver)?;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let source_block = self.current_block;
        let slot = (result != 0)
            .then(|| self.emit_alloca(function_id, function, result, expr))
            .flatten();
        if result != 0 && slot.is_none() {
            return None;
        }
        let zero = if result != 0 {
            Some(self.zero_value(function_id, function, result, expr)?)
        } else {
            None
        };
        let recv_ty = self.module.operand_type(&recv)?;
        let null = self.emit_null_pointer(function_id, function, recv_ty, expr)?;
        let is_nil = self.compare(function_id, function, recv.clone(), null, false, expr)?;

        let call_block = function.blocks.len();
        function
            .blocks
            .push(self.new_block("msg.call", expr.line, expr.col));
        let nil_block = function.blocks.len();
        function
            .blocks
            .push(self.new_block("msg.nil", expr.line, expr.col));
        let merge_block = function.blocks.len();
        function
            .blocks
            .push(self.new_block("msg.end", expr.line, expr.col));
        function.blocks[source_block].terminator = Some(Terminator::Branch {
            condition: is_nil,
            then_block: nil_block,
            then_args: Vec::new(),
            else_block: call_block,
            else_args: Vec::new(),
        });
        function.blocks[source_block].terminator_origin = origin.clone();

        self.current_block = call_block;
        let sel_value = self.sel_value(function_id, function, selector, expr)?;
        let mut operands = vec![recv.clone(), sel_value];
        for (arg, expected) in args.iter().zip(params.iter().skip(2)) {
            let value = self.build_expr(function_id, function, arg, names, locals)?;
            operands.push(self.convert(function_id, function, value, *expected, arg)?);
        }
        let npclass = self.npclass_struct_type()?;
        let npclass_ptr = self.pointer_type(npclass);
        let isa_address =
            self.emit_field_address(function_id, function, recv, 0, npclass_ptr, expr)?;
        let isa = self.emit_load(function_id, function, isa_address, npclass_ptr, expr)?;
        let i8_ty = self.i8_type()?;
        let ptr_i8 = self.pointer_type(i8_ty);
        let vtable_address =
            self.emit_field_address(function_id, function, isa, 3, ptr_i8, expr)?;
        let vtable_raw = self.emit_load(
            function_id,
            function,
            vtable_address,
            ptr_i8,
            expr,
        )?;
        let vtable_ty = self.vtable_struct_type()?;
        let vtable_ptr = self.pointer_type(vtable_ty);
        let vtable =
            self.emit_ptr_cast(function_id, function, vtable_raw, vtable_ptr, expr)?;
        let slot_index = self
            .objects
            .as_ref()
            .and_then(|model| model.slot_of.get(&sanitize_selector(selector)).copied());
        let Some(slot_index) = slot_index else {
            self.error(
                expr.line,
                expr.col,
                format!("selector `{selector}` has no global slot"),
            );
            return None;
        };
        let placeholder = self.void_function_type();
        let callee_address = self.emit_field_address(
            function_id,
            function,
            vtable,
            3 + slot_index,
            placeholder,
            expr,
        )?;
        let callee_raw = self.emit_load(
            function_id,
            function,
            callee_address,
            placeholder,
            expr,
        )?;
        let callee_ty = self.function_type_id(&FunctionType {
            params: params.clone(),
            result,
            variadic: false,
        });
        let callee = self.emit_ptr_cast(function_id, function, callee_raw, callee_ty, expr)?;
        let call_result = self.emit_call_indirect(
            function_id,
            function,
            callee,
            operands,
            result,
            expr,
        )?;
        if let (Some(slot), Some(value)) = (slot.clone(), call_result.clone()) {
            self.emit_store(function_id, function, slot, value, expr);
        }
        let call_end = self.current_block;
        function.blocks[call_end].terminator = Some(Terminator::Jump {
            target: merge_block,
            args: Vec::new(),
        });
        function.blocks[call_end].terminator_origin = origin.clone();

        self.current_block = nil_block;
        if let (Some(slot), Some(zero)) = (slot.clone(), zero) {
            self.emit_store(function_id, function, slot, zero, expr);
        }
        function.blocks[self.current_block].terminator = Some(Terminator::Jump {
            target: merge_block,
            args: Vec::new(),
        });
        function.blocks[self.current_block].terminator_origin = origin.clone();

        self.current_block = merge_block;
        let value = match slot {
            Some(slot) => self.emit_load(function_id, function, slot, result, expr),
            None => None,
        };
        Some(value)
    }

    pub(crate) fn zero_value(
        &mut self,
        function_id: usize,
        function: &mut Function,
        ty: usize,
        expr: &AstExpr,
    ) -> Option<tuir::Operand> {
        match self.module.types.get(ty) {
            Some(Type::I32) => Some(tuir::Operand::I32(0)),
            Some(Type::Bool) => Some(tuir::Operand::Bool(false)),
            Some(Type::Pointer(_)) => self.emit_null_pointer(function_id, function, ty, expr),
            Some(value) if value.is_integer() => {
                let block = self.current_block;
                let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
                let result = self.module.add_value(Value {
                    ty,
                    kind: ValueKind::Instruction {
                        function: function_id,
                        block,
                        index: function.blocks[block].instructions.len(),
                    },
                    origin: origin.clone(),
                });
                function.blocks[block].instructions.push(Instruction::IntConvert {
                    result,
                    value: tuir::Operand::I32(0),
                    target: ty,
                    origin,
                });
                Some(tuir::Operand::Value(result))
            }
            Some(value) if value.is_float() => {
                let block = self.current_block;
                let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
                let result = self.module.add_value(Value {
                    ty,
                    kind: ValueKind::Instruction {
                        function: function_id,
                        block,
                        index: function.blocks[block].instructions.len(),
                    },
                    origin: origin.clone(),
                });
                function.blocks[block].instructions.push(Instruction::IntToFloat {
                    result,
                    value: tuir::Operand::I32(0),
                    target: ty,
                    origin,
                });
                Some(tuir::Operand::Value(result))
            }
            _ => {
                self.error(
                    expr.line,
                    expr.col,
                    "nil message result type is outside the O1 slice",
                );
                None
            }
        }
    }

    // ── ivars ──────────────────────────────────────────────────────────────

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build_ivar_address(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        ivar: &Option<String>,
        cls: &Option<String>,
        obj: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (tuir::Operand, usize)>,
    ) -> Option<(tuir::Operand, usize)> {
        let Some(ivar) = ivar.as_ref() else {
            self.error(expr.line, expr.col, "ivar access requires an ivar name");
            return None;
        };
        let class = match cls {
            Some(class) => class.clone(),
            None => match self.receiver_class(obj, names, locals) {
                Some(class) => class,
                None => {
                    self.error(
                        expr.line,
                        expr.col,
                        "ivar owner class is required in the O1 slice",
                    );
                    return None;
                }
            },
        };
        let base = self.build_expr(function_id, function, obj, names, locals)?;
        let struct_ty = self.class_struct_id(&class, expr.line, expr.col)?;
        let struct_ptr = self.pointer_type(struct_ty);
        let base = self.convert(function_id, function, base, struct_ptr, expr)?;
        let fields = match self.module.types.get(struct_ty) {
            Some(Type::Struct { fields, .. }) => fields.clone(),
            _ => return None,
        };
        let Some(index) = fields.iter().position(|field| field.name == *ivar) else {
            self.error(
                expr.line,
                expr.col,
                format!("class `{class}` has no ivar `{ivar}`"),
            );
            return None;
        };
        let field_ty = fields[index].ty;
        let address = self.emit_field_address(function_id, function, base, index, field_ty, expr)?;
        Some((address, field_ty))
    }

    // ── method bodies ──────────────────────────────────────────────────────

    pub(crate) fn build_method_bodies(&mut self, unit: &tuzo_ast::AstUnit) {
        self.build_method_bodies_in(&unit.decls);
    }

    fn build_method_bodies_in(&mut self, decls: &[AstDecl]) {
        for decl in decls {
            match &decl.data {
                AstDeclData::Class {
                    methods,
                    is_implementation,
                    is_category,
                    ..
                } => {
                    if *is_implementation && !*is_category {
                        if let Some(class) = decl.name.clone() {
                            let owned = self
                                .objects
                                .as_ref()
                                .is_some_and(|model| model.owned.contains(&class));
                            if owned {
                                for method in methods {
                                    self.build_method_decl(&class, method);
                                }
                            }
                        }
                    }
                }
                AstDeclData::Namespace(decls) => self.build_method_bodies_in(decls),
                _ => {}
            }
        }
    }

    fn build_method_decl(&mut self, class: &str, decl: &AstDecl) {
        let AstDeclData::Method {
            is_class_method,
            body: Some(body),
            ..
        } = &decl.data
        else {
            return;
        };
        if *is_class_method {
            return;
        }
        let Some(selector) = decl.name.clone() else {
            return;
        };
        let Some(resolved) = self.resolve_method(class, &selector, false) else {
            return;
        };
        let Some((params, result)) =
            self.method_signature(&resolved, decl.line, decl.col)
        else {
            return;
        };
        let symbol = Self::method_symbol_for(&resolved);
        let function_id = self
            .objects
            .as_ref()
            .and_then(|model| model.method_fns.get(&symbol).copied());
        let Some(function_id) = function_id else {
            return;
        };
        let mut parameter_values = Vec::with_capacity(params.len());
        for (index, ty) in params.iter().enumerate() {
            let value = self.module.add_value(Value {
                ty: *ty,
                kind: ValueKind::Parameter {
                    function: function_id,
                    index,
                },
                origin: Some(self.node_origin(decl.line, decl.col, decl.end_line, decl.end_col)),
            });
            parameter_values.push(value);
        }
        let mut names = HashMap::new();
        if let Some(self_value) = parameter_values.first() {
            names.insert("self".to_string(), *self_value);
        }
        if let Some(cmd) = parameter_values.get(1) {
            names.insert("_cmd".to_string(), *cmd);
        }
        for (offset, (_, name)) in resolved.method.params.iter().enumerate() {
            if let Some(name) = name {
                if let Some(value) = parameter_values.get(offset + 2) {
                    names.insert(name.clone(), *value);
                }
            }
        }
        let mut function = Function {
            external: None,
            linkage: tuir::Linkage::Weak,
            name: symbol,
            signature: FunctionType {
                params: params.clone(),
                result,
                variadic: false,
            },
            params: parameter_values,
            blocks: vec![tuir::Block {
                name: "entry".into(),
                params: Vec::new(),
                instructions: Vec::new(),
                terminator: None,
                origin: Some(self.node_origin(
                    body.line,
                    body.col,
                    body.end_line,
                    body.end_col,
                )),
                terminator_origin: None,
            }],
            origin: Some(self.node_origin(decl.line, decl.col, decl.end_line, decl.end_col)),
        };
        let mut locals = HashMap::new();
        self.current_block = 0;
        let previous_class = self.current_method_class.replace(class.to_string());
        let built = self.build_stmt(
            function_id,
            &mut function,
            0,
            body,
            &mut names,
            &mut locals,
        );
        self.current_method_class = previous_class;
        if !built {
            return;
        }
        if result == 0 && function.blocks[self.current_block].terminator.is_none() {
            function.blocks[self.current_block].terminator = Some(Terminator::Return(None));
            function.blocks[self.current_block].terminator_origin = Some(
                self.node_origin(body.line, body.col, body.end_line, body.end_col),
            );
        }
        if function
            .blocks
            .iter()
            .any(|block| block.terminator.is_none())
        {
            self.error(
                body.line,
                body.col,
                "method body has an unterminated TUIR block",
            );
            return;
        }
        self.module.functions[function_id] = function;
    }

    // ── metadata ───────────────────────────────────────────────────────────

    pub(crate) fn emit_object_metadata(&mut self) {
        let owned: Vec<String> = self
            .objects
            .as_ref()
            .map(|model| {
                model
                    .order
                    .iter()
                    .filter(|name| model.owned.contains(*name))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        for class in owned {
            self.emit_class_metadata(&class);
        }
    }

    fn emit_class_metadata(&mut self, class: &str) {
        let Some(info) = self
            .objects
            .as_ref()
            .and_then(|model| model.classes.get(class))
            .cloned()
        else {
            return;
        };
        let line = info.line;
        let col = info.col;
        let Some(class_global) = self.class_global(class, line, col) else {
            return;
        };
        let Some(vtable_global) = self.vtable_global(class, line, col) else {
            return;
        };
        let Some(npclass) = self.npclass_struct_type() else {
            return;
        };
        let origin = Some(self.origin(line, col));
        let name_global = self.c_string_global(&info.name, origin.clone());
        let field_count = match self.module.types.get(npclass) {
            Some(Type::Struct { fields, .. }) => fields.len(),
            _ => 0,
        };
        if field_count > 0 {
            let mut init = Vec::with_capacity(field_count);
            init.push(GlobalItem::Address(GlobalRef::Global(name_global)));
            match info.super_name.as_deref() {
                Some(super_name) => match self.class_global(super_name, line, col) {
                    Some(super_global) => init.push(GlobalItem::Address(GlobalRef::Global(super_global))),
                    None => return,
                },
                None => init.push(GlobalItem::Zero),
            }
            let size = self
                .objects
                .as_ref()
                .and_then(|model| model.class_structs.get(class).copied())
                .and_then(|struct_ty| self.struct_size(struct_ty))
                .unwrap_or(0);
            init.push(GlobalItem::I64(size as u64));
            init.push(GlobalItem::Address(GlobalRef::Global(vtable_global)));
            while init.len() < field_count {
                init.push(GlobalItem::Zero);
            }
            if let GlobalData::Symbol(symbol) = &mut self.module.globals[class_global].data {
                symbol.init = init;
            }
        }
        self.module.globals[class_global].origin = origin.clone();

        let slots = self
            .objects
            .as_ref()
            .map(|model| model.slots.clone())
            .unwrap_or_default();
        let mut slot_items = Vec::with_capacity(slots.len());
        for key in &slots {
            match self.resolve_method_key(class, key) {
                Some(resolved) => {
                    let owner_owned = self
                        .objects
                        .as_ref()
                        .is_some_and(|model| model.owned.contains(&resolved.owner));
                    if owner_owned && !resolved.method.has_body {
                        slot_items.push(GlobalItem::Zero);
                    } else {
                        match self.method_function(&resolved) {
                            Some(function) => {
                                slot_items.push(GlobalItem::Address(GlobalRef::Function(function)))
                            }
                            None => slot_items.push(GlobalItem::Zero),
                        }
                    }
                }
                None => slot_items.push(GlobalItem::Zero),
            }
        }
        if let GlobalData::Symbol(symbol) = &mut self.module.globals[vtable_global].data {
            symbol.init = vec![
                GlobalItem::I64(0),
                GlobalItem::I64(0),
                GlobalItem::Zero,
            ];
            symbol.init.extend(slot_items);
        }
        self.module.globals[vtable_global].origin = origin;
    }
}

fn collect_classes(
    decls: &[AstDecl],
    options: &ObjectOptions,
    builder: &mut Builder<'_>,
    classes: &mut HashMap<String, ClassInfo>,
    order: &mut Vec<String>,
) {
    for decl in decls {
        match &decl.data {
            AstDeclData::Class {
                super_name,
                methods,
                ivars,
                impl_vars,
                is_implementation,
                is_category,
                ..
            } => {
                let Some(name) = decl.name.clone() else {
                    continue;
                };
                if *is_category {
                    builder.errors.push(crate::BuildError {
                        file: builder.filename.clone(),
                        line: decl.line,
                        column: decl.col,
                        message: "categories are outside the O1 slice".into(),
                    });
                    continue;
                }
                if !impl_vars.is_empty() {
                    builder.errors.push(crate::BuildError {
                        file: builder.filename.clone(),
                        line: decl.line,
                        column: decl.col,
                        message: format!(
                            "ivars declared in `@implementation {name}` are outside the O1 slice"
                        ),
                    });
                    continue;
                }
                if *is_implementation && !options.owned_classes.contains(&name) {
                    builder.errors.push(crate::BuildError {
                        file: builder.filename.clone(),
                        line: decl.line,
                        column: decl.col,
                        message: format!(
                            "`@implementation {name}` is outside this TU's owner set; the O1 slice requires declaration-only Foundation (`#import <Foundation/Foundation.htu>`)"
                        ),
                    });
                    continue;
                }
                let entry = classes.entry(name.clone()).or_insert_with(|| ClassInfo {
                    name: name.clone(),
                    super_name: None,
                    ivars: Vec::new(),
                    methods: Vec::new(),
                    owned: false,
                    line: decl.line,
                    col: decl.col,
                });
                if entry.super_name.is_none() {
                    entry.super_name = super_name.clone();
                }
                if *is_implementation {
                    entry.owned = true;
                }
                for ivar in ivars {
                    if let AstDeclData::Ivar {
                        ivar_type, is_weak, ..
                    } = &ivar.data
                    {
                        let Some(ivar_name) = ivar.name.clone() else {
                            continue;
                        };
                        if *is_weak && options.owned_classes.contains(&name) {
                            builder.errors.push(crate::BuildError {
                                file: builder.filename.clone(),
                                line: ivar.line,
                                column: ivar.col,
                                message: "weak ivars require the ARC slice".into(),
                            });
                            continue;
                        }
                        let Some(ty) = ivar_type.as_deref().cloned() else {
                            builder.errors.push(crate::BuildError {
                                file: builder.filename.clone(),
                                line: ivar.line,
                                column: ivar.col,
                                message: format!("ivar `{ivar_name}` has no type"),
                            });
                            continue;
                        };
                        if !entry.ivars.iter().any(|known| known.name == ivar_name) {
                            entry.ivars.push(IvarInfo {
                                name: ivar_name,
                                ty,
                            });
                        }
                    }
                }
                for method in methods {
                    let AstDeclData::Method {
                        is_class_method,
                        return_type,
                        params,
                        has_variadic,
                        body,
                        throws,
                        async_marker,
                        ..
                    } = &method.data
                    else {
                        continue;
                    };
                    let Some(selector) = method.name.clone() else {
                        continue;
                    };
                    let owned_here = options.owned_classes.contains(&name);
                    if throws.is_some() && owned_here {
                        builder.errors.push(crate::BuildError {
                            file: builder.filename.clone(),
                            line: method.line,
                            column: method.col,
                            message: "throwing methods are outside the O1 slice".into(),
                        });
                        continue;
                    }
                    if *async_marker && owned_here {
                        builder.errors.push(crate::BuildError {
                            file: builder.filename.clone(),
                            line: method.line,
                            column: method.col,
                            message: "async methods are outside the O1 slice".into(),
                        });
                        continue;
                    }
                    let key = sanitize_selector(&selector);
                    let params = collect_method_params(params.as_deref());
                    if let Some(existing) = entry
                        .methods
                        .iter_mut()
                        .find(|known| known.is_class == *is_class_method && known.key == key)
                    {
                        if existing.selector != selector {
                            builder.errors.push(crate::BuildError {
                                file: builder.filename.clone(),
                                line: method.line,
                                column: method.col,
                                message: format!(
                                    "selectors `{}` and `{selector}` collide on slot key `{key}`",
                                    existing.selector
                                ),
                            });
                            continue;
                        }
                        if body.is_some() {
                            existing.has_body = true;
                            existing.return_type = return_type.as_deref().cloned();
                            existing.params = params;
                            existing.has_variadic = *has_variadic;
                            existing.line = method.line;
                            existing.col = method.col;
                            existing.end_line = method.end_line;
                            existing.end_col = method.end_col;
                        }
                        continue;
                    }
                    entry.methods.push(MethodInfo {
                        selector,
                        key,
                        is_class: *is_class_method,
                        return_type: return_type.as_deref().cloned(),
                        params,
                        has_variadic: *has_variadic,
                        has_body: body.is_some(),
                        line: method.line,
                        col: method.col,
                        end_line: method.end_line,
                        end_col: method.end_col,
                    });
                }
                if !order.contains(&name) {
                    order.push(name);
                }
            }
            AstDeclData::Namespace(decls) => {
                collect_classes(decls, options, builder, classes, order);
            }
            _ => {}
        }
    }
}

fn collect_method_params(param: Option<&CstParam>) -> Vec<(AstType, Option<String>)> {
    if let Some(single) = param {
        if single.next.is_none()
            && single.name.is_none()
            && single
                .par_type
                .as_ref()
                .is_some_and(|ty| ty.prim == TypePrim::Void && !ty.is_pointer && !ty.is_block)
        {
            return Vec::new();
        }
    }
    let mut result = Vec::new();
    let mut current = param;
    while let Some(param) = current {
        if let Some(ty) = &param.par_type {
            result.push((AstType::from_cst_type(ty), param.name.clone()));
        }
        current = param.next.as_deref();
    }
    result
}

fn depth_order(classes: &HashMap<String, ClassInfo>, order: Vec<String>) -> Vec<String> {
    let mut depth = order
        .iter()
        .map(|name| {
            let mut current = classes.get(name).and_then(|info| info.super_name.clone());
            let mut depth = 0usize;
            let mut guard = 0usize;
            while let Some(super_name) = current {
                let Some(info) = classes.get(&super_name) else {
                    break;
                };
                depth += 1;
                current = info.super_name.clone();
                guard += 1;
                if guard > classes.len() {
                    break;
                }
            }
            (name.clone(), depth)
        })
        .collect::<HashMap<_, _>>();
    let _ = &mut depth;
    let mut order = order;
    order.sort_by_key(|name| depth.get(name).copied().unwrap_or(0));
    order
}

fn build_slot_table(
    classes: &HashMap<String, ClassInfo>,
    order: &[String],
    options: &ObjectOptions,
) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for name in order {
        let Some(info) = classes.get(name) else {
            continue;
        };
        for method in &info.methods {
            if method.is_class {
                continue;
            }
            if !keys.contains(&method.key) {
                keys.push(method.key.clone());
            }
        }
    }
    match &options.slots {
        Some(manifest) => {
            let mut ordered = Vec::with_capacity(manifest.len() + keys.len());
            for key in manifest {
                if !ordered.contains(key) {
                    ordered.push(key.clone());
                }
            }
            for key in keys {
                if !ordered.contains(&key) {
                    ordered.push(key);
                }
            }
            ordered
        }
        None => {
            keys.sort();
            keys.sort_by_key(|key| !options.public_methods.contains(key));
            keys
        }
    }
}
