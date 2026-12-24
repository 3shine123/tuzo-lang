use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use cst::{ColOrigin, ColumnRegion, SourceMap, SourceRegistry};

use cpp::{self as cpp, MacroDef};

use crate::c_headers::{parse_line_marker, HeaderPreprocessor};

#[derive(Clone)]
struct SourceLine {
    file: String,
    physical: u32,
    presumed: u32,
    presumed_file: std::sync::Arc<str>,
    splices: Vec<(usize, u32)>,
}

impl SourceLine {
    fn presumed_site(&self) -> cpp::PresumedLine<'_> {
        cpp::PresumedLine {
            number: self.presumed,
            file: &self.presumed_file,
            splices: &self.splices,
        }
    }
}

struct OrderedMacros<'a> {
    headers: HeaderPreprocessor<'a>,
    columns: Vec<ColumnRegion>,
    offset: usize,
    line_offset: usize,
    expand_sdk_intrinsics: bool,
}

impl OrderedMacros<'_> {
    fn flush(
        &mut self,
        text: &mut String,
        lines: &mut Vec<SourceLine>,
        macros: &HashMap<String, MacroDef>,
    ) -> Result<(), String> {
        let pending = &text[self.offset..];
        if !pending.is_empty()
            && (!macros.is_empty() || pending.contains("__LINE__") || pending.contains("__FILE__"))
        {
            let source_lines: Vec<_> = lines[self.line_offset..]
                .iter()
                .map(SourceLine::presumed_site)
                .collect();
            let (expanded, mapping) = cpp::expand_mapped_at_sites(pending, macros, &source_lines)?;
            self.columns
                .extend(column_regions_from(&mapping, self.line_offset as u32));
            let mapped: Vec<_> = mapping
                .iter()
                .map(|line| lines[self.line_offset + line.src_line as usize - 1].clone())
                .collect();
            lines.truncate(self.line_offset);
            lines.extend(mapped);
            text.truncate(self.offset);
            text.push_str(&expanded);
        }
        self.offset = text.len();
        self.line_offset = lines.len();
        Ok(())
    }
}

pub struct Preprocessor {
    pub resolved_tuzo: String,
    pub c_headers: Vec<String>,
    /// Maps each line of `resolved_tuzo` back to (file, source line).
    pub source_map: SourceMap,
    /// Object-like macros the parsed C headers themselves define
    /// (`stdout` → `__stdoutp`, `errno` → `(*__error())`), sorted by name.
    /// Compiler prelude macros are excluded: this is the header's own binding
    /// surface, which the TUIR path needs because C-header macros are not
    /// expanded into the Tuzo AST. Empty for ordinary Tuzo preprocessing.
    pub object_macros: Vec<(String, String)>,
}

impl Preprocessor {
    pub fn new() -> Self {
        Preprocessor {
            resolved_tuzo: String::new(),
            c_headers: Vec::new(),
            source_map: SourceMap::new(Vec::new()),
            object_macros: Vec::new(),
        }
    }
}

/// Check if a line is an #include or #import directive and extract the header name.
fn is_directive(line: &str) -> Option<(bool, String)> {
    let trimmed = line.trim();
    if !trimmed.starts_with('#') {
        return None;
    }
    let after_hash = trimmed[1..].trim_start();
    let is_import = if after_hash.starts_with("import") {
        true
    } else if after_hash.starts_with("include") {
        false
    } else {
        return None;
    };

    let body = if is_import {
        &after_hash["import".len()..]
    } else {
        &after_hash["include".len()..]
    };
    let body = body.trim();

    let end_char = if body.starts_with('<') {
        '>'
    } else if body.starts_with('"') {
        '"'
    } else {
        return None;
    };

    let body = &body[1..]; // skip opening < or "
    let end = body.find(end_char)?;
    let name = body[..end].to_string();

    // For #import: only treat as a tuzo import if the file is a tuzo header
    // (.htu) or tuzo implementation (.tuzo).
    let is_tuzo_import = if is_import {
        let ext = Path::new(&name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("");
        ext == "htu" || ext == "tuzo"
    } else {
        false
    };

    Some((is_tuzo_import, name))
}

fn foundation_module_header(dir: &str, search_dirs: &[String]) -> Option<String> {
    let module = std::iter::once(dir)
        .chain(search_dirs.iter().map(String::as_str))
        .map(|root| Path::new(root).join("Foundation.tuzom"))
        .find(|path| path.is_file())?;
    let source = fs::read_to_string(&module).ok()?;
    let mut lines = source
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    if lines.next() != Some("@module Foundation;")
        || lines.next() != Some("#import <Foundation/Foundation.htu>")
        || lines.next().is_some()
    {
        return None;
    }
    let root = fs::canonicalize(module.parent()?).ok()?;
    Some(
        root.join("Foundation/Foundation.htu")
            .to_string_lossy()
            .into_owned(),
    )
}

fn is_foundation_import(line: &str) -> bool {
    line.trim_start()
        .strip_prefix("@import")
        .is_some_and(|rest| {
            rest.starts_with(char::is_whitespace)
                && rest
                    .trim()
                    .strip_suffix(';')
                    .is_some_and(|name| name.trim_end() == "Foundation")
        })
}

/// A conditional-block frame on the `cond_stack`.
///
/// `active` is whether this specific branch emits, `any_met` whether an
/// earlier branch in the same chain was taken. For a *singleton self-guard*
/// (`#ifndef NAME` … `#define NAME` … `#endif` with nothing else inside) we
/// additionally remember the guard name and the define line so the guard can
/// be preserved verbatim in the C output. This lets the C compiler respect a
/// pre-existing definition of `NAME` (e.g. `tuzo/runtime.h`'s `YES`/`NO`)
/// instead of redefining the macro (`-Wmacro-redefined`).
struct CondFrame {
    active: bool,
    any_met: bool,
    /// Some(NAME) while this frame is still a singleton-self-guard candidate.
    /// Cleared as soon as anything else (other content, `#else`, another
    /// define, …) appears inside the block.
    guard_name: Option<String>,
    /// The `#define NAME` line stashed while we wait for the matching `#endif`.
    pending_define: Option<String>,
    /// Set once the block contains anything other than the guarded define —
    /// disables preservation (behaves like a condition that is flattened away).
    /// True once `#else` was seen: a later `#elif`/`#else` is ill-formed
    /// (§6.10.1p6 allows `#else` only as the last branch).
    else_seen: bool,
    dirty: bool,
}

/// A guard candidate that turned out not to be a pure singleton self-guard
/// is flushed back to the plain flattened behaviour: the definition is emitted
/// unconditionally (as before) and the guard directives stay dropped.
fn poison_top_guard(cond_stack: &mut Vec<CondFrame>, c_out: &mut Vec<String>) {
    if let Some(frame) = cond_stack.last_mut() {
        if frame.guard_name.is_some() || frame.pending_define.is_some() {
            frame.dirty = true;
            let guard = frame.guard_name.take();
            if let Some(def) = frame.pending_define.take() {
                // A guard candidate turns out to have content, so the guard
                // directives are flattened away — but the companion
                // `#define NAME` of `#ifndef NAME` must NOT be re-emitted bare.
                // It is a marker, not a macro: on its own it makes a *re-emitted*
                // guarded definition (`#ifndef NAME` around the same struct)
                // skip itself and leave an incomplete type. A valued define is a
                // real macro and still comes through.
                let own_marker = guard
                    .as_deref()
                    .is_some_and(|g| def.trim() == format!("#define {}", g));
                if !own_marker {
                    c_out.push(def.trim().to_string());
                }
            }
        }
    }
}

/// Split an `#`-less directive line into its name and the text after it.
///
/// A directive name is a whole identifier: `#iffy` and `#elifdefX` are unknown
/// directives, not `#if`/`#elifdef` followed by the rest of the word
/// (C23 6.10.1). `#if 1`, `#if(1)` and `#if!defined(X)` still split into
/// `("if", "1")`, `("if", "(1)")` and `("if", "!defined(X)")`.
fn split_directive(after: &str) -> (&str, &str) {
    let end = after
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(after.len());
    (&after[..end], after[end..].trim_start())
}

/// The macro name an `#ifdef`-family directive tests.
///
/// The operand is never macro-expanded and must be a single identifier; clang
/// words the two failures "macro name missing" (no operand) and "macro name
/// must be an identifier" (operand starts with something else). Extra tokens
/// after the name are only a clang warning, so they are ignored.
pub(crate) fn macro_name_operand(rest: &str) -> Result<&str, &'static str> {
    let text = rest.trim_start();
    match text.chars().next() {
        None => Err("macro name missing"),
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {
            let end = text
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(text.len());
            Ok(&text[..end])
        }
        Some(_) => Err("macro name must be an identifier"),
    }
}

/// `macro_name_operand` with the directive's source position attached.
fn macro_name_operand_at<'a>(rest: &'a str, file_path: &str, line: u32) -> Result<&'a str, String> {
    macro_name_operand(rest).map_err(|message| format!("{}:{}: {}", file_path, line, message))
}

