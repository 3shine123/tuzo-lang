use std::collections::{HashMap, HashSet};

use tuir::{
    Block, ExternGlobal, FloatBinOp, FloatCmpOp, Function, FunctionType, Global, GlobalData,
    GlobalItem, GlobalSymbol, Instruction, IntBinOp, IntCmpOp, IntUnOp, Linkage, Module, Operand,
    SourceOrigin, StructField, Terminator, Type, Value, ValueKind,
};
use tuzo_ast::{AstDecl, AstDeclData, AstExpr, AstExprData, AstStmt, AstStmtData, AstType};
use tuzo_cst::{
    source_map::SourceMap, CstAttributeGroup, CstAttributeToken, CstParam, CstType, TagKind,
    TypePrim,
};

mod globals;
mod objects;
use globals::{GlobalEntry, PendingGlobalInit};
pub use objects::ObjectOptions;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildError {
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl std::fmt::Display for BuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}:{}:{}: {}",
            self.file, self.line, self.column, self.message
        )
    }
}

pub fn build_module(
    unit: &tuzo_ast::AstUnit,
    source_map: &SourceMap,
) -> Result<Module, Vec<BuildError>> {
    build_module_with_objects(unit, source_map, &ObjectOptions::default())
}

pub fn build_module_with_objects(
    unit: &tuzo_ast::AstUnit,
    source_map: &SourceMap,
    options: &ObjectOptions,
) -> Result<Module, Vec<BuildError>> {
    build_module_with_headers(unit, source_map, options, None)
}

/// `header` is the elaborated `#include`d C header unit. Its declarations are
/// registered but not emitted: only a referenced extern function becomes a
/// TUIR declaration (C2), so unused prototypes never reach `-emit-tuir` or
/// the generated LLVM module.
pub fn build_module_with_headers(
    unit: &tuzo_ast::AstUnit,
    source_map: &SourceMap,
    options: &ObjectOptions,
    header: Option<&tuzo_ast::AstUnit>,
) -> Result<Module, Vec<BuildError>> {
    build_module_with_headers_and_macros(unit, source_map, options, header, &[])
}

/// `macros` are the object-like macros the parsed C headers themselves define
/// (`stdout` → `__stdoutp`, `errno` → `(*__error())`). The Tuzo AST never
/// contains C-macro expansion, so an identifier whose origin is such a macro
/// only becomes meaningful once the macro table is handed to the builder.
pub fn build_module_with_headers_and_macros(
    unit: &tuzo_ast::AstUnit,
    source_map: &SourceMap,
    options: &ObjectOptions,
    header: Option<&tuzo_ast::AstUnit>,
    macros: &[(String, String)],
) -> Result<Module, Vec<BuildError>> {
    build_module_with_headers_macros_and_dialect(unit, source_map, options, header, macros, true)
}

pub fn build_module_with_headers_macros_and_dialect(
    unit: &tuzo_ast::AstUnit,
    source_map: &SourceMap,
    options: &ObjectOptions,
    header: Option<&tuzo_ast::AstUnit>,
    macros: &[(String, String)],
    c23: bool,
) -> Result<Module, Vec<BuildError>> {
    let (structs, struct_aliases) = collect_structs(&unit.decls);
    let mut builder = Builder {
        module: Module::new(&unit.filename),
        filename: unit.filename.clone(),
        source_map,
        c23,
        errors: Vec::new(),
        typedefs: HashMap::new(),
        header_functions: HashMap::new(),
        header_static_functions: HashSet::new(),
        header_globals: HashMap::new(),
        header_struct_tags: HashSet::new(),
        enum_constants: collect_enum_constants(&unit.decls),
        enums: collect_enums(&unit.decls),
        structs,
        struct_aliases,
        struct_ids: HashMap::new(),
        struct_in_progress: Vec::new(),
        current_block: 0,
        current_function_variadic: false,
        current_fixed_params: Vec::new(),
        control_targets: Vec::new(),
        label_blocks: HashMap::new(),
        defined_labels: HashSet::new(),
        goto_origins: HashMap::new(),
        switch_blocks: HashMap::new(),
        objects: None,
        block_counter: 0,
        block_context: None,
        current_method_class: None,
        globals: HashMap::new(),
        pending_global_inits: Vec::new(),
        static_local_seq: 0,
    };
    builder.module.add_type(Type::Void);
    builder.module.add_type(Type::I32);
    builder.module.add_type(Type::Bool);
    // C1 scalar identities are registered up front so struct layouts (which
    // verifier-check field types against earlier entries) can reference them.
    for ty in [
        Type::CChar,
        Type::CSChar,
        Type::CUChar,
        Type::CShort,
        Type::CUShort,
        Type::CInt,
        Type::CUInt,
        Type::CLong,
        Type::CULong,
        Type::CLongLong,
        Type::CULongLong,
        Type::CFloat,
        Type::CDouble,
        Type::CLongDouble,
    ] {
        builder.module.add_type(ty);
    }

    for decl in &unit.decls {
        if let AstDeclData::Typedef {
            aliased_type: Some(ty),
            ..
        } = &decl.data
        {
            if let Some(name) = &decl.name {
                builder.typedefs.insert(name.clone(), (**ty).clone());
            }
        }
    }
    if let Some(header) = header {
        for (name, info) in collect_enum_constants(&header.decls) {
            builder.enum_constants.entry(name).or_insert(info);
        }
        for (name, info) in collect_enums(&header.decls) {
            builder.enums.entry(name).or_insert(info);
        }
        builder.header_struct_tags = collect_header_struct_tags(&header.decls);
        // C3a/C3d: complete header aggregate definitions supply real layouts
        // (`struct stat`, `union sigval`); a main-TU definition of the same tag
        // wins. A header definition whose fields still leave the slice
        // (`struct __sFILE`'s function-pointer array) stays `Unsupported`, and
        // pointers to it keep the C2d identity-only rule.
        let (header_structs, header_struct_aliases) = collect_structs(&header.decls);
        for (name, def) in header_structs {
            builder.structs.entry(name).or_insert(def);
        }
        for (alias, tag) in header_struct_aliases {
            builder.struct_aliases.entry(alias).or_insert(tag);
        }
        for decl in &header.decls {
            match &decl.data {
                AstDeclData::Typedef {
                    aliased_type: Some(ty),
                    ..
                } => {
                    if let Some(name) = &decl.name {
                        builder
                            .typedefs
                            .entry(name.clone())
                            .or_insert_with(|| (**ty).clone());
                    }
                }
                AstDeclData::Function {
                    return_type,
                    params,
                    body,
                    has_variadic,
                    is_static,
                    ..
                } => {
                    let Some(name) = &decl.name else {
                        continue;
                    };
                    // `static` functions are TU-local: the header text is
                    // included, but TUIR does not compile inline bodies yet.
                    // They must never become external symbols (C2e).
                    if *is_static {
                        builder.header_static_functions.insert(name.clone());
                        continue;
                    }
                    if body.is_some() {
                        continue;
                    }
                    let mut attributes: Vec<String> = decl.attributes.clone();
                    attributes.extend(header_std_attribute_names(&decl.std_attributes));
                    builder.header_functions.entry(name.clone()).or_insert_with(|| {
                        HeaderFunction {
                            return_type: return_type.as_deref().cloned(),
                            params: collect_header_params(params.as_deref()),
                            variadic: *has_variadic,
                            attributes,
                        }
                    });
                }
                AstDeclData::Variable {
                    var_type,
                    init,
                    is_static,
                    ..
                } => {
                    let Some(name) = &decl.name else {
                        continue;
                    };
                    let entry = if *is_static {
                        HeaderGlobal::Unsupported {
                            message: format!(
                                "header static object `{name}` is outside the TUIR C2d slice"
                            ),
                        }
                    } else {
                        match (var_type.as_deref(), init) {
                            (Some(ty), None) => HeaderGlobal::Declared {
                                ty: ty.clone(),
                                line: decl.line,
                                col: decl.col,
                                attributes: decl.attributes.clone(),
                            },
                            (Some(_), Some(_)) => HeaderGlobal::Unsupported {
                                message: format!(
                                    "header object definition `{name}` is outside the TUIR C2d slice"
                                ),
                            },
                            (None, _) => HeaderGlobal::Unsupported {
                                message: format!(
                                    "header object `{name}` has no type in the TUIR C2d slice"
                                ),
                            },
                        }
                    };
                    builder.header_globals.entry(name.clone()).or_insert(entry);
                }
                _ => {}
            }
        }
    }
    for (name, body) in macros {
        builder
            .header_globals
            .entry(name.clone())
            .or_insert_with(|| macro_header_global(name, body));
    }

    builder.prepare_objects(unit, options);
    for has_body in [true, false] {
        for decl in &unit.decls {
            if let AstDeclData::Function { body, .. } = &decl.data {
                if body.is_some() == has_body {
                    builder.declare_function(decl);
                }
            }
        }
    }
    builder.register_file_globals(&unit.decls);
    for function in &builder.module.functions {
        let supported = |ty: &Type| {
            matches!(
                ty,
                Type::I32 | Type::Pointer(_) | Type::Function(_) | Type::Block(_)
            ) || ty.is_c_integer()
                || ty.is_float()
        };
        let is_method = function
            .external
            .as_ref()
            .is_some_and(|external| external.domain == "method");
        if function.external.is_some()
            && !is_method
            && (function
                .signature
                .params
                .iter()
                .any(|ty| !supported(&builder.module.types[*ty]))
                || !(matches!(
                    &builder.module.types[function.signature.result],
                    Type::I32 | Type::Void | Type::Pointer(_) | Type::Function(_)
                ) || builder.module.types[function.signature.result].is_c_integer()
                    || builder.module.types[function.signature.result].is_float()))
        {
            let origin = function.origin.as_ref().unwrap();
            builder.errors.push(BuildError { file: origin.file.clone(), line: origin.line as usize, column: origin.column as usize, message: "unsupported external C declaration (requires scalar/pointer/block parameters, scalar/void/pointer result)".into() });
        }
    }
    if !builder.errors.is_empty() {
        return Err(builder.errors);
    }
    builder.apply_global_initializers();
    if !builder.errors.is_empty() {
        return Err(builder.errors);
    }
    for decl in &unit.decls {
        if matches!(decl.data, AstDeclData::Function { body: Some(_), .. }) {
            builder.build_function(decl);
        }
    }
    builder.build_method_bodies(unit);
    builder.emit_object_metadata();

    if builder.errors.is_empty() {
        builder.module.verify().map_err(|errors| {
            errors
                .into_iter()
                .map(|error| BuildError {
                    file: unit.filename.clone(),
                    line: 0,
                    column: 0,
                    message: error.to_string(),
                })
                .collect::<Vec<_>>()
        })?;
        Ok(builder.module)
    } else {
        Err(builder.errors)
    }
}

/// ABI size/alignment of a value stored after the 32-byte block header.
/// Captures are limited to these shapes, so no padding or tail padding rules
/// beyond natural alignment are needed.
fn block_capture_size_align(ty: &Type) -> Option<(usize, usize)> {
    match ty {
        Type::I8 | Type::Bool | Type::CChar | Type::CSChar | Type::CUChar => Some((1, 1)),
        Type::CShort | Type::CUShort => Some((2, 2)),
        Type::I32 | Type::CInt | Type::CUInt | Type::CFloat => Some((4, 4)),
        Type::Pointer(_)
        | Type::CLong
        | Type::CULong
        | Type::CLongLong
        | Type::CULongLong
        | Type::CDouble
        | Type::CLongDouble => Some((8, 8)),
        _ => None,
    }
}

/// `(rank, width in bits, unsigned)` for the frozen Darwin LP64 C1 integer
/// identities; `None` for machine integers and non-integers.
fn integer_shape(ty: &Type) -> Option<(u8, u32, bool)> {
    Some(match ty {
        Type::CChar | Type::CSChar => (1, 8, false),
        Type::CUChar => (1, 8, true),
        Type::CShort => (2, 16, false),
        Type::CUShort => (2, 16, true),
        Type::CInt => (3, 32, false),
        Type::CUInt => (3, 32, true),
        Type::CLong => (4, 64, false),
        Type::CULong => (4, 64, true),
        Type::CLongLong => (5, 64, false),
        Type::CULongLong => (5, 64, true),
        _ => return None,
    })
}

/// A `case` constant converted to the promoted switch control type, as the
/// wrapped bit pattern used for duplicate detection (C 6.8.4.2p3).
fn case_key(control: &Type, value: i64) -> u64 {
    let bits = integer_shape(control).map_or(64, |(_, bits, _)| bits);
    let mask = if bits >= 64 {
        u64::MAX
    } else {
        (1u64 << bits) - 1
    };
    (value as u64) & mask
}

/// The same converted constant printed for `int.const`; a negative value on an
/// unsigned control type prints its wrapped magnitude.
fn case_text(control: &Type, value: i64) -> String {
    let key = case_key(control, value);
    if control.is_unsigned_integer_kind() {
        key.to_string()
    } else {
        let bits = integer_shape(control).map_or(64, |(_, bits, _)| bits);
        (((key as i64) << (64 - bits)) >> (64 - bits)).to_string()
    }
}

struct Builder<'a> {
    source_map: &'a SourceMap,
    c23: bool,
    module: Module,
    filename: String,
    errors: Vec<BuildError>,
    typedefs: HashMap<String, AstType>,
    /// Prototypes parsed from the included C headers. Nothing is emitted until
    /// a call references the name, then the exact header signature becomes the
    /// TUIR declaration (C2).
    header_functions: HashMap<String, HeaderFunction>,
    /// `static` functions the included headers declare or define. They are
    /// visible in the TU (the header text is included) but TUIR does not
    /// compile inline bodies, so referencing one is an explicit capability
    /// error rather than an external symbol (C2e).
    header_static_functions: HashSet<String>,
    /// `extern` objects declared by the included C headers, lowered on first
    /// mention (`stdout`, `stderr`, `stdin`, ...) as `GlobalData::Extern`.
    header_globals: HashMap<String, HeaderGlobal>,
    /// Struct tags the included headers declare. A pointer to one of them is
    /// `ptr<opaque "tag">` (C2d) because header layouts are not imported yet.
    header_struct_tags: HashSet<String>,
    /// Enumerators declared by the main unit or the included C headers. They
    /// are plain integer constants, so a reference lowers to `int.const` with
    /// the enumerator's common type and nothing is emitted for an enum nobody
    /// uses.
    enum_constants: HashMap<String, EnumConstant>,
    /// Enum tags and typedef aliases (main unit and headers). An enum-typed
    /// object or expression lowers to the enum's integer type; the enum tag
    /// itself never reaches TUIR.
    enums: HashMap<String, EnumInfo>,
    structs: HashMap<String, StructDef>,
    struct_aliases: HashMap<String, String>,
    struct_ids: HashMap<String, usize>,
    struct_in_progress: Vec<String>,
    current_block: usize,
    current_function_variadic: bool,
    current_fixed_params: Vec<String>,
    /// `break`/`continue` resolution targets, innermost last. A switch only
    /// catches `break`; `continue` skips it and finds the enclosing loop.
    control_targets: Vec<ControlTarget>,
    /// Function-scoped labels: block per label, names already defined, and the
    /// first `goto` origin per still-pending label (undefined-label check).
    label_blocks: HashMap<String, usize>,
    defined_labels: HashSet<String>,
    goto_origins: HashMap<String, (usize, usize)>,
    /// Block of every `case`/`default` node of the switch being built, keyed by
    /// the node address so nested statements map back to their label block.
    switch_blocks: HashMap<usize, usize>,
    objects: Option<objects::ObjectModel>,
    block_counter: usize,
    block_context: Option<BlockContext>,
    /// Class whose implementation body is being lowered, so `self` keeps its
    /// static class inside block literals (the checker types it as `id` there).
    current_method_class: Option<String>,
    /// File-scope objects of the main unit (C3c). The map exists before any
    /// initializer is evaluated so an address constant can name a later object.
    globals: HashMap<String, GlobalEntry>,
    /// Initializers queued during registration, evaluated once every file
    /// object has a `module.globals` index.
    pending_global_inits: Vec<PendingGlobalInit>,
    /// Per-function counter in the `__tuzo.static.<fn>.<seq>.<name>` symbol
    /// of a `static` local.
    static_local_seq: usize,
}

/// State active only while lowering a block literal's invoke thunk. Free
/// variables are resolved against the enclosing scope's snapshot and recorded
/// in first-use order; each use reads the capture from the literal's storage.
struct BlockContext {
    outer_names: HashMap<String, tuir::ValueId>,
    outer_locals: HashMap<String, (Operand, usize)>,
    block_param: tuir::ValueId,
    block_param_ty: usize,
    captures: Vec<BlockCapture>,
    capture_index: HashMap<String, usize>,
}

struct BlockCapture {
    name: String,
    ty: usize,
    offset: usize,
}

#[derive(Clone)]
struct HeaderFunction {
    return_type: Option<AstType>,
    params: Vec<HeaderParam>,
    variadic: bool,
    /// GNU attribute spellings on the declaration, classified lazily when
    /// the function is referenced (C2e).
    attributes: Vec<String>,
}

#[derive(Clone)]
struct HeaderParam {
    ty: AstType,
    attributes: Vec<String>,
}

/// Header attribute spellings with no ABI or TUIR-visible semantics:
/// diagnostics, availability, optimizations, inline hints. `noreturn` is
/// listed deliberately — a call to it never returns in a program without
/// undefined behavior, so ignoring the hint cannot change defined behavior.
const IGNORABLE_HEADER_ATTRIBUTES: &[&str] = &[
    "availability",
    "deprecated",
    "format",
    "format_arg",
    "always_inline",
    "const",
    "pure",
    "malloc",
    "unused",
    "warn_unused_result",
    "nonnull",
    "nonnull_if_nonzero",
    "sentinel",
    "cold",
    "hot",
    "visibility",
    "nothrow",
    "used",
    "artificial",
    "flatten",
    "no_instrument_function",
    "no_sanitize",
    "optnone",
    "alloc_size",
    "noreturn",
    "nodiscard",
    "maybe_unused",
    "fallthrough",
    "unsequenced",
    "reproducible",
];

/// Base name of an attribute spelling: leading identifier with edge
/// underscores trimmed (`__format__ (__printf__ , 1 , 2 )` → `format`).
fn attribute_name(spelling: &str) -> String {
    let base: String = spelling
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    base.trim_matches('_').to_ascii_lowercase()
}

/// An attribute this slice cannot honor: ABI-changing, semantic beyond the
/// documented `noreturn` exception, or simply unknown (never silently drop).
fn rejects_header_attribute(spelling: &str) -> bool {
    !IGNORABLE_HEADER_ATTRIBUTES.contains(&attribute_name(spelling).as_str())
}

/// First spelling a referenced header declaration carries that this slice
/// cannot honor, trimmed for the error message.
fn rejected_attribute(attributes: &[String]) -> Option<&str> {
    attributes
        .iter()
        .find(|spelling| rejects_header_attribute(spelling))
        .map(|spelling| spelling.trim())
}

fn header_std_attribute_names(groups: &[CstAttributeGroup]) -> Vec<String> {
    let mut names = Vec::new();
    for group in groups {
        for item in &group.items {
            names.push(item.name.clone());
        }
    }
    names
}

/// An `extern` object a header declares (`stdout`/`stderr` arrive as
/// `__stdoutp`/`__stderrp`). Registration is lazy: the global is only emitted
/// when the main TU mentions the name.
#[derive(Clone)]
enum HeaderGlobal {
    Declared {
        ty: AstType,
        line: usize,
        col: usize,
        /// GNU attribute spellings, classified when the object is referenced.
        attributes: Vec<String>,
    },
    /// Object-like macro naming another object (`stdout` → `__stdoutp`).
    Alias { target: String },
    /// Object-like macro of the form `(*NAME())` (`errno` → `(*__error())`).
    CallDeref { function: String },
    Unsupported {
        message: String,
    },
}

#[derive(Clone)]
struct EnumConstant {
    value: i64,
    /// C23 fixed underlying type; `None` uses the enum's common type below.
    underlying: Option<AstType>,
    /// The type every enumerator of the enum shares when no underlying type
    /// was written (C picks one per enum, not per value).
    fallback: Type,
}

/// Enumerator name → folded value and type, for every enum in `decls`. Only
/// folded values participate: an enumerator whose value needs `sizeof` stays
/// a name the TUIR slice reports as unmodeled.
fn collect_enum_constants(decls: &[AstDecl]) -> HashMap<String, EnumConstant> {
    let mut constants = HashMap::new();
    for decl in decls {
        let AstDeclData::Enum {
            members,
            values,
            underlying,
            ..
        } = &decl.data
        else {
            continue;
        };
        let fallback = enum_common_type(values);
        for (member, value) in members.iter().zip(values.iter()) {
            let tuzo_ast::AstExprData::Int(value) = &value.data else {
                continue;
            };
            constants
                .entry(member.clone())
                .or_insert_with(|| EnumConstant {
                    value: *value,
                    underlying: underlying.as_deref().cloned(),
                    fallback: fallback.clone(),
                });
        }
    }
    constants
}

/// An enum tag or typedef alias. C enums have no TUIR type of their own: an
/// enum object is stored as the integer type its enumerators require.
#[derive(Clone)]
struct EnumInfo {
    underlying: Option<AstType>,
    fallback: Type,
}

fn collect_enums(decls: &[AstDecl]) -> HashMap<String, EnumInfo> {
    let mut enums = HashMap::new();
    for decl in decls {
        if let AstDeclData::Enum {
            values, underlying, ..
        } = &decl.data
        {
            let Some(name) = &decl.name else {
                continue;
            };
            enums.insert(
                name.clone(),
                EnumInfo {
                    underlying: underlying.as_deref().cloned(),
                    fallback: enum_common_type(values),
                },
            );
        }
    }
    // `typedef enum Tag Alias;` keeps the tag's own declaration as the source
    // of truth; the alias only points at it.
    for decl in decls {
        if let AstDeclData::Typedef {
            aliased_type: Some(ty),
            ..
        } = &decl.data
        {
            if ty.tag != TagKind::Enum || ty.is_pointer {
                continue;
            }
            let (Some(alias), Some(tag)) = (&decl.name, &ty.name) else {
                continue;
            };
            if let Some(info) = enums.get(tag).cloned() {
                enums.entry(alias.clone()).or_insert(info);
            }
        }
    }
    enums
}

#[derive(Clone)]
enum StructDef {
    Fields(StructInfo),
    Incomplete,
    Unsupported(String),
}

/// A complete C aggregate definition as the TUIR schema needs it (§8.20).
#[derive(Clone)]
struct StructInfo {
    is_union: bool,
    packed: bool,
    align: Option<u64>,
    fields: Vec<StructFieldDecl>,
}

#[derive(Clone)]
struct StructFieldDecl {
    /// Empty for an anonymous struct/union member or an unnamed bit-field.
    name: String,
    ty: AstType,
    bit_width: Option<u64>,
    align: Option<u64>,
    line: usize,
    col: usize,
}

/// Layout-relevant aggregate attributes: `packed` and `aligned(N)`.
#[derive(Clone, Copy, Default)]
struct AggregateAttrs {
    packed: bool,
    align: Option<u64>,
}

/// What a member access resolved to (C3d, spec §8.20). A bit-field has no
/// addressable object type, so it carries its storage unit plus bit position.
enum FieldTarget {
    Plain { address: Operand, ty: usize },
    Bitfield {
        address: Operand,
        ty: usize,
        bit_offset: u32,
        bit_width: u32,
        signed: bool,
    },
}

/// An lvalue a compound assignment or `++`/`--` may read-modify-write. Unlike
/// [`FieldTarget`], a bit-field is a first-class target here because no address
/// is ever taken.
enum Modifiable {
    Plain {
        address: Operand,
        ty: usize,
    },
    Bitfield {
        address: Operand,
        ty: usize,
        bit_offset: u32,
        bit_width: u32,
        signed: bool,
    },
}

#[derive(Clone, Copy)]
enum ControlTarget {
    Loop { exit: usize, step: usize },
    Switch { exit: usize },
}

/// One `case`/`default` label collected from a switch body before dispatch is
/// emitted: its block, and for a `case` the constant already converted to the
/// promoted control type (wrapped bit pattern for duplicate detection, printed
/// text for the comparison).
struct SwitchLabel {
    block: usize,
    key: Option<u64>,
    text: Option<String>,
    line: usize,
    col: usize,
}

fn merge_align(current: Option<u64>, value: u64) -> Option<u64> {
    Some(current.map_or(value, |existing| existing.max(value)))
}

/// Parse a literal `aligned` argument (`aligned(16)`, `aligned (16 )`).
fn aligned_argument(normalized: &str) -> Option<u64> {
    let inner = normalized.split_once('(')?.1.trim_end_matches(')');
    inner.trim().parse::<u64>().ok()
}

fn apply_aggregate_attribute(attrs: &mut AggregateAttrs, spelling: &str) -> Result<(), String> {
    let normalized: String = spelling.chars().filter(|c| !c.is_whitespace()).collect();
    let name = attribute_name(&normalized);
    match name.as_str() {
        "packed" => {
            attrs.packed = true;
            Ok(())
        }
        "aligned" => match aligned_argument(&normalized) {
            Some(value) => {
                attrs.align = merge_align(attrs.align, value);
                Ok(())
            }
            None => Err(format!(
                "aggregate attribute `{}` is outside the TUIR C3d slice: `aligned` needs a literal argument",
                spelling.trim()
            )),
        },
        other if IGNORABLE_HEADER_ATTRIBUTES.contains(&other) => Ok(()),
        other => Err(format!(
            "aggregate attribute `{other}` is outside the TUIR C3d slice"
        )),
    }
}

fn apply_aggregate_std_attributes(
    attrs: &mut AggregateAttrs,
    groups: &[CstAttributeGroup],
) -> Result<(), String> {
    for group in groups {
        for item in &group.items {
            let namespace = item.namespace.as_deref();
            if !matches!(namespace, Some("gnu") | Some("clang")) {
                // Standard attributes (`deprecated`, `maybe_unused`, …) never
                // change layout.
                continue;
            }
            match item.name.as_str() {
                "packed" => attrs.packed = true,
                "aligned" => {
                    let value = item
                        .arguments
                        .as_deref()
                        .and_then(|arguments| arguments.first())
                        .and_then(|token| match token {
                            CstAttributeToken::Literal(text) => text.parse::<u64>().ok(),
                            CstAttributeToken::Group { tokens, .. } => tokens.first().and_then(|t| match t {
                                CstAttributeToken::Literal(text) => text.parse::<u64>().ok(),
                                _ => None,
                            }),
                            _ => None,
                        });
                    match value {
                        Some(value) => attrs.align = merge_align(attrs.align, value),
                        None => {
                            return Err(format!(
                                "aggregate attribute `{}::aligned` is outside the TUIR C3d slice: `aligned` needs a literal argument",
                                namespace.unwrap_or("gnu")
                            ))
                        }
                    }
                }
                other => {
                    return Err(format!(
                        "aggregate attribute `{}::{other}` is outside the TUIR C3d slice",
                        namespace.unwrap_or("gnu")
                    ))
                }
            }
        }
    }
    Ok(())
}

fn aggregate_attributes(
    attributes: &[String],
    std_attributes: &[CstAttributeGroup],
) -> Result<AggregateAttrs, String> {
    let mut attrs = AggregateAttrs::default();
    for spelling in attributes {
        apply_aggregate_attribute(&mut attrs, spelling)?;
    }
    apply_aggregate_std_attributes(&mut attrs, std_attributes)?;
    Ok(attrs)
}

/// Field-level layout modifiers. Bit-fields are recorded by the parser as a
/// `: N` attribute; everything else that changes layout outside the frozen
/// schema is a named capability error rather than a silent drop.
fn field_layout_attributes(
    attributes: &[String],
    std_attributes: &[CstAttributeGroup],
    ty: &AstType,
    line: usize,
    col: usize,
) -> Result<Option<u64>, String> {
    let mut align = None;
    for spelling in attributes {
        // Bit-field widths arrive as `: N` attributes and are consumed by
        // `collect_struct_fields`; they are not layout attributes.
        if spelling.trim_start().starts_with(':') {
            continue;
        }
        let normalized: String = spelling.chars().filter(|c| !c.is_whitespace()).collect();
        let name = attribute_name(&normalized);
        match name.as_str() {
            "aligned" => match aligned_argument(&normalized) {
                Some(value) => align = merge_align(align, value),
                None => {
                    return Err(format!(
                        "field attribute `{}` at {line}:{col} is outside the TUIR C3d slice: `aligned` needs a literal argument",
                        spelling.trim()
                    ))
                }
            },
            "packed" => {
                return Err(format!(
                    "field attribute `packed` at {line}:{col} is outside the TUIR C3d slice"
                ))
            }
            other if IGNORABLE_HEADER_ATTRIBUTES.contains(&other) => {}
            other => {
                return Err(format!(
                    "field attribute `{other}` at {line}:{col} is outside the TUIR C3d slice"
                ))
            }
        }
    }
    for group in std_attributes {
        for item in &group.items {
            let Some(namespace) = item.namespace.as_deref() else {
                continue;
            };
            match (namespace, item.name.as_str()) {
                ("gnu", "packed") | ("clang", "packed") => {
                    return Err(format!(
                        "field attribute `{namespace}::packed` at {line}:{col} is outside the TUIR C3d slice"
                    ))
                }
                ("gnu", "aligned") | ("clang", "aligned") => {
                    let value = item
                        .arguments
                        .as_deref()
                        .and_then(|arguments| arguments.first())
                        .and_then(|token| match token {
                            CstAttributeToken::Literal(text) => text.parse::<u64>().ok(),
                            CstAttributeToken::Group { tokens, .. } => tokens.first().and_then(|t| match t {
                                CstAttributeToken::Literal(text) => text.parse::<u64>().ok(),
                                _ => None,
                            }),
                            _ => None,
                        });
                    match value {
                        Some(value) => align = merge_align(align, value),
                        None => {
                            return Err(format!(
                                "field attribute `{namespace}::aligned` at {line}:{col} is outside the TUIR C3d slice: `aligned` needs a literal argument"
                            ))
                        }
                    }
                }
                (_, other) => {
                    return Err(format!(
                        "field attribute `{namespace}::{other}` at {line}:{col} is outside the TUIR C3d slice"
                    ))
                }
            }
        }
    }
    let _ = ty;
    Ok(align)
}

/// Name of an inline aggregate definition, synthesizing a stable one for an
/// anonymous body (`struct { … }` at the same source location is one type).
fn inline_aggregate_name(ty: &AstType, line: usize, col: usize) -> String {
    ty.name
        .clone()
        .unwrap_or_else(|| format!("__anon_{line}_{col}"))
}

/// A trailing unsized array declarator (`int tail[]`). Only the last non-union
/// aggregate field may carry one (C3d FAM, spec §8.20).
fn field_is_family_array(ty: &AstType) -> bool {
    let mut current = ty;
    loop {
        if current.is_array
            && current.array_size == 0
            && current.array_size_name.is_none()
        {
            return true;
        }
        match current.subtype.as_deref() {
            Some(next) => current = next,
            None => return false,
        }
    }
}

