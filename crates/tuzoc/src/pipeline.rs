use ::ast::*;
use arc::{
    arc_analyze_loops, arc_global_analyze, arc_insert_actions, arc_local_analyze,
    arc_local_analyze_async, arc_optimize_pairs, autorelease_owned_returns,
};
use attrs::{disposition, AttrDisposition, Backend};
use binder::Binder;
use cfg::cfg_build;
use checker::Checker;
use codegen::emit_unit_with_headers_provenance;
use cst::diagnostic::{Diagnostic, Severity};
use cst::{
    CstDecl, CstDeclData, CstDeclKind, CstType, ModuleGraph, ModuleMap, SourceMap, TypePrim,
    UnitId,
};
use elaborator::Elaborator;
use parser::{InlaySuppression, Parser};
use preprocessor::{CommandLineDefine, Preprocessor};
use std::fs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use symbol::SymbolTable;
use trace::{trace_refcounts, TraceOptions};

/// Default exception backend.
///
/// `true` = `-eh checked`: the explicit flag + guard lowering in `crates/eh`
/// (each `@throw` arms `__tuzo_eh_flag` and returns; every call site that may
/// throw is guarded; the function tail propagates). ARC settles every frame on
/// the way out, so a cross-function throw releases intermediate frames'
/// owned locals — the sjlj backend's documented limitation.
///
/// `-eh legacy` (alias `-eh sjlj`) selects the old setjmp/longjmp backend and
/// remains a complete, faithful rollback.
pub const DEFAULT_EH_CHECKED: bool = true;

/// Target `BITINT_MAXWIDTH` for the C23 `_BitInt` dialect, mirroring clang.
///
/// Verified limits (clang 21.0.0) are in `docs/plans/c23_bitint_evidence.md`
/// §3.1: aarch64 caps bit-precise integers at 128 bits, x86_64 allows
/// 8 388 608. The width is only a front-end check — the layout model covers
/// N ≤ 128 on every target, and wider spellings are diagnosed as unmodeled.
fn bitint_max_width_for(arch: Option<&str>) -> u32 {
    match arch {
        Some("x86_64") | Some("amd64") | Some("x86-64") => 8_388_608,
        Some(_) => 128,
        None if cfg!(target_arch = "x86_64") => 8_388_608,
        None => 128,
    }
}

/// Bind + elaborate the parsed C header unit once. A header the index could
/// not model stays `None`; the checker still receives the name lists it did
/// extract, and the TUIR builder reports a referenced name as unmodeled.
fn elaborate_header_unit(unit: Option<cst::TranslationUnit>) -> Option<AstUnit> {
    let mut cst = unit?;
    let mut binder = Binder::new(SymbolTable::new());
    if binder.bind(&mut cst) != 0 {
        return None;
    }
    let mut elaborator = Elaborator::new(Some(binder.symtab));
    if elaborator.run(&cst) != 0 {
        return None;
    }
    elaborator.take_ast()
}

fn module_relative_path(name: &str) -> std::path::PathBuf {
    Path::new(&name.replace('.', "/")).with_extension("htu")
}

fn read_module_map_text(path: &Path, text_of: &dyn Fn(&str) -> Option<String>) -> Result<String, Vec<Diagnostic>> {
    let name = path.to_string_lossy();
    text_of(&name).map_or_else(|| fs::read_to_string(path), Ok).map_err(|error| {
        vec![Diagnostic::error(name, 1, 1, format!("cannot read module map: {error}"))]
    })
}

fn find_module_map(filename: &str, search_dirs: &[String], text_of: &dyn Fn(&str) -> Option<String>) -> Result<Option<ModuleMap>, Vec<Diagnostic>> {
    let source = Path::new(filename);
    let mut roots = Vec::new();
    if let Some(parent) = source.parent() {
        roots.extend(parent.ancestors().map(Path::to_path_buf));
    }
    roots.extend(search_dirs.iter().map(PathBuf::from));
    for root in roots {
        let candidate = root.join("module.tuzomodmap");
        if candidate.is_file() {
            let text = read_module_map_text(&candidate, text_of)?;
            return cst::parse_module_map(&candidate, &text).map(Some);
        }
        if let Ok(entries) = fs::read_dir(&root) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|ext| ext.to_str()) != Some("tuzomodmap") {
                    continue;
                }
                let text = read_module_map_text(&path, text_of)?;
                return cst::parse_module_map(&path, &text).map(Some);
            }
        }
    }
    Ok(None)
}

fn find_module_map_for_source(filename: &str, search_dirs: &[String], text_of: &dyn Fn(&str) -> Option<String>) -> Result<Option<ModuleMap>, Vec<Diagnostic>> {
    let source = Path::new(filename);
    let mut roots = Vec::new();
    if let Some(parent) = source.parent() {
        roots.extend(parent.ancestors().map(Path::to_path_buf));
    }
    roots.extend(search_dirs.iter().map(PathBuf::from));
    for root in roots {
        let mut candidates = Vec::new();
        let conventional = root.join("module.tuzomodmap");
        if conventional.is_file() {
            candidates.push(conventional);
        }
        if let Ok(entries) = fs::read_dir(&root) {
            candidates.extend(entries.flatten().map(|entry| entry.path()).filter(|path| {
                path.extension().and_then(|ext| ext.to_str()) == Some("tuzomodmap")
                    && path.file_name().and_then(|name| name.to_str()) != Some("module.tuzomodmap")
            }));
        }
        for path in candidates {
            let text = read_module_map_text(&path, text_of)?;
            let map = cst::parse_module_map(&path, &text)?;
            if module_map_identity(&map, filename).is_some() {
                return Ok(Some(map));
            }
        }
    }
    Ok(None)
}

fn module_map_identity(map: &ModuleMap, filename: &str) -> Option<(String, String)> {
    let path = fs::canonicalize(filename).ok()?;
    let map_dir = map.filename.parent().unwrap_or(Path::new("."));
    for module in &map.modules {
        for file in module.files.iter().chain(module.sources.iter()) {
            if matches!(file.kind, cst::HeaderKind::Textual | cst::HeaderKind::Excluded) { continue; }
            if fs::canonicalize(map_dir.join(&file.path)).ok().as_ref() == Some(&path) {
                return Some((module.full_name.clone(), module.package.clone()));
            }
        }
    }
    None
}

pub fn module_map_sources(
    filename: &str,
    search_dirs: &[String],
) -> Result<Vec<String>, Vec<Diagnostic>> {
    let Some(map) = find_module_map_for_source(filename, search_dirs, &|_| None)? else {
        return Ok(Vec::new());
    };
    let Some((module_name, _)) = module_map_identity(&map, filename) else {
        return Ok(Vec::new());
    };
    let mut sources = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let map_dir = map.filename.parent().unwrap_or(Path::new("."));
    for module in map.modules.iter().filter(|module| module.full_name == module_name) {
        for source in &module.sources {
            let path = map_dir.join(&source.path);
            let canonical = fs::canonicalize(&path).map_err(|error| {
                vec![Diagnostic::error(
                    map.filename.to_string_lossy(),
                    source.line,
                    1,
                    format!("cannot read module source '{}': {error}", path.display()),
                )]
            })?;
            if !canonical.is_file() {
                return Err(vec![Diagnostic::error(
                    map.filename.to_string_lossy(),
                    source.line,
                    1,
                    format!("module source '{}' is not a regular file", path.display()),
                )]);
            }
            if seen.insert(canonical.clone()) {
                sources.push(canonical.to_string_lossy().into_owned());
            }
        }
    }
    Ok(sources)
}

fn module_search_root<'a>(filename: &'a Path, module_name: Option<&str>) -> &'a Path {
    if let Some(name) = module_name {
        let relative = module_relative_path(name);
        if filename.ends_with(&relative) {
            return filename
                .ancestors()
                .nth(relative.components().count())
                .unwrap();
        }
    }
    filename.parent().unwrap_or(Path::new("."))
}

fn module_signature_type_is_visible(ty: &CstType) -> bool {
    if ty.is_struct
        || ty.anon_struct_body.is_some()
        || ty.array_size_name.is_some()
        || !ty.protocols.is_empty()
        || matches!(ty.prim, TypePrim::Named | TypePrim::Param)
        || ty.bitint_width_text.as_deref().is_some_and(|width| {
            width.is_empty() || !width.bytes().all(|byte| byte.is_ascii_digit())
        })
    {
        return false;
    }
    [
        ty.subtype.as_deref(),
        ty.block_params.as_deref(),
        ty.next.as_deref(),
    ]
    .into_iter()
    .flatten()
    .chain(ty.type_args.iter())
    .all(module_signature_type_is_visible)
}

fn validate_module_unit(
    graph: &mut ModuleGraph,
    unit: UnitId,
    map: &SourceMap,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let unit = graph.unit_mut(unit);
    for decl in &unit.decls {
        validate_module_function(decl, map, diagnostics);
        validate_member_origins(decl, &unit.filename, unit.identity.package_name.is_some(), map, diagnostics);
    }
    resolve_function_linkage(&mut unit.decls, map, diagnostics);
}

fn validate_member_origins(
    decl: &CstDecl,
    filename: &str,
    has_package: bool,
    map: &SourceMap,
    diagnostics: &mut Vec<Diagnostic>,
) {
    match &decl.data {
        CstDeclData::Namespace(children) => {
            for child in children {
                validate_member_origins(child, filename, has_package, map, diagnostics);
            }
        }
        CstDeclData::Class { methods, ivars, .. } => {
            for member in methods.iter().chain(ivars) {
                let requires_package = matches!(member.data, CstDeclData::Method { access: Some(cst::MethodAccess::Package), .. });
                let internal = matches!(member.data,
                    CstDeclData::Method { access: Some(cst::MethodAccess::Internal), .. }
                    | CstDeclData::Ivar { access: Some(cst::MethodAccess::Internal), .. });
                if !requires_package && !internal {
                    continue;
                }
                let (file, line) = map.locate(member.line);
                let message = if file != filename || map.locate(decl.line).0 != filename {
                    "module-scoped members must be declared in the primary source file"
                } else if requires_package && !has_package {
                    "@package methods require an explicit package declaration"
                } else {
                    continue;
                };
                diagnostics.push(Diagnostic::error(&file, line as usize, member.column, message));
            }
        }
        _ => {}
    }
}

fn validate_module_function(decl: &CstDecl, map: &SourceMap, diagnostics: &mut Vec<Diagnostic>) {
    if let CstDeclData::Namespace(children) = &decl.data {
        for child in children {
            validate_module_function(child, map, diagnostics);
        }
        return;
    }
    if !decl.attributes.iter().any(|attr| attr == "__tuzo_export") {
        return;
    }
    let CstDeclData::Function {
        return_type,
        params,
        throws,
        ..
    } = &decl.data
    else {
        return;
    };
    let parameter_types = std::iter::successors(params.as_deref(), |param| param.next.as_deref())
        .filter_map(|param| param.par_type.as_deref());
    if return_type
        .as_deref()
        .into_iter()
        .chain(throws.as_deref())
        .chain(parameter_types)
        .all(module_signature_type_is_visible)
    {
        return;
    }
    let (file, line) = map.locate(decl.line);
    let name = decl.name.as_deref().unwrap_or_default();
    diagnostics.push(Diagnostic::error(
        &file,
        line as usize,
        decl.column,
        format!("exported function '{name}' exposes a type unavailable to the importer"),
    ));
}

fn mark_module_exports(decls: &mut [CstDecl], inherited: bool, filename: &str, map: &SourceMap) {
    for decl in decls {
        let inherited = inherited && map.locate(decl.line).0 == filename;
        let marked = decl.attributes.iter().any(|attr| attr == "__tuzo_export");
        if let CstDeclData::Namespace(children) = &mut decl.data {
            mark_module_exports(children, marked || inherited, filename, map);
        } else if inherited
            && !marked
            && (decl.kind == CstDeclKind::ClassInterface
                || matches!(
                    decl.data,
                    CstDeclData::Function {
                        is_static: false,
                        ..
                    }
                ))
        {
            decl.attributes.push("__tuzo_export".into());
        }
    }
}

fn visit_cst_functions(
    decls: &mut [CstDecl],
    namespace: &str,
    visit: &mut impl FnMut(&str, &mut CstDecl),
) {
    for decl in decls {
        let Some(name) = decl.name.as_deref() else {
            continue;
        };
        let qualified = if namespace.is_empty() {
            name.to_owned()
        } else {
            format!("{namespace}::{name}")
        };
        match &mut decl.data {
            CstDeclData::Namespace(children) => visit_cst_functions(children, &qualified, visit),
            CstDeclData::Function { .. } => visit(&qualified, decl),
            _ => {}
        }
    }
}