/// Recursively resolve #import and collect #include from a single file's content.
fn resolve_source(
    content: &str,
    file_path: &str,
    search_dirs: &[String],
    resolved: &mut HashSet<String>,
    tuzo_out: &mut String,
    c_out: &mut Vec<String>,
    defined: &mut HashSet<String>,
    tuzo_macros: &mut HashMap<String, MacroDef>,
    cond_stack: &mut Vec<CondFrame>,
    line_map: &mut Vec<SourceLine>,
    registry: &mut SourceRegistry,
    ordered: &mut Option<OrderedMacros<'_>>,
) -> Result<(), String> {
    // Register this file with its real text (line-start table for byte-offset
    // mapping, plan 阶段 1). Dedup by path.
    if registry.id_of(file_path).is_none() {
        registry.add(file_path, content);
    }
    // Conditional depth this file starts at: an `#import` splices a file into
    // the middle of the including file's stream, so only the conditionals the
    // file itself opens may be closed by it.
    let entry_depth = cond_stack.len();
    let dir = Path::new(file_path)
        .parent()
        .and_then(|p| p.to_str())
        .unwrap_or(".")
        .to_string();

    // ISO C translation phase 2 removes the escape and newline, not surrounding whitespace.
    // See Clang clang/lib/Lex/Lexer.cpp, Lexer::getEscapedNewLineSize.
    let mut logical = Vec::new();
    {
        let mut pending = None;
        let mut splices = Vec::new();
        for (line_idx, raw) in content.lines().enumerate() {
            let src_line = (line_idx + 1) as u32;
            let (mut acc, first): (String, u32) = match pending.take() {
                Some((acc, first)) => {
                    splices.push((String::len(&acc), src_line));
                    (acc, first)
                }
                None => (String::new(), src_line),
            };
            if let Some(prefix) = raw.trim_end().strip_suffix('\\') {
                acc.push_str(prefix);
                pending = Some((acc, first));
            } else {
                acc.push_str(raw);
                logical.push((acc, first, std::mem::take(&mut splices)));
            }
        }
        // Unterminated continuation: flush what we have.
        if let Some((acc, first)) = pending {
            logical.push((acc, first, std::mem::take(&mut splices)));
        }
    }

    let embed_directives = if content.contains("embed") || content.contains("@import") {
        let joined = logical
            .iter()
            .map(|(line, _, _)| line.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        crate::c_headers::normalize_header(&joined).ok()
    } else {
        None
    };
    let embed_lines: Vec<_> = embed_directives
        .as_deref()
        .map_or_else(Vec::new, |text| text.split('\n').collect());
    let mut line_delta = 0;
    let mut presumed_file: std::sync::Arc<str> = file_path.into();
    for (index, (line, src_line, splices)) in logical.iter().enumerate() {
        let line = line.as_str();
        let embed_command = embed_lines
            .get(index)
            .copied()
            .unwrap_or(line)
            .trim_start()
            .strip_prefix('#')
            .map(|rest| split_directive(rest.trim_start()))
            .filter(|(command, _)| *command == "embed");
        let src_line = *src_line;
        let presumed_line = (i64::from(src_line) + line_delta) as u32;
        let source_line = || SourceLine {
            file: file_path.to_string(),
            physical: src_line,
            presumed: presumed_line,
            presumed_file: presumed_file.clone(),
            splices: splices
                .iter()
                .map(|&(byte, physical)| (byte, (i64::from(physical) + line_delta) as u32))
                .collect(),
        };
        let trimmed = line.trim();
        // `active` = all blocks (including current) are emitting code.
        let active = cond_stack.iter().all(|f| f.active);
        // `parent_active` = all blocks except the innermost are emitting.
        // Used to decide #elif/#else (which replace the current branch), so the
        // current branch's own inactive state must not suppress re-evaluation.
        let parent_active = cond_stack[..cond_stack.len().saturating_sub(1)]
            .iter()
            .all(|f| f.active);

        // Conditional directives: #if / #ifdef / #ifndef / #elif / #elifdef /
        // #elifndef / #else / #endif. The name is matched as a whole identifier
        // so `#iffy` or `#elifdefX` stay unknown directives.
        if trimmed.starts_with('#') {
            let after = trimmed[1..].trim_start();
            let (command, rest) = split_directive(after);
            if command == "ifdef" || command == "ifndef" {
                // A directive inside a skipped parent group is not processed at
                // all, operand included (same rule as clang).
                let (truthy, guard_name) = if active {
                    let name = macro_name_operand_at(rest, file_path, src_line)?;
                    let is_defined = defined.contains(name) || predefined_macro(name);
                    let truthy = is_defined == (command == "ifdef");
                    // Only an active singleton `#ifndef` can be preserved.
                    (
                        truthy,
                        (command == "ifndef" && truthy).then(|| name.to_string()),
                    )
                } else {
                    (false, None)
                };
                cond_stack.push(CondFrame {
                    active: truthy,
                    any_met: truthy,
                    guard_name,
                    pending_define: None,
                    else_seen: false,
                    dirty: false,
                });
                continue;
            } else if command == "if" {
                // A nested `#if` under a skipped group is not evaluated at all
                // (clang accepts even a malformed expression there).
                let truthy = active
                    && eval_source_condition(
                        rest,
                        defined,
                        tuzo_macros,
                        file_path,
                        src_line,
                        presumed_line,
                        &presumed_file,
                        search_dirs,
                    )?;
                cond_stack.push(CondFrame {
                    active: truthy,
                    any_met: truthy,
                    guard_name: None,
                    pending_define: None,
                    else_seen: false,
                    dirty: false,
                });
                continue;
            } else if command == "elif" || command == "elifdef" || command == "elifndef" {
                // An `#elif` inside a self-guard candidate forces flattening.
                poison_top_guard(cond_stack, c_out);
                let frame = match cond_stack.last_mut() {
                    None => {
                        return Err(format!(
                            "{}:{}: #{} without matching #if",
                            file_path, src_line, command
                        ))
                    }
                    Some(frame) => frame,
                };
                if frame.else_seen {
                    return Err(format!(
                        "{}:{}: #{} after #else",
                        file_path, src_line, command
                    ));
                }
                frame.dirty = true;
                frame.guard_name = None;
                if frame.any_met || !parent_active {
                    // A skipped group's `#elif` is not evaluated, so a malformed
                    // operand there is not diagnosed either (clang's rule).
                    frame.active = false;
                } else {
                    let condition = if command == "elif" {
                        eval_source_condition(
                            rest,
                            defined,
                            tuzo_macros,
                            file_path,
                            src_line,
                            presumed_line,
                            &presumed_file,
                            search_dirs,
                        )?
                    } else {
                        let name = macro_name_operand_at(rest, file_path, src_line)?;
                        let is_defined = defined.contains(name) || predefined_macro(name);
                        is_defined == (command == "elifdef")
                    };
                    frame.active = condition;
                    frame.any_met = condition;
                }
                continue;
            } else if command == "else" {
                // An `#else` inside a self-guard candidate forces flattening.
                poison_top_guard(cond_stack, c_out);
                let frame = match cond_stack.last_mut() {
                    None => {
                        return Err(format!(
                            "{}:{}: #else without matching #if",
                            file_path, src_line
                        ))
                    }
                    Some(frame) => frame,
                };
                if frame.else_seen {
                    return Err(format!("{}:{}: #else after #else", file_path, src_line));
                }
                frame.else_seen = true;
                frame.dirty = true;
                frame.guard_name = None;
                frame.active = !frame.any_met;
                continue;
            } else if command == "endif" {
                if let Some(frame) = cond_stack.pop() {
                    if let Some(name) = frame.guard_name {
                        if !frame.dirty {
                            // Pure singleton self-guard: preserve it so the C
                            // compiler honours a definition seen earlier
                            // (e.g. tuzo/runtime.h's `YES`/`NO`).
                            if let Some(def) = frame.pending_define {
                                c_out.push(format!("#ifndef {}", name));
                                c_out.push(def.trim().to_string());
                                c_out.push("#endif".to_string());
                            }
                        } else if let Some(def) = frame.pending_define {
                            c_out.push(def.trim().to_string());
                        }
                    } else if let Some(def) = frame.pending_define {
                        c_out.push(def.trim().to_string());
                    }
                } else {
                    return Err(format!(
                        "{}:{}: #endif without matching #if",
                        file_path, src_line
                    ));
                }
                continue;
            }
        }
        if let Some((_, operand)) = embed_command {
            if active {
                poison_top_guard(cond_stack, c_out);
                let expanded =
                    crate::embed::expand(operand, Path::new(file_path), search_dirs, tuzo_macros)
                        .map_err(|error| format!("{file_path}:{src_line}: {error}"))?;
                if let Some(ordered) = ordered {
                    ordered.flush(tuzo_out, line_map, tuzo_macros)?;
                }
                tuzo_out.push_str(&expanded);
                tuzo_out.push('\n');
                line_map.push(source_line());
                if let Some(ordered) = ordered {
                    ordered.columns.push(crate::embed::column_region(
                        line_map.len(),
                        expanded.len(),
                        line,
                    ));
                    ordered.offset = tuzo_out.len();
                    ordered.line_offset = line_map.len();
                }
            }
            continue;
        }
        if trimmed
            .strip_prefix('#')
            .is_some_and(|rest| split_directive(rest.trim_start()).0 == "embed")
        {
            if active {
                tuzo_out.push_str(line);
                tuzo_out.push('\n');
                line_map.push(source_line());
            }
            continue;
        }

        // Only process non-directive and active sections past this point. A
        // skipped group (§6.10.1p6) is not processed at all: conditionals it
        // opens were handled above, and every other line — including a
        // `#define`, which must therefore not take effect — is dropped.
        if !active {
            continue;
        }

        let foundation_header =
            is_foundation_import(embed_lines.get(index).copied().unwrap_or(line))
                .then(|| foundation_module_header(&dir, search_dirs))
                .flatten();
        if let Some((is_tuzo_import, name)) = foundation_header
            .map(|name| (true, name))
            .or_else(|| is_directive(line))
        {
            // Anything inside a guard candidate besides the define it guards
            // forces the flat (non-preserved) emission.
            if is_tuzo_import {
                poison_top_guard(cond_stack, c_out);
                // #import of .htu/.tuzo (or .tuzo) → recursively resolve
                let mut search = search_dirs.to_vec();
                // Add source directory first
                if !search.contains(&dir) {
                    search.insert(0, dir.clone());
                }
                resolve_imports(
                    &name,
                    &search,
                    resolved,
                    tuzo_out,
                    c_out,
                    defined,
                    tuzo_macros,
                    cond_stack,
                    line_map,
                    registry,
                    ordered,
                )?;
            } else {
                poison_top_guard(cond_stack, c_out);
                let local = Path::new(&dir).join(&name);
                let orig = if line.contains('"') && local.is_file() {
                    let command = if trimmed[1..].trim_start().starts_with("import") {
                        "import"
                    } else {
                        "include"
                    };
                    let absolute = fs::canonicalize(&local)
                        .map_err(|e| format!("{}:{}: {}", file_path, src_line, e))?;
                    format!("#{} \"{}\"", command, absolute.to_string_lossy())
                } else {
                    line.trim().to_string()
                };
                if let Some(ordered) = ordered {
                    ordered.flush(tuzo_out, line_map, tuzo_macros)?;
                    // Clang Preprocessor.cpp, Preprocessor::HandleIdentifier: expand the macro active at the use site.
                    for (name, def) in ordered.headers.include_macros(&orig, file_path) {
                        tuzo_macros.remove(&name);
                        defined.remove(&name);
                        if let Some(mut def) = def {
                            defined.insert(name.clone());
                            // Clang Basic/Features.def enables nullability; SDK fallbacks must not erase Tuzo qualifiers.
                            if matches!(
                                name.as_str(),
                                "_Nullable" | "_Nonnull" | "_Null_unspecified"
                            ) && def.params.is_none()
                                && def.body.trim().is_empty()
                            {
                                continue;
                            }
                            if ordered.expand_sdk_intrinsics
                                && name == "CFSTR"
                                && def.params.as_deref().is_some_and(|p| p == ["cStr"])
                            {
                                let compact: String = def
                                    .body
                                    .chars()
                                    .filter(|c| !c.is_ascii_whitespace())
                                    .collect();
                                if matches!(compact.as_str(),
                                    "((CFStringRef)__builtin___CFStringMakeConstantString(\"\"cStr\"\"))"
                                    | "__CFStringMakeConstantString(\"\"cStr\"\")") {
                                    // Keep the argument parseable so the builtin can diagnose non-literals.
                                    def.body = "((CFStringRef)__builtin___CFStringMakeConstantString(cStr))".into();
                                }
                            }
                            if ordered.expand_sdk_intrinsics
                                && matches!(name.as_str(), "CMPLX" | "CMPLXF" | "CMPLXL")
                            {
                                // Clang Lex/Pragma.cpp, Preprocessor::Handle_Pragma: diagnostic pragmas do not enter the expression token stream.
                                let body = def.body.trim();
                                if let Some(literal) = body.strip_prefix(r#"_Pragma("clang diagnostic push")"#)
                                    .map(str::trim_start)
                                    .and_then(|body| body.strip_prefix(r#"_Pragma("clang diagnostic ignored \"-Wcomplex-component-init\"")"#))
                                    .map(str::trim_end)
                                    .and_then(|body| body.strip_suffix(r#"_Pragma("clang diagnostic pop")"#))
                                {
                                    def.body = literal.trim().into();
                                }
                            }
                            tuzo_macros.insert(name, def);
                        }
                    }
                }
                if !c_out.contains(&orig) {
                    c_out.push(orig);
                }
            }
        } else if line.trim_start().starts_with('#') {
            // Preprocessor directives: #define, #pragma, etc.
            //
            // C allows whitespace between the `#` and the directive name
            // (`#  define X`). The conditional directives above already tolerate
            // it (they match after a trim), but the checks below matched the raw
            // text, so `#  define VAL 7` fell through to the verbatim
            // pass-through: the line reached clang (which is happy), yet the
            // macro never entered tuzoc's own table, so every `VAL` in tuzo
            // source stayed unexpanded ("use of undeclared identifier").
            // Normalize for matching; the line keeps its original spelling when
            // it is emitted, because clang accepts every legal form.
            let directive: String = match trimmed.strip_prefix('#') {
                Some(after) => format!("#{}", after.trim_start()),
                None => trimmed.to_string(),
            };
            if let Some(rest) = directive.strip_prefix("#define") {
                // Continuation lines (\) have already been joined below, so
                // `line` here may span several source lines.
                let name = rest
                    .trim()
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_string();
                if !name.is_empty() {
                    defined.insert(name.clone());
                }
                // Record EVERY well-formed define in the tuzo macro table:
                // tuzoc expands all invocations itself (ISO 9899 §6.10.3
                // replacement). A single expander for plain-C and tuzo-syntax
                // bodies avoids track-classification hazards (a C-track call
                // whose argument contains a tuzo macro, forward references
                // between macros, ...). The definition line still passes to C
                // below, so externally linked C code sees it too — harmless,
                // because expanded text contains no macro names, making
                // clang's own expansion a no-op.
                let parsed = cpp::parse_define(rest);
                if let Some(def) = parsed.clone() {
                    if let Some(ordered) = ordered {
                        ordered.flush(tuzo_out, line_map, tuzo_macros)?;
                        ordered
                            .headers
                            .macros_mut()
                            .insert(def.name.clone(), def.clone());
                        defined.insert(def.name.clone());
                    }
                    tuzo_macros.insert(def.name.clone(), def);
                }
                // Except: a body with tuzo syntax (`@"..."` boxed string,
                // message send, block literal) must NOT reach the C prelude —
                // `#define X @"..."` is not plain C, so an expansion in
                // hand-written C would be a hard clang error. tuzoc expands
                // every invocation on the tuzo track, so the C track dropping
                // the line loses nothing. Plain-C bodies still pass through.
                let c_track_ok = parsed
                    .as_ref()
                    .map_or(true, |d| !cpp::body_has_tuzo_syntax(&d.body));
                // Singleton self-guard candidate: `#ifndef NAME` guarding
                // exactly `#define NAME …` — stash the define so the guard can
                // be preserved in the C output (avoids macro redefinition when
                // the macro was already defined by an included header).
                let is_guarded_define = cond_stack.last().map_or(false, |f| {
                    f.guard_name.as_deref() == Some(name.as_str())
                        && f.pending_define.is_none()
                        && !f.dirty
                });
                if is_guarded_define {
                    if c_track_ok {
                        if let Some(frame) = cond_stack.last_mut() {
                            frame.pending_define = Some(line.to_string());
                        }
                    }
                    // tuzo-syntax body: not stashed — the whole singleton
                    // guard vanishes from the C output (the guard wraps
                    // nothing else, so there is nothing left to preserve).
                } else {
                    poison_top_guard(cond_stack, c_out);
                    if c_track_ok {
                        let orig = line.to_string();
                        c_out.push(orig.trim().to_string());
                    }
                }
            } else if let Some(rest) = directive.strip_prefix("#undef") {
                // #undef removes the name from both tracks: the tuzo macro
                // table (so later invocations no longer expand) and the
                // defined set (so #ifdef flips), then passes through to C
                // in case a same-named C macro exists (§6.10.3.5).
                let name = rest
                    .trim()
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_string();
                if !name.is_empty() {
                    if let Some(ordered) = ordered {
                        ordered.flush(tuzo_out, line_map, tuzo_macros)?;
                        ordered.headers.macros_mut().remove(&name);
                    }
                    defined.remove(&name);
                    tuzo_macros.remove(&name);
                }
                poison_top_guard(cond_stack, c_out);
                c_out.push(trimmed.to_string());
            } else if directive.strip_prefix("#pragma").is_some_and(|body| {
                let body = body.trim_start();
                body.starts_with("mark")
                    || body.strip_prefix("pack").is_some_and(|rest| {
                        rest.is_empty()
                            || rest.starts_with(|c: char| c == '(' || c.is_ascii_whitespace())
                    })
            }) {
                // Clang SemaAttr.cpp, AddAlignmentAttributesForRecord: pack affects records at its source position.
                poison_top_guard(cond_stack, c_out);
                let prefix_len = line.len() - line.trim_start().len();
                tuzo_out.push_str(&line[..prefix_len]);
                tuzo_out.push_str(&directive);
                tuzo_out.push('\n');
                line_map.push(source_line());
            } else if let Some((operand, expand)) = line_control(&directive[1..]) {
                poison_top_guard(cond_stack, c_out);
                let marker =
                    read_line_control(operand, expand, tuzo_macros, presumed_line, &presumed_file)
                        .map_err(|error| format!("{file_path}:{src_line}: {error}"))?;
                if let Some((number, filename)) = marker {
                    line_delta = line_control_delta(number, src_line);
                    if let Some(filename) = filename {
                        presumed_file = filename.into();
                    }
                }
                // Keep line markers out of the generated C prelude. Tuzo's
                // source map still points at the actual input buffer.
            } else {
                // #pragma (non-mark), #warning, etc.
                poison_top_guard(cond_stack, c_out);
                let orig = line.to_string();
                c_out.push(orig.trim().to_string());
            }
        } else {
            // Regular tuzo source line. Blank lines and `//` comments are
            // inert — they do not break a pure singleton self-guard.
            let non_inert = !(trimmed.is_empty() || trimmed.starts_with("//"));
            if non_inert {
                poison_top_guard(cond_stack, c_out);
            }
            tuzo_out.push_str(line);
            tuzo_out.push('\n');
            line_map.push(source_line());
        }
    }

    // §6.10.1p6: every `#if` needs its `#endif`. An unclosed one would silently
    // swallow the rest of the file — the guard directives never reach clang, so
    // nothing downstream could notice — hence the explicit error.
    if cond_stack.len() > entry_depth {
        return Err(format!(
            "{}: unterminated conditional directive — {} #if without #endif",
            file_path,
            cond_stack.len() - entry_depth
        ));
    }
    Ok(())
}

fn predefined_macro(name: &str) -> bool {
    matches!(name, "__has_embed" | "__LINE__" | "__FILE__")
        || (name == "_WIN32" && std::env::var_os("TUZOC_WINDOWS").is_some())
}

/// Evaluate a `#if`/`#elif` expression. Per the standard (ISO 9899 §6.10.1p4)
/// the expression is fully macro-expanded first, except that operands of
/// `defined` are exempt. Implementation: resolve every `defined(X)` /
/// `defined X` to a literal 1/0 *before* expansion (so expansion cannot touch
/// them), then expand remaining macros, then evaluate the arithmetic.
/// Compiler operators that `#ifdef` must see as defined, even though no
/// `#define` introduced them. Clang predefines `__has_attribute` (and
/// friends) this way, and Apple's headers gate whole branches on
/// `#ifdef __has_attribute` — `AvailabilityMacros.h` only includes
/// `Availability.h` behind that test, so leaving it undefined left every
/// `__OSX_AVAILABLE(…)` / `__API_DEPRECATED(…)` unexpanded in term.h.
///
/// Definedness matches clang's C mode: it predefines every one of these
/// operators (`#if defined(__has_feature)` is true even when the feature test
/// itself answers 0). Claims of *capability* are still answered conservatively
/// by [`cpp::has_operator_answer`]: `__has_feature(x)` / `__has_builtin(x)`
/// return 0, selecting the ptuzoble fallback branch. But `AvailabilityInternal.h`
/// only defines `__API_AVAILABLE_GET_MACRO*` inside
/// `#if defined(__has_feature) && defined(__has_attribute)`, so leaving
/// `__has_feature` undefined there left `__API_AVAILABLE(…)` half-expanded to
/// an undefined `__API_AVAILABLE_GET_MACRO_93585900(…)` call in expat.h/pcap.h.
pub(crate) const BUILTIN_OPERATORS: &[&str] = &[
    "__has_attribute",
    "__has_feature",
    "__has_extension",
    "__has_builtin",
    "__has_c_attribute",
    "__has_declspec_attribute",
    "__has_include",
    "__has_include_next",
    "__has_embed",
    "__has_warning",
];

pub(crate) fn line_control(directive: &str) -> Option<(&str, bool)> {
    let (command, rest) = split_directive(directive);
    if command == "line" {
        Some((rest, true))
    } else if command.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        Some((directive, false))
    } else {
        None
    }
}

// Clang clang/lib/Lex/PPDirectives.cpp, Preprocessor::HandleLineDirective and
// HandleDigitDirective: expand standard #line operands, not GNU marker numbers.
pub(crate) fn read_line_control(
    operand: &str,
    expand: bool,
    macros: &HashMap<String, MacroDef>,
    presumed_line: u32,
    presumed_file: &str,
) -> Result<Option<(u32, Option<String>)>, String> {
    if expand {
        Ok(parse_line_marker(&expand_at_line(
            operand,
            macros,
            presumed_line,
            presumed_file,
        )?))
    } else {
        Ok(parse_line_marker(operand))
    }
}

// Clang clang/lib/Basic/SourceManager.cpp, SourceManager::getPresumedLoc:
// a line note changes numbering from the line after its numeric operand.
pub(crate) fn line_control_delta(number: u32, physical_line: u32) -> i64 {
    i64::from(number) - i64::from(physical_line) - 1
}

// Clang clang/lib/Lex/PPExpressions.cpp, Preprocessor::EvaluateDirectiveExpression,
// expands tokens before evaluation. PPMacroExpansion.cpp, ExpandBuiltinMacro,
// resolves __LINE__ at the presumed expansion site.
fn expand_at_line(
    text: &str,
    macros: &HashMap<String, MacroDef>,
    presumed_line: u32,
    presumed_file: &str,
) -> Result<String, String> {
    let site = cpp::PresumedLine {
        number: presumed_line,
        file: presumed_file,
        splices: &[],
    };
    cpp::expand_mapped_at_sites(text, macros, &[site]).map(|(text, _)| text)
}

pub(crate) fn eval_header_condition(
    expr: &str,
    macros: &HashMap<String, MacroDef>,
    source: &Path,
    dirs: &[String],
    presumed_line: u32,
    presumed_file: &str,
) -> Result<bool, String> {
    let defined = |name: &str| {
        matches!(name, "__LINE__" | "__FILE__")
            || macros.contains_key(name)
            || BUILTIN_OPERATORS.contains(&name)
    };
    let shielded = resolve_defined_in(expr, &defined);
    let expanded = expand_at_line(&shielded, macros, presumed_line, presumed_file)?;
    // A macro body may itself contain `defined(...)`
    // (`__is_modern_darwin` in Apple's `secure/_string.h` does): the operator
    // is only recognized once the invocation is replaced, so resolve again on
    // the expanded text before evaluating.
    let expanded = resolve_defined_in(&expanded, &defined);
    let expanded = crate::embed::substitute_queries(&expanded, source, dirs)?;
    Ok(eval_const_expr(&expanded, &defined, wchar_is_unsigned(macros))?.truthy())
}

fn wchar_is_unsigned(macros: &HashMap<String, MacroDef>) -> bool {
    // Clang clang/lib/Lex/PPExpressions.cpp, EvaluateValue: wide literals retain target wchar_t signedness.
    macros.contains_key("__WCHAR_UNSIGNED__")
        || macros
            .get("__WCHAR_TYPE__")
            .is_some_and(|ty| ty.body.split_whitespace().any(|word| word == "unsigned"))
}

fn eval_source_condition(
    expr: &str,
    defined: &HashSet<String>,
    macros: &HashMap<String, MacroDef>,
    file: &str,
    line: u32,
    presumed_line: u32,
    presumed_file: &str,
    dirs: &[String],
) -> Result<bool, String> {
    let shielded = resolve_defined(expr, defined);
    let expanded =
        expand_at_line(&shielded, macros, presumed_line, presumed_file).unwrap_or(shielded);
    if !expanded.contains("__has_embed") {
        return Ok(eval_if_expr_inner(
            &expanded,
            defined,
            wchar_is_unsigned(macros),
        ));
    }
    let expanded = resolve_defined(&expanded, defined);
    let expanded = crate::embed::substitute_queries(&expanded, Path::new(file), dirs)
        .map_err(|error| format!("{file}:{line}: {error}"))?;
    Ok(eval_if_expr_inner(
        &expanded,
        defined,
        wchar_is_unsigned(macros),
    ))
}

pub(crate) fn eval_embed_limit(expr: &str) -> Result<u64, String> {
    if if_tokenize(expr, false)?
        .iter()
        .any(|token| matches!(token, IfTok::Ident(name) if name == "defined"))
    {
        return Err("'defined' is not permitted in embed limit()".into());
    }
    let value = eval_const_expr(expr, &|_| false, false)?;
    if !value.unsigned && (value.bits as i64) < 0 {
        return Err("embed limit() must be nonnegative".into());
    }
    Ok(value.bits)
}

/// Replace `defined(X)` / `defined X` with `1` or `0`. Doing this before
/// macro expansion both exempts the operands from expansion (§6.10.1) and
/// keeps the evaluator free of placeholder plumbing.
fn resolve_defined(expr: &str, defined: &HashSet<String>) -> String {
    resolve_defined_in(expr, &|name| {
        defined.contains(name) || predefined_macro(name)
    })
}

fn resolve_defined_in(expr: &str, defined: &dyn Fn(&str) -> bool) -> String {
    let mut out = String::with_capacity(expr.len());
    let b = expr.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i..].starts_with(b"defined") {
            let before_ok = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
            let mut j = i + 7;
            while j < b.len() && (b[j] == b' ' || b[j] == b'\t') {
                j += 1;
            }
            if before_ok
                && j < b.len()
                && (b[j] == b'(' || b[j].is_ascii_alphabetic() || b[j] == b'_')
            {
                let (name, next) = if b[j] == b'(' {
                    let close = match expr[j..].find(')') {
                        Some(k) => j + k,
                        None => break,
                    };
                    (expr[j + 1..close].trim(), close + 1)
                } else {
                    let s = j;
                    while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
                        j += 1;
                    }
                    (&expr[s..j], j)
                };
                let truthy = defined(name);
                out.push_str(if truthy { "1" } else { "0" });
                i = next;
                continue;
            }
        }
        out.push(b[i] as char);
        i += 1;
    }
    out
}

/// Evaluate the already-expanded `#if` expression (`defined` operands were
/// resolved to 1/0 and macros expanded by `eval_if_expr`). Tokenizes and
/// evaluates with full C operator precedence; a malformed condition evaluates
/// to false instead of panicking (the old char-slicing evaluator panicked on
/// `3 > 2` and mis-evaluated every comparison as `l == r` on bools).
fn eval_if_expr_inner(expr: &str, defined: &HashSet<String>, wide_unsigned: bool) -> bool {
    eval_const_expr(expr, &|name| defined.contains(name), wide_unsigned)
        .map(IfValue::truthy)
        .unwrap_or(false)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct IfValue {
    bits: u64,
    unsigned: bool,
}

impl IfValue {
    fn signed(value: i64) -> Self {
        Self {
            bits: value as u64,
            unsigned: false,
        }
    }

    fn truthy(self) -> bool {
        self.bits != 0
    }
}

#[derive(Debug, Clone, PartialEq)]
enum IfTok {
    Num(IfValue),
    Ident(String),
    Punct(&'static str),
    End,
}

/// Tokenize a `#if` constant expression: integer literals (decimal / hex /
/// octal / binary, uUlL suffixes, ` digit separators), character constants,
/// identifiers, and operators.
fn if_tokenize(s: &str, wchar_unsigned: bool) -> Result<Vec<IfTok>, String> {
    let b = s.as_bytes();
    let mut toks = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c.is_ascii_digit() {
            let (radix, dig_start) = if c == b'0' && i + 1 < b.len() && (b[i + 1] | 32) == b'x' {
                (16u32, i + 2)
            } else if c == b'0' && i + 1 < b.len() && (b[i + 1] | 32) == b'b' {
                (2, i + 2)
            } else if c == b'0' {
                (8, i + 1)
            } else {
                (10, i)
            };
            let mut j = dig_start;
            while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'\'') {
                j += 1;
            }
            let digits: String = s[dig_start..j]
                .chars()
                .filter(|ch| *ch != '_' && *ch != '\'')
                .collect();
            let magnitude = digits.trim_end_matches(|ch| matches!(ch, 'u' | 'U' | 'l' | 'L'));
            let explicit_unsigned = digits[magnitude.len()..].contains(['u', 'U']);
            let digits = magnitude;
            let val = if digits.is_empty() {
                0
            } else {
                u64::from_str_radix(digits, radix)
                    .map_err(|_| format!("invalid integer literal `{}` in #if", &s[i..j]))?
            };
            let unsigned = explicit_unsigned || val > i64::MAX as u64;
            if !unsigned && val > i64::MAX as u64 {
                return Err(format!(
                    "signed integer literal too large in #if: {}",
                    &s[i..j]
                ));
            }
            toks.push(IfTok::Num(IfValue {
                bits: val,
                unsigned,
            }));
            i = j;
            continue;
        }
        let wide = c == b'L' && b.get(i + 1) == Some(&b'\'');
        if c == b'\'' || wide {
            let mut j = i + if wide { 2 } else { 1 };
            let mut val: i64 = 0;
            while j < b.len() && b[j] != b'\'' {
                val = if b[j] == b'\\' && j + 1 < b.len() {
                    j += 1;
                    match b[j] {
                        b'n' => 10,
                        b't' => 9,
                        b'r' => 13,
                        b'0' => 0,
                        b'\\' => 92,
                        b'\'' => 39,
                        b'"' => 34,
                        other => other as i64,
                    }
                } else {
                    b[j] as i64
                };
                j += 1;
            }
            if j >= b.len() {
                return Err("unterminated character constant in #if".into());
            }
            toks.push(IfTok::Num(IfValue {
                bits: val as u64,
                unsigned: wide && wchar_unsigned,
            }));
            i = j + 1;
            continue;
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            toks.push(IfTok::Ident(s[start..i].to_string()));
            continue;
        }
        // Two-char operators first, then single-char.
        let two: Option<&'static str> = if i + 1 < b.len() {
            match &s[i..i + 2] {
                "||" => Some("||"),
                "&&" => Some("&&"),
                "==" => Some("=="),
                "!=" => Some("!="),
                "<=" => Some("<="),
                ">=" => Some(">="),
                "<<" => Some("<<"),
                ">>" => Some(">>"),
                _ => None,
            }
        } else {
            None
        };
        if let Some(p) = two {
            toks.push(IfTok::Punct(p));
            i += 2;
            continue;
        }
        let one: Option<&'static str> = match c {
            b'(' => Some("("),
            b')' => Some(")"),
            b'?' => Some("?"),
            b':' => Some(":"),
            b'|' => Some("|"),
            b'^' => Some("^"),
            b'&' => Some("&"),
            b'<' => Some("<"),
            b'>' => Some(">"),
            b'+' => Some("+"),
            b'-' => Some("-"),
            b'*' => Some("*"),
            b'/' => Some("/"),
            b'%' => Some("%"),
            b'!' => Some("!"),
            b'~' => Some("~"),
            _ => None,
        };
        match one {
            Some(p) => {
                toks.push(IfTok::Punct(p));
                i += 1;
            }
            None => return Err(format!("unexpected character `{}` in #if", c as char)),
        }
    }
    Ok(toks)
}

