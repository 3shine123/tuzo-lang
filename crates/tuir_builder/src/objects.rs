//! O1 object-message slice: class model, static vtable dispatch and metadata.
//!
//! The model mirrors the C backend's semantics (docs/plans/tuir_spec.md §8.4):
//! instance sends lower to `isa -> NPClass.vtable -> slot -> call.indirect`
//! behind a nil guard, class sends lower to a direct call of the implementation
//! symbol with the receiver class object as `self`, and owned classes emit
//! strong `NPClass`/`tuzo_vtable` globals. Everything else is an explicit
//! capability error.

use std::collections::{HashMap, HashSet};

use ast::{
    AstDecl, AstDeclData, AstExpr, AstExprData, AstExprKind, AstStmt, AstStmtData, AstStmtKind,
    AstType,
};
use cst::{CstParam, TypePrim};
use tuir::{
    ExternGlobal, ExternalSymbol, Function, FunctionType, Global, GlobalData, GlobalItem,
    GlobalRef, GlobalSymbol, Instruction, Linkage, Operand, SourceOrigin, StructField, Terminator,
    Type, Value, ValueKind,
};

use crate::Builder;

struct MethodOperands {
    args: Vec<Operand>,
    cleanups: Vec<(Operand, SourceOrigin)>,
    failures: Vec<usize>,
}

pub(super) enum PropertyAssignmentUse<'a> {
    Value,
    Discard,
    OwnedLocal(usize),
    BorrowedArgument(&'a mut Vec<(Operand, SourceOrigin)>),
}

/// Same source span with no static type: used where an erased signature's
/// result must stay its declared type (a typed pointer would override it).
fn untyped(expr: &AstExpr) -> AstExpr {
    AstExpr {
        kind: AstExprKind::VarRef,
        data: AstExprData::VarRef {
            sym: None,
            name: String::new(),
        },
        expr_type: None,
        line: expr.line,
        col: expr.col,
        end_line: expr.end_line,
        end_col: expr.end_col,
    }
}

/// Inputs the CLI derives from the same pipeline data the C backend uses.
#[derive(Debug, Clone, Default)]
pub struct ObjectOptions {
    pub checked_eh: bool,
    pub uses_checked_eh_runtime: bool,
    pub local_arc: bool,
    pub emit_c: bool,
    pub freestanding: bool,
    pub data_model: Option<tuir::DataModel>,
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
    is_weak: bool,
}

#[derive(Debug, Clone)]
struct MethodInfo {
    selector: String,
    key: String,
    is_class: bool,
    return_type: Option<AstType>,
    params: Vec<(AstType, Option<String>)>,
    typed_variadic: Option<ast::AstTypedVariadicParam>,
    has_variadic: bool,
    async_or_throwing: bool,
    has_body: bool,
    category: bool,
    direct: bool,
    is_final: bool,
    imported_declaration: bool,
    line: usize,
    col: usize,
    end_line: usize,
    end_col: usize,
}

impl MethodInfo {
    fn has_local_final_body(&self) -> bool {
        self.is_final && self.has_body && !self.imported_declaration
    }
}

#[derive(Debug, Clone)]
struct ClassInfo {
    name: String,
    super_name: Option<String>,
    ivars: Vec<IvarInfo>,
    ivar_initializers: Vec<(String, AstExpr)>,
    methods: Vec<MethodInfo>,
    properties: Vec<(AstDecl, bool)>,
    synthesized_methods: Vec<(String, AstStmt)>,
    implemented_here: bool,
    arc_cleanup: bool,
    protocols: Vec<String>,
    has_category_impl: bool,
    imported_interface: bool,
    implementation_ivar: Option<(usize, usize)>,
    /// Declared in this TU's main file without an `@implementation`. Such a
    /// class has no owner elsewhere, so this TU emits weak metadata for it.
    local_declaration: bool,
    metadata_suppressed: bool,
    foundation: bool,
    line: usize,
    col: usize,
}