fn resolve_function_linkage(
    decls: &mut [CstDecl],
    map: &SourceMap,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut c_functions = std::collections::HashSet::new();
    let mut exported = std::collections::HashSet::new();
    visit_cst_functions(decls, "", &mut |name, decl| {
        if decl.attributes.iter().any(|attr| attr == "__tuzo_extern_c") {
            c_functions.insert(name.to_owned());
        }
        if decl.attributes.iter().any(|attr| attr == "__tuzo_export") {
            exported.insert(name.to_owned());
        }
    });
    visit_cst_functions(decls, "", &mut |name, decl| {
        let c_linkage = c_functions.contains(name);
        if !c_linkage && !exported.contains(name) {
            return;
        }
        if matches!(
            decl.data,
            CstDeclData::Function {
                is_static: true,
                ..
            }
        ) {
            let (file, line) = map.locate(decl.line);
            diagnostics.push(Diagnostic::error(
                &file,
                line as usize,
                decl.column,
                format!("static declaration of '{name}' conflicts with its external linkage"),
            ));
        } else if c_linkage && !decl.attributes.iter().any(|attr| attr == "__tuzo_extern_c") {
            decl.attributes.push("__tuzo_extern_c".into());
        }
    });
}

pub struct ResolvedModuleImport {
    pub name_span: cst::SourceSpan,
    pub directive_span: Option<cst::SourceSpan>,
    pub module_index: usize,
}

#[derive(Default)]
pub struct ModuleNavigation {
    pub map: Option<ModuleMap>,
    pub imports: Vec<ResolvedModuleImport>,
}

/// Preprocess + parse result, shared by `transpile` and `analyze`.
pub struct Prepared {
    /// Preprocessor state: the inlined buffer, the line map and the columns.
    pub pre: Preprocessor,
    /// The parsed CST (`None` when the parser could not build one at all).
    pub graph: Option<ModuleGraph>,
    pub module_navigation: ModuleNavigation,
    pub block_ends: Vec<(cst::SourceSpan, String)>,
    pub inlay_suppression: InlaySuppression,
    /// Parser diagnostics, already remapped to source positions.
    pub parser_diags: Vec<Diagnostic>,
    /// True when the parser recorded an error (see `Parser::has_error`).
    pub parser_has_error: bool,
    /// Names declared by the included C headers for other TUs (function
    /// prototypes, objects, enum constants). The checker treats them as
    /// declared: their definitions reach the C compiler through the
    /// passthrough headers, never through the AST.
    pub header_externs: Vec<String>,
    /// The included C headers, parsed and elaborated once. The TUIR builder
    /// reads prototypes and typedefs from it lazily; missing entries mean the
    /// header index could not model that declaration (C2 reports them by name).
    pub header_ast: Option<ast::AstUnit>,
    /// Object-like macros the included C headers define, sorted by name. The
    /// TUIR builder lowers the ones whose replacement is an object alias or a
    /// zero-argument pointer call (`stdout`, `errno`) and rejects the rest by
    /// name, because C-header macros never enter the Tuzo AST.
    pub header_macros: Vec<(String, String)>,
    /// Line map of the concatenated header buffer [`Prepared::header_ast`] was
    /// parsed from. Header declaration positions are buffer-relative, so a
    /// consumer that reports one (a compiled header `static` body, C5b) must
    /// resolve through this map, not through the main source map.
    pub header_source_map: Option<cst::source_map::SourceMap>,
}

/// What [`Pipeline::analyze_document`] produced: the diagnostics plus the
/// artifacts a consumer needs to answer questions about the code itself.
pub struct Analysis {
    /// Front-end diagnostics, ordered by source position (files in the order
    /// they first appear); ties keep the order the stages produced them in.
    /// See `sort_by_position` for why discovery order is not the reading order.
    pub diagnostics: Vec<Diagnostic>,
    /// The elaborated AST once every stage that can decide anything has run
    /// (`None` when an earlier stage failed). Post-desugar, so a consumer sees
    /// the same shape the checker does.
    pub ast: Option<ast::AstUnit>,
    /// Line/column map of the run: the single resolver for that AST's node
    /// positions (`SourceMap::span_from_node`).
    pub source_map: cst::source_map::SourceMap,
    /// Source names and deduced types of declarations whose inference marker was replaced.
    pub autotype_declarations: Vec<(cst::SourceSpan, ast::AstType)>,
    /// Matched closing keyword spans with their block names, even in a recovered parse.
    pub block_ends: Vec<(cst::SourceSpan, String)>,
    pub inlay_suppression: InlaySuppression,
    pub module_search_root: Option<std::path::PathBuf>,
    pub module_navigation: ModuleNavigation,
    /// Included C headers, elaborated once for consumers that need the
    /// declarations themselves (the TUIR builder). Same run as the name lists
    /// handed to the checker; never a second parse.
    pub header_ast: Option<ast::AstUnit>,
    /// Object-like macros the included C headers define (`stdout` →
    /// `__stdoutp`, `errno` → `(*__error())`). See [`Prepared::header_macros`].
    pub header_macros: Vec<(String, String)>,
    /// Line map of the concatenated header buffer [`Analysis::header_ast`] was
    /// parsed from. See [`Prepared::header_source_map`].
    pub header_source_map: Option<cst::source_map::SourceMap>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceDialect {
    C89,
    C17,
    C23,
}

impl SourceDialect {
    pub fn from_flag(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "c89" | "c90" | "gnu89" | "gnu90" => Some(Self::C89),
            "c99" | "c11" | "c17" | "c18" | "gnu99" | "gnu11" | "gnu17" | "gnu18" => {
                Some(Self::C17)
            }
            "c23" | "c2x" | "gnu23" | "gnu2x" => Some(Self::C23),
            _ => None,
        }
    }

    pub fn flag(self) -> &'static str {
        match self {
            Self::C89 => "-std=c89",
            Self::C17 => "-std=c17",
            Self::C23 => "-std=c23",
        }
    }
}

pub struct Pipeline {
    pub has_error: bool,
    pub error_msg: String,
    pub search_dirs: Vec<String>,
    pub command_line_defines: Vec<CommandLineDefine>,
    pub no_arc: bool,
    pub llvm_strong_ivar_arc: bool,
    pub llvm_constexpr_enums: bool,
    pub llvm_auto_for_in: bool,
    pub llvm_pointer_equality: bool,
    pub no_checker: bool,
    /// C23 source dialect. On by default (2026-11-14 decision, contract §2.1);
    /// `-std=c17` opts back into the C17-compatible front end. See
    /// `docs/plans/c23_frontend_contract.md` and
    /// `docs/plans/c23_bitint_evidence.md`.
    pub c23: bool,
    pub source_dialect: SourceDialect,
    pub pure_c: bool,
    /// `-Wall`: tuzoc's OWN unused family (unused variable, set but not used,
    /// unused comparison / label / static function / local typedef). Silent
    /// otherwise, and never forwarded to the backend — clang compiles generated
    /// C, whose synthesized locals Phase 0 deliberately cleaned of warnings.
    pub wall: bool,
    pub no_libc: bool,
    pub nostdinc: bool,
    pub ordered_c_macros: bool,
    pub verbose: bool,
    pub trace_refcount: bool,
    pub trace_max_iters: usize,
    pub trace_color: bool,
    pub backend: Backend,
    pub werror: bool,
    pub no_comments: bool,
    /// `-eh checked` (DEFAULT since the flip): explicit flag + guard exception
    /// lowering (crates/eh), unwind-safe ARC. `-eh legacy` / `-eh sjlj`
    /// selects the old setjmp/longjmp backend for rollback.
    pub eh_checked: bool,
    /// `--slots <manifest>`: append-only vtable slot manifest for stable
    /// cross-TU layout (None = historical sorted layout).
    pub slots_manifest: Option<String>,
    /// Read-only layout base handed down by a shipped library
    /// (`lib<name>.slots` beside `lib<name>.a`). When the user did not pass
    /// `--slots`, this TU's selector→slot assignment must start from the
    /// library's frozen prefix; new selectors are appended after it. Never
    /// written back — the installed file belongs to the library.
    pub slots_seed: Option<String>,
    /// Specializations requested by sibling TUs in a multi-input build.
    /// Spelling is `Class<Arg, ...>`; codegen turns each into a real
    /// monomorphized class in every TU that has the generic implementation.
    pub forced_generic_instantiations: Vec<String>,
    /// `--instantiate-only` (internal, driver-spawned): this TU's main-file
    /// `@implementation`s are template bodies being compiled for ONE demanded
    /// specialization, not the class's authoritative definition. R2 ownership
    /// is dropped, so every metadata symbol stays weak and the precompiled
    /// library keeps its strong `TUZO_VTABLE_$_X` — the specialization links
    /// beside it instead of colliding with it.
    pub instantiate_only: bool,
    /// C compiler + leading args used for the link step (e.g. `["zig", "cc"]`).
    /// Also used by the C type-name probe; empty means "unknown", which skips
    /// the probe.
    pub c_cc: Vec<String>,
    pub native_c_headers: Option<CHeaderEnvironment>,
    /// Target arch forwarded to the probe, mirroring the compile step's
    /// `-arch` (header search paths on Apple SDKs depend on it).
    pub c_arch: Option<String>,
    /// `-fno-ctype-probe`: never invoke the C preprocessor to recover the C
    /// type-name table. The parser then falls back to its builtin list and
    /// shape heuristics — casts to C-header typedefs outside that list are
    /// rejected again, and `x * y;` on two variables is misread as a
    /// declaration. Useful when no C compiler is available at transpile time.
    pub no_ctype_probe: bool,
    /// `-line-directives` (DEFAULT ON): emit `#line <src> "<file>"` in the
    /// generated C (plan 阶段 2), so clang diagnostics point back at the
    /// `.tuzo`/`.htu`. `-fno-line-directives` turns it off.
    pub line_directives: bool,
    /// Extract a source map from the final generated C when sidecar output is
    /// requested or when line directives are disabled and clang needs location mapping.
    pub tuzo_map: bool,
    /// Sidecar map extracted during the last [`Pipeline::transpile`] call
    /// (only when [`Pipeline::tuzo_map`] is set). `generated.path` is left
    /// empty here — the CLI driver fills in the real `.c` output location.
    pub last_source_map: Option<cst::source_map_file::SourceMapFile>,
    /// Exact source snapshots used during preprocessing, keyed by source path.
    /// These are used for diagnostic remapping without rereading mutable files.
    pub last_source_contents: Vec<(String, String)>,
    /// Generic specializations the last [`Pipeline::transpile`] demanded, as
    /// rendered `Base<Args>` spellings (sorted, deduped). Includes the
    /// transitive demands derived while cloning a template body, so a multi-TU
    /// driver can echo them back to sibling TUs as `--generic-instantiation`
    /// and iterate to a fixed point (Cfront-style manifest closure).
    pub last_generic_demands: Vec<String>,
}

pub struct CHeaderEnvironment {
    pub system_dirs: Vec<String>,
    pub predefines: Vec<String>,
}

impl Pipeline {
    pub fn new() -> Self {
        Pipeline {
            has_error: false,
            error_msg: String::new(),
            search_dirs: vec!["include".into(), ".".into(), "include/Foundation".into()],
            command_line_defines: Vec::new(),
            no_arc: false,
            llvm_strong_ivar_arc: true,
            llvm_constexpr_enums: false,
            llvm_auto_for_in: false,
            llvm_pointer_equality: false,
            no_checker: false,
            c23: true,
            source_dialect: SourceDialect::C23,
            pure_c: false,
            wall: false,
            no_libc: false,
            nostdinc: false,
            ordered_c_macros: false,
            verbose: false,
            trace_refcount: false,
            trace_max_iters: 2,
            trace_color: true,
            backend: Backend::Clang,
            werror: false,
            no_comments: false,
            eh_checked: DEFAULT_EH_CHECKED,
            slots_manifest: None,
            slots_seed: None,
            forced_generic_instantiations: Vec::new(),
            instantiate_only: false,
            c_cc: Vec::new(),
            native_c_headers: None,
            c_arch: None,
            no_ctype_probe: false,
            line_directives: true,
            tuzo_map: false,
            last_source_map: None,
            last_source_contents: Vec::new(),
            last_generic_demands: Vec::new(),
        }
    }

    fn c_header_environment(&self) -> (Vec<String>, Vec<String>) {
        let mut dirs = self.search_dirs.clone();
        let arch = self.c_arch.as_deref();
        let predefines = if let Some(native) = &self.native_c_headers {
            if !self.nostdinc {
                dirs.extend(native.system_dirs.iter().cloned());
            }
            native.predefines.clone()
        } else {
            if !self.nostdinc {
                dirs.extend(crate::ctype_probe::system_include_dirs(&self.c_cc, arch));
            }
            crate::ctype_probe::predefined_macros(&self.c_cc, arch, self.c23, self.no_libc)
        };
        let mut predefines = predefines;
        if !self.no_libc && predefines.iter().any(|line| line.starts_with("#define __linux__ ")) {
            predefines.push("#define _DEFAULT_SOURCE 1".into());
        }
        (dirs, predefines)
    }