struct IfParser<'a> {
    toks: &'a [IfTok],
    pos: usize,
    defined: &'a dyn Fn(&str) -> bool,
}

impl<'a> IfParser<'a> {
    fn peek(&self) -> &'a IfTok {
        self.toks.get(self.pos).unwrap_or(&IfTok::End)
    }

    fn eat_punct(&mut self, p: &str) -> bool {
        if let IfTok::Punct(q) = self.peek() {
            if *q == p {
                self.pos += 1;
                return true;
            }
        }
        false
    }

    fn expect_punct(&mut self, p: &str) -> Result<(), String> {
        if self.eat_punct(p) {
            Ok(())
        } else {
            Err(format!("expected `{}` in #if expression", p))
        }
    }

    /// conditional-expression (ternary, right-assoc) — lowest precedence
    fn parse_cond(&mut self) -> Result<IfValue, String> {
        let cond = self.parse_binary(1)?;
        if self.eat_punct("?") {
            let then_v = self.parse_cond()?;
            self.expect_punct(":")?;
            let else_v = self.parse_cond()?;
            let chosen = if cond.truthy() { then_v } else { else_v };
            return Ok(IfValue {
                bits: chosen.bits,
                unsigned: then_v.unsigned || else_v.unsigned,
            });
        }
        Ok(cond)
    }

    /// precedence-climbing binary parser following the C precedence table
    fn parse_binary(&mut self, min_prec: u8) -> Result<IfValue, String> {
        let mut lhs = self.parse_unary()?;
        loop {
            let (op, prec) = match self.peek() {
                IfTok::Punct(p) => match *p {
                    "||" => ("||", 1u8),
                    "&&" => ("&&", 2),
                    "|" => ("|", 3),
                    "^" => ("^", 4),
                    "&" => ("&", 5),
                    "==" => ("==", 6),
                    "!=" => ("!=", 6),
                    "<" => ("<", 7),
                    ">" => (">", 7),
                    "<=" => ("<=", 7),
                    ">=" => (">=", 7),
                    "<<" => ("<<", 8),
                    ">>" => (">>", 8),
                    "+" => ("+", 9),
                    "-" => ("-", 9),
                    "*" => ("*", 10),
                    "/" => ("/", 10),
                    "%" => ("%", 10),
                    _ => break,
                },
                _ => break,
            };
            if prec < min_prec {
                break;
            }
            self.pos += 1;
            let rhs = self.parse_binary(prec + 1)?;
            lhs = apply_if_binop(op, lhs, rhs)?;
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<IfValue, String> {
        match self.peek().clone() {
            IfTok::Punct("!") => {
                self.pos += 1;
                let v = self.parse_unary()?;
                Ok(IfValue::signed(i64::from(!v.truthy())))
            }
            IfTok::Punct("~") => {
                self.pos += 1;
                let v = self.parse_unary()?;
                Ok(IfValue { bits: !v.bits, ..v })
            }
            IfTok::Punct("-") => {
                self.pos += 1;
                let v = self.parse_unary()?;
                Ok(IfValue {
                    bits: v.bits.wrapping_neg(),
                    ..v
                })
            }
            IfTok::Punct("+") => {
                self.pos += 1;
                self.parse_unary()
            }
            IfTok::Punct("(") => {
                self.pos += 1;
                let v = self.parse_cond()?;
                self.expect_punct(")")?;
                Ok(v)
            }
            IfTok::Num(n) => {
                self.pos += 1;
                Ok(n)
            }
            IfTok::Ident(name) => {
                self.pos += 1;
                Ok(IfValue::signed(i64::from((self.defined)(&name))))
            }
            other => Err(format!("unexpected {:?} in #if expression", other)),
        }
    }
}

fn apply_if_binop(op: &str, l: IfValue, r: IfValue) -> Result<IfValue, String> {
    let unsigned = l.unsigned || r.unsigned;
    let (a, b) = (l.bits, r.bits);
    let (sa, sb) = (a as i64, b as i64);
    let order = if unsigned { a.cmp(&b) } else { sa.cmp(&sb) };
    let boolean = |value: bool| Ok(IfValue::signed(i64::from(value)));
    let bits = match op {
        "||" => return boolean(l.truthy() || r.truthy()),
        "&&" => return boolean(l.truthy() && r.truthy()),
        "==" => return boolean(a == b),
        "!=" => return boolean(a != b),
        "<" => return boolean(order.is_lt()),
        ">" => return boolean(order.is_gt()),
        "<=" => return boolean(!order.is_gt()),
        ">=" => return boolean(!order.is_lt()),
        "<<" => {
            return Ok(IfValue {
                bits: a.wrapping_shl(b as u32),
                ..l
            })
        }
        ">>" => {
            let bits = if l.unsigned {
                a.wrapping_shr(b as u32)
            } else {
                sa.wrapping_shr(b as u32) as u64
            };
            return Ok(IfValue { bits, ..l });
        }
        "|" => a | b,
        "^" => a ^ b,
        "&" => a & b,
        "+" => a.wrapping_add(b),
        "-" => a.wrapping_sub(b),
        "*" => a.wrapping_mul(b),
        "/" if b == 0 => return Err("division by zero in #if".into()),
        "%" if b == 0 => return Err("modulo by zero in #if".into()),
        "/" if unsigned => a / b,
        "%" if unsigned => a % b,
        "/" => sa.wrapping_div(sb) as u64,
        "%" => sa.wrapping_rem(sb) as u64,
        _ => return Err(format!("unknown #if operator {}", op)),
    };
    Ok(IfValue { bits, unsigned })
}

fn eval_const_expr(
    expr: &str,
    defined: &dyn Fn(&str) -> bool,
    wide_unsigned: bool,
) -> Result<IfValue, String> {
    let toks = if_tokenize(expr, wide_unsigned)?;
    let mut p = IfParser {
        toks: &toks,
        pos: 0,
        defined,
    };
    let v = p.parse_cond()?;
    if p.pos != toks.len() {
        return Err("trailing tokens in #if expression".into());
    }
    Ok(v)
}

/// Open a file and resolve its imports.
fn resolve_imports(
    name: &str,
    search_dirs: &[String],
    resolved: &mut HashSet<String>,
    tuzo_out: &mut String,
    c_out: &mut Vec<String>,
    defined: &mut HashSet<String>,
    tuzo_macros: &mut HashMap<String, MacroDef>,
    cond_stack: &mut Vec<CondFrame>,
    line_map: &mut Vec<SourceLine>,
    registry: &mut SourceRegistry,
    ordered: &mut Option<OrderedMacros<'_>>,
) -> Result<(), String> {
    let target = Path::new(name);
    let (full_path, content) = search_dirs
        .iter()
        .map(Path::new)
        .chain(std::iter::once(Path::new("")))
        .filter(|root| !target.is_absolute() || root.as_os_str().is_empty())
        .map(|root| root.join(target))
        .find_map(|path| fs::read_to_string(&path).ok().map(|text| (path, text)))
        .ok_or_else(|| format!("cannot open import: {name}"))?;
    let canonical = fs::canonicalize(&full_path).map_err(|error| format!("{name}: {error}"))?;
    if !resolved.insert(canonical.to_string_lossy().into_owned()) {
        return Ok(());
    }
    let full_path = full_path.to_string_lossy();

    resolve_source(
        &content,
        &full_path,
        search_dirs,
        resolved,
        tuzo_out,
        c_out,
        defined,
        tuzo_macros,
        cond_stack,
        line_map,
        registry,
        ordered,
    )
}

/// An object-like macro supplied by the compiler driver, not by source text.
#[derive(Clone, Debug)]
pub struct CommandLineDefine {
    name: String,
    value: String,
}

impl CommandLineDefine {
    pub fn parse(operand: &str) -> Result<Self, String> {
        // Clang clang/lib/Frontend/InitPreprocessor.cpp, DefineBuiltinMacro:
        // split on the first '='; absent and explicitly empty bodies differ.
        let (name, value) = operand.split_once('=').unwrap_or((operand, "1"));
        if let Ok(identifier) = macro_name_operand(name) {
            if name
                .strip_prefix(identifier)
                .is_some_and(|rest| rest.starts_with('('))
            {
                return Err(format!(
                    "function-like macros are not supported by -D: {name:?}"
                ));
            }
            if identifier == name && name == name.trim_start() {
                // Like Clang, limit a command-line replacement to one line.
                let value = value.split(['\n', '\r']).next().unwrap_or_default();
                return Ok(Self {
                    name: name.into(),
                    value: value.into(),
                });
            }
        }
        Err(format!(
            "invalid macro name for -D: {name:?} (expected an identifier)"
        ))
    }

    pub fn flag(&self) -> String {
        format!("-D{}={}", self.name, self.value)
    }

    pub fn directive(&self) -> String {
        format!("#define {} {}", self.name, self.value)
    }
}

impl Preprocessor {
    /// Process a .tuzo source file: resolve imports, collect headers.
    pub fn process_file(
        input_path: &str,
        search_dirs: &[String],
        extra_macros: &[&str],
    ) -> Result<Preprocessor, String> {
        let content = fs::read_to_string(input_path)
            .map_err(|e| format!("cannot read {}: {}", input_path, e))?;

        Self::process(&content, input_path, search_dirs, extra_macros)
    }

    /// Process source text with import resolution.
    /// `extra_macros` are compiler-specific predefined macros (e.g. `__clang__`).
    pub fn process(
        content: &str,
        file_path: &str,
        search_dirs: &[String],
        extra_macros: &[&str],
    ) -> Result<Preprocessor, String> {
        Self::process_impl(content, file_path, search_dirs, extra_macros, None, &[])
    }

    pub fn process_with_ordered_c_macros(
        content: &str,
        file_path: &str,
        search_dirs: &[String],
        extra_macros: &[&str],
        c_dirs: &[String],
        prelude: &[String],
        expand_sdk_intrinsics: bool,
    ) -> Result<Self, String> {
        Self::process_with_command_line_defines(
            content,
            file_path,
            search_dirs,
            extra_macros,
            c_dirs,
            prelude,
            expand_sdk_intrinsics,
            &[],
        )
    }

    pub fn process_with_command_line_defines(
        content: &str,
        file_path: &str,
        search_dirs: &[String],
        extra_macros: &[&str],
        c_dirs: &[String],
        prelude: &[String],
        expand_sdk_intrinsics: bool,
        defines: &[CommandLineDefine],
    ) -> Result<Self, String> {
        let ordered = OrderedMacros {
            headers: HeaderPreprocessor::new(c_dirs, extra_macros, prelude),
            columns: Vec::new(),
            offset: 0,
            line_offset: 0,
            expand_sdk_intrinsics,
        };
        Self::process_impl(
            content,
            file_path,
            search_dirs,
            extra_macros,
            Some(ordered),
            defines,
        )
    }

    fn process_impl(
        content: &str,
        file_path: &str,
        search_dirs: &[String],
        extra_macros: &[&str],
        mut ordered: Option<OrderedMacros<'_>>,
        defines: &[CommandLineDefine],
    ) -> Result<Self, String> {
        let mut resolved = HashSet::new();
        resolved.insert(file_path.to_string());

        let mut tuzo_out = String::new();
        let mut c_out = Vec::new();
        let mut defined = HashSet::new();
        for m in extra_macros {
            defined.insert(m.to_string());
        }
        let mut cond_stack: Vec<CondFrame> = Vec::new();
        // Tuzo-syntax macro table (dual-track): bodies a C compiler could not
        // expand are parsed here and expanded at the source level before
        // lexing; plain C defines keep flowing to the C prelude.
        let mut tuzo_macros: HashMap<String, MacroDef> = HashMap::new();
        crate::embed::define_status_macros(&mut tuzo_macros);
        if let Some(ordered) = &mut ordered {
            // Clang InitPreprocessor.cpp, InitializePreprocessor: seed target macros before reading source.
            tuzo_macros.extend(
                ordered
                    .headers
                    .macros_mut()
                    .iter()
                    .map(|(name, def)| (name.clone(), def.clone())),
            );
        }
        defined.extend(tuzo_macros.keys().cloned());
        // Clang clang/lib/Frontend/InitPreprocessor.cpp, InitializePreprocessor:
        // apply driver defines after builtins, in the order supplied, before source.
        for define in defines {
            if let Some(def) = cpp::parse_define(&format!("{} {}", define.name, define.value)) {
                defined.insert(def.name.clone());
                if let Some(ordered) = &mut ordered {
                    ordered
                        .headers
                        .macros_mut()
                        .insert(def.name.clone(), def.clone());
                }
                tuzo_macros.insert(def.name.clone(), def);
            }
        }
        // Line map: for each emitted inline line, the (file, source line) it
        // came from. Lets parser/binder/checker errors point at real source
        // positions instead of the flattened inlined buffer.
        let mut line_map: Vec<SourceLine> = Vec::new();
        // Per-file registry (plan 阶段 1): real line-start tables, indexed by
        // SourceId; the region-based SourceMap is built from it below.
        let mut registry = SourceRegistry::new();

        resolve_source(
            content,
            file_path,
            search_dirs,
            &mut resolved,
            &mut tuzo_out,
            &mut c_out,
            &mut defined,
            &mut tuzo_macros,
            &mut cond_stack,
            &mut line_map,
            &mut registry,
            &mut ordered,
        )?;

        // Expand tuzo-syntax macros across the whole resolved stream
        // (ISO 9899 §6.10.3 replacement, implemented in tuzo-cpp).
        //
        // A call may span source lines: the expansion then collapses them, so
        // the line map is rebuilt from what the expander reports — one entry per
        // emitted line, each pointing at the line its call *starts* on (the
        // invocation site). Collapsing is therefore invisible to every later
        // diagnostic: positions still name the line the author wrote.
        let (tuzo_out, line_map, columns) = if let Some(mut ordered) = ordered {
            ordered.flush(&mut tuzo_out, &mut line_map, &tuzo_macros)?;
            (tuzo_out, line_map, ordered.columns)
        } else if tuzo_macros.is_empty()
            && !tuzo_out.contains("__LINE__")
            && !tuzo_out.contains("__FILE__")
        {
            (tuzo_out, line_map, Vec::new())
        } else {
            let presumed: Vec<_> = line_map.iter().map(SourceLine::presumed_site).collect();
            let (text, expanded) = cpp::expand_mapped_at_sites(&tuzo_out, &tuzo_macros, &presumed)
                .map_err(|e| format!("Macro expansion failed:\n[cpp] {}", e))?;
            let mapped = expanded
                .iter()
                .filter_map(|l| {
                    l.src_line
                        .checked_sub(1)
                        .and_then(|k| line_map.get(k as usize))
                        .cloned()
                })
                .collect();
            let columns = column_regions(&expanded);
            (text, mapped, columns)
        };

        Ok(Preprocessor {
            resolved_tuzo: tuzo_out,
            c_headers: c_out,
            source_map: SourceMap::from_line_table(
                line_map
                    .into_iter()
                    .map(|line| (line.file, line.physical))
                    .collect(),
                &mut registry,
            )
            .with_columns(columns),
            object_macros: Vec::new(),
        })
    }
}

/// Turn the expander's per-line runs into the column-provenance table the
/// [`SourceMap`] carries: a verbatim run records how far an expansion shifted
/// it, and expansion output names the invocation site it came from.
fn column_regions(lines: &[cpp::ExpandedLine]) -> Vec<ColumnRegion> {
    column_regions_from(lines, 0)
}

/// `out_base` is the number of output lines already emitted before `lines`;
/// header collection appends several expanded blocks to one buffer, so their
/// column runs must be keyed by the global output line.
pub(crate) fn column_regions_from(lines: &[cpp::ExpandedLine], out_base: u32) -> Vec<ColumnRegion> {
    let mut columns = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let out_line = out_base + idx as u32 + 1;
        let mut col = 1u32;
        for seg in &line.segs {
            let out_start = col;
            col += seg.len;
            let out_end = col;
            match seg.kind {
                cpp::SegKind::Verbatim { src_col } => {
                    let delta = out_start as i64 - src_col as i64;
                    if delta != 0 {
                        columns.push(ColumnRegion {
                            out_line,
                            out_start,
                            out_end,
                            origin: ColOrigin::Verbatim {
                                delta: delta as i32,
                            },
                        });
                    }
                }
                cpp::SegKind::Invocation { col: invoke } => columns.push(ColumnRegion {
                    out_line,
                    out_start,
                    out_end,
                    origin: ColOrigin::Invocation { col: invoke },
                }),
            }
        }
    }
    columns
}

