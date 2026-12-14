// Originally adapted from chibicc preprocess.c and tokenize.c, Copyright (c) 2019
// Rui Ueyama; distributed under the MIT license reproduced in LICENSE-CHIBICC.
// Behavior is aligned with slimcc (the modern fork) for directives chibicc lacks:
// `#elifdef`/`#elifndef`, `__has_include`, `#warning`, `#line`, and line markers.
use crate::preprocessor::{
    column_regions_from, line_control, line_control_delta, macro_name_operand, read_line_control,
    Preprocessor,
};
use cpp::{self as cpp, MacroDef};
use cst::{ColumnRegion, SourceMap, SourceRegistry};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

struct Conditional {
    parent: bool,
    taken: bool,
    active: bool,
    saw_else: bool,
}

/// Implicit search roots for a header that lives inside a `.framework`
/// bundle: each enclosing framework's `Headers` directory and its
/// `Frameworks` directory (where subframeworks live), plus the directory
/// that contains the framework itself. Clang adds these when it enters a
/// framework header; without them `<AE/AE.h>` from CoreServices.h cannot
/// reach `CoreServices.framework/Frameworks/AE.framework/Headers/AE.h`.
fn framework_search_roots(including: &Path) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut dir = including.parent();
    while let Some(current) = dir {
        let is_framework = current
            .file_name()
            .and_then(|name| name.to_str())
            .map_or(false, |name| name.ends_with(".framework"));
        if is_framework {
            if let Some(parent) = current.parent() {
                roots.push(parent.to_path_buf());
            }
            roots.push(current.join("Frameworks"));
            roots.push(current.join("Headers"));
        }
        dir = current.parent();
    }
    roots
}

pub(crate) struct HeaderPreprocessor<'a> {
    dirs: &'a [String],
    macros: HashMap<String, MacroDef>,
    once: HashSet<PathBuf>,
    seen: HashSet<PathBuf>,
    registry: SourceRegistry,
    lines: Vec<(String, u32)>,
    columns: Vec<ColumnRegion>,
    output: String,
}

impl Preprocessor {
    pub fn process_c_header(
        source: &str,
        filename: &str,
        search_dirs: &[String],
        predefined: &[&str],
    ) -> Result<Self, String> {
        Self::process_c_header_with_prelude(source, filename, search_dirs, predefined, &[])
    }

    /// `prelude` is the C compiler's own macro table as raw `#define` lines
    /// (`cc -dM -E`). Defining them before the source lets the index read
    /// system-header `#if` guards the way the real compile does: architecture
    /// checks, `__GNUC__` versions, `__STDC_VERSION__`. Values from the
    /// compiler win over the coarse `NAME 1` predefines, except that `prelude`
    /// cannot undefine anything (it only adds).
    pub fn process_c_header_with_prelude(
        source: &str,
        filename: &str,
        search_dirs: &[String],
        predefined: &[&str],
        prelude: &[String],
    ) -> Result<Self, String> {
        let mut state = HeaderPreprocessor::new(search_dirs, predefined, prelude);
        let prelude_names: HashSet<String> = state.macros.keys().cloned().collect();
        state.process(source, Path::new(filename), 0, 0)?;
        let mut object_macros: Vec<(String, String)> = state
            .macros
            .values()
            .filter(|def| def.params.is_none() && !prelude_names.contains(&def.name))
            .map(|def| (def.name.clone(), def.body.trim().to_string()))
            .collect();
        object_macros.sort();
        Ok(Self {
            resolved_tuzo: state.output,
            c_headers: Vec::new(),
            source_map: SourceMap::from_line_table(state.lines, &mut state.registry)
                .with_columns(state.columns),
            object_macros,
        })
    }
}

impl<'a> HeaderPreprocessor<'a> {
    pub(crate) fn new(search_dirs: &'a [String], predefined: &[&str], prelude: &[String]) -> Self {
        let mut state = Self {
            dirs: search_dirs,
            macros: HashMap::new(),
            once: HashSet::new(),
            seen: HashSet::new(),
            registry: SourceRegistry::new(),
            lines: Vec::new(),
            columns: Vec::new(),
            output: String::new(),
        };
        for name in predefined {
            if let Some(def) = cpp::parse_define(&format!("{} 1", name)) {
                state.macros.insert(def.name.clone(), def);
            }
        }
        for line in prelude {
            // `cc -dM` emits full `#define NAME body` lines; parse_define wants
            // what follows the directive.
            let Some(rest) = line.trim_start().strip_prefix("#define") else {
                continue;
            };
            if let Some(def) = cpp::parse_define(rest) {
                state.macros.insert(def.name.clone(), def);
            }
        }
        crate::embed::define_status_macros(&mut state.macros);
        state
    }

    pub(crate) fn include_macros(
        &mut self,
        directive: &str,
        filename: &str,
    ) -> Vec<(String, Option<MacroDef>)> {
        let previous = self.macros.clone();
        let result = self.process(directive, Path::new(filename), 0, 0);
        self.output.clear();
        self.lines.clear();
        self.columns.clear();
        if result.is_err() {
            self.macros = previous;
            return Vec::new();
        }
        let mut updates = Vec::new();
        for (name, def) in &self.macros {
            if previous.get(name) != Some(def) {
                updates.push((name.clone(), Some(def.clone())));
            }
        }
        for name in previous.into_keys() {
            if !self.macros.contains_key(&name) {
                updates.push((name, None));
            }
        }
        updates
    }