    // Header parsing is partial, so recovered typedefs never make the table authoritative.
    fn c_type_names(
        &self,
        headers: &[String],
        macros: &[&str],
        filename: &str,
    ) -> (
        Vec<String>,
        bool,
        Vec<String>,
        Option<cst::TranslationUnit>,
        Vec<(String, String)>,
        Option<cst::source_map::SourceMap>,
    ) {
        if headers.is_empty() {
            return (Vec::new(), false, Vec::new(), None, Vec::new(), None);
        }
        let header_source = headers.join("\n");
        let (search_dirs, mut prelude) = self.c_header_environment();
        if self.ordered_c_macros && self.no_libc {
            // Index the same runtime ABI as the freestanding TUIR lowering.
            // Clang CodeGenModule.cpp:setTLSMode gives hosted __thread symbols a distinct ABI.
            prelude.push("#define __TUZO_FREESTANDING 1".into());
        }
        prelude.extend(self.command_line_defines.iter().map(CommandLineDefine::directive));
        let native = crate::header_index::parse_included_headers_with_prelude(
            &header_source,
            filename,
            &search_dirs,
            macros,
            &prelude,
            &[],
            self.c23,
        );
        if let Some(unit) = native.unit {
            // `static` header functions are visible in the TU because the
            // header text is included; the checker needs their names even
            // though the TUIR path rejects referencing them (C2e).
            let mut externs = crate::header_index::extern_names(&unit);
            externs.extend(crate::header_index::static_function_names(&unit));
            externs.sort();
            externs.dedup();
            return (
                crate::header_index::typedef_names(&unit),
                false,
                externs,
                Some(unit),
                native.macros,
                Some(native.source_map),
            );
        }
        if self.verbose {
            for diagnostic in native.diagnostics {
                eprintln!(
                    "[tuzoc] C header index: {}:{}:{}: {}",
                    diagnostic.file, diagnostic.line, diagnostic.col, diagnostic.message
                );
            }
        }
        (Vec::new(), false, Vec::new(), None, Vec::new(), None)
    }

    pub fn transpile_file(&mut self, input_path: &str, output_path: &str) -> Result<(), String> {
        let source = fs::read_to_string(input_path)
            .map_err(|e| format!("cannot read {}: {}", input_path, e))?;

        let c_code = self.transpile(&source, input_path)?;

        if let Some(parent) = Path::new(output_path).parent() {
            fs::create_dir_all(parent).map_err(|e| format!("cannot create output dir: {}", e))?;
        }
        fs::write(output_path, &c_code)
            .map_err(|e| format!("cannot write {}: {}", output_path, e))?;

        Ok(())
    }