#[cfg(test)]
mod if_eval_tests {
    use super::*;

    fn obj(name: &str, body: &str) -> (String, MacroDef) {
        (
            name.to_string(),
            MacroDef {
                name: name.to_string(),
                params: None,
                variadic: false,
                body: body.to_string(),
            },
        )
    }

    fn eval(expr: &str, table: &[(&str, &str)], defined: &[&str]) -> bool {
        let macros: HashMap<String, MacroDef> = table.iter().map(|(n, b)| obj(n, b)).collect();
        let def: HashSet<String> = defined.iter().map(|s| s.to_string()).collect();
        eval_source_condition(expr, &def, &macros, "test.c", 1, 1, "test.c", &[]).unwrap()
    }

    #[test]
    fn if_expands_macros_before_eval() {
        // `LEVEL > THRESHOLD` must expand to `3 > 2` (was: panic in rfind_token
        // slicing a 5-byte string with a 2-byte token).
        assert!(eval(
            "LEVEL > THRESHOLD",
            &[("LEVEL", "3"), ("THRESHOLD", "2")],
            &[]
        ));
        assert!(!eval(
            "LEVEL < THRESHOLD",
            &[("LEVEL", "3"), ("THRESHOLD", "2")],
            &[]
        ));
    }

    #[test]
    fn if_defined_operands_are_exempt_from_expansion() {
        // defined(X) must check definedness, not expand X's body.
        assert!(eval(
            "defined(FEATURE) && LEVEL == 3",
            &[("FEATURE", "1"), ("LEVEL", "3")],
            &["FEATURE"]
        ));
        // defined of an unregistered name is false even though expansion would 0 it.
        assert!(eval("!defined(NOPE)", &[("NOPE", "1")], &[]));
        // bare `defined NAME` form
        assert!(eval("defined FEATURE", &[], &["FEATURE"]));
    }

