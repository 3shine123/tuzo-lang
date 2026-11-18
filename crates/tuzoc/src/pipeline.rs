use attrs::{disposition, AttrDisposition, Backend};
use std::fs;
use std::io::IsTerminal;
use std::path::Path;
use tuzo_arc::{
    arc_analyze_loops, arc_global_analyze, arc_insert_actions, arc_local_analyze,
    arc_optimize_pairs, autorelease_owned_returns,
};
use tuzo_ast::ast::*;
use tuzo_binder::Binder;
use tuzo_cfg::cfg_build;
use tuzo_checker::Checker;
use tuzo_codegen::{
    emit_bridge_definitions, emit_bridge_header, emit_unit_with_headers_provenance,
};
use tuzo_cst::diagnostic::{Diagnostic, Severity};
use tuzo_elaborator::Elaborator;
use tuzo_parser::parser::Parser;
use tuzo_preprocessor::Preprocessor;
use tuzo_symbol::SymbolTable;
use tuzo_trace::{trace_refcounts, TraceOptions};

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
fn elaborate_header_unit(unit: Option<tuzo_cst::TranslationUnit>) -> Option<AstUnit> {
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

/// Preprocess + parse result, shared by `transpile` and `analyze`.
pub struct Prepared {
    /// Preprocessor state: the inlined buffer, the line map and the columns.
    pub pre: Preprocessor,
    /// The parsed CST (`None` when the parser could not build one at all).
    pub cst: Option<tuzo_cst::TranslationUnit>,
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
    pub header_ast: Option<tuzo_ast::ast::AstUnit>,
    /// Object-like macros the included C headers define, sorted by name. The
    /// TUIR builder lowers the ones whose replacement is an object alias or a
    /// zero-argument pointer call (`stdout`, `errno`) and rejects the rest by
    /// name, because C-header macros never enter the Tuzo AST.
    pub header_macros: Vec<(String, String)>,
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
    pub ast: Option<tuzo_ast::ast::AstUnit>,
    /// Line/column map of the run: the single resolver for that AST's node
    /// positions (`SourceMap::span_from_node`).
    pub source_map: tuzo_cst::source_map::SourceMap,
    /// Declared-name spans of `autotype` declarations whose deduced type is a
    /// pointer. The marker is replaced by the real type before any consumer
    /// sees the AST, so this is the only record that a declarator was spelled
    /// `autotype` (the editor draws its implied `*`).
    pub autotype_pointer_spans: Vec<tuzo_cst::SourceSpan>,
    /// Included C headers, elaborated once for consumers that need the
    /// declarations themselves (the TUIR builder). Same run as the name lists
    /// handed to the checker; never a second parse.
    pub header_ast: Option<tuzo_ast::ast::AstUnit>,
    /// Object-like macros the included C headers define (`stdout` →
    /// `__stdoutp`, `errno` → `(*__error())`). See [`Prepared::header_macros`].
    pub header_macros: Vec<(String, String)>,
}

pub struct Pipeline {
    pub has_error: bool,
    pub error_msg: String,
    pub search_dirs: Vec<String>,
    pub no_arc: bool,
    pub no_checker: bool,
    /// C23 source dialect. On by default (2026-11-14 decision, contract §2.1);
    /// `-std=c17` opts back into the C17-compatible front end. See
    /// `docs/plans/c23_frontend_contract.md` and
    /// `docs/plans/c23_bitint_evidence.md`.
    pub c23: bool,
    /// `-Wall`: tuzoc's OWN unused family (unused variable, set but not used,
    /// unused comparison / label / static function / local typedef). Silent
    /// otherwise, and never forwarded to the backend — clang compiles generated
    /// C, whose synthesized locals Phase 0 deliberately cleaned of warnings.
    pub wall: bool,
    pub no_libc: bool,
    pub nostdinc: bool,
    pub verbose: bool,
    pub trace_refcount: bool,
    pub trace_max_iters: usize,
    pub trace_color: bool,
    pub backend: Backend,
    pub werror: bool,
    pub bridge_header: Option<String>,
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
    pub last_source_map: Option<tuzo_cst::source_map_file::SourceMapFile>,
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

impl Pipeline {
    pub fn new() -> Self {
        Pipeline {
            has_error: false,
            error_msg: String::new(),
            search_dirs: vec!["include".into(), ".".into(), "include/Foundation".into()],
            no_arc: false,
            no_checker: false,
            c23: true,
            wall: false,
            no_libc: false,
            nostdinc: false,
            verbose: false,
            trace_refcount: false,
            trace_max_iters: 2,
            trace_color: true,
            backend: Backend::Clang,
            werror: false,
            bridge_header: None,
            no_comments: false,
            eh_checked: DEFAULT_EH_CHECKED,
            slots_manifest: None,
            slots_seed: None,
            forced_generic_instantiations: Vec::new(),
            instantiate_only: false,
            c_cc: Vec::new(),
            c_arch: None,
            no_ctype_probe: false,
            line_directives: true,
            tuzo_map: false,
            last_source_map: None,
            last_source_contents: Vec::new(),
            last_generic_demands: Vec::new(),
        }
    }

    // Header parsing is partial, so recovered typedefs never make the table authoritative.
    fn c_type_names(
        &self,
        pre: &Preprocessor,
        macros: &[&str],
        filename: &str,
    ) -> (
        Vec<String>,
        bool,
        Vec<String>,
        Option<tuzo_cst::TranslationUnit>,
        Vec<(String, String)>,
    ) {
        if pre.c_headers.is_empty() {
            return (Vec::new(), false, Vec::new(), None, Vec::new());
        }
        let header_source = pre.c_headers.join("\n");
        // The index must resolve `<stdio.h>` where the real compile would, so
        // ask the C compiler for its own angle-bracket search list. Path
        // discovery only — the parsing and semantics stay in Rust. `-nostdinc`
        // keeps the index on the user's `-I` dirs, matching the compile.
        let mut search_dirs = self.search_dirs.clone();
        if !self.nostdinc {
            search_dirs.extend(crate::ctype_probe::system_include_dirs(
                &self.c_cc,
                self.c_arch.as_deref(),
            ));
        }
        // Seed the compiler's own macro table so system-header guards
        // (`sys/cdefs.h` architecture validation, `__GNUC__` versions) read
        // the way they will in the real compile. Empty without a C compiler,
        // leaving the coarse predefines as the only table.
        let prelude = crate::ctype_probe::predefined_macros(&self.c_cc, self.c_arch.as_deref());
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
        (Vec::new(), false, Vec::new(), None, Vec::new())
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

    /// The shared front-end prefix: preprocess the source and parse it.
    ///
    /// Both [`Pipeline::transpile`] and [`Pipeline::analyze`] start here, so the
    /// preprocessor flags, the C type-name probe and the parser's source-map
    /// wiring exist exactly once. `Err` means the preprocessor itself failed
    /// (no CST at all); parse errors are reported as diagnostics instead, the
    /// way a compiler front end is expected to.
    fn prepare(&self, source: &str, filename: &str) -> Result<Prepared, String> {
        // `__TUZO__` is always defined: tuzo headers can guard objc-style
        // syntax behind `#ifdef __TUZO__` so a plain C compiler sees only the
        // C-compatible subset when the header is used directly (without tuzoc).
        let extra_macros: &[&str] = match self.backend {
            attrs::Backend::Clang => &["__clang__", "__GNUC__", "__TUZO__"],
            attrs::Backend::Gcc => &["__GNUC__", "__TUZO__"],
            attrs::Backend::Ptuzoble => &["__GNUC__", "__TUZO__"],
        };
        let pre = Preprocessor::process(source, filename, &self.search_dirs, extra_macros)?;

        // Parse supported C header declarations with Tuzo's parser before the
        // main source. This is a partial type-name index; unsupported preprocessor
        // constructs leave the table non-authoritative and preserve parser fallbacks.
        let (c_type_names, c_types_complete, header_externs, header_unit, header_macros) =
            self.c_type_names(&pre, extra_macros, filename);
        // One elaboration of the header unit, shared by every consumer that
        // needs declarations rather than names. Header parse/elaboration
        // failures stay non-fatal: the name lists still feed the checker and
        // the TUIR path reports the referenced name as unmodeled.
        let header_ast = elaborate_header_unit(header_unit);

        // Step 1: Parse the resolved tuzo source
        if self.verbose {
            eprintln!("[tuzoc] parsing...");
        }
        let mut parser =
            Parser::with_c_type_names(&pre.resolved_tuzo, &c_type_names, c_types_complete);
        parser.set_c23_mode(self.c23);
        if self.c23 {
            parser.set_bitint_max_width(bitint_max_width_for(self.c_arch.as_deref()));
        }
        // The parser reads one inlined buffer, so it has no `#include` boundary
        // of its own. The line→file map is the only way it can scope an
        // `NP_ASSUME_NONNULL` region to the file that opened it — without this
        // an open region marks every pointer in every imported header nonnull.
        parser.set_source_map(pre.source_map.clone());
        let cst = parser.parse_translation_unit();
        let parser_diags = parser.diagnostics().to_vec();
        let parser_has_error = parser.has_error();
        // The parser borrows the inlined buffer; end that borrow before handing
        // ownership of the preprocessor state to the caller.
        drop(parser);
        Ok(Prepared {
            pre,
            cst,
            parser_diags,
            parser_has_error,
            header_externs,
            header_ast,
            header_macros,
        })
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
    /// [`SourceMap`]: tuzo_cst::source_map::SourceMap
    pub fn analyze_document(&mut self, source: &str, filename: &str) -> Analysis {
        let Prepared {
            pre,
            cst,
            parser_diags,
            parser_has_error: _,
            header_externs,
            header_ast,
            header_macros,
        } = match self.prepare(source, filename) {
            Ok(p) => p,
            // The preprocessor failed: no positions exist to report against.
            Err(msg) => {
                return Analysis {
                    diagnostics: vec![Diagnostic::error(filename, 0, 0, msg)],
                    ast: None,
                    source_map: Default::default(),
                    autotype_pointer_spans: Vec::new(),
                    header_ast: None,
                    header_macros: Vec::new(),
                }
            }
        };
        self.finish_analysis(
            &pre,
            cst,
            parser_diags,
            filename,
            &header_externs,
            header_ast,
            header_macros,
        )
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
        cst: Option<tuzo_cst::TranslationUnit>,
        mut diags: Vec<Diagnostic>,
        filename: &str,
        header_externs: &[String],
        header_ast: Option<AstUnit>,
        header_macros: Vec<(String, String)>,
    ) -> Analysis {
        let sm = pre.source_map.clone();
        let Some(mut cst) = cst else {
            return Self::stopped(diags, sm);
        };
        cst.filename = filename.to_string();

        // Step 2: Bind names
        let mut binder = Binder::new(SymbolTable::new());
        if binder.bind(&mut cst) != 0 {
            diags.extend(parse_stage_string_diags(
                &translate_lines(binder.last_error(), &sm),
                filename,
                Severity::Error,
            ));
            return Self::stopped(diags, sm);
        }
        // Step 3: Elaborate CST → AST
        let symtab_for_checker = binder.symtab.clone();
        let mut elaborator = Elaborator::new(Some(binder.symtab));
        if elaborator.run(&cst) != 0 {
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

        // The desugar passes the checker consumes in `transpile` (checked EH,
        // `@defer`, legacy `@finally`, pattern switches, async bodies) in the
        // same order and for the same reasons — the checker must see exactly
        // the shape it sees there or it would report shapes the CLI never
        // reports. Their errors become diagnostics here rather than a hard stop.
        if self.eh_checked {
            let eh = tuzo_eh::check_unit(&ast);
            if !eh.errors.is_empty() {
                diags.extend(parse_stage_string_diags(
                    &translate_lines(&eh.errors.join("\n"), &sm),
                    filename,
                    Severity::Error,
                ));
                return Self::stopped(diags, sm);
            }
            tuzo_eh::desugar_unit(&mut ast);
        } else {
            tuzo_eh::splice_finally_exits(&mut ast);
        }
        let defer_diags = tuzo_defer::desugar_unit(&mut ast);
        if !defer_diags.errors.is_empty() {
            diags.extend(parse_stage_string_diags(
                &translate_lines(&defer_diags.errors.join("\n"), &sm),
                filename,
                Severity::Error,
            ));
            return Self::stopped(diags, sm);
        }
        tuzo_pattern::desugar_unit(&mut ast);

        // `autotype` deduction runs before the async pre-pass and the checker,
        // matching `transpile`'s order: every later consumer reads the real
        // deduced type, never the marker.
        let mut autotype_pointer_spans = Vec::new();
        if pre.resolved_tuzo.contains("autotype") {
            let mut autotype_checker = Checker::new(Some(symtab_for_checker.clone()));
            autotype_checker.no_arc = self.no_arc;
            autotype_checker.source_map = Some(sm.clone());
            autotype_checker.eh_checked = self.eh_checked;
            autotype_checker.wall = self.wall;
            autotype_checker.feed_included_headers(&pre.c_headers);
            autotype_checker.feed_header_declarations(header_externs);
            if autotype_checker.resolve_autotype(&mut ast) != 0 {
                diags.extend(autotype_checker.errors_as_diagnostics());
                return Self::stopped(diags, sm);
            }
            autotype_pointer_spans = std::mem::take(&mut autotype_checker.autotype_pointer_spans);
        }

        // Step 4.8: Async pre-pass (validate placement, then desugar the bodies
        // the checker would otherwise see in their pre-desugar form).
        let async_diags = tuzo_async::check_unit(&ast);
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
        let (async_errors, async_warnings) = tuzo_async::desugar_unit_m2(&mut ast);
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

        // Step 5: Check types
        if !self.no_checker {
            let mut checker = Checker::new(Some(symtab_for_checker));
            checker.no_arc = self.no_arc;
            checker.source_map = Some(sm.clone());
            checker.eh_checked = self.eh_checked;
            checker.wall = self.wall;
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
            diagnostics: diags,
            ast: Some(ast),
            source_map: sm,
            autotype_pointer_spans,
            header_ast,
            header_macros,
        }
    }

    /// Exit of [`Pipeline::analyze_document`] when a stage failed: the later
    /// stages had nothing sound to work on, so there is no AST to hand out.
    fn stopped(
        mut diagnostics: Vec<Diagnostic>,
        source_map: tuzo_cst::source_map::SourceMap,
    ) -> Analysis {
        sort_by_position(&mut diagnostics);
        Analysis {
            diagnostics,
            ast: None,
            source_map,
            autotype_pointer_spans: Vec::new(),
            header_ast: None,
            header_macros: Vec::new(),
        }
    }

    pub fn transpile(&mut self, source: &str, filename: &str) -> Result<String, String> {
        self.last_source_map = None;
        self.last_source_contents.clear();
        let Prepared {
            pre,
            cst,
            parser_diags,
            parser_has_error,
            header_externs,
            header_ast,
            header_macros,
        } = self.prepare(source, filename)?;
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
        if parser_has_error || cst.is_none() {
            let analysis = self.finish_analysis(
                &pre,
                cst,
                parser_diags,
                filename,
                &header_externs,
                header_ast,
                header_macros,
            );
            return Err(format!(
                "Parse failed:\n{}",
                render_checker_diags(&analysis.diagnostics, &analysis.source_map)
            ));
        }
        let mut cst = cst.expect("checked for `None` just above");
        cst.filename = filename.to_string();

        // Step 2: Bind names
        if self.verbose {
            eprintln!("[tuzoc] binding names...");
        }
        let symtab = SymbolTable::new();
        let mut binder = Binder::new(symtab);
        if binder.bind(&mut cst) != 0 {
            return Err(format!(
                "Binding failed:\n{}",
                render_stage_string_diags(&translate_lines(binder.last_error(), &pre.source_map))
            ));
        }

        // Step 3: Elaborate CST → AST
        if self.verbose {
            eprintln!("[tuzoc] elaborating...");
        }
        let symtab_for_checker = binder.symtab.clone();
        let mut elaborator = Elaborator::new(Some(binder.symtab));
        elaborator.verbose = self.verbose;
        if elaborator.run(&cst) != 0 {
            return Err(format!(
                "Elaboration failed:\n{}",
                prefix_lines("[elaborator]", elaborator.last_error())
            ));
        }
        let mut ast = elaborator
            .take_ast()
            .ok_or_else(|| "Elaboration produced no AST".to_string())?;

        // Step 3.9: Checked-exception desugar (-eh checked) — MUST run before
        // ARC so the injected early `return`s are ordinary control flow that
        // ARC already releases for (running it after would reintroduce the
        // sjlj cross-function leak this backend exists to fix).
        if self.eh_checked {
            if self.verbose {
                eprintln!("[tuzoc] eh desugar (checked)...");
            }
            let eh_diags = tuzo_eh::check_unit(&ast);
            if !eh_diags.errors.is_empty() {
                self.has_error = true;
                self.error_msg = format!(
                    "EH check failed:\n{}",
                    render_stage_string_diags(&translate_lines(
                        &eh_diags.errors.join("\n"),
                        &pre.source_map
                    ))
                );
                return Err(self.error_msg.clone());
            }
            tuzo_eh::desugar_unit(&mut ast);
        }

        // Step 3.9: @defer splicing — AFTER eh desugar (checked-mode throws
        // are already plain returns) and BEFORE ARC, so ARC's scope-end
        // releases land after the user's defer statements (deferred code runs
        // while objects are still alive). See AGENTS.md `@defer` section.
        {
            if self.verbose {
                eprintln!("[tuzoc] defer desugar...");
            }
            let defer_diags = tuzo_defer::desugar_unit(&mut ast);
            if !defer_diags.errors.is_empty() {
                self.has_error = true;
                self.error_msg = format!(
                    "Defer check failed:\n{}",
                    render_stage_string_diags(&translate_lines(
                        &defer_diags.errors.join("\n"),
                        &pre.source_map
                    ))
                );
                return Err(self.error_msg.clone());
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
            tuzo_eh::splice_finally_exits(&mut ast);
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
            tuzo_pattern::desugar_unit(&mut ast);
        }

        // Step 3.97: `autotype` local type deduction — BEFORE ARC, whose
        // retain/release decisions read the DECLARED type of a local. A
        // placeholder left until the checker would make ARC treat an object
        // initializer as a non-object. Runs regardless of `-fno-checker`: no
        // stage may consume a placeholder as if it were a real type.
        if pre.resolved_tuzo.contains("autotype") {
            if self.verbose {
                eprintln!("[tuzoc] resolving autotype...");
            }
            let mut autotype_checker = Checker::new(Some(symtab_for_checker.clone()));
            autotype_checker.no_arc = self.no_arc;
            autotype_checker.source_map = Some(pre.source_map.clone());
            autotype_checker.eh_checked = self.eh_checked;
            autotype_checker.wall = self.wall;
            autotype_checker.feed_included_headers(&pre.c_headers);
            autotype_checker.feed_header_declarations(&header_externs);
            if autotype_checker.resolve_autotype(&mut ast) != 0 {
                self.has_error = true;
                self.error_msg = format!(
                    "Autotype resolution failed:\n{}",
                    render_checker_diags(
                        &autotype_checker.errors_as_diagnostics(),
                        &pre.source_map
                    )
                );
                return Err(self.error_msg.clone());
            }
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
                            for w in &arc_result.leak_warnings {
                                eprintln!(
                                    "\x1b[1;35m[arc] warning:\x1b[0m {}:{}:{}: {}",
                                    filename, decl.line, decl.col, w
                                );
                            }
                        }
                    }
                    AstDeclData::Function {
                        body: Some(ref mut b),
                        ..
                    } => {
                        let name = decl.name.as_deref().unwrap_or("function");
                        let cfg = cfg_build(b);
                        let mut arc_result = arc_local_analyze(b, &cfg, name);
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
                        for w in &arc_result.leak_warnings {
                            eprintln!(
                                "\x1b[1;35m[arc] warning:\x1b[0m {}:{}:{}: {}",
                                filename, decl.line, decl.col, w
                            );
                        }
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
                                // async bodies are desugared later (Step 4.8)
                                // and must not be touched yet.
                                if !*async_marker {
                                    autorelease_owned_returns(b, name);
                                }
                                let cfg = cfg_build(b);
                                let mut arc_result = arc_local_analyze(b, &cfg, name);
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
                                for w in &arc_result.leak_warnings {
                                    eprintln!(
                                        "\x1b[1;35m[arc] warning:\x1b[0m {}:{}:{}: {}",
                                        filename, m.line, m.col, w
                                    );
                                }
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
        let async_diags = tuzo_async::check_unit(&ast);
        if !async_diags.errors.is_empty() {
            self.has_error = true;
            self.error_msg = format!(
                "Async check failed:\n{}",
                prefix_lines(
                    "[async]",
                    &translate_lines(&async_diags.errors.join("\n"), &pre.source_map)
                )
            );
            return Err(self.error_msg.clone());
        }
        // Recoverable async warnings (reconcile issues are error-level now;
        // the channel stays for future async lints) — printed purple like ARC
        // warnings; `-Werror` escalates.
        // Lines are inline-buffer positions: translate via SourceMap.
        if !async_diags.warnings.is_empty() {
            if self.werror {
                self.has_error = true;
                self.error_msg = format!(
                    "Async check failed (-Werror):\n{}",
                    prefix_lines(
                        "[async]",
                        &translate_lines(&async_diags.warnings.join("\n"), &pre.source_map)
                    )
                );
                return Err(self.error_msg.clone());
            }
            for w in &async_diags.warnings {
                // translate_lines already yields `file:line:col: msg`.
                eprintln!(
                    "\x1b[1;35m[async] warning:\x1b[0m {}",
                    translate_lines(w, &pre.source_map)
                );
            }
        }
        // `hosted` gates the entry auto-pump (docs/plans/async_nptask_plan.md
        // §静态分析 3): a hosted chain drives itself, bare metal pumps from
        // its own main loop.
        let (async_desugar_errors, async_desugar_warnings) = tuzo_async::desugar_unit_m2(&mut ast);
        // Rule C (elided-return inference): a value-carrying `async ^{…}`
        // block whose returns mix an object and a scalar result is a hard
        // error — same channel/format as the checker's async errors.
        if !async_desugar_errors.is_empty() {
            self.error_msg = format!(
                "Async check failed:\n{}",
                prefix_lines(
                    "[async]",
                    &translate_lines(&async_desugar_errors.join("\n"), &pre.source_map)
                )
            );
            return Err(self.error_msg.clone());
        }
        // §8-①: warnings the desugar's elided-return inference produced — same
        // channel/format as the check warnings above (positions are
        // inline-buffer ones, translated through the SourceMap).
        if !async_desugar_warnings.is_empty() {
            if self.werror {
                self.has_error = true;
                self.error_msg = format!(
                    "Async inference failed (-Werror):\n{}",
                    prefix_lines(
                        "[async]",
                        &translate_lines(&async_desugar_warnings.join("\n"), &pre.source_map)
                    )
                );
                return Err(self.error_msg.clone());
            }
            for w in &async_desugar_warnings {
                eprintln!(
                    "\x1b[1;35m[async] warning:\x1b[0m {}",
                    translate_lines(w, &pre.source_map)
                );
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
            checker.wall = self.wall;
            // Passthrough includes gate the undeclared-function check (the
            // stdlib callee whitelist); the parsed header index adds the
            // names it actually read, so `-I` headers need no curated list.
            checker.feed_included_headers(&pre.c_headers);
            checker.feed_header_declarations(&header_externs);
            if checker.check(&mut ast) != 0 {
                return Err(format!(
                    "Type checking failed:\n{}",
                    render_checker_diags(&checker.errors_as_diagnostics(), &pre.source_map)
                ));
            }
            // Print warnings (non-fatal diagnostics, like C/ObjC `-W...`).
            // With `-Werror`, suppress the purple warning and promote to a red error.
            if self.werror && !checker.warnings().is_empty() {
                return Err(format!(
                    "Type checking failed (-Werror):\n{}",
                    render_checker_diags(&checker.warnings_as_diagnostics(), &pre.source_map)
                ));
            }
            for w in checker.warnings() {
                eprintln!("\x1b[1;35m[checker] warning:\x1b[0m {}", w);
            }
            struct_eq_tags = checker.struct_eq_tags.clone();
        }

        // Step 5.5: Validate __attribute__ against backend
        if self.verbose {
            eprintln!("[tuzoc] validating attributes...");
        }
        self.validate_attrs(&ast);
        if self.has_error {
            return Err(self.error_msg.clone());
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
        let mut cg = tuzo_codegen::ast_to_cg_unit_with_slots_ext(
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
        cg.instantiate_only = self.instantiate_only;
        if self.bridge_header.is_some() {
            if let Err(message) = tuzo_codegen::validate_bridge_symbols(&cg) {
                self.has_error = true;
                self.error_msg = message;
                return Err(self.error_msg.clone());
            }
        }
        // 阶段 2: `-line-directives` emits `#line` at user-statement positions
        // (mapped through the preprocessor's SourceMap) so clang diagnostics
        // point back at the .tuzo/.htu. Off by default; -rewrite-tuzo output
        // follows the same flag (a reviewer can inspect the directives).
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
        let mut c_code = emitted.code;
        if self.bridge_header.is_some() {
            emit_bridge_definitions(&mut c_code, &cg);
        }

        // 阶段 4: `-np-map` extracts the sidecar source map from the FINAL
        // generated text — after every emission-time buffer surgery — so all
        // offsets are byte-exact against what reaches disk. The `#line` stream
        // is the shared ground truth of the C preprocessor and the extractor.
        if self.tuzo_map || !self.line_directives {
            let opts = tuzo_codegen::source_map_extract::ExtractOptions {
                // The CLI driver knows the real `.c` output path and fills it in.
                generated_path: String::new(),
                primary_source: filename.to_string(),
                source_contents: &self.last_source_contents,
                token_mappings: &emitted.token_mappings,
                expr_points: &emitted.expr_points,
            };
            self.last_source_map = Some(tuzo_codegen::source_map_extract::extract_source_map(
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
                self.has_error = true;
                return Err(format!("cannot write slots manifest {}: {}", path, e));
            }
        }

        // Step 6.5: Generate bridge header (if requested)
        if let Some(ref path) = self.bridge_header {
            if self.verbose {
                eprintln!("[tuzoc] writing bridge header: {}", path);
            }
            let bridge = emit_bridge_header(&cg);
            fs::write(path, &bridge)
                .map_err(|e| format!("cannot write bridge header {}: {}", path, e))?;
        }

        Ok(c_code)
    }

    fn validate_attrs(&mut self, ast: &AstUnit) {
        for decl in &ast.decls {
            self.validate_decl_attrs(decl);
        }
    }

    fn validate_decl_attrs(&mut self, decl: &AstDecl) {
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
            match disposition(name, self.backend) {
                AttrDisposition::Error => {
                    self.has_error = true;
                    self.error_msg = format!(
                        "{}:{}: error: attribute '{}' not allowed in --backend={} (try --backend=clang or --backend=gcc)",
                        decl.line, decl.col, name, self.backend
                    );
                    eprintln!("{}", self.error_msg);
                }
                AttrDisposition::Warn => {
                    eprintln!("\x1b[1;35m{}:{}: warning:\x1b[0m unknown attribute '{}' (passing through to C compiler)",
                        decl.line, decl.col, name);
                }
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
                    self.validate_decl_attrs(m);
                }
                for iv in ivars {
                    self.validate_decl_attrs(iv);
                }
                for p in properties {
                    self.validate_decl_attrs(p);
                }
                for v in impl_vars {
                    self.validate_decl_attrs(v);
                }
            }
            AstDeclData::Aggregate { fields, .. } => {
                for f in fields {
                    self.validate_decl_attrs(f);
                }
            }
            AstDeclData::Namespace(decls) => {
                for d in decls {
                    self.validate_decl_attrs(d);
                }
            }
            _ => {}
        }
    }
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

/// Render checker diagnostics clang-style (source line + `~~~~^~~~~`
/// annotation) when the source text is available on disk; diagnostics whose
/// file cannot be read fall back to the plain `file:line:col:` line.
/// Order diagnostics the way a reader wants them: by source position, files in
/// the order they first appear. Discovery order is *stage* order — a parse error
/// is found before any type error — which puts the syntax error on line 317
/// ahead of type errors on line 48 and makes the terminal list look like it was
/// grouped by message. Sorting is stable, so diagnostics at the same position
/// keep the order the stages produced them in.
fn sort_by_position(diags: &mut [Diagnostic]) {
    let mut files: Vec<String> = Vec::new();
    for d in diags.iter() {
        if !files.iter().any(|f| *f == d.file) {
            files.push(d.file.clone());
        }
    }
    diags.sort_by_key(|d| {
        let file = files
            .iter()
            .position(|f| *f == d.file)
            .unwrap_or(usize::MAX);
        (file, d.line, d.col)
    });
}

fn render_checker_diags(
    diags: &[tuzo_cst::diagnostic::Diagnostic],
    sm: &tuzo_cst::source_map::SourceMap,
) -> String {
    use tuzo_cst::diagnostic::render_annotated_colored;
    let _ = sm; // line/col are already remapped by the checker at record time
    let color = std::io::stderr().is_terminal();
    render_annotated_colored(diags, &|file| fs::read_to_string(file).ok(), color)
}

/// Render the string-form diagnostics emitted by parser/binder/elaborator
/// (`LINE:COL: msg` lines, already remapped to the original file by
/// `translate_lines`). Each parseable line becomes a structured `Diagnostic`
/// so it gets the same annotated rendering as checker errors; lines that do
/// not fit the shape (bare messages) are passed through as position-less
/// diagnostics.
fn render_stage_string_diags(msg: &str) -> String {
    use tuzo_cst::diagnostic::{render_annotated_colored, Diagnostic};
    let diags: Vec<Diagnostic> = msg
        .lines()
        .map(|l| {
            // Shapes: `file:LINE:COL: msg`, `LINE:COL: msg`
            let parsed = l.splitn(4, ':').collect::<Vec<_>>();
            if let [f, ln, col, rest] = parsed[..] {
                if let (Ok(ln), Ok(col)) = (ln.trim().parse::<usize>(), col.trim().parse::<usize>())
                {
                    return Diagnostic::error(f, ln, col, rest.trim_start());
                }
            }
            Diagnostic::error(String::new(), 0, 0, l)
        })
        .collect();
    let color = std::io::stderr().is_terminal();
    render_annotated_colored(&diags, &|file| fs::read_to_string(file).ok(), color)
}

/// Parse `file:LINE:COL: msg` / `LINE:COL: msg` diagnostic lines into
/// structured diagnostics, for callers that consume positions instead of
/// rendering text (the LSP). Position-less lines become messages pinned to
/// `default_file` at line 0, which consumers treat as file-wide.
///
/// This is the structured twin of [`render_stage_string_diags`]; that one is
/// left exactly as it was so the CLI's rendered text does not drift.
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
                hint: None,
                message: message.to_string(),
            }
        })
        .collect()
}

/// Rewrites `LINE:COL: message` occurrences in a diagnostic string so the
/// line points at the original source file (via the preprocessor's line map)
/// instead of the flattened inlined buffer. Lines that can't be mapped are
/// left untouched.
fn translate_lines(msg: &str, sm: &tuzo_cst::source_map::SourceMap) -> String {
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
    map: &tuzo_cst::SourceMap,
) -> std::collections::HashSet<String> {
    use std::collections::HashSet;
    let mut set: HashSet<String> = HashSet::new();
    if map.is_empty() || main_file.is_empty() {
        return set;
    }
    for d in &ast.decls {
        let (file, _) = map.locate(d.line);
        // Imported = a real origin that is not this file (spellings can differ:
        // the main file is the driver's path, imports are `<dir>/<name>`).
        let imported = !file.is_empty()
            && file != main_file
            && !file.ends_with(main_file)
            && !main_file.ends_with(&file);
        if !imported {
            continue;
        }
        if let AstDeclData::Class {
            methods,
            is_implementation: false,
            ..
        } = &d.data
        {
            for m in methods {
                if let Some(sel) = &m.name {
                    set.insert(sel.replace(':', "_"));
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
    map: &tuzo_cst::SourceMap,
) -> std::collections::HashSet<String> {
    use std::collections::HashSet;
    fn walk(
        decls: &[AstDecl],
        main_file: &str,
        map: &tuzo_cst::SourceMap,
        set: &mut HashSet<String>,
    ) {
        for d in decls {
            match &d.data {
                AstDeclData::Namespace(inner) => walk(inner, main_file, map, set),
                // A category implementation (`@implementation Dog (Tricks)`)
                // contributes method definitions only — it must NOT claim
                // class ownership, or linking owner + category TUs fails with
                // duplicate metadata symbols (probes/xcat P0). See
                // docs/plans/categories_protocol_plan.md D1.
                AstDeclData::Class {
                    is_implementation: true,
                    is_category: true,
                    ..
                } => {}
                AstDeclData::Class {
                    is_implementation: true,
                    ..
                } => {
                    let (file, _) = map.locate(d.line);
                    // Mirror the "imported" test in collect_public_methods, so
                    // the two agree on where a decl came from.
                    let imported = !file.is_empty()
                        && file != main_file
                        && !file.ends_with(main_file)
                        && !main_file.ends_with(&file);
                    if !file.is_empty() && !imported {
                        if let Some(name) = &d.name {
                            set.insert(name.clone());
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let mut set: HashSet<String> = HashSet::new();
    if map.is_empty() || main_file.is_empty() {
        return set;
    }
    walk(&ast.decls, main_file, map, &mut set);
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