    pub(crate) fn macros_mut(&mut self) -> &mut HashMap<String, MacroDef> {
        &mut self.macros
    }
}

impl HeaderPreprocessor<'_> {
    fn include_path(
        &self,
        argument: &str,
        including: &Path,
        next: Option<usize>,
    ) -> Result<(PathBuf, usize), String> {
        let argument = argument.trim();
        let expanded = if argument.starts_with(['"', '<']) {
            argument.to_string()
        } else {
            cpp::expand(argument, &self.macros)?
        };
        let expanded = expanded.trim();
        let (name, quoted) = if let Some(rest) = expanded.strip_prefix('"') {
            (rest.strip_suffix('"'), true)
        } else if let Some(rest) = expanded.strip_prefix('<') {
            (rest.strip_suffix('>'), false)
        } else {
            (None, false)
        };
        let name = name.ok_or_else(|| format!("expected a header filename: {}", argument))?;
        let path = Path::new(name);
        if next.is_none() && path.is_absolute() && path.is_file() {
            return Ok((path.to_path_buf(), 0));
        }
        if next.is_none() && quoted {
            let local = including.parent().unwrap_or(Path::new(".")).join(name);
            if local.is_file() {
                return Ok((local, 0));
            }
        }
        if !path.is_absolute() {
            let mut lookup = |dir: &Path| -> Option<PathBuf> {
                let direct = dir.join(name);
                if direct.is_file() {
                    return Some(direct);
                }
                // `<Framework/Rest.h>` resolves through the framework search
                // path as `<root>/Framework.framework/Headers/Rest.h` (clang's
                // `-F` lookup); the root is in the search list marked as a
                // framework directory and stored here without the marker.
                if let Some((framework, rest)) = name.split_once('/') {
                    let framed = dir
                        .join(format!("{framework}.framework"))
                        .join("Headers")
                        .join(rest);
                    if framed.is_file() {
                        return Some(framed);
                    }
                }
                None
            };
            for (index, dir) in self.dirs.iter().enumerate().skip(next.unwrap_or(0)) {
                if let Some(found) = lookup(Path::new(dir)) {
                    return Ok((found, index + 1));
                }
            }
            // Headers inside a framework bundle also see that framework's own
            // Headers and its subframeworks (`CoreServices.framework/Frameworks`)
            // — clang adds these implicitly, which is how `<AE/AE.h>` reaches
            // `CoreServices.framework/Frameworks/AE.framework/Headers/AE.h`.
            for dir in framework_search_roots(including) {
                if let Some(found) = lookup(&dir) {
                    return Ok((found, self.dirs.len()));
                }
            }
        }
        Err(format!("cannot open include: {}", name))
    }

    fn expand_text(&mut self, text: &mut String, display: &str, start: u32) -> Result<(), String> {
        if text.is_empty() {
            return Ok(());
        }
        let base = self.lines.len() as u32;
        let presumed: Vec<_> = (0..text.lines().count() as u32)
            .map(|offset| cpp::PresumedLine { number: start.wrapping_add(offset), file: display, splices: &[] })
            .collect();
        let (expanded, mapping) = cpp::expand_mapped_at_sites(text, &self.macros, &presumed)
            .map_err(|e| format!("{}:{}: {}", display, start, e))?;
        self.output.push_str(&expanded);
        self.lines.extend(
            mapping
                .iter()
                .map(|line| (display.to_string(), start.saturating_add(line.src_line - 1))),
        );
        self.columns.extend(column_regions_from(&mapping, base));
        text.clear();
        Ok(())
    }

    /// Evaluate one `#if`/`#elif` condition. `__has_include(...)` needs the
    /// search state of the file that wrote it, so it is resolved here instead
    /// of by the shared expression evaluator (slimcc models these as builtins).
    fn condition(
        &self,
        expr: &str,
        including: &Path,
        next_dir: usize,
        presumed_line: u32,
        presumed_file: &str,
    ) -> Result<bool, String> {
        let substituted = self.substitute_builtin_operators(expr, including, next_dir)?;
        crate::eval_header_condition(
            &substituted,
            &self.macros,
            including,
            self.dirs,
            presumed_line,
            presumed_file,
        )
    }

    /// Is `name` defined for `#ifdef`? Compiler builtin operators count as
    /// defined — clang predefines the `__has_*` operators, and headers test
    /// for them (see [`crate::preprocessor::BUILTIN_OPERATORS`]).
    fn is_defined(&self, name: &str) -> bool {
        matches!(name, "__LINE__" | "__FILE__")
            || self.macros.contains_key(name)
            || crate::preprocessor::BUILTIN_OPERATORS.contains(&name)
    }

    /// Replace compiler builtin operators that look like calls with a constant.
    ///
    /// `__has_include[_next](...)` is answered from the actual search paths,
    /// and `__has_attribute(availability)` is 1 because the parser consumes
    /// `__attribute__((availability(…)))` generically — answering 1 is what
    /// makes `AvailabilityMacros.h` pull in `Availability.h`, whose definitions
    /// of `__OSX_AVAILABLE` / `__API_DEPRECATED` the headers then need.
    ///
    /// Every other `__`-prefixed operator (`__has_feature`, `__has_builtin`,
    /// `__building_module`, `__is_target_arch`, ...) becomes 0: the header
    /// index cannot promise what the compiler would answer, and 0 selects the
    /// ptuzoble fallback branch instead of leaving an unparsable call in the
    /// condition. Operands of `defined` are left alone so
    /// `defined(__has_include)` stays a definedness test rather than becoming
    /// `defined(1)`.
    fn substitute_builtin_operators(
        &self,
        expr: &str,
        including: &Path,
        next_dir: usize,
    ) -> Result<String, String> {
        let bytes = expr.as_bytes();
        let mut out = String::with_capacity(expr.len());
        let mut i = 0;
        while i < bytes.len() {
            let c = bytes[i];
            if !(c.is_ascii_alphabetic() || c == b'_') {
                out.push(c as char);
                i += 1;
                continue;
            }
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &expr[start..i];
            if under_defined(expr, start) || self.macros.contains_key(word) {
                out.push_str(word);
                continue;
            }
            let mut open = i;
            while open < bytes.len() && matches!(bytes[open], b' ' | b'\t') {
                open += 1;
            }
            if !word.starts_with("__") || open >= bytes.len() || bytes[open] != b'(' {
                out.push_str(word);
                continue;
            }
            if word == "__has_embed" {
                let (_, rest) = crate::embed::group(&expr[open..])?;
                let end = expr.len() - rest.len();
                out.push_str(&expr[start..end]);
                i = end;
                continue;
            }
            let (argument, next) = match_paren(expr, open)?;
            let truthy = match word {
                "__has_include" => self.include_path(argument, including, None).is_ok(),
                "__has_include_next" => self
                    .include_path(argument, including, Some(next_dir))
                    .is_ok(),
                _ => cpp::has_operator_answer(word, argument) == Some("1"),
            };
            out.push_str(if truthy { "1" } else { "0" });
            i = next;
        }
        Ok(out)
    }

    fn process(
        &mut self,
        source: &str,
        path: &Path,
        depth: usize,
        next_dir: usize,
    ) -> Result<(), String> {
        if depth > 200 {
            return Err(format!("{}: include nesting exceeds 200", path.display()));
        }
        let identity = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        self.seen.insert(identity.clone());
        let filename = path.to_string_lossy().to_string();
        self.registry.add(&filename, source);
        let normalized = normalize_header(source).map_err(|e| format!("{}: {}", filename, e))?;
        let mut stack: Vec<Conditional> = Vec::new();
        let mut text = String::new();
        let mut text_start = 1;
        let mut text_display = filename.clone();
        // `#line N "file"` (and the GNU `# N "file"` marker) renumbers what
        // follows: `line_delta` shifts physical lines, `display` renames them.
        let mut line_delta: i64 = 0;
        let mut display = filename.clone();
        for (index, line) in normalized.lines().enumerate() {
            let line_number = index as u32 + 1;
            let effective_line = (i64::from(line_number) + line_delta) as u32;
            let active = stack.last().is_none_or(|frame| frame.active);
            let trimmed = line.trim_start();
            let Some(directive) = trimmed.strip_prefix('#') else {
                if active {
                    if text.is_empty() {
                        text_start = effective_line;
                        text_display = display.clone();
                    }
                    text.push_str(line);
                    text.push('\n');
                }
                continue;
            };
            self.expand_text(&mut text, &text_display, text_start)?;
            let directive = directive.trim_start();
            let end = directive
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(directive.len());
            let (command, rest) = directive.split_at(end);
            let rest = rest.trim();
            let failure = |message: &str| format!("{}:{}: {}", filename, line_number, message);
            match command {
                "if" | "ifdef" | "ifndef" => {
                    // A directive inside a skipped parent group is not
                    // processed at all, operand included (clang's rule).
                    let truth = if !active {
                        false
                    } else if command == "if" {
                        self.condition(rest, path, next_dir, effective_line, &display)
                            .map_err(|e| failure(&e))?
                    } else {
                        let name = macro_name_operand(rest).map_err(|m| failure(m))?;
                        self.is_defined(name) == (command == "ifdef")
                    };
                    stack.push(Conditional {
                        parent: active,
                        taken: truth,
                        active: active && truth,
                        saw_else: false,
                    });
                }
                "elif" | "elifdef" | "elifndef" => {
                    let frame = stack.last_mut().ok_or_else(|| failure("stray #elif"))?;
                    if frame.saw_else {
                        return Err(failure("#elif after #else"));
                    }
                    let truth = frame.parent
                        && !frame.taken
                        && if command == "elif" {
                            self.condition(rest, path, next_dir, effective_line, &display)
                                .map_err(|e| failure(&e))?
                        } else {
                            let name = macro_name_operand(rest).map_err(|m| failure(m))?;
                            self.is_defined(name) == (command == "elifdef")
                        };
                    frame.active = truth;
                    frame.taken |= truth;
                }
                "else" => {
                    let frame = stack.last_mut().ok_or_else(|| failure("stray #else"))?;
                    if frame.saw_else {
                        return Err(failure("duplicate #else"));
                    }
                    frame.active = frame.parent && !frame.taken;
                    frame.taken = true;
                    frame.saw_else = true;
                }
                "endif" => {
                    stack.pop().ok_or_else(|| failure("stray #endif"))?;
                }
                _ if !active => {}
                "include" | "include_next" | "import" => {
                    let next = (command == "include_next").then_some(next_dir);
                    let (child, child_next_dir) = self
                        .include_path(rest, path, next)
                        .map_err(|e| failure(&e))?;
                    let identity = fs::canonicalize(&child).unwrap_or_else(|_| child.clone());
                    if self.once.contains(&identity) {
                        continue;
                    }
                    if command == "import" {
                        self.once.insert(identity.clone());
                        if self.seen.contains(&identity) {
                            continue;
                        }
                    }
                    // System headers are not guaranteed to be UTF-8 (Security's
                    // cssmtype.h carries a Windows-1252 apostrophe in a
                    // comment); clang reads raw bytes. Decode lossily so a
                    // stray byte in a comment never aborts the whole index.
                    let bytes = fs::read(&child).map_err(|e| failure(&e.to_string()))?;
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    self.process(&text, &child, depth + 1, child_next_dir)?;
                }
                "embed" => {
                    let expanded = crate::embed::expand(rest, path, self.dirs, &self.macros)
                        .map_err(|error| failure(&error))?;
                    self.output.push_str(&expanded);
                    self.output.push('\n');
                    self.lines.push((display.clone(), effective_line));
                    self.columns.push(crate::embed::column_region(
                        self.lines.len(),
                        expanded.len(),
                        line,
                    ));
                }
                "define" => {
                    let def = cpp::parse_define(rest)
                        .ok_or_else(|| failure("invalid macro definition"))?;
                    self.macros.insert(def.name.clone(), def);
                }
                "undef" => {
                    self.macros.remove(rest);
                }
                "pragma" => {
                    // slimcc/chibicc ignore pragmas other than `once`; a
                    // `#pragma pack` or vendor pragma must not discard the
                    // declarations that follow it.
                    if rest == "once" {
                        self.once.insert(identity.clone());
                    }
                }
                _ if line_control(directive).is_some() => {
                    let (operand, expand) = line_control(directive).unwrap();
                    let marker = read_line_control(operand, expand, &self.macros, effective_line, &display)
                        .map_err(|e| failure(&e))?;
                    if let Some((number, name)) = marker {
                        if let Some(name) = name {
                            display = name;
                        }
                        line_delta = line_control_delta(number, line_number);
                    }
                }
                "warning" => {}
                "" => {}
                "error" => return Err(failure(rest)),
                _ => {
                    return Err(failure(&format!(
                        "unsupported C header directive #{}",
                        command
                    )))
                }
            }
        }
        self.expand_text(&mut text, &text_display, text_start)?;
        if !stack.is_empty() {
            return Err(format!("{}: unterminated conditional", filename));
        }
        Ok(())
    }
}