    #[test]
    fn if_precedence_and_arithmetic() {
        assert!(eval("2 + 3 * 4 == 14", &[], &[]));
        assert!(!eval("(2 + 3) * 4 == 14", &[], &[]));
        assert!(eval("1 << 4 == 16", &[], &[]));
        assert!(eval("0x10 == 16", &[], &[]));
        assert!(eval("17 / 5 + 17 % 5 == 5", &[], &[]));
        assert!(eval("-3 < 0", &[], &[]));
    }

    #[test]
    fn if_wide_character_signedness_follows_target() {
        let unsigned = [("__WCHAR_TYPE__", "unsigned int")];
        let signed = [("__WCHAR_TYPE__", "int")];
        assert!(eval(r"L'\0' - 1 > 0", &unsigned, &[]));
        assert!(!eval(r"L'\0' - 1 > 0", &signed, &[]));
        assert!(eval(
            r"(L'\0' - 1) / 2 == 9223372036854775807",
            &unsigned,
            &[]
        ));
        assert!(eval(r"(-1 >> L'\0') < 0", &unsigned, &[]));
        assert!(eval(r"(1 ? -1 : L'\0') > 0", &unsigned, &[]));
        assert!(eval(r"(L'\0' == 0) - 2 < 0", &unsigned, &[]));
        assert!(eval(
            "-1 < 0 && -1 > 0U && 0xffffffffffffffff == -1",
            &[],
            &[]
        ));
    }