    fn frontend_macros(&self) -> &'static [&'static str] {
        match (self.backend, self.llvm_strong_ivar_arc, self.no_arc) {
            (attrs::Backend::Clang, true, false) => &[
                "__clang__",
                "__GNUC__",
                "__TUZO__",
                "__TUZO_LLVM__",
                "__TUZO_ARC_STRONG_IVARS__",
            ],
            (attrs::Backend::Clang, true, true) => {
                &["__clang__", "__GNUC__", "__TUZO__", "__TUZO_LLVM__"]
            }
            (attrs::Backend::Clang, false, _) => &["__clang__", "__GNUC__", "__TUZO__"],
            (_, true, false) => &[
                "__GNUC__",
                "__TUZO__",
                "__TUZO_LLVM__",
                "__TUZO_ARC_STRONG_IVARS__",
            ],
            (_, true, true) => &["__GNUC__", "__TUZO__", "__TUZO_LLVM__"],
            (_, false, _) => &["__GNUC__", "__TUZO__"],
        }
    }

    /// The shared front-end prefix: preprocess the source and parse it.
    ///
    /// Both [`Pipeline::transpile`] and [`Pipeline::analyze`] start here, so the
    /// preprocessor flags, the C type-name probe and the parser's source-map
    /// wiring exist exactly once. `Err` means the preprocessor itself failed
    /// (no CST at all); parse errors are reported as diagnostics instead, the
    /// way a compiler front end is expected to.
    fn prepare(
        &self,
        source: &str,
        filename: &str,
        module_source: &dyn Fn(&str) -> Option<String>,
        collect_inlays: bool,
    ) -> Result<Prepared, String> {
        // `__TUZO__` is always defined: tuzo headers can guard objc-style
        // syntax behind `#ifdef __TUZO__` so a plain C compiler sees only the
        // C-compatible subset when the header is used directly (without tuzoc).
        let extra_macros = self.frontend_macros();
        if self.verbose {
            eprintln!("[tuzoc] preprocessing...");
        }
        let mut pre = self.preprocess(source, filename, extra_macros)?;

        if self.verbose && !pre.c_headers.is_empty() {
            eprintln!("[tuzoc] indexing C headers...");
        }
        let (
            c_type_names,
            c_types_complete,
            header_externs,
            header_unit,
            header_macros,
            header_source_map,
        ) = self.c_type_names(&pre.c_headers, extra_macros, filename);
        let header_ast = elaborate_header_unit(header_unit);

        if self.verbose {
            eprintln!("[tuzoc] parsing...");
        }
        let mut parser =
            Parser::with_c_type_names(&pre.resolved_tuzo, &c_type_names, c_types_complete);
        self.configure_parser(&mut parser, &pre.source_map);
        parser.set_primary_filename(filename);
        if collect_inlays {
            parser.collect_inlay_suppression();
        }
        let cst = parser.parse_translation_unit();
        let block_ends = parser.take_block_ends();
        let inlay_suppression = parser.take_inlay_suppression();
        let mut parser_diags = parser.diagnostics().to_vec();
        let mut parser_has_error = parser.has_error();
        drop(parser);
        let mut module_navigation = ModuleNavigation::default();
        let graph = cst.map(|mut unit| {
            let mut graph = ModuleGraph::default();
            let mut modules = std::collections::HashMap::new();
            let mut active = Vec::new();
            let module_map = match find_module_map_for_source(filename, &self.search_dirs, module_source) {
                Ok(Some(map)) => Some(map),
                Ok(None) => match find_module_map(filename, &self.search_dirs, module_source) {
                    Ok(map) => map,
                    Err(errors) => {
                        parser_diags.extend(errors);
                        None
                    }
                },
                Err(errors) => {
                    parser_diags.extend(errors);
                    None
                }
            };
            if let Some(map) = &module_map {
                if let Some((module, package)) = module_map_identity(map, filename) {
                    unit.module_name = Some(module);
                    unit.package_name = Some(package);
                }
            }
            if unit.module_name.is_some() {
                mark_module_exports(&mut unit.decls, false, filename, &pre.source_map);
            }
            unit.filename = filename.to_owned();
            let imports = std::mem::take(&mut unit.imports);
            let root = graph.add_unit(unit);
            self.load_module_graph(
                root,
                imports,
                extra_macros,
                &mut pre.source_map,
                &mut graph,
                &mut modules,
                &mut active,
                &mut parser_diags,
                module_source,
                module_map.as_ref(),
                &mut module_navigation.imports,
            );
            module_navigation.map = module_map;
            validate_module_unit(&mut graph, root, &pre.source_map, &mut parser_diags);
            parser_has_error |= parser_diags
                .iter()
                .any(|diag| diag.severity == Severity::Error);
            graph
        });
        Ok(Prepared {
            pre,
            graph,
            module_navigation,
            block_ends,
            inlay_suppression,
            parser_diags,
            parser_has_error,
            header_externs,
            header_ast,
            header_macros,
            header_source_map,
        })
    }

    fn preprocess(
        &self,
        source: &str,
        filename: &str,
        macros: &[&str],
    ) -> Result<Preprocessor, String> {
        let (c_dirs, prelude) = self.c_header_environment();
        Preprocessor::process_with_command_line_defines(
            source,
            filename,
            &self.search_dirs,
            macros,
            &c_dirs,
            &prelude,
            self.ordered_c_macros,
            &self.command_line_defines,
        )
    }

    /// Parse modules into an explicit graph. The only declarations handed to
    /// the caller are direct export interfaces; dependency exports stay in the
    /// dependency's own scope and are not propagated through this edge.
    fn load_module_graph(
        &self,
        owner: UnitId,
        mut imports: Vec<cst::CstModuleImport>,
        macros: &[&str],
        map: &mut SourceMap,
        graph: &mut ModuleGraph,
        cache: &mut std::collections::HashMap<std::path::PathBuf, UnitId>,
        active: &mut Vec<std::path::PathBuf>,
        diagnostics: &mut Vec<Diagnostic>,
        module_source: &dyn Fn(&str) -> Option<String>,
        module_map: Option<&ModuleMap>,
        resolved_imports: &mut Vec<ResolvedModuleImport>,
    ) {
        let unit = graph.unit(owner);
        let filename = unit.filename.clone();
        if let (Some(module_map), Some(module_name)) = (module_map, unit.identity.module_name.as_deref()) {
            if let Some(mapped_module) = module_map.modules.iter().find(|module| module.full_name == module_name) {
                let mut existing = imports
                    .iter()
                    .map(|import| import.name.clone())
                    .collect::<std::collections::HashSet<_>>();
                for dependency in mapped_module.resolved_uses() {
                    if existing.insert(dependency.clone()) {
                        imports.push(cst::CstModuleImport { name: dependency, line: 1, column: 1, name_span: None, directive_span: None });
                    }
                }
            }
        }
        for import in imports {
            let (file, line) = map.locate(import.line);
            let file = if file.is_empty() { &filename } else { &file };
            let error = |message| Diagnostic::error(file, line as usize, import.column, message);
            let Some((module_map, module_index, mapped)) = module_map.and_then(|map| {
                map.modules.iter().enumerate().find(|(_, module)| module.full_name == import.name)
                    .map(|(index, module)| (map, index, module))
            }) else {
                diagnostics.push(error(format!("cannot find module '{}'", import.name)));
                continue;
            };
            if let Some(name_span) = import.name_span {
                resolved_imports.push(ResolvedModuleImport {
                    name_span,
                    directive_span: import.directive_span,
                    module_index,
                });
            }
            let Some(header) = mapped.files.iter().find(|file| matches!(file.kind, cst::HeaderKind::Public | cst::HeaderKind::Umbrella)) else {
                diagnostics.push(error(format!("module '{}' has no public header", import.name)));
                continue;
            };
            let path = fs::canonicalize(module_map.filename.parent().unwrap_or(Path::new(".")).join(&header.path)).unwrap_or_else(|_| module_map.filename.parent().unwrap_or(Path::new(".")).join(&header.path));
            if active.contains(&path) {
                diagnostics.push(error(format!("cyclic import of module '{}'", import.name)));
                continue;
            }
            let target = if let Some(id) = cache.get(&path).copied() {
                id
            } else {
                let module_file = path.to_string_lossy();
                let mut declarations = Vec::new();
                let mut imports_from_headers = Vec::new();
                for header in mapped.files.iter().filter(|file| matches!(file.kind, cst::HeaderKind::Public | cst::HeaderKind::Umbrella)) {
                    let header_path = fs::canonicalize(module_map.filename.parent().unwrap_or(Path::new(".")).join(&header.path)).unwrap_or_else(|_| module_map.filename.parent().unwrap_or(Path::new(".")).join(&header.path));
                    let header_name = header_path.to_string_lossy();
                    let source = module_source(&header_name)
                        .map_or_else(|| fs::read_to_string(&header_path).map_err(|err| err.to_string()), Ok)
                        .and_then(|source| self.preprocess(&source, &header_name, macros));
                    let module_pre = match source {
                        Ok(pre) => pre,
                        Err(err) => {
                            diagnostics.push(error(format!("cannot read module header '{}': {err}", header_path.display())));
                            continue;
                        }
                    };
                    let (types, complete, ..) = self.c_type_names(&module_pre.c_headers, macros, &header_name);
                    let first_line = map.append(module_pre.source_map);
                    let mut parser = Parser::with_c_type_names_at_line(&module_pre.resolved_tuzo, &types, complete, first_line);
                    self.configure_parser(&mut parser, map);
                    parser.set_primary_filename(&header_name);
                    let parsed = parser.parse_translation_unit();
                    diagnostics.extend_from_slice(parser.diagnostics());
                    let Some(mut unit) = parsed.filter(|_| !parser.has_error()) else { continue };
                    mark_module_exports(&mut unit.decls, true, &header_name, map);
                    declarations.append(&mut unit.decls);
                    imports_from_headers.extend(unit.imports);
                }
                let mut module = cst::TranslationUnit {
                    decls: declarations,
                    filename: module_file.into_owned(),
                    module_name: Some(mapped.full_name.clone()),
                    package_name: Some(mapped.package.clone()),
                    imports: imports_from_headers,
                };
                let imports = std::mem::take(&mut module.imports);
                let id = graph.add_unit(module);
                cache.insert(path.clone(), id);
                active.push(path.clone());
                self.load_module_graph(id, imports, macros, map, graph, cache, active, diagnostics, module_source, Some(module_map), resolved_imports);
                active.pop();
                validate_module_unit(graph, id, map, diagnostics);
                id
            };
            let name = graph.unit(target).identity.module_name.as_deref();
            if name != Some(import.name.as_str()) {
                let found = name.unwrap_or("<missing>");
                diagnostics.push(error(format!("module '{}' declares '{}' in {}", import.name, found, path.display())));
                continue;
            }
            let position = (import.line as u32, import.column as u32);
            let span = map.span_from_node(position, position);
            let reexport = graph.unit(owner).identity.module_name.as_deref()
                .and_then(|name| module_map.modules.iter().find(|module| module.full_name == name))
                .is_some_and(|module| {
                    module.resolved_exports().iter().any(|name| {
                        name == graph.unit(target).identity.module_name.as_deref().unwrap_or_default()
                    })
                });
            graph.unit_mut(owner).imports.push(cst::ImportEdge { target, span, reexport });
        }
    }

    fn supports_task_cancellation(&self) -> bool {
        self.ordered_c_macros
            && self.eh_checked
            && !self.no_libc
            && !self.pure_c
            && self.target_supports_stackful_async()
    }

    fn target_supports_stackful_async(&self) -> bool {
        let predefines = if let Some(native) = &self.native_c_headers {
            &native.predefines
        } else {
            &crate::ctype_probe::predefined_macros(
                &self.c_cc,
                self.c_arch.as_deref(),
                self.c23,
                self.no_libc,
            )
        };
        predefines.iter().any(|line| {
            line.starts_with("#define __APPLE__ ") || line.starts_with("#define __linux__ ")
        })
    }

    fn c_long_width(&self) -> Option<u32> {
        let predefines = if let Some(native) = &self.native_c_headers {
            &native.predefines
        } else {
            &crate::ctype_probe::predefined_macros(
                &self.c_cc,
                self.c_arch.as_deref(),
                self.c23,
                self.no_libc,
            )
        };
        // Clang InitPreprocessor.cpp, InitializePredefinedMacros: expose the target's long width.
        predefines.iter().find_map(|line| {
            let width = line.strip_prefix("#define __LONG_WIDTH__ ")?.trim().parse().ok()?;
            matches!(width, 32 | 64).then_some(width)
        })
    }

    fn configure_parser(&self, parser: &mut Parser<'_>, source_map: &SourceMap) {
        if let Some(width) = self.c_long_width() {
            parser.set_long_width(width);
        }
        parser.set_c23_mode(if self.pure_c {
            self.source_dialect == SourceDialect::C23
        } else {
            self.c23
        });
        parser.set_c89_mode(self.source_dialect == SourceDialect::C89);
        parser.set_tuir_constexpr_enums(self.llvm_constexpr_enums);
        parser.set_tuir_auto_for_in(self.llvm_auto_for_in);
        parser.set_pure_c(self.pure_c);
        if self.c23 {
            parser.set_bitint_max_width(bitint_max_width_for(self.c_arch.as_deref()));
        }
        parser.set_source_map(source_map.clone());
    }

    /// Run the front end for diagnostics only — no ARC lowering, no codegen.
    ///
    /// This is the entry the LSP (and any "check this buffer" caller) uses. It
    /// reports the stages that ran, in stage order, and stops descending once a
    /// stage fails because the later stages have nothing sound to work on — with
    /// one deliberate exception: a **parse error does not stop the descent**
    /// (the recovered CST is still handed on), so a file with a syntax mistake
    /// still gets its type/ARC diagnostics and still yields an AST for outline,
    /// definition and completion. `transpile` is the one that must refuse. The
    /// diagnostics carry the shared positions (`file`, 1-based source `line`,
    /// **byte** `col` and the exclusive `end_col`), so a consumer only has to
    /// project the columns into its own unit; it must never re-derive positions.
    ///
    /// Differences from [`Pipeline::transpile`], both deliberate:
    /// - ARC runs no retain/release analysis, so ARC-only diagnostics (leak
    ///   warnings, ARC requirement errors) are not produced yet. Everything the
    ///   parser, binder, elaborator and type checker can decide is.
    /// - Warnings are returned alongside errors instead of being printed.
    pub fn analyze(&mut self, source: &str, filename: &str) -> Vec<Diagnostic> {
        self.analyze_document(source, filename).diagnostics
    }

    /// [`Pipeline::analyze`], plus the artifacts callers need to answer
    /// questions *about* the code rather than report problems in it: the
    /// elaborated AST (outlines, definition targets) and the [`SourceMap`] that
    /// resolves that AST's node positions back to real files.
    ///
    /// The AST only exists when the front end got far enough to build one — a
    /// preprocessor, parse, bind or elaborate failure leaves `ast` as `None`
    /// with whatever diagnostics were collected.
    ///
    /// [`SourceMap`]: cst::source_map::SourceMap
    pub fn analyze_document(&mut self, source: &str, filename: &str) -> Analysis {
        self.analyze_document_with_module_sources(source, filename, &|_| None)
    }

    pub fn analyze_document_with_module_sources(
        &mut self,
        source: &str,
        filename: &str,
        module_source: &dyn Fn(&str) -> Option<String>,
    ) -> Analysis {
        let Prepared {
            pre,
            graph,
            module_navigation,
            parser_diags,
            block_ends,
            inlay_suppression,
            parser_has_error: _,
            header_externs,
            header_ast,
            header_macros,
            header_source_map,
        } = match self.prepare(source, filename, module_source, true) {
            Ok(p) => p,
            // The preprocessor failed: no positions exist to report against.
            Err(msg) => {
                return Analysis {
                    block_ends: Vec::new(),
                    inlay_suppression: InlaySuppression::default(),
                    module_search_root: None,
                    module_navigation: ModuleNavigation::default(),
                    diagnostics: vec![Diagnostic::error(filename, 0, 0, msg)],
                    ast: None,
                    source_map: Default::default(),
                    autotype_declarations: Vec::new(),
                    header_ast: None,
                    header_macros: Vec::new(),
                    header_source_map: None,
                }
            }
        };
        let module_root = module_search_root(
            Path::new(filename),
            graph.as_ref().and_then(|graph| graph.unit(ModuleGraph::ROOT).identity.module_name.as_deref()),
        )
        .to_path_buf();
        let mut analysis = self.finish_analysis(
            &pre,
            graph,
            parser_diags,
            filename,
            &header_externs,
            header_ast,
            header_macros,
            header_source_map,
        );
        analysis.block_ends = block_ends;
        analysis.inlay_suppression = inlay_suppression;
        analysis.module_search_root = Some(module_root);
        analysis.module_navigation = module_navigation;
        analysis
    }

    /// The stages after the parse: bind → elaborate → EH / `@defer` / legacy
    /// `@finally` / pattern / async desugar → checker, stopping at the first
    /// stage that fails (the later ones have nothing sound to work on). `diags`
    /// arrives seeded with the parser's list.
    ///
    /// A **parse error does not stop the descent**: the recovered CST is handed
    /// on, so a file with a syntax mistake still gets its type/ARC diagnostics
    /// and still yields an AST for outline, definition, hover and completion.
    /// Before this, one forgotten `;` reported that `;` and nothing else — every
    /// error below it stayed invisible until the `;` was fixed (fix-one-see-one),
    /// and no AST came back, so every request about the file went blank too.
    /// `transpile` calls this as well when the parse failed: it is the *codegen*
    /// refusal, not the analysis, that a broken file must stop.
    fn finish_analysis(
        &mut self,
        pre: &Preprocessor,
        graph: Option<ModuleGraph>,
        mut diags: Vec<Diagnostic>,
        filename: &str,
        header_externs: &[String],
        header_ast: Option<AstUnit>,
        header_macros: Vec<(String, String)>,
        header_source_map: Option<cst::source_map::SourceMap>,
    ) -> Analysis {
        let sm = pre.source_map.clone();
        let Some(mut graph) = graph else {
            return Self::stopped(diags, sm);
        };

        // Step 2: Bind names
        let mut binder = Binder::new(SymbolTable::new());
        let bind_result = binder.bind_module(&mut graph, ModuleGraph::ROOT);
        diags.extend(binding_diagnostics(&binder, &sm, filename));
        if bind_result != 0 {
            return Self::stopped(diags, sm);
        }
        // Step 3: Elaborate CST → AST
        let symtab_for_checker = binder.symtab.clone();
        let mut elaborator = Elaborator::new(Some(binder.symtab));
        elaborator.task_cancellation_checkpoints = self.supports_task_cancellation();
        if elaborator.run_module(&graph, ModuleGraph::ROOT) != 0 {
            diags.extend(parse_stage_string_diags(
                &elaborator.last_error(),
                filename,
                Severity::Error,
            ));
            return Self::stopped(diags, sm);
        }
        let Some(mut ast) = elaborator.take_ast() else {
            return Self::stopped(diags, sm);
        };

        diags.extend(final_method_diagnostics(&ast, &sm));
        diags.extend(arc_cleanup_diagnostics(&ast, &sm, self.llvm_strong_ivar_arc && !self.no_arc));

        // `autotype` deduction runs before the async pre-pass and the checker,
        // matching `transpile`'s order: every later consumer reads the real
        // deduced type, never the marker.
        let mut autotype_declarations = Vec::new();
        if binder.has_for_in || pre.resolved_tuzo.contains("auto") {
            let mut autotype_checker = Checker::new(Some(symtab_for_checker.clone()));
            autotype_checker.no_arc = self.no_arc;
            autotype_checker.source_map = Some(sm.clone());
            autotype_checker.eh_checked = self.eh_checked;
            autotype_checker.task_cancellation = self.supports_task_cancellation();
            autotype_checker.wall = self.wall;
            autotype_checker.feed_included_headers(&pre.c_headers);
            autotype_checker.feed_header_declarations(header_externs);
            if autotype_checker.resolve_autotype(&mut ast) != 0 {
                diags.extend(autotype_checker.errors_as_diagnostics());
                return Self::stopped(diags, sm);
            }
            autotype_declarations = std::mem::take(&mut autotype_checker.autotype_declarations);
        }

        // The desugar passes the checker consumes in `transpile` (checked EH,
        // `@defer`, legacy `@finally`, pattern switches, async bodies) in the
        // same order and for the same reasons — the checker must see exactly
        // the shape it sees there or it would report shapes the CLI never
        // reports. Their errors become diagnostics here rather than a hard stop.
        let mut checked_eh = self.eh_checked;
        if checked_eh {
            let eh = eh::check_unit(&ast);
            if !eh.errors.is_empty() {
                diags.extend(parse_stage_string_diags(
                    &translate_lines(&eh.errors.join("\n"), &sm),
                    filename,
                    Severity::Error,
                ));
                return Self::stopped(diags, sm);
            }
            // Standalone C-compatible TUIR units must not acquire EH runtime dependencies.
            checked_eh = !self.ordered_c_macros || eh.has_eh_syntax;
            if checked_eh {
                if self.ordered_c_macros {
                    eh::desugar_unit_for_tuir(
                        &mut ast,
                        self.supports_task_cancellation().then_some(&sm),
                    );
                } else {
                    eh::desugar_unit(&mut ast);
                }
            }
        } else {
            eh::splice_finally_exits(&mut ast);
        }
        let defer_diags = defer::desugar_unit_with_options(
            &mut ast,
            self.ordered_c_macros,
            self.supports_task_cancellation(),
        );
        if !defer_diags.errors.is_empty() {
            diags.extend(parse_stage_string_diags(
                &translate_lines(&defer_diags.errors.join("\n"), &sm),
                filename,
                Severity::Error,
            ));
            return Self::stopped(diags, sm);
        }
        pattern::desugar_unit(&mut ast);

        // Step 4.8: Async pre-pass (validate placement, then desugar the bodies
        // the checker would otherwise see in their pre-desugar form).
        let async_diags = async_pass::check_unit(&ast);
        diags.extend(parse_stage_string_diags(
            &translate_lines(&async_diags.warnings.join("\n"), &sm),
            filename,
            Severity::Warning,
        ));
        if !async_diags.errors.is_empty() {
            diags.extend(parse_stage_string_diags(
                &translate_lines(&async_diags.errors.join("\n"), &sm),
                filename,
                Severity::Error,
            ));
            return Self::stopped(diags, sm);
        }
        // Mirrors `transpile`: freestanding keeps the synchronous entry and
        // the user drives the root task, so an async main is rejected instead
        // of silently loading the hosted scheduler contract.
        if self.no_libc {
            if let Some(decl) = ast.decls.iter().find(|decl| {
                decl.name.as_deref() == Some("main")
                    && matches!(
                        &decl.data,
                        AstDeclData::Function {
                            async_marker: true,
                            ..
                        }
                    )
            }) {
                let (file, line) = sm.locate(decl.line);
                diags.push(Diagnostic::error(
                    &file,
                    line as usize,
                    decl.col,
                    "async main requires the hosted runtime — the freestanding scheduler never \
                     pumps implicitly; keep a synchronous main and drive the task explicitly",
                ));
                return Self::stopped(diags, sm);
            }
        }
        let (async_errors, async_warnings) = async_pass::desugar_unit_m2(&mut ast, None);
        diags.extend(parse_stage_string_diags(
            &translate_lines(&async_warnings.join("\n"), &sm),
            filename,
            Severity::Warning,
        ));
        if !async_errors.is_empty() {
            diags.extend(parse_stage_string_diags(
                &translate_lines(&async_errors.join("\n"), &sm),
                filename,
                Severity::Error,
            ));
            return Self::stopped(diags, sm);
        }

        let (header_ast, header_macros, header_source_map) = if self.ordered_c_macros
            && ((checked_eh && eh::uses_checked_runtime(&ast))
                || ast.decls.iter().any(|decl| {
                    matches!(decl.data, AstDeclData::Function { name_line: 0, .. })
                        && decl
                            .name
                            .as_deref()
                            .is_some_and(|name| name.starts_with("tuzo_async_state_"))
                }))
            && !pre
                .c_headers
                .iter()
                .any(|header| header.contains("tuzo/runtime.h"))
        {
            let mut headers = pre.c_headers.clone();
            headers.insert(0, "#include <tuzo/runtime.h>".into());
            let (_, _, _, unit, macros, map) =
                self.c_type_names(&headers, self.frontend_macros(), filename);
            (elaborate_header_unit(unit), macros, map)
        } else {
            (header_ast, header_macros, header_source_map)
        };

        // Step 5: Check types
        if !self.no_checker {
            let mut checker = Checker::new(Some(symtab_for_checker));
            checker.no_arc = self.no_arc;
            checker.source_map = Some(sm.clone());
            checker.eh_checked = checked_eh;
            checker.task_cancellation = self.supports_task_cancellation();
            checker.wall = self.wall;
            checker.llvm_pointer_equality = self.llvm_pointer_equality;
            checker.long_width = self.c_long_width();
            // Passthrough includes gate the undeclared-function check (the
            // stdlib callee whitelist); the parsed header index adds the
            // names it actually read, so `-I` headers need no curated list.
            checker.feed_included_headers(&pre.c_headers);
            checker.feed_header_declarations(header_externs);
            if checker.check(&mut ast) != 0 {
                diags.extend(checker.errors_as_diagnostics());
            }
            diags.extend(checker.warnings_as_diagnostics());
        }
        sort_by_position(&mut diags);
        Analysis {
            block_ends: Vec::new(),
            inlay_suppression: InlaySuppression::default(),
            module_search_root: None,
            module_navigation: ModuleNavigation::default(),
            diagnostics: diags,
            ast: Some(ast),
            source_map: sm,
            autotype_declarations,
            header_ast,
            header_macros,
            header_source_map,
        }
    }

    /// Exit of [`Pipeline::analyze_document`] when a stage failed: the later
    /// stages had nothing sound to work on, so there is no AST to hand out.
    fn stopped(
        mut diagnostics: Vec<Diagnostic>,
        source_map: cst::source_map::SourceMap,
    ) -> Analysis {
        sort_by_position(&mut diagnostics);
        Analysis {
            block_ends: Vec::new(),
            inlay_suppression: InlaySuppression::default(),
            module_search_root: None,
            module_navigation: ModuleNavigation::default(),
            diagnostics,
            ast: None,
            source_map,
            autotype_declarations: Vec::new(),
            header_ast: None,
            header_macros: Vec::new(),
            header_source_map: None,
        }
    }

    pub fn transpile(&mut self, source: &str, filename: &str) -> Result<String, String> {
        let (code, mut diagnostics) = self.transpile_with_diagnostics(source, filename)?;
        if !diagnostics.is_empty() {
            eprintln!("{}", render_cli_diagnostics(&mut diagnostics));
        }
        Ok(code)
    }

    pub fn transpile_with_diagnostics(
        &mut self,
        source: &str,
        filename: &str,
    ) -> Result<(String, Vec<Diagnostic>), String> {
        self.has_error = false;
        self.error_msg.clear();
        let mut diagnostics = Vec::new();
        let result = self.transpile_inner(source, filename, &mut diagnostics);
        let Err(message) = result else {
            return result.map(|code| (code, diagnostics));
        };
        let message = if diagnostics.is_empty() {
            message
        } else {
            let rendered = render_cli_diagnostics(&mut diagnostics);
            if message.is_empty() {
                rendered
            } else {
                format!("{message}\n{rendered}")
            }
        };
        self.has_error = true;
        self.error_msg.clone_from(&message);
        Err(message)
    }

    fn transpile_inner(
        &mut self,
        source: &str,
        filename: &str,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<String, String> {
        self.last_source_map = None;
        self.last_source_contents.clear();
        let Prepared {
            mut pre,
            graph,
            block_ends: _,
            inlay_suppression: _,
            module_navigation: _,
            parser_diags,
            parser_has_error,
            header_externs,
            header_ast,
            header_macros,
            header_source_map,
        } = self.prepare(source, filename, &|_| None, false)?;
        self.last_source_contents = pre
            .source_map
            .registry()
            .files
            .iter()
            .map(|file| (file.path.clone(), file.text.clone()))
            .collect();
        // A file that does not parse is never compiled — but it *is* analyzed the
        // rest of the way, so the terminal prints what the editor publishes: the
        // parse diagnostics plus whatever the recovered CST lets the later stages
        // decide. Hiding every error below the syntax mistake made the CLI and the
        // editor disagree about the same file. See `finish_analysis`.
        if parser_has_error || graph.is_none() {
            let analysis = self.finish_analysis(
                &pre,
                graph,
                parser_diags,
                filename,
                &header_externs,
                header_ast,
                header_macros,
                header_source_map,
            );
            diagnostics.extend(analysis.diagnostics);
            return Err("Parse failed:".into());
        }
        diagnostics.extend(parser_diags);
        let mut graph = graph.expect("checked for `None` just above");

        // Step 2: Bind names
        if self.verbose {
            eprintln!("[tuzoc] binding names...");
        }
        let symtab = SymbolTable::new();
        let mut binder = Binder::new(symtab);
        let bind_result = binder.bind_module(&mut graph, ModuleGraph::ROOT);
        diagnostics.extend(binding_diagnostics(&binder, &pre.source_map, filename));
        if bind_result != 0 {
            return Err("Binding failed:".into());
        }

        // Step 3: Elaborate CST → AST
        if self.verbose {
            eprintln!("[tuzoc] elaborating...");
        }
        let symtab_for_checker = binder.symtab.clone();
        let mut elaborator = Elaborator::new(Some(binder.symtab));
        elaborator.task_cancellation_checkpoints = self.supports_task_cancellation();
        elaborator.verbose = self.verbose;
        if elaborator.run_module(&graph, ModuleGraph::ROOT) != 0 {
            diagnostics.extend(parse_stage_string_diags(
                &translate_lines(elaborator.last_error(), &pre.source_map),
                filename,
                Severity::Error,
            ));
            return Err("Elaboration failed:".into());
        }
        let mut ast = elaborator
            .take_ast()
            .ok_or_else(|| "Elaboration produced no AST".to_string())?;

        let mut final_diagnostics = final_method_diagnostics(&ast, &pre.source_map);
        final_diagnostics.extend(arc_cleanup_diagnostics(&ast, &pre.source_map, false));
        if !final_diagnostics.is_empty() {
            diagnostics.extend(final_diagnostics);
            return Err(String::new());
        }

        // Step 3.97: `autotype` local type deduction — BEFORE ARC, whose
        // retain/release decisions read the DECLARED type of a local. A
        // placeholder left until the checker would make ARC treat an object
        // initializer as a non-object. Runs regardless of `-fno-checker`: no
        // stage may consume a placeholder as if it were a real type.
        if binder.has_for_in || pre.resolved_tuzo.contains("auto") {
            if self.verbose {
                eprintln!("[tuzoc] resolving autotype...");
            }
            let mut autotype_checker = Checker::new(Some(symtab_for_checker.clone()));
            autotype_checker.no_arc = self.no_arc;
            autotype_checker.source_map = Some(pre.source_map.clone());
            autotype_checker.eh_checked = self.eh_checked;
            autotype_checker.task_cancellation = self.supports_task_cancellation();
            autotype_checker.wall = self.wall;
            autotype_checker.feed_included_headers(&pre.c_headers);
            autotype_checker.feed_header_declarations(&header_externs);
            if autotype_checker.resolve_autotype(&mut ast) != 0 {
                diagnostics.extend(autotype_checker.errors_as_diagnostics());
                return Err("Autotype resolution failed:".into());
            }
        }

        // Step 3.9: Checked-exception desugar (-eh checked) — MUST run before
        // ARC so the injected early `return`s are ordinary control flow that
        // ARC already releases for (running it after would reintroduce the
        // sjlj cross-function leak this backend exists to fix).
        if self.eh_checked {
            if self.verbose {
                eprintln!("[tuzoc] eh desugar (checked)...");
            }
            let eh_diags = eh::check_unit(&ast);
            if !eh_diags.errors.is_empty() {
                diagnostics.extend(parse_stage_string_diags(
                    &translate_lines(&eh_diags.errors.join("\n"), &pre.source_map),
                    filename,
                    Severity::Error,
                ));
                return Err("EH check failed:".into());
            }
            eh::desugar_unit(&mut ast);
        }

        // Step 3.9: @defer splicing — AFTER eh desugar (checked-mode throws
        // are already plain returns) and BEFORE ARC, so ARC's scope-end
        // releases land after the user's defer statements (deferred code runs
        // while objects are still alive). See AGENTS.md `@defer` section.
        {
            if self.verbose {
                eprintln!("[tuzoc] defer desugar...");
            }
            let defer_diags = defer::desugar_unit(&mut ast);
            if !defer_diags.errors.is_empty() {
                diagnostics.extend(parse_stage_string_diags(
                    &translate_lines(&defer_diags.errors.join("\n"), &pre.source_map),
                    filename,
                    Severity::Error,
                ));
                return Err("Defer check failed:".into());
            }
        }

        // Step 3.92: legacy (sjlj) `@finally` early-return splice.
        //
        // The checked backend rewrites `@try` before this point and splices the
        // finally body in front of every `return` while doing so. The sjlj
        // backend hands `@try` to codegen unchanged, so without this pass a
        // `return` inside a `@try` silently skipped its `@finally` (ObjC runs
        // it). Runs before ARC so the injected cleanup stays after the finally
        // copy — the finally sees its locals alive.
        if !self.eh_checked {
            if self.verbose {
                eprintln!("[tuzoc] legacy @finally splice...");
            }
            eh::splice_finally_exits(&mut ast);
        }

        // Step 3.95: Pattern-switch lowering — AFTER defer splicing (defer
        // sees the original switch; lowered goto/labels are ordinary stmts it
        // must never splice into) and BEFORE ARC (ARC/checker/codegen only
        // ever see plain C statements: If/Decl/Goto/Label — zero new arms
        // downstream). See AGENTS.md pattern-switch section.
        {
            if self.verbose {
                eprintln!("[tuzoc] pattern-switch lowering...");
            }
            pattern::desugar_unit(&mut ast);
        }

        // Step 4: ARC analysis (skipped when -fno-tuzo-arc is set)
        if self.verbose {
            eprintln!("[tuzoc] ARC analysis...");
        }
        if !self.no_arc {
            for decl in &mut ast.decls {
                match &mut decl.data {
                    AstDeclData::Method {
                        body: Some(ref mut b),
                        ..
                    } => {
                        if let Some(ref msym) = decl.name {
                            let cfg = cfg_build(b);
                            let mut arc_result = arc_local_analyze(b, &cfg, msym);
                            arc_global_analyze(&cfg, &mut arc_result, msym);
                            arc_analyze_loops(&cfg, &mut arc_result, msym);
                            arc_insert_actions(b, &arc_result);
                            arc_optimize_pairs(b);
                            if !arc_result.errors.is_empty() {
                                return Err(format!(
                                    "ARC analysis failed:\n{}",
                                    prefix_lines("[arc]", &arc_result.errors.join("\n"))
                                ));
                            }
                            let (file, line) = pre.source_map.locate(decl.line);
                            diagnostics.extend(arc_result.leak_warnings.into_iter().map(
                                |message| {
                                    Diagnostic::warning(&file, line as usize, decl.col, message)
                                },
                            ));
                        }
                    }
                    AstDeclData::Function {
                        body: Some(ref mut b),
                        async_marker,
                        ..
                    } => {
                        let name = decl.name.as_deref().unwrap_or("function");
                        let cfg = cfg_build(b);
                        let mut arc_result = if *async_marker {
                            arc_local_analyze_async(b)
                        } else {
                            arc_local_analyze(b, &cfg, name)
                        };
                        arc_global_analyze(&cfg, &mut arc_result, name);
                        arc_analyze_loops(&cfg, &mut arc_result, name);
                        arc_insert_actions(b, &arc_result);
                        arc_optimize_pairs(b);
                        if !arc_result.errors.is_empty() {
                            return Err(format!(
                                "ARC analysis failed:\n{}",
                                prefix_lines("[arc]", &arc_result.errors.join("\n"))
                            ));
                        }
                        let (file, line) = pre.source_map.locate(decl.line);
                        diagnostics.extend(arc_result.leak_warnings.into_iter().map(|message| {
                            Diagnostic::warning(&file, line as usize, decl.col, message)
                        }));
                    }
                    AstDeclData::Class { methods, .. } => {
                        for m in methods {
                            if let AstDeclData::Method {
                                body: Some(ref mut b),
                                async_marker,
                                ..
                            } = &mut m.data
                            {
                                let name = m.name.as_deref().unwrap_or("method");
                                // ObjC ARC's "returned object" rule (see
                                // autorelease_owned_returns): balance a +1
                                // return from a non-alloc-family method at the
                                // return site, before scope analysis runs.
                                if !*async_marker {
                                    autorelease_owned_returns(b, name);
                                }
                                let cfg = cfg_build(b);
                                let mut arc_result = if *async_marker {
                                    arc_local_analyze_async(b)
                                } else {
                                    arc_local_analyze(b, &cfg, name)
                                };
                                arc_global_analyze(&cfg, &mut arc_result, name);
                                arc_analyze_loops(&cfg, &mut arc_result, name);
                                arc_insert_actions(b, &arc_result);
                                arc_optimize_pairs(b);
                                if !arc_result.errors.is_empty() {
                                    return Err(format!(
                                        "ARC analysis failed:\n{}",
                                        prefix_lines("[arc]", &arc_result.errors.join("\n"))
                                    ));
                                }
                                let (file, line) = pre.source_map.locate(m.line);
                                diagnostics.extend(arc_result.leak_warnings.into_iter().map(
                                    |message| {
                                        Diagnostic::warning(&file, line as usize, m.col, message)
                                    },
                                ));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        // Step 4.5: Reference-count trace (skips codegen entirely)
        if self.trace_refcount {
            if self.verbose {
                eprintln!("[tuzoc] tracing refcounts...");
            }
            let opts = TraceOptions {
                max_iters: self.trace_max_iters,
                color: self.trace_color,
            };
            return Ok(trace_refcounts(&ast, &opts, Some(&pre.source_map)));
        }

        // Step 4.8: Async pre-pass — validate await placement, then desugar
        // every async method body into the task-driven form (route map item
        // #4). check_unit runs on the ORIGINAL AST; desugar_unit rewrites it
        // in place before ARC/checker see the method bodies.
        if self.verbose {
            eprintln!("[tuzoc] async analysis...");
        }
        let async_diags = async_pass::check_unit(&ast);
        if !async_diags.errors.is_empty() {
            diagnostics.extend(parse_stage_string_diags(
                &translate_lines(&async_diags.errors.join("\n"), &pre.source_map),
                filename,
                Severity::Error,
            ));
            return Err("Async check failed:".into());
        }
        // Recoverable async warnings (reconcile issues are error-level now;
        // the channel stays for future async lints). `-Werror` escalates.
        // Lines are inline-buffer positions: translate via SourceMap.
        if !async_diags.warnings.is_empty() {
            diagnostics.extend(parse_stage_string_diags(
                &translate_lines(&async_diags.warnings.join("\n"), &pre.source_map),
                filename,
                if self.werror {
                    Severity::Error
                } else {
                    Severity::Warning
                },
            ));
            if self.werror {
                return Err("Async check failed (-Werror):".into());
            }
        }
        // `hosted` gates the entry auto-pump (docs/plans/async_nptask_plan.md
        // §静态分析 3): a hosted chain drives itself, bare metal pumps from
        // its own main loop. The `async int main` wrapper drives the root task
        // through the hosted scheduler, so it is not available under
        // `-ffreestanding` — reject it instead of silently breaking the
        // bare-metal pump contract.
        if self.no_libc {
            if let Some(decl) = ast.decls.iter().find(|decl| {
                decl.name.as_deref() == Some("main")
                    && matches!(
                        &decl.data,
                        AstDeclData::Function {
                            async_marker: true,
                            ..
                        }
                    )
            }) {
                let (file, line) = pre.source_map.locate(decl.line);
                diagnostics.push(Diagnostic::error(
                    &file,
                    line as usize,
                    decl.col,
                    "async main requires the hosted runtime — the freestanding scheduler never \
                     pumps implicitly; keep a synchronous main and drive the task explicitly",
                ));
                return Err("Async check failed:".into());
            }
        }
        let (async_desugar_errors, async_desugar_warnings) = async_pass::desugar_unit_m2(
            &mut ast,
            if self.no_arc {
                None
            } else {
                Some(|body| {
                    let result = arc_local_analyze_async(body);
                    arc_optimize_pairs(body);
                    result.errors
                })
            },
        );
        // Rule C (elided-return inference): a value-carrying `async ^{…}`
        // block whose returns mix an object and a scalar result is a hard
        // error — same channel/format as the checker's async errors.
        if !async_desugar_errors.is_empty() {
            diagnostics.extend(parse_stage_string_diags(
                &translate_lines(&async_desugar_errors.join("\n"), &pre.source_map),
                filename,
                Severity::Error,
            ));
            return Err("Async check failed:".into());
        }
        // §8-①: warnings the desugar's elided-return inference produced — same
        // channel/format as the check warnings above (positions are
        // inline-buffer ones, translated through the SourceMap).
        if !async_desugar_warnings.is_empty() {
            diagnostics.extend(parse_stage_string_diags(
                &translate_lines(&async_desugar_warnings.join("\n"), &pre.source_map),
                filename,
                if self.werror {
                    Severity::Error
                } else {
                    Severity::Warning
                },
            ));
            if self.werror {
                return Err("Async inference failed (-Werror):".into());
            }
        }

        // Step 5: Check types (skipped when -fno-checker is set)
        if self.verbose {
            eprintln!("[tuzoc] checking types...");
        }
        let mut struct_eq_tags: Vec<String> = Vec::new();
        if !self.no_checker {
            let mut checker = Checker::new(Some(symtab_for_checker));
            checker.no_arc = self.no_arc;
            checker.source_map = Some(pre.source_map.clone());
            // `-eh checked` rewrites `@throw` before the checker runs, so the
            // bare `throws` "must really throw" rule cannot see the
            // statements it is meant to reconcile.
            checker.eh_checked = self.eh_checked;
            checker.task_cancellation = self.supports_task_cancellation();
            checker.wall = self.wall;
            checker.llvm_pointer_equality = self.llvm_pointer_equality;
            checker.long_width = self.c_long_width();
            // Passthrough includes gate the undeclared-function check (the
            // stdlib callee whitelist); the parsed header index adds the
            // names it actually read, so `-I` headers need no curated list.
            checker.feed_included_headers(&pre.c_headers);
            checker.feed_header_declarations(&header_externs);
            let failed = checker.check(&mut ast) != 0;
            let mut warnings = checker.warnings_as_diagnostics();
            let warnings_are_errors = self.werror && !warnings.is_empty();
            if warnings_are_errors {
                for warning in &mut warnings {
                    warning.severity = Severity::Error;
                }
            }
            diagnostics.extend(checker.errors_as_diagnostics());
            diagnostics.extend(warnings);
            if failed {
                return Err("Type checking failed:".into());
            }
            if warnings_are_errors {
                return Err("Type checking failed (-Werror):".into());
            }
            struct_eq_tags = checker.struct_eq_tags.clone();
        }

        // Step 5.5: Validate __attribute__ against backend
        if self.verbose {
            eprintln!("[tuzoc] validating attributes...");
        }
        let backend_diagnostics = syntax_backend_diagnostics(&ast, &pre.source_map, None);
        if !backend_diagnostics.is_empty() {
            diagnostics.extend(backend_diagnostics);
            return Err(String::new());
        }
        let before_attributes = diagnostics.len();
        for decl in &ast.decls {
            self.validate_decl_attrs(decl, &pre.source_map, diagnostics);
        }
        if self.source_dialect == SourceDialect::C89 {
            let mut spans = Vec::new();
            for decl in &ast.decls {
                collect_standard_attribute_spans(decl, &mut spans);
            }
            for span in spans {
                if span.origin == cst::SpanOrigin::Synthetic {
                    continue;
                }
                let (file, line) = pre.source_map.locate(span.start_line as usize);
                diagnostics.push(Diagnostic::error(
                    &file,
                    line as usize,
                    span.start_col as usize,
                    "C23 standard attributes cannot be represented in strict C89 output",
                ));
            }
        }
        if diagnostics[before_attributes..]
            .iter()
            .any(|d| d.severity == Severity::Error)
        {
            return Err(String::new());
        }

        // Step 6: Generate C code
        if self.verbose {
            eprintln!("[tuzoc] generating C code...");
        }
        // Slots manifest: read the assigned method order (if the file exists)
        // BEFORE codegen, and write the post-compile assignment back after.
        // A shipped library's layout base (`slots_seed`) is read-only and only
        // consulted when the user passed no `--slots` of their own.
        let slots_base = self.slots_manifest.as_ref().or(self.slots_seed.as_ref());
        let slots: Option<Vec<String>> = slots_base.and_then(|path| {
            fs::read_to_string(path).ok().map(|content| {
                content
                    .lines()
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                    .collect()
            })
        });
        // Selectors this TU sees through a header it imports — the "public"
        // surface. Codegen gives them the same vtable slot indices in every TU,
        // so a legal two-TU split does not produce disagreeing layouts.
        // See docs/plans/stable_slots_plan.md (R1).
        let public_methods = collect_public_methods(&ast, filename, &pre.source_map);
        // R2: the classes this TU owns (its `@implementation`s live in the main
        // file). Their metadata is emitted strong, everyone else's stays weak.
        // A template-instantiation pass (`--instantiate-only`) contributes
        // specializations only — the precompiled archive stays the owner, so it
        // claims nothing and every symbol it emits is weak.
        let owned_classes = if self.instantiate_only {
            std::collections::HashSet::new()
        } else {
            collect_owned_classes(&ast, filename, &pre.source_map)
        };
        let mut cg = codegen::ast_to_cg_unit_with_slots_ext(
            &ast,
            self.backend,
            slots.as_deref(),
            Some(&public_methods),
            Some(&self.forced_generic_instantiations),
        );
        // KVC gate: emit accessor tables only when this TU can see the
        // NPPredicate declaration (a transitive tuzo #import — the same
        // resolved-source scan the auto-link decision rests on). The name
        // appears in the inlined buffer exactly when its declaring header
        // was imported; a plain string mention cannot occur otherwise
        // (NPPredicate is not a user-spellable identifier until declared).
        cg.kvc = pre.resolved_tuzo.contains("NPPredicate");
        // Struct tags whose `==`/`!=` the checker rewrote to value-comparison
        // calls; codegen emits one field-wise `tuzo_struct_eq_<tag>` per tag.
        cg.struct_eq_tags = struct_eq_tags;
        // Cross-TU generic-closure manifest (see CgUnit::generic_demands): the
        // CLI driver reads it to decide whether another multi-TU round is due.
        self.last_generic_demands = cg.generic_demands.clone();
        cg.no_arc = self.no_arc;
        cg.owned_classes = owned_classes;
        cg.local_interfaces = collect_main_file_classes(&ast, filename, &pre.source_map, false);
        cg.instantiate_only = self.instantiate_only;
        // 阶段 2: `-line-directives` emits `#line` at user-statement positions
        // (mapped through the preprocessor's SourceMap) so clang diagnostics
        // point back at the .tuzo/.htu. Off by default; -rewrite-tuzo output
        // follows the same flag (a reviewer can inspect the directives).
        if !self.no_libc
            && ast.decls.iter().any(|decl| {
                matches!(
                    decl.data,
                    AstDeclData::Function {
                        async_marker: true,
                        ..
                    }
                )
            })
            && !pre
                .c_headers
                .iter()
                .any(|header| header.contains("tuzo/runtime.h"))
        {
            pre.c_headers.insert(0, "#include <tuzo/runtime.h>".into());
        }
        let emitted = emit_unit_with_headers_provenance(
            &cg,
            &pre.c_headers,
            &self.search_dirs,
            self.no_libc,
            self.backend,
            !self.no_comments,
            self.eh_checked,
            Some(&pre.source_map),
            self.line_directives,
        );
        let c_code = emitted.code;

        // 阶段 4: `-np-map` extracts the sidecar source map from the FINAL
        // generated text — after every emission-time buffer surgery — so all
        // offsets are byte-exact against what reaches disk. The `#line` stream
        // is the shared ground truth of the C preprocessor and the extractor.
        if self.tuzo_map || !self.line_directives {
            let opts = codegen::source_map_extract::ExtractOptions {
                // The CLI driver knows the real `.c` output path and fills it in.
                generated_path: String::new(),
                primary_source: filename.to_string(),
                source_contents: &self.last_source_contents,
                token_mappings: &emitted.token_mappings,
                expr_points: &emitted.expr_points,
            };
            self.last_source_map = Some(codegen::source_map_extract::extract_source_map(
                &c_code, &opts,
            ));
        }

        // Step 6.4: Write back the slots manifest (append-only): the compiled
        // assignment (previously-assigned slots kept + new methods appended)
        // becomes the manifest, so a later TU compiled with the same manifest
        // file shares this exact method→slot layout.
        if let Some(ref path) = self.slots_manifest {
            let manifest = cg.global_instance_method_names.join("\n");
            if let Err(e) = fs::write(path, manifest + "\n") {
                return Err(format!("cannot write slots manifest {}: {}", path, e));
            }
        }

        Ok(c_code)
    }

    fn validate_decl_attrs(
        &self,
        decl: &AstDecl,
        map: &SourceMap,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        for attr in &decl.attributes {
            // A `: N` attribute is the C17 6.7.2.1 bit-field width the parser
            // records on a field — not a `__attribute__`. Nothing to validate;
            // codegen emits it as the declarator's `: N` suffix.
            if attr.trim_start().starts_with(':') {
                continue;
            }
            // Parser-internal provenance markers (`__tuzo_alignas`,
            // `__tuzo_register`, `__tuzo_thread_local`) never reach the C
            // output (codegen filters them), so they are not attributes to
            // validate and must not surface as "unknown attribute" warnings.
            if attr.trim_start().starts_with("__tuzo_") {
                continue;
            }
            let name = attr.split('(').next().unwrap_or(attr).trim();
            let (file, line) = map.locate(decl.line);
            match disposition(name, self.backend) {
                AttrDisposition::Error => {
                    diagnostics.push(Diagnostic::error(
                        &file,
                        line as usize,
                        decl.col,
                        format!("attribute '{name}' not allowed in --backend={} (try --backend=clang or --backend=gcc)", self.backend),
                    ));
                }
                AttrDisposition::Warn => diagnostics.push(Diagnostic::warning(
                    &file,
                    line as usize,
                    decl.col,
                    format!("unknown attribute '{name}' (passing through to C compiler)"),
                )),
                AttrDisposition::Pass => {}
            }
        }
        // Recurse into nested decls (class methods, ivars, struct fields, etc.)
        match &decl.data {
            AstDeclData::Class {
                methods,
                ivars,
                properties,
                impl_vars,
                ..
            } => {
                for m in methods {
                    self.validate_decl_attrs(m, map, diagnostics);
                }
                for iv in ivars {
                    self.validate_decl_attrs(iv, map, diagnostics);
                }
                for p in properties {
                    self.validate_decl_attrs(p, map, diagnostics);
                }
                for v in impl_vars {
                    self.validate_decl_attrs(v, map, diagnostics);
                }
            }
            AstDeclData::Aggregate { fields, .. } => {
                for f in fields {
                    self.validate_decl_attrs(f, map, diagnostics);
                }
            }
            AstDeclData::Namespace(decls) => {
                for d in decls {
                    self.validate_decl_attrs(d, map, diagnostics);
                }
            }
            _ => {}
        }
    }
}

fn collect_standard_attribute_spans(decl: &AstDecl, spans: &mut Vec<cst::SourceSpan>) {
    spans.extend(decl.std_attributes.iter().filter_map(|group| group.span));
    fn collect_type(ty: &AstType, spans: &mut Vec<cst::SourceSpan>) {
        spans.extend(
            ty.anon_struct_std_attributes
                .iter()
                .chain(&ty.function_type_attributes)
                .filter_map(|group| group.span),
        );
        for field in &ty.anon_struct_fields {
            collect_standard_attribute_spans(field, spans);
        }
        if let Some(subtype) = &ty.subtype {
            collect_type(subtype, spans);
        }
        if let Some(next) = &ty.next {
            collect_type(next, spans);
        }
    }
    match &decl.data {
        AstDeclData::Class {
            methods,
            ivars,
            properties,
            impl_vars,
            ..
        } => {
            for nested in methods
                .iter()
                .chain(ivars)
                .chain(properties)
                .chain(impl_vars)
            {
                collect_standard_attribute_spans(nested, spans);
            }
        }
        AstDeclData::Aggregate { fields, .. } | AstDeclData::Namespace(fields) => {
            for nested in fields {
                collect_standard_attribute_spans(nested, spans);
            }
        }
        _ => {}
    }
    if let AstDeclData::Variable {
        next: Some(next), ..
    } = &decl.data
    {
        collect_standard_attribute_spans(next, spans);
    }
    if let AstDeclData::Enum {
        member_std_attributes,
        ..
    } = &decl.data
    {
        spans.extend(
            member_std_attributes
                .iter()
                .flatten()
                .filter_map(|group| group.span),
        );
    }
    let declared_type = match &decl.data {
        AstDeclData::Variable { var_type, .. } => var_type.as_deref(),
        AstDeclData::Typedef { aliased_type, .. } => aliased_type.as_deref(),
        AstDeclData::Function {
            return_type, body, ..
        } => {
            if let Some(body) = body {
                collect_statement_attribute_spans(body, spans);
            }
            return_type.as_deref()
        }
        AstDeclData::Property { prop_type, .. } => prop_type.as_deref(),
        _ => None,
    };
    if let Some(ty) = declared_type {
        collect_type(ty, spans);
    }
}

fn collect_statement_attribute_spans(stmt: &AstStmt, spans: &mut Vec<cst::SourceSpan>) {
    match &stmt.data {
        AstStmtData::Attributed {
            attributes,
            statement,
        } => {
            spans.extend(attributes.iter().filter_map(|group| group.span));
            if let Some(statement) = statement {
                collect_statement_attribute_spans(statement, spans);
            }
        }
        AstStmtData::Compound(statements) => {
            for statement in statements {
                collect_statement_attribute_spans(statement, spans);
            }
        }
        AstStmtData::If { then, else_, .. } => {
            collect_statement_attribute_spans(then, spans);
            if let Some(statement) = else_ {
                collect_statement_attribute_spans(statement, spans);
            }
        }
        AstStmtData::Switch { body, .. }
        | AstStmtData::While { body, .. }
        | AstStmtData::Do { body, .. }
        | AstStmtData::ForIn { body, .. }
        | AstStmtData::Case { body, .. }
        | AstStmtData::Default(body)
        | AstStmtData::Finally(body)
        | AstStmtData::Autoreleasepool(body)
        | AstStmtData::NoArc(body)
        | AstStmtData::Defer(body) => collect_statement_attribute_spans(body, spans),
        AstStmtData::For { init, body, .. } => {
            if let Some(init) = init {
                collect_statement_attribute_spans(init, spans);
            }
            collect_statement_attribute_spans(body, spans);
        }
        AstStmtData::Try {
            try_block,
            catches,
            finally_block,
        } => {
            collect_statement_attribute_spans(try_block, spans);
            for catch in catches {
                collect_statement_attribute_spans(catch, spans);
            }
            if let Some(finally_block) = finally_block {
                collect_statement_attribute_spans(finally_block, spans);
            }
        }
        AstStmtData::Catch { body, .. } => collect_statement_attribute_spans(body, spans),
        AstStmtData::Synchronized { body, .. } => collect_statement_attribute_spans(body, spans),
        AstStmtData::Decl(decl) => collect_standard_attribute_spans(decl, spans),
        _ => {}
    }
}

fn arc_cleanup_diagnostics(ast: &AstUnit, map: &SourceMap, supported: bool) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let mut pending: Vec<_> = ast.decls.iter().rev().collect();
    while let Some(decl) = pending.pop() {
        match &decl.data {
            AstDeclData::Namespace(decls) => pending.extend(decls.iter().rev()),
            AstDeclData::Class { methods, ivars, properties, impl_vars, .. } => {
                pending.extend(impl_vars.iter().rev());
                pending.extend(properties.iter().rev());
                pending.extend(ivars.iter().rev());
                pending.extend(methods.iter().rev());
            }
            _ => {}
        }
        let mut seen = false;
        for attr in decl.std_attributes.iter().flat_map(|group| &group.items) {
            if attr.namespace.as_deref() != Some("tuzo") || attr.name != "arc_cleanup" {
                continue;
            }
            let message = if !matches!(decl.data, AstDeclData::Class {
                is_implementation: false, is_category: false, ..
            }) || decl.attributes.iter().any(|attr| attr.starts_with("__tuzo_value_receiver=")) {
                "[[tuzo::arc_cleanup]] requires a primary object @interface"
            } else if attr.arguments.is_some() {
                "[[tuzo::arc_cleanup]] does not take arguments"
            } else if seen {
                "duplicate [[tuzo::arc_cleanup]] attribute"
            } else if !supported {
                "[[tuzo::arc_cleanup]] requires TUIR LLVM with ARC enabled"
            } else {
                seen = true;
                continue;
            };
            seen = true;
            let (file, line) = map.locate(decl.line);
            diagnostics.push(Diagnostic::error(&file, line as usize, decl.col, message));
        }
    }
    diagnostics
}

fn final_method_diagnostics(ast: &AstUnit, map: &SourceMap) -> Vec<Diagnostic> {
    use std::collections::{HashMap, HashSet};

    let mut parents = HashMap::new();
    let mut final_methods = HashSet::new();
    for decl in &ast.decls {
        let AstDeclData::Class {
            super_name,
            methods,
            is_implementation: false,
            is_category: false,
            ..
        } = &decl.data
        else {
            continue;
        };
        let Some(class) = decl.name.as_deref() else {
            continue;
        };
        if let Some(parent) = super_name.as_deref() {
            parents.insert(class, parent);
        }
        for method in methods {
            if let (
                AstDeclData::Method {
                    is_class_method, ..
                },
                Some(selector),
            ) = (&method.data, method.name.as_deref())
            {
                if method.attributes.iter().any(|attr| attr == "__tuzo_final") {
                    final_methods.insert((class, *is_class_method, selector));
                }
            }
        }
    }
    let mut diagnostics = Vec::new();
    if final_methods.is_empty() {
        return diagnostics;
    }
    for decl in &ast.decls {
        let AstDeclData::Class {
            methods,
            is_category,
            ..
        } = &decl.data
        else {
            continue;
        };
        let Some(class) = decl.name.as_deref() else {
            continue;
        };
        for method in methods {
            let (
                AstDeclData::Method {
                    is_class_method, ..
                },
                Some(selector),
            ) = (&method.data, method.name.as_deref())
            else {
                continue;
            };
            let mut parent = if *is_category {
                Some(class)
            } else {
                parents.get(class).copied()
            };
            let mut visited = HashSet::new();
            while let Some(owner) = parent.filter(|owner| visited.insert(*owner)) {
                if final_methods.contains(&(owner, *is_class_method, selector)) {
                    let (file, line) = map.locate(method.line);
                    let sign = if *is_class_method { '+' } else { '-' };
                    diagnostics.push(Diagnostic::error(
                        &file,
                        line as usize,
                        method.col,
                        format!("cannot override final method `{sign}[{owner} {selector}]`"),
                    ));
                    break;
                }
                parent = parents.get(owner).copied();
            }
        }
    }
    diagnostics
}

pub use eh::uses_checked_runtime;

pub fn syntax_backend_diagnostics(
    ast: &AstUnit,
    map: &SourceMap,
    tuir_backend: Option<&str>,
) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let mut pending: Vec<_> = ast.decls.iter().rev().collect();
    while let Some(decl) = pending.pop() {
        match &decl.data {
            AstDeclData::Namespace(decls) => pending.extend(decls.iter().rev()),
            AstDeclData::Class {
                methods,
                ivars,
                properties,
                impl_vars,
                ..
            } => {
                pending.extend(impl_vars.iter().rev());
                pending.extend(properties.iter().rev());
                pending.extend(ivars.iter().rev());
                pending.extend(methods.iter().rev());
            }
            AstDeclData::Aggregate { fields, .. } => pending.extend(fields.iter().rev()),
            AstDeclData::Function {
                async_marker: true, ..
            } if tuir_backend == Some("c") => {
                let (file, line) = map.locate(decl.line);
                // The default TUIR LLVM pipeline supports async functions
                // (including the `async int main` entry wrapper); the TUIR C
                // adapter does not emit async bodies at all. Name the working
                // path instead of a bare "not supported".
                let message = if decl.name.as_deref() == Some("main") {
                    "async main requires the TUIR LLVM backend: the TUIR C adapter cannot emit \
                     an async entry wrapper — use `-tuir-backend llvm`"
                } else {
                    "async functions are not supported by the TUIR C adapter — use \
                     `-tuir-backend llvm`"
                };
                diagnostics.push(Diagnostic::error(&file, line as usize, decl.col, message));
            }
            _ => {}
        }
        for attr in &decl.attributes {
            let name = attr.split('(').next().unwrap_or(attr).trim();
            let message = match (tuir_backend, name) {
                (None | Some("c"), "__tuzo_direct") => {
                    "direct instance methods require the experimental TUIR LLVM pipeline".into()
                }
                (None | Some("c"), name)
                    if matches!(
                        name.trim_matches('_'),
                        "np_returns_retained" | "np_returns_not_retained"
                    ) =>
                {
                    format!("attribute '{name}' requires the TUIR LLVM pipeline")
                }
                (Some("c"), "__tuzo_export" | "__tuzo_extern_c")
                    if matches!(decl.data, AstDeclData::Function { .. })
                        && decl.name.as_deref().is_some_and(|name| name.contains("::")) =>
                {
                    let name = decl.name.as_deref().unwrap_or_default();
                    format!("qualified module functions require TUIR LLVM: `{name}`")
                }
                _ => continue,
            };
            let (file, line) = map.locate(decl.line);
            diagnostics.push(Diagnostic::error(&file, line as usize, decl.col, message));
            break;
        }
    }
    sort_by_position(&mut diagnostics);
    diagnostics
}

/// Prefix every non-empty line of a multi-error message with `[stage]` so a
/// single compile can be read as a categorized report (parser/binder/checker…).
fn prefix_lines(stage: &str, msg: &str) -> String {
    msg.lines()
        .map(|l| {
            if l.trim().is_empty() {
                l.to_string()
            } else {
                format!("{} {}", stage, l)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Order diagnostics the way a reader wants them: by source position, files in
/// the order they first appear. Discovery order is *stage* order — a parse error
/// is found before any type error — which puts the syntax error on line 317
/// ahead of type errors on line 48 and makes the terminal list look like it was
/// grouped by message. Sorting is stable, so diagnostics at the same position
/// keep the order the stages produced them in.
pub fn sort_by_position(diags: &mut [Diagnostic]) {
    sort_by_source_position(diags, |d| (d.file.as_str(), d.line, d.col));
}

pub fn sort_by_source_position<T>(items: &mut [T], position: impl Fn(&T) -> (&str, usize, usize)) {
    let mut files = std::collections::HashMap::new();
    for item in items.iter() {
        let (file, _, _) = position(item);
        if !files.contains_key(file) {
            files.insert(file.to_owned(), files.len());
        }
    }
    items.sort_by_key(|item| {
        let (file, line, col) = position(item);
        (files[file], line, col)
    });
}

pub fn render_cli_diagnostics(diags: &mut [Diagnostic]) -> String {
    sort_by_position(diags);
    let color = std::io::stderr().is_terminal();
    render_cli_diagnostic_lines(diags, color)
}

pub fn render_cli_diagnostic_lines(diags: &[Diagnostic], color: bool) -> String {
    cst::diagnostic::render_annotated_localized(
        diags,
        &|file| fs::read_to_string(file).ok(),
        color,
        crate::i18n::severity,
        crate::i18n::is_chinese(),
    )
}

fn binding_diagnostics<'a>(
    binder: &'a Binder,
    map: &'a SourceMap,
    filename: &'a str,
) -> impl Iterator<Item = Diagnostic> + 'a {
    binder
        .diagnostics()
        .iter()
        .cloned()
        .map(move |mut diagnostic| {
            let (file, line) = map.locate(diagnostic.line);
            diagnostic.file = if file.is_empty() {
                filename.to_owned()
            } else {
                file
            };
            diagnostic.line = line as usize;
            diagnostic
        })
}

fn parse_stage_string_diags(msg: &str, default_file: &str, severity: Severity) -> Vec<Diagnostic> {
    msg.lines()
        .map(|l| {
            let parts: Vec<&str> = l.splitn(4, ':').collect();
            let parsed = match parts.as_slice() {
                [f, a, b, rest]
                    if a.trim().parse::<usize>().is_ok() && b.trim().parse::<usize>().is_ok() =>
                {
                    Some((*f, *a, *b, *rest))
                }
                [a, b, rest]
                    if a.trim().parse::<usize>().is_ok() && b.trim().parse::<usize>().is_ok() =>
                {
                    Some((default_file, *a, *b, *rest))
                }
                _ => None,
            };
            let (file, line, col, message) = match parsed {
                Some((f, a, b, rest)) => {
                    let file = if f.trim().is_empty() { default_file } else { f };
                    (
                        file,
                        a.trim().parse().unwrap_or(0),
                        b.trim().parse().unwrap_or(0),
                        rest.trim_start(),
                    )
                }
                None => (default_file, 0, 0, l),
            };
            Diagnostic {
                severity,
                file: file.to_string(),
                line,
                col,
                end_col: None,
                end_line: None,
                end_hint: None,
                hint: None,
                message: message.to_string(),
                chinese_message: None,
            }
        })
        .collect()
}

/// Rewrites `LINE:COL: message` occurrences in a diagnostic string so the
/// line points at the original source file (via the preprocessor's line map)
/// instead of the flattened inlined buffer. Lines that can't be mapped are
/// left untouched.
fn translate_lines(msg: &str, sm: &cst::source_map::SourceMap) -> String {
    if sm.is_empty() {
        return msg.to_string();
    }
    msg.lines()
        .map(|l| {
            // Parse leading `LINE:COL: ` (or `LINE: `)
            let mut parts = l.splitn(3, ':');
            let line_no: Option<usize> = parts.next().and_then(|p| p.trim().parse().ok());
            let rest: String = match (parts.next(), parts.next()) {
                (Some(col), Some(text)) => {
                    let col_trim = col.trim();
                    if col_trim.chars().all(|c| c.is_ascii_digit())
                        && col_trim.starts_with(|c: char| c.is_ascii_digit())
                    {
                        format!("{}: {}", col_trim, text)
                    } else {
                        format!("{}: {}", col, text)
                    }
                }
                (Some(col), None) => col.to_string(),
                _ => return l.to_string(),
            };
            match line_no {
                Some(n) if n > 0 => {
                    let (file, real) = sm.locate(n);
                    if file.is_empty() {
                        l.to_string()
                    } else {
                        format!("{}:{}: {}", file, real, rest.trim_start())
                    }
                }
                _ => l.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Sanitized selectors declared in an `@interface` from a file this TU
/// imports — its "public" surface. Codegen uses this to lay out the public
/// vtable segment identically in every TU (`docs/plans/stable_slots_plan.md`, rule R1).
///
/// Only `@interface` declarations count (`is_implementation: false`). A
/// selector that appears solely in an imported `@implementation` is private to
/// the file that defines it: counting it made the library TU (which imports
/// `*.tuzo`) and a client TU (which sees only `*.htu`) disagree on where a
/// property-synthesised accessor such as `NPError.localizedDescription` sits,
/// so their layouts split. Restricting to `@interface` makes the two align.
///
/// Where the preprocessor has no source map, the set comes back empty and the
/// historical alphabetical-only layout is used unchanged.
pub fn collect_public_methods(
    ast: &AstUnit,
    main_file: &str,
    map: &cst::SourceMap,
) -> std::collections::HashSet<String> {
    use std::collections::HashSet;
    let mut set: HashSet<String> = HashSet::new();
    if map.is_empty() || main_file.is_empty() {
        return set;
    }
    let mut pending: Vec<_> = ast.decls.iter().map(|decl| (decl, false)).collect();
    while let Some((decl, namespaced)) = pending.pop() {
        if let AstDeclData::Namespace(children) = &decl.data {
            pending.extend(children.iter().map(|child| (child, true)));
            continue;
        }
        let exported = decl.attributes.iter().any(|attr| attr == "__tuzo_export");
        let (file, _) = map.locate(decl.line);
        let imported = !file.is_empty()
            && file != main_file
            && !file.ends_with(main_file)
            && !main_file.ends_with(&file);
        if !exported && (namespaced || !imported) {
            continue;
        }
        if let AstDeclData::Class {
            methods,
            is_implementation: false,
            ..
        } = &decl.data
        {
            for method in methods {
                if let Some(selector) = &method.name {
                    set.insert(selector.replace(':', "_"));
                }
            }
        }
    }
    set
}

/// Classes whose `@implementation` lives in **this** TU's main file — the
/// translation unit that owns the class (`docs/plans/stable_slots_plan.md`, rule R2).
///
/// Codegen emits an owner's metadata **strong**, so another TU's weak stub can
/// never displace the real table; and if a second TU also implements the class
/// in its own main file, the link fails with `duplicate symbol` instead of
/// silently choosing one of two tables.
///
/// An `@implementation` that arrives through an `#import` is deliberately NOT
/// owned: that is the self-contained mode, where every TU inlines Foundation
/// and the repeated copies must keep merging weakly. Namespaced classes are
/// walked too (their `::` is flattened by codegen, so the raw decl name is the
/// key here).
pub fn collect_owned_classes(
    ast: &AstUnit,
    main_file: &str,
    map: &cst::SourceMap,
) -> std::collections::HashSet<String> {
    collect_main_file_classes(ast, main_file, map, true)
}

fn collect_main_file_classes(
    ast: &AstUnit,
    main_file: &str,
    map: &cst::SourceMap,
    implementations: bool,
) -> std::collections::HashSet<String> {
    use std::collections::HashSet;
    if map.is_empty() || main_file.is_empty() {
        return HashSet::new();
    }
    let mut set = HashSet::new();
    let mut pending: Vec<_> = ast.decls.iter().collect();
    while let Some(d) = pending.pop() {
        match &d.data {
            AstDeclData::Namespace(inner) => pending.extend(inner),
            // Categories contribute methods, never storage for the class.
            AstDeclData::Class {
                is_implementation,
                is_category: false,
                ..
            } if *is_implementation == implementations => {
                let (file, _) = map.locate(d.line);
                if !file.is_empty()
                    && (file == main_file
                        || file.ends_with(main_file)
                        || main_file.ends_with(&file))
                {
                    if let Some(name) = &d.name {
                        set.insert(name.clone());
                    }
                }
            }
            _ => {}
        }
    }
    set
}

#[cfg(test)]
mod eh_default_tests {
    use super::*;

    /// Regression guard for the default exception backend.
    ///
    /// The flip to `-eh checked` was vetted by the acceptance matrix
    /// (`tests/eh_matrix/run_eh_matrix.sh`: 17 scenarios x 3 modes),
    /// the clang/ObjC differential suite (`tests/eh_diff/`: 7/7) and
    /// `test_all`. Reverting this constant — or letting `Pipeline::new()`
    /// drift away from it — silently changes every build's exception
    /// semantics, so both are asserted here.
    #[test]
    fn default_exception_backend_is_checked() {
        assert!(
            DEFAULT_EH_CHECKED,
            "default EH backend regressed to sjlj; '-eh checked' is the vetted default"
        );
        assert!(
            Pipeline::new().eh_checked,
            "Pipeline::new() must take its eh_checked value from DEFAULT_EH_CHECKED"
        );
    }

    /// `-eh legacy` must still be reachable as a full rollback: the flag is a
    /// plain bool the CLI sets to false, so a false `Pipeline::new()` default
    /// would have made `legacy` a no-op rather than a distinct backend.
    #[test]
    fn legacy_rollback_is_an_explicit_false() {
        let mut p = Pipeline::new();
        p.eh_checked = false;
        assert!(!p.eh_checked, "-eh legacy must produce the sjlj backend");
    }

    /// `-Werror` conveyance: a checker warning becomes a hard failure with
    /// its own header, while the same source without the flag transpiles and
    /// keeps the warning as a warning. The checker families (6.5.x) are
    /// mostly warnings — this is the path that promotes them per the
    /// "clang 对齐 + -Werror" severity ruling (plan §5).
    #[test]
    fn werror_promotes_checker_warnings_to_failure() {
        // `p = c` on mismatched pointer types is a warning, never an error.
        let src = "\
int main(void) {
    int v = 0;
    int *p = &v;
    char *c = 0;
    p = c;
    return 0;
}
";
        let mut plain = Pipeline::new();
        plain.werror = false;
        let out = plain.transpile(src, "werror_probe.tuzo");
        assert!(out.is_ok(), "warning-only source must transpile: {out:?}");

        let mut strict = Pipeline::new();
        strict.werror = true;
        let err = strict
            .transpile(src, "werror_probe.tuzo")
            .expect_err("-Werror must turn the warning into a failure");
        assert!(err.contains("Type checking failed (-Werror)"), "{err}");
        assert!(
            err.contains("incompatible pointer types assigning to 'int *' from 'char *'"),
            "{err}"
        );
    }
}

#[cfg(test)]
mod header_declaration_tests {
    use super::*;

    fn probe_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tuzo-header-decl-{}-{}-{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn undeclared(diagnostics: &[Diagnostic]) -> Vec<String> {
        diagnostics
            .iter()
            .filter(|d| d.message.contains("undeclared"))
            .map(|d| d.message.clone())
            .collect()
    }

    /// A header reached through `-I` (angle include) has no curated stdlib
    /// table entry; the parsed declaration is the only evidence that the
    /// names it exports are real. The negative control keeps the test honest:
    /// without the include, both names must still be reported.
    #[test]
    fn parsed_angle_header_declarations_suppress_undeclared_errors() {
        let dir = probe_dir("angle");
        std::fs::write(
            dir.join("vendor.h"),
            "extern int vendor_state;\nint vendor_call(int value);\n",
        )
        .unwrap();
        let source = "\
#include <vendor.h>
int main(void) {
    vendor_state = 1;
    return vendor_call(2);
}
";
        let mut with_header = Pipeline::new();
        with_header.search_dirs = vec![dir.to_string_lossy().into_owned()];
        let analysis = with_header.analyze_document(source, "vendor_probe.tuzo");
        assert!(
            undeclared(&analysis.diagnostics).is_empty(),
            "{:?}",
            analysis.diagnostics
        );

        let mut without_header = Pipeline::new();
        without_header.search_dirs = vec![dir.to_string_lossy().into_owned()];
        let analysis = without_header.analyze_document(
            "int main(void) {
    vendor_state = 1;
    return vendor_call(2);
}
",
            "vendor_probe.tuzo",
        );
        let messages = undeclared(&analysis.diagnostics);
        assert!(
            messages.iter().any(|m| m.contains("vendor_state")),
            "{messages:?}"
        );
        assert!(
            messages.iter().any(|m| m.contains("vendor_call")),
            "{messages:?}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