/// Register the inline bodies nested in a declarator chain and rewrite the
/// type so later stages only ever see named aggregates.
fn register_inline_types(
    ty: &AstType,
    line: usize,
    col: usize,
    defs: &mut HashMap<String, StructDef>,
) -> Result<AstType, String> {
    let mut out = ty.clone();
    if let Some(subtype) = &ty.subtype {
        out.subtype = Some(Box::new(register_inline_types(subtype, line, col, defs)?));
    }
    if !ty.anon_struct_fields.is_empty() {
        let name = inline_aggregate_name(ty, line, col);
        if !defs.contains_key(&name) {
            let attrs = aggregate_attributes(
                &ty.anon_struct_attributes,
                &ty.anon_struct_std_attributes,
            )?;
            let info = collect_struct_fields(
                &ty.anon_struct_fields,
                ty.tag == TagKind::Union,
                attrs.packed,
                attrs.align,
                defs,
            )?;
            defs.insert(name.clone(), StructDef::Fields(info));
        }
        out.prim = TypePrim::Named;
        out.is_struct = true;
        out.name = Some(name);
        out.anon_struct_fields = Vec::new();
    }
    Ok(out)
}

/// Collect the fields of one aggregate. Anonymous aggregate members keep an
/// empty name; unnamed bit-fields keep an empty name plus a width.
fn collect_struct_fields(
    fields: &[AstDecl],
    is_union: bool,
    packed: bool,
    align: Option<u64>,
    defs: &mut HashMap<String, StructDef>,
) -> Result<StructInfo, String> {
    let mut collected: Vec<StructFieldDecl> = Vec::new();
    for field in fields {
        let AstDeclData::Ivar {
            ivar_type: Some(ty),
            initializer: None,
            ..
        } = &field.data
        else {
            return Err("this struct field form is outside the TUIR struct slice".into());
        };
        let bit_width = field
            .attributes
            .iter()
            .find_map(|attribute| attribute.trim().strip_prefix(':'))
            .map(|width| {
                width.trim().parse::<u64>().map_err(|_| {
                    format!(
                        "bit-field width `{}` at {}:{} must be an integer literal in the TUIR C3d slice",
                        width.trim(),
                        field.line,
                        field.col
                    )
                })
            })
            .transpose()?;
        let field_align = field_layout_attributes(
            &field.attributes,
            &field.std_attributes,
            ty,
            field.line,
            field.col,
        )?;
        let ty = register_inline_types(ty, field.line, field.col, defs)?;
        let name = field.name.clone().unwrap_or_default();
        if name.is_empty() && bit_width.is_none() && ty.anon_struct_body.is_none() {
            return Err(format!(
                "unnamed struct field at {}:{} is outside the TUIR C3d slice",
                field.line, field.col
            ));
        }
        if name.is_empty() && bit_width.is_none() && !ty.is_struct {
            return Err(format!(
                "anonymous member at {}:{} must be a struct or union",
                field.line, field.col
            ));
        }
        collected.push(StructFieldDecl {
            name,
            ty,
            bit_width,
            align: field_align,
            line: field.line,
            col: field.col,
        });
    }
    if collected.is_empty() {
        return Err("empty structs are outside the TUIR struct slice".into());
    }
    Ok(StructInfo {
        is_union,
        packed,
        align,
        fields: collected,
    })
}

fn collect_structs(
    decls: &[AstDecl],
) -> (HashMap<String, StructDef>, HashMap<String, String>) {
    let mut structs = HashMap::new();
    let mut aliases = HashMap::new();
    for decl in decls {
        match &decl.data {
            AstDeclData::Aggregate {
                fields,
                is_union,
                is_forward,
            } => {
                let Some(name) = decl.name.as_ref() else {
                    continue;
                };
                if *is_forward || fields.is_empty() {
                    structs.insert(name.clone(), StructDef::Incomplete);
                    continue;
                }
                let def = match aggregate_attributes(&decl.attributes, &decl.std_attributes)
                    .and_then(|attrs| {
                        collect_struct_fields(
                            fields,
                            *is_union,
                            attrs.packed,
                            attrs.align,
                            &mut structs,
                        )
                    }) {
                    Ok(info) => StructDef::Fields(info),
                    Err(reason) => StructDef::Unsupported(reason),
                };
                structs.insert(name.clone(), def);
            }
            AstDeclData::Typedef {
                aliased_type,
                struct_fields,
                ..
            } => {
                if struct_fields.is_empty() {
                    continue;
                }
                let Some(alias) = decl.name.as_ref() else {
                    continue;
                };
                let tag = aliased_type
                    .as_deref()
                    .filter(|ty| ty.is_struct)
                    .and_then(|ty| ty.name.clone());
                let is_union = aliased_type
                    .as_deref()
                    .is_some_and(|ty| ty.tag == TagKind::Union);
                let name = tag.clone().unwrap_or_else(|| alias.clone());
                if !structs.contains_key(&name) {
                    let def = match aggregate_attributes(&decl.attributes, &decl.std_attributes)
                        .and_then(|attrs| {
                            collect_struct_fields(
                                struct_fields,
                                is_union,
                                attrs.packed,
                                attrs.align,
                                &mut structs,
                            )
                        }) {
                        Ok(info) => StructDef::Fields(info),
                        Err(reason) => StructDef::Unsupported(reason),
                    };
                    structs.insert(name.clone(), def);
                }
                if alias != &name {
                    aliases.insert(alias.clone(), name);
                }
            }
            _ => {}
        }
    }
    (structs, aliases)
}

/// Struct tags a header declares. C2d does not import header layouts yet; a
/// pointer to one of these tags lowers to `Type::Opaque`, so `FILE *` and
/// `DIR *` keep their C identity instead of failing on the missing layout.
fn collect_header_struct_tags(decls: &[AstDecl]) -> HashSet<String> {
    let mut tags = HashSet::new();
    for decl in decls {
        match &decl.data {
            AstDeclData::Aggregate { .. } => {
                if let Some(name) = decl.name.as_ref() {
                    tags.insert(name.clone());
                }
            }
            AstDeclData::Typedef {
                aliased_type: Some(ty),
                ..
            } => {
                if ty.is_struct {
                    if let Some(name) = ty.name.as_ref() {
                        tags.insert(name.clone());
                    }
                }
            }
            _ => {}
        }
    }
    tags
}

/// Classify an object-like C-header macro into the two shapes the C2d slice
/// lowers: a plain object alias (`stdout` → `__stdoutp`) and a no-argument
/// call dereference (`errno` → `(*__error())`). Everything else — constants
/// such as `EOF`, cast expressions, function-like macros (already excluded by
/// the preprocessor) — remains a name with an explicit capability error.
fn macro_header_global(name: &str, body: &str) -> HeaderGlobal {
    let body = body.trim();
    if is_c_identifier(body) {
        return HeaderGlobal::Alias {
            target: body.to_string(),
        };
    }
    if let Some(target) = call_deref_target(body) {
        return HeaderGlobal::CallDeref {
            function: target.to_string(),
        };
    }
    HeaderGlobal::Unsupported {
        message: format!("header macro `{name}` has a form outside the TUIR C2d slice"),
    }
}

fn is_c_identifier(text: &str) -> bool {
    let mut chars = text.chars();
    matches!(chars.next(), Some(c) if c == '_' || c.is_ascii_alphabetic())
        && chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
}

/// `(*__error())` or `*__error()` → `__error`; any other shape → `None`.
fn call_deref_target(body: &str) -> Option<&str> {
    let inner = body
        .strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
        .map(str::trim)
        .unwrap_or(body);
    let inner = inner.strip_prefix('*')?.trim();
    let callee = inner.strip_suffix("()")?.trim();
    is_c_identifier(callee).then_some(callee)
}