    #[test]
    fn wchar_min_elif_keeps_the_c_header_index() {
        let source = r#"
#ifdef __WCHAR_MIN__
#error unexpected predefined minimum
#elif L'\0' - 1 > 0
int unsigned_wchar;
#else
int signed_wchar;
#endif
"#;
        for (ty, expected) in [("unsigned int", "unsigned_wchar"), ("int", "signed_wchar")] {
            let header = Preprocessor::process_c_header_with_prelude(
                source,
                "wchar_probe.h",
                &[],
                &[],
                &[format!("#define __WCHAR_TYPE__ {ty}")],
            )
            .unwrap();
            assert_eq!(header.resolved_tuzo.trim(), format!("int {expected};"));
        }
    }

    #[test]
    fn if_comparisons_and_logic() {
        // The old evaluator returned `l == r` on bools for every comparison:
        // `0 > 5` was true. These pin the fix.
        assert!(!eval("0 > 5", &[], &[]));
        assert!(eval("5 >= 5", &[], &[]));
        assert!(eval("4 <= 4", &[], &[]));
        assert!(eval("1 && !0", &[], &[]));
        assert!(eval("0 || 2", &[], &[]));
        assert!(eval("1 ? 10 : 20 == 10", &[], &[]));
    }

    #[test]
    fn if_undefined_identifier_is_zero() {
        assert!(!eval("UNREGISTERED_NAME", &[], &[]));
        assert!(eval("SOME_FLAG", &[], &["SOME_FLAG"]));
    }