enum InstanceIntrospection<'a> {
    Class,
    RespondsToSelector(&'a str),
    ConformsToProtocol(&'a str),
}

/// A method resolved along a receiver's superclass chain.
#[derive(Debug, Clone)]
struct ResolvedMethod {
    owner: String,
    method: MethodInfo,
}

impl ObjectModel {
    pub(crate) fn has_class(&self, name: &str) -> bool {
        self.classes.contains_key(name)
    }

    fn has_implementation(&self, name: &str) -> bool {
        self.classes
            .get(name)
            .is_some_and(|info| info.implemented_here)
    }

    fn defines_metadata(&self, name: &str) -> bool {
        self.classes
            .get(name)
            .is_some_and(|info| info.implemented_here || info.local_declaration)
    }
}

pub(crate) struct ObjectModel {
    classes: HashMap<String, ClassInfo>,
    protocols: HashMap<String, AstDecl>,
    /// Class names in inheritance-depth order (parents before children).
    order: Vec<String>,
    pub(super) slots: Vec<String>,
    slot_of: HashMap<String, usize>,
    class_structs: HashMap<String, usize>,
    forward_classes: HashSet<String>,
    strong_ivars: HashSet<(usize, usize)>,
    weak_ivars: HashSet<(usize, usize)>,
    pub(super) npclass_struct: Option<usize>,
    sel_struct: Option<usize>,
    vtable_struct: Option<usize>,
    void_function: Option<usize>,
    class_globals: HashMap<String, usize>,
    protocol_globals: HashMap<String, usize>,
    vtable_globals: HashMap<String, usize>,
    method_fns: HashMap<String, usize>,
    owned: HashSet<String>,
    /// Main-file declaration-only classes that codegen actually referenced.
    /// Metadata is only emitted for these (plus their local ancestors).
    local_references: HashSet<String>,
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
        "{}CL_{}${}_{}$A_{}",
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

    pub(crate) fn prepare_objects(&mut self, unit: &ast::AstUnit, options: &ObjectOptions) {
        let mut classes: HashMap<String, ClassInfo> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        collect_classes(&unit.decls, options, self, &mut classes, &mut order, false);
        for name in &order {
            let info = &classes[name];
            if let Some((line, col)) = info.implementation_ivar {
                if info.imported_interface || options.emit_c {
                    self.error(line, col, format!(
                        "instance variables of `{name}` must be declared in its interface when using a shared layout or the TUIR C backend"
                    ));
                }
            }
        }
        if !options.emit_c && !classes.contains_key("tuzo_root") {
            if let Some(child) = order
                .iter()
                .map(|name| &classes[name])
                .find(|info| info.super_name.as_deref() == Some("tuzo_root"))
            {
                let root = ClassInfo {
                    name: "tuzo_root".into(),
                    super_name: None,
                    ivars: Vec::new(),
                    ivar_initializers: Vec::new(),
                    methods: Vec::new(),
                    properties: Vec::new(),
                    synthesized_methods: Vec::new(),
                    implemented_here: false,
                    arc_cleanup: false,
                    protocols: Vec::new(),
                    has_category_impl: false,
                    imported_interface: false,
                    implementation_ivar: None,
                    local_declaration: true,
                    metadata_suppressed: false,
                    foundation: false,
                    line: child.line,
                    col: child.col,
                };
                order.push(root.name.clone());
                classes.insert(root.name.clone(), root);
            }
        }
        let mut protocols = HashMap::new();
        if !options.emit_c {
            collect_protocols(&unit.decls, &mut protocols);
        }
        let mut public_methods = options.public_methods.clone();
        if !options.emit_c {
            for name in &order {
                synthesize_accessors(classes.get_mut(name).unwrap(), &mut public_methods);
            }
        }
        for name in &options.owned_classes {
            if !classes.contains_key(name) {
                let (message, chinese_message) = cst::i18n::owned_class_missing(name).into_parts();
                self.errors.push(crate::BuildError {
                    file: self.filename.clone(),
                    line: 0,
                    column: 0,
                    message,
                    chinese_message,
                });
            }
        }
        let direct_keys: HashSet<_> = classes
            .values()
            .flat_map(|info| &info.methods)
            .filter(|method| method.direct)
            .map(|method| method.key.as_str())
            .collect();
        for name in &order {
            let info = &classes[name];
            for method in &info.methods {
                if method.is_class || !direct_keys.contains(method.key.as_str()) {
                    continue;
                }
                if method.direct
                    && (method.imported_declaration || !info.implemented_here || !method.has_body)
                {
                    self.error(
                        method.line,
                        method.col,
                        "direct methods require a TU-local definition without a shared declaration",
                    );
                }
                let mut parent = info.super_name.as_deref();
                let mut visited = HashSet::new();
                while let Some(ancestor) = parent
                    .filter(|name| visited.insert(*name))
                    .and_then(|name| classes.get(name))
                {
                    if ancestor.methods.iter().any(|other| {
                        !other.is_class
                            && other.key == method.key
                            && (method.direct || other.direct)
                    }) {
                        self.error(
                            method.line,
                            method.col,
                            format!(
                                "direct method `-{}` conflicts with an inherited selector",
                                method.selector
                            ),
                        );
                        break;
                    }
                    parent = ancestor.super_name.as_deref();
                }
            }
        }
        for name in &order {
            for method in &classes[name].methods {
                if method.is_final && method.direct {
                    self.error(
                        method.line,
                        method.col,
                        "a final method cannot also be direct",
                    );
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
                        self.error(
                            method.line,
                            method.col,
                            format!(
                                "selectors `{previous}` and `{}` collide on slot key `{}`",
                                method.selector, method.key
                            ),
                        );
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
        let mut protocol_keys = HashSet::new();
        for protocol in protocols.values() {
            let AstDeclData::Protocol { methods, .. } = &protocol.data else {
                continue;
            };
            let (file, _) = self.source_map.locate(protocol.line);
            let shared = protocol
                .attributes
                .iter()
                .any(|attr| attr == "__tuzo_export")
                || (!file.is_empty()
                    && file != self.filename
                    && !file.ends_with(&self.filename)
                    && !self.filename.ends_with(&file));
            for method in methods {
                if !matches!(
                    &method.data,
                    AstDeclData::Method {
                        is_class_method: false,
                        ..
                    }
                ) {
                    continue;
                }
                let Some(selector) = &method.name else {
                    continue;
                };
                let key = sanitize_selector(selector);
                if let Some(previous) = key_selectors.insert(key.clone(), selector.clone()) {
                    if previous != *selector {
                        self.error(
                            method.line,
                            method.col,
                            format!(
                            "selectors `{previous}` and `{selector}` collide on slot key `{key}`"
                        ),
                        );
                    }
                }
                if shared {
                    public_methods.insert(key.clone());
                }
                protocol_keys.insert(key);
            }
        }
        let slots = build_slot_table(
            &classes,
            &order,
            options.slots.as_deref(),
            &public_methods,
            protocol_keys,
        );

        let mut forward_classes = HashSet::new();
        if !options.emit_c {
            collect_forward_classes(&unit.decls, &mut forward_classes);
            forward_classes.retain(|name| !classes.contains_key(name));
        }
        self.objects = Some(ObjectModel {
            classes,
            forward_classes,
            protocols,
            order,
            slots,
            slot_of: HashMap::new(),
            class_structs: HashMap::new(),
            npclass_struct: None,
            sel_struct: None,
            vtable_struct: None,
            void_function: None,
            class_globals: HashMap::new(),
            protocol_globals: HashMap::new(),
            vtable_globals: HashMap::new(),
            method_fns: HashMap::new(),
            strong_ivars: HashSet::new(),
            weak_ivars: HashSet::new(),
            owned: options.owned_classes.clone(),
            local_references: HashSet::new(),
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
            self.declare_local_methods();
        }
    }

    fn declare_local_methods(&mut self) {
        let classes: Vec<String> = self
            .objects
            .as_ref()
            .map(|model| model.order.clone())
            .unwrap_or_default();
        for name in classes {
            let methods: Vec<MethodInfo> = self
                .objects
                .as_ref()
                .and_then(|model| model.classes.get(&name))
                .map(|info| info.methods.clone())
                .unwrap_or_default();
            for method in methods {
                if !method.has_body {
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
        // Match the imported runtime.h typedef so both spellings intern to one type.
        let char_ty = self.intern_type(Type::CChar);
        let name_ty = self.pointer_type(char_ty);
        let hash_ty = self.intern_type(Type::CUInt);
        let id = self.intern_type(Type::Struct {
            name: "tuzo_SEL".into(),
            is_union: false,
            packed: false,
            align: None,
            fields: vec![
                StructField {
                    name: "name".into(),
                    ty: name_ty,
                    bit_width: None,
                    align: None,
                },
                StructField {
                    name: "hash".into(),
                    ty: hash_ty,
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
            result_ownership: tuir::ResultOwnership::Unspecified,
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
        if ty
            .subtype
            .as_deref()
            .is_some_and(|sub| sub.is_pointer || sub.is_array)
        {
            return None;
        }
        if let Some(name) = ty.class_ref.as_ref().filter(|name| name.contains("$G")) {
            return model.classes.contains_key(name).then(|| name.clone());
        }
        let mut candidate = None;
        if let Some(sub) = ty.subtype.as_deref() {
            if !sub.is_struct {
                candidate = sub.name.clone().or_else(|| sub.class_ref.clone());
            }
        }
        let candidate = candidate.or_else(|| ty.class_ref.clone())?;
        (model.classes.contains_key(&candidate) || model.forward_classes.contains(&candidate))
            .then_some(candidate)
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

    pub(crate) fn common_instance_class(&self, left: usize, right: usize) -> Option<String> {
        let left = self.class_of_type_id(left)?;
        let right = self.class_of_type_id(right)?;
        let classes = &self.objects.as_ref()?.classes;
        let ancestors = |name| {
            std::iter::successors(Some(name), |name| classes.get(*name)?.super_name.as_deref())
                .take(classes.len() + 1)
        };
        // Clang ASTContext.cpp, areCommonBaseCompatible: join at the nearest shared base.
        let left_bases: HashSet<_> = ancestors(left.as_str()).collect();
        ancestors(right.as_str())
            .find(|name| left_bases.contains(name))
            .map(str::to_owned)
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
        if let Some(model) = &self.objects {
            if model.forward_classes.contains(name) && !model.class_structs.contains_key(name) {
                let id = self.intern_type(Type::Opaque(format!("class {name}")));
                self.objects.as_mut()?.class_structs.insert(name.into(), id);
            }
        }
        let struct_ty = self.class_struct_id(name, line, col)?;
        Some(self.pointer_type(struct_ty))
    }

    pub(super) fn class_struct_id(&mut self, name: &str, line: usize, col: usize) -> Option<usize> {
        if let Some(id) = self
            .objects
            .as_ref()
            .and_then(|m| m.class_structs.get(name))
        {
            return Some(*id);
        }
        let info = self
            .objects
            .as_ref()
            .and_then(|model| model.classes.get(name))
            .cloned();
        let Some(info) = info else {
            self.error(line, col, cst::i18n::tuir_unknown_class(name));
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
        let mut strong_fields = Vec::new();
        let mut weak_fields = Vec::new();
        if !self.emit_c || info.implemented_here || !info.foundation {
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
            // Clang RecordLayoutBuilder.cpp, LayoutFields: preserve declared field order.
            for owner in chain.iter().rev().chain(std::iter::once(&info)) {
                if self.emit_c && owner.foundation && !owner.implemented_here {
                    if !owner.ivars.is_empty() {
                        self.error(
                            line,
                            col,
                            format!(
                                "class `{name}` inherits non-owned ivars from `{}`",
                                owner.name
                            ),
                        );
                        return None;
                    }
                    continue;
                }
                for ivar in &owner.ivars {
                    let index = fields.len();
                    if !self.push_class_ivar(&mut fields, ivar, &owner.name, name, line, col) {
                        return None;
                    }
                    if ivar.is_weak {
                        if self.class_of_type_id(fields[index].ty).is_none() {
                            self.error(
                                line,
                                col,
                                format!("weak ivar `{}` requires an object pointer", ivar.name),
                            );
                            return None;
                        }
                        weak_fields.push((id, index));
                    } else if self.class_of_type_id(fields[index].ty).is_some() {
                        strong_fields.push((id, index));
                    }
                }
            }
        }
        self.objects.as_mut()?.strong_ivars.extend(strong_fields);
        self.objects.as_mut()?.weak_ivars.extend(weak_fields);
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
        let Some(ty) = self.field_type_id(&ivar.ty, line, col, false) else {
            return false;
        };
        let mut element = ty;
        while let Type::Array { element: inner, .. } = self.module.types[element] {
            element = inner;
        }
        // Clang RecordLayoutBuilder.cpp, LayoutField: a complete record field uses its type layout.
        let record_supported = !self.emit_c
            && matches!(self.module.types[element], Type::Struct { .. })
            && !self.module.contains_flexible_array(element);
        let scalar_supported = matches!(
            self.module.types[element],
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
        );
        let block_supported = !self.emit_c && matches!(self.module.types[element], Type::Block(_));
        if !record_supported && !scalar_supported && !block_supported {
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

    pub(crate) fn is_strong_ivar_address(&self, function: &Function, address: &Operand) -> bool {
        if !self.local_arc {
            return false;
        }
        self.objects.as_ref().is_some_and(|model| {
            self.ivar_layout_field(function, address)
                .is_some_and(|field| model.strong_ivars.contains(&field))
        })
    }

    pub(super) fn reject_arc_cleanup_release(
        &mut self,
        function: &Function,
        value: &AstExpr,
        call: &AstExpr,
    ) -> bool {
        fn unwrapped(mut expr: &AstExpr) -> &AstExpr {
            while let AstExprData::Paren(inner) | AstExprData::Cast { expr: inner, .. } = &expr.data {
                expr = inner;
            }
            expr
        }

        let (name, receiver) = match &unwrapped(value).data {
            AstExprData::IvarRef { ivar: Some(name), obj, .. } => (name, obj),
            AstExprData::PropRef { name, obj, is_arrow: true, .. } => (name, obj),
            _ => return false,
        };
        if unwrapped(receiver).kind != AstExprKind::Self_ {
            return false;
        }
        let Some(model) = &self.objects else { return false };
        let Some(class) = model.classes.values().find(|class| {
            class.arc_cleanup && function.name == method_symbol(&class.name, "dealloc", false)
        }) else { return false };
        if !class.ivars.iter().any(|ivar| &ivar.name == name) {
            return false;
        }
        let Some(&layout) = model.class_structs.get(&class.name) else { return false };
        let Type::Struct { fields, .. } = &self.module.types[layout] else { return false };
        if !fields.iter().position(|field| &field.name == name)
            .is_some_and(|index| model.strong_ivars.contains(&(layout, index)))
        {
            return false;
        }
        self.error(call.line, call.col, format!(
            "cannot manually release strong ivar `{name}` in [[tuzo::arc_cleanup]] dealloc; assign nil to release it early"
        ));
        true
    }

    pub(crate) fn is_weak_ivar_address(&self, function: &Function, address: &Operand) -> bool {
        self.objects.as_ref().is_some_and(|model| {
            self.ivar_layout_field(function, address)
                .is_some_and(|field| model.weak_ivars.contains(&field))
        })
    }

    pub(crate) fn is_block_ivar_address<'a>(
        &self,
        function: &'a Function,
        mut address: &'a Operand,
    ) -> bool {
        while let Operand::Value(value) = address {
            let ValueKind::Instruction { block, index, .. } = self.module.values[*value].kind
            else {
                break;
            };
            match &function.blocks[block].instructions[index] {
                Instruction::ArrayDecay { address: base, .. }
                | Instruction::PtrOffset { base, .. } => {
                    address = base;
                }
                Instruction::FieldAddress { .. } => {
                    return self.ivar_layout_field(function, address).is_some_and(
                        |(layout, field)| {
                            let Type::Struct { name, fields, .. } = &self.module.types[layout]
                            else {
                                return false;
                            };
                            name.starts_with("@class ")
                                && self.block_field_type(fields[field].ty).is_some()
                        },
                    );
                }
                _ => break,
            }
        }
        false
    }

    fn block_field_type(&self, mut ty: usize) -> Option<(usize, u64)> {
        let mut count = 1u64;
        while let Type::Array { element, length } = self.module.types[ty] {
            count = count.checked_mul(length)?;
            ty = element;
        }
        matches!(self.module.types[ty], Type::Block(_)).then_some((ty, count))
    }

    pub(crate) fn release_block(
        &mut self,
        function_id: usize,
        function: &mut Function,
        value: Operand,
        expr: &AstExpr,
    ) -> Option<()> {
        // Darwin Block.h declares _Block_release with a const void * argument.
        let pointer = self.pointer_type(0);
        let release = self.declare_external_call("_Block_release", vec![pointer], 0);
        let value = self.emit_ptr_cast(function_id, function, value, pointer, expr)?;
        let origin = self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col);
        self.emit_call(function_id, function, release, vec![value], origin);
        Some(())
    }

    fn ivar_layout_field(&self, function: &Function, address: &Operand) -> Option<(usize, usize)> {
        let Operand::Value(value) = address else {
            return None;
        };
        let ValueKind::Instruction { block, index, .. } = self.module.values[*value].kind else {
            return None;
        };
        let Some(Instruction::FieldAddress { base, field, .. }) = function
            .blocks
            .get(block)
            .and_then(|block| block.instructions.get(index))
        else {
            return None;
        };
        let Some(Type::Pointer(layout)) = self
            .module
            .operand_type(base)
            .and_then(|ty| self.module.types.get(ty))
        else {
            return None;
        };
        Some((*layout, *field))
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
            Type::Pointer(_) | Type::Function(_) | Type::Block(_) => Some((8, 8)),
            Type::Array { element, length } => {
                let (size, align) = self.type_layout(*element)?;
                Some((size.checked_mul(usize::try_from(*length).ok()?)?, align))
            }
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
                .find(|method| !method.is_class && !method.direct && method.key == key)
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

    fn receiver_source_type<'a>(
        &'a self,
        receiver: &'a AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<&'a AstType> {
        let inner = crate::without_parens(receiver);
        match &inner.data {
            AstExprData::Cast { target_type, .. } => {
                inner.expr_type.as_deref().or(Some(target_type))
            }
            AstExprData::VarRef { name, .. } if !locals.contains_key(name) => self
                .block_context
                .as_ref()
                .and_then(|context| context.param_types.get(names.get(name)?)),
            _ => None,
        }
        .or(receiver.expr_type.as_deref())
        .or(inner.expr_type.as_deref())
    }

    fn protocol_method(
        &self,
        receiver: &AstExpr,
        selector: &str,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<AstDecl> {
        let model = self.objects.as_ref()?;
        let ty = self.receiver_source_type(receiver, names, locals)?;
        let mut pending: Vec<&str> = ty.protocol_refs.iter().rev().map(String::as_str).collect();
        pending.extend(ty.protocol_ref.as_deref());
        let mut visited = HashSet::new();
        while let Some(name) = pending.pop() {
            if !visited.insert(name) {
                continue;
            }
            let Some(AstDeclData::Protocol {
                methods, parents, ..
            }) = model.protocols.get(name).map(|decl| &decl.data)
            else {
                continue;
            };
            if let Some(method) = methods.iter().find(|method| {
                method.name.as_deref() == Some(selector)
                    && matches!(
                        &method.data,
                        AstDeclData::Method {
                            is_class_method: false,
                            ..
                        }
                    )
            }) {
                return Some(method.clone());
            }
            pending.extend(parents.iter().rev().map(String::as_str));
        }
        None
    }

    fn protocol_signature(&mut self, decl: &AstDecl, expr: &AstExpr) -> Option<FunctionType> {
        let AstDeclData::Method {
            return_type,
            params,
            has_variadic,
            typed_variadic,
            throws,
            async_marker,
            ..
        } = &decl.data
        else {
            unreachable!();
        };
        if *has_variadic || *async_marker || throws.is_some() || typed_variadic.is_some() {
            self.error(
                expr.line,
                expr.col,
                "variadic, typed-tail, async and throwing protocol sends are not yet supported by TUIR",
            );
            return None;
        }
        let (line, col) = (expr.line, expr.col);
        let mut lowered = vec![
            self.object_pointer_type(line, col)?,
            self.sel_struct_type()?,
        ];
        for (ty, _) in collect_method_params(params.as_deref(), None) {
            lowered.push(self.type_id(Some(&ty), line, col)?);
        }
        let result = match return_type.as_deref() {
            Some(ty) => self.type_id(Some(ty), line, col)?,
            None => self.object_pointer_type(line, col)?,
        };
        Some(FunctionType {
            params: lowered,
            result,
            result_ownership: tuir::ResultOwnership::Unspecified,
            variadic: false,
        })
    }

    fn erased_instance_methods<'a>(
        &'a self,
        selector: &'a str,
    ) -> impl Iterator<Item = (&'a str, &'a MethodInfo)> {
        self.objects
            .iter()
            .flat_map(|model| model.classes.values())
            .flat_map(move |class| {
                class.methods.iter().filter_map(move |method| {
                    (!method.is_class && !method.direct && method.selector == selector)
                        .then_some((class.name.as_str(), method))
                })
            })
    }

    pub(crate) fn erased_instance_signature(
        &mut self,
        selector: &str,
        expr: &AstExpr,
    ) -> Option<FunctionType> {
        let mut candidates: Vec<_> = self
            .erased_instance_methods(selector)
            .map(|(owner, method)| ResolvedMethod {
                owner: owner.to_string(),
                method: method.clone(),
            })
            .collect();
        candidates.sort_by(|left, right| left.owner.cmp(&right.owner));
        let receiver = self.object_pointer_type(expr.line, expr.col)?;
        let mut signature = None;
        for candidate in candidates {
            let mut current = self.method_signature(&candidate, expr.line, expr.col)?;
            current.params[0] = receiver;
            if signature.as_ref().is_some_and(|previous: &FunctionType| {
                previous.params != current.params
                    || previous.variadic != current.variadic
                    || (previous.result != current.result
                        && !matches!(
                            (
                                &self.module.types[previous.result],
                                &self.module.types[current.result]
                            ),
                            (Type::Pointer(_), Type::Pointer(_))
                        ))
            }) {
                self.error(
                    expr.line,
                    expr.col,
                    format!("conflicting declarations of `-{selector}` for an `id` receiver"),
                );
                return None;
            }
            signature = Some(current);
        }
        let Some(mut signature) = signature else {
            self.error(
                expr.line,
                expr.col,
                format!("no visible instance slot `-{selector}` for an `id` receiver"),
            );
            return None;
        };
        if let Some(ty) = expr.expr_type.as_deref() {
            let result = self.type_id(Some(ty), expr.line, expr.col)?;
            if matches!(self.module.types[signature.result], Type::Pointer(_))
                && matches!(self.module.types[result], Type::Pointer(_))
            {
                signature.result = result;
            }
        }
        Some(signature)
    }

    fn method_signature(
        &mut self,
        resolved: &ResolvedMethod,
        line: usize,
        col: usize,
    ) -> Option<FunctionType> {
        let method = &resolved.method;
        let self_ty = if method.is_class {
            let npclass = self.npclass_struct_type()?;
            self.pointer_type(npclass)
        } else {
            self.class_pointer_type_id(&resolved.owner, line, col)?
        };
        let sel_ty = self.sel_struct_type()?;
        let mut params = vec![self_ty, sel_ty];
        for (ty, name) in &method.params {
            if method
                .typed_variadic
                .as_ref()
                .is_some_and(|tail| name.as_deref() == Some(tail.name.as_str()))
            {
                continue;
            }
            params.push(self.type_id(Some(ty), line, col)?);
        }
        if method.has_variadic && method.typed_variadic.is_some() {
            self.error(line, col, "typed method tails cannot be combined with C variadic parameters");
            return None;
        }
        if let Some(tail) = &method.typed_variadic {
            if tail.par_type.is_array || tail.par_type.is_pointer {
                self.error(line, col, "TUIR typed method tails currently require a scalar element type");
                return None;
            }
            let element = self.type_id(Some(&tail.par_type), line, col)?;
            params.push(self.pointer_type(element));
            params.push(self.intern_type(Type::CULong));
        }
        let result = match &method.return_type {
            Some(ty) => self.type_id(Some(ty), line, col)?,
            None => self.object_pointer_type(line, col)?,
        };
        Some(FunctionType {
            params,
            result,
            result_ownership: tuir::ResultOwnership::Unspecified,
            variadic: method.has_variadic,
        })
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
        let signature =
            self.method_signature(resolved, resolved.method.line, resolved.method.col)?;
        let owner_owned = self
            .objects
            .as_ref()
            .is_some_and(|model| model.has_implementation(&resolved.owner));
        if resolved.method.has_body {
            let kind = if resolved.method.is_class { '+' } else { '-' };
            self.module.debug_names.insert(
                self.module.functions.len(),
                format!("{kind}[{} {}]", resolved.owner, resolved.method.selector),
            );
            self.module.functions.push(Function {
                external: None,
                linkage: if resolved.method.direct || resolved.method.has_local_final_body() {
                    Linkage::Internal
                } else {
                    Linkage::Weak
                },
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
        } else if owner_owned && !resolved.method.category {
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

    fn protocol_name(&self, name: &str) -> Option<String> {
        let model = self.objects.as_ref()?;
        if model.protocols.contains_key(name) {
            return Some(name.to_string());
        }
        let short = name.rsplit("::").next()?;
        model
            .protocols
            .contains_key(short)
            .then(|| short.to_string())
    }

    // runtime.h's NPProtocol ABI, shared with the generated-C metadata tables.
    fn protocol_global(&mut self, name: &str, expr: &AstExpr) -> Option<usize> {
        let Some(name) = self.protocol_name(name) else {
            self.error(expr.line, expr.col, format!("unknown protocol `{name}`"));
            return None;
        };
        if let Some(&id) = self.objects.as_ref()?.protocol_globals.get(&name) {
            return Some(id);
        }
        let decl = self.objects.as_ref()?.protocols.get(&name)?.clone();
        let AstDeclData::Protocol {
            parents,
            required_methods,
            optional_methods,
            ..
        } = decl.data
        else {
            return None;
        };
        let pointer = self.pointer_type(0);
        let fields = [
            ("name", pointer),
            ("parents", pointer),
            ("parent_count", 1),
            ("required_methods", pointer),
            ("required_count", 1),
            ("optional_methods", pointer),
            ("optional_count", 1),
        ]
        .into_iter()
        .map(|(name, ty)| StructField {
            name: name.into(),
            ty,
            bit_width: None,
            align: None,
        })
        .collect();
        let ty = self.intern_type(Type::Struct {
            name: "NPProtocol".into(),
            is_union: false,
            packed: false,
            align: None,
            fields,
        });
        let origin = Some(self.origin(decl.line, decl.col));
        let id = self.module.globals.len();
        self.module.globals.push(Global {
            data: GlobalData::Symbol(GlobalSymbol {
                name: format!("TUZO_PROTO_$_{}", name_flat(&name)),
                ty,
                linkage: Linkage::Weak,
                thread_local: false,
                align: None,
                init: vec![GlobalItem::Zero; 7],
            }),
            origin: origin.clone(),
        });
        // Cache before walking parents so references share the same static object.
        self.objects
            .as_mut()?
            .protocol_globals
            .insert(name.clone(), id);
        let text = self.c_string_global(&name, origin.clone());
        let mut parent_items = Vec::new();
        for parent in parents {
            // Class parents carry methods through the class vtable, as in codegen.
            if self.protocol_name(&parent).is_some() {
                let parent = self.protocol_global(&parent, expr)?;
                parent_items.push(GlobalItem::Address(GlobalRef::Global(parent)));
            }
        }
        let parent_count = parent_items.len();
        let parents = self.protocol_array(
            format!("__tuzo_protocol_parents.{name}"),
            pointer,
            parent_items,
            origin.clone(),
        );
        let required =
            self.protocol_methods(&name, "required", &required_methods, origin.clone())?;
        let optional = self.protocol_methods(&name, "optional", &optional_methods, origin)?;
        if let GlobalData::Symbol(symbol) = &mut self.module.globals[id].data {
            symbol.init = vec![
                GlobalItem::Address(GlobalRef::Global(text)),
                parents,
                GlobalItem::I32(parent_count as i32),
                required,
                GlobalItem::I32(required_methods.len() as i32),
                optional,
                GlobalItem::I32(optional_methods.len() as i32),
            ];
        }
        Some(id)
    }

    fn protocol_array(
        &mut self,
        name: String,
        element: usize,
        items: Vec<GlobalItem>,
        origin: Option<SourceOrigin>,
    ) -> GlobalItem {
        if items.is_empty() {
            return GlobalItem::Zero;
        }
        let ty = self.intern_type(Type::Array {
            element,
            length: items.len() as u64,
        });
        let id = self.module.globals.len();
        self.module.globals.push(Global {
            data: GlobalData::Symbol(GlobalSymbol {
                name,
                ty,
                linkage: Linkage::Internal,
                thread_local: false,
                align: None,
                init: items,
            }),
            origin,
        });
        GlobalItem::Address(GlobalRef::Global(id))
    }

    fn protocol_methods(
        &mut self,
        name: &str,
        kind: &str,
        methods: &[String],
        origin: Option<SourceOrigin>,
    ) -> Option<GlobalItem> {
        if methods.is_empty() {
            return Some(GlobalItem::Zero);
        }
        let pointer = self.pointer_type(0);
        let ty = self.intern_type(Type::Struct {
            name: "NPProtocolMethod".into(),
            is_union: false,
            packed: false,
            align: None,
            fields: ["name", "encoding"]
                .into_iter()
                .map(|name| StructField {
                    name: name.into(),
                    ty: pointer,
                    bit_width: None,
                    align: None,
                })
                .collect(),
        });
        let encoding = self.c_string_global("", origin.clone());
        let mut items = Vec::new();
        for method in methods {
            let text = self.c_string_global(&method.replace(':', ""), origin.clone());
            items.push(GlobalItem::Aggregate(vec![
                GlobalItem::Address(GlobalRef::Global(text)),
                GlobalItem::Address(GlobalRef::Global(encoding)),
            ]));
        }
        Some(self.protocol_array(format!("__tuzo_protocol_{kind}.{name}"), ty, items, origin))
    }

    fn class_protocols(&mut self, info: &ClassInfo) -> Option<(GlobalItem, usize)> {
        self.protocols_for_class(info, format!("TUZO_PROTOS_$_{}", name_flat(&info.name)))
    }

    fn protocols_for_class(
        &mut self,
        info: &ClassInfo,
        symbol: String,
    ) -> Option<(GlobalItem, usize)> {
        let expr = AstExpr {
            kind: AstExprKind::Selector,
            data: AstExprData::Selector(String::new()),
            expr_type: None,
            line: info.line,
            col: info.col,
            end_line: info.line,
            end_col: info.col,
        };
        let mut items = Vec::new();
        for name in &info.protocols {
            // Generic parameters can share the AST's protocol-name list.
            if self.protocol_name(name).is_some() {
                let id = self.protocol_global(name, &expr)?;
                let item = GlobalItem::Address(GlobalRef::Global(id));
                if !items.contains(&item) {
                    items.push(item);
                }
            }
        }
        let count = items.len();
        let pointer = self.pointer_type(0);
        let origin = Some(self.synthetic_origin(info.line, info.col));
        let table = self.protocol_array(symbol, pointer, items, origin);
        Some((table, count))
    }

    // Clang CGObjCGNU.cpp GenerateCategory associates conformance with the category TU; Tuzo uses a runtime constructor instead of ObjC metadata.
    fn emit_category_protocol_registration(&mut self, info: &ClassInfo) {
        if !info.has_category_impl
            || self
                .objects
                .as_ref()
                .is_some_and(|model| model.owned.contains(&info.name))
        {
            return;
        }
        let line = info.line;
        let col = info.col;
        let Some((protocols, count)) = self.protocols_for_class(
            info,
            format!("__tuzo_category_protocols.{}", name_flat(&info.name)),
        ) else {
            return;
        };
        if count == 0 {
            return;
        }
        let Some(class_global) = self.class_global(&info.name, line, col) else {
            return;
        };
        let Some(npclass) = self.npclass_struct_type() else {
            return;
        };
        let protocols_global = match protocols {
            GlobalItem::Address(GlobalRef::Global(id)) => id,
            _ => return,
        };
        let npclass_pointer = self.pointer_type(npclass);
        let GlobalData::Symbol(table) = &self.module.globals[protocols_global].data else {
            unreachable!("protocol table must be a symbol");
        };
        let table_ty = table.ty;
        let Type::Array { element, .. } = self.module.types[table_ty] else {
            unreachable!("protocol table must be an array");
        };
        let table_pointer = self.pointer_type(table_ty);
        let protocols_pointer = self.pointer_type(element);
        let register = self.declare_external_call(
            "tuzo_register_category_protocols",
            vec![npclass_pointer, protocols_pointer, 1],
            0,
        );
        let id = self.module.functions.len();
        let origin = self.synthetic_origin(line, col);
        let expr_origin = Some(origin.clone());
        let mut function = Function {
            external: None,
            linkage: Linkage::Internal,
            name: format!(
                "__tuzo_register_category_protocols.{}",
                name_flat(&info.name)
            ),
            signature: FunctionType {
                params: Vec::new(),
                result: 0,
                result_ownership: tuir::ResultOwnership::Unspecified,
                variadic: false,
            },
            params: Vec::new(),
            blocks: vec![tuir::Block {
                name: "entry".into(),
                params: Vec::new(),
                instructions: Vec::new(),
                terminator: Some(Terminator::Return(None)),
                origin: expr_origin.clone(),
                terminator_origin: expr_origin.clone(),
            }],
            origin: expr_origin.clone(),
        };
        let class_address = self.module.add_value(Value {
            ty: npclass_pointer,
            kind: ValueKind::Instruction {
                function: id,
                block: 0,
                index: 0,
            },
            origin: expr_origin.clone(),
        });
        function.blocks[0]
            .instructions
            .push(Instruction::GlobalAddress {
                result: class_address,
                global: class_global,
                origin: expr_origin.clone(),
            });
        let table_address = self.module.add_value(Value {
            ty: table_pointer,
            kind: ValueKind::Instruction {
                function: id,
                block: 0,
                index: 1,
            },
            origin: expr_origin.clone(),
        });
        function.blocks[0]
            .instructions
            .push(Instruction::GlobalAddress {
                result: table_address,
                global: protocols_global,
                origin: expr_origin.clone(),
            });
        let protocol_address = self.module.add_value(Value {
            ty: protocols_pointer,
            kind: ValueKind::Instruction {
                function: id,
                block: 0,
                index: 2,
            },
            origin: expr_origin.clone(),
        });
        function.blocks[0].instructions.push(Instruction::PtrCast {
            result: protocol_address,
            value: Operand::Value(table_address),
            target: protocols_pointer,
            origin: expr_origin.clone(),
        });
        function.blocks[0].instructions.push(Instruction::Call {
            result: None,
            function: register,
            args: vec![
                Operand::Value(class_address),
                Operand::Value(protocol_address),
                Operand::I32(count as i32),
            ],
            origin: expr_origin,
        });
        self.module.functions.push(function);
        self.module.constructors.push((id, 65535));
    }

    pub(crate) fn checked_class_address(
        &mut self,
        function_id: usize,
        function: &mut Function,
        symbol: &str,
        expr: &AstExpr,
    ) -> Option<Operand> {
        let class = self.objects.as_ref().and_then(|model| {
            model
                .classes
                .keys()
                .find(|class| class_meta_symbol(class) == symbol)
                .cloned()
        });
        let Some(class) = class else {
            self.error(
                expr.line,
                expr.col,
                format!("unknown catch class metadata `{symbol}`"),
            );
            return None;
        };
        let global = self.class_global(&class, expr.line, expr.col)?;
        let npclass = self.npclass_struct_type()?;
        let pointer = self.pointer_type(npclass);
        self.emit_global_address(function_id, function, global, pointer, expr)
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
        let defines_metadata = self
            .objects
            .as_ref()
            .is_some_and(|model| model.defines_metadata(name));
        let symbol = class_meta_symbol(name);
        let origin = Some(self.origin(line, col));
        let data = if owned {
            GlobalData::Symbol(GlobalSymbol {
                name: symbol,
                ty: npclass,
                linkage: Linkage::External,
                thread_local: false,
                align: None,
                init: vec![GlobalItem::Zero; 10],
            })
        } else if defines_metadata {
            GlobalData::Symbol(GlobalSymbol {
                name: symbol,
                ty: npclass,
                linkage: Linkage::Weak,
                thread_local: false,
                align: None,
                init: vec![GlobalItem::Zero; 10],
            })
        } else {
            GlobalData::Extern(ExternGlobal {
                weak: false,
                name: symbol,
                ty: npclass,
                thread_local: false,
            })
        };
        self.module.globals.push(Global { data, origin });
        let id = self.module.globals.len() - 1;
        if let Some(model) = self.objects.as_mut() {
            if defines_metadata && !owned {
                model.local_references.insert(name.to_string());
            }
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
        let owned = self
            .objects
            .as_ref()
            .is_some_and(|model| model.owned.contains(name));
        let mut init = vec![GlobalItem::I64(0), GlobalItem::I64(0), GlobalItem::Zero];
        init.extend(std::iter::repeat(GlobalItem::Zero).take(slot_count));
        self.module.globals.push(Global {
            data: GlobalData::Symbol(GlobalSymbol {
                name: vtable_meta_symbol(name),
                ty: vtable_ty,
                linkage: if owned {
                    Linkage::External
                } else {
                    Linkage::Weak
                },
                thread_local: false,
                align: None,
                init,
            }),
            origin: Some(self.origin(line, col)),
        });
        let id = self.module.globals.len() - 1;
        if let Some(model) = self.objects.as_mut() {
            if model.defines_metadata(name) && !model.owned.contains(name) {
                model.local_references.insert(name.to_string());
            }
            model.vtable_globals.insert(name.to_string(), id);
        }
        Some(id)
    }

    fn sel_global(&mut self, selector: &str, expr: &AstExpr) -> Option<usize> {
        if let Some(id) = self.sel_globals.get(selector) {
            return Some(*id);
        }
        let sel_ty = self.sel_struct_type()?;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let text = self.c_string_global(selector, origin.clone());
        let name = format!(
            "__tuzo_sel_{}.{}",
            sanitize_selector(selector),
            self.sel_globals.len()
        );
        let hash = fnv1a_hash(selector) as i32;
        self.module.globals.push(Global {
            data: GlobalData::Symbol(GlobalSymbol {
                name,
                ty: sel_ty,
                linkage: Linkage::Internal,
                thread_local: false,
                align: None,
                init: vec![
                    GlobalItem::Address(GlobalRef::Global(text)),
                    GlobalItem::I32(hash),
                ],
            }),
            origin,
        });
        let id = self.module.globals.len() - 1;
        self.sel_globals.insert(selector.to_string(), id);
        Some(id)
    }

    pub(super) fn sel_value(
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

    pub(super) fn receiver_class(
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
            if matches!(ty.prim, TypePrim::Id | TypePrim::Instancetype)
                || (!self.emit_c && ty.prim == TypePrim::Param && !ty.is_pointer)
            {
                return self.root_class_name();
            }
        }
        match &expr.data {
            AstExprData::VarRef { name, .. } => {
                if model.classes.contains_key(name) {
                    return Some(name.clone());
                }
                if !self.emit_c {
                    if let Some((base, _)) = name.split_once('<') {
                        if model.classes.contains_key(base) && !model.has_implementation(base) {
                            return Some(base.to_owned());
                        }
                    }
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
                        if ty.prim == TypePrim::Id
                            || (!self.emit_c && ty.prim == TypePrim::Param && !ty.is_pointer)
                        {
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

    fn class_method_self(&self, locals: &HashMap<String, (Operand, usize)>) -> bool {
        locals.get("self").is_some_and(|(_, ty)| {
            matches!(self.module.types.get(*ty), Some(Type::Pointer(pointee))
                if self.objects.as_ref().and_then(|model| model.npclass_struct) == Some(*pointee))
        })
    }

    fn resolve_super_method(
        &self,
        selector: &str,
        is_class_method: bool,
    ) -> Option<ResolvedMethod> {
        self.current_method_class
            .as_ref()
            .and_then(|class| {
                self.objects
                    .as_ref()?
                    .classes
                    .get(class)?
                    .super_name
                    .as_deref()
            })
            .and_then(|parent| self.resolve_method(parent, selector, is_class_method))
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
        if !is_class_method && selector == "release" && self.reject_arc_cleanup_release(function, receiver, expr) {
            return None;
        }
        if !is_class_method
            && !is_super
            && selector == "cancel"
            && args.is_empty()
            && receiver.expr_type.as_ref().is_some_and(|ty| {
                ty.is_pointer && !ty.is_array && ty.name.as_deref() == Some("NPTask")
            })
        {
            if self.emit_c || self.freestanding || !cfg!(any(target_os = "macos", target_os = "linux")) {
                self.error(expr.line, expr.col, "task cancellation requires hosted TUIR LLVM with stackful async");
                return None;
            }
            if want_value {
                self.error(expr.line, expr.col, "void message send cannot be used as a TUIR value");
                return None;
            }
            let task = self.build_expr(function_id, function, receiver, names, locals)?;
            let task_ty = self.module.operand_type(&task)?;
            let callee = self.declare_external_call("tuzo_task_request_cancel", vec![task_ty], 0);
            let param = *self.module.functions[callee].signature.params.first()?;
            let task = self.convert(function_id, function, task, param, expr)?;
            let origin = self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col);
            self.emit_call(function_id, function, callee, vec![task], origin);
            return Some(None);
        }
        if self.objects.is_none() {
            self.error(
                expr.line,
                expr.col,
                "message sends require a prepared object model",
            );
            return None;
        }
        let class_self = self.class_method_self(locals);
        if is_super {
            return self.lower_super_send(
                function_id,
                function,
                expr,
                selector,
                args,
                is_class_method || class_self,
                names,
                locals,
                want_value,
            );
        }
        let receiver_is_self = matches!(&crate::without_parens(receiver).data, AstExprData::VarRef { name, .. } if name == "self");
        if is_class_method || (receiver_is_self && class_self) {
            let Some(class) = self.receiver_class(receiver, names, locals) else {
                self.error(
                    expr.line,
                    expr.col,
                    "class message receiver is not a known class",
                );
                return None;
            };
            return self.lower_class_send(
                function_id,
                function,
                expr,
                receiver,
                &class,
                selector,
                args,
                names,
                locals,
                want_value,
            );
        }
        self.lower_instance_send(
            function_id,
            function,
            expr,
            receiver,
            selector,
            args,
            names,
            locals,
            want_value,
            false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_super_send(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        selector: &str,
        args: &[AstExpr],
        is_class_method: bool,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (tuir::Operand, usize)>,
        want_value: bool,
    ) -> Option<Option<tuir::Operand>> {
        let Some((receiver_slot, receiver_ty)) = locals.get("self") else {
            self.error(
                expr.line,
                expr.col,
                "`super` requires a method body in TUIR",
            );
            return None;
        };
        let kind = if is_class_method { "+" } else { "-" };
        let Some(resolved) = self.resolve_super_method(selector, is_class_method) else {
            self.error(
                expr.line,
                expr.col,
                format!("no ancestor method `{kind}{selector}` for `super`"),
            );
            return None;
        };
        if !resolved.method.has_body
            && self
                .objects
                .as_ref()
                .is_some_and(|model| model.has_implementation(&resolved.owner))
        {
            self.error(
                expr.line,
                expr.col,
                format!("`super` method `{kind}{selector}` has no implementation"),
            );
            return None;
        }
        let signature = self.method_signature(&resolved, expr.line, expr.col)?;
        let result = signature.result;
        if result == 0 && want_value {
            self.error(
                expr.line,
                expr.col,
                "void message send cannot be used as a TUIR value",
            );
            return None;
        }
        let receiver = self.emit_load(
            function_id,
            function,
            receiver_slot.clone(),
            *receiver_ty,
            expr,
        )?;
        let receiver = self.convert(function_id, function, receiver, signature.params[0], expr)?;
        let call_entry = self.current_block;
        let MethodOperands {
            args: operands,
            cleanups,
            failures,
        } = self.method_call_operands(
            function_id,
            function,
            expr,
            selector,
            receiver,
            args,
            &signature,
            resolved.method.typed_variadic.as_ref().map(|tail| tail.par_type.as_ref()),
            names,
            locals,
        )?;
        let owner_owned = self
            .objects
            .as_ref()
            .is_some_and(|model| model.has_implementation(&resolved.owner));
        // Clang CGObjC.cpp, EmitObjCMessageExpr: super lookup preserves the original self.
        let value = if is_class_method || resolved.method.direct || !owner_owned {
            self.emit_method_call(function_id, function, &resolved, operands, result, expr)?
        } else {
            let global = self.vtable_global(&resolved.owner, expr.line, expr.col)?;
            let vtable_type = self.vtable_struct_type()?;
            let vtable_ptr = self.pointer_type(vtable_type);
            let vtable =
                self.emit_global_address(function_id, function, global, vtable_ptr, expr)?;
            let callee =
                self.load_vtable_slot(function_id, function, expr, selector, vtable, &signature)?;
            self.emit_call_indirect(function_id, function, callee, operands, result, expr)?
        };
        self.finish_call_args(
            function_id,
            function,
            expr,
            &cleanups,
            failures,
            call_entry,
            value,
            crate::is_retained_message(expr),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_class_send(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        receiver: &AstExpr,
        class: &str,
        selector: &str,
        args: &[AstExpr],
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (tuir::Operand, usize)>,
        want_value: bool,
    ) -> Option<Option<tuir::Operand>> {
        if !self.emit_c && selector == "class" && args.is_empty() {
            let ty = self.npclass_pointer_type()?;
            let value = match &crate::without_parens(receiver).data {
                AstExprData::VarRef { name, .. }
                    if name != "self"
                        && !locals.contains_key(name)
                        && !names.contains_key(name) =>
                {
                    let global = self.class_global(class, expr.line, expr.col)?;
                    self.emit_global_address(function_id, function, global, ty, expr)?
                }
                _ => {
                    let value = self.build_expr(function_id, function, receiver, names, locals)?;
                    self.convert(function_id, function, value, ty, receiver)?
                }
            };
            return Some(want_value.then_some(value));
        }
        let resolved = self.resolve_method(class, selector, true);
        let signature = if let Some(resolved) = &resolved {
            Some(self.method_signature(resolved, expr.line, expr.col)?)
        } else if !self.emit_c && selector == "alloc" && args.is_empty() {
            None
        } else {
            self.error(
                expr.line,
                expr.col,
                format!("no visible class method `+{selector}` for `{class}`"),
            );
            return None;
        };
        let self_type = match &signature {
            Some(signature) => signature.params[0],
            None => self.npclass_pointer_type()?,
        };
        let self_value = match &crate::without_parens(receiver).data {
            AstExprData::VarRef { name, .. } if name == "self" => {
                self.build_expr(function_id, function, receiver, names, locals)?
            }
            AstExprData::Cast { .. } => {
                let value = self.build_expr(function_id, function, receiver, names, locals)?;
                self.convert(function_id, function, value, self_type, receiver)?
            }
            _ => {
                let class_global = self.class_global(class, expr.line, expr.col)?;
                self.emit_global_address(function_id, function, class_global, self_type, expr)?
            }
        };
        let Some((resolved, signature)) = resolved.zip(signature) else {
            // Clang CGObjC.cpp, tryGenerateSpecializedMessageSend: allocation keeps the original class receiver.
            let object = self.object_pointer_type(expr.line, expr.col)?;
            let callee = self.declare_external_call("tuzo_alloc", vec![self_type], object);
            let origin = self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col);
            let value = self.emit_call(function_id, function, callee, vec![self_value], origin)?;
            return Some(want_value.then_some(value));
        };
        let result = signature.result;
        if result == 0 && want_value {
            self.error(
                expr.line,
                expr.col,
                "void message send cannot be used as a TUIR value",
            );
            return None;
        }
        let call_entry = self.current_block;
        let MethodOperands {
            args: operands,
            cleanups,
            failures,
        } = self.method_call_operands(
            function_id,
            function,
            expr,
            selector,
            self_value,
            args,
            &signature,
            resolved.method.typed_variadic.as_ref().map(|tail| tail.par_type.as_ref()),
            names,
            locals,
        )?;
        let value =
            self.emit_method_call(function_id, function, &resolved, operands, result, expr)?;
        self.finish_call_args(
            function_id,
            function,
            expr,
            &cleanups,
            failures,
            call_entry,
            value,
            crate::is_retained_message(expr),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn method_call_operands(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        selector: &str,
        receiver: Operand,
        args: &[AstExpr],
        signature: &FunctionType,
        typed_tail: Option<&AstType>,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<MethodOperands> {
        let lowered = &signature.params[2..];
        let tail_arity = if typed_tail.is_some() { 2 } else { 0 };
        if lowered.len() < tail_arity {
            self.error(expr.line, expr.col, "invalid lowered typed method tail ABI");
            return None;
        }
        let fixed = &lowered[..lowered.len() - tail_arity];
        if args.len() < fixed.len() || (!signature.variadic && typed_tail.is_none() && args.len() != fixed.len()) {
            self.error(
                expr.line,
                expr.col,
                format!("wrong number of arguments for method `{selector}`"),
            );
            return None;
        }
        let mut operands = vec![
            receiver,
            self.sel_value(function_id, function, selector, expr)?,
        ];
        let mut cleanups = Vec::new();
        let mut failures = Vec::new();
        let fixed_arg_count = if typed_tail.is_some() {
            fixed.len()
        } else {
            args.len()
        };
        for (index, arg) in args.iter().take(fixed_arg_count).enumerate() {
            let value = if matches!(
                arg.kind,
                AstExprKind::BorrowedCallArgument | AstExprKind::CheckedCallArgument
            ) {
                self.build_borrowing_call_arg(
                    function_id,
                    function,
                    arg,
                    names,
                    locals,
                    &mut cleanups,
                    &mut failures,
                )?
            } else {
                self.build_expr(function_id, function, arg, names, locals)?
            };
            self.guard_call_arg(function_id, function, arg, &cleanups, &mut failures)?;
            let operand = match fixed.get(index) {
                Some(expected) => self.convert(function_id, function, value, *expected, arg)?,
                None => self.promote_vararg(function_id, function, value, arg)?,
            };
            operands.push(operand);
        }
        if let Some(tail_type) = typed_tail {
            let element_ty = self.type_id(Some(tail_type), expr.line, expr.col)?;
            let pointer_ty = *lowered.last().and_then(|_| lowered.get(lowered.len() - 2))?;
            let count_ty = *lowered.last()?;
            if !matches!(self.module.types.get(pointer_ty), Some(Type::Pointer(pointee)) if *pointee == element_ty)
                || !self.module.types.get(count_ty).is_some_and(Type::is_integer)
            {
                self.error(expr.line, expr.col, "invalid typed method tail ABI types");
                return None;
            }
            let tail_args = &args[fixed.len()..];
            let tail_pointer = if tail_args.is_empty() {
                self.emit_null_pointer(function_id, function, pointer_ty, expr)?
            } else {
                let array_ty = self.intern_type(Type::Array {
                    element: element_ty,
                    length: tail_args.len() as u64,
                });
                let storage = self.emit_alloca(function_id, function, array_ty, expr)?;
                let storage = self.emit_array_decay(function_id, function, expr, storage, array_ty)?;
                let storage_pointer_ty = self.module.operand_type(&storage)?;
                for (index, arg) in tail_args.iter().enumerate() {
                    let value = if matches!(arg.kind, AstExprKind::BorrowedCallArgument | AstExprKind::CheckedCallArgument) {
                        self.build_borrowing_call_arg(function_id, function, arg, names, locals, &mut cleanups, &mut failures)?
                    } else {
                        self.build_expr(function_id, function, arg, names, locals)?
                    };
                    self.guard_call_arg(function_id, function, arg, &cleanups, &mut failures)?;
                    let value = self.convert(function_id, function, value, element_ty, arg)?;
                    let address = self.emit_ptr_offset(function_id, function, arg, storage.clone(), storage_pointer_ty, Operand::I32(index as i32))?;
                    self.emit_store(function_id, function, address, value, arg);
                }
                storage
            };
            let count = self.convert(function_id, function, Operand::I32(tail_args.len() as i32), count_ty, expr)?;
            operands.push(tail_pointer);
            operands.push(count);
        }
        Some(MethodOperands {
            args: operands,
            cleanups,
            failures,
        })
    }

    pub(super) fn lower_collection_literal(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        values: &[AstExpr],
        keys: Option<&[AstExpr]>,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<Operand> {
        let (class, selector) = if keys.is_some() {
            ("NPDictionary", "dictionaryWithObjects:forKeys:count:")
        } else {
            ("NPArray", "arrayWithObjects:count:")
        };
        let Some(method) = self.resolve_method(class, selector, true) else {
            self.error(
                expr.line,
                expr.col,
                format!("collection literal requires `+{selector}` on `{class}`"),
            );
            return None;
        };
        let signature = self.method_signature(&method, expr.line, expr.col)?;
        let object = self.object_pointer_type(expr.line, expr.col)?;
        let buffer_ty = self.pointer_type(object);
        let count_index = if keys.is_some() { 4 } else { 3 };
        if signature.params.len() != count_index + 1
            || signature.variadic
            || signature.params[2..count_index]
                .iter()
                .any(|ty| *ty != buffer_ty)
            || !self.module.types[signature.params[count_index]].is_integer()
            || self.class_of_type_id(signature.result).is_none()
        {
            self.error(
                expr.line,
                expr.col,
                format!("incompatible collection factory signature for `+{selector}`"),
            );
            return None;
        }
        let count_ty = signature.params[count_index];
        let call_entry = self.current_block;
        let global = self.class_global(class, expr.line, expr.col)?;
        let receiver =
            self.emit_global_address(function_id, function, global, signature.params[0], expr)?;
        let sel = self.sel_value(function_id, function, selector, expr)?;
        let count = values.len();
        // Clang CGObjC.cpp, EmitObjCCollectionLiteral: keep entries alive through the typed factory call.
        let mut buffers = Vec::new();
        for _ in 2..count_index {
            let buffer = if count == 0 {
                self.emit_null_pointer(function_id, function, buffer_ty, expr)?
            } else {
                let array = self.intern_type(Type::Array {
                    element: object,
                    length: count as u64,
                });
                let slot = self.emit_alloca(function_id, function, array, expr)?;
                self.emit_array_decay(function_id, function, expr, slot, array)?
            };
            buffers.push(buffer);
        }
        let arc = self.local_arc && !self.noarc_region;
        let retain = arc.then(|| self.declare_external_call("tuzo_retain", vec![object], object));
        let mut cleanups = Vec::new();
        let mut failures = Vec::new();
        for (index, value) in values.iter().enumerate() {
            let key = keys.map(|keys| (&keys[index], &buffers[1]));
            for (entry, buffer) in key.into_iter().chain(std::iter::once((value, &buffers[0]))) {
                let owns_result = arc && self.is_owned_arc_result(entry, names, locals);
                let candidate = if owns_result {
                    self.build_arc_rhs(function_id, function, entry, names, locals)?
                } else {
                    self.build_expr(function_id, function, entry, names, locals)?
                };
                self.guard_call_arg(function_id, function, entry, &cleanups, &mut failures)?;
                let value = self.convert(function_id, function, candidate, object, entry)?;
                if let Some(retain) = retain {
                    let origin = self.synthetic_origin(entry.line, entry.col);
                    let owned = if owns_result {
                        self.emit_ptr_cast(function_id, function, value.clone(), object, entry)?
                    } else {
                        self.emit_call(
                            function_id,
                            function,
                            retain,
                            vec![value.clone()],
                            origin.clone(),
                        )?
                    };
                    function.blocks[self.current_block]
                        .instructions
                        .push(Instruction::ArcLocal {
                            op: tuir::ArcLocalOp::Acquire,
                            value: owned.clone(),
                            origin: Some(origin.clone()),
                        });
                    cleanups.push((owned, origin));
                }
                let index =
                    self.emit_int_const(function_id, function, count_ty, index.to_string(), entry)?;
                let slot = self.emit_ptr_offset(
                    function_id,
                    function,
                    entry,
                    buffer.clone(),
                    buffer_ty,
                    index,
                )?;
                self.emit_store(function_id, function, slot, value, entry);
            }
        }
        let mut args = vec![receiver, sel];
        args.extend(buffers);
        args.push(self.emit_int_const(function_id, function, count_ty, count.to_string(), expr)?);
        let result =
            self.emit_method_call(function_id, function, &method, args, signature.result, expr)?;
        // Foundation owns the stored entries independently of these temporary references.
        let result = self.finish_call_args(
            function_id,
            function,
            expr,
            &cleanups,
            failures,
            call_entry,
            result,
            true,
        )??;
        let ty = self.class_pointer_type_id(class, expr.line, expr.col)?;
        self.convert(function_id, function, result, ty, expr)
    }

    fn emit_method_call(
        &mut self,
        function_id: usize,
        function: &mut Function,
        resolved: &ResolvedMethod,
        operands: Vec<tuir::Operand>,
        result: usize,
        expr: &AstExpr,
    ) -> Option<Option<tuir::Operand>> {
        let callee = self.method_function(resolved)?;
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
    pub(super) fn build_property_assign(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        op: Option<i32>,
        use_kind: PropertyAssignmentUse<'_>,
        target: &AstExpr,
        rhs: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<Operand> {
        let AstExprData::PropRef { obj, name, .. } = &target.data else {
            unreachable!()
        };
        let receiver = self.build_expr(function_id, function, obj, names, locals)?;
        let lowered_class = self
            .module
            .operand_type(&receiver)
            .and_then(|ty| self.class_of_type_id(ty));
        let Some(class) = self.receiver_class(obj, names, locals).or(lowered_class) else {
            self.error(
                target.line,
                target.col,
                "property receiver requires a static class",
            );
            return None;
        };
        let mut chars = name.chars();
        let setter = format!("set{}{}:", chars.next()?.to_uppercase(), chars.as_str());
        let Some(write) = self.resolve_method(&class, &setter, false) else {
            self.error(
                target.line,
                target.col,
                format!("property `{name}` has no visible setter"),
            );
            return None;
        };
        let setter_sig = self.method_signature(&write, target.line, target.col)?;
        if setter_sig.params.len() != 3 || setter_sig.variadic || setter_sig.result != 0 {
            self.error(
                target.line,
                target.col,
                format!("incompatible setter signature for `{name}`"),
            );
            return None;
        }
        let ty = setter_sig.params[2];
        let getter = if let Some(op) = op {
            let Some(read) = self.resolve_method(&class, name, false) else {
                self.error(
                    target.line,
                    target.col,
                    format!("property `{name}` has no visible getter"),
                );
                return None;
            };
            let signature = self.method_signature(&read, target.line, target.col)?;
            if signature.params.len() != 2 || signature.variadic || signature.result != ty {
                self.error(
                    target.line,
                    target.col,
                    format!("incompatible getter and setter signatures for `{name}`"),
                );
                return None;
            }
            Some((op, read, signature))
        } else {
            None
        };
        let settle_rhs = op.is_none()
            && self.local_arc
            && !self.noarc_region
            && !matches!(use_kind, PropertyAssignmentUse::Value);
        let retained_call = settle_rhs
            && self.arc_call_ownership(rhs, names, locals) == Some(tuir::ResultOwnership::Retained);
        let retained_message = settle_rhs && crate::is_retained_message(rhs);
        let raw_value = if let Some((op, read, signature)) = getter {
            let old = self.emit_instance_send(
                function_id,
                function,
                target,
                obj,
                name,
                receiver.clone(),
                &signature,
                Some(&read),
                true,
                None,
                false,
                |builder, function, recv, signature| {
                    builder.method_call_operands(
                        function_id,
                        function,
                        target,
                        name,
                        recv,
                        &[],
                        signature,
                        None,
                        names,
                        locals,
                    )
                },
            )??;
            let right = self.build_expr(function_id, function, rhs, names, locals)?;
            let right = self.promote_bitfield_operand(function_id, function, right, rhs)?;
            let scope = crate::ConstantScope {
                names,
                locals,
                initializing: None,
            };
            self.compute_compound_value(
                function_id,
                function,
                expr,
                op,
                ty,
                old,
                right,
                rhs,
                scope,
            )?
        } else if retained_call {
            self.build_arc_rhs(function_id, function, rhs, names, locals)?
        } else {
            self.build_expr(function_id, function, rhs, names, locals)?
        };
        let owned_rhs = retained_call
            || (retained_message
                && self
                    .module
                    .operand_type(&raw_value)
                    .and_then(|ty| self.class_of_type_id(ty))
                    .is_some());
        let value = self.convert(function_id, function, raw_value.clone(), ty, rhs)?;
        let result = if let PropertyAssignmentUse::OwnedLocal(local_ty) = use_kind {
            if !owned_rhs {
                self.error(
                    rhs.line,
                    rhs.col,
                    "owned property assignment result requires a retained Tuzo object",
                );
                return None;
            }
            self.convert(function_id, function, value.clone(), local_ty, expr)?
        } else {
            value.clone()
        };
        let origin = self.synthetic_origin(rhs.line, rhs.col);
        if owned_rhs {
            function.blocks[self.current_block]
                .instructions
                .push(Instruction::ArcLocal {
                    op: tuir::ArcLocalOp::Acquire,
                    value: if matches!(use_kind, PropertyAssignmentUse::OwnedLocal(_)) {
                        result.clone()
                    } else {
                        raw_value.clone()
                    },
                    origin: Some(origin.clone()),
                });
        }
        self.emit_instance_send(
            function_id,
            function,
            expr,
            obj,
            &setter,
            receiver,
            &setter_sig,
            Some(&write),
            false,
            None,
            false,
            |builder, function, recv, _| {
                let sel = builder.sel_value(function_id, function, &setter, expr)?;
                Some(MethodOperands {
                    args: vec![recv, sel, value.clone()],
                    cleanups: Vec::new(),
                    failures: Vec::new(),
                })
            },
        )?;
        if owned_rhs {
            match use_kind {
                PropertyAssignmentUse::Discard => {
                    function.blocks[self.current_block]
                        .instructions
                        .push(Instruction::ArcLocal {
                            op: tuir::ArcLocalOp::Release,
                            value: raw_value,
                            origin: Some(origin),
                        });
                }
                PropertyAssignmentUse::BorrowedArgument(cleanups) => {
                    cleanups.push((raw_value, origin));
                }
                _ => {}
            }
        }
        Some(result)
    }

    fn is_erased_receiver(
        &self,
        receiver: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> bool {
        let is_erased = |ty: &AstType| {
            (ty.prim == TypePrim::Id
                || (!self.emit_c && ty.prim == TypePrim::Param && !ty.is_pointer))
                && self.class_reference(ty).is_none()
        };
        if let Some(ty) = self.receiver_source_type(receiver, names, locals) {
            return is_erased(ty);
        }
        if self.emit_c {
            return false;
        }
        let AstExprData::MsgSend {
            receiver,
            selector,
            is_class_method,
            is_super,
            ..
        } = &crate::without_parens(receiver).data
        else {
            return false;
        };
        let class_self = self.class_method_self(locals)
            && matches!(&crate::without_parens(receiver).data, AstExprData::VarRef { name, .. } if name == "self");
        let class_method = *is_class_method || class_self;
        if !class_method && !is_super && self.is_erased_receiver(receiver, names, locals) {
            let mut methods = self
                .erased_instance_methods(selector)
                .map(|(_, method)| method);
            let returns_erased =
                |method: &MethodInfo| method.return_type.as_ref().is_some_and(is_erased);
            return methods.next().is_some_and(returns_erased) && methods.all(returns_erased);
        }
        let method = if *is_super {
            self.resolve_super_method(selector, class_method)
        } else {
            self.receiver_class(receiver, names, locals)
                .and_then(|class| self.resolve_method(&class, selector, class_method))
        };
        method.is_some_and(|resolved| resolved.method.return_type.as_ref().is_some_and(is_erased))
    }

    #[allow(clippy::too_many_arguments)]
    fn instance_send_signature(
        &mut self,
        class: &str,
        receiver: &AstExpr,
        selector: &str,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<Option<(FunctionType, Option<ResolvedMethod>)>> {
        if let Some(protocol) = self.protocol_method(receiver, selector, names, locals) {
            return Some(Some((self.protocol_signature(&protocol, expr)?, None)));
        }
        if self.root_class_name().as_deref() == Some(class)
            && self.is_erased_receiver(receiver, names, locals)
        {
            if !self.emit_c
                && selector == "autorelease"
                && self.erased_instance_methods(selector).next().is_none()
            {
                return Some(None);
            }
            return Some(Some((
                self.erased_instance_signature(selector, expr)?,
                None,
            )));
        }
        let Some(method) = self.resolve_method(class, selector, false) else {
            return Some(None);
        };
        let signature = self.method_signature(&method, expr.line, expr.col)?;
        Some(Some((signature, Some(method))))
    }

    pub(super) fn message_result_type(
        &mut self,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<usize> {
        let AstExprData::MsgSend {
            receiver,
            selector,
            args,
            is_class_method,
            is_super,
            ..
        } = &expr.data
        else {
            return None;
        };
        let class_self = self.class_method_self(locals);
        if *is_super {
            let method = self.resolve_super_method(selector, *is_class_method || class_self)?;
            return Some(self.method_signature(&method, expr.line, expr.col)?.result);
        }
        let class = self.receiver_class(receiver, names, locals).or_else(|| {
            let ty = self.unevaluated_operand_type(receiver, names, locals)?;
            self.class_of_type_id(ty)
        })?;
        let receiver_is_self = matches!(&crate::without_parens(receiver).data, AstExprData::VarRef { name, .. } if name == "self");
        if *is_class_method || (receiver_is_self && class_self) {
            if !self.emit_c && selector == "class" && args.is_empty() {
                return self.npclass_pointer_type();
            }
            let method = self.resolve_method(&class, selector, true)?;
            return Some(self.method_signature(&method, expr.line, expr.col)?.result);
        }
        if !self.emit_c {
            match (selector.as_str(), args.as_slice()) {
                ("class", []) => return self.npclass_pointer_type(),
                ("respondsToSelector:", [arg]) if matches!(arg.data, AstExprData::Selector(_)) => {
                    return Some(self.bool_type_id());
                }
                ("conformsToProtocol:", [arg]) if matches!(arg.data, AstExprData::Selector(_)) => {
                    return Some(1);
                }
                _ => {}
            }
        }
        let (signature, _) =
            self.instance_send_signature(&class, receiver, selector, expr, names, locals)??;
        Some(signature.result)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn lower_instance_send(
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
        own_init_result: bool,
    ) -> Option<Option<tuir::Operand>> {
        if !self.emit_c && crate::without_parens(receiver).kind == AstExprKind::Nil {
            if !want_value {
                return Some(None);
            }
            let result = self.type_id(expr.expr_type.as_deref(), expr.line, expr.col)?;
            if result == 0 {
                self.error(
                    expr.line,
                    expr.col,
                    "void message send cannot be used as a TUIR value",
                );
                return None;
            }
            let value = if self.is_struct_value(result) {
                let slot = self.emit_alloca(function_id, function, result, expr)?;
                if !self.zero_aggregate_slot(function_id, function, &slot, result, expr) {
                    return None;
                }
                self.emit_load(function_id, function, slot, result, expr)?
            } else {
                self.zero_value(function_id, function, result, expr)?
            };
            return Some(Some(value));
        }
        let call_entry = self.current_block;
        let mut cleanups = Vec::new();
        let mut failures = Vec::new();
        let receive = if Self::temporary_outcome_accessor(receiver).is_some() || matches!(
            receiver.kind,
            AstExprKind::BorrowedCallArgument | AstExprKind::CheckedCallArgument
        ) {
            self.build_borrowing_call_arg(
                function_id,
                function,
                receiver,
                names,
                locals,
                &mut cleanups,
                &mut failures,
            )?
        } else {
            self.build_expr(function_id, function, receiver, names, locals)?
        };
        self.guard_call_arg(function_id, function, receiver, &cleanups, &mut failures)?;
        let receive_type = self.module.operand_type(&receive);
        if receive_type.is_some_and(|ty| {
            matches!(self.module.types.get(ty), Some(Type::Pointer(pointee)) if self.is_object_pointer(*pointee))
        }) {
            self.error(expr.line, expr.col, "cannot send a message to an object reference slot pointer; dereference it with '*'");
            return None;
        }
        let lowered_class = receive_type.and_then(|ty| self.class_of_type_id(ty));
        let Some(class) = self
            .receiver_class(receiver, names, locals)
            .or(lowered_class)
        else {
            self.error(
                expr.line,
                expr.col,
                "receiver static class is required to dispatch in the O1 slice",
            );
            return None;
        };
        if !self.emit_c {
            let probe = match (selector, args) {
                ("class", []) => Some(InstanceIntrospection::Class),
                ("respondsToSelector:", [arg]) => match &arg.data {
                    AstExprData::Selector(name) => {
                        Some(InstanceIntrospection::RespondsToSelector(name))
                    }
                    _ => None,
                },
                ("conformsToProtocol:", [arg]) => match &arg.data {
                    AstExprData::Selector(name) => {
                        Some(InstanceIntrospection::ConformsToProtocol(name))
                    }
                    _ => None,
                },
                _ => None,
            };
            if let Some(probe) = probe {
                let value = self.lower_instance_introspection(
                    function_id,
                    function,
                    expr,
                    receive,
                    probe,
                    want_value,
                )?;
                return self.finish_call_args(
                    function_id,
                    function,
                    expr,
                    &cleanups,
                    failures,
                    call_entry,
                    value,
                    false,
                );
            }
        }
        let (signature, resolved) = if let Some(target) =
            self.instance_send_signature(&class, receiver, selector, expr, names, locals)?
        {
            target
        } else if !self.emit_c && selector == "autorelease" && args.is_empty() {
            let object = self.object_pointer_type(expr.line, expr.col)?;
            let callee = self.declare_external_call("tuzo_autorelease", vec![object], object);
            let parameter = self.module.functions[callee].signature.params[0];
            let argument =
                self.convert(function_id, function, receive.clone(), parameter, receiver)?;
            let origin = self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col);
            self.emit_call(function_id, function, callee, vec![argument], origin);
            let value = want_value.then_some(receive);
            return self.finish_call_args(
                function_id,
                function,
                expr,
                &cleanups,
                failures,
                call_entry,
                value,
                false,
            );
        } else if args.is_empty() && !selector.contains(':') {
            let owner = self.class_struct_id(&class, expr.line, expr.col)?;
            if let Some(path) = self.member_path(owner, selector) {
                let ty = self.path_type(owner, &path)?;
                if path.len() == 1 && matches!(self.module.types[ty], Type::Array { .. }) {
                    let pointer = self.pointer_type(owner);
                    let base = self.convert(function_id, function, receive, pointer, receiver)?;
                    let address =
                        self.emit_field_address(function_id, function, base, path[0], ty, expr)?;
                    let value = self.emit_array_decay(function_id, function, expr, address, ty)?;
                    return self.finish_call_args(
                        function_id,
                        function,
                        expr,
                        &cleanups,
                        failures,
                        call_entry,
                        Some(value),
                        false,
                    );
                }
            }
            self.error(
                expr.line,
                expr.col,
                format!("no visible method `-{selector}` for `{class}`"),
            );
            return None;
        } else {
            self.error(
                expr.line,
                expr.col,
                format!("no visible method `-{selector}` for `{class}`"),
            );
            return None;
        };
        // Clang CGObjC.cpp EmitObjCMessageExpr defers delegated self transfer until arguments are evaluated.
        let init_receiver = if selector.starts_with("init") {
            cleanups.pop()
        } else {
            None
        };
        let retain_result = own_init_result && init_receiver.is_none();
        let typed_tail = resolved
            .as_ref()
            .and_then(|method| method.method.typed_variadic.as_ref())
            .map(|tail| tail.par_type.as_ref());
        let value = self.emit_instance_send(
            function_id,
            function,
            expr,
            receiver,
            selector,
            receive,
            &signature,
            resolved.as_ref(),
            want_value,
            init_receiver.as_ref(),
            retain_result,
            |builder, function, recv, signature| {
                builder.method_call_operands(
                    function_id,
                    function,
                    expr,
                    selector,
                    recv,
                    args,
                    signature,
                    typed_tail,
                    names,
                    locals,
                )
            },
        )?;
        self.finish_call_args(
            function_id,
            function,
            expr,
            &cleanups,
            failures,
            call_entry,
            value,
            own_init_result || init_receiver.is_some() || crate::is_retained_message(expr),
        )
    }

    fn lower_instance_introspection(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        receiver: Operand,
        selector: InstanceIntrospection<'_>,
        want_value: bool,
    ) -> Option<Option<Operand>> {
        if !want_value {
            return Some(None);
        }
        let slot_index = if let InstanceIntrospection::RespondsToSelector(selector) = selector {
            let key = sanitize_selector(selector);
            let Some(index) = self.objects.as_ref()?.slot_of.get(&key).copied() else {
                return Some(Some(Operand::Bool(false)));
            };
            Some(index)
        } else {
            None
        };
        let protocol = if let InstanceIntrospection::ConformsToProtocol(name) = selector {
            Some(self.protocol_global(name, expr)?)
        } else {
            None
        };
        let class_ty = self.npclass_pointer_type()?;
        let result_ty = if protocol.is_some() || slot_index.is_some() {
            self.bool_type_id()
        } else {
            class_ty
        };
        let result = self.emit_alloca(function_id, function, result_ty, expr)?;
        let zero = self.zero_value(function_id, function, result_ty, expr)?;
        self.emit_store(function_id, function, result.clone(), zero, expr);

        let object_ty = self.object_pointer_type(expr.line, expr.col)?;
        let receiver = self.convert(function_id, function, receiver, object_ty, expr)?;
        let null = self.emit_null_pointer(function_id, function, object_ty, expr)?;
        let is_nil = self.compare(function_id, function, receiver.clone(), null, false, expr)?;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let inspect = function.blocks.len();
        function
            .blocks
            .push(self.new_block("inspect.object", expr.line, expr.col));
        let end = function.blocks.len();
        function
            .blocks
            .push(self.new_block("inspect.end", expr.line, expr.col));
        function.blocks[self.current_block].terminator = Some(Terminator::Branch {
            condition: is_nil,
            then_block: end,
            then_args: Vec::new(),
            else_block: inspect,
            else_args: Vec::new(),
        });
        function.blocks[self.current_block].terminator_origin = origin.clone();

        self.current_block = inspect;
        let isa_address =
            self.emit_field_address(function_id, function, receiver, 0, class_ty, expr)?;
        let isa = self.emit_load(function_id, function, isa_address, class_ty, expr)?;
        let value = if let Some(index) = slot_index {
            let table = self.load_instance_vtable(function_id, function, expr, isa)?;
            let ty = self.void_function_type();
            let address =
                self.emit_field_address(function_id, function, table, 3 + index, ty, expr)?;
            let callee = self.emit_load(function_id, function, address, ty, expr)?;
            let null = self.emit_null_pointer(function_id, function, ty, expr)?;
            let missing = self.compare(function_id, function, callee, null, false, expr)?;
            self.invert_bool(function_id, function, missing, expr)?
        } else if let Some(protocol) = protocol {
            let GlobalData::Symbol(symbol) = &self.module.globals[protocol].data else {
                return None;
            };
            let protocol_pointer = self.pointer_type(symbol.ty);
            let protocol =
                self.emit_global_address(function_id, function, protocol, protocol_pointer, expr)?;
            let c_int = self.intern_type(Type::CInt);
            let conforms = self.declare_external_call(
                "tuzo_class_conformsToProtocol",
                vec![class_ty, protocol_pointer],
                c_int,
            );
            let call_origin = self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col);
            let result = self.emit_call(
                function_id,
                function,
                conforms,
                vec![isa, protocol],
                call_origin,
            )?;
            self.to_bool(function_id, function, result, expr)?
        } else {
            isa
        };
        self.emit_store(function_id, function, result.clone(), value, expr);
        function.blocks[inspect].terminator = Some(Terminator::Jump {
            target: end,
            args: Vec::new(),
        });
        function.blocks[inspect].terminator_origin = origin;
        self.current_block = end;
        Some(Some(self.emit_load(
            function_id,
            function,
            result,
            result_ty,
            expr,
        )?))
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_instance_send(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        receiver: &AstExpr,
        selector: &str,
        receive: Operand,
        signature: &FunctionType,
        resolved: Option<&ResolvedMethod>,
        want_value: bool,
        init_receiver: Option<&(Operand, tuir::SourceOrigin)>,
        retain_result: bool,
        build_operands: impl FnOnce(
            &mut Self,
            &mut Function,
            Operand,
            &FunctionType,
        ) -> Option<MethodOperands>,
    ) -> Option<Option<Operand>> {
        let result = signature.result;
        if result == 0 && want_value {
            self.error(
                expr.line,
                expr.col,
                "void message send cannot be used as a TUIR value",
            );
            return None;
        }
        if result != 0
            && !matches!(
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
                        | Type::Struct { .. }
                )
            )
        {
            self.error(
                expr.line,
                expr.col,
                "method result type is outside the TUIR instance-message slice",
            );
            return None;
        }
        let recv = self.convert(
            function_id,
            function,
            receive,
            signature.params[0],
            receiver,
        )?;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let source_block = self.current_block;
        let slot = (result != 0)
            .then(|| self.emit_alloca(function_id, function, result, expr))
            .flatten();
        if result != 0 && slot.is_none() {
            return None;
        }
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
        let MethodOperands {
            args: operands,
            cleanups,
            failures,
        } = build_operands(self, function, recv.clone(), signature)?;
        if result != 0
            && !cleanups.is_empty()
            && init_receiver.is_none()
            && !retain_result
            && !crate::is_retained_message(expr)
            && !self.is_borrowing_call_result(result)
        {
            self.error(expr.line, expr.col, "a message borrowing retained arguments requires a retained, numeric, boolean, or pointer-free aggregate result");
            return None;
        }
        for failed in failures {
            function.blocks[failed].terminator = Some(Terminator::Jump {
                target: nil_block,
                args: Vec::new(),
            });
            function.blocks[failed].terminator_origin = origin.clone();
        }
        let dispatch_end = if init_receiver.is_some() || retain_result {
            let block = function.blocks.len();
            function
                .blocks
                .push(self.new_block("msg.init.end", expr.line, expr.col));
            block
        } else {
            merge_block
        };
        let call_result = if let Some(resolved) = resolved.filter(|r| r.method.direct) {
            self.emit_method_call(function_id, function, resolved, operands, result, expr)?
        } else {
            let callee =
                self.load_virtual_callee(function_id, function, expr, selector, recv, &signature)?;
            if let Some(resolved) = resolved.as_ref().filter(|r| {
                let known_number_getter = !self.emit_c
                    && r.owner == "NPNumber"
                    && r.method.selector == "intValue"
                    && r.method.params.is_empty()
                    && !r.method.has_variadic
                    && !r.method.async_or_throwing
                    && !r.method.category
                    // Do not add a required linker reference to an imported getter.
                    && r.method.has_body
                    && matches!(self.module.types[result], Type::CInt)
                    && matches!(&crate::without_parens(receiver).data,
                        AstExprData::MsgSend { receiver, selector, args, is_class_method: true, is_super: false, .. }
                            if selector == "numberWithInt:" && args.len() == 1
                                && matches!(&crate::without_parens(receiver).data,
                                    AstExprData::VarRef { name, .. } if name == "NPNumber"));
                // Guard on the loaded slot: a factory, subclass or category may change dispatch.
                known_number_getter
                    || (r.method.has_local_final_body()
                        && self
                            .objects
                            .as_ref()
                            .is_some_and(|model| model.owned.contains(&r.owner)))
            }) {
                let method_id = self.method_function(resolved)?;
                let address = self.emit_fn_address(function_id, function, expr, method_id)?;
                let same_callee =
                    self.compare(function_id, function, callee.clone(), address, false, expr)?;
                let guard_block = self.current_block;
                let direct_block = function.blocks.len();
                function
                    .blocks
                    .push(self.new_block("msg.final.direct", expr.line, expr.col));
                let fallback_block = function.blocks.len();
                function
                    .blocks
                    .push(self.new_block("msg.final.fallback", expr.line, expr.col));
                function.blocks[guard_block].terminator = Some(Terminator::Branch {
                    condition: same_callee,
                    then_block: direct_block,
                    then_args: Vec::new(),
                    else_block: fallback_block,
                    else_args: Vec::new(),
                });
                function.blocks[guard_block].terminator_origin = origin.clone();
                self.current_block = direct_block;
                let value = self.emit_method_call(
                    function_id,
                    function,
                    &resolved,
                    operands.clone(),
                    result,
                    expr,
                )?;
                if dispatch_end == merge_block {
                    self.release_call_args(function, &cleanups);
                }
                if let (Some(slot), Some(value)) = (slot.clone(), value) {
                    self.emit_store(function_id, function, slot, value, expr);
                }
                function.blocks[self.current_block].terminator = Some(Terminator::Jump {
                    target: dispatch_end,
                    args: Vec::new(),
                });
                function.blocks[self.current_block].terminator_origin = origin.clone();
                self.current_block = fallback_block;
            }
            self.emit_call_indirect(function_id, function, callee, operands, result, expr)?
        };
        if dispatch_end == merge_block {
            self.release_call_args(function, &cleanups);
        }
        if let (Some(slot), Some(value)) = (slot.clone(), call_result) {
            self.emit_store(function_id, function, slot, value, expr);
        }
        function.blocks[self.current_block].terminator = Some(Terminator::Jump {
            target: dispatch_end,
            args: Vec::new(),
        });
        function.blocks[self.current_block].terminator_origin = origin.clone();

        if dispatch_end != merge_block {
            self.current_block = dispatch_end;
            // Swift SILGenApply.cpp emitRawApply makes an owned result available only on success.
            if self.uses_checked_eh_runtime && (init_receiver.is_some() || retain_result) {
                let armed =
                    self.build_eh_flag(function_id, function, &HashMap::new(), &HashMap::new())?;
                let success = function.blocks.len();
                function
                    .blocks
                    .push(self.new_block("msg.init.success", expr.line, expr.col));
                let failure = function.blocks.len();
                function
                    .blocks
                    .push(self.new_block("msg.init.failure", expr.line, expr.col));
                function.blocks[dispatch_end].terminator = Some(Terminator::Branch {
                    condition: armed,
                    then_block: failure,
                    then_args: Vec::new(),
                    else_block: success,
                    else_args: Vec::new(),
                });
                function.blocks[dispatch_end].terminator_origin = origin.clone();
                self.current_block = failure;
                self.release_call_args(function, &cleanups);
                function.blocks[failure].terminator = Some(Terminator::Jump {
                    target: nil_block,
                    args: Vec::new(),
                });
                function.blocks[failure].terminator_origin = origin.clone();
                self.current_block = success;
            }
            if retain_result {
                let value = self.emit_load(function_id, function, slot.clone()?, result, expr)?;
                self.retain_weak_branch(function_id, function, &value, expr)?;
            }
            self.release_call_args(function, &cleanups);
            let block = &mut function.blocks[self.current_block];
            if let Some((value, receiver_origin)) = init_receiver {
                block.instructions.push(Instruction::ArcLocal {
                    op: tuir::ArcLocalOp::Transfer,
                    value: value.clone(),
                    origin: Some(receiver_origin.clone()),
                });
            }
            block.terminator = Some(Terminator::Jump {
                target: merge_block,
                args: Vec::new(),
            });
            block.terminator_origin = origin.clone();
        }
        self.current_block = nil_block;
        if let Some(receiver) = init_receiver {
            self.release_call_args(function, std::slice::from_ref(receiver));
        }
        if let Some(slot) = slot.clone() {
            if self.is_struct_value(result) {
                if !self.zero_aggregate_slot(function_id, function, &slot, result, expr) {
                    return None;
                }
            } else {
                let zero = self.zero_value(function_id, function, result, expr)?;
                self.emit_store(function_id, function, slot, zero, expr);
            }
        }
        function.blocks[self.current_block].terminator = Some(Terminator::Jump {
            target: merge_block,
            args: Vec::new(),
        });
        function.blocks[self.current_block].terminator_origin = origin;

        self.current_block = merge_block;
        let value = match slot {
            Some(slot) => self.emit_load(function_id, function, slot, result, expr),
            None => None,
        };
        Some(value)
    }

    /// `NPLog`'s compile-time `%@`: evaluate the argument once, then lower
    /// `[arg description]` and `[description UTF8String]` through the object's
    /// vtable (nil-safe, erased dispatch — no static class needed, matching
    /// legacy's permissive `(void *)0` case). A null C string becomes
    /// `"(null)"`, as in the legacy ternary.
    pub(crate) fn lower_nplog_description_arg(
        &mut self,
        function_id: usize,
        function: &mut Function,
        arg: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (tuir::Operand, usize)>,
    ) -> Option<tuir::Operand> {
        let receive = self.build_expr(function_id, function, arg, names, locals)?;
        let receive_ty = self.module.operand_type(&receive)?;
        if !matches!(self.module.types.get(receive_ty), Some(Type::Pointer(_))) {
            self.error(
                arg.line,
                arg.col,
                "NPLog `%@` requires an object pointer argument",
            );
            return None;
        }
        let description_signature = self.erased_instance_signature("description", arg)?;
        let description = self.emit_instance_send(
            function_id,
            function,
            arg,
            arg,
            "description",
            receive,
            &description_signature,
            None,
            true,
            None,
            false,
            |builder, function, recv, signature| {
                builder.method_call_operands(
                    function_id,
                    function,
                    arg,
                    "description",
                    recv,
                    &[],
                    signature,
                    None,
                    names,
                    locals,
                )
            },
        )??;
        let utf8_receiver = untyped(arg);
        let utf8_signature = self.erased_instance_signature("UTF8String", &utf8_receiver)?;
        let chars = self.emit_instance_send(
            function_id,
            function,
            &utf8_receiver,
            &utf8_receiver,
            "UTF8String",
            description,
            &utf8_signature,
            None,
            true,
            None,
            false,
            |builder, function, recv, signature| {
                builder.method_call_operands(
                    function_id,
                    function,
                    &utf8_receiver,
                    "UTF8String",
                    recv,
                    &[],
                    signature,
                    None,
                    names,
                    locals,
                )
            },
        )??;
        self.null_or_text(function_id, function, chars, arg)
    }

    /// `chars ? chars : "(null)"` without a `select`: store both arms in a
    /// slot and branch, the same shape `build_ternary` uses for the legacy
    /// `arg ? ... : "(null)"` expression.
    fn null_or_text(
        &mut self,
        function_id: usize,
        function: &mut Function,
        chars: tuir::Operand,
        expr: &AstExpr,
    ) -> Option<tuir::Operand> {
        let ty = self.module.operand_type(&chars)?;
        let null = self.emit_null_pointer(function_id, function, ty, expr)?;
        let is_null = self.compare(function_id, function, chars.clone(), null, false, expr)?;
        let source = self.current_block;
        let null_block = function.blocks.len();
        function
            .blocks
            .push(self.new_block("nplog.null", expr.line, expr.col));
        let merge = null_block + 1;
        function
            .blocks
            .push(self.new_block("nplog.text", expr.line, expr.col));
        let slot = self.emit_alloca_in(function_id, function, source, ty, expr)?;
        self.emit_store(function_id, function, slot.clone(), chars, expr);
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        function.blocks[source].terminator = Some(Terminator::Branch {
            condition: is_null,
            then_block: null_block,
            then_args: Vec::new(),
            else_block: merge,
            else_args: Vec::new(),
        });
        function.blocks[source].terminator_origin = origin.clone();
        self.current_block = null_block;
        let text = self.build_string_bytes(function_id, function, expr, b"(null)".to_vec())?;
        let text = self.convert(function_id, function, text, ty, expr)?;
        self.emit_store(function_id, function, slot.clone(), text, expr);
        function.blocks[null_block].terminator = Some(Terminator::Jump {
            target: merge,
            args: Vec::new(),
        });
        function.blocks[null_block].terminator_origin = origin;
        self.current_block = merge;
        self.emit_load(function_id, function, slot, ty, expr)
    }

    #[allow(clippy::too_many_arguments)]
    fn load_virtual_callee(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        selector: &str,
        recv: tuir::Operand,
        signature: &FunctionType,
    ) -> Option<tuir::Operand> {
        let npclass = self.npclass_struct_type()?;
        let npclass_ptr = self.pointer_type(npclass);
        let isa_address =
            self.emit_field_address(function_id, function, recv, 0, npclass_ptr, expr)?;
        let isa = self.emit_load(function_id, function, isa_address, npclass_ptr, expr)?;
        let vtable = self.load_instance_vtable(function_id, function, expr, isa)?;
        self.load_vtable_slot(function_id, function, expr, selector, vtable, signature)
    }

    fn load_instance_vtable(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        isa: Operand,
    ) -> Option<Operand> {
        let i8_ty = self.i8_type()?;
        let ptr_i8 = self.pointer_type(i8_ty);
        let vtable_address =
            self.emit_field_address(function_id, function, isa, 3, ptr_i8, expr)?;
        let vtable_raw = self.emit_load(function_id, function, vtable_address, ptr_i8, expr)?;
        let vtable_ty = self.vtable_struct_type()?;
        let vtable_ptr = self.pointer_type(vtable_ty);
        self.emit_ptr_cast(function_id, function, vtable_raw, vtable_ptr, expr)
    }

    #[allow(clippy::too_many_arguments)]
    fn load_vtable_slot(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        selector: &str,
        vtable: tuir::Operand,
        signature: &FunctionType,
    ) -> Option<tuir::Operand> {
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
        let callee_raw =
            self.emit_load(function_id, function, callee_address, placeholder, expr)?;
        let callee_ty = self.function_type_id(signature);
        self.emit_ptr_cast(function_id, function, callee_raw, callee_ty, expr)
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
                let origin =
                    Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
                let result = self.module.add_value(Value {
                    ty,
                    kind: ValueKind::Instruction {
                        function: function_id,
                        block,
                        index: function.blocks[block].instructions.len(),
                    },
                    origin: origin.clone(),
                });
                function.blocks[block]
                    .instructions
                    .push(Instruction::IntConvert {
                        result,
                        value: tuir::Operand::I32(0),
                        target: ty,
                        origin,
                    });
                Some(tuir::Operand::Value(result))
            }
            Some(value) if value.is_float() => {
                let block = self.current_block;
                let origin =
                    Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
                let result = self.module.add_value(Value {
                    ty,
                    kind: ValueKind::Instruction {
                        function: function_id,
                        block,
                        index: function.blocks[block].instructions.len(),
                    },
                    origin: origin.clone(),
                });
                function.blocks[block]
                    .instructions
                    .push(Instruction::IntToFloat {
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
            self.error(expr.line, expr.col, cst::i18n::tuir_ivar_name());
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
        let address =
            self.emit_field_address(function_id, function, base, index, field_ty, expr)?;
        Some((address, field_ty))
    }

    pub(super) fn emit_bridge(&mut self, surface: &mut crate::BridgeSurface) {
        let Some(model) = &self.objects else { return };
        surface.classes.extend(
            model
                .order
                .iter()
                .chain(&model.forward_classes)
                .filter(|class| class.as_str() != "tuzo_root")
                .map(|class| name_flat(class)),
        );
        surface.metadata.extend(
            model
                .order
                .iter()
                .filter(|class| model.owned.contains(*class))
                .map(|class| name_flat(class)),
        );
        let methods: Vec<_> = model
            .order
            .iter()
            .filter(|class| class.as_str() != "tuzo_root" && model.has_implementation(class))
            .flat_map(|class| {
                model.classes[class]
                    .methods
                    .iter()
                    .filter(|method| method.has_body && !method.has_variadic)
                    .cloned()
                    .map(|method| ResolvedMethod {
                        owner: class.clone(),
                        method,
                    })
            })
            .collect();
        for resolved in methods {
            let method = &resolved.method;
            let name = format!("{}_bridge", Self::method_symbol_for(&resolved));
            if self.module.functions.iter().any(|f| f.link_name() == name)
                || self.module.globals.iter().any(|g| match &g.data {
                    GlobalData::Symbol(symbol) => symbol.name == name,
                    GlobalData::Extern(symbol) => symbol.name == name,
                    _ => false,
                })
            {
                self.error(
                    method.line,
                    method.col,
                    format!("C bridge symbol conflict: `{name}`"),
                );
                continue;
            }
            let error_count = self.errors.len();
            let Some(function) = self.build_bridge_function(&resolved, &name) else {
                if error_count == self.errors.len() {
                    self.error(
                        method.line,
                        method.col,
                        format!("cannot lower C bridge `{name}`"),
                    );
                }
                continue;
            };
            self.module.functions[function.0] = function.1;
            surface.methods.push(crate::BridgeMethod {
                name,
                class: name_flat(&resolved.owner),
                is_class: method.is_class,
                result: method.return_type.clone(),
                params: method.params.clone(),
            });
        }
    }

    fn build_bridge_function(
        &mut self,
        resolved: &ResolvedMethod,
        name: &str,
    ) -> Option<(usize, Function)> {
        let method = &resolved.method;
        let (line, col) = (method.line, method.col);
        let expr = AstExpr {
            kind: ast::AstExprKind::VarRef,
            data: AstExprData::VarRef {
                name: name.into(),
                sym: None,
            },
            expr_type: None,
            line,
            col,
            end_line: method.end_line,
            end_col: method.end_col,
        };
        let origin = Some(self.synthetic_origin(line, col));
        let callee = self.method_function(resolved)?;
        let signature = self.module.functions[callee].signature.clone();
        let mut bridge_signature = signature.clone();
        // Clang Targets/AArch64.cpp, classifyArgumentType and classifyReturnType:
        // the public signature is classified separately from the method call.
        // Both use normal C ABI lowering, including narrow integer extension.
        bridge_signature.params.drain(..2);
        if !method.is_class {
            bridge_signature.params.insert(0, signature.params[0]);
        }
        let function_id = self.module.functions.len();
        let mut function = Function {
            external: None,
            linkage: Linkage::External,
            name: name.into(),
            params: bridge_signature
                .params
                .iter()
                .enumerate()
                .map(|(index, &ty)| {
                    self.module.add_value(Value {
                        ty,
                        kind: ValueKind::Parameter {
                            function: function_id,
                            index,
                            noalias: false,
                        },
                        origin: origin.clone(),
                    })
                })
                .collect(),
            signature: bridge_signature,
            blocks: vec![self.new_block("entry", line, col)],
            origin: origin.clone(),
        };
        // Reserve the index before declaring any runtime functions from the body.
        self.module.functions.push(function.clone());
        self.current_block = 0;
        let receiver = if method.is_class {
            let class = self.class_global(&resolved.owner, line, col)?;
            self.emit_global_address(
                function_id,
                &mut function,
                class,
                signature.params[0],
                &expr,
            )?
        } else {
            let receiver = Operand::Value(function.params[0]);
            let null =
                self.emit_null_pointer(function_id, &mut function, signature.params[0], &expr)?;
            let is_nil = self.compare(
                function_id,
                &mut function,
                receiver.clone(),
                null,
                false,
                &expr,
            )?;
            function
                .blocks
                .push(self.new_block("bridge.nil", line, col));
            function
                .blocks
                .push(self.new_block("bridge.dispatch", line, col));
            function.blocks[0].terminator = Some(Terminator::Branch {
                condition: is_nil,
                then_block: 1,
                then_args: Vec::new(),
                else_block: 2,
                else_args: Vec::new(),
            });
            function.blocks[0].terminator_origin = origin.clone();
            self.current_block = 1;
            let zero = if signature.result == 0 {
                None
            } else if self.is_struct_value(signature.result) {
                let slot = self.emit_alloca(function_id, &mut function, signature.result, &expr)?;
                if !self.zero_aggregate_slot(
                    function_id,
                    &mut function,
                    &slot,
                    signature.result,
                    &expr,
                ) {
                    return None;
                }
                Some(self.emit_load(function_id, &mut function, slot, signature.result, &expr)?)
            } else {
                Some(self.zero_value(function_id, &mut function, signature.result, &expr)?)
            };
            function.blocks[1].terminator = Some(Terminator::Return(zero));
            function.blocks[1].terminator_origin = origin.clone();
            self.current_block = 2;
            receiver
        };
        let selector = self.sel_value(function_id, &mut function, &method.selector, &expr)?;
        let mut args = vec![receiver.clone(), selector];
        args.extend(
            function
                .params
                .iter()
                .skip(usize::from(!method.is_class))
                .map(|&p| Operand::Value(p)),
        );
        // Native class sends use the statically selected implementation with
        // its class metadata receiver. Instance sends share the normal slot ABI.
        let result = if method.is_class || method.direct {
            self.emit_method_call(
                function_id,
                &mut function,
                resolved,
                args,
                signature.result,
                &expr,
            )?
        } else {
            let target = self.load_virtual_callee(
                function_id,
                &mut function,
                &expr,
                &method.selector,
                receiver,
                &signature,
            )?;
            self.emit_call_indirect(
                function_id,
                &mut function,
                target,
                args,
                signature.result,
                &expr,
            )?
        };
        if self.checked_eh {
            let flag = self.build_bridge_eh_flag(function_id, &mut function, &expr)?;
            let failure = function.blocks.len();
            let success = failure + 1;
            function
                .blocks
                .push(self.new_block("bridge.uncaught", line, col));
            function
                .blocks
                .push(self.new_block("bridge.return", line, col));
            let dispatch = &mut function.blocks[self.current_block];
            dispatch.terminator = Some(Terminator::Branch {
                condition: flag,
                then_block: failure,
                then_args: Vec::new(),
                else_block: success,
                else_args: Vec::new(),
            });
            dispatch.terminator_origin = origin.clone();
            self.current_block = failure;
            let uncaught = self.declare_external_call("tuzo_eh_uncaught", vec![], 0);
            self.emit_call(
                function_id,
                &mut function,
                uncaught,
                vec![],
                origin.clone()?,
            );
            function.blocks[failure].terminator = Some(Terminator::Unreachable);
            function.blocks[failure].terminator_origin = origin.clone();
            self.current_block = success;
        }
        let block = &mut function.blocks[self.current_block];
        block.terminator = Some(Terminator::Return(result));
        block.terminator_origin = origin;
        Some((function_id, function))
    }

    fn build_bridge_eh_flag(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
    ) -> Option<Operand> {
        let name = "__tuzo_eh_flag";
        let existing = self
            .module
            .globals
            .iter()
            .position(|global| match &global.data {
                GlobalData::Extern(symbol) => symbol.name == name,
                GlobalData::Symbol(symbol) => symbol.name == name,
                _ => false,
            });
        let ty = self.intern_type(Type::CInt);
        let global = existing.unwrap_or_else(|| {
            let index = self.module.globals.len();
            self.module.globals.push(Global {
                data: GlobalData::Extern(tuir::ExternGlobal {
                    name: name.into(),
                    ty,
                    weak: false,
                    thread_local: !self.freestanding,
                }),
                origin: None,
            });
            index
        });
        let pointer = self.pointer_type(ty);
        let address = self.emit_global_address(function_id, function, global, pointer, expr)?;
        let value = self.emit_load(function_id, function, address, ty, expr)?;
        self.to_bool(function_id, function, value, expr)
    }

    // ── method bodies ──────────────────────────────────────────────────────

    pub(crate) fn build_method_bodies(&mut self, unit: &ast::AstUnit) {
        self.build_method_bodies_in(&unit.decls);
        let Some(model) = &mut self.objects else {
            return;
        };
        let synthesized: Vec<_> = model
            .order
            .iter()
            .map(|class| {
                let info = model.classes.get_mut(class).unwrap();
                (class.clone(), std::mem::take(&mut info.synthesized_methods))
            })
            .collect();
        for (class, methods) in synthesized {
            for method in methods {
                let (selector, body) = method;
                if let Some(resolved) = self.resolve_method(&class, &selector, false) {
                    self.build_method_body(&class, resolved, &body);
                }
            }
        }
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
                    if *is_implementation {
                        if let Some(class) = decl.name.clone() {
                            let owned = self
                                .objects
                                .as_ref()
                                .is_some_and(|model| model.has_implementation(&class));
                            if owned || *is_category {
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
        let Some(selector) = decl.name.clone() else {
            return;
        };
        let Some(resolved) = self.resolve_method(class, &selector, *is_class_method) else {
            return;
        };
        self.build_method_body(class, resolved, body);
    }

    fn build_method_body(&mut self, class: &str, resolved: ResolvedMethod, body: &AstStmt) {
        let MethodInfo {
            line,
            col,
            end_line,
            end_col,
            ..
        } = resolved.method;
        let origin = self.node_origin(line, col, end_line, end_col);
        let symbol = Self::method_symbol_for(&resolved);
        let function_id = self
            .objects
            .as_ref()
            .and_then(|model| model.method_fns.get(&symbol).copied());
        let Some(function_id) = function_id else {
            return;
        };
        let signature = self.module.functions[function_id].signature.clone();
        let result = signature.result;
        let receiver_ty = signature.params[0];
        let mut parameter_values = Vec::with_capacity(signature.params.len());
        for (index, ty) in signature.params.iter().enumerate() {
            let value = self.module.add_value(Value {
                ty: *ty,
                kind: ValueKind::Parameter {
                    function: function_id,
                    index,
                    noalias: false,
                },
                origin: Some(origin.clone()),
            });
            parameter_values.push(value);
        }
        let mut names = HashMap::new();
        if let Some(cmd) = parameter_values.get(1) {
            names.insert("_cmd".to_string(), *cmd);
        }
        // A method parameter that the body writes needs an alloca slot; the
        // remaining parameters stay as SSA values.
        let written_params = crate::stmt_written_params(body);
        for (offset, (_, name)) in resolved.method.params.iter().enumerate() {
            if let Some(name) = name {
                if written_params.contains(name) {
                    continue;
                }
                if let Some(value) = parameter_values.get(offset + 2) {
                    names.insert(name.clone(), *value);
                }
            }
        }
        if let Some(tail) = &resolved.method.typed_variadic {
            let fixed = resolved.method.params.len() + 2;
            if let (Some(pointer), Some(count)) = (
                parameter_values.get(fixed),
                parameter_values.get(fixed + 1),
            ) {
                names.insert(tail.name.clone(), *pointer);
                names.insert(format!("__tuzo_tail_count_{}", tail.name), *count);
            }
        }
        let mut function = Function {
            external: None,
            linkage: if resolved.method.direct || resolved.method.has_local_final_body() {
                Linkage::Internal
            } else {
                Linkage::Weak
            },
            name: symbol,
            signature,
            params: parameter_values,
            blocks: vec![tuir::Block {
                name: "entry".into(),
                params: Vec::new(),
                instructions: Vec::new(),
                terminator: None,
                origin: Some(self.node_origin(body.line, body.col, body.end_line, body.end_col)),
                terminator_origin: None,
            }],
            origin: Some(origin.clone()),
        };
        let mut locals = HashMap::new();
        self.current_block = 0;
        self.control_targets.clear();
        self.label_blocks.clear();
        self.defined_labels.clear();
        self.goto_origins.clear();
        self.goto_cleanup_edges.clear();
        self.label_cleanup_states.clear();
        self.switch_labels.clear();
        let receiver = AstExpr {
            kind: ast::AstExprKind::Self_,
            data: AstExprData::VarRef {
                name: "self".into(),
                sym: None,
            },
            expr_type: None,
            line,
            col,
            end_line,
            end_col,
        };
        let slot = self
            .emit_alloca(function_id, &mut function, receiver_ty, &receiver)
            .unwrap();
        let incoming = Operand::Value(function.params[0]);
        self.emit_store(
            function_id,
            &mut function,
            slot.clone(),
            incoming,
            &receiver,
        );
        locals.insert("self".into(), (slot, receiver_ty));
        for (offset, (_, name)) in resolved.method.params.iter().enumerate() {
            let Some(name) = name else { continue };
            if !written_params.contains(name) {
                continue;
            }
            let index = offset + 2;
            let Some(ty) = function.signature.params.get(index).copied() else {
                continue;
            };
            let slot = self
                .emit_alloca(function_id, &mut function, ty, &receiver)
                .unwrap();
            let incoming = Operand::Value(function.params[index]);
            self.emit_store(
                function_id,
                &mut function,
                slot.clone(),
                incoming,
                &receiver,
            );
            locals.insert(name.clone(), (slot, ty));
        }
        let previous_class = self.current_method_class.replace(class.to_string());
        let previous_variadic = std::mem::replace(
            &mut self.current_function_variadic,
            function.signature.variadic,
        );
        let previous_fixed_params = std::mem::replace(
            &mut self.current_fixed_params,
            resolved
                .method
                .params
                .iter()
                .filter_map(|(_, name)| name.clone())
                .collect(),
        );
        let built = self.build_stmt(function_id, &mut function, 0, body, &mut names, &mut locals);
        self.current_method_class = previous_class;
        self.current_function_variadic = previous_variadic;
        self.current_fixed_params = previous_fixed_params;
        if !built {
            return;
        }
        if !self.finish_labels() || !self.resolve_goto_cleanup_edges(&mut function) {
            return;
        }
        if result == 0 && function.blocks[self.current_block].terminator.is_none() {
            function.blocks[self.current_block].terminator = Some(Terminator::Return(None));
            function.blocks[self.current_block].terminator_origin =
                Some(self.node_origin(body.line, body.col, body.end_line, body.end_col));
        }
        self.terminate_unreachable(&mut function, body.line, body.col);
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
        self.hoist_allocas(function_id, &mut function);
        self.module.functions[function_id] = function;
    }

    // ── metadata ───────────────────────────────────────────────────────────

    pub(crate) fn emit_object_metadata(&mut self) {
        let classes: Vec<String> = self
            .objects
            .as_ref()
            .map(|model| {
                let mut selected: HashSet<String> = model
                    .order
                    .iter()
                    .filter(|name| {
                        model.classes.get(*name).is_some_and(|info| {
                            !info.metadata_suppressed
                                && (info.implemented_here
                                    || (info.local_declaration
                                        && model.local_references.contains(*name)))
                        })
                    })
                    .cloned()
                    .collect();
                loop {
                    let mut added = false;
                    let current: Vec<String> = selected.iter().cloned().collect();
                    for name in current {
                        let Some(super_name) = model
                            .classes
                            .get(&name)
                            .and_then(|info| info.super_name.clone())
                        else {
                            continue;
                        };
                        if model
                            .classes
                            .get(&super_name)
                            .is_some_and(|info| info.local_declaration)
                            && selected.insert(super_name)
                        {
                            added = true;
                        }
                    }
                    if !added {
                        break;
                    }
                }
                model
                    .order
                    .iter()
                    .filter(|name| selected.contains(*name))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        for class in classes {
            self.emit_class_metadata(&class);
        }
        if !self.emit_c {
            let categories: Vec<_> = self
                .objects
                .as_ref()
                .map(|model| {
                    model
                        .order
                        .iter()
                        .filter_map(|name| model.classes.get(name))
                        .filter(|info| info.has_category_impl)
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            for info in &categories {
                self.emit_category_protocol_registration(info);
            }
        }
    }

    fn ivar_dealloc(
        &mut self,
        class: &str,
        dealloc: Option<usize>,
        line: usize,
        col: usize,
    ) -> Option<usize> {
        let layout = self.class_struct_id(class, line, col)?;
        let Type::Struct { fields, .. } = &self.module.types[layout] else {
            return dealloc;
        };
        let strong_fields: Vec<_> = if self.local_arc && !self.emit_c {
            let model = self.objects.as_ref()?;
            let mut owners = Vec::new();
            let mut current = Some(class);
            while let Some(name) = current {
                let owner = model.classes.get(name)?;
                current = owner.super_name.as_deref();
                owners.push(owner);
            }
            let mut offset = 2;
            let mut owned = Vec::new();
            // Swift SILGenDestructor.cpp, emitClassMemberDestruction scopes cleanup to each declaring class.
            // Clang CGObjC.cpp, emitCXXDestructMethod destroys ivars in reverse declaration order.
            for owner in owners.into_iter().rev() {
                let end = offset + owner.ivars.len();
                let manual = owner.methods.iter().any(|method| {
                    !method.is_class
                        && method.selector == "dealloc"
                        && (method.has_body || !model.defines_metadata(&owner.name))
                });
                if owner.arc_cleanup || !manual {
                    for index in (offset..end).rev() {
                        if model.strong_ivars.contains(&(layout, index)) {
                            owned.push((index, fields[index].ty));
                        }
                    }
                }
                offset = end;
            }
            owned
        } else {
            Vec::new()
        };
        let weak_fields: Vec<_> = fields
            .iter()
            .enumerate()
            .filter(|(index, _)| {
                self.objects
                    .as_ref()
                    .unwrap()
                    .weak_ivars
                    .contains(&(layout, *index))
            })
            .map(|(index, field)| (index, field.ty))
            .collect();
        let block_fields: Vec<_> = fields
            .iter()
            .enumerate()
            .rev()
            .filter(|_| self.local_arc && !self.emit_c)
            .filter_map(|(index, field)| Some((index, field.ty, self.block_field_type(field.ty)?)))
            .collect();
        if strong_fields.is_empty() && weak_fields.is_empty() && block_fields.is_empty() {
            return dealloc;
        }
        let receiver_ty = self.pointer_type(layout);
        let sel_ty = self.sel_struct_type()?;
        let origin = self.synthetic_origin(line, col);
        let mut function = Function {
            external: None,
            linkage: Linkage::Internal,
            name: format!("__tuzo_ivar_dealloc.{}", class),
            signature: FunctionType {
                params: vec![receiver_ty, sel_ty],
                result: 0,
                result_ownership: tuir::ResultOwnership::Unspecified,
                variadic: false,
            },
            params: Vec::new(),
            blocks: vec![tuir::Block {
                name: "entry".into(),
                params: Vec::new(),
                instructions: Vec::new(),
                terminator: Some(Terminator::Return(None)),
                origin: Some(origin.clone()),
                terminator_origin: Some(origin.clone()),
            }],
            origin: Some(origin.clone()),
        };
        let expr = AstExpr {
            kind: AstExprKind::Self_,
            data: AstExprData::VarRef {
                name: "self".into(),
                sym: None,
            },
            expr_type: None,
            line,
            col,
            end_line: 0,
            end_col: 0,
        };
        let id = self.module.functions.len();
        self.module.functions.push(function.clone());
        for (index, ty) in function.signature.params.iter().copied().enumerate() {
            function.params.push(self.module.add_value(Value {
                ty,
                kind: ValueKind::Parameter {
                    function: id,
                    index,
                    noalias: false,
                },
                origin: Some(origin.clone()),
            }));
        }
        let receiver = Operand::Value(function.params[0]);
        self.current_block = 0;
        if let Some(callee) = dealloc {
            let ty = self.module.functions[callee].signature.params[0];
            let this = self.emit_ptr_cast(id, &mut function, receiver.clone(), ty, &expr)?;
            let selector = Operand::Value(function.params[1]);
            self.emit_call(
                id,
                &mut function,
                callee,
                vec![this, selector],
                origin.clone(),
            );
        }
        if !strong_fields.is_empty() {
            let object = self.object_pointer_type(line, col)?;
            let release = self.declare_external_call("tuzo_release", vec![object], 0);
            for (index, ty) in strong_fields {
                let address =
                    self.emit_field_address(id, &mut function, receiver.clone(), index, ty, &expr)?;
                let value = self.emit_load(id, &mut function, address, ty, &expr)?;
                let value = self.emit_ptr_cast(id, &mut function, value, object, &expr)?;
                self.emit_call(id, &mut function, release, vec![value], origin.clone());
            }
        }
        for (index, ty) in weak_fields {
            let address =
                self.emit_field_address(id, &mut function, receiver.clone(), index, ty, &expr)?;
            self.unregister_weak_slot(id, &mut function, address, &expr)?;
        }
        // CGObjC.cpp, emitCXXDestructMethod destroys owning ivars in reverse order.
        for (index, field_ty, (element, count)) in block_fields {
            if count == 0 {
                continue;
            }
            let address = self.emit_field_address(
                id,
                &mut function,
                receiver.clone(),
                index,
                field_ty,
                &expr,
            )?;
            if field_ty == element {
                let value = self.emit_load(id, &mut function, address, element, &expr)?;
                self.release_block(id, &mut function, value, &expr)?;
                continue;
            }
            let pointer = self.pointer_type(element);
            let first = self.emit_ptr_cast(id, &mut function, address, pointer, &expr)?;
            let size_ty = self.intern_type(Type::CULong);
            let count =
                self.emit_int_const(id, &mut function, size_ty, count.to_string(), &expr)?;
            let one = self.emit_int_const(id, &mut function, size_ty, "1".into(), &expr)?;
            let zero = self.emit_int_const(id, &mut function, size_ty, "0".into(), &expr)?;
            let body = function.blocks.len();
            let exit = body + 1;
            function
                .blocks
                .push(self.new_block("block.destroy.array", line, col));
            function
                .blocks
                .push(self.new_block("block.destroy.end", line, col));
            let counter = self.emit_alloca_in(id, &mut function, 0, size_ty, &expr)?;
            self.emit_store(id, &mut function, counter.clone(), count, &expr);
            function.blocks[self.current_block].terminator = Some(Terminator::Jump {
                target: body,
                args: Vec::new(),
            });
            function.blocks[self.current_block].terminator_origin = Some(origin.clone());
            self.current_block = body;
            let remaining = self.emit_load(id, &mut function, counter.clone(), size_ty, &expr)?;
            let next = self.emit_int_bin(
                id,
                &mut function,
                tuir::IntBinOp::Sub,
                remaining,
                one,
                size_ty,
                &expr,
            )?;
            self.emit_store(id, &mut function, counter, next.clone(), &expr);
            let address =
                self.emit_ptr_offset(id, &mut function, &expr, first, pointer, next.clone())?;
            let value = self.emit_load(id, &mut function, address, element, &expr)?;
            self.release_block(id, &mut function, value, &expr)?;
            let condition = self.emit_int_cmp(
                id,
                &mut function,
                tuir::IntCmpOp::Ne,
                next.clone(),
                zero,
                size_ty,
                &expr,
            )?;
            function.blocks[body].terminator = Some(Terminator::Branch {
                condition,
                then_block: body,
                then_args: Vec::new(),
                else_block: exit,
                else_args: Vec::new(),
            });
            function.blocks[body].terminator_origin = Some(origin.clone());
            self.current_block = exit;
        }
        function.blocks[self.current_block].terminator = Some(Terminator::Return(None));
        function.blocks[self.current_block].terminator_origin = Some(origin);
        self.module.functions[id] = function;
        Some(id)
    }

    fn emit_kvc_table(&mut self, class: &ClassInfo) -> Option<usize> {
        let model = self.objects.as_ref()?;
        if self.emit_c || !model.has_class("NPPredicate") {
            return None;
        }
        let getters: Vec<_> = class
            .methods
            .iter()
            .filter_map(|method| {
                if method.is_class
                    || method.has_variadic
                    || method.typed_variadic.is_some()
                    || method.async_or_throwing
                    || !method.params.is_empty()
                    || !method.has_body
                    || matches!(
                        method.selector.as_str(),
                        "init"
                            | "copy"
                            | "mutableCopy"
                            | "retain"
                            | "release"
                            | "autorelease"
                            | "dealloc"
                            | "class"
                            | "description"
                            | "hash"
                            | "self"
                    )
                {
                    return None;
                }
                let symbol = method_symbol(&class.name, &method.selector, false);
                let &getter = model.method_fns.get(&symbol)?;
                (!self.module.functions[getter].blocks.is_empty()).then_some((method, getter))
            })
            .collect();
        let mut entries = Vec::new();
        let mut callback = None;
        for (method, getter) in getters {
            if let Some(wrapper) = self.emit_kvc_getter(&class.name, method, getter) {
                callback = Some(wrapper);
                let origin = Some(self.origin(method.line, method.col));
                let key = self.c_string_global(&method.selector, origin);
                entries.push(GlobalItem::Aggregate(vec![
                    GlobalItem::Address(GlobalRef::Global(key)),
                    GlobalItem::Address(GlobalRef::Function(wrapper)),
                ]));
            }
        }
        let callback = self.module.functions[callback?].signature.clone();
        let byte = self.i8_type()?;
        let key_ty = self.pointer_type(byte);
        let callback_ty = self.intern_type(Type::Function(callback));
        let element = self.intern_type(Type::Struct {
            name: "__tuzo_kvc_entry".into(),
            is_union: false,
            packed: false,
            align: None,
            fields: vec![
                StructField {
                    name: "key".into(),
                    ty: key_ty,
                    bit_width: None,
                    align: None,
                },
                StructField {
                    name: "get".into(),
                    ty: callback_ty,
                    bit_width: None,
                    align: None,
                },
            ],
        });
        entries.push(GlobalItem::Zero);
        let ty = self.intern_type(Type::Array {
            element,
            length: entries.len() as u64,
        });
        let id = self.module.globals.len();
        // Clang CodeGenModule.cpp, EmitGlobalVarDefinition preserves aggregate address constants.
        self.module.globals.push(Global {
            data: GlobalData::Symbol(GlobalSymbol {
                name: format!("__tuzo_kvc.{}", class.name),
                ty,
                linkage: Linkage::Internal,
                thread_local: false,
                align: None,
                init: entries,
            }),
            origin: Some(self.synthetic_origin(class.line, class.col)),
        });
        Some(id)
    }

    fn emit_kvc_getter(
        &mut self,
        class: &str,
        method: &MethodInfo,
        getter: usize,
    ) -> Option<usize> {
        let signature = self.module.functions[getter].signature.clone();
        let result_ty = &self.module.types[signature.result];
        let factory_selector = match result_ty {
            _ if self.is_object_pointer(signature.result) => None,
            Type::Bool => Some("numberWithBool:"),
            Type::BitInt { bits, .. } if *bits > 64 => return None,
            _ if result_ty.is_integer() => Some("numberWithLongLong:"),
            _ if result_ty.is_float() => Some("numberWithDouble:"),
            _ => return None,
        };
        let (line, col) = (method.line, method.col);
        let boxing = if let Some(selector) = factory_selector {
            let factory = self.resolve_method("NPNumber", selector, true)?;
            let factory = self.method_function(&factory)?;
            let class = self.class_global("NPNumber", line, col)?;
            Some((selector, factory, class))
        } else {
            None
        };
        let object = self.object_pointer_type(line, col)?;
        let origin = self.synthetic_origin(line, col);
        let expr = AstExpr {
            kind: AstExprKind::Self_,
            data: AstExprData::VarRef {
                name: "self".into(),
                sym: None,
            },
            expr_type: None,
            line,
            col,
            end_line: method.end_line,
            end_col: method.end_col,
        };
        let id = self.module.functions.len();
        let receiver = self.module.add_value(Value {
            ty: object,
            kind: ValueKind::Parameter {
                function: id,
                index: 0,
                noalias: false,
            },
            origin: Some(origin.clone()),
        });
        let mut function = Function {
            external: None,
            linkage: Linkage::Internal,
            name: format!("__tuzo_kvc_get.{class}.{}", method.key),
            signature: FunctionType {
                params: vec![object],
                result: object,
                result_ownership: tuir::ResultOwnership::Unspecified,
                variadic: false,
            },
            params: vec![receiver],
            blocks: vec![tuir::Block {
                name: "entry".into(),
                params: Vec::new(),
                instructions: Vec::new(),
                terminator: None,
                origin: Some(origin.clone()),
                terminator_origin: Some(origin.clone()),
            }],
            origin: Some(origin.clone()),
        };
        self.current_block = 0;
        let receiver = self.emit_ptr_cast(
            id,
            &mut function,
            Operand::Value(receiver),
            signature.params[0],
            &expr,
        )?;
        let selector = self.sel_value(id, &mut function, &method.selector, &expr)?;
        // Clang CGCall.cpp, CodeGenFunction::EmitCall lowers the call with the callee's ABI.
        let mut result = self.emit_call(
            id,
            &mut function,
            getter,
            vec![receiver, selector],
            origin.clone(),
        )?;
        if let Some((selector, factory, class)) = boxing {
            let params = self.module.functions[factory].signature.params.clone();
            let receiver = self.emit_global_address(id, &mut function, class, params[0], &expr)?;
            let selector = self.sel_value(id, &mut function, selector, &expr)?;
            let value = self.convert(id, &mut function, result, params[2], &expr)?;
            result = self.emit_call(
                id,
                &mut function,
                factory,
                vec![receiver, selector, value],
                origin,
            )?;
        }
        let result = self.emit_ptr_cast(id, &mut function, result, object, &expr)?;
        function.blocks[0].terminator = Some(Terminator::Return(Some(result)));
        self.module.functions.push(function);
        Some(id)
    }

    fn emit_ivar_initializer(&mut self, class: &ClassInfo) -> Option<usize> {
        if !class.implemented_here || class.ivar_initializers.is_empty() {
            return None;
        }
        let (line, col) = (class.line, class.col);
        let root = self.root_class_name().unwrap_or_else(|| class.name.clone());
        let root_layout = self.class_struct_id(&root, line, col)?;
        let receiver_ty = self.pointer_type(root_layout);
        let origin = self.synthetic_origin(line, col);
        let id = self.module.functions.len();
        let receiver = self.module.add_value(Value {
            ty: receiver_ty,
            kind: ValueKind::Parameter {
                function: id,
                index: 0,
                noalias: false,
            },
            origin: Some(origin.clone()),
        });
        let mut function = Function {
            external: None,
            linkage: Linkage::Internal,
            name: format!("__tuzo_init_instance.{}", class.name),
            signature: FunctionType {
                params: vec![receiver_ty],
                result: 0,
                result_ownership: tuir::ResultOwnership::Unspecified,
                variadic: false,
            },
            params: vec![receiver],
            blocks: vec![self.new_block("entry", line, col)],
            origin: Some(origin.clone()),
        };
        self.module.functions.push(function.clone());
        self.current_block = 0;
        let names = HashMap::from([("self".into(), receiver)]);
        let locals = HashMap::new();
        let previous_class = self.current_method_class.replace(class.name.clone());
        // CGObjC.cpp, GenerateObjCCtorDtorMethod emits each initializer into its own ivar.
        let built = class.ivar_initializers.iter().all(|(ivar, value)| {
            let at_initializer = |kind, data| AstExpr {
                kind,
                data,
                expr_type: None,
                line: value.line,
                col: value.col,
                end_line: value.end_line,
                end_col: value.end_col,
            };
            let receiver = at_initializer(
                AstExprKind::Self_,
                AstExprData::VarRef {
                    name: "self".into(),
                    sym: None,
                },
            );
            let target = at_initializer(
                AstExprKind::IvarRef,
                AstExprData::IvarRef {
                    ivar: Some(ivar.clone()),
                    cls: Some(class.name.clone()),
                    obj: Box::new(receiver),
                },
            );
            let assignment = at_initializer(
                AstExprKind::Assign,
                AstExprData::Assign {
                    target: Box::new(target),
                    value: Box::new(value.clone()),
                },
            );
            self.build_discarded_expr(id, &mut function, &assignment, &names, &locals)
        });
        self.current_method_class = previous_class;
        if !built {
            return None;
        }
        let block = &mut function.blocks[self.current_block];
        block.terminator = Some(Terminator::Return(None));
        block.terminator_origin = Some(origin);
        self.hoist_allocas(id, &mut function);
        self.module.functions[id] = function;
        Some(id)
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
                    Some(super_global) => {
                        init.push(GlobalItem::Address(GlobalRef::Global(super_global)))
                    }
                    None => return,
                },
                None => init.push(GlobalItem::Zero),
            }
            let Some(size) = self
                .class_struct_id(class, line, col)
                .and_then(|struct_ty| self.struct_size(struct_ty))
            else {
                self.error(
                    line,
                    col,
                    format!("cannot compute instance size for class `{class}`"),
                );
                return;
            };
            init.push(GlobalItem::I64(size as u64));
            init.push(GlobalItem::Address(GlobalRef::Global(vtable_global)));
            let (protocols, protocol_count) = if self.emit_c {
                (GlobalItem::Zero, 0)
            } else {
                self.class_protocols(&info).unwrap_or((GlobalItem::Zero, 0))
            };
            while init.len() < field_count {
                let item = if init.len() == 5 {
                    protocols.clone()
                } else if init.len() == 6 {
                    GlobalItem::I32(protocol_count as i32)
                } else if init.len() == 7 {
                    let dealloc =
                        self.resolve_method_key(class, "dealloc")
                            .filter(|resolved| {
                                resolved.method.has_body
                                    || !self.objects.as_ref().is_some_and(|model| {
                                        model.defines_metadata(&resolved.owner)
                                    })
                            })
                            .and_then(|resolved| self.method_function(&resolved));
                    self.ivar_dealloc(class, dealloc, line, col)
                        .map_or(GlobalItem::Zero, |id| {
                            GlobalItem::Address(GlobalRef::Function(id))
                        })
                } else if init.len() == 8 {
                    self.emit_kvc_table(&info).map_or(GlobalItem::Zero, |id| {
                        GlobalItem::Address(GlobalRef::Global(id))
                    })
                } else if init.len() == 9 {
                    self.emit_ivar_initializer(&info)
                        .map_or(GlobalItem::Zero, |id| {
                            GlobalItem::Address(GlobalRef::Function(id))
                        })
                } else {
                    GlobalItem::Zero
                };
                init.push(item);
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
                    let owner_defines_metadata = self
                        .objects
                        .as_ref()
                        .is_some_and(|model| model.defines_metadata(&resolved.owner));
                    if owner_defines_metadata
                        && !resolved.method.has_body
                        && !resolved.method.category
                    {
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
            symbol.init = vec![GlobalItem::I64(0), GlobalItem::I64(0), GlobalItem::Zero];
            symbol.init.extend(slot_items);
        }
        self.module.globals[vtable_global].origin = origin;
    }
}

fn collect_protocols(decls: &[AstDecl], protocols: &mut HashMap<String, AstDecl>) {
    for decl in decls {
        match &decl.data {
            AstDeclData::Protocol { .. } => {
                if let Some(name) = &decl.name {
                    protocols.insert(name.clone(), decl.clone());
                }
            }
            AstDeclData::Namespace(children) => collect_protocols(children, protocols),
            _ => {}
        }
    }
}

fn collect_forward_classes(decls: &[AstDecl], names: &mut HashSet<String>) {
    for decl in decls {
        match &decl.data {
            AstDeclData::ForwardClass { names: declared } => names.extend(declared.iter().cloned()),
            AstDeclData::Namespace(decls) => collect_forward_classes(decls, names),
            _ => {}
        }
    }
}

fn collect_classes(
    decls: &[AstDecl],
    options: &ObjectOptions,
    builder: &mut Builder<'_>,
    classes: &mut HashMap<String, ClassInfo>,
    order: &mut Vec<String>,
    namespaced: bool,
) {
    for decl in decls {
        match &decl.data {
            AstDeclData::Class {
                super_name,
                methods,
                ivars,
                properties,
                impl_vars,
                protocols,
                is_implementation,
                is_category,
                ..
            } => {
                let Some(name) = decl.name.clone() else {
                    continue;
                };
                if let Some(member) = impl_vars.iter().find(|member| {
                    builder.emit_c
                        || !matches!(
                            member.data,
                            AstDeclData::Variable {
                                is_static: true,
                                is_weak: false,
                                ..
                            } | AstDeclData::Function { .. }
                                | AstDeclData::Typedef { .. }
                                | AstDeclData::Aggregate { .. }
                        )
                }) {
                    let kind = match member.data {
                        AstDeclData::Ivar { .. }
                        | AstDeclData::Variable {
                            is_static: false, ..
                        } => "instance variable",
                        AstDeclData::Variable { is_weak: true, .. } => "weak static variable",
                        AstDeclData::Variable { .. } => "static variable",
                        AstDeclData::Function { .. } => "C helper function",
                        _ => "declaration",
                    };
                    builder.error(
                        member.line,
                        member.col,
                        format!("{kind} in `@implementation {name}` is outside the O1 slice"),
                    );
                    continue;
                }
                if builder.emit_c
                    && *is_implementation
                    && !*is_category
                    && !options.owned_classes.contains(&name)
                {
                    builder.error(
                        decl.line,
                        decl.col,
                        format!("`@implementation {name}` is outside this TU's owner set; the O1 slice requires declaration-only Foundation (`#import <Foundation/Foundation.htu>`)"),
                    );
                    continue;
                }
                let (file, _) = builder.source_map.locate(decl.line);
                let entry = classes.entry(name.clone()).or_insert_with(|| ClassInfo {
                    name: name.clone(),
                    super_name: None,
                    ivars: Vec::new(),
                    ivar_initializers: Vec::new(),
                    methods: Vec::new(),
                    properties: Vec::new(),
                    synthesized_methods: Vec::new(),
                    implemented_here: false,
                    arc_cleanup: false,
                    protocols: Vec::new(),
                    has_category_impl: false,
                    imported_interface: false,
                    implementation_ivar: None,
                    local_declaration: false,
                    metadata_suppressed: decl
                        .attributes
                        .iter()
                        .any(|attribute| attribute == "__tuzo_value_no_class_metadata"),
                    foundation: false,
                    line: decl.line,
                    col: decl.col,
                });
                entry.metadata_suppressed |= decl
                    .attributes
                    .iter()
                    .any(|attribute| attribute == "__tuzo_value_no_class_metadata");
                if !*is_category && !*is_implementation {
                    entry.arc_cleanup |= decl.std_attributes.iter().flat_map(|group| &group.items)
                        .any(|attr| attr.namespace.as_deref() == Some("tuzo") && attr.name == "arc_cleanup");
                }
                if !*is_category && file.contains("/Foundation/") {
                    entry.foundation = true;
                }
                if entry.super_name.is_none() {
                    entry.super_name = super_name.clone();
                }
                if *is_implementation && !*is_category {
                    entry.implemented_here = true;
                }
                entry.has_category_impl |= *is_implementation && *is_category;
                for protocol in protocols {
                    if !entry.protocols.contains(protocol) {
                        entry.protocols.push(protocol.clone());
                    }
                }
                let imported_declaration = !*is_implementation
                    && !file.is_empty()
                    && file != builder.filename
                    && !file.ends_with(&builder.filename)
                    && !builder.filename.ends_with(&file);
                entry.imported_interface |= !*is_category
                    && !*is_implementation
                    && (imported_declaration
                        || decl.attributes.iter().any(|attr| attr == "__tuzo_export"));
                if *is_implementation {
                    entry.implementation_ivar = ivars.first().map(|ivar| (ivar.line, ivar.col));
                }
                for ivar in ivars {
                    if let AstDeclData::Ivar {
                        ivar_type,
                        is_weak,
                        initializer,
                        ..
                    } = &ivar.data
                    {
                        let Some(ivar_name) = ivar.name.clone() else {
                            continue;
                        };
                        let Some(ty) = ivar_type.as_deref().cloned() else {
                            builder.error(
                                ivar.line,
                                ivar.col,
                                format!("ivar `{ivar_name}` has no type"),
                            );
                            continue;
                        };
                        if !entry.ivars.iter().any(|known| known.name == ivar_name) {
                            if let Some(initializer) = initializer {
                                entry
                                    .ivar_initializers
                                    .push((ivar_name.clone(), (**initializer).clone()));
                            }
                            entry.ivars.push(IvarInfo {
                                name: ivar_name,
                                ty,
                                is_weak: *is_weak,
                            });
                        }
                    }
                }
                if !imported_declaration && !*is_category {
                    entry.local_declaration = true;
                }
                let shared = !*is_implementation
                    && (decl.attributes.iter().any(|attr| attr == "__tuzo_export")
                        || (imported_declaration && !namespaced));
                entry
                    .properties
                    .extend(properties.iter().cloned().map(|prop| (prop, shared)));
                for method in methods {
                    let AstDeclData::Method {
                        is_class_method,
                        return_type,
                        params,
                        has_variadic,
                        typed_variadic,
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
                    let owned_here =
                        options.owned_classes.contains(&name) || (*is_category && body.is_some());
                    if throws.is_some() && owned_here && (!options.checked_eh || options.emit_c) {
                        builder.error(
                            method.line,
                            method.col,
                            "throwing methods require checked EH on the TUIR LLVM backend",
                        );
                        continue;
                    }
                    if options.emit_c && *async_marker && owned_here {
                        builder.error(
                            method.line,
                            method.col,
                            "async methods are outside the O1 slice",
                        );
                        continue;
                    }
                    let key = sanitize_selector(&selector);
                    let direct = method.attributes.iter().any(|attr| attr == "__tuzo_direct");
                    let is_final = method.attributes.iter().any(|attr| attr == "__tuzo_final");
                    let params = collect_method_params(
                        params.as_deref(),
                        typed_variadic.as_ref().map(|tail| tail.name.as_str()),
                    );
                    if let Some(existing) = entry
                        .methods
                        .iter_mut()
                        .find(|known| known.is_class == *is_class_method && known.key == key)
                    {
                        if existing.selector != selector {
                            builder.error(
                                method.line,
                                method.col,
                                format!(
                                    "selectors `{}` and `{selector}` collide on slot key `{key}`",
                                    existing.selector
                                ),
                            );
                            continue;
                        }
                        if existing.has_body && body.is_some() && (existing.direct || direct) {
                            builder.error(
                                method.line,
                                method.col,
                                "duplicate direct method definition",
                            );
                        }
                        existing.category |= *is_category;
                        existing.direct |= direct;
                        existing.is_final |= is_final;
                        existing.imported_declaration |= imported_declaration;
                        if body.is_some() {
                            existing.has_body = true;
                            existing.return_type = return_type.as_deref().cloned();
                            existing.params = params;
                            existing.has_variadic = *has_variadic;
                            existing.typed_variadic = typed_variadic.clone();
                            existing.async_or_throwing = *async_marker || throws.is_some();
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
                        typed_variadic: typed_variadic.clone(),
                        has_variadic: *has_variadic,
                        async_or_throwing: *async_marker || throws.is_some(),
                        has_body: body.is_some(),
                        category: *is_category,
                        direct,
                        is_final,
                        imported_declaration,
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
                collect_classes(decls, options, builder, classes, order, true);
            }
            _ => {}
        }
    }
}

fn synthesize_accessors(class: &mut ClassInfo, public_methods: &mut HashSet<String>) {
    for (prop, shared) in std::mem::take(&mut class.properties) {
        let AstDeclData::Property {
            prop_type: Some(ty),
            is_readonly,
            is_dynamic,
            is_weak,
            ..
        } = &prop.data
        else {
            continue;
        };
        let Some(name) = &prop.name else { continue };
        let mut chars = name.chars();
        let Some(first) = chars.next() else { continue };
        let ivar = format!("_{name}");
        if !class.ivars.iter().any(|field| field.name == ivar) {
            class.ivars.push(IvarInfo {
                name: ivar.clone(),
                ty: (**ty).clone(),
                is_weak: *is_weak,
            });
        }
        if ty.is_array || *is_dynamic {
            continue;
        }
        let expr = |kind, data, expr_type| AstExpr {
            kind,
            data,
            expr_type,
            line: prop.line,
            col: prop.col,
            end_line: 0,
            end_col: 0,
        };
        let field = || {
            Box::new(expr(
                AstExprKind::IvarRef,
                AstExprData::IvarRef {
                    ivar: Some(ivar.clone()),
                    cls: Some(class.name.clone()),
                    obj: Box::new(expr(
                        AstExprKind::Self_,
                        AstExprData::VarRef {
                            sym: None,
                            name: "self".into(),
                        },
                        None,
                    )),
                },
                Some(ty.clone()),
            ))
        };
        let setter = format!("set{}{}:", first.to_uppercase(), chars.as_str());
        for (selector, is_setter) in [(name.clone(), false), (setter, true)] {
            if is_setter && *is_readonly {
                continue;
            }
            let key = sanitize_selector(&selector);
            if shared {
                public_methods.insert(key.clone());
            }
            let existing = class
                .methods
                .iter_mut()
                .find(|method| !method.is_class && method.selector == selector);
            if let Some(method) = &existing {
                if method.has_body && !shared {
                    continue;
                }
            }
            let has_body = class.implemented_here || class.local_declaration;
            let params = if is_setter {
                vec![((**ty).clone(), Some("value".into()))]
            } else {
                Vec::new()
            };
            let method_info = MethodInfo {
                selector: selector.clone(),
                key,
                is_class: false,
                return_type: Some(if is_setter {
                    AstType::new(TypePrim::Void)
                } else {
                    (**ty).clone()
                }),
                params,
                typed_variadic: None,
                has_variadic: false,
                async_or_throwing: false,
                has_body,
                category: false,
                direct: false,
                is_final: false,
                imported_declaration: shared,
                line: prop.line,
                col: prop.col,
                end_line: prop.end_line,
                end_col: prop.end_col,
            };
            if let Some(method) = existing {
                method.imported_declaration |= shared;
                if method.has_body || !has_body {
                    continue;
                }
                *method = MethodInfo {
                    imported_declaration: method.imported_declaration,
                    ..method_info
                };
            } else {
                class.methods.push(method_info);
            }
            if has_body {
                let (kind, data) = if is_setter {
                    let value = expr(
                        AstExprKind::VarRef,
                        AstExprData::VarRef {
                            sym: None,
                            name: "value".into(),
                        },
                        Some(ty.clone()),
                    );
                    let assign = expr(
                        AstExprKind::Assign,
                        AstExprData::Assign {
                            target: field(),
                            value: Box::new(value),
                        },
                        None,
                    );
                    (AstStmtKind::Expr, AstStmtData::Expr(assign))
                } else {
                    (AstStmtKind::Return, AstStmtData::Return(Some(field())))
                };
                class.synthesized_methods.push((
                    selector,
                    AstStmt {
                        kind,
                        data,
                        line: prop.line,
                        col: prop.col,
                        end_line: 0,
                        end_col: 0,
                    },
                ));
            }
        }
    }
}

fn collect_method_params(
    param: Option<&CstParam>,
    typed_tail_name: Option<&str>,
) -> Vec<(AstType, Option<String>)> {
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
            if param.name.as_deref() != typed_tail_name {
                result.push((AstType::from_cst_type(ty), param.name.clone()));
            }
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
    manifest: Option<&[String]>,
    public_methods: &HashSet<String>,
    protocol_keys: HashSet<String>,
) -> Vec<String> {
    let mut keys: Vec<String> = protocol_keys.into_iter().collect();
    for name in order {
        let Some(info) = classes.get(name) else {
            continue;
        };
        if info.metadata_suppressed {
            continue;
        }
        for method in &info.methods {
            if method.is_class || method.direct {
                continue;
            }
            if !keys.contains(&method.key) {
                keys.push(method.key.clone());
            }
        }
    }
    keys.sort_by(|left, right| {
        (!public_methods.contains(left), left).cmp(&(!public_methods.contains(right), right))
    });
    match manifest {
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
        None => keys,
    }
}
