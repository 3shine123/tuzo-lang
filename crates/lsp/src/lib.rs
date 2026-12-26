//! Minimal Language Server for Tuzo — plan 阶段 6 of
//! `docs/plans/source_locations_debug_lsp_plan.md`.
//!
//! Scope of this skeleton, deliberately small and honest:
//!
//! - `initialize` / `initialized` / `shutdown` / `exit` lifecycle, plus
//!   `textDocument/didOpen|didChange|didClose` with **incremental** document
//!   sync. `didOpen` is answered by `textDocument/publishDiagnostics` right
//!   away; `didChange` only marks the buffer dirty — the re-analysis runs when
//!   the buffer has been quiet for the quiet period (150 ms by default) and the
//!   next message gives the server the opportunity to run it. High-frequency
//!   edits are therefore coalesced into one front-end run; the publish always
//!   carries the state the buffer settled on, never an intermediate one.
//! - Diagnostics come from the compiler's own front end
//!   ([`tuzoc::pipeline::Pipeline::analyze`]), so they are the same
//!   parser/binder/elaborator/checker/async findings the CLI reports — never a
//!   second, drifting linter.
//! - Positions cross the boundary exactly once, through the shared span model
//!   ([`Diagnostic::to_source_span`] → [`SourceSpan::to_lsp_range`]): the one
//!   place byte columns become LSP UTF-16 code units (plan §32). Nothing here
//!   re-derives a position in its own unit system.
//!
//! The server also derives completion, hover, definition, signature help, and
//! inlay hints from the same analyzed document and shared symbol index. ARC-only
//! diagnostics remain outside this front-end analysis entry point.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cst::diagnostic::{Diagnostic, Severity};
use cst::source_map::{LspPosition, LspRange, SourceFile, SourceMap};
use serde_json::{Value, json};
use tuzoc::pipeline::{Pipeline, SourceDialect};

use crate::index::{InlayHintOptions, ParameterNameHints, Resolved, typed_name_at, typed_name_range};

pub mod cheader;
pub mod config;
pub mod index;
pub use index::{Location, Symbol, SymbolIndex, access_receiver_at, symbol_at};

// ---------------------------------------------------------------------------
// LSP wire framing (Content-Length delimited JSON-RPC over a byte stream)
// ---------------------------------------------------------------------------

/// Read one `Content-Length`-framed message body. `Ok(None)` at EOF or when a
/// header block carries no length; other header fields are ignored (only
/// `Content-Length` is mandatory in LSP).
pub fn read_message<R: BufRead>(reader: &mut R) -> std::io::Result<Option<String>> {
    let mut len: Option<usize> = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let header = line.trim_end_matches(['\r', '\n']);
        if header.is_empty() {
            break; // blank line: headers end
        }
        if let Some((name, value)) = header.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                len = value.trim().parse().ok();
            }
        }
    }
    let Some(len) = len else { return Ok(None) };
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body)?;
    Ok(Some(String::from_utf8_lossy(&body).into_owned()))
}

/// Write one message with its framing. UTF-8 byte length, as LSP requires.
pub fn write_message<W: Write>(writer: &mut W, message: &Value) -> std::io::Result<()> {
    let body = serde_json::to_string(message).unwrap_or_else(|_| "null".to_string());
    write!(writer, "Content-Length: {}\r\n\r\n{}", body.len(), body)?;
    writer.flush()
}

// ---------------------------------------------------------------------------
// Document URIs
// ---------------------------------------------------------------------------

/// `file:///abs/path` → `/abs/path`. Percent escapes are decoded (paths with
/// spaces are the normal case on this platform); non-`file` URIs are rejected.
pub fn uri_to_path(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("file://")?;
    if !rest.starts_with('/') {
        return None; // `file://host/share` is not a local path
    }
    Some(percent_decode(rest))
}

/// `/abs/path` → `file:///abs/path`, percent-encoding everything that is not
/// an unreserved URI character or a path separator.
pub fn path_to_uri(path: &str) -> String {
    let mut uri = String::from("file://");
    for b in path.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                uri.push(b as char)
            }
            _ => uri.push_str(&format!("%{b:02X}")),
        }
    }
    uri
}

#[derive(Debug, Clone)]
struct ModuleImportLink {
    name: String,
    range: LspRange,
    directive: Option<LspRange>,
    path: String,
    declaration: LspRange,
    headers: Vec<PathBuf>,
    sources: Vec<PathBuf>,
}

impl ModuleImportLink {
    fn contains(&self, position: LspPosition) -> bool {
        (self.range.start..self.range.end).contains(&position)
            || self.directive.is_some_and(|range| (range.start..range.end).contains(&position))
    }
}

fn module_import_hover(server: &Server, uri: &str, position: LspPosition) -> Option<String> {
    let link = server.module_import_at(uri, position)?;
    let filename = Path::new(&link.path).file_name()?.to_string_lossy();
    let mut markdown = format!(
        "**module** `{}`\n\n**public interface** declared in [`{filename}`]({}).",
        link.name,
        server.uri_for(&link.path),
    );
    for (label, paths) in [("Public headers", &link.headers), ("Sources", &link.sources)] {
        if !paths.is_empty() {
            let list = paths.iter().map(|path| format!("`{}`", path.display())).collect::<Vec<_>>();
            markdown.push_str(&format!("\n\n**{label}:** {}", list.join(", ")));
        }
    }
    Some(markdown)
}

/// `file:` URI for a path the compiler reported as the home of a declaration.
///
/// Import paths come back relative when a search directory was relative, and a
/// relative URI would make the editor open the wrong file (or nothing), so such
/// a path is first resolved against the server's working directory — the same
/// directory the preprocessor resolved it from.
fn file_uri(path: &str) -> String {
    let path = Path::new(path);
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let absolute = absolute.canonicalize().unwrap_or(absolute);
    path_to_uri(&absolute.to_string_lossy())
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push(hi << 4 | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Do two paths name the same file? Exact and `Path`-normalized comparison
/// first (cheap, and covers `./x` vs `x`), then canonicalization so an editor's
/// path and the compiler's registered path still line up when one is relative.
pub(crate) fn same_file(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b || Path::new(a) == Path::new(b) {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

fn collect_tuzo_sources(directory: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(directory) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if !entry.file_name().to_string_lossy().starts_with('.')
                && entry.file_name() != "target"
            {
                collect_tuzo_sources(&path, files);
            }
        } else if path.extension().is_some_and(|extension| extension == "tuzo") {
            files.push(path);
        }
    }
}

// ---------------------------------------------------------------------------
// Diagnostics
// ---------------------------------------------------------------------------

/// What an analysis runs with.
///
/// The switches mirror the CLI's own flags, because the editor must report what
/// the user's build actually accepts: a project compiled with `-fno-tuzo-arc`
/// (MRC) must not be told that `[_x release]` is an ARC error. Only switches
/// that change *diagnostics* are here — codegen and linking are not the editor's
/// business.
#[derive(Debug, Clone)]
pub struct AnalysisOptions {
    /// `#import` search path (`--include`).
    pub search_dirs: Vec<String>,
    /// `-fno-tuzo-arc`: analyze in MRC mode.
    pub no_arc: bool,
    /// `-fno-checker`: parse, bind and elaborate, but skip the type checker.
    pub no_checker: bool,
    /// `-fno-inlay-hints`: the inlayHint handler answers with an empty set.
    pub no_inlay_hints: bool,
    pub inlay_hints: InlayHintOptions,
    /// `-eh checked` (the default) vs `-eh legacy`/`-eh sjlj`.
    pub eh_checked: bool,
    /// C23 dialect (`_BitInt`, view attributes) — on by default, matching
    /// tuzoc; `-std=c17` opts back into the C17-compatible front end.
    pub c23: bool,
    pub source_dialect: SourceDialect,
    pub pure_c: Option<bool>,
    pub freestanding: bool,
    pub tuir_backend: Option<String>,
}

impl Default for AnalysisOptions {
    /// The CLI's defaults, with its default search path.
    fn default() -> Self {
        AnalysisOptions {
            search_dirs: Pipeline::new().search_dirs,
            no_arc: false,
            no_checker: false,
            no_inlay_hints: false,
            inlay_hints: InlayHintOptions::default(),
            eh_checked: tuzoc::pipeline::DEFAULT_EH_CHECKED,
            c23: true,
            source_dialect: SourceDialect::C23,
            pure_c: None,
            freestanding: false,
            tuir_backend: None,
        }
    }
}

/// Apply the diagnostic-relevant flags of a command line to `options`.
///
/// The server's own arguments and a project's `compile_commands.json` both go
/// through this, so a flag means one thing everywhere. `args[0]` is skipped as
/// the compiler, `source` (when given) is the file being compiled — not a flag
/// — and `base` resolves relative `-I` directories (a database entry's paths are
/// relative to its own `directory`; a command line's to the working directory,
/// which is why the server passes `None`).
///
/// Understood: `-I DIR` / `-IDIR` / `--include DIR`, `-eh <checked|legacy|sjlj>`,
/// `-std=<c17|c23>` (joined, clang-style), `-fno-tuzo-arc`, `-fno-checker`,
/// `-fno-inlay-hints`.
/// Everything else is ignored — including the value of `-o`, so an output path
/// can never be mistaken for a directory.
pub fn apply_flags(
    args: &[String],
    base: Option<&std::path::Path>,
    source: Option<&str>,
    options: &mut AnalysisOptions,
) {
    let value = |index: usize| args.get(index + 1).map(String::as_str);
    let resolve = |dir: &str| match base {
        Some(base) => base.join(dir).to_string_lossy().to_string(),
        None => dir.to_string(),
    };

    let mut index = 1; // args[0] is the compiler
    while index < args.len() {
        let arg = args[index].as_str();
        if source.is_some_and(|source| names_the_same_file(arg, source)) {
            index += 1;
            continue;
        }
        let flag = arg.trim_start_matches('-');
        let (name, inline) = flag
            .split_once('=')
            .map_or((flag, None), |(name, value)| (name, Some(value)));
        match name {
            "I" | "include" if inline.is_none() => {
                if let Some(dir) = value(index) {
                    options.search_dirs.push(resolve(dir));
                    index += 2;
                    continue;
                }
            }
            "eh" => {
                if let Some(backend) = value(index) {
                    options.eh_checked = backend == "checked";
                    index += 2;
                    continue;
                }
            }
            "pipeline" | "tuir-backend" | "x" if arg.starts_with('-') => {
                if let Some(setting) = inline.or_else(|| value(index)) {
                    match (name, setting) {
                        ("pipeline", "legacy") => options.tuir_backend = Some("legacy".into()),
                        ("pipeline", "tuir") if options.tuir_backend.as_deref() != Some("c") => {
                            options.tuir_backend = Some("llvm".into());
                        }
                        ("tuir-backend", "c" | "llvm") => {
                            options.tuir_backend = Some(setting.into())
                        }
                        ("x", "c" | "tuzo") => options.pure_c = Some(setting == "c"),
                        _ => {}
                    }
                    index += if inline.is_some() { 1 } else { 2 };
                    continue;
                }
            }
            "emit-c" => options.tuir_backend = Some("c".into()),
            "rewrite-tuzo" => options.tuir_backend = Some("legacy".into()),
            "ffreestanding" => options.freestanding = true,
            "o" => {
                // An output path takes a value; skip it so it is not read as
                // anything else.
                index += 2;
                continue;
            }
            "fno-tuzo-arc" | "no-arc" => options.no_arc = true,
            "fno-checker" | "no-checker" => options.no_checker = true,
            "fno-inlay-hints" | "no-inlay-hints" => options.no_inlay_hints = true,
            _ => {
                if let Some(dir) = arg.strip_prefix("-I") {
                    // A flags file holds one argument per line, so `-I include`
                    // arrives joined; the space is never intentional.
                    let dir = dir.trim();
                    if !dir.is_empty() {
                        options.search_dirs.push(resolve(dir));
                    }
                } else if let Some(dialect) = arg
                    .strip_prefix("-std=")
                    .or_else(|| arg.strip_prefix("--std="))
                {
                    // Joined form, the usual spelling in a flags file. An
                    // unknown value changes nothing — tuzoc itself diagnoses
                    // it, and the editor must not silently pick a dialect.
                    if let Some(dialect) = SourceDialect::from_flag(dialect) {
                        options.source_dialect = dialect;
                        options.c23 = dialect == SourceDialect::C23;
                    }
                }
                // Any other flag, and any bare word (a file name), is not
                // something this server acts on.
            }
        }
        index += 1;
    }
}

/// Whether an argument names the file being compiled. Databases spell it
/// relative to the entry's directory while we hold the absolute path, so the
/// file name is compared as well — a command line names exactly one source file.
fn names_the_same_file(argument: &str, source: &str) -> bool {
    let (argument, source) = (std::path::Path::new(argument), std::path::Path::new(source));
    argument == source
        || argument
            .file_name()
            .is_some_and(|name| Some(name) == source.file_name())
}

/// Diagnostics for `path` with `text` as its content, in LSP wire shape.
///
/// `text_of` supplies the content of any *other* file a diagnostic points into
/// (an imported header the editor has open, possibly unsaved); files it does
/// not know are read from disk, mirroring the CLI renderer.
pub fn diagnostics_for(
    path: &str,
    text: &str,
    search_dirs: &[String],
    text_of: &dyn Fn(&str) -> Option<String>,
) -> Vec<Value> {
    let options = AnalysisOptions {
        search_dirs: search_dirs.to_vec(),
        ..Default::default()
    };
    analyze_for_editor(path, text, &options, text_of).diagnostics
}

/// One analysis run of an open document: what to publish, and what to answer
/// the requests that ask about the code from.
pub struct AnalyzedDocument {
    /// Diagnostics in LSP wire shape (for `textDocument/publishDiagnostics`).
    pub diagnostics: Vec<Value>,
    /// Symbol index for `textDocument/documentSymbol` and
    /// `textDocument/definition`. Empty when the front end produced no AST.
    pub index: SymbolIndex,
    /// Files the preprocessor ACTUALLY read for this run, the analyzed
    /// document itself excluded. The server uses this to re-analyze open
    /// documents that import a file which just changed: without it, editing a
    /// shared header leaves every dependent's diagnostics frozen on the old
    /// header text.
    pub deps: Vec<String>,
}

/// File content for positions: an open buffer first (the editor's version, even
/// unsaved), then the file on disk. A file neither source knows cannot be
/// projected, and callers skip rather than guess.
fn text_or_disk(text_of: &dyn Fn(&str) -> Option<String>, path: &str) -> Option<String> {
    text_of(path).or_else(|| std::fs::read_to_string(path).ok())
}

/// Analyze one document for the editor: run the compiler front end once, and
/// derive both the diagnostics and the symbol index from that single run.
pub fn analyze_for_editor(
    path: &str,
    text: &str,
    options: &AnalysisOptions,
    text_of: &dyn Fn(&str) -> Option<String>,
) -> AnalyzedDocument {
    if Path::new(path).extension().and_then(|ext| ext.to_str()) == Some("tuzomodmap") {
        let diagnostics = cst::parse_module_map(path, text)
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|diagnostic| {
                let span = cst::source_map::SourceSpan {
                    file: cst::source_map::SourceId::default(),
                    start_line: diagnostic.line as u32,
                    start_col: diagnostic.col as u32,
                    end_line: diagnostic.line as u32,
                    end_col: diagnostic.end_col.unwrap_or(diagnostic.col) as u32,
                    start_byte: None,
                    end_byte: None,
                    origin: cst::source_map::SpanOrigin::Source,
                };
                let range = span.to_lsp_range(text);
                json!({
                    "range": range_json(range),
                    "severity": severity_code(diagnostic.severity),
                    "source": "tuzo",
                    "message": sentence_case(&diagnostic.message),
                })
            })
            .collect();
        return AnalyzedDocument {
            diagnostics,
            index: SymbolIndex::default(),
            deps: Vec::new(),
        };
    }

    let mut pipeline = Pipeline::new();
    pipeline.search_dirs = search_dirs_for(path, &options.search_dirs);
    let backend = match options.tuir_backend.as_deref() {
        Some("legacy") => None,
        Some(backend) => Some(backend),
        None => Some("llvm"),
    };
    pipeline.pure_c = options.pure_c.unwrap_or(false);
    pipeline.no_arc = options.no_arc || pipeline.pure_c;
    pipeline.no_checker = options.no_checker;
    pipeline.no_libc = options.freestanding;
    pipeline.eh_checked = options.eh_checked && backend != Some("c");
    pipeline.ordered_c_macros = backend.is_some();
    pipeline.llvm_constexpr_enums = backend == Some("llvm");
    pipeline.llvm_auto_for_in = backend == Some("llvm");
    pipeline.llvm_pointer_equality = backend == Some("llvm");
    pipeline.llvm_strong_ivar_arc = backend == Some("llvm");
    if pipeline.ordered_c_macros {
        pipeline.c_cc = vec!["clang".into()];
    }
    pipeline.c23 = options.c23;
    pipeline.source_dialect = options.source_dialect;
    // The editor shows the `-Wall` family the way clangd does — an unused
    // variable has to be visible while you type, so there is no flag to pass.
    // This is the editor's own choice, not a compiler default: `tuzoc` on the
    // command line stays silent without `-Wall`.
    pipeline.wall = true;
    let analysis = pipeline.analyze_document_with_module_sources(text, path, text_of);
    let mut backend_diagnostics = Vec::new();
    if let Some(ast) = &analysis.ast {
        let map = &analysis.source_map;
        backend_diagnostics = tuzoc::pipeline::syntax_backend_diagnostics(ast, map, backend);
        if let Some(backend) = backend.filter(|_| options.tuir_backend.is_some()) {
            if !analysis
                .diagnostics
                .iter()
                .chain(&backend_diagnostics)
                .any(|diagnostic| diagnostic.severity == Severity::Error)
            {
                let object_options = tuir_builder::ObjectOptions {
                    checked_eh: pipeline.eh_checked,
                    uses_checked_eh_runtime: pipeline.eh_checked
                        && tuzoc::pipeline::uses_checked_runtime(ast),
                    local_arc: !options.no_arc && backend == "llvm",
                    emit_c: backend == "c",
                    freestanding: options.freestanding,
                    data_model: None,
                    slots: None,
                    public_methods: tuzoc::pipeline::collect_public_methods(ast, path, map),
                    owned_classes: tuzoc::pipeline::collect_owned_classes(ast, path, map),
                };
                if let Err(errors) = tuir_builder::build_module_with_header_map(
                    ast,
                    map,
                    analysis.header_source_map.as_ref(),
                    &object_options,
                    analysis.header_ast.as_ref(),
                    &analysis.header_macros,
                    options.c23,
                ) {
                    backend_diagnostics.extend(errors.into_iter().map(|error| {
                        Diagnostic::error(&error.file, error.line, error.column, error.message)
                    }));
                }
            }
        }
    }

    // Positions of imported files resolve from the open buffers or from disk —
    // a header the editor never opened still has to project its own columns.
    // The document being analyzed always resolves to its own text, buffer or
    // not: it is the buffer we were handed, and it may be unsaved.
    let resolve = |other: &str| {
        if same_file(other, path) {
            Some(text.to_string())
        } else {
            text_or_disk(text_of, other)
        }
    };

    let mut diagnostics: Vec<Value> = analysis
        .diagnostics
        .iter()
        .chain(backend_diagnostics.iter())
        .map(|d| diagnostic_to_json(d, path, text, &analysis.source_map, &resolve))
        .collect();
    // The index is built from the same AST the diagnostics came from, so a
    // request never re-runs the front end; a document whose front end failed
    // simply has no symbols to offer.
    let mut index = match &analysis.ast {
        Some(ast) => SymbolIndex::build_with_for_in(
            ast,
            &analysis.source_map,
            &resolve,
            path,
            &analysis.inlay_suppression.for_in_bindings,
        ),
        None => SymbolIndex::default(),
    };
    index.module_search_root = analysis.module_search_root;
    let module_map = analysis.module_navigation.map.as_ref();
    if let Some(map) = module_map {
        let project = |span: cst::SourceSpan| {
            same_file(analysis.source_map.registry().path_of(span.file), path)
                .then(|| analysis.source_map.to_lsp_range(&span, text))
                .filter(|range| range.start < range.end)
        };
        let map_path = map.filename.to_string_lossy();
        index.module_imports = analysis.module_navigation.imports.iter().filter_map(|import| {
            let module = &map.modules[import.module_index];
            Some(ModuleImportLink {
                name: module.full_name.clone(),
                range: project(import.name_span)?,
                directive: import.directive_span.and_then(project),
                path: map_path.to_string(),
                declaration: module.name_span.to_lsp_range(&map.text),
                headers: module.files.iter()
                    .filter(|file| matches!(file.kind, cst::HeaderKind::Public | cst::HeaderKind::Umbrella))
                    .map(|file| file.path.clone()).collect(),
                sources: module.sources.iter().map(|file| file.path.clone()).collect(),
            })
        }).collect();
    }
    index.attach_block_end_hints(analysis.block_ends, &analysis.source_map, text, path);
    index.attach_inlay_suppression(
        &analysis.inlay_suppression.for_headers,
        &analysis.inlay_suppression.subscripts,
        &analysis.inlay_suppression.for_in_tokens,
        &analysis.inlay_suppression.for_in_completion,
        &analysis.source_map,
        text,
        path,
    );
    index.attach_autotype_hints(&analysis.autotype_declarations, &analysis.source_map, text, path);
    // Deprecation is presentation, not a front-end stage: the AST already
    // settled which declarations carry `[[deprecated]]`, and the editor draws
    // LSP's `Deprecated` tag (2) as a strikethrough — clangd's rendering of a
    // deprecated entity. Occurrences come from the index's position-confirmed
    // scan, never from a second parse. The severity is Hint on purpose: the
    // editor gives a deprecated hint the line-through alone, while a warning
    // would add a squiggly underline — a deprecation is a marker, not a
    // problem to fix.
    for (name, range) in index.deprecated_occurrences(text) {
        let short = name.rsplit("::").next().unwrap_or(&name);
        let message = match index.deprecated_message(&name) {
            Some(spelled) => format!("'{short}' is deprecated: {spelled}"),
            None => format!("'{short}' is deprecated"),
        };
        diagnostics.push(json!({
            "range": range_json(range),
            "severity": 4,
            "source": "tuzo",
            "message": message,
            "tags": [2],
        }));
    }
    // The dialect decides whether C23 spellings are keywords or identifiers in
    // the semantic-token scan, so it travels with the index the scan answers
    // from (the build itself does not depend on it).
    index.c23 = options.c23;
    // The registry holds every file the preprocessor opened, with the path
    // spelling resolution used (`#import <Foundation/Foundation.htu>` and a
    // relative sibling import both land here). Excluding the document itself
    // keeps the dependent set to the files whose edits invalidate this run.
    let deps = analysis
        .source_map
        .registry()
        .files
        .iter()
        .map(|file| file.path.clone())
        .chain(module_map.map(|map| map.filename.to_string_lossy().into_owned()))
        .filter(|dep| !same_file(dep, path))
        .collect();
    AnalyzedDocument {
        diagnostics,
        index,
        deps,
    }
}

/// Search path for `#import`: the document's own directory first — a sibling
/// import is the natural spelling — then the configured dirs.
fn merge_inlay_request_options(mut base: InlayHintOptions, value: &Value) -> InlayHintOptions {
    let Some(object) = value.as_object() else { return base };
    base.enabled &= object.get("enabled").and_then(Value::as_bool) != Some(false);
    if let Some(mode) = object
        .get("parameterNames")
        .and_then(Value::as_str)
        .and_then(ParameterNameHints::from_setting)
    {
        base.parameter_names = mode;
    }
    for (key, target) in [
        ("inferredTypes", &mut base.inferred_types),
        ("variableTypes", &mut base.variable_types),
        ("memberTypes", &mut base.member_types),
        ("postfixTypes", &mut base.postfix_types),
        ("designators", &mut base.designators),
        ("blockEnd", &mut base.block_end),
    ] {
        if let Some(enabled) = object.get(key).and_then(Value::as_bool) {
            *target = enabled;
        }
    }
    base
}

fn search_dirs_for(path: &str, search_dirs: &[String]) -> Vec<String> {
    let mut dirs: Vec<String> = Vec::new();
    if let Some(parent) = Path::new(path).parent() {
        let dir = parent.to_string_lossy().to_string();
        if !dir.is_empty() {
            dirs.push(dir);
        }
    }
    dirs.extend(search_dirs.iter().cloned());
    dirs
}

/// Apply one `textDocument/didChange` entry to the document text.
///
/// Two shapes are legal and both are handled: a whole-buffer replacement
/// (`{text}` with no range, which is what an editor sends when it rewrites
/// everything) and a range replacement (`{range, text}`). A range's positions
/// are 0-based lines with **UTF-16** columns, exactly LSP's coordinates, so the
/// shared `lsp_to_offset` does the crossing — an edit after an emoji lands where
/// the editor meant, not where a byte count would put it.
///
/// Returns `false` when a range cannot be applied (a position past the end, or
/// inverted bounds). The caller keeps the previous text then; the alternative —
/// guessing — would silently diverge from what the editor shows.
fn apply_change(text: &mut String, change: &Value) -> bool {
    let Some(replacement) = change.get("text").and_then(Value::as_str) else {
        return false;
    };
    let Some(range) = change.get("range") else {
        // Whole-buffer replacement: no range at all.
        text.clear();
        text.push_str(replacement);
        return true;
    };
    let position = |name: &str| -> Option<LspPosition> {
        let point = range.get(name)?;
        Some(LspPosition {
            line: point.get("line").and_then(Value::as_u64).unwrap_or(0) as u32,
            character: point.get("character").and_then(Value::as_u64).unwrap_or(0) as u32,
        })
    };
    let (Some(start), Some(end)) = (position("start"), position("end")) else {
        return false;
    };
    let (Some(start), Some(end)) = (
        SourceFile::lsp_to_offset(text, start),
        SourceFile::lsp_to_offset(text, end),
    ) else {
        return false;
    };
    if start > end {
        return false;
    }
    text.replace_range(start..end, replacement);
    true
}

/// One diagnostic in LSP shape.
///
/// The byte→UTF-16 projection runs on the text of the file the diagnostic
/// points into, not on the document being edited — a diagnostic inside an
/// imported header carries that header's columns. `resolve` supplies that text
/// (open buffers first, disk second).
pub fn diagnostic_to_json(
    diagnostic: &Diagnostic,
    main_path: &str,
    main_text: &str,
    source_map: &SourceMap,
    resolve: &dyn Fn(&str) -> Option<String>,
) -> Value {
    let ownership = if same_file(&diagnostic.file, main_path) {
        Some(main_text.to_string())
    } else {
        resolve(&diagnostic.file)
    };
    // LSP cannot express "no position": a diagnostic whose file text is not
    // available keeps the file-wide default instead of inventing a column.
    let span = diagnostic.to_source_span();
    let range: LspRange = match ownership.as_deref() {
        Some(text) => source_map.to_lsp_range(&span, text),
        None => LspRange::default(),
    };
    json!({
        "range": range_json(range),
        "severity": severity_code(diagnostic.severity),
        "source": "tuzo",
        "message": sentence_case(&diagnostic.message),
    })
}

/// The editor shows a message as a sentence — first letter uppercase
/// (`Cast to 'char *' from smaller integer type 'int'`) — while the terminal
/// keeps clang's lowercase wording verbatim, because that wording is the frozen
/// baseline the `tests/negative/c_std` matrices and clang itself report.
///
/// The projection lives here, at the one place a message crosses into LSP:
/// `Diagnostic.message` stays clang-exact, and nothing downstream re-derives a
/// message of its own. A message opening with a quoted token
/// (`'await' has no effect here`) is left alone — capitalizing inside the
/// quotes would corrupt the identifier the message names.
fn sentence_case(msg: &str) -> String {
    let mut chars = msg.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {
            let mut out = String::with_capacity(msg.len());
            out.push(first.to_ascii_uppercase());
            out.extend(chars);
            out
        }
        _ => msg.to_string(),
    }
}

fn range_json(range: LspRange) -> Value {
    index::range_json(range)
}

/// One completion entry.
///
/// `replace` is the range of the name that has been typed: the candidate's label
/// is written *in place of* it, and the editor also filters the list by that same
/// text. The editor cannot work either out for itself — `[` counts as a word
/// character in this language and `:` does not, which is why the popup never
/// appeared inside a send and an accepted label was appended to the qualifier.
fn completion_item(label: String, kind: u8, detail: &str, replace: Option<LspRange>) -> Value {
    let mut item = json!({ "label": label, "kind": kind });
    if !detail.is_empty() {
        item["detail"] = json!(detail);
    }
    if let Some(range) = replace {
        item["textEdit"] = json!({
            "range": range_json(range),
            "newText": item["label"].clone(),
        });
    }
    item
}

fn severity_code(severity: Severity) -> u8 {
    match severity {
        Severity::Error => 1,
        Severity::Warning => 2,
        // LSP numbers: 1 error, 2 warning, 3 information, 4 hint. Tuzo's `note`
        // annotates a primary diagnostic, which is information, not a hint.
        Severity::Note => 3,
    }
}

// ---------------------------------------------------------------------------
// Server
// ---------------------------------------------------------------------------

/// One open document, as the client last described it.
struct Document {
    path: String,
    text: String,
    /// When (epoch) the last applied edit landed. `None` while the text is
    /// what the last analysis ran on.
    dirty_since: Option<Duration>,
}

/// LSP state machine: open documents plus the search path diagnostics use.
/// Protocol I/O lives in `main.rs`, so this is driveable from tests.
pub struct Server {
    /// Keyed by the client's URI (the identity the protocol uses).
    docs: HashMap<String, Document>,
    /// Symbol index per open document, refreshed by the same analysis run that
    /// produced the last published diagnostics.
    indexes: HashMap<String, SymbolIndex>,
    /// Files each open document's last analysis read (see
    /// [`AnalyzedDocument::deps`]). Keyed by URI; the values are the import
    /// targets whose edits make that document's diagnostics stale.
    deps: HashMap<String, Vec<String>>,
    /// The last analysis of each document: the text fingerprint it ran on and
    /// the diagnostics it published. A change that lands back on that same text
    /// (an undo, or a client re-sending the whole buffer on save) republishes
    /// these instead of buying another front-end run.
    last_analysis: HashMap<String, (u64, Vec<Value>)>,
    /// What each analysis runs with: search path plus the compiler switches
    /// that change diagnostics.
    options: AnalysisOptions,
    /// Parsed project configuration (`compile_commands.json` /
    /// `compile_flags.txt`), cached per file.
    config: config::ConfigCache,
    /// Workspace root from `initialize`: the upward search for configuration
    /// files stops here instead of walking to the filesystem root.
    root: Option<String>,
    /// How long an edited buffer stays unanalyzed after its last edit, so a
    /// burst of keystrokes runs the front end once, not once per keystroke.
    quiet_period: Duration,
    /// The clock the quiet period is measured against (epoch). Injectable so
    /// tests can drive the window without sleeping.
    clock: Box<dyn Fn() -> Duration>,
    shutdown_received: bool,
}

/// The wall clock, as [`Server::clock`] reads it.
fn system_now() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
}

/// Fingerprint of a buffer's text, used only to recognise "the last analysis
/// already ran on exactly this text". It is not an identity across runs and
/// never leaves the server.
fn text_hash(text: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(text, &mut hasher);
    std::hash::Hasher::finish(&hasher)
}

impl Server {
    /// An empty [`AnalysisOptions`] is the CLI's default setup (its search path,
    /// ARC on, `-eh checked`, checker on), so a plain `tuzo-lsp` behaves like
    /// `tuzoc` does in that directory.
    pub fn new(options: AnalysisOptions) -> Self {
        Server {
            docs: HashMap::new(),
            indexes: HashMap::new(),
            deps: HashMap::new(),
            last_analysis: HashMap::new(),
            options,
            config: config::ConfigCache::default(),
            root: None,
            quiet_period: Duration::from_millis(150),
            clock: Box::new(system_now),
            shutdown_received: false,
        }
    }

    /// A different coalescing window. Zero means "every message re-analyzes
    /// whatever is dirty" — the session tests run with that so they never
    /// depend on real elapsed time.
    pub fn with_quiet_period(mut self, quiet: Duration) -> Self {
        self.quiet_period = quiet;
        self
    }

    /// Now, the way the quiet period sees it.
    fn now(&self) -> Duration {
        (self.clock)()
    }

    /// True once `shutdown` arrived (the client then expects `exit`).
    pub fn shutdown_received(&self) -> bool {
        self.shutdown_received
    }

    /// Handle one incoming JSON-RPC message; returns the messages to send back,
    /// in order. Notifications (no `id`) never produce a response.
    pub fn handle(&mut self, message: &Value) -> Vec<Value> {
        let method = message.get("method").and_then(Value::as_str).unwrap_or("");
        let id = message.get("id").cloned();
        // The re-analysis an edit deferred becomes runnable the moment the
        // buffer has been quiet for the quiet period; this message is the
        // server's next opportunity to run it, so the settled diagnostics go
        // out ahead of this message's own answer. `shutdown`/`exit` skip it —
        // the client is leaving and the publish would reach no one.
        let mut out = if method == "shutdown" || method == "exit" {
            Vec::new()
        } else {
            self.flush_due()
        };
        out.extend(match method {
            "initialize" => {
                // Where the project starts: the upward search for configuration
                // files stops here. `workspaceFolders` is the modern spelling,
                // `rootUri` the one everything still sends.
                self.root = message
                    .pointer("/params/rootUri")
                    .and_then(Value::as_str)
                    .or_else(|| message.pointer("/params/workspaceFolders/0/uri").and_then(Value::as_str))
                    .and_then(uri_to_path);
                vec![response(
                id,
                json!({
                    "capabilities": {
                        // 1 = Full: every change carries the whole buffer. The
                        // server re-analyzes from scratch on each flush anyway,
                        // so incremental ranges buy nothing here — but they can
                        // desync: a range whose position has drifted out of the
                        // server's text is dropped, and the diagnostics freeze
                        // on stale content until a whole-buffer edit re-syncs.
                        // A full replacement can never desync. `apply_change`
                        // still understands ranges, for other clients.
                        "textDocumentSync": 1,
                        "documentSymbolProvider": true,
                        "definitionProvider": true,
                        "referencesProvider": true,
                        "renameProvider": true,
                        "hoverProvider": true,
                        // The LSP spec types this one as `DocumentLinkOptions`,
                        // not a boolean — VS Code's client tolerates `true`,
                        // Zed's strict deserializer rejects the whole
                        // `initialize` response over it, which silently kills
                        // every feature. Keep it an object.
                        "documentLinkProvider": { "resolveProvider": false },
                        // clangd-parity coloring: the server classifies what
                        // only the compiler knows (types, classes, fields,
                        // enum members, macros); the extension maps these
                        // types onto standard TextMate scopes via
                        // `semanticTokenScopes` so the theme's own
                        // bold/yellow rules apply unchanged.
                        "semanticTokensProvider": {
                            "legend": {
                                "tokenTypes": [
                                    "namespace", "class", "type", "enum",
                                    "function", "variable", "property", "macro", "enumMember",
                                    "keyword",
                                ],
                                "tokenModifiers": ["static", "defaultLibrary", "tuzoAsyncAnnotation"],
                            },
                            "full": true,
                            // The server re-pushes this request after every
                            // analysis flush: a client that asked for tokens
                            // before the first analysis finished (a reloaded
                            // window reopening its tabs) cached an empty run,
                            // and only this request makes it fetch again.
                            "refreshSupport": true,
                        },
                        // No `resolveProvider`: everything a completion item
                        // needs (label, kind, detail) is in the same answer.
                        // Trigger characters mirror the extension's
                        // registration: `:` for selector parts, `(`/`,`
                        // for argument lists, `-` for method prefixes.
                        "completionProvider": {
                            "resolveProvider": false,
                            "triggerCharacters": [":", "(", ",", "-", "["],
                        },
                        // `:` is where a keyword selector's next parameter
                        // starts, so the popup appears exactly when it can say
                        // something.
                        "signatureHelpProvider": { "triggerCharacters": [":", "(", ",", "-"] },
                        // Parameter names at call sites: gray, hover-less text
                        // the editor draws over the source (clangd's parameter
                        // hints). Message sends need none — their selectors
                        // already name the arguments.
                        "inlayHintProvider": { "resolveProvider": false },
                    },
                    "serverInfo": {
                        "name": "tuzo-lsp",
                        "version": env!("CARGO_PKG_VERSION"),
                    },
                }),
                )]
            }
            "initialized" => Vec::new(),
            "shutdown" => {
                self.shutdown_received = true;
                vec![response(id, Value::Null)]
            }
            "exit" => Vec::new(),
            "textDocument/didOpen" => {
                let doc = message.pointer("/params/textDocument");
                let uri = doc.and_then(|d| d.get("uri")).and_then(Value::as_str).unwrap_or("");
                let text = doc.and_then(|d| d.get("text")).and_then(Value::as_str).unwrap_or("");
                match uri_to_path(uri) {
                    Some(path) => {
                        self.docs.insert(
                            uri.to_string(),
                            Document { path, text: text.to_string(), dirty_since: None },
                        );
                        self.publish_and_index(uri)
                    }
                    None => Vec::new(),
                }
            }
            "textDocument/didChange" => {
                let uri = message
                    .pointer("/params/textDocument/uri")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let changes = message
                    .pointer("/params/contentChanges")
                    .and_then(Value::as_array);
                // LSP applies the changes of one notification in order, each to
                // the text the previous one produced. The edit only marks the
                // buffer dirty: the front end runs once the buffer has been
                // quiet for the quiet period and the next message arrives
                // (`flush_due`), so a burst of keystrokes is one analysis.
                let now = self.now();
                let mut changed_path: Option<String> = None;
                if let (Some(changes), Some(doc)) = (changes, self.docs.get_mut(uri)) {
                    let mut changed = false;
                    for change in changes {
                        if apply_change(&mut doc.text, change) {
                            changed = true;
                        }
                    }
                    if changed {
                        doc.dirty_since = Some(now);
                        changed_path = Some(doc.path.clone());
                    }
                }
                // Open documents that IMPORT what was just edited are stale
                // too: their published diagnostics were produced against the
                // old text, and no other message would refresh them. Mark them
                // due on the same quiet period so one settle covers the whole
                // import graph.
                if let Some(path) = changed_path {
                    for dependent in self.dependents_of(&path) {
                        if dependent == uri {
                            continue;
                        }
                        if let Some(doc) = self.docs.get_mut(&dependent) {
                            doc.dirty_since.get_or_insert(now);
                        }
                    }
                }
                Vec::new()
            }
            "textDocument/didClose" => {
                let uri = message
                    .pointer("/params/textDocument/uri")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                self.docs.remove(uri);
                self.indexes.remove(uri);
                self.deps.remove(uri);
                self.last_analysis.remove(uri);
                // Diagnostics are owned by the server: clearing them is how the
                // client is told they are stale.
                vec![publish_empty(uri)]
            }
            // The outline of one document, from the index the last analysis
            // built — never a second parse of the buffer.
            "textDocument/documentSymbol" => {
                let uri = message
                    .pointer("/params/textDocument/uri")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let symbols = match (self.docs.get(uri), self.indexes.get(uri)) {
                    (Some(doc), Some(index)) => Value::Array(index.document_symbols(&doc.path)),
                    _ => Value::Array(Vec::new()),
                };
                vec![response(id, symbols)]
            }
            // The declarations of the symbol under the cursor. Several
            // locations are a normal answer (one selector, several classes), so
            // the client shows the list; no match is `null` rather than a
            // guess.
            "textDocument/definition" => {
                let uri = request_uri(message);
                let position = request_position(message);
                let locations = self
                    .module_import_definition(uri, position)
                    .or_else(|| Some(self.definitions(uri, position)))
                    .unwrap_or_default();
                let result = if locations.is_empty() {
                    Value::Null
                } else {
                    Value::Array(locations)
                };
                vec![response(id, result)]
            }
            // Every reference to the symbol under the cursor, in the edited
            // document. LSP answers this one as an array — possibly empty —
            // rather than `null`: an empty list is a complete answer.
            "textDocument/references" => {
                let uri = request_uri(message);
                let position = request_position(message);
                let include_declaration = message
                    .pointer("/params/context/includeDeclaration")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let locations = self.references(uri, position, include_declaration);
                vec![response(id, Value::Array(locations))]
            }
            // What a rename should preselect: the name's range, or `null` for
            // a name that cannot be renamed (not a symbol, a namespace in v1).
            "textDocument/prepareRename" => {
                let uri = request_uri(message);
                let position = request_position(message);
                let result = self
                    .rename_range(uri, position)
                    .map_or(Value::Null, range_json);
                vec![response(id, result)]
            }
            // The symbol under the cursor, renamed everywhere it occurs in the
            // edited document. The answer is a workspace edit; an invalid new
            // name is an empty edit, not a guess.
            "textDocument/rename" => {
                let uri = request_uri(message);
                let position = request_position(message);
                let new_name = message
                    .pointer("/params/newName")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                vec![response(id, self.rename(uri, position, new_name))]
            }
            // What the symbol under the cursor *is*, with its declaration text.
            "textDocument/hover" => {
                let position = request_position(message);
                let uri = request_uri(message);
                if let Some(markdown) = module_import_hover(self, uri, position) {
                    vec![response(id, json!({
                        "contents": { "kind": "markdown", "value": markdown },
                    }))]
                } else {
                let mut hover = Value::Null;
                let options = self.docs.get(uri).map(|doc| doc.path.clone())
                    .map(|path| self.effective_options(&path));
                if let (Some(doc), Some(index), Some(options)) =
                    (self.docs.get(uri), self.indexes.get(uri), options)
                {
                    let text_of = self.text_of();
                    let resolve = |path: &str| text_or_disk(&text_of, path);
                    // An include path under the cursor: not a symbol and not a
                    // field — the header card is the only answer.
                    if let Some(markdown) = header_hover_markdown(&doc.text, position)
                    {
                        hover = json!({
                            "contents": { "kind": "markdown", "value": markdown },
                        });
                    }
                    // Inside a C23 attribute list (`[[deprecated]]`,
                    // `[[gnu::packed]]`) there is no declaration to index, so
                    // the attribute itself is the answer.
                    if hover.is_null() {
                        if let Some(markdown) = attribute_hover_markdown(&doc.text, position, options.pure_c != Some(true))
                            .or_else(|| recent_syntax_hover(&doc.text, position, options.c23))
                            .or_else(|| index.is_for_in_separator(position).then(|| {
                                "**`in`**\n\nSeparates a for-in loop binding from the collection or range it iterates. In an inferred binding (`auto`), the collection element or range bounds determine the variable type.".into()
                            }))
                        {
                            hover = json!({
                                "contents": { "kind": "markdown", "value": markdown },
                            });
                        }
                    }
                    // A struct/union (or class ivar) field under the cursor is
                    // not a symbol, so the declaration index has no entry for
                    // it — answer from the computed layout. It beats a
                    // same-named top-level declaration: inner scope wins, as
                    // in clangd.
                    if let Some(word) = word_at(&doc.text, position).filter(|_| hover.is_null()) {
                        if let Some(fref) = index.field_at(&word, position) {
                            if let Some(markdown) =
                                field_hover_markdown(index, fref, &word, &resolve)
                            {
                                hover = json!({
                                    "contents": { "kind": "markdown", "value": markdown },
                                });
                            }
                        }
                    }
                    // A field *use* in a body (`r.lo`): the declaration is
                    // elsewhere, so `field_at` cannot answer — the member walk
                    // recorded the host aggregate and the field type. Prefer
                    // the declaration's own card (it adds the declaration line
                    // and snippet) and fall back to the member-only card when
                    // that declaration sits in an unreadable file.
                    if hover.is_null() {
                        if let Some(word) = word_at(&doc.text, position) {
                            if let Some(member) = index.member_use_at(&word, position) {
                                let declared = index
                                    .field_positions
                                    .get(&word)
                                    .and_then(|refs| {
                                        refs.iter()
                                            .find(|f| f.struct_name == member.struct_name)
                                    })
                                    .and_then(|fref| field_hover_markdown(index, fref, &word, &resolve));
                                let markdown =
                                    declared.unwrap_or_else(|| member_use_markdown(member, &word));
                                hover = json!({
                                    "contents": { "kind": "markdown", "value": markdown },
                                });
                            }
                        }
                    }
                    if hover.is_null() {
                    match index.resolve_at(&doc.text, position) {
                        // A namespace is known by what it holds: there is no
                        // declaration of it to quote (see `namespace_markdown`).
                        Some(Resolved::Namespace(name)) => {
                            hover = json!({
                                "contents": {
                                    "kind": "markdown",
                                    "value": namespace_markdown(&name),
                                },
                            });
                        }
                        Some(Resolved::Symbol(name)) => {
                            let locations = index.definitions(&name);
                            if let Some(first) = locations.first() {
                                // A struct/union/typedef declaration gets the
                                // clangd-parity layout card (Size/alignment +
                                // per-field offsets) in place of the generic
                                // declaration card.
                                let is_aggregate = first.kind == index::kind::STRUCT
                                    || first.detail == "typedef";
                                if is_aggregate {
                                    let layout = index.layouts.get(&name)
                                        .or_else(|| index.layouts.get(first.name.as_str()));
                                    let aliased = index.typedef_types.get(&name)
                                        .or_else(|| index.typedef_types.get(first.name.as_str()))
                                        .and_then(|t| t.name.clone());
                                    hover = json!({
                                        "contents": {
                                            "kind": "markdown",
                                            "value": hover_markdown_with_layout(first, layout, aliased.as_ref(), &resolve),
                                        },
                                    });
                                } else {
                                    let signature = index
                                        .free_function(&name)
                                        .or_else(|| index.free_function(first.name.as_str()));
                                    let mut card = hover_markdown(first, locations.len(), signature, &resolve);
                                    if let Some(access) = index.method_access_at(position) {
                                        card.push_str(&format!("\n\nAccess: `{}`", access.spelling()));
                                    }
                                    hover = json!({
                                        "contents": {
                                            "kind": "markdown",
                                            "value": card,
                                        },
                                    });
                                }
                            }
                        }
                        None => {}
                    }
                    }
                    // The declaration index only answers for file-level
                    // symbols. Everything else the editor parks a cursor on —
                    // a local/parameter/ivar (`sp` in `sp.label = nil`), a
                    // builtin type keyword (`int`, `SEL`), a Tuzo keyword
                    // (`@interface`), a C17 library function the passthrough
                    // headers declare (`printf`) — still deserves a card.
                    // A C string literal is not a name, so none of the name
                    // paths below can answer for a cursor parked inside `"…"`.
                    // It still has a type, and the card reports the whole
                    // literal — including the `range`, so the editor highlights
                    // `"2.7 box %s\n"` as one unit rather than the word under
                    // the cursor (that is what made it look like the string
                    // had been split into pieces).
                    if hover.is_null() {
                        if let Some((range, literal)) =
                            index::string_literal_at(&doc.text, position)
                        {
                            let markdown = match literal {
                                index::StringLiteral::C { bytes } => string_literal_markdown(bytes),
                                index::StringLiteral::Object { bytes } => {
                                    let mut card = format!(
                                        "**string-literal**\n\nType: NPString\n\nLiteral content: {bytes} bytes (excluding the terminating NUL)\n"
                                    );
                                    if index.is_static_c_format(range) {
                                        card.push_str("\nThe C backend passes a NUL-terminated static C format string (1 byte for the terminator) without constructing an NPString.\n");
                                    }
                                    card
                                }
                            };
                            hover = json!({
                                "contents": {
                                    "kind": "markdown",
                                    "value": markdown,
                                },
                                "range": range_json(range),
                            });
                        }
                    }
                    if hover.is_null() {
                        if let Some(markdown) = self.fallback_hover(index, &doc.text, position) {
                            hover = json!({
                                "contents": { "kind": "markdown", "value": markdown },
                            });
                        }
                    }
                }
                vec![response(id, hover)]
                }
            }
            // Include paths become links: clangd-parity underline, a whole-path
            // hover highlight, and cmd+click to the resolved file.
            "textDocument/documentLink" => {
                let uri = request_uri(message);
                // The link target resolves through the same effective search
                // path the diagnostics ran with — a project's compile_flags.txt
                // `-I` dirs must reach the resolver too, or a header the
                // analysis accepts shows no underline (probe-verified:
                // `LibUI.htu` under `examples/03_LibUI/compile_flags.txt`).
                let links = self
                    .docs
                    .get(uri)
                    .map(|doc| (doc.path.clone(), doc.text.clone()))
                    .map(|(path, text)| {
                        let dirs = self.effective_options(&path).search_dirs;
                        self.document_links(uri, &text, &dirs)
                    })
                    .unwrap_or_default();
                vec![response(id, Value::Array(links))]
            }
            // The compiler's own coloring: identifiers classified through the
            // same run of analysis every other request answered from.
            "textDocument/semanticTokens/full" => {
                let uri = request_uri(message);
                let result = match (self.docs.get(uri), self.indexes.get(uri)) {
                    (Some(doc), Some(index)) => json!({ "data": index.semantic_tokens(&doc.text) }),
                    _ => json!({ "data": [] }),
                };
                vec![response(id, result)]
            }
            // Names the index knows, filtered by what has been typed.
            "textDocument/completion" => {
                let position = request_position(message);
                let uri = request_uri(message);
                let mut entries: Vec<(String, u8, String)> = Vec::new();
                // What a candidate replaces, and therefore what the editor must
                // filter the list by: the whole typed name, qualifier included.
                // It is decided here because the editor's own word rules cut it
                // in the wrong places — `[` counts as a word character in this
                // language and `:` does not, so `[TestG` filtered every
                // candidate away and `TestGeneric::` accepted a label by
                // inserting it after the namespace instead of replacing it.
                let mut replace: Option<LspRange> = None;
                // Clone path/text out first: `effective_options` borrows the
                // server mutably, and the passthrough surface is reachable only
                // through the document's own `-I` dirs (the same shape as the
                // inlayHint handler below).
                let document = self.docs.get(uri).map(|doc| (doc.path.clone(), doc.text.clone()));
                let mut prefix = String::new();
                let mut c23 = self.options.c23;
                if let Some((path, text)) = document {
                    let options = self.effective_options(&path);
                    c23 = options.c23;
                    if let Some(items) = attribute_completion(&text, position, c23, options.pure_c != Some(true)) {
                        return vec![response(id, json!({ "isIncomplete": false, "items": items }))];
                    }
                    if options.pure_c != Some(true) {
                        let roots = Path::new(&path).parent().into_iter()
                            .chain(self.indexes.get(uri).and_then(|index| index.module_search_root.as_deref()))
                            .chain(options.search_dirs.iter().map(Path::new));
                        if let Some(items) = module_import_completion(&text, position, roots) {
                            return vec![response(id, json!({ "isIncomplete": false, "items": items }))];
                        }
                    }
                    // What has been typed is the prefix — including a namespace
                    // qualifier, so `Game::En` completes to `Game::Enemies` and
                    // a bare `Game::` lists what the namespace holds instead of
                    // every name in the index.
                    prefix = typed_name_at(&text, position).unwrap_or_default();
                    replace = typed_name_range(&text, position);
                    if "in".starts_with(&prefix) && self.indexes.get(uri)
                        .is_some_and(|index| index.can_complete_for_in_separator(position))
                    {
                        let range = replace.unwrap_or(LspRange { start: position, end: position });
                        let item = completion_item("in".into(), 14, "for-in separator", Some(range));
                        return vec![response(id, json!({ "isIncomplete": false, "items": [item] }))];
                    }
                    if c23 && SourceFile::lsp_to_offset(&text, position).is_some_and(|offset| {
                        let start = text[..offset].rfind('\n').map_or(0, |at| at + 1);
                        embed_option_context(&text[start..offset], offset - start)
                    }) {
                        let range = replace.unwrap_or(LspRange { start: position, end: position });
                        let items: Vec<_> = EMBED_OPTIONS.iter()
                            .filter(|(name, _)| name.starts_with(&prefix))
                            .map(|(name, detail)| completion_item((*name).into(), 14, detail, Some(range)))
                            .collect();
                        return vec![response(id, json!({ "isIncomplete": false, "items": items }))];
                    }
                    // Clang's ParseObjc.cpp separates receiver completion immediately
                    // after `[` from message completion after the receiver; keep the
                    // same context boundary for Tuzo's bracket-send syntax.
                    if let (Some(index), Some((receiver_name, written, false))) = (
                        self.indexes.get(uri),
                        index::send_completion_head(&text, position),
                    ) {
                        if !receiver_name.is_empty() && written.is_empty() {
                            let range = replace.unwrap_or(LspRange { start: position, end: position });
                            let mut items: Vec<Value> = Vec::new();
                            if let Some(receiver) = index.receiver_class(receiver_name, position) {
                                items.extend(index.receiver_completion(&receiver, "", position)
                                    .into_iter()
                                    .map(|member| completion_item(member.label, member.kind, &member.detail, Some(range))));
                            } else {
                                items.extend(index.complete_locals(&prefix, position)
                                    .into_iter()
                                    .map(|local| completion_item(local.label, local.kind, &local.detail, Some(range))));
                                items.extend(index.complete(&prefix)
                                    .into_iter()
                                    .filter(|completion| matches!(completion.kind, 7 | 8 | 9 | 13 | 22))
                                    .map(|completion| completion_item(completion.label, completion.kind, &completion.detail, Some(range))));
                            }
                            return vec![response(id, json!({ "isIncomplete": false, "items": items }))];
                        }
                    }
                    // Clang's ParseObjc.cpp routes a parsed receiver to
                    // CodeCompleteObjCInstanceMessage; source text preserves that
                    // distinction while Tuzo's recovered AST lacks a partial send.
                    if let (Some(index), Some((receiver_name, written, true))) = (
                        self.indexes.get(uri),
                        index::send_completion_head(&text, position),
                    ) {
                        let range = replace.unwrap_or(LspRange { start: position, end: position });
                        let receiver = index.receiver_class(receiver_name, position);
                        let value_receiver = receiver.as_ref().is_some_and(index::ReceiverInfo::is_value);
                        let items: Vec<Value> = receiver
                            .as_ref()
                            .map(|receiver| index.receiver_completion(receiver, written, position))
                            .unwrap_or_default()
                            .into_iter()
                            .map(|member| {
                                let label = if value_receiver {
                                    member.label.clone()
                                } else {
                                    member.label.split_once(':')
                                        .filter(|(_, tail)| tail.contains(':'))
                                        .map_or_else(|| member.label.clone(), |(first, _)| format!("{first}:"))
                                };
                                completion_item(label, member.kind, &member.detail, Some(range))
                            })
                            .collect();
                        return vec![response(id, json!({ "isIncomplete": false, "items": items }))];
                    }
                    // Members of the receiver come first: inside a send they are
                    // what the user is looking for, and the global names follow
                    // as a fallback (the same list, deduplicated by label).
                    if let Some(index) = self.indexes.get(uri) {
                        // Half a keyword written (`[obj max:a b|`): the part still
                        // to write is the answer, and the local names, the
                        // receiver's selectors and the whole index would only
                        // bury it. Answering with nothing here falls through to
                        // the full list below.
                        let (keyword_range, keyword) =
                            index.send_keyword_completion(&text, position);
                        if !keyword.is_empty() {
                            let items: Vec<Value> = keyword
                                .into_iter()
                                .map(|completion| {
                                    completion_item(
                                        completion.label,
                                        completion.kind,
                                        &completion.detail,
                                        Some(keyword_range),
                                    )
                                })
                                .collect();
                            return vec![response(
                                id,
                                json!({ "isIncomplete": false, "items": items }),
                            )];
                        }
                        // Locals first: a receiver, an argument or a value about
                        // to be used is usually a name declared in the enclosing
                        // body, and those live in the scopes — not in the
                        // declaration index, which is why a one-letter prefix
                        // used to answer nothing at all.
                        for local in index.complete_locals(&prefix, position) {
                            if !entries.iter().any(|(label, _, _)| *label == local.label) {
                                entries.push((local.label, local.kind, local.detail));
                            }
                        }
                        let send = index.send_receiver(position)
                            .or_else(|| index.incomplete_value_receiver(&text, position));
                        if let Some(receiver) = send.as_ref().filter(|receiver| receiver.is_value()) {
                            let items: Vec<Value> = index.receiver_completion(receiver, &prefix, position)
                                .into_iter().map(|member| completion_item(member.label, member.kind, &member.detail, replace))
                                .collect();
                            return vec![response(id, json!({ "isIncomplete": false, "items": items }))];
                        }
                        let receiver = send.or_else(|| {
                            access_receiver_at(&text, position)
                                .and_then(|name| index.receiver_class(&name, position))
                        });
                        if let Some(receiver) = receiver {
                            for member in index.receiver_completion(&receiver, &prefix, position) {
                                entries.push((member.label, member.kind, member.detail));
                            }
                        }
                        for completion in index.complete(&prefix) {
                            if completion.kind == 2 {
                                continue;
                            }
                            if !entries.iter().any(|(label, _, _)| *label == completion.label) {
                                entries.push((completion.label, completion.kind, completion.detail));
                            }
                        }
                    }
                    // The C surface the document's includes bring in, last:
                    // `prin` offers `printf` although no line of the buffer
                    // declares it — the headers are the declaration, both the
                    // ones the buffer names and the ones its imports carry.
                    let c_table = crate::cheader::signatures_for(
                        &self.c_headers_for(uri, &text), &options.search_dirs,
                    );
                    for item in c_table.surface(&prefix) {
                        if !entries.iter().any(|(label, _, _)| *label == item.label) {
                            entries.push((item.label, surface_completion_kind(item.kind), item.detail));
                        }
                    }
                }
                let keyword_prefix = if prefix.starts_with('#') {
                    prefix.clone()
                } else if let Some((_, text)) = self.docs.get(uri).map(|doc| (doc.path.clone(), doc.text.clone())) {
                    let offset = SourceFile::lsp_to_offset(&text, position).unwrap_or(0);
                    let line_start = text[..offset].rfind('\n').map(|at| at + 1).unwrap_or(0);
                    let before = &text[line_start..offset];
                    if before.trim_start().starts_with('#') {
                        format!("#{prefix}")
                    } else {
                        prefix.clone()
                    }
                } else {
                    prefix.clone()
                };
                let directive_mode = keyword_prefix.starts_with('#');
                let message_mode = self.docs.get(uri).is_some_and(|doc| {
                    SourceFile::lsp_to_offset(&doc.text, position)
                        .is_some_and(|offset| index::send_head(&doc.text, offset).is_some())
                });
                // Clang SemaCodeComplete.cpp builds candidates from the active
                // syntactic context; do not mix directive spellings into names.
                let mut keyword_candidates = lexer::keyword_completions(&keyword_prefix, c23);
                if !directive_mode {
                    keyword_candidates.retain(|keyword| !keyword.starts_with('#'));
                }
                if directive_mode {
                    entries.retain(|(label, _, _)| label.starts_with('#'));
                }
                if directive_mode || !message_mode {
                    for keyword in keyword_candidates {
                        if !entries.iter().any(|(label, _, _)| *label == keyword) {
                            entries.push((keyword.to_string(), 14, "keyword".to_string()));
                        }
                    }
                }
                let items: Vec<Value> = entries
                    .into_iter()
                    .map(|(label, kind, detail)| completion_item(label, kind, &detail, replace))
                    .collect();
                vec![response(id, json!({ "isIncomplete": false, "items": items }))]
            }
            // The signature of the call the cursor is inside, with the parameter
            // being filled in.
            "textDocument/signatureHelp" => {
                let position = request_position(message);
                let uri = request_uri(message);
                let mut help = Value::Null;
                if let (Some(_doc), Some(index)) = (self.docs.get(uri), self.indexes.get(uri)) {
                    if let Some(signature) = index.signature_help(position) {
                        let signatures: Vec<Value> = signature
                            .signatures
                            .iter()
                            .map(|candidate| {
                                json!({
                                    "label": candidate.label,
                                    "parameters": candidate
                                        .parameters
                                        .iter()
                                        .map(|parameter| json!({ "label": parameter }))
                                        .collect::<Vec<_>>(),
                                })
                            })
                            .collect();
                        help = json!({
                            "signatures": signatures,
                            "activeSignature": signature.active_signature,
                        });
                        // A signature with no parameters (a colon-less
                        // selector) has no parameter to be active in, and LSP
                        // wants that field omitted rather than out of range.
                        if !signature.signatures[0].parameters.is_empty() {
                            help["activeParameter"] = json!(signature.active_parameter);
                        }
                    }
                }
                vec![response(id, help)]
            }
            // The parameter names each argument of a free call fills in.
            // `resolveProvider` is off, so one request carries the whole
            // document; every position is an argument's own start.
            "textDocument/inlayHint" => {
                let uri = request_uri(message);
                let request_options = message.get("params").and_then(|p| p.get("options"));
                let mut hint_options = self.options.inlay_hints;
                if let Some(options) = request_options {
                    hint_options = merge_inlay_request_options(hint_options, options);
                }
                // Clone path/text out first: `effective_options` borrows the
                // server mutably, and the runtime surface (`"tuzo/runtime.h"`)
                // is reachable only through the document's own `-I` dirs.
                let result = match self.docs.get(uri).map(|doc| (doc.path.clone(), doc.text.clone())) {
                    Some((path, text)) => {
                        // `-fno-inlay-hints`: the capability stays advertised (it
                        // is decided at initialize time, before any document is
                        // known), so the handler simply answers with an empty
                        // set — the client renders nothing.
                        if let Some(options) = self.config.inlay_hints_for(&path, self.root.as_deref()) {
                            hint_options = merge_inlay_request_options(hint_options, &options);
                        }
                        let effective = self.effective_options(&path);
                        if effective.no_inlay_hints || !hint_options.enabled {
                            json!([])
                        } else {
                        let dirs = effective.search_dirs;
                        let c_table = crate::cheader::signatures_for(
                            &self.c_headers_for(uri, &text),
                            &dirs,
                        );
                        let hints: Vec<Value> = match self.indexes.get(uri) {
                            Some(index) => index
                                .inlay_hints_with_options(&c_table, hint_options)
                                .into_iter()
                                .map(|hint| {
                                    let mut wire = json!({
                                        "position": {
                                            "line": hint.position.line,
                                            "character": hint.position.character,
                                        },
                                        "label": hint.label,
                                    });
                                    if let Some(kind) = hint.kind {
                                        wire["kind"] = json!(kind);
                                    }
                                    if let Some((left, right)) = hint.padding {
                                        wire["paddingLeft"] = json!(left);
                                        wire["paddingRight"] = json!(right);
                                    }
                                    wire
                                })
                                .collect(),
                            None => Vec::new(),
                        };
                        json!(hints)
                        }
                    }
                    None => json!([]),
                };
                vec![response(id, result)]
            }
            "" => Vec::new(),
            other => match id {
                Some(id) => vec![error_response(id, -32601, &format!("unhandled method: {other}"))],
                None => Vec::new(),
            },
        });
        out
    }

    /// How long until the nearest dirty document's re-analysis is due —
    /// `None` while no buffer is waiting. The stdio loop polls stdin against
    /// this deadline, so the quiet period fires on the clock alone: the last
    /// edit of a burst sends no following message, and blocking indefinitely
    /// would leave its result unpublished forever (the editor keeps showing
    /// the old error, or never shows the new one).
    pub fn next_flush_in(&self) -> Option<Duration> {
        let now = self.now();
        self.docs
            .values()
            .filter_map(|doc| doc.dirty_since)
            .map(|since| since + self.quiet_period)
            .min()
            .map(|deadline| deadline.saturating_sub(now))
    }

    /// Re-analyze the documents whose last edit is older than the quiet
    /// period — the settled result of every edit since the last analysis.
    /// Intermediate states are never published; only what the buffer rests on.
    ///
    /// Public for the same reason as [`Self::next_flush_in`]: the stdio loop
    /// must call it when the clock alone says the buffer has settled.
    pub fn flush_due(&mut self) -> Vec<Value> {
        let now = self.now();
        let due: Vec<String> = self
            .docs
            .iter()
            .filter(|(_, doc)| {
                doc.dirty_since
                    .is_some_and(|since| since + self.quiet_period <= now)
            })
            .map(|(uri, _)| uri.clone())
            .collect();
        due.into_iter()
            .flat_map(|uri| {
                // A change that landed back on the text the last analysis already
                // ran on (an undo, or a client re-sending the whole buffer on
                // save) needs no front-end run — but the editor still has to be
                // told the settled state, so republish the cached result.
                let cached = match (self.docs.get(&uri), self.last_analysis.get(&uri)) {
                    (Some(doc), Some((hash, published))) if text_hash(&doc.text) == *hash => {
                        Some(published.clone())
                    }
                    _ => None,
                };
                let messages = match cached {
                    Some(diagnostics) => publish_messages(&uri, diagnostics),
                    None => self.publish_and_index(&uri),
                };
                // That analysis is the one the edit waited for: clear the mark,
                // or every following message would re-run and re-publish it.
                if let Some(doc) = self.docs.get_mut(&uri) {
                    doc.dirty_since = None;
                }
                messages
            })
            .collect()
    }

    /// URIs of open documents whose last analysis read `path`. Editing that
    /// file leaves their published results describing the old text, and no
    /// other message would ever refresh them.
    fn dependents_of(&self, path: &str) -> Vec<String> {
        self.deps
            .iter()
            .filter(|(_, files)| files.iter().any(|dep| same_file(dep, path)))
            .map(|(uri, _)| uri.clone())
            .collect()
    }

    /// Analyze `uri` and keep the index, so publishing is the only place the
    /// front end runs for a document. Returns the diagnostics message plus the
    /// semantic-tokens refresh request.
    fn publish_and_index(&mut self, uri: &str) -> Vec<Value> {
        let Some(path) = self.docs.get(uri).map(|doc| doc.path.clone()) else {
            return vec![publish_empty(uri)];
        };
        // The project's own configuration refines the server's setup, so this
        // needs the cache before the analysis borrows the documents.
        let options = self.effective_options(&path);
        // Scoped so the immutable borrows of `self` end before the index is
        // stored (the closure borrows `self.docs`).
        let analyzed = {
            let doc = self.docs.get(uri).expect("checked above");
            let text_of = self.text_of();
            analyze_for_editor(&doc.path, &doc.text, &options, &text_of)
        };
        self.indexes.insert(uri.to_string(), analyzed.index);
        self.deps.insert(uri.to_string(), analyzed.deps);
        if let Some(doc) = self.docs.get(uri) {
            let hash = text_hash(&doc.text);
            self.last_analysis
                .insert(uri.to_string(), (hash, analyzed.diagnostics.clone()));
        }
        publish_messages(uri, analyzed.diagnostics)
    }

    /// The options one document is analyzed with: the server's own, refined by
    /// whatever the project's configuration file says about it.
    fn effective_options(&mut self, document: &str) -> AnalysisOptions {
        let mut options = self.options.clone();
        if let Some(flags) = self.config.flags_for(document, self.root.as_deref()) {
            flags.merge_into(&mut options);
        }
        options
    }

    /// Text of any open document, by path (open buffers shadow disk).
    /// Hover answers the declaration index cannot give: locals/params/ivars
    /// (the scopes the completion machinery already walks), builtin type
    /// keywords, Tuzo keywords, and the C17 library surface the passthrough
    /// headers declare. Order matters: a real declaration beats a local, a
    /// local beats a keyword card, a keyword beats the library guess.
    fn fallback_hover(
        &self,
        index: &index::SymbolIndex,
        text: &str,
        position: LspPosition,
    ) -> Option<String> {
        let word = word_at(text, position)?;
        if let Some((local, owner)) = index.local_hover_at(position, &word) {
            let mut markdown = format!("**local variable** `{}`", word);
            markdown.push_str(&format!("\n\nType: {}", local.type_spelling));
            if !owner.is_empty() && owner != "<file>" {
                markdown.push_str(&format!("\nin `{owner}`"));
            }
            if let Some(line) = local.decl_line {
                if let Some(decl) = text.lines().nth(line as usize - 1) {
                    let decl = decl.trim();
                    if !decl.is_empty() {
                        markdown.push_str(&format!("\n\n```tuzo\n{decl}\n```"));
                    }
                }
                markdown.push_str(&format!("\n\n_Declared in this file, line {line}_"));
            }
            return Some(markdown);
        }
        if let Some(markdown) = builtin_type_markdown(&word) {
            return Some(markdown);
        }
        // C23 keywords are keywords only in the C23 dialect; `-std=c17` reads
        // the same spelling as a plain identifier, and the index knows which
        // dialect this run used.
        if index.c23 {
            if let Some(markdown) = c23_keyword_markdown(&word) {
                return Some(markdown);
            }
        }
        if let Some(markdown) = tuzo_keyword_markdown(&word) {
            return Some(markdown);
        }
        // The passthrough C surface, extracted from the real toolchain —
        // clangd's card shape: return-type arrow, parameter list, full
        // prototype. The old "see the header for the signature" line is gone.
        if let Some(markdown) = self.c_library_markdown(&word, text, position) {
            return Some(markdown);
        }
        None
    }

    /// The clangd-shaped card for a C-library symbol from the `cc -E`-extracted
    /// table. Titles follow clangd's (`function`, `type-alias`, `macro`); a
    /// typedef's `Type:` is the resolved chain terminal; a macro card shows
    /// the real `#define` and the expansion with this use's arguments.
    fn c_library_markdown(&self, word: &str, text: &str, position: LspPosition) -> Option<String> {
        let table = cheader::signatures_for(&index::SymbolIndex::c_headers_in(text), &[]);
        // A real declaration beats a macro *spelling* (macOS fortify defines
        // `memset(...)` as a macro, but clangd's card shows the prototype);
        // macro-only names (`EOF`, `errno` on macOS) take the macro card.
        if let Some((kind, decl)) = table.decl(word) {
            let title = match kind {
                cheader::DeclKind::Function => "function",
                cheader::DeclKind::Variable => "variable",
                cheader::DeclKind::Typedef => "type-alias",
            };
            let mut markdown = format!("**{title}** `{word}`");
            markdown.push_str(&format!("\n\nprovided by `<{}>`", decl.header));
            match kind {
                cheader::DeclKind::Function => {
                    markdown.push_str(&format!("\n\n→ {}", decl.type_spelling));
                    if !decl.params.is_empty() {
                        markdown.push_str("\n\nParameters:");
                        for param in &decl.params {
                            markdown.push_str(&format!("\n• `{param}`"));
                        }
                    }
                }
                // clangd shows the resolved terminal, not the alias one hop
                // away (`va_list` → `char *`).
                cheader::DeclKind::Typedef => {
                    markdown.push_str(&format!(
                        "\n\nType: {}",
                        table.resolve_type(&decl.type_spelling)
                    ));
                }
                cheader::DeclKind::Variable => {
                    markdown.push_str(&format!("\n\nType: {}", decl.type_spelling));
                }
            }
            markdown.push_str(&format!("\n\n```tuzo\n{}\n```", decl.label));
            return Some(markdown);
        }
        let macro_def = table.macro_def(word)?;
        let spelling = if macro_def.params.is_empty() {
            format!("#define {word} {}", macro_def.body)
        } else {
            format!(
                "#define {word}({}) {}",
                macro_def.params.join(", "),
                macro_def.body
            )
        };
        let mut markdown = format!("**macro** `{word}`");
        markdown.push_str(&format!("\n\nprovided by `<{}>`", macro_def.header));
        markdown.push_str(&format!("\n\n```tuzo\n{spelling}\n```"));
        // The expansion with this use's actual arguments — only when the
        // cursor sits on a call-shaped use (`va_start(ap, fmt)`), never on a
        // bare mention.
        let args = macro_args_at(text, position, word);
        if !args.is_empty() {
            let expanded = cheader::substitute_params(&macro_def.body, &macro_def.params, &args);
            markdown.push_str(&format!("\n\n```tuzo\n// Expands to\n{expanded}\n```"));
        }
        Some(markdown)
    }

    fn text_of(&self) -> impl Fn(&str) -> Option<String> + '_ {
        move |path: &str| {
            self.docs
                .values()
                .find(|d| same_file(&d.path, path))
                .map(|d| d.text.clone())
        }
    }

    /// The C headers a document answers from: the ones its own text includes,
    /// plus those of every tuzo file the analysis inlined into it. An umbrella
    /// import (`#import <Foundation/Foundation.tuzo>`) therefore reaches
    /// `stdint.h` and `stdarg.h` without the buffer writing a line of its own.
    fn c_headers_for(&self, uri: &str, text: &str) -> Vec<String> {
        let mut headers = SymbolIndex::c_headers_in(text);
        if let Some(index) = self.indexes.get(uri) {
            for header in &index.imported_c_headers {
                if !headers.contains(header) {
                    headers.push(header.clone());
                }
            }
        }
        headers
    }

    /// URI for a path the compiler reported.
    ///
    /// An open document keeps the URI the client gave us — the editor's own
    /// identity for that buffer (and canonicalizing it could make the editor
    /// open a second tab for the same file). Anything else (an imported header)
    /// is made absolute; see [`file_uri`].
    fn uri_for(&self, path: &str) -> String {
        if let Some((uri, _)) = self.docs.iter().find(|(_, doc)| same_file(&doc.path, path)) {
            return uri.clone();
        }
        file_uri(path)
    }

    fn module_import_at(&self, uri: &str, position: LspPosition) -> Option<&ModuleImportLink> {
        self.indexes.get(uri)?.module_imports.iter().find(|link| link.contains(position))
    }

    fn module_import_definition(&self, uri: &str, position: LspPosition) -> Option<Vec<Value>> {
        let link = self.module_import_at(uri, position)?;
        Some(vec![json!({
            "uri": self.uri_for(&link.path),
            "range": range_json(link.declaration),
        })])
    }

    /// Declarations of the symbol at `position` in `uri`.
    fn definitions(&self, uri: &str, position: LspPosition) -> Vec<Value> {
        let (Some(doc), Some(index)) = (self.docs.get(uri), self.indexes.get(uri)) else {
            return Vec::new();
        };
        index
            .definitions_at(&doc.text, position)
            .iter()
            .map(|location| {
                json!({
                    "uri": self.uri_for(&location.path),
                    "range": range_json(location.range),
                })
            })
            .collect()
    }

    /// `#include <...>` / `#import "..."` lines become links: the whole
    /// bracketed path is the range (clangd highlights the brackets too), and
    /// the target is the resolved file when the search path — project dirs,
    /// then the C driver's system dirs — finds one. A path nothing resolves
    /// still gets its range, without a target.
    fn document_links(&self, uri: &str, text: &str, search_dirs: &[String]) -> Vec<Value> {
        let doc_dir = self.docs.get(uri).and_then(|d| {
            std::path::Path::new(&d.path)
                .parent()
                .map(|p| p.to_string_lossy().to_string())
        });
        let mut links: Vec<Value> = self.indexes.get(uri).into_iter()
            .flat_map(|index| &index.module_imports)
            .map(|link| json!({ "range": range_json(link.range), "target": self.uri_for(&link.path) }))
            .collect();
        for (i, line) in text.lines().enumerate() {
            let Some((open, end, raw)) = include_span(line) else {
                continue;
            };
            let mut link = json!({
                "range": range_json(LspRange {
                    start: LspPosition { line: i as u32, character: open as u32 },
                    end: LspPosition { line: i as u32, character: end as u32 },
                }),
            });
            if let Some(path) = self.resolve_header(&raw, doc_dir.as_deref(), search_dirs) {
                link["target"] = json!(file_uri(&path));
            }
            links.push(link);
        }
        links
    }

    /// First existing `dir / raw` across the document's own directory, the
    /// document's effective search path (server flags plus the project's
    /// configuration file — the same dirs the analysis ran with), and the C
    /// driver's system directories — project paths shadow system paths,
    /// clangd's precedence.
    fn resolve_header(
        &self,
        raw: &str,
        doc_dir: Option<&str>,
        search_dirs: &[String],
    ) -> Option<String> {
        let mut dirs: Vec<String> = Vec::new();
        if let Some(d) = doc_dir {
            dirs.push(d.to_string());
        }
        dirs.extend(search_dirs.iter().cloned());
        dirs.extend(system_include_dirs().iter().cloned());
        for dir in &dirs {
            let candidate = std::path::Path::new(dir).join(raw);
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().to_string());
            }
        }
        None
    }

    fn references(&mut self, uri: &str, position: LspPosition, include_declaration: bool) -> Vec<Value> {
        let (Some(doc), Some(index)) = (self.docs.get(uri), self.indexes.get(uri)) else {
            return Vec::new();
        };
        let path = doc.path.clone();
        let text = doc.text.clone();
        let Some(Resolved::Symbol(target)) = index.resolve_at(&text, position) else {
            return Vec::new();
        };
        let Some(root) = self.root.clone().or_else(|| Path::new(&path).parent().map(|p| p.to_string_lossy().into_owned())) else {
            return Vec::new();
        };
        let mut files = Vec::new();
        collect_tuzo_sources(Path::new(&root), &mut files);
        if !files.iter().any(|file| same_file(&file.to_string_lossy(), &path)) {
            files.push(PathBuf::from(&path));
        }
        let open_docs: Vec<(String, String)> = self.docs.values().map(|d| (d.path.clone(), d.text.clone())).collect();
        let mut locations = Vec::new();
        let mut declarations = Vec::new();
        for path in files {
            let path = path.to_string_lossy().into_owned();
            let Some(text) = open_docs.iter().find(|(open_path, _)| same_file(open_path, &path)).map(|(_, text)| text.clone())
                .or_else(|| std::fs::read_to_string(&path).ok()) else { continue };
            let options = self.effective_options(&path);
            let text_of = |other: &str| {
                open_docs.iter().find(|(open_path, _)| same_file(open_path, other)).map(|(_, text)| text.clone())
                    .or_else(|| std::fs::read_to_string(other).ok())
            };
            let analyzed = analyze_for_editor(&path, &text, &options, &text_of);
            declarations.extend(analyzed.index.definitions(&target));
            locations.extend(analyzed.index.find_references_for_target(&text, &target));
        }
        locations.sort_by(|a, b| (&a.path, a.range.start).cmp(&(&b.path, b.range.start)));
        locations.dedup_by(|a, b| same_file(&a.path, &b.path) && a.range.start == b.range.start);
        if !include_declaration {
            locations.retain(|location| !declarations.iter().any(|declaration| {
                same_file(&declaration.path, &location.path) && declaration.range == location.range
            }));
        }
        locations.iter().map(|location| json!({
            "uri": self.uri_for(&location.path),
            "range": range_json(location.range),
        })).collect()
    }

    fn rename_range(&self, uri: &str, position: LspPosition) -> Option<LspRange> {
        let (Some(doc), Some(index)) = (self.docs.get(uri), self.indexes.get(uri)) else {
            return None;
        };
        index.rename_range_at(&doc.text, position)
    }

    fn rename(&self, uri: &str, position: LspPosition, new_name: &str) -> Value {
        // The compiler's identifier rules, minus the shape of a selector (the
        // client typed what it typed; the diagnostics will say if it is wrong).
        let valid_name = new_name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && new_name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':');
        let (Some(doc), Some(index)) = (self.docs.get(uri), self.indexes.get(uri)) else {
            return json!({ "changes": {} });
        };
        if !valid_name {
            return json!({ "changes": {} });
        }
        let edits: Vec<Value> = index
            .rename_ranges(&doc.text, position)
            .iter()
            .map(|range| json!({ "range": range_json(*range), "newText": new_name }))
            .collect();
        json!({ "changes": { self.uri_for(&doc.path): edits } })
    }
}

fn publish_empty(uri: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": "textDocument/publishDiagnostics",
        "params": { "uri": uri, "diagnostics": [] },
    })
}

/// The pair an analysis result is announced with: the diagnostics themselves,
/// then the semantic-tokens refresh. The refresh asks the client to re-fetch
/// tokens it may have cached while this document's first analysis was still
/// running (a reloaded window reopening its tabs) — only this request makes VS
/// Code fetch again. Shared with the cached path, which announces a result
/// without re-running the front end.
fn publish_messages(uri: &str, diagnostics: Vec<Value>) -> Vec<Value> {
    let publish = json!({
        "jsonrpc": "2.0",
        "method": "textDocument/publishDiagnostics",
        "params": { "uri": uri, "diagnostics": diagnostics },
    });
    let refresh = json!({
        "jsonrpc": "2.0",
        "id": format!("semantic-tokens-refresh:{uri}"),
        "method": "workspace/semanticTokens/refresh",
        "params": Value::Null,
    });
    vec![publish, refresh]
}

fn response(id: Option<Value>, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id.unwrap_or(Value::Null), "result": result })
}

/// `params.textDocument.uri` of a request, or `""` when absent.
fn request_uri(message: &Value) -> &str {
    message
        .pointer("/params/textDocument/uri")
        .and_then(Value::as_str)
        .unwrap_or("")
}

/// `params.position` of a request, or the document start when absent.
fn request_position(message: &Value) -> LspPosition {
    let position = message.pointer("/params/position");
    let coordinate = |name: &str| {
        position
            .and_then(|p| p.get(name))
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32
    };
    LspPosition {
        line: coordinate("line"),
        character: coordinate("character"),
    }
}

/// Hover for a name that is a namespace, not a declaration.
///
/// The elaborator lifts every `@namespace` member to the top level under its
/// qualified name, so the index learns a namespace from what it holds and has no
/// `@namespace` line to quote. Saying that plainly is better than showing a
/// member and pretending it is the namespace.
/// LSP `CompletionItemKind` for one passthrough candidate. The protocol has no
/// macro kind; `14` (Keyword) is the closest thing to what a macro is here — a
/// name standing for a spelling rather than a value.
fn surface_completion_kind(kind: crate::cheader::SurfaceKind) -> u8 {
    use crate::cheader::{DeclKind, SurfaceKind};
    match kind {
        SurfaceKind::Decl(DeclKind::Function) => 3,
        SurfaceKind::Decl(DeclKind::Variable) => 6,
        SurfaceKind::Decl(DeclKind::Typedef) => 25,
        SurfaceKind::Macro => 14,
    }
}

/// clangd's card for a C string literal: the inferred array type and its size
/// in bytes. Hovering `printf("…")`'s format string now answers something
/// instead of nothing, which is the counterpart of the literal never being a
/// variable (the format check reads that text, so the editor should say what
/// it is).
fn string_literal_markdown(bytes: usize) -> String {
    format!("**string-literal**\n\nType: char[{bytes}]\n\nSize: {bytes} bytes\n")
}

fn namespace_markdown(name: &str) -> String {
    format!(
        "**namespace** `{name}`\n\n_Contents are indexed; the `@namespace` block itself is flattened \
         by the compiler, so there is no declaration to show._"
    )
}

/// The identifier (or `@`-keyword) under the cursor. LSP positions are
/// UTF-16 code units; `SourceFile::lsp_to_offset` does the one conversion
/// the boundary rules allow, then the scan walks plain bytes.
fn word_at(text: &str, position: LspPosition) -> Option<String> {
    if !index::code_word_at(text, position) {
        return None;
    }
    let offset = SourceFile::lsp_to_offset(text, position)?;
    let bytes = text.as_bytes();
    let mut start = offset.min(bytes.len());
    // Anchor one-past-the-end cursors to the word before them (same rule
    // the index's word_bounds uses).
    if start == bytes.len() || !is_word_byte(bytes[start]) {
        if start == 0 || !is_word_byte(bytes[start - 1]) {
            return None;
        }
        start -= 1;
    }
    let mut end = start + 1;
    while start > 0 && is_word_byte(bytes[start - 1]) {
        start -= 1;
    }
    while end < bytes.len() && is_word_byte(bytes[end]) {
        end += 1;
    }
    // An `@` immediately before the word makes it a Tuzo keyword
    // (`@interface`) — one token for hover purposes. The slice keeps the
    // word only; the `@` is prepended explicitly (shifting `start` would
    // double it — the slice would already carry the `@`).
    let at = start > 0 && bytes[start - 1] == b'@';
    let word = &text[start..end];
    Some(if at {
        format!("@{word}")
    } else {
        word.to_string()
    })
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

/// Byte bounds of the word `position` anchors to — the same rule `word_at`
/// uses (a one-past-the-end cursor belongs to the word before it).
fn word_span_at(text: &str, position: LspPosition) -> Option<(usize, usize)> {
    let offset = SourceFile::lsp_to_offset(text, position)?;
    let bytes = text.as_bytes();
    let mut start = offset.min(bytes.len());
    if start == bytes.len() || !is_word_byte(bytes[start]) {
        if start == 0 || !is_word_byte(bytes[start - 1]) {
            return None;
        }
        start -= 1;
    }
    let mut end = start + 1;
    while start > 0 && is_word_byte(bytes[start - 1]) {
        start -= 1;
    }
    while end < bytes.len() && is_word_byte(bytes[end]) {
        end += 1;
    }
    Some((start, end))
}

/// The actual arguments of a macro *use* at `position` — `va_start(ap, fmt)`
/// with the cursor on `va_start` yields `["ap", "fmt"]`. Empty unless the
/// word is the macro itself and a complete `(...)` call follows it: a bare
/// mention gets the definition card without an expansion.
fn macro_args_at(text: &str, position: LspPosition, word: &str) -> Vec<String> {
    let Some((start, end)) = word_span_at(text, position) else {
        return Vec::new();
    };
    if text[start..end] != *word || !text[end..].starts_with('(') {
        return Vec::new();
    }
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut args = Vec::new();
    let mut current = String::new();
    for i in end..bytes.len() {
        match bytes[i] {
            b'(' => {
                depth += 1;
                if depth > 1 {
                    current.push('(');
                }
            }
            b')' => {
                depth -= 1;
                if depth == 0 {
                    if !current.trim().is_empty() || !args.is_empty() {
                        args.push(current.trim().to_string());
                    }
                    return args;
                }
                current.push(')');
            }
            b',' if depth == 1 => {
                args.push(current.trim().to_string());
                current.clear();
            }
            _ => {
                let len = text[i..].chars().next().map(char::len_utf8).unwrap_or(1);
                current.push_str(&text[i..i + len]);
            }
        }
    }
    Vec::new() // unpaired `(`: not a complete call
}

/// Builtin type keywords — the card clangd shows for `int`, terse and
/// factual. C17 6.2.5 covers C types. Tuzo defines its own object types.
fn builtin_type_markdown(word: &str) -> Option<String> {
    let (name, desc) = match word {
        "void" => (
            "void",
            "no type (C17 6.2.5) — void-returning functions and `void *`",
        ),
        "int" => ("int", "builtin integer type (C17 6.2.5p5)"),
        "char" => ("char", "character type, 1 byte (C17 6.2.5p15)"),
        "short" => ("short", "short integer (C17 6.2.5p5)"),
        "long" => ("long", "long integer (64 bits under LP64)"),
        "float" => ("float", "single-precision float (C17 6.2.5p10)"),
        "double" => ("double", "double-precision float (C17 6.2.5p10)"),
        "signed" => ("signed", "signed qualifier"),
        "unsigned" => ("unsigned", "unsigned qualifier"),
        "const" => ("const", "read-only qualifier (C17 6.7.3)"),
        "volatile" => ("volatile", "volatile qualifier (C17 6.7.3)"),
        "struct" => (
            "struct",
            "structure (C17 6.7.2.1) — hover a member name to see fields",
        ),
        "union" => ("union", "union (C17 6.7.2.1)"),
        "enum" => ("enum", "enumeration (C17 6.7.2.2)"),
        "_Bool" => (
            "_Bool",
            "boolean type, 1 byte (C99/C23 6.2.5) — `bool` is the C23 keyword spelling",
        ),
        "bool" => (
            "bool",
            "boolean type (C23 keyword, 1 byte; `<stdbool.h>` before C23)",
        ),
        "_Complex" => ("_Complex", "complex floating type (C99 6.2.5p11)"),
        "BOOL" | "tuzo_BOOL" => (
            "tuzo_BOOL",
            "Tuzo boolean type, abbreviated as `BOOL`. Its C representation is `_Bool`.",
        ),
        "SEL" => (
            "SEL",
            "Tuzo selector value containing a message name and its hash",
        ),
        "id" => (
            "id",
            "Tuzo object pointer — accepts any Tuzo object pointer",
        ),
        "Class" => (
            "Class",
            "Tuzo class-object pointer — the receiver of `+[… alloc]`",
        ),
        "instancetype" => (
            "instancetype",
            "the instance type of the method's class (more precise than id)",
        ),
        "self" => (
            "self",
            "the current receiver: the instance in an instance method, the class object in a class method",
        ),
        "super" => (
            "super",
            "compile-time directive to message the superclass (still self)",
        ),
        "nil" => ("nil", "the nil object constant (value 0)"),
        "NULL" => ("NULL", "the null pointer constant (value 0)"),
        _ => return None,
    };
    Some(format!("**`{name}`**\n\n{desc}"))
}

/// C23 keyword cards. These spellings are not valid identifiers in the C23
/// dialect, so a real declaration can never own them; the card says what the
/// construct does, in the terse shape of [`builtin_type_markdown`].
fn c23_keyword_markdown(word: &str) -> Option<String> {
    let (name, desc) = match word {
        "constexpr" => (
            "constexpr",
            "constant-expression object: a compile-time constant, implicitly `const` (C23 6.7.1)",
        ),
        "consteval" => (
            "consteval",
            "immediate function: every call happens at translation time (C23 6.7.1)",
        ),
        "constinit" => (
            "constinit",
            "static-storage object initialized at compile time (C23 6.7.1)",
        ),
        "typeof" => (
            "typeof",
            "type specifier: the type of the operand expression (C23 6.7.2.5)",
        ),
        "typeof_unqual" => (
            "typeof_unqual",
            "`typeof` with top-level qualifiers stripped (C23 6.7.2.5)",
        ),
        "__typeof_unqual" | "__typeof_unqual__" => {
            (word, "Clang-compatible spelling of `typeof_unqual`")
        }
        "_Generic" => (
            "_Generic",
            "generic selection: picks an association by the controlling expression's type (C23 6.5.1.1)",
        ),
        "nullptr" => (
            "nullptr",
            "null pointer constant of type `nullptr_t` (C23 6.3.2.3)",
        ),
        "_BitInt" => (
            "_BitInt",
            "bit-precise integer type: `_BitInt(N)`, 1 <= N <= `BITINT_MAXWIDTH` (C23 6.2.5)",
        ),
        "_Atomic" => ("_Atomic", "atomic type qualifier (C11/C23 6.7.3)"),
        "_Alignas" | "alignas" => (
            word,
            "alignment specifier: sets an object's or member's alignment (C23 6.7.5)",
        ),
        "_Alignof" | "alignof" => (
            word,
            "alignment operator: yields the alignment of a type (C23 6.5.3.4)",
        ),
        "_Static_assert" | "static_assert" => (word, "compile-time assertion (C23 6.7.11)"),
        "_Thread_local" | "thread_local" => (word, "thread storage duration (C23 6.7.1)"),
        "_Noreturn" | "noreturn" => (word, "the function never returns to its caller (C23 6.7.4)"),
        "_Decimal32" | "_Decimal64" | "_Decimal128" => (word, "decimal floating type (C23 6.2.5)"),
        "_Imaginary" => ("_Imaginary", "imaginary floating type (C99 Annex G)"),
        _ => return None,
    };
    Some(format!("**`{name}`**\n\n{desc}"))
}

/// The attribute under the cursor inside a C23 `[[...]]` list. Attribute names
/// are not declarations and the index has no entry for them, so the card comes
/// from the attribute table — the same answer clangd gives.
fn attribute_hover_markdown(text: &str, position: LspPosition, tuzo: bool) -> Option<String> {
    let offset = SourceFile::lsp_to_offset(text, position)?;
    let (scope, start, end, qualifier_only) = attribute_context_at(text, offset)?;
    let name = &text[start..end];
    match (scope, name, qualifier_only) {
        (Some("tuzo"), "arc_cleanup", false) if tuzo => Some(ARC_CLEANUP_MARKDOWN.into()),
        (None, "tuzo", true) if tuzo => {
            let mut lexer = lexer::Lexer::new(&text[end..]);
            lexer.next_token();
            let name = lexer.next_token();
            let start = end + name.start;
            let end = start + name.length;
            let (scope, _, _, _) = attribute_context_at(text, end)?;
            (scope == Some("tuzo") && &text[start..end] == "arc_cleanup")
                .then(|| ARC_CLEANUP_MARKDOWN.into())
        }
        (Some("tuzo"), _, _) | (None, "tuzo", true) => None,
        _ => attribute_markdown(name),
    }
}

const ARC_CLEANUP_MARKDOWN: &str = "**`[[tuzo::arc_cleanup]]`**\n\n\
Place this attribute before a class's primary `@interface` (in the shared `.htu` for cross-TU use). \
ARC releases that class's strong fields after the existing `dealloc` chain returns, in reverse declaration order. \
The opt-in is not inherited; when multiple classes opt in, cleanup runs base-to-derived.\n\n\
Do not manually release those fields in `dealloc`. Assigning `nil` is allowed to release a field early. \
Raw C handles still need manual cleanup.\n\nRequires the TUIR → LLVM backend with ARC enabled.";

fn attribute_completion(text: &str, position: LspPosition, c23: bool, tuzo: bool) -> Option<Vec<Value>> {
    if !c23 && !tuzo {
        return None;
    }
    let offset = SourceFile::lsp_to_offset(text, position)?;
    let (scope, start, end, qualifier_only) = attribute_context_at(text, offset)?;
    let range = LspRange {
        start: SourceFile::offset_to_lsp(text, start),
        end: SourceFile::offset_to_lsp(text, end),
    };
    let items = attribute_candidates(scope, &text[start..offset], range, qualifier_only, c23, tuzo);
    if items.is_empty() && (!c23 || (scope.is_none() && end == text.len())) {
        return None;
    }
    Some(items)
}

fn attribute_context_at(text: &str, offset: usize) -> Option<(Option<&str>, usize, usize, bool)> {
    let before = &text[..offset];
    let mut mask = None;
    for (second, _) in before.rmatch_indices('[') {
        let first = before[..second].trim_end().len().checked_sub(1);
        let Some(first) = first.filter(|&first| before.as_bytes()[first] == b'[') else {
            continue;
        };
        let base = second + 1;
        let Some((scope, start, end, qualifier_only)) =
            attribute_name_at(&text[base..], offset - base)
        else {
            continue;
        };
        let mask = mask.get_or_insert_with(|| index::code_mask(text));
        if !mask[first] || !mask[second] {
            continue;
        }
        if !mask.get(offset).copied().unwrap_or(false)
            && !mask[offset - 1]
            && !before.ends_with("*/")
        {
            return None;
        }
        return Some((scope, base + start, base + end, qualifier_only));
    }
    None
}

fn attribute_name_at(source: &str, caret: usize) -> Option<(Option<&str>, usize, usize, bool)> {
    use lexer::{Lexer, TokenKind::*};

    let mut lexer = Lexer::new(source);
    let mut token = lexer.next_token();
    let mut scope = None;
    let mut name = None;
    loop {
        if token.kind == Eof || token.start >= caret {
            break;
        }
        match token.kind {
            Identifier | Keyword if name.is_none() => {
                let end = token.start + token.length;
                name = Some((token.start, end.min(caret), end));
                token = lexer.next_token();
            }
            ColonColon if scope.is_none() && name.is_some() => {
                let (start, _, end) = name.take()?;
                scope = Some(&source[start..end]);
                token = lexer.next_token();
            }
            Comma => {
                scope = None;
                name = None;
                token = lexer.next_token();
            }
            LParen if name.is_some() => {
                let mut depth = 1;
                while depth > 0 {
                    token = lexer.next_token();
                    if token.start >= caret || token.kind == Eof {
                        return None;
                    }
                    match token.kind {
                        LParen => depth += 1,
                        RParen => depth -= 1,
                        _ => {}
                    }
                }
                token = lexer.next_token();
                if token.kind != Comma {
                    return None;
                }
            }
            _ => return None,
        }
    }
    let (start, end) = match name {
        Some((_, prefix_end, _)) if prefix_end != caret => return None,
        Some((start, _, end)) => (start, end),
        None if matches!(token.kind, Identifier | Keyword) && token.start == caret => {
            let end = caret + token.length;
            token = lexer.next_token();
            (caret, end)
        }
        None => (caret, caret),
    };
    // A selector after the receiver, even to the right of the caret, rules out attributes.
    let qualifier_only = scope.is_none() && token.kind == ColonColon;
    match token.kind {
        Eof | Comma | LParen => {}
        ColonColon if qualifier_only => {}
        RBracket if matches!(lexer.next_token().kind, RBracket | Eof) => {}
        _ => return None,
    }
    Some((scope, start, end, qualifier_only))
}

fn attribute_candidates(
    scope: Option<&str>,
    prefix: &str,
    range: LspRange,
    qualifier_only: bool,
    c23: bool,
    tuzo: bool,
) -> Vec<Value> {
    // Clang ParseDeclCXX.cpp: TryParseCXX11AttributeIdentifier passes the C23 syntax and scope to completion.
    // Clang SemaCodeComplete.cpp: CodeCompleteAttribute offers spellings for that scope without reinserting it.
    let names: &[&str] = match scope {
        Some("tuzo") if tuzo => &["arc_cleanup"],
        _ if !c23 => &[],
        None => &[
            "deprecated", "fallthrough", "maybe_unused", "nodiscard", "noreturn",
            "reproducible", "unsequenced", "nonnull", "likely", "unlikely", "gnu::", "clang::",
        ],
        Some("gnu" | "__gnu__") => &[
            "alias", "aligned", "always_inline", "cleanup", "cold", "const", "constructor",
            "deprecated", "destructor", "format", "hot", "malloc", "noinline", "nonnull",
            "packed", "pure", "returns_nonnull", "section", "unused", "used", "vector_size",
            "visibility", "warn_unused_result", "weak",
        ],
        Some("clang" | "__clang__") => &[
            "always_inline", "annotate", "availability", "disable_tail_calls", "ext_vector_type",
            "lifetimebound", "musttail", "no_builtin", "noinline", "noescape", "optnone",
            "overloadable", "unsafe_buffer_usage",
        ],
        Some(_) => &[],
    };
    names
        .iter()
        .copied()
        .chain((tuzo && scope.is_none()).then_some(if qualifier_only {
            "tuzo::"
        } else {
            "tuzo::arc_cleanup"
        }))
        .filter(|name| name.starts_with(prefix) && (!qualifier_only || name.ends_with("::")))
        .map(|name| {
            let detail = match scope {
                Some("tuzo") | None if name.ends_with("arc_cleanup") => "Tuzo attribute (requires LLVM and ARC)",
                Some("gnu" | "__gnu__") => "GNU attribute (compiler-dependent)",
                Some(_) => "Clang attribute (compiler-dependent)",
                None if name.ends_with("::") => "attribute namespace",
                None if matches!(name, "nonnull" | "likely" | "unlikely") => "Tuzo attribute spelling",
                None => "C23 attribute",
            };
            let spelling = if qualifier_only { name.trim_end_matches(':') } else { name };
            completion_item(spelling.into(), 14, detail, Some(range))
        })
        .collect()
}

fn module_import_completion<'a>(
    text: &str,
    position: LspPosition,
    roots: impl Iterator<Item = &'a Path>,
) -> Option<Vec<Value>> {
    let offset = SourceFile::lsp_to_offset(text, position)?;
    let start = text[..offset].rfind('\n').map_or(0, |at| at + 1);
    let after_directive = text[start..offset].trim_start().strip_prefix("@import")?;
    if !after_directive.starts_with(char::is_whitespace) {
        return None;
    }
    let prefix = after_directive.trim_start();
    let valid_segment = |segment: &str| {
        segment.starts_with(|ch: char| ch.is_ascii_alphabetic() || ch == '_')
            && segment
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    };
    let (qualifier, partial) = prefix.rsplit_once('.').unwrap_or(("", prefix));
    if (!qualifier.is_empty() && !qualifier.split('.').all(valid_segment))
        || (qualifier.is_empty() && prefix.contains('.'))
        || (!partial.is_empty() && !valid_segment(partial))
    {
        return None;
    }
    let directory = qualifier.replace('.', "/");
    let mut candidates = std::collections::BTreeMap::new();
    for root in roots {
        let map_paths = std::fs::read_dir(root)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("tuzomodmap") && path.is_file())
            .collect::<std::collections::BTreeSet<_>>();
        for path in map_paths {
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            let Ok(map) = cst::parse_module_map(&path, &text) else { continue };
            for module in map.modules {
                let visible = if qualifier.is_empty() {
                    module.full_name
                } else if module.full_name.starts_with(&format!("{qualifier}.")) {
                    module.full_name
                } else {
                    continue;
                };
                let candidate = visible.rsplit('.').next().unwrap_or(visible.as_str());
                if valid_segment(candidate) && candidate.starts_with(partial) {
                    candidates.entry(visible).or_insert((9, "Tuzo module"));
                }
            }
        }
        let Ok(entries) = std::fs::read_dir(root.join(&directory)) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                let Some(name) = path.file_name().and_then(|name| name.to_str()) else { continue };
                if valid_segment(name) && name.starts_with(partial) {
                    let label = if qualifier.is_empty() { name.to_owned() } else { format!("{qualifier}.{name}") };
                    candidates.entry(label).or_insert((19, "Module directory"));
                }
            }
        }
    }
    let end = offset
        + text[offset..]
            .bytes()
            .take_while(|byte| byte.is_ascii_alphanumeric() || matches!(*byte, b'_' | b'.'))
            .count();
    let range = LspRange {
        start: SourceFile::offset_to_lsp(text, offset - prefix.len()),
        end: SourceFile::offset_to_lsp(text, end),
    };
    Some(
        candidates
            .into_iter()
            .map(|(label, (kind, detail))| completion_item(label, kind, detail, Some(range)))
            .collect(),
    )
}

const EMBED_OPTIONS: [(&str, &str); 4] = [
    (
        "limit",
        "Sets the maximum number of bytes read from the resource.",
    ),
    (
        "prefix",
        "Emits these tokens before the bytes of a nonempty resource.",
    ),
    (
        "suffix",
        "Emits these tokens after the bytes of a nonempty resource.",
    ),
    (
        "if_empty",
        "Emits these tokens when the resource supplies zero bytes.",
    ),
];

fn embed_option_context(line: &str, cursor: usize) -> bool {
    use lexer::{Lexer, TokenKind};

    let Some(operand) = line
        .trim_start()
        .strip_prefix('#')
        .map(str::trim_start)
        .and_then(|rest| rest.strip_prefix("embed"))
        .map(str::trim_start)
    else {
        return false;
    };
    let delimiter = match operand.as_bytes().first() {
        Some(b'"') => '"',
        Some(b'<') => '>',
        _ => return false,
    };
    let Some((_, options)) = operand[1..].split_once(delimiter) else {
        return false;
    };
    let start = line.len() - options.len();
    let Some(before) = line.get(start..cursor) else {
        return false;
    };
    let mut lexer = Lexer::new(before);
    let mut depth = 0usize;
    loop {
        match lexer.next_token().kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                depth = depth.saturating_sub(1)
            }
            TokenKind::Eof => return depth == 0,
            _ => {}
        }
    }
}

fn recent_syntax_hover(text: &str, position: LspPosition, c23: bool) -> Option<String> {
    use lexer::{Lexer, TokenKind};

    let offset = SourceFile::lsp_to_offset(text, position)?;
    let start = text[..offset].rfind('\n').map_or(0, |index| index + 1);
    let line = text[start..].lines().next()?;
    let column = offset - start;
    let end = |token: &lexer::Token| token.end_col - 1;
    let mut lexer = Lexer::new(line);
    let head = lexer.next_token();
    if let Some((directive, body)) = line.trim_start().strip_prefix('#').map(|rest| {
        let rest = rest.trim_start();
        let name = rest
            .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
            .next()
            .unwrap_or("");
        (name, &rest[name.len()..])
    }) {
        if c23 && directive == "embed" {
            let directive_end = line.len() - body.len();
            if column < directive_end && column >= line.len() - line.trim_start().len() {
                return Some("**`#embed`**\n\nC23 directive that expands a binary resource into comma-separated byte values. Use `limit`, `prefix`, `suffix`, and `if_empty` to control the expansion.".into());
            }
            let mut tokens = Lexer::new(body);
            loop {
                let token = tokens.next_token();
                if token.kind == TokenKind::Eof {
                    break;
                }
                let start = directive_end + token.start;
                if !(start..start + token.length).contains(&column)
                    || !embed_option_context(line, start)
                {
                    continue;
                }
                let word = token.text(body);
                let canonical = word
                    .strip_prefix("__")
                    .and_then(|name| name.strip_suffix("__"))
                    .unwrap_or(word);
                if tokens.next_token().kind == TokenKind::LParen {
                    if let Some((_, detail)) =
                        EMBED_OPTIONS.iter().find(|(name, _)| *name == canonical)
                    {
                        return Some(format!("**`{word}`**\n\n{detail}"));
                    }
                }
                break;
            }
        }
    }
    if head.text(line) == "async" && (head.start..end(&head)).contains(&column) {
        let rest = line.get(end(&head)..)?;
        if !rest.trim_start().starts_with('^') && index::soft_keyword_token("async", rest).is_some()
        {
            return Some("**`async`**\n\nDeclares a function whose result is obtained with `await`. Use `NPTask blockOn:` to enter async code from a synchronous function.".into());
        }
    }
    let directive = head.text(line);
    if matches!(directive, "@import" | "@package" | "@internal")
        && (head.start..end(&head)).contains(&column)
    {
        return tuzo_keyword_markdown(directive);
    }
    if directive == "@import" {
        let first = lexer.next_token();
        if first.kind == TokenKind::Identifier {
            let mut last_end = end(&first);
            let mut name = first.text(line).to_string();
            while lexer.next_token().kind == TokenKind::Dot {
                let part = lexer.next_token();
                if part.kind != TokenKind::Identifier {
                    break;
                }
                name.push('.');
                name.push_str(part.text(line));
                last_end = end(&part);
            }
            if (first.start..last_end).contains(&column) {
                if directive == "@package" {
                    return Some(format!("**package** `{name}`\n\nPackage names are case-sensitive."));
                }
                return Some(format!(
                    "**module** `{name}`\n\nModule interface is declared by a `.tuzomodmap`; the symbol namespace remains the source file's own `namespace` declaration."
                ));
            }
        }
    }
    let mut lexer = Lexer::new(line);
    let mut previous = lexer.next_token();
    let mut token = lexer.next_token();
    while token.kind != TokenKind::Eof {
        if previous.text(line) == "extern"
            && token.kind == TokenKind::String
            && token.text(line) == "C"
            && (previous.start..=end(&token)).contains(&column)
        {
            return Some("**`extern \"C\"`**\n\nGives non-static functions C language linkage. It applies to one declaration or to a block of declarations.".into());
        }
        if (token.start..end(&token)).contains(&column) {
            let word = word_at(text, position)?;
            let desc = match word.as_str() {
                "async" if async_method_modifier(line, token.start) => {
                    "Declares a method whose result is obtained with `await`. Use `NPTask blockOn:` to enter async code from a synchronous function."
                }
                "direct" | "final" if method_modifier(line, token.start, &word) => {
                    if word == "direct" {
                        "Marks an instance method definition for direct dispatch in the TUIR LLVM pipeline."
                    } else {
                        "Marks an instance or class method declaration that subclasses cannot override with the same selector and method kind."
                    }
                }
                _ if line[..token.start]
                    .rfind("__attribute")
                    .is_some_and(|start| {
                        let prefix = &line[start..token.start];
                        prefix.contains('(') && !prefix.contains(')')
                    }) =>
                {
                    match word.trim_matches('_') {
                        "np_returns_retained" => {
                            "The function returns an owned (+1) Tuzo object reference. Requires the TUIR LLVM pipeline."
                        }
                        "np_returns_not_retained" => {
                            "The function returns a borrowed (+0) Tuzo object reference. Requires the TUIR LLVM pipeline."
                        }
                        _ => return None,
                    }
                }
                _ => return None,
            };
            return Some(format!("**`{word}`**\n\n{desc}"));
        }
        previous = token;
        token = lexer.next_token();
    }
    None
}

fn async_method_modifier(line: &str, start: usize) -> bool {
    let Some(before) = line[..start].trim_start().strip_prefix(['-', '+']) else {
        return false;
    };
    matches!(before.trim(), "" | "final")
        && line[start + "async".len()..].trim_start().starts_with('(')
}

pub(crate) fn method_modifier(line: &str, start: usize, word: &str) -> bool {
    if word == "async" {
        return async_method_modifier(line, start);
    }
    if !matches!(word, "direct" | "final") {
        return false;
    }
    let before = line[..start].trim_start();
    let after = line[start + word.len()..].trim_start();
    let Some(method) = before.strip_prefix(['-', '+']) else {
        return false;
    };
    if word == "final" {
        return method.trim().is_empty()
            && (after.starts_with('(')
                || after.strip_prefix("async").is_some_and(|rest| rest.trim_start().starts_with('(')));
    }
    if !method.trim_start().starts_with('(') {
        return false;
    }
    before
        .trim_end()
        .chars()
        .last()
        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        && (after.is_empty() || after.starts_with([';', '{']))
}

fn attribute_markdown(word: &str) -> Option<String> {
    let (name, desc) = match word {
        "gnu" | "clang" => (
            word,
            "attribute namespace: names after `::` are that compiler's attributes",
        ),
        "deprecated" => (
            "deprecated",
            "the function, type, or object is deprecated — a use may warn (C23 6.7.12.2)",
        ),
        "nodiscard" => (
            "nodiscard",
            "a discarded return value should warn (C23 6.7.12.3)",
        ),
        "maybe_unused" => (
            "maybe_unused",
            "suppresses unused-entity warnings (C23 6.7.12.4)",
        ),
        "noreturn" => (
            "noreturn",
            "the function does not return to its caller (C23 6.7.12.5)",
        ),
        "fallthrough" => (
            "fallthrough",
            "an intentional switch fallthrough (C23 6.7.12.6)",
        ),
        "nonnull" => (
            "nonnull",
            "the listed parameters must not be null (C23 6.7.12.7)",
        ),
        "likely" | "unlikely" => (
            word,
            "branch-probability hint on an if/switch label (C23 6.7.12.8)",
        ),
        "unsequenced" => (
            "unsequenced",
            "the function is stateless and side-effect free (C23 6.7.12.9)",
        ),
        "reproducible" => (
            "reproducible",
            "the function is stateless and side-effect free, and its result's bits are deterministic (C23 6.7.12.10)",
        ),
        "packed" => (
            "packed",
            "GNU `packed`: no padding between the members of a struct/union",
        ),
        "aligned" => (
            "aligned",
            "GNU `aligned`: raises an object's or member's alignment",
        ),
        _ => return None,
    };
    Some(format!("**`{name}`**\n\n{desc}"))
}

/// Tuzo keyword cards for the `@` family (clangd shows nothing there; the
/// language server should at least say what the construct is).
fn tuzo_keyword_markdown(word: &str) -> Option<String> {
    let (name, desc) = match word {
        "@interface" => (
            "@interface",
            "class/protocol declaration: methods, ivars, properties; members are implemented in @implementation",
        ),
        "@implementation" => (
            "@implementation",
            "class implementation: method bodies live here; may be split from @interface across files (the owner TU holds the metadata)",
        ),
        "@property" => (
            "@property",
            "declares a property — generates accessors and an ivar",
        ),
        "@protocol" => (
            "@protocol",
            "protocol: a method contract; classes conform with <P>",
        ),
        "@class" => ("@class", "forward declaration: names only, no layout"),
        "@end" => ("@end", "closes a class/protocol/implementation block"),
        "@try" => ("@try", "exception try block; pairs with @catch / @finally"),
        "@catch" => ("@catch", "catches an object thrown with @throw"),
        "@finally" => (
            "@finally",
            "cleanup that runs whether or not an exception was thrown",
        ),
        "@throw" => ("@throw", "throws an exception object"),
        "@selector" => ("@selector", "compiles a message name into a SEL"),
        "@autoreleasepool" => ("@autoreleasepool", "autoreleasepool scope"),
        "@synchronized" => ("@synchronized", "mutex scope"),
        "@import" => (
            "@import",
            "Makes a named module's public interface available. The module and package boundaries come from a `.tuzomodmap`; the imported declarations keep their source namespaces.",
        ),
        "@namespace" => (
            "@namespace",
            "namespace: declarations inside get a qualified prefix",
        ),
        "@using" => (
            "@using",
            "imports a fully-qualified name under a short name",
        ),
        "@public" => ("@public", "ivar visibility: accessible from anywhere"),
        "@internal" => (
            "@internal",
            "Object ivars and instance or class methods are visible across source files in the same module only. Module identity comes from the `.tuzomodmap` that assigns each file."
        ),
        "@package" => (
            "@package",
            "As an ivar or method access label, `@package` permits callers from modules assigned to the same case-sensitive package by a `.tuzomodmap`. Package identity is not declared in the source file."
        ),
        "@private" => ("@private", "ivar visibility: this class only"),
        "@protected" => ("@protected", "ivar visibility: this class and subclasses"),
        "auto" => (
            "auto",
            "With an explicit type, `auto` is a storage-class specifier. In an inferred declaration, the initializer determines the object's type; in Tuzo, return expressions can also determine a function or method's result type.",
        ),
        "NPTask" => (
            "NPTask",
            "task-handle type — the value `[NPTask spawn:…]` returns and `[NPTask blockOn:…]` waits on",
        ),
        "spawn" => (
            "+[NPTask spawn:]",
            "creates a task from an `async` block; the handle is an `NPTask<…>`",
        ),
        "blockOn" => (
            "+[NPTask blockOn:]",
            "runs an `async` block to completion and returns its value — the sync bridge",
        ),
        _ => return None,
    };
    Some(format!("**`{name}`**\n\n{desc}"))
}

/// Markdown hover: what the declaration is, its own source text, and where it
/// lives. `declarations` is how many the name resolved to, so a selector with a
/// declaration and an implementation says so instead of hiding one.
fn hover_markdown(
    location: &Location,
    declarations: usize,
    signature: Option<&index::Signature>,
    resolve: &dyn Fn(&str) -> Option<String>,
) -> String {
    let method_detail = location.kind == index::kind::METHOD
        && (location.detail == format!("+ {}", location.name)
            || location.detail == format!("- {}", location.name));
    let mut markdown = format!("**{}** `{}`", kind_name_for(location), location.name);
    if !location.detail.is_empty() && location.detail != location.name && !method_detail {
        markdown.push_str(&format!(" · {}", location.detail));
    }
    markdown.push('\n');
    // clangd spells the free function's return type and parameters out; the
    // signature already carries both (label `ret name(p1, p2)`).
    if let Some(sig) = signature {
        if let Some(ret) = sig
            .label
            .find(&format!(" {}(", location.name))
            .map(|i| sig.label[..i].trim())
            .filter(|ret| !ret.is_empty())
        {
            markdown.push_str(&format!("\n→ {ret}\n"));
        }
        if !sig.parameters.is_empty() {
            markdown.push_str("\nParameters:");
            for param in &sig.parameters {
                markdown.push_str(&format!("\n• `{param}`"));
            }
            markdown.push('\n');
        }
    }
    if let Some(container) = &location.container {
        markdown.push_str(&format!("in `{container}`\n"));
    }
    if let Some(text) = resolve(&location.path) {
        if let Some(snippet) = declaration_text(&text, location.range) {
            markdown.push_str(&format!("\n```tuzo\n{snippet}\n```\n"));
        }
    }
    markdown.push_str(&format!(
        "\n_Declared in {}:{}_",
        display_path(&location.path),
        location.range.start.line + 1
    ));
    if declarations > 1 {
        markdown.push_str(&format!(" · _{declarations} declarations_"));
    }
    markdown
}

/// The directory lines between cc's `#include <...>` banner and its end
/// marker; the `(framework directory)` annotation is stripped (the directory
/// is real, the suffix is cc's prose).
fn parse_cc_search_list(text: &str) -> Vec<String> {
    let mut dirs = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        if line.starts_with("#include <...> search starts here:") {
            inside = true;
            continue;
        }
        if line.starts_with("End of search list.") {
            break;
        }
        if inside {
            let dir = line.trim();
            let dir = dir.strip_suffix(" (framework directory)").unwrap_or(dir);
            if !dir.is_empty() {
                dirs.push(dir.to_string());
            }
        }
    }
    dirs
}

/// The C driver's system include directories, probed once per process —
/// clangd's own trick for knowing where `stdio.h` lives. Display-layer only:
/// documentLink and the header hover resolve C headers through these, while
/// the analysis never parses passthrough C headers, so nothing here enters
/// the pipeline's search path.
fn system_include_dirs() -> &'static [String] {
    static DIRS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    DIRS.get_or_init(|| {
        let Ok(output) = std::process::Command::new("cc")
            .args(["-E", "-xc", "-", "-v"])
            .stdin(std::process::Stdio::null())
            .output()
        else {
            return Vec::new();
        };
        parse_cc_search_list(&String::from_utf8_lossy(&output.stderr))
    })
}

/// The `<...>` / `"..."` span of an `#include`/`#import` line: byte offsets of
/// the opening bracket and one past the closer, plus the raw path. Include
/// lines are ASCII, so the offsets double as UTF-16 columns.
fn include_span(line: &str) -> Option<(usize, usize, String)> {
    let trimmed = line.trim_start();
    if !trimmed.starts_with('#') {
        return None;
    }
    let after_hash = trimmed[1..].trim_start();
    let keyword: String = after_hash
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect();
    if keyword != "include" && keyword != "import" {
        return None;
    }
    let kw_start = line.len() - after_hash.len();
    let after_kw = &line[kw_start + keyword.len()..];
    let open_rel = after_kw.find(|c| c == '<' || c == '"')?;
    let open = kw_start + keyword.len() + open_rel;
    let close = open + 1 + line[open + 1..].find(|c| c == '>' || c == '"')?;
    Some((open, close + 1, line[open + 1..close].to_string()))
}

/// clangd-parity card for an `#include`/`#import` path: what kind of header it
/// is and how the build treats it. Nothing else answers on a preprocessor
/// line — the path is not a symbol — so hovering `stdio.h` used to say nothing.
fn header_hover_markdown(text: &str, position: LspPosition) -> Option<String> {
    let line = text.lines().nth(position.line as usize)?;
    let (open, end, path) = include_span(line)?;
    // The cursor may sit on the path or either bracket.
    let col = position.character as usize;
    if col < open || col >= end {
        return None;
    }
    if path.is_empty() {
        return None;
    }
    let kind_word = if path.ends_with(".htu") || path.ends_with(".tuzo") {
        "Tuzo header — inlined by the preprocessor from the `#import` search path"
    } else {
        "C header — passed through to the C compiler; tuzoc does not parse C headers"
    };
    let mut markdown = format!("**header** `{path}`\n\n{kind_word}");
    markdown.push_str(&format!("\n\n```tuzo\n{}\n```", line.trim()));
    Some(markdown)
}

/// clangd-parity card for a struct/union (or class ivar) field under the
/// cursor: what it is, its type and computed size/alignment, and its own
/// declaration line. All English, matching the other hover cards.
fn field_hover_markdown(
    index: &index::SymbolIndex,
    fref: &index::FieldRef,
    name: &str,
    resolve: &dyn Fn(&str) -> Option<String>,
) -> Option<String> {
    let layout = index.layouts.get(&fref.struct_name)?;
    let field = layout.fields.iter().find(|f| f.name == name)?;
    let kind_word = if fref.is_union { "union" } else { "struct" };
    let mut markdown = format!("**field** `{name}` · in `{kind_word} {}`", fref.struct_name);
    markdown.push_str(&format!("\n\nType: {}", field.type_spelling));
    if field.size > 0 {
        let mut line = format!("Size: {}", layout::field_size_text(field));
        if field.bit_width.is_none() && field.alignment > 0 {
            line.push_str(&format!(", alignment {} bytes", field.alignment));
        }
        markdown.push_str(&format!("\n{line}"));
    }
    if let Some(text) = resolve(&fref.path) {
        if let Some(decl) = text
            .lines()
            .nth(fref.line.saturating_sub(1) as usize)
            .map(str::trim)
            .filter(|d| !d.is_empty())
        {
            markdown.push_str(&format!("\n\n```tuzo\n{decl}\n```"));
        }
    }
    markdown.push_str(&format!(
        "\n\n_Declared in {}:{}_\n",
        display_path(&fref.path),
        fref.line
    ));
    Some(markdown)
}

/// Card for a field *use* whose declaration line could not be read (a
/// typedef'd aggregate in a file the server never opened): names the member,
/// its host and its type — and says nothing about size rather than inventing
/// one.
fn member_use_markdown(member: &index::MemberUse, name: &str) -> String {
    let kind_word = if member.is_union { "union" } else { "struct" };
    let mut markdown = format!(
        "**field** `{name}` · in `{kind_word} {}`",
        member.struct_name
    );
    if !member.type_spelling.is_empty() {
        markdown.push_str(&format!("\n\nType: {}", member.type_spelling));
    }
    markdown.push('\n');
    markdown
}

/// clangd-parity layout card for a struct/union/typedef symbol: title line,
/// then "Size: N bytes, alignment M bytes" and the per-field offset table —
/// all English (the cards must read like clangd's, not carry prose). The
/// declaration snippet stays, because it is what makes the card recognizable.
fn hover_markdown_with_layout(
    location: &Location,
    layout: Option<&layout::StructLayout>,
    aliased: Option<&String>,
    resolve: &dyn Fn(&str) -> Option<String>,
) -> String {
    let kind_word = if location.detail == "union" {
        "union"
    } else {
        "struct"
    };
    let mut markdown = format!("**{kind_word}** `{}`", location.name);
    markdown.push_str("\n\n");
    if let Some(l) = layout {
        markdown.push_str(&layout::hover_body(l));
        markdown.push_str("\n\n");
    } else if let Some(target) = aliased {
        markdown.push_str(&format!("typedef — aliases `{target}`\n\n"));
    }
    if let Some(text) = resolve(&location.path) {
        if let Some(snippet) = declaration_text(&text, location.range) {
            markdown.push_str(&format!("```tuzo\n{snippet}\n```\n"));
        }
    }
    markdown.push_str(&format!(
        "\n_Declared in {}:{}_",
        display_path(&location.path),
        location.range.start.line + 1
    ));
    markdown
}

/// The declaration's own lines, so a hover shows the signature rather than only
/// a name. Capped so a whole class body cannot flood the popup.
fn declaration_text(text: &str, range: LspRange) -> Option<String> {
    const MAX_LINES: u32 = 10;
    let start = range.start.line;
    let end = range.end.line.min(start + MAX_LINES - 1);
    let mut lines: Vec<&str> = Vec::new();
    for line in text.lines().skip(start as usize) {
        if lines.len() as u32 > end - start {
            break;
        }
        lines.push(line);
    }
    if lines.is_empty() {
        return None;
    }
    Some(lines.join("\n"))
}

/// Path as a reader wants it: relative to the server's working directory (the
/// workspace root) when it is inside it, absolute otherwise.
fn display_path(path: &str) -> String {
    std::env::current_dir()
        .ok()
        .and_then(|cwd| {
            Path::new(path)
                .strip_prefix(&cwd)
                .ok()
                .map(|relative| relative.to_string_lossy().to_string())
        })
        .unwrap_or_else(|| path.to_string())
}

/// Human word for an LSP symbol kind (the numbers in [`index::kind`]).
fn kind_name(kind: u8) -> &'static str {
    match kind {
        index::kind::NAMESPACE => "namespace",
        index::kind::CLASS => "class",
        index::kind::METHOD => "method",
        index::kind::PROPERTY => "property",
        index::kind::FIELD => "instance variable",
        index::kind::ENUM => "enum",
        index::kind::INTERFACE => "protocol",
        index::kind::FUNCTION => "function",
        index::kind::VARIABLE => "variable",
        index::kind::STRUCT => "struct",
        _ => "declaration",
    }
}

/// The hover card's kind word. [`kind_name`] alone cannot separate a class
/// method from an instance one — both index as [`index::kind::METHOD`]. What
/// does separate them is the declaration marker a method's `detail` carries
/// (`+ make` / `- run`), which is the `+`/`-` the source itself is written
/// with. A method entry without that marker keeps the plain word.
fn kind_name_for(location: &Location) -> &'static str {
    if location.kind != index::kind::METHOD {
        return kind_name(location.kind);
    }
    if location.detail.starts_with("struct value method") {
        return "value-method";
    }
    match location.detail.chars().next() {
        Some('+') => "class-method",
        Some('-') => "instance-method",
        _ => "method",
    }
}

fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// Diagnostics without the `-Wall` unused family.
///
/// `analyze_for_editor` enables the wall family (an editor has no flags to
/// pass), so a test fixture that deliberately declares a local it never reads
/// now carries that warning. Assertions about symbols, sends and references
/// read through this filter; the warning's own editor shape is covered by
/// `the_editor_reports_the_unused_family`.
#[cfg(test)]
pub(crate) fn non_unused_diagnostics(produced: &[Value]) -> Vec<Value> {
    produced
        .iter()
        .filter(|d| {
            let msg = d["message"].as_str().unwrap_or("");
            !(msg.starts_with("Unused ") || msg.contains("set but not used"))
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::ReceiverInfo;
    use crate::index::selector_part_matches;

    /// Timing probe for the large generated-C regression: times the three
    /// LSP-path components (front end, per-diagnostic JSON, index build) on
    /// a 22k-line file. Skips when the file is absent.
    #[test]
    fn timing_breakdown_large_c() {
        // 22k lines of generated C drive deep recursive-descent parsing, and a
        // debug build's frames are large enough that the harness's default 2 MB
        // test-thread stack overflows. Run the probe on an explicit stack; the
        // production path parses on the main thread, whose stack is comparable.
        std::thread::Builder::new()
            .stack_size(64 * 1024 * 1024)
            .spawn(timing_breakdown_large_c_body)
            .expect("spawn timing thread")
            .join()
            .expect("timing thread panicked");
    }

    /// A deterministic, self-contained stand-in for tuzo-generated C: functions
    /// whose bodies carry the vtable-dispatch statement expressions and cast
    /// chains the LSP path must project. Sized by `functions` (≈5 lines each),
    /// so the timing guard needs no /tmp fixture and runs in every checkout.
    fn synthetic_generated_c(functions: usize) -> String {
        let mut s = String::with_capacity(functions * 260);
        s.push_str("typedef struct NPObject NPObject;\n");
        s.push_str("struct NPObject { int tag; int flags; };\n");
        // A struct plus a small function per step: the symbol index gets one node
        // per declaration and per field, so the projection runs as often as it
        // would on a real generated TU of the same size.
        for i in 0..functions {
            s.push_str(&format!(
                "struct Synth{i} {{ int a; int b; }};\n\
                 static int tuzo_synth_{i}(NPObject * o, int a, int b) {{\n    \
                 int t = o->tag + a * b + {i};\n    \
                 if (t > {i}) {{ t = t - a; }}\n    \
                 return t;\n}}\n"
            ));
        }
        s
    }

    fn timing_breakdown_large_c_body() {
        // ~14k lines (2000 × 7) — the size of a real generated translation unit,
        // enough that an O(n²) projection would show up as seconds.
        let text = synthetic_generated_c(2000);
        let path = "/tmp/synth_generated.c";
        let mut pipeline = Pipeline::new();
        let t0 = std::time::Instant::now();
        let analysis = pipeline.analyze_document(&text, path);
        let t1 = std::time::Instant::now();
        let resolve = |other: &str| -> Option<String> {
            if other == path {
                Some(text.clone())
            } else {
                std::fs::read_to_string(other).ok()
            }
        };
        let _diags: Vec<_> = analysis
            .diagnostics
            .iter()
            .map(|d| diagnostic_to_json(d, path, &text, &analysis.source_map, &resolve))
            .collect();
        let t2 = std::time::Instant::now();
        let index = match &analysis.ast {
            Some(ast) => SymbolIndex::build(ast, &analysis.source_map, &resolve, path),
            None => SymbolIndex::default(),
        };
        let t3 = std::time::Instant::now();
        let _ = index; // kept: build is the measured work, not the result
        eprintln!(
            "analyze={:?} (diags={}) diag_json={:?} index_build={:?}",
            t1 - t0,
            analysis.diagnostics.len(),
            t2 - t1,
            t3 - t2
        );
        // The editor must stay responsive: the whole LSP path for a 20k-line
        // file stays well under the quiet-period feel of a stuck window.
        assert!(
            t3 - t0 < std::time::Duration::from_secs(8),
            "LSP path too slow"
        );
    }

    fn no_open_files() -> impl Fn(&str) -> Option<String> {
        |_: &str| None
    }

    #[test]
    fn uri_round_trip_keeps_spaces() {
        let path = "/tmp/a b/ç.tuzo";
        let uri = path_to_uri(path);
        assert_eq!(uri, "file:///tmp/a%20b/%C3%A7.tuzo");
        assert_eq!(uri_to_path(&uri).as_deref(), Some(path));
        assert!(uri_to_path("https://example.com/x").is_none());
    }

    #[test]
    fn diagnostic_columns_project_through_utf16() {
        // Bytes: `let a = ` 8, `"` 1, `h` 1, `é` 2, `llo ` 4, `中` 3, `文` 3,
        // `"` 1, `;` 1. The closing quote is 1-based byte column 23, which is
        // UTF-16 code unit 17 (é, 中 and 文 are one unit each despite 2–3 bytes).
        let text = "let a = \"héllo 中文\";";
        let mut d = Diagnostic::error("/x.tuzo", 1, 23, "example");
        d.end_col = Some(24);
        let json = diagnostic_to_json(&d, "/x.tuzo", text, &SourceMap::default(), &no_open_files());
        assert_eq!(json["range"]["start"], json!({"line": 0, "character": 17}));
        assert_eq!(json["range"]["end"], json!({"line": 0, "character": 18}));
        assert_eq!(json["severity"], 1);
        assert_eq!(json["source"], "tuzo");
        // The editor sentence-cases the first letter; see
        // `editor_messages_are_sentence_cased` for the CLI side.
        assert_eq!(json["message"], "Example");
    }

    #[test]
    fn file_wide_diagnostic_stays_at_the_origin() {
        // A preprocessor failure: no file, no line. LSP gets a zero-width range
        // at the start of the document rather than a fabricated column.
        let d = Diagnostic::error("", 0, 0, "boom");
        assert!(d.to_source_span().is_synthetic());
        let json = diagnostic_to_json(
            &d,
            "/x.tuzo",
            "let x = 1;\n",
            &SourceMap::default(),
            &no_open_files(),
        );
        assert_eq!(json["range"]["start"], json!({"line": 0, "character": 0}));
        assert_eq!(json["range"]["end"], json!({"line": 0, "character": 0}));
    }

    #[test]
    fn module_map_diagnostics_use_module_map_syntax() {
        let path = "/tmp/tuzo_lsp_unit/Game.tuzomodmap";
        let text = "package Game {\n    module Core {\n        header \"Core.htu\"\n        source \"Core.tuzo\"\n        export *\n    }\n}\n";
        assert!(diagnostics_for(path, text, &[], &no_open_files()).is_empty());

        let invalid = "package Game { module Core { header \"Core.htu\"; } }\n";
        let diagnostics = diagnostics_for(path, invalid, &[], &no_open_files());
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert!(diagnostics[0]["message"].as_str().unwrap().contains("Unknown module-map declaration"));
    }

    #[test]
    fn a_parse_error_becomes_a_diagnostic_with_a_position() {
        // Same program the CLI test uses: the missing `;` belongs between `0`
        // and `}`, and the caret sits at the INSERTION POINT (previous's
        // end, LSP character 25) — clang's `expected ';'` carets the spot
        // the fix-it would insert at (`1:26`, measured), not the offending
        // `}`. Same rule `f(1;` already followed, where the two coincide.
        let path = "/tmp/tuzo_lsp_unit/parse_err.tuzo";
        let text = "int main(void) { return 0 }\n";
        let diags = diagnostics_for(path, text, &[], &no_open_files());
        assert!(!diags.is_empty(), "expected a parse diagnostic, got none");
        let first = &diags[0];
        assert_eq!(first["severity"], 1);
        assert_eq!(first["range"]["start"], json!({"line": 0, "character": 25}));
        assert!(
            first["message"].as_str().unwrap().contains("Expected ';'"),
            "unexpected message: {}",
            first["message"]
        );
    }

    #[test]
    fn a_clean_program_has_no_diagnostics() {
        let diags = diagnostics_for(
            "/tmp/tuzo_lsp_unit/ok.tuzo",
            "int main(void) { return 0; }\n",
            &[],
            &no_open_files(),
        );
        assert!(diags.is_empty(), "expected no diagnostics, got {diags:?}");
    }

    #[test]
    fn deprecated_declarations_and_uses_carry_the_deprecated_tag() {
        // The editor renders LSP's `Deprecated` tag (2) as a strikethrough,
        // the way clangd shows a deprecated entity and its uses.
        let path = "/tmp/tuzo_lsp_unit/deprecated.tuzo";
        let text = "\
[[deprecated]] typedef int OldWidth;
[[deprecated(\"use add\")]] static int legacy_double(int v) { return v * 2; }
int main(void) {
    OldWidth box = 1;
    return legacy_double(box);
}
";
        let diags = diagnostics_for(path, text, &[], &no_open_files());
        let tagged: Vec<&Value> = diags
            .iter()
            .filter(|diagnostic| diagnostic["tags"] == json!([2]))
            .collect();
        assert_eq!(tagged.len(), 4, "declaration and use for each: {diags:?}");

        let column = |line: u64, name: &str| {
            let text = text.lines().nth(line as usize).expect("line in fixture");
            json!({"line": line, "character": text.find(name).expect("name on line") as u64})
        };
        for diagnostic in &tagged {
            let line = diagnostic["range"]["start"]["line"].as_u64().unwrap();
            let name = if line == 0 || line == 3 {
                "OldWidth"
            } else {
                "legacy_double"
            };
            assert_eq!(
                diagnostic["range"]["start"],
                column(line, name),
                "{diagnostic:?}"
            );
            assert_eq!(diagnostic["source"], "tuzo");
        }

        let declaration = tagged
            .iter()
            .find(|d| d["range"]["start"]["line"] == 0)
            .unwrap();
        assert_eq!(
            declaration["severity"], 4,
            "a hint draws only the strikethrough: {declaration:?}"
        );
        assert_eq!(declaration["message"], "'OldWidth' is deprecated");

        let typedef_use = tagged
            .iter()
            .find(|d| d["range"]["start"]["line"] == 3)
            .unwrap();
        assert_eq!(
            typedef_use["severity"], 4,
            "a use is a hint too — a warning would add a squiggly underline: {typedef_use:?}"
        );
        assert_eq!(typedef_use["message"], "'OldWidth' is deprecated");

        let call = tagged
            .iter()
            .find(|d| d["range"]["start"]["line"] == 4)
            .unwrap();
        assert_eq!(
            call["message"], "'legacy_double' is deprecated: use add",
            "the attribute's message travels with the diagnostic"
        );
    }

    #[test]
    fn a_gnu_deprecated_attribute_is_honored() {
        let path = "/tmp/tuzo_lsp_unit/gnu_deprecated.tuzo";
        let text = "\
__attribute__((deprecated)) int old_api(void) { return 1; }
int main(void) { return old_api(); }
";
        let diags = diagnostics_for(path, text, &[], &no_open_files());
        let tagged: Vec<&Value> = diags
            .iter()
            .filter(|diagnostic| diagnostic["tags"] == json!([2]))
            .collect();
        assert_eq!(tagged.len(), 2, "declaration and call: {diags:?}");
        assert!(
            tagged
                .iter()
                .all(|diagnostic| diagnostic["message"] == "'old_api' is deprecated")
        );
    }

    #[test]
    fn initialize_then_didopen_publishes_diagnostics() {
        let mut server = Server::new(AnalysisOptions::default());
        server.quiet_period = Duration::ZERO;
        let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}});
        let out = server.handle(&init);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["id"], 1);
        assert_eq!(out[0]["result"]["capabilities"]["textDocumentSync"], 1);

        let uri = path_to_uri("/tmp/tuzo_lsp_unit/session.tuzo");
        let open = json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri,
                "languageId": "tuzo",
                "version": 1,
                "text": "int main(void) { return 0 }\n",
            }},
        });
        let out = server.handle(&open);
        assert_eq!(out.len(), 2, "diagnostics plus the tokens refresh: {out:?}");
        assert_eq!(out[0]["method"], "textDocument/publishDiagnostics");
        assert_eq!(out[0]["params"]["uri"], uri);
        assert!(
            !out[0]["params"]["diagnostics"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(out[1]["method"], "workspace/semanticTokens/refresh");

        // A clean edit clears them — the edit itself publishes nothing, the
        // next message runs the deferred analysis (full sync: whole buffer
        // replaces the old).
        let out = server.handle(&json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didChange",
            "params": {
                "textDocument": { "uri": uri, "version": 2 },
                "contentChanges": [{ "text": "int main(void) { return 0; }\n" }],
            },
        }));
        assert!(out.is_empty(), "an edit alone publishes nothing: {out:?}");
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 3, "method": "textDocument/documentSymbol",
            "params": { "textDocument": { "uri": uri } },
        }));
        assert_eq!(out[0]["method"], "textDocument/publishDiagnostics");
        assert_eq!(out[0]["params"]["diagnostics"], json!([]));
        assert_eq!(out[1]["method"], "workspace/semanticTokens/refresh");
        assert_eq!(out[2]["id"], 3);

        let shutdown = json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"});
        let out = server.handle(&shutdown);
        assert!(out[0]["result"].is_null());
        assert!(server.shutdown_received());

        let close = json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didClose",
            "params": { "textDocument": { "uri": uri } },
        });
        let out = server.handle(&close);
        assert_eq!(out[0]["params"]["diagnostics"], json!([]));
    }

    #[test]
    fn capabilities_satisfy_strict_lsp_types() {
        // A strict client deserializes the `initialize` response into typed
        // structs and rejects the whole thing on a shape violation. Zed did
        // exactly that over `documentLinkProvider: true` (the spec types it as
        // `DocumentLinkOptions`), which silently disabled every feature there
        // while VS Code's lenient client hid the mistake.
        let mut server = Server::new(AnalysisOptions::default());
        server.quiet_period = Duration::ZERO;
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {},
        }));
        let capabilities = out[0]["result"]["capabilities"].clone();
        if let Err(error) =
            serde_json::from_value::<lsp_types::ServerCapabilities>(capabilities.clone())
        {
            panic!("capabilities rejected by lsp-types ({error}):\n{capabilities}");
        }
    }

    /// Drive one request and return its `result` (the response carrying `id`).
    fn request_result(server: &mut Server, id: u64, method: &str, params: Value) -> Value {
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": id, "method": method, "params": params,
        }));
        out.into_iter()
            .find(|message| message["id"] == json!(id))
            .unwrap_or_else(|| panic!("no response for {method}"))["result"]
            .clone()
    }

    #[test]
    fn every_response_satisfies_strict_lsp_types() {
        // Zed deserializes every result into typed structs, so a shape the
        // spec does not allow fails the feature (or the whole server) there
        // while a lenient client hides it. The capabilities bug that killed
        // Zed's session was exactly this class; this test walks the rest of
        // the surface through `lsp-types` so the next one is caught here.
        let include = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../include");
        let mut server = Server::new(AnalysisOptions {
            search_dirs: vec![include.to_string_lossy().to_string()],
            ..AnalysisOptions::default()
        });
        server.quiet_period = Duration::ZERO;

        let uri = path_to_uri("/tmp/tuzo_lsp_unit/shapes.tuzo");
        let text = "\
#import <Foundation/Foundation.htu>
static int add(int a, int b) { return a + b; }
int use(void) { return add(1, 2); }
";
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": text,
            }},
        }));

        let doc = || json!({ "textDocument": { "uri": uri } });
        let at = |line: u32, character: u32| json!({ "line": line, "character": character });

        // capabilities
        let init = request_result(&mut server, 1, "initialize", json!({ "capabilities": {} }));
        if let Err(error) =
            serde_json::from_value::<lsp_types::ServerCapabilities>(init["capabilities"].clone())
        {
            panic!("capabilities rejected by lsp-types: {error}");
        }

        // hover — on the `add` call.
        let hover: Option<lsp_types::Hover> = serde_json::from_value(request_result(
            &mut server,
            2,
            "textDocument/hover",
            json!({ "textDocument": { "uri": uri }, "position": at(2, 25) }),
        ))
        .expect("hover shape");
        assert!(hover.is_some(), "hover should answer on a call");

        // inlay hints — the whole document.
        let hints: Vec<lsp_types::InlayHint> = serde_json::from_value(request_result(
            &mut server,
            3,
            "textDocument/inlayHint",
            json!({ "textDocument": { "uri": uri },
                    "range": { "start": at(0, 0), "end": at(4, 0) } }),
        ))
        .expect("inlayHint shape");
        assert!(!hints.is_empty(), "expected type hints for `add`");

        // document symbols
        let symbols: lsp_types::DocumentSymbolResponse = serde_json::from_value(request_result(
            &mut server,
            4,
            "textDocument/documentSymbol",
            doc(),
        ))
        .expect("documentSymbol shape");
        let symbol_count = match symbols {
            lsp_types::DocumentSymbolResponse::Nested(symbols) => symbols.len(),
            lsp_types::DocumentSymbolResponse::Flat(symbols) => symbols.len(),
        };
        assert!(symbol_count > 0, "expected at least `add`");

        // definition / references — on the `add` declaration.
        let _: Option<lsp_types::GotoDefinitionResponse> = serde_json::from_value(request_result(
            &mut server,
            5,
            "textDocument/definition",
            json!({ "textDocument": { "uri": uri }, "position": at(1, 11) }),
        ))
        .expect("definition shape");
        let _: Option<Vec<lsp_types::Location>> = serde_json::from_value(request_result(
            &mut server,
            6,
            "textDocument/references",
            json!({ "textDocument": { "uri": uri }, "position": at(1, 11),
                    "context": { "includeDeclaration": true } }),
        ))
        .expect("references shape");

        // completion — inside the call's argument list.
        let _: Option<lsp_types::CompletionResponse> = serde_json::from_value(request_result(
            &mut server,
            7,
            "textDocument/completion",
            json!({ "textDocument": { "uri": uri }, "position": at(2, 29) }),
        ))
        .expect("completion shape");

        // signature help — after `add(`.
        let _: Option<lsp_types::SignatureHelp> = serde_json::from_value(request_result(
            &mut server,
            8,
            "textDocument/signatureHelp",
            json!({ "textDocument": { "uri": uri }, "position": at(2, 29) }),
        ))
        .expect("signatureHelp shape");

        // rename — prepare plus the edit itself.
        let _: Option<lsp_types::PrepareRenameResponse> = serde_json::from_value(request_result(
            &mut server,
            9,
            "textDocument/prepareRename",
            json!({ "textDocument": { "uri": uri }, "position": at(1, 11) }),
        ))
        .expect("prepareRename shape");
        let _: Option<lsp_types::WorkspaceEdit> = serde_json::from_value(request_result(
            &mut server,
            10,
            "textDocument/rename",
            json!({ "textDocument": { "uri": uri }, "position": at(1, 11), "newName": "sum" }),
        ))
        .expect("rename shape");

        // document links, formatting, semantic tokens.
        let _: Option<Vec<lsp_types::DocumentLink>> = serde_json::from_value(request_result(
            &mut server,
            11,
            "textDocument/documentLink",
            doc(),
        ))
        .expect("documentLink shape");
        let _: Option<Vec<lsp_types::TextEdit>> = serde_json::from_value(request_result(
            &mut server,
            12,
            "textDocument/formatting",
            json!({ "textDocument": { "uri": uri },
                    "options": { "tabSize": 4, "insertSpaces": true } }),
        ))
        .expect("formatting shape");
        let _: Option<lsp_types::SemanticTokens> = serde_json::from_value(request_result(
            &mut server,
            13,
            "textDocument/semanticTokens/full",
            doc(),
        ))
        .expect("semanticTokens shape");
    }

    #[test]
    fn inlay_hints_advertised_and_answered_for_free_calls() {
        let mut server = Server::new(AnalysisOptions::default());
        server.quiet_period = Duration::ZERO;
        let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}});
        let out = server.handle(&init);
        assert!(
            out[0]["result"]["capabilities"]
                .get("inlayHintProvider")
                .is_some(),
            "inlayHintProvider capability missing: {out:?}"
        );

        let uri = path_to_uri("/tmp/tuzo_lsp_unit/inlay.tuzo");
        let text =
            "int add(int a, int b) { return a + b; }\nint main(void) { return add(1, 2); }\n";
        let open = json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri,
                "languageId": "tuzo",
                "version": 1,
                "text": text,
            }},
        });
        server.handle(&open);

        let request = json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "textDocument/inlayHint",
            "params": { "textDocument": { "uri": uri } },
        });
        let out = server.handle(&request);
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0]["id"], 2);
        // Parameter hints only — the use-site type hints (kind 1) have their
        // own tests.
        let hints_all = out[0]["result"].as_array().expect("inlay array");
        let hints: Vec<_> = hints_all.iter().filter(|h| h["kind"] == 2).collect();
        assert_eq!(hints.len(), 2, "{hints:?}");
        // `kind` 2 is LSP's InlayHintKind::Parameter; the position is the
        // argument's own start, in the document's LSP coordinates.
        let line = "int main(void) { return add(1, 2); }";
        assert_eq!(hints[0]["kind"], 2);
        assert_eq!(hints[0]["label"], "a:");
        assert_eq!(
            hints[0]["position"],
            json!({"line": 1, "character": line.find('1').unwrap() as u32})
        );
        assert_eq!(hints[1]["label"], "b:");
        assert_eq!(
            hints[1]["position"],
            json!({"line": 1, "character": line.find('2').unwrap() as u32})
        );
    }

    #[test]
    fn inlay_modes_filter_source_arguments_and_keep_inferred_declarations() {
        let mut server = Server::new(AnalysisOptions::default());
        server.quiet_period = Duration::ZERO;
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/inlay_modes.tuzo");
        let text = r#"#define LIMIT 7
int take(int count);
int next(void);
int use(int n) {
    auto inferred = take(3);
    __auto_type other = take(((-2)));
    int explicit = take(+4);
    take(LIMIT);
    take(n);
    take(n + 1);
    take((int)3);
    take(next());
    n++;
    return inferred + other + explicit + n;
}
"#;
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": { "uri": uri, "languageId": "tuzo", "version": 1, "text": text } },
        }));
        let mut hints_for = |options: Value| {
            let response = server.handle(&json!({
                "jsonrpc": "2.0", "id": 2, "method": "textDocument/inlayHint",
                "params": { "textDocument": { "uri": uri }, "options": options },
            }));
            response[0]["result"].as_array().expect("inlay array").clone()
        };
        let lines_for = |hints: &[Value], label: &str| -> Vec<u64> {
            hints.iter().filter(|hint| hint["label"] == label)
                .map(|hint| hint["position"]["line"].as_u64().unwrap()).collect()
        };
        let defaults = hints_for(Value::Null);
        assert_eq!(lines_for(&defaults, "count:"), [4, 5, 6], "{defaults:?}");
        let grouped_argument_column = text.lines().nth(5).unwrap().find("((-2))").unwrap();
        assert!(defaults.iter().any(|hint| {
            hint["label"] == "count:"
                && hint["position"] == json!({"line": 5, "character": grouped_argument_column})
        }), "{defaults:?}");
        assert_eq!(lines_for(&defaults, " -> int"), [4, 5]);
        assert_eq!(defaults.len(), 5, "{defaults:?}");
        assert_eq!(hints_for(json!({"parameterNames": "literals"})), defaults);
        assert_eq!(
            lines_for(&hints_for(json!({"parameterNames": "all", "inferredTypes": false})), "count:"),
            [4, 5, 6, 7, 8, 9, 10, 11],
        );
        let none = hints_for(json!({"parameterNames": "none"}));
        assert_eq!(none.len(), 2, "{none:?}");
        assert_eq!(lines_for(&none, " -> int"), [4, 5]);
        assert!(hints_for(json!({"enabled": false, "parameterNames": "all"})).is_empty());
    }

    #[test]
    fn directory_inlay_config_overrides_request_options_for_categories() {
        let root = std::env::temp_dir().join(format!(
            "tuzo_lsp_inlay_config_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let document_path = root.join("src/configured.tuzo");
        std::fs::create_dir_all(document_path.parent().unwrap()).expect("create source directory");
        std::fs::write(
            root.join("tuzo.inlay.json"),
            r#"{"parameterNames":"none","variableTypes":true,"blockEnd":true}"#,
        )
        .expect("write inlay config");

        let mut server = Server::new(AnalysisOptions::default());
        server.quiet_period = Duration::ZERO;
        let root_uri = path_to_uri(&root.to_string_lossy());
        let uri = path_to_uri(&document_path.to_string_lossy());
        server.handle(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "rootUri": root_uri },
        }));
        let text = "int take(int count) { return count; }\n@interface Item : tuzo_root\n@end\nint main(void) { int value = 1; take(3); return value; }\n";
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": text,
            }},
        }));

        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/inlayHint",
            "params": {
                "textDocument": { "uri": uri },
                "options": { "parameterNames": "all", "variableTypes": false, "blockEnd": false },
            },
        }));
        let hints = out[0]["result"].as_array().expect("inlay array");
        assert!(hints.iter().all(|hint| hint["kind"] != 2), "{hints:?}");
        assert!(hints.iter().any(|hint| hint["kind"] == 1), "{hints:?}");
        assert!(hints.iter().any(|hint| hint["label"] == "Item"), "{hints:?}");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn inlays_stay_out_of_loop_headers_and_subscripts() {
        let mut server = Server::new(AnalysisOptions::default());
        server.quiet_period = Duration::ZERO;
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/compact-inlays.tuzo");
        let text = concat!(
            "int next(int value) { return value; }\n",
            "int f(int *a, int i) {\n",
            "    for (i = 0; i < next(3); i++) i++;\n",
            "    for (i in i..<next(i)) i++;\n",
            "    for (auto p = a; p != a; p++) next(i);\n",
            "    return next(a[/* \u{1f642} */ next(a[i++])]) + i;\n",
            "}\n",
        );
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": text,
            }},
        }));
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "textDocument/inlayHint",
            "params": { "textDocument": { "uri": uri }, "options": { "parameterNames": "all", "variableTypes": true, "postfixTypes": true } },
        }));
        let hints = out[0]["result"].as_array().expect("inlay array");
        let on_line = |line| {
            hints
                .iter()
                .filter(|h| h["position"]["line"] == line)
                .collect::<Vec<_>>()
        };
        for (line, body_start) in [(2, 33), (3, 29)] {
            let row = on_line(line);
            assert_eq!(row.iter().filter(|h| h["kind"] == 2).count(), 1, "{row:?}");
            let types: Vec<_> = row.iter().filter(|h| h["kind"] == 1).collect();
            assert_eq!(types.len(), 1, "{row:?}");
            assert!(types[0]["position"]["character"].as_u64().unwrap() >= body_start);
        }
        let row = on_line(4);
        assert_eq!(row.len(), 2, "{row:?}");
        assert_eq!(row[0]["label"], "value:");
        assert_eq!(row[1]["label"], " -> int");
        let row = on_line(5);
        assert_eq!(row.len(), 2, "{row:?}");
        assert_eq!(row[0]["label"], "value:");
        assert_eq!(row[1]["label"], " -> int");
    }

    /// An `@"..."` argument is one literal that starts at the `@`: its hint goes
    /// in front of it, not between the `@` and the quote.
    #[test]
    fn an_at_string_argument_takes_its_hint_at_the_at_sign() {
        let mut server = Server::new(AnalysisOptions::default());
        server.quiet_period = Duration::ZERO;
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/at_string_inlay.tuzo");
        let text = "int warn(id message, int code) { return 0; }\n\
                    int main(void) { return warn(@\"bad\", 3); }\n";
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": text,
            }},
        }));
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/inlayHint",
            "params": { "textDocument": { "uri": uri } },
        }));
        let hints_all = out[0]["result"].as_array().expect("inlay array");
        let hints: Vec<_> = hints_all.iter().filter(|h| h["kind"] == 2).collect();
        let line = "int main(void) { return warn(@\"bad\", 3); }";
        let message = hints
            .iter()
            .find(|hint| hint["label"] == "message:")
            .unwrap_or_else(|| panic!("no `message:` hint: {hints:?}"));
        assert_eq!(
            message["position"],
            json!({"line": 1, "character": line.find('@').unwrap() as u32}),
            "{message}"
        );
    }

    /// An `auto` declarator whose deduced type is a pointer gets the `*`
    /// the author would otherwise write, drawn as a type inlay right before
    /// the declared name — clangd's `auto *p` rendering, for a marker that
    /// `resolve_autotype` erases from the AST. Scalars, blocks, and bare
    /// class references have no source-level star.
    #[test]
    fn autotype_pointer_declarations_get_a_star_type_inlay() {
        let mut server = Server::new(AnalysisOptions::default());
        server.quiet_period = Duration::ZERO;
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/autotype_star.tuzo");
        let text = "@interface Probe : NPObject {\n\
                    \x20   auto _seed = 0;\n\
                    \x20   auto _ref = (int *)0;\n\
                    }\n\
                    + (instancetype)alloc;\n\
                    - (instancetype)init;\n\
                    @end\n\
                    @implementation Probe\n\
                    @end\n\
                    \n\
                    int main(void) {\n\
                    \x20   auto p = [[Probe alloc] init];\n\
                    \x20   auto n = 42;\n\
                    \x20   auto blk = ^(void){ return 1; };\n\
                    \x20   return 0;\n\
                    }\n";
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": text,
            }},
        }));
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/inlayHint",
            "params": { "textDocument": { "uri": uri } },
        }));
        assert_eq!(out.len(), 1, "{out:?}");
        let hints = out[0]["result"].as_array().expect("inlay array");
        let stars: Vec<_> = hints.iter().filter(|hint| hint["label"] == "*").collect();
        assert_eq!(
            stars
                .iter()
                .map(|hint| hint["position"].clone())
                .collect::<Vec<_>>(),
            vec![json!({"line": 2, "character": 9})],
            "{hints:?}"
        );
        assert!(stars.iter().all(|hint| hint["kind"] == 1), "{stars:?}");
        // Glued to the name (`auto *p`), not spaced away from it.
        assert!(
            stars
                .iter()
                .all(|hint| hint["paddingLeft"] == false && hint["paddingRight"] == false),
            "{stars:?}"
        );
    }

    #[test]
    fn block_end_hints_follow_written_closers_in_a_recovered_document() {
        let mut server = Server::new(AnalysisOptions::default());
        server.quiet_period = Duration::ZERO;
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/block_ends.tuzo");
        let text = concat!(
            "@protocol Runnable\n",
            "/* \u{1f680} */ @end // @endns\n",
            "@namespace Engine\n",
            "@interface Box<T> : tuzo_root\n",
            "@end\n",
            "@implementation Box<T>\n",
            "@end\n",
            "@endns\n",
            "@namespace Unfinished\n",
            "// @endns\n",
        );
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": text,
            }},
        }));
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/inlayHint",
            "params": { "textDocument": { "uri": uri }, "options": { "blockEnd": true } },
        }));
        let actual: Vec<_> = out[0]["result"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|hint| hint.get("kind").is_none())
            .map(|hint| (&hint["label"], &hint["position"]))
            .collect();
        assert_eq!(
            actual,
            vec![
                (&json!("Runnable"), &json!({"line": 1, "character": 13})),
                (&json!("Box<T>"), &json!({"line": 4, "character": 4})),
                (&json!("Box<T>"), &json!({"line": 6, "character": 4})),
                (&json!("Engine"), &json!({"line": 7, "character": 6})),
            ]
        );
    }

    #[test]
    fn inlay_hints_flag_answers_with_an_empty_set() {
        // `-fno-inlay-hints` — the project-wide switch (command line,
        // `tuzo.arguments`, `compile_flags.txt`): the handler still answers
        // (the capability is advertised at initialize time, per-document
        // options cannot withdraw it), but with no hints at all.
        let mut server = Server::new(AnalysisOptions {
            no_inlay_hints: true,
            ..AnalysisOptions::default()
        });
        server.quiet_period = Duration::ZERO;

        let uri = path_to_uri("/tmp/tuzo_lsp_unit/inlay_off.tuzo");
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1,
                "text": "int add(int a, int b) { return a + b; }\nint main(void) { return add(1, 2); }\n",
            }},
        }));
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 2,
            "method": "textDocument/inlayHint",
            "params": { "textDocument": { "uri": uri }, "options": { "enabled": true, "parameterNames": "all" } },
        }));
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0]["result"], json!([]), "{:?}", out[0]["result"]);
    }

    #[test]
    fn runtime_inlays_reach_through_a_quoted_include() {
        // The runtime header reaches generated code as `#include "tuzo/runtime.h"`
        // and resolves only through the project's `-I` dirs. Its parameter names
        // must still come back as inlays for `tuzo_release(o)`.
        let include = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../include");
        let mut server = Server::new(AnalysisOptions {
            search_dirs: vec![include.to_string_lossy().to_string()],
            ..AnalysisOptions::default()
        });
        server.quiet_period = Duration::ZERO;

        let uri = path_to_uri("/tmp/tuzo_lsp_unit/gen_runtime.c");
        let text = "#include \"tuzo/runtime.h\"\nvoid f(void) { tuzo_release(o); }\n";
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "c", "version": 1, "text": text,
            }},
        }));
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 7, "method": "textDocument/inlayHint",
            "params": { "textDocument": { "uri": uri }, "options": { "parameterNames": "all" } },
        }));
        let hints = out[0]["result"].as_array().expect("inlay array");
        assert!(
            hints.iter().any(|h| h["label"] == "obj:"),
            "runtime parameter inlay missing: {hints:?}"
        );
    }

    #[test]
    /// The headers a document pulls in are part of its completion list: a name
    /// no line of the buffer declares still gets an item, with the prototype in
    /// the detail column — the same passthrough table the inlay hints read.
    fn completion_covers_the_included_header_surface() {
        let include = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../include");
        let mut server = Server::new(AnalysisOptions {
            search_dirs: vec![include.to_string_lossy().to_string()],
            ..AnalysisOptions::default()
        });
        server.quiet_period = Duration::ZERO;

        let uri = path_to_uri("/tmp/tuzo_lsp_unit/gen_complete.c");
        let text = "#include \"tuzo/runtime.h\"\nvoid f(void) { tuzo_release(o); }\n";
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "c", "version": 1, "text": text,
            }},
        }));
        // `tuzo_rele` typed at the cursor: the prefix of a name the header
        // declares and the buffer itself never spells in full.
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 8, "method": "textDocument/completion",
            "params": { "textDocument": { "uri": uri },
                        "position": { "line": 1, "character": 24 } },
        }));
        let items = out[0]["result"]["items"].as_array().expect("items");
        let release = items
            .iter()
            .find(|item| item["label"] == "tuzo_release")
            .unwrap_or_else(|| panic!("header name missing from completions: {items:?}"));
        assert!(
            release["detail"]
                .as_str()
                .unwrap_or_default()
                .contains("tuzo_release("),
            "prototype missing from detail: {release:?}"
        );
    }

    /// A one-letter prefix of a local's own name, at its use site.
    ///
    /// Locals are not in the declaration index — they belong to the edited
    /// document's scopes — so this answered with an empty list, and an empty
    /// answer is worse than none: VS Code shows no list at all rather than
    /// falling back to the file's words. `[a` on the way to `[arr addObject:…]`
    /// was therefore silent while the selector half of the same send popped.
    #[test]
    fn completion_offers_the_locals_visible_at_the_cursor() {
        let mut server = Server::new(AnalysisOptions::default());
        server.quiet_period = Duration::ZERO;

        let uri = path_to_uri("/tmp/tuzo_lsp_unit/local_complete.tuzo");
        let text = "int main(void) {\n    int arr = 0;\n    arr = 1;\n    return 0;\n}\n";
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": text,
            }},
        }));
        // The `a` of the use site on line 3 (0-based line 2, column 5).
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 9, "method": "textDocument/completion",
            "params": { "textDocument": { "uri": uri },
                        "position": { "line": 2, "character": 5 } },
        }));
        let items = out[0]["result"]["items"].as_array().expect("items");
        let arr = items
            .iter()
            .find(|item| item["label"] == "arr")
            .unwrap_or_else(|| panic!("local missing from completions: {items:?}"));
        assert_eq!(arr["kind"], 6, "a local is a variable: {arr:?}");
        assert_eq!(
            arr["detail"], "int",
            "the declared type is the detail: {arr:?}"
        );
    }

    #[test]
    fn incremental_changes_apply_in_the_editors_coordinates() {
        // A range replacement keeps the rest of the buffer.
        let mut text = String::from("let a = 1;\nlet b = 2;\n");
        assert!(apply_change(
            &mut text,
            &json!({ "range": { "start": {"line": 1, "character": 8},
                                "end": {"line": 1, "character": 9} },
                     "text": "42" }),
        ));
        assert_eq!(text, "let a = 1;\nlet b = 42;\n");

        // An insertion: an empty range.
        assert!(apply_change(
            &mut text,
            &json!({ "range": { "start": {"line": 0, "character": 0},
                                "end": {"line": 0, "character": 0} },
                     "text": "// hi\n" }),
        ));
        assert_eq!(text, "// hi\nlet a = 1;\nlet b = 42;\n");

        // A deletion: an empty replacement. LSP columns stop at the line's end
        // (the newline is not addressable), so a whole-line delete ends at the
        // *start of the next* line.
        assert!(apply_change(
            &mut text,
            &json!({ "range": { "start": {"line": 0, "character": 0},
                                "end": {"line": 1, "character": 0} },
                     "text": "" }),
        ));
        assert_eq!(text, "let a = 1;\nlet b = 42;\n");

        // A whole-buffer replacement carries no range.
        assert!(apply_change(&mut text, &json!({ "text": "let c = 3;\n" })));
        assert_eq!(text, "let c = 3;\n");

        // Columns are UTF-16 code units, not bytes: `😀` is 2 units and 4
        // bytes, so `let s = "` (9 units) puts the emoji at 9..11 and `x` at 11.
        // Editing "the character after the emoji" must land on `x`, not four
        // bytes in.
        let mut text = String::from("let s = \"😀x\";\n");
        assert!(apply_change(
            &mut text,
            &json!({ "range": { "start": {"line": 0, "character": 11},
                                "end": {"line": 0, "character": 12} },
                     "text": "y" }),
        ));
        assert_eq!(text, "let s = \"😀y\";\n");

        // …and an edit before the emoji keeps it intact.
        let mut text = String::from("let s = \"😀x\";\n");
        assert!(apply_change(
            &mut text,
            &json!({ "range": { "start": {"line": 0, "character": 9},
                                "end": {"line": 0, "character": 9} },
                     "text": "-" }),
        ));
        assert_eq!(text, "let s = \"-😀x\";\n");

        // An impossible range is refused rather than guessed at.
        let mut text = String::from("short\n");
        assert!(!apply_change(
            &mut text,
            &json!({ "range": { "start": {"line": 9, "character": 0},
                                "end": {"line": 10, "character": 0} },
                     "text": "x" }),
        ));
        assert_eq!(text, "short\n");
    }

    #[test]
    fn a_range_change_moves_the_diagnostics() {
        let mut server = Server::new(AnalysisOptions::default());
        server.quiet_period = Duration::ZERO;
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/incremental.tuzo");
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1,
                "text": "int main(void) { return 0; }\n",
            }},
        }));

        // Delete the `;` (line 0, character 25). The edit alone publishes
        // nothing: the analysis of it runs when the buffer has been quiet and
        // the next message arrives.
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didChange",
            "params": {
                "textDocument": { "uri": uri, "version": 2 },
                "contentChanges": [{
                    "range": { "start": {"line": 0, "character": 25},
                               "end": {"line": 0, "character": 26} },
                    "text": "",
                }],
            },
        }));
        assert!(out.is_empty(), "an edit alone publishes nothing: {out:?}");

        // Put it back: the same range, an insertion this time. This message
        // runs the deferred analysis of the previous edit — the parse error
        // appeared at the insertion point where the `;` had been (previous's
        // end, LSP character 25 — clang's `expected ';'` placement).
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didChange",
            "params": {
                "textDocument": { "uri": uri, "version": 3 },
                "contentChanges": [{
                    "range": { "start": {"line": 0, "character": 25},
                               "end": {"line": 0, "character": 25} },
                    "text": ";",
                }],
            },
        }));
        let diagnostics = out[0]["params"]["diagnostics"]
            .as_array()
            .expect("diagnostics");
        assert_eq!(diagnostics.len(), 1, "{out:?}");
        assert_eq!(
            diagnostics[0]["range"]["start"],
            json!({"line": 0, "character": 25})
        );
        assert_eq!(
            out[1]["method"], "workspace/semanticTokens/refresh",
            "{out:?}"
        );

        // And the next message settles the restored buffer: clean again.
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "textDocument/documentSymbol",
            "params": { "textDocument": { "uri": uri } },
        }));
        assert_eq!(out[0]["params"]["diagnostics"], json!([]));
        assert_eq!(out[1]["method"], "workspace/semanticTokens/refresh");
        assert_eq!(out[2]["id"], 1);
    }

    #[test]
    fn rapid_edits_coalesce_into_one_analysis() {
        // A burst of keystrokes inside the quiet period runs the front end
        // once, on the settled state — intermediate states are never analyzed.
        let t = std::rc::Rc::new(std::cell::Cell::new(Duration::ZERO));
        let clock = t.clone();
        let mut server = Server::new(AnalysisOptions::default());
        server.quiet_period = Duration::from_millis(100);
        server.clock = Box::new(move || clock.get());
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/coalesce.tuzo");

        // didOpen still publishes right away — coalescing is for edits.
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1,
                "text": "int main(void) { return 0; }\n",
            }},
        }));
        assert_eq!(out.len(), 2, "didOpen still publishes right away: {out:?}");
        assert_eq!(out[0]["method"], "textDocument/publishDiagnostics");
        assert_eq!(out[1]["method"], "workspace/semanticTokens/refresh");

        // Edit A (t = 0): delete the `;`. Nothing runs yet.
        t.set(Duration::ZERO);
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didChange",
            "params": {
                "textDocument": { "uri": uri, "version": 2 },
                "contentChanges": [{
                    "range": { "start": {"line": 0, "character": 25},
                               "end": {"line": 0, "character": 26} },
                    "text": "",
                }],
            },
        }));
        assert!(
            out.is_empty(),
            "an edit inside the quiet period publishes nothing: {out:?}"
        );

        // Edit B (t = 10 ms): put it back. Still inside A's quiet period, so
        // A's analysis never runs at all — only the settled state will.
        t.set(Duration::from_millis(10));
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didChange",
            "params": {
                "textDocument": { "uri": uri, "version": 3 },
                "contentChanges": [{
                    "range": { "start": {"line": 0, "character": 25},
                               "end": {"line": 0, "character": 25} },
                    "text": ";",
                }],
            },
        }));
        assert!(out.is_empty(), "still inside the quiet period: {out:?}");

        // The next message after the quiet period (t = 150 ms) runs the one
        // coalesced analysis; the settled state is clean.
        t.set(Duration::from_millis(150));
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "textDocument/documentSymbol",
            "params": { "textDocument": { "uri": uri } },
        }));
        assert_eq!(out.len(), 3, "{out:?}");
        assert_eq!(out[0]["method"], "textDocument/publishDiagnostics");
        assert_eq!(out[0]["params"]["diagnostics"], json!([]));
        assert_eq!(out[1]["method"], "workspace/semanticTokens/refresh");
        assert_eq!(out[2]["id"], 1);
    }

    #[test]
    fn analysis_records_the_imported_headers_as_dependencies() {
        // The dependency set is what lets the server refresh a document whose
        // shared header changed. It is the files the preprocessor actually
        // read, not a guess from the source text — an import chain two levels
        // deep is covered for free.
        let dir = std::env::temp_dir().join(format!("tuzo-lsp-deps-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok();
        let header = dir.join("shared.htu");
        std::fs::write(&header, "typedef int tuzo_lsp_shared_t;\n").ok();
        let main = dir.join("main.tuzo");
        let source = "#import \"shared.htu\"\nint main(void) { return 0; }\n";

        let analyzed = analyze_for_editor(
            &main.to_string_lossy(),
            source,
            &AnalysisOptions::default(),
            &no_open_files(),
        );

        assert!(
            analyzed.deps.iter().any(|dep| dep.ends_with("shared.htu")),
            "the imported header must be a dependency: {:?}",
            analyzed.deps
        );
        assert!(
            !analyzed.deps.iter().any(|dep| dep.ends_with("main.tuzo")),
            "the document is not its own dependency: {:?}",
            analyzed.deps
        );
    }

    #[test]
    fn editing_an_imported_header_refreshes_the_dependent_document() {
        // Editing a header must not leave the documents that import it showing
        // diagnostics from the old header text — nothing else would refresh
        // them, since the editor only touched the header.
        let dir = std::env::temp_dir().join(format!("tuzo-lsp-dep-refresh-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok();
        let header = dir.join("shared.htu");
        let main = dir.join("main.tuzo");
        let header_text = "typedef int tuzo_lsp_shared_t;\n";
        std::fs::write(&header, header_text).ok();
        let header_uri = path_to_uri(&header.to_string_lossy());
        let main_uri = path_to_uri(&main.to_string_lossy());

        let mut server = Server::new(AnalysisOptions::default()).with_quiet_period(Duration::ZERO);
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": header_uri, "languageId": "tuzo", "version": 1,
                "text": header_text,
            }},
        }));
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": main_uri, "languageId": "tuzo", "version": 1,
                "text": "#import \"shared.htu\"\nint main(void) { return 0; }\n",
            }},
        }));

        // The header changes: only the header is marked dirty by the edit
        // itself, so the refresh has to come from the dependency graph.
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didChange",
            "params": {
                "textDocument": { "uri": header_uri, "version": 2 },
                "contentChanges": [{ "text": "typedef long tuzo_lsp_shared_t;\n" }],
            },
        }));

        // The next message is the server's chance to settle the quiet period.
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "textDocument/documentSymbol",
            "params": { "textDocument": { "uri": main_uri } },
        }));
        let published: Vec<&str> = out
            .iter()
            .filter(|message| message["method"] == "textDocument/publishDiagnostics")
            .filter_map(|message| message["params"]["uri"].as_str())
            .collect();
        assert!(
            published.contains(&header_uri.as_str()),
            "the header republishes: {out:?}"
        );
        assert!(
            published.contains(&main_uri.as_str()),
            "the document importing the header republishes too: {out:?}"
        );
    }

    #[test]
    fn a_reverted_buffer_reuses_the_cached_analysis() {
        // A full-buffer re-send of the text the last analysis already ran on
        // (an undo landing back on it, a save-time sync) must not spend
        // another front-end run — but the editor still has to be told the
        // settled state. Deleting the import proves it: a re-run would fail to
        // find the header and report it, the cached result cannot.
        let dir =
            std::env::temp_dir().join(format!("tuzo-lsp-revert-cache-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok();
        let header = dir.join("shared.htu");
        let main = dir.join("main.tuzo");
        std::fs::write(&header, "typedef int tuzo_lsp_cache_t;\n").ok();
        let text = "#import \"shared.htu\"\nint main(void) { return 0; }\n";
        let uri = path_to_uri(&main.to_string_lossy());

        let mut server = Server::new(AnalysisOptions::default()).with_quiet_period(Duration::ZERO);
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": text,
            }},
        }));

        // Any re-analysis from here on would report the missing header.
        std::fs::remove_file(&header).ok();
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didChange",
            "params": {
                "textDocument": { "uri": uri, "version": 2 },
                "contentChanges": [{ "text": text }],
            },
        }));

        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "textDocument/documentSymbol",
            "params": { "textDocument": { "uri": uri } },
        }));
        assert_eq!(out.len(), 3, "the cached analysis still publishes: {out:?}");
        assert_eq!(out[0]["method"], "textDocument/publishDiagnostics");
        assert_eq!(
            out[0]["params"]["diagnostics"],
            json!([]),
            "the cached result, not a run against the deleted header: {out:?}"
        );
    }

    #[test]
    fn the_clock_alone_flushes_the_settled_edit() {
        // The stdio loop polls stdin against `next_flush_in`, so the quiet
        // period fires on the clock alone: the last edit of a burst is
        // analyzed even when the client goes silent after it. Without this
        // the editor keeps showing the previous edit's diagnostics forever —
        // an error never clears once the fix is the final edit.
        let t = std::rc::Rc::new(std::cell::Cell::new(Duration::ZERO));
        let clock = t.clone();
        let mut server = Server::new(AnalysisOptions::default());
        server.quiet_period = Duration::from_millis(100);
        server.clock = Box::new(move || clock.get());
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/timer.tuzo");
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1,
                "text": "int main(void) { return 0; }" } }
        }));
        // The only edit ever made: drop the semicolon at column 25. No
        // message follows — exactly what the editor does after the last
        // keystroke of a fix.
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didChange",
            "params": { "textDocument": { "uri": uri, "version": 2 },
                "contentChanges": [ {
                    "range": { "start": {"line": 0, "character": 25},
                               "end": {"line": 0, "character": 26} },
                    "text": "" } ] }
        }));
        // Inside the window: the loop would wait this long for input.
        t.set(Duration::from_millis(40));
        assert_eq!(server.next_flush_in(), Some(Duration::from_millis(60)));
        assert!(server.flush_due().is_empty(), "not due yet");
        // The clock alone crosses the deadline: now due, one flush settles it.
        t.set(Duration::from_millis(100));
        assert_eq!(server.next_flush_in(), Some(Duration::ZERO));
        let out = server.flush_due();
        assert_eq!(out.len(), 2, "diagnostics plus the tokens refresh: {out:?}");
        assert_eq!(out[0]["method"], "textDocument/publishDiagnostics");
        assert!(
            !out[0]["params"]["diagnostics"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(out[1]["method"], "workspace/semanticTokens/refresh");
        // Settled: nothing left to flush; the loop blocks indefinitely again.
        assert!(server.next_flush_in().is_none());
    }

    #[test]
    fn an_edit_inside_the_quiet_period_keeps_the_stale_index() {
        // Until the quiet period passes, requests are answered from the last
        // analysis — stale on purpose: running a front end per request would
        // be exactly the waste the quiet period exists to remove.
        let t = std::rc::Rc::new(std::cell::Cell::new(Duration::ZERO));
        let clock = t.clone();
        let mut server = Server::new(AnalysisOptions::default());
        server.quiet_period = Duration::from_millis(100);
        server.clock = Box::new(move || clock.get());
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/stale.tuzo");
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1,
                "text": "int main(void) { return 0 }\n",
            }},
        }));

        // A class appears in the buffer at t = 0.
        t.set(Duration::ZERO);
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didChange",
            "params": {
                "textDocument": { "uri": uri, "version": 2 },
                "contentChanges": [{
                    "text": "@interface Late : tuzo_root\n@end\nint main(void) { return 0; }\n",
                }],
            },
        }));

        // 10 ms later the quiet period has not passed: the outline still
        // comes from the open-time analysis, and no publish rides along.
        t.set(Duration::from_millis(10));
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "textDocument/documentSymbol",
            "params": { "textDocument": { "uri": uri } },
        }));
        assert_eq!(out.len(), 1, "no publish before the quiet period: {out:?}");
        assert_eq!(out[0]["id"], 1);
        let names: Vec<&str> = out[0]["result"]
            .as_array()
            .unwrap()
            .iter()
            .map(|symbol| symbol["name"].as_str().unwrap())
            .collect();
        assert!(
            names.iter().all(|name| *name != "Late"),
            "stale outline: {names:?}"
        );

        // After the quiet period the same request triggers the analysis.
        t.set(Duration::from_millis(150));
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/documentSymbol",
            "params": { "textDocument": { "uri": uri } },
        }));
        assert_eq!(out.len(), 3, "{out:?}");
        assert_eq!(out[0]["method"], "textDocument/publishDiagnostics");
        assert_eq!(out[1]["method"], "workspace/semanticTokens/refresh");
        let names: Vec<&str> = out[2]["result"]
            .as_array()
            .unwrap()
            .iter()
            .map(|symbol| symbol["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"Late"), "{names:?}");
    }

    #[test]
    fn inlay_hints_flag_is_parsed_like_the_cli() {
        // `-fno-inlay-hints` means one thing on the command line, in
        // `tuzo.arguments` and in `compile_flags.txt` — all three arrive here
        // through the same parser, and the other flags must keep working.
        let mut options = AnalysisOptions::default();
        apply_flags(
            &[
                "tuzo-lsp".into(),
                "-fno-inlay-hints".into(),
                "-I".into(),
                "include".into(),
            ],
            None,
            None,
            &mut options,
        );
        assert!(options.no_inlay_hints);
        assert!(options.search_dirs.iter().any(|d| d == "include"));

        let mut options = AnalysisOptions::default();
        apply_flags(
            &["tuzo-lsp".into(), "--no-inlay-hints".into()],
            None,
            None,
            &mut options,
        );
        assert!(options.no_inlay_hints);
    }

    #[test]
    fn mrc_projects_can_turn_arc_off() {
        // The case a real editor session hit: legacy MRC code (`dealloc` with
        // manual releases) is an ARC error under the CLI's defaults, and the
        // editor must be able to say "this project builds with -fno-tuzo-arc"
        // and stop reporting what the build accepts.
        let mrc = "\
@interface Node : tuzo_root {
    NPObject _next;
}
@end

@implementation Node
- (void)dealloc {
    [_next release];
    [super dealloc];
}
@end
";
        let arc = analyze_for_editor(
            "/tmp/tuzo_lsp_unit/mrc.tuzo",
            mrc,
            &AnalysisOptions::default(),
            &no_open_files(),
        );
        assert!(
            arc.diagnostics.iter().any(|d| d["message"]
                .as_str()
                .unwrap()
                .contains("not allowed in ARC mode")),
            "{:?}",
            arc.diagnostics
        );

        let options = AnalysisOptions {
            no_arc: true,
            ..Default::default()
        };
        let mrc_mode = analyze_for_editor(
            "/tmp/tuzo_lsp_unit/mrc.tuzo",
            mrc,
            &options,
            &no_open_files(),
        );
        assert!(
            mrc_mode.diagnostics.is_empty(),
            "{:?}",
            mrc_mode.diagnostics
        );
        // Symbols still work in that mode (the index is independent of the
        // checker's ARC rules).
        let symbols = mrc_mode
            .index
            .document_symbols("/tmp/tuzo_lsp_unit/mrc.tuzo");
        assert_eq!(symbols.len(), 2, "{symbols:?}");
    }

    #[test]
    fn unhandled_request_gets_method_not_found() {
        let mut server = Server::new(AnalysisOptions::default());
        // A method the server does not offer — the capability list in
        // `initialize` is the truth about what it does.
        let req =
            json!({"jsonrpc": "2.0", "id": 7, "method": "textDocument/formatting", "params": {}});
        let out = server.handle(&req);
        assert_eq!(out[0]["error"]["code"], -32601);
    }

    #[test]
    fn framed_messages_round_trip_through_the_codec() {
        let messages = vec![
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize"}),
            json!({"jsonrpc": "2.0", "method": "exit"}),
        ];
        let mut wire = Vec::new();
        for m in &messages {
            write_message(&mut wire, m).unwrap();
        }
        let mut reader = std::io::BufReader::new(std::io::Cursor::new(wire));
        for expected in &messages {
            let body = read_message(&mut reader).unwrap().expect("a frame");
            assert_eq!(serde_json::from_str::<Value>(&body).unwrap(), *expected);
        }
        assert!(read_message(&mut reader).unwrap().is_none());
    }

    #[test]
    fn content_length_header_is_case_insensitive() {
        let wire = b"content-length: 2\r\n\r\n{}".to_vec();
        let mut reader = std::io::BufReader::new(std::io::Cursor::new(wire));
        assert_eq!(read_message(&mut reader).unwrap().as_deref(), Some("{}"));
    }

    /// A self-contained program (no `#import`, so the test needs no headers).
    const PROGRAM: &str = "\
typedef struct Point { int x; } Point;

@interface Thing : tuzo_root
- (void)run:(Point)where;
@end

@implementation Thing
- (void)run:(Point)where {
    [self run:where];
}
@end

int helper(int value) { return value; }
";

    fn analyze(source: &str) -> AnalyzedDocument {
        analyze_for_editor(
            "/tmp/tuzo_lsp_unit/symbols.tuzo",
            source,
            &AnalysisOptions::default(),
            &no_open_files(),
        )
    }

    #[test]
    fn the_editor_reports_the_unused_family() {
        // `analyze_for_editor` turns the wall family on (see the comment there):
        // an unused local must reach the editor as a warning, sentence-cased
        // like every LSP message, pointing at the name.
        let analyzed = analyze("int main(void) {\n    int x = 5;\n    return 0;\n}\n");
        let msgs: Vec<&str> = analyzed
            .diagnostics
            .iter()
            .filter_map(|d| d["message"].as_str())
            .collect();
        assert_eq!(
            msgs,
            vec!["Unused variable 'x'"],
            "{:?}",
            analyzed.diagnostics
        );
        let diag = &analyzed.diagnostics[0];
        assert_eq!(diag["severity"], 2, "warning, not error: {diag:?}");
        assert_eq!(diag["range"]["start"]["line"], 1, "{diag:?}");
    }

    #[test]
    fn editor_reports_tautological_overlapping_comparisons() {
        let source = "int f(int x) { return x < 0 && x >= 10; }\nint g(int x) { return x < 10 || x >= 0; }\n";
        let analyzed = analyze(source);
        let diagnostics: Vec<_> = analyzed
            .diagnostics
            .iter()
            .filter(|d| {
                d["message"]
                    .as_str()
                    .unwrap_or("")
                    .contains("comparisons always evaluate")
            })
            .collect();
        assert_eq!(diagnostics.len(), 2, "{:?}", analyzed.diagnostics);
        assert_eq!(
            diagnostics[0]["message"],
            "Non-overlapping comparisons always evaluate to false"
        );
        assert_eq!(
            diagnostics[1]["message"],
            "Overlapping comparisons always evaluate to true"
        );
        assert_eq!(diagnostics[0]["range"]["start"]["line"], 0);
        assert_eq!(diagnostics[0]["range"]["start"]["character"], 22);
        assert_eq!(diagnostics[0]["range"]["end"]["character"], 38);
        assert_eq!(diagnostics[1]["range"]["start"]["line"], 1);
        assert_eq!(diagnostics[1]["range"]["start"]["character"], 22);
    }

    #[test]
    fn overlap_comparisons_cover_boundaries_and_avoid_unknown_conversions() {
        for condition in [
            "x > 1 && x < 2",
            "x == 1 && x == 2",
            "x != 1 || x != 2",
            "0 > x && 10 <= x",
            "(x < -10) && (x >= -5)",
            "x <= 1 || x > 1",
        ] {
            let source =
                format!("int f(int x) {{ int result; result = {condition}; return result; }}");
            let analyzed = analyze(&source);
            let count = analyzed
                .diagnostics
                .iter()
                .filter(|d| {
                    d["message"]
                        .as_str()
                        .unwrap_or("")
                        .contains("comparisons always evaluate")
                })
                .count();
            assert_eq!(count, 1, "{condition}: {:?}", analyzed.diagnostics);
        }
        for source in [
            "int f(int x) { return x <= 0 && x >= 0; }",
            "int f(int x) { return x < 0 || x > 0; }",
            "int f(int x, int y) { return x < 0 && y >= 10; }",
            "int f(unsigned x) { return x < -1 && x >= 10; }",
            "int f(double x) { return x > 1 && x < 2; }",
            "int f(int x) { return x++ < 0 && x >= 10; }",
        ] {
            let analyzed = analyze(source);
            assert!(
                !analyzed.diagnostics.iter().any(|d| d["message"]
                    .as_str()
                    .unwrap_or("")
                    .contains("comparisons always evaluate")),
                "{source}: {:?}",
                analyzed.diagnostics
            );
        }
    }

    #[test]
    fn known_calls_do_not_suppress_unused_locals() {
        for call in ["printf(\"hello\");", "tuzo_autoreleasepool_push();"] {
            let source = format!(
                "#include <stdio.h>\nint main(void) {{\n    int alpha, beta, gamma;\n    {call}\n    return beta;\n}}\n"
            );
            let analyzed = analyze(&source);
            let messages: Vec<_> = analyzed
                .diagnostics
                .iter()
                .filter_map(|d| d["message"].as_str())
                .collect();
            assert!(
                messages.contains(&"Unused variable 'alpha'"),
                "{call}: {messages:?}"
            );
            assert!(
                messages.contains(&"Unused variable 'gamma'"),
                "{call}: {messages:?}"
            );
            assert!(
                !messages.contains(&"Unused variable 'beta'"),
                "{call}: {messages:?}"
            );
        }
    }

    #[test]
    fn comma_declarations_report_each_identifier_range() {
        let source = "int main(void) {\n    int alpha, beta, gamma;\n    return 0;\n}\n";
        let analyzed = analyze(source);
        for (name, start, end) in [("alpha", 8, 13), ("beta", 15, 19), ("gamma", 21, 26)] {
            let diagnostic = analyzed
                .diagnostics
                .iter()
                .find(|d| d["message"] == format!("Unused variable '{name}'"))
                .unwrap_or_else(|| panic!("missing {name}: {:?}", analyzed.diagnostics));
            assert_eq!(
                diagnostic["range"],
                json!({
                    "start": {"line": 1, "character": start},
                    "end": {"line": 1, "character": end}
                }),
                "{diagnostic:?}"
            );
        }
    }

    #[test]
    fn pattern_guard_reads_its_binding() {
        let analyzed = analyze(
            "@interface Sprite : tuzo_root { @public int _id; } @end\nint main(void) { id value = 0; switch (value) { case Sprite sprite when sprite->_id == 4: break; case Sprite sprite when sprite->_id == 5: break; default: break; } return 0; }\n",
        );
        assert!(
            !analyzed.diagnostics.iter().any(|d| d["message"]
                .as_str()
                .is_some_and(|m| m.contains("Unused variable 'sprite'"))),
            "{:?}",
            analyzed.diagnostics
        );
    }

    #[test]
    fn catch_parameters_keep_parameter_unused_semantics() {
        let analyzed = analyze("int main(void) { @try { } @catch (id caught) { } return 0; }\n");
        assert!(
            !analyzed.diagnostics.iter().any(|d| d["message"]
                .as_str()
                .is_some_and(|m| m.contains("'caught'"))),
            "{:?}",
            analyzed.diagnostics
        );
    }

    #[test]
    fn asm_operands_count_as_reads_and_writes() {
        let analyzed = analyze(
            "int main(void) {\n    int input = 1, output = 0, rw = 2, unused = 3;\n    asm volatile (\"\" : \"=r\"(output), \"+r\"(rw) : \"r\"(input));\n    return 0;\n}\n",
        );
        let messages: Vec<_> = analyzed
            .diagnostics
            .iter()
            .filter_map(|d| d["message"].as_str())
            .collect();
        assert!(
            messages.contains(&"Unused variable 'unused'"),
            "{messages:?}"
        );
        assert!(
            messages.contains(&"Variable 'output' set but not used"),
            "{messages:?}"
        );
        for name in ["input", "rw"] {
            assert!(
                !messages.iter().any(|m| m.contains(&format!("'{name}'"))),
                "{messages:?}"
            );
        }
    }

    #[test]
    fn unknown_macros_still_protect_hidden_local_reads() {
        let analyzed = analyze(
            "#define READ_HIDDEN() hidden\nint main(void) { int hidden = 1; return READ_HIDDEN(); }\n",
        );
        assert!(
            !analyzed.diagnostics.iter().any(|d| d["message"]
                .as_str()
                .is_some_and(|m| m.contains("Unused variable"))),
            "{:?}",
            analyzed.diagnostics
        );
    }

    #[test]
    fn qualified_free_function_calls_are_checked() {
        let source = "@namespace TestGeneric\nint hello(int value) { return value; }\n@endns\nint main(void) { TestGeneric::hello(); return 0; }\n";
        let analyzed = analyze(source);
        assert!(
            analyzed.diagnostics.iter().any(|d| d["message"]
                .as_str()
                .is_some_and(|message| message.contains("too few arguments")
                    || message.contains("Too few arguments"))),
            "{:?}",
            analyzed.diagnostics
        );
        let valid = source.replace("TestGeneric::hello()", "TestGeneric::hello(7)");
        let analyzed = analyze(&valid);
        assert!(
            analyzed.diagnostics.is_empty(),
            "{:?}",
            analyzed.diagnostics
        );
    }

    #[test]
    fn ordinary_foundation_client_reports_unused_locals() {
        let source = include_str!("../../../tests/standalone/tiny_generic_test.tuzo")
            .replace("int main() {", "int main() {\n    int unused_client_probe;");
        let options = AnalysisOptions {
            search_dirs: vec![concat!(env!("CARGO_MANIFEST_DIR"), "/../../include").into()],
            ..Default::default()
        };
        let analyzed = analyze_for_editor(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/standalone/tiny_generic_test.tuzo"
            ),
            &source,
            &options,
            &no_open_files(),
        );
        assert!(
            analyzed
                .diagnostics
                .iter()
                .any(|d| d["message"] == "Unused variable 'unused_client_probe'"),
            "{:?}",
            analyzed.diagnostics
        );
    }

    #[test]
    fn full_syntax_runtime_body_reports_unused_locals() {
        let source = include_str!("../../../tests/standalone/full_syntax_test.tuzo").replace(
            "static void sec4_control_runtime(void) {",
            "static void sec4_control_runtime(void) {\n    int unused_runtime_a, unused_runtime_b;",
        );
        let options = AnalysisOptions {
            search_dirs: vec![concat!(env!("CARGO_MANIFEST_DIR"), "/../../include").into()],
            ..Default::default()
        };
        let analyzed = analyze_for_editor(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/standalone/full_syntax_test.tuzo"
            ),
            &source,
            &options,
            &no_open_files(),
        );
        for name in ["unused_runtime_a", "unused_runtime_b"] {
            assert!(
                analyzed
                    .diagnostics
                    .iter()
                    .any(|d| d["message"] == format!("Unused variable '{name}'")),
                "missing {name}: {:?}",
                analyzed.diagnostics
            );
        }
    }

    #[test]
    fn empty_bracket_placeholder_explains_both_interpretations() {
        let analyzed = analyze("void f(void) { [[]] }\n");
        let errors: Vec<_> = analyzed.diagnostics.iter()
            .filter(|d| d["severity"] == 1)
            .collect();
        assert_eq!(errors.len(), 1, "{:?}", analyzed.diagnostics);
        let message = errors[0]["message"].as_str().unwrap();
        assert!(message.contains("attribute list") && message.contains("receiver and selector"), "{message}");
        let complete = analyze("void f(void) { [[]]; }\n");
        assert!(!complete.diagnostics.iter().any(|d| d["severity"] == 1), "{:?}", complete.diagnostics);
    }

    #[test]
    fn receiver_position_await_send_reports_no_false_syntax_error() {
        // The editor analyzes with `AnalysisOptions::default()` — no C compiler
        // configured — so the parser works from a non-authoritative type table.
        // tuzoc's receiver-position form `[(await [api box:2]) value]` was read
        // there as a cast `(type) operand`, which ate the receiver and reported
        // "message send has no selector" on code the command line compiles
        // clean. The editor's lenient path must never invent that error.
        let analyzed = analyze(
            "@interface A : NPObject\n\
             - (int)value;\n\
             - (NPTask)box:(int)uid;\n\
             @end\n\
             int main(void) { A api = 0; return [(await [api box:2]) value]; }\n",
        );
        let messages: Vec<&str> = analyzed
            .diagnostics
            .iter()
            .filter_map(|d| d["message"].as_str())
            .collect();
        assert!(
            !messages.iter().any(|m| m.contains("has no selector")),
            "a receiver-position send is not a selector error: {:?}",
            messages
        );
    }

    #[test]
    fn outline_comes_from_the_index_with_exact_ranges() {
        let analyzed = analyze(PROGRAM);
        assert!(
            crate::non_unused_diagnostics(&analyzed.diagnostics).is_empty(),
            "{:?}",
            analyzed.diagnostics
        );

        let symbols = analyzed
            .index
            .document_symbols("/tmp/tuzo_lsp_unit/symbols.tuzo");
        let names: Vec<&str> = symbols
            .iter()
            .map(|s| s["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            vec!["Point", "Thing", "Thing", "helper"],
            "{symbols:#?}"
        );

        // The typedef is a `typedef` detail; the class carries its method.
        assert_eq!(symbols[0]["kind"], 5);
        assert_eq!(symbols[0]["detail"], "typedef");
        assert_eq!(symbols[1]["detail"], "@interface:tuzo_root");
        let methods = symbols[1]["children"].as_array().unwrap();
        assert_eq!(methods.len(), 1);
        assert_eq!(methods[0]["name"], "run:");
        assert_eq!(methods[0]["kind"], 6);
        assert_eq!(methods[0]["detail"], "- run:");
        // The declaration extent is the whole `- (void)run:(Point)where;` line,
        // 0-based line 3 and one past its last character.
        assert_eq!(
            methods[0]["range"]["start"],
            json!({"line": 3, "character": 0})
        );
        assert_eq!(
            methods[0]["range"]["end"],
            json!({"line": 3, "character": 25})
        );
    }

    #[test]
    fn definition_resolves_the_name_under_the_cursor() {
        let analyzed = analyze(PROGRAM);
        let path = "/tmp/tuzo_lsp_unit/symbols.tuzo";

        // The class name on the `@interface` line, and its use in a send.
        let position = |line, character| LspPosition { line, character };
        let name = symbol_at(PROGRAM, position(7, 9)).expect("a symbol under the cursor");
        assert_eq!(name, "run:");
        let definitions = analyzed.index.definitions(&name);
        assert_eq!(definitions.len(), 2, "declaration + implementation");

        let name = symbol_at(PROGRAM, position(2, 11)).expect("a symbol under the cursor");
        assert_eq!(name, "Thing");
        let definitions = analyzed.index.definitions(&name);
        assert_eq!(definitions.len(), 2);
        assert_eq!(definitions[0].range.start.line, 2);
        assert_eq!(definitions[0].range.start.character, 0);

        // A name the index does not know is a miss, not a guess.
        assert!(analyzed.index.definitions("value").is_empty());
        assert!(analyzed.index.definitions("where").is_empty());
        assert!(!analyzed.index.definitions(&name).is_empty());
        let _ = path;
    }

    /// The same class name in three namespaces: before the cursor's qualified
    /// name was taken apart, all three collapsed into the short name `Player`
    /// and every reference resolved to all of them.
    /// One namespace, written qualified: the spelling its users shorten to
    /// `Core`, the way `@using Game;` lets them.
    const QUALIFIED: &str = "\
@namespace Game::Core
@interface Player : tuzo_root
- (void)play;
@end
@endns

int main(void) {
    Core::Player p;
    return 0;
}
";

    const KEYWORDS: &str = "\
@namespace Game
@interface Max : tuzo_root
+ (int)max:(int)a b:(int)b;
@end
@endns

int main(void) {
    int result = [Game::Max max:1 b:2];
    return 0;
}
";

    const NAMESPACES: &str = "\
@namespace A
@interface Player : tuzo_root
- (void)fromA;
@end
@endns

@namespace B
@interface Player : tuzo_root
- (void)fromB;
@end
@endns

@namespace A::Inner
@interface Player : tuzo_root
- (void)deep;
@end
@endns

int main() {
    A::Player p;
    B::Player q;
    A::Inner::Player r;
    return 0;
}
";

    #[test]
    fn a_qualified_name_resolves_one_segment_at_a_time() {
        let analyzed = analyze(NAMESPACES);
        assert!(
            crate::non_unused_diagnostics(&analyzed.diagnostics).is_empty(),
            "{:?}",
            analyzed.diagnostics
        );

        // On `Player` in `A::Player`: that class, and only it.
        let on_player = position(NAMESPACES, "A::Player", 3);
        assert_eq!(
            analyzed.index.resolve_at(NAMESPACES, on_player),
            Some(index::Resolved::Symbol("A::Player".to_string()))
        );
        let definitions = analyzed.index.definitions_at(NAMESPACES, on_player);
        assert_eq!(definitions.len(), 1, "{definitions:?}");
        assert_eq!(definitions[0].range.start.line, 1);

        // The namespaces are told apart too: `B::Player` is B's, and
        // `A::Inner::Player` is the deep one.
        let definitions = analyzed
            .index
            .definitions_at(NAMESPACES, position(NAMESPACES, "B::Player", 3));
        assert_eq!(definitions.len(), 1, "{definitions:?}");
        assert_eq!(definitions[0].range.start.line, 7);
        let definitions = analyzed
            .index
            .definitions_at(NAMESPACES, position(NAMESPACES, "A::Inner::Player", 10));
        assert_eq!(definitions.len(), 1, "{definitions:?}");
        assert_eq!(definitions[0].range.start.line, 13);

        // On a namespace segment the answer is the namespace — and since the
        // block is kept beside the flat declaration stream, there is a place to
        // jump to: the `@namespace` line itself.
        let on_namespace = position(NAMESPACES, "A::Inner::Player", 3);
        assert_eq!(
            analyzed.index.resolve_at(NAMESPACES, on_namespace),
            Some(index::Resolved::Symbol("A::Inner".to_string()))
        );
        let definitions = analyzed.index.definitions_at(NAMESPACES, on_namespace);
        assert_eq!(definitions.len(), 1, "{definitions:?}");
        assert_eq!(definitions[0].range.start.line, 12);
        // And the outermost segment is a namespace of its own.
        let outermost = position(NAMESPACES, "A::Player", 0);
        assert_eq!(
            analyzed.index.resolve_at(NAMESPACES, outermost),
            Some(index::Resolved::Symbol("A".to_string()))
        );
        assert_eq!(
            analyzed.index.definitions_at(NAMESPACES, outermost)[0]
                .range
                .start
                .line,
            0
        );

        // The outline nests what was flattened: `A::Inner` holds its class, and
        // the class's name drops the prefix its container now spells.
        let symbols = analyzed
            .index
            .document_symbols("/tmp/tuzo_lsp_unit/symbols.tuzo");
        let names: Vec<&str> = symbols
            .iter()
            .map(|s| s["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, vec!["A", "B", "A::Inner", "main"], "{symbols:#?}");
        let inner = &symbols[2]["children"];
        assert_eq!(inner[0]["name"], "Player");
        assert_eq!(inner[0]["detail"], "@interface:tuzo_root");
        // Breadcrumbs come from `containerName`.
        assert_eq!(inner[0]["containerName"], "A::Inner");

        // A qualified name the index does not have is a miss: answering with
        // another namespace's class that happens to share the short name would
        // be a guess.
        let unknown = "    C::Player p;";
        assert_eq!(
            analyzed
                .index
                .resolve_at(unknown, position(unknown, "C::Player", 3)),
            None
        );
        assert!(
            analyzed
                .index
                .definitions_at(unknown, position(unknown, "C::Player", 3))
                .is_empty()
        );
    }

    /// References, like definitions, honor the segment under the cursor: on
    /// `Player` in `A::Player`, the answer is A's class and only A's — the
    /// two same-named `Player`s in the other namespaces do not appear.
    #[test]
    fn find_references_lists_one_symbol_s_occurrences_only() {
        let analyzed = analyze(NAMESPACES);
        assert!(
            crate::non_unused_diagnostics(&analyzed.diagnostics).is_empty(),
            "{:?}",
            analyzed.diagnostics
        );

        // Cursor on the `Player` segment of `A::Player` in main.
        let on_player = position(NAMESPACES, "A::Player", 3);
        let references = analyzed.index.find_references(NAMESPACES, on_player);
        assert_eq!(references.len(), 2, "{references:?}");
        // The `@interface` declaration and the qualified use in main — the
        // scan's hit inside the declaration's extent dedupes into it.
        let lines: Vec<u32> = references.iter().map(|l| l.range.start.line).collect();
        assert_eq!(lines, vec![1, 19]);

        // The same answer from the other side: on B's qualified use, B's
        // declaration and only B's.
        let references = analyzed
            .index
            .find_references(NAMESPACES, position(NAMESPACES, "B::Player", 3));
        let lines: Vec<u32> = references.iter().map(|l| l.range.start.line).collect();
        assert_eq!(lines, vec![7, 20], "{references:?}");
    }

    /// A selector's references are found through its name without the colon,
    /// the form the text carries: declaration, implementation, and the send.
    #[test]
    fn selector_and_class_references_are_found_the_same_way() {
        let analyzed = analyze(PROGRAM);
        assert!(
            crate::non_unused_diagnostics(&analyzed.diagnostics).is_empty(),
            "{:?}",
            analyzed.diagnostics
        );

        // Cursor on `run:` in the declaration.
        let references = analyzed
            .index
            .find_references(PROGRAM, position(PROGRAM, "- (void)run:", 8));
        let lines: Vec<u32> = references.iter().map(|l| l.range.start.line).collect();
        assert_eq!(lines, vec![3, 7, 8], "{references:?}");

        // A class: its `@interface` and `@implementation` names.
        let references = analyzed
            .index
            .find_references(PROGRAM, position(PROGRAM, "@interface Thing", 11));
        let lines: Vec<u32> = references.iter().map(|l| l.range.start.line).collect();
        assert_eq!(lines, vec![2, 6], "{references:?}");
    }

    /// The scan reads code, not text: a name inside a comment or a string
    /// literal is not a reference, however exactly it is spelled.
    #[test]
    fn names_in_comments_and_strings_are_not_references() {
        const SRC: &str = "\
@interface Thing : tuzo_root
@end

int main() {
    // Thing does not count
    Thing note;
    char *s = \"Thing\";
    return 0;
}
";
        let analyzed = analyze(SRC);
        assert!(
            crate::non_unused_diagnostics(&analyzed.diagnostics).is_empty(),
            "{:?}",
            analyzed.diagnostics
        );

        let references = analyzed
            .index
            .find_references(SRC, position(SRC, "@interface Thing", 11));
        let lines: Vec<u32> = references.iter().map(|l| l.range.start.line).collect();
        assert_eq!(lines, vec![0, 5], "{references:?}");
    }

    /// A rename preselects the name, and a qualified name's qualifier
    /// survives: on the `Player` segment of `A::Player`, the range is the
    /// segment alone, and the occurrences are the declaration's name and the
    /// segment in main — not the whole qualified names, and not the other
    /// same-named classes.
    #[test]
    fn rename_replaces_the_name_not_the_qualifier() {
        let analyzed = analyze(NAMESPACES);
        assert!(
            crate::non_unused_diagnostics(&analyzed.diagnostics).is_empty(),
            "{:?}",
            analyzed.diagnostics
        );

        // Cursor on the `Player` segment of `A::Player` in main
        // (`    A::Player p;`: the segment is characters 7..13).
        let on_player = position(NAMESPACES, "A::Player", 5);
        let range = analyzed
            .index
            .rename_range_at(NAMESPACES, on_player)
            .expect("renameable");
        assert_eq!((range.start.line, range.start.character), (19, 7));
        assert_eq!((range.end.line, range.end.character), (19, 13));

        let ranges = analyzed.index.rename_ranges(NAMESPACES, on_player);
        assert_eq!(ranges.len(), 2, "{ranges:?}");
        // The declaration's name (line 1, `@interface Player`) and the
        // segment in main.
        assert_eq!((ranges[0].start.line, ranges[0].start.character), (1, 11));
        assert_eq!((ranges[1].start.line, ranges[1].start.character), (19, 7));
    }

    /// A selector travels with its colon: renaming `run:` rewrites `run:` in
    /// the declaration, the implementation, and the send — four characters
    /// each time.
    #[test]
    fn rename_a_selector_keeps_its_colon() {
        let analyzed = analyze(PROGRAM);
        assert!(
            crate::non_unused_diagnostics(&analyzed.diagnostics).is_empty(),
            "{:?}",
            analyzed.diagnostics
        );

        let on_run = position(PROGRAM, "- (void)run:", 8);
        let range = analyzed
            .index
            .rename_range_at(PROGRAM, on_run)
            .expect("renameable");
        assert_eq!((range.start.line, range.start.character), (3, 8));
        assert_eq!((range.end.line, range.end.character), (3, 12));

        let ranges = analyzed.index.rename_ranges(PROGRAM, on_run);
        assert_eq!(ranges.len(), 3, "{ranges:?}");
        for range in &ranges {
            assert_eq!(range.end.character - range.start.character, 4, "{ranges:?}");
        }
    }

    /// A bare name written inside a `@namespace` block stands for that block's
    /// member, which is how the elaborator reads it: it prefixes the name with
    /// the block's fully-qualified name and walks outward when the inner name
    /// does not exist.
    const SCOPED: &str = "\
@namespace A
@interface Player : tuzo_root
- (void)fromA;
@end

@namespace Inner
@interface Player : tuzo_root
- (void)deep;
@end

int useInner(void) {
    Player p;
    return 0;
}
@endns

int useOuter(void) {
    Player q;
    return 0;
}
@endns

@namespace B
@interface Player : tuzo_root
- (void)fromB;
@end
@endns

int useTop(void) {
    Player r;
    return 0;
}
";

    /// The same short name in three namespaces used to answer with all three
    /// wherever it was written. Inside a block it now answers with that block's
    /// declaration — and only at the top level, where the source qualifies
    /// nothing, does the name stay the three-way one it looks like.
    #[test]
    fn a_bare_name_resolves_to_the_block_it_is_written_in() {
        let analyzed = analyze(SCOPED);
        let on = |needle: &str| {
            analyzed
                .index
                .definitions_at(SCOPED, position(SCOPED, needle, 0))
        };

        // The innermost block the cursor is in decides first.
        let inner = on("Player p;");
        assert_eq!(inner.len(), 1, "{inner:?}");
        assert_eq!(inner[0].name, "A::Inner::Player");
        assert_eq!(inner[0].range.start.line, 6);

        // Outside the inner block the walk goes outward, to `A`.
        let outer = on("Player q;");
        assert_eq!(outer.len(), 1, "{outer:?}");
        assert_eq!(outer[0].name, "A::Player");
        assert_eq!(outer[0].range.start.line, 1);

        // At the top level no block holds it, so nothing is narrowed: all three
        // declarations are the honest answer, in source order — the short form
        // is indexed for exactly this case.
        let top = on("Player r;");
        let names: Vec<&str> = top.iter().map(|location| location.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["A::Player", "A::Inner::Player", "B::Player"],
            "{names:?}"
        );
    }

    /// The `@using` spellings the binder resolves and the AST used to drop: an
    /// alias, an imported short name, and a namespace prefix.
    ///
    /// The two classes have deliberately different short names: a `@using` whose
    /// name would also be a *declaration's* short name is miscompiled today
    /// (the elaborator names declarations through the using list, so two
    /// classes can collapse into one), and a test built on that would pin the
    /// bug instead of the resolution.
    const USINGS: &str = "\
@namespace A
@interface Player : tuzo_root
- (void)fromA;
@end
@endns

@namespace B
@interface Hero : tuzo_root
- (void)fromB;
@end
@endns

@using A::Player;
@using Alias = B::Hero;
@using A;

void runUse(void) {
    Player p;
    Alias q;
}
";

    /// A name introduced by `@using` answers where the compiler resolves it: the
    /// alias is the class it renames — the one case the index could not answer
    /// at all before, since an alias introduces no declaration of its own — and
    /// the imported short name is that one class.
    #[test]
    fn a_using_name_resolves_to_what_it_imports() {
        let analyzed = analyze(USINGS);
        let at = |needle: &str| position(USINGS, needle, 0);

        let alias = analyzed.index.definitions_at(USINGS, at("Alias q;"));
        assert_eq!(alias.len(), 1, "{alias:?}");
        assert_eq!(alias[0].name, "B::Hero");

        let imported = analyzed.index.definitions_at(USINGS, at("Player p;"));
        assert_eq!(imported.len(), 1, "{imported:?}");
        assert_eq!(imported[0].name, "A::Player");

        // On the alias inside the declaration itself, go-to-definition reaches
        // the class it renames — as clangd's does.
        assert_eq!(
            analyzed.index.resolve_at(USINGS, at("Alias = B::Hero")),
            Some(index::Resolved::Symbol("B::Hero".to_string()))
        );

        // The namespace form introduces no name of its own; the name it spells
        // is the block, which the index already knows.
        assert_eq!(
            analyzed
                .index
                .resolve_at(USINGS, position(USINGS, "@using A;", 7)),
            Some(index::Resolved::Symbol("A".to_string()))
        );
    }

    #[test]
    /// Hover answers for everything the declaration index cannot: locals and
    /// receivers (`sp` in `sp.label = nil`), builtin type keywords, Tuzo
    /// keywords, and the C17 library surface the passthrough headers bring.
    fn hover_covers_locals_builtins_keywords_and_c_stdlib() {
        let src = "\
#include <stdio.h>
#include <errno.h>

@interface Runner : tuzo_root
@property int label;
@end

@implementation Runner
- (void)run {
    Runner sp = self;
    sp.label = 1;
    int ticks = 0;
    printf(\"%d\\n\", ticks + errno);
}
@end

int main(void) { return 0; }
";
        let hover_at = |needle: &str, extra: usize| {
            let pos = position(src, needle, extra);
            let mut server = Server::new(AnalysisOptions::default());
            let uri = path_to_uri("/tmp/tuzo_lsp_unit/hover.tuzo");
            server.handle(&json!({
                "jsonrpc": "2.0", "method": "textDocument/didOpen",
                "params": { "textDocument": {
                    "uri": uri, "languageId": "tuzo", "version": 1, "text": src,
                }},
            }));
            let out = server.handle(&json!({
                "jsonrpc": "2.0", "id": 30, "method": "textDocument/hover",
                "params": { "textDocument": { "uri": uri },
                            "position": position_json(pos) },
            }));
            out[0]["result"]["contents"]["value"]
                .as_str()
                .map(String::from)
        };

        // The receiver `sp` in `sp.label = nil` — clangd shows the receiver's
        // type; the index-only hover used to answer nothing.
        let value = hover_at("sp.label", 0).expect("sp hover");
        assert!(
            value.contains("local variable") && value.contains("Runner"),
            "{value}"
        );

        // A scalar local: `int ticks`.
        let value = hover_at("ticks", 0).expect("ticks hover");
        assert!(value.contains("int"), "{value}");

        // A passthrough C function — the clangd-shaped card, extracted from
        // the real toolchain (`cc -E` over the included system headers).
        let value = hover_at("printf", 0).expect("printf hover");
        assert!(
            value.contains("**function**") && value.contains("stdio.h"),
            "{value}"
        );
        assert!(
            value.contains("→ int") && value.contains("Parameters:"),
            "{value}"
        );
        assert!(value.contains("const char *") && value.contains("..."), "{value}");

        // A passthrough binding — the *use* in `ticks + errno`, not the
        // `#include <errno.h>` line. macOS spells errno as a macro, Linux as
        // an extern variable; both come from the toolchain extraction.
        let value = hover_at("+ errno", 2).expect("errno hover");
        assert!(
            value.contains("provided by") && value.contains("errno.h"),
            "{value}"
        );

        // Builtin type keyword.
        let value = hover_at("int main", 0).expect("int hover");
        assert!(value.contains("builtin integer type"), "{value}");

        // Tuzo keyword.
        let value = hover_at("@interface", 1).expect("keyword hover");
        assert!(value.contains("@interface"), "{value}");
    }

    #[test]
    /// A cursor parked on a field name inside a struct/union body (or a class
    /// ivar) answers from the computed layout: kind, host aggregate, type and
    /// size/alignment — the card clangd shows, which used to be nothing.
    fn hover_answers_for_struct_union_and_ivar_fields() {
        let src = "\
struct FsWidget { int wid; float ratio; };
union FsMix { int i; float f; char bytes[4]; };
@interface Runner : NPObject
{
  int laps;
}
@end
int main(void) { return 0; }
";
        let hover_at = |needle: &str, extra: usize| {
            let pos = position(src, needle, extra);
            let mut server = Server::new(AnalysisOptions::default());
            let uri = path_to_uri("/tmp/tuzo_lsp_unit/fields.tuzo");
            server.handle(&json!({
                "jsonrpc": "2.0", "method": "textDocument/didOpen",
                "params": { "textDocument": {
                    "uri": uri, "languageId": "tuzo", "version": 1, "text": src,
                }},
            }));
            let out = server.handle(&json!({
                "jsonrpc": "2.0", "id": 40, "method": "textDocument/hover",
                "params": { "textDocument": { "uri": uri },
                            "position": position_json(pos) },
            }));
            out[0]["result"]["contents"]["value"]
                .as_str()
                .map(str::to_string)
        };

        // A union member: clangd spells kind, host, type, size+alignment.
        let value = hover_at("int i", 4).expect("union field hover");
        assert!(value.contains("**field** `i`"), "{value}");
        assert!(value.contains("in `union FsMix`"), "{value}");
        assert!(value.contains("Type: int"), "{value}");
        assert!(
            value.contains("Size: 4 bytes, alignment 4 bytes"),
            "{value}"
        );

        // A struct member after padding: same shape, host struct named.
        let value = hover_at("float ratio", 6).expect("struct field hover");
        assert!(value.contains("**field** `ratio`"), "{value}");
        assert!(value.contains("in `struct FsWidget`"), "{value}");

        // A class ivar: the layout engine's synthesized aggregate backs it.
        let value = hover_at("int laps", 4).expect("ivar hover");
        assert!(value.contains("**field** `laps`"), "{value}");
        assert!(value.contains("Runner"), "{value}");
    }

    #[test]
    /// A field *use* in a body (`r.lo`, away from the declaration) answers the
    /// same card the declaration does. It used to be blank: `field_at` only
    /// matches the aggregate's own extent, and the use is elsewhere.
    fn hover_answers_for_a_field_use_in_a_body() {
        let src = "\
typedef struct { int hi; int lo; } np_u128;
int main(void) {
  np_u128 r;
  r.lo = 2;
  return r.lo;
}
";
        let hover_at = |needle: &str, extra: usize| {
            let pos = position(src, needle, extra);
            let mut server = Server::new(AnalysisOptions::default());
            let uri = path_to_uri("/tmp/tuzo_lsp_unit/field_use.tuzo");
            server.handle(&json!({
                "jsonrpc": "2.0", "method": "textDocument/didOpen",
                "params": { "textDocument": {
                    "uri": uri, "languageId": "tuzo", "version": 1, "text": src,
                }},
            }));
            let out = server.handle(&json!({
                "jsonrpc": "2.0", "id": 40, "method": "textDocument/hover",
                "params": { "textDocument": { "uri": uri },
                            "position": position_json(pos) },
            }));
            out[0]["result"]["contents"]["value"]
                .as_str()
                .map(str::to_string)
        };

        let value = hover_at("r.lo = 2", 2).expect("member use hover");
        assert!(value.contains("**field** `lo`"), "{value}");
        assert!(value.contains("in `struct np_u128`"), "{value}");
        assert!(value.contains("Type: int"), "{value}");
        assert!(value.contains("Declared in"), "{value}");
    }

    #[test]
    /// Free-function cards spell the clangd shape (return-type arrow plus a
    /// parameter list), and local-variable cards carry the type, the enclosing
    /// function, and the declaration line instead of a bare spelling.
    fn hover_enriches_function_and_local_cards() {
        let src = "\
static int fs_double_it(int v) { return v * 2; }
int main(void) {
  unsigned int ali = 4;
  return fs_double_it(ali);
}
";
        let hover_at = |needle: &str, extra: usize| {
            let pos = position(src, needle, extra);
            let mut server = Server::new(AnalysisOptions::default());
            let uri = path_to_uri("/tmp/tuzo_lsp_unit/enriched.tuzo");
            server.handle(&json!({
                "jsonrpc": "2.0", "method": "textDocument/didOpen",
                "params": { "textDocument": {
                    "uri": uri, "languageId": "tuzo", "version": 1, "text": src,
                }},
            }));
            let out = server.handle(&json!({
                "jsonrpc": "2.0", "id": 40, "method": "textDocument/hover",
                "params": { "textDocument": { "uri": uri },
                            "position": position_json(pos) },
            }));
            out[0]["result"]["contents"]["value"]
                .as_str()
                .map(str::to_string)
        };

        let value = hover_at("int fs_double_it", 12).expect("function hover");
        assert!(value.contains("**function** `fs_double_it`"), "{value}");
        assert!(value.contains("→ int"), "{value}");
        assert!(value.contains("Parameters:"), "{value}");
        assert!(value.contains("• `int v`"), "{value}");

        let value = hover_at("unsigned int ali", 16).expect("local hover");
        assert!(value.contains("**local variable** `ali`"), "{value}");
        assert!(value.contains("Type: unsigned int"), "{value}");
        assert!(value.contains("in `main`"), "{value}");
        assert!(value.contains("unsigned int ali = 4"), "{value}");
    }

    #[test]
    /// Every declarator shape answers, not just the plain ones: a fn-pointer,
    /// a multi-dim array, and a bit-field field all used to hover as nothing
    /// because their own spans land on a trailing token — matching now goes by
    /// name inside the host aggregate's extent.
    fn hover_covers_fnptr_array_and_bitfield_fields() {
        let src = "\
struct FsWidget {
    int wid;
    int (*cb)(int);
    int cells[2][3];
    unsigned flags : 3;
    int in;
};
int main(void) { return 0; }
";
        let hover_at = |needle: &str, extra: usize| {
            let pos = position(src, needle, extra);
            let mut server = Server::new(AnalysisOptions::default());
            let uri = path_to_uri("/tmp/tuzo_lsp_unit/shapes.tuzo");
            server.handle(&json!({
                "jsonrpc": "2.0", "method": "textDocument/didOpen",
                "params": { "textDocument": {
                    "uri": uri, "languageId": "tuzo", "version": 1, "text": src,
                }},
            }));
            let out = server.handle(&json!({
                "jsonrpc": "2.0", "id": 40, "method": "textDocument/hover",
                "params": { "textDocument": { "uri": uri },
                            "position": position_json(pos) },
            }));
            out[0]["result"]["contents"]["value"]
                .as_str()
                .map(str::to_string)
        };

        let value = hover_at("int (*cb)", 7).expect("fn-ptr field hover");
        assert!(value.contains("**field** `cb`"), "{value}");
        assert!(value.contains("Type: int (*cb)(int)"), "{value}");
        assert!(
            value.contains("Size: 8 bytes, alignment 8 bytes"),
            "{value}"
        );

        let value = hover_at("int cells", 4).expect("array field hover");
        assert!(value.contains("**field** `cells`"), "{value}");
        assert!(value.contains("Type: int[2][3]"), "{value}");
        assert!(value.contains("Size: 24 bytes"), "{value}");

        let value = hover_at("unsigned flags", 9).expect("bit-field hover");
        assert!(value.contains("**field** `flags`"), "{value}");
        assert!(value.contains("3 bits (+29 bits padding)"), "{value}");

        let value = hover_at("int wid", 4).expect("plain field hover");
        assert!(value.contains("**field** `wid`"), "{value}");
    }

    #[test]
    /// Hovering an include path answers with a header card — the C-passthrough
    /// kind for C headers, the inlined kind for `.htu` — instead of nothing.
    fn hover_answers_on_include_paths() {
        let src = "\
#include <stdio.h>
#import <Foundation/Foundation.htu>
int main(void) { return 0; }
";
        let hover_at = |line: u32, character: u32| {
            let mut server = Server::new(AnalysisOptions::default());
            let uri = path_to_uri("/tmp/tuzo_lsp_unit/headers.tuzo");
            server.handle(&json!({
                "jsonrpc": "2.0", "method": "textDocument/didOpen",
                "params": { "textDocument": {
                    "uri": uri, "languageId": "tuzo", "version": 1, "text": src,
                }},
            }));
            let out = server.handle(&json!({
                "jsonrpc": "2.0", "id": 40, "method": "textDocument/hover",
                "params": { "textDocument": { "uri": uri },
                            "position": position_json(LspPosition { line, character }) },
            }));
            out[0]["result"]["contents"]["value"]
                .as_str()
                .map(str::to_string)
        };

        // On the path, and on either bracket.
        let value = hover_at(0, 12).expect("C header hover");
        assert!(value.contains("**header** `stdio.h`"), "{value}");
        assert!(value.contains("C header"), "{value}");
        let value = hover_at(0, 9).expect("opening bracket hover");
        assert!(value.contains("**header** `stdio.h`"), "{value}");
        let value = hover_at(1, 12).expect("tuzo header hover");
        assert!(
            value.contains("**header** `Foundation/Foundation.htu`"),
            "{value}"
        );
        assert!(value.contains("Tuzo header"), "{value}");
        // Off the path: no card, the line's keyword stays grammar-only. (The
        // document's `#import` cannot resolve in the unit harness — no include
        // search path — so later lines have no analysis to hover with; the
        // `#include` keyword itself needs none.)
        let value = hover_at(0, 3);
        assert!(
            !value.as_deref().is_some_and(|v| v.contains("**header**")),
            "{value:?}"
        );
    }

    #[test]
    /// Include paths come back as links over the whole bracketed span: a path
    /// the search directory resolves carries a file target, a system header
    /// nothing resolves keeps its range without one.
    fn include_paths_link_to_resolved_files() {
        let dir = std::env::temp_dir().join("tuzo_lsp_unit_links");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("helper.htu"), "// helper\n").unwrap();
        let src = "#import <helper.htu>\n#include <tuzo_no_such_header_xyz.h>\n";
        let mut server = Server::new(AnalysisOptions {
            search_dirs: vec![dir.to_string_lossy().to_string()],
            ..AnalysisOptions::default()
        });
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/links.tuzo");
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": src,
            }},
        }));
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 50, "method": "textDocument/documentLink",
            "params": { "textDocument": { "uri": uri } },
        }));
        let links = out[0]["result"].as_array().expect("links array");
        assert_eq!(links.len(), 2, "{links:?}");

        // The whole `<helper.htu>` — brackets included — is one link range
        // (end is exclusive, so it stops one past the `>`).
        let resolved = &links[0];
        assert_eq!(resolved["range"]["start"]["character"], 8, "{resolved:?}");
        assert_eq!(resolved["range"]["end"]["character"], 20, "{resolved:?}");
        let target = resolved["target"].as_str().expect("resolved target");
        assert!(target.ends_with("helper.htu"), "{target}");

        // A header no search dir and no system dir has: range, no target.
        // (stdio.h *does* resolve once the cc probe lists the SDK — that is
        // the clangd-parity behavior — so the miss case needs a real miss.)
        let unresolved = &links[1];
        assert!(unresolved.get("target").is_none(), "{unresolved:?}");
    }

    #[test]
    fn module_imports_link_hover_and_navigate_to_the_map_declaration() {
        let directory = std::env::temp_dir().join(format!("tuzo_lsp_module_links_{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let map_path = directory.join("Game.tuzomodmap");
        let map_text = "package Acme {\n    module Tools {\n        module Math { header \"Math.htu\" }\n    }\n}\n";
        std::fs::write(&map_path, map_text).unwrap();
        std::fs::write(directory.join("Math.htu"), "// module header\n").unwrap();
        let source = "@import Acme.Tools.Math;\n";
        let uri = path_to_uri(&directory.join("client.tuzo").to_string_lossy());
        let mut server = Server::new(AnalysisOptions::default());
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": { "uri": uri, "text": source, "version": 1, "languageId": "tuzo" } },
        }));

        let position = position(source, "Acme.Tools.Math", "Acme.Tools.".len());
        let definition = server.handle(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "textDocument/definition",
            "params": { "textDocument": { "uri": uri }, "position": position_json(position) },
        }));
        let location = &definition[0]["result"][0];
        assert_eq!(location["uri"], file_uri(&map_path.to_string_lossy()));
        assert_eq!(location["range"]["start"], json!({ "line": 2, "character": 15 }));
        assert_eq!(location["range"]["end"], json!({ "line": 2, "character": 19 }));

        let hover = server.handle(&json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/hover",
            "params": { "textDocument": { "uri": uri }, "position": position_json(position) },
        }));
        let markdown = hover[0]["result"]["contents"]["value"].as_str().unwrap();
        assert!(markdown.contains("Acme.Tools.Math"), "{markdown}");
        assert!(markdown.contains("Game.tuzomodmap"), "{markdown}");

        let links = server.handle(&json!({
            "jsonrpc": "2.0", "id": 3, "method": "textDocument/documentLink",
            "params": { "textDocument": { "uri": uri } },
        }));
        let link = &links[0]["result"][0];
        assert_eq!(link["range"]["start"], json!({ "line": 0, "character": 8 }));
        assert_eq!(link["range"]["end"], json!({ "line": 0, "character": 23 }));
        assert_eq!(link["target"], file_uri(&map_path.to_string_lossy()));
        std::fs::remove_dir_all(directory).unwrap();
    }

    /// The project's `compile_flags.txt` reaches the link resolver, not just
    /// the diagnostics: a header found only through the flags file's `-I` dir
    /// still gets a target (the LibUI-demo regression — the import analyzed
    /// clean while the underline was missing).
    #[test]
    fn a_flags_file_include_dir_reaches_document_links() {
        let dir = std::env::temp_dir().join("tuzo_lsp_unit_links_flags");
        std::fs::create_dir_all(dir.join("include")).unwrap();
        std::fs::write(dir.join("include/helper.htu"), "// helper\n").unwrap();
        // One flag per line; the relative dir resolves against this file's
        // own directory, clangd's rule.
        std::fs::write(dir.join("compile_flags.txt"), "-I include\n").unwrap();
        let src = "#import <helper.htu>\n";
        let mut server = Server::new(AnalysisOptions::default());
        let uri = path_to_uri(&dir.join("links.tuzo").to_string_lossy());
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": src,
            }},
        }));
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 51, "method": "textDocument/documentLink",
            "params": { "textDocument": { "uri": uri } },
        }));
        let links = out[0]["result"].as_array().expect("links array");
        assert_eq!(links.len(), 1, "{links:?}");
        let target = links[0]["target"].as_str().expect("target via flags file");
        assert!(target.ends_with("include/helper.htu"), "{target}");
    }

    #[test]
    /// The cc probe parser reads the driver's search-list block and nothing
    /// else — framework annotations stripped, prose after the list ignored.
    fn cc_search_list_parses_to_directories() {
        let text = "\
#include <...> search starts here:
 /usr/local/include
 /Library/Developer/CommandLineTools/SDKs/MacOSX.sdk/usr/include
 /Library/Developer/CommandLineTools/SDKs/MacOSX.sdk/System/Library/Frameworks (framework directory)
End of search list.
noise after the list
";
        let dirs = parse_cc_search_list(text);
        assert_eq!(dirs.len(), 3, "{dirs:?}");
        assert!(dirs[0].ends_with("/usr/local/include"), "{dirs:?}");
        assert!(
            !dirs[2].ends_with("(framework directory)"),
            "annotation must be stripped: {dirs:?}"
        );
    }

    #[test]
    #[ignore] // probe: decode semantic tokens for the screenshot's white shapes
    fn probe_semantic_shapes() {
        let src = "\
#define FSQ_MAX(a, b) ((a) > (b) ? (a) : (b))
static int fs_double_it(int v) { return v * 2; }
static void sec1_c_superset(void) {
    int x1 = 10, x2 = 20;
    int *pa = &x1, *pb = &x2;
    printf(\"1.1 %d\\n\", *pa, *pb);
    int (*fp)(int) = fs_double_it;
    memset(&x1, 0, sizeof(x1));
    struct FsWidget { int wid; int (*cb)(int); };
    struct FsWidget w;
    w.cb = fs_double_it;
    w.wid = 7;
    w.cells[0] = 1;
    int r = FSQ_MAX(x1, x2);
}
int main(void) { return 0; }
";
        let names = [
            "namespace",
            "class",
            "type",
            "enum",
            "function",
            "variable",
            "property",
            "macro",
            "enumMember",
        ];
        let analyzed = analyze(src);
        let data = analyzed.index.semantic_tokens(src);
        let mut i = 0;
        let mut line = 0;
        let mut character = 0;
        while i < data.len() {
            if data[i] > 0 {
                line += data[i];
                character = data[i + 1];
            } else {
                character += data[i + 1];
            }
            let (len, ty) = (data[i + 2], data[i + 3]);
            let text: String = src.lines().nth(line as usize).unwrap()
                [character as usize..(character + len) as usize]
                .to_string();
            println!(
                "L{line:>3} c{character:>3} {:<10} {ty:<2} `{text}`",
                names[ty as usize]
            );
            i += 5;
        }
    }

    /// Decode the delta stream into (line, character, length, type, modifiers).
    fn semantic_token_triples(data: &[u32]) -> Vec<(u32, u32, u32, u8, u8)> {
        let mut out = Vec::new();
        let (mut line, mut character) = (0u32, 0u32);
        let mut i = 0;
        while i + 4 < data.len() {
            if data[i] > 0 {
                line += data[i];
                character = data[i + 1];
            } else {
                character += data[i + 1];
            }
            out.push((
                line,
                character,
                data[i + 2],
                data[i + 3] as u8,
                data[i + 4] as u8,
            ));
            i += 5;
        }
        out
    }

    /// The token at a word written on the line containing `line_needle`.
    fn token_for(
        src: &str,
        tokens: &[(u32, u32, u32, u8, u8)],
        line_needle: &str,
        word: &str,
    ) -> Option<(u8, u8)> {
        let (line, text) = src
            .lines()
            .enumerate()
            .find(|(_, text)| text.contains(line_needle))?;
        let character = text.find(word)? as u32;
        tokens
            .iter()
            .find(|t| t.0 == line as u32 && t.1 == character && t.2 == word.len() as u32)
            .map(|t| (t.3, t.4))
    }

    #[test]
    fn semantic_tokens_resolve_namespaced_value_struct() {
        let src = "\
@namespace People
struct Person { int age; };
@implementation struct Person
@end
@namespace Inner
Person inside;
@endns
@endns
People :: Person outside;
";
        let analyzed = analyze(src);
        let tokens = semantic_token_triples(&analyzed.index.semantic_tokens(src));
        for line in ["struct Person", "Person inside", "Person outside"] {
            assert_eq!(
                token_for(src, &tokens, line, "Person"),
                Some((1, 0)),
                "{line}"
            );
        }
        assert_eq!(
            token_for(src, &tokens, "Person outside", "People"),
            Some((0, 0))
        );
    }

    #[test]
    fn semantic_tokens_classify_c23_keywords_and_tuzo_spellings() {
        let src = "\
async int work(void) { return await [NPTask spawn:async ^ int (void) { return 1; }]; }
@interface Foo
- (void)bar:(int)x other:(id)y;
- async (int)load:(int)uid throws(int);
@end
@implementation Foo
- (void)bar:(int)x other:(id)y {
    constexpr int n = 1;
    auto m = 2;
    NPTask<int> t = [NPTask spawn:async ^ int (void) { return n + m; }];
    x = x + 1;
    (void)y;
    (void)t;
    (void)n;
}
@end
";
        let analyzed = analyze(src);
        let tokens = semantic_token_triples(&analyzed.index.semantic_tokens(src));

        // C23 keywords are keyword-colored by the classifier (not the grammar).
        assert_eq!(
            token_for(src, &tokens, "constexpr int n", "constexpr"),
            Some((9, 0))
        );
        assert_eq!(token_for(src, &tokens, "throws(int)", "throws"), None);
        // Tuzo's type spellings read as types, like any other type name.
        assert_eq!(token_for(src, &tokens, "auto m", "auto"), Some((2, 0)));
        assert_eq!(
            token_for(src, &tokens, "NPTask<int> t", "NPTask"),
            Some((2, 0))
        );
        // The task selectors are builtin class methods.
        assert_eq!(
            token_for(src, &tokens, "spawn:async", "spawn"),
            Some((4, 1))
        );
        assert_eq!(token_for(src, &tokens, "async int work", "async"), Some((9, 4)));
        assert_eq!(token_for(src, &tokens, "async ^", "async"), Some((9, 4)));
        assert_eq!(token_for(src, &tokens, "await [", "await"), Some((9, 0)));
        // Declaration-site parameters (the `@implementation` half) are variables.
        assert_eq!(
            token_for(src, &tokens, "- (void)bar:(int)x other:(id)y {", "x"),
            Some((5, 0))
        );
        assert_eq!(
            token_for(src, &tokens, "- (void)bar:(int)x other:(id)y {", "y"),
            Some((5, 0))
        );
    }

    #[test]
    fn c17_dialect_leaves_c23_spellings_as_identifiers() {
        let src = "int constexpr = 1;\nint main(void) { return constexpr; }\n";
        let mut options = AnalysisOptions::default();
        options.c23 = false;
        let analyzed = analyze_for_editor(
            "/tmp/tuzo_lsp_unit/c17.tuzo",
            src,
            &options,
            &no_open_files(),
        );
        let tokens = semantic_token_triples(&analyzed.index.semantic_tokens(src));
        assert!(
            !tokens.iter().any(|t| t.3 == 9),
            "under -std=c17 `constexpr` is a plain identifier: {tokens:?}"
        );
    }

    #[test]
    fn attribute_lists_are_left_to_the_grammar() {
        let src = "[[gnu::packed]] struct P { char c; int i; };\nint main(void) { return 0; }\n";
        let analyzed = analyze(src);
        let tokens = semantic_token_triples(&analyzed.index.semantic_tokens(src));
        assert_eq!(
            token_for(src, &tokens, "[[gnu::packed]]", "gnu"),
            None,
            "the scope word is grammar-scoped, never index-resolved: {tokens:?}"
        );
        assert_eq!(
            token_for(src, &tokens, "[[gnu::packed]]", "packed"),
            None,
            "the attribute name is grammar-scoped: {tokens:?}"
        );
    }

    #[test]
    fn module_hover_and_open_buffer_exports() {
        let directory =
            std::env::temp_dir().join(format!("tuzo-lsp-modules-{}", std::process::id()));
        let map = directory.join("module.tuzomodmap");
        std::fs::create_dir_all(directory.join("Tools")).unwrap();
        std::fs::write(&map, "package Acme { module Tools { module Math { header \"Tools/Math.htu\" } } }").unwrap();
        let module = directory.join("Tools/Math.htu");
        let source = "@namespace Demo\nextern \"C\" int add(void);\n@endns\n";
        std::fs::write(&module, source).unwrap();
        let client = "@import Acme.Tools.Math;\nint main(void) { return Demo::add(); }\n";
        let mut server = Server::new(AnalysisOptions::default());
        let module_uri = path_to_uri(module.to_str().unwrap());
        let client_uri = path_to_uri(directory.join("client.tuzo").to_str().unwrap());
        for (uri, text) in [(&module_uri, source), (&client_uri, client)] {
            let result = server.handle(&json!({
                "jsonrpc": "2.0", "method": "textDocument/didOpen",
                "params": { "textDocument": { "uri": uri, "text": text, "version": 1, "languageId": "tuzo" } },
            }));
            assert!(
                !result
                    .iter()
                    .any(|msg| msg.to_string().contains("undeclared function")),
                "{result:?}"
            );
        }
        for (uri, text, needle, expected) in [
            (&module_uri, source, "extern", "C language linkage"),
            (&module_uri, source, "C\"", "C language linkage"),
            (&client_uri, client, "@import", "public interface"),
            (&client_uri, client, "Math", "Acme.Tools.Math"),
            (&client_uri, client, "add()", "**function** `Demo::add`"),
        ] {
            let result = server.handle(&json!({
                "jsonrpc": "2.0", "id": 1, "method": "textDocument/hover",
                "params": { "textDocument": { "uri": uri }, "position": position_json(position(text, needle, 0)) },
            }));
            assert!(
                result[0]["result"]["contents"]["value"]
                    .as_str()
                    .is_some_and(|card| card.contains(expected)),
                "{needle}: {result:?}"
            );
        }
        for (uri, text, directive, parts) in [
            (&client_uri, client, "@import", ["Acme", "Tools", "Math"]),
        ] {
            let tokens = semantic_token_triples(&server.indexes[uri].semantic_tokens(text));
            for part in parts {
                assert_eq!(token_for(text, &tokens, directive, part), Some((0, 0)));
            }
        }
        let end = position(client, "Acme.Tools.Math", "Acme.Tools.Ma".len());
        let result = server.handle(&json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/completion",
            "params": { "textDocument": { "uri": client_uri }, "position": position_json(end) },
        }));
        let items = result[0]["result"]["items"].as_array().unwrap();
        let module_item = items
            .iter()
            .find(|item| item["label"] == "Acme.Tools.Math")
            .unwrap();
        let end = position(client, "Acme.Tools.Math", "Acme.Tools.Math".len());
        assert_eq!(
            module_item["textEdit"],
            json!({
                "range": range_json(LspRange { start: position(client, "Acme.Tools.Math", 0), end }),
                "newText": "Acme.Tools.Math",
            })
        );
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn inferred_range_bindings_use_their_loop_scope() {
        let source = "int probe(void) {\n    long row = 1;\n    for (auto row in row ..< 4) {\n        (void)row;\n        for (int row in 0 ... 1) (void)row;\n        (void)(row + 1);\n    }\n    (void)(row + 2);\n    for (auto hidden in 0 ..< 2) (void)hidden;\n    return 0;\n}\n";
        let analyzed = analyze_for_editor(
            "/tmp/lsp_range.tuzo",
            source,
            &AnalysisOptions::default(),
            &|_| None,
        );
        assert!(
            analyzed.diagnostics.is_empty(),
            "{:?}",
            analyzed.diagnostics
        );
        let index = analyzed.index;
        for (needle, offset, spelling, definition) in [
            ("in row", 3, "long", None),
            ("(void)row;", 6, "long", Some("auto row")),
            ("1) (void)row;", 9, "int", Some("int row")),
            ("row + 1", 0, "long", Some("auto row")),
            ("row + 2", 0, "long", None),
        ] {
            let pos = position(source, needle, offset);
            assert_eq!(
                index.local_at(pos, "row").unwrap().type_spelling,
                spelling,
                "{needle}"
            );
            let definitions = index.definitions_at(source, pos);
            assert_eq!(
                definitions.first().map(|d| d.range.start),
                definition.map(|d| position(source, d, d.len() - 3)),
                "{needle}"
            );
        }
        let inner_use = position(source, "1) (void)row;", 9);
        assert_eq!(index.complete_locals("row", inner_use)[0].detail, "int");
        let outside = position(source, "return 0", 0);
        assert!(index.complete_locals("hidden", outside).is_empty());
        assert!(index.complete_locals("__tuzo", inner_use).is_empty());
    }

    #[test]
    fn for_in_completion_replaces_only_the_separator_prefix() {
        let uri = "file:///tmp/for_in_completion.tuzo";
        for (header, needle, typed, expected) in [
            ("for (auto row ) {}", "row ", 0, true),
            ("for (auto row i) {}", "row i", 1, true),
            ("for (int in = 0; in < 3; ++in) {}", "int in", 2, false),
            ("for (auto row in 0..<2) {}", "row in", 2, false),
        ] {
            let text = format!("void f(void) {{ {header} }}");
            let mut server = Server::new(AnalysisOptions::default());
            server.handle(&json!({
                "jsonrpc": "2.0", "method": "textDocument/didOpen",
                "params": { "textDocument": { "uri": uri, "text": text, "version": 1, "languageId": "tuzo" } },
            }));
            let end = position(&text, needle, needle.len());
            let result = server.handle(&json!({
                "jsonrpc": "2.0", "id": 1, "method": "textDocument/completion",
                "params": { "textDocument": { "uri": uri }, "position": position_json(end) },
            }));
            let items = result[0]["result"]["items"].as_array().unwrap();
            let separator = items
                .iter()
                .find(|item| item["detail"] == "for-in separator");
            assert_eq!(separator.is_some(), expected, "{header}");
            if let Some(item) = separator {
                let start = position(&text, needle, needle.len() - typed);
                assert_eq!(
                    item["textEdit"],
                    json!({
                        "range": range_json(LspRange { start, end }), "newText": "in",
                    })
                );
            }
        }
    }

    #[test]
    fn recently_added_syntax_hover_is_contextual() {
        let source = "#embed \"asset.bin\" limit(4) prefix(suffix) __suffix__(1) if_empty(0)\n- async (int)load;\nint async = 0;\n";
        for (needle, fragment) in [
            ("#embed", "binary resource"),
            ("limit", "maximum"),
            ("prefix", "before"),
            ("__suffix__", "after"),
            ("if_empty", "zero bytes"),
            ("async (int)", "await"),
        ] {
            assert!(
                recent_syntax_hover(source, position(source, needle, 1), true)
                    .is_some_and(|card| card.contains(fragment)),
                "{needle}"
            );
        }
        assert!(recent_syntax_hover(source, position(source, "async =", 1), true).is_none());
        assert!(recent_syntax_hover(source, position(source, "suffix)", 1), true).is_none());
        assert!(recent_syntax_hover(source, position(source, "limit", 1), false).is_none());
    }

    #[test]
    fn attribute_completion_replaces_only_the_name() {
        for (marked, name, expected) in [
            ("[[|", "deprecated", "[[deprecated"),
            ("[[no|]] int f(void);", "nodiscard", "[[nodiscard]] int f(void);"),
            ("[[de|pr]]", "deprecated", "[[deprecated]]"),
            ("[[gn|::packed]]", "gnu", "[[gnu::packed]]"),
            ("[[tu|]]", "tuzo::arc_cleanup", "[[tuzo::arc_cleanup]]"),
            ("[[tu|::arc_cleanup]]", "tuzo", "[[tuzo::arc_cleanup]]"),
            ("[[tuzo::|]]", "arc_cleanup", "[[tuzo::arc_cleanup]]"),
            ("[[tuzo::arc_cl|eanup]]", "arc_cleanup", "[[tuzo::arc_cleanup]]"),
            ("struct [[gnu::pa|]] S;", "packed", "struct [[gnu::packed]] S;"),
            ("[[__clang__::life|]]", "lifetimebound", "[[__clang__::lifetimebound]]"),
            ("[[gnu::warn_un|]]", "warn_unused_result", "[[gnu::warn_unused_result]]"),
            ("[ [no|] ]", "noreturn", "[ [noreturn] ]"),
            (
                "[[deprecated(\"\u{1f980} [[, ]]\"), ma|]]",
                "maybe_unused",
                "[[deprecated(\"\u{1f980} [[, ]]\"), maybe_unused]]",
            ),
            (
                "[[deprecated,\n /* [[ not an opener */ no|]]",
                "nodiscard",
                "[[deprecated,\n /* [[ not an opener */ nodiscard]]",
            ),
        ] {
            let caret = marked.find('|').unwrap();
            let text = marked.replacen('|', "", 1);
            let items = attribute_completion(&text, SourceFile::offset_to_lsp(&text, caret), true, true)
                .unwrap_or_else(|| panic!("expected attribute context for {marked}"));
            let item = items.iter().find(|item| item["label"] == name)
                .unwrap_or_else(|| panic!("expected {name} for {marked}: {items:?}"));
            let edit = &item["textEdit"];
            let offset = |end: &str| {
                let point = &edit["range"][end];
                SourceFile::lsp_to_offset(&text, LspPosition {
                    line: point["line"].as_u64().unwrap() as u32,
                    character: point["character"].as_u64().unwrap() as u32,
                }).unwrap()
            };
            let mut completed = text.clone();
            completed.replace_range(offset("start")..offset("end"), edit["newText"].as_str().unwrap());
            assert_eq!(completed, expected, "{marked}");
        }
    }

    #[test]
    fn attribute_completion_ignores_non_attribute_contexts() {
        for marked in [
            "// [[de|",
            "/* [[de| */",
            "[[deprecated, /* no| */ ]]",
            "const char *s = \"[[de|\";",
            "[[deprecated(\"de|\")]]",
            "[[deprecated(1, no|)]]",
            "[[nodiscard]] int i|",
            "[[|Box alloc] init]",
            "[[Bo|x alloc] init]",
            "[[Box al|loc] init]",
            "[[Box|] init]",
            "[[Box|",
        ] {
            let caret = marked.find('|').unwrap();
            let text = marked.replacen('|', "", 1);
            assert!(attribute_completion(&text, SourceFile::offset_to_lsp(&text, caret), true, true).is_none(), "{marked}");
        }
    }

    #[test]
    fn attribute_completion_uses_the_document_dialect() {
        let uri = "file:///tmp/attribute_completion.tuzo";
        let text = "[[de]] int f(void);";
        for c23 in [false, true] {
            let mut server = Server::new(AnalysisOptions {
                c23,
                ..Default::default()
            });
            server.handle(&json!({
                "jsonrpc": "2.0", "method": "textDocument/didOpen",
                "params": { "textDocument": { "uri": uri, "text": text, "version": 1, "languageId": "tuzo" } },
            }));
            let result = server.handle(&json!({
                "jsonrpc": "2.0", "id": 1, "method": "textDocument/completion",
                "params": { "textDocument": { "uri": uri }, "position": position_json(position(text, "de", 2)) },
            }));
            let items = result[0]["result"]["items"].as_array().unwrap();
            assert_eq!(items.iter().any(|item| item["detail"] == "C23 attribute"), c23);
        }
    }

    #[test]
    fn arc_cleanup_completion_and_hover_follow_tuzo_mode() {
        let uri = "file:///tmp/arc_cleanup_attribute.htu";
        let text = "[[\n  tuzo::arc_cleanup\n]]\n@interface Widget\n@end\n";
        for (c23, pure_c) in [(false, None), (true, Some(false)), (true, Some(true))] {
            let tuzo = pure_c != Some(true);
            let mut server = Server::new(AnalysisOptions { c23, pure_c, ..Default::default() });
            server.handle(&json!({
                "jsonrpc": "2.0", "method": "textDocument/didOpen",
                "params": { "textDocument": { "uri": uri, "text": text, "version": 1, "languageId": "tuzo" } },
            }));
            let result = server.handle(&json!({
                "jsonrpc": "2.0", "id": 1, "method": "textDocument/completion",
                "params": { "textDocument": { "uri": uri }, "position": position_json(position(text, "arc_cleanup", 4)) },
            }));
            let items = result[0]["result"]["items"].as_array().unwrap();
            assert_eq!(items.iter().any(|item| item["label"] == "arc_cleanup"), tuzo);
            for word in ["tuzo", "arc_cleanup"] {
                let result = server.handle(&json!({
                    "jsonrpc": "2.0", "id": 2, "method": "textDocument/hover",
                    "params": { "textDocument": { "uri": uri }, "position": position_json(position(text, word, 2)) },
                }));
                let card = result[0]["result"]["contents"]["value"].as_str();
                assert_eq!(card, tuzo.then_some(ARC_CLEANUP_MARKDOWN), "{word}");
            }
        }
    }

    #[test]
    fn arc_cleanup_hover_requires_the_scoped_attribute_name() {
        for marked in [
            "[[arc_|cleanup]]",
            "[[other::arc_|cleanup]]",
            "[[tuzo::arc_clean|up_extra]]",
            "[[tuzo::deprecated(arc_|cleanup)]]",
            "// [[tuzo::arc_|cleanup]]",
            "const char *s = \"[[tuzo::arc_|cleanup]]\";",
            "int arc_|cleanup;",
            "[[tuzo::arc_|cleanup alloc] init]",
        ] {
            let caret = marked.find('|').unwrap();
            let text = marked.replacen('|', "", 1);
            assert!(attribute_hover_markdown(&text, SourceFile::offset_to_lsp(&text, caret), true).is_none(), "{marked}");
        }
    }

    #[test]
    fn embed_completion_uses_the_document_dialect_and_parameter_context() {
        let uri = "file:///tmp/embed_completion.tuzo";
        let text = "#embed <asset.bin> li\n#embed <asset.bin> prefix(li)\n";
        for c23 in [false, true] {
            let mut server = Server::new(AnalysisOptions {
                c23,
                ..Default::default()
            });
            server.handle(&json!({
                "jsonrpc": "2.0", "method": "textDocument/didOpen",
                "params": { "textDocument": { "uri": uri, "text": text, "version": 1, "languageId": "tuzo" } },
            }));
            for (needle, offset, expected) in [(" li\n", 3, c23), ("prefix(li", 9, false)] {
                let end = position(text, needle, offset);
                let result = server.handle(&json!({
                    "jsonrpc": "2.0", "id": 1, "method": "textDocument/completion",
                    "params": { "textDocument": { "uri": uri }, "position": position_json(end) },
                }));
                let items = result[0]["result"]["items"].as_array().unwrap();
                let limit = items.iter().find(|item| item["label"] == "limit");
                assert_eq!(limit.is_some(), expected, "{needle:?} in C23 {c23}");
                if let Some(item) = limit {
                    let start = position(text, needle, offset - 2);
                    assert_eq!(
                        item["textEdit"],
                        json!({
                            "range": range_json(LspRange { start, end }), "newText": "limit",
                        })
                    );
                }
            }
        }
    }

    #[test]
    fn c23_highlights_typeof_unqual_and_dialect_completion_is_scoped() {
        let source =
            "int main(void) {\n    __typeof_unqual((const int){1}) value;\n    return value;\n}\n";
        let mut options = AnalysisOptions {
            c23: true,
            ..Default::default()
        };
        let mut args = vec!["tuzoc".to_string(), "-std=c23".to_string()];
        apply_flags(&args, None, None, &mut options);
        let analyzed = analyze_for_editor("/tmp/c23_scope.tuzo", source, &options, &|_| None);
        assert!(
            !analyzed.diagnostics.iter().any(|d| d["severity"] == 1),
            "{:?}",
            analyzed.diagnostics
        );
        let tokens = semantic_token_triples(&analyzed.index.semantic_tokens(source));
        assert!(
            tokens
                .iter()
                .any(|(_, start, len, token, _)| *start == 4 && *len == 15 && *token == 9),
            "{tokens:?}"
        );
        args = vec!["tuzoc".to_string(), "-std=c17".to_string()];
        apply_flags(&args, None, None, &mut options);
        assert_eq!(options.c23, false);
    }

    #[test]
    fn for_in_editor_modes_and_collection_types() {
        let path = "/tmp/tuzo_lsp_unit/for_in.tuzo";
        let source = "#import <Foundation/Foundation.htu>\nvoid probe(NPArray<NPNumber> numbers, NPStride stride) {\n    int in = 0;\n    for (auto item in numbers) (void)[item intValue];\n    for (auto count in stride) in += count;\n    for (in in 0..<2) in += 1;\n}\n";
        let options = AnalysisOptions {
            search_dirs: vec![
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../include")
                    .canonicalize()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
            ],
            ..Default::default()
        };
        let analyzed = analyze_for_editor(path, source, &options, &|_| None);
        assert!(
            !analyzed.diagnostics.iter().any(|d| d["severity"] == 1),
            "{:?}",
            analyzed.diagnostics
        );
        let index = analyzed.index;
        for (name, reference, detail) in [
            ("item", "item intValue", "NPNumber"),
            ("count", "count;", "long long"),
        ] {
            let pos = position(source, reference, 0);
            assert_eq!(
                index.local_hover_at(pos, name).unwrap().0.type_spelling,
                detail
            );
            assert_eq!(
                index.definitions_at(source, pos)[0].range.start,
                position(source, &format!("{name} in"), 0)
            );
        }
        assert!(index.is_for_in_separator(position(source, "in numbers", 0)));
        assert!(!index.is_for_in_separator(position(source, "in += count", 0)));
        assert_eq!(
            index
                .local_at(position(source, "in += 1", 0), "in")
                .unwrap()
                .type_spelling,
            "int"
        );

        for standard in ["-std=c89", "-std=c90"] {
            let mut options = options.clone();
            apply_flags(&["tuzoc".into(), standard.into()], None, None, &mut options);
            let source = "#import <Foundation/Foundation.htu>\nvoid probe(NPStride stride) {\n    int x;\n    for (x in 0..<3) (void)x;\n    for (x in stride) (void)x;\n    for (int x in stride) (void)x;\n}\n";
            let doc = analyze_for_editor(path, source, &options, &|_| None);
            let errors: Vec<_> = doc
                .diagnostics
                .iter()
                .filter(|d| d["severity"] == 1)
                .collect();
            assert_eq!(errors.len(), 1, "{standard}: {errors:?}");
            assert_eq!(
                errors[0]["message"],
                "C89/C90 requires the for-in variable to be declared before the loop"
            );
            assert_eq!(
                errors[0]["range"]["start"],
                position_json(position(source, "int x in stride", 0))
            );
        }

        let range = "int probe(void) { for (auto row in 0..<3) return row; return 0; }";
        for (flags, accepted) in [
            (&["-std=c89", "-ffreestanding"][..], false),
            (&["-std=c90"][..], false),
            (&["-std=c99"][..], true),
            (&["-std=c23", "-x=tuzo"][..], true),
            (&["-std=c23", "-x=c"][..], false),
            (&["-pipeline=legacy"][..], true),
            (&["-tuir-backend=c"][..], true),
        ] {
            let mut options = AnalysisOptions::default();
            let args = std::iter::once("tuzoc")
                .chain(flags.iter().copied())
                .map(str::to_string)
                .collect::<Vec<_>>();
            apply_flags(&args, None, None, &mut options);
            let doc = analyze_for_editor(path, range, &options, &|_| None);
            assert_eq!(
                !doc.diagnostics.iter().any(|d| d["severity"] == 1),
                accepted,
                "{flags:?}: {:?}",
                doc.diagnostics
            );
        }
    }

    #[test]
    fn llvm_syntax_hover_and_backend_diagnostics() {
        let source = "#import <Foundation/Foundation.htu>\n@interface Probe : NPObject\n- final (int)value;\n@end\n@implementation Probe\n- (int)value { return 1; }\n- (int)helper direct { return 2; }\n@end\n__attribute__((np_returns_retained)) Probe make(void);\n__attribute__((np_returns_not_retained)) Probe borrow(Probe p);\nint final = 1;\n";
        for (needle, expected) in [
            ("final (int)", "cannot override"),
            ("direct {", "direct dispatch"),
            ("np_returns_retained", "owned (+1)"),
            ("np_returns_not_retained", "borrowed (+0)"),
        ] {
            assert!(
                recent_syntax_hover(source, position(source, needle, 0), true)
                    .is_some_and(|card| card.contains(expected)),
                "{needle}"
            );
        }
        assert!(recent_syntax_hover(source, position(source, "final =", 0), true).is_none());
        let async_source = "async void work(void);\nint async = 0;";
        assert!(
            recent_syntax_hover(async_source, position(async_source, "async void", 0), true)
                .is_some_and(|card| card.contains("obtained with `await`"))
        );
        assert!(
            recent_syntax_hover(async_source, position(async_source, "async =", 0), true).is_none()
        );
        let path = "/tmp/tuzo_lsp_unit/llvm_syntax.tuzo";
        let options_for = |backend: Option<&str>| AnalysisOptions {
            search_dirs: vec![
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../include")
                    .canonicalize()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
            ],
            tuir_backend: backend.map(str::to_string),
            ..Default::default()
        };
        for backend in [None, Some("llvm"), Some("legacy"), Some("c")] {
            let analyzed = analyze_for_editor(path, source, &options_for(backend), &|_| None);
            let backend_errors = analyzed
                .diagnostics
                .iter()
                .filter(|diagnostic| {
                    diagnostic["message"]
                        .as_str()
                        .is_some_and(|message| message.contains("TUIR LLVM pipeline"))
                })
                .count();
            let llvm = matches!(backend, None | Some("llvm"));
            assert_eq!(
                backend_errors,
                if llvm { 0 } else { 3 },
                "{:?}",
                analyzed.diagnostics
            );
            if llvm {
                for source in [
                    include_str!("../../../tests/golden/65_llvm_methods/methods.tuzo"),
                    include_str!("../../../tests/golden/65_llvm_methods/return_ownership.tuzo"),
                ] {
                    let golden = analyze_for_editor(path, source, &options_for(backend), &|_| None);
                    assert!(
                        !golden
                            .diagnostics
                            .iter()
                            .any(|diagnostic| diagnostic["severity"] == 1),
                        "{:?}",
                        golden.diagnostics
                    );
                }
            }
        }
        let options = options_for(Some("llvm"));
        let invalid = "#import <Foundation/Foundation.htu>\n@interface Base : NPObject\n- final (int)value;\n@end\n@interface Child : Base\n- (int)value;\n@end\n";
        let analyzed = analyze_for_editor(path, invalid, &options, &|_| None);
        let messages = analyzed
            .diagnostics
            .iter()
            .filter_map(|diagnostic| diagnostic["message"].as_str())
            .collect::<Vec<_>>();
        assert!(
            messages
                .iter()
                .any(|message| message.contains("override final method")),
            "{messages:?}"
        );
        let invalid_return = "__attribute__((np_returns_retained)) int bad(void);";
        let analyzed = analyze_for_editor(path, invalid_return, &options, &|_| None);
        assert!(
            analyzed.diagnostics.iter().any(|diagnostic| {
                diagnostic["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("require a Tuzo object pointer result"))
            }),
            "{:?}",
            analyzed.diagnostics
        );
    }

    #[test]
    fn hover_covers_c23_keywords_attributes_and_tuzo_type_spellings() {
        let src = "\
[[gnu::packed]] struct Packed { char c; int i; };
[[deprecated]] typedef int OldWidth;
constexpr int limit = 3;
_BitInt(12) small = 1;
int main(void) {
    auto n = limit;
    NPTask<int> t = [NPTask spawn:async ^ int (void) { return n + (int)small; }];
    (void)t;
    return 0;
}
";
        let hover_at = |needle: &str| {
            let pos = position(src, needle, 0);
            let mut server = Server::new(AnalysisOptions::default());
            let uri = path_to_uri("/tmp/tuzo_lsp_unit/c23_hover.tuzo");
            server.handle(&json!({
                "jsonrpc": "2.0", "method": "textDocument/didOpen",
                "params": { "textDocument": {
                    "uri": uri, "languageId": "tuzo", "version": 1, "text": src,
                }},
            }));
            let out = server.handle(&json!({
                "jsonrpc": "2.0", "id": 31, "method": "textDocument/hover",
                "params": { "textDocument": { "uri": uri },
                            "position": position_json(pos) },
            }));
            out[0]["result"]["contents"]["value"]
                .as_str()
                .map(String::from)
        };

        let value = hover_at("constexpr").expect("constexpr hover");
        assert!(value.contains("compile-time constant"), "{value}");
        let value = hover_at("_BitInt").expect("_BitInt hover");
        assert!(value.contains("bit-precise"), "{value}");
        let value = hover_at("auto").expect("auto hover");
        assert!(value.contains("storage-class specifier"), "{value}");
        assert!(
            value.contains("initializer determines the object's type"),
            "{value}"
        );
        let value = hover_at("NPTask<int>").expect("NPTask hover");
        assert!(value.contains("task-handle"), "{value}");
        let value = hover_at("spawn:async").expect("spawn hover");
        assert!(value.contains("spawn"), "{value}");
        // Attributes: the whole list is answered, including the gnu scope.
        let value = hover_at("gnu::packed").expect("gnu hover");
        assert!(value.contains("attribute namespace"), "{value}");
        let value = hover_at("packed]]").expect("packed hover");
        assert!(value.contains("GNU") && value.contains("packed"), "{value}");
        let value = hover_at("deprecated").expect("deprecated hover");
        assert!(value.contains("deprecated"), "{value}");
    }

    #[test]
    /// stdlib calls (`printf`, `memset` — headers the analysis never parses),
    /// member accesses after `.`/`->` (`w.cb`, `w.wid`, `w.cells`), locals in
    /// comma declaration chains, and macro uses. Keywords like `sizeof` stay
    /// grammar-colored (no semantic token).
    fn semantic_tokens_cover_stdlib_member_and_macro_shapes() {
        // The include is what arms the C surface: symbols come from the
        // toolchain for exactly the headers the document includes (a document
        // without the include has no `printf` to color — clangd's semantics).
        let src = "\
#include <stdio.h>
#include <string.h>
#define FSQ_MAX(a, b) ((a) > (b) ? (a) : (b))
static int fs_double_it(int v) { return v * 2; }
static void sec1_c_superset(void) {
    int x1 = 10, x2 = 20;
    printf(\"1.1 %d\\n\", x1, x2);
    memset(&x1, 0, sizeof(x1));
    struct FsWidget { int wid; int (*cb)(int); };
    struct FsWidget w;
    w.cb = fs_double_it;
    w.wid = 7;
    int r = FSQ_MAX(x1, x2);
}
int main(void) { return 0; }
";
        // Decode the delta stream into (line, character, type) triples.
        let decoded = |data: &[u32]| -> Vec<(u32, u32, u32)> {
            let mut out = Vec::new();
            let (mut line, mut character) = (0u32, 0u32);
            let mut i = 0;
            while i + 4 < data.len() {
                if data[i] > 0 {
                    line += data[i];
                    character = data[i + 1];
                } else {
                    character += data[i + 1];
                }
                out.push((line, character, data[i + 3]));
                i += 5;
            }
            out
        };
        let at = |decoded: &[(u32, u32, u32)], line: u32, character: u32| -> u32 {
            decoded
                .iter()
                .find(|(l, c, _)| *l == line && *c == character)
                .map(|(_, _, t)| *t)
                .unwrap_or(u32::MAX)
        };
        const FUNCTION: u32 = 4;
        const VARIABLE: u32 = 5;
        const PROPERTY: u32 = 6;
        const MACRO: u32 = 7;

        let tokens = decoded(&analyze(src).index.semantic_tokens(src));

        // C stdlib calls color as functions (lines 0–1 are the includes; a
        // header the document does not include arms no symbols).
        assert_eq!(at(&tokens, 6, 4), FUNCTION, "printf");
        assert_eq!(at(&tokens, 7, 4), FUNCTION, "memset");
        // Member accesses after `.` color as properties.
        assert_eq!(at(&tokens, 10, 6), PROPERTY, "w.cb");
        assert_eq!(at(&tokens, 11, 6), PROPERTY, "w.wid");
        // Locals — comma chains included — color as variables.
        assert_eq!(at(&tokens, 5, 8), VARIABLE, "x1");
        assert_eq!(at(&tokens, 5, 17), VARIABLE, "x2");
        // The macro use colors as a macro.
        assert_eq!(at(&tokens, 12, 12), MACRO, "FSQ_MAX use");
        // sizeof stays grammar-colored: no token at its position.
        assert_ne!(at(&tokens, 7, 15), VARIABLE, "sizeof must not tokenize");
    }

    #[test]
    /// The @property attribute list holds no symbols: clangd answers nothing
    /// there and clang's grammar colors the words (keyword.other.property.
    /// attribute). Tuzo used to hover a bare `copy` as "method copy in
    /// NPArray" — the member search matched any class's `- copy` — and sent
    /// the same `method` semantic token.
    fn property_attribute_list_is_symbol_free() {
        // No #import: the test harness arms no include paths for it, and the
        // guards under test need only this document's own declarations (the
        // member match for `copy` comes from the `- (id)copy;` below).
        let src = "\
@interface FsAnnotated : NPObject
@property (nonatomic, copy, nullable) NPString label;
@property (nonatomic, nonnull) NPString tag;
- (id)copy;
@end
";
        let idx = analyze(src).index;
        // No semantic token anywhere inside either attribute list: line 2
        // columns 20–33 hold `nonatomic`, `copy`, `nullable`.
        let data = idx.semantic_tokens(src);
        let decoded = |data: &[u32]| -> Vec<(u32, u32, u32)> {
            let mut out = Vec::new();
            let (mut line, mut character) = (0u32, 0u32);
            let mut i = 0;
            while i + 4 < data.len() {
                if data[i] > 0 {
                    line += data[i];
                    character = data[i + 1];
                } else {
                    character += data[i + 1];
                }
                out.push((line, character, data[i + 3]));
                i += 5;
            }
            out
        };
        let tokens = decoded(&data);
        for (character, word) in [(20usize, "nonatomic"), (31, "copy"), (37, "nullable")] {
            assert!(
                !tokens
                    .iter()
                    .any(|(l, c, _)| *l == 1 && *c == character as u32),
                "`{word}` must not tokenize inside @property(...)"
            );
        }
        // The method declaration `- (id)copy;` still colors as a method
        // (line 4, `copy` starts at column 6).
        let at = |l: u32, c: u32| -> Option<u32> {
            tokens
                .iter()
                .find(|(tl, tc, _)| *tl == l && *tc == c)
                .map(|(_, _, t)| *t)
        };
        assert_eq!(at(3, 6), Some(4), "- copy; is a real method");

        // Hovering `copy` inside the attribute list answers nothing.
        let hover_pos = LspPosition {
            line: 1,
            character: 33,
        };
        assert!(
            idx.resolve_at(src, hover_pos).is_none(),
            "attribute-list copy must not resolve"
        );
        // Hovering the `- copy;` declaration still resolves.
        assert!(
            idx.resolve_at(
                src,
                LspPosition {
                    line: 3,
                    character: 8
                }
            )
            .is_some()
        );
    }

    #[test]
    fn format_placeholders_never_resolve_as_variables() {
        let src = r#"int main(void) {
    int d = 7;
    printf("%d", d);
    NPLog(@"中文 %d", d);
    printf("escaped \" %d", d);
    char c = 'd';
    // d
    /* d */
    return d;
}
"#;
        let mut server = Server::new(AnalysisOptions::default());
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/format_hover.tuzo");
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": src,
            }},
        }));
        for (needle, extra, in_string) in [
            ("%d\"", 1, true),
            ("中文 %d", "中文 %".len(), true),
            ("escaped \\\" %d", "escaped \\\" %".len(), true),
            ("'d'", 1, false),
            ("// d", 3, false),
            ("/* d */", 3, false),
        ] {
            let pos = position(src, needle, extra);
            assert_eq!(word_at(src, pos), None, "{needle}");
            assert_eq!(index::symbol_at(src, pos), None, "{needle}");
            let idx = server.indexes.get(&uri).unwrap();
            assert_eq!(idx.resolve_at(src, pos), None, "{needle}");
            assert!(idx.definitions_at(src, pos).is_empty(), "{needle}");
            assert!(idx.find_references(src, pos).is_empty(), "{needle}");
            assert!(idx.rename_range_at(src, pos).is_none(), "{needle}");
            let out = server.handle(&json!({
                "jsonrpc": "2.0", "id": 40, "method": "textDocument/hover",
                "params": { "textDocument": { "uri": uri },
                            "position": position_json(pos) },
            }));
            let value = out[0]["result"]["contents"]["value"].as_str();
            if in_string {
                // Text inside a literal never names a variable, but the literal
                // itself has a type — that card is the answer now.
                let value = value.unwrap_or_else(|| panic!("literal card: {needle}: {out:?}"));
                assert!(value.contains("**string-literal**"), "{needle}: {value}");
                assert!(
                    !value.contains("`d`"),
                    "{needle} must not resolve `d`: {value}"
                );
            } else {
                assert!(out[0]["result"].is_null(), "{needle}: {out:?}");
            }
        }
        let pos = position(src, "return d", 7);
        assert_eq!(word_at(src, pos).as_deref(), Some("d"));
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 41, "method": "textDocument/hover",
            "params": { "textDocument": { "uri": uri },
                        "position": position_json(pos) },
        }));
        let value = out[0]["result"]["contents"]["value"].as_str().unwrap();
        assert!(value.contains("**local variable** `d`"), "{value}");
    }

    /// A C string literal is not a name — every name path answers `None` for a
    /// cursor inside quotes — but it does have a type, and that is what the
    /// hover card reports (clangd-parity: `printf`'s format string, `char[N]`
    /// where N is the decoded content length plus the NUL).
    #[test]
    fn string_literal_hover_reports_c_and_tuzo_byte_lengths() {
        let src = r#"int main(void) {
    printf("2.6 typed %s %s %zu\n", 1, 2, 3);
    printf("中a");
    NPString s = @"tuzo";
    NPString escaped = @"\u4e2d\n\1234";
    int n = 0;
    NPPrintf(@"prompt");
    NPPrintln((@"value={}"), n);
    NPScanf(@"%d", &n);
    NPPrintln(@"{}", @"object argument");
    NPLog(@"log text");
    char c = 'x';
    return 0;
}
"#;
        let mut server = Server::new(AnalysisOptions::default());
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/string_literal_hover.tuzo");
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": src,
            }},
        }));
        // The whole `result` (contents + range), so one borrow of `server`
        // serves every assertion below.
        let mut hover = |pos: LspPosition| -> Value {
            let out = server.handle(&json!({
                "jsonrpc": "2.0", "id": 44, "method": "textDocument/hover",
                "params": { "textDocument": { "uri": uri },
                            "position": position_json(pos) },
            }));
            out[0]["result"].clone()
        };
        let value_of = |result: &Value| -> Option<String> {
            result["contents"]["value"].as_str().map(str::to_string)
        };
        // 20 decoded bytes (`\n` is one) plus the NUL.
        let result = hover(position(src, "2.6 typed", 0));
        let card = value_of(&result).expect("format literal has a card");
        assert!(card.contains("**string-literal**"), "{card}");
        assert!(
            card.contains("Type: char[21]"),
            "`\\n` counts as one byte: {card}"
        );
        assert!(card.contains("Size: 21 bytes"), "{card}");
        // A UTF-8 character counts its own bytes: `中` is three.
        let result = hover(position(src, "\"中a\"", 1));
        let card = value_of(&result).expect("literal has a card");
        assert!(card.contains("Type: char[5]"), "{card}");
        // The close quote is still inside the literal; the comma after it is not.
        assert!(
            !hover(position(src, "\"", 0)).is_null(),
            "opening quote is inside"
        );
        assert!(
            hover(position(src, ", 1", 0)).is_null(),
            "past the closing quote"
        );
        // The span is the whole literal — the editor highlights it as one unit,
        // which is what stops the card from looking like a per-word thing.
        let result = hover(position(src, "typed %s", 2));
        assert_eq!(
            result["range"]["start"],
            json!({ "line": 1, "character": 11 }),
            "range starts at the opening quote: {result}"
        );
        assert_eq!(
            result["range"]["end"],
            json!({ "line": 1, "character": 34 }),
            "range ends just past the closing quote: {result}"
        );
        for (literal, bytes, static_format) in [
            ("@\"tuzo\"", 4, false),
            (r#"@"\u4e2d\n\1234""#, 6, false),
            ("@\"prompt\"", 6, true),
            ("@\"value={}\"", 8, true),
            ("@\"%d\"", 2, true),
            ("@\"object argument\"", 15, false),
            ("@\"log text\"", 8, false),
        ] {
            let start = position(src, literal, 0);
            let end = position(src, literal, literal.len());
            for offset in [0, 2, literal.len() - 1] {
                let result = hover(position(src, literal, offset));
                let card = value_of(&result).expect("object literal has a card");
                assert!(card.contains("Type: NPString"), "{card}");
                assert!(
                    card.contains(&format!("Literal content: {bytes} bytes")),
                    "{card}"
                );
                assert_eq!(
                    card.contains("static C format string"),
                    static_format,
                    "{literal}: {card}"
                );
                assert_eq!(result["range"], range_json(LspRange { start, end }));
            }
            assert!(hover(end).is_null(), "past {literal}");
        }
        assert!(
            hover(position(src, "'x'", 1)).is_null(),
            "`'x'` is not an array"
        );
    }

    #[test]
    fn value_method_editor_requests_use_the_source_receiver_and_signature() {
        let src = "\
struct Ring { int count; };
struct Other { int count; };
@interface struct Ring
- (int)size const;
- (void)put:(int)value at:(int)index;
@end
@implementation struct Ring
- (int)size const { return self->count; }
- (void)put:(int)value at:(int)index { self->count = value + index; }
@end
@interface struct Other
- (int)size const;
@end
@implementation struct Other
- (int)size const { return self->count; }
@end
@interface Widget : tuzo_root
- (int)size;
- (int)objectOnly;
@end
@implementation Widget
- (int)size { return 0; }
- (int)objectOnly { return 0; }
@end
typedef struct Ring RingAlias;
int example(RingAlias ring, const RingAlias readonly, Widget object) {
    [ring put:1 at:2];
    return [ring size] + [readonly size] + [object size];
}
";
        let analyzed = analyze(src);
        assert!(
            analyzed.diagnostics.is_empty(),
            "{:?}",
            analyzed.diagnostics
        );
        let index = &analyzed.index;
        let put = position(src, "[ring put:1 at:2]", 15);
        let help = index.signature_help(put).expect("value method signature");
        assert_eq!(help.active_parameter, 1);
        assert_eq!(help.signatures[0].parameters.len(), 2);
        assert_eq!(
            help.signatures[0].label,
            "- (void)put:(int)value at:(int)index [struct Ring]"
        );

        let size = position(src, "[ring size]", 7);
        let defs = index.definitions_at(src, size);
        assert_eq!(defs.len(), 2, "{defs:?}");
        assert!(defs.iter().all(|d| d.name == "size"), "{defs:?}");
        assert!(
            defs.iter()
                .any(|d| d.container.as_deref() == Some("struct Ring")),
            "{defs:?}"
        );
        let at = position(src, "[ring put:1 at:2]", 12);
        assert_eq!(index.definitions_at(src, at)[0].name, "put:at:");
        let declaration = position(src, "at:(int)index;", 1);
        assert_eq!(index.definitions_at(src, declaration)[0].name, "put:at:");
        let tokens = semantic_token_triples(&index.semantic_tokens(src));
        assert_eq!(token_for(src, &tokens, "[ring put:1", "put"), Some((4, 0)));
        assert_eq!(
            token_for(src, &tokens, "put:(int)value at:(int)index;", "at"),
            Some((4, 0))
        );

        let mut server = Server::new(AnalysisOptions::default());
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/value_methods.tuzo");
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": src,
            }},
        }));
        let mut request = |method: &str, pos: LspPosition| {
            server.handle(&json!({
                "jsonrpc": "2.0", "id": 46, "method": method,
                "params": { "textDocument": { "uri": uri }, "position": position_json(pos) },
            }))[0]["result"]
                .clone()
        };
        let hover = request("textDocument/hover", size);
        let card = hover["contents"]["value"].as_str().expect("value hover");
        assert!(card.starts_with("**value-method** `size`"), "{card}");
        assert!(
            card.contains("struct Ring") && card.contains("const"),
            "{card}"
        );
        let hover = request("textDocument/hover", position(src, "[object size]", 9));
        let card = hover["contents"]["value"].as_str().expect("object hover");
        assert!(card.starts_with("**instance-method** `size`"), "{card}");
        let readonly = request(
            "textDocument/completion",
            position(src, "[readonly size]", 10),
        );
        let items = readonly["items"].as_array().expect("readonly completions");
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0]["label"], "size");
        let mutable = request("textDocument/completion", position(src, "[ring size]", 6));
        let items = mutable["items"].as_array().expect("mutable completions");
        assert_eq!(
            items
                .iter()
                .map(|item| item["label"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["put:at:", "size"]
        );
        let outline = request("textDocument/documentSymbol", size).to_string();
        assert!(
            outline.contains("put:at:") && !outline.contains("__tuzo_value_"),
            "{outline}"
        );

        let unfinished = src.replace("[ring put:1 at:2]", "[ring put:1 a]");
        let partial = analyze(&unfinished);
        let (edit, items) = partial
            .index
            .send_keyword_completion(&unfinished, position(&unfinished, "[ring put:1 a]", 13));
        assert_eq!(edit.start, position(&unfinished, "[ring put:1 a]", 12));
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0].label, "at:");
    }

    #[test]
    fn same_name_value_interface_editor_requests_use_source_spelling() {
        let src = "\
struct Ring { int count; };
@interface struct Ring
+ (Ring)empty;
- (int)size const;
@end
@implementation struct Ring
+ (Ring)empty { Ring ring = {0}; return ring; }
- (int)size const { return self->count; }
@end
int example(void) {
    Ring ring = [Ring empty];
    return [ring size];
}
";
        let analyzed = analyze(src);
        assert!(
            analyzed.diagnostics.is_empty(),
            "{:?}",
            analyzed.diagnostics
        );
        let factory = position(src, "[Ring empty]", 8);
        let defs = analyzed.index.definitions_at(src, factory);
        assert!(!defs.is_empty(), "missing factory definition");
        assert!(
            defs.iter()
                .all(|def| def.name == "empty" && def.container.as_deref() == Some("Ring")),
            "{defs:?}"
        );
        let mut server = Server::new(AnalysisOptions::default());
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/same_name_value_interface.tuzo");
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": src,
            }},
        }));
        let mut request = |method: &str, pos: LspPosition| {
            server.handle(&json!({
                "jsonrpc": "2.0", "id": 46, "method": method,
                "params": { "textDocument": { "uri": uri }, "position": position_json(pos) },
            }))[0]["result"]
                .clone()
        };
        let hover = request("textDocument/hover", factory);
        let card = hover["contents"]["value"].as_str().expect("factory hover");
        assert!(
            card.contains("+ (struct Ring)empty") && !card.contains("__tuzo_value_"),
            "{card}"
        );
        let completions = request("textDocument/completion", position(src, "[Ring empty]", 6));
        let items = completions["items"]
            .as_array()
            .expect("factory completions");
        assert!(
            items.iter().any(|item| item["label"] == "empty"),
            "{items:?}"
        );
        let outline = request("textDocument/documentSymbol", factory).to_string();
        assert!(
            outline.contains("empty")
                && outline.contains("size")
                && !outline.contains("__tuzo_value_"),
            "{outline}"
        );
    }

    #[test]
    fn hover_separates_class_and_instance_methods() {
        // The two spellings differ only by the `+`/`-` the declaration is
        // written with; a card that just says `method` leaves the reader
        // guessing which one dispatch will use.
        let src = "\
@interface Widget : tuzo_root
+ (Widget)makeNew;
- (int)computeSize;
@end

@implementation Widget
+ (Widget)makeNew { return 0; }
- (int)computeSize { return 0; }
@end

int main(void) {
    Widget w = [Widget makeNew];
    [w computeSize];
    return 0;
}
";
        let mut server = Server::new(AnalysisOptions::default());
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/method_kinds.tuzo");
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": src,
            }},
        }));
        let mut hover = |pos: LspPosition| -> String {
            let out = server.handle(&json!({
                "jsonrpc": "2.0", "id": 46, "method": "textDocument/hover",
                "params": { "textDocument": { "uri": uri },
                            "position": position_json(pos) },
            }));
            out[0]["result"]["contents"]["value"]
                .as_str()
                .unwrap_or_default()
                .to_string()
        };
        // Declaration sites: the selector sits after `+ (Widget)`.
        let card = hover(position(src, "+ (Widget)makeNew", "+ (Widget)".len()));
        assert!(card.starts_with("**class-method** `makeNew`"), "{card}");
        // The `+`/`-` moved into the title, so the detail no longer repeats it.
        assert!(!card.contains("+ makeNew"), "{card}");
        let card = hover(position(src, "- (int)computeSize", 8));
        assert!(
            card.starts_with("**instance-method** `computeSize`"),
            "{card}"
        );
        assert!(!card.contains("- computeSize"), "{card}");
        // Use sites answer the same way: a class receiver dispatches a class
        // method, an object receiver an instance one.
        let card = hover(position(
            src,
            "Widget w = [Widget makeNew]",
            "Widget w = [Widget ".len(),
        ));
        assert!(card.starts_with("**class-method** `makeNew`"), "{card}");
        let card = hover(position(src, "    [w computeSize];", 7));
        assert!(
            card.starts_with("**instance-method** `computeSize`"),
            "{card}"
        );
    }

    #[test]
    fn comments_and_strings_never_tokenize() {
        // Line 0's include arms the C table, so the `printf` *mentioned* in
        // the comments would classify as a function if the mask ever slipped.
        let src = "\
#include <stdio.h>
struct FsWidget { int wid; };
int main(void) {
    // mention struct and int in a comment
    /* block comment: FsWidget, printf */
    const char *s = \"int and printf\";
    struct FsWidget w;
    printf(\"%s\", s);
    return 0;
}
";
        // Decode the delta stream into (line, character) positions only.
        let decoded = |data: &[u32]| -> Vec<(u32, u32)> {
            let mut out = Vec::new();
            let (mut line, mut character) = (0u32, 0u32);
            let mut i = 0;
            while i + 4 < data.len() {
                if data[i] > 0 {
                    line += data[i];
                    character = data[i + 1];
                } else {
                    character += data[i + 1];
                }
                out.push((line, character));
                i += 5;
            }
            out
        };
        let tokens = decoded(&analyze(src).index.semantic_tokens(src));

        // Comment lines (3, 4) and the string literal on line 5: no token may
        // start inside them. (The `FsWidget`/`printf` mentioned there and the
        // `int` in the string would otherwise classify as type/function —
        // `main` on line 2 and the variable `s` on line 5 at col 16 are the
        // real code and must stay.) Lines 0–9:
        // 0 include, 1 struct decl, 2 main, 3 line comment, 4 block comment,
        // 5 string literal, 6 local w, 7 printf, 8 return, 9 }.
        for line in [3u32, 4, 5] {
            assert!(
                !tokens
                    .iter()
                    .any(|(l, c)| *l == line && *c >= 4 && (*l, *c) != (5, 16)),
                "line {line} must carry no semantic tokens: {tokens:?}"
            );
        }
        // The real code around them still classifies.
        assert!(
            tokens.iter().any(|(l, c)| *l == 7 && *c == 4),
            "printf call: {tokens:?}"
        );
        assert!(
            tokens.iter().any(|(l, c)| *l == 5 && *c == 16),
            "variable s: {tokens:?}"
        );
    }

    #[test]
    /// `async`/`await` color as keywords only in keyword position — the same
    /// raw-source judgment the parser applies. An identifier spelled `async`
    /// (a parameter here) keeps its variable color, and `await + 1` stays an
    /// identifier (C compatibility: bare `+` is not an expression start).
    fn soft_keywords_color_only_in_keyword_position() {
        let src = "\
#include <stdio.h>
async int fetch(int n) {
    return n;
}
int main(void) {
    int async = 3;
    async = async + 1;
    printf(\"%d\", async);
    return 0;
}
";
        let decoded = |data: &[u32]| -> Vec<(u32, u32, u32)> {
            let mut out = Vec::new();
            let (mut line, mut character) = (0u32, 0u32);
            let mut i = 0;
            while i + 4 < data.len() {
                if data[i] > 0 {
                    line += data[i];
                    character = data[i + 1];
                } else {
                    character += data[i + 1];
                }
                out.push((line, character, data[i + 3]));
                i += 5;
            }
            out
        };
        let tokens = decoded(&analyze(src).index.semantic_tokens(src));
        let at = |l: u32, c: u32| {
            tokens
                .iter()
                .find(|(tl, tc, _)| *tl == l && *tc == c)
                .map(|(_, _, t)| *t)
        };
        const KEYWORD: u32 = 9;

        // Line 1 `async int fetch`: keyword position (followed by a type).
        assert_eq!(at(1, 0), Some(KEYWORD), "async modifier: {tokens:?}");
        // Lines 5–7: a local variable named `async` — identifier position
        // (followed by `=`, `+`, `)`), never a keyword token.
        for (line, col) in [(5u32, 8u32), (6, 4), (6, 12), (7, 17)] {
            assert_ne!(
                at(line, col),
                Some(KEYWORD),
                "{line}:{col} is an identifier: {tokens:?}"
            );
        }
    }

    #[test]
    fn method_async_and_throws_leave_keyword_styling_to_textmate() {
        let src = include_str!("../../../tests/golden/48_async_throws_await/async_throws_await.tuzo");
        let options = AnalysisOptions {
            search_dirs: vec![concat!(env!("CARGO_MANIFEST_DIR"), "/../../include").into()],
            ..Default::default()
        };
        let analyzed = analyze_for_editor("/tmp/tuzo_lsp_unit/async_throws_await.tuzo", src, &options, &no_open_files());
        let tokens = semantic_token_triples(&analyzed.index.semantic_tokens(src));
        for (line, col, word) in [
            (16, 2, "async"), (16, 27, "throws"),
            (17, 2, "async"), (17, 28, "throws"),
            (26, 2, "async"), (26, 27, "throws"),
            (34, 2, "async"), (34, 28, "throws"),
        ] {
            let source_line = src.lines().nth(line - 1).unwrap();
            assert_eq!(&source_line[col..col + word.len()], word);
            assert!(!tokens.iter().any(|&(l, c, len, _, _)| {
                l == (line - 1) as u32 && c < (col + word.len()) as u32 && c + len > col as u32
            }), "semantic token overlaps {word} at {line}:{col}");
        }
        assert!(tokens.contains(&(25, 34, 6, 1, 0))); // NetErr
        assert!(tokens.contains(&(30, 17, 6, 4, 0))); // decode

        let src = "int throws(int n) { return n; }\n\
                   @interface Api\n\
                   - (int)work:(int)throws;\n\
                   @end\n\
                   @implementation Api\n\
                   - (int)work:(int)throws { return throws; }\n\
                   @end\n\
                   int run(void) { return throws(1); }\n";
        let tokens = semantic_token_triples(&analyze(src).index.semantic_tokens(src));
        assert!(tokens.contains(&(5, 17, 6, 5, 0))); // parameter
        assert!(tokens.contains(&(7, 23, 6, 4, 0))); // function call
    }

    #[test]
    fn trailing_async_has_no_keyword_token_or_hover() {
        let src = "\
int work(void) async throws;
int split(void)
    async throws { return 0; }
@interface Worker
- (int)work const async throws(int);
+ (int)load throws async;
@end
";
        let analyzed = analyze(src);
        let tokens = semantic_token_triples(&analyzed.index.semantic_tokens(src));
        for line in [
            "int work(void)",
            "async throws {",
            "- (int)work",
            "+ (int)load",
        ] {
            assert_ne!(
                token_for(src, &tokens, line, "async"),
                Some((9, 0)),
                "{line}"
            );
        }
        for phrase in ["async throws;", "async throws {", "async throws(int)", "async;"] {
            assert!(recent_syntax_hover(src, position(src, phrase, 0), true).is_none());
        }
    }

    /// Typing `-` inside an argument list must not blank the editor's
    /// answers: the completion provider fires (trigger character) and the
    /// prefix degenerates to the number being typed or to empty — the full
    /// symbol list is the honest fallback, never the file-name suggestions
    /// VS Code shows when a provider answers nothing.
    #[test]
    fn completion_after_minus_keeps_the_symbol_list() {
        let src = "\
@interface Adder : tuzo_root
- (int)add:(int)x to:(int)y;
@end

@implementation Adder
- (int)add:(int)x to:(int)y { return x + y; }
@end

int main(void) {
    Adder a = 0;
    int r = [a add:-1 to:-2];
    return r;
}
";
        let analyzed = analyze(src);
        // Right after the `-` of `-1`: the send site is alive and the
        // signature help still answers with the active parameter.
        let pos = position(src, "-1", 1);
        let help = analyzed
            .index
            .signature_help(pos)
            .expect("signature through the minus");
        assert_eq!(help.signatures.len(), 1, "{help:?}");
        // The completion prefix at that spot filters to the digit or empty;
        // both paths return the server's own list, never nothing-then-files.
        let prefix = crate::index::typed_name_at(src, pos).unwrap_or_default();
        assert!(
            prefix.is_empty() || prefix == "1",
            "unexpected prefix {prefix:?}"
        );
    }

    #[test]
    /// Every selector *part* colors even though the stored label carries the
    /// colons (`addObject:`), and a class method's use carries the `static`
    /// modifier bit — the theme metadata clangd also sends.
    fn selector_parts_color_and_class_methods_carry_static() {
        let src = "\
@interface Token : NPObject
+ (id)alloc;
- (int)value;
@end
int main(void) {
    id t = [Token alloc];
    return 0;
}
";
        let data = analyze(src).index.semantic_tokens(src);
        let mut toks = Vec::new();
        let (mut line, mut character) = (0u32, 0u32);
        let mut i = 0;
        while i + 4 < data.len() {
            if data[i] > 0 {
                line += data[i];
                character = data[i + 1];
            } else {
                character += data[i + 1];
            }
            toks.push((line, character, data[i + 3], data[i + 4]));
            i += 5;
        }
        let at = |l: u32, c: u32| {
            toks.iter()
                .find(|(tl, tc, _, _)| *tl == l && *tc == c)
                .map(|(_, _, t, m)| (*t, *m))
        };
        // Line 5: `    id t = [Token alloc];` — receiver class first, then
        // the class-method selector with bit 0 (static) set.
        assert_eq!(at(5, 12), Some((1, 0)), "receiver class: {toks:?}");
        assert_eq!(
            at(5, 18),
            Some((4, 1)),
            "class method carries static: {toks:?}"
        );
        // A multi-part selector's parts match per colon segment.
        assert!(selector_part_matches("addObject", "addObject:"));
        assert!(selector_part_matches("atIndex", "setObject:atIndex:"));
        assert!(!selector_part_matches("Object", "addObject:"));
    }

    #[test]
    fn hover_and_completion_speak_qualified_names() {
        let mut server = Server::new(AnalysisOptions::default());
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/namespaces.tuzo");
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": NAMESPACES,
            }},
        }));

        // Hovering a namespace segment names the namespace.
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 20, "method": "textDocument/hover",
            "params": { "textDocument": { "uri": uri },
                        "position": position_json(position(NAMESPACES, "A::Inner::Player", 3)) },
        }));
        let value = out[0]["result"]["contents"]["value"].as_str().unwrap();
        assert!(value.starts_with("**namespace** `A::Inner`"), "{value}");

        // Hovering the class segment describes the class, as before.
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 21, "method": "textDocument/hover",
            "params": { "textDocument": { "uri": uri },
                        "position": position_json(position(NAMESPACES, "A::Inner::Player", 10)) },
        }));
        let value = out[0]["result"]["contents"]["value"].as_str().unwrap();
        assert!(value.starts_with("**class** `A::Inner::Player`"), "{value}");

        let generic = "\\
@namespace TestGeneric
@interface Max<T> : tuzo_root
+ (T)max:(T)a b:(T)b;
@end
@endns
int main(void) { [TestGeneric::Max<int> max:1 b:2]; return 0; }
";
        let generic_uri = path_to_uri("/tmp/tuzo_lsp_unit/generic_namespaces.tuzo");
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": generic_uri, "languageId": "tuzo", "version": 1, "text": generic,
            }},
        }));
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 25, "method": "textDocument/hover",
            "params": { "textDocument": { "uri": generic_uri },
                        "position": position_json(position(generic, "TestGeneric::Max", 3)) },
        }));
        let value = out[0]["result"]["contents"]["value"].as_str().unwrap();
        assert!(value.starts_with("**namespace** `TestGeneric`"), "{value}");

        // Definition on the class is one place, not one per same-named class.
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 22, "method": "textDocument/definition",
            "params": { "textDocument": { "uri": uri },
                        "position": position_json(position(NAMESPACES, "B::Player", 3)) },
        }));
        assert_eq!(
            out[0]["result"].as_array().unwrap().len(),
            1,
            "{}",
            out[0]["result"]
        );

        // Completion is filtered by the qualified name in progress. The carets
        // below sit where a writer's caret sits — at the end of the run being
        // typed — because the prefix is what has been typed, not the word the
        // caret happens to touch (see `typed_name_at`). On `A::Inner::Player`
        // after `A::Inner`, the candidates are the namespace and what it holds,
        // not every name in the index.
        let mut items = |position: LspPosition| -> Vec<String> {
            let out = server.handle(&json!({
                "jsonrpc": "2.0", "id": 23, "method": "textDocument/completion",
                "params": { "textDocument": { "uri": uri }, "position": position_json(position) },
            }));
            out[0]["result"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|item| item["label"].as_str().unwrap().to_string())
                .collect()
        };
        assert_eq!(
            items(position(NAMESPACES, "A::Inner::Player", 8)),
            vec!["A::Inner", "A::Inner::Player"]
        );
        assert_eq!(
            items(position(NAMESPACES, "A::Player", 9)),
            vec!["A::Player"]
        );
    }

    /// Namespaces written as blocks inside one another. Flattening loses the
    /// most here — the inner block has to be put back before the outer one can
    /// adopt it — and the qualified-name-only shape above never exercises that.
    const NESTED_NAMESPACES: &str = "\
@namespace Game
    @namespace Entities
        @interface Player : tuzo_root
        - (void)deep;
        @end
    @endns
@endns

int main() {
    Game::Entities::Player p;
    return 0;
}
";

    #[test]
    fn nested_namespace_blocks_nest_in_the_outline_and_resolve_to_their_line() {
        let analyzed = analyze(NESTED_NAMESPACES);
        assert!(
            crate::non_unused_diagnostics(&analyzed.diagnostics).is_empty(),
            "{:?}",
            analyzed.diagnostics
        );
        let text = NESTED_NAMESPACES;

        // Each segment answers with the block that declared it, clangd-style:
        // `Game` line 1, `Entities` line 2, `Player` the class.
        for (inside, line) in [(0, 0), (7, 1), (16, 2)] {
            let definitions = analyzed
                .index
                .definitions_at(text, position(text, "Game::Entities::Player p", inside));
            assert_eq!(definitions.len(), 1, "byte {inside}: {definitions:?}");
            assert_eq!(definitions[0].range.start.line, line, "byte {inside}");
        }

        // The outline is the nesting the source had, with each container named
        // for breadcrumbs.
        let symbols = analyzed
            .index
            .document_symbols("/tmp/tuzo_lsp_unit/symbols.tuzo");
        let names: Vec<&str> = symbols
            .iter()
            .map(|s| s["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, vec!["Game", "main"], "{symbols:#?}");
        let entities = &symbols[0]["children"][0];
        assert_eq!(entities["name"], "Entities");
        assert_eq!(entities["containerName"], "Game");
        assert_eq!(
            entities["range"]["start"],
            json!({"line": 1, "character": 4})
        );
        let player = &entities["children"][0];
        assert_eq!(player["name"], "Player");
        assert_eq!(player["containerName"], "Game::Entities");
        assert_eq!(player["children"][0]["name"], "deep");

        // Hover says which namespace a block sits in, the same way breadcrumbs
        // are read.
        let hover = analyzed
            .index
            .resolve_at(text, position(text, "Game::Entities::Player p", 7));
        assert_eq!(
            hover,
            Some(index::Resolved::Symbol("Game::Entities".to_string()))
        );
    }

    #[test]
    fn a_namespace_reopened_twice_keeps_its_blocks_apart() {
        // Two blocks of one name, and one with no members at all: adoption is by
        // extent, so each holds its own declarations and the empty one still
        // appears in the outline.
        const SRC: &str = "\
@namespace Empty
@endns

@namespace Reopened
@interface One : tuzo_root
@end
@endns

@namespace Reopened
@interface Two : tuzo_root
@end
@endns

int main() {
    Reopened::One a;
    Reopened::Two b;
    return 0;
}
";
        let analyzed = analyze(SRC);
        assert!(
            crate::non_unused_diagnostics(&analyzed.diagnostics).is_empty(),
            "{:?}",
            analyzed.diagnostics
        );
        let text = SRC;

        let symbols = analyzed
            .index
            .document_symbols("/tmp/tuzo_lsp_unit/symbols.tuzo");
        let names: Vec<&str> = symbols
            .iter()
            .map(|s| s["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            vec!["Empty", "Reopened", "Reopened", "main"],
            "{symbols:#?}"
        );
        assert!(
            symbols[0].get("children").is_none(),
            "an empty block, {symbols:#?}"
        );
        assert_eq!(symbols[1]["children"][0]["name"], "One");
        assert_eq!(symbols[2]["children"][0]["name"], "Two");

        // The name of a reopened namespace answers with both declarations, the
        // way a class split across a header and an implementation does.
        let definitions = analyzed
            .index
            .definitions_at(text, position(text, "Reopened::One", 11));
        assert_eq!(definitions.len(), 1, "{definitions:?}");
        assert_eq!(definitions[0].range.start.line, 4);
        let reopenings = analyzed
            .index
            .definitions_at(text, position(text, "Reopened::One", 0));
        assert_eq!(
            reopenings
                .iter()
                .map(|d| d.range.start.line)
                .collect::<Vec<_>>(),
            vec![3, 8],
            "{reopenings:?}"
        );
    }

    #[test]
    fn a_namespace_declared_in_an_imported_header_still_has_a_target() {
        // The block is in another file: the index points into it, and the
        // outline of the file being edited leaves it out — the header shows it
        // when the header itself is open.
        let dir = std::env::temp_dir().join("tuzo_lsp_ns_import");
        std::fs::create_dir_all(&dir).expect("temp dir");
        let header = dir.join("shapes.htu");
        std::fs::write(
            &header,
            "@namespace Shapes\n@interface Circle : tuzo_root\n- (void)draw;\n@end\n@endns\n",
        )
        .expect("write header");
        let source =
            "#import \"shapes.htu\"\n\nint main() {\n    Shapes::Circle c;\n    return 0;\n}\n";
        let path = dir.join("main.tuzo");
        let analyzed = analyze_for_editor(
            path.to_str().unwrap(),
            source,
            &AnalysisOptions::default(),
            &no_open_files(),
        );
        assert!(
            crate::non_unused_diagnostics(&analyzed.diagnostics).is_empty(),
            "{:?}",
            analyzed.diagnostics
        );

        let definitions = analyzed
            .index
            .definitions_at(source, position(source, "Shapes::Circle", 3));
        assert_eq!(definitions.len(), 1, "{definitions:?}");
        assert!(
            definitions[0].path.ends_with("shapes.htu"),
            "{definitions:?}"
        );
        assert_eq!(definitions[0].range.start.line, 0, "{definitions:?}");

        let symbols = analyzed.index.document_symbols(path.to_str().unwrap());
        let names: Vec<&str> = symbols
            .iter()
            .map(|s| s["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, vec!["main"], "{symbols:#?}");
    }

    #[test]
    fn completion_lists_a_namespace_while_its_name_is_still_being_typed() {
        // What an editor sends mid-keystroke: `A::` with the right-hand side
        // not written yet. The file does not parse, and the recovered tree still
        // indexes the declarations above — which is what makes the namespace
        // completable rather than just unknown.
        let source = format!("{NAMESPACES}\nint pending() {{\n    A::\n}}\n");
        let mut server = Server::new(AnalysisOptions::default());
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/namespaces.tuzo");
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": source,
            }},
        }));
        // One past the separator: `A::` has nothing on its right-hand side yet.
        let position = position(&source, "    A::\n", 7);
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 24, "method": "textDocument/completion",
            "params": { "textDocument": { "uri": uri }, "position": position_json(position) },
        }));
        let labels: Vec<&str> = out[0]["result"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["label"].as_str().unwrap())
            .collect();
        assert_eq!(
            labels,
            vec!["A::Inner", "A::Inner::Player", "A::Player"],
            "{labels:?}"
        );
    }

    /// A keyword send still being written completes the *next* keyword, not the
    /// whole selector: the part already on the line must not be written twice.
    #[test]
    fn a_half_written_selector_completes_its_next_keyword() {
        let mut server = Server::new(AnalysisOptions::default());
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/keywords.tuzo");
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": KEYWORDS,
            }},
        }));
        let items = |server: &mut Server, needle: &str, column: usize| -> Vec<Value> {
            request_result(
                server,
                32,
                "textDocument/completion",
                json!({ "textDocument": { "uri": uri },
                        "position": position_json(position(KEYWORDS, needle, column)) }),
            )["items"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        };

        // `[Game::Max max:1 b|`: the `b:` being written, and only `b` is replaced.
        let keyword = items(&mut server, "max:1 b", 7);
        assert_eq!(keyword.len(), 1, "{keyword:?}");
        assert_eq!(keyword[0]["label"], "b:");
        assert_eq!(keyword[0]["detail"], "max:b:", "{keyword:?}");
        assert_eq!(
            keyword[0]["textEdit"]["range"]["start"],
            position_json(position(KEYWORDS, "max:1 b", 6))
        );
        assert_eq!(
            keyword[0]["textEdit"]["range"]["end"],
            position_json(position(KEYWORDS, "max:1 b", 7))
        );
        assert_eq!(keyword[0]["textEdit"]["newText"], "b:");

        // `max:1 |`: nothing of the keyword yet, so it is inserted at the caret.
        let inserted = items(&mut server, "max:1 ", 6);
        assert_eq!(inserted.len(), 1, "{inserted:?}");
        assert_eq!(inserted[0]["label"], "b:");
        assert_eq!(
            inserted[0]["textEdit"]["range"]["start"],
            inserted[0]["textEdit"]["range"]["end"]
        );

        // `max:1|`: the caret is inside the argument, and the keyword that comes
        // next belongs after the blank the typist has not pressed yet.
        let argument = items(&mut server, "max:1", 5);
        assert!(
            !argument.iter().any(|item| item["label"] == "b:"),
            "a keyword offered inside an argument: {argument:?}"
        );

        // The receiver is not a keyword position: the class answers, including
        // one spelled through its namespace.
        let receiver = items(&mut server, "Game::Ma", 7);
        assert!(
            receiver.iter().any(|item| item["label"] == "Game::Max"),
            "{receiver:?}"
        );
    }

    /// A candidate carries the range it replaces, so accepting it never appends
    /// a second copy of what has already been typed.
    #[test]
    fn a_completion_item_replaces_the_typed_name() {
        let mut server = Server::new(AnalysisOptions::default());
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/replace.tuzo");
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": QUALIFIED,
            }},
        }));
        // The caret sits at the end of the `Core` segment of `Core::Player`.
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 31, "method": "textDocument/completion",
            "params": { "textDocument": { "uri": uri },
                        "position": position_json(position(QUALIFIED, "Core::Player", 4)) },
        }));
        let items = out[0]["result"]["items"].as_array().unwrap();
        let namespace = items
            .iter()
            .find(|item| item["label"] == "Game::Core")
            .unwrap_or_else(|| panic!("no namespace candidate: {items:?}"));
        let range = &namespace["textEdit"]["range"];
        assert_eq!(range["start"]["line"], 7, "{namespace}");
        assert_eq!(range["start"]["character"], 4, "{namespace}");
        assert_eq!(range["end"]["line"], 7, "{namespace}");
        assert_eq!(range["end"]["character"], 8, "{namespace}");
        assert_eq!(namespace["textEdit"]["newText"], "Game::Core");
    }

    #[test]
    fn bracket_send_receiver_prefix_is_scoped_to_visible_names() {
        let mut server = Server::new(AnalysisOptions::default());
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/receiver_prefix.tuzo");
        let text = "@interface Collector : tuzo_root\n- (void)addXxxYyy:(int)value;\n@end\nvoid f(void) { Collector *collector; [col]; }\n";
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": text,
            }},
        }));
        let caret = position(text, "[col]", 4);
        let items = request_result(
            &mut server,
            32,
            "textDocument/completion",
            json!({ "textDocument": { "uri": uri },
                    "position": position_json(caret) }),
        )["items"].as_array().unwrap().clone();
        assert!(items.iter().any(|item| item["label"] == "collector"), "{items:?}");
        assert!(items.iter().all(|item| item["label"] != "calloc"), "{items:?}");
        let collector = items.iter().find(|item| item["label"] == "collector").unwrap();
        assert_eq!(collector["textEdit"]["range"]["start"]["character"], caret.character - 3);
        assert_eq!(collector["textEdit"]["range"]["end"]["character"], caret.character);
    }

    #[test]
    fn a_qualified_name_completes_from_its_tail_segment() {
        let analyzed = analyze(QUALIFIED);
        let labels = |prefix: &str| -> Vec<String> {
            analyzed
                .index
                .complete(prefix)
                .into_iter()
                .map(|c| c.label)
                .collect()
        };
        // The short spelling of the namespace, and of what it holds.
        assert_eq!(labels("Core"), vec!["Game::Core", "Game::Core::Player"]);
        assert_eq!(labels("Player"), vec!["Game::Core::Player"]);
        assert_eq!(labels("Core::"), vec!["Game::Core::Player"]);
        // The qualified spelling still answers, from its own prefix as well.
        assert_eq!(
            labels("Game::Cor"),
            vec!["Game::Core", "Game::Core::Player"]
        );
        // A prefix that starts nowhere offers nothing: the rule looks at segment
        // boundaries, not anywhere inside the name.
        assert!(labels("ame").is_empty(), "{:?}", labels("ame"));
    }

    #[test]
    fn message_completion_routes_selector_and_argument_contexts() {
        let mut server = Server::new(AnalysisOptions::default());
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/message_completion.tuzo");
        let text = "@interface Box : tuzo_root\n- (void)take:(int)value;\n@end\nvoid helper(void) {}\nvoid f(Box *obj, int value) { [obj ta]; [obj take: va]; [ob take: va]; }\n";
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": text,
            }},
        }));
        let request = |server: &mut Server, id, needle: &str, extra: usize| {
            request_result(
                server,
                id,
                "textDocument/completion",
                json!({ "textDocument": { "uri": uri },
                        "position": position_json(position(text, needle, extra)) }),
            )["items"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        };
        let selector = request(&mut server, 51, "[obj ta]", 7);
        assert!(
            selector.iter().any(|item| item["label"] == "take:"),
            "{selector:?}"
        );
        assert!(
            selector
                .iter()
                .all(|item| item["label"] != "take" && item["label"] != "helper"),
            "{selector:?}"
        );

        let argument = request(&mut server, 52, "[obj take: va]", 13);
        assert!(
            argument.iter().any(|item| item["label"] == "value"),
            "{argument:?}"
        );
        assert!(
            argument.iter().all(|item| item["label"] != "take:"),
            "{argument:?}"
        );

        let receiver = request(&mut server, 53, "[ob take: va]", 3);
        assert!(
            receiver.iter().any(|item| item["label"] == "obj"),
            "{receiver:?}"
        );
    }

    #[test]
    fn bracket_send_selector_prefix_returns_receiver_methods() {
        let mut server = Server::new(AnalysisOptions::default());
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/selector_prefix.tuzo");
        let text = "@interface Collector : tuzo_root\n- (void)addXxxYyy:(int)value;\n- (void)other;\n@end\nvoid f(void) { Collector *collector; [collector ad]; }\n";
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": text,
            }},
        }));
        let caret = position(text, "[collector ad]", 13);
        let items = request_result(
            &mut server,
            33,
            "textDocument/completion",
            json!({ "textDocument": { "uri": uri },
                    "position": position_json(caret) }),
        )["items"].as_array().unwrap().clone();
        assert!(items.iter().any(|item| item["label"] == "addXxxYyy:"), "{items:?}");
        assert!(items.iter().all(|item| item["label"] != "calloc"), "{items:?}");
        let method = items.iter().find(|item| item["label"] == "addXxxYyy:").unwrap();
        assert_eq!(method["textEdit"]["range"]["start"]["character"], caret.character - 2);
        assert_eq!(method["textEdit"]["range"]["end"]["character"], caret.character);
    }

    #[test]
    fn multi_part_selector_completion_inserts_one_keyword_at_a_time() {
        let mut server = Server::new(AnalysisOptions::default());
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/selector_parts.tuzo");
        let text = "@interface Game : tuzo_root\n- (void)play:(int)pos player:(int)player;\n@end\nint main(void) { Game *game; [game pl]; [game play:4 pl]; }\n";
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": text,
            }},
        }));
        let request = |server: &mut Server, id, needle: &str, extra| {
            request_result(
                server,
                id,
                "textDocument/completion",
                json!({ "textDocument": { "uri": uri },
                        "position": position_json(position(text, needle, extra)) }),
            )["items"].as_array().unwrap().clone()
        };
        let first = request(&mut server, 34, "[game pl]", 8);
        assert!(first.iter().any(|item| item["label"] == "play:"), "{first:?}");
        assert!(first.iter().all(|item| item["label"] != "play:player:"), "{first:?}");
        let next = request(&mut server, 35, "[game play:4 pl]", 14);
        assert!(next.iter().any(|item| item["label"] == "player:"), "{next:?}");
        assert!(next.iter().all(|item| item["label"] != "play:player:"), "{next:?}");
    }

    #[test]
    fn ordinary_statement_completion_excludes_method_selectors() {
        let mut server = Server::new(AnalysisOptions::default());
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/ordinary_completion.tuzo");
        let text = format!("{PROGRAM}\nint main(void) {{\n    r\n    return 0;\n}}\n");
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": text,
            }},
        }));
        let items = request_result(
            &mut server,
            50,
            "textDocument/completion",
            json!({ "textDocument": { "uri": uri },
                    "position": position_json(position(&text, "    r\n", 5)) }),
        )["items"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert!(
            items
                .iter()
                .any(|item| item["label"] == "run" || item["label"] == "return"),
            "{items:?}"
        );
        assert!(
            items.iter().all(|item| item["label"] != "run:"),
            "selector leaked into statement candidates: {items:?}"
        );
    }

    #[test]
    fn completion_offers_names_by_prefix() {
        let analyzed = analyze(PROGRAM);
        let label = |completions: Vec<index::Completion>| -> Vec<String> {
            completions.into_iter().map(|c| c.label).collect()
        };
        assert_eq!(label(analyzed.index.complete("Thing")), vec!["Thing"]);
        // A selector with its colon, so a keyword send can be completed.
        assert_eq!(label(analyzed.index.complete("run")), vec!["run:"]);
        // Everything the index knows, when nothing has been typed.
        let all = label(analyzed.index.complete(""));
        assert!(all.contains(&"Point".to_string()), "{all:?}");
        assert!(all.contains(&"helper".to_string()), "{all:?}");
        assert!(all.contains(&"run:".to_string()), "{all:?}");
        // A class is offered as a Class completion item (the completion enum
        // numbers Class 7, not the SymbolKind's 5).
        let thing = analyzed.index.complete("Thing");
        assert_eq!(thing[0].kind, 7);
        assert_eq!(thing[0].detail, "@interface:tuzo_root");
        // A class declared twice is one candidate, not two.
        assert_eq!(label(analyzed.index.complete("Thing")).len(), 1);
    }

    #[test]
    fn hover_describes_the_declaration() {
        let mut server = Server::new(AnalysisOptions::default());
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/hover.tuzo");
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": PROGRAM,
            }},
        }));

        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 6, "method": "textDocument/hover",
            "params": { "textDocument": { "uri": uri }, "position": { "line": 2, "character": 11 } },
        }));
        let contents = &out[0]["result"]["contents"];
        assert_eq!(contents["kind"], "markdown");
        let value = contents["value"].as_str().unwrap();
        assert!(value.starts_with("**class** `Thing`"), "{value}");
        assert!(value.contains("@interface:tuzo_root"), "{value}");
        assert!(
            value.contains("```tuzo\n@interface Thing : tuzo_root"),
            "{value}"
        );
        assert!(value.contains("_Declared in "), "{value}");
        assert!(value.contains("_2 declarations_"), "{value}");

        // A position with no symbol has no hover, rather than an empty one.
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 7, "method": "textDocument/hover",
            "params": { "textDocument": { "uri": uri }, "position": { "line": 1, "character": 0 } },
        }));
        assert!(out[0]["result"].is_null());

        // Completion answers from the same cached index, and carries the
        // completion kind (Class = 7). The caret goes at the end of `Thing`,
        // where an editor puts it while typing: the prefix is what has been
        // typed, never the word that follows the caret.
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 8, "method": "textDocument/completion",
            "params": { "textDocument": { "uri": uri }, "position": { "line": 2, "character": 16 } },
        }));
        let items = out[0]["result"]["items"].as_array().unwrap();
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0]["label"], "Thing");
        assert_eq!(items[0]["kind"], 7);

        let source = "@interface Person : tuzo_root\n@end\nint main(void) { Person person; [person value]; return 0; }\n";
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didChange",
            "params": { "textDocument": { "uri": uri, "version": 2 }, "contentChanges": [{ "text": source }] },
        }));
        let _ = server.flush_due();
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 9, "method": "textDocument/completion",
            "params": { "textDocument": { "uri": uri }, "position": position_json(position(source, "Person person", 6)) },
        }));
        let items = out[0]["result"]["items"].as_array().unwrap();
        assert!(items.iter().all(|item| !item["label"].as_str().unwrap_or("").starts_with('#')), "{items:?}");
    }

    /// Class hierarchy + a local + a class-method send + a scalar local.
    const MEMBERS: &str = "\
@interface Base : tuzo_root
- (void)baseMethod;
@end

@interface Widget : Base
- (void)widgetMethod:(int)n;
+ (Widget)make;
@property int count;
@end

@implementation Widget
- (void)widgetMethod:(int)n {
    Widget w;
    int scalar;
    [self widgetMethod:0];
    [w widgetMethod:1];
    [Widget make];
    [scalar widgetMethod:2];
}
@end
";

    /// 0-based line + UTF-16 character `extra` characters into the first
    /// occurrence of `needle`.
    fn position(text: &str, needle: &str, extra: usize) -> LspPosition {
        let index = text.find(needle).expect("needle") + extra;
        let line = text[..index].matches('\n').count();
        let line_start = text[..index].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let character = text[line_start..index].encode_utf16().count();
        LspPosition {
            line: line as u32,
            character: character as u32,
        }
    }

    /// A `LspPosition` as the wire spells it (`LspPosition` itself is a
    /// compiler-side type, not a serializable one).
    fn position_json(position: LspPosition) -> Value {
        json!({ "line": position.line, "character": position.character })
    }

    #[test]
    fn an_id_receiver_completes_its_protocols() {
        const SRC: &str = r#"
@protocol Root
- (void)rootAction:;
@end

@protocol Task <Root>
- (void)taskAction:;
@end

@interface TaskWorker : tuzo_root
- (void)worker;
@end

@implementation TaskWorker
- (void)worker {
    id<Task> t = nil;
    [t taskAction:nil];
    [t rootAction:nil];
    id u = nil;
    [u worker];
}
@end
"#;
        let analyzed = analyze(SRC);
        assert!(
            crate::non_unused_diagnostics(&analyzed.diagnostics).is_empty(),
            "{:?}",
            analyzed.diagnostics
        );

        // An `id<Task>` local: the receiver is a protocol, not a class.
        let receiver = analyzed
            .index
            .send_receiver(position(SRC, "[t taskAction", 3));
        assert_eq!(
            receiver,
            Some(ReceiverInfo {
                value_receiver: None,
                class: None,
                protocols: vec!["Task".to_string()],
                is_class_receiver: false,
                type_args: Vec::new(),
            })
        );

        // Members: Task's own selectors plus the ones inherited from Root.
        // Labels are the binder's canonical selector form (the same
        // colon-stripped spelling the conformance checker compares with).
        let protocols = receiver.map(|r| r.protocols).unwrap_or_default();
        let members = analyzed
            .index
            .member_completion(None, &protocols, false, "");
        let labels = members
            .into_iter()
            .map(|member| member.label)
            .collect::<Vec<_>>();
        assert!(labels.contains(&"taskAction".to_string()), "{labels:?}");
        assert!(labels.contains(&"rootAction".to_string()), "{labels:?}");

        // An untyped id has no protocol to complete against: no members.
        let receiver = analyzed.index.send_receiver(position(SRC, "[u worker", 3));
        assert_eq!(receiver, None);
    }

    #[test]
    fn editor_types_keep_explicit_class_and_c_pointers() {
        let source = "\
@class Later;
struct Record { int key; };
Later select(Later object, Later **slot, struct Record *record, const char **text) {
    (void)slot;
    (void)record;
    (void)text;
    return object;
}
void probe(Later object, Later **slot, struct Record *record, const char **text) {
    select(object, slot, record, text);
}
";
        let analyzed = analyze(source);
        assert!(
            non_unused_diagnostics(&analyzed.diagnostics).is_empty(),
            "{:?}",
            analyzed.diagnostics
        );
        let help = analyzed
            .index
            .signature_help(position(source, "select(object", 7))
            .unwrap();
        assert_eq!(
            help.signatures[0].label,
            "Later select(Later object, Later ** slot, struct Record * record, const char ** text)"
        );
        for (needle, name, spelling) in [
            ("object, slot", "object", "Later"),
            ("slot, record", "slot", "Later **"),
            ("record, text", "record", "struct Record *"),
            ("text);", "text", "const char **"),
        ] {
            let pos = position(source, needle, 0);
            let (local, _) = analyzed.index.local_hover_at(pos, name).unwrap();
            assert_eq!(local.type_spelling, spelling);
        }
    }

    /// A concrete receiver instantiates its class: the signature it is
    /// filling in shows the receiver's arguments where the class declares
    /// its parameters — in the return type and in the parameter labels.
    #[test]
    fn a_generic_receivers_signature_shows_its_arguments() {
        const SRC: &str = "\
@interface Thing : tuzo_root
@end

@interface NPBox<T> : tuzo_root
- (T)value;
- (void)store:(T)thing;
@end

@implementation NPBox
@end

int main() {
    Thing thing;
    NPBox<Thing> box;
    [box value];
    [box store:thing];
    return 0;
}
";
        let analyzed = analyze(SRC);
        assert!(
            crate::non_unused_diagnostics(&analyzed.diagnostics).is_empty(),
            "{:?}",
            analyzed.diagnostics
        );

        // Inside `[box value]`: the declared `T` return is the receiver's
        // argument.
        let help = analyzed
            .index
            .signature_help(position(SRC, "[box value]", 6))
            .expect("a signature under the cursor");
        assert_eq!(help.signatures.len(), 1, "{help:?}");
        assert_eq!(help.signatures[0].label, "- (Thing)value", "{help:?}");

        // And the parameter labels carry it too (LSP matches them as
        // substrings of the label).
        let help = analyzed
            .index
            .signature_help(position(SRC, "[box store", 5))
            .expect("a signature under the cursor");
        assert_eq!(
            help.signatures[0].parameters,
            vec!["(Thing)thing".to_string()],
            "{help:?}"
        );
        assert!(
            help.signatures[0].label.contains("(Thing)thing"),
            "{help:?}"
        );
    }

    #[test]
    fn member_completion_follows_the_class_chain() {
        let analyzed = analyze(MEMBERS);
        assert!(
            crate::non_unused_diagnostics(&analyzed.diagnostics).is_empty(),
            "{:?}",
            analyzed.diagnostics
        );
        let labels = |members: Vec<index::Completion>| -> Vec<String> {
            members.into_iter().map(|m| m.label).collect()
        };

        // An object receiver gets its class's instance members *and* the
        // inherited ones, but never the class methods.
        let instance = labels(
            analyzed
                .index
                .member_completion(Some("Widget"), &[], false, ""),
        );
        assert_eq!(
            instance,
            vec!["baseMethod", "count", "widgetMethod:"],
            "{instance:?}"
        );
        // A class receiver gets the class methods only.
        let class_methods = labels(
            analyzed
                .index
                .member_completion(Some("Widget"), &[], true, ""),
        );
        assert_eq!(class_methods, vec!["make"]);
        // The prefix filters, and the completion kind is the completion enum's
        // (Method = 2).
        let filtered = analyzed
            .index
            .member_completion(Some("Widget"), &[], false, "widget");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].label, "widgetMethod:");
        assert_eq!(filtered[0].kind, 2);
        assert_eq!(filtered[0].detail, "- widgetMethod:");
    }

    #[test]
    fn a_send_completes_the_receivers_members_only_in_selector_position() {
        let analyzed = analyze(MEMBERS);

        // `[self …` — the enclosing method's class, for a selector position.
        let receiver = analyzed
            .index
            .send_receiver(position(MEMBERS, "[self widgetMethod", 6));
        assert_eq!(
            receiver,
            Some(ReceiverInfo {
                value_receiver: None,
                class: Some("Widget".to_string()),
                protocols: Vec::new(),
                is_class_receiver: false,
                type_args: Vec::new()
            })
        );

        // `[w …` — a local, resolved through the scope.
        let receiver = analyzed
            .index
            .send_receiver(position(MEMBERS, "[w widgetMethod", 3));
        assert_eq!(
            receiver,
            Some(ReceiverInfo {
                value_receiver: None,
                class: Some("Widget".to_string()),
                protocols: Vec::new(),
                is_class_receiver: false,
                type_args: Vec::new()
            })
        );

        // `[Widget …` — a class receiver, so class methods answer.
        let receiver = analyzed
            .index
            .send_receiver(position(MEMBERS, "[Widget make", 8));
        assert_eq!(
            receiver,
            Some(ReceiverInfo {
                value_receiver: None,
                class: Some("Widget".to_string()),
                protocols: Vec::new(),
                is_class_receiver: true,
                type_args: Vec::new()
            })
        );

        // On the receiver itself, and inside an argument: not selector
        // positions, so no members (completion falls back to global names).
        assert_eq!(
            analyzed
                .index
                .send_receiver(position(MEMBERS, "[w widgetMethod", 1)),
            None
        );
        assert_eq!(
            analyzed
                .index
                .send_receiver(position(MEMBERS, "[w widgetMethod:1", 16)),
            None
        );
        // A scalar receiver has no members to offer, and neither does an
        // unknown name.
        assert_eq!(
            analyzed
                .index
                .send_receiver(position(MEMBERS, "[scalar widgetMethod", 8)),
            None
        );
    }

    #[test]
    fn dot_access_resolves_its_receiver_from_the_text() {
        // The AST has no node for `w.` until the member name is typed, so this
        // one case reads the text.
        let text = "    w.count;\n";
        assert_eq!(
            access_receiver_at(
                text,
                LspPosition {
                    line: 0,
                    character: 6
                }
            )
            .as_deref(),
            Some("w")
        );
        let text = "    node->next;\n";
        assert_eq!(
            access_receiver_at(
                text,
                LspPosition {
                    line: 0,
                    character: 10
                }
            )
            .as_deref(),
            Some("node")
        );
        // Not an access position, and not an identifier.
        assert_eq!(
            access_receiver_at(
                "w.count",
                LspPosition {
                    line: 0,
                    character: 4
                }
            ),
            None
        );
        assert_eq!(
            access_receiver_at(
                "1.",
                LspPosition {
                    line: 0,
                    character: 2
                }
            ),
            None
        );
    }

    /// A hierarchy plus a two-part selector, a class method and a free function,
    /// for signature help.
    const SIGNATURES: &str = "\
@interface Base : tuzo_root
- (void)baseMethod;
@end

@interface Widget : Base
- (void)place:(Widget)w at:(int)index;
+ (Widget)makeWith:(int)n;
@end

@implementation Widget
- (void)place:(Widget)w at:(int)index {
    [self place:w at:index];
    [self baseMethod];
    [Widget makeWith:3];
}
@end

int helper(int value, int other) {
    return helper(1, 2);
}
";

    #[test]
    fn signature_help_reports_the_signature_and_the_active_parameter() {
        let analyzed = analyze(SIGNATURES);

        // Inside the first argument of a two-part selector.
        let help = analyzed
            .index
            .signature_help(position(SIGNATURES, "[self place:w at:index", 12))
            .expect("a signature");
        assert_eq!(help.active_parameter, 0);
        assert_eq!(help.active_signature, 0);
        assert_eq!(
            help.signatures[0].label,
            "- (void)place:(Widget)w at:(int)index"
        );
        assert_eq!(
            help.signatures[0].parameters,
            vec!["(Widget)w", "(int)index"]
        );

        // Inside the second argument.
        let help = analyzed
            .index
            .signature_help(position(SIGNATURES, "[self place:w at:index", 20))
            .expect("a signature");
        assert_eq!(help.active_parameter, 1);

        // A class method, and an inherited colon-less one.
        let help = analyzed
            .index
            .signature_help(position(SIGNATURES, "[Widget makeWith:3", 16))
            .expect("a signature");
        assert_eq!(help.signatures[0].label, "+ (Widget)makeWith:(int)n");
        let help = analyzed
            .index
            .signature_help(position(SIGNATURES, "[self place:", 0))
            .expect("a signature");
        assert_eq!(
            help.signatures[0].label,
            "- (void)place:(Widget)w at:(int)index"
        );

        // A free call, with the argument index following the commas.
        let help = analyzed
            .index
            .signature_help(position(SIGNATURES, "helper(1, 2", 8))
            .expect("a signature");
        assert_eq!(help.active_parameter, 0);
        assert_eq!(help.signatures[0].label, "int helper(int value, int other)");
        assert_eq!(
            help.signatures[0].parameters,
            vec!["int value", "int other"]
        );
        let help = analyzed
            .index
            .signature_help(position(SIGNATURES, "helper(1, 2", 12))
            .expect("a signature");
        assert_eq!(help.active_parameter, 1);

        // A declaration is not a call: no signature there.
        assert!(
            analyzed
                .index
                .signature_help(position(SIGNATURES, "int helper", 4))
                .is_none()
        );
        // Neither is a nullary send with nothing to fill in.
        let help = analyzed
            .index
            .signature_help(position(SIGNATURES, "[self baseMethod", 6))
            .expect("a signature");
        assert!(help.signatures[0].parameters.is_empty());
        assert_eq!(help.signatures[0].label, "- (void)baseMethod");
    }

    #[test]
    fn the_signature_request_answers_from_the_cache() {
        let mut server = Server::new(AnalysisOptions::default());
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/signature.tuzo");
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": SIGNATURES,
            }},
        }));

        // Inside the second argument of `[self place:… at:…]`.
        let cursor = position(SIGNATURES, "[self place:w at:index", 20);
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 11, "method": "textDocument/signatureHelp",
            "params": {
                "textDocument": { "uri": uri },
                "position": { "line": cursor.line, "character": cursor.character },
            },
        }));
        let help = &out[0]["result"];
        assert_eq!(help["activeParameter"], 1);
        assert_eq!(help["activeSignature"], 0);
        assert_eq!(
            help["signatures"][0]["label"],
            "- (void)place:(Widget)w at:(int)index"
        );
        assert_eq!(
            help["signatures"][0]["parameters"][1]["label"],
            "(int)index"
        );

        // Outside any call the answer is `null`, so the editor shows nothing.
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 12, "method": "textDocument/signatureHelp",
            "params": { "textDocument": { "uri": uri }, "position": { "line": 1, "character": 0 } },
        }));
        assert!(out[0]["result"].is_null());

        // A colon-less selector has no parameter, so the field is omitted.
        let cursor = position(SIGNATURES, "[self baseMethod", 6);
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 13, "method": "textDocument/signatureHelp",
            "params": {
                "textDocument": { "uri": uri },
                "position": { "line": cursor.line, "character": cursor.character },
            },
        }));
        assert_eq!(
            out[0]["result"]["signatures"][0]["label"],
            "- (void)baseMethod"
        );
        assert!(
            out[0]["result"].get("activeParameter").is_none(),
            "{}",
            out[0]["result"]
        );
    }

    #[test]
    fn a_parse_error_still_offers_the_recovered_symbols() {
        // The editor path continues past a parse error (see
        // `Pipeline::finish_analysis`): the syntax mistake is reported *and* the
        // outline of what the parser recovered is still there, so one forgotten
        // `;` no longer blanks every request about the file.
        let analyzed = analyze("int main(void) { return 0 }\n");
        assert!(
            !analyzed.diagnostics.is_empty(),
            "{:?}",
            analyzed.diagnostics
        );
        let symbols = analyzed
            .index
            .document_symbols("/tmp/tuzo_lsp_unit/symbols.tuzo");
        let names: Vec<&str> = symbols
            .iter()
            .map(|s| s["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, vec!["main"], "{symbols:#?}");
        assert!(!analyzed.index.definitions("main").is_empty());
    }

    #[test]
    fn a_front_end_that_cannot_run_offers_no_symbols() {
        // A failure with no positions behind it (here: an import that cannot be
        // opened) yields diagnostics and nothing to answer requests from.
        let analyzed = analyze("#import \"definitely_missing.htu\"\n");
        assert!(
            !analyzed.diagnostics.is_empty(),
            "{:?}",
            analyzed.diagnostics
        );
        assert!(
            analyzed
                .index
                .document_symbols("/tmp/tuzo_lsp_unit/symbols.tuzo")
                .is_empty()
        );
    }

    #[test]
    fn definition_and_outline_requests_answer_from_the_cache() {
        let mut server = Server::new(AnalysisOptions::default());
        let uri = path_to_uri("/tmp/tuzo_lsp_unit/request.tuzo");
        server.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": "tuzo", "version": 1, "text": PROGRAM,
            }},
        }));

        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 3, "method": "textDocument/documentSymbol",
            "params": { "textDocument": { "uri": uri } },
        }));
        let names: Vec<&str> = out[0]["result"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, vec!["Point", "Thing", "Thing", "helper"]);

        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 4, "method": "textDocument/definition",
            "params": { "textDocument": { "uri": uri }, "position": { "line": 2, "character": 11 } },
        }));
        let locations = out[0]["result"].as_array().unwrap();
        assert_eq!(locations.len(), 2);
        assert_eq!(locations[0]["uri"], uri);
        assert_eq!(
            locations[0]["range"]["start"],
            json!({"line": 2, "character": 0})
        );

        // No symbol under the cursor is `null`, never a fabricated target.
        let out = server.handle(&json!({
            "jsonrpc": "2.0", "id": 5, "method": "textDocument/definition",
            "params": { "textDocument": { "uri": uri }, "position": { "line": 0, "character": 0 } },
        }));
        assert!(out[0]["result"].is_null());
    }

    // ─── C17 6.5.x / 6.8.4.2 diagnostic families ────────────────────────
    //
    // clang-frozen wording/severity (tests/negative/c_std/README.md matrix).
    // These run the same analyze_for_editor path the editor sees — the whole
    // point of the families is that the terminal and the editor agree.

    /// The editor sentence-cases a message's first letter (`sentence_case`),
    /// while these matrices stay frozen against clang's lowercase wording — the
    /// text the CLI prints and the `tests/negative/c_std` baselines record. Fold
    /// that one letter back here so the assertions keep comparing clang's exact
    /// text; the boundary itself is pinned by
    /// `editor_messages_are_sentence_cased`.
    fn clang_case(msg: &str) -> String {
        let mut chars = msg.chars();
        match chars.next() {
            Some(first) if first.is_ascii_uppercase() => {
                let mut out = String::with_capacity(msg.len());
                out.push(first.to_ascii_lowercase());
                out.extend(chars);
                out
            }
            _ => msg.to_string(),
        }
    }

    fn diag_messages(src: &str) -> Vec<String> {
        let doc = analyze_for_editor(
            "/tmp/tuzo_lsp_unit/family.tuzo",
            src,
            &AnalysisOptions::default(),
            &no_open_files(),
        );
        doc.diagnostics
            .iter()
            .filter_map(|d| d["message"].as_str().map(clang_case))
            .collect()
    }

    #[test]
    fn editor_messages_are_sentence_cased() {
        // Two sides of one contract: the editor capitalizes the first letter,
        // the terminal keeps clang's lowercase wording verbatim.
        let lower = Diagnostic::error(
            "/x.tuzo",
            1,
            1,
            "cast to 'char *' from smaller integer type 'int'",
        );
        let json = diagnostic_to_json(
            &lower,
            "/x.tuzo",
            "int x;\n",
            &SourceMap::default(),
            &no_open_files(),
        );
        assert_eq!(
            json["message"],
            "Cast to 'char *' from smaller integer type 'int'"
        );
        assert_eq!(
            cst::diagnostic::render_plain(std::slice::from_ref(&lower)),
            "/x.tuzo:1:1: cast to 'char *' from smaller integer type 'int'"
        );
        // A quoted opening token is left alone: capitalizing inside the quotes
        // would corrupt the identifier the message names.
        let quoted = Diagnostic::warning("/x.tuzo", 1, 1, "'await' has no effect here");
        let json = diagnostic_to_json(
            &quoted,
            "/x.tuzo",
            "int x;\n",
            &SourceMap::default(),
            &no_open_files(),
        );
        assert_eq!(json["message"], "'await' has no effect here");
    }

    #[test]
    fn undeclared_identifier_family_matches_clang() {
        let msgs = diag_messages(
            "\
int known(int v) { return v; }
int main(void) {
    int y = x + 1;      // ① undeclared identifier → error
    ghost_fn(1);        // ② implicit function declaration → error
    int z = known(2);   // ③ declared → silent
    return y + z;
}
",
        );
        assert!(
            msgs.iter()
                .any(|m| m.contains("use of undeclared identifier 'x'")),
            "{msgs:?}"
        );
        assert!(msgs.iter().any(|m| m.contains(
            "call to undeclared function 'ghost_fn'; ISO C99 and later do not support implicit function declarations")),
            "{msgs:?}");
        assert_eq!(msgs.len(), 2, "declared call must stay silent: {msgs:?}");
    }

    #[test]
    fn call_family_matches_clang() {
        let msgs = diag_messages(
            "\
int two_args(int a, int b) { return a + b; }
int one_arg(int a) { return a; }
int main(void) {
    int r = two_args(1);      // too few → error
    r = one_arg(1, 2);        // too many (single param names it) → error
    int not_fn = 0;
    not_fn(1);                // called object type 'int' → error
    r = two_args(1, 2);       // exact → silent
    r = one_arg(3);           // exact → silent
    return r;
}
",
        );
        assert!(
            msgs.iter()
                .any(|m| m.contains("too few arguments to function call, expected 2, have 1")),
            "{msgs:?}"
        );
        assert!(
            msgs.iter().any(|m| {
                m.contains(
            "too many arguments to function call, expected single argument 'a', have 2 arguments")
            }),
            "{msgs:?}"
        );
        assert!(
            msgs.iter()
                .any(|m| m
                    .contains("called object type 'int' is not a function or function pointer")),
            "{msgs:?}"
        );
        assert_eq!(
            msgs.len(),
            3,
            "exact-arity calls must stay silent: {msgs:?}"
        );
    }

    #[test]
    fn assign_family_matches_clang() {
        let msgs = diag_messages(
            "\
struct S { int a; };
struct T { int b; };
int main(void) {
    int v = 0;
    int *p = &v;
    char *c = 0;
    struct S s;
    struct T t;
    p = c;        // ptr ↔ ptr → warning (clang -Wincompatible-pointer-types)
    v = p;        // ptr → int → error 'dereference with *'
    v = &v;       // &value → error 'remove &'
    p = v;        // int → ptr → error 'take the address with &'
    s = v;        // struct ← scalar → error
    s = t;        // struct ← foreign struct → error
    p = 0;        // zero literal → silent
    v = 2;        // int ← int → silent
    return 0;
}
",
        );
        assert!(
            msgs.iter().any(
                |m| m.contains("incompatible pointer types assigning to 'int *' from 'char *'")
            ),
            "{msgs:?}"
        );
        assert!(msgs.iter().any(|m| m.contains(
            "incompatible pointer to integer conversion assigning to 'int' from 'int *'; dereference with *")), "{msgs:?}");
        assert!(
            msgs.iter().any(|m| {
                m.contains(
            "incompatible pointer to integer conversion assigning to 'int' from 'int *'; remove &")
            }),
            "{msgs:?}"
        );
        assert!(msgs.iter().any(|m| m.contains(
            "incompatible integer to pointer conversion assigning to 'int *' from 'int'; take the address with &")), "{msgs:?}");
        assert!(
            msgs.iter()
                .any(|m| m.contains("assigning to 'struct S' from incompatible type 'int'")),
            "{msgs:?}"
        );
        assert!(
            msgs.iter()
                .any(|m| m.contains("assigning to 'struct S' from incompatible type 'struct T'")),
            "{msgs:?}"
        );
        // Zero/int literals stay silent: exactly the six shapes above.
        let loud = msgs
            .iter()
            .filter(|m| {
                (m.contains("assigning") || m.contains("conversion"))
                    && !m.contains("set but not used")
            })
            .count();
        assert_eq!(loud, 6, "silent shapes must not fire: {msgs:?}");
    }

    #[test]
    fn const_assign_family_matches_clang_after_declarator_fix() {
        let msgs = diag_messages(
            "int main(void) {
    const int z = 1;
    int const w = 2;
    int *const cp = 0;
    int *q = 0;
    z = 2;        // leading const → error
    w = 3;        // declarator const → error
    cp = 0;       // pointer-level const → error 'int *const'
    q = cp;       // top-level const read → silent (C)
    return 0;
}
",
        );
        assert!(
            msgs.iter().any(
                |m| m.contains("cannot assign to variable 'z' with const-qualified type 'int'")
            ),
            "{msgs:?}"
        );
        assert!(
            msgs.iter().any(
                |m| m.contains("cannot assign to variable 'w' with const-qualified type 'int'")
            ),
            "{msgs:?}"
        );
        assert!(
            msgs.iter().any(|m| m
                .contains("cannot assign to variable 'cp' with const-qualified type 'int *const'")),
            "{msgs:?}"
        );
        let not_unused = msgs
            .iter()
            .filter(|m| !m.contains("set but not used"))
            .count();
        assert_eq!(
            not_unused, 3,
            "reading a const pointer must stay silent: {msgs:?}"
        );
    }

    #[test]
    fn enum_member_case_labels_fold_for_duplicates() {
        let msgs = diag_messages(
            "enum Color { RED = 1, BLUE };
int main(void) {
    int v = 1;
    switch (v) {
        case 1: break;
        case RED: break;   // both equal 1 → error
        case BLUE: break;  // distinct → silent
    }
    return 0;
}
",
        );
        assert!(
            msgs.iter()
                .any(|m| m.contains("duplicate case value: '1' and 'RED' both equal '1'")),
            "{msgs:?}"
        );
        assert_eq!(msgs.len(), 1, "distinct members must stay silent: {msgs:?}");
    }

    #[test]
    fn nested_calls_in_assignment_values_reach_the_call_family() {
        let msgs = diag_messages(
            "int one(int a) { return a; }
int wrap(int v) { return v; }
int main(void) {
    int r = wrap(one(1));    // nested correct → silent
    r = wrap(one(1, 2));     // nested too-many → error
    r = wrap(one());         // nested too-few → error
    return r;
}
",
        );
        assert!(
            msgs.iter().any(|m| {
                m.contains(
            "too many arguments to function call, expected single argument 'a', have 2 arguments")
            }),
            "{msgs:?}"
        );
        assert!(
            msgs.iter()
                .any(|m| m.contains("too few arguments to function call, expected 1, have 0")),
            "{msgs:?}"
        );
        assert_eq!(msgs.len(), 2, "{msgs:?}");
    }

    #[test]
    fn object_pointer_upcast_is_silent_downcast_warns() {
        let msgs = diag_messages(
            "\
@interface Foo : tuzo_root
@end
@interface Sub : Foo
@end
@interface Other : tuzo_root
@end

@implementation Foo
-(void) m {
    Foo f = 0;
    Sub s = 0;
    Other o = 0;
    f = s;   // child → parent: silent (probe_objc ①)
    s = f;   // parent → child: warning
    f = o;   // unrelated: warning
    return;
}
@end
",
        );
        let warns: Vec<&String> = msgs
            .iter()
            .filter(|m| m.contains("incompatible pointer types assigning"))
            .collect();
        assert_eq!(warns.len(), 2, "upcast must be silent: {msgs:?}");
        assert!(msgs.iter().any(|m| m.contains(
            "incompatible pointer types assigning to 'Sub *' from 'Foo *'")), "{msgs:?}");
        assert!(
            msgs.iter()
                .any(|m| m
                    .contains("incompatible pointer types assigning to 'Foo *' from 'Other *'")),
            "{msgs:?}"
        );
    }

    #[test]
    fn switch_family_matches_clang() {
        let msgs = diag_messages(
            "\
enum Color { RED = 1 };
int main(void) {
    int v = 1;
    int *pv = &v;
    switch (pv) {          // pointer subject → error
        case 1: break;
    }
    switch (v) {
        case 1: break;
        case 1: break;     // duplicate → error
        case 1.5: break;   // non-integer constant → error
        default: break;
        default: break;    // multiple default → error
    }
    switch (v) {
        case 1: break;
        default: break;
        case 2: break;     // case after default → silent (measured legal)
    }
    return 0;
}
",
        );
        assert!(
            msgs.iter()
                .any(|m| m
                    .contains("statement requires expression of integer type ('int *' invalid)")),
            "{msgs:?}"
        );
        assert!(
            msgs.iter().any(|m| m.contains("duplicate case value '1'")),
            "{msgs:?}"
        );
        assert!(
            msgs.iter()
                .any(|m| m
                    .contains("integer constant expression must have integer type, not 'double'")),
            "{msgs:?}"
        );
        assert!(
            msgs.iter()
                .any(|m| m.contains("multiple default labels in one switch")),
            "{msgs:?}"
        );
        assert_eq!(
            msgs.len(),
            4,
            "case-after-default must stay silent: {msgs:?}"
        );
    }

    #[test]
    fn stdlib_calls_and_bindings_stay_silent_under_includes() {
        // Passthrough headers gate the whitelists: stdlib functions and
        // header-declared bindings (errno, STDIN_FILENO…) must not trip the
        // undeclared checks, while a genuinely undeclared name still does.
        let msgs = diag_messages(
            "\
#include <stdio.h>
#include <errno.h>
int main(void) {
    printf(\"%d\\n\", errno);
    ghost_fn(1);
    return 0;
}
",
        );
        assert!(
            msgs.iter()
                .any(|m| m.contains("call to undeclared function 'ghost_fn'")),
            "{msgs:?}"
        );
        assert!(!msgs.iter().any(|m| m.contains("'printf'")), "{msgs:?}");
        assert!(!msgs.iter().any(|m| m.contains("'errno'")), "{msgs:?}");
    }
}