    #[test]
    fn if_malformed_evaluates_false_not_panic() {
        assert!(!eval("3 >", &[], &[]));
        assert!(!eval("(1", &[], &[]));
        assert!(!eval("1 / 0", &[], &[]));
    }
}

#[cfg(test)]
mod directive_tests {
    use super::*;

    /// Resolve a snippet the way the pipeline does (no search dirs, no extra
    /// platform macros), returning the tuzo stream or the error message.
    fn run(src: &str) -> Result<String, String> {
        Preprocessor::process(src, "t.tuzo", &[], &[]).map(|p| p.resolved_tuzo)
    }

    fn body(src: &str) -> String {
        run(src).expect("snippet should resolve").trim().to_string()
    }

    #[test]
    fn presumed_line_controls_conditions_and_ordinary_expansion() {
        let source = "#define HERE() __LINE__\n\
                      #if __LINE__ == 2 && defined(__LINE__)\n\
                      int physical = __LINE__;\n\
                      #endif\n\
                      #define RESET 100\n\
                      #line RESET \"virtual.c\"\n\
                      #if 0\n\
                      #line 999\n\
                      #elif HERE() == 102\n\
                      int chosen = __LINE__;\n\
                      #endif\n\
                      # 200 \"marker.c\"\n\
                      int marker = HERE(\n);\n\
                      #line __LINE__\n\
                      int reset_again = __LINE__;\n";
        for result in [
            Preprocessor::process(source, "physical.tuzo", &[], &[]),
            Preprocessor::process_with_ordered_c_macros(
                source,
                "physical.tuzo",
                &[],
                &[],
                &[],
                &[],
                false,
            ),
            Preprocessor::process_with_ordered_c_macros(
                source,
                "physical.tuzo",
                &[],
                &[],
                &[],
                &[],
                true,
            ),
        ] {
            let result = result.unwrap();
            assert_eq!(
                result.resolved_tuzo,
                "int physical = 3;\nint chosen = 103;\nint marker = 201;\nint reset_again = 202;\n"
            );
            assert_eq!(result.source_map.locate(2), ("physical.tuzo".into(), 10));
        }
    }

