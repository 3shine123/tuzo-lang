use std::collections::{HashMap, HashSet};

use ast::{
    AstDecl, AstDeclData, AstDesignator, AstExpr, AstExprData, AstExprKind, AstPattern, AstStmt,
    AstStmtData, AstType, AutoConv,
};
use cst::{
    source_map::SourceMap, CstAttributeGroup, CstAttributeToken, CstParam, CstType, TagKind,
    TypePrim,
};
use tuir::{
    Block, ExternGlobal, FloatBinOp, FloatCmpOp, Function, FunctionType, Global, GlobalData,
    GlobalItem, GlobalSymbol, Instruction, IntBinOp, IntCmpOp, IntUnOp, Linkage, Module, Operand,
    ResultOwnership, SourceOrigin, StructField, Terminator, Type, Value, ValueKind,
};

mod generics;
pub use generics::specialize_translation_units;
mod globals;
mod objects;
use globals::{ConstantScope, ConstantValue, GlobalEntry, PendingGlobalInit};
pub use objects::ObjectOptions;
use objects::PropertyAssignmentUse;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildError {
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub message: String,
    pub chinese_message: Option<String>,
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
    unit: &ast::AstUnit,
    source_map: &SourceMap,
) -> Result<Module, Vec<BuildError>> {
    build_module_with_objects(unit, source_map, &ObjectOptions::default())
}

pub fn build_module_with_objects(
    unit: &ast::AstUnit,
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
    unit: &ast::AstUnit,
    source_map: &SourceMap,
    options: &ObjectOptions,
    header: Option<&ast::AstUnit>,
) -> Result<Module, Vec<BuildError>> {
    build_module_with_headers_and_macros(unit, source_map, options, header, &[])
}

/// `macros` are the object-like macros the parsed C headers themselves define
/// (`stdout` → `__stdoutp`, `errno` → `(*__error())`). The Tuzo AST never
/// contains C-macro expansion, so an identifier whose origin is such a macro
/// only becomes meaningful once the macro table is handed to the builder.
pub fn build_module_with_headers_and_macros(
    unit: &ast::AstUnit,
    source_map: &SourceMap,
    options: &ObjectOptions,
    header: Option<&ast::AstUnit>,
    macros: &[(String, String)],
) -> Result<Module, Vec<BuildError>> {
    build_module_with_headers_macros_and_dialect(unit, source_map, options, header, macros, true)
}

pub fn build_module_with_headers_macros_and_dialect(
    unit: &ast::AstUnit,
    source_map: &SourceMap,
    options: &ObjectOptions,
    header: Option<&ast::AstUnit>,
    macros: &[(String, String)],
    c23: bool,
) -> Result<Module, Vec<BuildError>> {
    build_module_with_header_map(unit, source_map, None, options, header, macros, c23)
}

/// Same as [`build_module_with_headers_macros_and_dialect`], plus the line map
/// of the header buffer `header` was parsed from. Header declaration positions
/// are buffer-relative, so a compiled header `static` body (C5b) resolves its
/// origins and diagnostics through this map instead of the main source map.
pub fn build_module_with_header_map(
    unit: &ast::AstUnit,
    source_map: &SourceMap,
    header_source_map: Option<&SourceMap>,
    options: &ObjectOptions,
    header: Option<&ast::AstUnit>,
    macros: &[(String, String)],
    c23: bool,
) -> Result<Module, Vec<BuildError>> {
    build_module_and_header_report(
        unit,
        source_map,
        header_source_map,
        options,
        header,
        macros,
        c23,
        None,
    )
}

pub struct HeaderEntry {
    pub name: String,
    pub kind: &'static str,
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub status: &'static str,
    pub reason: Option<String>,
}

#[allow(clippy::too_many_arguments)]
pub fn build_module_and_header_report(
    unit: &ast::AstUnit,
    source_map: &SourceMap,
    header_source_map: Option<&SourceMap>,
    options: &ObjectOptions,
    header: Option<&ast::AstUnit>,
    macros: &[(String, String)],
    c23: bool,
    report: Option<&mut Vec<HeaderEntry>>,
) -> Result<Module, Vec<BuildError>> {
    let specialized = generics::specialize(unit, options, source_map)?;
    let (unit, options) = specialized
        .as_ref()
        .map_or((unit, options), |(unit, options)| (unit, options));
    build_specialized_module_and_header_report(
        unit,
        source_map,
        header_source_map,
        options,
        header,
        macros,
        c23,
        report,
    )
    .map(|(module, _)| module)
}

/// A native bridge signature, paired with its generated function by link name.
pub struct BridgeMethod {
    pub name: String,
    pub class: String,
    pub is_class: bool,
    pub result: Option<AstType>,
    pub params: Vec<(AstType, Option<String>)>,
}

#[derive(Default)]
pub struct BridgeSurface {
    pub classes: Vec<String>,
    pub metadata: Vec<String>,
    pub methods: Vec<BridgeMethod>,
}

/// Lower a TU after specialization has been resolved across the link's inputs.
#[allow(clippy::too_many_arguments)]
pub fn build_specialized_module_and_header_report(
    unit: &ast::AstUnit,
    source_map: &SourceMap,
    header_source_map: Option<&SourceMap>,
    options: &ObjectOptions,
    header: Option<&ast::AstUnit>,
    macros: &[(String, String)],
    c23: bool,
    report: Option<&mut Vec<HeaderEntry>>,
) -> Result<(Module, Vec<String>), Vec<BuildError>> {
    build_specialized_module_with_bridge(
        unit,
        source_map,
        header_source_map,
        options,
        header,
        macros,
        c23,
        report,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_specialized_module_with_bridge(
    unit: &ast::AstUnit,
    source_map: &SourceMap,
    header_source_map: Option<&SourceMap>,
    options: &ObjectOptions,
    header: Option<&ast::AstUnit>,
    macros: &[(String, String)],
    c23: bool,
    report: Option<&mut Vec<HeaderEntry>>,
    bridge: Option<&mut BridgeSurface>,
) -> Result<(Module, Vec<String>), Vec<BuildError>> {
    // Clang ParseObjc.cpp, ParseObjCAtImplementationDeclaration: C type declarations enter file scope.
    let type_declarations = || {
        unit.decls.iter().flat_map(|decl| {
            let members = match &decl.data {
                AstDeclData::Class { impl_vars, .. } if !options.emit_c => impl_vars.as_slice(),
                _ => &[],
            };
            std::iter::once(decl).chain(members)
        })
    };
    let mut pack = false;
    let mut pack_stack = Vec::new();
    let mut decls = Vec::new();
    for decl in type_declarations() {
        if !options.emit_c {
            let unsupported = match &decl.data {
                AstDeclData::RawLine(text) => {
                    if let Some(pragma) = pragma_body(text).filter(|body| is_pack_pragma(body)) {
                        // Clang SemaAttr.cpp, ActOnPragmaPack and AddAlignmentAttributesForRecord: snapshot pack state at each definition.
                        let compact: String = pragma
                            .chars()
                            .filter(|c| !c.is_ascii_whitespace())
                            .collect();
                        match compact.as_str() {
                            "pack(1)" => pack = true,
                            "pack()" | "pack(0)" => pack = false,
                            "pack(push)" => pack_stack.push(pack),
                            "pack(push,1)" => {
                                pack_stack.push(pack);
                                pack = true;
                            }
                            "pack(pop)" => pack = pack_stack.pop().unwrap_or(pack),
                            _ => return Err(vec![pragma_pack_error(unit, source_map, decl)]),
                        }
                    }
                    false
                }
                AstDeclData::Aggregate { .. } | AstDeclData::Enum { .. } => false,
                AstDeclData::Typedef { aliased_type, .. } => {
                    aliased_type.as_deref().is_some_and(has_inline_record)
                }
                AstDeclData::Variable { var_type, .. } => {
                    var_type.as_deref().is_some_and(has_inline_record)
                }
                _ => true,
            };
            if pack && unsupported {
                return Err(vec![pragma_pack_error(unit, source_map, decl)]);
            }
        }
        decls.push((decl, pack));
    }
    let (structs, struct_aliases) = collect_structs(decls);
    let mut builder = Builder {
        qualified_function_symbols: HashMap::new(),
        typed_function_tails: HashMap::new(),
        module: Module::new(&unit.filename),
        filename: unit.filename.clone(),
        source_map,
        header_source_map,
        c23,
        errors: Vec::new(),
        typedefs: unit
            .usings
            .iter()
            .filter_map(|using| {
                let alias = using.alias.as_ref()?;
                let target = using.resolved_type.as_deref()?;
                Some((alias.clone(), target.clone()))
            })
            .collect(),
        capability_typedefs: HashMap::new(),
        header_functions: HashMap::new(),
        header_static_functions: HashSet::new(),
        header_static_decl_sites: HashMap::new(),
        header_static_definitions: HashMap::new(),
        header_static_conflicts: HashSet::new(),
        header_static_stack: Vec::new(),
        header_globals: HashMap::new(),
        header_struct_tags: HashSet::new(),
        enum_constants: collect_enum_constants(&unit.decls),
        local_enum_scopes: Vec::new(),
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
        goto_cleanup_edges: Vec::new(),
        label_cleanup_states: HashMap::new(),
        statement_expression_path: Vec::new(),
        switch_labels: Vec::new(),
        objects: None,
        sel_globals: HashMap::new(),
        block_counter: 0,
        block_context: None,
        current_method_class: None,
        globals: HashMap::new(),
        pending_global_inits: Vec::new(),
        local_constants: HashMap::new(),
        volatile_locals: HashSet::new(),
        volatile_bitfields: HashMap::new(),
        volatile_bitfield_results: HashMap::new(),
        volatile_pointee_slots: HashSet::new(),
        variable_arrays: HashMap::new(),
        variable_rows: HashMap::new(),
        local_constexpr_aggregates: HashMap::new(),
        static_local_seq: 0,
        static_initializer_locals: HashMap::new(),
        local_arc: options.local_arc,
        data_model: options.data_model.unwrap_or_else(tuir::DataModel::host),
        noarc_region: false,
        emit_c: options.emit_c,
        freestanding: options.freestanding,
        checked_eh: options.checked_eh,
        uses_checked_eh_runtime: options.uses_checked_eh_runtime,
        scope_cleanups: Vec::new(),
        outcome_owners: HashMap::new(),
        task_cleanup_target: None,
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

    let unit_function_decls: Vec<_> = unit
        .decls
        .iter()
        .flat_map(|decl| {
            match &decl.data {
                AstDeclData::Function { .. } => std::slice::from_ref(decl),
                // Clang ParseObjc.cpp ParseObjCAtImplementationDeclaration parses these as external declarations.
                AstDeclData::Class { impl_vars, .. } if !options.emit_c => impl_vars.as_slice(),
                _ => &[],
            }
        })
        .filter(|decl| matches!(decl.data, AstDeclData::Function { .. }))
        .collect();

    // File-scope function declarations merge by name at TU scope (C 6.2.2),
    // independently of whether a body is ever reached. The first declaration
    // fixes the linkage, and at most one of them may define the function.
    let mut unit_functions: HashMap<String, UnitFunctionDecl> = HashMap::new();
    for &decl in &unit_function_decls {
        let AstDeclData::Function {
            is_static, body, ..
        } = &decl.data
        else {
            continue;
        };
        let Some(name) = &decl.name else { continue };
        match unit_functions.get_mut(name) {
            None => {
                unit_functions.insert(
                    name.clone(),
                    UnitFunctionDecl {
                        first_line: decl.line,
                        first_col: decl.col,
                        first_static: *is_static,
                        definition: body.as_ref().map(|_| (decl.line, decl.col)),
                    },
                );
            }
            Some(entry) => {
                if entry.first_static != *is_static {
                    let declared_at = builder.site_label(entry.first_line, entry.first_col, false);
                    builder.error(
                        decl.line,
                        decl.col,
                        format!(
                            "`{name}` is declared with {} linkage here but with {} linkage at {declared_at} (C linkage conflict)",
                            linkage_name(*is_static),
                            linkage_name(entry.first_static)
                        ),
                    );
                }
                if body.is_some() && entry.definition.is_none() {
                    entry.definition = Some((decl.line, decl.col));
                }
            }
        }
    }

    for decl in type_declarations() {
        if let AstDeclData::Typedef {
            aliased_type: Some(ty),
            ..
        } = &decl.data
        {
            if let Some(name) = &decl.name {
                // Main-unit capability typedefs reject eagerly (C5a): the
                // author's declaration must be modelable even if unused. A
                // typedef inlined from an `#import`ed `.htu` is a header
                // declaration and stays importable until referenced.
                if let Some(capability) =
                    typedef_capability(ty, &decl.attributes, &decl.std_attributes)
                {
                    let eager = builder.is_main_unit_line(decl.line);
                    if eager {
                        builder.error(
                            decl.line,
                            decl.col,
                            format!(
                                "typedef `{name}` requires `{capability}`, which is outside the TUIR C5 capability fence"
                            ),
                        );
                    }
                    let declared_at = builder.site_label(decl.line, decl.col, false);
                    builder.capability_typedefs.insert(
                        name.clone(),
                        CapabilityDecl {
                            capability,
                            declared_at,
                            eager,
                        },
                    );
                }
                builder.typedefs.insert(name.clone(), (**ty).clone());
            }
        }
    }
    let mut external_header_definitions = Vec::new();
    if let Some(header) = header {
        let mut iso_external = HashSet::new();
        let mut gnu_external = HashSet::new();
        let mut gnu_inline = HashSet::new();
        for decl in header
            .decls
            .iter()
            .chain(unit_function_decls.iter().copied())
        {
            let AstDeclData::Function {
                is_static: false,
                is_inline,
                is_extern,
                ..
            } = &decl.data
            else {
                continue;
            };
            let Some(name) = decl.name.as_deref() else {
                continue;
            };
            // Clang clang/lib/AST/Decl.cpp, isInlineDefinitionExternallyVisible: file-scope redeclarations affect emission.
            if !is_inline || *is_extern {
                iso_external.insert(name);
            }
            if *is_inline && !is_extern {
                gnu_external.insert(name);
            }
            if decl
                .attributes
                .iter()
                .any(|attr| attribute_name(attr) == "gnu_inline")
            {
                gnu_inline.insert(name);
            }
        }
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
        let (header_structs, header_struct_aliases) =
            collect_structs(header.decls.iter().map(|decl| (decl, false)));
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
                        // Header capability typedefs stay importable; the use
                        // site reports them (C5a lazy rule).
                        let declared_at = builder.site_label(decl.line, decl.col, true);
                        let capability =
                            typedef_capability(ty, &decl.attributes, &decl.std_attributes);
                        if let Some(capability) = capability {
                            builder.capability_typedefs.entry(name.clone()).or_insert(
                                CapabilityDecl {
                                    capability,
                                    declared_at,
                                    eager: false,
                                },
                            );
                        }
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
                    is_inline,
                    ..
                } => {
                    let Some(name) = &decl.name else {
                        continue;
                    };
                    // `static` functions are TU-local: the header text is
                    // included, so a reference compiles the body as a TUIR
                    // internal definition (C5b). They must never become
                    // external symbols.
                    if *is_static {
                        builder.header_static_functions.insert(name.clone());
                        builder
                            .header_static_decl_sites
                            .entry(name.clone())
                            .or_insert((decl.line, decl.col));
                        if body.is_some() {
                            let fingerprint = header_signature_fingerprint(
                                return_type.as_deref(),
                                params.as_deref(),
                                *has_variadic,
                            );
                            let previous =
                                builder.header_static_definitions.get(name).map(|first| {
                                    (first.decl.line, first.decl.col, first.fingerprint.clone())
                                });
                            match previous {
                                None => {
                                    builder.header_static_definitions.insert(
                                        name.clone(),
                                        HeaderStaticDefinition {
                                            decl: decl.clone(),
                                            fingerprint,
                                        },
                                    );
                                }
                                Some((first_line, first_col, first_fingerprint)) => {
                                    // A second definition is a C redefinition
                                    // even when the signatures match, and the
                                    // check is about the file scope, not about
                                    // whether anything references the function.
                                    let first_place =
                                        builder.site_label(first_line, first_col, true);
                                    let second_place =
                                        builder.site_label(decl.line, decl.col, true);
                                    let message = if first_fingerprint == fingerprint {
                                        format!(
                                            "static function `{name}` is redefined at \
                                             {first_place} and {second_place} (C redefinition)"
                                        )
                                    } else {
                                        format!(
                                            "static function `{name}` is defined differently at \
                                             {first_place} and {second_place} (C redefinition)"
                                        )
                                    };
                                    builder.header_static_conflicts.insert(name.clone());
                                    let (file, line, column) =
                                        builder.site_parts(decl.line, decl.col, true);
                                    builder.errors.push(BuildError {
                                        file,
                                        line,
                                        column,
                                        message,
                                        chinese_message: None,
                                    });
                                }
                            }
                        }
                        continue;
                    }
                    let mut attributes: Vec<String> = decl.attributes.clone();
                    attributes.extend(header_std_attribute_names(&decl.std_attributes));
                    let always_inline = attributes
                        .iter()
                        .any(|attr| attribute_name(attr) == "always_inline");
                    if body.is_some() {
                        if *is_inline {
                            let emits_definition = if gnu_inline.contains(name.as_str()) {
                                gnu_external.contains(name.as_str())
                            } else {
                                iso_external.contains(name.as_str())
                            };
                            if emits_definition {
                                let mut definition = decl.clone();
                                definition
                                    .attributes
                                    .retain(|attr| attribute_name(attr) != "gnu_inline");
                                external_header_definitions.push(definition);
                            }
                        } else if !always_inline {
                            continue;
                        }
                    }
                    attributes.retain(|attr| attribute_name(attr) != "gnu_inline");
                    let inline_definition = body.is_some() && always_inline;
                    let entry = builder
                        .header_functions
                        .entry(name.clone())
                        .or_insert_with(|| HeaderFunction {
                            return_type: return_type.as_deref().cloned(),
                            params: collect_header_params(params.as_deref()),
                            variadic: *has_variadic,
                            attributes,
                            inline_definition: None,
                        });
                    if inline_definition {
                        entry.inline_definition = Some(decl.clone());
                    }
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
        let entry = macro_header_global(name, body, &builder.typedefs);
        builder.header_globals.entry(name.clone()).or_insert(entry);
    }

    // A header `static` declaration carries internal linkage into this TU even
    // though it arrives in its own AST, so the main unit's declarations of the
    // same name must agree (C 6.2.2). Merging happens at file scope: it holds
    // whether or not any code ever references the function.
    let mut merged_conflicts: Vec<(usize, usize, String)> = Vec::new();
    for (name, (site_line, site_col)) in &builder.header_static_decl_sites {
        let Some(main) = unit_functions.get(name) else {
            continue;
        };
        let header_site = builder.site_label(*site_line, *site_col, true);
        if !main.first_static {
            merged_conflicts.push((
                main.first_line,
                main.first_col,
                format!(
                    "non-static declaration of `{name}` here follows the header's `static` \
                     declaration at {header_site} (C linkage conflict)"
                ),
            ));
        } else if let (Some((line, col)), true) = (
            main.definition,
            builder.header_static_definitions.contains_key(name),
        ) {
            merged_conflicts.push((
                line,
                col,
                format!(
                    "static function `{name}` is redefined here; the header defines it at \
                     {header_site} (C redefinition)"
                ),
            ));
        }
    }
    for (line, col, message) in merged_conflicts {
        builder.error(line, col, message);
    }

    // Main-unit aggregates reject capability fields eagerly, used or not
    // (C5a): an author's declaration must be modelable, while header ones
    // stay importable until referenced.
    for decl in &unit.decls {
        if !builder.is_main_unit_line(decl.line) {
            continue;
        }
        let fields: &[AstDecl] = match &decl.data {
            AstDeclData::Aggregate {
                fields, is_forward, ..
            } => {
                if *is_forward {
                    continue;
                }
                fields
            }
            AstDeclData::Typedef { struct_fields, .. } => struct_fields,
            _ => continue,
        };
        for field in fields {
            let Some(capability) = eager_field_capability(field, &builder.capability_typedefs)
            else {
                continue;
            };
            let field_name = field.name.as_deref().unwrap_or("<anonymous>");
            builder.error(
                field.line,
                field.col,
                format!(
                    "field `{field_name}` requires `{capability}`, which is outside the TUIR C5 capability fence"
                ),
            );
        }
    }

    if let (Some(header), Some(report)) = (header, report) {
        builder.collect_header_report(header, report);
    }
    builder.prepare_objects(unit, options);
    for &decl in &unit_function_decls {
        if builder.emit_c || !matches!(decl.data, AstDeclData::Function { .. }) {
            continue;
        }
        let Some(name) = decl.name.as_ref() else {
            continue;
        };
        let symbol = decl
            .attributes
            .iter()
            .find_map(|attribute| attribute.strip_prefix("__tuzo_value_link_name="))
            .map(str::to_owned)
            .or_else(|| {
                name.contains("::").then(|| {
                    ast::free_function_link_name(
                        name,
                        decl.attributes.iter().any(|attr| attr == "__tuzo_extern_c"),
                    )
                })
            });
        if let Some(symbol) = symbol {
            builder
                .qualified_function_symbols
                .insert(name.clone(), symbol);
        }
    }
    let constructor_definitions: HashMap<_, _> = unit_function_decls
        .iter()
        .enumerate()
        .filter_map(|(index, decl)| match &decl.data {
            AstDeclData::Function {
                body: Some(_),
                is_inline: false,
                ..
            } => decl.name.as_deref().map(|name| (name, index)),
            _ => None,
        })
        .collect();
    for has_body in [true, false] {
        if has_body {
            for decl in &external_header_definitions {
                builder
                    .with_header_definition(decl, |builder| builder.declare_function(decl, None));
            }
        }
        for (index, &decl) in unit_function_decls.iter().enumerate() {
            if let AstDeclData::Function { body, .. } = &decl.data {
                if body.is_some() == has_body {
                    let constructor_definition_order = decl
                        .name
                        .as_deref()
                        .and_then(|name| constructor_definitions.get(name))
                        .map(|definition| index.cmp(definition));
                    builder.declare_function(decl, constructor_definition_order);
                }
            }
        }
    }
    if builder.local_arc && !builder.emit_c && !builder.freestanding {
        for &decl in &unit_function_decls {
            let AstDeclData::Function {
                body: Some(body),
                is_static: true,
                async_marker: false,
                name_line,
                ..
            } = &decl.data
            else {
                continue;
            };
            if *name_line == 0
                || decl.attributes.iter().any(|attr| {
                    matches!(attr.as_str(), "__tuzo_export" | "__tuzo_extern_c")
                        || attr.starts_with("__tuzo_value_method=")
                })
            {
                continue;
            }
            let Some(id) = decl.name.as_deref().and_then(|name| builder.function_index(name)) else {
                continue;
            };
            if builder.module.functions[id].signature.result_ownership == ResultOwnership::Unspecified
                && builder.is_object_pointer(builder.module.functions[id].signature.result)
                && function_returns_owned_object(body)
            {
                builder.module.functions[id].signature.result_ownership = ResultOwnership::Retained;
            }
        }
    }
    builder.register_file_globals(&unit.decls);
    for function in &builder.module.functions {
        let supported = |ty: &Type| {
            matches!(
                ty,
                Type::I32
                    | Type::Bool
                    | Type::Nullptr
                    | Type::Pointer(_)
                    | Type::Function(_)
                    | Type::Block(_)
                    | Type::Complex(_)
                    | Type::Struct { .. }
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
                    Type::I32
                        | Type::Bool
                        | Type::Void
                        | Type::Nullptr
                        | Type::Pointer(_)
                        | Type::Function(_)
                        | Type::Complex(_)
                        | Type::Struct { .. }
                ) || builder.module.types[function.signature.result].is_c_integer()
                    || builder.module.types[function.signature.result].is_float()))
        {
            let origin = function.origin.as_ref().unwrap();
            builder.errors.push(BuildError { file: origin.file.clone(), line: origin.line as usize, column: origin.column as usize, message: "unsupported external C declaration (requires scalar/pointer/block parameters, scalar/void/pointer result)".into(), chinese_message: None });
        }
    }
    if !builder.errors.is_empty() {
        return Err(builder.errors);
    }
    builder.apply_global_initializers();
    for decl in &unit.decls {
        if let AstDeclData::StaticAssert { condition, .. } = &decl.data {
            builder.check_static_assert(condition, None);
        }
    }
    if !builder.errors.is_empty() {
        return Err(builder.errors);
    }
    for decl in unit_function_decls {
        if matches!(decl.data, AstDeclData::Function { body: Some(_), .. }) {
            builder.build_function(decl);
        }
    }
    for decl in &external_header_definitions {
        builder.with_header_definition(decl, |builder| builder.build_function(decl));
    }
    builder.build_method_bodies(unit);
    if let Some(bridge) = bridge {
        if builder.errors.is_empty() {
            builder.emit_bridge(bridge);
        }
    }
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
                    chinese_message: None,
                })
                .collect::<Vec<_>>()
        })?;
        let slots = builder
            .objects
            .take()
            .map_or_else(Vec::new, |model| model.slots);
        Ok((builder.module, slots))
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
        // Clang CGBlocks.cpp (computeBlockInfo) lays out a by-value capture using its declared type.
        Type::Pointer(_)
        | Type::Function(_)
        | Type::CLong
        | Type::CULong
        | Type::CLongLong
        | Type::CULongLong
        | Type::CDouble
        | Type::CLongDouble => Some((8, 8)),
        _ => None,
    }
}

/// `(rank, width in bits, unsigned)` for native LP64 C integers.
/// Standard types outrank bit-precise types of the same width.
fn integer_shape(ty: &Type, model: tuir::DataModel) -> Option<(u8, u32, bool)> {
    Some(match ty {
        // Clang Driver/ToolChains/Clang.cpp:isSignedCharDefault uses unsigned char on non-Darwin AArch64.
        Type::CChar => (8 * 3 + 1, 8, model.aapcs64),
        Type::CSChar => (8 * 3 + 1, 8, false),
        Type::CUChar => (8 * 3 + 1, 8, true),
        Type::CShort => (16 * 3 + 1, 16, false),
        Type::CUShort => (16 * 3 + 1, 16, true),
        Type::CInt => (32 * 3 + 1, 32, false),
        Type::CUInt => (32 * 3 + 1, 32, true),
        Type::CLong => (64 * 3 + 1, 64, false),
        Type::CULong => (64 * 3 + 1, 64, true),
        Type::CLongLong => (64 * 3 + 2, 64, false),
        Type::CULongLong => (64 * 3 + 2, 64, true),
        Type::BitInt { bits, unsigned } => (*bits as u8 * 3, *bits, *unsigned),
        _ => return None,
    })
}

/// A `case` constant converted to the promoted switch control type, as the
/// wrapped bit pattern used for duplicate detection (C 6.8.4.2p3).
fn case_key(control: &Type, value: i128, model: tuir::DataModel) -> u128 {
    let bits = integer_shape(control, model).map_or(64, |(_, bits, _)| bits);
    (value as u128) & (u128::MAX >> (128 - bits))
}

/// The same converted constant printed for `int.const`; a negative value on an
/// unsigned control type prints its wrapped magnitude.
fn case_text(control: &Type, value: i128, model: tuir::DataModel) -> String {
    let key = case_key(control, value, model);
    if control.is_unsigned_integer_kind() {
        key.to_string()
    } else {
        let bits = integer_shape(control, model).map_or(64, |(_, bits, _)| bits);
        if bits == 128 {
            (key as i128).to_string()
        } else {
            (((key as i128) << (128 - bits)) >> (128 - bits)).to_string()
        }
    }
}

/// `value` converted to integer type `ty` exactly as a C cast does (modulo
/// 2^bits, then read back in the target's signedness), printed for
/// `int.const`. `None` for non-integer types.
fn integer_constant_text(ty: &Type, value: i128, model: tuir::DataModel) -> Option<String> {
    let (_, bits, unsigned) = integer_shape(ty, model)?;
    let mask = if bits == 128 {
        u128::MAX
    } else {
        (1u128 << bits) - 1
    };
    let pattern = (value as u128) & mask;
    if unsigned {
        return Some(pattern.to_string());
    }
    let signed = ((pattern << (128 - bits)) as i128) >> (128 - bits);
    Some(signed.to_string())
}

struct Builder<'a> {
    source_map: &'a SourceMap,
    /// Line map of the header buffer `header_ast` came from. Header bodies
    /// compiled on reference (C5b) carry buffer-relative positions, so their
    /// origins and diagnostics resolve through this map while one is being
    /// lowered.
    header_source_map: Option<&'a SourceMap>,
    c23: bool,
    module: Module,
    qualified_function_symbols: HashMap<String, String>,
    typed_function_tails: HashMap<String, (usize, usize)>,
    filename: String,
    errors: Vec<BuildError>,
    typedefs: HashMap<String, AstType>,
    /// Typedefs whose declaration requires a representation capability the
    /// TUIR C5 slice does not model (vector types, `mode`, `aligned`,
    /// `_Complex`/`_Atomic`/`_BitInt` aliases). Main-unit declarations are
    /// rejected while registering; header declarations reject on first use.
    capability_typedefs: HashMap<String, CapabilityDecl>,
    /// Prototypes parsed from the included C headers. Nothing is emitted until
    /// a call references the name, then the exact header signature becomes the
    /// TUIR declaration (C2).
    header_functions: HashMap<String, HeaderFunction>,
    /// `static` functions the included headers declare or define. A reference
    /// lowers the definition into a TUIR `internal` function on first use
    /// (C5b); a prototype without a body is a named error then. Unreferenced
    /// bodies are never compiled or diagnosed.
    header_static_functions: HashSet<String>,
    /// First declaration site of each header `static` function, definition or
    /// prototype. File-scope merging (C 6.2.2) uses it against the main unit.
    header_static_decl_sites: HashMap<String, (usize, usize)>,
    /// Header `static`/`static inline` definitions by name (C5b). The first
    /// definition wins; any second definition is a C redefinition even when
    /// the signatures match.
    header_static_definitions: HashMap<String, HeaderStaticDefinition>,
    /// Names whose header definitions conflict. The error is recorded when the
    /// headers are merged, so this only suppresses a second report at a use.
    header_static_conflicts: HashSet<String>,
    /// Bodies currently being lowered, innermost last. A diagnostic raised
    /// inside a body also names the reference that reached it (C5b).
    header_static_stack: Vec<HeaderStaticContext>,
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
    local_enum_scopes: Vec<LocalEnumScope>,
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
    goto_cleanup_edges: Vec<GotoCleanupEdge>,
    label_cleanup_states: HashMap<String, LabelState>,
    statement_expression_path: Vec<usize>,
    /// Block of every `case`/`default` node of the switch being built, keyed by
    /// the node address so nested statements map back to their label block.
    switch_labels: Vec<Vec<SwitchLabel>>,
    objects: Option<objects::ObjectModel>,
    sel_globals: HashMap<String, usize>,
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
    local_constants: HashMap<tuir::ValueId, ConstantValue>,
    data_model: tuir::DataModel,
    volatile_locals: HashSet<tuir::ValueId>,
    volatile_bitfields: HashMap<tuir::ValueId, (usize, u32)>,
    volatile_bitfield_results: HashMap<tuir::ValueId, (usize, u32, bool)>,
    volatile_pointee_slots: HashSet<tuir::ValueId>,
    variable_arrays: HashMap<tuir::ValueId, VariableArrayObject>,
    variable_rows: HashMap<usize, (usize, Operand)>,
    local_constexpr_aggregates: HashMap<tuir::ValueId, tuir::GlobalItem>,
    /// Per-function counter in the `__tuzo.static.<fn>.<seq>.<name>` symbol
    /// of a `static` local.
    static_local_seq: usize,
    static_initializer_locals: HashMap<String, Option<usize>>,
    local_arc: bool,
    noarc_region: bool,
    emit_c: bool,
    freestanding: bool,
    checked_eh: bool,
    uses_checked_eh_runtime: bool,
    scope_cleanups: Vec<ScopeCleanup>,
    outcome_owners: HashMap<tuir::ValueId, Operand>,
    task_cleanup_target: Option<(usize, usize, usize)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CallResultUse {
    Value,
    Discard,
    ConsumeOwned,
}

/// One consumed C variadic argument of a lowered `NPPrintf`/`NPPrintln`/
/// `NPScanf` literal format, in source order.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NpIoArg {
    /// Passed through with default vararg promotion.
    Plain,
    /// Object pointer: `arg ? [[arg description] UTF8String] : "(null)"`.
    Object,
    /// `_Bool` printed through `%?` as `arg ? "true" : "false"`.
    BoolText,
    /// C23 `%b`/`%B`: `tuzo_np_bin(value, width, precision, flags, upper)`.
    /// A dynamic width/precision consumes the stars' arguments first.
    Binary {
        upper: bool,
        width: Option<i32>,
        precision: Option<i32>,
        flags: i32,
        narrow: BinNarrow,
    },
}

/// printf length modifier of a `%b`/`%B` argument: the value is narrowed to
/// the conversion's unsigned type, then widened to `unsigned long long`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BinNarrow {
    Int,
    Char,
    Short,
    Long,
    Size,
    PtrDiff,
    Wide,
}

/// A literal I/O format rewritten at compile time. `slots` counts the C
/// variadic arguments the rewritten conversions consume (a `Binary` step may
/// cover a dynamic width, dynamic precision and value).
struct NpIoPlan {
    format: Vec<u8>,
    steps: Vec<NpIoArg>,
    slots: usize,
}

fn function_returns_owned_object(stmt: &AstStmt) -> bool {
    let AstStmtData::Compound(statements) = &stmt.data else {
        return false;
    };
    let [statement] = statements.as_slice() else {
        return false;
    };
    let AstStmtData::Return(Some(value)) = &statement.data else {
        return false;
    };
    let value = without_parens(value);
    matches!(value.data, AstExprData::MsgSend { .. })
        && ownership::ownership_for_expr(value) == ownership::Ownership::Retained
}

fn result_ownership_attribute(spelling: &str) -> Option<ResultOwnership> {
    match spelling.trim().trim_matches('_') {
        "np_returns_retained" => Some(ResultOwnership::Retained),
        "np_returns_not_retained" => Some(ResultOwnership::NotRetained),
        _ => None,
    }
}

struct VariableArrayObject {
    ty: usize,
    storage_element: usize,
    storage_count: Operand,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ArrayBounds {
    Local,
    Alignment,
    Sizeof,
}

fn without_parens(mut expr: &AstExpr) -> &AstExpr {
    while let AstExprData::Paren(inner) = &expr.data {
        expr = inner;
    }
    expr
}

fn property_assignment(expr: &AstExpr) -> Option<(&AstExpr, &AstExpr, &AstExpr)> {
    let expr = without_parens(expr);
    let AstExprData::Assign { target, value } = &expr.data else {
        return None;
    };
    let target = without_parens(target);
    matches!(target.data, AstExprData::PropRef { prop: Some(_), .. })
        .then_some((expr, target, value))
}

fn is_retained_message(expr: &AstExpr) -> bool {
    let expr = without_parens(expr);
    if !matches!(expr.data, AstExprData::MsgSend { .. }) {
        return false;
    }
    let mut message;
    let expr = if expr.kind == AstExprKind::MsgSend {
        expr
    } else {
        message = expr.clone();
        message.kind = AstExprKind::MsgSend;
        &message
    };
    ownership::ownership_for_expr(expr) == ownership::Ownership::Retained
}

struct ScopeCleanup {
    function: usize,
    action: CleanupAction,
}

#[derive(Clone, PartialEq)]
enum CleanupAction {
    ArcSlot(Operand),
    WeakSlot {
        storage: Operand,
        unregister: usize,
        slot: Operand,
    },
    WeakCapture {
        unregister: usize,
        slot: Operand,
    },
    BlockByref {
        dispose: usize,
        cell: Operand,
        managed: bool,
        weak: bool,
    },
    StackRestore(Operand),
    VariableRow(usize),
    VariableRowAliasPointer {
        line: usize,
        col: usize,
    },
    LocalTypedef {
        name: String,
        ty: usize,
        array: bool,
        variable: bool,
    },
    Pool {
        pop: usize,
        token: Operand,
    },
    Monitor {
        unlock: usize,
        token: Operand,
    },
}

impl CleanupAction {
    fn instruction(&self, transfer: Option<&Operand>, origin: SourceOrigin) -> Option<Instruction> {
        Some(match self {
            Self::ArcSlot(address) => Instruction::ArcSlot {
                op: if transfer == Some(address) {
                    tuir::ArcSlotOp::Transfer
                } else {
                    tuir::ArcSlotOp::Drop
                },
                address: address.clone(),
                origin: Some(origin),
            },
            Self::WeakSlot {
                unregister, slot, ..
            }
            | Self::WeakCapture { unregister, slot } => Instruction::Call {
                result: None,
                function: *unregister,
                args: vec![slot.clone()],
                origin: Some(origin),
            },
            Self::BlockByref {
                dispose,
                cell,
                managed,
                ..
            } => Instruction::Call {
                result: None,
                function: *dispose,
                args: if *managed {
                    vec![cell.clone()]
                } else {
                    vec![cell.clone(), Operand::I32(8)]
                },
                origin: Some(origin),
            },
            Self::StackRestore(token) => Instruction::StackRestore {
                token: token.clone(),
                origin: Some(origin),
            },
            Self::VariableRow(_)
            | Self::VariableRowAliasPointer { .. }
            | Self::LocalTypedef { .. } => return None,
            Self::Pool { pop, token } | Self::Monitor { unlock: pop, token } => Instruction::Call {
                result: None,
                function: *pop,
                args: vec![token.clone()],
                origin: Some(origin),
            },
        })
    }
}

struct LabelState {
    active: Vec<CleanupAction>,
    statement_expression_path: Vec<usize>,
}

struct GotoCleanupEdge {
    source: usize,
    target: String,
    active: Vec<CleanupAction>,
    statement_expression_path: Vec<usize>,
    line: usize,
    col: usize,
}

/// State active only while lowering a block literal's invoke thunk. Free
/// variables are resolved against the enclosing scope's snapshot and recorded
/// in first-use order; each use reads the capture from the literal's storage.
struct BlockContext {
    deduce_result: bool,
    inferred_result: Option<usize>,
    outer_names: HashMap<String, tuir::ValueId>,
    outer_locals: HashMap<String, (Operand, usize)>,
    param_types: HashMap<tuir::ValueId, AstType>,
    block_param: tuir::ValueId,
    block_param_ty: usize,
    captures: Vec<BlockCapture>,
    capture_index: HashMap<String, usize>,
}

struct BlockCapture {
    name: String,
    ty: usize,
    offset: usize,
    byref: bool,
    weak: bool,
    strong: bool,
}

#[derive(Clone)]
struct HeaderFunction {
    return_type: Option<AstType>,
    params: Vec<HeaderParam>,
    variadic: bool,
    /// GNU attribute spellings on the declaration, classified lazily when
    /// the function is referenced (C2e).
    attributes: Vec<String>,
    inline_definition: Option<AstDecl>,
}

#[derive(Clone)]
struct HeaderParam {
    ty: AstType,
    attributes: Vec<String>,
}

/// One header `static`/`static inline` definition (C5b). The fingerprint is
/// the declared signature shape; two definitions of one name may only coexist
/// when their signatures match (C redefinition rule).
#[derive(Clone)]
struct HeaderStaticDefinition {
    decl: AstDecl,
    fingerprint: String,
}

/// The main unit's file-scope declarations of one function name (C 6.2.2):
/// the first declaration fixes the linkage, and at most one defines it.
struct UnitFunctionDecl {
    first_line: usize,
    first_col: usize,
    first_static: bool,
    definition: Option<(usize, usize)>,
}

fn linkage_name(is_static: bool) -> &'static str {
    if is_static {
        "internal"
    } else {
        "external"
    }
}

/// A header-static body being lowered and the main-TU position that reached
/// it, so a capability error inside the body can name both (C5b).
struct HeaderStaticContext {
    name: String,
    reference: SourceOrigin,
}

/// Per-function lowering state, saved while a header-static body is compiled
/// in the middle of the referencing function (C5b).
struct FunctionLoweringState {
    current_block: usize,
    current_function_variadic: bool,
    current_fixed_params: Vec<String>,
    control_targets: Vec<ControlTarget>,
    label_blocks: HashMap<String, usize>,
    defined_labels: HashSet<String>,
    goto_origins: HashMap<String, (usize, usize)>,
    goto_cleanup_edges: Vec<GotoCleanupEdge>,
    label_cleanup_states: HashMap<String, LabelState>,
    statement_expression_path: Vec<usize>,
    switch_labels: Vec<Vec<SwitchLabel>>,
    block_context: Option<BlockContext>,
    current_method_class: Option<String>,
    static_local_seq: usize,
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
    "noinline",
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
/// A C23 attribute scope (`gnu::aligned`) contributes its last segment, which
/// is the attribute that actually carries semantics.
fn attribute_name(spelling: &str) -> String {
    let spelling = spelling.trim();
    let scoped = spelling.rsplit("::").next().unwrap_or(spelling);
    let base: String = scoped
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

fn translate_asm_template(
    template: &str,
    names: &HashMap<&str, usize>,
    operand_count: usize,
    label_count: usize,
) -> Option<String> {
    use std::fmt::Write;
    let mut remaining = template;
    let mut translated = String::new();
    // Clang AST/Stmt.cpp, GCCAsmStmt::AnalyzeAsmString: resolve named operands and preserve modifiers.
    while let Some((literal, operand)) = remaining.split_once('%') {
        translated.push_str(&literal.replace('$', "$$"));
        if let Some(rest) = operand.strip_prefix('%') {
            translated.push('%');
            remaining = rest;
            continue;
        }
        if let Some(rest) = operand.strip_prefix('=') {
            translated.push_str("${:uid}");
            remaining = rest;
            continue;
        }
        let (modifier, operand) = match operand.as_bytes().first() {
            Some(byte) if byte.is_ascii_alphabetic() => (Some(char::from(*byte)), &operand[1..]),
            _ => (None, operand),
        };
        let index;
        if let Some(named) = operand.strip_prefix('[') {
            let (name, rest) = named.split_once(']')?;
            index = *names.get(name)?;
            remaining = rest;
        } else {
            let end = operand.bytes().take_while(u8::is_ascii_digit).count();
            index = operand[..end].parse::<usize>().ok()?;
            remaining = &operand[end..];
        }
        if index >= operand_count + label_count
            || (index >= operand_count) != (modifier == Some('l'))
        {
            return None;
        }
        if let Some(modifier) = modifier {
            write!(translated, "${{{index}:{modifier}}}").unwrap();
        } else {
            write!(translated, "${{{index}}}").unwrap();
        }
    }
    translated.push_str(&remaining.replace('$', "$$"));
    Some(translated)
}

/// A GNU asm label that only restates the Darwin C symbol mangling
/// (`__asm("_" "fputs")` → `_fputs`). macOS SDK headers pin system symbols
/// this way; on an external declaration the label changes nothing, so it
/// stays C2e-inert. Any other label renames the symbol and is a capability.
fn is_natural_asm_label(spelling: &str, name: &str) -> bool {
    spelling
        .strip_prefix("__tuzo_asm_label(")
        .and_then(|rest| rest.strip_suffix(')'))
        .is_some_and(|label| label == format!("_{name}"))
}

/// First spelling a referenced header declaration carries that this slice
/// cannot honor, trimmed for the error message. `__tuzo_asm_label(...)` is
/// rendered as the GNU capability it stands for (C5a).
fn rejected_attribute(attributes: &[String], name: &str) -> Option<String> {
    attributes
        .iter()
        .find(|spelling| {
            rejects_header_attribute(spelling) && !is_natural_asm_label(spelling, name)
        })
        .map(|spelling| format_rejected_attribute(spelling))
}

/// Attributes on an `extern` object a header declares: another TU's definition
/// owns the layout/linkage, so definition-only attributes are bypassed while
/// type-changing attributes and GNU asm labels stay rejected (C5a).
fn rejected_extern_object_attribute(attributes: &[String], name: &str) -> Option<String> {
    attributes
        .iter()
        .find(|spelling| {
            !is_tuzo_marker(spelling)
                && rejects_header_attribute(spelling)
                && !is_natural_asm_label(spelling, name)
                && !matches!(
                    attribute_name(spelling).as_str(),
                    "aligned"
                        | "alignas"
                        | "section"
                        | "weak"
                        | "alias"
                        | "ifunc"
                        | "constructor"
                        | "destructor"
                        | "tls_model"
                        | "common"
                )
        })
        .map(|spelling| format_rejected_attribute(spelling))
}

fn format_rejected_attribute(spelling: &str) -> String {
    match spelling
        .strip_prefix("__tuzo_asm_label(")
        .and_then(|rest| rest.strip_suffix(')'))
    {
        Some(label) => format!("asm label `{label}`"),
        None => format!("`{}`", spelling.trim()),
    }
}

/// Marker attributes the Tuzo front end stores for source constructs it has
/// already recognized (`_Thread_local`, `register`, `_Alignas`). They are not
/// GNU attributes and never reach generated C as `__attribute__((...))`.
fn is_tuzo_marker(spelling: &str) -> bool {
    spelling.starts_with("__tuzo_") && !spelling.starts_with("__tuzo_asm_label(")
}

/// First variable/function attribute that changes layout or linkage, or an
/// unnamed one the C5 fence cannot honor. Pure optimization/diagnostic hints
/// stay accepted (C2e semantics); a GNU asm label is a capability.
fn rejected_definition_attribute(spelling: &str) -> bool {
    if is_tuzo_marker(spelling) {
        return false;
    }
    rejects_header_attribute(spelling)
}

/// A typedef whose aliased type needs a representation the TUIR C5 slice does
/// not model (vector, `mode`, `aligned`, and the type-level fences below).
/// The main unit rejects its declarations eagerly; header declarations stay
/// importable and reject on first use (C5a).
#[derive(Clone)]
struct CapabilityDecl {
    capability: String,
    /// Resolved `path:line:col` of the declaration as the source actually
    /// wrote it. Header declarations are buffer-relative to the header parse,
    /// so they must be resolved through the header map at registration.
    declared_at: String,
    eager: bool,
}

fn typedef_capability(
    ty: &AstType,
    attributes: &[String],
    std_attributes: &[CstAttributeGroup],
) -> Option<String> {
    if let Some(spelling) = attributes
        .iter()
        .find(|spelling| is_representation_attribute(spelling))
    {
        return Some(attribute_name(spelling));
    }
    for group in std_attributes {
        for item in &group.items {
            if is_representation_attribute(&item.name) {
                return Some(attribute_name(&item.name));
            }
        }
    }
    type_flag_capability(ty).filter(|capability| capability != "_Atomic")
}

/// Attributes that change a type's size, alignment or register class.
fn is_representation_attribute(spelling: &str) -> bool {
    matches!(
        attribute_name(spelling).as_str(),
        "vector_size"
            | "ext_vector_type"
            | "mode"
            | "aligned"
            | "alignas"
            | "transparent_union"
            | "common"
    )
}

/// Capability a main-unit aggregate field carries: a type the C1/C5 tables
/// cannot represent (including through a capability typedef or an array /
/// pointer element chain) or an attribute that changes its representation.
fn eager_field_capability(
    field: &AstDecl,
    capability_typedefs: &HashMap<String, CapabilityDecl>,
) -> Option<String> {
    let AstDeclData::Ivar {
        ivar_type: Some(ty),
        ..
    } = &field.data
    else {
        return None;
    };
    if let Some(spelling) = field
        .attributes
        .iter()
        .find(|spelling| is_field_representation_attribute(spelling))
    {
        return Some(attribute_name(spelling));
    }
    for group in &field.std_attributes {
        for item in &group.items {
            if is_field_representation_attribute(&item.name) {
                return Some(attribute_name(&item.name));
            }
        }
    }
    let mut current = Some(ty.as_ref());
    while let Some(ty) = current {
        if let Some(capability) = type_flag_capability(ty) {
            return Some(capability);
        }
        if let Some(name) = ty.name.as_deref() {
            if let Some(decl) = capability_typedefs.get(name) {
                return Some(decl.capability.clone());
            }
        }
        current = ty.subtype.as_deref();
    }
    None
}

/// Field attributes that change the field's representation. `aligned`/`packed`
/// are layout modifiers this slice models or names on its own (C3d); the
/// vector/mode family is a C5 capability.
fn is_field_representation_attribute(spelling: &str) -> bool {
    matches!(
        attribute_name(spelling).as_str(),
        "vector_size" | "ext_vector_type" | "mode" | "transparent_union"
    )
}

/// Type-level capabilities the C5 fence names instead of degrading.
fn type_flag_capability(ty: &AstType) -> Option<String> {
    if ty.is_bitint
        && !ty
            .bitint_width
            .is_some_and(|bits| ((if ty.is_unsigned { 1 } else { 2 })..=64).contains(&bits))
    {
        Some("_BitInt".into())
    } else if ty.is_complex && !matches!(ty.prim, TypePrim::Float | TypePrim::Double) {
        Some("_Complex".into())
    } else if ty.is_atomic || ty.is_atomic_type {
        Some("_Atomic".into())
    } else if ty.typeof_type.is_some()
        || ty.is_nullptr_t
        || ty
            .typeof_expr
            .as_deref()
            .is_some_and(|expr| without_parens(expr).kind == ast::AstExprKind::Nullptr)
    {
        None
    } else if ty.prim == TypePrim::Named {
        ty.name.as_deref().and_then(capability_type_spelling)
    } else {
        None
    }
}

/// Builtin type spellings the C1/C5 type table has no representation for.
fn capability_type_spelling(name: &str) -> Option<String> {
    let name = name.trim();
    if name.starts_with("__typeof_unqual__")
        || name.starts_with("typeof_unqual")
        || name.starts_with("__typeof__")
        || name.starts_with("typeof")
    {
        return Some("typeof".into());
    }
    if matches!(
        name,
        "__int128" | "_Float16" | "__fp16" | "__bf16" | "_Decimal32" | "_Decimal64" | "_Decimal128"
    ) {
        return Some(name.to_string());
    }
    None
}

/// First attribute on a definition the C5 fence cannot honor, formatted for a
/// diagnostic (`asm label "..."` for a GNU symbol label).
fn definition_attribute_capability(
    attributes: &[String],
    std_attributes: &[CstAttributeGroup],
    allow_weak: bool,
) -> Option<String> {
    if let Some(spelling) = attributes.iter().find(|spelling| {
        rejected_definition_attribute(spelling)
            && !(allow_weak && attribute_name(spelling) == "weak")
    }) {
        return Some(format_rejected_attribute(spelling));
    }
    header_std_attribute_names(std_attributes)
        .into_iter()
        .find(|name| rejects_header_attribute(name) && !(allow_weak && name == "weak"))
        .map(|name| format!("`{name}`"))
}

fn has_weak_attribute(attributes: &[String], std_attributes: &[CstAttributeGroup]) -> bool {
    attributes
        .iter()
        .any(|attribute| attribute_name(attribute) == "weak")
        || std_attributes
            .iter()
            .flat_map(|group| &group.items)
            .any(|item| item.namespace.as_deref() == Some("gnu") && item.name == "weak")
}

/// Builtins outside the C5 whitelist (`__builtin_va_*`, `__builtin_offsetof`).
/// The message names the capability the source actually used (C5a).
fn builtin_capability(name: &str) -> Option<String> {
    if name.starts_with("__builtin_va_") || name == "__builtin_offsetof" {
        return None;
    }
    if name.starts_with("__builtin_") || name.starts_with("__c11_") || name.starts_with("__atomic_")
    {
        return Some(format!(
            "builtin `{name}` is outside the TUIR C5 capability fence"
        ));
    }
    None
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
    Alias {
        target: String,
    },
    /// Object-like macro of the form `(*NAME())` (`errno` → `(*__error())`).
    CallDeref {
        function: String,
    },
    /// Object-like macro casting an integer literal to an integer type
    /// (`CLOCKS_PER_SEC` → `((clock_t)1000000)`). The cast type stays an
    /// `AstType` so header typedef chains resolve at the use site, exactly
    /// like a written cast.
    CastInteger {
        ty: AstType,
        value: i128,
    },
    Unsupported {
        message: String,
    },
}

#[derive(Clone)]
struct EnumConstant {
    value: i128,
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
            let ast::AstExprData::Int(value) = &value.data else {
                continue;
            };
            constants
                .entry(member.clone())
                .or_insert_with(|| EnumConstant {
                    value: i128::from(*value),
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

#[derive(Default)]
struct LocalEnumScope {
    constants: HashMap<String, EnumConstant>,
    tags: HashMap<String, EnumInfo>,
    record_tags: HashMap<String, (String, bool)>,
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
    Loop {
        exit: usize,
        step: usize,
        cleanup_floor: usize,
    },
    Switch {
        exit: usize,
        cleanup_floor: usize,
    },
}

/// A switch label and its value before conversion to the promoted control type.
struct SwitchLabel {
    block: usize,
    value: Option<i128>,
    line: usize,
    col: usize,
}

fn merge_align(current: Option<u64>, value: u64) -> Option<u64> {
    Some(current.map_or(value, |existing| existing.max(value)))
}

/// Parse a literal `aligned` argument (`aligned(16)`, `aligned (16 )`).
fn local_alignment_argument(spelling: &str) -> Option<&str> {
    let (name, rest) = spelling.trim().split_once('(')?;
    (name.trim().trim_matches('_') == "aligned").then_some(())?;
    rest.strip_suffix(')')
}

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
                            CstAttributeToken::Group { tokens, .. } => {
                                tokens.first().and_then(|t| match t {
                                    CstAttributeToken::Literal(text) => text.parse::<u64>().ok(),
                                    _ => None,
                                })
                            }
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
        if current.is_array && current.array_size == 0 && current.array_size_name.is_none() {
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
            let attrs =
                aggregate_attributes(&ty.anon_struct_attributes, &ty.anon_struct_std_attributes)?;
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

fn pragma_body(text: &str) -> Option<&str> {
    let text = text.trim();
    if let Some(rest) = text.strip_prefix('#') {
        return rest.trim_start().strip_prefix("pragma").map(str::trim);
    }
    let operand = text.strip_prefix("_Pragma")?.trim();
    let operand = operand.strip_prefix('(')?.strip_suffix(')')?.trim();
    operand.strip_prefix('"')?.strip_suffix('"').map(str::trim)
}

fn is_pack_pragma(body: &str) -> bool {
    body.strip_prefix("pack").is_some_and(|rest| {
        rest.is_empty() || rest.starts_with(|c: char| c == '(' || c.is_ascii_whitespace())
    })
}

fn pragma_pack_error(unit: &ast::AstUnit, map: &SourceMap, decl: &AstDecl) -> BuildError {
    let (file, line) = map.locate(decl.line);
    BuildError {
        file: if file.is_empty() {
            unit.filename.clone()
        } else {
            file
        },
        line: line as usize,
        column: decl.col,
        message: "this use of `#pragma pack` is outside the TUIR LLVM slice".into(),
        chinese_message: None,
    }
}

fn has_inline_record(ty: &AstType) -> bool {
    !ty.anon_struct_fields.is_empty() || ty.subtype.as_deref().is_some_and(has_inline_record)
}

fn collect_record(
    decl: &AstDecl,
    fields: &[AstDecl],
    is_union: bool,
    pack_one: bool,
    structs: &mut HashMap<String, StructDef>,
) -> Result<StructInfo, String> {
    let attrs = aggregate_attributes(&decl.attributes, &decl.std_attributes)?;
    let info = collect_struct_fields(
        fields,
        is_union,
        attrs.packed || pack_one,
        attrs.align,
        structs,
    )?;
    if pack_one
        && (is_union
            || info
                .fields
                .iter()
                .any(|field| field.bit_width.is_some() || field.align.is_some())
            || fields.iter().any(|field| {
                matches!(&field.data,
            AstDeclData::Ivar { ivar_type: Some(ty), .. } if has_inline_record(ty))
            }))
    {
        return Err("`#pragma pack(1)` currently supports structs with ordinary fields and no explicit field alignment".into());
    }
    Ok(info)
}

fn collect_structs<'a>(
    decls: impl IntoIterator<Item = (&'a AstDecl, bool)>,
) -> (HashMap<String, StructDef>, HashMap<String, String>) {
    let mut structs = HashMap::new();
    let mut aliases = HashMap::new();
    for (decl, pack_one) in decls {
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
                    // SemaDecl.cpp, ActOnTag: a redeclaration preserves the existing definition.
                    structs.entry(name.clone()).or_insert(StructDef::Incomplete);
                    continue;
                }
                let def = match collect_record(decl, fields, *is_union, pack_one, &mut structs) {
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
                if matches!(structs.get(&name), None | Some(StructDef::Incomplete)) {
                    let def =
                        match collect_record(decl, struct_fields, is_union, pack_one, &mut structs)
                        {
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

/// Classify an object-like C-header macro into the three shapes the C2d slice
/// lowers: a plain object alias (`stdout` → `__stdoutp`), a no-argument call
/// dereference (`errno` → `(*__error())`), and an integer constant written as
/// a cast of an integer literal (`CLOCKS_PER_SEC` → `((clock_t)1000000)`).
/// Everything else — uncast constants such as `EOF` (`(-1)`), pointer or
/// floating casts, function-like macros (already excluded by the
/// preprocessor) — remains a name with an explicit capability error.
fn macro_header_global(
    name: &str,
    body: &str,
    typedefs: &HashMap<String, AstType>,
) -> HeaderGlobal {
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
    if let Some((spelling, value)) = cast_integer_literal(body) {
        if let Some(ty) = integer_cast_type(typedefs, spelling) {
            return HeaderGlobal::CastInteger { ty, value };
        }
    }
    HeaderGlobal::Unsupported {
        message: format!("header macro `{name}` has a form outside the TUIR C2d slice"),
    }
}

/// `((TYPE)LITERAL)` → `(TYPE, value)`, with the outer parentheses optional.
/// Only an integer literal (optionally signed and suffixed) is accepted; any
/// other cast operand stays outside the slice.
fn cast_integer_literal(body: &str) -> Option<(&str, i128)> {
    let text = strip_wrapping_parens(body).unwrap_or(body.trim());
    let rest = text.strip_prefix('(')?;
    let close = rest.find(')')?;
    let spelling = rest[..close].trim();
    let literal = rest[close + 1..].trim();
    if spelling.is_empty() {
        return None;
    }
    let value = integer_literal_value(literal)?;
    Some((spelling, value))
}

/// The inner text when the whole string is one parenthesized group.
fn strip_wrapping_parens(text: &str) -> Option<&str> {
    let inner = text.trim().strip_prefix('(')?.strip_suffix(')')?;
    let mut depth = 1usize;
    for (index, ch) in inner.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 && index + 1 < inner.len() {
                    return None;
                }
            }
            _ => {}
        }
    }
    (depth == 1).then_some(inner.trim())
}

/// Value of a C integer literal: optional sign, decimal/octal/hex digits and
/// an `u`/`l`/`ll` suffix. C23 digit separators stay outside the slice.
fn integer_literal_value(text: &str) -> Option<i128> {
    let text = text.trim();
    let (negative, rest) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let rest = rest.trim_start();
    let digits = rest.trim_end_matches(['u', 'U', 'l', 'L']);
    if digits.is_empty() {
        return None;
    }
    let (radix, digits) = match digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        Some(hex) => (16, hex),
        None if digits.len() > 1 && digits.starts_with('0') => (8, &digits[1..]),
        None => (10, digits),
    };
    if digits.is_empty() {
        return None;
    }
    let value = i128::from_str_radix(digits, radix).ok()?;
    Some(if negative { -value } else { value })
}

/// Resolve a cast type spelling to a C integer type: a header typedef chain
/// ending in a scalar, or the standard integer type keywords. Pointers,
/// floating types and anything the TUIR does not model return `None`, which
/// keeps the macro an explicit capability error.
fn integer_cast_type(typedefs: &HashMap<String, AstType>, spelling: &str) -> Option<AstType> {
    if let Some(ty) = builtin_integer_type(spelling) {
        return Some(ty);
    }
    if !is_c_identifier(spelling) {
        return None;
    }
    let mut current = typedefs.get(spelling)?;
    let mut seen = HashSet::new();
    while current.prim == TypePrim::Named && !current.is_pointer && !current.is_struct {
        let name = current.name.as_deref()?;
        if !seen.insert(name.to_owned()) {
            return None;
        }
        current = typedefs.get(name)?;
    }
    if current.is_pointer
        || current.is_array
        || current.is_block
        || current.is_fn_ptr
        || current.is_function_type
        || current.is_struct
        || current.is_complex
        || current.is_atomic
        || current.is_atomic_type
    {
        return None;
    }
    matches!(
        current.prim,
        TypePrim::Char
            | TypePrim::Short
            | TypePrim::Int
            | TypePrim::Signed
            | TypePrim::Unsigned
            | TypePrim::Long
            | TypePrim::LongLong
    )
    .then(|| current.clone())
}

/// The standard integer type keyword combinations, with C's default `int`
/// (`unsigned` → `unsigned int`, `long` → `long int`).
fn builtin_integer_type(spelling: &str) -> Option<AstType> {
    let mut words = spelling.split_whitespace().peekable();
    words.peek()?;
    let mut unsigned = false;
    let mut signed = false;
    let mut longs = 0u8;
    let mut short = false;
    let mut int = false;
    let mut char = false;
    for word in words {
        match word {
            "unsigned" => unsigned = true,
            "signed" => signed = true,
            "long" => longs = longs.saturating_add(1),
            "short" => short = true,
            "int" => int = true,
            "char" => char = true,
            "const" | "volatile" => {}
            _ => return None,
        }
    }
    if unsigned && signed {
        return None;
    }
    let prim = if char {
        if longs > 0 || short || int {
            return None;
        }
        TypePrim::Char
    } else if short {
        if longs > 0 {
            return None;
        }
        TypePrim::Short
    } else if longs >= 2 {
        TypePrim::LongLong
    } else if longs == 1 {
        TypePrim::Long
    } else if unsigned {
        TypePrim::Unsigned
    } else if signed {
        TypePrim::Signed
    } else if int {
        TypePrim::Int
    } else {
        return None;
    };
    let mut ty = AstType::new(prim);
    ty.is_unsigned = unsigned;
    ty.is_signed_char = char && signed;
    Some(ty)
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
    fn with_header_definition(&mut self, decl: &AstDecl, lower: impl FnOnce(&mut Self)) {
        let (file, line, column) = self.site_parts(decl.line, decl.col, true);
        self.header_static_stack.push(HeaderStaticContext {
            name: decl.name.clone().unwrap_or_default(),
            reference: SourceOrigin::new(&file, line as u32, column as u32),
        });
        lower(self);
        self.header_static_stack.pop();
    }

    fn collect_header_report(&mut self, header: &ast::AstUnit, report: &mut Vec<HeaderEntry>) {
        // Type probes can intern types and report errors. Keep both out of the real build.
        let module = self.module.clone();
        let errors = std::mem::take(&mut self.errors);
        let struct_ids = std::mem::take(&mut self.struct_ids);
        for decl in &header.decls {
            let name = decl.name.as_deref().unwrap_or("<anonymous>");
            let Some((kind, result)) = self.probe_header_decl(decl, name) else {
                continue;
            };
            let modeled = result == Ok(true);
            let reason = self
                .errors
                .first()
                .map(|e| e.message.clone())
                .or_else(|| result.err());
            let status = if reason.is_some() {
                "unsupported"
            } else if modeled {
                "modeled"
            } else {
                "lazy"
            };
            let (file, line, column) = self.site_parts(decl.line, decl.col, true);
            report.push(HeaderEntry {
                name: name.into(),
                kind,
                file,
                line,
                column,
                status,
                reason,
            });
            self.module.types.truncate(module.types.len());
            self.struct_ids.clear();
            self.errors.clear();
        }
        self.module = module;
        self.errors = errors;
        self.struct_ids = struct_ids;
    }

    fn probe_header_decl(
        &mut self,
        decl: &AstDecl,
        name: &str,
    ) -> Option<(&'static str, Result<bool, String>)> {
        let (line, col) = (decl.line, decl.col);
        let probe = |id: Option<usize>| {
            id.map(|_| true)
                .ok_or_else(|| "type could not be modeled".into())
        };
        Some(match &decl.data {
            AstDeclData::Function {
                is_static,
                body,
                return_type,
                params,
                ..
            } => {
                let mut attributes = decl.attributes.clone();
                attributes.extend(header_std_attribute_names(&decl.std_attributes));
                if !is_static && self.header_functions.contains_key(name) {
                    attributes.retain(|attr| attribute_name(attr) != "gnu_inline");
                }
                let params = collect_header_params(params.as_deref());
                let result = if *is_static && !self.header_static_definitions.contains_key(name) {
                    Err("static function requires a definition".into())
                } else if !*is_static && body.is_some() && !self.header_functions.contains_key(name)
                {
                    Err("external header function definitions are outside the TUIR slice".into())
                } else if let Some(attribute) =
                    rejected_attribute(&attributes, name).or_else(|| {
                        params
                            .iter()
                            .find_map(|param| rejected_attribute(&param.attributes, ""))
                    })
                {
                    Err(format!("attribute {attribute} is outside the TUIR slice"))
                } else {
                    probe(self.type_id(return_type.as_deref(), line, col)).and_then(|_| {
                        for param in &params {
                            probe(self.param_type_id(&param.ty, line, col))?;
                        }
                        Ok(!*is_static)
                    })
                };
                ("function", result)
            }
            AstDeclData::Variable {
                is_static,
                init,
                var_type,
                ..
            } => {
                let result = if *is_static || init.is_some() {
                    Err("header object definition is outside the TUIR slice".into())
                } else if let Some(attribute) =
                    rejected_extern_object_attribute(&decl.attributes, name)
                {
                    Err(format!("attribute {attribute} is outside the TUIR slice"))
                } else if let Some(ty) = var_type {
                    probe(self.storage_type_id(ty, line, col))
                } else {
                    Err("header object has no type".into())
                };
                ("object", result)
            }
            AstDeclData::Typedef {
                aliased_type,
                struct_fields,
                ..
            } => {
                let result = if let Some(capability) = aliased_type
                    .as_deref()
                    .and_then(|ty| typedef_capability(ty, &decl.attributes, &decl.std_attributes))
                {
                    Err(capability)
                } else if !struct_fields.is_empty() {
                    probe(self.struct_type_id(name, line, col, false))
                } else if let Some(ty) = aliased_type {
                    probe(self.storage_type_id(ty, line, col))
                } else {
                    Ok(false)
                };
                ("typedef", result)
            }
            AstDeclData::Aggregate { is_forward, .. } => {
                let result = if *is_forward {
                    probe(self.struct_type_id(name, line, col, true)).map(|_| false)
                } else if decl.name.is_none() {
                    Ok(false)
                } else {
                    probe(self.struct_type_id(name, line, col, false))
                };
                ("aggregate", result)
            }
            AstDeclData::Enum {
                members,
                values,
                underlying,
                ..
            } => {
                let result = if members.len() != values.len()
                    || values
                        .iter()
                        .any(|value| !matches!(value.data, AstExprData::Int(_)))
                {
                    Err("header enum has an unfolded enumerator".into())
                } else if let Some(ty) = underlying {
                    probe(self.storage_type_id(ty, line, col))
                } else {
                    Ok(!members.is_empty())
                };
                ("enum", result)
            }
            _ => return None,
        })
    }

    fn register_lifecycle(&mut self, id: usize, priorities: [Option<u32>; 2]) {
        for (entries, priority) in [&mut self.module.constructors, &mut self.module.destructors]
            .into_iter()
            .zip(priorities)
        {
            if let Some(priority) = priority {
                if let Some(entry) = entries.iter_mut().find(|entry| entry.0 == id) {
                    entry.1 = priority;
                } else {
                    entries.push((id, priority));
                }
            }
        }
    }

    fn declare_function(
        &mut self,
        decl: &AstDecl,
        constructor_definition_order: Option<std::cmp::Ordering>,
    ) {
        let AstDeclData::Function {
            return_type,
            params,
            has_variadic,
            typed_variadic,
            body,
            is_static,
            is_inline,
            throws,
            async_marker,
            ..
        } = &decl.data
        else {
            return;
        };
        if typed_variadic.is_some() && (self.emit_c || *async_marker || *has_variadic) {
            self.error(
                decl.line,
                decl.col,
                if self.emit_c {
                    "typed named variadic functions are not supported by the TUIR C adapter"
                } else if *async_marker {
                    "typed named variadic functions cannot be async in the current TUIR slice"
                } else {
                    "typed named variadic functions cannot be combined with C variadic parameters"
                },
            );
            return;
        }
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
        let typed_tail_element = if let Some(tail) = typed_variadic {
            let Some(element) = self.param_type_id(&tail.par_type, decl.line, decl.col) else {
                return;
            };
            if matches!(self.module.types[element], Type::Void | Type::Array { .. } | Type::Struct { .. } | Type::Function(_) | Type::Block(_)) {
                self.error(decl.line, decl.col, "TUIR typed named variadic functions currently require a scalar element type");
                return;
            }
            types.push(self.pointer_type(element));
            types.push(self.intern_type(Type::CULong));
            Some(element)
        } else {
            None
        };
        let source_name = decl.name.as_deref().unwrap_or("<anonymous>");
        if let Some(element) = typed_tail_element {
            self.typed_function_tails
                .insert(source_name.to_owned(), (types.len() - 2, element));
        }
        let link_name = self.function_symbol(source_name).to_owned();
        let mut attributes = decl.attributes.clone();
        let mut lifecycle = [None; 2];
        for attribute in &attributes {
            let attribute = attribute.trim();
            let (name, argument) = attribute
                .split_once('(')
                .map_or((attribute, None), |(name, rest)| {
                    (name.trim_end(), Some(rest))
                });
            let slot = match name.trim_matches('_') {
                "constructor" => 0,
                "destructor" => 1,
                _ => continue,
            };
            // SemaDeclAttr.cpp:sharedGetConstructorDestructorAttrExpr uses an unsigned priority.
            let priority = match argument {
                None => Some(65535),
                Some(rest) => rest.strip_suffix(')').and_then(|argument| {
                    if argument.trim().is_empty() {
                        return Some(65535);
                    }
                    let type_names = self.typedefs.keys().cloned().collect::<Vec<_>>();
                    let mut parser =
                        parser::Parser::with_c_type_names(argument, &type_names, false);
                    parser.set_c23_mode(self.c23);
                    parser
                        .parse_standalone_constant_expression()
                        .and_then(|expr| elaborator::Elaborator::new(None).convert_expr(&expr))
                        .and_then(|mut expr| {
                            expr.line = decl.line;
                            expr.col = decl.col;
                            let value = self.constant_int(&expr)?;
                            let ty = self.constant_operand_type(
                                &expr,
                                globals::ConstantScope {
                                    names: &HashMap::new(),
                                    locals: &HashMap::new(),
                                    initializing: None,
                                },
                            )?;
                            if value < 0 && matches!(self.module.types[ty], Type::CInt) {
                                Some(value as u32)
                            } else {
                                u32::try_from(value).ok()
                            }
                        })
                }),
            };
            let Some(priority) = priority else {
                self.error(decl.line, decl.col, format!("GNU {name} priority requires a 32-bit unsigned integer constant expression"));
                return;
            };
            lifecycle[slot].get_or_insert(priority);
        }
        let has_lifecycle = lifecycle.iter().any(Option::is_some);
        if constructor_definition_order == Some(std::cmp::Ordering::Greater) {
            lifecycle = [None; 2];
        }
        let register_lifecycle = lifecycle.iter().any(Option::is_some);
        if has_lifecycle {
            let message = if self.freestanding {
                Some(cst::i18n::tuir_constructor_hosted())
            } else if self.emit_c {
                Some(cst::i18n::tuir_constructor_c_adapter())
            } else if constructor_definition_order.is_none()
                || !self.header_static_stack.is_empty()
                || source_name.contains("::")
                || source_name == "main"
                || *is_inline
                || *has_variadic
                || throws.is_some()
                || *async_marker
                || !types.is_empty()
                || self.module.types[result] != Type::Void
            {
                Some(cst::i18n::tuir_constructor_signature())
            } else {
                None
            };
            if let Some(message) = message {
                self.error(decl.line, decl.col, message);
                return;
            }
            attributes.retain(|attribute| {
                !matches!(
                    attribute_name(attribute).as_str(),
                    "constructor" | "destructor"
                )
            });
        }
        if self.emit_c
            && source_name.contains("::")
            && attributes
                .iter()
                .any(|attr| matches!(attr.as_str(), "__tuzo_extern_c" | "__tuzo_export"))
        {
            self.error(
                decl.line,
                decl.col,
                cst::i18n::tuir_qualified_function(source_name),
            );
            return;
        }
        let name = self.function_symbol(source_name).to_owned();
        attributes.retain(|attr| !matches!(attr.as_str(), "__tuzo_export" | "__tuzo_extern_c"));
        let mut result_ownership = ResultOwnership::Unspecified;
        if self.header_static_stack.is_empty() {
            for attr in &decl.attributes {
                let Some(next) = result_ownership_attribute(attr) else {
                    continue;
                };
                if !self.is_object_pointer(result) {
                    self.error(decl.line, decl.col, cst::i18n::tuir_arc_return_type());
                    return;
                }
                let Some(merged) = result_ownership.merge(next) else {
                    self.error(
                        decl.line,
                        decl.col,
                        cst::i18n::tuir_arc_return_conflict(&name),
                    );
                    return;
                };
                result_ownership = merged;
            }
            attributes.retain(|attr| result_ownership_attribute(attr).is_none());
        }
        if *is_static
            && body.is_none()
            && self.function_index(source_name).is_none()
            && !register_lifecycle
        {
            if result_ownership != ResultOwnership::Unspecified {
                self.error(
                    decl.line,
                    decl.col,
                    format!("ARC-annotated static function `{name}` needs a definition"),
                );
            }
            return;
        }
        if (throws.is_some() && !self.checked_eh) || (self.emit_c && *async_marker) {
            self.error(decl.line, decl.col, cst::i18n::tuir_function_effects());
            return;
        }
        // C5a: an attribute that changes layout/linkage (or an asm label) is a
        // named capability error; pure hints stay accepted (C2e semantics).
        let weak = has_weak_attribute(&attributes, &decl.std_attributes);
        if register_lifecycle && weak {
            self.error(decl.line, decl.col, cst::i18n::tuir_constructor_weak());
            return;
        }
        if let Some(attribute) = definition_attribute_capability(
            &attributes,
            &decl.std_attributes,
            weak && !self.emit_c && !*is_static,
        ) {
            self.error(
                decl.line,
                decl.col,
                cst::i18n::tuir_function_attribute(&name, attribute),
            );
            return;
        }
        let mut parameter = params.as_deref();
        while let Some(param) = parameter {
            if !param.attributes.is_empty() || !param.std_attributes.is_empty() {
                self.error(decl.line, decl.col, cst::i18n::tuir_parameter_attributes());
                return;
            }
            parameter = param.next.as_deref();
        }
        let signature = FunctionType {
            params: types,
            result,
            result_ownership,
            variadic: *has_variadic,
        };
        if let Some(index) = self
            .module
            .functions
            .iter()
            .position(|function| function.name == name || function.name == link_name)
        {
            let prior = &self.module.functions[index].signature;
            let merged_params = (prior.params.len() == signature.params.len())
                .then(|| {
                    prior
                        .params
                        .iter()
                        .zip(&signature.params)
                        .map(|(&a, &b)| {
                            if a == b {
                                Some(a)
                            } else {
                                let (Type::Pointer(lhs), Type::Pointer(rhs)) =
                                    (&self.module.types[a], &self.module.types[b])
                                else {
                                    return None;
                                };
                                let left_variable = self.parameter_row(*lhs).is_some();
                                let right_variable = self.parameter_row(*rhs).is_some();
                                ((left_variable || right_variable)
                                    && self.compatible_array_rows(*lhs, *rhs))
                                .then_some(if left_variable && !right_variable {
                                    b
                                } else {
                                    a
                                })
                            }
                        })
                        .collect::<Option<Vec<_>>>()
                })
                .flatten();
            let existing = &mut self.module.functions[index];
            let prior = &existing.signature;
            let merged = prior.result_ownership.merge(signature.result_ownership);
            let linkage_conflict = (existing.linkage == tuir::Linkage::Internal) != *is_static
                && self
                    .qualified_function_symbols
                    .values()
                    .any(|symbol| symbol == &name);
            let message = if linkage_conflict {
                cst::i18n::tuir_linkage_conflict(&name)
            } else if merged_params.is_none()
                || prior.result != signature.result
                || prior.variadic != signature.variadic
            {
                cst::i18n::tuir_signature_conflict(&name)
            } else if body.is_some() && existing.external.is_none() {
                cst::i18n::tuir_duplicate_function(&name)
            } else if let Some(merged) = merged {
                existing.signature.result_ownership = merged;
                existing.signature.params = merged_params.unwrap();
                if body.is_some() {
                    existing.external = None;
                }
                let registered = self
                    .module
                    .constructors
                    .iter()
                    .chain(&self.module.destructors)
                    .any(|&(id, _)| id == index);
                if (register_lifecycle && existing.linkage == tuir::Linkage::Weak)
                    || (registered && weak)
                {
                    self.error(decl.line, decl.col, cst::i18n::tuir_constructor_weak());
                    return;
                }
                if weak {
                    if existing.linkage == tuir::Linkage::Internal {
                        self.error(
                            decl.line,
                            decl.col,
                            format!("weak function `{name}` requires external linkage"),
                        );
                        return;
                    }
                    existing.linkage = tuir::Linkage::Weak;
                }
                // clang/lib/CodeGen/CodeGenModule.cpp, EmitGlobalFunctionDefinition: register the attributed definition once.
                self.register_lifecycle(index, lifecycle);
                return;
            } else {
                cst::i18n::tuir_arc_return_conflict(&name)
            };
            self.error(decl.line, decl.col, message);
            return;
        }
        self.register_lifecycle(self.module.functions.len(), lifecycle);
        self.module.functions.push(Function {
            external: body.is_none().then(|| tuir::ExternalSymbol {
                domain: "c".into(),
                link_name: link_name.clone(),
                calling_convention: "c".into(),
            }),
            linkage: if *is_static {
                tuir::Linkage::Internal
            } else if weak {
                tuir::Linkage::Weak
            } else {
                tuir::Linkage::External
            },
            name: link_name,
            signature,
            params: Vec::new(),
            blocks: Vec::new(),
            origin: Some(self.node_origin(decl.line, decl.col, decl.end_line, decl.end_col)),
        });
    }

    fn build_function(&mut self, decl: &AstDecl) {
        let AstDeclData::Function {
            params,
            body: Some(body),
            has_variadic,
            typed_variadic,
            param_array_bounds,
            ..
        } = &decl.data
        else {
            return;
        };
        let source_name = decl.name.as_deref().unwrap_or("<anonymous>");
        let function_id = self.function_index(source_name).unwrap();
        if source_name.contains("::") {
            self.module
                .debug_names
                .insert(function_id, source_name.to_owned());
        }
        // A later array bound can mutate or take the address of an earlier parameter.
        let addressable_prefix = param_array_bounds.last().map_or(0, |(index, _)| *index);
        let params = collect_params(params.as_deref());
        let addressable_body_params =
            !params.is_empty() && !self.emit_c && stmt_has_array_bound(body);
        // Parameters live in `names` as SSA values; a write (or its address)
        // needs a mutable alloca slot instead.
        let written_params = if params.is_empty() {
            HashSet::new()
        } else {
            stmt_written_params(body)
        };
        self.current_function_variadic = *has_variadic;
        self.current_fixed_params = params.iter().filter_map(|(_, name)| name.clone()).collect();
        let mut parameter_values = Vec::with_capacity(params.len());
        let mut names = HashMap::new();
        let signature = self.module.functions[function_id].signature.clone();
        for (index, ((ty, _), &ty_id)) in params.iter().zip(&signature.params).enumerate() {
            let value_id = self.module.add_value(Value {
                ty: ty_id,
                kind: ValueKind::Parameter {
                    function: function_id,
                    index,
                    noalias: ty.is_restrict
                        && ty.is_pointer
                        && !ty.is_array
                        && !ty.is_fn_ptr
                        && !ty.is_block
                        && matches!(self.module.types[ty_id], Type::Pointer(_)),
                },
                origin: Some(self.node_origin(decl.line, decl.col, decl.end_line, decl.end_col)),
            });
            if !self.emit_c && self.type_points_to_volatile(ty) {
                self.volatile_pointee_slots.insert(value_id);
            }
            parameter_values.push(value_id);
        }
        let typed_tail_params = typed_variadic.as_ref().map(|tail| {
            let element = self.param_type_id(&tail.par_type, decl.line, decl.col).unwrap();
            let pointer_ty = self.pointer_type(element);
            let count_ty = self.intern_type(Type::CULong);
            let pointer_id = self.module.add_value(Value {
                ty: pointer_ty,
                kind: ValueKind::Parameter {
                    function: function_id,
                    index: parameter_values.len(),
                    noalias: false,
                },
                origin: Some(self.node_origin(decl.line, decl.col, decl.end_line, decl.end_col)),
            });
            let count_id = self.module.add_value(Value {
                ty: count_ty,
                kind: ValueKind::Parameter {
                    function: function_id,
                    index: parameter_values.len() + 1,
                    noalias: false,
                },
                origin: Some(self.node_origin(decl.line, decl.col, decl.end_line, decl.end_col)),
            });
            parameter_values.push(pointer_id);
            parameter_values.push(count_id);
            (tail.name.clone(), pointer_id, count_id)
        });

        let name = self.module.functions[function_id].name.clone();
        let linkage = self.module.functions[function_id].linkage;
        let mut function = Function {
            external: None,
            linkage,
            name,
            signature,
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
        if let Some((tail_name, pointer, count)) = typed_tail_params {
            names.insert(tail_name.clone(), pointer);
            names.insert(format!("__tuzo_tail_count_{tail_name}"), count);
        }
        self.current_block = 0;
        self.control_targets.clear();
        self.label_blocks.clear();
        self.defined_labels.clear();
        self.goto_origins.clear();
        self.goto_cleanup_edges.clear();
        self.label_cleanup_states.clear();
        self.switch_labels.clear();
        let mut bounds = param_array_bounds.iter().peekable();
        for (index, (declared_type, name)) in params.iter().enumerate() {
            let parameter = function.params[index];
            let mut value = Operand::Value(parameter);
            let mut ty = function.signature.params[index];
            let Some(declared_type) = self.param_type_id(declared_type, decl.line, decl.col) else {
                return;
            };
            let mut element = match self.module.types[declared_type] {
                Type::Pointer(pointee) => pointee,
                _ => declared_type,
            };
            let mut dimensions = Vec::new();
            while let Some((inner, length)) = self.parameter_row(element) {
                dimensions.push(length);
                element = inner;
            }
            let mut counts = Vec::new();
            let mut bound_origin = None;
            while let Some((_, bound)) = bounds.next_if(|(i, _)| *i == index) {
                let Some(count) =
                    self.build_array_count(function_id, &mut function, bound, &names, &locals)
                else {
                    return;
                };
                counts.push(count);
                bound_origin = Some(bound);
            }
            let variable_row = !dimensions.is_empty();
            if variable_row {
                let Some(origin) = bound_origin else {
                    self.error(
                        decl.line,
                        decl.col,
                        "variable-length row parameter definition requires explicit bounds",
                    );
                    return;
                };
                let size_ty = self.intern_type(Type::CULong);
                for length in dimensions.into_iter().rev() {
                    let count = match length {
                        Some(length) => self.convert(
                            function_id,
                            &mut function,
                            Operand::I32(length),
                            size_ty,
                            origin,
                        ),
                        None => counts.pop(),
                    };
                    let Some(count) = count else {
                        self.error(
                            decl.line,
                            decl.col,
                            "variable-length row parameter definition requires explicit bounds",
                        );
                        return;
                    };
                    let row = self.module.add_type(Type::Opaque(format!(
                        "<vla-row:{}>",
                        self.module.types.len()
                    )));
                    self.variable_rows.insert(row, (element, count));
                    element = row;
                }
                ty = self.pointer_type(element);
                let Some(cast) = self.emit_ptr_cast(function_id, &mut function, value, ty, origin)
                else {
                    return;
                };
                value = cast;
            }
            if let Some(name) = name {
                if variable_row
                    || addressable_body_params
                    || written_params.contains(name)
                    || self.is_struct_value(ty)
                    || index < addressable_prefix
                {
                    let pointer = self.pointer_type(ty);
                    let block = self.current_block;
                    let index = function.blocks[block].instructions.len();
                    let origin = Some(self.synthetic_origin(decl.line, decl.col));
                    let slot = self.module.add_value(Value {
                        ty: pointer,
                        kind: ValueKind::Instruction {
                            function: function_id,
                            block,
                            index,
                        },
                        origin: origin.clone(),
                    });
                    if self.volatile_pointee_slots.contains(&parameter) {
                        self.volatile_pointee_slots.insert(slot);
                    }
                    let address = Operand::Value(slot);
                    function.blocks[block]
                        .instructions
                        .push(Instruction::Alloca {
                            result: slot,
                            element: ty,
                            align: None,
                            origin: origin.clone(),
                        });
                    function.blocks[block]
                        .instructions
                        .push(Instruction::Store {
                            volatile: false,
                            address: address.clone(),
                            value,
                            origin,
                        });
                    locals.insert(name.clone(), (address, ty));
                } else {
                    names.insert(name.clone(), function.params[index]);
                }
            }
        }
        if !self.build_stmt(
            function_id,
            &mut function,
            self.current_block,
            body,
            &mut names,
            &mut locals,
        ) {
            return;
        }
        if !self.finish_labels() || !self.resolve_goto_cleanup_edges(&mut function) {
            return;
        }
        if function.signature.result == 0
            && function.blocks[self.current_block].terminator.is_none()
        {
            function.blocks[self.current_block].terminator = Some(Terminator::Return(None));
            let mut origin = self.node_origin(body.line, body.col, body.end_line, body.end_col);
            origin.synthetic = true;
            function.blocks[self.current_block].terminator_origin = Some(origin);
        }
        // C11 5.1.2.2p3: reaching the `}` of `main` returns 0. Falling off the
        // end of any OTHER value-returning function is undefined behavior and
        // stays the "unterminated TUIR block" error below; `main` alone has a
        // defined fallthrough value. The async entry wrapper always returns
        // explicitly — this covers an ordinary synchronous `int main` with no
        // trailing `return`.
        if function.signature.result != 0
            && source_name == "main"
            && self.module.types[function.signature.result] == Type::CInt
            && function.blocks[self.current_block].terminator.is_none()
        {
            let zero = AstExpr {
                kind: AstExprKind::Int,
                expr_type: None,
                line: body.line,
                col: body.col,
                data: AstExprData::Int(0),
                end_line: body.end_line,
                end_col: body.end_col,
            };
            let Some(value) = self.build_expr(function_id, &mut function, &zero, &names, &locals)
            else {
                return;
            };
            function.blocks[self.current_block].terminator = Some(Terminator::Return(Some(value)));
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

    /// The line belongs to the author's own translation unit, not to text
    /// inlined from an `#import`ed header. C5a's eager rejection applies to
    /// the main file only; header declarations stay importable until used.
    fn is_main_unit_line(&self, line: usize) -> bool {
        let file = self.source_map.locate(line).0;
        file.is_empty() || file == self.filename
    }

    /// Resolve a declaration position to `(file, line, column)`. Header
    /// declarations are buffer-relative to the header parse and may come from a
    /// different file than the main source, so they resolve through the header
    /// map (`-emit-tuir` passes it; the legacy entry points may not).
    fn site_parts(&self, line: usize, col: usize, header: bool) -> (String, usize, usize) {
        let located = match (header, self.header_source_map) {
            (true, Some(map)) => Some(map.locate(line)),
            (true, None) => None,
            (false, _) => Some(self.source_map.locate(line)),
        };
        match located {
            Some((path, real)) => {
                let path = if path.is_empty() {
                    self.filename.clone()
                } else {
                    path
                };
                (path, real as usize, col)
            }
            None => (self.filename.clone(), line, col),
        }
    }

    fn site_label(&self, line: usize, col: usize, header: bool) -> String {
        let (path, real, col) = self.site_parts(line, col, header);
        format!("{path}:{real}:{col}")
    }

    fn origin(&self, line: usize, column: usize) -> SourceOrigin {
        if !self.header_static_stack.is_empty() {
            if let Some(map) = self.header_source_map {
                let (path, real_line) = map.locate(line);
                let path = if path.is_empty() {
                    self.filename.clone()
                } else {
                    path
                };
                return SourceOrigin::new(&path, real_line, column.max(1) as u32);
            }
        }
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
        if !self.header_static_stack.is_empty() {
            if let Some(map) = self.header_source_map {
                let span = map.span_from_node(
                    (line as u32, column as u32),
                    (end_line as u32, end_column as u32),
                );
                origin.synthetic |= end_line == 0 || end_column == 0 || span.is_synthetic();
                return origin;
            }
        }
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

    fn check_static_assert(
        &mut self,
        condition: &AstExpr,
        scope: Option<ConstantScope<'_>>,
    ) -> bool {
        let value = self
            .constant_value_in(condition, scope)
            .and_then(|(value, _)| match value {
                ConstantValue::Integer(value) => Some(value),
                ConstantValue::Float(_) | ConstantValue::Quad(_) | ConstantValue::X87(_) | ConstantValue::Null => None,
            });
        match value {
            Some(value) if value != 0 => true,
            value => {
                let message = if value.is_some() {
                    "static assertion failed"
                } else {
                    "unsupported constant expression in static assertion"
                };
                self.error(condition.line, condition.col, message);
                false
            }
        }
    }

    /// One C declaration statement, including comma declarators (the AST
    /// chains them through `AstDeclData::Variable::next`, where a continuation
    /// keeps `var_type: None` and shares the head's type). C3c opens
    /// aggregate/string initializers, `extern` and `static` locals.
    // Clang clang/lib/Sema/SemaDecl.cpp, CheckEnumConstant: evaluate each initializer as an ICE.
    fn resolve_enum_values(
        &mut self,
        decl: &AstDecl,
        scope: Option<ConstantScope<'_>>,
    ) -> Option<()> {
        let AstDeclData::Enum {
            members,
            values,
            underlying,
            ..
        } = &decl.data
        else {
            return None;
        };
        let mut resolved = Vec::with_capacity(values.len());
        for (member, expr) in members.iter().zip(values) {
            let (value, fallback) = if let AstExprData::Int(value) = expr.data {
                (i128::from(value), enum_constant_type(&[i128::from(value)]))
            } else {
                let constant = self
                    .constexpr_integer_operands(expr, scope)
                    .then(|| self.constant_value_in(expr, scope))
                    .flatten();
                let Some((ConstantValue::Integer(value), ty)) = constant else {
                    self.error(
                        expr.line,
                        expr.col,
                        "enumerator value is not an integer constant expression",
                    );
                    return None;
                };
                (value, self.module.types[ty].clone())
            };
            if let Some(base) = underlying.as_deref() {
                let ty = self.type_id(Some(base), expr.line, expr.col)?;
                let base = &self.module.types[ty];
                let numeric = if fallback.is_unsigned_integer_kind() {
                    value as u64 as i128
                } else {
                    value as i128
                };
                let fits = if *base == Type::Bool {
                    (0..=1).contains(&numeric)
                } else {
                    integer_shape(base, self.data_model).is_some_and(|(_, bits, unsigned)| {
                        let limit = 1i128 << (if unsigned { bits } else { bits - 1 }).min(65);
                        let min = if unsigned { 0 } else { -limit };
                        (min..limit).contains(&numeric)
                    })
                };
                if !fits {
                    self.error(
                        expr.line,
                        expr.col,
                        "enumerator value is not representable in its underlying type",
                    );
                    return None;
                }
            }
            let constant = EnumConstant {
                value,
                underlying: underlying.as_deref().cloned(),
                fallback,
            };
            if scope.is_some() {
                self.local_enum_scopes
                    .last_mut()
                    .unwrap()
                    .constants
                    .insert(member.clone(), constant);
            } else {
                self.enum_constants.insert(member.clone(), constant);
            }
            resolved.push(value);
        }
        let fallback = enum_constant_type(&resolved);
        for member in members {
            let constants = if scope.is_some() {
                &mut self.local_enum_scopes.last_mut().unwrap().constants
            } else {
                &mut self.enum_constants
            };
            constants.get_mut(member).unwrap().fallback = fallback.clone();
        }
        if let Some(tag) = &decl.name {
            let info = EnumInfo {
                underlying: underlying.as_deref().cloned(),
                fallback,
            };
            if scope.is_some() {
                self.local_enum_scopes
                    .last_mut()
                    .unwrap()
                    .tags
                    .insert(tag.clone(), info);
            } else {
                self.enums.insert(tag.clone(), info);
            }
        }
        Some(())
    }

    fn local_enum_constant(&self, name: &str) -> Option<&EnumConstant> {
        self.local_enum_scopes
            .iter()
            .rev()
            .find_map(|scope| scope.constants.get(name))
    }

    fn build_local_decl(
        &mut self,
        function_id: usize,
        function: &mut Function,
        decl: &AstDecl,
        inherited: Option<&AstType>,
        captured_typeof: Option<usize>,
        names: &mut HashMap<String, tuir::ValueId>,
        locals: &mut HashMap<String, (Operand, usize)>,
    ) -> bool {
        if !self.emit_c {
            if let AstDeclData::RawLine(text) = &decl.data {
                if let Some(body) = pragma_body(text) {
                    if is_pack_pragma(body) {
                        self.error(
                            decl.line,
                            decl.col,
                            "block-scope `#pragma pack` is outside the TUIR LLVM slice",
                        );
                        return false;
                    }
                    if matches!(
                        body.split_ascii_whitespace().collect::<Vec<_>>().as_slice(),
                        ["clang", "diagnostic", "push" | "pop"]
                            | ["GCC", "diagnostic", "push" | "pop"]
                    ) {
                        return true;
                    }
                }
            }
        }
        if !self.emit_c {
            if let AstDeclData::Aggregate {
                fields,
                is_union,
                is_forward,
            } = &decl.data
            {
                let Some(name) = decl.name.as_ref() else {
                    self.error(
                        decl.line,
                        decl.col,
                        "block-scope record declaration requires a tag",
                    );
                    return false;
                };
                // Clang SemaDecl.cpp, Sema::ActOnTag: definitions and standalone forward declarations bind in the current scope.
                let scope = self
                    .local_enum_scopes
                    .last_mut()
                    .expect("local declaration scope");
                if scope.tags.contains_key(name) {
                    self.error(
                        decl.line,
                        decl.col,
                        format!("record tag `{name}` redeclared with a different kind"),
                    );
                    return false;
                }
                let (canonical, declared_union) = scope
                    .record_tags
                    .entry(name.clone())
                    .or_insert_with(|| {
                        (
                            format!("__tuzo.local.record.{}.{}", self.structs.len(), name),
                            *is_union,
                        )
                    })
                    .clone();
                if declared_union != *is_union {
                    self.error(
                        decl.line,
                        decl.col,
                        format!("record tag `{name}` redeclared with a different kind"),
                    );
                    return false;
                }
                if *is_forward {
                    self.structs
                        .entry(canonical)
                        .or_insert(StructDef::Incomplete);
                    return true;
                }
                if matches!(self.structs.get(&canonical), Some(StructDef::Fields(_))) {
                    self.error(
                        decl.line,
                        decl.col,
                        format!("redefinition of record tag `{name}`"),
                    );
                    return false;
                }
                let info = match collect_record(decl, fields, *is_union, false, &mut self.structs) {
                    Ok(info) => info,
                    Err(reason) => {
                        self.error(decl.line, decl.col, reason);
                        return false;
                    }
                };
                self.structs.insert(canonical, StructDef::Fields(info));
                return self
                    .struct_type_id(name, decl.line, decl.col, false)
                    .is_some();
            }
        }
        if let AstDeclData::Enum {
            members, values, ..
        } = &decl.data
        {
            if !self.emit_c
                && decl.name.as_ref().is_some_and(|name| {
                    self.local_enum_scopes
                        .last()
                        .is_some_and(|scope| scope.record_tags.contains_key(name))
                })
            {
                let name = decl.name.as_deref().unwrap();
                self.error(
                    decl.line,
                    decl.col,
                    format!("enum tag `{name}` redeclared with a different kind"),
                );
                return false;
            }
            if self.c23
                && !self.emit_c
                && values
                    .iter()
                    .any(|v| !matches!(v.data, AstExprData::Int(_)))
            {
                if self
                    .resolve_enum_values(
                        decl,
                        Some(ConstantScope {
                            names,
                            locals,
                            initializing: None,
                        }),
                    )
                    .is_none()
                {
                    return false;
                }
                for member in members {
                    names.remove(member);
                    locals.remove(member);
                }
                return true;
            }
            if let Some(value) = values
                .iter()
                .find(|value| !matches!(value.data, AstExprData::Int(_)))
            {
                self.error(
                    value.line,
                    value.col,
                    "block-scope enumerator requires a folded integer constant",
                );
                return false;
            }
            let declarations = std::slice::from_ref(decl);
            // Clang SemaDecl.cpp ActOnEnumConstant binds enumerators in the enclosing block.
            let scope = self
                .local_enum_scopes
                .last_mut()
                .expect("local declaration requires a scope");
            scope.tags.extend(collect_enums(declarations));
            scope.constants.extend(collect_enum_constants(declarations));
            for member in members {
                names.remove(member);
                locals.remove(member);
            }
            return true;
        }
        if let AstDeclData::StaticAssert { condition, .. } = &decl.data {
            return self.check_static_assert(
                condition,
                Some(ConstantScope {
                    names,
                    locals,
                    initializing: None,
                }),
            );
        }
        if let AstDeclData::Typedef {
            aliased_type: Some(ty),
            ..
        } = &decl.data
        {
            if ty.is_array || self.local_array_typedef(ty).is_some() {
                return self
                    .build_local_array_typedef(function_id, function, decl, ty, names, locals)
                    .is_some();
            }
            let Some(name) = decl.name.as_deref() else {
                self.error(decl.line, decl.col, cst::i18n::tuir_local_name());
                return false;
            };
            if let Some(attribute) =
                definition_attribute_capability(&decl.attributes, &decl.std_attributes, false)
            {
                self.error(
                    decl.line,
                    decl.col,
                    format!("local typedef `{name}` carries unsupported attribute {attribute}"),
                );
                return false;
            }
            let Some(id) = self.storage_type_id(ty, decl.line, decl.col) else {
                return false;
            };
            let lowered = &self.module.types[id];
            if !(lowered.is_c_integer()
                || lowered.is_float()
                || matches!(lowered, Type::Bool | Type::Nullptr)
                || self.outcome_owner_type(id).is_some())
                || self.type_is_volatile(ty)
            {
                self.error(decl.line, decl.col, "unsupported local scalar typedef type");
                return false;
            }
            // Clang SemaDecl.cpp, getTypeName: a typedef binds in the declaration's scope.
            self.scope_cleanups.push(ScopeCleanup {
                function: function_id,
                action: CleanupAction::LocalTypedef {
                    name: name.to_owned(),
                    ty: id,
                    array: false,
                    variable: false,
                },
            });
            return true;
        }
        let AstDeclData::Variable {
            var_type,
            init,
            is_block_qual,
            is_weak,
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
            self.error(decl.line, decl.col, cst::i18n::tuir_local_name());
            return false;
        };
        if self.emit_c && self.local_arc && !self.noarc_region && *is_weak && !*is_block_qual {
            self.error(
                decl.line,
                decl.col,
                "weak locals are outside the TUIR local ARC slice",
            );
            return false;
        }
        // C5a: layout/linkage attributes on a local storage definition are
        // named capabilities. A block-scope `extern` declaration is emitted by
        // another TU, so its attributes stay bypassed.
        if !(*is_extern && init.is_none()) {
            if let Some(attribute) = definition_attribute_capability(
                &decl
                    .attributes
                    .iter()
                    .filter(|attr| {
                        self.emit_c || *is_block_qual || local_alignment_argument(attr).is_none()
                    })
                    .cloned()
                    .collect::<Vec<_>>(),
                &decl.std_attributes,
                false,
            ) {
                self.error(
                    decl.line,
                    decl.col,
                    format!(
                        "local `{name}` carries attribute {attribute}, which is outside the TUIR C5 capability fence"
                    ),
                );
                return false;
            }
        }
        let ty_ast = var_type.as_deref().or(inherited);
        let pattern_subject = name == "__tuzo_sw" && decl.end_line == 0;
        let ty_ast = if (pattern_subject || (self.checked_eh && name.starts_with("__tuzo_eh_")))
            && ty_ast.is_some_and(|ty| ty.name.as_deref() == Some("__auto_type"))
        {
            let Some(expr) = init.as_deref() else {
                unreachable!()
            };
            let direct_result = match &without_parens(expr).data {
                AstExprData::FuncCall {
                    name, callee: None, ..
                } if !locals.contains_key(name) && !names.contains_key(name) => self
                    .function_index(name)
                    .map(|index| self.module.functions[index].signature.result),
                _ => None,
            };
            if !pattern_subject {
                if let Some(ty) = direct_result.filter(|ty| self.is_object_pointer(*ty)) {
                    return self.build_automatic_local(
                        function_id,
                        function,
                        decl,
                        name,
                        ty_ast.unwrap(),
                        Some(expr),
                        names,
                        locals,
                        Some(ty),
                    );
                }
            }
            if pattern_subject
                || direct_result.is_some()
                || expr.expr_type.is_none()
                || matches!(expr.data, AstExprData::Ternary { .. })
            {
                let source = self.current_block;
                let Some(value) = self.build_expr(function_id, function, expr, names, locals)
                else {
                    return false;
                };
                let ty = self.module.operand_type(&value).unwrap();
                let Some(address) = self.emit_alloca_in(function_id, function, source, ty, expr)
                else {
                    return false;
                };
                self.emit_store(function_id, function, address.clone(), value, expr);
                locals.insert(name.to_string(), (address, ty));
                return true;
            }
            expr.expr_type.as_deref()
        } else {
            ty_ast
        };
        let Some(ty_ast) = ty_ast else {
            self.error(
                decl.line,
                decl.col,
                "missing type is outside the TUIR minimum slice",
            );
            return false;
        };

        if *is_block_qual {
            let ty = if ty_ast.is_array {
                // Clang SemaExpr.cpp::captureInBlock rejects arrays; this is a Tuzo extension.
                let scope = ConstantScope {
                    names,
                    locals,
                    initializing: None,
                };
                let Some((fixed, bounds)) =
                    self.resolve_array_bounds(ty_ast, scope, ArrayBounds::Local)
                else {
                    return false;
                };
                let array = fixed.as_ref().unwrap_or(ty_ast);
                if init.is_some()
                    || !bounds.is_empty()
                    || self.array_has_vla_element(array)
                    || array.subtype.as_deref().is_none_or(|element| {
                        element.is_array
                            || element.is_const
                            || element.is_volatile
                            || element.is_atomic
                            || element.is_atomic_type
                    })
                {
                    self.error(decl.line, decl.col, "`__block` arrays require a fixed length, arithmetic elements, and no initializer");
                    return false;
                }
                self.object_type_id(array, None, decl.line, decl.col)
            } else {
                self.type_id(Some(ty_ast), decl.line, decl.col)
            };
            let Some(ty) = ty else { return false };
            let object = self.class_of_type_id(ty).is_some();
            let payload = match self.module.types[ty] {
                Type::Array { element, .. } if ty_ast.is_array => element,
                _ => ty,
            };
            if *is_static
                || *is_extern
                || (*is_weak && !object)
                || self.emit_c
                || function.name.starts_with("tuzo_async_state_")
                || ty_ast.is_const
                || ty_ast.is_volatile
                || ty_ast.is_atomic
                || ty_ast.is_atomic_type
                || decl
                    .attributes
                    .iter()
                    .any(|attr| attr == "__tuzo_thread_local")
                || matches!(
                    decl.data,
                    AstDeclData::Variable {
                        is_constexpr: true,
                        ..
                    }
                )
                || (object && !*is_weak && self.local_arc && self.noarc_region)
                || (!object
                    && (matches!(self.module.types[payload], Type::Pointer(_))
                        || block_capture_size_align(&self.module.types[payload]).is_none()))
            {
                let message = if ty_ast.is_array {
                    "`__block` arrays require an ordinary automatic array of arithmetic elements in the TUIR LLVM slice"
                } else if object {
                    "object `__block` requires an ordinary automatic variable; strong object `__block` is outside the TUIR slice in ARC @noarc regions"
                } else {
                    "`__block` requires an ordinary automatic arithmetic scalar in the TUIR LLVM slice"
                };
                self.error(decl.line, decl.col, message);
                return false;
            }
            if self
                .build_block_byref_local(
                    function_id,
                    function,
                    decl,
                    name,
                    ty,
                    *is_weak,
                    init.as_deref(),
                    names,
                    locals,
                )
                .is_none()
            {
                return false;
            }
            return next.as_deref().is_none_or(|next| {
                self.build_local_decl(function_id, function, next, Some(ty_ast), captured_typeof, names, locals)
            });
        }

        if *is_weak && !self.emit_c {
            let Some(ty) = self.object_type_id(ty_ast, init.as_deref(), decl.line, decl.col) else {
                return false;
            };
            if *is_static
                || *is_extern
                || self.class_of_type_id(ty).is_none()
                || function.name.starts_with("tuzo_async_state_")
                || ty_ast.is_volatile
                || ty_ast.is_atomic
                || ty_ast.is_atomic_type
                || decl
                    .attributes
                    .iter()
                    .any(|attr| attr == "__tuzo_thread_local")
            {
                self.error(
                    decl.line,
                    decl.col,
                    "weak locals require an ordinary automatic object pointer in TUIR",
                );
                return false;
            }
            if self
                .build_weak_local(
                    function_id,
                    function,
                    decl,
                    name,
                    ty,
                    init.as_deref(),
                    names,
                    locals,
                )
                .is_none()
            {
                return false;
            }
            return next.as_deref().is_none_or(|next| {
                self.build_local_decl(function_id, function, next, Some(ty_ast), captured_typeof, names, locals)
            });
        }

        if let Some(row) = ty_ast
            .subtype
            .as_deref()
            .filter(|row| ty_ast.is_pointer && row.is_array)
        {
            let scope = ConstantScope {
                names,
                locals,
                initializing: None,
            };
            let Some((fixed_row, runtime_bounds)) =
                self.resolve_array_bounds(row, scope, ArrayBounds::Local)
            else {
                return false;
            };
            let row = fixed_row.as_ref().unwrap_or(row);
            if !runtime_bounds.is_empty() || self.array_has_vla_element(row) {
                if *is_static
                    || *is_extern
                    || ty_ast.is_volatile
                    || ty_ast.is_atomic
                    || ty_ast.is_atomic_type
                    || self.emit_c
                    || self.vla_lifetime_unsupported(function)
                    || matches!(
                        decl.data,
                        AstDeclData::Variable {
                            is_constexpr: true,
                            ..
                        }
                    )
                {
                    self.error(decl.line, decl.col, "variable-length array pointers require ordinary automatic locals in the TUIR LLVM slice");
                    return false;
                }
                let origin = Self::array_decl_origin(decl, name);
                let Some((element, count)) = self.build_variable_array_shape(
                    function_id,
                    function,
                    row,
                    &runtime_bounds,
                    names,
                    locals,
                    &origin,
                ) else {
                    return false;
                };
                let row = self.register_variable_array_type(element, count);
                let pointer = self.pointer_type(row);
                self.scope_cleanups.push(ScopeCleanup {
                    function: function_id,
                    action: CleanupAction::VariableRow(row),
                });
                if !self.build_automatic_local(
                    function_id,
                    function,
                    decl,
                    name,
                    ty_ast,
                    init.as_deref(),
                    names,
                    locals,
                    Some(pointer),
                ) {
                    return false;
                }
                return next.as_deref().is_none_or(|next| {
                    self.build_local_decl(function_id, function, next, Some(ty_ast), captured_typeof, names, locals)
                });
            }
            if let Some(row) = fixed_row {
                let mut fixed = ty_ast.clone();
                fixed.subtype = Some(Box::new(row));
                let mut fixed_decl = decl.clone();
                if let AstDeclData::Variable { var_type, .. } = &mut fixed_decl.data {
                    *var_type = Some(Box::new(fixed));
                }
                return self.build_local_decl(
                    function_id,
                    function,
                    &fixed_decl,
                    inherited,
                    captured_typeof,
                    names,
                    locals,
                );
            }
        }

        if let Some(row) = ty_ast
            .subtype
            .as_deref()
            .filter(|_| ty_ast.is_pointer && !ty_ast.is_array && !ty_ast.is_fn_ptr)
            .and_then(|ty| self.local_array_typedef(ty))
            .filter(|row| self.variable_rows.contains_key(row))
        {
            if *is_static
                || *is_extern
                || ty_ast.is_volatile
                || ty_ast.is_atomic
                || ty_ast.is_atomic_type
                || matches!(
                    decl.data,
                    AstDeclData::Variable {
                        is_constexpr: true,
                        ..
                    }
                )
            {
                self.error(decl.line, decl.col, "variable-length array pointers require ordinary automatic locals in the TUIR LLVM slice");
                return false;
            }
            let pointer = self.pointer_type(row);
            if !self.build_automatic_local(
                function_id,
                function,
                decl,
                name,
                ty_ast,
                init.as_deref(),
                names,
                locals,
                Some(pointer),
            ) {
                return false;
            }
            self.scope_cleanups.push(ScopeCleanup {
                function: function_id,
                action: CleanupAction::VariableRowAliasPointer {
                    line: decl.line,
                    col: decl.col,
                },
            });
            return next.as_deref().is_none_or(|next| {
                self.build_local_decl(function_id, function, next, Some(ty_ast), captured_typeof, names, locals)
            });
        }

        let mut typeof_base = ty_ast;
        let mut arrays = Vec::new();
        let mut unsupported_qualifier = false;
        while typeof_base.is_array && !typeof_base.is_fn_ptr && typeof_base.typeof_expr.is_none() {
            let Some(element) = typeof_base.subtype.as_deref() else {
                break;
            };
            unsupported_qualifier |=
                typeof_base.is_volatile || typeof_base.is_atomic || typeof_base.is_atomic_type;
            arrays.push(typeof_base);
            typeof_base = element;
        }
        let mut pointer_depth = 0;
        let mut outer_pointer_volatile = false;
        while typeof_base.is_pointer
            && !typeof_base.is_array
            && !typeof_base.is_fn_ptr
            && !typeof_base.is_block
            && typeof_base.typeof_expr.is_none()
        {
            let Some(pointee) = typeof_base.subtype.as_deref() else {
                break;
            };
            // Clang CGExpr.cpp, EmitLoadOfScalar and EmitStoreOfScalar: the outer pointer's qualifier applies to its storage accesses.
            let outer_pointer = pointer_depth == 0 && arrays.is_empty();
            outer_pointer_volatile |= outer_pointer && typeof_base.is_volatile;
            unsupported_qualifier |= typeof_base.is_atomic || typeof_base.is_atomic_type
                || (!outer_pointer && typeof_base.is_volatile);
            pointer_depth += 1;
            typeof_base = pointee;
        }
        let mut captured_typeof = captured_typeof;
        let mut typeof_dimensions = None;
        if let Some(operand) = typeof_base.typeof_type.as_deref().filter(|_| captured_typeof.is_none()) {
            let pointer = operand.is_pointer && !operand.is_array && !operand.is_fn_ptr;
            let row = if pointer { operand.subtype.as_deref() } else { Some(operand) };
            if let Some(row) = row {
                let scope = ConstantScope { names, locals, initializing: None };
                let Some((fixed, bounds)) = self.resolve_array_bounds(row, scope, ArrayBounds::Local) else {
                    return false;
                };
                let row = fixed.as_ref().unwrap_or(row);
                let saved = self.local_array_typedef(row).filter(|ty| self.variable_rows.contains_key(ty));
                if saved.is_some() || !bounds.is_empty() || self.array_has_vla_element(row) {
                    if self.emit_c || *is_static || *is_extern || self.vla_lifetime_unsupported(function)
                        || decl.attributes.iter().any(|attr| attr == "__tuzo_thread_local")
                        || matches!(decl.data, AstDeclData::Variable { is_constexpr: true, .. })
                    {
                        self.error(decl.line, decl.col, "variably modified `typeof` requires automatic storage in the TUIR LLVM slice");
                        return false;
                    }
                    // Clang CodeGenFunction.cpp, EmitVariablyModifiedType: capture new bounds once per type specifier.
                    let row = if let Some(saved) = saved {
                        saved
                    } else {
                        let origin = Self::array_decl_origin(decl, name);
                        if !arrays.is_empty() {
                            let Some((fixed, _)) = self.resolve_array_bounds(ty_ast, scope, ArrayBounds::Local) else {
                                return false;
                            };
                            let Some(dimensions) = self.build_typeof_array_dimensions(
                                function_id, function, fixed.as_ref().unwrap_or(ty_ast), names, locals, &origin,
                            ) else {
                                return false;
                            };
                            typeof_dimensions = Some(dimensions);
                        }
                        let Some((element, count)) = self.build_variable_array_shape(
                            function_id, function, row, &bounds, names, locals, &origin,
                        ) else {
                            return false;
                        };
                        self.register_variable_array_type(element, count)
                    };
                    captured_typeof = Some(if pointer { self.pointer_type(row) } else { row });
                }
            }
        }
        let typeof_operand = typeof_base.typeof_expr.as_deref();
        let direct_vla = typeof_operand
            .and_then(|expr| self.variable_array_object(expr, locals))
            .map(|array| array.ty);
        let operand_type = captured_typeof.or(direct_vla).or_else(|| {
            typeof_operand.and_then(|expr| self.unevaluated_operand_type(expr, names, locals))
        });
        let operand_vla = operand_type.filter(|ty| self.variable_rows.contains_key(ty));
        let operand_vm_pointer = operand_vla.is_none()
            && operand_type.is_some_and(|ty| self.has_variable_array_type(ty));
        let typeof_vm_pointer = operand_vm_pointer || (operand_vla.is_some() && pointer_depth != 0);
        let typeof_vla = operand_vla.filter(|_| pointer_depth == 0);
        let mut resolved_type = if operand_vla.is_some() || operand_vm_pointer {
            if unsupported_qualifier
                || typeof_base.is_pointer
                || typeof_base.is_array
                || typeof_base.is_atomic
                || typeof_base.is_atomic_type
                || typeof_base.is_volatile
            {
                self.error(
                    decl.line,
                    decl.col,
                    "derived or qualified `typeof` VLA declarations are outside the TUIR slice",
                );
                return false;
            }
            if typeof_vla.is_some() {
                None
            } else {
                let mut ty = operand_type.unwrap();
                for _ in 0..pointer_depth {
                    ty = self.pointer_type(ty);
                }
                Some(ty)
            }
        } else if let Some(operand) = typeof_operand {
            if unsupported_qualifier
                || outer_pointer_volatile
                || typeof_base.is_pointer
                || typeof_base.is_array
                || typeof_base.is_atomic
                || typeof_base.is_atomic_type
                || typeof_base.is_volatile
            {
                self.error(
                    decl.line,
                    decl.col,
                    "derived expression `typeof` declarations are outside the TUIR slice",
                );
                return false;
            }
            let Some(ty) = operand_type else {
                self.error(
                    decl.line,
                    decl.col,
                    "local `typeof` requires an unevaluated operand with a known type",
                );
                return false;
            };
            let mut ty = if typeof_base.typeof_unqual {
                self.module.atomic_element(ty).unwrap_or(ty)
            } else {
                ty
            };
            if matches!(
                self.module.types[ty],
                Type::Void | Type::Opaque(_) | Type::VaList
            ) || (!typeof_base.typeof_unqual
                && without_parens(operand)
                    .expr_type
                    .as_deref()
                    .is_some_and(|ty| ty.is_volatile))
            {
                self.error(
                    decl.line,
                    decl.col,
                    "local `typeof` operand has an unsupported object type",
                );
                return false;
            }
            for _ in 0..pointer_depth {
                ty = self.pointer_type(ty);
            }
            if arrays.is_empty() {
                Some(ty)
            } else {
                if arrays
                    .iter()
                    .any(|node| node.array_size <= 0 || node.array_size_name.is_some())
                    || matches!(self.module.types[ty], Type::Atomic(_) | Type::Function(_))
                {
                    self.error(decl.line, decl.col, "expression `typeof` arrays require literal bounds and supported element types");
                    return false;
                }
                let Some(ty) = self.wrap_array_declarators(&arrays, ty, None, decl.line, decl.col)
                else {
                    return false;
                };
                Some(ty)
            }
        } else {
            None
        };

        let scope = ConstantScope {
            names,
            locals,
            initializing: None,
        };
        let Some((fixed_type, runtime_bound)) =
            self.resolve_array_bounds(ty_ast, scope, ArrayBounds::Local)
        else {
            return false;
        };
        let ty_ast = fixed_type.as_ref().unwrap_or(ty_ast);
        let runtime_pointer_array = typeof_vm_pointer && !arrays.is_empty() && !runtime_bound.is_empty();
        if typeof_vm_pointer && !arrays.is_empty() && !runtime_pointer_array {
            // Clang CodeGenFunction.cpp, EmitVariablyModifiedType: carry the VLA bound through pointer and constant-array layers.
            let fixed_arrays: Vec<_> = std::iter::successors(Some(ty_ast), |ty| ty.subtype.as_deref())
                .take(arrays.len())
                .collect();
            if !runtime_bound.is_empty() || fixed_arrays.iter().any(|node| node.array_size <= 0 || node.array_size_name.is_some()) {
                self.error(decl.line, decl.col, "arrays of variably modified `typeof` pointers require fixed bounds in TUIR");
                return false;
            }
            let Some(ty) = self.wrap_array_declarators(
                &fixed_arrays, resolved_type.unwrap(), None, decl.line, decl.col,
            ) else {
                return false;
            };
            resolved_type = Some(ty);
        }
        if typeof_vm_pointer
            && (*is_static
                || *is_extern
                || self.emit_c
                || self.vla_lifetime_unsupported(function)
                || decl.attributes.iter().any(|attr| attr == "__tuzo_thread_local")
                || matches!(decl.data, AstDeclData::Variable { is_constexpr: true, .. }))
        {
            self.error(decl.line, decl.col, "variably modified expression `typeof` requires automatic storage in the TUIR LLVM slice");
            return false;
        }
        if runtime_pointer_array && typeof_dimensions.is_none() {
            // Clang CodeGenFunction.cpp, EmitVariablyModifiedType: outer bounds precede the operand.
            let origin = Self::array_decl_origin(decl, name);
            typeof_dimensions = self.build_typeof_array_dimensions(
                function_id, function, ty_ast, names, locals, &origin,
            );
            if typeof_dimensions.is_none() {
                return false;
            }
        }
        // Clang CodeGenFunction.cpp, EmitVariablyModifiedType: evaluate operand effects, not captured bounds.
        if let Some(operand) = typeof_operand {
            if operand_vla.is_some() {
                if typeof_vm_pointer && direct_vla.is_none()
                    && self.build_lvalue(function_id, function, operand, names, locals).is_none()
                {
                    return false;
                }
            } else if typeof_vm_pointer
                && !self.build_discarded_expr(function_id, function, operand, names, locals)
            {
                return false;
            }
        }
        let saved_row = typeof_vla
            .or_else(|| self.local_array_typedef(ty_ast))
            .and_then(|ty| {
                let (element, count) = self.variable_rows.get(&ty)?;
                Some((ty, *element, count.clone()))
            });
        let handled = if saved_row.is_some()
            || !runtime_bound.is_empty()
            || self.array_has_vla_element(ty_ast)
        {
            let empty_init = init.as_deref().filter(|expr| {
                self.c23 && matches!(&expr.data, AstExprData::InitList(items) if items.is_empty())
            });
            if init.is_some() && empty_init.is_none() {
                self.error(
                    decl.line,
                    decl.col,
                    "variable-length arrays only support an empty initializer in C23",
                );
                return false;
            }
            if *is_static
                || *is_extern
                || (resolved_type.is_some() && !runtime_pointer_array)
                || ty_ast.is_volatile
                || ty_ast.is_atomic
                || ty_ast.is_atomic_type
                || decl
                    .attributes
                    .iter()
                    .any(|attr| attr == "__tuzo_thread_local")
                || matches!(
                    decl.data,
                    AstDeclData::Variable {
                        is_constexpr: true,
                        ..
                    }
                )
            {
                self.error(
                    decl.line,
                    decl.col,
                    "variable-length array declaration is outside the TUIR automatic storage slice",
                );
                return false;
            }
            if self.emit_c {
                self.error(
                    decl.line,
                    decl.col,
                    "variable-length arrays require the TUIR LLVM backend",
                );
                return false;
            }
            if self.vla_lifetime_unsupported(function) {
                self.error(
                    decl.line,
                    decl.col,
                    "variable-length arrays are outside the TUIR async slice",
                );
                return false;
            }
            let origin = Self::array_decl_origin(decl, name);
            let (element, count, ty) = if runtime_pointer_array {
                let mut row = resolved_type.unwrap();
                let mut dimensions = typeof_dimensions.unwrap().into_iter();
                let count = dimensions.next().unwrap();
                for dimension in dimensions.rev() {
                    row = self.register_variable_array_type(row, dimension);
                }
                let ty = self.register_variable_array_type(row, count.clone());
                (row, count, ty)
            } else if let Some((ty, element, count)) = saved_row {
                let (mut element, mut count, mut ty) = (element, count, ty);
                if typeof_vla.is_some() {
                    // Clang CodeGenFunction.cpp, EmitVariablyModifiedType: outer declarator bounds precede operand effects.
                    let Some(dimensions) = typeof_dimensions.or_else(|| {
                        self.build_typeof_array_dimensions(function_id, function, ty_ast, names, locals, &origin)
                    }) else {
                        return false;
                    };
                    if let Some(operand) = typeof_operand.filter(|_| direct_vla.is_none()) {
                        if self.build_lvalue(function_id, function, operand, names, locals).is_none() {
                            return false;
                        }
                    }
                    for dimension in dimensions.into_iter().rev() {
                        element = ty;
                        count = dimension;
                        ty = self.register_variable_array_type(element, count.clone());
                    }
                }
                (element, count, ty)
            } else {
                let Some((element, count)) = self.build_variable_array_shape(
                    function_id,
                    function,
                    ty_ast,
                    &runtime_bound,
                    names,
                    locals,
                    &origin,
                ) else {
                    return false;
                };
                let ty = self.register_variable_array_type(element, count.clone());
                (element, count, ty)
            };
            let Some((storage_element, storage_count)) =
                self.flatten_variable_array(function_id, function, element, count, &origin)
            else {
                return false;
            };
            let Some(align) = self.local_alignment(
                decl,
                storage_element,
                ConstantScope {
                    names,
                    locals,
                    initializing: None,
                },
            ) else {
                return false;
            };
            let array = VariableArrayObject {
                ty,
                storage_element,
                storage_count: storage_count.clone(),
            };
            let address = self.allocate_variable_array(
                function_id,
                function,
                decl,
                name,
                array,
                element,
                names,
                locals,
                align,
            );
            if let Some(init) = empty_init {
                // Clang CodeGenFunction.cpp, EmitNullInitialization: zero the captured VLA extent in bytes.
                let Some(size) =
                    self.emit_size_instruction(function_id, function, init, storage_element, true)
                else {
                    return false;
                };
                let size_ty = self.intern_type(Type::CULong);
                let Some(bytes) = self.emit_int_bin(
                    function_id,
                    function,
                    IntBinOp::Mul,
                    storage_count,
                    size,
                    size_ty,
                    init,
                ) else {
                    return false;
                };
                if self
                    .emit_zero_fill(function_id, function, init, address, bytes)
                    .is_none()
                {
                    return false;
                }
            }
            true
        } else if *is_extern && resolved_type.is_some() {
            self.error(
                decl.line,
                decl.col,
                "block-scope extern with expression `typeof` is outside the TUIR slice",
            );
            false
        } else if *is_extern {
            if ty_ast.is_atomic || ty_ast.is_atomic_type
                || self.globals.get(name).is_some_and(|entry| {
                    matches!(&self.module.globals[entry.index].data,
                        tuir::GlobalData::Symbol(symbol) if self.module.atomic_element(symbol.ty).is_some())
                })
            {
                self.error(decl.line, decl.col, "block-scope extern `_Atomic` declarations are outside the TUIR C5c slice");
                false
            } else if init.is_some() {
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
                self.register_file_global(decl, Some(ty_ast), None, false, true, false);
                self.errors.len() == before
            }
        } else if *is_static {
            self.build_static_local_decl(
                function_id,
                function,
                decl,
                name,
                ty_ast,
                init.as_deref(),
                names,
                locals,
                resolved_type,
            )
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
                resolved_type,
            )
        };
        if !handled {
            return false;
        }
        if typeof_vm_pointer {
            self.scope_cleanups.push(ScopeCleanup {
                function: function_id,
                action: CleanupAction::VariableRowAliasPointer {
                    line: decl.line,
                    col: decl.col,
                },
            });
        }
        match next {
            Some(next) => {
                self.build_local_decl(function_id, function, next, Some(ty_ast), captured_typeof, names, locals)
            }
            None => true,
        }
    }

    fn local_alignment(
        &mut self,
        decl: &AstDecl,
        ty: usize,
        scope: ConstantScope<'_>,
    ) -> Option<Option<u64>> {
        let mut arguments = decl
            .attributes
            .iter()
            .filter_map(|attr| local_alignment_argument(attr))
            .peekable();
        if arguments.peek().is_none() {
            return Some(None);
        }
        let (_, natural) = tuir::type_size_align(&self.module, ty, self.data_model)?;
        let is_alignas = decl.attributes.iter().any(|attr| attr == "__tuzo_alignas");
        let mut requested = 0;
        let type_names = self
            .typedefs
            .keys()
            .cloned()
            .chain(
                self.scope_cleanups
                    .iter()
                    .filter_map(|binding| match &binding.action {
                        CleanupAction::LocalTypedef { name, .. } => Some(name.clone()),
                        _ => None,
                    }),
            )
            .collect::<Vec<_>>();
        // Clang ASTContext.cpp, getDeclAlign: use the strongest declaration alignment.
        for argument in arguments {
            let mut parser = parser::Parser::with_c_type_names(argument, &type_names, false);
            parser.set_c23_mode(self.c23);
            let value = parser
                .parse_standalone_constant_expression()
                .and_then(|expr| elaborator::Elaborator::new(None).convert_expr(&expr))
                .and_then(|mut expr| {
                    expr.line = decl.line;
                    expr.col = decl.col;
                    self.constant_int_in(&expr, Some(scope))
                });
            let Some(value) = value else {
                self.error(
                    decl.line,
                    decl.col,
                    "requested alignment must be an integer constant expression",
                );
                return None;
            };
            if value == 0 && is_alignas {
                continue;
            }
            if value <= 0 || !(value as u64).is_power_of_two() || value > (1 << 32) {
                self.error(
                    decl.line,
                    decl.col,
                    "requested alignment must be a positive power of two up to 2^32",
                );
                return None;
            }
            requested = requested.max(value as u64);
        }
        if is_alignas && requested != 0 && requested < natural {
            self.error(
                decl.line,
                decl.col,
                cst::i18n::tuir_minimum_alignment(natural),
            );
            return None;
        }
        Some((requested > natural).then_some(requested))
    }

    fn local_constexpr_value(
        &mut self,
        decl: &AstDecl,
        ty: usize,
        init: Option<&AstExpr>,
        scope: ConstantScope<'_>,
    ) -> Option<Option<ConstantValue>> {
        if !matches!(
            decl.data,
            AstDeclData::Variable {
                is_constexpr: true,
                ..
            }
        ) || !self.is_constexpr_scalar(ty)
        {
            return Some(None);
        }
        let scope = ConstantScope {
            initializing: decl.name.as_deref(),
            ..scope
        };
        self.constexpr_initializer(init?, ty, Some(scope)).map(Some)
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
        resolved_type: Option<usize>,
    ) -> bool {
        let Some(ty) =
            resolved_type.or_else(|| self.object_type_id(ty_ast, init, decl.line, decl.col))
        else {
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
        if thread_local && self.module.atomic_element(ty).is_some() {
            self.error(
                decl.line,
                decl.col,
                "thread-local `_Atomic` objects are outside the TUIR C5c slice",
            );
            return false;
        }
        let Some(constant) = self.local_constexpr_value(
            decl,
            ty,
            init,
            ConstantScope {
                names,
                locals,
                initializing: None,
            },
        ) else {
            return false;
        };
        let constexpr_items = if let Some(value) = constant {
            Some(vec![self.constexpr_item(value, ty)])
        } else if matches!(
            decl.data,
            AstDeclData::Variable {
                is_constexpr: true,
                ..
            }
        ) {
            let Some(items) = init.and_then(|init| {
                self.build_constexpr_initializer(
                    init,
                    ty,
                    Some(ConstantScope {
                        names,
                        locals,
                        initializing: Some(name),
                    }),
                )
            }) else {
                return false;
            };
            Some(items)
        } else {
            None
        };
        let aggregate = constant
            .is_none()
            .then(|| constexpr_items.clone())
            .flatten();
        let Some(align) = self.local_alignment(
            decl,
            ty,
            ConstantScope {
                names,
                locals,
                initializing: None,
            },
        ) else {
            return false;
        };
        let initializer_locals = locals
            .iter()
            .map(|(name, (address, _))| {
                let global = match address {
                    Operand::Value(id) => match self.module.values[*id].kind {
                        ValueKind::Instruction {
                            function: owner,
                            block,
                            index,
                        } if owner == function_id => {
                            match function.blocks[block].instructions[index] {
                                Instruction::GlobalAddress { global, .. } => Some(global),
                                _ => None,
                            }
                        }
                        _ => None,
                    },
                    _ => None,
                };
                (name.clone(), global)
            })
            .chain(names.keys().map(|name| (name.clone(), None)))
            .collect();
        let previous = std::mem::replace(&mut self.static_initializer_locals, initializer_locals);
        let address = self.build_static_local(
            function_id,
            function,
            decl,
            name,
            ty,
            init,
            thread_local,
            constexpr_items,
            align,
        );
        self.static_initializer_locals = previous;
        let Some(address) = address else {
            return false;
        };
        if let (Some(items), Operand::Value(id)) = (aggregate, &address) {
            let item = match items.as_slice() {
                [item @ tuir::GlobalItem::Union { .. }]
                    if matches!(self.module.types[ty], Type::Struct { is_union: true, .. }) =>
                {
                    item.clone()
                }
                _ => tuir::GlobalItem::Aggregate(items),
            };
            self.local_constexpr_aggregates.insert(*id, item);
        }
        if let (Some(constant), Operand::Value(id)) = (constant, &address) {
            self.local_constants.insert(*id, constant);
        }
        names.remove(name);
        locals.insert(name.to_string(), (address, ty));
        true
    }

    fn local_typedef(&self, ty: &AstType) -> Option<(usize, bool)> {
        if self.local_enum_scopes.is_empty()
            || ty.prim != TypePrim::Named
            || ty.is_pointer
            || ty.is_array
            || ty.is_function_type
            || ty.tag != TagKind::None
            || ty.typeof_type.is_some()
            || ty.typeof_expr.is_some()
        {
            return None;
        }
        let name = ty.name.as_deref()?;
        self.scope_cleanups
            .iter()
            .rev()
            .find_map(|binding| match &binding.action {
                CleanupAction::LocalTypedef {
                    name: alias, ty, array, ..
                } if alias == name => Some((*ty, *array)),
                _ => None,
            })
    }

    fn local_array_typedef(&self, ty: &AstType) -> Option<usize> {
        let (id, array) = self.local_typedef(ty)?;
        array.then_some(id)
    }

    fn array_has_vla_element(&self, ty: &AstType) -> bool {
        ty.is_array
            && std::iter::successors(Some(ty), |ty| ty.subtype.as_deref())
                .find(|ty| !ty.is_array)
                .and_then(|element| self.local_array_typedef(element))
                .is_some_and(|id| self.variable_rows.contains_key(&id))
    }

    fn array_decl_origin(decl: &AstDecl, name: &str) -> AstExpr {
        AstExpr {
            kind: AstExprKind::VarRef,
            data: AstExprData::VarRef {
                name: name.to_owned(),
                sym: None,
            },
            expr_type: None,
            line: decl.line,
            col: decl.col,
            end_line: decl.end_line,
            end_col: decl.end_col,
        }
    }

    fn build_local_array_typedef(
        &mut self,
        function_id: usize,
        function: &mut Function,
        decl: &AstDecl,
        ty: &AstType,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<()> {
        let name = decl.name.as_deref()?;
        if let Some(attribute) =
            definition_attribute_capability(&decl.attributes, &decl.std_attributes, false)
        {
            self.error(
                decl.line,
                decl.col,
                format!("local typedef `{name}` carries unsupported attribute {attribute}"),
            );
            return None;
        }
        let scope = ConstantScope {
            names,
            locals,
            initializing: None,
        };
        let (fixed, bounds) = self.resolve_array_bounds(ty, scope, ArrayBounds::Local)?;
        let ty = fixed.as_ref().unwrap_or(ty);
        let id = if !bounds.is_empty() || self.array_has_vla_element(ty) {
            if self.emit_c || self.vla_lifetime_unsupported(function) {
                self.error(
                    decl.line,
                    decl.col,
                    "variable-length array typedefs require a synchronous TUIR LLVM function",
                );
                return None;
            }
            let origin = Self::array_decl_origin(decl, name);
            let (element, count) = self.build_variable_array_shape(
                function_id,
                function,
                ty,
                &bounds,
                names,
                locals,
                &origin,
            )?;
            self.register_variable_array_type(element, count)
        } else {
            self.object_type_id(ty, None, decl.line, decl.col)?
        };
        let variable = self.variable_rows.contains_key(&id);
        self.scope_cleanups.push(ScopeCleanup {
            function: function_id,
            action: CleanupAction::LocalTypedef {
                name: name.to_owned(),
                ty: id,
                array: true,
                variable,
            },
        });
        Some(())
    }

    fn has_variable_array_type(&self, mut ty: usize) -> bool {
        loop {
            if self.variable_rows.contains_key(&ty) {
                return true;
            }
            match self.module.types[ty] {
                Type::Pointer(element) | Type::Array { element, .. } => ty = element,
                _ => return false,
            }
        }
    }

    fn register_variable_array_type(&mut self, element: usize, count: Operand) -> usize {
        let ty = self.module.add_type(Type::Opaque(format!(
            "<vla-row:{}>",
            self.module.types.len()
        )));
        self.variable_rows.insert(ty, (element, count));
        ty
    }

    fn resolve_array_bounds<'a>(
        &mut self,
        ty_ast: &'a AstType,
        scope: ConstantScope<'_>,
        mode: ArrayBounds,
    ) -> Option<(Option<AstType>, Vec<&'a AstExpr>)> {
        let arrays: Vec<_> = std::iter::successors(Some(ty_ast), |ty| ty.subtype.as_deref())
            .take_while(|ty| ty.is_array)
            .collect();
        let mut runtime_bound = Vec::new();
        let mut lengths = Vec::new();
        for (index, node) in arrays.iter().enumerate() {
            if let Some(bound) = node.array_bound.as_deref() {
                let before = self.errors.len();
                let constant = self
                    .constexpr_integer_operands(bound, Some(scope))
                    .then(|| self.constant_value_in(bound, Some(scope)))
                    .flatten();
                self.errors.truncate(before);
                if let Some((ConstantValue::Integer(length), _)) = constant {
                    let Ok(length) = i32::try_from(length) else {
                        self.error(
                            bound.line,
                            bound.col,
                            "constant array length exceeds the supported TUIR range",
                        );
                        return None;
                    };
                    if length <= 0 {
                        self.error(
                            bound.line,
                            bound.col,
                            cst::i18n::tuir_positive_array_length(),
                        );
                        return None;
                    }
                    lengths.push((index, length));
                } else if mode == ArrayBounds::Alignment {
                    if self
                        .unevaluated_operand_type(bound, scope.names, scope.locals)
                        .is_some_and(|ty| {
                            !self.module.types[ty].is_integer()
                                && self.module.types[ty] != Type::Bool
                        })
                    {
                        self.error(
                            bound.line,
                            bound.col,
                            "variable-length array bound must have integer type",
                        );
                        return None;
                    }
                    // Array alignment is independent of the dimension lengths.
                    lengths.push((index, 1));
                } else if mode == ArrayBounds::Sizeof {
                    // Keep the constant factors in the layout and multiply in the runtime extents separately.
                    lengths.push((index, 1));
                    runtime_bound.push(bound);
                } else {
                    runtime_bound.push(bound);
                }
            }
        }
        let fixed_type = (!lengths.is_empty()).then(|| {
            let mut ty = ty_ast.clone();
            let mut node = &mut ty;
            let mut lengths = lengths.into_iter().peekable();
            for index in 0..arrays.len() {
                if lengths.peek().is_some_and(|(at, _)| *at == index) {
                    let (_, length) = lengths.next().unwrap();
                    node.array_size = length;
                    node.array_size_name = None;
                    node.array_bound = None;
                }
                node = node.subtype.as_deref_mut().unwrap();
            }
            ty
        });
        Some((fixed_type, runtime_bound))
    }

    fn build_typeof_array_dimensions(
        &mut self,
        function_id: usize,
        function: &mut Function,
        ty: &AstType,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
        origin: &AstExpr,
    ) -> Option<Vec<Operand>> {
        let mut dimensions = Vec::new();
        for node in std::iter::successors(Some(ty), |ty| ty.subtype.as_deref())
            .take_while(|ty| ty.is_array && ty.typeof_expr.is_none() && ty.typeof_type.is_none())
        {
            let count = if let Some(bound) = node.array_bound.as_deref() {
                self.build_array_count(function_id, function, bound, names, locals)?
            } else if node.array_size > 0 && node.array_size_name.is_none() {
                let size_ty = self.intern_type(Type::CULong);
                self.convert(function_id, function, Operand::I32(node.array_size), size_ty, origin)?
            } else {
                self.error(origin.line, origin.col, "derived `typeof` VLA arrays require complete bounds");
                return None;
            };
            dimensions.push(count);
        }
        Some(dimensions)
    }

    fn build_variable_array_shape(
        &mut self,
        function_id: usize,
        function: &mut Function,
        ty: &AstType,
        bounds: &[&AstExpr],
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
        origin: &AstExpr,
    ) -> Option<(usize, Operand)> {
        let mut counts = Vec::with_capacity(bounds.len());
        for bound in bounds.iter().rev() {
            counts.push(self.build_array_count(function_id, function, bound, names, locals)?);
        }
        let mut dimensions: Vec<_> = std::iter::successors(Some(ty), |ty| ty.subtype.as_deref())
            .take_while(|ty| ty.is_array)
            .collect();
        let outer = dimensions.pop()?;
        let mut current = ty;
        while current.is_array {
            if current.is_fn_ptr {
                self.error(
                    origin.line,
                    origin.col,
                    "variable-length arrays of function pointers are outside the TUIR slice",
                );
                return None;
            }
            if current.is_volatile || current.is_atomic || current.is_atomic_type {
                self.error(
                    origin.line,
                    origin.col,
                    "volatile and atomic variable-length arrays are outside the TUIR slice",
                );
                return None;
            }
            current = current.subtype.as_deref()?;
        }
        let mut element = self.object_type_id(current, None, origin.line, origin.col)?;
        if !self.variable_rows.contains_key(&element)
            && (self.array_element_ends_in_function(element)
                || matches!(
                    self.module.types[element],
                    Type::Atomic(_) | Type::VaList | Type::Block(_)
                )
                || tuir::type_size_align(&self.module, element, self.data_model)
                    .is_none_or(|(size, _)| size == 0))
        {
            self.error(
                origin.line,
                origin.col,
                "variable-length array requires a supported complete element type",
            );
            return None;
        }
        let size_ty = self.intern_type(Type::CULong);
        for dimension in dimensions {
            if dimension.array_bound.is_none() && !self.variable_rows.contains_key(&element) {
                element = self.wrap_array_declarators(
                    &[dimension],
                    element,
                    None,
                    origin.line,
                    origin.col,
                )?;
                continue;
            }
            let count = if dimension.array_bound.is_some() {
                counts.pop()?
            } else if dimension.array_size > 0 {
                self.convert(
                    function_id,
                    function,
                    Operand::I32(dimension.array_size),
                    size_ty,
                    origin,
                )?
            } else {
                self.error(
                    origin.line,
                    origin.col,
                    "variable-length array requires complete dimensions",
                );
                return None;
            };
            element = self.register_variable_array_type(element, count);
        }
        let count = if outer.array_bound.is_some() {
            counts.pop()?
        } else if outer.array_size > 0 {
            self.convert(
                function_id,
                function,
                Operand::I32(outer.array_size),
                size_ty,
                origin,
            )?
        } else {
            self.error(
                origin.line,
                origin.col,
                "variable-length array requires complete dimensions",
            );
            return None;
        };
        Some((element, count))
    }

    fn allocate_variable_array(
        &mut self,
        function_id: usize,
        function: &mut Function,
        decl: &AstDecl,
        name: &str,
        array: VariableArrayObject,
        logical_element: usize,
        names: &mut HashMap<String, tuir::ValueId>,
        locals: &mut HashMap<String, (Operand, usize)>,
        align: Option<u64>,
    ) -> Operand {
        let token_ty = self.pointer_type(0);
        let pointer = self.pointer_type(array.storage_element);
        let block = self.current_block;
        let origin = Some(self.node_origin(decl.line, decl.col, decl.end_line, decl.end_col));
        let instructions = &mut function.blocks[block].instructions;
        let token = self.module.add_value(Value {
            ty: token_ty,
            kind: ValueKind::Instruction {
                function: function_id,
                block,
                index: instructions.len(),
            },
            origin: origin.clone(),
        });
        instructions.push(Instruction::StackSave {
            result: token,
            origin: origin.clone(),
        });
        let address = self.module.add_value(Value {
            ty: pointer,
            kind: ValueKind::Instruction {
                function: function_id,
                block,
                index: instructions.len(),
            },
            origin: origin.clone(),
        });
        instructions.push(Instruction::ArrayAlloca {
            result: address,
            element: array.storage_element,
            count: array.storage_count.clone(),
            align,
            origin,
        });
        self.scope_cleanups.push(ScopeCleanup {
            function: function_id,
            action: CleanupAction::StackRestore(Operand::Value(token)),
        });
        self.variable_arrays.insert(address, array);
        names.remove(name);
        let decay_type = self.pointer_type(logical_element);
        let address = Operand::Value(address);
        locals.insert(name.to_string(), (address.clone(), decay_type));
        address
    }

    fn build_array_count(
        &mut self,
        function_id: usize,
        function: &mut Function,
        bound: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<Operand> {
        let count = self.build_expr(function_id, function, bound, names, locals)?;
        let count_ty = self.module.operand_type(&count)?;
        if !self.module.types[count_ty].is_integer() && self.module.types[count_ty] != Type::Bool {
            self.error(
                bound.line,
                bound.col,
                "variable-length array bound must have integer type",
            );
            return None;
        }
        let size_ty = self.intern_type(Type::CULong);
        self.convert(function_id, function, count, size_ty, bound)
    }

    fn variable_array_object(
        &self,
        expr: &AstExpr,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<&VariableArrayObject> {
        let AstExprData::VarRef { name, .. } = &without_parens(expr).data else {
            return None;
        };
        let (Operand::Value(address), _) = locals.get(name)? else {
            return None;
        };
        self.variable_arrays.get(address)
    }

    fn flatten_variable_array(
        &mut self,
        function_id: usize,
        function: &mut Function,
        mut element: usize,
        mut count: Operand,
        expr: &AstExpr,
    ) -> Option<(usize, Operand)> {
        let size_ty = self.intern_type(Type::CULong);
        while let Some((inner, width)) = self.variable_rows.get(&element).cloned() {
            count = self.emit_int_bin(
                function_id,
                function,
                IntBinOp::Mul,
                count,
                width,
                size_ty,
                expr,
            )?;
            element = inner;
        }
        Some((element, count))
    }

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
        resolved_type: Option<usize>,
    ) -> bool {
        let block_id = self.current_block;
        let volatile = !self.emit_c
            && (self.type_is_volatile(ty_ast)
                || (ty_ast.is_array && self.type_points_to_volatile(ty_ast)));
        let Some(ty) =
            resolved_type.or_else(|| self.object_type_id(ty_ast, init, decl.line, decl.col))
        else {
            return false;
        };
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
            | Type::BitInt { .. }
            | Type::Nullptr
            | Type::VaList
            | Type::Complex(_)
            | Type::Atomic(_),
        ) = self.module.types.get(ty)
        else {
            self.error(
                decl.line,
                decl.col,
                "only scalar, pointer, function, block, struct, and array locals are supported",
            );
            return false;
        };
        if volatile
            && !self.supports_volatile_scalar_access(ty)
            && self.module.atomic_element(ty).is_none()
            && !matches!(
                self.module.types[ty],
                Type::Struct { .. } | Type::Array { .. }
            )
        {
            self.error(
                decl.line,
                decl.col,
                "unsupported volatile automatic storage type",
            );
            return false;
        }
        let scope = ConstantScope {
            names,
            locals,
            initializing: None,
        };
        let Some(align) = self.local_alignment(decl, ty, scope) else {
            return false;
        };
        let Some(constant) = self.local_constexpr_value(decl, ty, init, scope) else {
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
            origin: Some(self.node_origin(decl.line, decl.col, decl.end_line, decl.end_col)),
        });
        function.blocks[block_id]
            .instructions
            .push(Instruction::Alloca {
                result: address,
                element: ty,
                align,
                origin: Some(self.node_origin(decl.line, decl.col, decl.end_line, decl.end_col)),
            });
        if volatile {
            self.volatile_locals.insert(address);
        }
        if !self.emit_c && self.type_points_to_volatile(ty_ast) {
            self.volatile_pointee_slots.insert(address);
        }
        let address_id = address;
        let address = Operand::Value(address_id);
        if let Some(object) = self.outcome_owner_type(ty) {
            let Some(init) = init else {
                self.error(decl.line, decl.col, "NPTaskOutcome requires an initializer");
                return false;
            };
            let Some(owner) = self.emit_alloca(function_id, function, object, init) else {
                return false;
            };
            let Some(value) = self.build_outcome_store(
                function_id, function, init, names, locals, ty, owner.clone(), false,
            ) else {
                return false;
            };
            self.emit_store(function_id, function, address.clone(), value, init);
            self.scope_cleanups.push(ScopeCleanup {
                function: function_id,
                action: CleanupAction::ArcSlot(owner.clone()),
            });
            self.outcome_owners.insert(address_id, owner);
            names.remove(name);
            locals.insert(name.to_string(), (address, ty));
            return true;
        }
        if let (Some(constant), Some(init)) = (constant, init) {
            let Some(value) = self.emit_constexpr_value(function_id, function, constant, ty, init)
            else {
                return false;
            };
            self.emit_store(function_id, function, address.clone(), value, init);
            self.local_constants.insert(address_id, constant);
        } else if let Some(init) = init {
            let arc_object =
                self.local_arc && !self.noarc_region && self.class_of_type_id(ty).is_some();
            let property = if arc_object {
                self.retained_property_assignment(init, names, locals)
            } else {
                None
            };
            // A null-initialized object slot must own later replacements too.
            // Clang CGObjC.cpp EmitARCStoreStrong retains the new value before
            // releasing the old one. Swift SILGenLValue.cpp emitSemanticStore
            // distinguishes initialization from assignment. Reuse our slot lifecycle
            // for nil while preserving borrowed variable-initializer alias semantics.
            let arc_nil_initializer = arc_object
                && matches!(
                    without_parens(init).kind,
                    ast::AstExprKind::Nil | ast::AstExprKind::Null | ast::AstExprKind::Nullptr
                );
            if arc_object
                && (arc_nil_initializer
                    || property.is_some()
                    || ownership::ownership_for_expr(init) == ownership::Ownership::Retained
                    || self.arc_call_ownership(init, names, locals)
                        == Some(ResultOwnership::Retained))
            {
                let origin = Some(self.synthetic_origin(decl.line, decl.col));
                let value = if let Some((expr, target, rhs)) = property {
                    self.build_property_assign(
                        function_id,
                        function,
                        expr,
                        None,
                        PropertyAssignmentUse::OwnedLocal(ty),
                        target,
                        rhs,
                        names,
                        locals,
                    )
                } else {
                    self.build_arc_rhs(function_id, function, init, names, locals)
                        .and_then(|value| self.convert(function_id, function, value, ty, init))
                };
                let Some(value) = value else { return false };
                let block = &mut function.blocks[self.current_block];
                if property.is_none() {
                    block.instructions.push(Instruction::ArcLocal {
                        op: tuir::ArcLocalOp::Acquire,
                        value: value.clone(),
                        origin: origin.clone(),
                    });
                }
                block.instructions.push(Instruction::ArcSlot {
                    address: address.clone(),
                    op: tuir::ArcSlotOp::Init(value),
                    origin,
                });
                self.scope_cleanups.push(ScopeCleanup {
                    function: function_id,
                    action: CleanupAction::ArcSlot(address.clone()),
                });
            } else if !self.build_local_initializer(
                function_id,
                function,
                address.clone(),
                ty,
                init,
                names,
                locals,
                matches!(
                    decl.data,
                    AstDeclData::Variable {
                        is_constexpr: true,
                        ..
                    }
                )
                .then_some(ConstantScope {
                    names,
                    locals,
                    initializing: Some(name),
                }),
            ) {
                return false;
            }
        }
        names.remove(name);
        locals.insert(name.to_string(), (address, ty));
        true
    }

    fn retained_property_assignment<'e>(
        &mut self,
        expr: &'e AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<(&'e AstExpr, &'e AstExpr, &'e AstExpr)> {
        let assignment = property_assignment(expr)?;
        let rhs = assignment.2;
        (is_retained_message(rhs)
            || self.arc_call_ownership(rhs, names, locals) == Some(ResultOwnership::Retained))
        .then_some(assignment)
    }

    fn arc_call_ownership(
        &mut self,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<ResultOwnership> {
        if let Some((_, ownership)) = self.direct_arc_call(expr, names, locals) {
            return Some(ownership);
        }
        if !self.local_arc || self.noarc_region {
            return None;
        }
        let expr = without_parens(expr);
        let AstExprData::FuncCall { name, callee, .. } = &expr.data else {
            return None;
        };
        if callee.is_none()
            && !names.contains_key(name)
            && !locals.contains_key(name)
            && !self.globals.contains_key(name)
            && !self.is_block_free_name(names, locals, name)
        {
            return None;
        }
        let ty = if let Some(callee) = callee {
            callee
                .expr_type
                .as_deref()
                .and_then(|ty| self.type_id(Some(ty), expr.line, expr.col))
        } else if let Some(value) = names.get(name) {
            Some(self.module.values[*value].ty)
        } else {
            locals.get(name).map(|(_, ty)| *ty)
        }?;
        self.function_signature_ownership(ty)
    }

    fn function_signature_ownership(&self, ty: usize) -> Option<ResultOwnership> {
        let signature = match self.module.types.get(ty)? {
            Type::Function(signature) => signature,
            Type::Pointer(inner) => match self.module.types.get(*inner)? {
                Type::Function(signature) => signature,
                _ => return None,
            },
            _ => return None,
        };
        (signature.result_ownership != ResultOwnership::Unspecified)
            .then_some(signature.result_ownership)
    }

    fn direct_arc_call<'e>(
        &self,
        expr: &'e AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<(&'e AstExpr, ResultOwnership)> {
        let expr = without_parens(expr);
        let AstExprData::FuncCall {
            name, callee: None, ..
        } = &expr.data
        else {
            return None;
        };
        if expr.kind == AstExprKind::StructEquality {
            return None;
        }
        if names.contains_key(name)
            || locals.contains_key(name)
            || self.globals.contains_key(name)
            || self.is_block_free_name(names, locals, name)
        {
            return None;
        }
        let callee = self.function_index(name)?;
        let convention = self.module.functions[callee].signature.result_ownership;
        (self.local_arc && !self.noarc_region && convention != ResultOwnership::Unspecified)
            .then_some((expr, convention))
    }

    fn is_owned_arc_result(
        &mut self,
        receiver: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> bool {
        match &without_parens(receiver).data {
            AstExprData::MsgSend {
                receiver,
                selector,
                is_class_method: false,
                is_super: false,
                ..
            } if selector.starts_with("init") => self.is_owned_arc_result(receiver, names, locals),
            AstExprData::MsgSend { .. } => is_retained_message(receiver),
            _ => {
                self.arc_call_ownership(receiver, names, locals) == Some(ResultOwnership::Retained)
            }
        }
    }

    fn build_arc_rhs(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<Operand> {
        if self.arc_call_ownership(expr, names, locals) == Some(ResultOwnership::Retained) {
            let call = without_parens(expr);
            let AstExprData::FuncCall {
                name, callee, args, ..
            } = &call.data
            else {
                unreachable!()
            };
            if callee.is_none()
                && !names.contains_key(name)
                && !locals.contains_key(name)
                && !self.globals.contains_key(name)
                && !self.is_block_free_name(names, locals, name)
            {
                return self
                    .build_direct_call(
                        function_id,
                        function,
                        call,
                        name,
                        args,
                        names,
                        locals,
                        CallResultUse::ConsumeOwned,
                    )
                    .flatten();
            }
            return self
                .build_value_call(
                    function_id,
                    function,
                    call,
                    name,
                    callee.as_deref(),
                    args,
                    names,
                    locals,
                    false,
                )
                .flatten();
        }
        self.build_expr(function_id, function, expr, names, locals)
    }

    fn build_borrowing_call_arg(
        &mut self,
        function_id: usize,
        function: &mut Function,
        arg: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
        cleanups: &mut Vec<(Operand, SourceOrigin)>,
        failures: &mut Vec<usize>,
    ) -> Option<Operand> {
        if let Some((receiver, selector)) = Self::temporary_outcome_accessor(arg) {
            return self.build_outcome_access(
                function_id, function, arg, receiver, selector, names, locals, Some(cleanups),
            );
        }
        if let Some((expr, target, rhs)) = self.retained_property_assignment(arg, names, locals) {
            return self.build_property_assign(
                function_id,
                function,
                expr,
                None,
                PropertyAssignmentUse::BorrowedArgument(cleanups),
                target,
                rhs,
                names,
                locals,
            );
        }
        if let AstExprData::Assign { target, value } = &without_parens(arg).data {
            if self.is_weak_slot_target(target, names, locals) {
                let checked =
                    (arg.kind == AstExprKind::CheckedWeakByrefArgument).then_some((arg, failures));
                return self.build_weak_assign(
                    function_id,
                    function,
                    without_parens(target),
                    value,
                    names,
                    locals,
                    false,
                    Some(cleanups),
                    checked,
                );
            }
        }
        if matches!(
            arg.kind,
            AstExprKind::BorrowedCallArgument | AstExprKind::CheckedCallArgument
        ) && self.local_arc
            && !self.noarc_region
        {
            let call = without_parens(arg);
            if self.is_owned_arc_result(call, names, locals) {
                let value = self.build_arc_rhs(function_id, function, call, names, locals)?;
                let origin = self.synthetic_origin(arg.line, arg.col);
                function.blocks[self.current_block]
                    .instructions
                    .push(Instruction::ArcLocal {
                        op: tuir::ArcLocalOp::Acquire,
                        value: value.clone(),
                        origin: Some(origin.clone()),
                    });
                cleanups.push((value.clone(), origin));
                return Some(value);
            }
        }
        self.build_expr(function_id, function, arg, names, locals)
    }

    fn release_call_args(&self, function: &mut Function, cleanups: &[(Operand, SourceOrigin)]) {
        function.blocks[self.current_block]
            .instructions
            .extend(
                cleanups
                    .iter()
                    .rev()
                    .map(|(value, origin)| Instruction::ArcLocal {
                        op: tuir::ArcLocalOp::Release,
                        value: value.clone(),
                        origin: Some(origin.clone()),
                    }),
            );
    }

    fn build_eh_flag(
        &mut self,
        function_id: usize,
        function: &mut Function,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<Operand> {
        let flag = AstExpr {
            kind: AstExprKind::VarRef,
            data: AstExprData::VarRef {
                name: "__tuzo_eh_flag".into(),
                sym: None,
            },
            expr_type: None,
            line: 0,
            col: 0,
            end_line: 0,
            end_col: 0,
        };
        let armed = self.build_expr(function_id, function, &flag, names, locals)?;
        self.to_bool(function_id, function, armed, &flag)
    }

    fn guard_call_arg(
        &mut self,
        function_id: usize,
        function: &mut Function,
        arg: &AstExpr,
        cleanups: &[(Operand, SourceOrigin)],
        failures: &mut Vec<usize>,
    ) -> Option<()> {
        if arg.kind != AstExprKind::CheckedCallArgument {
            return Some(());
        }
        self.guard_call_progress(function_id, function, arg, cleanups, failures)
    }

    fn guard_call_progress(
        &mut self,
        function_id: usize,
        function: &mut Function,
        arg: &AstExpr,
        cleanups: &[(Operand, SourceOrigin)],
        failures: &mut Vec<usize>,
    ) -> Option<()> {
        let armed = self.build_eh_flag(function_id, function, &HashMap::new(), &HashMap::new())?;
        let failed = function.blocks.len();
        function
            .blocks
            .push(self.new_block("eh.call.cleanup", arg.line, arg.col));
        let next = function.blocks.len();
        function
            .blocks
            .push(self.new_block("eh.call.next", arg.line, arg.col));
        let origin = Some(self.synthetic_origin(arg.line, arg.col));
        let source = &mut function.blocks[self.current_block];
        source.terminator = Some(Terminator::Branch {
            condition: armed,
            then_block: failed,
            then_args: Vec::new(),
            else_block: next,
            else_args: Vec::new(),
        });
        source.terminator_origin = origin.clone();
        self.current_block = failed;
        self.release_call_args(function, cleanups);
        failures.push(failed);
        self.current_block = next;
        Some(())
    }

    fn is_borrowing_call_result(&self, ty: usize) -> bool {
        match &self.module.types[ty] {
            Type::Struct { fields, .. } => fields
                .iter()
                .all(|field| self.is_borrowing_call_result(field.ty)),
            Type::Array { element, .. } => self.is_borrowing_call_result(*element),
            ty => matches!(ty, Type::Bool) || ty.is_integer() || ty.is_float(),
        }
    }

    fn finish_call_args(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        cleanups: &[(Operand, SourceOrigin)],
        failures: Vec<usize>,
        call_entry: usize,
        result: Option<Operand>,
        retained_result: bool,
    ) -> Option<Option<Operand>> {
        if let Some(value) = result
            .as_ref()
            .filter(|_| !retained_result && !cleanups.is_empty())
        {
            let result_ty = self.module.operand_type(value)?;
            if !self.is_borrowing_call_result(result_ty) {
                self.error(expr.line, expr.col, "a call borrowing a retained assignment requires a numeric, boolean, or pointer-free aggregate result");
                return None;
            }
        }
        self.release_call_args(function, cleanups);
        if failures.is_empty() {
            return Some(result);
        }
        let target = function.blocks.len();
        function
            .blocks
            .push(self.new_block("eh.call.end", expr.line, expr.col));
        let origin = Some(self.synthetic_origin(expr.line, expr.col));
        let result_slot = if let Some(value) = result {
            let ty = self.module.operand_type(&value)?;
            let slot = self.emit_alloca_in(function_id, function, call_entry, ty, expr)?;
            self.emit_store(function_id, function, slot.clone(), value, expr);
            Some((ty, slot))
        } else {
            None
        };
        let success = &mut function.blocks[self.current_block];
        success.terminator = Some(Terminator::Jump {
            target,
            args: Vec::new(),
        });
        success.terminator_origin = origin.clone();
        for failed in failures {
            self.current_block = failed;
            if let Some((ty, slot)) = &result_slot {
                let zero = self.checked_zero(function_id, function, *ty, expr)?;
                self.emit_store(function_id, function, slot.clone(), zero, expr);
            }
            function.blocks[failed].terminator = Some(Terminator::Jump {
                target,
                args: Vec::new(),
            });
            function.blocks[failed].terminator_origin = origin.clone();
        }
        self.current_block = target;
        match result_slot {
            Some((ty, slot)) => self
                .emit_load(function_id, function, slot, ty, expr)
                .map(Some),
            None => Some(None),
        }
    }

    fn settle_arc_value(
        &self,
        function: &mut Function,
        value: Operand,
        op: tuir::ArcLocalOp,
        expr: &AstExpr,
    ) {
        let origin = Some(self.synthetic_origin(expr.line, expr.col));
        function.blocks[self.current_block].instructions.extend([
            Instruction::ArcLocal {
                op: tuir::ArcLocalOp::Acquire,
                value: value.clone(),
                origin: origin.clone(),
            },
            Instruction::ArcLocal { op, value, origin },
        ]);
    }

    fn emit_scope_cleanups(
        &self,
        function_id: usize,
        function: &mut Function,
        floor: usize,
        transfer: Option<&Operand>,
        stmt: &AstStmt,
    ) {
        let block = &mut function.blocks[self.current_block];
        if block.terminator.is_some() {
            return;
        }
        for local in self.scope_cleanups[floor..]
            .iter()
            .rev()
            .filter(|local| local.function == function_id)
        {
            let origin = self.synthetic_origin(stmt.line, stmt.col);
            block
                .instructions
                .extend(local.action.instruction(transfer, origin));
        }
    }

    fn is_void_expression(
        &mut self,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> bool {
        let expr = without_parens(expr);
        match &expr.data {
            AstExprData::Ternary { then, else_, .. } => {
                return self.is_void_expression(then, names, locals)
                    || self.is_void_expression(else_, names, locals);
            }
            AstExprData::Comma(items) => {
                return items
                    .last()
                    .is_some_and(|last| self.is_void_expression(last, names, locals));
            }
            AstExprData::FuncCall { name, callee, .. } => {
                let callee_ty = if let Some(callee) = callee {
                    self.unevaluated_operand_type(callee, names, locals)
                } else {
                    locals
                        .get(name)
                        .map(|(_, ty)| *ty)
                        .or_else(|| names.get(name).map(|id| self.module.values[*id].ty))
                };
                if let Some(ty) = callee_ty {
                    return matches!(
                        self.module.types.get(ty),
                        Some(Type::Function(sig) | Type::Block(sig)) if sig.result == 0
                    );
                }
            }
            _ => {}
        }
        self.unevaluated_operand_type(expr, names, locals) == Some(0)
    }

    fn build_discarded_expr(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> bool {
        self.build_discarded_expr_in_context(function_id, function, expr, names, locals, true)
    }

    fn build_discarded_expr_in_context(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
        allow_unreachable: bool,
    ) -> bool {
        let checked_weak_assignment = expr.kind == AstExprKind::CheckedWeakByrefArgument;
        let mut expr = without_parens(expr);
        while let AstExprData::Cast {
            target_type,
            expr: inner,
        } = &expr.data
        {
            if target_type.prim != TypePrim::Void || target_type.is_pointer {
                break;
            }
            expr = without_parens(inner);
        }
        if matches!(expr.data, AstExprData::Generic { .. }) && self.generic_effects_supported() {
            return self
                .select_generic(expr, names, locals)
                .is_some_and(|selected| {
                    self.build_discarded_expr_in_context(function_id, function, selected, names, locals, allow_unreachable)
                });
        }
        if let AstExprData::Comma(items) = &expr.data {
            return items.iter().all(|item| {
                self.build_discarded_expr_in_context(function_id, function, item, names, locals, allow_unreachable)
            });
        }
        if let Some((receiver, selector)) = Self::temporary_outcome_accessor(expr) {
            let mut cleanups = Vec::new();
            if self
                .build_outcome_access(
                    function_id, function, expr, receiver, selector, names, locals,
                    Some(&mut cleanups),
                )
                .is_none()
            {
                return false;
            }
            self.release_call_args(function, &cleanups);
            return true;
        }
        if matches!(expr.data, AstExprData::TaskObserve { .. }) {
            return self
                .build_expr(function_id, function, expr, names, locals)
                .and_then(|value| {
                    let ty = self.module.operand_type(&value)?;
                    let payload = self.load_outcome_owner(function_id, function, value, ty, expr)?;
                    self.settle_arc_value(function, payload, tuir::ArcLocalOp::Release, expr);
                    Some(())
                })
                .is_some();
        }
        if let AstExprData::StmtExpr(body) = &expr.data {
            if matches!(
                expr.kind,
                AstExprKind::CheckedSequence | AstExprKind::CheckedDiscard
            ) {
                return self
                    .build_checked_sequence(function_id, function, expr, body, false, names, locals)
                    .is_some();
            }
            return self
                .build_statement_expression(function_id, function, expr, body, false, names, locals)
                .is_some();
        }
        if let AstExprData::Ternary { cond, then, else_ } = &expr.data {
            // clang/lib/Sema/SemaExpr.cpp, Sema::CheckConditionalOperands: in
            // GNU C, either void arm makes this an effect-only conditional.
            if then.kind == AstExprKind::CheckedDiscard
                || else_.kind == AstExprKind::CheckedDiscard
                || (!self.emit_c
                    && (self.is_void_expression(then, names, locals)
                        || self.is_void_expression(else_, names, locals)))
            {
                let Some(condition) = self
                    .build_expr(function_id, function, cond, names, locals)
                    .and_then(|value| self.to_bool(function_id, function, value, cond))
                else {
                    return false;
                };
                let then_block = function.blocks.len();
                let else_block = then_block + 1;
                let merge = then_block + 2;
                for name in ["ternary.then", "ternary.else", "ternary.end"] {
                    function
                        .blocks
                        .push(self.new_block(name, expr.line, expr.col));
                }
                let stmt = AstStmt {
                    kind: ast::AstStmtKind::Expr,
                    data: AstStmtData::Expr(expr.clone()),
                    line: expr.line,
                    col: expr.col,
                    end_line: expr.end_line,
                    end_col: expr.end_col,
                };
                let block = &mut function.blocks[self.current_block];
                block.terminator = Some(Terminator::Branch {
                    condition,
                    then_block,
                    then_args: Vec::new(),
                    else_block,
                    else_args: Vec::new(),
                });
                block.terminator_origin =
                    Some(self.node_origin(cond.line, cond.col, cond.end_line, cond.end_col));
                for (block, arm) in [(then_block, then), (else_block, else_)] {
                    self.current_block = block;
                    if !self.build_discarded_expr_in_context(function_id, function, arm, names, locals, allow_unreachable) {
                        return false;
                    }
                    self.jump(function, merge, &stmt);
                }
                self.current_block = merge;
                return true;
            }
        }
        let call = expr;
        if let AstExprData::FuncCall {
            name,
            callee: None,
            args,
            ..
        } = &call.data
        {
            if name == "__builtin_unreachable"
                && !names.contains_key(name)
                && !locals.contains_key(name)
                && !self.globals.contains_key(name)
                && !self.header_globals.contains_key(name)
                && !self.is_block_free_name(names, locals, name)
            {
                if !args.is_empty() {
                    self.error(
                        call.line,
                        call.col,
                        "`__builtin_unreachable` requires no arguments",
                    );
                    return false;
                }
                if !allow_unreachable {
                    self.error(
                        call.line,
                        call.col,
                        "`__builtin_unreachable` is supported only as a standalone statement in TUIR",
                    );
                    return false;
                }
                if self.emit_c {
                    self.error(call.line, call.col, "`__builtin_unreachable` requires TUIR text export or the TUIR LLVM backend");
                    return false;
                }
                let origin = self.node_origin(call.line, call.col, call.end_line, call.end_col);
                let block = &mut function.blocks[self.current_block];
                block.terminator = Some(Terminator::Unreachable);
                block.terminator_origin = Some(origin);
                return true;
            }
        }
        if let AstExprData::Assign { target, value } = &expr.data {
            let target = without_parens(target);
            if self.is_weak_slot_target(target, names, locals) {
                if !checked_weak_assignment {
                    return self
                        .build_weak_assign(
                            function_id,
                            function,
                            target,
                            value,
                            names,
                            locals,
                            true,
                            None,
                            None,
                        )
                        .is_some();
                }
                let mut cleanups = Vec::new();
                let mut failures = Vec::new();
                if self
                    .build_weak_assign(
                        function_id,
                        function,
                        target,
                        value,
                        names,
                        locals,
                        true,
                        Some(&mut cleanups),
                        Some((expr, &mut failures)),
                    )
                    .is_none()
                {
                    return false;
                }
                self.release_call_args(function, &cleanups);
                if let Some(failed) = failures.pop() {
                    let next = self.current_block;
                    let origin = Some(self.synthetic_origin(expr.line, expr.col));
                    let end = function.blocks.len();
                    function
                        .blocks
                        .push(self.new_block("weak.store.end", expr.line, expr.col));
                    for block in [next, failed] {
                        function.blocks[block].terminator = Some(Terminator::Jump {
                            target: end,
                            args: Vec::new(),
                        });
                        function.blocks[block].terminator_origin = origin.clone();
                    }
                    self.current_block = end;
                }
                return true;
            }
            if matches!(target.data, AstExprData::PropRef { prop: Some(_), .. }) {
                return self
                    .build_property_assign(
                        function_id,
                        function,
                        expr,
                        None,
                        PropertyAssignmentUse::Discard,
                        target,
                        value,
                        names,
                        locals,
                    )
                    .is_some();
            }
        }
        let expr = self
            .direct_arc_call(expr, names, locals)
            .map_or(expr, |(call, _)| call);
        if let AstExprData::MsgSend {
            receiver,
            is_class_method,
            is_super,
            selector,
            args,
            ..
        } = &expr.data
        {
            if !*is_class_method && self.is_outcome_receiver(receiver, locals) {
                return self
                    .build_outcome_access(
                        function_id, function, expr, receiver, selector, names, locals, None,
                    )
                    .is_some();
            }
            let Some(result) = self.lower_msg_send(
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
            ) else {
                return false;
            };
            if self.local_arc
                && !self.noarc_region
                && ownership::ownership_for_expr(expr) == ownership::Ownership::Retained
            {
                if let Some(value) = result.filter(|value| {
                    self.module
                        .operand_type(value)
                        .and_then(|ty| self.class_of_type_id(ty))
                        .is_some()
                }) {
                    let origin = Some(self.synthetic_origin(expr.line, expr.col));
                    function.blocks[self.current_block].instructions.extend([
                        Instruction::ArcLocal {
                            op: tuir::ArcLocalOp::Acquire,
                            value: value.clone(),
                            origin: origin.clone(),
                        },
                        Instruction::ArcLocal {
                            op: tuir::ArcLocalOp::Release,
                            value,
                            origin,
                        },
                    ]);
                }
            }
            return true;
        }
        if let AstExprData::FuncCall {
            name,
            callee: None,
            args,
            ..
        } = &expr.data
        {
            if !self.emit_c && expr.kind == AstExprKind::StructEquality {
                return self
                    .build_struct_equality(function_id, function, expr, args, names, locals)
                    .is_some();
            }
            if let Some(operation) = self.va_operation(name) {
                return self
                    .build_va_call(function_id, function, expr, operation, args, names, locals)
                    .is_some();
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
                        CallResultUse::Discard,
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
            ast::AstStmtKind::Break | ast::AstStmtKind::Continue
        ) {
            let is_break = stmt.kind == ast::AstStmtKind::Break;
            let (target, cleanup_floor) = if is_break {
                match self.control_targets.last() {
                    Some(ControlTarget::Loop {
                        exit,
                        cleanup_floor,
                        ..
                    })
                    | Some(ControlTarget::Switch {
                        exit,
                        cleanup_floor,
                    }) => (*exit, *cleanup_floor),
                    None => {
                        self.error(
                            stmt.line,
                            stmt.col,
                            "`break` is not inside a loop or switch",
                        );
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
                    Some(ControlTarget::Loop {
                        step,
                        cleanup_floor,
                        ..
                    }) => (*step, *cleanup_floor),
                    _ => {
                        self.error(stmt.line, stmt.col, cst::i18n::tuir_continue_outside_loop());
                        return false;
                    }
                }
            };
            self.emit_scope_cleanups(function_id, function, cleanup_floor, None, stmt);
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
            } => {
                self.local_enum_scopes.push(LocalEnumScope::default());
                let built = self.build_loop(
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
                );
                self.local_enum_scopes.pop();
                built
            }
            AstStmtData::Compound(stmts) => {
                let cleanup_floor = self.scope_cleanups.len();
                if let [marker, body] = stmts.as_slice() {
                    if marker.line == 0 && matches!(&marker.data, AstStmtData::Expr(AstExpr {
                        data: AstExprData::FuncCall { name, .. }, ..
                    }) if name == "__tuzo_task_cleanup_body") {
                        let exit = function.blocks.len();
                        function.blocks.push(self.new_block("task.cleanup.exit", stmt.line, stmt.col));
                        let previous = self.task_cleanup_target.replace((function_id, exit, cleanup_floor));
                        let built = self.build_stmt(function_id, function, block_id, body, &mut names.clone(), &mut locals.clone());
                        self.task_cleanup_target = previous;
                        if built && function.blocks[self.current_block].terminator.is_none() {
                            self.jump(function, exit, stmt);
                        }
                        self.current_block = exit;
                        return built;
                    }
                }
                let mut scope_names = names.clone();
                let mut scope_locals = locals.clone();
                self.local_enum_scopes.push(LocalEnumScope::default());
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
                        self.scope_cleanups.truncate(cleanup_floor);
                        self.local_enum_scopes.pop();
                        return false;
                    }
                    block_id = self.current_block;
                }
                self.emit_scope_cleanups(function_id, function, cleanup_floor, None, stmt);
                self.scope_cleanups.truncate(cleanup_floor);
                self.local_enum_scopes.pop();
                true
            }
            AstStmtData::NoArc(body) => {
                let noarc_region = std::mem::replace(&mut self.noarc_region, true);
                let built = self.build_stmt(function_id, function, block_id, body, names, locals);
                self.noarc_region = noarc_region;
                built
            }
            AstStmtData::Synchronized { lock, body } => {
                let object_ty = self.pointer_type(0);
                let token_ty = self.intern_type(Type::CLong);
                let Some(object) = self
                    .build_expr(function_id, function, lock, names, locals)
                    .and_then(|value| self.convert(function_id, function, value, object_ty, lock))
                else {
                    return false;
                };
                let acquire =
                    self.declare_external_call("tuzo_syncLock", vec![object_ty], token_ty);
                let unlock = self.declare_external_call("tuzo_syncUnlock", vec![token_ty], 0);
                let origin = self.synthetic_origin(stmt.line, stmt.col);
                let token = self
                    .emit_call(function_id, function, acquire, vec![object], origin)
                    .unwrap();
                let floor = self.scope_cleanups.len();
                self.scope_cleanups.push(ScopeCleanup {
                    function: function_id,
                    action: CleanupAction::Monitor { unlock, token },
                });
                let built = self.build_stmt(
                    function_id,
                    function,
                    self.current_block,
                    body,
                    names,
                    locals,
                );
                if built {
                    self.emit_scope_cleanups(function_id, function, floor, None, stmt);
                }
                self.scope_cleanups.truncate(floor);
                built
            }
            AstStmtData::Autoreleasepool(body) => {
                let pool_ty = self.opaque_type("tuzo_autoreleasepool");
                let token_ty = self.pointer_type(pool_ty);
                let push =
                    self.declare_external_call("tuzo_autoreleasepool_push", Vec::new(), token_ty);
                let pop = self.declare_external_call("tuzo_autoreleasepool_pop", vec![token_ty], 0);
                let origin = self.synthetic_origin(stmt.line, stmt.col);
                let token = self
                    .emit_call(function_id, function, push, Vec::new(), origin)
                    .unwrap();
                let floor = self.scope_cleanups.len();
                self.scope_cleanups.push(ScopeCleanup {
                    function: function_id,
                    action: CleanupAction::Pool { pop, token },
                });
                let built = self.build_stmt(function_id, function, block_id, body, names, locals);
                if built {
                    self.emit_scope_cleanups(function_id, function, floor, None, stmt);
                }
                self.scope_cleanups.truncate(floor);
                built
            }
            AstStmtData::Attributed {
                statement: Some(inner),
                ..
            } => self.build_stmt(function_id, function, block_id, inner, names, locals),
            AstStmtData::Return(value) => {
                let deduce_result = self
                    .block_context
                    .as_ref()
                    .is_some_and(|ctx| ctx.deduce_result);
                let convention = function.signature.result_ownership;
                let convention = (self.local_arc && convention != ResultOwnership::Unspecified)
                    .then_some(convention);
                let operand = if let Some(value) = value {
                    let built = if convention == Some(ResultOwnership::Retained) {
                        self.build_arc_rhs(function_id, function, value, names, locals)
                    } else {
                        self.build_expr(function_id, function, value, names, locals)
                    };
                    match built {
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
                            if deduce_result {
                                Some(operand)
                            } else {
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
                        }
                        None => return false,
                    }
                } else {
                    None
                };
                if let Some(ctx) = self.block_context.as_mut().filter(|ctx| ctx.deduce_result) {
                    // Clang SemaLambda.cpp:deduceClosureReturnType compares types before destination conversion.
                    let ty = operand
                        .as_ref()
                        .map_or(0, |value| self.module.operand_type(value).unwrap());
                    if *ctx.inferred_result.get_or_insert(ty) != ty {
                        self.error(
                            stmt.line,
                            stmt.col,
                            cst::i18n::tuir_block_inconsistent_returns(),
                        );
                        return false;
                    }
                    function.signature.result = ty;
                }
                let block_id = self.current_block;
                let transfer = value.as_ref().and_then(|value| {
                    let value = if convention.is_some() {
                        without_parens(value)
                    } else {
                        value
                    };
                    let AstExprData::VarRef { name, .. } = &value.data else {
                        return None;
                    };
                    let (address, _) = locals.get(name)?;
                    self.scope_cleanups
                        .iter()
                        .any(|local| {
                            local.function == function_id
                                && local.action == CleanupAction::ArcSlot(address.clone())
                        })
                        .then_some(address)
                });
                let mut independent_result = false;
                if let Some(convention) = convention {
                    let Some(value) = value else {
                        self.error(
                            stmt.line,
                            stmt.col,
                            "ARC-annotated function must return an object pointer",
                        );
                        return false;
                    };
                    let source = without_parens(value);
                    let mut null_source = source;
                    while let AstExprData::Paren(inner) | AstExprData::Cast { expr: inner, .. } =
                        &null_source.data
                    {
                        null_source = inner;
                    }
                    let nil = matches!(
                        null_source.kind,
                        ast::AstExprKind::Nil | ast::AstExprKind::Null | ast::AstExprKind::Nullptr
                    ) || matches!(null_source.data, AstExprData::Int(0));
                    let call = self
                        .direct_arc_call(source, names, locals)
                        .map(|(_, convention)| convention);
                    match convention {
                        ResultOwnership::Unspecified => unreachable!(),
                        ResultOwnership::Retained => {
                            let transfers_value = call == Some(ResultOwnership::Retained)
                                || (matches!(source.data, AstExprData::MsgSend { .. })
                                    && ownership::ownership_for_expr(source)
                                        == ownership::Ownership::Retained);
                            if transfer.is_none() && !nil && !transfers_value {
                                self.error(value.line, value.col, "retained return requires an owned local, retained result, or null constant");
                                return false;
                            }
                            if transfers_value {
                                self.settle_arc_value(
                                    function,
                                    operand.clone().unwrap(),
                                    tuir::ArcLocalOp::Transfer,
                                    source,
                                );
                            }
                        }
                        ResultOwnership::NotRetained => {
                            let parameter = matches!(&source.data, AstExprData::VarRef { name, .. } if names.contains_key(name));
                            if !nil && !parameter && call != Some(ResultOwnership::NotRetained) {
                                self.error(value.line, value.col, "unretained return requires a parameter, unretained call, or null constant");
                                return false;
                            }
                        }
                    }
                    independent_result = nil || convention == ResultOwnership::Retained;
                }
                let mut autorelease_result = None;
                // Clang CGStmt.cpp, EmitReturnStmt: null returns can run every local cleanup.
                if transfer.is_none()
                    && !independent_result
                    && matches!(
                        self.module.types[function.signature.result],
                        Type::Pointer(_)
                    )
                    && self.scope_cleanups.iter().any(|local| {
                        local.function == function_id
                            && matches!(local.action, CleanupAction::ArcSlot(_))
                    })
                    && (self.emit_c
                        || !value
                            .as_deref()
                            .is_some_and(|value| self.is_zero_constant(value)))
                {
                    let source = value.as_deref().map(without_parens);
                    let borrowed_message = source.filter(|source| {
                        matches!(source.data, AstExprData::MsgSend { .. })
                            && ownership::ownership_for_expr(source)
                                == ownership::Ownership::Unretained
                    });
                    if self.emit_c
                        || !self.local_arc
                        || self.noarc_region
                        || convention.is_some()
                        || !self.is_object_pointer(function.signature.result)
                        || borrowed_message.is_none()
                    {
                        self.error(stmt.line, stmt.col, "pointer return with live owning locals requires an explicit local transfer in the TUIR ARC slice");
                        return false;
                    }
                    let source = borrowed_message.unwrap();
                    let Some(object) = self.object_pointer_type(source.line, source.col) else {
                        return false;
                    };
                    let Some(result) = self.convert(
                        function_id,
                        function,
                        operand.clone().unwrap(),
                        object,
                        source,
                    ) else {
                        return false;
                    };
                    // Clang CodeGen/CGCall.cpp EmitFunctionEpilog autoreleases the retained result after local cleanups.
                    let origin = self.synthetic_origin(source.line, source.col);
                    let retain = self.declare_external_call("tuzo_retain", vec![object], object);
                    self.emit_call(
                        function_id,
                        function,
                        retain,
                        vec![result.clone()],
                        origin.clone(),
                    );
                    autorelease_result = Some((object, result, origin));
                }
                self.emit_scope_cleanups(function_id, function, 0, transfer, stmt);
                if let Some((object, result, origin)) = autorelease_result {
                    let autorelease =
                        self.declare_external_call("tuzo_autorelease", vec![object], object);
                    self.emit_call(function_id, function, autorelease, vec![result], origin);
                }
                function.blocks[block_id].terminator = Some(Terminator::Return(operand));
                function.blocks[block_id].terminator_origin =
                    Some(self.node_origin(stmt.line, stmt.col, stmt.end_line, stmt.end_col));
                true
            }
            AstStmtData::Decl(decl) => {
                self.current_block = block_id;
                self.build_local_decl(function_id, function, decl, None, None, names, locals)
            }
            AstStmtData::Expr(expr) => {
                self.build_discarded_expr(function_id, function, expr, names, locals)
            }
            AstStmtData::If { cond, then, else_ } => {
                let Some(condition) = self.build_expr(function_id, function, cond, names, locals)
                else {
                    return false;
                };
                let Some(condition) = self.to_bool(function_id, function, condition, cond) else {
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
            AstStmtData::Case { value, body } => {
                let scope = ConstantScope {
                    names,
                    locals,
                    initializing: None,
                };
                let Some((ConstantValue::Integer(raw), _)) =
                    self.constant_value_in(value, Some(scope))
                else {
                    self.error(
                        value.line,
                        value.col,
                        "case label must be an integer constant expression",
                    );
                    return false;
                };
                self.build_switch_label(function_id, function, stmt, body, Some(raw), names, locals)
            }
            AstStmtData::Default(body) => {
                self.build_switch_label(function_id, function, stmt, body, None, names, locals)
            }
            AstStmtData::Goto(name) => {
                self.build_goto(function_id, function, stmt, name);
                true
            }
            AstStmtData::Label(name) => {
                if !self.defined_labels.insert(name.clone()) {
                    self.error(stmt.line, stmt.col, cst::i18n::tuir_duplicate_label(name));
                    return false;
                }
                let target = match self.label_blocks.get(name) {
                    Some(block) => *block,
                    None => {
                        let block = function.blocks.len();
                        let mut origin =
                            self.node_origin(stmt.line, stmt.col, stmt.end_line, stmt.end_col);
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
                {
                    let active = self
                        .scope_cleanups
                        .iter()
                        .filter(|local| local.function == function_id)
                        .map(|local| local.action.clone())
                        .collect();
                    self.label_cleanup_states.insert(
                        name.clone(),
                        LabelState {
                            active,
                            statement_expression_path: self.statement_expression_path.clone(),
                        },
                    );
                }
                self.jump(function, target, stmt);
                self.current_block = target;
                true
            }
            AstStmtData::Asm { .. } => self
                .build_inline_asm(function_id, function, stmt, names, locals)
                .is_some(),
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

    fn build_inline_asm(
        &mut self,
        function_id: usize,
        function: &mut Function,
        stmt: &AstStmt,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<()> {
        let AstStmtData::Asm {
            is_volatile,
            is_goto,
            template,
            outputs,
            inputs,
            clobbers,
            labels,
            goto_targets,
        } = &stmt.data
        else {
            unreachable!();
        };
        let unsupported = outputs.len() > 1
            || (*is_goto && (!outputs.is_empty() || labels.is_empty()))
            || outputs
                .iter()
                .any(|output| !matches!(output.constraint.as_str(), "=r" | "+r" | "=&r" | "+&r"))
            || inputs.iter().any(|input| input.constraint != "r")
            || clobbers
                .iter()
                .any(|clobber| !matches!(clobber.as_str(), "cc" | "memory"));
        if unsupported {
            self.error(
                stmt.line,
                stmt.col,
                "asm constraints are outside the TUIR register subset",
            );
            return None;
        }
        let tied = outputs
            .first()
            .is_some_and(|output| output.constraint.starts_with('+'));
        let operand_count = outputs.len() + inputs.len() + usize::from(tied);
        let mut operand_names = HashMap::new();
        for (index, name) in outputs
            .iter()
            .chain(inputs)
            .map(|operand| operand.name.as_deref())
            .chain(std::iter::repeat_n(None, usize::from(tied)))
            .chain(labels.iter().map(|label| Some(label.as_str())))
            .enumerate()
        {
            if let Some(name) = name {
                if operand_names.insert(name, index).is_some() {
                    self.error(
                        stmt.line,
                        stmt.col,
                        format!("duplicate asm operand name `{name}`"),
                    );
                    return None;
                }
            }
        }
        let decoded = String::from_utf8(ast::decode_string_bytes(template)).ok();
        let extended = operand_count != 0 || *is_goto || !clobbers.is_empty();
        let template = decoded
            .filter(|text| !text.contains('\0'))
            .and_then(|text| {
                if extended {
                    translate_asm_template(&text, &operand_names, operand_count, labels.len())
                } else {
                    Some(text.replace('$', "$$"))
                }
            });
        let Some(template) = template else {
            self.error(
                stmt.line,
                stmt.col,
                "invalid or unsupported asm template operand",
            );
            return None;
        };
        let mut constraints = Vec::new();
        let mut args = Vec::new();
        let mut output_slot = None;
        let mut tied_value = None;
        if let Some(output) = outputs.first() {
            let (address, ty) =
                self.build_lvalue(function_id, function, &output.expr, names, locals)?;
            if !self.module.types[ty].is_integer() {
                self.error(
                    output.expr.line,
                    output.expr.col,
                    "asm register output must be an integer lvalue",
                );
                return None;
            }
            // Clang CGStmt.cpp, AsmConstraintsInfo::HandleOutputConstraints: a '+' output supplies a tied input.
            if tied {
                tied_value =
                    self.emit_load(function_id, function, address.clone(), ty, &output.expr);
            }
            constraints.push(format!("={}", &output.constraint[1..]));
            output_slot = Some((address, ty, &output.expr));
        }
        for input in inputs {
            args.push(self.build_expr(function_id, function, &input.expr, names, locals)?);
            constraints.push("r".into());
        }
        if let Some(value) = tied_value {
            args.push(value);
            constraints.push("0".into());
        }
        constraints.extend(labels.iter().map(|_| "!i".into()));
        constraints.extend(clobbers.iter().map(|clobber| format!("~{{{clobber}}}")));
        let constraints = constraints.join(",");
        let origin = Some(self.node_origin(stmt.line, stmt.col, stmt.end_line, stmt.end_col));
        let source = self.current_block;
        // Clang CGStmt.cpp, AsmConstraintsInfo::EmitAsmStmt: output-free asm is effectful and asm goto uses callbr.
        if *is_goto {
            let fallthrough = function.blocks.len();
            function
                .blocks
                .push(self.new_block("asm.fallthrough", stmt.line, stmt.col));
            let mut targets = Vec::new();
            for label in goto_targets.as_ref().unwrap_or(labels) {
                let edge = function.blocks.len();
                function
                    .blocks
                    .push(self.new_block("asm.edge", stmt.line, stmt.col));
                self.current_block = edge;
                self.build_goto(function_id, function, stmt, label);
                targets.push(edge);
            }
            function.blocks[source].terminator = Some(Terminator::AsmGoto {
                template,
                constraints,
                args,
                fallthrough,
                targets,
            });
            function.blocks[source].terminator_origin = origin;
            self.current_block = fallthrough;
        } else {
            let result = output_slot.as_ref().map(|(_, ty, _)| {
                self.module.add_value(Value {
                    ty: *ty,
                    kind: ValueKind::Instruction {
                        function: function_id,
                        block: source,
                        index: function.blocks[source].instructions.len(),
                    },
                    origin: origin.clone(),
                })
            });
            function.blocks[source]
                .instructions
                .push(Instruction::InlineAsm {
                    result,
                    template,
                    constraints,
                    args,
                    side_effect: *is_volatile || outputs.is_empty(),
                    origin,
                });
            if let (Some(result), Some((address, _, expr))) = (result, output_slot) {
                self.emit_lvalue_store(function, address, Operand::Value(result), expr, Some(expr));
            }
        }
        Some(())
    }

    fn build_goto(
        &mut self,
        function_id: usize,
        function: &mut Function,
        stmt: &AstStmt,
        name: &String,
    ) {
        let source = self.current_block;
        let active: Vec<CleanupAction> = self
            .scope_cleanups
            .iter()
            .filter(|local| local.function == function_id)
            .map(|local| local.action.clone())
            .collect();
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
        {
            self.goto_cleanup_edges.push(GotoCleanupEdge {
                source,
                target: name.clone(),
                active,
                statement_expression_path: self.statement_expression_path.clone(),
                line: stmt.line,
                col: stmt.col,
            });
        }
        self.jump(function, target, stmt);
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

    fn resolve_goto_cleanup_edges(&mut self, function: &mut Function) -> bool {
        let edges = std::mem::take(&mut self.goto_cleanup_edges);
        for edge in edges {
            // Clang JumpDiagnostics.cpp:BuildScopeInformation permits exits but not entry.
            let label = &self.label_cleanup_states[&edge.target];
            if !edge
                .statement_expression_path
                .starts_with(&label.statement_expression_path)
            {
                self.error(
                    edge.line,
                    edge.col,
                    format!("goto to `{}` enters a statement expression", edge.target),
                );
                return false;
            }
            let target_state = &label.active;
            if let Some(action) = target_state.iter().find(|target| {
                !matches!(
                    target,
                    CleanupAction::LocalTypedef {
                        variable: false,
                        ..
                    } | CleanupAction::WeakCapture { .. }
                ) && !edge.active.contains(target)
            }) {
                let scope = match action {
                    CleanupAction::ArcSlot(_) => "an owning local's lifetime",
                    CleanupAction::WeakSlot { .. } => "a weak local's lifetime",
                    CleanupAction::WeakCapture { .. } => "a weak Block capture's lifetime",
                    CleanupAction::BlockByref { .. } => "a `__block` variable's lifetime",
                    CleanupAction::VariableRow(_)
                    | CleanupAction::VariableRowAliasPointer { .. } => {
                        "a variable-length array pointer's scope"
                    }
                    CleanupAction::LocalTypedef { .. } => {
                        "a variable-length array typedef's scope"
                    }
                    CleanupAction::StackRestore(_) => "a variable-length array's scope",
                    CleanupAction::Pool { .. } => "an autorelease pool",
                    CleanupAction::Monitor { .. } => "a synchronized block",
                };
                self.error(
                    edge.line,
                    edge.col,
                    format!("goto to `{}` enters {scope}", edge.target),
                );
                return false;
            }
            let drops: Vec<CleanupAction> = edge
                .active
                .iter()
                .filter(|active| !target_state.contains(active))
                .cloned()
                .collect();
            let Some(block) = function.blocks.get_mut(edge.source) else {
                continue;
            };
            let origin = self.synthetic_origin(edge.line, edge.col);
            for action in drops.into_iter().rev() {
                block
                    .instructions
                    .extend(action.instruction(None, origin.clone()));
            }
        }
        true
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
        self.error(line, col, cst::i18n::tuir_undefined_goto_label(name));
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
                Some(Terminator::AsmGoto {
                    fallthrough,
                    targets,
                    ..
                }) => std::iter::once(*fallthrough)
                    .chain(targets.iter().copied())
                    .collect(),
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
        let cleanup_floor = self.scope_cleanups.len();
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
                self.scope_cleanups.truncate(cleanup_floor);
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
            cleanup_floor: self.scope_cleanups.len(),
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
            self.scope_cleanups.truncate(cleanup_floor);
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
                if self.build_discarded_expr(function_id, function, incr, &names, &locals) == false
                {
                    self.scope_cleanups.truncate(cleanup_floor);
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
            if let Some(cond) = cond {
                let Some(value) = self.build_expr(function_id, function, cond, &names, &locals)
                else {
                    self.scope_cleanups.truncate(cleanup_floor);
                    return false;
                };
                let Some(value) = self.to_bool(function_id, function, value, cond) else {
                    self.scope_cleanups.truncate(cleanup_floor);
                    return false;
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
                // CGStmt.cpp, EmitForStmt: an omitted condition never takes the exit edge.
                self.jump(function, body_block, stmt);
            }
        } else {
            function.blocks[condition].terminator = Some(Terminator::Unreachable);
            function.blocks[condition].terminator_origin =
                Some(self.synthetic_origin(stmt.line, stmt.col));
        }
        self.current_block = exit;
        self.emit_scope_cleanups(function_id, function, cleanup_floor, None, stmt);
        self.scope_cleanups.truncate(cleanup_floor);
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
        let Some(value) = self.promote_bitfield_operand(function_id, function, value, expr) else {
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

        let end = function.blocks.len();
        function
            .blocks
            .push(self.new_block("switch.end", stmt.line, stmt.col));
        let dispatch = function.blocks.len();
        function
            .blocks
            .push(self.new_block("switch.dispatch", stmt.line, stmt.col));
        self.jump(function, dispatch, stmt);

        // Lower labels in source order so case expressions see preceding declarations.
        let body_entry = function.blocks.len();
        function
            .blocks
            .push(self.new_block("switch.body", stmt.line, stmt.col));
        self.current_block = body_entry;
        self.control_targets.push(ControlTarget::Switch {
            exit: end,
            cleanup_floor: self.scope_cleanups.len(),
        });
        self.switch_labels.push(Vec::new());
        let built = self.build_stmt(
            function_id,
            function,
            body_entry,
            body,
            &mut names.clone(),
            &mut locals.clone(),
        );
        let labels = self.switch_labels.pop().unwrap();
        self.control_targets.pop();
        if !built {
            return false;
        }
        self.jump(function, end, stmt);

        let mut seen: HashMap<u128, ()> = HashMap::new();
        let mut default_block = None;
        for label in &labels {
            match label.value {
                Some(raw) => {
                    let key = case_key(&promoted_ty, raw, self.data_model);
                    if seen.insert(key, ()).is_some() {
                        self.error(
                            label.line,
                            label.col,
                            "duplicate `case` value in one switch",
                        );
                        return false;
                    }
                }
                None => {
                    if default_block.is_some() {
                        self.error(
                            label.line,
                            label.col,
                            "multiple `default` labels in one switch",
                        );
                        return false;
                    }
                    default_block = Some(label.block);
                }
            }
        }

        self.current_block = dispatch;
        for label in &labels {
            let Some(raw) = label.value else {
                continue;
            };
            let Some(constant) = self.emit_int_const(
                function_id,
                function,
                promoted,
                case_text(&promoted_ty, raw, self.data_model),
                expr,
            ) else {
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

        self.current_block = end;
        true
    }

    fn build_switch_label(
        &mut self,
        function_id: usize,
        function: &mut Function,
        stmt: &AstStmt,
        body: &AstStmt,
        value: Option<i128>,
        names: &mut HashMap<String, tuir::ValueId>,
        locals: &mut HashMap<String, (Operand, usize)>,
    ) -> bool {
        let Some(floor) = self
            .control_targets
            .iter()
            .rev()
            .find_map(|target| match target {
                ControlTarget::Switch { cleanup_floor, .. } => Some(*cleanup_floor),
                ControlTarget::Loop { .. } => None,
            })
        else {
            let keyword = if value.is_some() { "case" } else { "default" };
            self.error(
                stmt.line,
                stmt.col,
                format!("`{keyword}` label is not inside a switch"),
            );
            return false;
        };
        if self.scope_cleanups[floor..]
            .iter()
            .any(|local| matches!(local.action, CleanupAction::WeakSlot { .. }))
        {
            self.error(
                stmt.line,
                stmt.col,
                "switch dispatch enters a weak local's scope",
            );
            return false;
        }
        if self.scope_cleanups[floor..]
            .iter()
            .any(|local| matches!(local.action, CleanupAction::BlockByref { .. }))
        {
            self.error(
                stmt.line,
                stmt.col,
                "switch dispatch enters a `__block` variable's scope",
            );
            return false;
        }
        if self.scope_cleanups[floor..].iter().any(|local| {
            matches!(
                local.action,
                CleanupAction::StackRestore(_)
                    | CleanupAction::VariableRow(_)
                    | CleanupAction::VariableRowAliasPointer { .. }
                    | CleanupAction::LocalTypedef { variable: true, .. }
            )
        }) {
            self.error(
                stmt.line,
                stmt.col,
                "switch dispatch enters a variable-length array's scope",
            );
            return false;
        }
        let block = function.blocks.len();
        let label = if value.is_some() {
            "switch.case"
        } else {
            "switch.default"
        };
        function
            .blocks
            .push(self.new_block(label, stmt.line, stmt.col));
        self.switch_labels.last_mut().unwrap().push(SwitchLabel {
            block,
            value,
            line: stmt.line,
            col: stmt.col,
        });
        self.jump(function, block, stmt);
        self.current_block = block;
        self.build_stmt(function_id, function, block, body, names, locals)
    }

    fn complex_binary(
        &mut self,
        function_id: usize,
        function: &mut Function,
        op: i32,
        lhs: Operand,
        rhs: Operand,
        expr: &AstExpr,
    ) -> Option<Operand> {
        let component_type = |id: usize| match self.module.types[id] {
            Type::Complex(component) => Some(component),
            ref ty if ty.is_float() => Some(id),
            _ => None,
        };
        let left = component_type(self.module.operand_type(&lhs)?);
        let right = component_type(self.module.operand_type(&rhs)?);
        let component = match (left, right) {
            (Some(left), Some(right)) => self.common_float_type(left, right)?,
            _ => left.or(right)?,
        };
        let (a, b) = self.complex_parts(function_id, function, lhs, component, expr)?;
        let (c, d) = self.complex_parts(function_id, function, rhs, component, expr)?;
        let mut bin = |this: &mut Self, op, lhs, rhs| {
            this.emit_float_bin(function_id, function, op, lhs, rhs, component, expr)
        };
        let (real, imaginary) = match (op, b, d) {
            (4, b, d) => (
                bin(self, FloatBinOp::Add, a, c)?,
                match (b, d) {
                    (Some(b), Some(d)) => bin(self, FloatBinOp::Add, b, d)?,
                    (b, d) => b.or(d)?,
                },
            ),
            (5, b, d) => (
                bin(self, FloatBinOp::Sub, a, c)?,
                match (b, d) {
                    (Some(b), Some(d)) => bin(self, FloatBinOp::Sub, b, d)?,
                    (Some(b), None) => b,
                    (None, Some(d)) => {
                        self.emit_float_neg(function_id, function, d, component, expr)?
                    }
                    (None, None) => return None,
                },
            ),
            (1, Some(b), None) => (
                bin(self, FloatBinOp::Mul, a, c.clone())?,
                bin(self, FloatBinOp::Mul, b, c)?,
            ),
            (1, None, Some(d)) => (
                bin(self, FloatBinOp::Mul, a.clone(), c)?,
                bin(self, FloatBinOp::Mul, a, d)?,
            ),
            (2, Some(b), None) => (
                bin(self, FloatBinOp::Div, a, c.clone())?,
                bin(self, FloatBinOp::Div, b, c)?,
            ),
            (1 | 2, b, Some(d)) => {
                let b = match b {
                    Some(b) => b,
                    None => {
                        self.emit_float_const(function_id, function, component, "0.0".into(), expr)?
                    }
                };
                // clang/lib/CodeGen/CGExprComplex.cpp, EmitComplexBinOpLibCall: compiler-rt handles exceptional inputs.
                let long_double = self.module.types[component] == Type::CLongDouble;
                let quad = long_double && self.data_model.aapcs64;
                let name = match (op, &self.module.types[component], quad) {
                    (1, _, true) => "__multc3",
                    (2, _, true) => "__divtc3",
                    (1, Type::CFloat, _) => "__mulsc3",
                    (2, Type::CFloat, _) => "__divsc3",
                    (1, _, _) => "__muldc3",
                    _ => "__divdc3",
                };
                let abi_component = if long_double && !quad {
                    self.intern_type(Type::CDouble)
                } else {
                    component
                };
                let mut args = Vec::with_capacity(4);
                for value in [a, b, c, d] {
                    args.push(self.convert(function_id, function, value, abi_component, expr)?);
                }
                let abi_result = self.intern_type(Type::Complex(abi_component));
                let callee = self.declare_external_call(name, vec![abi_component; 4], abi_result);
                let origin = self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col);
                let value = self.emit_call(function_id, function, callee, args, origin)?;
                let result = self.intern_type(Type::Complex(component));
                return self.convert(function_id, function, value, result, expr);
            }
            _ => {
                self.error(
                    expr.line,
                    expr.col,
                    "unsupported complex arithmetic operator",
                );
                return None;
            }
        };
        self.complex_value(function_id, function, component, real, imaginary, expr)
    }

    fn compare_complex(
        &mut self,
        function_id: usize,
        function: &mut Function,
        lhs: Operand,
        rhs: Operand,
        equal: bool,
        expr: &AstExpr,
    ) -> Option<Operand> {
        let component = |value: &Operand| {
            let ty = self.module.operand_type(value)?;
            match self.module.types[ty] {
                Type::Complex(component) => Some(component),
                ref kind if kind.is_float() => Some(ty),
                _ => None,
            }
        };
        let common = match (component(&lhs), component(&rhs)) {
            (Some(left), Some(right)) => self.common_float_type(left, right)?,
            (left, right) => left.or(right)?,
        };
        // Clang CGExprScalar.cpp, ScalarExprEmitter::EmitCompare: compare both components.
        let (lhs_real, lhs_imaginary) =
            self.complex_parts(function_id, function, lhs, common, expr)?;
        let (rhs_real, rhs_imaginary) =
            self.complex_parts(function_id, function, rhs, common, expr)?;
        let (lhs_imaginary, rhs_imaginary) = match (lhs_imaginary, rhs_imaginary) {
            (Some(left), Some(right)) => (left, right),
            (left, right) => (
                left.or(right)?,
                self.emit_float_const(function_id, function, common, "0.0".into(), expr)?,
            ),
        };
        let predicate = if equal {
            FloatCmpOp::Eq
        } else {
            FloatCmpOp::Ne
        };
        let real = self.emit_float_cmp(
            function_id,
            function,
            predicate,
            lhs_real,
            rhs_real,
            common,
            expr,
        )?;
        let imaginary = self.emit_float_cmp(
            function_id,
            function,
            predicate,
            lhs_imaginary,
            rhs_imaginary,
            common,
            expr,
        )?;
        let int = self.intern_type(Type::CInt);
        let real = self.convert(function_id, function, real, int, expr)?;
        let imaginary = self.convert(function_id, function, imaginary, int, expr)?;
        let op = if equal { IntBinOp::And } else { IntBinOp::Or };
        let result = self.emit_int_bin(function_id, function, op, real, imaginary, int, expr)?;
        self.to_bool(function_id, function, result, expr)
    }

    fn complex_parts(
        &mut self,
        function_id: usize,
        function: &mut Function,
        value: Operand,
        component: usize,
        expr: &AstExpr,
    ) -> Option<(Operand, Option<Operand>)> {
        let ty = self.module.operand_type(&value)?;
        let Type::Complex(source) = self.module.types[ty] else {
            return Some((
                self.convert(function_id, function, value, component, expr)?,
                None,
            ));
        };
        let slot = self.emit_alloca(function_id, function, ty, expr)?;
        self.emit_store(function_id, function, slot.clone(), value, expr);
        let real_address =
            self.emit_field_address(function_id, function, slot.clone(), 0, source, expr)?;
        let imaginary_address =
            self.emit_field_address(function_id, function, slot, 1, source, expr)?;
        let real = self.emit_load(function_id, function, real_address, source, expr)?;
        let imaginary = self.emit_load(function_id, function, imaginary_address, source, expr)?;
        Some((
            self.convert(function_id, function, real, component, expr)?,
            Some(self.convert(function_id, function, imaginary, component, expr)?),
        ))
    }

    fn complex_value(
        &mut self,
        function_id: usize,
        function: &mut Function,
        component: usize,
        real: Operand,
        imaginary: Operand,
        expr: &AstExpr,
    ) -> Option<Operand> {
        let ty = self.intern_type(Type::Complex(component));
        let slot = self.emit_alloca(function_id, function, ty, expr)?;
        for (field, value) in [real, imaginary].into_iter().enumerate() {
            let address = self.emit_field_address(
                function_id,
                function,
                slot.clone(),
                field,
                component,
                expr,
            )?;
            self.emit_store(function_id, function, address, value, expr);
        }
        self.emit_load(function_id, function, slot, ty, expr)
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
        // clang/lib/CodeGen/CGExprComplex.cpp, EmitCast: convert complex components independently.
        if let Some(Type::Complex(component)) = target_ty {
            let (real, imaginary) =
                self.complex_parts(function_id, function, value, component, expr)?;
            let imaginary = match imaginary {
                Some(value) => value,
                None => {
                    self.emit_float_const(function_id, function, component, "0.0".into(), expr)?
                }
            };
            return self.complex_value(function_id, function, component, real, imaginary, expr);
        }
        if let Some(Type::Complex(component)) = source_ty {
            let (real, imaginary) =
                self.complex_parts(function_id, function, value, component, expr)?;
            if target_ty == Some(Type::Bool) {
                let real = self.to_bool(function_id, function, real, expr)?;
                let imaginary = self.to_bool(function_id, function, imaginary?, expr)?;
                let int = self.intern_type(Type::CInt);
                let real = self.convert(function_id, function, real, int, expr)?;
                let imaginary = self.convert(function_id, function, imaginary, int, expr)?;
                let either = self.emit_int_bin(
                    function_id,
                    function,
                    IntBinOp::Or,
                    real,
                    imaginary,
                    int,
                    expr,
                )?;
                return self.to_bool(function_id, function, either, expr);
            }
            return self.convert(function_id, function, real, target, expr);
        }
        // Clang SemaExpr.cpp, CheckAssignmentConstraints: Block/void pointer conversions preserve the address.
        if !self.emit_c
            && matches!(
                (&source_ty, &target_ty),
                (Some(Type::Block(_)), Some(Type::Pointer(pointee)))
                    | (Some(Type::Pointer(pointee)), Some(Type::Block(_)))
                    if self.module.types[*pointee] == Type::Void
            )
        {
            return self.emit_ptr_cast(function_id, function, value, target, expr);
        }
        if target_ty == Some(Type::Nullptr) {
            if self.nullptr_constant(expr) {
                return self.emit_null_pointer(function_id, function, target, expr);
            }
            self.error(
                expr.line,
                expr.col,
                "conversion to nullptr_t requires a null pointer constant",
            );
            return None;
        }
        if source_ty == Some(Type::Nullptr) && target_ty == Some(Type::Bool) {
            return Some(Operand::Bool(false));
        }
        if let (Some(Type::Pointer(from)), Some(Type::Pointer(to))) =
            (source_ty.clone(), target_ty.clone())
        {
            let from_void = self.module.types.get(from) == Some(&Type::Void);
            let to_void = self.module.types.get(to) == Some(&Type::Void);
            if from_void
                || to_void
                || ((self.parameter_row(from).is_some()
                    || self.parameter_row(to).is_some()
                    || self.variable_rows.contains_key(&from)
                    || self.variable_rows.contains_key(&to))
                    && self.compatible_array_rows(from, to))
            {
                return self.emit_ptr_cast(function_id, function, value, target, expr);
            }
            if self.is_object_pointer(source) && self.is_object_pointer(target) {
                return self.emit_ptr_cast(function_id, function, value, target, expr);
            }
            if self.is_object_pointer(source) && self.is_object_pointer(to) {
                self.error(expr.line, expr.col, "expected a pointer to an object reference slot; use '&' to take the address of a reference");
                return None;
            }
            if self.is_object_pointer(from) && self.is_object_pointer(target) {
                self.error(
                    expr.line,
                    expr.col,
                    "expected an object reference; dereference the slot pointer with '*'",
                );
                return None;
            }
            let runtime_tag = |id, tag: &str| match self.module.types.get(id) {
                Some(
                    Type::Struct {
                        name,
                        is_union: false,
                        ..
                    }
                    | Type::Opaque(name),
                ) => name == tag,
                _ => false,
            };
            if !self.emit_c {
                // Clang SemaExpr.cpp, checkPointerTypesForAssignment: compare pointee types.
                let class_metadata = self.objects.as_ref().and_then(|model| model.npclass_struct);
                if (class_metadata == Some(from) && runtime_tag(to, "NPClass"))
                    || (class_metadata == Some(to) && runtime_tag(from, "NPClass"))
                    || (self.class_of_type_id(source).is_some() && runtime_tag(to, "NPObject"))
                    || (self.class_of_type_id(target).is_some() && runtime_tag(from, "NPObject"))
                {
                    return self.emit_ptr_cast(function_id, function, value, target, expr);
                }
            } else if self.checked_eh
                && matches!(
                    (self.module.types.get(from), self.module.types.get(to)),
                    (Some(Type::Struct { name, .. }), Some(Type::Opaque(tag)))
                        if name == "NPClass" && name == tag
                )
            {
                return self.emit_ptr_cast(function_id, function, value, target, expr);
            }
        }
        if matches!(
            target_ty,
            Some(Type::Pointer(_) | Type::Function(_) | Type::Block(_))
        ) && (self.zero_constant(function, &value)
            || (matches!(target_ty, Some(Type::Block(_))) && self.nullptr_constant(expr)))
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
        let (value, ty) = if matches!(self.module.types.get(ty), Some(Type::Block(_))) {
            let pointer = self.pointer_type(0);
            (
                self.emit_ptr_cast(function_id, function, value, pointer, expr)?,
                pointer,
            )
        } else {
            (value, ty)
        };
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

    fn emit_ptr_int_cast(
        &mut self,
        function_id: usize,
        function: &mut Function,
        value: Operand,
        target: usize,
        expr: &AstExpr,
    ) -> Operand {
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
        function.blocks[block]
            .instructions
            .push(Instruction::PtrIntCast {
                result,
                value,
                target,
                origin,
            });
        Operand::Value(result)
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
        function.blocks[block]
            .instructions
            .push(Instruction::PtrCast {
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
        function.blocks[block]
            .instructions
            .push(Instruction::NullPointer {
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

    fn unregister_weak_slot(
        &mut self,
        function_id: usize,
        function: &mut Function,
        address: Operand,
        expr: &AstExpr,
    ) -> Option<Operand> {
        let object = self.object_pointer_type(expr.line, expr.col)?;
        let slot = self.pointer_type(object);
        let address = self.emit_ptr_cast(function_id, function, address, slot, expr)?;
        let unregister = self.declare_external_call("tuzo_weakUnregister", vec![slot], 0);
        let origin = self.synthetic_origin(expr.line, expr.col);
        self.emit_call(
            function_id,
            function,
            unregister,
            vec![address.clone()],
            origin,
        );
        Some(address)
    }

    fn store_weak_slot(
        &mut self,
        function_id: usize,
        function: &mut Function,
        address: Operand,
        value: Operand,
        expr: &AstExpr,
    ) -> Option<()> {
        self.unregister_weak_slot(function_id, function, address.clone(), expr)?;
        self.init_weak_slot(function_id, function, address, value, expr)
    }

    fn init_weak_slot(
        &mut self,
        function_id: usize,
        function: &mut Function,
        address: Operand,
        value: Operand,
        expr: &AstExpr,
    ) -> Option<()> {
        self.emit_store(function_id, function, address.clone(), value.clone(), expr);
        let object = self.object_pointer_type(expr.line, expr.col)?;
        let slot = self.pointer_type(object);
        let slot_address = self.emit_ptr_cast(function_id, function, address, slot, expr)?;
        let value = self.convert(function_id, function, value, object, expr)?;
        let register = self.declare_external_call("tuzo_weakRegister", vec![slot, object], 0);
        let origin = self.synthetic_origin(expr.line, expr.col);
        self.emit_call(
            function_id,
            function,
            register,
            vec![slot_address, value],
            origin,
        );
        Some(())
    }

    fn reject_managed_ivar_address(
        &mut self,
        operand: &AstExpr,
        function: &Function,
        address: &Operand,
    ) -> bool {
        if self.is_weak_ivar_address(function, address) {
            self.error(
                operand.line,
                operand.col,
                "taking the address of a weak ivar is outside the TUIR ARC slice",
            );
            true
        } else if self.is_strong_ivar_address(function, address) {
            self.error(
                operand.line,
                operand.col,
                "taking the address of a strong ivar is outside the TUIR ARC slice",
            );
            true
        } else {
            false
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
        if self
            .block_byref_target_kind(operand, names, locals)
            .is_some_and(|(managed, _)| managed)
        {
            self.error(
                operand.line,
                operand.col,
                "taking the address of a managed `__block` variable is outside the TUIR ARC slice",
            );
            return None;
        }
        if self.is_weak_local_target(operand, locals) {
            self.error(
                operand.line,
                operand.col,
                "taking the address of a weak local is outside the TUIR slice",
            );
            return None;
        }
        let (address, ty) = self.build_lvalue(function_id, function, operand, names, locals)?;
        if self.outcome_owner_type(ty).is_some() {
            self.error(operand.line, operand.col, "cannot take the address of an NPTaskOutcome value");
            return None;
        }
        if self.reject_managed_ivar_address(operand, function, &address) {
            return None;
        }
        if self.module.atomic_element(ty).is_some() {
            self.error(
                operand.line,
                operand.col,
                "`_Atomic` object addresses cannot be used as ordinary pointers in TUIR C5c",
            );
            return None;
        }
        Some(address)
    }

    fn build_compound_literal(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        ty: usize,
        initializer: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<Operand> {
        // Clang CGExpr.cpp, EmitCompoundLiteralLValue: reserve storage and initialize at evaluation.
        let address = self.emit_alloca(function_id, function, ty, expr)?;
        self.build_local_initializer(
            function_id,
            function,
            address.clone(),
            ty,
            initializer,
            names,
            locals,
            None,
        )
        .then_some(address)
    }

    fn build_lvalue(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<(Operand, usize)> {
        let expr = self.resolve_lvalue_selection(expr, names, locals)?;
        match &expr.data {
            AstExprData::VarRef { name, .. } => {
                if let Some((address, ty)) = locals.get(name) {
                    if self.scope_cleanups.iter().any(|local| {
                        local.function == function_id
                            && local.action == CleanupAction::ArcSlot(address.clone())
                    }) {
                        self.error(expr.line, expr.col, "taking the address of an owning local is outside the TUIR local ARC slice");
                        return None;
                    }
                    if let Some(array_ty) = self
                        .variable_array_object(expr, locals)
                        .map(|array| array.ty)
                    {
                        let pointer = self.pointer_type(array_ty);
                        let address = self.emit_ptr_cast(
                            function_id,
                            function,
                            address.clone(),
                            pointer,
                            expr,
                        )?;
                        return Some((address, array_ty));
                    }
                    return Some((
                        self.local_storage_address(function_id, function, expr, address, *ty)?,
                        *ty,
                    ));
                }
                if self.is_block_free_name(names, locals, name) {
                    let ty = self.block_free_type(name)?;
                    if self.block_free_is_byref(name) {
                        let cell = self.block_capture_operand(function_id, function, expr, name)?;
                        return Some((
                            self.block_byref_address(
                                function_id,
                                function,
                                expr,
                                cell,
                                ty,
                                self.block_free_byref_kind(name)?.0,
                            )?,
                            ty,
                        ));
                    }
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
                if !names.contains_key(name) {
                    if self.globals.contains_key(name) {
                        return self.global_lvalue(function_id, function, expr, name);
                    }
                    if let Some(global) = self.header_globals.get(name).cloned() {
                        return self.header_global_address(
                            function_id,
                            function,
                            expr,
                            name,
                            &global,
                        );
                    }
                }
                self.error(expr.line, expr.col, cst::i18n::tuir_unknown_local(name));
                None
            }
            AstExprData::Paren(inner) => {
                self.build_lvalue(function_id, function, inner, names, locals)
            }
            AstExprData::Cast {
                target_type,
                expr: initializer,
            } if matches!(initializer.data, AstExprData::InitList(_)) => {
                let ty = self.type_id(Some(target_type), expr.line, expr.col)?;
                let address = self.build_compound_literal(
                    function_id,
                    function,
                    expr,
                    ty,
                    initializer,
                    names,
                    locals,
                )?;
                Some((address, ty))
            }
            AstExprData::IvarRef { ivar, cls, obj } => {
                self.build_ivar_address(function_id, function, expr, ivar, cls, obj, names, locals)
            }
            AstExprData::Subscript { object, key } => self.build_subscript_address(
                function_id,
                function,
                expr,
                object,
                key,
                names,
                locals,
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
                if self.variable_rows.contains_key(element) {
                    return Some((pointer, *element));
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
                        "Tuzo property access is outside the TUIR slice",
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
                self.error(expr.line, expr.col, cst::i18n::tuir_expr_not_lvalue());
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
            _ => obj.expr_type.as_deref().is_some_and(|ty| ty.is_pointer),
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
        let obj = self.resolve_lvalue_selection(obj, names, locals)?;
        let through_pointer = is_arrow || self.receiver_is_pointer(obj, names, locals);
        let base = if through_pointer {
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
                self.error(
                    expr.line,
                    expr.col,
                    "member access requires a struct receiver",
                );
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
        // Clang SemaExprMember.cpp, BuildFieldReferenceExpr: the member inherits
        // volatility from the aggregate, not the pointer object used to reach it.
        let mut volatile = !self.emit_c
            && if through_pointer {
                self.pointee_is_volatile(obj)
                    || matches!(&without_parens(obj).data,
                        AstExprData::Unary { op: 4, operand, .. }
                            if self.is_volatile_access(&base, operand))
                    || matches!(&without_parens(obj).data,
                    AstExprData::VarRef { name, .. } if match locals.get(name) {
                        Some((Operand::Value(id), _)) => self.volatile_pointee_slots.contains(id),
                        Some(_) => false,
                        None => names.get(name).is_some_and(|id| self.volatile_pointee_slots.contains(id)),
                    })
            } else {
                self.is_volatile_access(&base, obj)
            };
        let mut current = base;
        let mut current_struct = struct_ty;
        let depth = path.len();
        for (step, (owner, field_index)) in path.iter().enumerate() {
            let Some(Type::Struct { name, fields, .. }) = self.module.types.get(*owner).cloned()
            else {
                self.error(expr.line, expr.col, "promoted member owner is not a struct");
                return None;
            };
            let field = fields[*field_index].clone();
            // Clang CGExpr.cpp: EmitLValueForField uses the ordinary field address for callbacks.
            if self.emit_c
                && matches!(self.module.types.get(field.ty), Some(Type::Function(_)))
                && !name.starts_with("__tuzo_async_frame_")
            {
                self.error(
                    expr.line,
                    expr.col,
                    "function-pointer struct fields are layout-only: reading, writing or calling \
                     them is outside the TUIR slice",
                );
                return None;
            }
            volatile |= self.field_is_volatile(*owner, *field_index);
            if volatile && field.bit_width.is_some() {
                return self.volatile_bitfield_target(
                    function_id,
                    function,
                    expr,
                    current,
                    *owner,
                    *field_index,
                );
            }
            let address = self.emit_field_address(
                function_id,
                function,
                current,
                *field_index,
                field.ty,
                expr,
            )?;
            if volatile {
                self.mark_volatile_storage(&address);
            }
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
            let layout =
                tuir::aggregate_layout(&self.module, current_struct, self.data_model)?;
            let Some(entry) = layout.fields.get(*field_index) else {
                self.error(expr.line, expr.col, cst::i18n::tuir_bit_field_layout());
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

    fn mark_volatile_storage(&mut self, address: &Operand) {
        if let Operand::Value(id) = address {
            self.volatile_locals.insert(*id);
        }
    }

    fn field_is_volatile(&self, owner: usize, index: usize) -> bool {
        !self.emit_c
            && matches!(&self.module.types[owner], Type::Struct { name, .. }
                if matches!(self.structs.get(name), Some(StructDef::Fields(info))
                    if info.fields.get(index).is_some_and(|decl| self.type_is_volatile(&decl.ty))))
    }

    // Clang CGRecordLayoutBuilder.cpp, CGRecordLowering::accumulateBitFields:
    // use one shared Darwin access unit when a contiguous run fits in a native
    // integer without touching another memory location. Do not guess how to
    // split more complicated runs or lower clipped, non-native widths.
    fn volatile_bitfield_unit(&self, owner: usize, index: usize) -> Option<(u64, u32, u32)> {
        let Type::Struct {
            fields,
            is_union: false,
            ..
        } = &self.module.types[owner]
        else {
            return None;
        };
        if !cfg!(all(
            target_os = "macos",
            any(target_arch = "aarch64", target_arch = "x86_64")
        )) {
            return None;
        }
        let layout = tuir::aggregate_layout(&self.module, owner, self.data_model)?;
        let mut first = index;
        while first > 0 && fields[first - 1].bit_width.is_some_and(|width| width > 0) {
            first -= 1;
        }
        let start = layout.fields[first].offset;
        let mut end = start * 8;
        let mut next = first;
        while let Some(width) = fields
            .get(next)
            .and_then(|field| field.bit_width)
            .filter(|width| *width > 0)
        {
            let entry = layout.fields[next];
            if end != entry.offset * 8 + u64::from(entry.bit_offset) {
                return None;
            }
            end += width;
            next += 1;
        }
        let bytes = (end - start * 8).div_ceil(8).next_power_of_two();
        let limit = layout
            .fields
            .get(next)
            .map_or(layout.size, |field| field.offset);
        if bytes > 8 || start + bytes > limit {
            return None;
        }
        let entry = layout.fields[index];
        Some((
            start,
            (bytes * 8) as u32,
            ((entry.offset - start) * 8) as u32 + entry.bit_offset,
        ))
    }

    fn volatile_bitfield_target(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        base: Operand,
        owner: usize,
        index: usize,
    ) -> Option<FieldTarget> {
        let Some((start, bits, bit_offset)) = self.volatile_bitfield_unit(owner, index) else {
            self.error(
                expr.line,
                expr.col,
                "unsupported volatile bit-field access unit",
            );
            return None;
        };
        let Type::Struct { fields, .. } = &self.module.types[owner] else {
            unreachable!()
        };
        let ty = fields[index].ty;
        let bit_width = fields[index].bit_width? as u32;
        let signed = self.integer_type_signed(ty)?;
        let (address, unit) =
            self.volatile_bitfield_unit_address(function_id, function, expr, base, start, bits)?;
        let Operand::Value(id) = address else {
            unreachable!()
        };
        self.volatile_bitfields.insert(id, (unit, bits));
        Some(FieldTarget::Bitfield {
            address,
            ty,
            bit_offset,
            bit_width,
            signed,
        })
    }

    fn volatile_bitfield_unit_address(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        base: Operand,
        start: u64,
        bits: u32,
    ) -> Option<(Operand, usize)> {
        let unit = self.intern_type(match bits {
            8 => Type::CUChar,
            16 => Type::CUShort,
            32 => Type::CUInt,
            64 => Type::CULongLong,
            _ => unreachable!(),
        });
        let byte = self.intern_type(Type::CUChar);
        let byte_ptr = self.pointer_type(byte);
        let base = self.emit_ptr_cast(function_id, function, base, byte_ptr, expr)?;
        let slot = self.emit_ptr_offset(
            function_id,
            function,
            expr,
            base,
            byte_ptr,
            Operand::I32(i32::try_from(start).ok()?),
        )?;
        let unit_ptr = self.pointer_type(unit);
        let address = self.emit_ptr_cast(function_id, function, slot, unit_ptr, expr)?;
        self.mark_volatile_storage(&address);
        Some((address, unit))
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
            Type::BitInt { unsigned, .. } => !unsigned,
            Type::CChar => !self.data_model.aapcs64,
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

    fn volatile_bitfield_storage(&self, address: &Operand) -> Option<(usize, u32)> {
        let Operand::Value(id) = address else {
            return None;
        };
        self.volatile_bitfields.get(id).copied()
    }

    #[allow(clippy::too_many_arguments)]
    fn volatile_bitfield_value(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        value: Operand,
        ty: usize,
        bit_width: u32,
        signed: bool,
    ) -> Option<Operand> {
        // Clang CGExpr.cpp, EmitStoreThroughBitfieldLValue returns the
        // truncated/sign-extended value directly, without a volatile reload.
        let narrow = self.intern_type(Type::BitInt {
            bits: bit_width,
            unsigned: !signed,
        });
        let value = if signed && bit_width == 1 {
            let narrow = self.intern_type(Type::BitInt {
                bits: 1,
                unsigned: true,
            });
            let value = self.convert(function_id, function, value, narrow, expr)?;
            let value = self.convert(function_id, function, value, ty, expr)?;
            let zero = self.emit_int_const(function_id, function, ty, "0".into(), expr)?;
            self.emit_int_bin(function_id, function, IntBinOp::Sub, zero, value, ty, expr)?
        } else {
            let value = self.convert(function_id, function, value, narrow, expr)?;
            self.convert(function_id, function, value, ty, expr)?
        };
        if let Operand::Value(id) = value {
            self.volatile_bitfield_results
                .insert(id, (ty, bit_width, signed));
        }
        Some(value)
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
        if let Some((unit, _)) = self.volatile_bitfield_storage(&address) {
            let mut value = self.emit_load(function_id, function, address, unit, expr)?;
            if bit_offset != 0 {
                let shift =
                    self.emit_int_const(function_id, function, unit, bit_offset.to_string(), expr)?;
                value = self.emit_int_bin(
                    function_id,
                    function,
                    IntBinOp::Lshr,
                    value,
                    shift,
                    unit,
                    expr,
                )?;
            }
            return self.volatile_bitfield_value(
                function_id,
                function,
                expr,
                value,
                ty,
                bit_width,
                signed,
            );
        }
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
            .push(Instruction::BitfieldLoad {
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
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        address: Operand,
        value: Operand,
        ty: usize,
        bit_offset: u32,
        bit_width: u32,
    ) -> Option<()> {
        if let Some((unit, bits)) = self.volatile_bitfield_storage(&address) {
            // Clang CGExpr.cpp, EmitStoreThroughBitfieldLValue: only a
            // partial-unit store needs a preserving volatile load.
            let mut value = self.convert(function_id, function, value, unit, expr)?;
            if bit_width < bits {
                let mask = (1u64 << bit_width) - 1;
                let low =
                    self.emit_int_const(function_id, function, unit, mask.to_string(), expr)?;
                value = self.emit_int_bin(
                    function_id,
                    function,
                    IntBinOp::And,
                    value,
                    low,
                    unit,
                    expr,
                )?;
                if bit_offset != 0 {
                    let shift = self.emit_int_const(
                        function_id,
                        function,
                        unit,
                        bit_offset.to_string(),
                        expr,
                    )?;
                    value = self.emit_int_bin(
                        function_id,
                        function,
                        IntBinOp::Shl,
                        value,
                        shift,
                        unit,
                        expr,
                    )?;
                }
                let keep = (u64::MAX >> (64 - bits)) ^ (mask << bit_offset);
                let keep =
                    self.emit_int_const(function_id, function, unit, keep.to_string(), expr)?;
                let old = self.emit_load(function_id, function, address.clone(), unit, expr)?;
                let old =
                    self.emit_int_bin(function_id, function, IntBinOp::And, old, keep, unit, expr)?;
                value =
                    self.emit_int_bin(function_id, function, IntBinOp::Or, old, value, unit, expr)?;
            }
            self.emit_store(function_id, function, address, value, expr);
            return Some(());
        }
        let block = self.current_block;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        function.blocks[block]
            .instructions
            .push(Instruction::BitfieldStore {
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
        // The index can copy a Block and move the array before its address is used.
        let (lhs, rhs) = if self.is_block_byref_array(object, names, locals) {
            let rhs = self.build_subscript_operand(function_id, function, key, names, locals)?;
            let lhs = self.build_subscript_operand(function_id, function, object, names, locals)?;
            (lhs, rhs)
        } else {
            let lhs = self.build_subscript_operand(function_id, function, object, names, locals)?;
            let rhs = self.build_subscript_operand(function_id, function, key, names, locals)?;
            (lhs, rhs)
        };
        let lhs_ty = self.module.operand_type(&lhs)?;
        let rhs_ty = self.module.operand_type(&rhs)?;
        let (base, base_ty, offset, element) =
            match (&self.module.types[lhs_ty], &self.module.types[rhs_ty]) {
                (Type::Pointer(element), _) => (lhs, lhs_ty, rhs, *element),
                (_, Type::Pointer(element)) => (rhs, rhs_ty, lhs, *element),
                _ => {
                    self.error(
                        expr.line,
                        expr.col,
                        cst::i18n::tuir_subscript_pointer_operand(),
                    );
                    return None;
                }
            };
        if self.module.types[element] == Type::Void {
            self.error(
                expr.line,
                expr.col,
                "subscripting a void pointer is outside the TUIR slice",
            );
            return None;
        }
        let volatile = self.is_volatile_storage(&base)
            || self.pointee_is_volatile(object)
            || self.pointee_is_volatile(key);
        let address =
            self.build_pointer_offset(function_id, function, expr, base, base_ty, offset, false)?;
        if volatile {
            self.mark_volatile_storage(&address);
        }
        Some((address, element))
    }

    fn build_subscript_operand(
        &mut self,
        function_id: usize,
        function: &mut Function,
        operand: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<Operand> {
        let mut array = operand;
        while let AstExprData::Paren(inner) = &array.data {
            array = inner;
        }
        if let AstExprData::PropRef {
            prop: Some(name),
            cls,
            obj,
            ..
        } = &array.data
        {
            let ivar = Some(format!("_{name}"));
            let (address, ty) = self.build_ivar_address(
                function_id,
                function,
                array,
                &ivar,
                cls,
                obj,
                names,
                locals,
            )?;
            if !matches!(self.module.types[ty], Type::Array { .. }) {
                self.error(
                    array.line,
                    array.col,
                    "Tuzo property access is outside the TUIR slice",
                );
                return None;
            }
            self.emit_array_decay(function_id, function, array, address, ty)
        } else {
            self.build_expr(function_id, function, operand, names, locals)
        }
    }

    fn build_pointer_offset(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        base: Operand,
        pointer: usize,
        index: Operand,
        subtract: bool,
    ) -> Option<Operand> {
        let Type::Pointer(pointee) = self.module.types[pointer] else {
            unreachable!()
        };
        let row = self.variable_rows.get(&pointee).cloned();
        let index_ty = if row.is_some() {
            self.intern_type(Type::CULong)
        } else {
            1
        };
        let source_ty = self.module.operand_type(&index)?;
        if !self.module.types[source_ty].is_integer() && self.module.types[source_ty] != Type::Bool
        {
            self.error(
                expr.line,
                expr.col,
                "pointer offset requires an integer index",
            );
            return None;
        }
        let index = self.convert(function_id, function, index, index_ty, expr)?;
        let index = if subtract {
            self.emit_int_un(function_id, function, IntUnOp::Neg, index, index_ty, expr)?
        } else {
            index
        };
        if let Some((element, count)) = row {
            let index = self.emit_int_bin(
                function_id,
                function,
                IntBinOp::Mul,
                index,
                count,
                index_ty,
                expr,
            )?;
            let (element, index) =
                self.flatten_variable_array(function_id, function, element, index, expr)?;
            let element_pointer = self.pointer_type(element);
            let base = self.emit_ptr_cast(function_id, function, base, element_pointer, expr)?;
            let address =
                self.emit_ptr_offset(function_id, function, expr, base, element_pointer, index)?;
            return self.emit_ptr_cast(function_id, function, address, pointer, expr);
        }
        self.emit_ptr_offset(function_id, function, expr, base, pointer, index)
    }

    fn variable_row_difference_layout(&self, lhs: usize, rhs: usize) -> Option<(usize, Operand)> {
        let row_layout = |pointer| {
            let Type::Pointer(row) = *self.module.types.get(pointer)? else {
                return None;
            };
            Some(row)
        };
        let left = row_layout(lhs)?;
        let right = row_layout(rhs)?;
        if !self.compatible_array_rows(left, right) {
            return None;
        }
        self.variable_rows
            .get(&left)
            .or_else(|| self.variable_rows.get(&right))
            .cloned()
    }

    fn fixed_pointer_difference_element(&self, lhs: usize, rhs: usize) -> Option<usize> {
        let Type::Pointer(left) = *self.module.types.get(lhs)? else {
            return None;
        };
        let Type::Pointer(right) = *self.module.types.get(rhs)? else {
            return None;
        };
        // clang/lib/Sema/SemaExpr.cpp: CheckSubtractionOperands requires compatible complete pointees.
        if left != right || matches!(self.module.types[left], Type::Function(_)) {
            return None;
        }
        let (size, _) = tuir::type_size_align(&self.module, left, self.data_model)?;
        (size != 0).then_some(left)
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
        if let Some(&(row_element, _)) = self.variable_rows.get(&element) {
            let target = self.pointer_type(row_element);
            return self.emit_ptr_cast(function_id, function, pointer, target, expr);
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
        self.emit_load(function_id, function, pointer, element, expr)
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
            let op = if less { FloatCmpOp::Lt } else { FloatCmpOp::Eq };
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
        // C23 6.5.8 applies the usual arithmetic conversions to relational
        // operands, so `_Bool` must promote to `int` first (Clang:
        // Sema::CheckCompareOperands -> Sema::UsualArithmeticConversions).
        // The direct cmp.slt path is only for operands already at
        // i32/pointer width.
        let bool_operand = matches!(self.module.types.get(lhs_ty), Some(Type::Bool))
            || matches!(self.module.types.get(rhs_ty), Some(Type::Bool));
        if lhs_legacy && rhs_legacy && !(less && bool_operand) {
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
    /// side; LLVM equality compares both operands at a common pointer type.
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
            let lhs = if self.emit_c {
                self.convert(function_id, function, lhs, rhs_ty, expr)?
            } else {
                self.emit_ptr_cast(function_id, function, lhs, rhs_ty, expr)?
            };
            return Some((lhs, rhs_ty, rhs, rhs_ty));
        }
        Some((lhs, lhs_ty, rhs, rhs_ty))
    }

    fn build_string(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        value: &str,
    ) -> Option<Operand> {
        self.build_string_bytes(function_id, function, expr, ast::decode_string_bytes(value))
    }

    fn build_string_bytes(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        mut bytes: Vec<u8>,
    ) -> Option<Operand> {
        let bytes_ty = self.intern_type(Type::CChar);
        let pointer_ty = Type::Pointer(bytes_ty);
        let pointer = if let Some(id) = self.module.types.iter().position(|ty| *ty == pointer_ty) {
            id
        } else {
            self.module.add_type(pointer_ty)
        };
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

    fn function_symbol<'n>(&'n self, name: &'n str) -> &'n str {
        self.qualified_function_symbols
            .get(name)
            .map_or(name, String::as_str)
    }

    fn function_index(&self, name: &str) -> Option<usize> {
        let symbol = self.function_symbol(name);
        self.module.functions.iter().position(|f| f.name == symbol)
    }

    fn function_type_id(&mut self, signature: &FunctionType) -> usize {
        let ty = Type::Function(signature.clone());
        if let Some(id) = self
            .module
            .types
            .iter()
            .position(|candidate| *candidate == ty)
        {
            return id;
        }
        self.module.add_type(ty)
    }

    fn check_arc_function_address(&mut self, callee: usize, expr: &AstExpr) -> bool {
        if self.module.functions[callee].signature.result_ownership != ResultOwnership::Unspecified
        {
            self.error(
                expr.line,
                expr.col,
                "taking the address of an ARC-annotated function is outside the TUIR ARC slice",
            );
            return false;
        }
        true
    }

    fn emit_fn_address(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        callee: usize,
    ) -> Option<Operand> {
        if !self.check_arc_function_address(callee, expr) {
            return None;
        }
        let signature = self.module.functions[callee].signature.clone();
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
        let array = if ty.is_array {
            ty
        } else if let Some(row) = ty
            .subtype
            .as_deref()
            .filter(|row| ty.is_pointer && row.is_array)
        {
            row
        } else {
            return self.type_id(Some(ty), line, col);
        };
        // The parser wraps each suffix around the previous type, so the AST
        // chain is written in reverse C order (`int a[][3]` is
        // `{3, {0, int}}`) and the innermost node is the C leftmost
        // dimension — exactly the one 6.7.6.3p7 drops. The dropped dimension
        // may be the unknown `[]`, so it is never length-checked.
        let mut nodes = Vec::new();
        let mut current = array;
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
                self.error(
                    line,
                    col,
                    "array parameter has no element type in the TUIR C3b slice",
                );
                return None;
            };
            current = element;
        }
        if ty.is_array {
            nodes.pop();
        }
        let mut element = self.type_id(Some(current), line, col)?;
        let mut variable = false;
        for node in nodes {
            let dynamic = node.array_bound.is_some() || node.array_size_name.is_some();
            if !dynamic && node.array_size <= 0 {
                self.error(
                    line,
                    col,
                    "array parameter requires complete inner dimensions in TUIR",
                );
                return None;
            }
            variable |= dynamic;
            element = if variable {
                if self.emit_c {
                    self.error(
                        line,
                        col,
                        "variable-length row parameters require the TUIR LLVM backend",
                    );
                    return None;
                }
                let tag = if dynamic {
                    format!("<vla-param-row:{element}>")
                } else {
                    format!("<vla-param-row:{element}:{}>", node.array_size)
                };
                self.intern_type(Type::Opaque(tag))
            } else {
                self.intern_type(Type::Array {
                    element,
                    length: node.array_size as u64,
                })
            };
        }
        Some(self.pointer_type(element))
    }

    fn parameter_row(&self, row: usize) -> Option<(usize, Option<i32>)> {
        self.module.types.get(row)?.vla_parameter_dimension()
    }

    fn compatible_array_rows(&self, mut lhs: usize, mut rhs: usize) -> bool {
        let dimension = |ty| match self.module.types.get(ty) {
            Some(Type::Array { element, length }) => Some((*element, Some(*length))),
            _ => self
                .parameter_row(ty)
                .map(|(element, length)| (element, length.map(|n| n as u64)))
                .or_else(|| {
                    self.variable_rows
                        .get(&ty)
                        .map(|(element, _)| (*element, None))
                }),
        };
        while lhs != rhs {
            let (Some((a, a_len)), Some((b, b_len))) = (dimension(lhs), dimension(rhs)) else {
                return false;
            };
            if a_len.zip(b_len).is_some_and(|(a, b)| a != b) {
                return false;
            }
            lhs = a;
            rhs = b;
        }
        true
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
            self.error(expr.line, expr.col, cst::i18n::tuir_array_decay_type());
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
                address: address.clone(),
                origin,
            });
        if self.is_volatile_storage(&address) {
            self.mark_volatile_storage(&Operand::Value(result));
        }
        Some(Operand::Value(result))
    }

    fn is_strong_byref_type(&self, ty: usize) -> bool {
        // CGBlocks.cpp::ObjectByrefHelpers and BlocksRuntime leave MRC byref objects unowned.
        self.local_arc && self.class_of_type_id(ty).is_some()
    }

    // clang/lib/CodeGen/CGBlocks.cpp: emitByrefStructureInit and emitBlockByrefAddress.
    fn block_byref_type(&mut self, ty: usize, byte_ptr: usize, managed: bool) -> usize {
        let mut fields = vec![
            ("isa", byte_ptr),
            ("forwarding", byte_ptr),
            ("flags", 1),
            ("size", 1),
        ];
        if managed {
            fields.extend([("keep", byte_ptr), ("destroy", byte_ptr)]);
        }
        fields.push(("value", ty));
        self.intern_type(Type::Struct {
            name: format!("__tuzo_block_byref_{ty}_{managed}"),
            is_union: false,
            packed: false,
            align: None,
            fields: fields
                .into_iter()
                .map(|(name, ty)| StructField {
                    name: name.into(),
                    ty,
                    bit_width: None,
                    align: None,
                })
                .collect(),
        })
    }

    fn build_block_byref_local(
        &mut self,
        function_id: usize,
        function: &mut Function,
        decl: &AstDecl,
        name: &str,
        ty: usize,
        weak: bool,
        init: Option<&AstExpr>,
        names: &mut HashMap<String, tuir::ValueId>,
        locals: &mut HashMap<String, (Operand, usize)>,
    ) -> Option<()> {
        let expr = Self::array_decl_origin(decl, name);
        let byte = self.i8_type()?;
        let byte_ptr = self.pointer_type(byte);
        let strong = !weak && self.is_strong_byref_type(ty);
        let managed = weak || strong;
        let cell_ty = self.block_byref_type(ty, byte_ptr, managed);
        let (size, _) = tuir::type_size_align(&self.module, cell_ty, self.data_model)?;
        let Ok(size) = i32::try_from(size) else {
            self.error(
                expr.line,
                expr.col,
                "`__block` storage exceeds the Block ABI size field",
            );
            return None;
        };
        let storage = self.emit_alloca(function_id, function, cell_ty, &expr)?;
        let cell = self.emit_ptr_cast(function_id, function, storage.clone(), byte_ptr, &expr)?;
        let null = self.emit_null_pointer(function_id, function, byte_ptr, &expr)?;
        // clang/lib/CodeGen/CGBlocks.cpp::emitByrefStructureInit uses both helper and strong-layout bits.
        let flags = if managed {
            (1 << 25) | ((if weak { 4 } else { 3 }) << 28)
        } else {
            0
        };
        for (index, field_ty, value) in [
            (0, byte_ptr, null),
            (1, byte_ptr, cell.clone()),
            (2, 1, Operand::I32(flags)),
            (3, 1, Operand::I32(size)),
        ] {
            self.store_block_field(
                function_id,
                function,
                &storage,
                index,
                field_ty,
                value,
                &expr,
            )?;
        }
        let runtime_dispose =
            self.declare_external_call("_Block_object_dispose", vec![byte_ptr, 1], 0);
        let dispose = if managed {
            let keep =
                self.managed_byref_helper(ty, cell_ty, byte_ptr, weak, "keep", None, &expr)?;
            let destroy =
                self.managed_byref_helper(ty, cell_ty, byte_ptr, weak, "destroy", None, &expr)?;
            for (field, helper) in [(4, keep), (5, destroy)] {
                let address = self.emit_fn_address(function_id, function, &expr, helper)?;
                let address =
                    self.emit_ptr_cast(function_id, function, address, byte_ptr, &expr)?;
                self.store_block_field(
                    function_id,
                    function,
                    &storage,
                    field,
                    byte_ptr,
                    address,
                    &expr,
                )?;
            }
            let null = self.emit_null_pointer(function_id, function, ty, &expr)?;
            self.store_block_field(function_id, function, &storage, 6, ty, null, &expr)?;
            self.managed_byref_helper(
                ty,
                cell_ty,
                byte_ptr,
                weak,
                "scope_exit",
                Some((destroy, runtime_dispose)),
                &expr,
            )?
        } else {
            runtime_dispose
        };
        self.scope_cleanups.push(ScopeCleanup {
            function: function_id,
            action: CleanupAction::BlockByref {
                dispose,
                cell: cell.clone(),
                managed,
                weak,
            },
        });
        names.remove(name);
        locals.insert(name.to_owned(), (cell.clone(), ty));
        if let Some(init) = init {
            let (value, owned) = if weak {
                self.build_weak_rhs(function_id, function, init, names, locals, true)?
            } else {
                self.build_byref_rhs(function_id, function, init, names, locals, strong)?
            };
            let value = self.convert(function_id, function, value, ty, init)?;
            let address =
                self.block_byref_address(function_id, function, &expr, cell, ty, managed)?;
            if weak {
                self.store_weak_slot(function_id, function, address, value.clone(), init)?;
                if owned {
                    self.settle_arc_value(function, value, tuir::ArcLocalOp::Release, init);
                }
            } else {
                self.store_byref(function_id, function, address, value, strong, owned, init);
            }
        }
        Some(())
    }

    // clang/lib/CodeGen/CGBlocks.cpp::ARCStrongByrefHelpers moves ownership and clears the original slot.
    fn managed_byref_helper(
        &mut self,
        ty: usize,
        cell_ty: usize,
        byte_ptr: usize,
        weak: bool,
        kind: &str,
        scope_exit: Option<(usize, usize)>,
        expr: &AstExpr,
    ) -> Option<usize> {
        let name = format!("__tuzo_managed_byref_{kind}_{ty}_{weak}");
        if let Some(id) = self.function_index(&name) {
            return Some(id);
        }
        if weak {
            let object = self.object_pointer_type(expr.line, expr.col)?;
            let slot = self.pointer_type(object);
            self.declare_external_call("tuzo_weakUnregister", vec![slot], 0);
            self.declare_external_call("tuzo_weakRegister", vec![slot, object], 0);
        }
        let copy = kind == "keep";
        let params = vec![byte_ptr; if copy { 2 } else { 1 }];
        let origin = Some(self.synthetic_origin(expr.line, expr.col));
        let id = self.module.functions.len();
        let mut helper = Function {
            name,
            external: None,
            linkage: Linkage::Internal,
            params: params
                .iter()
                .enumerate()
                .map(|(index, &ty)| {
                    self.module.add_value(Value {
                        ty,
                        kind: ValueKind::Parameter {
                            function: id,
                            index,
                            noalias: false,
                        },
                        origin: origin.clone(),
                    })
                })
                .collect(),
            signature: FunctionType {
                params,
                result: 0,
                result_ownership: ResultOwnership::Unspecified,
                variadic: false,
            },
            blocks: vec![Block {
                name: "entry".into(),
                params: vec![],
                instructions: vec![],
                terminator: Some(Terminator::Return(None)),
                origin: origin.clone(),
                terminator_origin: origin.clone(),
            }],
            origin: origin.clone(),
        };
        let saved = std::mem::replace(&mut self.current_block, 0);
        let built = (|| {
            let dst = Operand::Value(helper.params[0]);
            if let Some((destroy, dispose)) = scope_exit {
                for (callee, args) in [
                    (destroy, vec![dst.clone()]),
                    (dispose, vec![dst, Operand::I32(8)]),
                ] {
                    helper.blocks[0].instructions.push(Instruction::Call {
                        result: None,
                        function: callee,
                        args,
                        origin: origin.clone(),
                    });
                }
            } else {
                let ptr = self.pointer_type(cell_ty);
                let dst = self.emit_ptr_cast(id, &mut helper, dst, ptr, expr)?;
                let dst = self.emit_field_address(id, &mut helper, dst, 6, ty, expr)?;
                if copy {
                    let src = Operand::Value(helper.params[1]);
                    let src = self.emit_ptr_cast(id, &mut helper, src, ptr, expr)?;
                    let src = self.emit_field_address(id, &mut helper, src, 6, ty, expr)?;
                    let value = self.emit_load(id, &mut helper, src.clone(), ty, expr)?;
                    let null = self.emit_null_pointer(id, &mut helper, ty, expr)?;
                    // CGBlocks.cpp::ARCWeakByrefHelpers moves the registration to the new slot.
                    if weak {
                        self.unregister_weak_slot(id, &mut helper, src.clone(), expr)?;
                    }
                    self.emit_store(id, &mut helper, src, null, expr);
                    if weak {
                        self.init_weak_slot(id, &mut helper, dst, value, expr)?;
                    } else {
                        self.emit_store(id, &mut helper, dst, value, expr);
                    }
                } else if weak {
                    self.unregister_weak_slot(id, &mut helper, dst, expr)?;
                } else {
                    helper.blocks[0].instructions.push(Instruction::ArcField {
                        address: dst,
                        op: tuir::ArcFieldOp::Drop,
                        origin: origin.clone(),
                    });
                }
            }
            Some(())
        })();
        self.current_block = saved;
        built?;
        self.module.functions.push(helper);
        Some(id)
    }

    fn block_byref_cell_kind(&self, address: &Operand) -> Option<(bool, bool)> {
        self.scope_cleanups
            .iter()
            .rev()
            .find_map(|cleanup| match &cleanup.action {
                CleanupAction::BlockByref {
                    cell,
                    managed,
                    weak,
                    ..
                } if cell == address => Some((*managed, *weak)),
                _ => None,
            })
    }

    fn is_block_byref_cell(&self, address: &Operand) -> bool {
        self.block_byref_cell_kind(address).is_some()
    }

    fn block_byref_address(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        cell: Operand,
        ty: usize,
        managed: bool,
    ) -> Option<Operand> {
        let byte_ptr = self.module.operand_type(&cell)?;
        let cell_ty = self.block_byref_type(ty, byte_ptr, managed);
        let cell_ptr = self.pointer_type(cell_ty);
        let cell = self.emit_ptr_cast(function_id, function, cell, cell_ptr, expr)?;
        let forwarding = self.emit_field_address(function_id, function, cell, 1, byte_ptr, expr)?;
        let active = self.emit_load(function_id, function, forwarding, byte_ptr, expr)?;
        let active = self.emit_ptr_cast(function_id, function, active, cell_ptr, expr)?;
        let field = if managed { 6 } else { 4 };
        self.emit_field_address(function_id, function, active, field, ty, expr)
    }

    // Clang CGDecl.cpp::EmitAutoVarCleanups ends the registration with the automatic storage lifetime.
    fn build_weak_local(
        &mut self,
        function_id: usize,
        function: &mut Function,
        decl: &AstDecl,
        name: &str,
        ty: usize,
        init: Option<&AstExpr>,
        names: &mut HashMap<String, tuir::ValueId>,
        locals: &mut HashMap<String, (Operand, usize)>,
    ) -> Option<()> {
        let expr = Self::array_decl_origin(decl, name);
        let storage = self.emit_alloca(function_id, function, ty, &expr)?;
        let null = self.emit_null_pointer(function_id, function, ty, &expr)?;
        self.emit_store(function_id, function, storage.clone(), null, &expr);
        let object = self.object_pointer_type(decl.line, decl.col)?;
        let slot_ty = self.pointer_type(object);
        let slot = self.emit_ptr_cast(function_id, function, storage.clone(), slot_ty, &expr)?;
        let unregister = self.declare_external_call("tuzo_weakUnregister", vec![slot_ty], 0);
        self.scope_cleanups.push(ScopeCleanup {
            function: function_id,
            action: CleanupAction::WeakSlot {
                storage: storage.clone(),
                unregister,
                slot,
            },
        });
        names.remove(name);
        locals.insert(name.to_owned(), (storage.clone(), ty));
        if let Some(init) = init {
            let (value, owned) =
                self.build_weak_rhs(function_id, function, init, names, locals, true)?;
            let converted = self.convert(function_id, function, value.clone(), ty, init)?;
            self.store_weak_slot(function_id, function, storage, converted, init)?;
            if owned {
                self.settle_arc_value(function, value, tuir::ArcLocalOp::Release, init);
            }
        }
        Some(())
    }

    fn is_weak_local_storage(&self, address: &Operand) -> bool {
        self.scope_cleanups.iter().any(|cleanup| {
            matches!(&cleanup.action, CleanupAction::WeakSlot { storage, .. } if storage == address)
        })
    }

    fn is_weak_local_target(
        &self,
        expr: &AstExpr,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> bool {
        let AstExprData::VarRef { name, .. } = &without_parens(expr).data else {
            return false;
        };
        locals
            .get(name)
            .is_some_and(|(address, _)| self.is_weak_local_storage(address))
    }

    fn is_weak_slot_target(
        &self,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> bool {
        self.is_weak_local_target(expr, locals)
            || self
                .block_byref_target_kind(expr, names, locals)
                .is_some_and(|(_, weak)| weak)
    }

    fn build_weak_rhs(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
        can_release: bool,
    ) -> Option<(Operand, bool)> {
        if !self.local_arc || self.noarc_region {
            return Some((
                self.build_expr(function_id, function, expr, names, locals)?,
                false,
            ));
        }
        let value = without_parens(expr);
        if let AstExprData::Ternary { cond, then, else_ } = &value.data {
            if can_release {
                return Some((
                    self.build_ternary(
                        function_id,
                        function,
                        value,
                        cond,
                        then,
                        else_,
                        names,
                        locals,
                        true,
                    )?,
                    true,
                ));
            }
        }
        if let AstExprData::MsgSend {
            receiver,
            selector,
            args,
            is_class_method: false,
            is_super: false,
            ..
        } = &value.data
        {
            if can_release
                && !args.is_empty()
                && selector.starts_with("init")
                && !self.is_owned_arc_result(value, names, locals)
            {
                let result = self.lower_instance_send(
                    function_id,
                    function,
                    value,
                    receiver,
                    selector,
                    args,
                    names,
                    locals,
                    true,
                    true,
                )??;
                return Some((result, true));
            }
        }
        let owned = match &value.data {
            AstExprData::MsgSend { .. } | AstExprData::FuncCall { .. } => {
                self.is_owned_arc_result(value, names, locals)
            }
            AstExprData::VarRef { .. } | AstExprData::IvarRef { .. } | AstExprData::Int(0) => false,
            _ if matches!(
                value.kind,
                AstExprKind::Nil | AstExprKind::Null | AstExprKind::Nullptr
            ) =>
            {
                false
            }
            _ if self.nullptr_constant(value) => false,
            _ => {
                self.error(
                    expr.line,
                    expr.col,
                    "ARC stores require a variable, call result, or null in the TUIR slice",
                );
                return None;
            }
        };
        if owned && !can_release {
            self.error(expr.line, expr.col, "a retained right-hand side of a weak assignment requires an independent statement or a supported borrowing call argument in the TUIR ARC slice");
            return None;
        }
        Some((
            self.build_arc_rhs(function_id, function, value, names, locals)?,
            owned,
        ))
    }

    fn build_weak_assign(
        &mut self,
        function_id: usize,
        function: &mut Function,
        target: &AstExpr,
        value: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
        discard: bool,
        mut cleanups: Option<&mut Vec<(Operand, SourceOrigin)>>,
        checked: Option<(&AstExpr, &mut Vec<usize>)>,
    ) -> Option<Operand> {
        let (rhs, owned) = self.build_weak_rhs(
            function_id,
            function,
            value,
            names,
            locals,
            discard || cleanups.is_some(),
        )?;
        if owned {
            if let Some(cleanups) = cleanups.as_deref_mut() {
                let origin = self.synthetic_origin(value.line, value.col);
                function.blocks[self.current_block]
                    .instructions
                    .push(Instruction::ArcLocal {
                        op: tuir::ArcLocalOp::Acquire,
                        value: rhs.clone(),
                        origin: Some(origin.clone()),
                    });
                cleanups.push((rhs.clone(), origin));
            }
        }
        if let Some((arg, failures)) = checked {
            self.guard_call_progress(
                function_id,
                function,
                arg,
                cleanups.as_deref().map_or(&[], Vec::as_slice),
                failures,
            )?;
        }
        // Clang CGExprScalar.cpp, VisitBinAssign: evaluate RHS before resolving the weak lvalue.
        let (address, ty) = self.build_lvalue(function_id, function, target, names, locals)?;
        let stored = self.convert(function_id, function, rhs.clone(), ty, value)?;
        self.store_weak_slot(function_id, function, address, stored.clone(), target)?;
        if owned && cleanups.is_none() {
            self.settle_arc_value(function, rhs, tuir::ArcLocalOp::Release, value);
        }
        Some(stored)
    }

    fn build_byref_rhs(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
        strong: bool,
    ) -> Option<(Operand, bool)> {
        if strong {
            let owned = is_retained_message(expr)
                || self.arc_call_ownership(expr, names, locals) == Some(ResultOwnership::Retained);
            Some((
                self.build_arc_rhs(function_id, function, expr, names, locals)?,
                owned,
            ))
        } else {
            Some((
                self.build_expr(function_id, function, expr, names, locals)?,
                false,
            ))
        }
    }

    fn store_byref(
        &mut self,
        function_id: usize,
        function: &mut Function,
        address: Operand,
        value: Operand,
        strong: bool,
        owned: bool,
        expr: &AstExpr,
    ) {
        if !strong {
            self.emit_store(function_id, function, address, value, expr);
            return;
        }
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let instructions = &mut function.blocks[self.current_block].instructions;
        let op = if owned {
            instructions.push(Instruction::ArcLocal {
                op: tuir::ArcLocalOp::Acquire,
                value: value.clone(),
                origin: origin.clone(),
            });
            tuir::ArcFieldOp::ReplaceOwned(value)
        } else {
            tuir::ArcFieldOp::ReplaceBorrowed(value)
        };
        instructions.push(Instruction::ArcField {
            address,
            op,
            origin,
        });
    }

    fn load_local_value(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        address: &Operand,
        ty: usize,
    ) -> Option<Operand> {
        let address = self.local_storage_address(function_id, function, expr, address, ty)?;
        self.emit_load(function_id, function, address, ty, expr)
    }

    fn local_storage_address(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        address: &Operand,
        ty: usize,
    ) -> Option<Operand> {
        if let Some((managed, _)) = self.block_byref_cell_kind(address) {
            self.block_byref_address(function_id, function, expr, address.clone(), ty, managed)
        } else {
            Some(address.clone())
        }
    }

    fn is_outcome_receiver(
        &self,
        receiver: &AstExpr,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> bool {
        if let AstExprData::VarRef { name, .. } = &without_parens(receiver).data {
            if let Some((_, ty)) = locals.get(name) {
                return self.outcome_owner_type(*ty).is_some();
            }
        }
        receiver.expr_type.as_deref().is_some_and(|ty| {
            let ty = self.typedef_chain(ty).last().unwrap_or(ty);
            !ty.is_pointer && !ty.is_array && ty.tag == TagKind::None
                && ty.name.as_deref() == Some("NPTaskOutcome")
        })
    }

    fn outcome_owner_type(&self, ty: usize) -> Option<usize> {
        match &self.module.types[ty] {
            Type::Struct { name, fields, .. } if name.starts_with("__tuzo_outcome_") =>
                fields.get(3).map(|field| field.ty),
            _ => None,
        }
    }

    fn load_outcome_owner(
        &mut self,
        function_id: usize,
        function: &mut Function,
        value: Operand,
        ty: usize,
        expr: &AstExpr,
    ) -> Option<Operand> {
        let object = self.outcome_owner_type(ty)?;
        let temporary = self.emit_alloca(function_id, function, ty, expr)?;
        self.emit_store(function_id, function, temporary.clone(), value, expr);
        let field = self.emit_field_address(function_id, function, temporary, 3, object, expr)?;
        self.emit_load(function_id, function, field, object, expr)
    }

    fn build_outcome_store(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
        ty: usize,
        owner: Operand,
        replace: bool,
    ) -> Option<Operand> {
        let source = Self::outcome_expression_tail(expr);
        let adopt = matches!(source.data, AstExprData::TaskObserve { .. });
        if !adopt && !matches!(source.data, AstExprData::VarRef { .. } | AstExprData::Assign { .. }) {
            self.error(expr.line, expr.col, "NPTaskOutcome requires an observation or a local copy");
            return None;
        }
        let value = self.build_expr(function_id, function, expr, names, locals)?;
        if self.module.operand_type(&value) != Some(ty) {
            self.error(expr.line, expr.col, "NPTaskOutcome copy requires the same payload type");
            return None;
        }
        let object = self.outcome_owner_type(ty)?;
        let payload = self.load_outcome_owner(function_id, function, value.clone(), ty, expr)?;
        let origin = self.synthetic_origin(expr.line, expr.col);
        let op = if adopt || !replace {
            let owned = if adopt {
                payload
            } else {
                let retain = self.declare_external_call("tuzo_retain", vec![object], object);
                self.emit_call(function_id, function, retain, vec![payload], origin.clone())?
            };
            function.blocks[self.current_block].instructions.push(Instruction::ArcLocal {
                op: tuir::ArcLocalOp::Acquire,
                value: owned.clone(),
                origin: Some(origin.clone()),
            });
            if replace { tuir::ArcSlotOp::ReplaceOwned(owned) } else { tuir::ArcSlotOp::Init(owned) }
        } else {
            tuir::ArcSlotOp::ReplaceBorrowed(payload)
        };
        function.blocks[self.current_block].instructions.push(Instruction::ArcSlot {
            address: owner, op, origin: Some(origin),
        });
        Some(value)
    }

    fn outcome_expression_tail(mut expr: &AstExpr) -> &AstExpr {
        expr = without_parens(expr);
        while let AstExprData::Comma(items) = &expr.data {
            let Some(last) = items.last() else { break };
            expr = without_parens(last);
        }
        expr
    }

    fn temporary_outcome_accessor(expr: &AstExpr) -> Option<(&AstExpr, &str)> {
        let AstExprData::MsgSend { receiver, selector, args, .. } = &without_parens(expr).data else {
            return None;
        };
        (args.is_empty() && matches!(Self::outcome_expression_tail(receiver).data, AstExprData::TaskObserve { .. }))
            .then_some((receiver, selector.as_str()))
    }

    fn build_outcome_access(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        receiver: &AstExpr,
        selector: &str,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
        cleanups: Option<&mut Vec<(Operand, SourceOrigin)>>,
    ) -> Option<Operand> {
        let (index, expected) = match selector {
            "kind" => (0, None),
            "value" => (1, Some(0)),
            "exception" => (2, Some(1)),
            _ => return None,
        };
        let value = self.build_expr(function_id, function, receiver, names, locals)?;
        let ty = self.module.operand_type(&value)?;
        let Type::Struct { fields, .. } = &self.module.types[ty] else { return None };
        let kind_ty = fields[0].ty;
        let field_ty = fields[index].ty;
        let slot = self.emit_alloca(function_id, function, ty, expr)?;
        self.emit_store(function_id, function, slot.clone(), value, expr);
        if let Some(expected) = expected {
            let addr = self.emit_field_address(function_id, function, slot.clone(), 0, kind_ty, expr)?;
            let kind = self.emit_load(function_id, function, addr, kind_ty, expr)?;
            let expected = self.emit_int_const(function_id, function, kind_ty, expected.to_string(), expr)?;
            let condition = self.compare(function_id, function, kind, expected, false, expr)?;
            let valid = function.blocks.len();
            function.blocks.push(self.new_block("outcome.access", expr.line, expr.col));
            let invalid = function.blocks.len();
            function.blocks.push(self.new_block("outcome.invalid", expr.line, expr.col));
            let origin = self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col);
            let source = &mut function.blocks[self.current_block];
            source.terminator = Some(Terminator::Branch {
                condition, then_block: valid, then_args: Vec::new(), else_block: invalid, else_args: Vec::new(),
            });
            source.terminator_origin = Some(origin.clone());
            self.current_block = invalid;
            let abort = self.declare_external_call("abort", Vec::new(), 0);
            self.emit_call(function_id, function, abort, Vec::new(), origin.clone());
            function.blocks[invalid].terminator = Some(Terminator::Unreachable);
            function.blocks[invalid].terminator_origin = Some(origin);
            self.current_block = valid;
        }
        let address = self.emit_field_address(function_id, function, slot.clone(), index, field_ty, expr)?;
        let result = self.emit_load(function_id, function, address, field_ty, expr)?;
        if matches!(Self::outcome_expression_tail(receiver).data, AstExprData::TaskObserve { .. }) {
            let object = self.outcome_owner_type(ty)?;
            let field = self.emit_field_address(function_id, function, slot, 3, object, expr)?;
            let payload = self.emit_load(function_id, function, field, object, expr)?;
            if let Some(cleanups) = cleanups {
                let origin = self.synthetic_origin(expr.line, expr.col);
                function.blocks[self.current_block].instructions.push(Instruction::ArcLocal {
                    op: tuir::ArcLocalOp::Acquire,
                    value: payload.clone(),
                    origin: Some(origin.clone()),
                });
                cleanups.push((payload, origin));
            } else if selector == "exception" || self.is_object_pointer(field_ty) {
                self.error(expr.line, expr.col, "bind the temporary NPTaskOutcome to a local before accessing its object payload here");
                return None;
            } else {
                self.settle_arc_value(function, payload, tuir::ArcLocalOp::Release, expr);
            }
        }
        Some(result)
    }

    fn build_task_wait(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        task: &AstExpr,
        consume: bool,
        cancel_exit: Option<&AstStmt>,
        observe: bool,
        kind_ty: usize,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<(Operand, Operand)> {
        let origin = self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col);
        let cancelled = if cancel_exit.is_some() {
            let accept = self.declare_external_call("__tuzo_task_accept_cancel", vec![], kind_ty);
            let accepted = self.emit_call(function_id, function, accept, vec![], origin.clone())?;
            let condition = self.to_bool(function_id, function, accepted, expr)?;
            let cancelled = function.blocks.len();
            function.blocks.push(self.new_block("task.wait.cancel", expr.line, expr.col));
            let evaluate = function.blocks.len();
            function.blocks.push(self.new_block("task.wait.operand", expr.line, expr.col));
            let source = &mut function.blocks[self.current_block];
            source.terminator = Some(Terminator::Branch {
                condition, then_block: cancelled, then_args: Vec::new(), else_block: evaluate, else_args: Vec::new(),
            });
            source.terminator_origin = Some(origin.clone());
            self.current_block = evaluate;
            Some(cancelled)
        } else { None };
        let task = self.build_expr(function_id, function, task, names, locals)?;
        let task_ty = self.module.operand_type(&task)?;
        let raw_ty = self.pointer_type(0);
        let raw_slot_ty = self.pointer_type(raw_ty);
        let raw_slot = self.emit_alloca(function_id, function, raw_ty, expr)?;
        let kind = if let (Some(cancelled), Some(exit)) = (cancelled, cancel_exit) {
            let name = if consume {
                "__tuzo_task_observe_direct_interruptible"
            } else {
                "__tuzo_task_observe_shared_interruptible"
            };
            let (callee, args) = if observe {
                (self.declare_external_call(name, vec![task_ty, raw_slot_ty], kind_ty),
                    vec![task, raw_slot.clone()])
            } else {
                let consume = self.emit_int_const(function_id, function, kind_ty, i32::from(consume).to_string(), expr)?;
                (self.declare_external_call("__tuzo_task_await_interruptible", vec![task_ty, kind_ty, raw_slot_ty], kind_ty),
                    vec![task, consume, raw_slot.clone()])
            };
            let kind = self.emit_call(function_id, function, callee, args, origin.clone())?;
            let sentinel = self.emit_int_const(function_id, function, kind_ty, "-1".into(), expr)?;
            let condition = self.compare(function_id, function, kind.clone(), sentinel, false, expr)?;
            let delivered = function.blocks.len();
            function.blocks.push(self.new_block("task.wait.delivered", expr.line, expr.col));
            let source = &mut function.blocks[self.current_block];
            source.terminator = Some(Terminator::Branch {
                condition, then_block: cancelled, then_args: Vec::new(), else_block: delivered, else_args: Vec::new(),
            });
            source.terminator_origin = Some(origin.clone());
            let (exit, nested_cleanup) = match &exit.data {
                AstStmtData::Compound(stmts) => match stmts.as_slice() {
                    [marker, cleanup, task_exit] if marker.line == 0 && matches!(
                        &marker.data, AstStmtData::Expr(AstExpr {
                            data: AstExprData::FuncCall { name, .. }, ..
                        }) if name == "__tuzo_task_cleanup_wait_exit"
                    ) => (task_exit, Some(cleanup)),
                    _ => (exit, None),
                },
                _ => (exit, None),
            };
            self.current_block = cancelled;
            if !self.build_stmt(function_id, function, cancelled, exit, &mut names.clone(), &mut locals.clone()) {
                return None;
            }
            self.current_block = delivered;
            if let Some((owner, target, floor)) = self.task_cleanup_target {
                if !observe && owner == function_id {
                    let sentinel = self.emit_int_const(function_id, function, kind_ty, "-2".into(), expr)?;
                    let condition = self.compare(function_id, function, kind.clone(), sentinel, false, expr)?;
                    let cleanup = function.blocks.len();
                    function.blocks.push(self.new_block("task.wait.cancel_cleanup", expr.line, expr.col));
                    let payload = function.blocks.len();
                    function.blocks.push(self.new_block("task.wait.payload", expr.line, expr.col));
                    let source = &mut function.blocks[self.current_block];
                    source.terminator = Some(Terminator::Branch {
                        condition, then_block: cleanup, then_args: Vec::new(), else_block: payload, else_args: Vec::new(),
                    });
                    source.terminator_origin = Some(origin.clone());
                    self.current_block = cleanup;
                    if let Some(nested) = nested_cleanup {
                        if !self.build_stmt(function_id, function, cleanup, nested, &mut names.clone(), &mut locals.clone()) {
                            return None;
                        }
                    }
                    self.emit_scope_cleanups(function_id, function, floor, None, exit);
                    self.jump(function, target, exit);
                    self.current_block = payload;
                }
            }
            kind
        } else {
            let callee = self.declare_external_call(
                "__tuzo_task_observe", vec![task_ty, kind_ty, raw_slot_ty], kind_ty,
            );
            let consume = self.emit_int_const(function_id, function, kind_ty, i32::from(consume).to_string(), expr)?;
            self.emit_call(function_id, function, callee, vec![task, consume, raw_slot.clone()], origin.clone())?
        };
        let raw = self.emit_load(function_id, function, raw_slot, raw_ty, expr)?;
        Some((kind, raw))
    }

    fn build_task_observe(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        task: &AstExpr,
        consume: bool,
        cancel_exit: Option<&AstStmt>,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<Operand> {
        let ty = self.type_id(expr.expr_type.as_deref(), expr.line, expr.col)?;
        let Type::Struct { fields, .. } = &self.module.types[ty] else { return None };
        let [kind_ty, value_ty, exception_ty, owner_ty] =
            [fields[0].ty, fields[1].ty, fields[2].ty, fields[3].ty];
        let owns_value = self.is_object_pointer(value_ty) || expr.expr_type.as_ref()?.type_args
            .first().is_some_and(|payload| payload.prim == TypePrim::Id && !payload.is_pointer);
        let has_value = expr.expr_type.as_ref()?.type_args.first()
            .is_some_and(|payload| payload.prim != TypePrim::Void || payload.is_pointer);
        let origin = self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col);
        let (kind, raw) = self.build_task_wait(
            function_id, function, expr, task, consume, cancel_exit, true, kind_ty, names, locals,
        )?;
        let slot = self.emit_alloca(function_id, function, ty, expr)?;
        let kind_addr = self.emit_field_address(function_id, function, slot.clone(), 0, kind_ty, expr)?;
        let value_addr = self.emit_field_address(function_id, function, slot.clone(), 1, value_ty, expr)?;
        let exception_addr = self.emit_field_address(function_id, function, slot.clone(), 2, exception_ty, expr)?;
        let owner_addr = self.emit_field_address(function_id, function, slot.clone(), 3, owner_ty, expr)?;
        self.emit_store(function_id, function, kind_addr, kind.clone(), expr);
        let zero = self.checked_zero(function_id, function, value_ty, expr)?;
        self.emit_store(function_id, function, value_addr.clone(), zero, expr);
        let null = self.emit_null_pointer(function_id, function, exception_ty, expr)?;
        self.emit_store(function_id, function, exception_addr.clone(), null, expr);
        let null = self.emit_null_pointer(function_id, function, owner_ty, expr)?;
        self.emit_store(function_id, function, owner_addr.clone(), null, expr);

        for (tag, address, payload_ty) in [(0, value_addr, value_ty), (1, exception_addr, exception_ty)] {
            if tag == 0 && !has_value { continue; }
            let expected = self.emit_int_const(function_id, function, kind_ty, tag.to_string(), expr)?;
            let condition = self.compare(function_id, function, kind.clone(), expected, false, expr)?;
            let active = function.blocks.len();
            function.blocks.push(self.new_block("outcome.payload", expr.line, expr.col));
            let next = function.blocks.len();
            function.blocks.push(self.new_block("outcome.next", expr.line, expr.col));
            let source = &mut function.blocks[self.current_block];
            source.terminator = Some(Terminator::Branch {
                condition, then_block: active, then_args: Vec::new(), else_block: next, else_args: Vec::new(),
            });
            source.terminator_origin = Some(origin.clone());
            self.current_block = active;
            let payload = if matches!(self.module.types[payload_ty], Type::Pointer(_)) {
                self.convert(function_id, function, raw.clone(), payload_ty, expr)?
            } else if self.module.types[payload_ty] == Type::Bool {
                self.to_bool(function_id, function, raw.clone(), expr)?
            } else {
                self.emit_ptr_int_cast(function_id, function, raw.clone(), payload_ty, expr)
            };
            if tag == 1 || owns_value {
                let owner = self.convert(function_id, function, raw.clone(), owner_ty, expr)?;
                self.emit_store(function_id, function, owner_addr.clone(), owner, expr);
            }
            self.emit_store(function_id, function, address, payload, expr);
            function.blocks[active].terminator = Some(Terminator::Jump { target: next, args: Vec::new() });
            function.blocks[active].terminator_origin = Some(origin.clone());
            self.current_block = next;
        }
        self.emit_load(function_id, function, slot, ty, expr)
    }

    fn build_expr(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<Operand> {
        if expr.kind == AstExprKind::Nullptr {
            let ty = self.intern_type(Type::Nullptr);
            return self.emit_null_pointer(function_id, function, ty, expr);
        }
        if matches!(expr.kind, ast::AstExprKind::Null | ast::AstExprKind::Nil) {
            return Some(Operand::I32(0));
        }
        match &expr.data {
            AstExprData::TaskAwait { task, consume, cancel_exit } => {
                let kind_ty = self.type_id(Some(&AstType::new(TypePrim::Int)), expr.line, expr.col)?;
                self.build_task_wait(
                    function_id, function, expr, task, *consume, Some(cancel_exit), false, kind_ty, names, locals,
                ).map(|(_, raw)| raw)
            }
            AstExprData::TaskObserve { task, consume, cancel_exit } => {
                self.build_task_observe(function_id, function, expr, task, *consume, cancel_exit.as_deref(), names, locals)
            }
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
                if matches!(inner.data, AstExprData::InitList(_)) {
                    let address = self.build_compound_literal(
                        function_id,
                        function,
                        expr,
                        target,
                        inner,
                        names,
                        locals,
                    )?;
                    if matches!(self.module.types[target], Type::Array { .. }) {
                        return self.emit_array_decay(function_id, function, expr, address, target);
                    }
                    return self.emit_load(function_id, function, address, target, expr);
                }
                let value = self.build_expr(function_id, function, inner, names, locals)?;
                let source = self.module.operand_type(&value)?;
                let source_ty = &self.module.types[source];
                let target_ty = &self.module.types[target];
                // SemaCast.cpp (CheckCStyleCast) permits explicit function-pointer casts.
                let both_pointers =
                    matches!((source_ty, target_ty), (Type::Pointer(_), Type::Pointer(_)))
                        || (!self.emit_c
                            && matches!(source_ty, Type::Pointer(_) | Type::Function(_))
                            && matches!(target_ty, Type::Pointer(_) | Type::Function(_)));
                if both_pointers {
                    if source == target {
                        return Some(value);
                    }
                    return self.emit_ptr_cast(function_id, function, value, target, expr);
                }
                let source_ty = &self.module.types[source];
                let target_ty = &self.module.types[target];
                if target_ty == &Type::Void {
                    self.error(
                        expr.line,
                        expr.col,
                        "void cast cannot be used as a TUIR value",
                    );
                    return None;
                }
                if !self.emit_c
                    && (matches!(source_ty, Type::Pointer(_) | Type::Function(_))
                        && target_ty.is_integer()
                        || source_ty.is_integer()
                            && matches!(target_ty, Type::Pointer(_))
                            && !self.zero_constant(function, &value))
                {
                    return Some(self.emit_ptr_int_cast(
                        function_id,
                        function,
                        value,
                        target,
                        expr,
                    ));
                }
                if target_ty == &Type::Nullptr {
                    return self.convert(function_id, function, value, target, inner);
                }
                self.convert(function_id, function, value, target, expr)
            }
            AstExprData::Bool(value) => Some(Operand::Bool(*value)),
            AstExprData::String(value) => self.build_string(function_id, function, expr, value),
            AstExprData::AtString(value) => {
                let bytes = self.build_string(function_id, function, expr, value)?;
                if !self
                    .objects
                    .as_ref()
                    .is_some_and(|model| model.has_class("NPString"))
                {
                    return Some(bytes);
                }
                let result = self.class_pointer_type_id("NPString", expr.line, expr.col)?;
                let object = self.object_pointer_type(expr.line, expr.col)?;
                let bytes_ty = self.module.operand_type(&bytes)?;
                let callee =
                    self.declare_external_call("tuzo_stringFromCstr", vec![bytes_ty], object);
                let origin = self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col);
                let literal = self.emit_call(function_id, function, callee, vec![bytes], origin)?;
                self.convert(function_id, function, literal, result, expr)
            }
            AstExprData::Char(value) => {
                let ty = self.literal_type(expr, Type::CInt, Type::is_integer)?;
                let text = value.to_string();
                if *value < 0
                    && self
                        .module
                        .types
                        .get(ty)
                        .is_some_and(Type::is_unsigned_integer_kind)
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
                    && self
                        .module
                        .types
                        .get(ty)
                        .is_some_and(Type::is_unsigned_integer_kind)
                {
                    (*value as u64).to_string()
                } else {
                    value.to_string()
                };
                self.emit_int_const(function_id, function, ty, text, expr)
            }
            AstExprData::Float(value) => {
                if !value.is_finite() {
                    self.error(
                        expr.line,
                        expr.col,
                        cst::i18n::tuir_nonfinite_float_constant(),
                    );
                    return None;
                }
                let ty = self.literal_type(expr, Type::CDouble, Type::is_float)?;
                self.emit_float_const(function_id, function, ty, format!("{value:?}"), expr)
            }
            AstExprData::FloatRaw(raw) if raw.ends_with(['l', 'L']) && cst::imaginary_float_parts(raw).is_none() => {
                let ty = self.intern_type(Type::CLongDouble);
                let spelling = raw.trim_end_matches(['l', 'L']).to_owned();
                self.emit_float_const(function_id, function, ty, spelling, expr)
            }
            AstExprData::FloatRaw(raw) => {
                let spelling = cst::imaginary_float_parts(raw).and_then(|(text, suffix)| {
                    if matches!(suffix, Some(b'l' | b'L')) {
                        Some((text.to_owned(), suffix))
                    } else {
                        let (value, _) = cst::imaginary_float_value(raw)?;
                        value.is_finite().then(|| (format!("{value:?}"), suffix))
                    }
                });
                let Some((spelling, suffix)) = spelling.filter(|_| !self.emit_c) else {
                    self.error(
                        expr.line,
                        expr.col,
                        "unsupported imaginary floating constant",
                    );
                    return None;
                };
                let component = self.intern_type(match suffix {
                    Some(b'f' | b'F') => Type::CFloat,
                    Some(b'l' | b'L') => Type::CLongDouble,
                    _ => Type::CDouble,
                });
                // clang/lib/CodeGen/CGExprComplex.cpp, VisitImaginaryLiteral: the real component is positive zero.
                let real =
                    self.emit_float_const(function_id, function, component, "0.0".into(), expr)?;
                let imaginary = self.emit_float_const(
                    function_id,
                    function,
                    component,
                    spelling,
                    expr,
                )?;
                self.complex_value(function_id, function, component, real, imaginary, expr)
            }
            AstExprData::VarRef { name, .. } => {
                if self.checked_eh {
                    if let Some(symbol) = name
                        .strip_prefix('&')
                        .filter(|symbol| symbol.starts_with("TUZO_CLASS_$_"))
                    {
                        return self.checked_class_address(function_id, function, symbol, expr);
                    }
                }
                if let Some(value) = names.get(name) {
                    return Some(Operand::Value(*value));
                }
                if let Some((address, ty)) = locals.get(name) {
                    if matches!(address, Operand::Value(id) if self.variable_arrays.contains_key(id))
                    {
                        if self.module.operand_type(address) != Some(*ty) {
                            return self.emit_ptr_cast(
                                function_id,
                                function,
                                address.clone(),
                                *ty,
                                expr,
                            );
                        }
                        return Some(address.clone());
                    }
                    if matches!(self.module.types.get(*ty), Some(Type::Array { .. })) {
                        let address =
                            self.local_storage_address(function_id, function, expr, address, *ty)?;
                        return self.emit_array_decay(function_id, function, expr, address, *ty);
                    }
                    return self.load_local_value(function_id, function, expr, address, *ty);
                }
                if let Some(constant) = self.local_enum_constant(name).cloned() {
                    return self.emit_enum_constant(function_id, function, expr, &constant);
                }
                if self.is_block_free_name(names, locals, name) {
                    let value = self.block_capture_operand(function_id, function, expr, name)?;
                    if self.block_free_is_byref(name) {
                        let ty = self.block_free_type(name)?;
                        let address = self.block_byref_address(
                            function_id,
                            function,
                            expr,
                            value,
                            ty,
                            self.block_free_byref_kind(name)?.0,
                        )?;
                        if matches!(self.module.types[ty], Type::Array { .. }) {
                            return self.emit_array_decay(function_id, function, expr, address, ty);
                        }
                        return self.emit_load(function_id, function, address, ty, expr);
                    }
                    return Some(value);
                }
                if self.globals.contains_key(name) {
                    let (address, ty) = self.global_lvalue(function_id, function, expr, name)?;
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
                if self.header_static_functions.contains(name) {
                    let callee = self.compile_header_static(name, expr)?;
                    return self.emit_fn_address(function_id, function, expr, callee);
                }
                if let Some(constant) = self.enum_constants.get(name).cloned() {
                    return self.emit_enum_constant(function_id, function, expr, &constant);
                }
                if let Some(global) = self.header_globals.get(name).cloned() {
                    if let HeaderGlobal::CastInteger { ty, value } = &global {
                        return self.emit_header_cast_integer(
                            function_id,
                            function,
                            expr,
                            name,
                            ty,
                            *value,
                        );
                    }
                    let (address, ty) =
                        self.header_global_address(function_id, function, expr, name, &global)?;
                    return self.emit_load(function_id, function, address, ty, expr);
                }
                self.error(expr.line, expr.col, cst::i18n::tuir_unknown_value(name));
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
                    return self.lower_msg_send(
                        function_id,
                        function,
                        expr,
                        obj,
                        name,
                        &[],
                        false,
                        false,
                        names,
                        locals,
                        true,
                    )?;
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
                if self.emit_c && matches!(self.module.types.get(ty), Some(Type::Struct { .. })) {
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
                // Clang CGExprAgg.cpp, VisitMemberExpr: load an aggregate from its field address.
                self.emit_load(function_id, function, address, ty, expr)
            }
            AstExprData::Unary { op: 8, operand, .. } => {
                let value = self.build_expr(function_id, function, operand, names, locals)?;
                let truth = self.to_bool(function_id, function, value, operand)?;
                self.invert_bool(function_id, function, truth, expr)
            }
            AstExprData::Unary { op: 5, operand, .. } => {
                let value = self.build_expr(function_id, function, operand, names, locals)?;
                let value = self.promote_bitfield_operand(function_id, function, value, operand)?;
                let ty = self.module.operand_type(&value)?;
                let kind = self.module.types.get(ty).cloned();
                if kind == Some(Type::Bool) {
                    let promoted = self.promote_integer(ty);
                    let value = self.convert(function_id, function, value, promoted, expr)?;
                    self.emit_int_un(function_id, function, IntUnOp::Neg, value, promoted, expr)
                } else if kind.as_ref().is_some_and(Type::is_float) {
                    self.emit_float_neg(function_id, function, value, ty, expr)
                } else if let Some(Type::Complex(component)) = kind {
                    // clang/lib/CodeGen/CGExprComplex.cpp, VisitUnaryMinus:
                    // negate both components, preserving signed zero.
                    let (real, imaginary) =
                        self.complex_parts(function_id, function, value, component, expr)?;
                    let real = self.emit_float_neg(function_id, function, real, component, expr)?;
                    let imaginary =
                        self.emit_float_neg(function_id, function, imaginary?, component, expr)?;
                    self.complex_value(function_id, function, component, real, imaginary, expr)
                } else if kind.as_ref().is_some_and(Type::is_integer) {
                    let promoted = self.promote_integer(ty);
                    let value = self.convert(function_id, function, value, promoted, expr)?;
                    self.emit_int_un(function_id, function, IntUnOp::Neg, value, promoted, expr)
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
                let value = self.promote_bitfield_operand(function_id, function, value, operand)?;
                let ty = self.module.operand_type(&value)?;
                let ty = self.promote_integer(ty);
                self.convert(function_id, function, value, ty, expr)
            }
            AstExprData::Unary { op: 7, operand, .. } => {
                let value = self.build_expr(function_id, function, operand, names, locals)?;
                let value = self.promote_bitfield_operand(function_id, function, value, operand)?;
                let ty = self.module.operand_type(&value)?;
                // C23 6.5.3.3 applies the integer promotions to `~`, so
                // `_Bool` is a valid operand and promotes to `int` below
                // (Clang: Sema::CreateBuiltinUnaryOp, UO_Not ->
                // Sema::UsualUnaryConversions).
                if !self
                    .module
                    .types
                    .get(ty)
                    .is_some_and(|ty| ty.is_integer() || *ty == Type::Bool)
                {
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
                let operand = self.resolve_lvalue_selection(operand, names, locals)?;
                if let AstExprData::VarRef { name, .. } = &operand.data {
                    if !names.contains_key(name) && !locals.contains_key(name) {
                        if let Some(callee) = self.function_index(name) {
                            return self.emit_fn_address(function_id, function, expr, callee);
                        }
                        if self.header_static_functions.contains(name) {
                            let callee = self.compile_header_static(name, expr)?;
                            return self.emit_fn_address(function_id, function, expr, callee);
                        }
                        if self.header_functions.contains_key(name) {
                            let callee = self.declare_header_external_function(name, expr)?;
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
            AstExprData::Sizeof {
                type_expr,
                expr: operand,
            } => {
                if let Some((element, count)) = operand
                    .as_deref()
                    .and_then(|operand| self.variable_array_object(operand, locals))
                    .map(|array| (array.storage_element, array.storage_count.clone()))
                {
                    let size =
                        self.emit_size_instruction(function_id, function, expr, element, true)?;
                    let ty = self.intern_type(Type::CULong);
                    return self.emit_int_bin(
                        function_id,
                        function,
                        IntBinOp::Mul,
                        count,
                        size,
                        ty,
                        expr,
                    );
                }
                if let Some(operand) = operand
                    .as_deref()
                    .filter(|_| !self.variable_rows.is_empty())
                {
                    let before = self.errors.len();
                    let row = self.unevaluated_operand_type(operand, names, locals);
                    self.errors.truncate(before);
                    if let Some(row) = row {
                        if let Some((element, count)) = self.variable_rows.get(&row).cloned() {
                            self.build_lvalue(function_id, function, operand, names, locals)?;
                            let (element, count) = self.flatten_variable_array(
                                function_id,
                                function,
                                element,
                                count,
                                expr,
                            )?;
                            let size = self.emit_size_instruction(
                                function_id,
                                function,
                                expr,
                                element,
                                true,
                            )?;
                            let ty = self.intern_type(Type::CULong);
                            return self.emit_int_bin(
                                function_id,
                                function,
                                IntBinOp::Mul,
                                count,
                                size,
                                ty,
                                expr,
                            );
                        }
                    }
                }
                if operand.is_none() && self.array_has_vla_element(type_expr) {
                    let scope = ConstantScope {
                        names,
                        locals,
                        initializing: None,
                    };
                    let (fixed, bounds) =
                        self.resolve_array_bounds(type_expr, scope, ArrayBounds::Local)?;
                    let (element, count) = self.build_variable_array_shape(
                        function_id,
                        function,
                        fixed.as_ref().unwrap_or(type_expr),
                        &bounds,
                        names,
                        locals,
                        expr,
                    )?;
                    let (element, count) =
                        self.flatten_variable_array(function_id, function, element, count, expr)?;
                    let size =
                        self.emit_size_instruction(function_id, function, expr, element, true)?;
                    let ty = self.intern_type(Type::CULong);
                    return self.emit_int_bin(
                        function_id,
                        function,
                        IntBinOp::Mul,
                        count,
                        size,
                        ty,
                        expr,
                    );
                }
                if operand.is_none() && type_expr.is_array {
                    let scope = ConstantScope {
                        names,
                        locals,
                        initializing: None,
                    };
                    let (fixed_type, runtime_bounds) =
                        self.resolve_array_bounds(type_expr, scope, ArrayBounds::Sizeof)?;
                    if self.emit_c && !runtime_bounds.is_empty() {
                        self.error(
                            expr.line,
                            expr.col,
                            "variable-length array sizeof requires the TUIR LLVM backend",
                        );
                        return None;
                    }
                    let source = self.layout_type_id(
                        fixed_type.as_ref().unwrap_or(type_expr),
                        expr.line,
                        expr.col,
                    )?;
                    // The AST stores dimensions innermost first. Clang evaluates them in source order.
                    let mut extents = Vec::with_capacity(runtime_bounds.len());
                    for bound in runtime_bounds.into_iter().rev() {
                        extents.push(self.build_array_count(
                            function_id,
                            function,
                            bound,
                            names,
                            locals,
                        )?);
                    }
                    let mut size =
                        self.emit_size_instruction(function_id, function, expr, source, true)?;
                    let size_ty = self.intern_type(Type::CULong);
                    for extent in extents {
                        size = self.emit_int_bin(
                            function_id,
                            function,
                            IntBinOp::Mul,
                            size,
                            extent,
                            size_ty,
                            expr,
                        )?;
                    }
                    return Some(size);
                }
                let source =
                    self.size_operand_type(operand.as_deref(), type_expr, expr, names, locals)?;
                if let Some((element, count)) = self.variable_rows.get(&source).cloned() {
                    let (element, count) =
                        self.flatten_variable_array(function_id, function, element, count, expr)?;
                    let size =
                        self.emit_size_instruction(function_id, function, expr, element, true)?;
                    let ty = self.intern_type(Type::CULong);
                    return self.emit_int_bin(
                        function_id,
                        function,
                        IntBinOp::Mul,
                        count,
                        size,
                        ty,
                        expr,
                    );
                }
                self.emit_size_instruction(function_id, function, expr, source, true)
            }
            AstExprData::Alignof(type_expr) => {
                let scope = ConstantScope {
                    names,
                    locals,
                    initializing: None,
                };
                let source = self.alignment_type_id(type_expr, expr.line, expr.col, scope)?;
                self.emit_size_instruction(function_id, function, expr, source, false)
            }
            AstExprData::IvarRef { ivar, cls, obj } => {
                let (address, ty) = self.build_ivar_address(
                    function_id,
                    function,
                    expr,
                    ivar,
                    cls,
                    obj,
                    names,
                    locals,
                )?;
                if matches!(self.module.types[ty], Type::Array { .. }) {
                    return self.emit_array_decay(function_id, function, expr, address, ty);
                }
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
            AstExprData::ArrayLit(values) if !self.emit_c => self.lower_collection_literal(
                function_id,
                function,
                expr,
                values,
                None,
                names,
                locals,
            ),
            AstExprData::DictLit { keys, values } if !self.emit_c => self.lower_collection_literal(
                function_id,
                function,
                expr,
                values,
                Some(keys),
                names,
                locals,
            ),
            AstExprData::Selector(selector) => {
                self.sel_value(function_id, function, selector, expr)
            }
            AstExprData::MsgSend {
                receiver,
                is_class_method,
                is_super,
                selector,
                args,
                ..
            } => {
                if !*is_class_method && self.is_outcome_receiver(receiver, locals) {
                    return self.build_outcome_access(function_id, function, expr, receiver, selector, names, locals, None);
                }
                self.lower_msg_send(function_id, function, expr, receiver, selector, args,
                    *is_class_method, *is_super, names, locals, true)?
            }
            AstExprData::FuncCall {
                name, callee, args, ..
            } => {
                if !self.emit_c && expr.kind == AstExprKind::StructEquality {
                    return self.build_struct_equality(
                        function_id,
                        function,
                        expr,
                        args,
                        names,
                        locals,
                    );
                }
                if let (None, Some(operation)) = (callee, self.va_operation(name)) {
                    return self
                        .build_va_call(function_id, function, expr, operation, args, names, locals)
                        .flatten();
                }
                if callee.is_none()
                    && !names.contains_key(name)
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
                            CallResultUse::Value,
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
                    function_id,
                    function,
                    expr,
                    object,
                    key,
                    names,
                    locals,
                )?;
                self.build_deref(function_id, function, address, expr)
            }
            AstExprData::Comma(exprs) => {
                let (last, prefix) = exprs.split_last()?;
                for item in prefix {
                    if !self.build_discarded_expr_in_context(function_id, function, item, names, locals, false) {
                        return None;
                    }
                }
                self.build_expr(function_id, function, last, names, locals)
            }
            AstExprData::Ternary { cond, then, else_ } => self.build_ternary(
                function_id,
                function,
                expr,
                cond,
                then,
                else_,
                names,
                locals,
                false,
            ),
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
            AstExprData::Binary { op, left, right }
                if (100..=109).contains(op)
                    && matches!(
                        without_parens(left).data,
                        AstExprData::PropRef { prop: Some(_), .. }
                    ) =>
            {
                self.build_property_assign(
                    function_id,
                    function,
                    expr,
                    Some(*op),
                    PropertyAssignmentUse::Value,
                    without_parens(left),
                    right,
                    names,
                    locals,
                )
            }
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
                let entry = self.current_block;
                let mut failures = Vec::new();
                let lhs = self.build_lazy_truth(function_id, function, left, names, locals)?;
                self.guard_call_arg(function_id, function, left, &[], &mut failures)?;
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
                        align: None,
                        origin: origin.clone(),
                    });
                function.blocks[block]
                    .instructions
                    .push(Instruction::Store {
                        volatile: false,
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
                let rhs = self.build_lazy_truth(function_id, function, right, names, locals)?;
                function.blocks[self.current_block]
                    .instructions
                    .push(Instruction::Store {
                        volatile: false,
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
                    volatile: false,
                    result,
                    address: Operand::Value(slot),
                    origin,
                });
                self.finish_call_args(
                    function_id,
                    function,
                    expr,
                    &[],
                    failures,
                    entry,
                    Some(Operand::Value(result)),
                    false,
                )
                .flatten()
            }
            AstExprData::Binary { op, left, right } if matches!(op, 8 | 9 | 10 | 11 | 12 | 13) => {
                let lhs = self.build_expr(function_id, function, left, names, locals)?;
                let lhs = self.promote_bitfield_operand(function_id, function, lhs, left)?;
                let rhs = self.build_expr(function_id, function, right, names, locals)?;
                let rhs = self.promote_bitfield_operand(function_id, function, rhs, right)?;
                let lhs_ty = self.module.operand_type(&lhs)?;
                let rhs_ty = self.module.operand_type(&rhs)?;
                if matches!(self.module.types[lhs_ty], Type::Complex(_))
                    || matches!(self.module.types[rhs_ty], Type::Complex(_))
                {
                    if !matches!(op, 12 | 13) {
                        self.error(
                            expr.line,
                            expr.col,
                            "complex operands only support == and != comparisons",
                        );
                        return None;
                    }
                    return self.compare_complex(function_id, function, lhs, rhs, *op == 12, expr);
                }
                if !self.emit_c
                    && matches!(op, 12 | 13)
                    && self.is_struct_value(lhs_ty)
                    && self.is_struct_value(rhs_ty)
                {
                    let equal =
                        self.lower_struct_equality(function_id, function, expr, [lhs, rhs])?;
                    return if *op == 12 {
                        Some(equal)
                    } else {
                        self.invert_bool(function_id, function, equal, expr)
                    };
                }
                if matches!(op, 12 | 13)
                    && self.module.types.get(lhs_ty) == Some(&Type::Nullptr)
                    && self.module.types.get(rhs_ty) == Some(&Type::Nullptr)
                {
                    return Some(Operand::Bool(*op == 12));
                }
                let lhs_block = matches!(self.module.types.get(lhs_ty), Some(Type::Block(_)));
                let rhs_block = matches!(self.module.types.get(rhs_ty), Some(Type::Block(_)));
                if lhs_block || rhs_block {
                    if !matches!(op, 12 | 13)
                        || !(lhs_ty == rhs_ty
                            || lhs_block && self.zero_constant(function, &rhs)
                            || rhs_block && self.zero_constant(function, &lhs))
                    {
                        self.error(expr.line, expr.col, "Block comparison requires equality with the same Block type or a null constant");
                        return None;
                    }
                    let pointer = self.pointer_type(0);
                    let lhs = if lhs_block {
                        self.emit_ptr_cast(function_id, function, lhs, pointer, expr)?
                    } else {
                        self.emit_null_pointer(function_id, function, pointer, expr)?
                    };
                    let rhs = if rhs_block {
                        self.emit_ptr_cast(function_id, function, rhs, pointer, expr)?
                    } else {
                        self.emit_null_pointer(function_id, function, pointer, expr)?
                    };
                    let equal = self.compare(function_id, function, lhs, rhs, false, expr)?;
                    return if *op == 12 {
                        Some(equal)
                    } else {
                        self.invert_bool(function_id, function, equal, expr)
                    };
                }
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
                    function_id,
                    function,
                    expr,
                    lhs,
                    lhs_ty,
                    rhs,
                    rhs_ty,
                )?;
                let pointer_operands =
                    matches!(self.module.types.get(lhs_ty), Some(Type::Pointer(_)));
                if pointer_operands
                    != matches!(
                        self.module.types.get(self.module.operand_type(&rhs)?),
                        Some(Type::Pointer(_))
                    )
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
                let lhs = self.promote_bitfield_operand(function_id, function, lhs, left)?;
                let rhs = self.build_expr(function_id, function, right, names, locals)?;
                let rhs = self.promote_bitfield_operand(function_id, function, rhs, right)?;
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
                            if *op == 5 && !self.emit_c {
                                let stride = if let Some((element, count)) =
                                    self.variable_row_difference_layout(lhs_ty, rhs_ty)
                                {
                                    let (element, count) = self.flatten_variable_array(
                                        function_id,
                                        function,
                                        element,
                                        count,
                                        expr,
                                    )?;
                                    let size = self.emit_size_instruction(
                                        function_id,
                                        function,
                                        expr,
                                        element,
                                        true,
                                    )?;
                                    let size_ty = self.intern_type(Type::CULong);
                                    Some(self.emit_int_bin(
                                        function_id,
                                        function,
                                        IntBinOp::Mul,
                                        size,
                                        count,
                                        size_ty,
                                        expr,
                                    )?)
                                } else if let Some(element) =
                                    self.fixed_pointer_difference_element(lhs_ty, rhs_ty)
                                {
                                    Some(self.emit_size_instruction(
                                        function_id,
                                        function,
                                        expr,
                                        element,
                                        true,
                                    )?)
                                } else {
                                    None
                                };
                                if let Some(stride) = stride {
                                    // clang/lib/CodeGen/CGExprScalar.cpp: EmitSub scales byte distance by element size.
                                    let address_ty = self.intern_type(Type::CULong);
                                    let lhs = self.emit_ptr_int_cast(
                                        function_id,
                                        function,
                                        lhs,
                                        address_ty,
                                        expr,
                                    );
                                    let rhs = self.emit_ptr_int_cast(
                                        function_id,
                                        function,
                                        rhs,
                                        address_ty,
                                        expr,
                                    );
                                    let bytes = self.emit_int_bin(
                                        function_id,
                                        function,
                                        IntBinOp::Sub,
                                        lhs,
                                        rhs,
                                        address_ty,
                                        expr,
                                    )?;
                                    let difference_ty = self.intern_type(Type::CLong);
                                    let bytes = self.convert(
                                        function_id,
                                        function,
                                        bytes,
                                        difference_ty,
                                        expr,
                                    )?;
                                    let stride = self.convert(
                                        function_id,
                                        function,
                                        stride,
                                        difference_ty,
                                        expr,
                                    )?;
                                    return self.emit_int_bin(
                                        function_id,
                                        function,
                                        IntBinOp::Sdiv,
                                        bytes,
                                        stride,
                                        difference_ty,
                                        expr,
                                    );
                                }
                            }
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
                    if !self
                        .module
                        .types
                        .get(offset_ty)
                        .is_some_and(Type::is_integer)
                    {
                        self.error(
                            expr.line,
                            expr.col,
                            "pointer arithmetic requires an integer offset",
                        );
                        return None;
                    }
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
                    return self.build_pointer_offset(
                        function_id,
                        function,
                        expr,
                        base,
                        base_ty,
                        offset,
                        *op == 5,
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
                if matches!(self.module.types[lhs_ty], Type::Complex(_))
                    || matches!(self.module.types[rhs_ty], Type::Complex(_))
                {
                    return self.complex_binary(function_id, function, *op, lhs, rhs, expr);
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
                // CGExprScalar.cpp, VisitUnaryExprOrTypeTraitExpr: fixed sizeof folds using the operand's type.
                let scope = Some(ConstantScope {
                    names,
                    locals,
                    initializing: None,
                });
                if matches!(op, 6 | 7) {
                    let ty = self.promote_integer(lhs_ty);
                    if let Some(count) = self.constant_int_in(right, scope) {
                        let bits = self
                            .module
                            .types
                            .get(ty)
                            .and_then(|ty| integer_shape(ty, self.data_model))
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
                if matches!(op, 2 | 3) && self.constant_int_in(right, scope) == Some(0) {
                    self.error(
                        right.line,
                        right.col,
                        if *op == 2 {
                            "division by zero"
                        } else {
                            "remainder by zero"
                        },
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
                            self.error(expr.line, expr.col, cst::i18n::tuir_division_signedness());
                            return None;
                        }
                    },
                    3 => match signed {
                        Some(true) => IntBinOp::Srem,
                        Some(false) => IntBinOp::Urem,
                        None => {
                            self.error(
                                expr.line,
                                expr.col,
                                "remainder requires a known signedness",
                            );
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
                let target = self.resolve_lvalue_selection(target, names, locals)?;
                if matches!(target.data, AstExprData::PropRef { prop: Some(_), .. }) {
                    return self.build_property_assign(
                        function_id,
                        function,
                        expr,
                        None,
                        PropertyAssignmentUse::Value,
                        target,
                        value,
                        names,
                        locals,
                    );
                }
                self.check_constexpr_write(target, names, locals)?;
                if let AstExprData::VarRef { name, .. } = &target.data {
                    if let Some((address @ Operand::Value(id), ty)) = locals.get(name) {
                        if let Some(owner) = self.outcome_owners.get(id).cloned() {
                            let result = self.build_outcome_store(
                                function_id, function, value, names, locals, *ty, owner, true,
                            )?;
                            self.emit_store(function_id, function, address.clone(), result.clone(), expr);
                            return Some(result);
                        }
                    }
                    if let Some((address, ty)) = locals.get(name).filter(|(address, _)| {
                        self.scope_cleanups.iter().any(|local| {
                            local.function == function_id
                                && local.action == CleanupAction::ArcSlot(address.clone())
                        })
                    }) {
                        if self.noarc_region {
                            self.error(target.line, target.col, "assignment to an ARC-managed local inside @noarc is outside the TUIR slice");
                            return None;
                        }
                        if let Some((assign, property, rhs)) =
                            self.retained_property_assignment(value, names, locals)
                        {
                            let result = self.build_property_assign(
                                function_id,
                                function,
                                assign,
                                None,
                                PropertyAssignmentUse::OwnedLocal(*ty),
                                property,
                                rhs,
                                names,
                                locals,
                            )?;
                            function.blocks[self.current_block].instructions.push(
                                Instruction::ArcSlot {
                                    address: address.clone(),
                                    op: tuir::ArcSlotOp::ReplaceOwned(result.clone()),
                                    origin: Some(self.synthetic_origin(expr.line, expr.col)),
                                },
                            );
                            return Some(result);
                        }
                        let mut source = value.as_ref();
                        while let AstExprData::Paren(inner)
                        | AstExprData::Cast { expr: inner, .. } = &source.data
                        {
                            source = inner;
                        }
                        let direct = self.direct_arc_call(value, names, locals);
                        let owned = match &source.data {
                            AstExprData::FuncCall { .. } if direct.is_some() => {
                                direct.is_some_and(|(_, convention)| {
                                    convention == ResultOwnership::Retained
                                })
                            }
                            AstExprData::MsgSend { .. } => {
                                ownership::ownership_for_expr(source)
                                    == ownership::Ownership::Retained
                            }
                            AstExprData::VarRef { .. } => false,
                            _ if source.kind == ast::AstExprKind::Self_ => false,
                            _ if matches!(
                                source.kind,
                                ast::AstExprKind::Nil
                                    | ast::AstExprKind::Null
                                    | ast::AstExprKind::Nullptr
                            ) =>
                            {
                                false
                            }
                            AstExprData::Int(0) => false,
                            _ => {
                                self.error(value.line, value.col, "owning local replacement requires a message result, object variable, or null constant");
                                return None;
                            }
                        };
                        let rhs =
                            self.build_arc_rhs(function_id, function, value, names, locals)?;
                        let rhs = self.convert(function_id, function, rhs, *ty, value)?;
                        let origin = Some(self.synthetic_origin(expr.line, expr.col));
                        let block = &mut function.blocks[self.current_block];
                        let op = if owned {
                            block.instructions.push(Instruction::ArcLocal {
                                op: tuir::ArcLocalOp::Acquire,
                                value: rhs.clone(),
                                origin: origin.clone(),
                            });
                            tuir::ArcSlotOp::ReplaceOwned(rhs.clone())
                        } else {
                            tuir::ArcSlotOp::ReplaceBorrowed(rhs.clone())
                        };
                        block.instructions.push(Instruction::ArcSlot {
                            address: address.clone(),
                            op,
                            origin,
                        });
                        return Some(rhs);
                    }
                }
                if self.is_weak_slot_target(target, names, locals) {
                    return self.build_weak_assign(
                        function_id,
                        function,
                        target,
                        value,
                        names,
                        locals,
                        false,
                        None,
                        None,
                    );
                }
                if self.is_block_byref_target(target, names, locals) {
                    // The RHS can copy a capturing Block and move the cell to the heap.
                    let strong = self
                        .block_byref_target_kind(target, names, locals)
                        .is_some_and(|(managed, _)| managed);
                    if strong && self.noarc_region {
                        self.error(target.line, target.col, "assignment to a strong `__block` inside @noarc is outside the TUIR slice");
                        return None;
                    }
                    let (rhs, owned) =
                        self.build_byref_rhs(function_id, function, value, names, locals, strong)?;
                    let (address, ty) =
                        self.build_lvalue(function_id, function, target, names, locals)?;
                    let rhs = self.convert(function_id, function, rhs, ty, value)?;
                    self.store_byref(
                        function_id,
                        function,
                        address,
                        rhs.clone(),
                        strong,
                        owned,
                        expr,
                    );
                    return Some(rhs);
                }
                let (address, ty) = match &target.data {
                    AstExprData::VarRef { name, .. } => {
                        if let Some((address, ty)) = locals.get(name) {
                            let ty = self
                                .variable_array_object(target, locals)
                                .map_or(*ty, |array| array.ty);
                            (
                                self.local_storage_address(
                                    function_id,
                                    function,
                                    target,
                                    address,
                                    ty,
                                )?,
                                ty,
                            )
                        } else if self.is_block_free_name(names, locals, name) {
                            if !self.block_free_is_byref(name) {
                                self.error(target.line, target.col, "assignment to a block-captured variable is outside the TUIR block slice");
                                return None;
                            }
                            self.build_lvalue(function_id, function, target, names, locals)?
                        } else if !names.contains_key(name) && self.globals.contains_key(name) {
                            self.global_lvalue(function_id, function, target, name)?
                        } else if let Some(global) = self.header_globals.get(name).cloned() {
                            // `errno = 0` is `*__error() = 0` in C (C2d).
                            let (address, ty) = self.header_global_address(
                                function_id,
                                function,
                                expr,
                                name,
                                &global,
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
                            self.error(expr.line, expr.col, cst::i18n::tuir_unknown_local(name));
                            return None;
                        }
                    }
                    AstExprData::PropRef {
                        obj,
                        name,
                        is_arrow,
                        ..
                    } => {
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
                                signed,
                            } => {
                                let rhs =
                                    self.build_expr(function_id, function, value, names, locals)?;
                                let rhs = self.convert(function_id, function, rhs, ty, expr)?;
                                self.emit_bitfield_store(
                                    function_id,
                                    function,
                                    expr,
                                    address.clone(),
                                    rhs.clone(),
                                    ty,
                                    bit_offset,
                                    bit_width,
                                )?;
                                if self.volatile_bitfield_storage(&address).is_some() {
                                    return self.volatile_bitfield_value(
                                        function_id,
                                        function,
                                        expr,
                                        rhs,
                                        ty,
                                        bit_width,
                                        signed,
                                    );
                                }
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
                if self.variable_rows.contains_key(&ty)
                    || matches!(self.module.types.get(ty), Some(Type::Array { .. }))
                {
                    self.error(
                        target.line,
                        target.col,
                        "array values are not assignable in the TUIR C3b slice",
                    );
                    return None;
                }
                if self.is_weak_ivar_address(function, &address) {
                    let rhs = self.build_expr(function_id, function, value, names, locals)?;
                    let rhs = self.convert(function_id, function, rhs, ty, value)?;
                    self.store_weak_slot(function_id, function, address, rhs.clone(), expr)?;
                    return Some(rhs);
                }
                if self.is_strong_ivar_address(function, &address) {
                    if self.noarc_region {
                        self.error(
                            target.line,
                            target.col,
                            "assignment to a strong ivar inside @noarc is outside the TUIR slice",
                        );
                        return None;
                    }
                    let source = without_parens(value);
                    let (rhs, owned) =
                        if let AstExprData::Ternary { cond, then, else_ } = &source.data {
                            // Clang CGObjC.cpp, EmitARCStoreStrong: transfer an already retained RHS.
                            let rhs = self.build_ternary(
                                function_id,
                                function,
                                source,
                                cond,
                                then,
                                else_,
                                names,
                                locals,
                                true,
                            )?;
                            (rhs, true)
                        } else {
                            let direct = self.direct_arc_call(value, names, locals);
                            let owned = match &source.data {
                                AstExprData::FuncCall { .. } if direct.is_some() => direct
                                    .is_some_and(|(_, convention)| {
                                        convention == ResultOwnership::Retained
                                    }),
                                AstExprData::MsgSend { .. } => {
                                    ownership::ownership_for_expr(source)
                                        == ownership::Ownership::Retained
                                }
                                AstExprData::VarRef { .. } => false,
                                AstExprData::AtString(_) if !self.emit_c => false,
                                _ if source.kind == ast::AstExprKind::Self_ => false,
                                _ if matches!(
                                    source.kind,
                                    ast::AstExprKind::Nil | ast::AstExprKind::Null
                                ) =>
                                {
                                    false
                                }
                                // clang/lib/AST/Expr.cpp, Expr::isNullPointerConstant accepts a zero ICE cast to void *.
                                _ if self.nullptr_constant(source) => false,
                                _ => {
                                    self.error(
                                        value.line,
                                        value.col,
                                        "unsupported right-hand side of a strong ivar replacement",
                                    );
                                    return None;
                                }
                            };
                            let rhs =
                                self.build_arc_rhs(function_id, function, value, names, locals)?;
                            (rhs, owned)
                        };
                    let rhs = self.convert(function_id, function, rhs, ty, value)?;
                    let origin =
                        Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
                    let block = &mut function.blocks[self.current_block];
                    let op = if owned {
                        block.instructions.push(Instruction::ArcLocal {
                            op: tuir::ArcLocalOp::Acquire,
                            value: rhs.clone(),
                            origin: origin.clone(),
                        });
                        tuir::ArcFieldOp::ReplaceOwned(rhs.clone())
                    } else {
                        tuir::ArcFieldOp::ReplaceBorrowed(rhs.clone())
                    };
                    block.instructions.push(Instruction::ArcField {
                        address,
                        op,
                        origin,
                    });
                    return Some(rhs);
                }
                let value_expr = value;
                let value = self.build_expr(function_id, function, value_expr, names, locals)?;
                if let Some(element) = self.module.atomic_element(ty) {
                    let value = self.convert(function_id, function, value, element, expr)?;
                    let origin =
                        Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
                    function.blocks[self.current_block].instructions.push(
                        Instruction::AtomicStore {
                            volatile: self.is_volatile_access(&address, target),
                            order: tuir::AtomicOrder::SeqCst,
                            address,
                            value: value.clone(),
                            origin,
                        },
                    );
                    return Some(value);
                }
                let value = self.convert(function_id, function, value, ty, value_expr)?;
                if matches!(self.module.types.get(ty), Some(Type::Block(_)))
                    && !matches!(&target.data, AstExprData::VarRef { name, .. } if locals.contains_key(name))
                {
                    if self.emit_c || !self.is_block_ivar_address(function, &address) {
                        self.error(
                            target.line,
                            target.col,
                            "Block assignment requires local or class ivar storage",
                        );
                        return None;
                    }
                    if self.local_arc {
                        if self.noarc_region {
                            self.error(target.line, target.col, "assignment to a Block ivar inside ARC @noarc is outside the TUIR slice");
                            return None;
                        }
                        // Darwin Block.h declares _Block_copy as void *(const void *).
                        let pointer = self.pointer_type(0);
                        let copy =
                            self.declare_external_call("_Block_copy", vec![pointer], pointer);
                        let origin =
                            self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col);
                        // CGObjC.cpp, EmitARCStoreStrong copies before replacing and releasing the old value.
                        let value =
                            self.emit_ptr_cast(function_id, function, value, pointer, expr)?;
                        let copied =
                            self.emit_call(function_id, function, copy, vec![value], origin)?;
                        let copied = self.emit_ptr_cast(function_id, function, copied, ty, expr)?;
                        let old =
                            self.emit_load(function_id, function, address.clone(), ty, expr)?;
                        self.emit_store(function_id, function, address, copied.clone(), expr);
                        self.release_block(function_id, function, old, expr)?;
                        return Some(copied);
                    }
                }
                self.emit_lvalue_store(function, address, value.clone(), expr, Some(target));
                Some(value)
            }
            AstExprData::StmtExpr(body)
                if matches!(
                    expr.kind,
                    AstExprKind::CheckedSequence | AstExprKind::CheckedCallArgument
                ) =>
            {
                self.build_checked_sequence(function_id, function, expr, body, true, names, locals)
            }
            AstExprData::StmtExpr(body) => self
                .build_statement_expression(function_id, function, expr, body, true, names, locals)
                .flatten(),
            AstExprData::Generic { .. } => {
                // clang/lib/CodeGen/CGExprScalar.cpp: ScalarExprEmitter::VisitGenericSelectionExpr emits only the chosen result.
                let selected = without_parens(self.select_generic(expr, names, locals)?);
                if !self.generic_effects_supported()
                    && !self.generic_result_without_effects(selected, names, locals)
                {
                    self.error(
                        selected.line,
                        selected.col,
                        "unsupported result expression in TUIR `_Generic` selection",
                    );
                    return None;
                }
                self.build_expr(function_id, function, selected, names, locals)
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

    #[allow(clippy::too_many_arguments)]
    // clang/lib/CodeGen/CGStmt.cpp, CodeGenFunction::EmitCompoundStmt and
    // EmitCompoundStmtWithoutScope: evaluate the result before leaving the lexical scope.
    fn build_statement_expression(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        body: &[AstStmt],
        want_value: bool,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<Option<Operand>> {
        if self.emit_c {
            self.error(
                expr.line,
                expr.col,
                cst::i18n::tuir_statement_expr_c_adapter(),
            );
            return None;
        }
        // Clang JumpDiagnostics.cpp (BuildScopeInformation) forbids dispatch into a statement expression.
        fn unsupported_statement(
            stmt: &AstStmt,
            in_loop: bool,
            in_switch: bool,
        ) -> Option<&AstStmt> {
            match stmt.kind {
                ast::AstStmtKind::Break => return (!(in_loop || in_switch)).then_some(stmt),
                ast::AstStmtKind::Continue => return (!in_loop).then_some(stmt),
                _ => {}
            }
            let check = |child| unsupported_statement(child, in_loop, in_switch);
            match &stmt.data {
                AstStmtData::Decl(_)
                | AstStmtData::Expr(_)
                | AstStmtData::Label(_)
                | AstStmtData::Goto(_)
                | AstStmtData::Return(_) => None,
                AstStmtData::Compound(body) => body.iter().find_map(check),
                AstStmtData::If { then, else_, .. } => {
                    check(then).or_else(|| else_.as_deref().and_then(check))
                }
                AstStmtData::Switch { body, .. } => unsupported_statement(body, in_loop, true),
                AstStmtData::Case { body, .. } | AstStmtData::Default(body) if in_switch => {
                    check(body)
                }
                AstStmtData::While { body, .. } | AstStmtData::Do { body, .. } => {
                    unsupported_statement(body, true, in_switch)
                }
                AstStmtData::For { init, body, .. } => init
                    .as_deref()
                    .and_then(check)
                    .or_else(|| unsupported_statement(body, true, in_switch)),
                _ => Some(stmt),
            }
        }
        if let Some(stmt) = body
            .iter()
            .find_map(|stmt| unsupported_statement(stmt, false, false))
        {
            self.error(stmt.line, stmt.col, cst::i18n::tuir_statement_expr_body());
            return None;
        }
        let (preceding, tail) = match body.split_last() {
            Some((last, preceding)) if want_value => match &last.data {
                AstStmtData::Expr(tail) => (preceding, Some(tail)),
                _ => (body, None),
            },
            _ => (body, None),
        };
        if want_value && tail.is_none() {
            self.error(expr.line, expr.col, cst::i18n::tuir_statement_expr_void());
            return None;
        }
        let cleanup_floor = self.scope_cleanups.len();
        let mut scope_names = names.clone();
        let mut scope_locals = locals.clone();
        let entry = function.blocks.len();
        function
            .blocks
            .push(self.new_block("stmt.expr", expr.line, expr.col));
        let from = &mut function.blocks[self.current_block];
        from.terminator = Some(Terminator::Jump {
            target: entry,
            args: Vec::new(),
        });
        from.terminator_origin =
            Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        self.current_block = entry;
        self.statement_expression_path.push(entry);
        self.local_enum_scopes.push(LocalEnumScope::default());
        let result = (|| {
            for stmt in preceding {
                if function.blocks[self.current_block].terminator.is_some() {
                    self.current_block = function.blocks.len();
                    function
                        .blocks
                        .push(self.new_block("dead", stmt.line, stmt.col));
                }
                if !self.build_stmt(
                    function_id,
                    function,
                    self.current_block,
                    stmt,
                    &mut scope_names,
                    &mut scope_locals,
                ) {
                    return None;
                }
            }
            if function.blocks[self.current_block].terminator.is_some() {
                self.current_block = function.blocks.len();
                function
                    .blocks
                    .push(self.new_block("dead", expr.line, expr.col));
            }
            let result = if let Some(tail) = tail {
                if self.is_void_expression(tail, &scope_names, &scope_locals) {
                    self.error(expr.line, expr.col, cst::i18n::tuir_statement_expr_void());
                    return None;
                }
                Some(self.build_expr(function_id, function, tail, &scope_names, &scope_locals)?)
            } else {
                None
            };
            if let Some(last) = body.last() {
                self.emit_scope_cleanups(function_id, function, cleanup_floor, None, last);
            }
            Some(result)
        })();
        self.scope_cleanups.truncate(cleanup_floor);
        self.local_enum_scopes.pop();
        self.statement_expression_path.pop();
        result
    }

    fn build_checked_sequence(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        body: &[AstStmt],
        value: bool,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<Operand> {
        let (last, pre) = body.split_last().unwrap();
        let AstStmtData::Expr(tail) = &last.data else {
            unreachable!()
        };
        let mut names = names.clone();
        let mut locals = locals.clone();
        let source = self.current_block;
        let failed = function.blocks.len();
        function
            .blocks
            .push(self.new_block("eh.sequence.failed", expr.line, expr.col));
        let merge = function.blocks.len();
        function
            .blocks
            .push(self.new_block("eh.sequence.end", expr.line, expr.col));
        let origin = self.synthetic_origin(expr.line, expr.col);
        for stmt in pre.iter().chain(std::iter::once(last)) {
            let armed = self.build_eh_flag(function_id, function, &names, &locals)?;
            let next = function.blocks.len();
            function
                .blocks
                .push(self.new_block("eh.sequence.next", expr.line, expr.col));
            let block = &mut function.blocks[self.current_block];
            block.terminator = Some(Terminator::Branch {
                condition: armed,
                then_block: failed,
                then_args: Vec::new(),
                else_block: next,
                else_args: Vec::new(),
            });
            block.terminator_origin = Some(origin.clone());
            self.current_block = next;
            if !std::ptr::eq(stmt, last)
                && !self.build_stmt(function_id, function, next, stmt, &mut names, &mut locals)
            {
                return None;
            }
        }
        if !value {
            if !self.build_discarded_expr(function_id, function, tail, &names, &locals) {
                return None;
            }
            self.jump(function, merge, last);
            self.current_block = failed;
            self.jump(function, merge, last);
            self.current_block = merge;
            return Some(Operand::Bool(false));
        }
        let result = self.build_expr(function_id, function, tail, &names, &locals)?;
        let ty = self.module.operand_type(&result)?;
        let slot = self.emit_alloca_in(function_id, function, source, ty, expr)?;
        self.emit_store(function_id, function, slot.clone(), result, expr);
        self.jump(function, merge, last);
        self.current_block = failed;
        let zero = self.checked_zero(function_id, function, ty, expr)?;
        self.emit_store(function_id, function, slot.clone(), zero, expr);
        self.jump(function, merge, last);
        self.current_block = merge;
        self.emit_load(function_id, function, slot, ty, expr)
    }

    fn checked_zero(
        &mut self,
        function_id: usize,
        function: &mut Function,
        ty: usize,
        expr: &AstExpr,
    ) -> Option<Operand> {
        let kind = self.module.types.get(ty)?;
        match kind {
            Type::Pointer(_) | Type::Function(_) => {
                self.emit_null_pointer(function_id, function, ty, expr)
            }
            Type::Bool => Some(Operand::Bool(false)),
            Type::Struct { .. } | Type::Array { .. } => {
                // Cf. clang/lib/CodeGen/CGExprAgg.cpp, AggExprEmitter::withReturnValueSlot, for typed aggregate destinations.
                let global = self.module.globals.len();
                self.module.globals.push(Global {
                    data: GlobalData::Symbol(GlobalSymbol {
                        name: format!(".tuzo.eh.zero.{global}"),
                        ty,
                        linkage: Linkage::Internal,
                        thread_local: false,
                        align: None,
                        init: vec![GlobalItem::Zero],
                    }),
                    origin: Some(self.synthetic_origin(expr.line, expr.col)),
                });
                let pointer = self.pointer_type(ty);
                let address =
                    self.emit_global_address(function_id, function, global, pointer, expr)?;
                self.emit_load(function_id, function, address, ty, expr)
            }
            _ if kind.is_integer() => {
                self.emit_int_const(function_id, function, ty, "0".into(), expr)
            }
            _ if kind.is_float() => {
                self.emit_float_const(function_id, function, ty, "0.0".into(), expr)
            }
            _ => {
                self.error(
                    expr.line,
                    expr.col,
                    "unsupported value type in checked exception sequence",
                );
                None
            }
        }
    }

    // Clang CGExprScalar.cpp, VisitAbstractConditionalOperator: only the selected arm executes.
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
        owned_result: bool,
    ) -> Option<Operand> {
        let entry = self.current_block;
        let mut failures = Vec::new();
        let condition = self.build_lazy_truth(function_id, function, cond, names, locals)?;
        self.guard_call_arg(function_id, function, cond, &[], &mut failures)?;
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
        let (then_value, then_owned) = if owned_result {
            self.build_weak_rhs(function_id, function, then, names, locals, true)?
        } else {
            (
                self.build_expr(function_id, function, then, names, locals)?,
                false,
            )
        };
        let then_value = self.promote_bitfield_operand(function_id, function, then_value, then)?;
        let then_end = self.current_block;
        self.current_block = else_block;
        let (else_value, else_owned) = if owned_result {
            self.build_weak_rhs(function_id, function, else_, names, locals, true)?
        } else {
            (
                self.build_expr(function_id, function, else_, names, locals)?,
                false,
            )
        };
        let else_value = self.promote_bitfield_operand(function_id, function, else_value, else_)?;
        let else_end = self.current_block;
        let result_ty = self.ternary_result_type(function, &then_value, &else_value, expr)?;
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
        if owned_result && !then_owned {
            self.retain_weak_branch(function_id, function, &then_value, then)?;
        }
        self.emit_store(function_id, function, slot.clone(), then_value, expr);
        function.blocks[then_end].terminator = Some(Terminator::Jump {
            target: merge,
            args: Vec::new(),
        });
        function.blocks[then_end].terminator_origin =
            Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        self.current_block = else_end;
        let else_value = self.convert(function_id, function, else_value, result_ty, else_)?;
        if owned_result && !else_owned {
            self.retain_weak_branch(function_id, function, &else_value, else_)?;
        }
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
            volatile: false,
            result,
            address: slot,
            origin,
        });
        self.finish_call_args(
            function_id,
            function,
            expr,
            &[],
            failures,
            entry,
            Some(Operand::Value(result)),
            owned_result,
        )
        .flatten()
    }

    fn retain_weak_branch(
        &mut self,
        function_id: usize,
        function: &mut Function,
        value: &Operand,
        expr: &AstExpr,
    ) -> Option<()> {
        let object = self.object_pointer_type(expr.line, expr.col)?;
        let value = self.convert(function_id, function, value.clone(), object, expr)?;
        let retain = self.declare_external_call("tuzo_retain", vec![object], object);
        let origin = self.synthetic_origin(expr.line, expr.col);
        self.emit_call(function_id, function, retain, vec![value], origin);
        Some(())
    }

    fn build_lazy_truth(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<Operand> {
        let mut cleanups = Vec::new();
        let value = if matches!(
            expr.kind,
            AstExprKind::BorrowedCallArgument | AstExprKind::CheckedCallArgument
        ) {
            self.build_borrowing_call_arg(
                function_id,
                function,
                expr,
                names,
                locals,
                &mut cleanups,
                &mut Vec::new(),
            )?
        } else {
            self.build_expr(function_id, function, expr, names, locals)?
        };
        let truth = self.to_bool(function_id, function, value, expr)?;
        self.release_call_args(function, &cleanups);
        Some(truth)
    }

    /// Conditional result type for the supported C operands and Tuzo class pointers.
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
                return Some(if then_kind.is_float() {
                    then_ty
                } else {
                    else_ty
                });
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
            if !self.emit_c {
                if let Some(base) = self.common_instance_class(then_ty, else_ty) {
                    return self.class_pointer_type_id(&base, expr.line, expr.col);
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
        let operand = self.resolve_lvalue_selection(operand, names, locals)?;
        let target = self.build_modifiable(function_id, function, operand, names, locals)?;
        let ty = Self::modifiable_type(&target);
        let kind = self.module.types.get(ty).cloned()?;
        if let Type::Atomic(element) = kind {
            let Modifiable::Plain { address, .. } = target else {
                unreachable!()
            };
            return self.build_atomic_incdec(
                function_id,
                function,
                expr,
                operand,
                address,
                element,
                increment,
                postfix,
            );
        }
        let old = self.read_modifiable(function_id, function, &target, expr, operand)?;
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
            self.build_pointer_offset(
                function_id,
                function,
                expr,
                old.clone(),
                ty,
                one,
                !increment,
            )?
        } else if kind.is_integer() || kind == Type::Bool {
            let old_promoted =
                self.promote_bitfield_operand(function_id, function, old.clone(), operand)?;
            let promoted = self.promote_integer(self.module.operand_type(&old_promoted)?);
            let old_promoted = self.convert(function_id, function, old_promoted, promoted, expr)?;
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
        self.write_modifiable(function_id, function, &target, new.clone(), expr, operand)?;
        if postfix {
            Some(old)
        } else {
            self.modifiable_store_result(function_id, function, &target, new, expr, operand)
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
        let target_expr = self.resolve_lvalue_selection(target_expr, names, locals)?;
        let byref_rhs = if self.is_block_byref_target(target_expr, names, locals) {
            Some(self.build_expr(function_id, function, rhs_expr, names, locals)?)
        } else {
            None
        };
        let target = self.build_modifiable(function_id, function, target_expr, names, locals)?;
        let ty = Self::modifiable_type(&target);
        let kind = self.module.types.get(ty).cloned()?;
        if let Type::Atomic(element) = kind {
            let Modifiable::Plain { address, .. } = target else {
                unreachable!()
            };
            let (spelling, operation) = match op {
                100 => ("+=", Some(IntBinOp::Add)),
                101 => ("-=", Some(IntBinOp::Sub)),
                102 => ("*=", Some(IntBinOp::Mul)),
                103 => ("/=", None),
                104 => ("%=", None),
                105 => ("&=", Some(IntBinOp::And)),
                106 => ("|=", Some(IntBinOp::Or)),
                107 => ("^=", Some(IntBinOp::Xor)),
                108 => ("<<=", None),
                109 => (">>=", None),
                _ => unreachable!(),
            };
            let Some(operation) = operation
                .filter(|_| !matches!(self.module.types.get(element), Some(Type::Pointer(_))))
            else {
                self.error(
                    expr.line,
                    expr.col,
                    format!(
                        "`{spelling}` is outside the TUIR C5c `_Atomic` compound assignment slice"
                    ),
                );
                return None;
            };
            let rhs = self.build_expr(function_id, function, rhs_expr, names, locals)?;
            let rhs = self.promote_bitfield_operand(function_id, function, rhs, rhs_expr)?;
            let rhs_ty = self.module.operand_type(&rhs)?;
            if !self
                .module
                .types
                .get(rhs_ty)
                .is_some_and(|ty| ty.is_integer() || *ty == Type::Bool)
            {
                self.error(
                    rhs_expr.line,
                    rhs_expr.col,
                    "`_Atomic` compound assignment requires an integer right operand",
                );
                return None;
            }
            return self.build_atomic_integer_update(
                function_id,
                function,
                expr,
                target_expr,
                address,
                element,
                operation,
                rhs,
                false,
            );
        }
        let old = self.read_modifiable(function_id, function, &target, expr, target_expr)?;
        let old = self.promote_bitfield_operand(function_id, function, old, target_expr)?;
        let rhs_value = match byref_rhs {
            Some(value) => value,
            None => self.build_expr(function_id, function, rhs_expr, names, locals)?,
        };
        let rhs_value =
            self.promote_bitfield_operand(function_id, function, rhs_value, rhs_expr)?;
        let scope = ConstantScope {
            names,
            locals,
            initializing: None,
        };
        let result = self.compute_compound_value(
            function_id,
            function,
            expr,
            op,
            ty,
            old,
            rhs_value,
            rhs_expr,
            scope,
        )?;
        self.write_modifiable(
            function_id,
            function,
            &target,
            result.clone(),
            expr,
            target_expr,
        )?;
        self.modifiable_store_result(function_id, function, &target, result, expr, target_expr)
    }

    #[allow(clippy::too_many_arguments)]
    fn compute_compound_value(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        op: i32,
        ty: usize,
        old: Operand,
        rhs_value: Operand,
        rhs_expr: &AstExpr,
        scope: ConstantScope<'_>,
    ) -> Option<Operand> {
        let kind = self.module.types.get(ty).cloned()?;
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
            self.build_pointer_offset(function_id, function, expr, old, ty, rhs_value, op == 101)?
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
                let scope = Some(scope);
                if matches!(op, 108 | 109) {
                    let promoted = self.promote_integer(self.module.operand_type(&old)?);
                    if let Some(count) = self.constant_int_in(rhs_expr, scope) {
                        let bits = self
                            .module
                            .types
                            .get(promoted)
                            .and_then(|ty| integer_shape(ty, self.data_model))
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
                    let signed = self
                        .module
                        .types
                        .get(promoted)
                        .and_then(Type::signed_integer);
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
                    if matches!(op, 103 | 104) && self.constant_int_in(rhs_expr, scope) == Some(0) {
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
        Some(result)
    }

    #[allow(clippy::too_many_arguments)]
    fn build_atomic_incdec(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        lvalue: &AstExpr,
        address: Operand,
        element: usize,
        increment: bool,
        postfix: bool,
    ) -> Option<Operand> {
        use tuir::AtomicRmwOp;
        let volatile = self.is_volatile_access(&address, lvalue);
        let op = if increment {
            IntBinOp::Add
        } else {
            IntBinOp::Sub
        };
        match self.module.types.get(element).cloned()? {
            Type::Pointer(pointee) => {
                if !tuir::type_size_align(&self.module, pointee, self.data_model)
                    .is_some_and(|(size, _)| size != 0)
                {
                    self.error(expr.line, expr.col, "`_Atomic` pointer increment and decrement require a complete nonzero-sized pointee");
                    return None;
                }
                let long = self.intern_type(Type::CLong);
                let one = self.emit_int_const(function_id, function, long, "1".into(), expr)?;
                let rmw = if increment {
                    AtomicRmwOp::Add
                } else {
                    AtomicRmwOp::Sub
                };
                let old = self.emit_atomic_rmw(
                    function_id,
                    function,
                    expr,
                    volatile,
                    address,
                    element,
                    rmw,
                    one,
                    tuir::AtomicOrder::SeqCst,
                );
                if postfix {
                    Some(old)
                } else {
                    let step = Operand::I32(if increment { 1 } else { -1 });
                    self.emit_ptr_offset(function_id, function, expr, old, element, step)
                }
            }
            Type::Bool if increment => {
                let new = Operand::Bool(true);
                let old = self.emit_atomic_rmw(
                    function_id,
                    function,
                    expr,
                    volatile,
                    address,
                    element,
                    AtomicRmwOp::Xchg,
                    new.clone(),
                    tuir::AtomicOrder::SeqCst,
                );
                Some(if postfix { old } else { new })
            }
            _ => {
                let int = self.intern_type(Type::CInt);
                let one = self.emit_int_const(function_id, function, int, "1".into(), expr)?;
                self.build_atomic_integer_update(
                    function_id,
                    function,
                    expr,
                    lvalue,
                    address,
                    element,
                    op,
                    one,
                    postfix,
                )
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_atomic_rmw(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        volatile: bool,
        address: Operand,
        element: usize,
        op: tuir::AtomicRmwOp,
        value: Operand,
        order: tuir::AtomicOrder,
    ) -> Operand {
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
        function.blocks[block]
            .instructions
            .push(Instruction::AtomicRmw {
                volatile,
                result,
                op,
                address,
                value,
                origin,
                order,
            });
        Operand::Value(result)
    }

    #[allow(clippy::too_many_arguments)]
    fn build_atomic_integer_update(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        lvalue: &AstExpr,
        address: Operand,
        element: usize,
        op: IntBinOp,
        rhs: Operand,
        postfix: bool,
    ) -> Option<Operand> {
        use tuir::AtomicRmwOp;
        let volatile = self.is_volatile_access(&address, lvalue);
        let is_bool = self.module.types[element] == Type::Bool;
        let rmw = match op {
            IntBinOp::Add => Some(AtomicRmwOp::Add),
            IntBinOp::Sub => Some(AtomicRmwOp::Sub),
            IntBinOp::And => Some(AtomicRmwOp::And),
            IntBinOp::Or => Some(AtomicRmwOp::Or),
            IntBinOp::Xor => Some(AtomicRmwOp::Xor),
            _ => None,
        };
        let rhs_is_bool = self.module.operand_type(&rhs) == Some(element) && is_bool;
        if let Some(rmw) = rmw.filter(|rmw| {
            !is_bool
                || *rmw == AtomicRmwOp::Or
                || (rhs_is_bool && matches!(rmw, AtomicRmwOp::And | AtomicRmwOp::Xor))
        }) {
            // Integer truncation commutes with these operations. Boolean normalization always commutes with OR.
            let rhs = self.convert(function_id, function, rhs, element, expr)?;
            let old = self.emit_atomic_rmw(
                function_id,
                function,
                expr,
                volatile,
                address,
                element,
                rmw,
                rhs.clone(),
                tuir::AtomicOrder::SeqCst,
            );
            return if postfix {
                Some(old)
            } else {
                self.atomic_integer_candidate(function_id, function, expr, element, op, old, rhs)
            };
        }

        let storage =
            self.module
                .operand_type(&address)
                .and_then(|ty| match self.module.types[ty] {
                    Type::Pointer(storage) => Some(storage),
                    _ => None,
                })?;
        let expected = self.emit_alloca(function_id, function, element, expr)?;
        let initial = self.emit_lvalue_load(
            function_id,
            function,
            address.clone(),
            storage,
            expr,
            lvalue,
        )?;
        self.emit_store(function_id, function, expected.clone(), initial, expr);
        let retry = function.blocks.len();
        let done = retry + 1;
        function
            .blocks
            .push(self.new_block("atomic.retry", expr.line, expr.col));
        function
            .blocks
            .push(self.new_block("atomic.done", expr.line, expr.col));
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        function.blocks[self.current_block].terminator = Some(Terminator::Jump {
            target: retry,
            args: Vec::new(),
        });
        function.blocks[self.current_block].terminator_origin = origin.clone();
        self.current_block = retry;
        // A failed compare-exchange leaves its observation in the expected slot.
        let old = self.emit_load(function_id, function, expected.clone(), element, expr)?;
        let desired = self.atomic_integer_candidate(
            function_id,
            function,
            expr,
            element,
            op,
            old.clone(),
            rhs,
        )?;
        let bool_ty = self.intern_type(Type::Bool);
        let success = self.module.add_value(Value {
            ty: bool_ty,
            kind: ValueKind::Instruction {
                function: function_id,
                block: retry,
                index: function.blocks[retry].instructions.len(),
            },
            origin: origin.clone(),
        });
        function.blocks[retry]
            .instructions
            .push(Instruction::AtomicCmpXchg {
                volatile,
                result: success,
                weak: false,
                success_order: tuir::AtomicOrder::SeqCst,
                failure_order: tuir::AtomicOrder::SeqCst,
                address,
                expected,
                desired: desired.clone(),
                origin: origin.clone(),
            });
        function.blocks[retry].terminator = Some(Terminator::Branch {
            condition: Operand::Value(success),
            then_block: done,
            then_args: Vec::new(),
            else_block: retry,
            else_args: Vec::new(),
        });
        function.blocks[retry].terminator_origin = origin;
        self.current_block = done;
        Some(if postfix { old } else { desired })
    }

    #[allow(clippy::too_many_arguments)]
    fn atomic_integer_candidate(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        element: usize,
        op: IntBinOp,
        lhs: Operand,
        rhs: Operand,
    ) -> Option<Operand> {
        let (common, lhs, rhs) =
            self.prepare_integer_operands(function_id, function, lhs, rhs, expr)?;
        // Failed speculative candidates must not introduce signed-overflow poison.
        let arithmetic_ty = match self.module.types[common] {
            Type::I32 | Type::CInt => self.intern_type(Type::CUInt),
            Type::CLong => self.intern_type(Type::CULong),
            Type::CLongLong => self.intern_type(Type::CULongLong),
            _ => common,
        };
        let lhs = self.convert(function_id, function, lhs, arithmetic_ty, expr)?;
        let rhs = self.convert(function_id, function, rhs, arithmetic_ty, expr)?;
        let result = self.emit_int_bin(function_id, function, op, lhs, rhs, arithmetic_ty, expr)?;
        self.convert(function_id, function, result, element, expr)
    }

    fn modifiable_type(target: &Modifiable) -> usize {
        match target {
            Modifiable::Plain { ty, .. } | Modifiable::Bitfield { ty, .. } => *ty,
        }
    }

    fn check_constexpr_write(
        &mut self,
        target: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<()> {
        let mut object = target;
        loop {
            match &without_parens(object).data {
                AstExprData::VarRef { name, .. } => {
                    let immutable = match locals.get(name) {
                        Some((Operand::Value(id), _)) => {
                            self.local_constants.contains_key(id)
                                || self.local_constexpr_aggregates.contains_key(id)
                        }
                        Some(_) => false,
                        None => {
                            !names.contains_key(name) && self.is_evaluated_constexpr_global(name)
                        }
                    };
                    if immutable {
                        self.error(
                            target.line,
                            target.col,
                            "cannot modify a constexpr object or subobject",
                        );
                        return None;
                    }
                    return Some(());
                }
                AstExprData::PropRef {
                    obj,
                    is_arrow: false,
                    ..
                } => object = obj,
                AstExprData::Subscript { object: base, .. }
                    if self
                        .constant_operand_type(
                            base,
                            ConstantScope {
                                names,
                                locals,
                                initializing: None,
                            },
                        )
                        .is_some_and(|ty| matches!(self.module.types[ty], Type::Array { .. })) =>
                {
                    object = base
                }
                _ => return Some(()),
            }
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
        self.check_constexpr_write(expr, names, locals)?;
        if self
            .block_byref_target_kind(expr, names, locals)
            .is_some_and(|(managed, _)| managed)
        {
            self.error(expr.line, expr.col, "arithmetic modification of a managed `__block` variable is outside the TUIR ARC slice");
            return None;
        }
        let target = match &expr.data {
            AstExprData::VarRef { name, .. } => {
                if let Some((address, ty)) = locals.get(name) {
                    Modifiable::Plain {
                        address: self.local_storage_address(
                            function_id,
                            function,
                            expr,
                            address,
                            *ty,
                        )?,
                        ty: self
                            .variable_array_object(expr, locals)
                            .map_or(*ty, |array| array.ty),
                    }
                } else if self.is_block_free_name(names, locals, name) {
                    let (address, ty) =
                        self.build_lvalue(function_id, function, expr, names, locals)?;
                    Modifiable::Plain { address, ty }
                } else if !names.contains_key(name) && self.globals.contains_key(name) {
                    let (address, ty) = self.global_lvalue(function_id, function, expr, name)?;
                    Modifiable::Plain { address, ty }
                } else if let Some(global) = self.header_globals.get(name).cloned() {
                    let (address, ty) =
                        self.header_global_address(function_id, function, expr, name, &global)?;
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
                    self.error(expr.line, expr.col, cst::i18n::tuir_unknown_local(name));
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
                        "Tuzo property access is outside the TUIR slice",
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
                    function_id,
                    function,
                    expr,
                    ivar,
                    cls,
                    obj,
                    names,
                    locals,
                )?;
                Modifiable::Plain { address, ty }
            }
            AstExprData::Unary { op: 3, .. } => {
                let (address, ty) =
                    self.build_lvalue(function_id, function, expr, names, locals)?;
                Modifiable::Plain { address, ty }
            }
            AstExprData::Subscript { object, key } => {
                let (address, ty) = self.build_subscript_address(
                    function_id,
                    function,
                    expr,
                    object,
                    key,
                    names,
                    locals,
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
        if let Modifiable::Plain { address, .. } = &target {
            let ownership = if self.is_weak_ivar_address(function, address) {
                Some("weak")
            } else if self.is_strong_ivar_address(function, address) {
                Some("strong")
            } else {
                None
            };
            if let Some(ownership) = ownership {
                self.error(
                    expr.line,
                    expr.col,
                    format!(
                        "compound assignment and increment are not supported on {ownership} ivars"
                    ),
                );
                return None;
            }
        }
        if self.variable_rows.contains_key(&ty)
            || matches!(self.module.types.get(ty), Some(Type::Array { .. }))
        {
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
        lvalue: &AstExpr,
    ) -> Option<Operand> {
        match target {
            Modifiable::Plain { address, ty } => {
                self.emit_lvalue_load(function_id, function, address.clone(), *ty, expr, lvalue)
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

    fn modifiable_store_result(
        &mut self,
        function_id: usize,
        function: &mut Function,
        target: &Modifiable,
        value: Operand,
        expr: &AstExpr,
        lvalue: &AstExpr,
    ) -> Option<Operand> {
        match target {
            Modifiable::Bitfield {
                address,
                ty,
                bit_width,
                signed,
                ..
            } if self.volatile_bitfield_storage(address).is_some() => self.volatile_bitfield_value(
                function_id,
                function,
                expr,
                value,
                *ty,
                *bit_width,
                *signed,
            ),
            Modifiable::Bitfield { .. } => {
                self.read_modifiable(function_id, function, target, expr, lvalue)
            }
            Modifiable::Plain { .. } => Some(value),
        }
    }

    fn write_modifiable(
        &mut self,
        function_id: usize,
        function: &mut Function,
        target: &Modifiable,
        value: Operand,
        expr: &AstExpr,
        lvalue: &AstExpr,
    ) -> Option<()> {
        match target {
            Modifiable::Plain { address, .. } => {
                self.emit_lvalue_store(function, address.clone(), value, expr, Some(lvalue));
                Some(())
            }
            Modifiable::Bitfield {
                address,
                ty,
                bit_offset,
                bit_width,
                ..
            } => self.emit_bitfield_store(
                function_id,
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
        function.blocks[block]
            .instructions
            .push(Instruction::Alloca {
                result,
                element,
                align: None,
                origin,
            });
        Some(Operand::Value(result))
    }

    fn va_operation(&self, name: &str) -> Option<&'static str> {
        // Clang CodeGen/CGBuiltin.cpp, EmitBuiltinExpr: both start builtins share va_start lowering.
        match name {
            "va_start" | "__builtin_va_start" => Some("va_start"),
            "__builtin_c23_va_start" if self.c23 => Some("va_start"),
            "va_arg" | "__builtin_va_arg" => Some("va_arg"),
            "va_copy" | "__builtin_va_copy" => Some("va_copy"),
            "va_end" | "__builtin_va_end" => Some("va_end"),
            _ => None,
        }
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
        // Clang Sema/SemaChecking.cpp, BuiltinVAStart: the legacy builtin always takes two arguments.
        let one_arg_start = self.c23
            && matches!(&expr.data,
            AstExprData::FuncCall { name, .. } if name != "__builtin_va_start");
        let (valid_count, expected) = match name {
            "va_start" if one_arg_start => (matches!(args.len(), 1 | 2), "1 or 2"),
            "va_start" | "va_copy" | "va_arg" => (args.len() == 2, "2"),
            "va_end" => (args.len() == 1, "1"),
            _ => unreachable!(),
        };
        if !valid_count {
            self.error(
                expr.line,
                expr.col,
                format!("{name} expects {expected} arguments"),
            );
            return None;
        }
        let list_address = |builder: &mut Self, arg: &AstExpr, function: &mut Function| {
            let (address, ty) = builder.build_lvalue(function_id, function, arg, names, locals)?;
            if builder.module.types.get(ty) != Some(&Type::VaList) {
                builder.error(
                    arg.line,
                    arg.col,
                    "va_* requires an argument with va_list type",
                );
                return None;
            }
            let Operand::Value(value) = address else {
                builder.error(
                    arg.line,
                    arg.col,
                    "va_* requires addressable va_list storage",
                );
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
                    self.error(
                        expr.line,
                        expr.col,
                        "va_start requires a variadic function definition",
                    );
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
                Instruction::VaCopy {
                    dst: list,
                    src,
                    origin,
                }
            }
            "va_arg" => {
                let AstExprData::TypeLiteral(requested) = &args[1].data else {
                    self.error(
                        args[1].line,
                        args[1].col,
                        "va_arg second argument must be a type name",
                    );
                    return None;
                };
                let ty = self.type_id(Some(requested), args[1].line, args[1].col)?;
                if !self.module.types.get(ty).is_some_and(|ty| {
                    ty.is_integer()
                        || ty.is_float()
                        || matches!(
                            ty,
                            Type::Nullptr
                                | Type::Pointer(_)
                                | Type::Function(_)
                                | Type::Struct { .. }
                                | Type::Complex(_)
                        )
                }) {
                    self.error(
                        args[1].line,
                        args[1].col,
                        "va_arg type must be a scalar, pointer, or aggregate type",
                    );
                    return None;
                }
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
                    .push(Instruction::VaArg {
                        result,
                        list,
                        origin,
                    });
                return Some(Some(Operand::Value(result)));
            }
            _ => unreachable!(),
        };
        function.blocks[block].instructions.push(instruction);
        Some(None)
    }

    #[allow(clippy::too_many_arguments)]
    fn build_checked_int_call(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        op: IntBinOp,
        args: &[AstExpr],
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
        discard: bool,
    ) -> Option<Option<Operand>> {
        let [lhs, rhs, destination] = args else {
            self.error(
                expr.line,
                expr.col,
                "checked arithmetic requires exactly three arguments",
            );
            return None;
        };
        let lhs = self.build_expr(function_id, function, lhs, names, locals)?;
        let rhs = self.build_expr(function_id, function, rhs, names, locals)?;
        if ![&lhs, &rhs].into_iter().all(|operand| {
            self.module.operand_type(operand).is_some_and(|id| {
                self.module.types[id].is_integer() || self.module.types[id] == Type::Bool
            })
        }) {
            self.error(
                expr.line,
                expr.col,
                "checked arithmetic operands must be integers",
            );
            return None;
        }
        let address = self.build_expr(function_id, function, destination, names, locals)?;
        let destination = without_parens(destination);
        let target = match &destination.data {
            AstExprData::Cast { target_type, .. } => Some(target_type),
            _ => destination.expr_type.as_deref(),
        };
        let pointee_const = target
            .and_then(|ty| self.typedef_chain(ty).last())
            .and_then(|ty| ty.subtype.as_deref())
            .is_some_and(|ty| self.typedef_chain(ty).any(|ty| ty.is_const));
        // Clang SemaChecking.cpp, BuiltinOverflow: direct builtins also accept a writable bool.
        if pointee_const || !self.module.operand_type(&address).is_some_and(|id| {
            matches!(self.module.types[id], Type::Pointer(element)
                if self.module.types[element].is_integer() || self.module.types[element] == Type::Bool)
        }) {
            self.error(destination.line, destination.col, "checked arithmetic requires a pointer to a non-const integer");
            return None;
        }
        let volatile = self.pointee_is_volatile(destination) || self.is_volatile_storage(&address);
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
        function.blocks[block]
            .instructions
            .push(Instruction::CheckedInt {
                result,
                op,
                address,
                lhs,
                rhs,
                volatile,
                origin,
            });
        Some((!discard).then_some(Operand::Value(result)))
    }

    fn build_gnu_atomic_call(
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
        use tuir::AtomicOrder::{AcqRel, Acquire, Relaxed, Release, SeqCst};
        let load = name == "__atomic_load_n";
        let store = name == "__atomic_store_n";
        let count = if load { 2 } else { 3 };
        if args.len() != count || (store && !discard) {
            self.error(
                expr.line,
                expr.col,
                format!("invalid arguments or result use for `{name}`"),
            );
            return None;
        }
        // Clang CGAtomic.cpp EmitAtomicExpr maps GNU order constants to LLVM orderings.
        let order_expr = &args[count - 1];
        let order = match self.atomic_order_constant(order_expr, names, locals) {
            Some(0) => Relaxed,
            Some(1 | 2) if !store => Acquire,
            Some(3) if !load => Release,
            Some(4) if !load && !store => AcqRel,
            Some(5) => SeqCst,
            _ => {
                self.error(
                    order_expr.line,
                    order_expr.col,
                    format!("`{name}` requires a supported constant memory order"),
                );
                return None;
            }
        };
        let address = self.build_expr(function_id, function, &args[0], names, locals)?;
        let Some(Type::Pointer(element)) = self
            .module
            .operand_type(&address)
            .map(|ty| self.module.types[ty].clone())
        else {
            self.error(
                expr.line,
                expr.col,
                format!("`{name}` requires a scalar object pointer"),
            );
            return None;
        };
        if !self.module.atomic_element_supported(element) {
            self.error(
                expr.line,
                expr.col,
                format!("`{name}` requires a supported integer or pointer object"),
            );
            return None;
        }
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let value = if load {
            None
        } else {
            let value = self.build_expr(function_id, function, &args[1], names, locals)?;
            Some(self.convert(function_id, function, value, element, &args[1])?)
        };
        let block = self.current_block;
        let volatile = !self.emit_c && self.pointee_is_volatile(&args[0]);
        if store {
            function.blocks[block]
                .instructions
                .push(Instruction::AtomicStore {
                    volatile,
                    address,
                    value: value.unwrap(),
                    order,
                    origin,
                });
            return Some(None);
        }
        let result = self.module.add_value(Value {
            ty: element,
            kind: ValueKind::Instruction {
                function: function_id,
                block,
                index: function.blocks[block].instructions.len(),
            },
            origin: origin.clone(),
        });
        let instruction = match value {
            Some(value) => Instruction::AtomicRmw {
                volatile,
                result,
                op: tuir::AtomicRmwOp::Xchg,
                address,
                value,
                order,
                origin,
            },
            None => Instruction::AtomicLoad {
                volatile,
                result,
                address,
                order,
                origin,
            },
        };
        function.blocks[block].instructions.push(instruction);
        Some(Some(Operand::Value(result)))
    }

    fn build_atomic_fence_call(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        operation: &str,
        args: &[AstExpr],
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
        discard: bool,
    ) -> Option<Option<Operand>> {
        let name = format!("__c11_atomic_{operation}");
        if args.len() != 1 {
            self.error(expr.line, expr.col, format!("`{name}` expects 1 argument"));
            return None;
        }
        if !discard {
            self.error(
                expr.line,
                expr.col,
                format!("void builtin `{name}` cannot be used as a TUIR value"),
            );
            return None;
        }
        use tuir::{AtomicFenceScope as Scope, AtomicOrder as Order};
        let scope = if operation == "signal_fence" {
            Scope::SingleThread
        } else {
            Scope::System
        };
        let arg = &args[0];
        let cases = vec![
            (1, Order::Acquire),
            (2, Order::Acquire),
            (3, Order::Release),
            (4, Order::AcqRel),
            (5, Order::SeqCst),
        ];
        if let Some(value) = self.atomic_order_constant(arg, names, locals) {
            let order = match value {
                0 => Order::Relaxed,
                1 | 2 => Order::Acquire,
                3 => Order::Release,
                4 => Order::AcqRel,
                5 => Order::SeqCst,
                _ => {
                    self.error(
                        arg.line,
                        arg.col,
                        format!("`{name}` has an invalid fence order"),
                    );
                    return None;
                }
            };
            if order != Order::Relaxed {
                function.blocks[self.current_block].instructions.push(
                    tuir::Instruction::AtomicFence {
                        order,
                        scope,
                        origin: Some(self.node_origin(
                            expr.line,
                            expr.col,
                            expr.end_line,
                            expr.end_col,
                        )),
                    },
                );
            }
            return Some(None);
        }
        let value = self.build_expr(function_id, function, arg, names, locals)?;
        if !self
            .module
            .operand_type(&value)
            .is_some_and(|ty| self.module.types[ty].is_integer())
        {
            self.error(
                arg.line,
                arg.col,
                format!("`{name}` requires an integer fence order"),
            );
            return None;
        }
        let ty = self.intern_type(Type::CInt);
        let value = self.convert(function_id, function, value, ty, arg)?;
        let dynamic = vec![(0, value, cases)];
        let done = function.blocks.len();
        function
            .blocks
            .push(self.new_block("atomic.fence.done", expr.line, expr.col));
        let mut emit = |builder: &mut Self, function: &mut Function, orders: [Order; 2]| {
            if orders[0] != Order::Relaxed {
                function.blocks[builder.current_block].instructions.push(
                    tuir::Instruction::AtomicFence {
                        order: orders[0],
                        scope,
                        origin: Some(builder.node_origin(
                            expr.line,
                            expr.col,
                            expr.end_line,
                            expr.end_col,
                        )),
                    },
                );
            }
        };
        self.emit_atomic_order_dispatch(
            function_id,
            function,
            expr,
            &dynamic,
            [Order::SeqCst; 2],
            done,
            &mut emit,
        )?;
        self.current_block = done;
        Some(None)
    }

    fn supports_atomic_lock_free_query(&self) -> bool {
        !self.emit_c && cfg!(all(target_os = "macos", target_arch = "aarch64"))
    }

    fn build_atomic_lock_free_call(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        args: &[AstExpr],
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<Operand> {
        let [size] = args else {
            self.error(
                expr.line,
                expr.col,
                "`__c11_atomic_is_lock_free` expects 1 argument",
            );
            return None;
        };
        let scope = ConstantScope {
            names,
            locals,
            initializing: None,
        };
        if self
            .atomic_size_is_always_lock_free(size, Some(scope))
            .is_some()
        {
            return Some(Operand::Bool(true));
        }
        let value = self.build_expr(function_id, function, size, names, locals)?;
        let ty = &self.module.types[self.module.operand_type(&value)?];
        if !ty.is_integer() && !ty.is_float() && *ty != Type::Bool {
            self.error(
                size.line,
                size.col,
                "`__c11_atomic_is_lock_free` requires an arithmetic size argument",
            );
            return None;
        }
        if self.freestanding {
            self.error(
                expr.line,
                expr.col,
                "`__c11_atomic_is_lock_free` requires the hosted runtime for this size",
            );
            return None;
        }
        let size_ty = self.intern_type(Type::CULong);
        let size = self.convert(function_id, function, value, size_ty, size)?;
        let pointer_ty = self.pointer_type(0);
        // clang/lib/CodeGen/CGBuiltin.cpp, EmitBuiltinExpr: null requests the naturally aligned case.
        let address = self.emit_null_pointer(function_id, function, pointer_ty, expr)?;
        let result_ty = self.bool_type_id();
        let callee = self.declare_external_call(
            "__atomic_is_lock_free",
            vec![size_ty, pointer_ty],
            result_ty,
        );
        let origin = self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col);
        self.emit_call(function_id, function, callee, vec![size, address], origin)
    }

    fn build_atomic_call(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        operation: &str,
        args: &[AstExpr],
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
        discard: bool,
    ) -> Option<Option<Operand>> {
        if matches!(operation, "thread_fence" | "signal_fence") {
            return self.build_atomic_fence_call(
                function_id,
                function,
                expr,
                operation,
                args,
                names,
                locals,
                discard,
            );
        }
        if operation == "is_lock_free" && self.supports_atomic_lock_free_query() {
            let result =
                self.build_atomic_lock_free_call(function_id, function, expr, args, names, locals)?;
            return Some((!discard).then_some(result));
        }
        use tuir::AtomicRmwOp::{Add, And, Or, Sub, Xchg, Xor};
        let name = format!("__c11_atomic_{operation}");
        let (count, orders, rmw) = match operation {
            "init" => (2, 0, None),
            "load" => (2, 1, None),
            "store" => (3, 1, None),
            "exchange" => (3, 1, Some(Xchg)),
            "fetch_add" => (3, 1, Some(Add)),
            "fetch_sub" => (3, 1, Some(Sub)),
            "fetch_and" => (3, 1, Some(And)),
            "fetch_or" => (3, 1, Some(Or)),
            "fetch_xor" => (3, 1, Some(Xor)),
            "compare_exchange_strong" | "compare_exchange_weak" => (5, 2, None),
            _ => {
                self.error(
                    expr.line,
                    expr.col,
                    format!("`{name}` is outside the TUIR C5c atomic subset"),
                );
                return None;
            }
        };
        if args.len() != count {
            self.error(
                expr.line,
                expr.col,
                format!("`{name}` expects {count} arguments"),
            );
            return None;
        }
        let void = matches!(operation, "init" | "store");
        if void && !discard {
            self.error(
                expr.line,
                expr.col,
                format!("void builtin `{name}` cannot be used as a TUIR value"),
            );
            return None;
        }
        let mut addr_expr = &args[0];
        while let AstExprData::Paren(inner) = &addr_expr.data {
            addr_expr = inner;
        }
        let AstExprData::Unary { op: 4, operand, .. } = &addr_expr.data else {
            self.error(
                addr_expr.line,
                addr_expr.col,
                format!("`{name}` requires the address of a supported `_Atomic` object"),
            );
            return None;
        };
        let (address, storage) =
            self.build_lvalue(function_id, function, operand, names, locals)?;
        if self.reject_managed_ivar_address(operand, function, &address) {
            return None;
        }
        let Some(element) = self.module.atomic_element(storage) else {
            self.error(
                addr_expr.line,
                addr_expr.col,
                format!("`{name}` requires the address of a supported `_Atomic` object"),
            );
            return None;
        };
        let volatile = self.is_volatile_access(&address, operand);
        let expected = if orders == 2 {
            let arg = &args[1];
            let expected = self.build_expr(function_id, function, arg, names, locals)?;
            let pointer = self.pointer_type(element);
            let mut source = arg.expr_type.as_deref();
            let mut seen = HashSet::new();
            while let Some(ty) =
                source.filter(|ty| ty.prim == TypePrim::Named && !ty.is_pointer && !ty.is_struct)
            {
                let Some(name) = ty.name.as_deref().filter(|name| seen.insert(*name)) else {
                    break;
                };
                source = self.typedefs.get(name);
            }
            let mut qualified = source.and_then(|ty| ty.subtype.as_deref());
            seen.clear();
            let mut incompatible_qualifier = false;
            while let Some(ty) = qualified {
                if ty.is_const || ty.is_volatile {
                    incompatible_qualifier = true;
                    break;
                }
                qualified = ty
                    .name
                    .as_deref()
                    .filter(|name| {
                        ty.prim == TypePrim::Named
                            && !ty.is_pointer
                            && !ty.is_struct
                            && seen.insert(*name)
                    })
                    .and_then(|name| self.typedefs.get(name));
            }
            if incompatible_qualifier || self.module.operand_type(&expected) != Some(pointer) {
                self.error(arg.line, arg.col, format!("`{name}` expected argument must point to a writable object of the atomic element type"));
                return None;
            }
            Some(expected)
        } else {
            None
        };
        let value = if operation == "load" {
            None
        } else {
            Some({
                let arg = &args[if expected.is_some() { 2 } else { 1 }];
                let mut target = element;
                if let Some(op) = rmw.filter(|op| *op != Xchg) {
                    match self.module.types[element] {
                        Type::Pointer(pointee) if matches!(op, Add | Sub) => {
                            if !tuir::type_size_align(
                                &self.module,
                                pointee,
                                self.data_model,
                            )
                            .is_some_and(|(size, _)| size != 0)
                            {
                                self.error(
                                    expr.line,
                                    expr.col,
                                    format!("`{name}` requires a complete nonzero-sized pointee"),
                                );
                                return None;
                            }
                            target = self.intern_type(Type::CLong);
                        }
                        Type::Pointer(_) | Type::Bool
                            if matches!(op, Add | Sub)
                                || matches!(self.module.types[element], Type::Pointer(_)) =>
                        {
                            self.error(
                                expr.line,
                                expr.col,
                                format!("`{name}` does not support this `_Atomic` element type"),
                            );
                            return None;
                        }
                        _ => {}
                    }
                }
                let value = self.build_expr(function_id, function, arg, names, locals)?;
                if target != element
                    && !self
                        .module
                        .operand_type(&value)
                        .is_some_and(|ty| self.module.types[ty].is_integer())
                {
                    self.error(
                        arg.line,
                        arg.col,
                        format!("`{name}` pointer step must be an integer"),
                    );
                    return None;
                }
                self.convert(function_id, function, value, target, arg)?
            })
        };
        use tuir::AtomicOrder::{AcqRel, Acquire, Relaxed, Release, SeqCst};
        let mut decoded = [SeqCst; 2];
        let mut dynamic = Vec::new();
        for (index, arg) in args[count - orders..].iter().enumerate() {
            let role = if orders == 1 {
                "memory"
            } else if index == 0 {
                "success"
            } else {
                "failure"
            };
            // Clang SemaChecking.cpp, isValidOrderingForOp / AtomicOpsOverloaded, and CGAtomic.cpp, EmitAtomicExpr: consume shares the acquire arm.
            let mut cases = vec![(5, SeqCst)];
            if operation != "store" {
                cases.extend([(1, Acquire), (2, Acquire)]);
            }
            if index == 0 && operation != "load" {
                cases.push((3, Release));
                if operation != "store" {
                    cases.push((4, AcqRel));
                }
            }
            if let Some(value) = self.atomic_order_constant(arg, names, locals) {
                decoded[index] = if value == 0 {
                    Relaxed
                } else if let Some((_, order)) = cases.iter().find(|(code, _)| *code == value) {
                    *order
                } else {
                    self.error(
                        arg.line,
                        arg.col,
                        format!("`{name}` has an invalid {role} order"),
                    );
                    return None;
                };
            } else {
                let value = self.build_expr(function_id, function, arg, names, locals)?;
                if !self
                    .module
                    .operand_type(&value)
                    .is_some_and(|ty| self.module.types[ty].is_integer())
                {
                    self.error(
                        arg.line,
                        arg.col,
                        format!("`{name}` requires an integer {role} order"),
                    );
                    return None;
                }
                let ty = self.intern_type(Type::CInt);
                let value = self.convert(function_id, function, value, ty, arg)?;
                dynamic.push((index, value, cases));
            }
        }
        let ret = if void {
            None
        } else if expected.is_some() {
            Some(self.bool_type_id())
        } else {
            Some(element)
        };
        let emit = |builder: &mut Self,
                    function: &mut Function,
                    [order, failure_order]: [tuir::AtomicOrder; 2]| {
            if let Some(value) = value.clone() {
                builder.emit_sdk_atomic_write(
                    function_id,
                    function,
                    expr,
                    operation,
                    volatile,
                    address.clone(),
                    element,
                    rmw,
                    expected.clone(),
                    value,
                    order,
                    failure_order,
                )
            } else {
                builder.emit_ordered_lvalue_load(
                    function_id,
                    function,
                    address.clone(),
                    storage,
                    expr,
                    operand,
                    order,
                )
            }
        };
        if dynamic.is_empty() {
            return Some(emit(self, function, decoded));
        }
        let slot = if let Some(ty) = ret {
            Some((self.emit_alloca(function_id, function, ty, expr)?, ty))
        } else {
            None
        };
        let done = function.blocks.len();
        function
            .blocks
            .push(self.new_block("atomic.order.done", expr.line, expr.col));
        let mut emit_case = |builder: &mut Self, function: &mut Function, orders| {
            if let Some(value) = emit(builder, function, orders) {
                let (address, _) = slot
                    .as_ref()
                    .expect("value-producing atomic has a result slot");
                builder.emit_store(function_id, function, address.clone(), value, expr);
            }
        };
        self.emit_atomic_order_dispatch(
            function_id,
            function,
            expr,
            &dynamic,
            decoded,
            done,
            &mut emit_case,
        )?;
        self.current_block = done;
        if let Some((address, ty)) = slot {
            self.emit_load(function_id, function, address, ty, expr)
                .map(Some)
        } else {
            Some(None)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_atomic_order_dispatch(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        dynamic: &[(usize, Operand, Vec<(i64, tuir::AtomicOrder)>)],
        mut orders: [tuir::AtomicOrder; 2],
        done: usize,
        emit: &mut impl FnMut(&mut Self, &mut Function, [tuir::AtomicOrder; 2]),
    ) -> Option<()> {
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let Some(((index, value, cases), rest)) = dynamic.split_first() else {
            emit(self, function, orders);
            function.blocks[self.current_block].terminator = Some(Terminator::Jump {
                target: done,
                args: Vec::new(),
            });
            function.blocks[self.current_block].terminator_origin = origin;
            return Some(());
        };
        let ty = self.intern_type(Type::CInt);
        let mut last_arm = None;
        for &(code, order) in cases {
            let condition = self.emit_int_cmp(
                function_id,
                function,
                IntCmpOp::Eq,
                value.clone(),
                Operand::I32(code as i32),
                ty,
                expr,
            )?;
            let (arm, fresh) = match last_arm {
                Some((previous, arm)) if previous == order => (arm, false),
                _ => {
                    let arm = function.blocks.len();
                    function
                        .blocks
                        .push(self.new_block("atomic.order.case", expr.line, expr.col));
                    (arm, true)
                }
            };
            let next = function.blocks.len();
            function
                .blocks
                .push(self.new_block("atomic.order.next", expr.line, expr.col));
            function.blocks[self.current_block].terminator = Some(Terminator::Branch {
                condition,
                then_block: arm,
                then_args: Vec::new(),
                else_block: next,
                else_args: Vec::new(),
            });
            function.blocks[self.current_block].terminator_origin = origin.clone();
            if fresh {
                self.current_block = arm;
                orders[*index] = order;
                self.emit_atomic_order_dispatch(
                    function_id,
                    function,
                    expr,
                    rest,
                    orders,
                    done,
                    emit,
                )?;
            }
            last_arm = Some((order, arm));
            self.current_block = next;
        }
        // Clang CGAtomic.cpp, EmitAtomicExpr / emitAtomicCmpXchgFailureSet: the default runtime arm is relaxed.
        orders[*index] = tuir::AtomicOrder::Relaxed;
        self.emit_atomic_order_dispatch(function_id, function, expr, rest, orders, done, emit)
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_sdk_atomic_write(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        operation: &str,
        volatile: bool,
        address: Operand,
        element: usize,
        rmw: Option<tuir::AtomicRmwOp>,
        expected: Option<Operand>,
        value: Operand,
        order: tuir::AtomicOrder,
        failure_order: tuir::AtomicOrder,
    ) -> Option<Operand> {
        if let Some(op) = rmw {
            return Some(self.emit_atomic_rmw(
                function_id,
                function,
                expr,
                volatile,
                address,
                element,
                op,
                value,
                order,
            ));
        }
        let block = self.current_block;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        let (instruction, result) = if let Some(expected) = expected {
            let ty = self.intern_type(Type::Bool);
            let result = self.module.add_value(Value {
                ty,
                kind: ValueKind::Instruction {
                    function: function_id,
                    block,
                    index: function.blocks[block].instructions.len(),
                },
                origin: origin.clone(),
            });
            (
                Instruction::AtomicCmpXchg {
                    volatile,
                    result,
                    weak: operation == "compare_exchange_weak",
                    success_order: order,
                    failure_order,
                    address,
                    expected,
                    desired: value,
                    origin,
                },
                Some(Operand::Value(result)),
            )
        } else if operation == "init" {
            (
                Instruction::AtomicInit {
                    volatile,
                    address,
                    value,
                    origin,
                },
                None,
            )
        } else {
            (
                Instruction::AtomicStore {
                    volatile,
                    address,
                    value,
                    origin,
                    order,
                },
                None,
            )
        };
        function.blocks[block].instructions.push(instruction);
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn intern_cfstring(&mut self, expr: &AstExpr, args: &[AstExpr]) -> Option<(usize, usize)> {
        let [arg] = args else {
            self.error(
                expr.line,
                expr.col,
                "CFSTR requires exactly one string literal",
            );
            return None;
        };
        let mut literal = arg;
        while let AstExprData::Paren(inner) = &literal.data {
            literal = inner;
        }
        let AstExprData::String(value) = &literal.data else {
            self.error(expr.line, expr.col, "CFSTR requires a string literal; use CFStringCreateWithCString for runtime strings");
            return None;
        };
        let Ok(text) = String::from_utf8(ast::decode_string_bytes(value)) else {
            self.error(
                expr.line,
                expr.col,
                "CFSTR string literal must contain valid UTF-8",
            );
            return None;
        };
        let ty = self.opaque_type("__CFString");
        let pointer = self.pointer_type(ty);
        let global = if let Some(id) = self.module.globals.iter().position(|g| {
            matches!(&g.data, GlobalData::CfString { ty: existing_ty, text: existing } if *existing_ty == ty && *existing == text)
        }) {
            id
        } else {
            let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
            let id = self.module.globals.len();
            self.module.globals.push(Global { data: GlobalData::CfString { ty, text }, origin });
            id
        };
        Some((global, pointer))
    }

    /// Compile-time scan of a literal `NPPrintf`/`NPPrintln` format. Rewrites
    /// the conversions this feature owns (`%?` from the argument's static
    /// type, `%@` to the object description, `%b`/`%B` to a `tuzo_np_bin()`
    /// string) and keeps every other conversion byte-for-byte. Dynamic width
    /// and precision star arguments keep their source order. Returns
    /// `Some(None)` when nothing needed rewriting (the ordinary call path
    /// already passes every argument), and `None` after reporting a format
    /// that cannot be safely lowered.
    fn lower_auto_output_format(
        &mut self,
        text: &str,
        args: &[AstExpr],
        call: &AstExpr,
        force_bytes: bool,
    ) -> Option<Option<NpIoPlan>> {
        let bytes = ast::decode_string_bytes(text);
        let has_npstring = self
            .objects
            .as_ref()
            .is_some_and(|model| model.has_class("NPString"));
        let mut format = Vec::with_capacity(bytes.len() + 8);
        let mut steps: Vec<NpIoArg> = Vec::new();
        let mut changed = false;
        let mut positional = false;
        let mut arg_index = 1usize;
        let mut slots = 0usize;
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] != b'%' {
                format.push(bytes[i]);
                i += 1;
                continue;
            }
            let start = i;
            let mut j = i + 1;
            let Some(&first) = bytes.get(j) else {
                return self.np_io_format_boundary(call, "ends with `%`");
            };
            if first == b'%' {
                format.extend_from_slice(b"%%");
                i = j + 1;
                continue;
            }
            while matches!(
                bytes.get(j).copied(),
                Some(b'-' | b'+' | b' ' | b'#' | b'\'' | b'0')
            ) {
                j += 1;
            }
            let flags = &bytes[start + 1..j];
            let mut stars = 0usize;
            let mut width_literal = 0i32;
            let mut width_dynamic = false;
            if bytes.get(j).is_some_and(u8::is_ascii_digit) {
                let mut value = 0i32;
                while let Some(digit) = bytes.get(j).filter(|byte| byte.is_ascii_digit()) {
                    value = value
                        .saturating_mul(10)
                        .saturating_add((digit - b'0') as i32);
                    j += 1;
                }
                width_literal = value;
                if bytes.get(j) == Some(&b'$') {
                    positional = true;
                    j += 1;
                }
            } else if bytes.get(j) == Some(&b'*') {
                stars += 1;
                width_dynamic = true;
                j += 1;
                if bytes.get(j) == Some(&b'$') {
                    positional = true;
                    j += 1;
                }
            }
            let mut precision_dynamic = false;
            let mut precision_literal: Option<i32> = None;
            if bytes.get(j) == Some(&b'.') {
                j += 1;
                if bytes.get(j).is_some_and(u8::is_ascii_digit) {
                    let mut value = 0i32;
                    while let Some(digit) = bytes.get(j).filter(|byte| byte.is_ascii_digit()) {
                        value = value
                            .saturating_mul(10)
                            .saturating_add((digit - b'0') as i32);
                        j += 1;
                    }
                    precision_literal = Some(value);
                } else if bytes.get(j) == Some(&b'*') {
                    stars += 1;
                    precision_dynamic = true;
                    j += 1;
                    if bytes.get(j) == Some(&b'$') {
                        positional = true;
                        j += 1;
                    }
                } else {
                    precision_literal = Some(0);
                }
            }
            let head_end = j;
            let len_start = j;
            match bytes.get(j).copied() {
                Some(b'h') => {
                    j += 1;
                    if bytes.get(j) == Some(&b'h') {
                        j += 1;
                    }
                }
                Some(b'l') => {
                    j += 1;
                    if bytes.get(j) == Some(&b'l') {
                        j += 1;
                    }
                }
                Some(b'L' | b'j' | b'z' | b't' | b'q') => j += 1,
                _ => {}
            }
            let len = &bytes[len_start..j];
            let Some(&specifier) = bytes.get(j) else {
                return self.np_io_format_boundary(call, "ends with an incomplete conversion");
            };
            let value_index = arg_index + stars;
            match specifier {
                b'?' => {
                    let Some(arg) = args.get(value_index) else {
                        return self.np_io_format_boundary(
                            call,
                            "has more `%?` conversions than arguments",
                        );
                    };
                    let Some(conversion) =
                        arg.expr_type.as_deref().and_then(AstType::auto_output_conv)
                    else {
                        self.error(
                            call.line,
                            call.col,
                            "NPPrintf `%?` requires a supported scalar, C string, pointer, or object argument",
                        );
                        return None;
                    };
                    let named_class = arg
                        .expr_type
                        .as_deref()
                        .and_then(|ty| ty.name.as_deref())
                        .is_some_and(|name| has_npstring && self.has_object_class(name));
                    let (length, replacement, step) = match conversion {
                        AutoConv::Scalar { len, conv } => (len, conv as u8, NpIoArg::Plain),
                        AutoConv::Enum => ("", b'd', NpIoArg::Plain),
                        AutoConv::Str => ("", b's', NpIoArg::Plain),
                        AutoConv::Ptr => ("", b'p', NpIoArg::Plain),
                        AutoConv::Bool => ("", b's', NpIoArg::BoolText),
                        AutoConv::Object if has_npstring => ("", b's', NpIoArg::Object),
                        AutoConv::NamedPtr if named_class => ("", b's', NpIoArg::Object),
                        AutoConv::Object | AutoConv::NamedPtr => ("", b'p', NpIoArg::Plain),
                    };
                    for _ in 0..stars {
                        steps.push(NpIoArg::Plain);
                    }
                    format.extend_from_slice(&bytes[start..head_end]);
                    format.extend_from_slice(length.as_bytes());
                    format.push(replacement);
                    steps.push(step);
                    slots += stars + 1;
                    arg_index += stars + 1;
                    changed = true;
                }
                b'@' => {
                    if args.get(value_index).is_none() {
                        return self.np_io_format_boundary(
                            call,
                            "has more `%@` conversions than arguments",
                        );
                    }
                    for _ in 0..stars {
                        steps.push(NpIoArg::Plain);
                    }
                    format.extend_from_slice(&bytes[start..head_end]);
                    if has_npstring {
                        format.push(b's');
                        steps.push(NpIoArg::Object);
                    } else {
                        format.push(b'p');
                        steps.push(NpIoArg::Plain);
                    }
                    slots += stars + 1;
                    arg_index += stars + 1;
                    changed = true;
                }
                b'b' | b'B'
                    if matches!(
                        len,
                        b"" | b"h" | b"hh" | b"l" | b"ll" | b"z" | b"t" | b"j" | b"q"
                    ) =>
                {
                    if args.get(value_index).is_none() {
                        return self.np_io_format_boundary(
                            call,
                            "has more binary conversions than arguments",
                        );
                    }
                    let narrow = match len {
                        b"" => BinNarrow::Int,
                        b"hh" => BinNarrow::Char,
                        b"h" => BinNarrow::Short,
                        b"l" => BinNarrow::Long,
                        b"z" => BinNarrow::Size,
                        b"t" => BinNarrow::PtrDiff,
                        _ => BinNarrow::Wide,
                    };
                    // The helper owns padding and prefixes; the flag bits are
                    // the same ones legacy passes (`#`, `-`, `0`).
                    let flags = (i32::from(flags.contains(&b'#')))
                        | (i32::from(flags.contains(&b'-')) << 1)
                        | (i32::from(flags.contains(&b'0')) << 2);
                    format.extend_from_slice(b"%s");
                    steps.push(NpIoArg::Binary {
                        upper: specifier == b'B',
                        width: (!width_dynamic).then_some(width_literal),
                        precision: if precision_dynamic {
                            None
                        } else {
                            Some(precision_literal.unwrap_or(-1))
                        },
                        flags,
                        narrow,
                    });
                    slots += stars + 1;
                    arg_index += stars + 1;
                    changed = true;
                }
                _ => {
                    let consumes_value = matches!(
                        specifier,
                        b'd' | b'i'
                            | b'o'
                            | b'u'
                            | b'x'
                            | b'X'
                            | b'e'
                            | b'E'
                            | b'f'
                            | b'F'
                            | b'g'
                            | b'G'
                            | b'a'
                            | b'A'
                            | b'c'
                            | b's'
                            | b'p'
                            | b'n'
                    );
                    if !consumes_value && specifier != b'm' {
                        return self.np_io_format_boundary(
                            call,
                            &format!(
                                "uses unsupported conversion `{}`",
                                String::from_utf8_lossy(&bytes[start..=j])
                            ),
                        );
                    }
                    for _ in 0..stars {
                        steps.push(NpIoArg::Plain);
                    }
                    if consumes_value {
                        steps.push(NpIoArg::Plain);
                    }
                    format.extend_from_slice(&bytes[start..=j]);
                    slots += stars + usize::from(consumes_value);
                    arg_index += stars + usize::from(consumes_value);
                }
            }
            i = j + 1;
        }
        if changed && positional {
            self.error(
                call.line,
                call.col,
                "NPPrintf `%?`/`%@`/`%b` cannot be mixed with positional arguments",
            );
            return None;
        }
        Some((changed || force_bytes).then_some(NpIoPlan {
            format,
            steps,
            slots,
        }))
    }

    /// Compile-time scan of a literal `NPScanf` format. `%?` is rewritten from
    /// the pointee of its `&target` argument (enum -> `%d`, unknown -> `%p`);
    /// `%*` is scanf assignment suppression and consumes no argument; every
    /// explicit conversion is copied verbatim. Returns `Some(None)` when the
    /// format has no `%?`/`%@`, and `None` after reporting an unsafe format.
    fn lower_np_input_format(
        &mut self,
        text: &str,
        args: &[AstExpr],
        call: &AstExpr,
    ) -> Option<Option<NpIoPlan>> {
        let bytes = ast::decode_string_bytes(text);
        let mut format = Vec::with_capacity(bytes.len() + 8);
        let mut steps: Vec<NpIoArg> = Vec::new();
        let mut changed = false;
        let mut arg_index = 1usize;
        let mut slots = 0usize;
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] != b'%' {
                format.push(bytes[i]);
                i += 1;
                continue;
            }
            let start = i;
            let mut j = i + 1;
            let Some(&first) = bytes.get(j) else {
                return self.np_io_format_boundary(call, "ends with `%`");
            };
            if first == b'%' {
                format.extend_from_slice(b"%%");
                i = j + 1;
                continue;
            }
            let suppressed = bytes.get(j) == Some(&b'*');
            if suppressed {
                j += 1;
            }
            while matches!(
                bytes.get(j).copied(),
                Some(b'-' | b'+' | b' ' | b'#' | b'\'' | b'0')
            ) {
                j += 1;
            }
            // scanf has no dynamic width: a width is digits, and a `*` here is
            // malformed input that libc treats as a literal. Keep it verbatim.
            while bytes.get(j).is_some_and(u8::is_ascii_digit) {
                j += 1;
            }
            if bytes.get(j) == Some(&b'*') {
                j += 1;
            }
            if bytes.get(j) == Some(&b'.') {
                j += 1;
                if bytes.get(j) == Some(&b'*') {
                    j += 1;
                }
                while bytes.get(j).is_some_and(u8::is_ascii_digit) {
                    j += 1;
                }
            }
            let head_end = j;
            let len_start = j;
            match bytes.get(j).copied() {
                Some(b'h') => {
                    j += 1;
                    if bytes.get(j) == Some(&b'h') {
                        j += 1;
                    }
                }
                Some(b'l') => {
                    j += 1;
                    if bytes.get(j) == Some(&b'l') {
                        j += 1;
                    }
                }
                Some(b'L' | b'j' | b'z' | b't' | b'q') => j += 1,
                _ => {}
            }
            let len = &bytes[len_start..j];
            let _ = len;
            let Some(&specifier) = bytes.get(j) else {
                return self.np_io_format_boundary(call, "ends with an incomplete conversion");
            };
            if specifier == b'[' {
                // Scanset: its members run to the closing `]`; a `]` right
                // after `[` or `[^` is a member, not the terminator.
                let mut k = j + 1;
                if bytes.get(k) == Some(&b'^') {
                    k += 1;
                }
                if bytes.get(k) == Some(&b']') {
                    k += 1;
                }
                while matches!(bytes.get(k), Some(byte) if *byte != b']') {
                    k += 1;
                }
                let Some(&closing) = bytes.get(k) else {
                    return self.np_io_format_boundary(call, "has an unterminated scanset");
                };
                let _ = closing;
                if suppressed {
                    format.extend_from_slice(&bytes[start..=k]);
                } else {
                    format.extend_from_slice(&bytes[start..=k]);
                    steps.push(NpIoArg::Plain);
                    slots += 1;
                    arg_index += 1;
                }
                i = k + 1;
                continue;
            }
            if suppressed {
                match specifier {
                    b'?' | b'@' => {
                        return self
                            .np_io_format_boundary(call, "suppresses an auto-typed conversion");
                    }
                    b'd' | b'i' | b'o' | b'u' | b'x' | b'X' | b'a' | b'A' | b'e' | b'E' | b'f'
                    | b'F' | b'g' | b'G' | b's' | b'c' | b'p' | b'n' => {}
                    _ => {
                        return self.np_io_format_boundary(
                            call,
                            &format!(
                                "uses unsupported conversion `{}`",
                                String::from_utf8_lossy(&bytes[start..=j])
                            ),
                        );
                    }
                }
                format.extend_from_slice(&bytes[start..=j]);
                i = j + 1;
                continue;
            }
            match specifier {
                b'?' => {
                    let Some(arg) = args.get(arg_index) else {
                        return self.np_io_format_boundary(
                            call,
                            "has more `%?` conversions than arguments",
                        );
                    };
                    let conversion = Self::np_input_pointee(arg).and_then(AstType::auto_input_conv);
                    format.extend_from_slice(&bytes[start..head_end]);
                    match conversion {
                        Some(AutoConv::Scalar { len, conv }) => {
                            format.extend_from_slice(len.as_bytes());
                            format.push(conv as u8);
                        }
                        // scanf has no enum conversion; C stores an enum as the
                        // `int` its values promote to.
                        Some(AutoConv::Enum) => format.push(b'd'),
                        // The checker rejects everything else; `%p` keeps a
                        // `-fno-checker` build from misaligning the argument.
                        _ => format.push(b'p'),
                    }
                    steps.push(NpIoArg::Plain);
                    slots += 1;
                    arg_index += 1;
                    changed = true;
                }
                b'@' => {
                    if args.get(arg_index).is_none() {
                        return self.np_io_format_boundary(
                            call,
                            "has more `%@` conversions than arguments",
                        );
                    }
                    format.extend_from_slice(&bytes[start..head_end]);
                    format.push(b'p');
                    steps.push(NpIoArg::Plain);
                    slots += 1;
                    arg_index += 1;
                    changed = true;
                }
                b'd' | b'i' | b'o' | b'u' | b'x' | b'X' | b'a' | b'A' | b'e' | b'E' | b'f'
                | b'F' | b'g' | b'G' | b's' | b'c' | b'p' | b'n' => {
                    format.extend_from_slice(&bytes[start..=j]);
                    steps.push(NpIoArg::Plain);
                    slots += 1;
                    arg_index += 1;
                }
                _ => {
                    return self.np_io_format_boundary(
                        call,
                        &format!(
                            "uses unsupported conversion `{}`",
                            String::from_utf8_lossy(&bytes[start..=j])
                        ),
                    );
                }
            }
            i = j + 1;
        }
        Some(changed.then_some(NpIoPlan {
            format,
            steps,
            slots,
        }))
    }

    fn np_io_format_boundary(&mut self, call: &AstExpr, detail: &str) -> Option<Option<NpIoPlan>> {
        self.error(
            call.line,
            call.col,
            format!("NP I/O literal format cannot be safely lowered: it {detail}"),
        );
        None
    }

    /// Pointee storage type of an `NPScanf` `%?` argument: the target of an
    /// `&target` (or the pointer's own subtype). The checker has already
    /// accepted it; this only selects the conversion.
    fn np_input_pointee(arg: &AstExpr) -> Option<&AstType> {
        let mut expr = arg;
        while let AstExprData::Paren(inner) = &expr.data {
            expr = inner;
        }
        if let AstExprData::Unary { op: 4, operand, .. } = &expr.data {
            if let Some(pointee) = operand.expr_type.as_deref() {
                return Some(pointee);
            }
            return expr
                .expr_type
                .as_deref()
                .and_then(|ty| ty.subtype.as_deref());
        }
        expr.expr_type
            .as_deref()
            .and_then(|ty| ty.subtype.as_deref())
    }

    fn has_object_class(&self, name: &str) -> bool {
        self.objects
            .as_ref()
            .is_some_and(|model| model.has_class(name))
    }

    /// TUIR's compile-time scan for a literal `NPLog` format. `%@` is the
    /// object conversion; every other conversion keeps its bytes verbatim and
    /// consumes its C arguments — including the `int` argument behind a
    /// dynamic width (`%*d`) or precision (`%.*f`) star, in order. Returns
    /// `Some(None)` when the format has no `%@` (the ordinary call path already
    /// passes every argument), and `None` after reporting a format that cannot
    /// be safely lowered (a misaligned argument list is never emitted).
    fn nplog_object_format(
        &mut self,
        text: &str,
        call: &AstExpr,
    ) -> Option<Option<(Vec<u8>, Vec<bool>)>> {
        let bytes = ast::decode_string_bytes(text);
        // `@` anywhere means the format may carry Tuzo's object conversion
        // (`%@`, including the rejectable `%10@`); only then does the strict
        // scan run. Formats without it keep the ordinary call path.
        if !bytes.contains(&b'@') {
            return Some(None);
        }
        let mut format = Vec::with_capacity(bytes.len() + 8);
        let mut slots: Vec<bool> = Vec::new();
        let mut changed = false;
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] != b'%' {
                format.push(bytes[i]);
                i += 1;
                continue;
            }
            let start = i;
            let mut j = i + 1;
            let Some(&first) = bytes.get(j) else {
                return self.nplog_format_boundary(call, "ends with `%`");
            };
            if first == b'%' {
                format.extend_from_slice(b"%%");
                i = j + 1;
                continue;
            }
            while matches!(
                bytes.get(j).copied(),
                Some(b'-' | b'+' | b' ' | b'#' | b'\'' | b'0')
            ) {
                j += 1;
            }
            let mut stars = 0usize;
            if bytes.get(j).is_some_and(u8::is_ascii_digit) {
                while bytes.get(j).is_some_and(u8::is_ascii_digit) {
                    j += 1;
                }
                if bytes.get(j) == Some(&b'$') {
                    return self.nplog_format_boundary(call, "uses positional arguments");
                }
            } else if bytes.get(j) == Some(&b'*') {
                stars += 1;
                j += 1;
                let digits = j;
                while bytes.get(j).is_some_and(u8::is_ascii_digit) {
                    j += 1;
                }
                if bytes.get(j) == Some(&b'$') {
                    return self.nplog_format_boundary(call, "uses positional arguments");
                }
                if j != digits {
                    return self.nplog_format_boundary(call, "has a malformed dynamic width");
                }
            }
            if bytes.get(j) == Some(&b'.') {
                j += 1;
                if bytes.get(j).is_some_and(u8::is_ascii_digit) {
                    while bytes.get(j).is_some_and(u8::is_ascii_digit) {
                        j += 1;
                    }
                } else if bytes.get(j) == Some(&b'*') {
                    stars += 1;
                    j += 1;
                    let digits = j;
                    while bytes.get(j).is_some_and(u8::is_ascii_digit) {
                        j += 1;
                    }
                    if bytes.get(j) == Some(&b'$') {
                        return self.nplog_format_boundary(call, "uses positional arguments");
                    }
                    if j != digits {
                        return self
                            .nplog_format_boundary(call, "has a malformed dynamic precision");
                    }
                }
            }
            match bytes.get(j).copied() {
                Some(b'h') => {
                    j += 1;
                    if bytes.get(j) == Some(&b'h') {
                        j += 1;
                    }
                }
                Some(b'l') => {
                    j += 1;
                    if bytes.get(j) == Some(&b'l') {
                        j += 1;
                    }
                }
                Some(b'L' | b'j' | b'z' | b't' | b'q') => j += 1,
                _ => {}
            }
            let Some(&specifier) = bytes.get(j) else {
                return self.nplog_format_boundary(call, "ends with an incomplete conversion");
            };
            if specifier == b'@' {
                if j != start + 1 {
                    return self.nplog_format_boundary(call, "uses `%@` with modifiers");
                }
                format.extend_from_slice(b"%s");
                slots.push(true);
                changed = true;
                i = j + 1;
                continue;
            }
            let consumes_value = match specifier {
                b'd' | b'i' | b'o' | b'u' | b'x' | b'X' | b'e' | b'E' | b'f' | b'F' | b'g'
                | b'G' | b'a' | b'A' | b'c' | b's' | b'p' | b'n' => true,
                // POSIX `%m` (strerror(errno)) takes no variable argument.
                b'm' => false,
                _ => {
                    return self.nplog_format_boundary(
                        call,
                        &format!(
                            "uses unsupported conversion `{}`",
                            String::from_utf8_lossy(&bytes[start..=j])
                        ),
                    );
                }
            };
            for _ in 0..stars {
                slots.push(false);
            }
            if consumes_value {
                slots.push(false);
            }
            format.extend_from_slice(&bytes[start..=j]);
            i = j + 1;
        }
        Some(changed.then_some((format, slots)))
    }

    fn nplog_format_boundary(
        &mut self,
        call: &AstExpr,
        detail: &str,
    ) -> Option<Option<(Vec<u8>, Vec<bool>)>> {
        self.error(
            call.line,
            call.col,
            format!("NPLog literal format cannot be safely lowered: it {detail}"),
        );
        None
    }

    /// The format is an `NPString`; wrap the rewritten literal the same way
    /// `@"..."` lowers. Without Foundation's NPString it degrades to the raw
    /// C string, matching legacy's no-NPString fallback.
    fn build_nplog_format_object(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        bytes: Operand,
    ) -> Option<Operand> {
        if !self
            .objects
            .as_ref()
            .is_some_and(|model| model.has_class("NPString"))
        {
            return Some(bytes);
        }
        let result = self.class_pointer_type_id("NPString", expr.line, expr.col)?;
        let object = self.object_pointer_type(expr.line, expr.col)?;
        let bytes_ty = self.module.operand_type(&bytes)?;
        let callee = self.declare_external_call("tuzo_stringFromCstr", vec![bytes_ty], object);
        let origin = self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col);
        let literal = self.emit_call(function_id, function, callee, vec![bytes], origin)?;
        self.convert(function_id, function, literal, result, expr)
    }

    /// `NPLog` with a literal format containing `%@`: each `%@` argument is
    /// evaluated once and converted to the object's description C string (see
    /// `lower_nplog_description_arg`); stars and ordinary conversions keep
    /// their source argument order. Arguments past the last conversion are
    /// still evaluated once and passed as harmless extra varargs, so a call
    /// never loses a side effect.
    #[allow(clippy::too_many_arguments)]
    fn build_nplog_literal_call(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        format: Vec<u8>,
        conversions: &[bool],
        args: &[AstExpr],
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
        discard: bool,
    ) -> Option<Option<Operand>> {
        if !discard {
            self.error(
                expr.line,
                expr.col,
                "void function call cannot be used as a TUIR value",
            );
            return None;
        }
        let symbol = "NPLog";
        let callee = match self.function_index(symbol) {
            Some(callee)
                if self.module.functions[callee].external.is_some()
                    && self
                        .header_functions
                        .get(symbol)
                        .is_some_and(|header| header.inline_definition.is_some()) =>
            {
                self.declare_header_function(symbol, expr)?
            }
            Some(callee) => callee,
            None => self.declare_header_function(symbol, expr)?,
        };
        let signature = self.module.functions[callee].signature.clone();
        let fixed = signature.params.len();
        let provided = args.len().saturating_sub(1);
        let supplied = provided.max(conversions.len()) + 1;
        let count_ok = if signature.variadic {
            supplied >= fixed
        } else {
            supplied == fixed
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
                format!("function `{symbol}` expects {expected} arguments, got {supplied}"),
            );
            return None;
        }
        let mut cleanups = Vec::new();
        let mut failures = Vec::new();
        let call_entry = self.current_block;
        let mut operands = Vec::with_capacity(supplied);
        for index in 0..supplied {
            let arg = args.get(index);
            let arg_expr = arg.unwrap_or(expr);
            let operand = if index == 0 {
                let bytes =
                    self.build_string_bytes(function_id, function, arg_expr, format.clone())?;
                self.build_nplog_format_object(function_id, function, arg_expr, bytes)?
            } else {
                match (arg, conversions.get(index - 1)) {
                    (Some(object), Some(true)) => self.lower_nplog_description_arg(
                        function_id,
                        function,
                        object,
                        names,
                        locals,
                    )?,
                    (Some(value), _) => self.build_borrowing_call_arg(
                        function_id,
                        function,
                        value,
                        names,
                        locals,
                        &mut cleanups,
                        &mut failures,
                    )?,
                    (None, Some(true)) => {
                        self.build_string_bytes(function_id, function, expr, b"(null)".to_vec())?
                    }
                    (None, _) => Operand::I32(0),
                }
            };
            self.guard_call_arg(function_id, function, arg_expr, &cleanups, &mut failures)?;
            let operand = match signature.params.get(index) {
                Some(expected) => {
                    self.convert(function_id, function, operand, *expected, arg_expr)?
                }
                None => self.promote_vararg(function_id, function, operand, arg_expr)?,
            };
            operands.push(operand);
        }
        let origin = self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col);
        let result = self.emit_call(function_id, function, callee, operands, origin);
        self.finish_call_args(
            function_id,
            function,
            expr,
            &cleanups,
            failures,
            call_entry,
            result,
            false,
        )
    }

    /// Literal `NPPrintf`/`NPPrintln`/`NPScanf` call built from a rewritten
    /// format. Arguments are evaluated once in source order; `Object` steps
    /// reuse the NPLog description lowering, `BoolText` picks a literal, and a
    /// `Binary` step folds its dynamic width/precision and value into a
    /// `tuzo_np_bin()` call whose string replaces the `%s` argument.
    #[allow(clippy::too_many_arguments)]
    fn build_np_io_literal_call(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        display: &str,
        symbol: &str,
        plan: NpIoPlan,
        args: &[AstExpr],
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
        result_use: CallResultUse,
    ) -> Option<Option<Operand>> {
        let discard = result_use == CallResultUse::Discard;
        let callee = match self.function_index(symbol) {
            Some(callee)
                if self.module.functions[callee].external.is_some()
                    && self
                        .header_functions
                        .get(symbol)
                        .is_some_and(|header| header.inline_definition.is_some()) =>
            {
                self.declare_header_function(symbol, expr)?
            }
            Some(callee) => callee,
            None => self.declare_header_function(symbol, expr)?,
        };
        let signature = self.module.functions[callee].signature.clone();
        let fixed = signature.params.len();
        let provided = args.len().saturating_sub(1);
        let supplied = provided.max(plan.slots) + 1;
        let count_ok = if signature.variadic {
            supplied >= fixed
        } else {
            supplied == fixed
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
                format!("function `{display}` expects {expected} arguments, got {supplied}"),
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
        let NpIoPlan {
            format,
            steps,
            slots: _,
        } = plan;
        let mut cleanups = Vec::new();
        let mut failures = Vec::new();
        let call_entry = self.current_block;
        let mut operands = Vec::with_capacity(supplied);
        let bytes = self.build_string_bytes(function_id, function, expr, format)?;
        let operand = match signature.params.first() {
            Some(expected) => self.convert(function_id, function, bytes, *expected, expr)?,
            None => self.promote_vararg(function_id, function, bytes, expr)?,
        };
        operands.push(operand);
        let mut cursor = 1usize;
        for step in steps {
            let value = match step {
                NpIoArg::Plain => {
                    let value = match args.get(cursor) {
                        Some(arg) => self.build_borrowing_call_arg(
                            function_id,
                            function,
                            arg,
                            names,
                            locals,
                            &mut cleanups,
                            &mut failures,
                        )?,
                        None => Operand::I32(0),
                    };
                    self.guard_call_arg(
                        function_id,
                        function,
                        args.get(cursor).unwrap_or(expr),
                        &cleanups,
                        &mut failures,
                    )?;
                    cursor += 1;
                    value
                }
                NpIoArg::Object => {
                    let value = match args.get(cursor) {
                        Some(arg) => self.lower_nplog_description_arg(
                            function_id,
                            function,
                            arg,
                            names,
                            locals,
                        )?,
                        None => self.build_string_bytes(
                            function_id,
                            function,
                            expr,
                            b"(null)".to_vec(),
                        )?,
                    };
                    self.guard_call_arg(
                        function_id,
                        function,
                        args.get(cursor).unwrap_or(expr),
                        &cleanups,
                        &mut failures,
                    )?;
                    cursor += 1;
                    value
                }
                NpIoArg::BoolText => {
                    let value = match args.get(cursor) {
                        Some(arg) => {
                            let raw = self.build_expr(function_id, function, arg, names, locals)?;
                            self.build_bool_text_operand(function_id, function, raw, arg)?
                        }
                        None => {
                            self.build_string_bytes(function_id, function, expr, b"false".to_vec())?
                        }
                    };
                    self.guard_call_arg(
                        function_id,
                        function,
                        args.get(cursor).unwrap_or(expr),
                        &cleanups,
                        &mut failures,
                    )?;
                    cursor += 1;
                    value
                }
                NpIoArg::Binary {
                    upper,
                    width,
                    precision,
                    flags,
                    narrow,
                } => {
                    let int_ty = self.intern_type(Type::CInt);
                    let width = match width {
                        Some(value) => Operand::I32(value),
                        None => {
                            let value = match args.get(cursor) {
                                Some(arg) => self.build_borrowing_call_arg(
                                    function_id,
                                    function,
                                    arg,
                                    names,
                                    locals,
                                    &mut cleanups,
                                    &mut failures,
                                )?,
                                None => Operand::I32(0),
                            };
                            self.guard_call_arg(
                                function_id,
                                function,
                                args.get(cursor).unwrap_or(expr),
                                &cleanups,
                                &mut failures,
                            )?;
                            cursor += 1;
                            self.convert(function_id, function, value, int_ty, expr)?
                        }
                    };
                    let precision = match precision {
                        Some(value) => Operand::I32(value),
                        None => {
                            let value = match args.get(cursor) {
                                Some(arg) => self.build_borrowing_call_arg(
                                    function_id,
                                    function,
                                    arg,
                                    names,
                                    locals,
                                    &mut cleanups,
                                    &mut failures,
                                )?,
                                None => Operand::I32(-1),
                            };
                            self.guard_call_arg(
                                function_id,
                                function,
                                args.get(cursor).unwrap_or(expr),
                                &cleanups,
                                &mut failures,
                            )?;
                            cursor += 1;
                            self.convert(function_id, function, value, int_ty, expr)?
                        }
                    };
                    let raw = match args.get(cursor) {
                        Some(arg) => self.build_borrowing_call_arg(
                            function_id,
                            function,
                            arg,
                            names,
                            locals,
                            &mut cleanups,
                            &mut failures,
                        )?,
                        None => Operand::I32(0),
                    };
                    self.guard_call_arg(
                        function_id,
                        function,
                        args.get(cursor).unwrap_or(expr),
                        &cleanups,
                        &mut failures,
                    )?;
                    cursor += 1;
                    // printf narrows the value through the conversion's
                    // unsigned type before promoting it to unsigned long long.
                    let narrow_ty = match narrow {
                        BinNarrow::Wide => None,
                        BinNarrow::Int => Some(self.intern_type(Type::CUInt)),
                        BinNarrow::Char => Some(self.intern_type(Type::CUChar)),
                        BinNarrow::Short => Some(self.intern_type(Type::CUShort)),
                        BinNarrow::Long | BinNarrow::Size => Some(self.intern_type(Type::CULong)),
                        BinNarrow::PtrDiff => Some(self.intern_type(Type::CLong)),
                    };
                    let value = match narrow_ty {
                        Some(target) => self.convert(function_id, function, raw, target, expr)?,
                        None => raw,
                    };
                    self.build_np_bin_operand(
                        function_id,
                        function,
                        expr,
                        value,
                        width,
                        precision,
                        flags,
                        upper,
                    )?
                }
            };
            let position = operands.len();
            let value = match signature.params.get(position) {
                Some(expected) => self.convert(function_id, function, value, *expected, expr)?,
                None => self.promote_vararg(function_id, function, value, expr)?,
            };
            operands.push(value);
        }
        while cursor < args.len() {
            let arg = &args[cursor];
            let value = self.build_borrowing_call_arg(
                function_id,
                function,
                arg,
                names,
                locals,
                &mut cleanups,
                &mut failures,
            )?;
            self.guard_call_arg(function_id, function, arg, &cleanups, &mut failures)?;
            let value = self.promote_vararg(function_id, function, value, arg)?;
            operands.push(value);
            cursor += 1;
        }
        let origin = self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col);
        let result = self.emit_call(function_id, function, callee, operands, origin);
        let finished = self.finish_call_args(
            function_id,
            function,
            expr,
            &cleanups,
            failures,
            call_entry,
            if discard { None } else { result },
            false,
        )?;
        Some(if discard { None } else { finished })
    }

    /// `arg ? "true" : "false"` for a `%?` `_Bool`, the same branch shape
    /// `null_or_text` uses for the object fallback.
    fn build_bool_text_operand(
        &mut self,
        function_id: usize,
        function: &mut Function,
        value: Operand,
        expr: &AstExpr,
    ) -> Option<Operand> {
        let condition = self.to_bool(function_id, function, value, expr)?;
        let true_text = self.build_string_bytes(function_id, function, expr, b"true".to_vec())?;
        let false_text = self.build_string_bytes(function_id, function, expr, b"false".to_vec())?;
        let ty = self.module.operand_type(&true_text)?;
        let source = self.current_block;
        let then_block = function.blocks.len();
        function
            .blocks
            .push(self.new_block("npio.bool.true", expr.line, expr.col));
        let else_block = then_block + 1;
        function
            .blocks
            .push(self.new_block("npio.bool.false", expr.line, expr.col));
        let merge = else_block + 1;
        function
            .blocks
            .push(self.new_block("npio.bool.end", expr.line, expr.col));
        let slot = self.emit_alloca_in(function_id, function, source, ty, expr)?;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        function.blocks[source].terminator = Some(Terminator::Branch {
            condition,
            then_block,
            then_args: Vec::new(),
            else_block,
            else_args: Vec::new(),
        });
        function.blocks[source].terminator_origin = origin.clone();
        self.current_block = then_block;
        self.emit_store(function_id, function, slot.clone(), true_text, expr);
        function.blocks[then_block].terminator = Some(Terminator::Jump {
            target: merge,
            args: Vec::new(),
        });
        function.blocks[then_block].terminator_origin = origin.clone();
        self.current_block = else_block;
        self.emit_store(function_id, function, slot.clone(), false_text, expr);
        function.blocks[else_block].terminator = Some(Terminator::Jump {
            target: merge,
            args: Vec::new(),
        });
        function.blocks[else_block].terminator_origin = origin;
        self.current_block = merge;
        self.emit_load(function_id, function, slot, ty, expr)
    }

    /// `tuzo_np_bin(value, width, precision, flags, upper)` for `%b`/`%B`.
    #[allow(clippy::too_many_arguments)]
    fn build_np_bin_operand(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        value: Operand,
        width: Operand,
        precision: Operand,
        flags: i32,
        upper: bool,
    ) -> Option<Operand> {
        let callee = match self.function_index("tuzo_np_bin") {
            Some(callee) => callee,
            None => self.declare_header_function("tuzo_np_bin", expr)?,
        };
        let signature = self.module.functions[callee].signature.clone();
        let raw = vec![
            value,
            width,
            precision,
            Operand::I32(flags),
            Operand::I32(i32::from(upper)),
        ];
        let mut operands = Vec::with_capacity(raw.len());
        for (index, operand) in raw.into_iter().enumerate() {
            let operand = match signature.params.get(index) {
                Some(expected) => self.convert(function_id, function, operand, *expected, expr)?,
                None => self.promote_vararg(function_id, function, operand, expr)?,
            };
            operands.push(operand);
        }
        let origin = self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col);
        self.emit_call(function_id, function, callee, operands, origin)
    }

    fn build_struct_equality(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        args: &[AstExpr],
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<Operand> {
        let entry = self.current_block;
        let mut cleanups = Vec::new();
        let mut failures = Vec::new();
        let mut values = Vec::with_capacity(2);
        for arg in args {
            let value = self.build_borrowing_call_arg(
                function_id,
                function,
                arg,
                names,
                locals,
                &mut cleanups,
                &mut failures,
            )?;
            self.guard_call_arg(function_id, function, arg, &cleanups, &mut failures)?;
            values.push(value);
        }
        let values = values.try_into().unwrap();
        let equal = self.lower_struct_equality(function_id, function, expr, values)?;
        self.finish_call_args(
            function_id,
            function,
            expr,
            &cleanups,
            failures,
            entry,
            Some(equal),
            false,
        )
        .flatten()
    }

    fn lower_struct_equality(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        [lhs, rhs]: [Operand; 2],
    ) -> Option<Operand> {
        let ty = self.module.operand_type(&lhs)?;
        if Some(ty) != self.module.operand_type(&rhs) {
            self.error(
                expr.line,
                expr.col,
                "structure equality requires operands of the same type",
            );
            return None;
        }
        let left = self.emit_alloca(function_id, function, ty, expr)?;
        let right = self.emit_alloca(function_id, function, ty, expr)?;
        self.emit_store(function_id, function, left.clone(), lhs, expr);
        self.emit_store(function_id, function, right.clone(), rhs, expr);
        let result = self.emit_alloca(function_id, function, self.bool_type_id(), expr)?;
        self.emit_store(
            function_id,
            function,
            result.clone(),
            Operand::Bool(false),
            expr,
        );
        let done = function.blocks.len();
        function
            .blocks
            .push(self.new_block("struct.eq.end", expr.line, expr.col));
        self.compare_struct_fields(function_id, function, expr, ty, [left, right], done)?;
        self.emit_store(
            function_id,
            function,
            result.clone(),
            Operand::Bool(true),
            expr,
        );
        let block = &mut function.blocks[self.current_block];
        block.terminator = Some(Terminator::Jump {
            target: done,
            args: Vec::new(),
        });
        block.terminator_origin = Some(self.synthetic_origin(expr.line, expr.col));
        self.current_block = done;
        self.emit_load(function_id, function, result, self.bool_type_id(), expr)
    }

    fn compare_struct_fields(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        ty: usize,
        [lhs, rhs]: [Operand; 2],
        unequal: usize,
    ) -> Option<()> {
        let Type::Struct {
            is_union: false,
            fields,
            ..
        } = self.module.types[ty].clone()
        else {
            self.error(
                expr.line,
                expr.col,
                "structure equality requires a non-union structure",
            );
            return None;
        };
        for (index, field) in fields.iter().enumerate() {
            if field.bit_width.is_some() && field.name.is_empty() {
                continue;
            }
            let left =
                self.emit_field_address(function_id, function, lhs.clone(), index, field.ty, expr)?;
            let right =
                self.emit_field_address(function_id, function, rhs.clone(), index, field.ty, expr)?;
            let equal = match &self.module.types[field.ty] {
                Type::Struct { .. } => {
                    self.compare_struct_fields(
                        function_id,
                        function,
                        expr,
                        field.ty,
                        [left, right],
                        unequal,
                    )?;
                    continue;
                }
                Type::Array { .. } => {
                    let size =
                        self.emit_size_instruction(function_id, function, expr, field.ty, true)?;
                    let pointer = self.pointer_type(0);
                    let size_ty = self.intern_type(Type::CULong);
                    let int_ty = self.intern_type(Type::CInt);
                    let callee = self.declare_external_call(
                        "memcmp",
                        vec![pointer, pointer, size_ty],
                        int_ty,
                    );
                    let params = self.module.functions[callee].signature.params.clone();
                    let args = [left, right, size]
                        .into_iter()
                        .zip(params)
                        .map(|(value, expected)| {
                            self.convert(function_id, function, value, expected, expr)
                        })
                        .collect::<Option<Vec<_>>>()?;
                    let origin = self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col);
                    let result = self.emit_call(function_id, function, callee, args, origin)?;
                    let result_ty = self.module.operand_type(&result)?;
                    let zero =
                        self.convert(function_id, function, Operand::I32(0), result_ty, expr)?;
                    self.compare(function_id, function, result, zero, false, expr)?
                }
                _ => {
                    let load = |builder: &mut Self, function: &mut Function, address| {
                        if let Some(width) = field.bit_width {
                            let layout = tuir::aggregate_layout(
                                &builder.module,
                                ty,
                                builder.data_model,
                            )?;
                            let offset = layout.fields[index].bit_offset;
                            let signed = builder.integer_type_signed(field.ty)?;
                            builder.emit_bitfield_load(
                                function_id,
                                function,
                                expr,
                                address,
                                field.ty,
                                offset,
                                width as u32,
                                signed,
                            )
                        } else {
                            builder.emit_load(function_id, function, address, field.ty, expr)
                        }
                    };
                    let mut left = load(self, function, left)?;
                    let mut right = load(self, function, right)?;
                    match self.module.types[self.module.operand_type(&left)?] {
                        Type::Nullptr => continue,
                        Type::Block(_) => {
                            let pointer = self.pointer_type(0);
                            left =
                                self.emit_ptr_cast(function_id, function, left, pointer, expr)?;
                            right =
                                self.emit_ptr_cast(function_id, function, right, pointer, expr)?;
                        }
                        _ => {}
                    }
                    self.compare(function_id, function, left, right, false, expr)?
                }
            };
            let next = function.blocks.len();
            function
                .blocks
                .push(self.new_block("struct.eq.next", expr.line, expr.col));
            let block = &mut function.blocks[self.current_block];
            block.terminator = Some(Terminator::Branch {
                condition: equal,
                then_block: next,
                then_args: Vec::new(),
                else_block: unequal,
                else_args: Vec::new(),
            });
            block.terminator_origin = Some(self.synthetic_origin(expr.line, expr.col));
            self.current_block = next;
        }
        Some(())
    }

    fn offset_of_path<'a>(
        &mut self,
        ty: usize,
        designator: &'a AstExpr,
        offset: &mut u64,
        indices: &mut Vec<(&'a AstExpr, u64)>,
    ) -> Result<usize, String> {
        let (owner, name) = match &designator.data {
            AstExprData::VarRef { name, .. } => (ty, name),
            AstExprData::PropRef {
                obj,
                name,
                is_arrow: false,
                ..
            } => (self.offset_of_path(ty, obj, offset, indices)?, name),
            AstExprData::Subscript { object, key } => {
                let array = self.offset_of_path(ty, object, offset, indices)?;
                let Type::Array { element, .. } = self.module.types[array] else {
                    return Err("`__builtin_offsetof` subscript requires an array member".into());
                };
                let (size, _) =
                    tuir::type_size_align(&self.module, element, self.data_model)
                        .ok_or("`__builtin_offsetof` array member has incomplete element type")?;
                indices.push((key, size));
                return Ok(element);
            }
            _ => return Err("`__builtin_offsetof` requires a member designator".into()),
        };
        let path = self
            .find_field_path(owner, name)?
            .ok_or_else(|| format!("no member named '{name}' in `__builtin_offsetof`"))?;
        let mut member_ty = owner;
        // Clang SemaExpr.cpp BuildBuiltinOffsetOf rejects bit-fields before CGExprScalar.cpp VisitOffsetOfExpr adds layout offsets.
        for (record, index) in path {
            let layout = tuir::aggregate_layout(&self.module, record, self.data_model)
                .ok_or("`__builtin_offsetof` requires a complete record type")?;
            let field = layout.fields[index];
            if field.bit_width.is_some() {
                return Err(format!("cannot compute offset of bit-field '{name}'"));
            }
            *offset = offset.wrapping_add(field.offset);
            let Type::Struct { fields, .. } = &self.module.types[record] else {
                unreachable!()
            };
            member_ty = fields[index].ty;
        }
        Ok(member_ty)
    }

    fn offset_of<'a>(
        &mut self,
        args: &'a [AstExpr],
        call: &AstExpr,
        scope: ConstantScope<'_>,
    ) -> Option<(u64, Vec<(&'a AstExpr, u64)>)> {
        let [AstExpr {
            data: AstExprData::TypeLiteral(record),
            ..
        }, designator] = args
        else {
            self.error(
                call.line,
                call.col,
                "`__builtin_offsetof` requires a type name and a member designator",
            );
            return None;
        };
        let ty = self.size_operand_type(None, record, call, scope.names, scope.locals)?;
        if !matches!(self.module.types[ty], Type::Struct { .. }) {
            self.error(
                call.line,
                call.col,
                "`__builtin_offsetof` requires a complete struct or union type",
            );
            return None;
        }
        let mut offset = 0;
        let mut indices = Vec::new();
        if let Err(message) = self.offset_of_path(ty, designator, &mut offset, &mut indices) {
            self.error(call.line, call.col, &message);
            return None;
        }
        for (index, _) in &indices {
            let index_ty = self.unevaluated_operand_type(index, scope.names, scope.locals)?;
            if !self.module.types[index_ty].is_integer()
                && self.module.types[index_ty] != Type::Bool
            {
                self.error(
                    index.line,
                    index.col,
                    "`__builtin_offsetof` requires an integer array index",
                );
                return None;
            }
        }
        Some((offset, indices))
    }

    fn types_compatible(
        &mut self,
        args: &[AstExpr],
        call: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<bool> {
        let [AstExpr {
            data: AstExprData::TypeLiteral(lhs),
            ..
        }, AstExpr {
            data: AstExprData::TypeLiteral(rhs),
            ..
        }] = args
        else {
            self.error(
                call.line,
                call.col,
                "`__builtin_types_compatible_p` requires two type names",
            );
            return None;
        };
        let mut keys = Vec::new();
        for ty in [lhs, rhs] {
            let Some((id, mut qualifiers)) =
                self.compatibility_type(ty, call, names, locals, 64, true)
            else {
                self.error(
                    call.line,
                    call.col,
                    "unsupported type in TUIR `__builtin_types_compatible_p`",
                );
                return None;
            };
            // clang/lib/Sema/SemaTypeTraits.cpp (EvaluateBinaryTypeTrait): ignore outer qualifiers.
            qualifiers[0] = (false, false, false);
            keys.push((id, qualifiers));
        }
        Some(keys[0] == keys[1])
    }

    fn compatibility_type(
        &mut self,
        ty: &AstType,
        call: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
        depth: usize,
        outer: bool,
    ) -> Option<(usize, Vec<(bool, bool, bool)>)> {
        if depth == 0
            || ty.is_array
            || ty.is_fn_ptr
            || ty.is_function_type
            || ty.is_block
            || ty.is_struct
            || ty.tag != TagKind::None
            || ty.is_atomic
            || ty.is_atomic_type
            || ty.class_ref.is_some()
            || !ty.attributes.is_empty()
        {
            return None;
        }
        let qualifiers = (ty.is_const, ty.is_volatile, ty.is_restrict);
        if ty.is_pointer {
            let (pointee, mut inner) = self.compatibility_type(
                ty.subtype.as_deref()?,
                call,
                names,
                locals,
                depth - 1,
                false,
            )?;
            inner.insert(0, qualifiers);
            return Some((self.pointer_type(pointee), inner));
        }
        // Direct calls use the lowered signature, not a fallback checker annotation.
        let direct_call = ty
            .typeof_expr
            .as_deref()
            .map(without_parens)
            .filter(|expr| {
                matches!(&expr.data, AstExprData::FuncCall { name, callee: None, .. }
                if self.function_index(name).is_some() || self.header_functions.contains_key(name))
            });
        let resolved = ty
            .typeof_type
            .as_deref()
            .or_else(|| {
                if direct_call.is_some() {
                    None
                } else {
                    ty.typeof_expr
                        .as_deref()
                        .and_then(|expr| without_parens(expr).expr_type.as_deref())
                }
            })
            .cloned()
            .or_else(|| {
                (ty.prim == TypePrim::Named)
                    .then(|| self.typedefs.get(ty.name.as_ref()?).cloned())
                    .flatten()
            });
        if let Some(resolved) = resolved {
            let (id, mut levels) =
                self.compatibility_type(&resolved, call, names, locals, depth - 1, outer)?;
            if ty.typeof_unqual {
                levels[0] = qualifiers;
            } else {
                let (is_const, is_volatile, is_restrict) = levels[0];
                levels[0] = (
                    is_const || qualifiers.0,
                    is_volatile || qualifiers.1,
                    is_restrict || qualifiers.2,
                );
            }
            return Some((id, levels));
        }
        let id = if let Some(operand) = ty.typeof_expr.as_deref() {
            if !outer {
                return None;
            }
            // Clang SemaType.cpp, BuildTypeofExprType: use the operand's unevaluated type.
            self.unevaluated_operand_type(operand, names, locals)?
        } else {
            self.type_id(Some(ty), call.line, call.col)?
        };
        let ir = &self.module.types[id];
        (ir.is_c_integer()
            || ir.is_float()
            || matches!(ir, Type::Bool | Type::Void | Type::Nullptr))
        .then_some((id, vec![qualifiers]))
    }

    fn static_object_bounds(
        &mut self,
        expr: &AstExpr,
        scope: ConstantScope<'_>,
        address: bool,
    ) -> Option<(u64, u64)> {
        let expr = without_parens(expr);
        let size_of = |builder: &Self, ty| {
            tuir::type_size_align(&builder.module, ty, builder.data_model)
                .map(|(size, _)| size)
        };
        match &expr.data {
            AstExprData::VarRef { .. } => {
                let ty = self.unevaluated_operand_type(expr, scope.names, scope.locals)?;
                if !address && !matches!(self.module.types[ty], Type::Array { length: 1.., .. }) {
                    return None;
                }
                let size = size_of(self, ty)?;
                Some((size, size))
            }
            AstExprData::String(text) => {
                let size = (ast::decode_string_bytes(text).len() + 1) as u64;
                Some((size, size))
            }
            AstExprData::Cast { expr, .. } if !address => {
                self.static_object_bounds(expr, scope, false)
            }
            AstExprData::Unary { op: 4, operand, .. } => {
                self.static_object_bounds(operand, scope, true)
            }
            AstExprData::Unary { op: 3, operand, .. } if address => {
                self.static_object_bounds(operand, scope, false)
            }
            AstExprData::PropRef {
                obj,
                name,
                is_arrow,
                ..
            } => {
                let mut owner = self.unevaluated_operand_type(obj, scope.names, scope.locals)?;
                if *is_arrow {
                    let Type::Pointer(inner) = self.module.types[owner] else {
                        return None;
                    };
                    owner = inner;
                }
                let (mut whole, _) = self.static_object_bounds(obj, scope, !is_arrow)?;
                let path = self.find_field_path(owner, name).ok()??;
                let mut ty = owner;
                for (record, index) in path {
                    let layout =
                        tuir::aggregate_layout(&self.module, record, self.data_model)?;
                    let field = layout.fields[index];
                    if field.bit_width.is_some() {
                        return None;
                    }
                    whole = whole.checked_sub(field.offset)?;
                    let Type::Struct { fields, .. } = &self.module.types[record] else {
                        return None;
                    };
                    ty = fields[index].ty;
                }
                if !address && !matches!(self.module.types[ty], Type::Array { .. }) {
                    return None;
                }
                Some((whole, size_of(self, ty)?))
            }
            AstExprData::Subscript { object, key } if address => {
                let ty = self.unevaluated_operand_type(object, scope.names, scope.locals)?;
                let (Type::Array { element, .. } | Type::Pointer(element)) = self.module.types[ty]
                else {
                    return None;
                };
                let index = u64::try_from(self.constant_int_in(key, Some(scope))?).ok()?;
                let offset = index.checked_mul(size_of(self, element)?)?;
                let (whole, sub) = self.static_object_bounds(object, scope, false)?;
                Some((whole.saturating_sub(offset), sub.saturating_sub(offset)))
            }
            AstExprData::Binary {
                op: op @ (4 | 5),
                left,
                right,
            } if !address => {
                let (base, index, ty) = [(&**left, &**right), (&**right, &**left)]
                    .into_iter()
                    .find_map(|(base, index)| {
                        let ty = self.unevaluated_operand_type(base, scope.names, scope.locals)?;
                        matches!(self.module.types[ty], Type::Array { .. } | Type::Pointer(_))
                            .then_some((base, index, ty))
                    })?;
                if *op == 5 && !std::ptr::eq(base, &**left) {
                    return None;
                }
                let value = self.constant_int_in(index, Some(scope))?;
                let value = if *op == 5 {
                    value.checked_neg()?
                } else {
                    value
                };
                let index = u64::try_from(value).ok()?;
                let (Type::Array { element, .. } | Type::Pointer(element)) = self.module.types[ty]
                else {
                    return None;
                };
                let offset = index.checked_mul(size_of(self, element)?)?;
                let (whole, sub) = self.static_object_bounds(base, scope, false)?;
                Some((whole.saturating_sub(offset), sub.saturating_sub(offset)))
            }
            _ => None,
        }
    }

    fn build_direct_call(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        name: &str,
        args: &[AstExpr],
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
        result_use: CallResultUse,
    ) -> Option<Option<Operand>> {
        let discard = result_use == CallResultUse::Discard;
        if matches!(name, "tuzo_release" | "NPObject_release")
            && args.first().is_some_and(|arg| self.reject_arc_cleanup_release(function, arg, expr))
        {
            return None;
        }
        if name == "__builtin_offsetof" && !self.emit_c {
            let scope = ConstantScope {
                names,
                locals,
                initializing: None,
            };
            let (offset, indices) = self.offset_of(args, expr, scope)?;
            let ty = self.intern_type(Type::CULong);
            let mut result =
                self.emit_int_const(function_id, function, ty, offset.to_string(), expr)?;
            for (index, size) in indices {
                let value = self.build_expr(function_id, function, index, names, locals)?;
                let value = self.convert(function_id, function, value, ty, index)?;
                let size =
                    self.emit_int_const(function_id, function, ty, size.to_string(), index)?;
                let delta = self.emit_int_bin(
                    function_id,
                    function,
                    IntBinOp::Mul,
                    value,
                    size,
                    ty,
                    index,
                )?;
                result = self.emit_int_bin(
                    function_id,
                    function,
                    IntBinOp::Add,
                    result,
                    delta,
                    ty,
                    expr,
                )?;
            }
            return Some((!discard).then_some(result));
        }
        if name == "__builtin_types_compatible_p" && !self.emit_c {
            let compatible = self.types_compatible(args, expr, names, locals)?;
            if discard {
                return Some(None);
            }
            let int = self.intern_type(Type::CInt);
            return self
                .convert(
                    function_id,
                    function,
                    Operand::I32(i32::from(compatible)),
                    int,
                    expr,
                )
                .map(Some);
        }
        if name == "__builtin___CFStringMakeConstantString" {
            let (global, pointer) = self.intern_cfstring(expr, args)?;
            if discard {
                return Some(None);
            }
            return self
                .emit_global_address(function_id, function, global, pointer, expr)
                .map(Some);
        }
        if !self.emit_c
            && matches!(
                name,
                "__atomic_load_n" | "__atomic_store_n" | "__atomic_exchange_n"
            )
        {
            return self.build_gnu_atomic_call(
                function_id,
                function,
                expr,
                name,
                args,
                names,
                locals,
                discard,
            );
        }
        if let Some(operation) = name.strip_prefix("__c11_atomic_") {
            return self.build_atomic_call(
                function_id,
                function,
                expr,
                operation,
                args,
                names,
                locals,
                discard,
            );
        }
        // Clang SemaChecking.cpp, Sema::BuiltinComplex: require matching real float operands.
        if name == "__builtin_complex" && !self.emit_c {
            let [real, imaginary] = args else {
                self.error(expr.line, expr.col, "`__builtin_complex` requires exactly two arguments");
                return None;
            };
            let real_ty = self.unevaluated_operand_type(real, names, locals)?;
            let imaginary_ty = self.unevaluated_operand_type(imaginary, names, locals)?;
            if real_ty != imaginary_ty
                || !matches!(self.module.types.get(real_ty), Some(Type::CFloat | Type::CDouble))
            {
                self.error(
                    expr.line,
                    expr.col,
                    "`__builtin_complex` requires two arguments of the same float or double type",
                );
                return None;
            }
            let real_value = self.build_expr(function_id, function, real, names, locals)?;
            let imaginary_value =
                self.build_expr(function_id, function, imaginary, names, locals)?;
            return self
                .complex_value(function_id, function, real_ty, real_value, imaginary_value, expr)
                .map(|value| (!discard).then_some(value));
        }
        if name == "__builtin_expect" {
            let [value, expected] = args else {
                self.error(
                    expr.line,
                    expr.col,
                    "`__builtin_expect` requires exactly two arguments",
                );
                return None;
            };
            let long = self.intern_type(Type::CLong);
            let input = self.build_expr(function_id, function, value, names, locals)?;
            let result = self.convert(function_id, function, input, long, value)?;
            let hint = self.build_expr(function_id, function, expected, names, locals)?;
            self.convert(function_id, function, hint, long, expected)?;
            return Some((!discard).then_some(result));
        }
        if name == "__builtin___memcpy_chk" && !self.emit_c && !self.freestanding {
            let [_, _, _, _] = args else {
                self.error(
                    expr.line,
                    expr.col,
                    "checked memcpy requires four arguments",
                );
                return None;
            };
            let pointer = self.pointer_type(0);
            let size = self.intern_type(Type::CULong);
            let params = vec![pointer, pointer, size, size];
            let mut operands = Vec::with_capacity(4);
            for (argument, &ty) in args.iter().zip(&params) {
                let value = self.build_expr(function_id, function, argument, names, locals)?;
                operands.push(self.convert(function_id, function, value, ty, argument)?);
            }
            // CGBuiltin.cpp:EmitBuiltinExpr retains the checked library call when safety is not proven.
            let callee = self.declare_external_call("__memcpy_chk", params, pointer);
            let origin = self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col);
            let value = self.emit_call(function_id, function, callee, operands, origin)?;
            return Some((!discard).then_some(value));
        }
        if name == "__builtin_object_size" && !self.emit_c {
            let [object, mode] = args else {
                self.error(
                    expr.line,
                    expr.col,
                    "__builtin_object_size requires two arguments",
                );
                return None;
            };
            let scope = ConstantScope {
                names,
                locals,
                initializing: None,
            };
            let Some(mode @ 0..=3) = self.constant_int_in(mode, Some(scope)) else {
                self.error(
                    expr.line,
                    expr.col,
                    "__builtin_object_size requires a mode from 0 to 3",
                );
                return None;
            };
            // CGBuiltin.cpp:emitBuiltinObjectSize distinguishes whole-object and nearest-subobject bounds.
            let bound = if let Some((whole, sub)) = self.static_object_bounds(object, scope, false)
            {
                let size = self.intern_type(Type::CULong);
                let bound = if mode & 1 == 0 { whole } else { sub };
                self.emit_int_const(function_id, function, size, bound.to_string(), expr)?
            } else {
                // CGBuiltin.cpp:emitBuiltinObjectSize does not evaluate the operand of a static query.
                let size = self.intern_type(Type::CULong);
                let unknown = Operand::I32(if mode < 2 { -1 } else { 0 });
                self.convert(function_id, function, unknown, size, expr)?
            };
            return Some((!discard).then_some(bound));
        }
        if !self.emit_c {
            let checked_op = match name {
                "__builtin_add_overflow" => Some(IntBinOp::Add),
                "__builtin_sub_overflow" => Some(IntBinOp::Sub),
                "__builtin_mul_overflow" => Some(IntBinOp::Mul),
                _ => None,
            };
            if let Some(op) = checked_op {
                return self.build_checked_int_call(
                    function_id,
                    function,
                    expr,
                    op,
                    args,
                    names,
                    locals,
                    discard,
                );
            }
        }
        if name == "__builtin_bzero" && !self.emit_c {
            let [destination, length] = args else {
                self.error(
                    expr.line,
                    expr.col,
                    "`__builtin_bzero` requires exactly two arguments",
                );
                return None;
            };
            if !discard {
                self.error(
                    expr.line,
                    expr.col,
                    "void function call cannot be used as a TUIR value",
                );
                return None;
            }
            let address = self.build_expr(function_id, function, destination, names, locals)?;
            let pointer_ty = self.pointer_type(0);
            let address = self.convert(function_id, function, address, pointer_ty, destination)?;
            let count = self.build_expr(function_id, function, length, names, locals)?;
            // clang/lib/CodeGen/CGBuiltin.cpp (EmitBuiltinExpr) uses a nonvolatile byte fill.
            self.emit_zero_fill(function_id, function, expr, address, count)?;
            return Some(None);
        }
        if name == "__builtin_unreachable" {
            let message = if args.is_empty() {
                "`__builtin_unreachable` is supported only as a standalone statement in TUIR"
            } else {
                "`__builtin_unreachable` requires no arguments"
            };
            self.error(expr.line, expr.col, message);
            return None;
        }
        if let Some(message) = builtin_capability(name) {
            self.error(expr.line, expr.col, message);
            return None;
        }
        if !self.emit_c && name == "NPLog" && !args.is_empty() && self.objects.is_some() {
            if let Some(AstExpr {
                data: AstExprData::AtString(text),
                ..
            }) = args.first().map(without_parens)
            {
                match self.nplog_object_format(text, expr) {
                    Some(Some((bytes, conversions))) => {
                        return self.build_nplog_literal_call(
                            function_id,
                            function,
                            expr,
                            bytes,
                            &conversions,
                            args,
                            names,
                            locals,
                            discard,
                        );
                    }
                    Some(None) => {}
                    None => return None,
                }
            }
        }
        if !self.emit_c && matches!(name, "NPPrintf" | "__tuzo_println_format" | "NPScanf") {
            if let Some(AstExpr {
                data: AstExprData::AtString(text),
                ..
            }) = args.first().map(without_parens)
            {
                let plan = match name {
                    "NPScanf" => self.lower_np_input_format(text, args, expr)?,
                    _ => self.lower_auto_output_format(
                        text,
                        args,
                        expr,
                        name == "__tuzo_println_format",
                    )?,
                };
                if let Some(plan) = plan {
                    let symbol = match name {
                        "NPPrintf" => "__tuzo_NPPrintfBytes",
                        "__tuzo_println_format" => "__tuzo_NPPrintlnBytes",
                        _ => "__tuzo_NPScanfBytes",
                    };
                    return self.build_np_io_literal_call(
                        function_id,
                        function,
                        expr,
                        name,
                        symbol,
                        plan,
                        args,
                        names,
                        locals,
                        result_use,
                    );
                }
            }
        }
        let symbol = name;
        let callee = match self.function_index(symbol) {
            Some(callee)
                if self.module.functions[callee].external.is_some()
                    && self
                        .header_functions
                        .get(symbol)
                        .is_some_and(|header| header.inline_definition.is_some()) =>
            {
                self.declare_header_function(symbol, expr)?
            }
            Some(callee) => callee,
            None => {
                if !self.header_functions.contains_key(symbol) {
                    if let ("NPObject_retain" | "NPObject_release", [receiver]) = (symbol, args) {
                        let selector = symbol.trim_start_matches("NPObject_");
                        return self.lower_msg_send(
                            function_id,
                            function,
                            expr,
                            receiver,
                            selector,
                            &[],
                            false,
                            false,
                            names,
                            locals,
                            !discard,
                        );
                    }
                }
                self.declare_header_function(symbol, expr)?
            }
        };
        let owned = self.local_arc
            && !self.noarc_region
            && self.module.functions[callee].signature.result_ownership
                == ResultOwnership::Retained;
        if owned && result_use == CallResultUse::Value {
            self.error(expr.line, expr.col, "retained call result requires an ARC initializer, replacement, discarded call, or retained return");
            return None;
        }
        let signature = self.module.functions[callee].signature.clone();
        let typed_tail = self
            .typed_function_tails
            .get(symbol)
            .copied()
            .filter(|(fixed, _)| signature.params.len() == *fixed + 2);
        let fixed = typed_tail.map_or(signature.params.len(), |(fixed, _)| fixed);
        let variadic = typed_tail.is_some() || signature.variadic;
        let count_ok = if variadic {
            args.len() >= fixed
        } else {
            args.len() == fixed
        };
        if !count_ok {
            let expected = if variadic {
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
        let mut cleanups = Vec::new();
        let mut failures = Vec::new();
        let call_entry = self.current_block;
        let mut operands = Vec::with_capacity(args.len() + usize::from(typed_tail.is_some()) * 2);
        let lowered_arg_count = if typed_tail.is_some() { fixed } else { args.len() };
        for (index, arg) in args.iter().take(lowered_arg_count).enumerate() {
            let operand = self.build_borrowing_call_arg(
                function_id,
                function,
                arg,
                names,
                locals,
                &mut cleanups,
                &mut failures,
            )?;
            self.guard_call_arg(function_id, function, arg, &cleanups, &mut failures)?;
            let operand = match signature.params.get(index) {
                Some(expected) => self.convert(function_id, function, operand, *expected, arg)?,
                None => self.promote_vararg(function_id, function, operand, arg)?,
            };
            operands.push(operand);
        }
        if let Some((_, element_ty)) = typed_tail {
            let pointer_ty = signature.params[fixed];
            let count_ty = signature.params[fixed + 1];
            let tail_args = &args[fixed..];
            let pointer = if tail_args.is_empty() {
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
                    let value = self.build_borrowing_call_arg(
                        function_id, function, arg, names, locals,
                        &mut cleanups, &mut failures,
                    )?;
                    self.guard_call_arg(function_id, function, arg, &cleanups, &mut failures)?;
                    let value = self.convert(function_id, function, value, element_ty, arg)?;
                    let address = self.emit_ptr_offset(
                        function_id, function, arg, storage.clone(), storage_pointer_ty,
                        Operand::I32(index as i32),
                    )?;
                    self.emit_store(function_id, function, address, value, arg);
                }
                storage
            };
            let count = self.convert(
                function_id, function, Operand::I32(tail_args.len() as i32), count_ty, expr,
            )?;
            operands.push(pointer);
            operands.push(count);
        }
        let origin = self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col);
        let result = self.emit_call(function_id, function, callee, operands, origin);
        if owned && discard {
            self.settle_arc_value(
                function,
                result.clone().unwrap(),
                tuir::ArcLocalOp::Release,
                expr,
            );
        }
        self.finish_call_args(
            function_id,
            function,
            expr,
            &cleanups,
            failures,
            call_entry,
            if discard { None } else { result },
            owned,
        )
    }

    fn emit_zero_fill(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        address: Operand,
        count: Operand,
    ) -> Option<()> {
        let pointer_ty = self.pointer_type(0);
        let length_ty = self.intern_type(Type::CULong);
        let byte_ty = self.intern_type(Type::I8);
        let bool_ty = self.intern_type(Type::Bool);
        let address = self.convert(function_id, function, address, pointer_ty, expr)?;
        let count = self.convert(function_id, function, count, length_ty, expr)?;
        let zero = self.convert(function_id, function, Operand::I32(0), byte_ty, expr)?;
        let callee = self.declare_external_call(
            "llvm.memset.p0.i64",
            vec![pointer_ty, byte_ty, length_ty, bool_ty],
            0,
        );
        let origin = self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col);
        self.emit_call(
            function_id,
            function,
            callee,
            vec![address, zero, count, Operand::Bool(false)],
            origin,
        );
        Some(())
    }

    fn emit_call(
        &mut self,
        function_id: usize,
        function: &mut Function,
        callee: usize,
        operands: Vec<Operand>,
        origin: SourceOrigin,
    ) -> Option<Operand> {
        let block = self.current_block;
        let origin = Some(origin);
        let result_ty = self.module.functions[callee].signature.result;
        let result = (result_ty != 0).then(|| {
            self.module.add_value(Value {
                ty: result_ty,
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
        result.map(Operand::Value)
    }

    fn declare_external_call(&mut self, name: &str, params: Vec<usize>, result: usize) -> usize {
        if let Some(index) = self.function_index(name) {
            return index;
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
                result_ownership: ResultOwnership::Unspecified,
                variadic: false,
            },
            params: Vec::new(),
            blocks: Vec::new(),
            origin: None,
        });
        self.module.functions.len() - 1
    }

    /// Lower a referenced `#include`d prototype into the TUIR declaration the
    /// call needs. The header's exact parameter and result types drive the
    /// call-site conversions; nothing is emitted before the reference exists.
    fn declare_header_function(&mut self, name: &str, expr: &AstExpr) -> Option<usize> {
        if self.header_static_functions.contains(name) {
            return self.compile_header_static(name, expr);
        }
        if let Some(mut decl) = self
            .header_functions
            .get(name)
            .and_then(|header| header.inline_definition.clone())
        {
            // Clang CodeGenModule::shouldEmitFunction permits always_inline bodies at -O0.
            let symbol = format!("__tuzo_header_inline.{name}");
            if let Some(index) = self.function_index(&symbol) {
                return Some(index);
            }
            decl.name = Some(symbol.clone());
            if let AstDeclData::Function { is_static, .. } = &mut decl.data {
                *is_static = true;
            }
            return self.compile_header_body(&symbol, &decl, expr);
        }
        self.declare_header_external_function(name, expr)
    }

    fn declare_header_external_function(&mut self, name: &str, expr: &AstExpr) -> Option<usize> {
        let Some(prototype) = self.header_functions.get(name).cloned() else {
            self.error(
                expr.line,
                expr.col,
                format!("direct call `{name}` requires a declared TUIR function"),
            );
            return None;
        };
        if let Some(attribute) = rejected_attribute(&prototype.attributes, name) {
            self.error(
                expr.line,
                expr.col,
                format!(
                    "header function `{name}` carries attribute {attribute}, \
                     which is outside the TUIR C2 slice"
                ),
            );
            return None;
        }
        if let Some(attribute) = prototype
            .params
            .iter()
            .flat_map(|param| rejected_attribute(&param.attributes, ""))
            .next()
        {
            self.error(
                expr.line,
                expr.col,
                format!(
                    "header function `{name}` has a parameter attribute {attribute}, \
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
                result_ownership: ResultOwnership::Unspecified,
                variadic: prototype.variadic,
            },
            params: Vec::new(),
            blocks: Vec::new(),
            origin: None,
        });
        Some(self.module.functions.len() - 1)
    }

    /// Compile an included header's `static`/`static inline` definition on the
    /// first reference (C5b). The body becomes a TUIR `internal` function
    /// under its C name. Building it nested inside the referencing function is
    /// safe because every piece of per-function lowering state is saved and
    /// restored; recursion resolves against the declaration pushed before the
    /// body is lowered.
    fn compile_header_static(&mut self, name: &str, expr: &AstExpr) -> Option<usize> {
        if let Some(index) = self.function_index(name) {
            return Some(index);
        }
        if self.header_static_conflicts.contains(name) {
            // The redefinition was already reported while the headers were
            // merged; do not repeat it at every use.
            return None;
        }
        let Some(definition) = self.header_static_definitions.get(name).cloned() else {
            self.error(
                expr.line,
                expr.col,
                format!("static function `{name}` requires a definition"),
            );
            return None;
        };
        self.compile_header_body(name, &definition.decl, expr)
    }

    fn compile_header_body(&mut self, name: &str, decl: &AstDecl, expr: &AstExpr) -> Option<usize> {
        let reference = self.origin(expr.line, expr.col);
        let saved = FunctionLoweringState {
            current_block: self.current_block,
            current_function_variadic: self.current_function_variadic,
            current_fixed_params: std::mem::take(&mut self.current_fixed_params),
            control_targets: std::mem::take(&mut self.control_targets),
            label_blocks: std::mem::take(&mut self.label_blocks),
            defined_labels: std::mem::take(&mut self.defined_labels),
            goto_origins: std::mem::take(&mut self.goto_origins),
            goto_cleanup_edges: std::mem::take(&mut self.goto_cleanup_edges),
            label_cleanup_states: std::mem::take(&mut self.label_cleanup_states),
            statement_expression_path: std::mem::take(&mut self.statement_expression_path),
            switch_labels: std::mem::take(&mut self.switch_labels),
            block_context: self.block_context.take(),
            current_method_class: self.current_method_class.take(),
            static_local_seq: self.static_local_seq,
        };
        let local_enum_scopes = std::mem::take(&mut self.local_enum_scopes);
        let scope_cleanups = std::mem::take(&mut self.scope_cleanups);
        let errors_before = self.errors.len();
        self.header_static_stack.push(HeaderStaticContext {
            name: name.to_string(),
            reference,
        });
        self.declare_function(decl, None);
        let index = self.function_index(name);
        if index.is_some() && self.errors.len() == errors_before {
            self.build_function(decl);
        }
        self.header_static_stack.pop();
        self.scope_cleanups = scope_cleanups;
        self.local_enum_scopes = local_enum_scopes;
        self.current_block = saved.current_block;
        self.current_function_variadic = saved.current_function_variadic;
        self.current_fixed_params = saved.current_fixed_params;
        self.control_targets = saved.control_targets;
        self.label_blocks = saved.label_blocks;
        self.defined_labels = saved.defined_labels;
        self.goto_origins = saved.goto_origins;
        self.goto_cleanup_edges = saved.goto_cleanup_edges;
        self.label_cleanup_states = saved.label_cleanup_states;
        self.statement_expression_path = saved.statement_expression_path;
        self.switch_labels = saved.switch_labels;
        self.block_context = saved.block_context;
        self.current_method_class = saved.current_method_class;
        self.static_local_seq = saved.static_local_seq;
        index
    }

    fn intern_type(&mut self, ty: Type) -> usize {
        if let Some(id) = self
            .module
            .types
            .iter()
            .position(|candidate| *candidate == ty)
        {
            return id;
        }
        self.module.add_type(ty)
    }

    fn nullptr_type_qualifiers(&self, ty: &AstType, depth: usize) -> Option<(bool, bool)> {
        if depth == 64
            || (ty.is_pointer && !ty.is_nullptr_t)
            || ty.is_array
            || ty.is_fn_ptr
            || ty.is_function_type
            || ty.is_block
            || ty.is_struct
            || ty.tag != TagKind::None
            || ty.is_atomic
            || ty.is_atomic_type
            || ty.is_restrict
            || type_flag_capability(ty).is_some()
        {
            return None;
        }
        let (is_const, is_volatile) = if ty.is_nullptr_t
            || ty
                .typeof_expr
                .as_deref()
                .is_some_and(|expr| without_parens(expr).kind == AstExprKind::Nullptr)
        {
            (false, false)
        } else if let Some(operand) = ty.typeof_type.as_deref() {
            let qualifiers = self.nullptr_type_qualifiers(operand, depth + 1)?;
            if ty.typeof_unqual {
                (false, false)
            } else {
                qualifiers
            }
        } else {
            let name = ty.name.as_deref()?;
            if self.capability_typedefs.contains_key(name) {
                return None;
            }
            self.nullptr_type_qualifiers(self.typedefs.get(name)?, depth + 1)?
        };
        Some((ty.is_const || is_const, ty.is_volatile || is_volatile))
    }

    fn is_nullptr_control(
        &self,
        control: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> bool {
        let control = without_parens(control);
        if control.kind == AstExprKind::Nullptr {
            return true;
        }
        if let AstExprData::VarRef { name, .. } = &control.data {
            let ty = locals
                .get(name)
                .map(|(_, ty)| *ty)
                .or_else(|| names.get(name).map(|id| self.module.values[*id].ty))
                .or_else(|| {
                    let entry = self.globals.get(name)?;
                    match &self.module.globals.get(entry.index)?.data {
                        GlobalData::Symbol(symbol) => Some(symbol.ty),
                        _ => None,
                    }
                });
            if ty.and_then(|ty| self.module.types.get(ty)) == Some(&Type::Nullptr) {
                return true;
            }
        }
        if let AstExprData::FuncCall {
            name, callee: None, ..
        } = &control.data
        {
            if !locals.contains_key(name)
                && !names.contains_key(name)
                && !self.is_block_free_name(names, locals, name)
            {
                if let Some(index) = self.function_index(name) {
                    let result = self.module.functions[index].signature.result;
                    return self.module.types[result] == Type::Nullptr;
                }
                if let Some(prototype) = self.header_functions.get(name) {
                    return prototype
                        .return_type
                        .as_ref()
                        .is_some_and(|ty| self.nullptr_type_qualifiers(ty, 0).is_some());
                }
            }
        }
        if let AstExprData::Cast { target_type, .. } = &control.data {
            return self.nullptr_type_qualifiers(target_type, 0).is_some();
        }
        control
            .expr_type
            .as_deref()
            .is_some_and(|ty| self.nullptr_type_qualifiers(ty, 0).is_some())
    }

    // Resolve an unevaluated operand without emitting loads, calls, or captures.
    fn generic_integer_type(
        &mut self,
        ty: &AstType,
        association: bool,
        depth: usize,
    ) -> Option<usize> {
        if depth == 0
            || (association && (ty.is_const || ty.is_volatile || ty.is_restrict))
            || ty.is_pointer
            || ty.is_array
            || ty.is_fn_ptr
            || ty.is_function_type
            || ty.is_block
            || ty.is_struct
            || ty.tag != TagKind::None
            || ty.is_atomic
            || ty.is_atomic_type
            || type_flag_capability(ty).is_some()
            || !ty.attributes.is_empty()
        {
            return None;
        }
        if ty.prim == TypePrim::Named {
            let name = ty.name.as_ref()?;
            if self.capability_typedefs.contains_key(name) {
                return None;
            }
            let alias = self.typedefs.get(name)?.clone();
            return self.generic_integer_type(&alias, association, depth - 1);
        }
        // The AST currently conflates plain and explicitly signed char.
        if !matches!(
            ty.prim,
            TypePrim::Bool
                | TypePrim::Short
                | TypePrim::Int
                | TypePrim::Signed
                | TypePrim::Unsigned
                | TypePrim::Long
                | TypePrim::LongLong
        ) && !(ty.prim == TypePrim::Char && ty.is_unsigned)
        {
            return None;
        }
        self.type_id(Some(ty), 0, 0)
    }

    fn generic_control_type(
        &mut self,
        control: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<usize> {
        let control = without_parens(control);
        if matches!(
            control.kind,
            AstExprKind::Null | AstExprKind::Nullptr | AstExprKind::Nil
        ) {
            return None;
        }
        match &control.data {
            AstExprData::Char(_)
                if !control
                    .expr_type
                    .as_deref()
                    .is_some_and(|ty| ty.is_unsigned) =>
            {
                Some(self.intern_type(Type::CInt))
            }
            AstExprData::Int(value) => match control.expr_type.as_deref() {
                Some(ty) if ty.prim != TypePrim::Int || ty.is_unsigned => {
                    self.generic_integer_type(ty, false, 64)
                }
                _ if i32::try_from(*value).is_ok() => Some(self.intern_type(Type::CInt)),
                _ => None,
            },
            AstExprData::Char(_) => {
                self.generic_integer_type(control.expr_type.as_deref()?, false, 64)
            }
            AstExprData::Bool(_) => Some(self.intern_type(Type::Bool)),
            AstExprData::Cast { target_type, .. } => {
                self.generic_integer_type(target_type, false, 64)
            }
            AstExprData::Binary { op: 5, left, right } if !self.emit_c => {
                let lhs = self.unevaluated_operand_type(left, names, locals)?;
                let rhs = self.unevaluated_operand_type(right, names, locals)?;
                self.unevaluated_pointer_difference_type(lhs, rhs)
            }
            AstExprData::VarRef { name, .. } => {
                if locals.contains_key(name) || names.contains_key(name) {
                    return self.generic_integer_type(control.expr_type.as_deref()?, false, 64);
                }
                if self.is_block_free_name(names, locals, name)
                    || self.globals.contains_key(name)
                    || self.header_globals.contains_key(name)
                {
                    return None;
                }
                let underlying = self.enum_constants.get(name)?.underlying.clone()?;
                self.generic_integer_type(&underlying, false, 64)
            }
            _ => None,
        }
    }

    // Clang SemaExpr.cpp: CreateGenericSelectionExpr drops only the controlling type's outer qualifiers.
    fn generic_pointer_qualifiers(
        &self,
        ty: &AstType,
        depth: usize,
    ) -> Option<Vec<(bool, bool, bool)>> {
        let mut qualifiers = (false, false, false);
        let mut ty = ty;
        for _ in 0..depth {
            qualifiers.0 |= ty.is_const;
            qualifiers.1 |= ty.is_volatile;
            qualifiers.2 |= ty.is_restrict;
            if ty.is_array && !ty.is_fn_ptr {
                ty = ty.subtype.as_deref()?;
                continue;
            }
            if ty.is_pointer && !ty.is_fn_ptr {
                let mut inner =
                    self.generic_pointer_qualifiers(ty.subtype.as_deref()?, depth - 1)?;
                inner.insert(0, qualifiers);
                return Some(inner);
            }
            if ty.prim != TypePrim::Named || ty.is_struct || ty.tag != TagKind::None {
                return Some(vec![qualifiers]);
            }
            match ty.name.as_ref().and_then(|name| self.typedefs.get(name)) {
                Some(alias) => ty = alias,
                None => return Some(vec![qualifiers]),
            }
        }
        None
    }

    fn vla_lifetime_unsupported(&self, function: &Function) -> bool {
        // Checked EH exits use normal lexical cleanups, as in CGDecl.cpp EmitAutoVarAlloca.
        function.name.starts_with("tuzo_async_state_")
    }

    fn generic_effects_supported(&self) -> bool {
        !self.emit_c && !self.uses_checked_eh_runtime && (!self.local_arc || self.objects.is_none())
    }

    fn generic_result_without_effects(
        &mut self,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> bool {
        match &expr.data {
            AstExprData::Int(_) | AstExprData::Char(_) | AstExprData::Bool(_) => {
                expr.kind != AstExprKind::Nullptr
            }
            AstExprData::String(_) => !self.emit_c,
            AstExprData::Subscript { .. } if !self.emit_c && Self::generic_scalar_read(expr) => {
                self.unevaluated_operand_type(expr, names, locals)
                    .is_some_and(|ty| {
                        let ty = &self.module.types[ty];
                        ty.is_integer() || ty.is_float() || *ty == Type::Bool
                    })
            }
            _ => false,
        }
    }

    fn generic_scalar_read(expr: &AstExpr) -> bool {
        match &expr.data {
            AstExprData::Int(_) | AstExprData::Char(_) | AstExprData::Bool(_) => {
                expr.kind != AstExprKind::Nullptr
            }
            AstExprData::VarRef { .. } => true,
            AstExprData::Paren(inner)
            | AstExprData::Unary {
                op: 3 | 5..=8,
                operand: inner,
                ..
            } => Self::generic_scalar_read(inner),
            AstExprData::Binary {
                op: 1..=18,
                left,
                right,
            } => Self::generic_scalar_read(left) && Self::generic_scalar_read(right),
            AstExprData::Subscript { object, key } => {
                Self::generic_scalar_read(object) && Self::generic_scalar_read(key)
            }
            _ => false,
        }
    }

    fn resolve_lvalue_selection<'a>(
        &mut self,
        expr: &'a AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<&'a AstExpr> {
        let mut selected = without_parens(expr);
        if self.generic_effects_supported() {
            // clang/lib/CodeGen/CGExpr.cpp, CodeGenFunction::EmitLValue: use the selected result as the lvalue.
            while matches!(selected.data, AstExprData::Generic { .. }) {
                selected = without_parens(self.select_generic(selected, names, locals)?);
            }
        }
        Some(selected)
    }

    fn select_generic<'a>(
        &mut self,
        expr: &'a AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<&'a AstExpr> {
        let AstExprData::Generic { control, assocs } = &expr.data else {
            unreachable!()
        };
        let null_control = self.is_nullptr_control(control, names, locals);
        let control_ty = if null_control {
            None
        } else {
            let source = without_parens(control);
            let ty = self
                .generic_control_type(control, names, locals)
                .or_else(|| {
                    if self.emit_c {
                        return None;
                    }
                    match &source.data {
                        AstExprData::String(_) => {
                            let element = self.intern_type(Type::CChar);
                            Some(self.pointer_type(element))
                        }
                        AstExprData::VarRef { name, .. }
                            if !names.contains_key(name)
                                && !locals.contains_key(name)
                                && !self.is_block_free_name(names, locals, name)
                                && !self.globals.contains_key(name)
                                && self.function_index(name).is_some() =>
                        {
                            let signature = self.module.functions[self.function_index(name)?]
                                .signature
                                .clone();
                            Some(self.function_type_id(&signature))
                        }
                        _ => self.unevaluated_operand_type(source, names, locals),
                    }
                });
            let Some(ty) = ty else {
                self.error(
                    control.line,
                    control.col,
                    "unsupported controlling expression in TUIR `_Generic` selection",
                );
                return None;
            };
            let mut qualifiers = Vec::new();
            let ty = match self.module.types[ty] {
                Type::Pointer(_) if matches!(source.data, AstExprData::String(_)) => {
                    qualifiers = vec![(false, false, false); 2];
                    ty
                }
                // Clang SemaExpr.cpp CreateGenericSelectionExpr applies array and function decay without evaluation.
                Type::Array { element, .. } if !self.emit_c => {
                    let source_type = source.expr_type.as_deref()?;
                    qualifiers = self.generic_pointer_qualifiers(source_type, 64)?;
                    qualifiers.insert(0, (false, false, false));
                    self.pointer_type(element)
                }
                Type::Function(_) if !self.emit_c => ty,
                Type::Pointer(_) => {
                    let source_type = match &source.data {
                        AstExprData::Cast { target_type, .. } => Some(target_type),
                        _ => source.expr_type.as_deref(),
                    }?;
                    qualifiers = self.generic_pointer_qualifiers(source_type, 64)?;
                    qualifiers[0] = (false, false, false);
                    ty
                }
                Type::Array { .. } | Type::Function(_) | Type::Block(_) | Type::Void => {
                    self.error(
                        control.line,
                        control.col,
                        "unsupported controlling expression in TUIR `_Generic` selection",
                    );
                    return None;
                }
                Type::Atomic(inner) => inner,
                _ => ty,
            };
            Some((ty, qualifiers))
        };
        let mut seen = HashSet::new();
        let mut default = None;
        let mut selected = None;
        for assoc in assocs {
            if let Some(ty) = &assoc.type_name {
                let ty = if let Some((is_const, is_volatile)) = self.nullptr_type_qualifiers(ty, 0)
                {
                    if is_const || is_volatile {
                        continue;
                    }
                    None
                } else if let Some(id) = self.generic_integer_type(ty, true, 64) {
                    Some((id, Vec::new()))
                } else if !self.emit_c
                    || (null_control && ty.is_pointer && !ty.is_const && !ty.is_volatile)
                {
                    let id = self.type_id(Some(ty), assoc.expr.line, assoc.expr.col)?;
                    let qualifiers = self.generic_pointer_qualifiers(ty, 64)?;
                    let outer = qualifiers[0];
                    if !self.emit_c
                        && (outer != (false, false, false)
                            || matches!(self.module.types[id], Type::Atomic(_)))
                    {
                        continue;
                    }
                    match self.module.types[id] {
                        Type::Pointer(_) => Some((id, qualifiers)),
                        Type::Function(_) if !self.emit_c => Some((id, Vec::new())),
                        Type::Bool
                        | Type::CChar
                        | Type::CSChar
                        | Type::CFloat
                        | Type::CDouble
                        | Type::CLongDouble
                        | Type::Struct { .. } => Some((id, Vec::new())),
                        _ => {
                            self.error(
                                assoc.expr.line,
                                assoc.expr.col,
                                "unsupported association type in TUIR `_Generic` selection",
                            );
                            return None;
                        }
                    }
                } else {
                    self.error(
                        assoc.expr.line,
                        assoc.expr.col,
                        "unsupported association type in TUIR `_Generic` selection",
                    );
                    return None;
                };
                if ty == control_ty {
                    selected = Some(&assoc.expr);
                }
                if !seen.insert(ty) {
                    self.error(
                        assoc.expr.line,
                        assoc.expr.col,
                        "duplicate compatible association types in `_Generic`",
                    );
                    return None;
                }
            } else if default.replace(&assoc.expr).is_some() {
                self.error(
                    assoc.expr.line,
                    assoc.expr.col,
                    "multiple default associations in `_Generic`",
                );
                return None;
            }
        }
        selected.or(default).or_else(|| {
            self.error(
                control.line,
                control.col,
                "no compatible association and no default in `_Generic`",
            );
            None
        })
    }

    fn unevaluated_pointer_difference_type(&mut self, lhs: usize, rhs: usize) -> Option<usize> {
        let [lhs, rhs] = [lhs, rhs].map(|ty| match self.module.types[ty] {
            Type::Array { element, .. } => self.pointer_type(element),
            _ => ty,
        });
        (self.variable_row_difference_layout(lhs, rhs).is_some()
            || self.fixed_pointer_difference_element(lhs, rhs).is_some())
        .then(|| self.intern_type(Type::CLong))
    }

    fn unevaluated_operand_type(
        &mut self,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<usize> {
        match &expr.data {
            AstExprData::Selector(_) => return self.sel_struct_type(),
            AstExprData::Generic { .. } if !self.emit_c => {
                let selected = self.select_generic(expr, names, locals)?;
                return self.unevaluated_operand_type(selected, names, locals);
            }
            AstExprData::VarRef { name, .. } => {
                if let Some((_, ty)) = locals.get(name) {
                    return Some(*ty);
                }
                if let Some(value) = names.get(name) {
                    return Some(self.module.values[*value].ty);
                }
                if let Some(constant) = self
                    .local_enum_constant(name)
                    .or_else(|| self.enum_constants.get(name))
                    .cloned()
                {
                    return self.enum_integer_type(
                        constant.underlying.as_ref(),
                        constant.fallback,
                        expr.line,
                        expr.col,
                    );
                }
                if let Some(entry) = self.globals.get(name) {
                    if let GlobalData::Symbol(symbol) = &self.module.globals.get(entry.index)?.data
                    {
                        return Some(symbol.ty);
                    }
                }
            }
            AstExprData::IvarRef { ivar, cls, obj } => {
                let class = cls
                    .clone()
                    .or_else(|| self.receiver_class(obj, names, locals))?;
                let owner = self.class_struct_id(&class, expr.line, expr.col)?;
                let path = self.member_path(owner, ivar.as_deref()?)?;
                return self.path_type(owner, &path);
            }
            AstExprData::PropRef {
                obj,
                name,
                is_arrow,
                ..
            } if !is_arrow || !self.emit_c => {
                let owner = self.unevaluated_operand_type(obj, names, locals)?;
                return self
                    .unevaluated_member(owner, name, *is_arrow)
                    .map(|field| field.ty);
            }
            AstExprData::Subscript { object, key } => {
                for operand in [object, key] {
                    let Some(ty) = self.unevaluated_operand_type(operand, names, locals) else {
                        continue;
                    };
                    match self.module.types.get(ty)? {
                        Type::Array { element, .. } | Type::Pointer(element) => {
                            return Some(*element)
                        }
                        _ => {
                            if let Some((element, _)) = self.variable_rows.get(&ty) {
                                return Some(*element);
                            }
                        }
                    }
                }
                return None;
            }
            AstExprData::Unary { op: 3, operand, .. } => {
                let pointer_ty = self.unevaluated_operand_type(operand, names, locals)?;
                return match self.module.types.get(pointer_ty)? {
                    Type::Pointer(element) | Type::Array { element, .. } => Some(*element),
                    _ => self
                        .variable_rows
                        .get(&pointer_ty)
                        .map(|(element, _)| *element),
                };
            }
            AstExprData::Unary { op: 4, operand, .. } => {
                let operand_ty = self
                    .variable_array_object(operand, locals)
                    .map(|array| array.ty)
                    .or_else(|| self.unevaluated_operand_type(operand, names, locals))?;
                return Some(self.intern_type(Type::Pointer(operand_ty)));
            }
            AstExprData::Unary {
                op: 1 | 2, operand, ..
            } => {
                return self.unevaluated_operand_type(operand, names, locals);
            }
            AstExprData::Binary {
                op: op @ (4 | 5),
                left,
                right,
            } => {
                let lhs = self.unevaluated_operand_type(left, names, locals);
                let rhs = self.unevaluated_operand_type(right, names, locals);
                if let (5, false, Some(lhs), Some(rhs)) = (*op, self.emit_c, lhs, rhs) {
                    if let Some(ty) = self.unevaluated_pointer_difference_type(lhs, rhs) {
                        return Some(ty);
                    }
                }
                for (base, offset) in [(lhs, rhs), (rhs, lhs)] {
                    let Some(ty) = base else { continue };
                    if matches!(self.module.types[ty], Type::Pointer(row) if self.variable_rows.contains_key(&row))
                    {
                        return Some(ty);
                    }
                    if let Some((element, _)) = self.variable_rows.get(&ty) {
                        return Some(self.pointer_type(*element));
                    }
                    if self.emit_c
                        || (*op == 5 && base != lhs)
                        || !offset.is_some_and(|offset| self.module.types[offset].is_integer())
                    {
                        continue;
                    }
                    match self.module.types[ty] {
                        Type::Pointer(_) => return Some(ty),
                        Type::Array { element, .. } => return Some(self.pointer_type(element)),
                        _ => {}
                    }
                }
            }
            AstExprData::Paren(inner) => {
                if let Some(ty) = self.unevaluated_operand_type(inner, names, locals) {
                    return Some(ty);
                }
            }
            AstExprData::Comma(exprs) => {
                if let Some(ty) = exprs
                    .last()
                    .and_then(|last| self.unevaluated_operand_type(last, names, locals))
                {
                    if !matches!(
                        self.module.types.get(ty),
                        Some(Type::Array { .. } | Type::Atomic(_))
                    ) {
                        return Some(ty);
                    }
                }
            }
            AstExprData::MsgSend { .. } => {
                if let Some(ty) = self.message_result_type(expr, names, locals) {
                    return Some(ty);
                }
            }
            AstExprData::FuncCall {
                name,
                callee: None,
                args,
                ..
            } if name == "__builtin_offsetof" && !self.emit_c => {
                self.offset_of(
                    args,
                    expr,
                    ConstantScope {
                        names,
                        locals,
                        initializing: None,
                    },
                )?;
                return Some(self.intern_type(Type::CULong));
            }
            AstExprData::FuncCall {
                name,
                callee: None,
                args,
                ..
            } if name == "__builtin_complex" && !self.emit_c => {
                let [real, imaginary] = args.as_slice() else {
                    self.error(
                        expr.line,
                        expr.col,
                        "`__builtin_complex` requires exactly two arguments",
                    );
                    return None;
                };
                let real_ty = self.unevaluated_operand_type(real, names, locals)?;
                let imaginary_ty = self.unevaluated_operand_type(imaginary, names, locals)?;
                if real_ty != imaginary_ty
                    || !matches!(self.module.types.get(real_ty), Some(Type::CFloat | Type::CDouble))
                {
                    self.error(
                        expr.line,
                        expr.col,
                        "`__builtin_complex` requires two arguments of the same float or double type",
                    );
                    return None;
                }
                return Some(self.intern_type(Type::Complex(real_ty)));
            }
            AstExprData::FuncCall {
                name,
                callee: None,
                args,
                ..
            } if name == "__builtin_types_compatible_p" && !self.emit_c => {
                self.types_compatible(args, expr, names, locals)?;
                return Some(self.intern_type(Type::CInt));
            }
            AstExprData::FuncCall {
                name, callee: None, ..
            } if name == "__c11_atomic_is_lock_free" && self.supports_atomic_lock_free_query() => {
                return Some(self.bool_type_id());
            }
            AstExprData::FuncCall {
                name, callee: None, ..
            } if name == "__builtin_expect" => {
                let binding = names
                    .get(name)
                    .map(|id| self.module.values[*id].ty)
                    .or_else(|| locals.get(name).map(|(_, ty)| *ty))
                    .or_else(|| {
                        self.block_context.as_ref().and_then(|context| {
                            context
                                .outer_names
                                .get(name)
                                .map(|id| self.module.values[*id].ty)
                                .or_else(|| context.outer_locals.get(name).map(|(_, ty)| *ty))
                        })
                    });
                let binding = binding.or_else(|| {
                    let entry = self.globals.get(name)?;
                    match &self.module.globals.get(entry.index)?.data {
                        GlobalData::Symbol(symbol) => Some(symbol.ty),
                        _ => None,
                    }
                });
                return match binding {
                    Some(ty) => match self.module.types.get(ty) {
                        Some(Type::Function(signature) | Type::Block(signature)) => {
                            Some(signature.result)
                        }
                        _ => None,
                    },
                    None => Some(self.intern_type(Type::CLong)),
                };
            }
            AstExprData::FuncCall {
                name, callee: None, ..
            } => {
                if let Some(index) = self.function_index(name) {
                    return Some(self.module.functions[index].signature.result);
                }
                if let Some(header) = self.header_functions.get(name) {
                    let ty = header.return_type.clone();
                    return self.type_id(ty.as_ref(), expr.line, expr.col);
                }
            }
            _ => {}
        }
        if let Some(ty) = expr.expr_type.as_deref() {
            return self.type_id(Some(ty), expr.line, expr.col);
        }
        match &expr.data {
            AstExprData::Int(_) | AstExprData::Char(_) => Some(self.intern_type(Type::CInt)),
            AstExprData::Bool(_) => Some(self.intern_type(Type::Bool)),
            AstExprData::Float(_) => Some(self.intern_type(Type::CDouble)),
            AstExprData::Cast { target_type, .. } => {
                self.type_id(Some(target_type), expr.line, expr.col)
            }
            _ => None,
        }
    }

    fn unevaluated_member(&self, owner: usize, name: &str, is_arrow: bool) -> Option<&StructField> {
        // SemaExprMember.cpp, BuildMemberReferenceExpr: arrow looks up members on the pointee.
        let owner = if is_arrow {
            match self.module.types.get(owner)? {
                Type::Pointer(pointee)
                | Type::Array {
                    element: pointee, ..
                } => *pointee,
                _ => return None,
            }
        } else {
            owner
        };
        let path = self.find_field_path(owner, name).ok()??;
        let &(parent, index) = path.last()?;
        match self.module.types.get(parent)? {
            Type::Struct { fields, .. } => fields.get(index),
            _ => None,
        }
    }

    fn size_operand_type(
        &mut self,
        operand: Option<&AstExpr>,
        type_expr: &AstType,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<usize> {
        let Some(operand) = operand else {
            return self.layout_type_id(type_expr, expr.line, expr.col);
        };
        let mut direct = operand;
        while let AstExprData::Paren(inner) = &direct.data {
            direct = inner;
        }
        if self.variable_array_object(direct, locals).is_some() {
            return None;
        }
        if direct.kind == ast::AstExprKind::Nullptr {
            return Some(self.intern_type(Type::Pointer(0)));
        }
        if let AstExprData::String(text) = &direct.data {
            // clang/lib/AST/ASTContext.cpp, getStringLiteralArrayType: include the terminating NUL.
            let element = self.intern_type(Type::CChar);
            let length = ast::decode_string_bytes(text).len() as u64 + 1;
            return Some(self.intern_type(Type::Array { element, length }));
        }
        if let AstExprData::VarRef { name, .. } = &direct.data {
            let storage = locals.get(name).map(|(_, ty)| *ty).or_else(|| {
                if names.contains_key(name) {
                    return None;
                }
                if self.is_block_free_name(names, locals, name) && self.block_free_is_byref(name) {
                    return self.block_free_type(name);
                }
                let entry = self.globals.get(name)?;
                match &self.module.globals.get(entry.index)?.data {
                    tuir::GlobalData::Symbol(symbol) => Some(symbol.ty),
                    _ => None,
                }
            });
            // Neither atomic lvalue conversion nor array decay applies inside sizeof.
            if let Some(ty) = storage.filter(|ty| {
                matches!(
                    self.module.types.get(*ty),
                    Some(Type::Atomic(_) | Type::Array { .. })
                )
            }) {
                return Some(ty);
            }
        }
        if !self.emit_c {
            if let AstExprData::PropRef {
                obj,
                name,
                is_arrow,
                ..
            } = &direct.data
            {
                // CGExprScalar.cpp, VisitUnaryExprOrTypeTraitExpr: use the fixed-size operand's type without evaluating it.
                if let Some(field) = self
                    .unevaluated_operand_type(obj, names, locals)
                    .and_then(|owner| self.unevaluated_member(owner, name, *is_arrow))
                {
                    if field.bit_width.is_some() {
                        self.error(
                            direct.line,
                            direct.col,
                            "sizeof cannot be applied to a bit-field",
                        );
                        return None;
                    }
                    return Some(field.ty);
                }
            }
        }
        if let Some(ty) = self.unevaluated_operand_type(operand, names, locals) {
            return Some(ty);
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
                || matches!(
                    ty,
                    Type::Nullptr
                        | Type::Pointer(_)
                        | Type::Struct { .. }
                        | Type::Atomic(_)
                        | Type::Complex(_)
                        | Type::Array { length: 1.., .. }
                )
        });
        if !sized {
            self.error(
                expr.line,
                expr.col,
                "sizeof/_Alignof require a supported complete object type in TUIR",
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

    fn promote_bitfield_operand(
        &mut self,
        function_id: usize,
        function: &mut Function,
        value: Operand,
        expr: &AstExpr,
    ) -> Option<Operand> {
        let Operand::Value(id) = value else {
            return Some(value);
        };
        let ValueKind::Instruction { block, index, .. } = self.module.values[id].kind else {
            return Some(value);
        };
        let (ty, bit_width, signed) = match function.blocks[block].instructions.get(index) {
            Some(Instruction::BitfieldLoad {
                ty,
                bit_width,
                signed,
                ..
            }) => (*ty, *bit_width, *signed),
            _ => match self.volatile_bitfield_results.get(&id) {
                Some(info) => *info,
                None => return Some(value),
            },
        };
        let mut source = without_parens(expr);
        while let AstExprData::Comma(items) = &source.data {
            source = without_parens(items.last()?);
        }
        // The load can also feed an expression whose result is no longer a bit-field.
        if !matches!(
            source.data,
            AstExprData::PropRef { .. }
                | AstExprData::Assign { .. }
                | AstExprData::Binary { op: 100..=109, .. }
                | AstExprData::Unary {
                    op: 1 | 2,
                    is_postfix: false,
                    ..
                }
        ) || matches!(self.module.types[ty], Type::BitInt { .. })
        {
            return Some(value);
        }
        let int_bits = integer_shape(&Type::CInt, self.data_model)?.1;
        let promoted = match bit_width.cmp(&int_bits) {
            std::cmp::Ordering::Less => Type::CInt,
            std::cmp::Ordering::Equal if signed => Type::CInt,
            std::cmp::Ordering::Equal => Type::CUInt,
            std::cmp::Ordering::Greater => return Some(value),
        };
        let promoted = self.intern_type(promoted);
        self.convert(function_id, function, value, promoted, expr)
    }

    /// On Darwin LP64, `bool`, the char kinds, and the short kinds fit in `int`.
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
        let value = self.promote_bitfield_operand(function_id, function, value, expr)?;
        let ty = self.module.operand_type(&value)?;
        if self.outcome_owner_type(ty).is_some() {
            self.error(expr.line, expr.col, "NPTaskOutcome cannot be passed as a variadic argument");
            return None;
        }
        if self.is_struct_value(ty) || matches!(self.module.types[ty], Type::Complex(_)) {
            // clang/lib/Sema/SemaExpr.cpp, DefaultArgumentPromotion: only
            // scalar float widens; float _Complex is unchanged.
            // Aggregates take no default-argument promotion; the backend
            // applies the Darwin arm64 anonymous-argument ABI (`tuir_spec.md`
            // §8.23).
            return Some(value);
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
        let (lhs_rank, lhs_bits, lhs_unsigned) = integer_shape(&lhs_ty, self.data_model)?;
        let (rhs_rank, rhs_bits, rhs_unsigned) = integer_shape(&rhs_ty, self.data_model)?;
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
            Type::BitInt { bits, .. } => Type::BitInt {
                bits,
                unsigned: true,
            },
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
        if self
            .module
            .operand_type(operand)
            .and_then(|ty| self.module.types.get(ty))
            == Some(&Type::Nullptr)
        {
            return true;
        }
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
        function.blocks[block]
            .instructions
            .push(Instruction::IntBin {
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
        function.blocks[block]
            .instructions
            .push(Instruction::FloatBin {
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
        function.blocks[block]
            .instructions
            .push(Instruction::IntUn {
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
        function.blocks[block]
            .instructions
            .push(Instruction::IntCmp {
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
        function.blocks[block]
            .instructions
            .push(Instruction::FloatCmp {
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
            return Some(ty);
        }
        self.error(line, col, cst::i18n::tuir_enum_underlying_integer());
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

    /// A header macro that is an integer constant (`CLOCKS_PER_SEC`). The
    /// cast type resolves through the same header typedef chain as a written
    /// cast, so `clock_t` keeps its LP64 `unsigned long` identity.
    fn emit_header_cast_integer(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        name: &str,
        ty: &AstType,
        value: i128,
    ) -> Option<Operand> {
        let ty = self.type_id(Some(ty), expr.line, expr.col)?;
        let Some(resolved) = self.module.types.get(ty).cloned() else {
            return None;
        };
        let Some(text) = integer_constant_text(&resolved, value, self.data_model) else {
            self.error(
                expr.line,
                expr.col,
                format!(
                    "header macro `{name}` casts to a non-integer type, which is outside the \
                     TUIR C2d slice"
                ),
            );
            return None;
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
        function.blocks[block]
            .instructions
            .push(Instruction::IntConst {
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
        function.blocks[block]
            .instructions
            .push(Instruction::FloatConst {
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
    fn literal_type(
        &mut self,
        expr: &AstExpr,
        default: Type,
        want: fn(&Type) -> bool,
    ) -> Option<usize> {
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

    /// Runtime type spellings and class pointers. The outer `Option` distinguishes no override from a resolution failure.
    fn object_type_override(
        &mut self,
        ty: &AstType,
        line: usize,
        col: usize,
    ) -> Option<Option<usize>> {
        if !ty.is_pointer && ty.prim == TypePrim::Sel {
            return Some(self.sel_struct_type());
        }
        if self.objects.is_none() {
            return None;
        }
        if !ty.is_pointer {
            match ty.prim {
                TypePrim::Id | TypePrim::Instancetype => {
                    return Some(self.object_pointer_type(line, col));
                }
                TypePrim::Param if !self.emit_c => {
                    return Some(self.object_pointer_type(line, col));
                }
                TypePrim::Class => return Some(self.npclass_pointer_type()),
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
                if let Some(attribute) = rejected_extern_object_attribute(attributes, name) {
                    self.error(
                        expr.line,
                        expr.col,
                        format!(
                            "header object `{name}` carries attribute {attribute}, \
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
                                weak: false,
                                name: name.to_string(),
                                ty,
                                thread_local: attributes.iter().any(|attr| attr == "__tuzo_thread_local"),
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
                let address =
                    self.emit_global_address(function_id, function, index, pointer, expr)?;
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
            HeaderGlobal::CastInteger { .. } => {
                self.error(
                    expr.line,
                    expr.col,
                    format!(
                        "header macro `{name}` is an integer constant, not an addressable object \
                         in the TUIR C2d slice"
                    ),
                );
                None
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
            Some(Type::Pointer(inner))
                if !matches!(self.module.types.get(*inner), Some(Type::Opaque(_))) =>
            {
                *inner
            }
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
            .push(Instruction::GlobalAddress {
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
        self.emit_lvalue_load(function_id, function, address, ty, expr, expr)
    }

    fn emit_lvalue_load(
        &mut self,
        function_id: usize,
        function: &mut Function,
        address: Operand,
        ty: usize,
        expr: &AstExpr,
        lvalue: &AstExpr,
    ) -> Option<Operand> {
        self.emit_ordered_lvalue_load(
            function_id,
            function,
            address,
            ty,
            expr,
            lvalue,
            tuir::AtomicOrder::SeqCst,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_ordered_lvalue_load(
        &mut self,
        function_id: usize,
        function: &mut Function,
        address: Operand,
        ty: usize,
        expr: &AstExpr,
        lvalue: &AstExpr,
        order: tuir::AtomicOrder,
    ) -> Option<Operand> {
        let atomic = self.module.atomic_element(ty);
        let ty = atomic.unwrap_or(ty);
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
        let volatile = self.is_volatile_access(&address, lvalue);
        // Clang CGAtomic.cpp, AtomicInfo::EmitAtomicLoadOp: atomicity and volatility are independent.
        let instruction = if atomic.is_some() {
            Instruction::AtomicLoad {
                volatile,
                result,
                address,
                origin,
                order,
            }
        } else {
            Instruction::Load {
                volatile,
                result,
                address,
                origin,
            }
        };
        function.blocks[block].instructions.push(instruction);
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
        self.emit_lvalue_store(function, address, value, expr, None);
    }

    fn emit_lvalue_store(
        &mut self,
        function: &mut Function,
        address: Operand,
        value: Operand,
        expr: &AstExpr,
        lvalue: Option<&AstExpr>,
    ) {
        let block = self.current_block;
        let origin = Some(self.node_origin(expr.line, expr.col, expr.end_line, expr.end_col));
        function.blocks[block]
            .instructions
            .push(Instruction::Store {
                volatile: self.is_volatile_storage(&address)
                    || lvalue.is_some_and(|target| self.is_volatile_access(&address, target)),
                address,
                value,
                origin,
            });
    }

    fn supports_volatile_scalar_access(&self, ty: usize) -> bool {
        let storage = &self.module.types[ty];
        storage.is_integer()
            || storage.is_float()
            || matches!(storage, Type::Complex(_))
            || (matches!(
                storage,
                Type::Bool | Type::Pointer(_) | Type::Function(_) | Type::Nullptr
            ) && self.class_of_type_id(ty).is_none())
    }

    fn is_volatile_storage(&self, address: &Operand) -> bool {
        matches!(address, Operand::Value(id) if self.volatile_locals.contains(id))
    }

    fn typedef_chain<'b>(&'b self, ty: &'b AstType) -> impl Iterator<Item = &'b AstType> + 'b {
        let mut seen = HashSet::new();
        let mut current = Some(ty);
        std::iter::from_fn(move || {
            let ty = current.take()?;
            if ty.prim == TypePrim::Named
                && !ty.is_pointer
                && !ty.is_array
                && !ty.is_struct
                && !ty.is_atomic_type
                && !ty.is_fn_ptr
                && !ty.is_block
            {
                current = ty
                    .name
                    .as_deref()
                    .filter(|name| self.local_typedef(ty).is_none() && seen.insert(*name))
                    .and_then(|name| self.typedefs.get(name));
            }
            Some(ty)
        })
    }

    fn type_is_volatile(&self, ty: &AstType) -> bool {
        self.typedef_chain(ty).any(|ty| ty.is_volatile)
    }

    fn pointee_is_volatile(&self, expr: &AstExpr) -> bool {
        let expr = without_parens(expr);
        let ty = match &expr.data {
            AstExprData::Cast { target_type, .. } => Some(target_type),
            _ => expr.expr_type.as_deref(),
        };
        ty.is_some_and(|ty| self.type_points_to_volatile(ty))
    }

    fn type_points_to_volatile(&self, ty: &AstType) -> bool {
        self.typedef_chain(ty)
            .last()
            .filter(|ty| ty.is_pointer || ty.is_array)
            .and_then(|ty| ty.subtype.as_deref())
            .is_some_and(|ty| self.type_is_volatile(ty))
    }

    fn is_volatile_access(&self, address: &Operand, lvalue: &AstExpr) -> bool {
        // Clang CGExpr.cpp, EmitLoadOfScalar and EmitStoreOfScalar: volatility belongs to the access lvalue.
        let lvalue = without_parens(lvalue);
        !self.emit_c
            && (self.is_volatile_storage(address)
                || lvalue
                    .expr_type
                    .as_deref()
                    .is_some_and(|ty| self.type_is_volatile(ty))
                || match &lvalue.data {
                    AstExprData::Unary { op: 3, operand, .. } => self.pointee_is_volatile(operand),
                    AstExprData::Subscript { object, key } => {
                        self.pointee_is_volatile(object) || self.pointee_is_volatile(key)
                    }
                    _ => false,
                })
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
        function.blocks[block]
            .instructions
            .push(Instruction::Alloca {
                result,
                element,
                align: None,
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

    // Clang CGBlocks.cpp::GenerateCopyHelperFunction and pushCaptureCleanup give each copied weak field its own lifetime.
    fn block_capture_helper(
        &mut self,
        seq: usize,
        copy: bool,
        byte_ptr: usize,
        captures: &[BlockCapture],
        expr: &AstExpr,
    ) -> Option<usize> {
        let params = vec![byte_ptr; if copy { 2 } else { 1 }];
        let runtime = self.declare_external_call(
            if copy {
                "_Block_object_assign"
            } else {
                "_Block_object_dispose"
            },
            if copy {
                vec![byte_ptr, byte_ptr, 1]
            } else {
                vec![byte_ptr, 1]
            },
            0,
        );
        if captures.iter().any(|capture| capture.weak) {
            let object = self.object_pointer_type(expr.line, expr.col)?;
            let slot = self.pointer_type(object);
            self.declare_external_call("tuzo_weakUnregister", vec![slot], 0);
            self.declare_external_call("tuzo_weakRegister", vec![slot, object], 0);
        }
        let origin = Some(self.synthetic_origin(expr.line, expr.col));
        let id = self.module.functions.len();
        let mut helper = Function {
            name: format!(
                "__tuzo_block_{}_{seq}",
                if copy { "copy" } else { "dispose" }
            ),
            external: None,
            linkage: Linkage::Internal,
            params: params
                .iter()
                .enumerate()
                .map(|(index, &ty)| {
                    self.module.add_value(Value {
                        ty,
                        kind: ValueKind::Parameter {
                            function: id,
                            index,
                            noalias: false,
                        },
                        origin: origin.clone(),
                    })
                })
                .collect(),
            signature: FunctionType {
                params,
                result: 0,
                result_ownership: ResultOwnership::Unspecified,
                variadic: false,
            },
            blocks: vec![Block {
                name: "entry".into(),
                params: vec![],
                instructions: vec![],
                terminator: Some(Terminator::Return(None)),
                origin: origin.clone(),
                terminator_origin: origin.clone(),
            }],
            origin: origin.clone(),
        };
        self.module.functions.push(helper.clone());
        let saved = std::mem::replace(&mut self.current_block, 0);
        let built = (|| {
            let src = Operand::Value(helper.params[usize::from(copy)]);
            let dst = Operand::Value(helper.params[0]);
            let cell_ptr = self.pointer_type(byte_ptr);
            for capture in captures
                .iter()
                .filter(|capture| capture.byref || capture.weak || capture.strong)
            {
                let offset = Operand::I32(capture.offset as i32);
                let field = self.emit_ptr_offset(
                    id,
                    &mut helper,
                    expr,
                    src.clone(),
                    byte_ptr,
                    offset.clone(),
                )?;
                if capture.weak {
                    if copy {
                        let ptr = self.pointer_type(capture.ty);
                        let field = self.emit_ptr_cast(id, &mut helper, field, ptr, expr)?;
                        let value = self.emit_load(id, &mut helper, field, capture.ty, expr)?;
                        let target = self.emit_ptr_offset(
                            id,
                            &mut helper,
                            expr,
                            dst.clone(),
                            byte_ptr,
                            offset,
                        )?;
                        let target = self.emit_ptr_cast(id, &mut helper, target, ptr, expr)?;
                        self.init_weak_slot(id, &mut helper, target, value, expr)?;
                    } else {
                        self.unregister_weak_slot(id, &mut helper, field, expr)?;
                    }
                    continue;
                }
                if capture.strong {
                    // CGBlocks.cpp, computeCopyInfoForBlockCapture gives strong copies their own reference.
                    let object = self.object_pointer_type(expr.line, expr.col)?;
                    let slot = self.pointer_type(object);
                    let field = self.emit_ptr_cast(id, &mut helper, field, slot, expr)?;
                    let value = self.emit_load(id, &mut helper, field, object, expr)?;
                    let callee = if copy {
                        self.declare_external_call("tuzo_retain", vec![object], object)
                    } else {
                        self.declare_external_call("tuzo_release", vec![object], 0)
                    };
                    self.emit_call(id, &mut helper, callee, vec![value], origin.clone()?);
                    continue;
                }
                let field = self.emit_ptr_cast(id, &mut helper, field, cell_ptr, expr)?;
                let cell = self.emit_load(id, &mut helper, field, byte_ptr, expr)?;
                let mut args = Vec::new();
                if copy {
                    args.push(self.emit_ptr_offset(
                        id,
                        &mut helper,
                        expr,
                        dst.clone(),
                        byte_ptr,
                        offset,
                    )?);
                }
                args.extend([cell, Operand::I32(8)]);
                helper.blocks[0].instructions.push(Instruction::Call {
                    result: None,
                    function: runtime,
                    args,
                    origin: origin.clone(),
                });
            }
            Some(())
        })();
        self.current_block = saved;
        built?;
        self.module.functions[id] = helper;
        Some(id)
    }

    fn block_descriptor_type(&mut self, helpers: Option<usize>) -> usize {
        let i64_ty = self.i64_type();
        let mut fields = vec![("reserved", i64_ty), ("size", i64_ty)];
        if let Some(ty) = helpers {
            fields.extend([("copy", ty), ("dispose", ty)]);
        }
        let descriptor = Type::Struct {
            name: if helpers.is_some() {
                "__tuzo_block_descriptor_byref"
            } else {
                "__tuzo_block_descriptor"
            }
            .into(),
            is_union: false,
            packed: false,
            align: None,
            fields: fields
                .into_iter()
                .map(|(name, ty)| StructField {
                    name: name.into(),
                    ty,
                    bit_width: None,
                    align: None,
                })
                .collect(),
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
                weak: false,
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
            self.error(expr.line, expr.col, cst::i18n::tuir_block_body());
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
            result_ownership: ResultOwnership::Unspecified,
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
                noalias: false,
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
                    noalias: false,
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
        let saved_goto_cleanup_edges = std::mem::take(&mut self.goto_cleanup_edges);
        let saved_label_cleanup_states = std::mem::take(&mut self.label_cleanup_states);
        let saved_statement_expression_path = std::mem::take(&mut self.statement_expression_path);
        let saved_switch_labels = std::mem::take(&mut self.switch_labels);
        self.block_context = Some(BlockContext {
            deduce_result: return_type.is_none(),
            inferred_result: None,
            outer_names: names.clone(),
            outer_locals: locals.clone(),
            param_types: params
                .iter()
                .zip(thunk.params.iter().skip(1))
                .map(|((ty, _), value)| (*value, ty.clone()))
                .collect(),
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
        self.switch_labels.clear();
        let mut thunk_locals = HashMap::new();
        let built = self.build_stmt(
            thunk_id,
            &mut thunk,
            0,
            body,
            &mut thunk_names,
            &mut thunk_locals,
        );
        let labels_ok =
            built && self.finish_labels() && self.resolve_goto_cleanup_edges(&mut thunk);
        let end_block = self.current_block;
        let Some(context) = self.block_context.take() else {
            return None;
        };
        self.current_block = saved_block;
        self.control_targets = saved_controls;
        self.label_blocks = saved_labels;
        self.defined_labels = saved_defined_labels;
        self.goto_origins = saved_goto_origins;
        self.goto_cleanup_edges = saved_goto_cleanup_edges;
        self.label_cleanup_states = saved_label_cleanup_states;
        self.statement_expression_path = saved_statement_expression_path;
        self.switch_labels = saved_switch_labels;
        if !built || !labels_ok {
            return None;
        }
        let result_ty = thunk.signature.result;
        let literal_ty = self.intern_type(Type::Block(FunctionType {
            params: param_types,
            result: result_ty,
            result_ownership: ResultOwnership::Unspecified,
            variadic: false,
        }));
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
                if capture.byref {
                    address.clone()
                } else {
                    self.load_local_value(function_id, function, expr, address, capture.ty)?
                }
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

        let has_helpers = context
            .captures
            .iter()
            .any(|capture| capture.byref || capture.weak || capture.strong);
        let descriptor_ty = self.block_descriptor_type(has_helpers.then_some(block_param_ty));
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
        let mut descriptor_init = vec![GlobalItem::I64(0), GlobalItem::I64(size as u64)];
        if has_helpers {
            for copy in [true, false] {
                let helper =
                    self.block_capture_helper(seq, copy, block_param_ty, &context.captures, expr)?;
                descriptor_init.push(GlobalItem::Address(tuir::GlobalRef::Function(helper)));
            }
        }
        let descriptor_name = format!("__tuzo_block_descriptor_{seq}");
        self.module.globals.push(Global {
            data: GlobalData::Symbol(GlobalSymbol {
                name: descriptor_name,
                ty: descriptor_ty,
                linkage: Linkage::Internal,
                thread_local: false,
                align: None,
                init: descriptor_init,
            }),
            origin: origin.clone(),
        });
        let descriptor_global = self.module.globals.len() - 1;
        let isa_global = self.block_isa_global(block_param_ty, expr);

        let address = self.emit_alloca(function_id, function, literal_struct_ty, expr)?;
        let isa_ptr_ty = self.pointer_type(block_param_ty);
        let isa = self.emit_global_address(function_id, function, isa_global, isa_ptr_ty, expr)?;
        let isa = self.emit_ptr_cast(function_id, function, isa, block_param_ty, expr)?;
        self.store_block_field(
            function_id,
            function,
            &address,
            0,
            block_param_ty,
            isa,
            expr,
        )?;
        self.store_block_field(
            function_id,
            function,
            &address,
            1,
            1,
            Operand::I32(if has_helpers { 1 << 25 } else { 0 }),
            expr,
        )?;
        self.store_block_field(function_id, function, &address, 2, 1, Operand::I32(0), expr)?;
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
        for (index, (capture, value)) in context.captures.iter().zip(capture_values).enumerate() {
            if capture.weak {
                let object = self.object_pointer_type(expr.line, expr.col)?;
                let slot_ty = self.pointer_type(object);
                let unregister =
                    self.declare_external_call("tuzo_weakUnregister", vec![slot_ty], 0);
                // Clang CGBlocks.cpp::EmitBlockLiteral cleans up stack fields at the enclosing scope exit.
                let saved = std::mem::replace(&mut self.current_block, 0);
                let fields = (|| {
                    let storage = self.emit_field_address(
                        function_id,
                        function,
                        address.clone(),
                        5 + index,
                        capture.ty,
                        expr,
                    )?;
                    let slot =
                        self.emit_ptr_cast(function_id, function, storage.clone(), slot_ty, expr)?;
                    Some((storage, slot))
                })();
                self.current_block = saved;
                let (storage, slot) = fields?;
                self.store_weak_slot(function_id, function, storage, value, expr)?;
                self.scope_cleanups.push(ScopeCleanup {
                    function: function_id,
                    action: CleanupAction::WeakCapture { unregister, slot },
                });
            } else {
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
        let address =
            self.emit_field_address(function_id, function, base.clone(), field, field_ty, expr)?;
        self.emit_store(function_id, function, address, value, expr);
        Some(())
    }

    fn block_byref_target_kind(
        &self,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<(bool, bool)> {
        let AstExprData::VarRef { name, .. } = &without_parens(expr).data else {
            return None;
        };
        if let Some((address, _)) = locals.get(name) {
            return self.block_byref_cell_kind(address);
        }
        if self.is_block_free_name(names, locals, name) {
            return self.block_free_byref_kind(name);
        }
        None
    }

    fn is_block_byref_target(
        &self,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> bool {
        match &without_parens(expr).data {
            AstExprData::Subscript { object, key } => {
                self.is_block_byref_array(object, names, locals)
                    || self.is_block_byref_array(key, names, locals)
            }
            _ => self.block_byref_var_type(expr, names, locals).is_some(),
        }
    }

    fn is_block_byref_array(
        &self,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> bool {
        self.block_byref_var_type(expr, names, locals)
            .is_some_and(|ty| matches!(self.module.types[ty], Type::Array { .. }))
    }

    fn block_byref_var_type(
        &self,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<usize> {
        let AstExprData::VarRef { name, .. } = &without_parens(expr).data else {
            return None;
        };
        if let Some((address, ty)) = locals.get(name) {
            return self.is_block_byref_cell(address).then_some(*ty);
        }
        (self.is_block_free_name(names, locals, name) && self.block_free_is_byref(name))
            .then(|| self.block_free_type(name))
            .flatten()
    }

    fn block_free_is_byref(&self, name: &str) -> bool {
        self.block_free_byref_kind(name).is_some()
    }

    fn block_free_byref_kind(&self, name: &str) -> Option<(bool, bool)> {
        let context = self.block_context.as_ref()?;
        if context.outer_names.contains_key(name) {
            return None;
        }
        self.block_byref_cell_kind(&context.outer_locals.get(name)?.0)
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
        let byref = self.block_free_is_byref(name);
        let weak = !byref
            && self.block_context.as_ref().is_some_and(|context| {
                !context.outer_names.contains_key(name)
                    && context
                        .outer_locals
                        .get(name)
                        .is_some_and(|(address, _)| self.is_weak_local_storage(address))
            });
        let strong = self.local_arc
            && !self.noarc_region
            && !byref
            && !weak
            && self
                .block_context
                .as_ref()
                .and_then(|context| {
                    context
                        .outer_names
                        .get(name)
                        .map(|value| self.module.values[*value].ty)
                        .or_else(|| context.outer_locals.get(name).map(|(_, ty)| *ty))
                })
                .is_some_and(|ty| self.is_object_pointer(ty));
        let (offset, ty, base, base_ty) = {
            let Some(context) = self.block_context.as_mut() else {
                return None;
            };
            if let Some(index) = context.capture_index.get(name) {
                let capture = &context.captures[*index];
                (
                    capture.offset,
                    capture.ty,
                    context.block_param,
                    context.block_param_ty,
                )
            } else {
                let ty = if let Some(value) = context.outer_names.get(name) {
                    self.module.values[*value].ty
                } else if let Some((address, ty)) = context.outer_locals.get(name) {
                    if matches!(address, Operand::Value(id) if self.variable_arrays.contains_key(id))
                    {
                        self.error(
                            expr.line,
                            expr.col,
                            "capturing a variable-length array is outside the TUIR slice",
                        );
                        return None;
                    }
                    *ty
                } else {
                    return None;
                };
                if matches!(self.module.types[ty], Type::Pointer(row) if self.variable_rows.contains_key(&row))
                {
                    self.error(
                        expr.line,
                        expr.col,
                        "capturing a variable-length array pointer is outside the TUIR slice",
                    );
                    return None;
                }
                let supported = match self.module.types.get(ty) {
                    Some(
                        Type::I32
                        | Type::I8
                        | Type::Bool
                        | Type::Pointer(_)
                        | Type::Function(_)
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
                    Some(Type::Array { .. }) if byref => true,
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
                let ty = if byref { context.block_param_ty } else { ty };
                let (_, capture_align) = block_capture_size_align(&self.module.types[ty])?;
                let mut offset = 32;
                for capture in &context.captures {
                    let (size, align) = block_capture_size_align(&self.module.types[capture.ty])?;
                    offset = (offset + align - 1) / align * align + size;
                }
                offset = (offset + capture_align - 1) / capture_align * capture_align;
                let index = context.captures.len();
                context.captures.push(BlockCapture {
                    name: name.to_string(),
                    ty,
                    offset,
                    byref,
                    weak,
                    strong,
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
        function.blocks[block]
            .instructions
            .push(Instruction::PtrOffset {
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
        let call_entry = self.current_block;
        let mut cleanups = Vec::new();
        let mut failures = Vec::new();
        let callee = if let Some(callee) = callee {
            let value = self.build_expr(function_id, function, callee, names, locals)?;
            self.guard_call_arg(function_id, function, callee, &cleanups, &mut failures)?;
            value
        } else if let Some(value) = names.get(name) {
            Operand::Value(*value)
        } else if let Some((address, ty)) = locals.get(name) {
            self.load_local_value(function_id, function, expr, address, *ty)?
        } else if self.is_block_free_name(names, locals, name) {
            self.block_capture_operand(function_id, function, expr, name)?
        } else if self.globals.contains_key(name) {
            let reference = AstExpr {
                kind: ast::AstExprKind::VarRef,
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
                self.error(expr.line, expr.col, cst::i18n::tuir_call_callee_value());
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
        let fixed = signature.params.len();
        if args.len() < fixed || (!signature.variadic && args.len() != fixed) {
            let expected = if signature.variadic {
                format!("at least {fixed}")
            } else {
                fixed.to_string()
            };
            self.error(
                expr.line,
                expr.col,
                format!("call expects {expected} arguments, got {}", args.len()),
            );
            return None;
        }
        let mut operands = Vec::with_capacity(args.len());
        for (index, arg) in args.iter().enumerate() {
            let value = self.build_borrowing_call_arg(
                function_id,
                function,
                arg,
                names,
                locals,
                &mut cleanups,
                &mut failures,
            )?;
            self.guard_call_arg(function_id, function, arg, &cleanups, &mut failures)?;
            operands.push(match signature.params.get(index) {
                Some(target) => self.convert(function_id, function, value, *target, arg)?,
                None => self.promote_vararg(function_id, function, value, arg)?,
            });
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
        function.blocks[block].instructions.push(if indirect {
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
        let owned = self.local_arc
            && !self.noarc_region
            && signature.result_ownership == ResultOwnership::Retained;
        self.finish_call_args(
            function_id,
            function,
            expr,
            &cleanups,
            failures,
            call_entry,
            if discard {
                None
            } else {
                result.map(Operand::Value)
            },
            owned,
        )
    }

    fn type_id(&mut self, ty: Option<&AstType>, line: usize, col: usize) -> Option<usize> {
        self.type_id_in(ty, line, col, false)
    }

    fn alignment_type_id(
        &mut self,
        ty: &AstType,
        line: usize,
        col: usize,
        scope: ConstantScope<'_>,
    ) -> Option<usize> {
        let normalized = if ty.is_array {
            self.resolve_array_bounds(ty, scope, ArrayBounds::Alignment)?
                .0
        } else {
            None
        };
        let ty = normalized.as_ref().unwrap_or(ty);
        let layout_type = if self.array_has_vla_element(ty) {
            std::iter::successors(Some(ty), |ty| ty.subtype.as_deref()).find(|ty| !ty.is_array)?
        } else {
            ty
        };
        let mut source = self.layout_type_id(layout_type, line, col)?;
        while let Some(&(element, _)) = self.variable_rows.get(&source) {
            source = element;
        }
        Some(source)
    }

    fn layout_type_id(&mut self, ty: &AstType, line: usize, col: usize) -> Option<usize> {
        if let Some((id, _)) = self.local_typedef(ty) {
            return Some(id);
        }
        let mut resolved = ty;
        let mut seen = HashSet::new();
        loop {
            if resolved.is_array {
                let resolved = resolved.clone();
                return self.field_type_id(&resolved, line, col, false);
            }
            if resolved.prim != TypePrim::Named
                || resolved.is_pointer
                || resolved.is_struct
                || resolved.is_atomic
                || resolved.is_atomic_type
                || resolved.typeof_type.is_some()
                || resolved.typeof_expr.is_some()
                || resolved.is_volatile
            {
                break;
            }
            let Some(name) = resolved.name.as_deref() else {
                break;
            };
            if self.capability_typedefs.contains_key(name) {
                break;
            }
            if !seen.insert(name) {
                self.error(line, col, cst::i18n::tuir_layout_typedef_cycle());
                return None;
            }
            let Some(alias) = self.typedefs.get(name) else {
                break;
            };
            resolved = alias;
        }
        self.storage_type_id(ty, line, col)
    }

    fn storage_type_id(&mut self, ty: &AstType, line: usize, col: usize) -> Option<usize> {
        if !(ty.is_atomic || ty.is_atomic_type) {
            if self.local_typedef(ty).is_some() {
                return self.type_id(Some(ty), line, col);
            }
            let mut current = ty.clone();
            let mut seen = HashSet::new();
            while current.prim == TypePrim::Named && !current.is_pointer && !current.is_struct {
                let Some(name) = current.name.as_deref() else {
                    break;
                };
                if self.capability_typedefs.contains_key(name) {
                    break;
                }
                if !seen.insert(name.to_owned()) {
                    self.error(line, col, cst::i18n::tuir_object_typedef_cycle());
                    return None;
                }
                let Some(alias) = self.typedefs.get(name) else {
                    break;
                };
                let mut alias = alias.clone();
                alias.is_const |= current.is_const;
                alias.is_volatile |= current.is_volatile;
                if alias.is_atomic || alias.is_atomic_type {
                    return self.storage_type_id(&alias, line, col);
                }
                current = alias;
            }
            return self.type_id(Some(ty), line, col);
        }
        let element = if ty.is_atomic_type {
            ty.subtype.as_deref()?.clone()
        } else {
            let mut element = ty.clone();
            element.is_atomic = false;
            element
        };
        let mut element = element;
        if !self.emit_c && !ty.is_atomic_type {
            element.is_volatile = false;
        }
        if ty.is_const
            || (self.emit_c && ty.is_volatile)
            || ty.is_array
            || element.is_const
            || self.type_is_volatile(&element)
        {
            self.error(
                line,
                col,
                "qualified or array `_Atomic` storage is outside the TUIR C5c slice",
            );
            return None;
        }
        let element = self.type_id(Some(&element), line, col)?;
        if !self.module.atomic_element_supported(element) {
            self.error(
                line,
                col,
                "unsupported `_Atomic` element type in the TUIR C5c slice",
            );
            return None;
        }
        Some(self.intern_type(Type::Atomic(element)))
    }

    /// `opaque_ok` allows a pointer to a declared-but-unmodeled struct (`FILE *`).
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
        if let Some(operand) = ty.typeof_type.as_deref() {
            if ty.is_pointer || ty.is_array || ty.is_atomic || ty.is_volatile {
                self.error(
                    line,
                    col,
                    "derived or named type operands of `typeof` are outside the TUIR slice",
                );
                return None;
            }
            let mut resolved = operand.clone();
            if resolved.is_atomic || resolved.is_atomic_type {
                let id = self.storage_type_id(&resolved, line, col)?;
                return Some(if ty.typeof_unqual {
                    self.module.atomic_element(id).unwrap_or(id)
                } else {
                    id
                });
            }
            if ty.typeof_unqual {
                resolved.is_const = false;
                resolved.is_volatile = false;
                resolved.is_restrict = false;
            }
            if resolved.is_array {
                return self.object_type_id(&resolved, None, line, col);
            }
            return self.type_id_in(Some(&resolved), line, col, opaque_ok);
        }
        if let Some(capability) = type_flag_capability(ty)
            .or_else(|| (self.emit_c && ty.is_volatile).then(|| "volatile".into()))
        {
            self.error(
                line,
                col,
                format!("`{capability}` is outside the TUIR C5 capability fence"),
            );
            return None;
        }
        if ty.is_nullptr_t
            || (!ty.is_pointer
                && !ty.is_array
                && ty
                    .typeof_expr
                    .as_deref()
                    .is_some_and(|expr| without_parens(expr).kind == AstExprKind::Nullptr))
        {
            return Some(self.intern_type(Type::Nullptr));
        }
        if !ty.is_pointer
            && !ty.is_array
            && ty.tag == TagKind::None
            && ty.name.as_deref() == Some("NPTaskOutcome")
        {
            let [payload] = ty.type_args.as_slice() else {
                self.error(line, col, "NPTaskOutcome requires one payload type");
                return None;
            };
            if self.emit_c {
                self.error(line, col, "NPTaskOutcome requires the TUIR LLVM backend");
                return None;
            }
            let payload_id = self.type_id(Some(payload), line, col)?;
            let supported = match &self.module.types[payload_id] {
                Type::Void | Type::Pointer(_) => true,
                value if value.is_integer() || *value == Type::Bool => {
                    tuir::type_size_align(&self.module, payload_id, self.data_model)
                        .is_some_and(|(size, _)| size <= std::mem::size_of::<usize>() as u64)
                }
                _ => false,
            };
            if !supported {
                self.error(line, col, "Outcome payload must be void, a word-sized integer, or a pointer");
                return None;
            }
            let kind = self.intern_type(Type::CInt);
            let value = if self.module.types[payload_id] == Type::Void {
                self.i8_type()?
            } else {
                payload_id
            };
            // Outcome carries an opaque runtime object even without a source class model.
            let exception = if self.objects.is_none() {
                let root = self.intern_type(Type::Opaque("class NPObject".into()));
                self.pointer_type(root)
            } else {
                self.type_id(Some(&AstType::new(TypePrim::Id)), line, col)?
            };
            return Some(self.intern_type(Type::Struct {
                name: format!("__tuzo_outcome_{payload_id}"),
                is_union: false,
                packed: false,
                align: None,
                fields: [("kind", kind), ("value", value), ("exception", exception), ("owner", exception)]
                    .into_iter()
                    .map(|(name, ty)| StructField {
                        name: name.into(),
                        ty,
                        bit_width: None,
                        align: None,
                    })
                    .collect(),
            }));
        }
        if ty.is_pointer
            && ty.name.as_deref() == Some("NPTask")
            && ty
                .subtype
                .as_deref()
                .is_none_or(|base| !base.is_pointer && !base.is_array)
        {
            let task = self.struct_type_id("NPTask", line, col, true)?;
            return Some(self.intern_type(Type::Pointer(task)));
        }
        if let Some((id, _)) = self.local_typedef(ty) {
            return Some(id);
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
        if !ty.is_pointer && ty.is_struct {
            if let Some(name) = ty.name.as_deref() {
                let declared = self.local_enum_scopes.iter().rev().find_map(|scope| {
                    scope
                        .record_tags
                        .get(name)
                        .map(|(_, union)| {
                            if *union {
                                TagKind::Union
                            } else {
                                TagKind::Struct
                            }
                        })
                        .or_else(|| scope.tags.contains_key(name).then_some(TagKind::Enum))
                });
                if declared.is_some_and(|kind| kind != ty.tag) {
                    self.error(
                        line,
                        col,
                        format!("record tag `{name}` used with a different kind"),
                    );
                    return None;
                }
            }
        }
        if ty.tag == TagKind::Enum && !ty.is_pointer {
            let Some(name) = ty.name.as_deref() else {
                self.error(line, col, "anonymous enum types are outside the TUIR slice");
                return None;
            };
            let info = self
                .local_enum_scopes
                .iter()
                .rev()
                .find_map(|scope| scope.tags.get(name));
            let Some(info) = info.or_else(|| self.enums.get(name)).cloned() else {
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
                if name == "bool" && !self.typedefs.contains_key(name) {
                    return Some(self.intern_type(Type::Bool));
                }
                if matches!(
                    name.as_str(),
                    "va_list" | "__darwin_va_list" | "__builtin_va_list"
                ) {
                    return Some(self.intern_type(Type::VaList));
                }
                if let Some(capability) = self.capability_typedefs.get(name).cloned() {
                    // Main-unit typedefs already reported at registration;
                    // a header typedef reports at its first use (C5a).
                    if !capability.eager {
                        self.error(
                            line,
                            col,
                            format!(
                                "type `{name}` requires `{}`, which is outside the TUIR C5 capability fence (declared at {})",
                                capability.capability, capability.declared_at
                            ),
                        );
                    }
                    return None;
                }
                if !ty.is_struct {
                    if let Some(alias) = self.typedefs.get(name).cloned() {
                        let scopes = std::mem::take(&mut self.local_enum_scopes);
                        let resolved = self.type_id_in(Some(&alias), line, col, opaque_ok);
                        self.local_enum_scopes = scopes;
                        return resolved;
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
                result_ownership: ResultOwnership::Unspecified,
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
            let ty = ty.clone();
            return self.field_type_id(&ty, line, col, false);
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
                self.error(line, col, cst::i18n::tuir_pointer_pointee_type());
                return None;
            };
            if self.local_typedef(pointee).is_some() && !pointee.is_atomic {
                let pointee = self.type_id_in(Some(pointee), line, col, true)?;
                return Some(self.pointer_type(pointee));
            }
            let mut resolved_pointee = pointee;
            let mut seen = HashSet::new();
            while resolved_pointee.prim == TypePrim::Named
                && !resolved_pointee.is_pointer
                && !resolved_pointee.is_struct
                && !resolved_pointee.is_array
            {
                let Some(name) = resolved_pointee.name.as_deref() else {
                    break;
                };
                if self.capability_typedefs.contains_key(name) {
                    break;
                }
                if !seen.insert(name.to_owned()) {
                    self.error(line, col, cst::i18n::tuir_array_pointer_typedef_cycle());
                    return None;
                }
                let Some(alias) = self.typedefs.get(name) else {
                    break;
                };
                resolved_pointee = alias;
            }
            let pointee = if !self.emit_c
                && (resolved_pointee.is_atomic || resolved_pointee.is_atomic_type)
            {
                self.storage_type_id(pointee, line, col)?
            } else if resolved_pointee.is_array {
                let resolved_pointee = resolved_pointee.clone();
                self.field_type_id(&resolved_pointee, line, col, false)?
            } else {
                self.type_id_in(Some(pointee), line, col, true)?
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
        if ty.is_bitint {
            return Some(self.intern_type(Type::BitInt {
                bits: ty.bitint_width?,
                unsigned: ty.is_unsigned,
            }));
        }
        if ty.is_complex {
            if self.emit_c {
                self.error(line, col, cst::i18n::tuir_complex_llvm_required());
                return None;
            }
            // clang/lib/Basic/Targets/AArch64.cpp, DarwinAArch64TargetInfo:
            // long double has binary64 storage but retains its C type identity.
            let component = self.intern_type(match ty.prim {
                TypePrim::Float => Type::CFloat,
                TypePrim::Double if ty.is_long_double => Type::CLongDouble,
                TypePrim::Double => Type::CDouble,
                _ => unreachable!(),
            });
            return Some(self.intern_type(Type::Complex(component)));
        }
        match ty.prim {
            TypePrim::Void => Some(0),
            TypePrim::Bool => Some(self.intern_type(Type::Bool)),
            TypePrim::Char => Some(self.intern_type(if ty.is_unsigned {
                Type::CUChar
            } else if ty.is_signed_char {
                Type::CSChar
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
            TypePrim::Double
                if ty.is_long_double && (self.data_model.aapcs64 || self.data_model.long_double_x87) =>
            {
                Some(self.intern_type(Type::CLongDouble))
            }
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
        let mut params = Vec::new();
        let mut param = ty.block_params.as_deref();
        while let Some(current) = param {
            params.push(self.type_id(Some(current), line, col)?);
            param = current.next.as_deref();
        }
        if params.len() == 1 && self.module.types.get(params[0]) == Some(&Type::Void) {
            params.clear();
        }
        let mut result_ownership = ResultOwnership::Unspecified;
        for attribute in &ty.attributes {
            let Some(next) = result_ownership_attribute(attribute) else {
                continue;
            };
            if !self.is_object_pointer(result) {
                self.error(line, col, cst::i18n::tuir_arc_return_type());
                return None;
            }
            let Some(merged) = result_ownership.merge(next) else {
                self.error(
                    line,
                    col,
                    "conflicting ARC return conventions on function pointer type",
                );
                return None;
            };
            result_ownership = merged;
        }
        Some(self.intern_type(Type::Function(FunctionType {
            params,
            result,
            result_ownership,
            variadic: ty.is_variadic,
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
                id = if self.emit_c {
                    self.type_id(Some(current), line, col)?
                } else {
                    self.storage_type_id(current, line, col)?
                };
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
            // Clang SemaType.cpp, Sema::BuildArrayType: classify a bound by its checked integer value, not its spelling.
            let length = if let Some(bound) = current.array_bound.as_deref() {
                self.constexpr_integer_operands(bound, None)
                    .then(|| self.constant_int(bound))
                    .flatten()
            } else if current.array_size_name.is_none() {
                Some(i64::from(current.array_size))
            } else {
                None
            };
            let Some(length) = length.filter(|&length| length > 0) else {
                self.error(
                    line,
                    col,
                    "array length must be a positive integer constant expression in the TUIR array slice",
                );
                return None;
            };
            let length = length as u64;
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
                    length,
                });
                for length in nodes {
                    id = self.intern_type(Type::Array {
                        element: id,
                        length,
                    });
                }
                return Some(id);
            }
            nodes.push(length);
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
        if let Some(canonical) = self
            .local_enum_scopes
            .iter()
            .rev()
            .find_map(|scope| scope.record_tags.get(name))
            .map(|(canonical, _)| canonical.clone())
        {
            return self.resolve_record_layout(canonical, line, col, opaque_ok);
        }
        let canonical = self
            .struct_aliases
            .get(name)
            .cloned()
            .unwrap_or_else(|| name.to_string());
        // A file-scope record's fields bind in its declaration scope.
        let scopes = std::mem::take(&mut self.local_enum_scopes);
        let resolved = self.resolve_record_layout(canonical, line, col, opaque_ok);
        self.local_enum_scopes = scopes;
        resolved
    }

    fn resolve_record_layout(
        &mut self,
        canonical: String,
        line: usize,
        col: usize,
        opaque_ok: bool,
    ) -> Option<usize> {
        if let Some(id) = self.struct_ids.get(&canonical) {
            return Some(*id);
        }
        if self
            .struct_in_progress
            .iter()
            .any(|entry| entry == &canonical)
        {
            // Clang CodeGenTypes.cpp ConvertRecordDeclType preserves identity through completion.
            if opaque_ok && (!self.emit_c || self.header_struct_tags.contains(&canonical)) {
                return Some(self.opaque_type(&canonical));
            }
            self.error(
                line,
                col,
                format!("recursive struct `{canonical}` is outside the TUIR struct slice"),
            );
            return None;
        }
        let Some(def) = self.structs.get(&canonical).cloned() else {
            if opaque_ok && (!self.emit_c || self.header_struct_tags.contains(&canonical)) {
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
            StructDef::Incomplete if opaque_ok && !self.emit_c => {
                return Some(self.opaque_type(&canonical));
            }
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
                        | Type::BitInt { .. }
                        | Type::Atomic(_)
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
                && !self.module.types.get(ty).is_some_and(|ty| {
                    ty.is_integer()
                        || ty.is_float()
                        || matches!(
                            ty,
                            Type::Pointer(_) | Type::Struct { .. } | Type::Array { .. }
                        )
                })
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
        // Clang CodeGenTypes.cpp ConvertRecordDeclType completes the same record identity regardless of declaration origin.
        let forward_id = if self.emit_c {
            None
        } else {
            self.module
                .types
                .iter()
                .position(|candidate| matches!(candidate, Type::Opaque(name) if name == &canonical))
        };
        let id = if let Some(id) = forward_id {
            self.module.types[id] = struct_type;
            id
        } else {
            self.intern_type(struct_type)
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
            Type::BitInt { bits, .. } => Some(u64::from(*bits)),
            Type::I32 | Type::CInt | Type::CUInt => Some(32),
            Type::I64 | Type::CLong | Type::CULong | Type::CLongLong | Type::CULongLong => Some(64),
            _ => None,
        }
    }

    fn error(&mut self, line: usize, column: usize, message: impl Into<cst::Message>) {
        let origin = self.origin(line, column);
        let mut message = message.into();
        if let Some(context) = self.header_static_stack.last() {
            message.append(&cst::i18n::tuir_header_static_context(
                &context.name,
                &context.reference.file,
                context.reference.line,
                context.reference.column,
            ));
        }
        let (message, chinese_message) = message.into_parts();
        self.errors.push(BuildError {
            file: origin.file,
            line: origin.line as usize,
            column: origin.column as usize,
            message,
            chinese_message,
        });
    }
}

/// The integer type an enum must be represented by when it has no C23 fixed
/// underlying type. Values the parser could not fold do not participate, so a
/// `sizeof`-dependent enumerator cannot silently narrow the others.
fn enum_common_type(values: &[AstExpr]) -> Type {
    let folded: Vec<i128> = values
        .iter()
        .filter_map(|value| match &value.data {
            AstExprData::Int(value) => Some(i128::from(*value)),
            _ => None,
        })
        .collect();
    enum_constant_type(&folded)
}

/// C23 6.7.2.2 common type of an enum without a fixed underlying type: `int`
/// when every enumerator fits, `unsigned` when only the unsigned range does,
/// otherwise `long` (every TUIR target is LP64).
fn enum_constant_type(values: &[i128]) -> Type {
    if values.iter().all(|value| i32::try_from(*value).is_ok()) {
        Type::CInt
    } else if values.iter().all(|value| u32::try_from(*value).is_ok()) {
        Type::CUInt
    } else if values.iter().all(|value| i64::try_from(*value).is_ok()) {
        Type::CLong
    } else if values.iter().all(|value| u64::try_from(*value).is_ok()) {
        Type::CULong
    } else {
        Type::CLongLong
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

fn stmt_has_array_bound(stmt: &AstStmt) -> bool {
    match &stmt.data {
        AstStmtData::Expr(expr) => expr_has_sizeof_bound(expr),
        AstStmtData::Compound(stmts) => stmts.iter().any(stmt_has_array_bound),
        AstStmtData::If { cond, then, else_ } => {
            expr_has_sizeof_bound(cond)
                || stmt_has_array_bound(then)
                || else_.as_deref().is_some_and(stmt_has_array_bound)
        }
        AstStmtData::Switch { expr, body }
        | AstStmtData::While { cond: expr, body }
        | AstStmtData::Do { cond: expr, body }
        | AstStmtData::ForIn {
            collection: expr,
            body,
            ..
        }
        | AstStmtData::Synchronized { lock: expr, body } => {
            expr_has_sizeof_bound(expr) || stmt_has_array_bound(body)
        }
        AstStmtData::For {
            init,
            cond,
            incr,
            body,
        } => {
            init.as_deref().is_some_and(stmt_has_array_bound)
                || cond.as_deref().is_some_and(expr_has_sizeof_bound)
                || incr.as_deref().is_some_and(expr_has_sizeof_bound)
                || stmt_has_array_bound(body)
        }
        AstStmtData::Case { body, .. }
        | AstStmtData::Default(body)
        | AstStmtData::Catch { body, .. }
        | AstStmtData::Finally(body)
        | AstStmtData::Autoreleasepool(body)
        | AstStmtData::NoArc(body)
        | AstStmtData::Defer(body) => stmt_has_array_bound(body),
        AstStmtData::Try {
            try_block,
            catches,
            finally_block,
        } => {
            stmt_has_array_bound(try_block)
                || catches.iter().any(stmt_has_array_bound)
                || finally_block.as_deref().is_some_and(stmt_has_array_bound)
        }
        AstStmtData::Return(expr) | AstStmtData::Throw(expr) => {
            expr.as_deref().is_some_and(expr_has_sizeof_bound)
        }
        AstStmtData::Attributed { statement, .. } => {
            statement.as_deref().is_some_and(stmt_has_array_bound)
        }
        AstStmtData::Asm {
            outputs, inputs, ..
        } => outputs
            .iter()
            .chain(inputs)
            .any(|operand| expr_has_sizeof_bound(&operand.expr)),
        AstStmtData::Decl(decl) => {
            let mut current = Some(decl);
            while let Some(decl) = current {
                if let AstDeclData::Typedef { aliased_type, .. } = &decl.data {
                    return aliased_type
                        .as_deref()
                        .is_some_and(|ty| array_bound_matches(ty, |_| true));
                }
                let AstDeclData::Variable {
                    var_type,
                    init,
                    next,
                    ..
                } = &decl.data
                else {
                    break;
                };
                if init.as_deref().is_some_and(expr_has_sizeof_bound)
                    || var_type
                        .as_deref()
                        .is_some_and(|ty| array_bound_matches(ty, |_| true))
                {
                    return true;
                }
                current = next.as_deref();
            }
            false
        }
        _ => false,
    }
}

fn array_bound_matches(mut ty: &AstType, predicate: impl Fn(&AstExpr) -> bool) -> bool {
    loop {
        if ty.array_bound.as_deref().is_some_and(&predicate) {
            return true;
        }
        let Some(subtype) = ty.subtype.as_deref() else {
            return false;
        };
        ty = subtype;
    }
}

fn expr_has_sizeof_bound(expr: &AstExpr) -> bool {
    match &expr.data {
        AstExprData::Sizeof {
            type_expr,
            expr: None,
        } if type_expr.is_array => array_bound_matches(type_expr, |_| true),
        AstExprData::Sizeof {
            expr: Some(inner), ..
        }
        | AstExprData::IvarRef { obj: inner, .. }
        | AstExprData::PropRef { obj: inner, .. }
        | AstExprData::Unary { operand: inner, .. }
        | AstExprData::Cast { expr: inner, .. }
        | AstExprData::DesignatedInit { expr: inner, .. }
        | AstExprData::Await { inner, .. }
        | AstExprData::Boxed(inner)
        | AstExprData::Paren(inner) => expr_has_sizeof_bound(inner),
        AstExprData::Binary { left, right, .. }
        | AstExprData::Assign {
            target: left,
            value: right,
        }
        | AstExprData::Subscript {
            object: left,
            key: right,
        } => expr_has_sizeof_bound(left) || expr_has_sizeof_bound(right),
        AstExprData::FuncCall { callee, args, .. } => {
            callee.as_deref().is_some_and(expr_has_sizeof_bound)
                || args.iter().any(expr_has_sizeof_bound)
        }
        AstExprData::MsgSend { receiver, args, .. } => {
            expr_has_sizeof_bound(receiver) || args.iter().any(expr_has_sizeof_bound)
        }
        AstExprData::ArrayLit(items) | AstExprData::InitList(items) | AstExprData::Comma(items) => {
            items.iter().any(expr_has_sizeof_bound)
        }
        AstExprData::DictLit { keys, values } => {
            keys.iter().chain(values).any(expr_has_sizeof_bound)
        }
        AstExprData::Ternary { cond, then, else_ } => {
            expr_has_sizeof_bound(cond)
                || expr_has_sizeof_bound(then)
                || expr_has_sizeof_bound(else_)
        }
        AstExprData::StmtExpr(stmts) => stmts.iter().any(stmt_has_array_bound),
        AstExprData::Generic { assocs, .. } => assocs
            .iter()
            .any(|assoc| expr_has_sizeof_bound(&assoc.expr)),
        _ => false,
    }
}

fn stmt_written_params(stmt: &AstStmt) -> HashSet<String> {
    let mut written = HashSet::new();
    stmt_collect_written(stmt, &mut written);
    written
}

fn written_var_target(expr: &AstExpr, written: &mut HashSet<String>) {
    match &expr.data {
        AstExprData::VarRef { name, .. } => {
            written.insert(name.clone());
        }
        AstExprData::Paren(inner) => written_var_target(inner, written),
        _ => {}
    }
}

fn stmt_collect_written(stmt: &AstStmt, written: &mut HashSet<String>) {
    match &stmt.data {
        AstStmtData::Expr(expr) => expr_collect_written(expr, written),
        AstStmtData::Compound(stmts) => {
            for stmt in stmts {
                stmt_collect_written(stmt, written);
            }
        }
        AstStmtData::If { cond, then, else_ } => {
            expr_collect_written(cond, written);
            stmt_collect_written(then, written);
            if let Some(else_) = else_ {
                stmt_collect_written(else_, written);
            }
        }
        AstStmtData::Switch { expr, body }
        | AstStmtData::While { cond: expr, body }
        | AstStmtData::Do { cond: expr, body }
        | AstStmtData::Synchronized { lock: expr, body } => {
            expr_collect_written(expr, written);
            stmt_collect_written(body, written);
        }
        AstStmtData::For {
            init,
            cond,
            incr,
            body,
        } => {
            if let Some(init) = init {
                stmt_collect_written(init, written);
            }
            if let Some(cond) = cond {
                expr_collect_written(cond, written);
            }
            if let Some(incr) = incr {
                expr_collect_written(incr, written);
            }
            stmt_collect_written(body, written);
        }
        AstStmtData::ForIn {
            collection, body, ..
        } => {
            expr_collect_written(collection, written);
            stmt_collect_written(body, written);
        }
        AstStmtData::Case { value, body } => {
            expr_collect_written(value, written);
            stmt_collect_written(body, written);
        }
        AstStmtData::Default(body)
        | AstStmtData::Catch { body, .. }
        | AstStmtData::Finally(body)
        | AstStmtData::Autoreleasepool(body)
        | AstStmtData::NoArc(body)
        | AstStmtData::Defer(body) => stmt_collect_written(body, written),
        AstStmtData::SwitchPat {
            expr,
            arms,
            default_body,
            ..
        } => {
            expr_collect_written(expr, written);
            for arm in arms {
                match &arm.pattern {
                    AstPattern::Const(value) | AstPattern::Cond(value) => {
                        expr_collect_written(value, written);
                    }
                    AstPattern::Bind { .. } => {}
                }
                if let Some(guard) = &arm.guard {
                    expr_collect_written(guard, written);
                }
                stmt_collect_written(&arm.body, written);
            }
            if let Some(body) = default_body {
                stmt_collect_written(body, written);
            }
        }
        AstStmtData::Return(expr) | AstStmtData::Throw(expr) => {
            if let Some(expr) = expr {
                expr_collect_written(expr, written);
            }
        }
        AstStmtData::Try {
            try_block,
            catches,
            finally_block,
        } => {
            stmt_collect_written(try_block, written);
            for catch in catches {
                stmt_collect_written(catch, written);
            }
            if let Some(finally_block) = finally_block {
                stmt_collect_written(finally_block, written);
            }
        }
        AstStmtData::Attributed { statement, .. } => {
            if let Some(statement) = statement {
                stmt_collect_written(statement, written);
            }
        }
        AstStmtData::Asm {
            outputs, inputs, ..
        } => {
            for operand in outputs {
                written_var_target(&operand.expr, written);
                expr_collect_written(&operand.expr, written);
            }
            for operand in inputs {
                expr_collect_written(&operand.expr, written);
            }
        }
        AstStmtData::Decl(decl) => {
            let mut current = Some(decl);
            while let Some(decl) = current {
                let AstDeclData::Variable { init, next, .. } = &decl.data else {
                    break;
                };
                if let Some(init) = init {
                    expr_collect_written(init, written);
                }
                current = next.as_deref();
            }
        }
        _ => {}
    }
}

fn expr_collect_written(expr: &AstExpr, written: &mut HashSet<String>) {
    match &expr.data {
        AstExprData::Assign { target, value } => {
            written_var_target(target, written);
            expr_collect_written(target, written);
            expr_collect_written(value, written);
        }
        AstExprData::Binary { op, left, right } => {
            if (100..=109).contains(op) {
                written_var_target(left, written);
            }
            expr_collect_written(left, written);
            expr_collect_written(right, written);
        }
        AstExprData::Unary { op, operand, .. } => {
            if matches!(op, 1 | 2 | 4) {
                written_var_target(operand, written);
            }
            expr_collect_written(operand, written);
        }
        AstExprData::IvarRef { obj, .. } | AstExprData::PropRef { obj, .. } => {
            expr_collect_written(obj, written);
        }
        AstExprData::MsgSend { receiver, args, .. } => {
            expr_collect_written(receiver, written);
            for arg in args {
                expr_collect_written(arg, written);
            }
        }
        AstExprData::FuncCall { callee, args, .. } => {
            if let Some(callee) = callee {
                expr_collect_written(callee, written);
            }
            for arg in args {
                expr_collect_written(arg, written);
            }
        }
        AstExprData::Cast { expr, .. }
        | AstExprData::Await { inner: expr, .. }
        | AstExprData::Boxed(expr)
        | AstExprData::Paren(expr) => expr_collect_written(expr, written),
        AstExprData::Subscript { object, key } => {
            expr_collect_written(object, written);
            expr_collect_written(key, written);
        }
        AstExprData::Sizeof { expr, .. } => {
            if let Some(expr) = expr {
                expr_collect_written(expr, written);
            }
        }
        AstExprData::ArrayLit(items) | AstExprData::InitList(items) | AstExprData::Comma(items) => {
            for item in items {
                expr_collect_written(item, written);
            }
        }
        AstExprData::DesignatedInit { designators, expr } => {
            for designator in designators {
                if let AstDesignator::Index(key) = designator {
                    expr_collect_written(key, written);
                }
            }
            expr_collect_written(expr, written);
        }
        AstExprData::DictLit { keys, values } => {
            for key in keys {
                expr_collect_written(key, written);
            }
            for value in values {
                expr_collect_written(value, written);
            }
        }
        AstExprData::Ternary { cond, then, else_ } => {
            expr_collect_written(cond, written);
            expr_collect_written(then, written);
            expr_collect_written(else_, written);
        }
        AstExprData::StmtExpr(stmts) => {
            for stmt in stmts {
                stmt_collect_written(stmt, written);
            }
        }
        AstExprData::Generic { control, assocs } => {
            expr_collect_written(control, written);
            for assoc in assocs {
                expr_collect_written(&assoc.expr, written);
            }
        }
        // A block literal introduces its own parameter scope; writes there
        // are not writes to the enclosing function's parameters.
        AstExprData::Block { .. } => {}
        _ => {}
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

/// A stable textual shape for a header signature, used only to detect two
/// header `static` definitions of one name that C would reject as a
/// redefinition (C5b). Qualifiers are included: a stricter comparison can only
/// reject a pair the program should not contain anyway.
fn header_signature_fingerprint(
    return_type: Option<&AstType>,
    params: Option<&CstParam>,
    variadic: bool,
) -> String {
    let mut out = String::new();
    ast_type_fingerprint(return_type, &mut out);
    out.push('(');
    let collected = collect_header_params(params);
    for (index, param) in collected.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        ast_type_fingerprint(Some(&param.ty), &mut out);
    }
    if variadic {
        out.push_str(if collected.is_empty() { "..." } else { ",..." });
    }
    out.push(')');
    out
}

fn ast_type_fingerprint(ty: Option<&AstType>, out: &mut String) {
    let Some(ty) = ty else {
        out.push('?');
        return;
    };
    out.push_str(&format!("{:?}", ty.prim));
    if ty.is_pointer {
        out.push('*');
    }
    if ty.is_block {
        out.push('^');
    }
    if ty.is_fn_ptr {
        out.push('f');
    }
    if ty.is_function_type {
        out.push('F');
    }
    if ty.is_const {
        out.push('c');
    }
    if ty.is_volatile {
        out.push('v');
    }
    if ty.is_restrict {
        out.push('r');
    }
    if ty.is_unsigned {
        out.push('u');
    }
    if ty.is_signed_char {
        out.push('s');
    }
    if ty.is_complex {
        out.push('C');
    }
    if ty.is_atomic {
        out.push('A');
    }
    if ty.is_atomic_type {
        out.push('B');
    }
    if ty.is_struct {
        out.push_str(&format!("{:?}", ty.tag));
    }
    if ty.is_array {
        out.push_str(&format!("[{}]", ty.array_size));
    }
    if let Some(name) = &ty.name {
        out.push('<');
        out.push_str(name);
        out.push('>');
    }
    if let Some(subtype) = &ty.subtype {
        ast_type_fingerprint(Some(subtype), out);
    }
    if let Some(next) = &ty.next {
        out.push(';');
        ast_type_fingerprint(Some(next), out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cst::source_map::{LineRegion, SourceRegistry, SpanOrigin};

    fn source_map(unit: &ast::AstUnit) -> SourceMap {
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
                AstExprData::Int(_) => ast::AstExprKind::Int,
                AstExprData::VarRef { .. } => ast::AstExprKind::VarRef,
                AstExprData::Binary { .. } => ast::AstExprKind::Binary,
                AstExprData::Bool(_) => ast::AstExprKind::Bool,
                _ => ast::AstExprKind::Paren,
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

    fn minimal_unit_with_bool_param(body: AstStmt) -> ast::AstUnit {
        let mut unit = minimal_unit(body);
        let AstDeclData::Function { params, .. } = &mut unit.decls[0].data else {
            unreachable!()
        };
        *params = Some(Box::new(CstParam {
            par_type: Some(Box::new(AstType::new(TypePrim::Bool).to_cst_type())),
            name: Some("condition".into()),
            external_name: None,
            is_register: false,
            next: None,
            attributes: Vec::new(),
            std_attributes: Vec::new(),
        }));
        unit
    }

    fn return_stmt(value: AstExpr, line: usize) -> AstStmt {
        AstStmt {
            kind: ast::AstStmtKind::Return,
            line,
            col: 1,
            end_line: line,
            end_col: 8,
            data: AstStmtData::Return(Some(Box::new(value))),
        }
    }

    fn if_stmt(cond: AstExpr, then: AstStmt, else_: Option<AstStmt>, line: usize) -> AstStmt {
        AstStmt {
            kind: ast::AstStmtKind::If,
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
            kind: ast::AstStmtKind::Compound,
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
            kind: ast::AstStmtKind::Return,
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
            is_register: false,
            next: None,
            attributes: Vec::new(),
            std_attributes: Vec::new(),
        };
        first.next = Some(Box::new(CstParam {
            par_type: Some(Box::new(int_type().to_cst_type())),
            name: Some("b".into()),
            external_name: None,
            is_register: false,
            next: None,
            attributes: Vec::new(),
            std_attributes: Vec::new(),
        }));
        let unit = ast::AstUnit {
            decls: vec![AstDecl {
                kind: ast::AstDeclKind::Function,
                name: Some("add".into()),
                line: 1,
                col: 1,
                end_line: 2,
                end_col: 16,
                attributes: Vec::new(),
                std_attributes: Vec::new(),
                data: AstDeclData::Function {
                    param_array_bounds: Vec::new(),
                    is_inline: false,
                    is_extern: false,
                    func_sym: None,
                    return_type: Some(Box::new(int_type())),
                    params: Some(Box::new(first)),
                    body: Some(Box::new(body)),
                    has_variadic: false,
                    typed_variadic: None,
                    is_static: false,
                    name_line: 1,
                    name_col: 5,
                    throws: None,
                    async_marker: false,
                },
            }],
            filename: "add.tuzo".into(),
            unit_id: None,
            unit_packages: Default::default(),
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
            kind: ast::AstDeclKind::Struct,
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
            kind: ast::AstDeclKind::Variable,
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
            kind: ast::AstStmtKind::Expr,
            line: 5,
            col: 5,
            end_line: 5,
            end_col: 12,
            data: AstStmtData::Expr(AstExpr {
                kind: ast::AstExprKind::Assign,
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
            kind: ast::AstStmtKind::Compound,
            line: 3,
            col: 1,
            end_line: 7,
            end_col: 2,
            data: AstStmtData::Compound(vec![
                AstStmt {
                    kind: ast::AstStmtKind::Decl,
                    line: 4,
                    col: 5,
                    end_line: 4,
                    end_col: 22,
                    data: AstStmtData::Decl(local),
                },
                assign,
                return_stmt(
                    member_expr(
                        var_ref("p", point_ty.clone(), 6, 12),
                        "y",
                        int_type(),
                        6,
                        14,
                    ),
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
        assert!(union_module
            .types
            .iter()
            .any(|ty| matches!(ty, tuir::Type::Struct { is_union: true, .. })));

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
            kind: ast::AstDeclKind::Ivar,
            name: Some(name.into()),
            line,
            col,
            end_line: line,
            end_col: col + name.len(),
            attributes: Vec::new(),
            std_attributes: Vec::new(),
            data: AstDeclData::Ivar {
                access: None,
                origin: None,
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
            kind: ast::AstExprKind::VarRef,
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
            kind: ast::AstExprKind::PropRef,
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
            kind: ast::AstExprKind::Null,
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
            kind: ast::AstExprKind::Cast,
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
            kind: ast::AstExprKind::Unary,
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
            kind: ast::AstStmtKind::Decl,
            line,
            col: 5,
            end_line: line,
            end_col: 20,
            data: AstStmtData::Decl(AstDecl {
                kind: ast::AstDeclKind::Variable,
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
                    kind: ast::AstExprKind::Unary,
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
                kind: ast::AstStmtKind::Expr,
                line: 7,
                col: 5,
                end_line: 7,
                end_col: 12,
                data: AstStmtData::Expr(AstExpr {
                    kind: ast::AstExprKind::Assign,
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
            kind: ast::AstStmtKind::Compound,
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
            kind: ast::AstStmtKind::Compound,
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
            kind: ast::AstStmtKind::Compound,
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
            kind: ast::AstStmtKind::Compound,
            line: 2,
            col: 1,
            end_line: 4,
            end_col: 2,
            data: AstStmtData::Compound(vec![
                local_decl("raw", void_ptr.clone(), None, 2),
                return_stmt(
                    deref_expr(var_ref("raw", void_ptr, 3, 13), int_type(), 3, 12),
                    3,
                ),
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
            kind: ast::AstStmtKind::Return,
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
            header_source_map: None,
            data_model: tuir::DataModel::host(),
            c23: true,
            qualified_function_symbols: HashMap::new(),
        typed_function_tails: HashMap::new(),
            module: Module::new("main.tuzo"),
            filename: "main.tuzo".into(),
            errors: Vec::new(),
            typedefs: HashMap::new(),
            capability_typedefs: HashMap::new(),
            header_functions: HashMap::new(),
            header_static_functions: HashSet::new(),
            header_static_decl_sites: HashMap::new(),
            header_static_definitions: HashMap::new(),
            header_static_conflicts: HashSet::new(),
            header_static_stack: Vec::new(),
            header_globals: HashMap::new(),
            globals: HashMap::new(),
            pending_global_inits: Vec::new(),
            local_constants: HashMap::new(),
            volatile_locals: HashSet::new(),
            volatile_bitfields: HashMap::new(),
            volatile_bitfield_results: HashMap::new(),
            volatile_pointee_slots: HashSet::new(),
            variable_arrays: HashMap::new(),
            variable_rows: HashMap::new(),
            local_constexpr_aggregates: HashMap::new(),
            static_local_seq: 0,
            static_initializer_locals: HashMap::new(),
            local_arc: false,
            noarc_region: false,
            emit_c: false,
            freestanding: false,
            checked_eh: false,
            uses_checked_eh_runtime: false,
            scope_cleanups: Vec::new(),
            outcome_owners: HashMap::new(),
            task_cleanup_target: None,
            header_struct_tags: HashSet::new(),
            enum_constants: HashMap::new(),
            local_enum_scopes: Vec::new(),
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
            goto_cleanup_edges: Vec::new(),
            label_cleanup_states: HashMap::new(),
            statement_expression_path: Vec::new(),
            switch_labels: Vec::new(),
            objects: None,
            sel_globals: HashMap::new(),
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
    fn rejects_collection_without_foundation_factory_with_origin() {
        let body = AstStmt {
            kind: ast::AstStmtKind::Return,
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
        assert_eq!((errors[0].line, errors[0].column), (7, 11));
        assert!(errors[0]
            .message
            .contains("collection literal requires `+arrayWithObjects:count:`"));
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
            kind: ast::AstStmtKind::Compound,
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
        assert_eq!(enum_constant_type(&[i128::from(i32::MIN)]), Type::CInt);
        assert_eq!(enum_constant_type(&[i128::from(i32::MAX) + 1]), Type::CUInt);
        assert_eq!(enum_constant_type(&[i128::from(u32::MAX)]), Type::CUInt);
        assert_eq!(enum_constant_type(&[i128::from(i32::MIN) - 1]), Type::CLong);
        assert_eq!(enum_constant_type(&[i128::from(u32::MAX) + 1]), Type::CLong);
    }

    #[test]
    fn lowers_typed_variadic_function_with_pointer_and_count_parameters() {
        let body = return_stmt(expr(AstExprData::Int(0), 2, 1), 2);
        let mut unit = minimal_unit(body);
        let AstDeclData::Function { typed_variadic, .. } = &mut unit.decls[0].data else {
            unreachable!()
        };
        *typed_variadic = Some(ast::AstTypedVariadicParam {
            par_type: Box::new(int_type()),
            name: "values".into(),
            span: None,
        });
        let module = build_module(&unit, &source_map(&unit)).expect("typed variadic lowering");
        let function = module
            .functions
            .iter()
            .find(|function| function.name == "f")
            .expect("lowered function");
        assert_eq!(function.signature.params.len(), 2);
        assert!(matches!(module.types[function.signature.params[0]], Type::Pointer(_)));
        assert_eq!(module.types[function.signature.params[1]], Type::CULong);
    }

    fn minimal_unit(body: AstStmt) -> ast::AstUnit {
        ast::AstUnit {
            decls: vec![AstDecl {
                kind: ast::AstDeclKind::Function,
                name: Some("f".into()),
                line: 1,
                col: 1,
                end_line: 1,
                end_col: 1,
                attributes: Vec::new(),
                std_attributes: Vec::new(),
                data: AstDeclData::Function {
                    param_array_bounds: Vec::new(),
                    is_inline: false,
                    is_extern: false,
                    func_sym: None,
                    return_type: Some(Box::new(int_type())),
                    params: None,
                    body: Some(Box::new(body)),
                    has_variadic: false,
                    typed_variadic: None,
                    is_static: false,
                    name_line: 1,
                    name_col: 1,
                    throws: None,
                    async_marker: false,
                },
            }],
            filename: "test.tuzo".into(),
            unit_id: None,
            unit_packages: Default::default(),
            namespaces: Vec::new(),
            usings: Vec::new(),
        }
    }
}