/// Is the word at `start` the operand of `defined` (with or without the
/// optional parentheses)? Those operands are never macro-expanded, so a
/// `__has_*` spelling there is a name test, not an operator invocation.
fn under_defined(expr: &str, start: usize) -> bool {
    let before = expr[..start].trim_end();
    let before = before.strip_suffix('(').unwrap_or(before).trim_end();
    let Some(prefix) = before.strip_suffix("defined") else {
        return false;
    };
    !prefix
        .chars()
        .next_back()
        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Split the parenthesized argument starting at `open` (a `(` byte index).
/// Returns the argument text and the index just past the closing `)`.
fn match_paren(expr: &str, open: usize) -> Result<(&str, usize), String> {
    let bytes = expr.as_bytes();
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            quote @ (b'"' | b'\'') => {
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i += 2;
                    } else if bytes[i] == quote {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
            }
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Ok((&expr[open + 1..i], i + 1));
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    Err("unclosed __has_* operator".into())
}

/// Parse `N`, `N "file"` (the argument of `#line` and of a GNU line marker).
pub(crate) fn parse_line_marker(text: &str) -> Option<(u32, Option<String>)> {
    let text = text.trim();
    let digits = text
        .find(|c: char| !c.is_ascii_digit() && c != '\'')
        .unwrap_or(text.len());
    // Clang clang/lib/Lex/PPDirectives.cpp, GetLineValue: line numbers
    // remain decimal when their spelling includes digit separators.
    let number = text[..digits].split('\'').try_fold(0u32, |value, part| {
        if part.is_empty() {
            return None;
        }
        part.bytes().try_fold(value, |value, digit| {
            value.checked_mul(10)?.checked_add(u32::from(digit - b'0'))
        })
    })?;
    if text[digits..].starts_with(|c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.')) {
        return None;
    }
    let rest = text[digits..].trim();
    let name = match rest.strip_prefix('"') {
        Some(spelling) => Some(decode_line_filename(spelling)?),
        None => None,
    };
    Some((number, name))
}

// Clang clang/lib/Lex/PPDirectives.cpp, HandleLineDirective: interpret the filename as a narrow string literal.
fn decode_line_filename(spelling: &str) -> Option<String> {
    let mut input = spelling.bytes().peekable();
    let mut bytes = Vec::new();
    while let Some(byte) = input.next() {
        let byte = match byte {
            b'"' => return String::from_utf8(bytes).ok(),
            b'\\' => match input.next()? {
                escape @ (b'\\' | b'"' | b'\'' | b'?') => escape,
                b'a' => 7,
                b'b' => 8,
                b'f' => 12,
                b'n' => b'\n',
                b'r' => b'\r',
                b't' => b'\t',
                b'v' => 11,
                first @ b'0'..=b'7' => {
                    let mut value = u16::from(first - b'0');
                    for _ in 0..2 {
                        let Some(digit @ b'0'..=b'7') = input.peek().copied() else { break };
                        input.next();
                        value = value * 8 + u16::from(digit - b'0');
                    }
                    u8::try_from(value).ok()?
                }
                b'x' => {
                    let mut value = char::from(input.next()?).to_digit(16)? as u8;
                    while let Some(digit) = input.peek().and_then(|&byte| char::from(byte).to_digit(16)) {
                        input.next();
                        value = value.checked_mul(16)?.checked_add(digit as u8)?;
                    }
                    value
                }
                escape @ (b'u' | b'U') => {
                    let mut value = 0u32;
                    for _ in 0..if escape == b'u' { 4 } else { 8 } {
                        value = value * 16 + char::from(input.next()?).to_digit(16)?;
                    }
                    let mut utf8 = [0; 4];
                    bytes.extend_from_slice(char::from_u32(value)?.encode_utf8(&mut utf8).as_bytes());
                    continue;
                }
                _ => return None,
            },
            byte => byte,
        };
        bytes.push(byte);
    }
    None
}

pub(crate) fn normalize_header(source: &str) -> Result<String, String> {
    let canonical = source.replace("\r\n", "\n").replace('\r', "\n");
    let bytes = canonical.as_bytes();
    let mut spliced = Vec::with_capacity(bytes.len());
    let mut i = 0;
    let mut removed = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && bytes.get(i + 1) == Some(&b'\n') {
            removed += 1;
            i += 2;
        } else {
            let byte = bytes[i];
            spliced.push(byte);
            i += 1;
            if byte == b'\n' {
                spliced.extend(std::iter::repeat_n(b'\n', removed));
                removed = 0;
            }
        }
    }
    spliced.extend(std::iter::repeat_n(b'\n', removed));
    let mut output = spliced.clone();
    i = 0;
    while i < spliced.len() {
        if matches!(spliced[i], b'"' | b'\'') {
            let quote = spliced[i];
            i += 1;
            while i < spliced.len() {
                if spliced[i] == b'\\' {
                    i = (i + 2).min(spliced.len());
                } else if spliced[i] == quote {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
        } else if spliced[i].is_ascii_alphabetic() || spliced[i] == b'_' {
            i += 1;
            while i < spliced.len() && (spliced[i].is_ascii_alphanumeric() || spliced[i] == b'_') {
                i += 1;
            }
        } else if spliced[i].is_ascii_digit() {
            i = crate::embed::number_end(&spliced, i);
        } else if spliced[i..].starts_with(b"//") {
            while i < spliced.len() && spliced[i] != b'\n' {
                output[i] = b' ';
                i += 1;
            }
        } else if spliced[i..].starts_with(b"/*") {
            let start = i;
            i += 2;
            while i < spliced.len() && !spliced[i..].starts_with(b"*/") {
                i += 1;
            }
            if i == spliced.len() {
                return Err("unclosed block comment".into());
            }
            i += 2;
            for byte in &mut output[start..i] {
                if *byte != b'\n' {
                    *byte = b' ';
                }
            }
        } else {
            i += 1;
        }
    }
    Ok(String::from_utf8(output).unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deprecated_message_extension_enables_attribute_macro() {
        let result = Preprocessor::process_c_header(
            "#if defined(__has_extension)\n\
             #if __has_extension(attribute_deprecated_with_message)\n\
             #define ATS_UNAVAILABLE __attribute__((deprecated(\"unsupported\")))\n\
             #endif\n#endif\n\
             extern int generation(void) ATS_UNAVAILABLE;\n",
            "api.h",
            &[],
            &[],
        )
        .unwrap();
        assert!(!result.resolved_tuzo.contains("ATS_UNAVAILABLE"));
        assert!(result.resolved_tuzo.contains("deprecated(\"unsupported\")"));
    }

    #[test]
    fn shared_macros_and_conditionals() {
        let result = Preprocessor::process_c_header(
            "#define TYPE unsigned long\n#if defined(TYPE) && !defined(NO)\ntypedef TYPE Count;\n#else\ntypedef int Hidden;\n#endif\n#undef TYPE\n#ifdef TYPE\n#error undef failed\n#endif\n",
            "api.h", &[], &[],
        ).unwrap();
        assert!(result
            .resolved_tuzo
            .contains("typedef unsigned long Count;"));
        assert!(!result.resolved_tuzo.contains("Hidden"));
        assert_eq!(result.source_map.locate(1), ("api.h".into(), 3));
    }

    #[test]
    fn includes_nested_headers_with_shared_macros_and_source_locations() {
        let root = std::env::temp_dir().join(format!(
            "tuzo-c-header-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let local = root.join("local");
        let search = root.join("search");
        fs::create_dir_all(&local).unwrap();
        fs::create_dir_all(&search).unwrap();
        fs::write(local.join("types.h"), "#ifndef TYPES_H\n#define TYPES_H\ntypedef int LocalType;\n#include <nested.h>\n#endif\n").unwrap();
        fs::write(search.join("types.h"), "typedef long WrongType;\n").unwrap();
        fs::write(
            search.join("nested.h"),
            "typedef unsigned long NestedType;\n",
        )
        .unwrap();
        let source = "#define HEADER \\\n\"types.h\"\n#include HEADER\n#include \"types.h\"\n";
        let dirs = vec![search.to_string_lossy().into_owned()];
        let result = Preprocessor::process_c_header(
            source,
            local.join("main.h").to_str().unwrap(),
            &dirs,
            &[],
        )
        .unwrap();
        assert!(result.resolved_tuzo.contains("typedef int LocalType;"));
        assert!(result
            .resolved_tuzo
            .contains("typedef unsigned long NestedType;"));
        assert!(!result.resolved_tuzo.contains("WrongType"));
        let local_line = result
            .resolved_tuzo
            .lines()
            .position(|line| line.contains("LocalType"))
            .unwrap()
            + 1;
        let nested_line = result
            .resolved_tuzo
            .lines()
            .position(|line| line.contains("NestedType"))
            .unwrap()
            + 1;
        assert_eq!(result.source_map.locate(local_line).1, 3);
        assert_eq!(
            result.source_map.locate(nested_line).0,
            search.join("nested.h").to_string_lossy()
        );
        assert_eq!(result.resolved_tuzo.matches("LocalType").count(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn import_expands_c_and_tuzo_named_headers_once() {
        let root = std::env::temp_dir().join(format!(
            "tuzo-c-import-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("types.h"),
            "#import \"types.h\"\ntypedef int ImportedType;\n",
        )
        .unwrap();
        fs::write(root.join("types.htu"), "typedef long TuzoNamedType;\n").unwrap();
        let source = "#include \"types.h\"\n#import \"types.h\"\n#include \"types.h\"\n#import \"./types.h\"\n#import \"types.htu\"\n";
        let result =
            Preprocessor::process_c_header(source, root.join("main.h").to_str().unwrap(), &[], &[])
                .unwrap();
        assert_eq!(result.resolved_tuzo.matches("ImportedType").count(), 1);
        assert_eq!(result.resolved_tuzo.matches("TuzoNamedType").count(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn function_like_macro_calls_can_span_header_lines() {
        let result = Preprocessor::process_c_header(
            "#define DECLARE(name, type) typedef type name;\nDECLARE(\nCount,\nunsigned long\n)\n",
            "multiline.h",
            &[],
            &[],
        )
        .unwrap();
        assert!(result
            .resolved_tuzo
            .contains("typedef unsigned long Count;"));
        let output_line = result
            .resolved_tuzo
            .lines()
            .position(|line| line.contains("Count"))
            .unwrap()
            + 1;
        assert_eq!(
            result.source_map.locate(output_line),
            ("multiline.h".into(), 2)
        );
    }

    #[test]
    fn expansion_columns_resolve_to_the_invocation_site() {
        use cst::SpanOrigin;
        let result = Preprocessor::process_c_header(
            "#define T unsigned long\ntypedef T Count;\n",
            "cols.h",
            &[],
            &[],
        )
        .unwrap();
        // `typedef ` stays verbatim at column 1, the expansion is synthetic at
        // its invocation column 9, and ` Count;` shifts from 10 to 22.
        assert_eq!(result.source_map.adjust_col(1, 1), (1, SpanOrigin::Source));
        assert_eq!(
            result.source_map.adjust_col(1, 9),
            (9, SpanOrigin::Synthetic)
        );
        assert_eq!(
            result.source_map.adjust_col(1, 23),
            (11, SpanOrigin::Source)
        );
    }

    #[test]
    fn embed_in_headers_resolves_resources_and_maps_generated_bytes() {
        let root = std::env::temp_dir().join(format!("tuzo-embed-header-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("asset.bin"), [255, 0, 31]).unwrap();
        let dirs = vec![root.to_string_lossy().into_owned()];
        let source = "#if __has_embed(<asset.bin>) == __STDC_EMBED_FOUND__\nunsigned char a[] = {\n  #embed <asset.bin> limit(0'2)\n};\n#endif\n";
        let result = Preprocessor::process_c_header(source, "embed-test.h", &dirs, &[]).unwrap();
        assert_eq!(result.resolved_tuzo, "unsigned char a[] = {\n 255,0 \n};\n");
        assert_eq!(
            result.source_map.adjust_col(2, 6),
            (3, cst::SpanOrigin::Synthetic)
        );

        let file = fs::File::create(root.join("large.bin")).unwrap();
        file.set_len(1024 * 1024 + 1).unwrap();
        let failure =
            Preprocessor::process_c_header("#embed <large.bin>", "embed-test.h", &dirs, &[]);
        assert!(matches!(failure, Err(message) if message.contains("exceeds 1048576 bytes")));
        let bounded = Preprocessor::process_c_header(
            "#embed <large.bin> limit(1)",
            "embed-test.h",
            &dirs,
            &[],
        )
        .unwrap();
        assert_eq!(bounded.resolved_tuzo.trim(), "0");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn has_include_operators_follow_the_search_paths() {
        let root = std::env::temp_dir().join(format!(
            "tuzo-has-include-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let local = root.join("local");
        let search = root.join("search");
        fs::create_dir_all(&local).unwrap();
        fs::create_dir_all(&search).unwrap();
        fs::write(search.join("present.h"), "typedef int Present;\n").unwrap();
        fs::write(local.join("sibling.h"), "typedef int Sibling;\n").unwrap();
        let source = "#if __has_include(<present.h>)\ntypedef int AngleFound;\n#endif\n#if __has_include(<missing.h>)\ntypedef int AngleMissing;\n#endif\n#if __has_include(\"sibling.h\")\ntypedef int QuotedFound;\n#endif\n#if __has_attribute(packed) && !__has_builtin(__builtin_expect)\ntypedef int AttributeFallback;\n#endif\n";
        let dirs = vec![search.to_string_lossy().into_owned()];
        let result = Preprocessor::process_c_header(
            source,
            local.join("main.h").to_str().unwrap(),
            &dirs,
            &[],
        )
        .unwrap();
        assert!(result.resolved_tuzo.contains("AngleFound"));
        assert!(!result.resolved_tuzo.contains("AngleMissing"));
        assert!(result.resolved_tuzo.contains("QuotedFound"));
        assert!(!result.resolved_tuzo.contains("AttributeFallback"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn line_markers_renumber_following_lines() {
        let result = Preprocessor::process_c_header(
            "#line 100 \"virtual.h\"\ntypedef int Shifted;\n# 7 \"gnu.h\"\ntypedef int Marked;\n",
            "physical.h",
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(result.source_map.locate(1), ("virtual.h".to_string(), 100));
        assert_eq!(result.source_map.locate(2), ("gnu.h".to_string(), 7));
    }

    #[test]
    fn presumed_line_controls_header_conditions_and_ordinary_expansion() {
        let source = "#ifdef __LINE__\n\
                      int physical = __LINE__;\n\
                      #endif\n\
                      #define HERE __LINE__\n\
                      #define RESET 100 \"virtual.h\"\n\
                      #line RESET\n\
                      #if defined __LINE__ && HERE == 100\n\
                      int shifted = HERE;\n\
                      #else\n\
                      #error wrong line\n\
                      #endif\n\
                      # 7 \"gnu.h\"\n\
                      #if 0\n\
                      #line 999\n\
                      #elif HERE == 9\n\
                      int marked = HERE;\n\
                      #endif\n";
        let result = Preprocessor::process_c_header(source, "physical.h", &[], &[]).unwrap();
        assert_eq!(
            result.resolved_tuzo,
            "int physical = 2;\nint shifted = 101;\nint marked = 10;\n"
        );
        assert_eq!(result.source_map.locate(2), ("virtual.h".into(), 101));
        assert_eq!(result.source_map.locate(3), ("gnu.h".into(), 10));
    }

    #[test]
    fn unknown_pragmas_and_warnings_do_not_discard_declarations() {
        let result = Preprocessor::process_c_header(
            "#pragma pack(push, 1)\n#pragma GCC visibility push(default)\n#warning vendor header is old\ntypedef int AfterPragmas;\n",
            "pragmas.h",
            &[],
            &[],
        )
        .unwrap();
        assert!(result.resolved_tuzo.contains("typedef int AfterPragmas;"));
        assert!(!result.resolved_tuzo.contains("warning"));
    }

    #[test]
    fn continued_directives_keep_their_starting_line() {
        let result = Preprocessor::process_c_header(
            "#define TYPE \\\nunsigned long\ntypedef TYPE Count;\n",
            "continued.h",
            &[],
            &[],
        )
        .unwrap();
        assert!(result
            .resolved_tuzo
            .contains("typedef unsigned long Count;"));
        let output_line = result
            .resolved_tuzo
            .lines()
            .position(|line| line.contains("Count"))
            .unwrap()
            + 1;
        assert_eq!(
            result.source_map.locate(output_line),
            ("continued.h".into(), 3)
        );
    }

    #[test]
    fn comments_and_newlines_follow_translation_phase_order() {
        let result = Preprocessor::process_c_header(
            "/* comment\r#error ignored\r*/\r#define TYPE unsigned/**/long // trailing\rtypedef TYPE Count;\rconst char *url = \"https://example\";\r",
            "comments.h", &[], &[],
        ).unwrap();
        assert!(result.resolved_tuzo.contains("Count;"));
        assert!(result.resolved_tuzo.contains("\"https://example\""));
        assert!(!result.resolved_tuzo.contains("#error"));
        assert!(Preprocessor::process_c_header("/* open", "bad.h", &[], &[]).is_err());
        let spliced = normalize_header("// hidden \\\n#error hidden\nint visible;\n").unwrap();
        assert!(!spliced.contains("#error"));
        assert!(spliced.contains("int visible;"));
    }

    #[test]
    fn include_next_tracks_each_headers_search_position() {
        let root = std::env::temp_dir().join(format!(
            "tuzo-include-next-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let dirs: Vec<String> = ["wrapper", "middle", "system"]
            .iter()
            .map(|name| {
                let dir = root.join(name);
                fs::create_dir_all(&dir).unwrap();
                dir.to_str().unwrap().to_string()
            })
            .collect();
        fs::write(root.join("wrapper/api.h"), "#include <helper.h>\n#define NEXT_HEADER <api.h>\n#include_next NEXT_HEADER\n#include_next \"api.h\"\n").unwrap();
        fs::write(root.join("system/helper.h"), "typedef int Helper;\n").unwrap();
        fs::write(
            root.join("middle/api.h"),
            "#include_next <api.h>\ntypedef int Middle;\n",
        )
        .unwrap();
        fs::write(root.join("system/api.h"), "typedef long System;\n").unwrap();
        let result = Preprocessor::process_c_header(
            "#define helper wrong\n#include <api.h>\n",
            root.join("main.h").to_str().unwrap(),
            &dirs,
            &[],
        )
        .unwrap();
        assert_eq!(result.resolved_tuzo.matches("Helper;").count(), 1);
        assert_eq!(result.resolved_tuzo.matches("Middle;").count(), 2);
        assert_eq!(result.resolved_tuzo.matches("System;").count(), 2);
        let line = result
            .resolved_tuzo
            .lines()
            .position(|line| line.contains("System;"))
            .unwrap()
            + 1;
        assert_eq!(
            result.source_map.locate(line),
            (root.join("system/api.h").to_str().unwrap().to_string(), 1)
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn c23_conditional_branches_match_in_headers_and_tuzo_source() {
        let source = "#define PRESENT 1\n#if 0\n#error skipped\n#elifdef PRESENT\ntypedef int Defined;\n#elifndef ABSENT\n#error already taken\n#endif\n#if 0\n#elifndef ABSENT\ntypedef long Missing;\n#endif\n#if 0\n#if 0\n#elifdef PRESENT\n#error inactive parent\n#endif\n#endif\n";
        let header = Preprocessor::process_c_header(source, "branches.h", &[], &[]).unwrap();
        let tuzo = Preprocessor::process(source, "branches.tuzo", &[], &[]).unwrap();
        for result in [header, tuzo] {
            assert!(result.resolved_tuzo.contains("typedef int Defined;"));
            assert!(result.resolved_tuzo.contains("typedef long Missing;"));
            assert!(!result.resolved_tuzo.contains("#error"));
        }
        for source in [
            "#elifdef PRESENT\n",
            "#if 0\n#else\n#elifndef ABSENT\n#endif\n",
        ] {
            assert!(Preprocessor::process_c_header(source, "bad.h", &[], &[]).is_err());
            assert!(Preprocessor::process(source, "bad.tuzo", &[], &[]).is_err());
        }
    }

    #[test]
    fn c23_conditional_operands_are_diagnosed_like_clang() {
        for source in [
            "#if 0\n#elifdef 1\n#endif\n",
            "#if 0\n#elifndef\n#endif\n",
            "#if 1\n#ifdef 1\n#endif\n",
            "#if 1\n#ifndef\n#endif\n",
        ] {
            for result in [
                Preprocessor::process_c_header(source, "bad.h", &[], &[]),
                Preprocessor::process(source, "bad.tuzo", &[], &[]),
            ] {
                let error = result.err().expect(source);
                assert!(
                    error.contains("macro name missing")
                        || error.contains("macro name must be an identifier"),
                    "{source:?} -> {error}"
                );
            }
        }

        // Only a directive that is actually processed is checked: a skipped
        // group's nested `#ifdef`, and an `#elif` after a taken branch, are
        // skipped whole (clang accepts both).
        for source in [
            "#if 0\n#ifdef 1\n#endif\n#endif\n",
            "#if 1\n#elifdef 1\n#endif\n",
        ] {
            assert!(
                Preprocessor::process_c_header(source, "ok.h", &[], &[]).is_ok(),
                "{source:?}"
            );
            assert!(
                Preprocessor::process(source, "ok.tuzo", &[], &[]).is_ok(),
                "{source:?}"
            );
        }
    }

    #[test]
    fn conditional_directive_names_are_whole_identifiers() {
        // `#elifdefB` used to match the `#elifdef` prefix, so the branch looked
        // selected whenever `B` was defined; it is an unknown directive.
        let source = "#define B 1\n#if 0\nint a;\n#elifdefB\nint b;\n#endif\nint c;\n";
        let result = Preprocessor::process(source, "boundary.tuzo", &[], &[]).unwrap();
        assert!(
            !result.resolved_tuzo.contains("int b;"),
            "{}",
            result.resolved_tuzo
        );
        assert!(result.resolved_tuzo.contains("int c;"));

        // Likewise `#ifdefX` opens no conditional, so its `#endif` is stray.
        let stray =
            Preprocessor::process("#define X 1\n#ifdefX\n#endif\n", "boundary.tuzo", &[], &[]);
        assert!(stray.err().unwrap().contains("#endif without matching #if"));
    }

    #[test]
    fn rejects_unhandled_directives_and_unclosed_conditionals() {
        assert!(Preprocessor::process_c_header("#unknown", "a.h", &[], &[]).is_err());
        assert!(
            Preprocessor::process_c_header("#include_next <a.h>", "a.h", &[], &[])
                .err()
                .unwrap()
                .contains("cannot open include")
        );
        assert!(Preprocessor::process_c_header("#if 1\n", "a.h", &[], &[]).is_err());
    }
}