    #[test]
    fn presumed_filename_expansion_preserves_physical_source_location() {
        let source = r#"#line 100 "virtual.c"
#line 200
const char *file = __FILE__;
"#;
        let result = Preprocessor::process(source, "physical.tuzo", &[], &[]).unwrap();
        assert_eq!(result.resolved_tuzo, "const char *file = \"virtual.c\";\n");
        assert_eq!(result.source_map.locate(1), ("physical.tuzo".into(), 3));
    }

    #[test]
    fn imported_files_do_not_change_the_callers_presumed_line() {
        let dir = std::env::temp_dir().join(format!("tuzo-presumed-lines-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let child = "#if __LINE__ == 1\n#line 6'00\nint child = __LINE__;\n#endif\n";
        fs::write(dir.join("child.htu"), child).unwrap();
        fs::write(dir.join("child.h"), child).unwrap();

        let tuzo = Preprocessor::process(
            "#line 50\n#import \"child.htu\"\n#if __LINE__ == 51\nint parent = __LINE__;\n#endif\n",
            dir.join("main.tuzo").to_str().unwrap(),
            &[],
            &[],
        );
        let header = Preprocessor::process_c_header(
            "#line 50\n#include \"child.h\"\n#if __LINE__ == 51\nint parent = __LINE__;\n#endif\n",
            dir.join("main.h").to_str().unwrap(),
            &[],
            &[],
        );
        fs::remove_dir_all(&dir).unwrap();
        for result in [tuzo, header] {
            assert_eq!(
                result.unwrap().resolved_tuzo,
                "int child = 600;\nint parent = 52;\n"
            );
        }
    }

    #[test]
    fn c_header_macro_changes_follow_directive_order() {
        let dir = std::env::temp_dir().join(format!("tuzo-ordered-macros-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("initial.h"),
            "#define VALUE(x) x\n#define FLAG 4\n#define ALIAS VALUE(FLAG)\n",
        )
        .unwrap();
        fs::write(dir.join("update.h"), "#undef FLAG\n#define FLAG 9\n").unwrap();
        fs::write(dir.join("remove.h"), "#undef ALIAS\n").unwrap();
        let source = "int before = FLAG;\n\
                      #include \"initial.h\"\nint initial = ALIAS;\n\
                      #include \"update.h\"\nint updated = ALIAS;\n\
                      #undef FLAG\nint after_undef = ALIAS;\n\
                      #include \"remove.h\"\nint after_header_undef = ALIAS;\n";
        let filename = dir.join("main.tuzo");
        let output = Preprocessor::process_with_ordered_c_macros(
            source,
            filename.to_str().unwrap(),
            &[],
            &[],
            &[],
            &[],
            false,
        );
        fs::remove_dir_all(&dir).unwrap();
        let text = output.unwrap().resolved_tuzo;
        for line in [
            "int before = FLAG;",
            "int initial = 4;",
            "int updated = 9;",
            "int after_undef = FLAG;",
            "int after_header_undef = ALIAS;",
        ] {
            assert!(
                text.lines().any(|actual| actual.trim() == line),
                "{line}: {text}"
            );
        }
    }

    #[test]
    fn unterminated_if_is_reported() {
        // Without this, the rest of the file is silently swallowed: the guard
        // directives never reach clang, so nothing downstream would notice.
        let e = run("#if 0\nA\n").unwrap_err();
        assert!(e.contains("unterminated conditional"), "got: {e}");
        assert_eq!(body("#if 1\nA\n#endif\n"), "A");
    }

    #[test]
    fn a_guard_marker_is_not_re_emitted_bare() {
        // `#ifndef NAME / #define NAME / <content> / #endif` cannot keep its
        // guard — the content lives on the tuzo track while `c_out` is a
        // separate stream — but the companion `#define NAME` must NOT survive
        // alone: a bare marker makes a re-emitted `#ifndef NAME` around the
        // same struct skip itself and leave an incomplete type.
        let p = Preprocessor::process(
            "#ifndef FOO_DEFINED\n#define FOO_DEFINED\nstruct Foo { int a; };\n#endif\n",
            "t.tuzo",
            &[],
            &[],
        )
        .expect("resolve");
        assert!(
            !p.c_headers
                .iter()
                .any(|l| l.trim() == "#define FOO_DEFINED"),
            "bare guard marker leaked into the C output: {:?}",
            p.c_headers,
        );
        // A valued define is a real macro, not a marker — it still comes through.
        let p = Preprocessor::process(
            "#ifndef BAR\n#define BAR 42\nstruct Bar { int b; };\n#endif\n",
            "t.tuzo",
            &[],
            &[],
        )
        .expect("resolve");
        assert!(
            p.c_headers.iter().any(|l| l.trim() == "#define BAR 42"),
            "a valued define must survive: {:?}",
            p.c_headers,
        );
    }

    #[test]
    fn stray_endif_elif_else_are_reported() {
        assert!(run("A\n#endif\n")
            .unwrap_err()
            .contains("#endif without matching #if"));
        assert!(run("#elif 1\nA\n")
            .unwrap_err()
            .contains("#elif without matching #if"));
        assert!(run("#else\nA\n")
            .unwrap_err()
            .contains("#else without matching #if"));
    }

    #[test]
    fn branch_after_else_is_reported() {
        let src = "#if 0\nA\n#else\nB\n#elif 1\nC\n#endif\n";
        assert!(run(src).unwrap_err().contains("#elif after #else"));
        let src = "#if 0\nA\n#else\nB\n#else\nC\n#endif\n";
        assert!(run(src).unwrap_err().contains("#else after #else"));
    }

    #[test]
    fn elif_chain_takes_the_first_true_branch() {
        let src = "#if 0\nA\n#elif 1\nB\n#elif 1\nC\n#else\nD\n#endif\nE\n";
        assert_eq!(body(src), "B\nE");
    }

    #[test]
    fn inactive_branch_skips_nested_conditionals() {
        let src = "#if 0\n#if 1\nA\n#endif\nB\n#endif\nC\n";
        assert_eq!(body(src), "C");
    }

    #[test]
    fn if_accepts_forms_without_a_space() {
        assert_eq!(body("#if(1)\nA\n#endif\n"), "A");
        assert_eq!(body("#if !defined(NOPE)\nA\n#endif\n"), "A");
        // `#iffy` is not a conditional directive — it must neither open a block
        // (which would then be unterminated) nor swallow the lines after it.
        assert_eq!(body("A\n#iffy\nB\n"), "A\nB");
    }

    #[test]
    fn undef_flips_ifdef() {
        let src = "#define X 1\n#ifdef X\nA\n#endif\n#undef X\n#ifdef X\nB\n#endif\n";
        assert_eq!(body(src), "A");
    }

    #[test]
    fn if_expands_function_like_macro_calls() {
        let src = "#define ADD(a, b) a + b\n#if ADD(1, 2) == 3\nA\n#endif\n";
        assert_eq!(body(src), "A");
    }

    #[test]
    fn source_platform_guards_follow_target_predefines() {
        let source = "#if defined(__APPLE__)\n#include <sys/sysctl.h>\n#elifdef __linux__\n#include <sys/utsname.h>\n#endif\n#if __aarch64__ == 2\nint arm;\n#endif\n#undef __APPLE__\n#ifdef __APPLE__\nint incorrect;\n#endif\n";
        for (predefine, header) in [
            ("#define __linux__ 1", "#include <sys/utsname.h>"),
            ("#define __APPLE__ 1", "#include <sys/sysctl.h>"),
        ] {
            for llvm in [false, true] {
                let output = Preprocessor::process_with_ordered_c_macros(
                    source,
                    "platform.tuzo",
                    &[],
                    &[],
                    &[],
                    &[predefine.into(), "#define __aarch64__ 2".into()],
                    llvm,
                )
                .unwrap();
                assert!(output.c_headers.iter().any(|line| line == header));
                assert_eq!(output.c_headers.iter().filter(|line| line.starts_with("#include")).count(), 1);
                assert_eq!(output.resolved_tuzo.trim(), "int arm;");
            }
        }
    }

    #[test]
    fn if_accepts_c23_binary_constants_and_digit_separators() {
        assert_eq!(body("#if 0b1010 == 10\nA\n#endif\n"), "A");
        assert_eq!(body("#if 1'0 == 10\nA\n#endif\n"), "A");
        assert_eq!(body("#if 0x1'F == 31\nA\n#endif\n"), "A");
        assert_eq!(body("#if 0b1'0u == 2\nA\n#endif\n"), "A");
    }

    #[test]
    fn skipped_group_does_not_define_macros() {
        // §6.10.1p6: a skipped group is not processed, so its `#define` takes no
        // effect — `X` stays undefined for the later `#ifdef`.
        let src = "#if 0\n#define X 1\n#endif\n#ifdef X\nA\n#else\nB\n#endif\n";
        assert_eq!(body(src), "B");
    }

    #[test]
    fn leading_whitespace_before_directives_is_allowed() {
        assert_eq!(body("  #if 1\nA\n\t#endif\n"), "A");
    }
}