impl Builder<'_> {
    fn declare_function(&mut self, decl: &AstDecl) {
        let AstDeclData::Function {
            return_type,
            params,
            has_variadic,
            body,
            is_static,
            throws,
            async_marker,
            ..
        } = &decl.data
        else {
            return;
        };
        let Some(result) = self.type_id(return_type.as_deref(), decl.line, decl.col) else {
            return;
        };
        let mut types = Vec::new();
        for (ty, _) in collect_params(params.as_deref()) {
            let Some(id) = self.param_type_id(&ty, decl.line, decl.col) else {
                return;
            };
            types.push(id);
        }
        // A static prototype without a body declares nothing this TU emits;
        // the definition pass (which runs first) already registered it.
        if *is_static && body.is_none() {
            return;
        }
        if throws.is_some()
            || *async_marker
            || !decl.attributes.is_empty()
            || !decl.std_attributes.is_empty()
        {
            self.error(
                decl.line,
                decl.col,
                "function effects or attributes are outside the TUIR slice",
            );
            return;
        }
        let mut parameter = params.as_deref();
        while let Some(param) = parameter {
            if !param.attributes.is_empty() || !param.std_attributes.is_empty() {
                self.error(
                    decl.line,
                    decl.col,
                    "parameter attributes are outside the TUIR slice",
                );
                return;
            }
            parameter = param.next.as_deref();
        }
        let name = decl.name.clone().unwrap_or_else(|| "<anonymous>".into());
        let signature = FunctionType {
            params: types,
            result,
            variadic: *has_variadic,
        };
        if let Some(existing) = self.module.functions.iter_mut().find(|f| f.name == name) {
            let message = if existing.signature != signature {
                Some(format!("conflicting TUIR function signature `{name}`"))
            } else if body.is_some() && existing.external.is_none() {
                Some(format!("duplicate TUIR function definition `{name}`"))
            } else {
                None
            };
            if let Some(message) = message {
                self.error(decl.line, decl.col, message);
            } else if body.is_some() {
                existing.external = None;
            }
            return;
        }
        self.module.functions.push(Function {
            external: (!*is_static && body.is_none()).then(|| tuir::ExternalSymbol {
                domain: "c".into(),
                link_name: name.clone(),
                calling_convention: "c".into(),
            }),
            linkage: if *is_static {
                tuir::Linkage::Internal
            } else {
                tuir::Linkage::External
            },
            name,
            signature,
            params: Vec::new(),
            blocks: Vec::new(),
            origin: Some(self.node_origin(decl.line, decl.col, decl.end_line, decl.end_col)),
        });
    }

    fn build_function(&mut self, decl: &AstDecl) {
        let AstDeclData::Function {
            return_type,
            params,
            body: Some(body),
            has_variadic,
            ..
        } = &decl.data
        else {
            return;
        };
        let function_id = self
            .module
            .functions
            .iter()
            .position(|f| Some(&f.name) == decl.name.as_ref())
            .unwrap();
        let Some(result_ty) = self.type_id(return_type.as_deref(), decl.line, decl.col) else {
            return;
        };
        let params = collect_params(params.as_deref());
        self.current_function_variadic = *has_variadic;
        self.current_fixed_params = params.iter().filter_map(|(_, name)| name.clone()).collect();
        let mut param_types = Vec::with_capacity(params.len());
        let mut parameter_values = Vec::with_capacity(params.len());
        let mut names = HashMap::new();
        let mut aggregate_parameters = Vec::new();
        for (index, (ty, name)) in params.iter().enumerate() {
            let Some(ty_id) = self.param_type_id(ty, decl.line, decl.col) else {
                return;
            };
            param_types.push(ty_id);
            let value_id = self.module.add_value(Value {
                ty: ty_id,
                kind: ValueKind::Parameter {
                    function: function_id,
                    index,
                },
                origin: Some(self.node_origin(decl.line, decl.col, decl.end_line, decl.end_col)),
            });
            parameter_values.push(value_id);
            if let Some(name) = name {
                if self.is_struct_value(ty_id) {
                    aggregate_parameters.push((name.clone(), ty_id, value_id));
                } else {
                    names.insert(name.clone(), value_id);
                }
            }
        }

        let name = decl.name.clone().unwrap_or_else(|| "<anonymous>".into());
        let linkage = self.module.functions[function_id].linkage;
        let mut function = Function {
            external: None,
            linkage,
            name,
            signature: FunctionType {
                params: param_types,
                result: result_ty,
                variadic: *has_variadic,
            },
            params: parameter_values,
            blocks: vec![Block {
                name: "entry".into(),
                params: Vec::new(),
                instructions: Vec::new(),
                terminator: None,
                origin: Some(self.node_origin(body.line, body.col, body.end_line, body.end_col)),
                terminator_origin: None,
            }],
            origin: Some(self.node_origin(decl.line, decl.col, decl.end_line, decl.end_col)),
        };

        let mut locals = HashMap::new();
        // C 6.7.6.3 value semantics (spec §8.22): an aggregate parameter is a
        // private object, so the name resolves to an entry-block slot holding
        // the passed value. Reads, writes, `&p` and field access all go through
        // that slot; the parameter value itself is used only for the initial
        // store.
        for (name, ty, value) in aggregate_parameters {
            let pointer = self.pointer_type(ty);
            let origin = Some(self.synthetic_origin(decl.line, decl.col));
            let slot = self.module.add_value(Value {
                ty: pointer,
                kind: ValueKind::Instruction {
                    function: function_id,
                    block: 0,
                    index: 0,
                },
                origin: origin.clone(),
            });
            function.blocks[0].instructions.push(Instruction::Alloca {
                result: slot,
                element: ty,
                origin: origin.clone(),
            });
            function.blocks[0].instructions.push(Instruction::Store {
                address: Operand::Value(slot),
                value: Operand::Value(value),
                origin,
            });
            locals.insert(name, (Operand::Value(slot), ty));
        }
        self.current_block = 0;
        self.control_targets.clear();
        self.label_blocks.clear();
        self.defined_labels.clear();
        self.goto_origins.clear();
        self.switch_blocks.clear();
        if !self.build_stmt(function_id, &mut function, 0, body, &mut names, &mut locals) {
            return;
        }
        if !self.finish_labels() {
            return;
        }
        if result_ty == 0 && function.blocks[self.current_block].terminator.is_none() {
            function.blocks[self.current_block].terminator = Some(Terminator::Return(None));
            let mut origin = self.node_origin(body.line, body.col, body.end_line, body.end_col);
            origin.synthetic = true;
            function.blocks[self.current_block].terminator_origin = Some(origin);
        }
        self.terminate_unreachable(&mut function, body.line, body.col);
        if function
            .blocks
            .iter()
            .any(|block| block.terminator.is_none())
        {
            let block = function.blocks.len() - 1;
            self.error(
                body.line,
                body.col,
                format!("unterminated TUIR block {block}"),
            );
            return;
        }
        self.hoist_allocas(function_id, &mut function);
        self.module.functions[function_id] = function;
    }

    fn origin(&self, line: usize, column: usize) -> SourceOrigin {
        let span = self
            .source_map
            .span_from_node((line as u32, column as u32), (line as u32, column as u32));
        let mapped = self.source_map.locate(line).0;
        let path = if mapped.is_empty() {
            None
        } else {
            self.source_map
                .registry()
                .get(span.file)
                .map(|file| file.path.as_str())
        };
        let mut origin = SourceOrigin::new(
            path.unwrap_or(&self.filename),
            span.start_line.max(1),
            span.start_col.max(1),
        );
        origin.synthetic = span.is_synthetic();
        origin
    }

    fn node_origin(
        &self,
        line: usize,
        column: usize,
        end_line: usize,
        end_column: usize,
    ) -> SourceOrigin {
        let mut origin = self.origin(line, column);
        let span = self.source_map.span_from_node(
            (line as u32, column as u32),
            (end_line as u32, end_column as u32),
        );
        origin.synthetic |= end_line == 0 || end_column == 0 || span.is_synthetic();
        origin
    }

    fn synthetic_origin(&self, line: usize, column: usize) -> SourceOrigin {
        let mut origin = self.origin(line, column);
        origin.synthetic = true;
        origin
    }

    fn new_block(&self, name: &str, line: usize, column: usize) -> Block {
        Block {
            name: name.into(),
            params: Vec::new(),
            instructions: Vec::new(),
            terminator: None,
            origin: Some(self.synthetic_origin(line, column)),
            terminator_origin: None,
        }
    }

    /// One C declaration statement, including comma declarators (the AST
    /// chains them through `AstDeclData::Variable::next`, where a continuation
    /// keeps `var_type: None` and shares the head's type). C3c opens
    /// aggregate/string initializers, `extern` and `static` locals.
    fn build_local_decl(
        &mut self,
        function_id: usize,
        function: &mut Function,
        decl: &AstDecl,
        inherited: Option<&AstType>,
        names: &mut HashMap<String, tuir::ValueId>,
        locals: &mut HashMap<String, (Operand, usize)>,
    ) -> bool {
        let AstDeclData::Variable {
            var_type,
            init,
            is_block_qual,
            is_static,
            is_extern,
            next,
            ..
        } = &decl.data
        else {
            self.error(
                decl.line,
                decl.col,
                "only scalar local variables are supported in this TUIR slice",
            );
            return false;
        };
        let Some(name) = decl.name.as_deref() else {
            self.error(decl.line, decl.col, "local variable requires a name");
            return false;
        };
        if *is_block_qual {
            self.error(
                decl.line,
                decl.col,
                "`__block` declarations are outside the TUIR block slice",
            );
            return false;
        }
        let ty_ast = var_type.as_deref().or(inherited);
        let Some(ty_ast) = ty_ast else {
            self.error(
                decl.line,
                decl.col,
                "missing type is outside the TUIR minimum slice",
            );
            return false;
        };

        let handled = if *is_extern {
            if init.is_some() {
                self.error(
                    decl.line,
                    decl.col,
                    "a block-scope extern declaration cannot have an initializer in the TUIR C3c slice",
                );
                false
            } else if self.globals.contains_key(name) || self.header_globals.contains_key(name) {
                true
            } else {
                let before = self.errors.len();
                self.register_file_global(decl, Some(ty_ast), None, false, true);
                self.errors.len() == before
            }
        } else if *is_static {
            self.build_static_local_decl(function_id, function, decl, name, ty_ast, init.as_deref(), names, locals)
        } else {
            self.build_automatic_local(
                function_id,
                function,
                decl,
                name,
                ty_ast,
                init.as_deref(),
                names,
                locals,
            )
        };
        if !handled {
            return false;
        }
        match next {
            Some(next) => {
                self.build_local_decl(function_id, function, next, Some(ty_ast), names, locals)
            }
            None => true,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn build_static_local_decl(
        &mut self,
        function_id: usize,
        function: &mut Function,
        decl: &AstDecl,
        name: &str,
        ty_ast: &AstType,
        init: Option<&AstExpr>,
        names: &mut HashMap<String, tuir::ValueId>,
        locals: &mut HashMap<String, (Operand, usize)>,
    ) -> bool {
        let Some(ty) = self.object_type_id(ty_ast, init, decl.line, decl.col) else {
            return false;
        };
        if matches!(self.module.types.get(ty), Some(Type::Block(_))) {
            self.error(
                decl.line,
                decl.col,
                "static Block locals are outside the TUIR block slice",
            );
            return false;
        }
        if matches!(
            self.module.types.get(ty),
            Some(Type::Void | Type::Opaque(_) | Type::Block(_))
        ) {
            self.error(
                decl.line,
                decl.col,
                "static local object requires a complete, non-function type",
            );
            return false;
        }
        let thread_local = decl
            .attributes
            .iter()
            .any(|attribute| attribute == "__tuzo_thread_local");
        let Some(address) =
            self.build_static_local(function_id, function, decl, name, ty, init, thread_local)
        else {
            return false;
        };
        names.remove(name);
        locals.insert(name.to_string(), (address, ty));
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn build_automatic_local(
        &mut self,
        function_id: usize,
        function: &mut Function,
        decl: &AstDecl,
        name: &str,
        ty_ast: &AstType,
        init: Option<&AstExpr>,
        names: &mut HashMap<String, tuir::ValueId>,
        locals: &mut HashMap<String, (Operand, usize)>,
    ) -> bool {
        let block_id = self.current_block;
        let Some(ty) = self.object_type_id(ty_ast, init, decl.line, decl.col) else {
            return false;
        };
        if matches!(self.module.types.get(ty), Some(Type::Array { .. }))
            && self.array_element_ends_in_function(ty)
        {
            self.error(
                decl.line,
                decl.col,
                "arrays of function pointers are outside the TUIR slice",
            );
            return false;
        }
        let Some(
            Type::I32
            | Type::I8
            | Type::Bool
            | Type::Pointer(_)
            | Type::Function(_)
            | Type::Block(_)
            | Type::Struct { .. }
            | Type::Array { .. }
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
            | Type::VaList,
        ) = self.module.types.get(ty)
        else {
            self.error(
                decl.line,
                decl.col,
                "only scalar, pointer, function, block, struct, and array locals are supported",
            );
            return false;
        };
        let pointer = self.pointer_type(ty);
        let address = self.module.add_value(Value {
            ty: pointer,
            kind: ValueKind::Instruction {
                function: function_id,
                block: block_id,
                index: function.blocks[block_id].instructions.len(),
            },
            origin: Some(self.node_origin(
                decl.line,
                decl.col,
                decl.end_line,
                decl.end_col,
            )),
        });
        function.blocks[block_id]
            .instructions
            .push(Instruction::Alloca {
                result: address,
                element: ty,
                origin: Some(self.node_origin(
                    decl.line,
                    decl.col,
                    decl.end_line,
                    decl.end_col,
                )),
            });
        let address = Operand::Value(address);
        if let Some(init) = init {
            if !self.build_local_initializer(function_id, function, address.clone(), ty, init, names, locals)
            {
                return false;
            }
        }
        names.remove(name);
        locals.insert(name.to_string(), (address, ty));
        true
    }

    fn build_stmt(
        &mut self,
        function_id: usize,
        function: &mut Function,
        mut block_id: usize,
        stmt: &AstStmt,
        names: &mut HashMap<String, tuir::ValueId>,
        locals: &mut HashMap<String, (Operand, usize)>,
    ) -> bool {
        if matches!(
            stmt.kind,
            tuzo_ast::AstStmtKind::Break | tuzo_ast::AstStmtKind::Continue
        ) {
            let is_break = stmt.kind == tuzo_ast::AstStmtKind::Break;
            let target = if is_break {
                match self.control_targets.last() {
                    Some(ControlTarget::Loop { exit, .. })
                    | Some(ControlTarget::Switch { exit }) => *exit,
                    None => {
                        self.error(stmt.line, stmt.col, "`break` is not inside a loop or switch");
                        return false;
                    }
                }
            } else {
                match self
                    .control_targets
                    .iter()
                    .rev()
                    .find(|target| matches!(target, ControlTarget::Loop { .. }))
                {
                    Some(ControlTarget::Loop { step, .. }) => *step,
                    _ => {
                        self.error(stmt.line, stmt.col, "`continue` is not inside a loop");
                        return false;
                    }
                }
            };
            self.jump(function, target, stmt);
            return true;
        }
        match &stmt.data {
            AstStmtData::While { cond, body } => self.build_loop(
                function_id,
                function,
                stmt,
                None,
                Some(cond),
                None,
                body,
                false,
                names,
                locals,
            ),
            AstStmtData::Do { body, cond } => self.build_loop(
                function_id,
                function,
                stmt,
                None,
                Some(cond),
                None,
                body,
                true,
                names,
                locals,
            ),
            AstStmtData::For {
                init,
                cond,
                incr,
                body,
            } => self.build_loop(
                function_id,
                function,
                stmt,
                init.as_deref(),
                cond.as_deref(),
                incr.as_deref(),
                body,
                false,
                names,
                locals,
            ),
            AstStmtData::Compound(stmts) => {
                let mut scope_names = names.clone();
                let mut scope_locals = locals.clone();
                for child in stmts {
                    if function.blocks[self.current_block].terminator.is_some() {
                        // Nothing falls into this statement, but a `label`,
                        // `case` or `default` inside it is still a jump target;
                        // keep lowering into a fresh unreachable block so every
                        // emitted block stays well-formed.
                        let dead = function.blocks.len();
                        function
                            .blocks
                            .push(self.new_block("dead", child.line, child.col));
                        self.current_block = dead;
                        block_id = dead;
                    }
                    if !self.build_stmt(
                        function_id,
                        function,
                        block_id,
                        child,
                        &mut scope_names,
                        &mut scope_locals,
                    ) {
                        return false;
                    }
                    block_id = self.current_block;
                }
                true
            }
            AstStmtData::Attributed {
                statement: Some(inner),
                ..
            } => self.build_stmt(function_id, function, block_id, inner, names, locals),
            AstStmtData::Return(value) => {
                let operand = if let Some(value) = value {
                    match self.build_expr(function_id, function, value, names, locals) {
                        Some(operand) => {
                            if self
                                .module
                                .operand_type(&operand)
                                .and_then(|ty| self.module.types.get(ty))
                                .is_some_and(|ty| matches!(ty, Type::Block(_)))
                            {
                                self.error(
                                    value.line,
                                    value.col,
                                    "returning a block value would escape the creating frame and is outside the TUIR block slice",
                                );
                                return false;
                            }
                            let Some(converted) = self.convert(
                                function_id,
                                function,
                                operand,
                                function.signature.result,
                                value,
                            ) else {
                                return false;
                            };
                            Some(converted)
                        }
                        None => return false,
                    }
                } else {
                    None
                };
                let block_id = self.current_block;
                function.blocks[block_id].terminator = Some(Terminator::Return(operand));
                function.blocks[block_id].terminator_origin =
                    Some(self.node_origin(stmt.line, stmt.col, stmt.end_line, stmt.end_col));
                true
            }
            AstStmtData::Decl(decl) => {
                self.current_block = block_id;
                self.build_local_decl(function_id, function, decl, None, names, locals)
            }
            AstStmtData::Expr(expr) => {
                if let AstExprData::MsgSend {
                    receiver,
                    is_class_method,
                    is_super,
                    selector,
                    args,
                    ..
                } = &expr.data
                {
                    return self
                        .lower_msg_send(
                            function_id,
                            function,
                            expr,
                            receiver,
                            selector,
                            args,
                            *is_class_method,
                            *is_super,
                            names,
                            locals,
                            false,
                        )
                        .is_some();
                }
                if let AstExprData::FuncCall {
                    name,
                    callee: None,
                    args,
                    ..
                } = &expr.data
                {
                    if matches!(name.as_str(), "va_start" | "va_arg" | "va_copy" | "va_end") {
                        return self.build_va_call(function_id, function, expr, name, args, names, locals).is_some();
                    }
                    if !names.contains_key(name)
                        && !locals.contains_key(name)
                        && !self.globals.contains_key(name)
                        && !self.is_block_free_name(names, locals, name)
                    {
                        return self
                            .build_direct_call(
                                function_id,
                                function,
                                expr,
                                name,
                                args,
                                names,
                                locals,
                                true,
                            )
                            .is_some();
                    }
                }
                if let AstExprData::FuncCall {
                    name, callee, args, ..
                } = &expr.data
                {
                    return self
                        .build_value_call(
                            function_id,
                            function,
                            expr,
                            name,
                            callee.as_deref(),
                            args,
                            names,
                            locals,
                            true,
                        )
                        .is_some();
                }
                self.build_expr(function_id, function, expr, names, locals)
                    .is_some()
            }
            AstStmtData::If { cond, then, else_ } => {
                let Some(condition) = self.build_expr(function_id, function, cond, names, locals)
                else {
                    return false;
                };
                let Some(condition) = self.to_bool(function_id, function, condition, cond)
                else {
                    return false;
                };
                let then_block = function.blocks.len();
                function
                    .blocks
                    .push(self.new_block("if.then", stmt.line, stmt.col));
                let else_block = then_block + 1;
                function
                    .blocks
                    .push(self.new_block("if.else", stmt.line, stmt.col));
                let source_block = self.current_block;
                function.blocks[source_block].terminator = Some(Terminator::Branch {
                    condition,
                    then_block,
                    then_args: Vec::new(),
                    else_block,
                    else_args: Vec::new(),
                });
                function.blocks[source_block].terminator_origin =
                    Some(self.node_origin(cond.line, cond.col, cond.end_line, cond.end_col));
                let mut then_names = names.clone();
                let mut then_locals = locals.clone();
                self.current_block = then_block;
                if !self.build_stmt(
                    function_id,
                    function,
                    then_block,
                    then,
                    &mut then_names,
                    &mut then_locals,
                ) {
                    return false;
                }
                let then_end = self.current_block;
                let then_reaches_merge = function.blocks[then_end].terminator.is_none();
                let mut else_names = names.clone();
                let mut else_locals = locals.clone();
                self.current_block = else_block;
                if let Some(else_) = else_ {
                    if !self.build_stmt(
                        function_id,
                        function,
                        else_block,
                        else_,
                        &mut else_names,
                        &mut else_locals,
                    ) {
                        return false;
                    }
                }
                let else_end = self.current_block;
                let else_reaches_merge = function.blocks[else_end].terminator.is_none();
                if !then_reaches_merge && !else_reaches_merge {
                    self.current_block = else_end;
                    return true;
                }
                let merge_block = function.blocks.len();
                function
                    .blocks
                    .push(self.new_block("if.end", stmt.line, stmt.col));
                if then_reaches_merge {
                    function.blocks[then_end].terminator = Some(Terminator::Jump {
                        target: merge_block,
                        args: Vec::new(),
                    });
                    function.blocks[then_end].terminator_origin =
                        Some(self.synthetic_origin(stmt.line, stmt.col));
                }
                if else_reaches_merge {
                    function.blocks[else_end].terminator = Some(Terminator::Jump {
                        target: merge_block,
                        args: Vec::new(),
                    });
                    function.blocks[else_end].terminator_origin =
                        Some(self.synthetic_origin(stmt.line, stmt.col));
                }
                self.current_block = merge_block;
                true
            }
            AstStmtData::Switch { expr, body } => {
                self.build_switch(function_id, function, stmt, expr, body, names, locals)
            }
            AstStmtData::Case { body, .. } => {
                let Some(block) = self
                    .switch_blocks
                    .get(&(stmt as *const AstStmt as usize))
                    .copied()
                else {
                    self.error(stmt.line, stmt.col, "`case` label is not inside a switch");
                    return false;
                };
                self.jump(function, block, stmt);
                self.current_block = block;
                self.build_stmt(function_id, function, block, body, names, locals)
            }
            AstStmtData::Default(body) => {
                let Some(block) = self
                    .switch_blocks
                    .get(&(stmt as *const AstStmt as usize))
                    .copied()
                else {
                    self.error(stmt.line, stmt.col, "`default` label is not inside a switch");
                    return false;
                };
                self.jump(function, block, stmt);
                self.current_block = block;
                self.build_stmt(function_id, function, block, body, names, locals)
            }
            AstStmtData::Goto(name) => {
                let target = match self.label_blocks.get(name) {
                    Some(block) => *block,
                    None => {
                        // A forward `goto` creates the label block; the label
                        // statement later reuses it, and `finish_labels`
                        // reports a label the function never defines.
                        let block = function.blocks.len();
                        let mut origin = self.node_origin(stmt.line, stmt.col, stmt.end_line, stmt.end_col);
                        origin.synthetic = false;
                        function.blocks.push(Block {
                            name: format!("label.{name}"),
                            params: Vec::new(),
                            instructions: Vec::new(),
                            terminator: None,
                            origin: Some(origin),
                            terminator_origin: None,
                        });
                        self.label_blocks.insert(name.clone(), block);
                        self.goto_origins
                            .entry(name.clone())
                            .or_insert((stmt.line, stmt.col));
                        block
                    }
                };
                self.jump(function, target, stmt);
                true
            }
            AstStmtData::Label(name) => {
                if !self.defined_labels.insert(name.clone()) {
                    self.error(stmt.line, stmt.col, format!("duplicate label `{name}`"));
                    return false;
                }
                let target = match self.label_blocks.get(name) {
                    Some(block) => *block,
                    None => {
                        let block = function.blocks.len();
                        let mut origin = self.node_origin(stmt.line, stmt.col, stmt.end_line, stmt.end_col);
                        origin.synthetic = false;
                        function.blocks.push(Block {
                            name: format!("label.{name}"),
                            params: Vec::new(),
                            instructions: Vec::new(),
                            terminator: None,
                            origin: Some(origin),
                            terminator_origin: None,
                        });
                        self.label_blocks.insert(name.clone(), block);
                        block
                    }
                };
                self.jump(function, target, stmt);
                self.current_block = target;
                true
            }
            _ => {
                self.error(
                    stmt.line,
                    stmt.col,
                    "statement is outside the current TUIR builder slice",
                );
                false
            }
        }
    }

    fn jump(&self, function: &mut Function, target: usize, stmt: &AstStmt) {
        let block = &mut function.blocks[self.current_block];
        if block.terminator.is_none() {
            block.terminator = Some(Terminator::Jump {
                target,
                args: Vec::new(),
            });
            block.terminator_origin =
                Some(self.node_origin(stmt.line, stmt.col, stmt.end_line, stmt.end_col));
        }
    }

    /// Report the first `goto` whose label the function never defines, in
    /// source order so the diagnostic does not depend on map iteration.
    fn finish_labels(&mut self) -> bool {
        let mut pending: Vec<(String, usize, usize)> = self
            .goto_origins
            .iter()
            .filter(|(name, _)| !self.defined_labels.contains(*name))
            .map(|(name, (line, col))| (name.clone(), *line, *col))
            .collect();
        pending.sort_by_key(|(_, line, col)| (*line, *col));
        let Some((name, line, col)) = pending.into_iter().next() else {
            return true;
        };
        self.error(line, col, format!("goto to undefined label `{name}`"));
        false
    }

    /// Close blocks no edge can enter as `unreachable`; a block that is
    /// reachable but still lacks a terminator is a real builder bug and keeps
    /// the `unterminated TUIR block` error.
    fn terminate_unreachable(&mut self, function: &mut Function, line: usize, col: usize) {
        if function.blocks.is_empty() {
            return;
        }
        let mut reachable = vec![false; function.blocks.len()];
        reachable[0] = true;
        let mut work = vec![0usize];
        while let Some(block) = work.pop() {
            let successors: Vec<usize> = match &function.blocks[block].terminator {
                Some(Terminator::Branch {
                    then_block,
                    else_block,
                    ..
                }) => vec![*then_block, *else_block],
                Some(Terminator::Jump { target, .. }) => vec![*target],
                _ => Vec::new(),
            };
            for target in successors {
                if let Some(seen) = reachable.get_mut(target) {
                    if !*seen {
                        *seen = true;
                        work.push(target);
                    }
                }
            }
        }
        for (index, block) in function.blocks.iter_mut().enumerate() {
            if block.terminator.is_none() && !reachable[index] {
                block.terminator = Some(Terminator::Unreachable);
                block.terminator_origin = Some(self.synthetic_origin(line, col));
            }
        }
    }

    /// C automatic storage lives in the function frame: a `goto` or a `case`
    /// label can be entered without running the block that declared a local,
    /// so every alloca is hoisted into the entry block where it dominates all
    /// uses (C4a). Pre-existing entry instructions keep their order; the value
    /// table records the rebuilt block/index of every instruction.
    fn hoist_allocas(&mut self, function_id: usize, function: &mut Function) {
        let mut allocas = Vec::new();
        for block in function.blocks.iter_mut() {
            let mut kept = Vec::with_capacity(block.instructions.len());
            for instruction in block.instructions.drain(..) {
                if matches!(instruction, Instruction::Alloca { .. }) {
                    allocas.push(instruction);
                } else {
                    kept.push(instruction);
                }
            }
            block.instructions = kept;
        }
        if allocas.is_empty() {
            return;
        }
        function.blocks[0].instructions.splice(0..0, allocas);
        for (block, body) in function.blocks.iter().enumerate() {
            for (index, instruction) in body.instructions.iter().enumerate() {
                for result in tuir::instruction_results(instruction) {
                    if let Some(value) = self.module.values.get_mut(result) {
                        value.kind = ValueKind::Instruction {
                            function: function_id,
                            block,
                            index,
                        };
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn build_loop(
        &mut self,
        function_id: usize,
        function: &mut Function,
        stmt: &AstStmt,
        init: Option<&AstStmt>,
        cond: Option<&AstExpr>,
        incr: Option<&AstExpr>,
        body: &AstStmt,
        body_first: bool,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> bool {
        let mut names = names.clone();
        let mut locals = locals.clone();
        if let Some(init) = init {
            if !self.build_stmt(
                function_id,
                function,
                self.current_block,
                init,
                &mut names,
                &mut locals,
            ) {
                return false;
            }
        }
        let condition = function.blocks.len();
        function
            .blocks
            .push(self.new_block("loop.cond", stmt.line, stmt.col));
        let body_block = function.blocks.len();
        function
            .blocks
            .push(self.new_block("loop.body", stmt.line, stmt.col));
        let step = function.blocks.len();
        function
            .blocks
            .push(self.new_block("loop.step", stmt.line, stmt.col));
        let exit = function.blocks.len();
        function
            .blocks
            .push(self.new_block("loop.end", stmt.line, stmt.col));
        self.jump(
            function,
            if body_first { body_block } else { condition },
            stmt,
        );
        self.current_block = body_block;
        self.control_targets.push(ControlTarget::Loop {
            exit,
            step: if incr.is_some() { step } else { condition },
        });
        let built = self.build_stmt(
            function_id,
            function,
            body_block,
            body,
            &mut names.clone(),
            &mut locals.clone(),
        );
        self.control_targets.pop();
        if !built {
            return false;
        }
        self.jump(
            function,
            if incr.is_some() { step } else { condition },
            stmt,
        );
        self.current_block = step;
        let step_reachable = function.blocks.iter().any(|block| matches!(block.terminator, Some(Terminator::Jump { target, .. }) if target == step));
        if step_reachable {
            if let Some(incr) = incr {
                if self
                    .build_expr(function_id, function, incr, &names, &locals)
                    .is_none()
                {
                    return false;
                }
            }
            self.jump(function, condition, stmt);
        } else {
            function.blocks[step].terminator = Some(Terminator::Unreachable);
            function.blocks[step].terminator_origin =
                Some(self.synthetic_origin(stmt.line, stmt.col));
        }
        self.current_block = condition;
        let condition_reachable = function.blocks.iter().any(|block| matches!(block.terminator, Some(Terminator::Jump { target, .. }) if target == condition));
        if condition_reachable {
            let value = if let Some(cond) = cond {
                let Some(value) = self.build_expr(function_id, function, cond, &names, &locals)
                else {
                    return false;
                };
                let Some(value) = self.to_bool(function_id, function, value, cond) else {
                    return false;
                };
                value
            } else {
                Operand::Bool(true)
            };
            function.blocks[self.current_block].terminator = Some(Terminator::Branch {
                condition: value,
                then_block: body_block,
                then_args: Vec::new(),
                else_block: exit,
                else_args: Vec::new(),
            });
            function.blocks[self.current_block].terminator_origin =
                Some(self.node_origin(stmt.line, stmt.col, stmt.end_line, stmt.end_col));
        } else {
            function.blocks[condition].terminator = Some(Terminator::Unreachable);
            function.blocks[condition].terminator_origin =
                Some(self.synthetic_origin(stmt.line, stmt.col));
        }
        self.current_block = exit;
        true
    }

    /// C 6.8.4.2: case labels become the blocks of a dispatch chain built from
    /// equality tests; fallthrough is the natural jump between consecutive
    /// label blocks, and `break` targets the shared end block.
    #[allow(clippy::too_many_arguments)]
    fn build_switch(
        &mut self,
        function_id: usize,
        function: &mut Function,
        stmt: &AstStmt,
        expr: &AstExpr,
        body: &AstStmt,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> bool {
        let Some(value) = self.build_expr(function_id, function, expr, names, locals) else {
            return false;
        };
        let Some(control_ty) = self.module.operand_type(&value) else {
            return false;
        };
        if !self
            .module
            .types
            .get(control_ty)
            .is_some_and(|ty| ty.is_integer() || *ty == Type::Bool)
        {
            self.error(
                expr.line,
                expr.col,
                "switch control expression must have an integer type",
            );
            return false;
        }
        // C 6.8.4.2p5: the controlling expression undergoes the integer
        // promotions, and case constants are converted to that type.
        let promoted = self.promote_integer(control_ty);
        let Some(value) = self.convert(function_id, function, value, promoted, expr) else {
            return false;
        };
        let Some(promoted_ty) = self.module.types.get(promoted).cloned() else {
            return false;
        };

        let mut labels = Vec::new();
        if !self.collect_switch_labels(body, function, &promoted_ty, &mut labels) {
            return false;
        }
        let mut seen: HashMap<u64, ()> = HashMap::new();
        let mut default_block = None;
        for label in &labels {
            match label.key {
                Some(key) => {
                    if seen.insert(key, ()).is_some() {
                        self.error(label.line, label.col, "duplicate `case` value in one switch");
                        return false;
                    }
                }
                None => {
                    if default_block.is_some() {
                        self.error(label.line, label.col, "multiple `default` labels in one switch");
                        return false;
                    }
                    default_block = Some(label.block);
                }
            }
        }

        let end = function.blocks.len();
        function
            .blocks
            .push(self.new_block("switch.end", stmt.line, stmt.col));
        let dispatch = function.blocks.len();
        function
            .blocks
            .push(self.new_block("switch.dispatch", stmt.line, stmt.col));
        self.jump(function, dispatch, stmt);
        self.current_block = dispatch;
        for label in &labels {
            let Some(text) = label.text.clone() else {
                continue;
            };
            let Some(constant) = self.emit_int_const(function_id, function, promoted, text, expr)
            else {
                return false;
            };
            let Some(condition) =
                self.compare(function_id, function, value.clone(), constant, false, expr)
            else {
                return false;
            };
            let next = function.blocks.len();
            function
                .blocks
                .push(self.new_block("switch.check", stmt.line, stmt.col));
            let current = self.current_block;
            function.blocks[current].terminator = Some(Terminator::Branch {
                condition,
                then_block: label.block,
                then_args: Vec::new(),
                else_block: next,
                else_args: Vec::new(),
            });
            function.blocks[current].terminator_origin =
                Some(self.node_origin(stmt.line, stmt.col, stmt.end_line, stmt.end_col));
            self.current_block = next;
        }
        self.jump(function, default_block.unwrap_or(end), stmt);

        let body_entry = function.blocks.len();
        function
            .blocks
            .push(self.new_block("switch.body", stmt.line, stmt.col));
        self.current_block = body_entry;
        self.control_targets.push(ControlTarget::Switch { exit: end });
        let mut body_names = names.clone();
        let mut body_locals = locals.clone();
        let built = self.build_stmt(
            function_id,
            function,
            body_entry,
            body,
            &mut body_names,
            &mut body_locals,
        );
        self.control_targets.pop();
        if !built {
            return false;
        }
        self.jump(function, end, stmt);
        self.current_block = end;
        true
    }

    /// Assign every `case`/`default` in the switch body (in source order) its
    /// label block. A nested `switch` owns its own labels, so its body is
    /// skipped. Multi-value labels arrive as stacked `Case` nodes, which yields
    /// one empty block per value, exactly like separate labels.
    fn collect_switch_labels(
        &mut self,
        stmt: &AstStmt,
        function: &mut Function,
        control: &Type,
        labels: &mut Vec<SwitchLabel>,
    ) -> bool {
        match &stmt.data {
            AstStmtData::Compound(stmts) => {
                for child in stmts {
                    if !self.collect_switch_labels(child, function, control, labels) {
                        return false;
                    }
                }
                true
            }
            AstStmtData::Case { value, body } => {
                let Some(raw) = self.constant_int(value) else {
                    self.error(
                        value.line,
                        value.col,
                        "case label must be an integer constant expression",
                    );
                    return false;
                };
                let index = labels.iter().filter(|label| label.key.is_some()).count();
                let block = function.blocks.len();
                function.blocks.push(
                    self.new_block(&format!("switch.case.{index}"), stmt.line, stmt.col),
                );
                self.switch_blocks
                    .insert(stmt as *const AstStmt as usize, block);
                labels.push(SwitchLabel {
                    block,
                    key: Some(case_key(control, raw)),
                    text: Some(case_text(control, raw)),
                    line: stmt.line,
                    col: stmt.col,
                });
                self.collect_switch_labels(body, function, control, labels)
            }
            AstStmtData::Default(body) => {
                let block = function.blocks.len();
                function
                    .blocks
                    .push(self.new_block("switch.default", stmt.line, stmt.col));
                self.switch_blocks
                    .insert(stmt as *const AstStmt as usize, block);
                labels.push(SwitchLabel {
                    block,
                    key: None,
                    text: None,
                    line: stmt.line,
                    col: stmt.col,
                });
                self.collect_switch_labels(body, function, control, labels)
            }
            AstStmtData::Switch { .. } | AstStmtData::SwitchPat { .. } => true,
            AstStmtData::Attributed {
                statement: Some(inner),
                ..
            } => self.collect_switch_labels(inner, function, control, labels),
            AstStmtData::If { then, else_, .. } => {
                if !self.collect_switch_labels(then, function, control, labels) {
                    return false;
                }
                match else_ {
                    Some(else_) => self.collect_switch_labels(else_, function, control, labels),
                    None => true,
                }
            }
            AstStmtData::While { body, .. }
            | AstStmtData::Do { body, .. }
            | AstStmtData::For { body, .. } => {
                self.collect_switch_labels(body, function, control, labels)
            }
            _ => true,
        }
    }

    fn convert(
        &mut self,
        function_id: usize,
        function: &mut Function,
        value: Operand,
        target: usize,
        expr: &AstExpr,
    ) -> Option<Operand> {
        let source = self.module.operand_type(&value)?;
        if source == target {
            return Some(value);
        }
        let source_ty = self.module.types.get(source).cloned();
        let target_ty = self.module.types.get(target).cloned();
        if let (
            Some(Type::Pointer(from)),
            Some(Type::Pointer(to)),
        ) = (source_ty.clone(), target_ty.clone())
        {
            let from_void = self.module.types.get(from) == Some(&Type::Void);
            let to_void = self.module.types.get(to) == Some(&Type::Void);
            if from_void || to_void {
                return self.emit_ptr_cast(function_id, function, value, target, expr);
            }
            if self.is_object_pointer(source) && self.is_object_pointer(target) {
                return self.emit_ptr_cast(function_id, function, value, target, expr);
            }
        }
        if matches!(
            target_ty,
            Some(Type::Pointer(_) | Type::Function(_) | Type::Block(_))
        ) && self.zero_constant(function, &value)
        {
            return self.emit_null_pointer(function_id, function, target, expr);
        }
        if source_ty
            .as_ref()
            .is_some_and(|ty| matches!(ty, Type::Struct { .. }))
            || target_ty
                .as_ref()
                .is_some_and(|ty| matches!(ty, Type::Struct { .. }))
        {
            self.error(
                expr.line,
                expr.col,
                "aggregate cast is outside the TUIR C4b slice",
            );
            return None;
        }
        let source_scalar = source_ty
            .as_ref()
            .is_some_and(|ty| ty.is_integer() || *ty == Type::Bool || ty.is_float());
        let target_scalar = target_ty
            .as_ref()
            .is_some_and(|ty| ty.is_integer() || *ty == Type::Bool || ty.is_float());
        if !source_scalar || !target_scalar {
            self.error(
                expr.line,
                expr.col,
                "conversion is outside the TUIR scalar/pointer slice",
            );
            return None;
        }
        let source_float = source_ty.as_ref().is_some_and(Type::is_float);
        let target_float = target_ty.as_ref().is_some_and(Type::is_float);
        let target_bool = target_ty.as_ref() == Some(&Type::Bool);
        let block = self.current_block;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let result = self.module.add_value(Value {
            ty: target,
            kind: ValueKind::Instruction {
                function: function_id,
                block,
                index: function.blocks[block].instructions.len(),
            },
            origin: origin.clone(),
        });
        let instruction = match (source_float, target_float, target_bool) {
            (true, true, _) => Instruction::FpConvert {
                result,
                value,
                target,
                origin,
            },
            (true, false, true) => Instruction::FloatToBool {
                result,
                value,
                origin,
            },
            (true, false, false) => Instruction::FloatToInt {
                result,
                value,
                target,
                origin,
            },
            (false, true, _) => Instruction::IntToFloat {
                result,
                value,
                target,
                origin,
            },
            (false, false, _) => Instruction::IntConvert {
                result,
                value,
                target,
                origin,
            },
        };
        function.blocks[block].instructions.push(instruction);
        Some(Operand::Value(result))
    }

    /// C truth value: a pointer tests `!= null`, other scalars convert to bool.
    fn to_bool(
        &mut self,
        function_id: usize,
        function: &mut Function,
        value: Operand,
        expr: &AstExpr,
    ) -> Option<Operand> {
        let ty = self.module.operand_type(&value)?;
        if matches!(
            self.module.types.get(ty),
            Some(Type::Pointer(_) | Type::Function(_))
        ) {
            let null = self.emit_null_pointer(function_id, function, ty, expr)?;
            let is_null = self.compare(function_id, function, value, null, false, expr)?;
            return self.invert_bool(function_id, function, is_null, expr);
        }
        self.convert(function_id, function, value, self.bool_type_id(), expr)
    }

    fn emit_ptr_cast(
        &mut self,
        function_id: usize,
        function: &mut Function,
        value: Operand,
        target: usize,
        expr: &AstExpr,
    ) -> Option<Operand> {
        let block = self.current_block;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let result = self.module.add_value(Value {
            ty: target,
            kind: ValueKind::Instruction {
                function: function_id,
                block,
                index: function.blocks[block].instructions.len(),
            },
            origin: origin.clone(),
        });
        function.blocks[block].instructions.push(Instruction::PtrCast {
            result,
            value,
            target,
            origin,
        });
        Some(Operand::Value(result))
    }

    fn emit_null_pointer(
        &mut self,
        function_id: usize,
        function: &mut Function,
        pointer: usize,
        expr: &AstExpr,
    ) -> Option<Operand> {
        let block = self.current_block;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let result = self.module.add_value(Value {
            ty: pointer,
            kind: ValueKind::Instruction {
                function: function_id,
                block,
                index: function.blocks[block].instructions.len(),
            },
            origin: origin.clone(),
        });
        function.blocks[block].instructions.push(Instruction::NullPointer {
            result,
            pointer,
            origin,
        });
        Some(Operand::Value(result))
    }

    /// Operands of a function-pointer comparison. Both sides must share one
    /// signature; the opposing side may only be the null pointer constant
    /// `0`, which becomes a `null.ptr` of the function type (C17 6.5.9p2 —
    /// never an integer conversion).
    #[allow(clippy::too_many_arguments)]
    fn function_pointer_pair(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        lhs: Operand,
        lhs_ty: usize,
        lhs_expr: &AstExpr,
        rhs: Operand,
        rhs_ty: usize,
        rhs_expr: &AstExpr,
        message: &str,
    ) -> Option<(Operand, Operand)> {
        let lhs_function = matches!(self.module.types.get(lhs_ty), Some(Type::Function(_)));
        let rhs_function = matches!(self.module.types.get(rhs_ty), Some(Type::Function(_)));
        let is_zero = |e: &AstExpr| matches!(e.data, AstExprData::Int(0));
        match (lhs_function, rhs_function) {
            (true, true) if lhs_ty == rhs_ty => Some((lhs, rhs)),
            (true, false) if is_zero(rhs_expr) => {
                let null = self.emit_null_pointer(function_id, function, lhs_ty, expr)?;
                Some((lhs, null))
            }
            (false, true) if is_zero(lhs_expr) => {
                let null = self.emit_null_pointer(function_id, function, rhs_ty, expr)?;
                Some((null, rhs))
            }
            _ => {
                self.error(expr.line, expr.col, message);
                None
            }
        }
    }

    fn build_address(
        &mut self,
        function_id: usize,
        function: &mut Function,
        operand: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<Operand> {
        self.build_lvalue(function_id, function, operand, names, locals)
            .map(|(address, _)| address)
    }

    fn build_lvalue(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<(Operand, usize)> {
        match &expr.data {
            AstExprData::VarRef { name, .. } => {
                if let Some((address, ty)) = locals.get(name) {
                    return Some((address.clone(), *ty));
                }
                if self.globals.contains_key(name) {
                    return self.global_lvalue(function_id, function, expr, name);
                }
                if let Some(global) = self.header_globals.get(name).cloned() {
                    return self.header_global_address(function_id, function, expr, name, &global);
                }
                if let Some(ty) = self.block_free_type(name) {
                    let message = match self.module.types.get(ty) {
                        Some(Type::Struct { .. }) => {
                            "capturing a struct value is outside the TUIR block slice"
                        }
                        Some(Type::Block(_)) => {
                            "capturing a block value is outside the TUIR block slice"
                        }
                        _ => "capturing this value in an lvalue position is outside the TUIR block slice",
                    };
                    self.error(expr.line, expr.col, message);
                    return None;
                }
                self.error(expr.line, expr.col, format!("unknown local `{name}`"));
                None
            }
            AstExprData::Paren(inner) => {
                self.build_lvalue(function_id, function, inner, names, locals)
            }
            AstExprData::IvarRef { ivar, cls, obj } => self.build_ivar_address(
                function_id, function, expr, ivar, cls, obj, names, locals,
            ),
            AstExprData::Subscript { object, key } => self
                .build_subscript_address(
                    function_id, function, expr, object, key, names, locals,
                ),
            AstExprData::Unary { op: 3, operand, .. } => {
                let pointer = self.build_expr(function_id, function, operand, names, locals)?;
                let pointer_ty = self.module.operand_type(&pointer)?;
                let Some(Type::Pointer(element)) = self.module.types.get(pointer_ty) else {
                    self.error(
                        expr.line,
                        expr.col,
                        "dereference requires a pointer operand",
                    );
                    return None;
                };
                if self.module.types.get(*element) == Some(&Type::Void) {
                    self.error(
                        expr.line,
                        expr.col,
                        "dereferencing a void pointer is outside the TUIR slice",
                    );
                    return None;
                }
                if let Some(Type::Opaque(name)) = self.module.types.get(*element) {
                    self.error(
                        expr.line,
                        expr.col,
                        format!(
                            "dereferencing a pointer to opaque struct `{name}` requires its \
                             layout, which is outside the TUIR C2d slice"
                        ),
                    );
                    return None;
                }
                Some((pointer, *element))
            }
            AstExprData::PropRef {
                obj,
                name,
                is_arrow,
                prop,
                ..
            } => {
                if prop.is_some() {
                    self.error(
                        expr.line,
                        expr.col,
                        "Objective-C property access is outside the TUIR slice",
                    );
                    return None;
                }
                match self.build_field_address(
                    function_id,
                    function,
                    expr,
                    obj,
                    name,
                    *is_arrow,
                    names,
                    locals,
                )? {
                    FieldTarget::Plain { address, ty } => Some((address, ty)),
                    FieldTarget::Bitfield { .. } => {
                        self.error(
                            expr.line,
                            expr.col,
                            "cannot take the address of a bit-field",
                        );
                        None
                    }
                }
            }
            _ => {
                self.error(expr.line, expr.col, "expression is not a TUIR lvalue");
                None
            }
        }
    }

    fn receiver_is_pointer(
        &self,
        obj: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> bool {
        match &obj.data {
            AstExprData::VarRef { name, .. } => {
                if let Some((_, ty)) = locals.get(name) {
                    return matches!(self.module.types.get(*ty), Some(Type::Pointer(_)));
                }
                names.get(name).is_some_and(|value| {
                    matches!(
                        self.module.types.get(self.module.values[*value].ty),
                        Some(Type::Pointer(_))
                    )
                })
            }
            AstExprData::Paren(inner) => self.receiver_is_pointer(inner, names, locals),
            AstExprData::Unary { op: 3, .. } => false,
            _ => obj
                .expr_type
                .as_deref()
                .is_some_and(|ty| ty.is_pointer),
        }
    }

    /// Resolve `name` in `struct_ty`, descending through anonymous members.
    /// Returns the field-index path from the outer aggregate, or an ambiguity
    /// error naming the aggregate (C3d, spec §8.20).
    fn find_field_path(
        &self,
        struct_ty: usize,
        name: &str,
    ) -> Result<Option<Vec<(usize, usize)>>, String> {
        let Some(Type::Struct {
            name: struct_name,
            fields,
            ..
        }) = self.module.types.get(struct_ty)
        else {
            return Ok(None);
        };
        if let Some(index) = fields.iter().position(|field| field.name == name) {
            return Ok(Some(vec![(struct_ty, index)]));
        }
        let mut found: Option<Vec<(usize, usize)>> = None;
        for (index, field) in fields.iter().enumerate() {
            if !field.name.is_empty() {
                continue;
            }
            let Some(path) = self.find_field_path(field.ty, name)? else {
                continue;
            };
            if found.is_some() {
                return Err(format!(
                    "field `{name}` is ambiguous in `{struct_name}`: more than one anonymous member promotes it"
                ));
            }
            let mut path = path;
            path.insert(0, (struct_ty, index));
            found = Some(path);
        }
        Ok(found)
    }

    /// Shapes `build_lvalue` resolves without evaluating an rvalue. Anything
    /// else (a call result, a conditional, ...) is materialized as a temporary
    /// before its fields are read.
    fn is_addressed_object(
        &self,
        expr: &AstExpr,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> bool {
        match &expr.data {
            AstExprData::VarRef { name, .. } => {
                locals.contains_key(name)
                    || self.globals.contains_key(name)
                    || self.header_globals.contains_key(name)
            }
            AstExprData::Paren(inner) => self.is_addressed_object(inner, locals),
            AstExprData::PropRef { prop: None, .. } => true,
            AstExprData::IvarRef { .. } | AstExprData::Subscript { .. } => true,
            AstExprData::Unary { op: 3, .. } => true,
            _ => false,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn build_field_address(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        obj: &AstExpr,
        field_name: &str,
        is_arrow: bool,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<FieldTarget> {
        let base = if is_arrow || self.receiver_is_pointer(obj, names, locals) {
            self.build_expr(function_id, function, obj, names, locals)?
        } else if self.is_addressed_object(obj, locals) {
            self.build_lvalue(function_id, function, obj, names, locals)?
                .0
        } else {
            // A struct rvalue (`f().x`) has no address of its own; §8.22 value
            // semantics let field access read from a temporary copy instead.
            let value = self.build_expr(function_id, function, obj, names, locals)?;
            let Some(ty) = self.module.operand_type(&value) else {
                return None;
            };
            if !self.is_struct_value(ty) {
                self.error(expr.line, expr.col, "member access requires a struct receiver");
                return None;
            }
            let slot = self.emit_alloca(function_id, function, ty, obj)?;
            self.emit_store(function_id, function, slot.clone(), value, obj);
            slot
        };
        let base_ty = self.module.operand_type(&base)?;
        let Some(Type::Pointer(struct_ty)) = self.module.types.get(base_ty).cloned() else {
            self.error(
                expr.line,
                expr.col,
                "member access requires a struct receiver",
            );
            return None;
        };
        let Some(Type::Struct {
            name: struct_name, ..
        }) = self.module.types.get(struct_ty)
        else {
            if let Some(Type::Opaque(name)) = self.module.types.get(struct_ty) {
                self.error(
                    expr.line,
                    expr.col,
                    format!(
                        "member access through opaque struct `{name}` requires its layout, \
                         which is outside the TUIR C2d slice"
                    ),
                );
            } else {
                self.error(
                    expr.line,
                    expr.col,
                    "member access receiver is not a struct",
                );
            }
            return None;
        };
        let path = match self.find_field_path(struct_ty, field_name) {
            Ok(Some(path)) => path,
            Ok(None) => {
                self.error(
                    expr.line,
                    expr.col,
                    format!("struct `{struct_name}` has no field `{field_name}`"),
                );
                return None;
            }
            Err(message) => {
                self.error(expr.line, expr.col, message);
                return None;
            }
        };
        let mut current = base;
        let mut current_struct = struct_ty;
        let depth = path.len();
        for (step, (owner, field_index)) in path.iter().enumerate() {
            let Some(Type::Struct { fields, .. }) = self.module.types.get(*owner).cloned() else {
                self.error(expr.line, expr.col, "promoted member owner is not a struct");
                return None;
            };
            let field = fields[*field_index].clone();
            if matches!(self.module.types.get(field.ty), Some(Type::Function(_))) {
                self.error(
                    expr.line,
                    expr.col,
                    "function-pointer struct fields are layout-only: reading, writing or calling \
                     them is outside the TUIR slice",
                );
                return None;
            }
            let address =
                self.emit_field_address(function_id, function, current, *field_index, field.ty, expr)?;
            if step + 1 != depth {
                current = address;
                current_struct = field.ty;
                continue;
            }
            let Some(width) = field.bit_width else {
                return Some(FieldTarget::Plain {
                    address,
                    ty: field.ty,
                });
            };
            let layout = tuir::aggregate_layout(
                &self.module,
                current_struct,
                tuir::DataModel::host(),
            )?;
            let Some(entry) = layout.fields.get(*field_index) else {
                self.error(expr.line, expr.col, "bit-field layout entry is missing");
                return None;
            };
            let Some(signed) = self.integer_type_signed(field.ty) else {
                self.error(
                    expr.line,
                    expr.col,
                    "a bit-field must have an integer or _Bool declared type",
                );
                return None;
            };
            return Some(FieldTarget::Bitfield {
                address,
                ty: field.ty,
                bit_offset: entry.bit_offset,
                bit_width: width as u32,
                signed,
            });
        }
        self.error(expr.line, expr.col, "member access has an empty field path");
        None
    }

    fn integer_type_signed(&self, ty: usize) -> Option<bool> {
        Some(match self.module.types.get(ty)? {
            Type::Bool
            | Type::CUChar
            | Type::CUShort
            | Type::CUInt
            | Type::CULong
            | Type::CULongLong => false,
            Type::I8 | Type::CSChar | Type::CShort | Type::CInt => true,
            Type::I32 | Type::I64 | Type::CLong | Type::CLongLong => true,
            // Plain `char` is signed on the LP64 host target.
            Type::CChar => true,
            _ => return None,
        })
    }

    fn emit_field_address(
        &mut self,
        function_id: usize,
        function: &mut Function,
        base: Operand,
        field: usize,
        field_ty: usize,
        expr: &AstExpr,
    ) -> Option<Operand> {
        let pointer_type = Type::Pointer(field_ty);
        let pointer = if let Some(id) = self
            .module
            .types
            .iter()
            .position(|candidate| *candidate == pointer_type)
        {
            id
        } else {
            self.module.add_type(pointer_type)
        };
        let block = self.current_block;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let result = self.module.add_value(Value {
            ty: pointer,
            kind: ValueKind::Instruction {
                function: function_id,
                block,
                index: function.blocks[block].instructions.len(),
            },
            origin: origin.clone(),
        });
        function.blocks[block]
            .instructions
            .push(Instruction::FieldAddress {
                result,
                base,
                field,
                origin,
            });
        Some(Operand::Value(result))
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_bitfield_load(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        address: Operand,
        ty: usize,
        bit_offset: u32,
        bit_width: u32,
        signed: bool,
    ) -> Option<Operand> {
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
        function.blocks[block].instructions.push(Instruction::BitfieldLoad {
            result,
            address,
            ty,
            bit_offset,
            bit_width,
            signed,
            origin,
        });
        Some(Operand::Value(result))
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_bitfield_store(
        &mut self,
        function: &mut Function,
        expr: &AstExpr,
        address: Operand,
        value: Operand,
        ty: usize,
        bit_offset: u32,
        bit_width: u32,
    ) -> Option<()> {
        let block = self.current_block;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        function.blocks[block].instructions.push(Instruction::BitfieldStore {
            address,
            value,
            ty,
            bit_offset,
            bit_width,
            origin,
        });
        Some(())
    }

    fn build_subscript_address(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        object: &AstExpr,
        key: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<(Operand, usize)> {
        let base = self.build_expr(function_id, function, object, names, locals)?;
        let base_ty = self.module.operand_type(&base)?;
        let Some(Type::Pointer(element)) = self.module.types.get(base_ty).cloned() else {
            self.error(expr.line, expr.col, "subscript requires a pointer operand");
            return None;
        };
        if self.module.types.get(element) == Some(&Type::Void) {
            self.error(
                expr.line,
                expr.col,
                "subscripting a void pointer is outside the TUIR slice",
            );
            return None;
        }
        let offset = self.build_expr(function_id, function, key, names, locals)?;
        let offset = self.convert(function_id, function, offset, 1, key)?;
        let address = self.emit_ptr_offset(function_id, function, expr, base, base_ty, offset)?;
        Some((address, element))
    }

    fn emit_ptr_offset(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        base: Operand,
        pointer: usize,
        index: Operand,
    ) -> Option<Operand> {
        let block = self.current_block;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let result = self.module.add_value(Value {
            ty: pointer,
            kind: ValueKind::Instruction {
                function: function_id,
                block,
                index: function.blocks[block].instructions.len(),
            },
            origin: origin.clone(),
        });
        function.blocks[block]
            .instructions
            .push(Instruction::PtrOffset {
                result,
                base,
                index,
                origin,
            });
        Some(Operand::Value(result))
    }

    fn negate_i32(
        &mut self,
        function_id: usize,
        function: &mut Function,
        value: Operand,
        expr: &AstExpr,
    ) -> Option<Operand> {
        self.emit_int_un(function_id, function, IntUnOp::Neg, value, 1, expr)
    }

    fn build_deref(
        &mut self,
        function_id: usize,
        function: &mut Function,
        pointer: Operand,
        expr: &AstExpr,
    ) -> Option<Operand> {
        let pointer_ty = self.module.operand_type(&pointer)?;
        let Some(Type::Pointer(element)) = self.module.types.get(pointer_ty).cloned() else {
            self.error(
                expr.line,
                expr.col,
                "dereference requires a pointer operand",
            );
            return None;
        };
        if self.module.types.get(element) == Some(&Type::Void) {
            self.error(
                expr.line,
                expr.col,
                "dereferencing a void pointer is outside the TUIR slice",
            );
            return None;
        }
        if let Some(Type::Opaque(name)) = self.module.types.get(element) {
            self.error(
                expr.line,
                expr.col,
                format!(
                    "dereferencing a pointer to opaque struct `{name}` requires its \
                     layout, which is outside the TUIR C2d slice"
                ),
            );
            return None;
        }
        if matches!(self.module.types.get(element), Some(Type::Array { .. })) {
            return self.emit_array_decay(function_id, function, expr, pointer, element);
        }
        let block = self.current_block;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let result = self.module.add_value(Value {
            ty: element,
            kind: ValueKind::Instruction {
                function: function_id,
                block,
                index: function.blocks[block].instructions.len(),
            },
            origin: origin.clone(),
        });
        function.blocks[block].instructions.push(Instruction::Load {
            result,
            address: pointer,
            origin,
        });
        Some(Operand::Value(result))
    }

    /// IEEE ordered comparison for the six C relational operators.
    ///
    /// `<=`/`>=` must not be built as a swapped `<` plus a negation: an ordered
    /// compare of any NaN is false, so the negation would yield true, while
    /// C's `<=` and `>=` are false for NaN (C11 6.5.8p3, 6.2.5 semantics as
    /// implemented by IEEE 754's ordered predicates).
    fn compare_floats(
        &mut self,
        function_id: usize,
        function: &mut Function,
        lhs: Operand,
        rhs: Operand,
        op: i32,
        expr: &AstExpr,
    ) -> Option<Operand> {
        let (common, lhs, rhs) =
            self.prepare_float_operands(function_id, function, lhs, rhs, expr)?;
        let cmp_op = match op {
            8 => FloatCmpOp::Lt,
            9 => FloatCmpOp::Gt,
            10 => FloatCmpOp::Le,
            11 => FloatCmpOp::Ge,
            12 => FloatCmpOp::Eq,
            _ => FloatCmpOp::Ne,
        };
        self.emit_float_cmp(function_id, function, cmp_op, lhs, rhs, common, expr)
    }

    fn compare(
        &mut self,
        function_id: usize,
        function: &mut Function,
        lhs: Operand,
        rhs: Operand,
        less: bool,
        expr: &AstExpr,
    ) -> Option<Operand> {
        let lhs_ty = self.module.operand_type(&lhs)?;
        let rhs_ty = self.module.operand_type(&rhs)?;
        if self.is_struct_value(lhs_ty) || self.is_struct_value(rhs_ty) {
            self.error(
                expr.line,
                expr.col,
                "comparison of aggregate values is outside the TUIR C4b slice",
            );
            return None;
        }
        let lhs_float = self.module.types.get(lhs_ty).is_some_and(Type::is_float);
        let rhs_float = self.module.types.get(rhs_ty).is_some_and(Type::is_float);
        if lhs_float || rhs_float {
            let (common, lhs, rhs) =
                self.prepare_float_operands(function_id, function, lhs, rhs, expr)?;
            let op = if less {
                FloatCmpOp::Lt
            } else {
                FloatCmpOp::Eq
            };
            return self.emit_float_cmp(function_id, function, op, lhs, rhs, common, expr);
        }
        let legacy = |ty: Option<&Type>| {
            matches!(
                ty,
                Some(Type::I32 | Type::Bool | Type::Pointer(_) | Type::Function(_))
            )
        };
        let lhs_legacy = legacy(self.module.types.get(lhs_ty));
        let rhs_legacy = legacy(self.module.types.get(rhs_ty));
        if lhs_legacy && rhs_legacy {
            let block = self.current_block;
            let origin =
                Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
            let result = self.module.add_value(Value {
                ty: self.bool_type_id(),
                kind: ValueKind::Instruction {
                    function: function_id,
                    block,
                    index: function.blocks[block].instructions.len(),
                },
                origin: origin.clone(),
            });
            function.blocks[block].instructions.push(if less {
                Instruction::CompareLt {
                    result,
                    lhs,
                    rhs,
                    origin,
                }
            } else {
                Instruction::CompareEq {
                    result,
                    lhs,
                    rhs,
                    origin,
                }
            });
            return Some(Operand::Value(result));
        }
        let (common, lhs, rhs) =
            self.prepare_integer_operands(function_id, function, lhs, rhs, expr)?;
        let signed = self.module.types.get(common).and_then(Type::signed_integer);
        let op = if less {
            match signed {
                Some(false) => IntCmpOp::Ult,
                _ => IntCmpOp::Slt,
            }
        } else {
            IntCmpOp::Eq
        };
        self.emit_int_cmp(function_id, function, op, lhs, rhs, common, expr)
    }

    fn invert_bool(
        &mut self,
        function_id: usize,
        function: &mut Function,
        value: Operand,
        expr: &AstExpr,
    ) -> Option<Operand> {
        self.compare(
            function_id,
            function,
            value,
            Operand::Bool(false),
            false,
            expr,
        )
    }

    /// A pointer compared with a literal `0` gets a typed null on the other
    /// side; two distinct pointer types meet through the `void *` bridge.
    fn align_pointer_operands(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        lhs: Operand,
        lhs_ty: usize,
        rhs: Operand,
        rhs_ty: usize,
    ) -> Option<(Operand, usize, Operand, usize)> {
        let lhs_pointer = matches!(self.module.types.get(lhs_ty), Some(Type::Pointer(_)));
        let rhs_pointer = matches!(self.module.types.get(rhs_ty), Some(Type::Pointer(_)));
        if lhs_ty == rhs_ty || !(lhs_pointer || rhs_pointer) {
            return Some((lhs, lhs_ty, rhs, rhs_ty));
        }
        if lhs_pointer && self.zero_constant(function, &rhs) {
            let rhs = self.emit_null_pointer(function_id, function, lhs_ty, expr)?;
            return Some((lhs, lhs_ty, rhs, lhs_ty));
        }
        if rhs_pointer && self.zero_constant(function, &lhs) {
            let lhs = self.emit_null_pointer(function_id, function, rhs_ty, expr)?;
            return Some((lhs, rhs_ty, rhs, rhs_ty));
        }
        if lhs_pointer && rhs_pointer {
            let lhs = self.convert(function_id, function, lhs, rhs_ty, expr)?;
            return Some((lhs, rhs_ty, rhs, rhs_ty));
        }
        Some((lhs, lhs_ty, rhs, rhs_ty))
    }

    /// The AST keeps C string literals in their source spelling (the C backend
    /// re-emits them verbatim); byte-oriented backends need the decoded bytes.
    fn decode_string_bytes(value: &str) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(value.len());
        let mut chars = value.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch != '\\' {
                let mut buf = [0u8; 4];
                bytes.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                continue;
            }
            let Some(esc) = chars.next() else { break };
            match esc {
                'a' => bytes.push(7),
                'b' => bytes.push(8),
                'f' => bytes.push(12),
                'n' => bytes.push(10),
                'r' => bytes.push(13),
                't' => bytes.push(9),
                'v' => bytes.push(11),
                '\\' | '\'' | '"' | '?' => bytes.push(esc as u8),
                'x' => {
                    let mut value = 0u32;
                    let mut digits = 0;
                    while let Some(digit) = chars.peek().and_then(|c| c.to_digit(16)) {
                        chars.next();
                        value = value.wrapping_mul(16).wrapping_add(digit);
                        digits += 1;
                    }
                    if digits == 0 {
                        bytes.push(b'x');
                    } else {
                        bytes.push(value as u8);
                    }
                }
                '0'..='7' => {
                    let mut value = esc.to_digit(8).unwrap();
                    for _ in 0..2 {
                        match chars.peek().and_then(|c| c.to_digit(8)) {
                            Some(digit) => {
                                chars.next();
                                value = value * 8 + digit;
                            }
                            None => break,
                        }
                    }
                    bytes.push(value as u8);
                }
                'u' | 'U' => {
                    let width = if esc == 'u' { 4 } else { 8 };
                    let mut value = 0u32;
                    let mut taken = 0;
                    while taken < width {
                        match chars.peek().and_then(|c| c.to_digit(16)) {
                            Some(digit) => {
                                chars.next();
                                value = value.wrapping_mul(16).wrapping_add(digit);
                                taken += 1;
                            }
                            None => break,
                        }
                    }
                    match char::from_u32(value).filter(|_| taken > 0) {
                        Some(ch) => {
                            let mut buf = [0u8; 4];
                            bytes.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        None => {
                            bytes.push(b'\\');
                            bytes.push(esc as u8);
                        }
                    }
                }
                other => {
                    let mut buf = [0u8; 4];
                    bytes.extend_from_slice(other.encode_utf8(&mut buf).as_bytes());
                }
            }
        }
        bytes
    }

    fn build_string(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        value: &str,
    ) -> Option<Operand> {
        let bytes_ty = self.intern_type(Type::CChar);
        let pointer_ty = Type::Pointer(bytes_ty);
        let pointer = if let Some(id) = self
            .module
            .types
            .iter()
            .position(|ty| *ty == pointer_ty)
        {
            id
        } else {
            self.module.add_type(pointer_ty)
        };
        let mut bytes = Self::decode_string_bytes(value);
        bytes.push(0);
        let global = if let Some(id) = self
            .module
            .globals
            .iter()
            .position(|global| global.bytes() == Some(&bytes[..]))
        {
            id
        } else {
            let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
            self.module.globals.push(Global {
                data: GlobalData::Bytes(bytes),
                origin,
            });
            self.module.globals.len() - 1
        };
        let block = self.current_block;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let result = self.module.add_value(Value {
            ty: pointer,
            kind: ValueKind::Instruction {
                function: function_id,
                block,
                index: function.blocks[block].instructions.len(),
            },
            origin: origin.clone(),
        });
        function.blocks[block]
            .instructions
            .push(Instruction::GlobalAddress {
                result,
                global,
                origin,
            });
        Some(Operand::Value(result))
    }

    fn function_index(&self, name: &str) -> Option<usize> {
        self.module.functions.iter().position(|f| f.name == name)
    }

    fn function_type_id(&mut self, signature: &FunctionType) -> usize {
        let ty = Type::Function(signature.clone());
        if let Some(id) = self.module.types.iter().position(|candidate| *candidate == ty) {
            return id;
        }
        self.module.add_type(ty)
    }

    fn emit_fn_address(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        callee: usize,
    ) -> Option<Operand> {
        let signature = self.module.functions[callee].signature.clone();
        if signature.variadic {
            self.error(
                expr.line,
                expr.col,
                "variadic function addresses are outside the TUIR slice",
            );
            return None;
        }
        let ty = self.function_type_id(&signature);
        let block = self.current_block;
        let index = function.blocks[block].instructions.len();
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let result = self.module.add_value(Value {
            ty,
            kind: ValueKind::Instruction {
                function: function_id,
                block,
                index,
            },
            origin: origin.clone(),
        });
        function.blocks[block]
            .instructions
            .push(Instruction::FnAddress {
                result,
                function: callee,
                origin,
            });
        Some(Operand::Value(result))
    }

    /// A parameter spelled as an array is adjusted to a pointer to its element
    /// type (C 6.7.6.3p7), so TUIR signatures never carry array types. The
    /// element may itself be an array (`int a[][3]`).
    fn param_type_id(&mut self, ty: &AstType, line: usize, col: usize) -> Option<usize> {
        if !ty.is_array {
            return self.type_id(Some(ty), line, col);
        }
        // The parser wraps each suffix around the previous type, so the AST
        // chain is written in reverse C order (`int a[][3]` is
        // `{3, {0, int}}`) and the innermost node is the C leftmost
        // dimension — exactly the one 6.7.6.3p7 drops. The dropped dimension
        // may be the unknown `[]`, so it is never length-checked.
        let mut nodes = Vec::new();
        let mut current = ty;
        while current.is_array {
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
                self.error(line, col, "array parameter has no element type in the TUIR C3b slice");
                return None;
            };
            current = element;
        }
        nodes.pop();
        let mut element = self.type_id(Some(current), line, col)?;
        for node in nodes {
            if node.array_size_name.is_some() || node.array_size <= 0 {
                self.error(
                    line,
                    col,
                    "array parameter length must be a positive integer literal in the TUIR C3b slice",
                );
                return None;
            }
            element = self.intern_type(Type::Array {
                element,
                length: node.array_size as u64,
            });
        }
        Some(self.intern_type(Type::Pointer(element)))
    }

    fn emit_array_decay(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        address: Operand,
        array_ty: usize,
    ) -> Option<Operand> {
        let Some(Type::Array { element, .. }) = self.module.types.get(array_ty).cloned() else {
            self.error(expr.line, expr.col, "array decay requires an array type");
            return None;
        };
        let pointer = self.intern_type(Type::Pointer(element));
        let block = self.current_block;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let result = self.module.add_value(Value {
            ty: pointer,
            kind: ValueKind::Instruction {
                function: function_id,
                block,
                index: function.blocks[block].instructions.len(),
            },
            origin: origin.clone(),
        });
        function.blocks[block]
            .instructions
            .push(Instruction::ArrayDecay {
                result,
                address,
                origin,
            });
        Some(Operand::Value(result))
    }

    fn load_local_value(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        address: &Operand,
        ty: usize,
    ) -> Option<Operand> {
        let block = self.current_block;
        let index = function.blocks[block].instructions.len();
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let result = self.module.add_value(Value {
            ty,
            kind: ValueKind::Instruction {
                function: function_id,
                block,
                index,
            },
            origin: origin.clone(),
        });
        function.blocks[block].instructions.push(Instruction::Load {
            result,
            address: address.clone(),
            origin,
        });
        Some(Operand::Value(result))
    }

    fn build_expr(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<Operand> {
        // `null` carries a `NULL` VarRef payload, `nullptr` an `Int(0)` one and
        // `nil` a VarRef payload of its own; all three are null pointer
        // constants at their use sites.
        if matches!(
            expr.kind,
            tuzo_ast::AstExprKind::Null
                | tuzo_ast::AstExprKind::Nullptr
                | tuzo_ast::AstExprKind::Nil
        ) {
            return Some(Operand::I32(0));
        }
        match &expr.data {
            AstExprData::Block {
                params,
                return_type,
                body,
                is_async,
            } => self.build_block_literal(
                function_id,
                function,
                expr,
                params,
                return_type.as_deref(),
                body.as_deref(),
                *is_async,
                names,
                locals,
            ),
            AstExprData::Cast {
                target_type,
                expr: inner,
            } => {
                let target = self.type_id(Some(target_type), expr.line, expr.col)?;
                let value = self.build_expr(function_id, function, inner, names, locals)?;
                let source = self.module.operand_type(&value)?;
                let both_pointers = matches!(self.module.types.get(source), Some(Type::Pointer(_)))
                    && matches!(self.module.types.get(target), Some(Type::Pointer(_)));
                if both_pointers {
                    let carried = matches!(
                        (self.module.types.get(source), self.module.types.get(target)),
                        (Some(Type::Pointer(from)), Some(Type::Pointer(to)))
                            if from == to
                    );
                    if carried {
                        return Some(value);
                    }
                    return self.emit_ptr_cast(function_id, function, value, target, expr);
                }
                self.convert(function_id, function, value, target, expr)
            }
            AstExprData::Bool(value) => Some(Operand::Bool(*value)),
            AstExprData::String(value) => {
                self.build_string(function_id, function, expr, value)
            }
            AstExprData::Char(value) => {
                let ty = self.literal_type(expr, Type::CInt, Type::is_integer)?;
                let text = value.to_string();
                if *value < 0 && self.module.types.get(ty).is_some_and(Type::is_unsigned_integer_kind)
                {
                    self.error(
                        expr.line,
                        expr.col,
                        "character constant is negative for an unsigned type",
                    );
                    return None;
                }
                self.emit_int_const(function_id, function, ty, text, expr)
            }
            AstExprData::Int(value) => {
                let ty = self.literal_type(expr, Type::CInt, Type::is_integer)?;
                // The AST stores literal bits in i64, so an unsigned literal
                // above 2^63-1 (e.g. `18446744073709551615ULL`) arrives with
                // its sign bit set. C23 6.4.4.1 gives that literal the unsigned
                // type from its suffix, so reprint the stored bits as u64.
                let text = if *value < 0
                    && self.module.types.get(ty).is_some_and(Type::is_unsigned_integer_kind)
                {
                    (*value as u64).to_string()
                } else {
                    value.to_string()
                };
                self.emit_int_const(function_id, function, ty, text, expr)
            }
            AstExprData::Float(value) => {
                if !value.is_finite() {
                    self.error(expr.line, expr.col, "floating constant is not finite");
                    return None;
                }
                let ty = self.literal_type(expr, Type::CDouble, Type::is_float)?;
                self.emit_float_const(function_id, function, ty, format!("{value:?}"), expr)
            }
            AstExprData::FloatRaw(_) => {
                self.error(
                    expr.line,
                    expr.col,
                    "imaginary floating constants are outside the TUIR C1 slice",
                );
                None
            }
            AstExprData::VarRef { name, .. } => {
                if let Some(value) = names.get(name) {
                    return Some(Operand::Value(*value));
                }
                if let Some((address, ty)) = locals.get(name) {
                    if matches!(self.module.types.get(*ty), Some(Type::Array { .. })) {
                        let address = address.clone();
                        let ty = *ty;
                        return self.emit_array_decay(function_id, function, expr, address, ty);
                    }
                    return self.load_local_value(function_id, function, expr, address, *ty);
                }
                if self.globals.contains_key(name) {
                    let (address, ty) =
                        self.global_lvalue(function_id, function, expr, name)?;
                    if matches!(self.module.types.get(ty), Some(Type::Array { .. })) {
                        return self.emit_array_decay(function_id, function, expr, address, ty);
                    }
                    return self.emit_load(function_id, function, address, ty, expr);
                }
                if name == "true" || name == "false" {
                    return Some(Operand::Bool(name == "true"));
                }
                if self.block_context.as_ref().is_some_and(|context| {
                    context.capture_index.contains_key(name)
                        || context.outer_names.contains_key(name)
                        || context.outer_locals.contains_key(name)
                }) {
                    return self.block_capture_operand(function_id, function, expr, name);
                }
                if let Some(callee) = self.function_index(name) {
                    return self.emit_fn_address(function_id, function, expr, callee);
                }
                if let Some(constant) = self.enum_constants.get(name).cloned() {
                    return self.emit_enum_constant(function_id, function, expr, &constant);
                }
                if let Some(global) = self.header_globals.get(name).cloned() {
                    let (address, ty) =
                        self.header_global_address(function_id, function, expr, name, &global)?;
                    return self.emit_load(function_id, function, address, ty, expr);
                }
                self.error(expr.line, expr.col, format!("unknown TUIR value `{name}`"));
                None
            }
            AstExprData::PropRef {
                obj,
                name,
                is_arrow,
                prop,
                ..
            } => {
                if prop.is_some() {
                    self.error(
                        expr.line,
                        expr.col,
                        "Objective-C property access is outside the TUIR slice",
                    );
                    return None;
                }
                let target = self.build_field_address(
                    function_id,
                    function,
                    expr,
                    obj,
                    name,
                    *is_arrow,
                    names,
                    locals,
                )?;
                if let FieldTarget::Bitfield {
                    address,
                    ty,
                    bit_offset,
                    bit_width,
                    signed,
                } = target
                {
                    return self.emit_bitfield_load(
                        function_id,
                        function,
                        expr,
                        address,
                        ty,
                        bit_offset,
                        bit_width,
                        signed,
                    );
                }
                let FieldTarget::Plain { address, ty } = target else {
                    unreachable!()
                };
                if matches!(self.module.types.get(ty), Some(Type::Struct { .. })) {
                    self.error(
                        expr.line,
                        expr.col,
                        "struct values are outside the TUIR slice; access a field instead",
                    );
                    return None;
                }
                if matches!(self.module.types.get(ty), Some(Type::Array { .. })) {
                    return self.emit_array_decay(function_id, function, expr, address, ty);
                }
                let block = self.current_block;
                let index = function.blocks[block].instructions.len();
                let origin =
                    Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
                let result = self.module.add_value(Value {
                    ty,
                    kind: ValueKind::Instruction {
                        function: function_id,
                        block,
                        index,
                    },
                    origin: origin.clone(),
                });
                function.blocks[block].instructions.push(Instruction::Load {
                    result,
                    address,
                    origin,
                });
                Some(Operand::Value(result))
            }
            AstExprData::Unary { op: 8, operand, .. } => {
                let value = self.build_expr(function_id, function, operand, names, locals)?;
                let truth = self.to_bool(function_id, function, value, operand)?;
                self.invert_bool(function_id, function, truth, expr)
            }
            AstExprData::Unary { op: 5, operand, .. } => {
                let value = self.build_expr(function_id, function, operand, names, locals)?;
                let ty = self.module.operand_type(&value)?;
                let kind = self.module.types.get(ty).cloned();
                if kind == Some(Type::Bool) {
                    let promoted = self.promote_integer(ty);
                    let value = self.convert(function_id, function, value, promoted, expr)?;
                    self.emit_int_un(
                        function_id,
                        function,
                        IntUnOp::Neg,
                        value,
                        promoted,
                        expr,
                    )
                } else if kind.as_ref().is_some_and(Type::is_float) {
                    self.emit_float_neg(function_id, function, value, ty, expr)
                } else if kind.as_ref().is_some_and(Type::is_integer) {
                    let promoted = self.promote_integer(ty);
                    let value = self.convert(function_id, function, value, promoted, expr)?;
                    self.emit_int_un(
                        function_id,
                        function,
                        IntUnOp::Neg,
                        value,
                        promoted,
                        expr,
                    )
                } else {
                    self.error(
                        expr.line,
                        expr.col,
                        "unary minus requires an arithmetic operand",
                    );
                    None
                }
            }
            AstExprData::Unary { op: 6, operand, .. } => {
                let value = self.build_expr(function_id, function, operand, names, locals)?;
                let ty = self.module.operand_type(&value)?;
                let ty = self.promote_integer(ty);
                self.convert(function_id, function, value, ty, expr)
            }
            AstExprData::Unary { op: 7, operand, .. } => {
                let value = self.build_expr(function_id, function, operand, names, locals)?;
                let ty = self.module.operand_type(&value)?;
                if !self.module.types.get(ty).is_some_and(Type::is_integer) {
                    self.error(
                        expr.line,
                        expr.col,
                        "bitwise negation requires an integer operand",
                    );
                    return None;
                }
                let ty = self.promote_integer(ty);
                let value = self.convert(function_id, function, value, ty, expr)?;
                self.emit_int_un(function_id, function, IntUnOp::Not, value, ty, expr)
            }
            AstExprData::Unary { op: 4, operand, .. } => {
                if let AstExprData::VarRef { name, .. } = &operand.data {
                    if !names.contains_key(name) && !locals.contains_key(name) {
                        if let Some(callee) = self.function_index(name) {
                            return self.emit_fn_address(function_id, function, expr, callee);
                        }
                    }
                }
                self.build_address(function_id, function, operand, names, locals)
            }
            AstExprData::Unary { op: 3, operand, .. } => {
                let pointer = self.build_expr(function_id, function, operand, names, locals)?;
                self.build_deref(function_id, function, pointer, expr)
            }
            AstExprData::Paren(inner) => {
                self.build_expr(function_id, function, inner, names, locals)
            }
            AstExprData::Sizeof { type_expr, expr: operand } => {
                let source = self.size_operand_type(
                    operand.as_deref(),
                    type_expr,
                    expr,
                    names,
                    locals,
                )?;
                self.emit_size_instruction(function_id, function, expr, source, true)
            }
            AstExprData::Alignof(type_expr) => {
                let source = self.type_id(Some(type_expr), expr.line, expr.col)?;
                self.emit_size_instruction(function_id, function, expr, source, false)
            }
            AstExprData::IvarRef { ivar, cls, obj } => {
                let (address, ty) = self.build_ivar_address(
                    function_id, function, expr, ivar, cls, obj, names, locals,
                )?;
                if self.is_struct_value(ty) {
                    self.error(
                        expr.line,
                        expr.col,
                        "struct ivar values are outside the TUIR slice; access a field instead",
                    );
                    return None;
                }
                self.emit_load(function_id, function, address, ty, expr)
            }
            AstExprData::MsgSend {
                receiver,
                is_class_method,
                is_super,
                selector,
                args,
                ..
            } => self.lower_msg_send(
                function_id,
                function,
                expr,
                receiver,
                selector,
                args,
                *is_class_method,
                *is_super,
                names,
                locals,
                true,
            )?,
            AstExprData::FuncCall {
                name, callee, args, ..
            } => {
                if callee.is_none() && matches!(name.as_str(), "va_start" | "va_arg" | "va_copy" | "va_end") {
                    return self.build_va_call(function_id, function, expr, name, args, names, locals).flatten();
                }
                if callee.is_none()
                    && !names.contains_key(name)
                    && !locals.contains_key(name)
                    && !self.globals.contains_key(name)
                    && !self.is_block_free_name(names, locals, name)
                {
                    return self
                        .build_direct_call(
                            function_id, function, expr, name, args, names, locals, false,
                        )
                        .flatten();
                }
                self.build_value_call(
                    function_id,
                    function,
                    expr,
                    name,
                    callee.as_deref(),
                    args,
                    names,
                    locals,
                    false,
                )
                .flatten()
            }
            AstExprData::Subscript { object, key } => {
                let (address, _) = self.build_subscript_address(
                    function_id, function, expr, object, key, names, locals,
                )?;
                self.build_deref(function_id, function, address, expr)
            }
            AstExprData::Comma(exprs) => {
                let mut last = None;
                for item in exprs {
                    last = Some(self.build_expr(function_id, function, item, names, locals)?);
                }
                last
            }
            AstExprData::Ternary { cond, then, else_ } => {
                self.build_ternary(function_id, function, expr, cond, then, else_, names, locals)
            }
            AstExprData::Unary {
                op,
                operand,
                is_postfix,
            } if matches!(op, 1 | 2) => self.build_incdec(
                function_id,
                function,
                expr,
                *op == 1,
                *is_postfix,
                operand,
                names,
                locals,
            ),
            AstExprData::Binary { op, left, right } if (100..=109).contains(op) => self
                .build_compound_assign(
                    function_id,
                    function,
                    expr,
                    *op,
                    left,
                    right,
                    names,
                    locals,
                ),
            AstExprData::Binary { op, left, right } if matches!(op, 17 | 18) => {
                let lhs = self.build_expr(function_id, function, left, names, locals)?;
                let lhs = self.to_bool(function_id, function, lhs, left)?;
                let pointer = Type::Pointer(2);
                let pointer_ty = self
                    .module
                    .types
                    .iter()
                    .position(|ty| *ty == pointer)
                    .unwrap_or_else(|| self.module.add_type(pointer));
                let block = self.current_block;
                let origin =
                    Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
                let slot = self.module.add_value(Value {
                    ty: pointer_ty,
                    kind: ValueKind::Instruction {
                        function: function_id,
                        block,
                        index: function.blocks[block].instructions.len(),
                    },
                    origin: origin.clone(),
                });
                function.blocks[block]
                    .instructions
                    .push(Instruction::Alloca {
                        result: slot,
                        element: 2,
                        origin: origin.clone(),
                    });
                function.blocks[block]
                    .instructions
                    .push(Instruction::Store {
                        address: Operand::Value(slot),
                        value: lhs.clone(),
                        origin: origin.clone(),
                    });
                let rhs_block = function.blocks.len();
                function
                    .blocks
                    .push(self.new_block("logical.rhs", expr.line, expr.col));
                let merge = function.blocks.len();
                function
                    .blocks
                    .push(self.new_block("logical.end", expr.line, expr.col));
                function.blocks[block].terminator = Some(Terminator::Branch {
                    condition: lhs,
                    then_block: if *op == 17 { rhs_block } else { merge },
                    then_args: Vec::new(),
                    else_block: if *op == 17 { merge } else { rhs_block },
                    else_args: Vec::new(),
                });
                function.blocks[block].terminator_origin = origin.clone();
                self.current_block = rhs_block;
                let rhs = self.build_expr(function_id, function, right, names, locals)?;
                let rhs = self.to_bool(function_id, function, rhs, right)?;
                function.blocks[self.current_block]
                    .instructions
                    .push(Instruction::Store {
                        address: Operand::Value(slot),
                        value: rhs,
                        origin: origin.clone(),
                    });
                function.blocks[self.current_block].terminator = Some(Terminator::Jump {
                    target: merge,
                    args: Vec::new(),
                });
                function.blocks[self.current_block].terminator_origin = origin.clone();
                self.current_block = merge;
                let result = self.module.add_value(Value {
                    ty: 2,
                    kind: ValueKind::Instruction {
                        function: function_id,
                        block: merge,
                        index: 0,
                    },
                    origin: origin.clone(),
                });
                function.blocks[merge].instructions.push(Instruction::Load {
                    result,
                    address: Operand::Value(slot),
                    origin,
                });
                Some(Operand::Value(result))
            }
            AstExprData::Binary { op, left, right } if matches!(op, 8 | 9 | 10 | 11 | 12 | 13) => {
                let lhs = self.build_expr(function_id, function, left, names, locals)?;
                let rhs = self.build_expr(function_id, function, right, names, locals)?;
                let lhs_ty = self.module.operand_type(&lhs)?;
                let rhs_ty = self.module.operand_type(&rhs)?;
                let lhs_function = matches!(self.module.types.get(lhs_ty), Some(Type::Function(_)));
                let rhs_function = matches!(self.module.types.get(rhs_ty), Some(Type::Function(_)));
                if lhs_function || rhs_function {
                    if !matches!(op, 12 | 13) {
                        self.error(
                            expr.line,
                            expr.col,
                            "function pointers only support equality between the same signature",
                        );
                        return None;
                    }
                    let (lhs, rhs) = self.function_pointer_pair(
                        function_id,
                        function,
                        expr,
                        lhs,
                        lhs_ty,
                        left,
                        rhs,
                        rhs_ty,
                        right,
                        "function pointers only support equality between the same signature",
                    )?;
                    let equal = self.compare(function_id, function, lhs, rhs, false, expr)?;
                    return if *op == 12 {
                        Some(equal)
                    } else {
                        self.invert_bool(function_id, function, equal, expr)
                    };
                }
                let lhs_pointer = matches!(self.module.types.get(lhs_ty), Some(Type::Pointer(_)));
                let rhs_pointer = matches!(self.module.types.get(rhs_ty), Some(Type::Pointer(_)));
                if *op != 12 && *op != 13 && lhs_pointer && rhs_pointer && lhs_ty != rhs_ty {
                    self.error(
                        expr.line,
                        expr.col,
                        "relational comparison of distinct pointer types is outside the TUIR slice",
                    );
                    return None;
                }
                let (lhs, lhs_ty, rhs, _) = self.align_pointer_operands(
                    function_id, function, expr, lhs, lhs_ty, rhs, rhs_ty,
                )?;
                let pointer_operands = matches!(self.module.types.get(lhs_ty), Some(Type::Pointer(_)));
                if pointer_operands
                    != matches!(self.module.types.get(self.module.operand_type(&rhs)?), Some(Type::Pointer(_)))
                {
                    self.error(
                        expr.line,
                        expr.col,
                        "comparing a pointer requires a pointer or a null constant on the other side",
                    );
                    return None;
                }
                if self.module.types.get(lhs_ty).is_some_and(Type::is_float)
                    || self
                        .module
                        .types
                        .get(self.module.operand_type(&rhs)?)
                        .is_some_and(Type::is_float)
                {
                    return self.compare_floats(function_id, function, lhs, rhs, *op, expr);
                }
                match op {
                    8 => self.compare(function_id, function, lhs, rhs, true, expr),
                    9 => self.compare(function_id, function, rhs, lhs, true, expr),
                    10 => {
                        let less = self.compare(function_id, function, rhs, lhs, true, expr)?;
                        self.invert_bool(function_id, function, less, expr)
                    }
                    11 => {
                        let less = self.compare(function_id, function, lhs, rhs, true, expr)?;
                        self.invert_bool(function_id, function, less, expr)
                    }
                    12 => self.compare(function_id, function, lhs, rhs, false, expr),
                    _ => {
                        let equal = self.compare(function_id, function, lhs, rhs, false, expr)?;
                        self.invert_bool(function_id, function, equal, expr)
                    }
                }
            }
            AstExprData::Binary { op, left, right }
                if matches!(op, 1 | 2 | 3 | 4 | 5 | 6 | 7 | 14 | 15 | 16) =>
            {
                let lhs = self.build_expr(function_id, function, left, names, locals)?;
                let rhs = self.build_expr(function_id, function, right, names, locals)?;
                let lhs_ty = self.module.operand_type(&lhs)?;
                let rhs_ty = self.module.operand_type(&rhs)?;
                if matches!(self.module.types.get(lhs_ty), Some(Type::Function(_)))
                    || matches!(self.module.types.get(rhs_ty), Some(Type::Function(_)))
                {
                    self.error(
                        expr.line,
                        expr.col,
                        "function pointers only support equality comparison",
                    );
                    return None;
                }
                let lhs_pointer = matches!(self.module.types.get(lhs_ty), Some(Type::Pointer(_)));
                let rhs_pointer = matches!(self.module.types.get(rhs_ty), Some(Type::Pointer(_)));
                if matches!(op, 4 | 5) && (lhs_pointer || rhs_pointer) {
                    let (base, base_ty, offset, offset_ty) = match (lhs_pointer, rhs_pointer, *op) {
                        (true, true, _) => {
                            self.error(
                                expr.line,
                                expr.col,
                                "pointer arithmetic between two pointers is outside the TUIR slice",
                            );
                            return None;
                        }
                        (true, false, 4) => (lhs, lhs_ty, rhs, rhs_ty),
                        (true, false, _) => (lhs, lhs_ty, rhs, rhs_ty),
                        (false, true, 4) => (rhs, rhs_ty, lhs, lhs_ty),
                        (false, true, _) => {
                            self.error(
                                expr.line,
                                expr.col,
                                "integer minus pointer is outside the TUIR slice",
                            );
                            return None;
                        }
                        _ => unreachable!(),
                    };
                    if !self.module.types.get(offset_ty).is_some_and(Type::is_integer) {
                        self.error(
                            expr.line,
                            expr.col,
                            "pointer arithmetic requires an integer offset",
                        );
                        return None;
                    }
                    let offset = self.convert(function_id, function, offset, 1, expr)?;
                    let offset = if *op == 5 {
                        self.negate_i32(function_id, function, offset, expr)?
                    } else {
                        offset
                    };
                    let Some(Type::Pointer(element)) = self.module.types.get(base_ty).cloned()
                    else {
                        unreachable!("arithmetic base is a pointer");
                    };
                    if self.module.types.get(element) == Some(&Type::Void) {
                        self.error(
                            expr.line,
                            expr.col,
                            "pointer arithmetic on a void pointer is outside the TUIR slice",
                        );
                        return None;
                    }
                    return self.emit_ptr_offset(
                        function_id, function, expr, base, base_ty, offset,
                    );
                }
                if lhs_pointer || rhs_pointer {
                    self.error(
                        expr.line,
                        expr.col,
                        "only pointer addition/subtraction is outside the TUIR slice",
                    );
                    return None;
                }
                let lhs_float = self.module.types.get(lhs_ty).is_some_and(Type::is_float);
                let rhs_float = self.module.types.get(rhs_ty).is_some_and(Type::is_float);
                if lhs_float || rhs_float {
                    if !matches!(op, 1 | 2 | 4 | 5) {
                        self.error(
                            expr.line,
                            expr.col,
                            "floating operands only support +, -, *, and /",
                        );
                        return None;
                    }
                    let (common, lhs, rhs) =
                        self.prepare_float_operands(function_id, function, lhs, rhs, expr)?;
                    let op = match op {
                        1 => FloatBinOp::Mul,
                        2 => FloatBinOp::Div,
                        4 => FloatBinOp::Add,
                        _ => FloatBinOp::Sub,
                    };
                    return self.emit_float_bin(function_id, function, op, lhs, rhs, common, expr);
                }
                if !self
                    .module
                    .types
                    .get(lhs_ty)
                    .is_some_and(|ty| ty.is_integer() || *ty == Type::Bool)
                    || !self
                        .module
                        .types
                        .get(rhs_ty)
                        .is_some_and(|ty| ty.is_integer() || *ty == Type::Bool)
                {
                    self.error(
                        expr.line,
                        expr.col,
                        "arithmetic requires integer or floating operands",
                    );
                    return None;
                }
                if matches!(op, 6 | 7) {
                    let ty = self.promote_integer(lhs_ty);
                    if let Some(count) = self.constant_int(right) {
                        let bits = self
                            .module
                            .types
                            .get(ty)
                            .and_then(integer_shape)
                            .map(|(_, bits, _)| bits);
                        if count < 0 || bits.is_some_and(|bits| count as u64 >= bits as u64) {
                            self.error(
                                right.line,
                                right.col,
                                "shift count is outside the promoted left operand's width",
                            );
                            return None;
                        }
                    }
                    let lhs = self.convert(function_id, function, lhs, ty, expr)?;
                    let rhs = self.convert(function_id, function, rhs, ty, expr)?;
                    let signed = self.module.types.get(ty).and_then(Type::signed_integer);
                    let op = if *op == 6 {
                        IntBinOp::Shl
                    } else if signed == Some(false) {
                        IntBinOp::Lshr
                    } else {
                        IntBinOp::Ashr
                    };
                    return self.emit_int_bin(function_id, function, op, lhs, rhs, ty, expr);
                }
                let (common, lhs, rhs) =
                    self.prepare_integer_operands(function_id, function, lhs, rhs, expr)?;
                if matches!(op, 2 | 3) && self.constant_int(right) == Some(0) {
                    self.error(
                        right.line,
                        right.col,
                        if *op == 2 { "division by zero" } else { "remainder by zero" },
                    );
                    return None;
                }
                let signed = self.module.types.get(common).and_then(Type::signed_integer);
                let op = match op {
                    1 => IntBinOp::Mul,
                    2 => match signed {
                        Some(true) => IntBinOp::Sdiv,
                        Some(false) => IntBinOp::Udiv,
                        None => {
                            self.error(expr.line, expr.col, "division requires a known signedness");
                            return None;
                        }
                    },
                    3 => match signed {
                        Some(true) => IntBinOp::Srem,
                        Some(false) => IntBinOp::Urem,
                        None => {
                            self.error(expr.line, expr.col, "remainder requires a known signedness");
                            return None;
                        }
                    },
                    4 => IntBinOp::Add,
                    5 => IntBinOp::Sub,
                    14 => IntBinOp::And,
                    15 => IntBinOp::Xor,
                    _ => IntBinOp::Or,
                };
                self.emit_int_bin(function_id, function, op, lhs, rhs, common, expr)
            }
            AstExprData::Assign { target, value } => {
                let plain_local = matches!(target.data, AstExprData::VarRef { .. });
                let (address, ty) = match &target.data {
                    AstExprData::VarRef { name, .. } => {
                        if let Some((address, ty)) = locals.get(name) {
                            (address.clone(), *ty)
                        } else if let Some(global) = self.header_globals.get(name).cloned() {
                            // `errno = 0` is `*__error() = 0` in C (C2d).
                            let (address, ty) = self.header_global_address(
                                function_id, function, expr, name, &global,
                            )?;
                            (address, ty)
                        } else if self.block_context.as_ref().is_some_and(|context| {
                            context.capture_index.contains_key(name)
                                || context.outer_names.contains_key(name)
                                || context.outer_locals.contains_key(name)
                        }) {
                            self.error(
                                target.line,
                                target.col,
                                "assignment to a block-captured variable is outside the TUIR block slice",
                            );
                            return None;
                        } else {
                            self.error(
                                expr.line,
                                expr.col,
                                format!("unknown local `{name}`"),
                            );
                            return None;
                        }
                    }
                    AstExprData::PropRef {
                        obj,
                        name,
                        is_arrow,
                        prop,
                        ..
                    } => {
                        if prop.is_some() {
                            self.error(
                                target.line,
                                target.col,
                                "Objective-C property assignment is outside the TUIR slice",
                            );
                            return None;
                        }
                        match self.build_field_address(
                            function_id,
                            function,
                            target,
                            obj,
                            name,
                            *is_arrow,
                            names,
                            locals,
                        )? {
                            FieldTarget::Plain { address, ty } => (address, ty),
                            FieldTarget::Bitfield {
                                address,
                                ty,
                                bit_offset,
                                bit_width,
                                ..
                            } => {
                                let rhs =
                                    self.build_expr(function_id, function, value, names, locals)?;
                                let rhs = self.convert(function_id, function, rhs, ty, expr)?;
                                self.emit_bitfield_store(
                                    function,
                                    expr,
                                    address,
                                    rhs.clone(),
                                    ty,
                                    bit_offset,
                                    bit_width,
                                )?;
                                return Some(rhs);
                            }
                        }
                    }
                    AstExprData::IvarRef { ivar, cls, obj } => self.build_ivar_address(
                        function_id,
                        function,
                        target,
                        ivar,
                        cls,
                        obj,
                        names,
                        locals,
                    )?,
                    AstExprData::Unary { op: 3, .. }
                    | AstExprData::Paren(_)
                    | AstExprData::Subscript { .. } => {
                        self.build_lvalue(function_id, function, target, names, locals)?
                    }
                    _ => {
                        self.error(
                            target.line,
                            target.col,
                            "only local, field, or dereferenced assignment is supported",
                        );
                        return None;
                    }
                };
                if matches!(self.module.types.get(ty), Some(Type::Array { .. })) {
                    self.error(
                        target.line,
                        target.col,
                        "array values are not assignable in the TUIR C3b slice",
                    );
                    return None;
                }
                let value = self.build_expr(function_id, function, value, names, locals)?;
                let value = self.convert(function_id, function, value, ty, expr)?;
                if matches!(self.module.types.get(ty), Some(Type::Block(_))) && !plain_local {
                    self.error(
                        target.line,
                        target.col,
                        "block values may only be assigned to a plain local Block variable",
                    );
                    return None;
                }
                let block = self.current_block;
                function.blocks[block]
                    .instructions
                    .push(Instruction::Store {
                        address,
                        value: value.clone(),
                        origin: Some(self.node_origin(
                            expr.line,
                            expr.col,
                            expr.end_line,
                            expr.end_col,
                        )),
                    });
                Some(value)
            }
            _ => {
                self.error(
                    expr.line,
                    expr.col,
                    "expression is outside the TUIR minimum slice",
                );
                None
            }
        }
    }

    /// C 6.5.15 `?:`: both arms are evaluated on their own path and merged
    /// through an alloca slot in the block that evaluated the condition (no
    /// phi), exactly like the `&&`/`||` lowering.
    #[allow(clippy::too_many_arguments)]
    fn build_ternary(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        cond: &AstExpr,
        then: &AstExpr,
        else_: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<Operand> {
        let condition = self.build_expr(function_id, function, cond, names, locals)?;
        let condition = self.to_bool(function_id, function, condition, cond)?;
        let source = self.current_block;
        let then_block = function.blocks.len();
        function
            .blocks
            .push(self.new_block("ternary.then", expr.line, expr.col));
        let else_block = then_block + 1;
        function
            .blocks
            .push(self.new_block("ternary.else", expr.line, expr.col));
        let merge = else_block + 1;
        function
            .blocks
            .push(self.new_block("ternary.end", expr.line, expr.col));
        self.current_block = then_block;
        let then_value = self.build_expr(function_id, function, then, names, locals)?;
        let then_end = self.current_block;
        self.current_block = else_block;
        let else_value = self.build_expr(function_id, function, else_, names, locals)?;
        let else_end = self.current_block;
        let result_ty =
            self.ternary_result_type(function, &then_value, &else_value, expr)?;
        let slot = self.emit_alloca_in(function_id, function, source, result_ty, expr)?;
        function.blocks[source].terminator = Some(Terminator::Branch {
            condition,
            then_block,
            then_args: Vec::new(),
            else_block,
            else_args: Vec::new(),
        });
        function.blocks[source].terminator_origin =
            Some(self.node_origin(cond.line, cond.col, cond.end_line, cond.end_col));
        self.current_block = then_end;
        let then_value = self.convert(function_id, function, then_value, result_ty, then)?;
        self.emit_store(function_id, function, slot.clone(), then_value, expr);
        function.blocks[then_end].terminator = Some(Terminator::Jump {
            target: merge,
            args: Vec::new(),
        });
        function.blocks[then_end].terminator_origin =
            Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        self.current_block = else_end;
        let else_value = self.convert(function_id, function, else_value, result_ty, else_)?;
        self.emit_store(function_id, function, slot.clone(), else_value, expr);
        function.blocks[else_end].terminator = Some(Terminator::Jump {
            target: merge,
            args: Vec::new(),
        });
        function.blocks[else_end].terminator_origin =
            Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        self.current_block = merge;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let result = self.module.add_value(Value {
            ty: result_ty,
            kind: ValueKind::Instruction {
                function: function_id,
                block: merge,
                index: function.blocks[merge].instructions.len(),
            },
            origin: origin.clone(),
        });
        function.blocks[merge].instructions.push(Instruction::Load {
            result,
            address: slot,
            origin,
        });
        Some(Operand::Value(result))
    }

    /// C 6.5.15 result type: same type, the usual arithmetic conversion of two
    /// arithmetic operands, or a pointer/function type when the other arm is a
    /// null pointer constant (or `void *` for a distinct object pointer).
    fn ternary_result_type(
        &mut self,
        function: &Function,
        then_value: &Operand,
        else_value: &Operand,
        expr: &AstExpr,
    ) -> Option<usize> {
        let then_ty = self.module.operand_type(then_value)?;
        let else_ty = self.module.operand_type(else_value)?;
        if then_ty == else_ty && self.is_struct_value(then_ty) {
            self.error(
                expr.line,
                expr.col,
                "aggregate values in `?:` are outside the TUIR C4b slice",
            );
            return None;
        }
        if then_ty == else_ty {
            return Some(then_ty);
        }
        let then_kind = self.module.types.get(then_ty).cloned()?;
        let else_kind = self.module.types.get(else_ty).cloned()?;
        let aggregate = |kind: &Type| {
            matches!(
                kind,
                Type::Struct { .. } | Type::Array { .. } | Type::Void | Type::Block(_)
            )
        };
        if aggregate(&then_kind) || aggregate(&else_kind) {
            self.error(
                expr.line,
                expr.col,
                "ternary branches of struct, array, void, or block type are outside the TUIR C4a slice",
            );
            return None;
        }
        let arithmetic = |kind: &Type| kind.is_integer() || *kind == Type::Bool || kind.is_float();
        if arithmetic(&then_kind) && arithmetic(&else_kind) {
            if then_kind.is_float() || else_kind.is_float() {
                return Some(if then_kind.is_float() { then_ty } else { else_ty });
            }
            return self.arithmetic_integer_type(then_ty, else_ty);
        }
        let pointer = |kind: &Type| matches!(kind, Type::Pointer(_) | Type::Function(_));
        if pointer(&then_kind) && pointer(&else_kind) {
            if let (Type::Pointer(then_pointee), Type::Pointer(else_pointee)) =
                (&then_kind, &else_kind)
            {
                let then_void = self.module.types.get(*then_pointee) == Some(&Type::Void);
                let else_void = self.module.types.get(*else_pointee) == Some(&Type::Void);
                if then_void || else_void {
                    return Some(if then_void { then_ty } else { else_ty });
                }
            }
            self.error(
                expr.line,
                expr.col,
                "ternary branches of distinct pointer types are outside the TUIR C4a slice",
            );
            return None;
        }
        if pointer(&then_kind) && self.zero_constant(function, else_value) {
            return Some(then_ty);
        }
        if pointer(&else_kind) && self.zero_constant(function, then_value) {
            return Some(else_ty);
        }
        self.error(
            expr.line,
            expr.col,
            "ternary branches have incompatible types in the TUIR C4a slice",
        );
        None
    }

    /// `++`/`--`: the lvalue is evaluated once, then read-modify-write runs on
    /// the value; a suffix operator yields the old value, a prefix the stored
    /// one.
    #[allow(clippy::too_many_arguments)]
    fn build_incdec(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        increment: bool,
        postfix: bool,
        operand: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<Operand> {
        let target = self.build_modifiable(function_id, function, operand, names, locals)?;
        let ty = Self::modifiable_type(&target);
        let kind = self.module.types.get(ty).cloned()?;
        let old = self.read_modifiable(function_id, function, &target, expr)?;
        let new = if let Type::Pointer(element) = kind {
            if self.module.types.get(element) == Some(&Type::Void) {
                self.error(
                    expr.line,
                    expr.col,
                    "incrementing or decrementing a void pointer is outside the TUIR slice",
                );
                return None;
            }
            let one = self.emit_int_const(function_id, function, 1, "1".into(), expr)?;
            let one = if increment {
                one
            } else {
                self.negate_i32(function_id, function, one, expr)?
            };
            self.emit_ptr_offset(function_id, function, expr, old.clone(), ty, one)?
        } else if kind.is_integer() || kind == Type::Bool {
            let promoted = self.promote_integer(ty);
            let old_promoted =
                self.convert(function_id, function, old.clone(), promoted, expr)?;
            let one = self.emit_int_const(function_id, function, promoted, "1".into(), expr)?;
            let op = if increment {
                IntBinOp::Add
            } else {
                IntBinOp::Sub
            };
            let stepped =
                self.emit_int_bin(function_id, function, op, old_promoted, one, promoted, expr)?;
            self.convert(function_id, function, stepped, ty, expr)?
        } else if kind.is_float() {
            self.error(
                expr.line,
                expr.col,
                "increment and decrement of floating values is outside the TUIR C4a slice",
            );
            return None;
        } else {
            self.error(
                expr.line,
                expr.col,
                "increment and decrement require an integer or pointer lvalue",
            );
            return None;
        };
        self.write_modifiable(function_id, function, &target, new.clone(), expr)?;
        if postfix {
            Some(old)
        } else if matches!(target, Modifiable::Bitfield { .. }) {
            self.read_modifiable(function_id, function, &target, expr)
        } else {
            Some(new)
        }
    }

    /// C 6.5.16.2 compound assignment: `E1 op= E2` reads the lvalue once,
    /// computes with the usual conversions, converts back, and stores; the
    /// value of the expression is the stored one.
    #[allow(clippy::too_many_arguments)]
    fn build_compound_assign(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        op: i32,
        target_expr: &AstExpr,
        rhs_expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<Operand> {
        let target = self.build_modifiable(function_id, function, target_expr, names, locals)?;
        let ty = Self::modifiable_type(&target);
        let kind = self.module.types.get(ty).cloned()?;
        let old = self.read_modifiable(function_id, function, &target, expr)?;
        let rhs_value = self.build_expr(function_id, function, rhs_expr, names, locals)?;
        let result = if let Type::Pointer(element) = kind {
            if !matches!(op, 100 | 101) {
                self.error(
                    expr.line,
                    expr.col,
                    "only `+=` and `-=` apply to a pointer target",
                );
                return None;
            }
            if self.module.types.get(element) == Some(&Type::Void) {
                self.error(
                    expr.line,
                    expr.col,
                    "pointer arithmetic on a void pointer is outside the TUIR slice",
                );
                return None;
            }
            let offset_ty = self.module.operand_type(&rhs_value)?;
            if !self
                .module
                .types
                .get(offset_ty)
                .is_some_and(|ty| ty.is_integer() || *ty == Type::Bool)
            {
                self.error(
                    rhs_expr.line,
                    rhs_expr.col,
                    "pointer arithmetic requires an integer offset",
                );
                return None;
            }
            let offset = self.convert(function_id, function, rhs_value, 1, rhs_expr)?;
            let offset = if op == 101 {
                self.negate_i32(function_id, function, offset, expr)?
            } else {
                offset
            };
            self.emit_ptr_offset(function_id, function, expr, old, ty, offset)?
        } else {
            let rhs_ty = self.module.operand_type(&rhs_value)?;
            let rhs_float = self.module.types.get(rhs_ty).is_some_and(Type::is_float);
            if kind.is_float() || rhs_float {
                if !matches!(op, 100 | 101 | 102 | 103) {
                    self.error(
                        expr.line,
                        expr.col,
                        "floating operands only support +=, -=, *=, and /=",
                    );
                    return None;
                }
                let (common, lhs, rhs) =
                    self.prepare_float_operands(function_id, function, old, rhs_value, expr)?;
                let bin = match op {
                    100 => FloatBinOp::Add,
                    101 => FloatBinOp::Sub,
                    102 => FloatBinOp::Mul,
                    _ => FloatBinOp::Div,
                };
                let computed =
                    self.emit_float_bin(function_id, function, bin, lhs, rhs, common, expr)?;
                self.convert(function_id, function, computed, ty, expr)?
            } else if kind.is_integer() || kind == Type::Bool {
                if !self
                    .module
                    .types
                    .get(rhs_ty)
                    .is_some_and(|ty| ty.is_integer() || *ty == Type::Bool)
                {
                    self.error(
                        rhs_expr.line,
                        rhs_expr.col,
                        "compound assignment requires integer operands",
                    );
                    return None;
                }
                if matches!(op, 108 | 109) {
                    let promoted = self.promote_integer(ty);
                    if let Some(count) = self.constant_int(rhs_expr) {
                        let bits = self
                            .module
                            .types
                            .get(promoted)
                            .and_then(integer_shape)
                            .map(|(_, bits, _)| bits);
                        if count < 0 || bits.is_some_and(|bits| count as u64 >= bits as u64) {
                            self.error(
                                rhs_expr.line,
                                rhs_expr.col,
                                "shift count is outside the promoted left operand's width",
                            );
                            return None;
                        }
                    }
                    let lhs = self.convert(function_id, function, old, promoted, expr)?;
                    let rhs = self.convert(function_id, function, rhs_value, promoted, rhs_expr)?;
                    let signed = self.module.types.get(promoted).and_then(Type::signed_integer);
                    let bin = if op == 108 {
                        IntBinOp::Shl
                    } else if signed == Some(false) {
                        IntBinOp::Lshr
                    } else {
                        IntBinOp::Ashr
                    };
                    let computed =
                        self.emit_int_bin(function_id, function, bin, lhs, rhs, promoted, expr)?;
                    self.convert(function_id, function, computed, ty, expr)?
                } else {
                    if matches!(op, 103 | 104) && self.constant_int(rhs_expr) == Some(0) {
                        self.error(
                            rhs_expr.line,
                            rhs_expr.col,
                            if op == 103 {
                                "division by zero"
                            } else {
                                "remainder by zero"
                            },
                        );
                        return None;
                    }
                    let (common, lhs, rhs) =
                        self.prepare_integer_operands(function_id, function, old, rhs_value, expr)?;
                    let signed = self.module.types.get(common).and_then(Type::signed_integer);
                    let bin = match op {
                        100 => IntBinOp::Add,
                        101 => IntBinOp::Sub,
                        102 => IntBinOp::Mul,
                        103 => match signed {
                            Some(true) => IntBinOp::Sdiv,
                            Some(false) => IntBinOp::Udiv,
                            None => return None,
                        },
                        104 => match signed {
                            Some(true) => IntBinOp::Srem,
                            Some(false) => IntBinOp::Urem,
                            None => return None,
                        },
                        105 => IntBinOp::And,
                        106 => IntBinOp::Or,
                        _ => IntBinOp::Xor,
                    };
                    let computed =
                        self.emit_int_bin(function_id, function, bin, lhs, rhs, common, expr)?;
                    self.convert(function_id, function, computed, ty, expr)?
                }
            } else {
                self.error(
                    expr.line,
                    expr.col,
                    "compound assignment requires an integer, floating, or pointer target",
                );
                return None;
            }
        };
        self.write_modifiable(function_id, function, &target, result.clone(), expr)?;
        if matches!(target, Modifiable::Bitfield { .. }) {
            self.read_modifiable(function_id, function, &target, expr)
        } else {
            Some(result)
        }
    }

    fn modifiable_type(target: &Modifiable) -> usize {
        match target {
            Modifiable::Plain { ty, .. } | Modifiable::Bitfield { ty, .. } => *ty,
        }
    }

    /// Resolve the lvalue of a compound assignment or `++`/`--` without taking
    /// its address, so bit-fields stay first-class targets.
    fn build_modifiable(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<Modifiable> {
        let target = match &expr.data {
            AstExprData::VarRef { name, .. } => {
                if let Some((address, ty)) = locals.get(name) {
                    Modifiable::Plain {
                        address: address.clone(),
                        ty: *ty,
                    }
                } else if self.globals.contains_key(name) {
                    let (address, ty) = self.global_lvalue(function_id, function, expr, name)?;
                    Modifiable::Plain { address, ty }
                } else if let Some(global) = self.header_globals.get(name).cloned() {
                    let (address, ty) = self.header_global_address(
                        function_id, function, expr, name, &global,
                    )?;
                    Modifiable::Plain { address, ty }
                } else if self.block_context.as_ref().is_some_and(|context| {
                    context.capture_index.contains_key(name)
                        || context.outer_names.contains_key(name)
                        || context.outer_locals.contains_key(name)
                }) {
                    self.error(
                        expr.line,
                        expr.col,
                        "assignment to a block-captured variable is outside the TUIR block slice",
                    );
                    return None;
                } else {
                    self.error(expr.line, expr.col, format!("unknown local `{name}`"));
                    return None;
                }
            }
            AstExprData::Paren(inner) => {
                return self.build_modifiable(function_id, function, inner, names, locals)
            }
            AstExprData::PropRef {
                obj,
                name,
                is_arrow,
                prop,
                ..
            } => {
                if prop.is_some() {
                    self.error(
                        expr.line,
                        expr.col,
                        "Objective-C property access is outside the TUIR slice",
                    );
                    return None;
                }
                match self.build_field_address(
                    function_id,
                    function,
                    expr,
                    obj,
                    name,
                    *is_arrow,
                    names,
                    locals,
                )? {
                    FieldTarget::Plain { address, ty } => Modifiable::Plain { address, ty },
                    FieldTarget::Bitfield {
                        address,
                        ty,
                        bit_offset,
                        bit_width,
                        signed,
                    } => Modifiable::Bitfield {
                        address,
                        ty,
                        bit_offset,
                        bit_width,
                        signed,
                    },
                }
            }
            AstExprData::IvarRef { ivar, cls, obj } => {
                let (address, ty) = self.build_ivar_address(
                    function_id, function, expr, ivar, cls, obj, names, locals,
                )?;
                Modifiable::Plain { address, ty }
            }
            AstExprData::Unary { op: 3, .. } => {
                let (address, ty) = self.build_lvalue(function_id, function, expr, names, locals)?;
                Modifiable::Plain { address, ty }
            }
            AstExprData::Subscript { object, key } => {
                let (address, ty) = self.build_subscript_address(
                    function_id, function, expr, object, key, names, locals,
                )?;
                Modifiable::Plain { address, ty }
            }
            _ => {
                self.error(
                    expr.line,
                    expr.col,
                    "compound assignment and increment require a modifiable lvalue",
                );
                return None;
            }
        };
        let ty = Self::modifiable_type(&target);
        if matches!(self.module.types.get(ty), Some(Type::Array { .. })) {
            self.error(
                expr.line,
                expr.col,
                "an array is not a modifiable lvalue in the TUIR C4a slice",
            );
            return None;
        }
        if self.is_struct_value(ty) {
            self.error(
                expr.line,
                expr.col,
                "aggregate values are outside the TUIR C4a slice",
            );
            return None;
        }
        Some(target)
    }

    fn read_modifiable(
        &mut self,
        function_id: usize,
        function: &mut Function,
        target: &Modifiable,
        expr: &AstExpr,
    ) -> Option<Operand> {
        match target {
            Modifiable::Plain { address, ty } => {
                self.emit_load(function_id, function, address.clone(), *ty, expr)
            }
            Modifiable::Bitfield {
                address,
                ty,
                bit_offset,
                bit_width,
                signed,
            } => self.emit_bitfield_load(
                function_id,
                function,
                expr,
                address.clone(),
                *ty,
                *bit_offset,
                *bit_width,
                *signed,
            ),
        }
    }

    fn write_modifiable(
        &mut self,
        function_id: usize,
        function: &mut Function,
        target: &Modifiable,
        value: Operand,
        expr: &AstExpr,
    ) -> Option<()> {
        match target {
            Modifiable::Plain { address, .. } => {
                self.emit_store(function_id, function, address.clone(), value, expr);
                Some(())
            }
            Modifiable::Bitfield {
                address,
                ty,
                bit_offset,
                bit_width,
                ..
            } => self.emit_bitfield_store(
                function,
                expr,
                address.clone(),
                value,
                *ty,
                *bit_offset,
                *bit_width,
            ),
        }
    }

    fn emit_alloca_in(
        &mut self,
        function_id: usize,
        function: &mut Function,
        block: usize,
        element: usize,
        expr: &AstExpr,
    ) -> Option<Operand> {
        let pointer = self.pointer_type(element);
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let result = self.module.add_value(Value {
            ty: pointer,
            kind: ValueKind::Instruction {
                function: function_id,
                block,
                index: function.blocks[block].instructions.len(),
            },
            origin: origin.clone(),
        });
        function.blocks[block].instructions.push(Instruction::Alloca {
            result,
            element,
            origin,
        });
        Some(Operand::Value(result))
    }

    fn build_va_call(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        name: &str,
        args: &[AstExpr],
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<Option<Operand>> {
        let valid_count = match name {
            "va_start" if self.c23 => matches!(args.len(), 1 | 2),
            "va_start" | "va_copy" => args.len() == 2,
            "va_arg" => args.len() == 2,
            "va_end" => args.len() == 1,
            _ => unreachable!(),
        };
        if !valid_count {
            let expected = match name {
                "va_start" if self.c23 => "1 or 2".to_string(),
                "va_start" | "va_copy" | "va_arg" => "2".to_string(),
                "va_end" => "1".to_string(),
                _ => unreachable!(),
            };
            self.error(expr.line, expr.col, format!("{name} expects {expected} arguments"));
            return None;
        }
        let list_address = |builder: &mut Self, arg: &AstExpr, function: &mut Function| {
            let (address, ty) = builder.build_lvalue(function_id, function, arg, names, locals)?;
            if builder.module.types.get(ty) != Some(&Type::VaList) {
                builder.error(arg.line, arg.col, "va_* requires an argument with va_list type");
                return None;
            }
            let Operand::Value(value) = address else {
                builder.error(arg.line, arg.col, "va_* requires addressable va_list storage");
                return None;
            };
            Some(value)
        };
        let list = list_address(self, &args[0], function)?;
        let block = self.current_block;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let instruction = match name {
            "va_start" => {
                if !self.current_function_variadic {
                    self.error(expr.line, expr.col, "va_start requires a variadic function definition");
                    return None;
                }
                if args.len() == 2 && !self.c23 {
                    let last = self.current_fixed_params.last();
                    let is_last = match (&args[1].data, last) {
                        (AstExprData::VarRef { name, .. }, Some(last)) => name == last,
                        _ => false,
                    };
                    if !is_last {
                        self.error(args[1].line, args[1].col, "va_start second argument must name the last fixed parameter before C23");
                        return None;
                    }
                }
                Instruction::VaStart { list, origin }
            }
            "va_end" => Instruction::VaEnd { list, origin },
            "va_copy" => {
                let src = list_address(self, &args[1], function)?;
                Instruction::VaCopy { dst: list, src, origin }
            }
            "va_arg" => {
                let AstExprData::TypeLiteral(requested) = &args[1].data else {
                    self.error(args[1].line, args[1].col, "va_arg second argument must be a type name");
                    return None;
                };
                let ty = self.type_id(Some(requested), args[1].line, args[1].col)?;
                if !self.module.types.get(ty).is_some_and(|ty| {
                    ty.is_integer() || ty.is_float() || matches!(ty, Type::Pointer(_) | Type::Function(_))
                }) {
                    self.error(args[1].line, args[1].col, "va_arg type must be a supported scalar or pointer type; aggregate va_arg is outside the C4c slice");
                    return None;
                }
                let result = self.module.add_value(Value {
                    ty,
                    kind: ValueKind::Instruction { function: function_id, block, index: function.blocks[block].instructions.len() },
                    origin: origin.clone(),
                });
                function.blocks[block].instructions.push(Instruction::VaArg { result, list, origin });
                return Some(Some(Operand::Value(result)));
            }
            _ => unreachable!(),
        };
        function.blocks[block].instructions.push(instruction);
        Some(None)
    }

    #[allow(clippy::too_many_arguments)]
    fn build_direct_call(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        name: &str,
        args: &[AstExpr],
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
        discard: bool,
    ) -> Option<Option<Operand>> {
        let callee = match self.module.functions.iter().position(|f| f.name == name) {
            Some(callee) => callee,
            None => self.declare_header_function(name, expr)?,
        };
        let signature = self.module.functions[callee].signature.clone();
        let fixed = signature.params.len();
        let count_ok = if signature.variadic {
            args.len() >= fixed
        } else {
            args.len() == fixed
        };
        if !count_ok {
            let expected = if signature.variadic {
                format!("at least {fixed}")
            } else {
                fixed.to_string()
            };
            self.error(
                expr.line,
                expr.col,
                format!(
                    "function `{name}` expects {expected} arguments, got {}",
                    args.len()
                ),
            );
            return None;
        }
        if signature.result == 0 && !discard {
            self.error(
                expr.line,
                expr.col,
                "void function call cannot be used as a TUIR value",
            );
            return None;
        }
        let mut operands = Vec::with_capacity(args.len());
        for (index, arg) in args.iter().enumerate() {
            let operand = self.build_expr(function_id, function, arg, names, locals)?;
            let operand = match signature.params.get(index) {
                Some(expected) => {
                    self.convert(function_id, function, operand, *expected, arg)?
                }
                None => self.promote_vararg(function_id, function, operand, arg)?,
            };
            operands.push(operand);
        }
        let block = self.current_block;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let result = (signature.result != 0).then(|| {
            self.module.add_value(Value {
                ty: signature.result,
                kind: ValueKind::Instruction {
                    function: function_id,
                    block,
                    index: function.blocks[block].instructions.len(),
                },
                origin: origin.clone(),
            })
        });
        function.blocks[block].instructions.push(Instruction::Call {
            result,
            function: callee,
            args: operands,
            origin,
        });
        Some(result.map(Operand::Value))
    }

    /// Lower a referenced `#include`d prototype into the TUIR declaration the
    /// call needs. The header's exact parameter and result types drive the
    /// call-site conversions; nothing is emitted before the reference exists.
    fn declare_header_function(&mut self, name: &str, expr: &AstExpr) -> Option<usize> {
        if self.header_static_functions.contains(name) {
            self.error(
                expr.line,
                expr.col,
                format!(
                    "header static function `{name}` requires inline compilation, \
                     which is outside the TUIR C2 slice"
                ),
            );
            return None;
        }
        let Some(prototype) = self.header_functions.get(name).cloned() else {
            self.error(
                expr.line,
                expr.col,
                format!("direct call `{name}` requires a declared TUIR function"),
            );
            return None;
        };
        if let Some(attribute) = rejected_attribute(&prototype.attributes) {
            self.error(
                expr.line,
                expr.col,
                format!(
                    "header function `{name}` carries attribute `{attribute}`, \
                     which is outside the TUIR C2 slice"
                ),
            );
            return None;
        }
        if let Some(attribute) = prototype
            .params
            .iter()
            .flat_map(|param| rejected_attribute(&param.attributes))
            .next()
        {
            self.error(
                expr.line,
                expr.col,
                format!(
                    "header function `{name}` has a parameter attribute `{attribute}`, \
                     which is outside the TUIR C2 slice"
                ),
            );
            return None;
        }
        let result = self.type_id(prototype.return_type.as_ref(), expr.line, expr.col)?;
        let mut params = Vec::with_capacity(prototype.params.len());
        for param in &prototype.params {
            params.push(self.param_type_id(&param.ty, expr.line, expr.col)?);
        }
        self.module.functions.push(Function {
            external: Some(tuir::ExternalSymbol {
                domain: "c".into(),
                link_name: name.to_string(),
                calling_convention: "c".into(),
            }),
            linkage: tuir::Linkage::External,
            name: name.to_string(),
            signature: FunctionType {
                params,
                result,
                variadic: prototype.variadic,
            },
            params: Vec::new(),
            blocks: Vec::new(),
            origin: None,
        });
        Some(self.module.functions.len() - 1)
    }

    fn intern_type(&mut self, ty: Type) -> usize {
        if let Some(id) = self.module.types.iter().position(|candidate| *candidate == ty) {
            return id;
        }
        self.module.add_type(ty)
    }

    /// Resolve the type `sizeof` / `_Alignof` measures without evaluating the
    /// operand: C only evaluates VLA bounds, and C1 rejects VLAs.
    fn size_operand_type(
        &mut self,
        operand: Option<&AstExpr>,
        type_expr: &AstType,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<usize> {
        let Some(operand) = operand else {
            return self.type_id(Some(type_expr), expr.line, expr.col);
        };
        if let Some(ty) = operand.expr_type.as_deref() {
            return self.type_id(Some(ty), operand.line, operand.col);
        }
        if let AstExprData::VarRef { name, .. } = &operand.data {
            if let Some((_, ty)) = locals.get(name) {
                return Some(*ty);
            }
            if let Some(value) = names.get(name) {
                return self.module.values.get(*value).map(|value| value.ty);
            }
        }
        self.error(
            operand.line,
            operand.col,
            "sizeof operand type is outside the TUIR C1 slice; use a variable or a type name",
        );
        None
    }

    fn emit_size_instruction(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        source: usize,
        is_size: bool,
    ) -> Option<Operand> {
        let sized = self.module.types.get(source).is_some_and(|ty| {
            ty.is_integer()
                || ty.is_float()
                || *ty == Type::Bool
                || matches!(ty, Type::Pointer(_) | Type::Struct { .. })
        });
        if matches!(self.module.types.get(source), Some(Type::Array { .. })) {
            self.error(
                expr.line,
                expr.col,
                "sizeof/_Alignof of arrays is outside the TUIR C3b slice",
            );
            return None;
        }
        if !sized {
            self.error(
                expr.line,
                expr.col,
                "sizeof/_Alignof only accept C1 scalar, bool or pointer types",
            );
            return None;
        }
        let target = self.intern_type(Type::CULong);
        let block = self.current_block;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let result = self.module.add_value(Value {
            ty: target,
            kind: ValueKind::Instruction {
                function: function_id,
                block,
                index: function.blocks[block].instructions.len(),
            },
            origin: origin.clone(),
        });
        let instruction = if is_size {
            Instruction::SizeOf {
                result,
                source,
                target,
                origin,
            }
        } else {
            Instruction::AlignOf {
                result,
                source,
                target,
                origin,
            }
        };
        function.blocks[block].instructions.push(instruction);
        Some(Operand::Value(result))
    }

    fn bool_type_id(&self) -> usize {
        self.module
            .types
            .iter()
            .position(|ty| *ty == Type::Bool)
            .expect("builder registers bool at startup")
    }

    /// C integer promotion (C17 6.3.1.1p2) for the frozen Darwin LP64 target:
    /// `bool`, plain/signed/unsigned char and the short kinds fit in `int`.
    fn promote_integer(&mut self, id: usize) -> usize {
        match self.module.types.get(id) {
            Some(
                Type::Bool
                | Type::CChar
                | Type::CSChar
                | Type::CUChar
                | Type::CShort
                | Type::CUShort,
            ) => self.intern_type(Type::CInt),
            _ => id,
        }
    }

    /// C default argument promotions (C17 6.5.2.2p6) for operands past a
    /// `...`: the integer promotions, plus `float` promoted to `double`.
    fn promote_vararg(
        &mut self,
        function_id: usize,
        function: &mut Function,
        value: Operand,
        expr: &AstExpr,
    ) -> Option<Operand> {
        let ty = self.module.operand_type(&value)?;
        if self.is_struct_value(ty) {
            self.error(
                expr.line,
                expr.col,
                "aggregate variadic arguments are outside the TUIR C4b slice (C4c)",
            );
            return None;
        }
        let target = if self.module.types.get(ty) == Some(&Type::CFloat) {
            self.intern_type(Type::CDouble)
        } else {
            self.promote_integer(ty)
        };
        if target == ty {
            return Some(value);
        }
        self.convert(function_id, function, value, target, expr)
    }

    /// Usual arithmetic conversions (C17 6.3.1.8) over promoted C integers.
    fn usual_arithmetic_type(&mut self, lhs: usize, rhs: usize) -> Option<usize> {
        let lhs = self.promote_integer(lhs);
        let rhs = self.promote_integer(rhs);
        if lhs == rhs {
            return Some(lhs);
        }
        let lhs_ty = self.module.types.get(lhs).cloned()?;
        let rhs_ty = self.module.types.get(rhs).cloned()?;
        let (lhs_rank, lhs_bits, lhs_unsigned) = integer_shape(&lhs_ty)?;
        let (rhs_rank, rhs_bits, rhs_unsigned) = integer_shape(&rhs_ty)?;
        if lhs_unsigned == rhs_unsigned {
            return Some(if lhs_rank >= rhs_rank { lhs } else { rhs });
        }
        let (signed_rank, signed_bits, signed_id, unsigned_rank, unsigned_bits, unsigned_id) =
            if lhs_unsigned {
                (rhs_rank, rhs_bits, rhs, lhs_rank, lhs_bits, lhs)
            } else {
                (lhs_rank, lhs_bits, lhs, rhs_rank, rhs_bits, rhs)
            };
        if unsigned_rank >= signed_rank {
            return Some(unsigned_id);
        }
        if signed_bits > unsigned_bits {
            return Some(signed_id);
        }
        let signed_ty = self.module.types.get(signed_id).cloned()?;
        let counterpart = match signed_ty {
            Type::CSChar | Type::CChar => Type::CUChar,
            Type::CShort => Type::CUShort,
            Type::CInt => Type::CUInt,
            Type::CLong => Type::CULong,
            Type::CLongLong => Type::CULongLong,
            _ => return None,
        };
        Some(self.intern_type(counterpart))
    }

    /// Common floating type: `c_longdouble` widens `c_double`, which widens
    /// `c_float`; identity differences never merge.
    fn common_float_type(&mut self, lhs: usize, rhs: usize) -> Option<usize> {
        let rank = |ty: &Type| match ty {
            Type::CFloat => Some(1u8),
            Type::CDouble => Some(2),
            Type::CLongDouble => Some(3),
            _ => None,
        };
        let lhs_rank = rank(self.module.types.get(lhs)?)?;
        let rhs_rank = rank(self.module.types.get(rhs)?)?;
        Some(if lhs_rank >= rhs_rank { lhs } else { rhs })
    }

    fn zero_constant(&self, function: &Function, operand: &Operand) -> bool {
        match operand {
            Operand::I32(0) => true,
            Operand::Value(id) => function.blocks.iter().flat_map(|block| &block.instructions).any(|instruction| {
                matches!(instruction, Instruction::IntConst { result, value, .. } if result == id && value == "0")
            }),
            _ => false,
        }
    }

    /// Common type for C arithmetic: integer promotions, then usual arithmetic
    /// conversions. `bool` promotes to `c_int`; machine integers stay a
    /// separate identity and never mix with C integers implicitly.
    fn arithmetic_integer_type(&mut self, lhs: usize, rhs: usize) -> Option<usize> {
        let lhs_ty = self.module.types.get(lhs)?.clone();
        let rhs_ty = self.module.types.get(rhs)?.clone();
        let lhs_c = lhs_ty.is_c_integer() || lhs_ty == Type::Bool;
        let rhs_c = rhs_ty.is_c_integer() || rhs_ty == Type::Bool;
        if lhs_c && rhs_c {
            let lhs = self.promote_integer(lhs);
            let rhs = self.promote_integer(rhs);
            return self.usual_arithmetic_type(lhs, rhs);
        }
        if !lhs_c && !rhs_c {
            let lhs = if lhs_ty == Type::Bool {
                self.intern_type(Type::I32)
            } else {
                lhs
            };
            let rhs = if rhs_ty == Type::Bool {
                self.intern_type(Type::I32)
            } else {
                rhs
            };
            return (lhs == rhs).then_some(lhs);
        }
        None
    }

    fn prepare_integer_operands(
        &mut self,
        function_id: usize,
        function: &mut Function,
        lhs: Operand,
        rhs: Operand,
        expr: &AstExpr,
    ) -> Option<(usize, Operand, Operand)> {
        let lhs_ty = self.module.operand_type(&lhs)?;
        let rhs_ty = self.module.operand_type(&rhs)?;
        let common = self.arithmetic_integer_type(lhs_ty, rhs_ty)?;
        let lhs = self.convert(function_id, function, lhs, common, expr)?;
        let rhs = self.convert(function_id, function, rhs, common, expr)?;
        Some((common, lhs, rhs))
    }

    fn prepare_float_operands(
        &mut self,
        function_id: usize,
        function: &mut Function,
        lhs: Operand,
        rhs: Operand,
        expr: &AstExpr,
    ) -> Option<(usize, Operand, Operand)> {
        let lhs_ty = self.module.operand_type(&lhs)?;
        let rhs_ty = self.module.operand_type(&rhs)?;
        let lhs_float = self.module.types.get(lhs_ty).is_some_and(Type::is_float);
        let rhs_float = self.module.types.get(rhs_ty).is_some_and(Type::is_float);
        let common = if lhs_float && rhs_float {
            self.common_float_type(lhs_ty, rhs_ty)?
        } else if lhs_float {
            lhs_ty
        } else {
            rhs_ty
        };
        let lhs = self.convert(function_id, function, lhs, common, expr)?;
        let rhs = self.convert(function_id, function, rhs, common, expr)?;
        Some((common, lhs, rhs))
    }

    fn emit_int_bin(
        &mut self,
        function_id: usize,
        function: &mut Function,
        op: IntBinOp,
        lhs: Operand,
        rhs: Operand,
        ty: usize,
        expr: &AstExpr,
    ) -> Option<Operand> {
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
        function.blocks[block].instructions.push(Instruction::IntBin {
            result,
            op,
            lhs,
            rhs,
            ty: Some(ty),
            origin,
        });
        Some(Operand::Value(result))
    }

    fn emit_float_bin(
        &mut self,
        function_id: usize,
        function: &mut Function,
        op: FloatBinOp,
        lhs: Operand,
        rhs: Operand,
        ty: usize,
        expr: &AstExpr,
    ) -> Option<Operand> {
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
        function.blocks[block].instructions.push(Instruction::FloatBin {
            result,
            op,
            lhs,
            rhs,
            ty: Some(ty),
            origin,
        });
        Some(Operand::Value(result))
    }

    fn emit_int_un(
        &mut self,
        function_id: usize,
        function: &mut Function,
        op: IntUnOp,
        value: Operand,
        ty: usize,
        expr: &AstExpr,
    ) -> Option<Operand> {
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
        function.blocks[block].instructions.push(Instruction::IntUn {
            result,
            op,
            value,
            ty: Some(ty),
            origin,
        });
        Some(Operand::Value(result))
    }

    fn emit_float_neg(
        &mut self,
        function_id: usize,
        function: &mut Function,
        value: Operand,
        ty: usize,
        expr: &AstExpr,
    ) -> Option<Operand> {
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
        function.blocks[block]
            .instructions
            .push(Instruction::FloatNeg {
                result,
                value,
                ty: Some(ty),
                origin,
            });
        Some(Operand::Value(result))
    }

    fn emit_int_cmp(
        &mut self,
        function_id: usize,
        function: &mut Function,
        op: IntCmpOp,
        lhs: Operand,
        rhs: Operand,
        ty: usize,
        expr: &AstExpr,
    ) -> Option<Operand> {
        let block = self.current_block;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let result = self.module.add_value(Value {
            ty: self.bool_type_id(),
            kind: ValueKind::Instruction {
                function: function_id,
                block,
                index: function.blocks[block].instructions.len(),
            },
            origin: origin.clone(),
        });
        function.blocks[block].instructions.push(Instruction::IntCmp {
            result,
            op,
            lhs,
            rhs,
            ty: Some(ty),
            origin,
        });
        Some(Operand::Value(result))
    }

    fn emit_float_cmp(
        &mut self,
        function_id: usize,
        function: &mut Function,
        op: FloatCmpOp,
        lhs: Operand,
        rhs: Operand,
        ty: usize,
        expr: &AstExpr,
    ) -> Option<Operand> {
        let block = self.current_block;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let result = self.module.add_value(Value {
            ty: self.bool_type_id(),
            kind: ValueKind::Instruction {
                function: function_id,
                block,
                index: function.blocks[block].instructions.len(),
            },
            origin: origin.clone(),
        });
        function.blocks[block].instructions.push(Instruction::FloatCmp {
            result,
            op,
            lhs,
            rhs,
            ty: Some(ty),
            origin,
        });
        Some(Operand::Value(result))
    }

    /// The integer type that represents an enum: its C23 fixed underlying type
    /// when written, otherwise the common type its enumerators require.
    fn enum_integer_type(
        &mut self,
        underlying: Option<&AstType>,
        fallback: Type,
        line: usize,
        col: usize,
    ) -> Option<usize> {
        let Some(underlying) = underlying else {
            return Some(self.intern_type(fallback));
        };
        let ty = self.type_id(Some(underlying), line, col)?;
        if self.module.types.get(ty).is_some_and(Type::is_integer) {
            return Some(ty);
        }
        if matches!(self.module.types.get(ty), Some(Type::Bool)) {
            // `_Bool` is a legal C23 enum underlying type; its 0/1
            // enumerators promote to `int` in every expression.
            return Some(self.intern_type(Type::CInt));
        }
        self.error(
            line,
            col,
            "enum underlying type must be an integer type",
        );
        None
    }

    /// A header enumerator is an integer constant, not a global: the reference
    /// lowers to `int.const` and the enum itself emits nothing.
    fn emit_enum_constant(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        constant: &EnumConstant,
    ) -> Option<Operand> {
        let ty = self.enum_integer_type(
            constant.underlying.as_ref(),
            constant.fallback.clone(),
            expr.line,
            expr.col,
        )?;
        let text = if constant.value < 0
            && self
                .module
                .types
                .get(ty)
                .is_some_and(Type::is_unsigned_integer_kind)
        {
            (constant.value as u64).to_string()
        } else {
            constant.value.to_string()
        };
        self.emit_int_const(function_id, function, ty, text, expr)
    }

    fn emit_int_const(
        &mut self,
        function_id: usize,
        function: &mut Function,
        ty: usize,
        value: String,
        expr: &AstExpr,
    ) -> Option<Operand> {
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
        function.blocks[block].instructions.push(Instruction::IntConst {
            result,
            ty,
            value,
            origin,
        });
        Some(Operand::Value(result))
    }

    fn emit_float_const(
        &mut self,
        function_id: usize,
        function: &mut Function,
        ty: usize,
        value: String,
        expr: &AstExpr,
    ) -> Option<Operand> {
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
        function.blocks[block].instructions.push(Instruction::FloatConst {
            result,
            ty,
            value,
            origin,
        });
        Some(Operand::Value(result))
    }

    /// Literal type from the checker; a literal in a non-matching context
    /// (null-pointer `0`, bool context) keeps the arithmetic default and is
    /// converted at its use site.
    fn literal_type(&mut self, expr: &AstExpr, default: Type, want: fn(&Type) -> bool) -> Option<usize> {
        if let Some(ty) = expr.expr_type.as_deref() {
            let id = self.type_id(Some(ty), expr.line, expr.col)?;
            if self.module.types.get(id).is_some_and(want) {
                return Some(id);
            }
        }
        Some(self.intern_type(default))
    }

    fn i8_type(&mut self) -> Option<usize> {
        Some(self.intern_type(Type::I8))
    }

    fn i64_type(&mut self) -> usize {
        self.intern_type(Type::I64)
    }

    fn pointer_type(&mut self, inner: usize) -> usize {
        self.intern_type(Type::Pointer(inner))
    }

    fn opaque_type(&mut self, name: &str) -> usize {
        self.intern_type(Type::Opaque(name.to_string()))
    }

    fn npclass_pointer_type(&mut self) -> Option<usize> {
        let npclass = self.npclass_struct_type()?;
        Some(self.pointer_type(npclass))
    }

    /// Object-model type spellings (`id`, `Class`, `SEL`, `BOOL`, class
    /// pointers) that only exist once a class model is present. The outer
    /// `Option` distinguishes "not an object type" from a resolution failure.
    fn object_type_override(
        &mut self,
        ty: &AstType,
        line: usize,
        col: usize,
    ) -> Option<Option<usize>> {
        if self.objects.is_none() {
            return None;
        }
        if !ty.is_pointer {
            match ty.prim {
                TypePrim::Id | TypePrim::Instancetype => {
                    return Some(self.object_pointer_type(line, col));
                }
                TypePrim::Class => return Some(self.npclass_pointer_type()),
                TypePrim::Sel => return Some(self.sel_struct_type()),
                TypePrim::Named => {
                    if !ty.is_struct && ty.name.as_deref() == Some("BOOL") {
                        return Some(Some(1));
                    }
                }
                _ => {}
            }
        }
        if ty.is_pointer {
            if let Some(name) = self.class_reference(ty) {
                return Some(self.class_pointer_type_id(&name, line, col));
            }
        }
        None
    }

    /// Address of a header `extern` object, registered on first use. The
    /// object's declared type drives the load/store, so `stdout` keeps its
    /// `FILE *` identity (C2d).
    fn header_global_address(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        name: &str,
        global: &HeaderGlobal,
    ) -> Option<(Operand, usize)> {
        self.header_global_address_in(function_id, function, expr, name, global, 0)
    }

    fn header_global_address_in(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        name: &str,
        global: &HeaderGlobal,
        depth: usize,
    ) -> Option<(Operand, usize)> {
        if depth > 16 {
            self.error(
                expr.line,
                expr.col,
                format!("header macro `{name}` is an alias cycle"),
            );
            return None;
        }
        match global {
            HeaderGlobal::Declared {
                ty,
                line,
                col,
                attributes,
            } => {
                if let Some(attribute) = rejected_attribute(attributes) {
                    self.error(
                        expr.line,
                        expr.col,
                        format!(
                            "header object `{name}` carries attribute `{attribute}`, \
                             which is outside the TUIR C2 slice"
                        ),
                    );
                    return None;
                }
                let ty = self.type_id(Some(ty), *line, *col)?;
                let index = match self.module.globals.iter().position(|entry| {
                    matches!(&entry.data, GlobalData::Extern(symbol) if symbol.name == name)
                }) {
                    Some(index) => index,
                    None => {
                        self.module.globals.push(Global {
                            data: GlobalData::Extern(ExternGlobal {
                                name: name.to_string(),
                                ty,
                                thread_local: false,
                            }),
                            origin: Some(self.node_origin(
                                expr.line,
                                expr.col,
                                expr.end_line,
                                expr.end_col,
                            )),
                        });
                        self.module.globals.len() - 1
                    }
                };
                let pointer = self.pointer_type(ty);
                let address = self.emit_global_address(function_id, function, index, pointer, expr)?;
                Some((address, ty))
            }
            HeaderGlobal::Alias { target } => {
                let Some(next) = self.header_globals.get(target).cloned() else {
                    self.error(
                        expr.line,
                        expr.col,
                        format!(
                            "header macro `{name}` aliases `{target}`, which is not a declared TUIR object"
                        ),
                    );
                    return None;
                };
                self.header_global_address_in(function_id, function, expr, target, &next, depth + 1)
            }
            HeaderGlobal::CallDeref { function: callee } => {
                self.header_call_deref_address(function_id, function, expr, name, callee)
            }
            HeaderGlobal::Unsupported { message } => {
                self.error(expr.line, expr.col, message.clone());
                None
            }
        }
    }

    /// `errno` is `(*__error())`: the lvalue address is the pointer the
    /// no-argument call returns, and the object type is its pointee.
    fn header_call_deref_address(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        name: &str,
        callee_name: &str,
    ) -> Option<(Operand, usize)> {
        let callee = match self
            .module
            .functions
            .iter()
            .position(|f| f.name == callee_name)
        {
            Some(callee) => callee,
            None => self.declare_header_function(callee_name, expr)?,
        };
        let signature = self.module.functions[callee].signature.clone();
        if !signature.params.is_empty() {
            self.error(
                expr.line,
                expr.col,
                format!("header macro `{name}` requires `{callee_name}` to take no arguments"),
            );
            return None;
        }
        let pointee = match self.module.types.get(signature.result) {
            Some(Type::Pointer(inner)) if !matches!(self.module.types.get(*inner), Some(Type::Opaque(_))) => *inner,
            _ => {
                self.error(
                    expr.line,
                    expr.col,
                    format!(
                        "header macro `{name}` requires `{callee_name}` to return a pointer to a complete type"
                    ),
                );
                return None;
            }
        };
        let block = self.current_block;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let result = self.module.add_value(Value {
            ty: signature.result,
            kind: ValueKind::Instruction {
                function: function_id,
                block,
                index: function.blocks[block].instructions.len(),
            },
            origin: origin.clone(),
        });
        function.blocks[block].instructions.push(Instruction::Call {
            result: Some(result),
            function: callee,
            args: Vec::new(),
            origin,
        });
        Some((Operand::Value(result), pointee))
    }

    fn emit_global_address(
        &mut self,
        function_id: usize,
        function: &mut Function,
        global: usize,
        pointer: usize,
        expr: &AstExpr,
    ) -> Option<Operand> {        let block = self.current_block;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let result = self.module.add_value(Value {
            ty: pointer,
            kind: ValueKind::Instruction {
                function: function_id,
                block,
                index: function.blocks[block].instructions.len(),
            },
            origin: origin.clone(),
        });
        function.blocks[block].instructions.push(Instruction::GlobalAddress {
            result,
            global,
            origin,
        });
        Some(Operand::Value(result))
    }

    fn emit_load(
        &mut self,
        function_id: usize,
        function: &mut Function,
        address: Operand,
        ty: usize,
        expr: &AstExpr,
    ) -> Option<Operand> {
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
        function.blocks[block].instructions.push(Instruction::Load {
            result,
            address,
            origin,
        });
        Some(Operand::Value(result))
    }

    fn emit_store(
        &mut self,
        _function_id: usize,
        function: &mut Function,
        address: Operand,
        value: Operand,
        expr: &AstExpr,
    ) {
        let block = self.current_block;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        function.blocks[block].instructions.push(Instruction::Store {
            address,
            value,
            origin,
        });
    }

    fn emit_alloca(
        &mut self,
        function_id: usize,
        function: &mut Function,
        element: usize,
        expr: &AstExpr,
    ) -> Option<Operand> {
        let pointer = self.pointer_type(element);
        let block = self.current_block;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let result = self.module.add_value(Value {
            ty: pointer,
            kind: ValueKind::Instruction {
                function: function_id,
                block,
                index: function.blocks[block].instructions.len(),
            },
            origin: origin.clone(),
        });
        function.blocks[block].instructions.push(Instruction::Alloca {
            result,
            element,
            origin,
        });
        Some(Operand::Value(result))
    }

    fn emit_call_indirect(
        &mut self,
        function_id: usize,
        function: &mut Function,
        callee: Operand,
        args: Vec<Operand>,
        result_ty: usize,
        expr: &AstExpr,
    ) -> Option<Option<Operand>> {
        let block = self.current_block;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let result = if result_ty != 0 {
            Some(self.module.add_value(Value {
                ty: result_ty,
                kind: ValueKind::Instruction {
                    function: function_id,
                    block,
                    index: function.blocks[block].instructions.len(),
                },
                origin: origin.clone(),
            }))
        } else {
            None
        };
        function.blocks[block]
            .instructions
            .push(Instruction::CallIndirect {
                result,
                callee,
                args,
                origin,
            });
        Some(result.map(Operand::Value))
    }

    fn block_descriptor_type(&mut self) -> usize {
        let i64_ty = self.i64_type();
        let descriptor = Type::Struct {
            name: "__tuzo_block_descriptor".into(),
            is_union: false,
            packed: false,
            align: None,
            fields: vec![
                StructField {
                    name: "reserved".into(),
                    ty: i64_ty,
                    bit_width: None,
                    align: None,
                },
                StructField {
                    name: "size".into(),
                    ty: i64_ty,
                    bit_width: None,
                    align: None,
                },
            ],
        };
        self.intern_type(descriptor)
    }

    fn block_isa_global(&mut self, content_ty: usize, expr: &AstExpr) -> usize {
        if let Some(id) = self.module.globals.iter().position(|global| {
            matches!(&global.data, GlobalData::Extern(symbol) if symbol.name == "_NSConcreteStackBlock")
        }) {
            return id;
        }
        self.module.globals.push(Global {
            data: GlobalData::Extern(ExternGlobal {
                name: "_NSConcreteStackBlock".into(),
                ty: content_ty,
                thread_local: false,
            }),
            origin: Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col)),
        });
        self.module.globals.len() - 1
    }

    fn build_block_literal(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        params: &[(AstType, String)],
        return_type: Option<&AstType>,
        body: Option<&AstStmt>,
        is_async: bool,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<Operand> {
        if self.block_context.is_some() {
            self.error(
                expr.line,
                expr.col,
                "nested block literals are outside the TUIR block slice",
            );
            return None;
        }
        if is_async {
            self.error(
                expr.line,
                expr.col,
                "async block literals are outside the TUIR block slice",
            );
            return None;
        }
        let Some(body) = body else {
            self.error(expr.line, expr.col, "block literal requires a body");
            return None;
        };
        let mut param_types = Vec::with_capacity(params.len());
        for (ty, _) in params {
            param_types.push(self.type_id(Some(ty), expr.line, expr.col)?);
        }
        let result_ty = match return_type {
            Some(ty) => self.type_id(Some(ty), expr.line, expr.col)?,
            None => 0,
        };
        if matches!(self.module.types.get(result_ty), Some(Type::Block(_))) {
            self.error(
                expr.line,
                expr.col,
                "block-returning block literals are outside the TUIR block slice",
            );
            return None;
        }
        let signature = FunctionType {
            params: param_types.clone(),
            result: result_ty,
            variadic: false,
        };
        let literal_ty = self.intern_type(Type::Block(signature.clone()));

        let seq = self.block_counter;
        self.block_counter += 1;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let invoke_name = format!("__tuzo_block_invoke_{seq}");
        let i8_ty = self.i8_type()?;
        let block_param_ty = self.pointer_type(i8_ty);
        let mut thunk_signature_params = Vec::with_capacity(param_types.len() + 1);
        thunk_signature_params.push(block_param_ty);
        thunk_signature_params.extend(param_types.iter().copied());
        let thunk_signature = FunctionType {
            params: thunk_signature_params,
            result: result_ty,
            variadic: false,
        };
        let thunk_id = self.module.functions.len();
        self.module.functions.push(Function {
            external: None,
            linkage: Linkage::Internal,
            name: invoke_name.clone(),
            signature: thunk_signature.clone(),
            params: Vec::new(),
            blocks: Vec::new(),
            origin: origin.clone(),
        });
        let block_param = self.module.add_value(Value {
            ty: block_param_ty,
            kind: ValueKind::Parameter {
                function: thunk_id,
                index: 0,
            },
            origin: origin.clone(),
        });
        let mut thunk_params = vec![block_param];
        let mut thunk_names = HashMap::new();
        for (index, ((_, name), ty)) in params.iter().zip(&param_types).enumerate() {
            let value = self.module.add_value(Value {
                ty: *ty,
                kind: ValueKind::Parameter {
                    function: thunk_id,
                    index: index + 1,
                },
                origin: origin.clone(),
            });
            thunk_params.push(value);
            if !name.is_empty() {
                thunk_names.insert(name.clone(), value);
            }
        }
        let mut thunk = Function {
            external: None,
            linkage: Linkage::Internal,
            name: invoke_name,
            signature: thunk_signature,
            params: thunk_params,
            blocks: vec![Block {
                name: "entry".into(),
                params: Vec::new(),
                instructions: Vec::new(),
                terminator: None,
                origin: origin.clone(),
                terminator_origin: None,
            }],
            origin: origin.clone(),
        };

        let saved_block = self.current_block;
        let saved_controls = std::mem::take(&mut self.control_targets);
        let saved_labels = std::mem::take(&mut self.label_blocks);
        let saved_defined_labels = std::mem::take(&mut self.defined_labels);
        let saved_goto_origins = std::mem::take(&mut self.goto_origins);
        let saved_switch_blocks = std::mem::take(&mut self.switch_blocks);
        self.block_context = Some(BlockContext {
            outer_names: names.clone(),
            outer_locals: locals.clone(),
            block_param,
            block_param_ty,
            captures: Vec::new(),
            capture_index: HashMap::new(),
        });
        self.current_block = 0;
        self.control_targets.clear();
        self.label_blocks.clear();
        self.defined_labels.clear();
        self.goto_origins.clear();
        self.switch_blocks.clear();
        let mut thunk_locals = HashMap::new();
        let built = self.build_stmt(thunk_id, &mut thunk, 0, body, &mut thunk_names, &mut thunk_locals);
        let labels_ok = self.finish_labels();
        let end_block = self.current_block;
        let Some(context) = self.block_context.take() else {
            return None;
        };
        self.current_block = saved_block;
        self.control_targets = saved_controls;
        self.label_blocks = saved_labels;
        self.defined_labels = saved_defined_labels;
        self.goto_origins = saved_goto_origins;
        self.switch_blocks = saved_switch_blocks;
        if !built || !labels_ok {
            return None;
        }
        if result_ty == 0 && thunk.blocks[end_block].terminator.is_none() {
            thunk.blocks[end_block].terminator = Some(Terminator::Return(None));
            let mut synthetic = self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col);
            synthetic.synthetic = true;
            thunk.blocks[end_block].terminator_origin = Some(synthetic);
        }
        self.terminate_unreachable(&mut thunk, expr.line, expr.col);
        if thunk.blocks.iter().any(|block| block.terminator.is_none()) {
            self.error(
                expr.line,
                expr.col,
                "unterminated block literal invoke thunk",
            );
            return None;
        }
        self.hoist_allocas(thunk_id, &mut thunk);
        self.module.functions[thunk_id] = thunk;

        let mut capture_values = Vec::with_capacity(context.captures.len());
        for capture in &context.captures {
            let value = if let Some(value) = context.outer_names.get(&capture.name) {
                Operand::Value(*value)
            } else if let Some((address, _)) = context.outer_locals.get(&capture.name) {
                self.load_local_value(function_id, function, expr, address, capture.ty)?
            } else {
                self.error(
                    expr.line,
                    expr.col,
                    format!("unknown block capture `{}`", capture.name),
                );
                return None;
            };
            capture_values.push(value);
        }

        let descriptor_ty = self.block_descriptor_type();
        let mut fields = vec![
            StructField {
                name: "isa".into(),
                ty: block_param_ty,
                bit_width: None,
                align: None,
            },
            StructField {
                name: "flags".into(),
                ty: 1,
                bit_width: None,
                align: None,
            },
            StructField {
                name: "reserved".into(),
                ty: 1,
                bit_width: None,
                align: None,
            },
            StructField {
                name: "invoke".into(),
                ty: block_param_ty,
                bit_width: None,
                align: None,
            },
            StructField {
                name: "descriptor".into(),
                ty: block_param_ty,
                bit_width: None,
                align: None,
            },
        ];
        for (index, capture) in context.captures.iter().enumerate() {
            fields.push(StructField {
                name: format!("capture{index}_{}", capture.name),
                ty: capture.ty,
                bit_width: None,
                align: None,
            });
        }
        let literal_struct_ty = self.module.add_type(Type::Struct {
            name: format!("__tuzo_block_literal_{seq}"),
            is_union: false,
            packed: false,
            align: None,
            fields,
        });

        let size = context.captures.last().map_or(32usize, |capture| {
            let (capture_size, _) = block_capture_size_align(
                self.module
                    .types
                    .get(capture.ty)
                    .expect("capture type must exist"),
            )
            .expect("capture type must be scalar or pointer");
            capture.offset + capture_size
        });
        let descriptor_name = format!("__tuzo_block_descriptor_{seq}");
        self.module.globals.push(Global {
            data: GlobalData::Symbol(GlobalSymbol {
                name: descriptor_name,
                ty: descriptor_ty,
                linkage: Linkage::Internal,
                thread_local: false,
                init: vec![GlobalItem::I64(0), GlobalItem::I64(size as u64)],
            }),
            origin: origin.clone(),
        });
        let descriptor_global = self.module.globals.len() - 1;
        let isa_global = self.block_isa_global(block_param_ty, expr);

        let address = self.emit_alloca(function_id, function, literal_struct_ty, expr)?;
        let isa_ptr_ty = self.pointer_type(block_param_ty);
        let isa = self.emit_global_address(function_id, function, isa_global, isa_ptr_ty, expr)?;
        let isa = self.emit_ptr_cast(function_id, function, isa, block_param_ty, expr)?;
        self.store_block_field(function_id, function, &address, 0, block_param_ty, isa, expr)?;
        self.store_block_field(
            function_id,
            function,
            &address,
            1,
            1,
            Operand::I32(0),
            expr,
        )?;
        self.store_block_field(
            function_id,
            function,
            &address,
            2,
            1,
            Operand::I32(0),
            expr,
        )?;
        let invoke = self.emit_fn_address(function_id, function, expr, thunk_id)?;
        let invoke = self.emit_ptr_cast(function_id, function, invoke, block_param_ty, expr)?;
        self.store_block_field(
            function_id,
            function,
            &address,
            3,
            block_param_ty,
            invoke,
            expr,
        )?;
        let descriptor_ptr_ty = self.pointer_type(descriptor_ty);
        let descriptor = self.emit_global_address(
            function_id,
            function,
            descriptor_global,
            descriptor_ptr_ty,
            expr,
        )?;
        let descriptor =
            self.emit_ptr_cast(function_id, function, descriptor, block_param_ty, expr)?;
        self.store_block_field(
            function_id,
            function,
            &address,
            4,
            block_param_ty,
            descriptor,
            expr,
        )?;
        for (index, (capture, value)) in context
            .captures
            .iter()
            .zip(capture_values)
            .enumerate()
        {
            self.store_block_field(
                function_id,
                function,
                &address,
                5 + index,
                capture.ty,
                value,
                expr,
            )?;
        }
        self.emit_ptr_cast(function_id, function, address, literal_ty, expr)
    }

    fn store_block_field(
        &mut self,
        function_id: usize,
        function: &mut Function,
        base: &Operand,
        field: usize,
        field_ty: usize,
        value: Operand,
        expr: &AstExpr,
    ) -> Option<()> {
        let address = self.emit_field_address(function_id, function, base.clone(), field, field_ty, expr)?;
        self.emit_store(function_id, function, address, value, expr);
        Some(())
    }

    fn block_free_type(&self, name: &str) -> Option<usize> {
        let context = self.block_context.as_ref()?;
        if let Some(value) = context.outer_names.get(name) {
            return Some(self.module.values[*value].ty);
        }
        context.outer_locals.get(name).map(|(_, ty)| *ty)
    }

    fn is_block_free_name(
        &self,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
        name: &str,
    ) -> bool {
        !names.contains_key(name)
            && !locals.contains_key(name)
            && self.block_context.as_ref().is_some_and(|context| {
                context.outer_names.contains_key(name) || context.outer_locals.contains_key(name)
            })
    }

    fn block_capture_operand(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        name: &str,
    ) -> Option<Operand> {
        let (offset, ty, base, base_ty) = {
            let Some(context) = self.block_context.as_mut() else {
                return None;
            };
            if let Some(index) = context.capture_index.get(name) {
                let capture = &context.captures[*index];
                (capture.offset, capture.ty, context.block_param, context.block_param_ty)
            } else {
                let ty = if let Some(value) = context.outer_names.get(name) {
                    self.module.values[*value].ty
                } else if let Some((_, ty)) = context.outer_locals.get(name) {
                    *ty
                } else {
                    return None;
                };
                let supported = match self.module.types.get(ty) {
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
                        | Type::CLongDouble,
                    ) => true,
                    Some(Type::Struct { .. }) => {
                        self.error(
                            expr.line,
                            expr.col,
                            "capturing a struct value is outside the TUIR block slice",
                        );
                        return None;
                    }
                    Some(Type::Block(_)) => {
                        self.error(
                            expr.line,
                            expr.col,
                            "capturing a block value is outside the TUIR block slice",
                        );
                        return None;
                    }
                    _ => false,
                };
                if !supported {
                    self.error(
                        expr.line,
                        expr.col,
                        "only i32/i8/bool/pointer captures are supported in this TUIR block slice",
                    );
                    return None;
                }
                let (_, capture_align) = block_capture_size_align(&self.module.types[ty])?;
                let mut offset = 32;
                for capture in &context.captures {
                    let (size, align) =
                        block_capture_size_align(&self.module.types[capture.ty])?;
                    offset = (offset + align - 1) / align * align + size;
                }
                offset = (offset + capture_align - 1) / capture_align * capture_align;
                let index = context.captures.len();
                context.captures.push(BlockCapture {
                    name: name.to_string(),
                    ty,
                    offset,
                });
                context.capture_index.insert(name.to_string(), index);
                (offset, ty, context.block_param, context.block_param_ty)
            }
        };
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let block = self.current_block;
        let index = function.blocks[block].instructions.len();
        let result = self.module.add_value(Value {
            ty: base_ty,
            kind: ValueKind::Instruction {
                function: function_id,
                block,
                index,
            },
            origin: origin.clone(),
        });
        function.blocks[block].instructions.push(Instruction::PtrOffset {
            result,
            base: Operand::Value(base),
            index: Operand::I32(offset as i32),
            origin: origin.clone(),
        });
        let element_ptr_ty = self.pointer_type(ty);
        let mut address = Operand::Value(result);
        if element_ptr_ty != base_ty {
            address = self.emit_ptr_cast(function_id, function, address, element_ptr_ty, expr)?;
        }
        self.emit_load(function_id, function, address, ty, expr)
    }

    fn build_value_call(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        name: &str,
        callee: Option<&AstExpr>,
        args: &[AstExpr],
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
        discard: bool,
    ) -> Option<Option<Operand>> {
        let callee = if let Some(callee) = callee {
            self.build_expr(function_id, function, callee, names, locals)?
        } else if let Some(value) = names.get(name) {
            Operand::Value(*value)
        } else if let Some((address, ty)) = locals.get(name) {
            self.load_local_value(function_id, function, expr, address, *ty)?
        } else if self.is_block_free_name(names, locals, name) {
            self.block_capture_operand(function_id, function, expr, name)?
        } else if self.globals.contains_key(name) {
            let reference = AstExpr {
                kind: tuzo_ast::AstExprKind::VarRef,
                expr_type: None,
                line: expr.line,
                col: expr.col,
                end_line: expr.end_line,
                end_col: expr.end_col,
                data: AstExprData::VarRef {
                    sym: None,
                    name: name.to_string(),
                },
            };
            self.build_expr(function_id, function, &reference, names, locals)?
        } else {
            self.error(
                expr.line,
                expr.col,
                format!("unknown block parameter `{name}`"),
            );
            return None;
        };
        let callee_ty = match callee {
            Operand::Value(value) => self.module.values[value].ty,
            _ => {
                self.error(expr.line, expr.col, "call callee must be a value");
                return None;
            }
        };
        let (signature, indirect) = match self.module.types.get(callee_ty) {
            Some(Type::Block(signature)) => (signature.clone(), false),
            Some(Type::Function(signature)) => (signature.clone(), true),
            _ => {
                self.error(
                    expr.line,
                    expr.col,
                    "called value is neither a Block nor a function pointer",
                );
                return None;
            }
        };
        if signature.params.len() != args.len() {
            self.error(
                expr.line,
                expr.col,
                format!(
                    "call expects {} arguments, got {}",
                    signature.params.len(),
                    args.len()
                ),
            );
            return None;
        }
        let mut operands = Vec::with_capacity(args.len());
        for (arg, target) in args.iter().zip(&signature.params) {
            let value = self.build_expr(function_id, function, arg, names, locals)?;
            operands.push(self.convert(function_id, function, value, *target, arg)?);
        }
        let is_void = self.module.types.get(signature.result) == Some(&Type::Void);
        if is_void && !discard {
            self.error(
                expr.line,
                expr.col,
                "void calls through a value cannot be used as a TUIR value",
            );
            return None;
        }
        let block = self.current_block;
        let index = function.blocks[block].instructions.len();
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let result = (!is_void).then(|| {
            self.module.add_value(Value {
                ty: signature.result,
                kind: ValueKind::Instruction {
                    function: function_id,
                    block,
                    index,
                },
                origin: origin.clone(),
            })
        });
        function.blocks[block]
            .instructions
            .push(if indirect {
                Instruction::CallIndirect {
                    result,
                    callee,
                    args: operands,
                    origin,
                }
            } else {
                Instruction::CallBlock {
                    result,
                    callee,
                    args: operands,
                    origin,
                }
            });
        Some(result.map(Operand::Value))
    }

    fn type_id(&mut self, ty: Option<&AstType>, line: usize, col: usize) -> Option<usize> {
        self.type_id_in(ty, line, col, false)
    }

    /// `opaque_ok` is set only while resolving a pointer pointee: C allows
    /// pointers to declared-but-unmodeled structs (`FILE *`), never by-value
    /// uses, which keep reporting a capability error here.
    fn type_id_in(
        &mut self,
        ty: Option<&AstType>,
        line: usize,
        col: usize,
        opaque_ok: bool,
    ) -> Option<usize> {
        let Some(ty) = ty else {
            self.error(line, col, "missing type is outside the TUIR minimum slice");
            return None;
        };
        if ty.is_bitint
            || ty.is_nullptr_t
            || ty.is_complex
            || ty.is_atomic
            || ty.is_atomic_type
            || ty.is_volatile
        {
            self.error(
                line,
                col,
                "type qualifiers or representation are outside the TUIR slice",
            );
            return None;
        }
        if let Some(resolved) = self.object_type_override(ty, line, col) {
            return resolved;
        }
        // An inline aggregate body that no declaration collection reached
        // (a cast or compound-literal type) is registered on first use, then
        // resolved as the named type it was rewritten to.
        let rewritten;
        let ty = if ty.anon_struct_fields.is_empty() {
            ty
        } else {
            match register_inline_types(ty, line, col, &mut self.structs) {
                Ok(rewritten_ty) => {
                    rewritten = rewritten_ty;
                    &rewritten
                }
                Err(message) => {
                    self.error(line, col, message);
                    return None;
                }
            }
        };
        if ty.tag == TagKind::Enum && !ty.is_pointer {
            let Some(name) = ty.name.as_deref() else {
                self.error(line, col, "anonymous enum types are outside the TUIR slice");
                return None;
            };
            let Some(info) = self.enums.get(name).cloned() else {
                self.error(
                    line,
                    col,
                    format!("enum `{name}` has no declaration in the TUIR slice"),
                );
                return None;
            };
            return self.enum_integer_type(
                info.underlying.as_ref(),
                info.fallback.clone(),
                line,
                col,
            );
        }
        if ty.prim == TypePrim::Named && !ty.is_pointer {
            if let Some(name) = &ty.name {
                if matches!(name.as_str(), "va_list" | "__darwin_va_list" | "__builtin_va_list") {
                    return Some(self.intern_type(Type::VaList));
                }
                if !ty.is_struct {
                    if let Some(alias) = self.typedefs.get(name).cloned() {
                        return self.type_id_in(Some(&alias), line, col, opaque_ok);
                    }
                    if let Some(info) = self.enums.get(name).cloned() {
                        return self.enum_integer_type(
                            info.underlying.as_ref(),
                            info.fallback.clone(),
                            line,
                            col,
                        );
                    }
                }
                if ty.is_struct
                    || self.structs.contains_key(name)
                    || self.struct_aliases.contains_key(name)
                {
                    return self.struct_type_id(name, line, col, opaque_ok);
                }
            }
        }
        if ty.is_block {
            if ty.is_variadic {
                self.error(
                    line,
                    col,
                    "variadic Block signatures are outside the TUIR slice",
                );
                return None;
            }
            let mut params = Vec::new();
            let mut param = ty.block_params.as_deref();
            while let Some(current) = param {
                params.push(self.type_id(Some(current), line, col)?);
                param = current.next.as_deref();
            }
            let Some(result) = self.type_id(ty.subtype.as_deref(), line, col) else {
                return None;
            };
            let block_type = Type::Block(FunctionType {
                params,
                result,
                variadic: false,
            });
            if let Some(id) = self
                .module
                .types
                .iter()
                .position(|candidate| *candidate == block_type)
            {
                return Some(id);
            }
            return Some(self.module.add_type(block_type));
        }
        if ty.is_array {
            self.error(line, col, "array types are outside the TUIR slice");
            return None;
        }
        if ty.is_fn_ptr {
            let Some(result) = self.type_id(ty.subtype.as_deref(), line, col) else {
                return None;
            };
            return self.function_type_for_fnptr(ty, result, line, col);
        }
        if ty.is_function_type {
            self.error(line, col, "bare function types are outside the TUIR slice");
            return None;
        }
        if ty.is_struct && !ty.is_pointer {
            let Some(name) = ty.name.as_deref() else {
                self.error(
                    line,
                    col,
                    "anonymous struct types are outside the TUIR struct slice",
                );
                return None;
            };
            return self.struct_type_id(name, line, col, opaque_ok);
        }
        if ty.is_pointer {
            let Some(pointee) = ty.subtype.as_deref() else {
                self.error(line, col, "pointer type requires a pointee type");
                return None;
            };
            let Some(pointee) = self.type_id_in(Some(pointee), line, col, true) else {
                return None;
            };
            let pointer = Type::Pointer(pointee);
            if let Some(id) = self
                .module
                .types
                .iter()
                .position(|candidate| *candidate == pointer)
            {
                return Some(id);
            }
            return Some(self.module.add_type(pointer));
        }
        match ty.prim {
            TypePrim::Void => Some(0),
            TypePrim::Bool => Some(self.intern_type(Type::Bool)),
            TypePrim::Char => Some(self.intern_type(if ty.is_unsigned {
                Type::CUChar
            } else {
                Type::CChar
            })),
            TypePrim::Short => Some(self.intern_type(if ty.is_unsigned {
                Type::CUShort
            } else {
                Type::CShort
            })),
            TypePrim::Int | TypePrim::Signed | TypePrim::Unsigned => {
                Some(self.intern_type(if ty.is_unsigned {
                    Type::CUInt
                } else {
                    Type::CInt
                }))
            }
            TypePrim::Long => Some(self.intern_type(if ty.is_unsigned {
                Type::CULong
            } else {
                Type::CLong
            })),
            TypePrim::LongLong => Some(self.intern_type(if ty.is_unsigned {
                Type::CULongLong
            } else {
                Type::CLongLong
            })),
            TypePrim::Float => Some(self.intern_type(Type::CFloat)),
            TypePrim::Double => Some(self.intern_type(Type::CDouble)),
            _ => {
                self.error(line, col, "type is outside the TUIR minimum slice");
                None
            }
        }
    }

    fn is_struct_value(&self, ty: usize) -> bool {
        matches!(self.module.types.get(ty), Some(Type::Struct { .. }))
    }

    /// Array element chains are built bottom-up, so an array of function
    /// pointers reaches the struct field check as `array<N, func<...>>`.
    /// Function-pointer fields are layout-only; arrays of them stay outside.
    fn array_element_ends_in_function(&self, ty: usize) -> bool {
        let mut current = ty;
        loop {
            match self.module.types.get(current) {
                Some(Type::Array { element, .. }) => current = *element,
                Some(Type::Function(_)) => return true,
                _ => return false,
            }
        }
    }

    /// Build the `Function` type a C function-pointer declarator denotes.
    /// `result` is the already-resolved return type; the parameter list rides
    /// on `ty`'s `block_params` chain. A lone `void` parameter list means "no
    /// parameters" (C 6.7.6.3p10), never a real `void` argument.
    fn function_type_for_fnptr(
        &mut self,
        ty: &AstType,
        result: usize,
        line: usize,
        col: usize,
    ) -> Option<usize> {
        if ty.is_variadic {
            self.error(
                line,
                col,
                "variadic function pointer types are outside the TUIR slice",
            );
            return None;
        }
        let mut params = Vec::new();
        let mut param = ty.block_params.as_deref();
        while let Some(current) = param {
            params.push(self.type_id(Some(current), line, col)?);
            param = current.next.as_deref();
        }
        if params.len() == 1 && self.module.types.get(params[0]) == Some(&Type::Void) {
            params.clear();
        }
        Some(self.intern_type(Type::Function(FunctionType {
            params,
            result,
            variadic: false,
        })))
    }

    /// Resolve a fixed-length array type (C3a struct fields, C3b local
    /// objects and decay bases). The parser wraps each suffix around the
    /// previous type, so the AST chain runs in reverse C order
    /// (`int m[2][3]` is `{3, {2, int}}`); walking it once and wrapping
    /// from the base rebuilds C order, outermost dimension first.
    ///
    /// `int (*name[N])(params)` keeps the array suffix and the signature on
    /// the SAME node (`is_array` + `is_fn_ptr`), so that node's `subtype` is
    /// the function's return type, not a further array level: it resolves as
    /// one `array<N, func<...>>` element before any enclosing dimensions wrap.
    fn field_type_id(
        &mut self,
        ty: &AstType,
        line: usize,
        col: usize,
        family: bool,
    ) -> Option<usize> {
        let mut nodes = Vec::new();
        let mut current = ty;
        let mut id;
        let mut flexible_used = false;
        loop {
            if !current.is_array {
                id = self.type_id(Some(current), line, col)?;
                break;
            }
            if current.array_size == 0
                && current.array_size_name.is_none()
                && family
                && !flexible_used
            {
                flexible_used = true;
                nodes.push(0u64);
                let Some(element) = current.subtype.as_deref() else {
                    self.error(
                        line,
                        col,
                        "array type has no element type in the TUIR array slice",
                    );
                    return None;
                };
                current = element;
                continue;
            }
            if current.array_size_name.is_some() || current.array_size <= 0 {
                self.error(
                    line,
                    col,
                    "array length must be a positive integer literal in the TUIR array slice",
                );
                return None;
            }
            if current.is_fn_ptr {
                let Some(result) = current.subtype.as_deref() else {
                    self.error(
                        line,
                        col,
                        "array type has no element type in the TUIR array slice",
                    );
                    return None;
                };
                let result = self.type_id(Some(result), line, col)?;
                let function = self.function_type_for_fnptr(current, result, line, col)?;
                id = self.intern_type(Type::Array {
                    element: function,
                    length: current.array_size as u64,
                });
                for length in nodes {
                    id = self.intern_type(Type::Array {
                        element: id,
                        length,
                    });
                }
                return Some(id);
            }
            nodes.push(current.array_size as u64);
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
        for length in nodes {
            id = self.intern_type(Type::Array {
                element: id,
                length,
            });
        }
        Some(id)
    }

    fn struct_type_id(
        &mut self,
        name: &str,
        line: usize,
        col: usize,
        opaque_ok: bool,
    ) -> Option<usize> {
        let canonical = self
            .struct_aliases
            .get(name)
            .cloned()
            .unwrap_or_else(|| name.to_string());
        if let Some(id) = self.struct_ids.get(&canonical) {
            return Some(*id);
        }
        if self.struct_in_progress.iter().any(|entry| entry == &canonical) {
            self.error(
                line,
                col,
                format!("recursive struct `{canonical}` is outside the TUIR struct slice"),
            );
            return None;
        }
        let Some(def) = self.structs.get(&canonical).cloned() else {
            if opaque_ok && self.header_struct_tags.contains(&canonical) {
                return Some(self.opaque_type(&canonical));
            }
            self.error(
                line,
                col,
                format!("struct `{canonical}` has no complete definition in the TUIR struct slice"),
            );
            return None;
        };
        let StructInfo {
            is_union,
            packed,
            align: struct_align,
            fields,
        } = match def {
            StructDef::Fields(info) => info,
            // A pointer to a header-declared but unmodeled struct is a
            // complete C type (`FILE *`): only its identity is needed. The
            // main TU's own incomplete/unsupported structs do not borrow this
            // table (spec 8.14).
            StructDef::Incomplete | StructDef::Unsupported(_)
                if opaque_ok && self.header_struct_tags.contains(&canonical) =>
            {
                return Some(self.opaque_type(&canonical));
            }
            StructDef::Incomplete => {
                self.error(
                    line,
                    col,
                    format!("incomplete struct `{canonical}` is outside the TUIR struct slice"),
                );
                return None;
            }
            StructDef::Unsupported(reason) => {
                self.error(line, col, reason);
                return None;
            }
        };
        self.struct_in_progress.push(canonical.clone());
        let mut resolved = Vec::with_capacity(fields.len());
        let mut names = Vec::with_capacity(fields.len());
        for (index, field) in fields.iter().enumerate() {
            let is_last = index + 1 == fields.len();
            let family = is_last && !is_union && field_is_family_array(&field.ty);
            if field_is_family_array(&field.ty) && !family {
                self.error(
                    field.line,
                    field.col,
                    if is_union {
                        "a flexible array member is not allowed in a union (TUIR C3d)"
                    } else {
                        "a flexible array member must be the last field of a struct (TUIR C3d)"
                    },
                );
                self.struct_in_progress.pop();
                return None;
            }
            let Some(ty) = self.field_type_id(&field.ty, field.line, field.col, family) else {
                self.struct_in_progress.pop();
                return None;
            };
            if matches!(self.module.types.get(ty), Some(Type::Array { .. }))
                && self.array_element_ends_in_function(ty)
            {
                self.error(
                    field.line,
                    field.col,
                    "arrays of function pointers are outside the TUIR struct slice",
                );
                self.struct_in_progress.pop();
                return None;
            }
            if !matches!(
                self.module.types.get(ty),
                Some(
                    Type::I32
                        | Type::I8
                        | Type::Bool
                        | Type::Pointer(_)
                        | Type::Function(_)
                        | Type::Struct { .. }
                        | Type::Array { .. }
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
                    field.line,
                    field.col,
                    "this struct field type is outside the TUIR struct slice",
                );
                self.struct_in_progress.pop();
                return None;
            }
            if field.align.is_some()
                && !self
                    .module
                    .types
                    .get(ty)
                    .is_some_and(|ty| ty.is_integer() || ty.is_float() || matches!(ty, Type::Pointer(_) | Type::Struct { .. } | Type::Array { .. }))
            {
                self.error(
                    field.line,
                    field.col,
                    "an aligned field must have a scalar, pointer, or aggregate type in the TUIR C3d slice",
                );
                self.struct_in_progress.pop();
                return None;
            }
            if let Some(width) = field.bit_width {
                let Some(unit_bits) = self.integer_type_bits(ty) else {
                    self.error(
                        field.line,
                        field.col,
                        "a bit-field must have an integer or _Bool declared type in the TUIR C3d slice",
                    );
                    self.struct_in_progress.pop();
                    return None;
                };
                if width > unit_bits {
                    self.error(
                        field.line,
                        field.col,
                        format!(
                            "bit-field width {width} exceeds the {unit_bits} bits of its declared type"
                        ),
                    );
                    self.struct_in_progress.pop();
                    return None;
                }
                if matches!(self.module.types.get(ty), Some(Type::Bool)) && width > 1 {
                    self.error(
                        field.line,
                        field.col,
                        "a _Bool bit-field must have width 0 or 1",
                    );
                    self.struct_in_progress.pop();
                    return None;
                }
                if width == 0 && !field.name.is_empty() {
                    self.error(
                        field.line,
                        field.col,
                        "a zero-width bit-field must be unnamed",
                    );
                    self.struct_in_progress.pop();
                    return None;
                }
            } else if field.name.is_empty() {
                if !matches!(self.module.types.get(ty), Some(Type::Struct { .. })) {
                    self.error(
                        field.line,
                        field.col,
                        "an anonymous member must be a struct or union",
                    );
                    self.struct_in_progress.pop();
                    return None;
                }
            }
            if !field.name.is_empty() {
                if names.contains(&field.name) {
                    self.error(
                        field.line,
                        field.col,
                        format!("struct `{canonical}` repeats field `{}`", field.name),
                    );
                    self.struct_in_progress.pop();
                    return None;
                }
                names.push(field.name.clone());
            }
            resolved.push(StructField {
                name: field.name.clone(),
                ty,
                bit_width: field.bit_width,
                align: field.align,
            });
        }
        self.struct_in_progress.pop();
        let struct_type = Type::Struct {
            name: canonical.clone(),
            is_union,
            packed,
            align: struct_align,
            fields: resolved,
        };
        let id = if let Some(id) = self
            .module
            .types
            .iter()
            .position(|candidate| *candidate == struct_type)
        {
            id
        } else {
            self.module.add_type(struct_type)
        };
        self.struct_ids.insert(canonical, id);
        Some(id)
    }

    /// Bit width of an integer or `_Bool` type, for bit-field validation.
    fn integer_type_bits(&self, ty: usize) -> Option<u64> {
        match self.module.types.get(ty)? {
            Type::Bool => Some(1),
            Type::I8 | Type::CChar | Type::CSChar | Type::CUChar => Some(8),
            Type::CShort | Type::CUShort => Some(16),
            Type::I32 | Type::CInt | Type::CUInt => Some(32),
            Type::I64
            | Type::CLong
            | Type::CULong
            | Type::CLongLong
            | Type::CULongLong => Some(64),
            _ => None,
        }
    }

    fn error(&mut self, line: usize, column: usize, message: impl Into<String>) {
        let origin = self.origin(line, column);
        self.errors.push(BuildError {
            file: origin.file,
            line: origin.line as usize,
            column: origin.column as usize,
            message: message.into(),
        });
    }
}

/// The integer type an enum must be represented by when it has no C23 fixed
/// underlying type. Values the parser could not fold do not participate, so a
/// `sizeof`-dependent enumerator cannot silently narrow the others.
fn enum_common_type(values: &[AstExpr]) -> Type {
    let folded: Vec<i64> = values
        .iter()
        .filter_map(|value| match &value.data {
            AstExprData::Int(value) => Some(*value),
            _ => None,
        })
        .collect();
    enum_constant_type(&folded)
}

/// C23 6.7.2.2 common type of an enum without a fixed underlying type: `int`
/// when every enumerator fits, `unsigned` when only the unsigned range does,
/// otherwise `long` (every TUIR target is LP64).
fn enum_constant_type(values: &[i64]) -> Type {
    if values.iter().all(|value| i32::try_from(*value).is_ok()) {
        Type::CInt
    } else if values.iter().all(|value| u32::try_from(*value).is_ok()) {
        Type::CUInt
    } else {
        Type::CLong
    }
}

/// `AstType::from_cst_type` deliberately drops the array surface (the
/// checker keeps the adjusted shape elsewhere), but a prototype parameter
/// still needs it here to perform the C 6.7.6.3p7 adjustment and to reject
/// what the slice cannot model. Arrays live on the subtype chain only.
fn param_cst_type(ty: &CstType) -> AstType {
    let mut ast = AstType::from_cst_type(ty);
    let (mut source, mut target) = (ty, &mut ast);
    loop {
        target.is_array = source.is_array;
        target.array_size = source.array_size;
        target.array_size_name = source.array_size_name.clone();
        match (source.subtype.as_deref(), target.subtype.as_deref_mut()) {
            (Some(next_source), Some(next_target)) => {
                source = next_source;
                target = next_target;
            }
            _ => return ast,
        }
    }
}

fn collect_params(mut param: Option<&CstParam>) -> Vec<(AstType, Option<String>)> {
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
    while let Some(current) = param {
        if let Some(ref ty) = current.par_type {
            result.push((param_cst_type(ty), current.name.clone()));
        }
        param = current.next.as_deref();
    }
    result
}

/// Header prototype parameters with their attribute spellings, aligned with
/// the same `void` special case as [`collect_params`].
fn collect_header_params(mut param: Option<&CstParam>) -> Vec<HeaderParam> {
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
    while let Some(current) = param {
        if let Some(ref ty) = current.par_type {
            let mut attributes = current.attributes.clone();
            attributes.extend(header_std_attribute_names(&current.std_attributes));
            result.push(HeaderParam {
                ty: param_cst_type(ty),
                attributes,
            });
        }
        param = current.next.as_deref();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use tuzo_cst::source_map::{LineRegion, SourceRegistry, SpanOrigin};

    fn source_map(unit: &tuzo_ast::AstUnit) -> SourceMap {
        let mut registry = SourceRegistry::new();
        let file = registry.add(
            &unit.filename,
            &"                                \n".repeat(100),
        );
        SourceMap::from_regions(
            vec![LineRegion {
                out_start: 1,
                out_end: 100,
                file,
                src_start: 1,
                origin: SpanOrigin::Source,
            }],
            registry,
        )
    }

    fn int_type() -> AstType {
        AstType::new(TypePrim::Int)
    }

    fn expr(data: AstExprData, line: usize, col: usize) -> AstExpr {
        AstExpr {
            kind: match data {
                AstExprData::Int(_) => tuzo_ast::AstExprKind::Int,
                AstExprData::VarRef { .. } => tuzo_ast::AstExprKind::VarRef,
                AstExprData::Binary { .. } => tuzo_ast::AstExprKind::Binary,
                AstExprData::Bool(_) => tuzo_ast::AstExprKind::Bool,
                _ => tuzo_ast::AstExprKind::Paren,
            },
            expr_type: Some(Box::new(int_type())),
            line,
            col,
            end_line: line,
            end_col: col + 1,
            data,
        }
    }

    fn bool_param(name: &str, line: usize, col: usize) -> AstExpr {
        let mut expr = expr(
            AstExprData::VarRef {
                sym: None,
                name: name.into(),
            },
            line,
            col,
        );
        expr.expr_type = Some(Box::new(AstType::new(TypePrim::Bool)));
        expr
    }

    fn minimal_unit_with_bool_param(body: AstStmt) -> tuzo_ast::AstUnit {
        let mut unit = minimal_unit(body);
        let AstDeclData::Function { params, .. } = &mut unit.decls[0].data else {
            unreachable!()
        };
        *params = Some(Box::new(CstParam {
            par_type: Some(Box::new(AstType::new(TypePrim::Bool).to_cst_type())),
            name: Some("condition".into()),
            external_name: None,
            next: None,
            attributes: Vec::new(),
            std_attributes: Vec::new(),
        }));
        unit
    }

    fn return_stmt(value: AstExpr, line: usize) -> AstStmt {
        AstStmt {
            kind: tuzo_ast::AstStmtKind::Return,
            line,
            col: 1,
            end_line: line,
            end_col: 8,
            data: AstStmtData::Return(Some(Box::new(value))),
        }
    }

    fn if_stmt(cond: AstExpr, then: AstStmt, else_: Option<AstStmt>, line: usize) -> AstStmt {
        AstStmt {
            kind: tuzo_ast::AstStmtKind::If,
            line,
            col: 1,
            end_line: line,
            end_col: 12,
            data: AstStmtData::If {
                cond: Box::new(cond),
                then: Box::new(then),
                else_: else_.map(Box::new),
            },
        }
    }

    #[test]
    fn builds_nested_if_with_two_terminating_branches() {
        let nested = if_stmt(
            bool_param("condition", 3, 5),
            return_stmt(expr(AstExprData::Int(1), 4, 12), 4),
            Some(return_stmt(expr(AstExprData::Int(2), 5, 12), 5)),
            3,
        );
        let body = AstStmt {
            kind: tuzo_ast::AstStmtKind::Compound,
            line: 1,
            col: 1,
            end_line: 6,
            end_col: 2,
            data: AstStmtData::Compound(vec![
                if_stmt(
                    bool_param("condition", 2, 5),
                    nested,
                    Some(return_stmt(expr(AstExprData::Int(3), 6, 12), 6)),
                    2,
                ),
                return_stmt(expr(AstExprData::Int(4), 7, 12), 7),
            ]),
        };
        let unit = minimal_unit_with_bool_param(body);
        let module = build_module(&unit, &source_map(&unit)).unwrap();
        assert!(module.verify().is_ok());
        let function = &module.functions[0];
        // The trailing `return 4` follows a statement whose every arm
        // terminates, so it is built in a dead block that later carries any
        // labels or switch arms written there (C4a).
        assert_eq!(function.blocks.len(), 6);
        assert_eq!(function.blocks[5].name, "dead");
        assert!(function
            .blocks
            .iter()
            .all(|block| block.terminator.is_some()));
        assert!(function
            .blocks
            .iter()
            .all(|block| block.name != "if.unreachable"));
    }

    #[test]
    fn builds_int_add_function() {
        let add = expr(
            AstExprData::Binary {
                op: 4,
                left: Box::new(expr(
                    AstExprData::VarRef {
                        sym: None,
                        name: "a".into(),
                    },
                    2,
                    10,
                )),
                right: Box::new(expr(
                    AstExprData::VarRef {
                        sym: None,
                        name: "b".into(),
                    },
                    2,
                    14,
                )),
            },
            2,
            10,
        );
        let body = AstStmt {
            kind: tuzo_ast::AstStmtKind::Return,
            line: 2,
            col: 3,
            end_line: 2,
            end_col: 16,
            data: AstStmtData::Return(Some(Box::new(add))),
        };
        let mut first = CstParam {
            par_type: Some(Box::new(int_type().to_cst_type())),
            name: Some("a".into()),
            external_name: None,
            next: None,
            attributes: Vec::new(),
            std_attributes: Vec::new(),
        };
        first.next = Some(Box::new(CstParam {
            par_type: Some(Box::new(int_type().to_cst_type())),
            name: Some("b".into()),
            external_name: None,
            next: None,
            attributes: Vec::new(),
            std_attributes: Vec::new(),
        }));
        let unit = tuzo_ast::AstUnit {
            decls: vec![AstDecl {
                kind: tuzo_ast::AstDeclKind::Function,
                name: Some("add".into()),
                line: 1,
                col: 1,
                end_line: 2,
                end_col: 16,
                attributes: Vec::new(),
                std_attributes: Vec::new(),
                data: AstDeclData::Function {
                    func_sym: None,
                    return_type: Some(Box::new(int_type())),
                    params: Some(Box::new(first)),
                    body: Some(Box::new(body)),
                    has_variadic: false,
                    is_static: false,
                    name_line: 1,
                    name_col: 5,
                    throws: None,
                    async_marker: false,
                },
            }],
            filename: "add.tuzo".into(),
            namespaces: Vec::new(),
            usings: Vec::new(),
        };
        let module = build_module(&unit, &source_map(&unit)).unwrap();
        assert_eq!(module.dump(), "module add.tuzo\nfn @add#0 (c_int %arg0, c_int %arg1) -> c_int {\n  bb0 (entry):\n    %2 = add %0, %1 : c_int\n    return %2\n}\n");
        assert!(module.verify().is_ok());
    }

    #[test]
    fn builds_struct_field_accesses_and_rejects_unsupported_forms() {
        let point_ty = struct_type("Point");
        let struct_decl = AstDecl {
            kind: tuzo_ast::AstDeclKind::Struct,
            name: Some("Point".into()),
            line: 1,
            col: 9,
            end_line: 1,
            end_col: 14,
            attributes: Vec::new(),
            std_attributes: Vec::new(),
            data: AstDeclData::Aggregate {
                fields: vec![
                    field_decl("x", int_type(), 2, 9),
                    field_decl("y", int_type(), 2, 16),
                ],
                is_union: false,
                is_forward: false,
            },
        };
        let local = AstDecl {
            kind: tuzo_ast::AstDeclKind::Variable,
            name: Some("p".into()),
            line: 4,
            col: 5,
            end_line: 4,
            end_col: 22,
            attributes: Vec::new(),
            std_attributes: Vec::new(),
            data: AstDeclData::Variable {
                name_span: None,
                var_type: Some(Box::new(point_ty.clone())),
                init: None,
                is_static: false,
                is_extern: false,
                is_const: false,
                is_constexpr: false,
                is_block_qual: false,
                is_weak: false,
                next: None,
            },
        };
        let assign = AstStmt {
            kind: tuzo_ast::AstStmtKind::Expr,
            line: 5,
            col: 5,
            end_line: 5,
            end_col: 12,
            data: AstStmtData::Expr(AstExpr {
                kind: tuzo_ast::AstExprKind::Assign,
                expr_type: Some(Box::new(int_type())),
                line: 5,
                col: 5,
                end_line: 5,
                end_col: 12,
                data: AstExprData::Assign {
                    target: Box::new(member_expr(
                        var_ref("p", point_ty.clone(), 5, 5),
                        "y",
                        int_type(),
                        5,
                        7,
                    )),
                    value: Box::new(expr(AstExprData::Int(7), 5, 11)),
                },
            }),
        };
        let body = AstStmt {
            kind: tuzo_ast::AstStmtKind::Compound,
            line: 3,
            col: 1,
            end_line: 7,
            end_col: 2,
            data: AstStmtData::Compound(vec![
                AstStmt {
                    kind: tuzo_ast::AstStmtKind::Decl,
                    line: 4,
                    col: 5,
                    end_line: 4,
                    end_col: 22,
                    data: AstStmtData::Decl(local),
                },
                assign,
                return_stmt(
                    member_expr(var_ref("p", point_ty.clone(), 6, 12), "y", int_type(), 6, 14),
                    6,
                ),
            ]),
        };
        let mut unit = minimal_unit(body);
        unit.decls.insert(0, struct_decl.clone());
        let module = build_module(&unit, &source_map(&unit)).unwrap();
        assert!(module.verify().is_ok());
        let dump = module.dump();
        assert!(dump.contains("struct \"Point\""), "{dump}");
        assert!(dump.contains("field.address"), "{dump}");

        let mut union_unit = unit.clone();
        if let AstDeclData::Aggregate { is_union, .. } = &mut union_unit.decls[0].data {
            *is_union = true;
        }
        let union_module = build_module(&union_unit, &source_map(&union_unit)).unwrap();
        assert!(union_module.verify().is_ok());
        assert!(union_module.types.iter().any(|ty| matches!(
            ty,
            tuir::Type::Struct {
                is_union: true,
                ..
            }
        )));

        let mut forward_unit = unit.clone();
        if let AstDeclData::Aggregate {
            fields, is_forward, ..
        } = &mut forward_unit.decls[0].data
        {
            fields.clear();
            *is_forward = true;
        }
        let errors = build_module(&forward_unit, &source_map(&forward_unit)).unwrap_err();
        assert!(
            errors[0].message.contains("incomplete struct `Point`"),
            "{}",
            errors[0].message
        );

        let mut recursive_unit = unit.clone();
        if let AstDeclData::Aggregate { fields, .. } = &mut recursive_unit.decls[0].data {
            fields.push(field_decl("next", point_ty.clone(), 3, 9));
        }
        let errors = build_module(&recursive_unit, &source_map(&recursive_unit)).unwrap_err();
        assert!(
            errors[0].message.contains("recursive struct `Point`"),
            "{}",
            errors[0].message
        );
    }

    fn struct_type(name: &str) -> AstType {
        let mut ty = AstType::new(TypePrim::Named);
        ty.is_struct = true;
        ty.tag = TagKind::Struct;
        ty.name = Some(name.into());
        ty
    }

    fn field_decl(name: &str, ty: AstType, line: usize, col: usize) -> AstDecl {
        AstDecl {
            kind: tuzo_ast::AstDeclKind::Ivar,
            name: Some(name.into()),
            line,
            col,
            end_line: line,
            end_col: col + name.len(),
            attributes: Vec::new(),
            std_attributes: Vec::new(),
            data: AstDeclData::Ivar {
                ivar_sym: None,
                name_span: None,
                ivar_type: Some(Box::new(ty)),
                is_weak: false,
                initializer: None,
            },
        }
    }

    fn var_ref(name: &str, ty: AstType, line: usize, col: usize) -> AstExpr {
        AstExpr {
            kind: tuzo_ast::AstExprKind::VarRef,
            expr_type: Some(Box::new(ty)),
            line,
            col,
            end_line: line,
            end_col: col + name.len(),
            data: AstExprData::VarRef {
                sym: None,
                name: name.into(),
            },
        }
    }

    fn member_expr(obj: AstExpr, name: &str, ty: AstType, line: usize, col: usize) -> AstExpr {
        AstExpr {
            kind: tuzo_ast::AstExprKind::PropRef,
            expr_type: Some(Box::new(ty)),
            line,
            col,
            end_line: line,
            end_col: col + name.len(),
            data: AstExprData::PropRef {
                prop: None,
                cls: None,
                obj: Box::new(obj),
                name: name.into(),
                is_arrow: false,
            },
        }
    }

    fn pointer_type(inner: AstType) -> AstType {
        let mut ty = AstType::new(TypePrim::Void);
        ty.is_pointer = true;
        ty.subtype = Some(Box::new(inner));
        ty
    }

    fn null_expr(line: usize, col: usize) -> AstExpr {
        AstExpr {
            kind: tuzo_ast::AstExprKind::Null,
            expr_type: None,
            line,
            col,
            end_line: line,
            end_col: col + 4,
            data: AstExprData::VarRef {
                sym: None,
                name: "NULL".into(),
            },
        }
    }

    fn cast_expr(target: AstType, value: AstExpr, line: usize, col: usize) -> AstExpr {
        AstExpr {
            kind: tuzo_ast::AstExprKind::Cast,
            expr_type: Some(Box::new(target.clone())),
            line,
            col,
            end_line: line,
            end_col: col + 8,
            data: AstExprData::Cast {
                target_type: target,
                expr: Box::new(value),
            },
        }
    }

    fn deref_expr(pointer: AstExpr, ty: AstType, line: usize, col: usize) -> AstExpr {
        AstExpr {
            kind: tuzo_ast::AstExprKind::Unary,
            expr_type: Some(Box::new(ty)),
            line,
            col,
            end_line: line,
            end_col: col + 2,
            data: AstExprData::Unary {
                op: 3,
                operand: Box::new(pointer),
                is_postfix: false,
            },
        }
    }

    fn local_decl(name: &str, ty: AstType, init: Option<AstExpr>, line: usize) -> AstStmt {
        AstStmt {
            kind: tuzo_ast::AstStmtKind::Decl,
            line,
            col: 5,
            end_line: line,
            end_col: 20,
            data: AstStmtData::Decl(AstDecl {
                kind: tuzo_ast::AstDeclKind::Variable,
                name: Some(name.into()),
                line,
                col: 5,
                end_line: line,
                end_col: 20,
                attributes: Vec::new(),
                std_attributes: Vec::new(),
                data: AstDeclData::Variable {
                    name_span: None,
                    var_type: Some(Box::new(ty)),
                    init: init.map(Box::new),
                    is_static: false,
                    is_extern: false,
                    is_const: false,
                    is_constexpr: false,
                    is_block_qual: false,
                    is_weak: false,
                    next: None,
                },
            }),
        }
    }

    #[test]
    fn builds_void_pointers_null_constants_and_pointer_casts() {
        let void_ptr = pointer_type(AstType::new(TypePrim::Void));
        let int_ptr = pointer_type(int_type());
        let body_stmts = vec![
            local_decl("raw", void_ptr.clone(), Some(null_expr(3, 16)), 3),
            local_decl(
                "p",
                int_ptr.clone(),
                Some(cast_expr(
                    int_ptr.clone(),
                    var_ref("raw", void_ptr.clone(), 4, 14),
                    4,
                    12,
                )),
                4,
            ),
            if_stmt(
                expr(
                    AstExprData::Binary {
                        op: 12,
                        left: Box::new(var_ref("p", int_ptr.clone(), 5, 9)),
                        right: Box::new(null_expr(5, 14)),
                    },
                    5,
                    9,
                ),
                return_stmt(expr(AstExprData::Int(1), 5, 22), 5),
                None,
                5,
            ),
            if_stmt(
                AstExpr {
                    kind: tuzo_ast::AstExprKind::Unary,
                    expr_type: Some(Box::new(AstType::new(TypePrim::Bool))),
                    line: 6,
                    col: 9,
                    end_line: 6,
                    end_col: 11,
                    data: AstExprData::Unary {
                        op: 8,
                        operand: Box::new(var_ref("p", int_ptr.clone(), 6, 10)),
                        is_postfix: false,
                    },
                },
                return_stmt(expr(AstExprData::Int(2), 6, 20), 6),
                None,
                6,
            ),
            AstStmt {
                kind: tuzo_ast::AstStmtKind::Expr,
                line: 7,
                col: 5,
                end_line: 7,
                end_col: 12,
                data: AstStmtData::Expr(AstExpr {
                    kind: tuzo_ast::AstExprKind::Assign,
                    expr_type: Some(Box::new(int_type())),
                    line: 7,
                    col: 5,
                    end_line: 7,
                    end_col: 12,
                    data: AstExprData::Assign {
                        target: Box::new(deref_expr(
                            var_ref("p", int_ptr.clone(), 7, 6),
                            int_type(),
                            7,
                            5,
                        )),
                        value: Box::new(expr(AstExprData::Int(42), 7, 10)),
                    },
                }),
            },
            return_stmt(
                deref_expr(var_ref("p", int_ptr.clone(), 8, 13), int_type(), 8, 12),
                8,
            ),
        ];
        let body = AstStmt {
            kind: tuzo_ast::AstStmtKind::Compound,
            line: 2,
            col: 1,
            end_line: 9,
            end_col: 2,
            data: AstStmtData::Compound(body_stmts),
        };
        let unit = minimal_unit(body);
        let module = build_module(&unit, &source_map(&unit)).unwrap();
        assert!(module.verify().is_ok());
        let dump = module.dump();
        assert!(dump.contains("null.ptr"), "{dump}");
        assert!(dump.contains("ptr.cast"), "{dump}");

        let arithmetic = minimal_unit(AstStmt {
            kind: tuzo_ast::AstStmtKind::Compound,
            line: 2,
            col: 1,
            end_line: 4,
            end_col: 2,
            data: AstStmtData::Compound(vec![
                local_decl("p", int_ptr.clone(), None, 2),
                local_decl(
                    "q",
                    int_ptr.clone(),
                    Some(expr(
                        AstExprData::Binary {
                            op: 4,
                            left: Box::new(var_ref("p", int_ptr.clone(), 3, 16)),
                            right: Box::new(expr(AstExprData::Int(1), 3, 20)),
                        },
                        3,
                        16,
                    )),
                    3,
                ),
                return_stmt(expr(AstExprData::Int(0), 4, 12), 4),
            ]),
        });
        let module = build_module(&arithmetic, &source_map(&arithmetic)).unwrap();
        assert!(module.verify().is_ok());
        let dump = module.dump();
        assert!(dump.contains("ptr.offset"), "{dump}");

        let relational = minimal_unit(AstStmt {
            kind: tuzo_ast::AstStmtKind::Compound,
            line: 2,
            col: 1,
            end_line: 4,
            end_col: 2,
            data: AstStmtData::Compound(vec![
                local_decl("p", int_ptr.clone(), None, 2),
                local_decl(
                    "q",
                    int_ptr.clone(),
                    Some(var_ref("p", int_ptr.clone(), 3, 20)),
                    3,
                ),
                return_stmt(
                    expr(
                        AstExprData::Binary {
                            op: 8,
                            left: Box::new(var_ref("p", int_ptr.clone(), 4, 12)),
                            right: Box::new(var_ref("q", int_ptr, 4, 16)),
                        },
                        4,
                        12,
                    ),
                    4,
                ),
            ]),
        });
        let module = build_module(&relational, &source_map(&relational)).unwrap();
        assert!(module.verify().is_ok());
        let dump = module.dump();
        assert!(dump.contains("cmp.slt"), "{dump}");

        let void_deref = minimal_unit(AstStmt {
            kind: tuzo_ast::AstStmtKind::Compound,
            line: 2,
            col: 1,
            end_line: 4,
            end_col: 2,
            data: AstStmtData::Compound(vec![
                local_decl("raw", void_ptr.clone(), None, 2),
                return_stmt(deref_expr(var_ref("raw", void_ptr, 3, 13), int_type(), 3, 12), 3),
            ]),
        });
        let errors = build_module(&void_deref, &source_map(&void_deref)).unwrap_err();
        assert!(
            errors[0].message.contains("dereferencing a void pointer"),
            "{}",
            errors[0].message
        );
    }

    #[test]
    fn maps_capability_errors_and_marks_unknown_origins() {
        let body = AstStmt {
            kind: tuzo_ast::AstStmtKind::Return,
            line: 7,
            col: 4,
            end_line: 7,
            end_col: 15,
            data: AstStmtData::Return(Some(Box::new(expr(
                AstExprData::ArrayLit(Vec::new()),
                7,
                11,
            )))),
        };
        let unit = minimal_unit(body);
        let mut registry = SourceRegistry::new();
        let file = registry.add("imported.htu", &"                \n".repeat(30));
        let map = SourceMap::from_regions(
            vec![LineRegion {
                out_start: 1,
                out_end: 10,
                file,
                src_start: 20,
                origin: SpanOrigin::Source,
            }],
            registry,
        );
        let errors = build_module(&unit, &map).unwrap_err();
        assert_eq!(
            (&*errors[0].file, errors[0].line, errors[0].column),
            ("imported.htu", 26, 11)
        );
        let builder = Builder {
            source_map: &map,
            c23: true,
            module: Module::new("main.tuzo"),
            filename: "main.tuzo".into(),
            errors: Vec::new(),
            typedefs: HashMap::new(),
            header_functions: HashMap::new(),
            header_static_functions: HashSet::new(),
            header_globals: HashMap::new(),
            globals: HashMap::new(),
            pending_global_inits: Vec::new(),
            static_local_seq: 0,
            header_struct_tags: HashSet::new(),
            enum_constants: HashMap::new(),
            enums: HashMap::new(),
            structs: HashMap::new(),
            struct_aliases: HashMap::new(),
            struct_ids: HashMap::new(),
            struct_in_progress: Vec::new(),
            current_block: 0,
            current_function_variadic: false,
            current_fixed_params: Vec::new(),
            control_targets: Vec::new(),
            label_blocks: HashMap::new(),
            defined_labels: HashSet::new(),
            goto_origins: HashMap::new(),
            switch_blocks: HashMap::new(),
            objects: None,
            block_counter: 0,
            block_context: None,
            current_method_class: None,
        };
        let unknown = builder.origin(40, 2);
        assert!(unknown.synthetic);
        assert_eq!(unknown.file, "main.tuzo");
        let generated = builder.node_origin(7, 4, 0, 0);
        assert!(generated.synthetic);
        assert_eq!(
            (generated.file.as_str(), generated.line, generated.column),
            ("imported.htu", 26, 4)
        );
    }

    #[test]
    fn rejects_unsupported_expression_with_origin() {
        let body = AstStmt {
            kind: tuzo_ast::AstStmtKind::Return,
            line: 7,
            col: 4,
            end_line: 7,
            end_col: 10,
            data: AstStmtData::Return(Some(Box::new(expr(
                AstExprData::ArrayLit(Vec::new()),
                7,
                11,
            )))),
        };
        let unit = minimal_unit(body);
        let errors = build_module(&unit, &source_map(&unit)).unwrap_err();
        assert_eq!(errors[0].line, 7);
        assert!(errors[0].message.contains("outside the TUIR minimum slice"));
    }

    #[test]
    fn promotes_and_narrows_char_values() {
        let char_ty = AstType::new(TypePrim::Char);
        let body_stmts = vec![
            local_decl(
                "c",
                char_ty.clone(),
                Some(expr(AstExprData::Char(97), 2, 13)),
                2,
            ),
            local_decl(
                "n",
                int_type(),
                Some(var_ref("c", char_ty.clone(), 3, 13)),
                3,
            ),
            local_decl(
                "wide",
                char_ty.clone(),
                Some(expr(AstExprData::Int(300), 4, 16)),
                4,
            ),
            if_stmt(
                expr(
                    AstExprData::Binary {
                        op: 9,
                        left: Box::new(var_ref("c", char_ty.clone(), 5, 9)),
                        right: Box::new(expr(AstExprData::Char(98), 5, 14)),
                    },
                    5,
                    9,
                ),
                return_stmt(expr(AstExprData::Int(1), 5, 20), 5),
                None,
                5,
            ),
            return_stmt(var_ref("n", int_type(), 6, 12), 6),
        ];
        let body = AstStmt {
            kind: tuzo_ast::AstStmtKind::Compound,
            line: 2,
            col: 1,
            end_line: 7,
            end_col: 2,
            data: AstStmtData::Compound(body_stmts),
        };
        let unit = minimal_unit(body);
        let module = build_module(&unit, &source_map(&unit)).unwrap();
        assert!(module.verify().is_ok());
        let dump = module.dump();
        assert!(dump.contains("int.convert"), "{dump}");
        assert!(dump.contains("c_char"), "{dump}");
    }

    #[test]
    fn enum_common_type_follows_c23_range_rules() {
        assert_eq!(enum_constant_type(&[]), Type::CInt);
        assert_eq!(enum_constant_type(&[1, -1]), Type::CInt);
        assert_eq!(enum_constant_type(&[i64::from(i32::MIN)]), Type::CInt);
        assert_eq!(enum_constant_type(&[i64::from(i32::MAX) + 1]), Type::CUInt);
        assert_eq!(enum_constant_type(&[u32::MAX as i64]), Type::CUInt);
        assert_eq!(enum_constant_type(&[i64::from(i32::MIN) - 1]), Type::CLong);
        assert_eq!(enum_constant_type(&[u32::MAX as i64 + 1]), Type::CLong);
    }

    fn minimal_unit(body: AstStmt) -> tuzo_ast::AstUnit {
        tuzo_ast::AstUnit {
            decls: vec![AstDecl {
                kind: tuzo_ast::AstDeclKind::Function,
                name: Some("f".into()),
                line: 1,
                col: 1,
                end_line: 1,
                end_col: 1,
                attributes: Vec::new(),
                std_attributes: Vec::new(),
                data: AstDeclData::Function {
                    func_sym: None,
                    return_type: Some(Box::new(int_type())),
                    params: None,
                    body: Some(Box::new(body)),
                    has_variadic: false,
                    is_static: false,
                    name_line: 1,
                    name_col: 1,
                    throws: None,
                    async_marker: false,
                },
            }],
            filename: "test.tuzo".into(),
            namespaces: Vec::new(),
            usings: Vec::new(),
        }
    }
}
