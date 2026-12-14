//! Tuzo-side macro expansion.
//!
//! Tuzo preserves C preprocessing interoperability: plain C `#define`s are passed through verbatim to the
//! C compiler, which expands them as usual. But a macro whose body contains
//! tuzo-specific syntax (`[receiver msg]`, `@keyword`, `^{...}`) cannot be
//! expanded by any C compiler — the body is not C. For those macros tuzoc
//! expands them itself, at the source level, before lexing.
//!
//! The expansion algorithm follows the C standard's specification of macro
//! replacement (ISO/IEC 9899:2011 §6.10.3), implemented independently against
//! tuzo's own token model:
//!
//! - object-like macros: name → replacement list, then rescan (§6.10.3.1)
//! - function-like macros: arguments collected on balanced parens, each
//!   argument fully macro-expanded before substitution (§6.10.3.1),
//!   except an argument that is the operand of `#` or `##` (§6.10.3.2/3)
//! - `#param` stringifies the *unexpanded* argument (§6.10.3.2)
//! - `a ## b` pastes the surrounding tokens; operands of `##` are not
//!   expanded before pasting (§6.10.3.3)
//! - `__VA_ARGS__` receives the trailing variadic arguments joined with
//!   commas (§6.10.3.4)
//! - a macro name is not re-expanded inside its own expansion — the "hide
//!   set" freeze that terminates recursion (§6.10.3.1p2 / the standard's
//!   blue-paint rule). We approximate with a per-expansion active set, which
//!   agrees with the standard for all non-pathological nesting.
//!
//! Deliberate limitations (reported as clear errors, never silent):
//! - a macro invocation must be complete on one logical line
//! - no `#if`-context macro evaluation (conditionals only test definedness)
//! - `_Pragma` inside a macro *body*: §6.10.9 defines the pragma at the
//!   *invocation* site, relative to the tokens around the call — a position a
//!   source-level expander has no way to name — so expanding such a macro is
//!   an error instead of a silently misplaced pragma. A `_Pragma(...)` written
//!   directly in the source never reaches this crate: it travels as a verbatim
//!   pass-through line and lands in the generated C where it was written.

use std::collections::{HashMap, HashSet};

/// A parsed `#define`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacroDef {
    pub name: String,
    /// `None` = object-like; `Some(params)` = function-like.
    pub params: Option<Vec<String>>,
    /// Function-like declared with `, ...` — trailing args land in `__VA_ARGS__`.
    pub variadic: bool,
    /// Replacement list (single logical line: continuations pre-joined).
    pub body: String,
}

/// True when the macro body contains tuzo-specific syntax that a C compiler
/// could not expand: an `@` keyword, a message send, or a block literal.
///
/// Heuristic (conservative in the harmless direction): an ObjC message send
/// has `[` in token-initial position (preceded by whitespace, start of line,
/// or an opening punctuation), whereas C indexing glues `[` directly onto an
/// identifier/`)`/`]`. If a pure-C macro is misclassified anyway, expansion is
/// still harmless — the body has no tuzo syntax, so splicing it back yields
/// the same text; the only loss is that the definition no longer reaches the
/// C prelude.
pub fn body_has_tuzo_syntax(body: &str) -> bool {
    let bytes = body.as_bytes();
    let mut i = 0;
    let mut prev_significant: Option<u8> = None; // last non-space char
    while i < bytes.len() {
        match bytes[i] {
            b'@' if i + 1 < bytes.len()
                && !matches!(bytes[i + 1], b' ' | b'\t' | b'(' | b')' | b',' | b';') =>
            {
                // @keyword, @"boxed literal", @42 — anything ObjC-ish. A lone
                // @ followed by punctuation/whitespace is not tuzo syntax.
                return true;
            }
            b'[' => {
                let token_initial = match prev_significant {
                    None => true,
                    Some(c) => !(c.is_ascii_alphanumeric() || c == b'_' || c == b')' || c == b']'),
                };
                if token_initial {
                    return true;
                }
                prev_significant = Some(b'[');
            }
            b'^' if i + 1 < bytes.len() && bytes[i + 1] == b'{' => return true,
            b'"' => {
                i = skip_string(bytes, i, b'"');
                prev_significant = Some(b'"');
                continue;
            }
            b'\'' => {
                i = skip_string(bytes, i, b'\'');
                prev_significant = Some(b'\'');
                continue;
            }
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'/' => return false, // rest is a comment
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
                continue;
            }
            c if c == b' ' || c == b'\t' => {}
            c => prev_significant = Some(c),
        }
        i += 1;
    }
    false
}

/// Skip a string/char literal starting at `i` (the quote), returning the index
/// just past the closing quote (or end of input if unterminated).
fn skip_string(bytes: &[u8], mut i: usize, quote: u8) -> usize {
    i += 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == quote {
            return i + 1;
        }
        i += 1;
    }
    i
}

/// Remove `//` and `/* */` comments from a define line, honoring string and
/// char literals. C's translation phase 3 replaces comments with a space
/// before directives are parsed — a trailing `// note` in a `#define` must
/// not become part of the replacement list (it would swallow the rest of
/// every expanded line).
fn strip_comments(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'"' || c == b'\'' {
            let end = skip_string(bytes, i, c);
            let end = end.min(bytes.len());
            out.push_str(&text[i..end]);
            i = end;
            continue;
        }
        if c == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            break; // rest of the (logical) line is a comment
        }
        if c == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            out.push(' '); // phase 3: one space in place of the comment
            continue;
        }
        out.push(c as char);
        i += 1;
    }
    out
}

/// Parse a `#define` line (continuations already joined into `rest`).
/// Returns None if the line is not a well-formed define.
pub fn parse_define(rest: &str) -> Option<MacroDef> {
    let rest = strip_comments(rest).trim().to_string();
    let bytes = rest.as_bytes();
    // Macro name: identifier immediately after #define.
    let mut i = 0;
    while i < bytes.len() && (bytes[i] as char).is_whitespace() {
        i += 1;
    }
    let name_start = i;
    while i < bytes.len() && ((bytes[i] as char).is_alphanumeric() || bytes[i] == b'_') {
        i += 1;
    }
    if i == name_start {
        return None;
    }
    let name = rest[name_start..i].to_string();

    // Function-like iff '(' immediately follows the name (no space) — C11 6.10.3p3.
    if i < bytes.len() && bytes[i] == b'(' {
        let close = find_matching_paren(bytes, i)?;
        let param_txt = &rest[i + 1..close];
        let body = rest[close + 1..].trim().to_string();
        let mut params = Vec::new();
        let mut variadic = false;
        for p in param_txt.split(',') {
            let p = p.trim();
            if p == "..." {
                variadic = true;
                continue;
            }
            // GNU/C23 named variadic parameter (`args...`), e.g. clang's
            // ptrauth.h `ptrauth_cxx_vtable_pointer(key, addr, extra...)`.
            // The name is only referenced by C++ pack-expansion bodies, which
            // never reach this C-level expander; record the variadic tail.
            if let Some(pack) = p.strip_suffix("...") {
                let pack = pack.trim();
                if pack.is_empty()
                    || pack
                        .bytes()
                        .all(|c| (c as char).is_alphanumeric() || c == b'_')
                {
                    variadic = true;
                    continue;
                }
            }
            if p.is_empty() && param_txt.trim().is_empty() {
                continue;
            }
            if !p
                .bytes()
                .all(|c| (c as char).is_alphanumeric() || c == b'_')
            {
                return None; // not a plain identifier list — leave to C
            }
            params.push(p.to_string());
        }
        return Some(MacroDef {
            name,
            params: Some(params),
            variadic,
            body,
        });
    }

    let body = rest[i..].trim().to_string();
    Some(MacroDef {
        name,
        params: None,
        variadic: false,
        body,
    })
}

fn find_matching_paren(bytes: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            b'"' => {
                i = skip_string(bytes, i, b'"');
                continue;
            }
            b'\'' => {
                i = skip_string(bytes, i, b'\'');
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Compiler "has-operator" answers (`__has_attribute`, `__has_feature`, …).
///
/// These are OPERATORS, not macros: clang substitutes `0`/`1` wherever they
/// appear in text, not only in `#if`. Apple's xpc/base.h pastes the answer
/// into a macro name (`XPC_ATTRIBUTE(visibility)` →
/// `XPC_CONCAT(_XPC_CHOOSE_, __has_attribute(visibility))`), so leaving the
/// operator unexpanded produced `_XPC_CHOOSE___has_attribute` identifiers.
/// The `#if` evaluator answers the same values through this table.
///
/// `None` means "not a has-operator". Attribute capabilities include `availability`
/// and `attribute_deprecated_with_message`, both retained in generated C:
/// the front end parses `__attribute__((availability(…)))` generically, and
/// announcing it is what makes `AvailabilityMacros.h` include
/// `Availability.h` (term.h's `__OSX_AVAILABLE` would stay undefined
/// otherwise). Everything else answers 0, which selects the ptuzoble
/// fallback branch a header was written to have.
///
/// The overflow builtins are the exception: `os/overflow.h` guards a hard
/// `#error os_overflow expects type-generic builtins` behind
/// `__has_builtin(__builtin_{add,sub,mul}_overflow)`, so answering 0 there
/// aborts the header instead of selecting a fallback. They are ordinary calls
/// when they reach generated C, so claiming them is safe.
pub fn has_operator_answer(name: &str, argument: &str) -> Option<&'static str> {
    let answer = match name {
        "__has_attribute" => argument.trim() == "availability",
        "__has_builtin" => matches!(
            argument.trim(),
            "__builtin_add_overflow"
                | "__builtin_sub_overflow"
                | "__builtin_mul_overflow"
                | "__builtin___memcpy_chk"
        ),
        "__has_feature" | "__has_extension" => {
            argument.trim() == "attribute_deprecated_with_message"
        }
        "__has_c_attribute" | "__has_declspec_attribute" => false,
        _ => return None,
    };
    Some(if answer { "1" } else { "0" })
}

/// Expand every tuzo macro invocation in `src`.
/// Errors describe the problem with a 1-based line number in `src`.
pub fn expand(src: &str, table: &HashMap<String, MacroDef>) -> Result<String, String> {
    Ok(expand_mapped(src, table)?.0)
}

/// How one run of bytes on an expanded line came to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegKind {
    /// Verbatim source text, starting at this 1-based byte column of the
    /// source line it was scanned from.
    Verbatim { src_col: u32 },
    /// Output of expanding the macro invoked at this 1-based byte column: the
    /// bytes have no column of their own in the source, so they name the call.
    Invocation { col: u32 },
}

/// One run of bytes on an output line; `len` is in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seg {
    pub len: u32,
    pub kind: SegKind,
}

/// One expanded output line: the source line it is attributed to, plus the runs
/// its bytes came from, left to right.
#[derive(Debug, Clone)]
pub struct ExpandedLine {
    /// 1-based line in the *input*: the invocation site's line for a call, the
    /// line's own number otherwise — the attribution the map has always used.
    pub src_line: u32,
    pub segs: Vec<Seg>,
}

/// Record `n` output bytes, merging into the previous run when it continues the
/// same one (adjacent verbatim bytes, or one macro expanding in two steps).
fn push_seg(segs: &mut Vec<Seg>, n: u32, kind: SegKind) {
    if n == 0 {
        return;
    }
    if let Some(last) = segs.last_mut() {
        let continues = match (last.kind, kind) {
            (SegKind::Verbatim { src_col: a }, SegKind::Verbatim { src_col: b }) => {
                a + last.len == b
            }
            (SegKind::Invocation { col: a }, SegKind::Invocation { col: b }) => a == b,
            _ => false,
        };
        if continues {
            last.len += n;
            return;
        }
    }
    segs.push(Seg { len: n, kind });
}

/// Append verbatim text scanned at 1-based byte column `src_col`.
fn push_verbatim(out: &mut String, segs: &mut Vec<Seg>, text: &str, src_col: u32) {
    if text.is_empty() {
        return;
    }
    out.push_str(text);
    push_seg(segs, text.len() as u32, SegKind::Verbatim { src_col });
}

/// Append text the macro invoked at 1-based byte column `col` produced.
fn push_invocation(out: &mut String, segs: &mut Vec<Seg>, text: &str, col: u32) {
    if text.is_empty() {
        return;
    }
    out.push_str(text);
    push_seg(segs, text.len() as u32, SegKind::Invocation { col });
}

/// Append one scanned byte verbatim. The byte keeps the scanner's historical
/// `as char` re-encoding so the output text is unchanged; only the recorded run
/// length follows what was actually written.
fn push_byte_verbatim(out: &mut String, segs: &mut Vec<Seg>, b: u8, src_col: u32) {
    let before = out.len();
    out.push(b as char);
    let n = (out.len() - before) as u32;
    push_seg(segs, n, SegKind::Verbatim { src_col });
}

/// Slice the run list to the byte range `[from, to)` of one output line.
///
/// `joined` marks a chunk that pulled in further source lines: text before the
/// call keeps its own column (it is still on the line the author wrote), but
/// everything after it sits inside the collapsed call, so those bytes name the
/// invocation site — the same place their line is attributed to.
fn segs_in_range(segs: &[Seg], from: usize, to: usize, joined: bool) -> Vec<Seg> {
    let first_invocation = segs.iter().find_map(|s| match s.kind {
        SegKind::Invocation { col } => Some(col),
        SegKind::Verbatim { .. } => None,
    });
    let mut out: Vec<Seg> = Vec::new();
    let mut pos = 0usize;
    let mut seen_invocation = false;
    for seg in segs {
        let seg_start = pos;
        let seg_end = pos + seg.len as usize;
        pos = seg_end;
        let (a, b) = (seg_start.max(from), seg_end.min(to));
        if a < b {
            let n = (b - a) as u32;
            let kind = match seg.kind {
                SegKind::Verbatim { src_col } => {
                    let col = src_col + (a - seg_start) as u32;
                    match first_invocation {
                        Some(col) if joined && seen_invocation => SegKind::Invocation { col },
                        _ => SegKind::Verbatim { src_col: col },
                    }
                }
                SegKind::Invocation { col } => {
                    seen_invocation = true;
                    SegKind::Invocation { col }
                }
            };
            push_seg(&mut out, n, kind);
        } else if let SegKind::Invocation { .. } = seg.kind {
            // Passed it: what follows on this line is inside the call.
            seen_invocation = true;
        }
    }
    out
}

/// Expand every tuzo macro invocation in `src`, letting a function-like call
/// span source lines, and report where each output line came from: one
/// [`ExpandedLine`] per emitted line, in order.
///
/// A call split across lines is expanded as a whole, and every line it produces
/// is attributed to the line the call *starts* on — its invocation site. That
/// keeps a diagnostic inside the expansion pointing at the line the author
/// actually wrote, and keeps the caller's line map in step: the map gets one
/// entry per **output** line, not per input line, so source lines collapsed by
/// the expansion (an argument spread over three lines becomes one) cannot shift
/// every following position.
///
/// Each line's `segs` carry the same provenance for **columns**: an expansion
/// moves text that follows it along the line, and the bytes it produced have no
/// column in the source at all. Consumers remap columns with
/// `tuzo_cst::SourceMap::adjust_col`.
pub fn expand_mapped(
    src: &str,
    table: &HashMap<String, MacroDef>,
) -> Result<(String, Vec<ExpandedLine>), String> {
    expand_mapped_at_sites(src, table, &[])
}

pub struct PresumedLine<'a> {
    pub number: u32,
    pub file: &'a str,
    /// Presumed line numbers at splice byte offsets within this logical line.
    pub splices: &'a [(usize, u32)],
}

pub fn expand_mapped_at_sites(
    src: &str,
    table: &HashMap<String, MacroDef>,
    source_lines: &[PresumedLine<'_>],
) -> Result<(String, Vec<ExpandedLine>), String> {
    let src_lines: Vec<&str> = src.lines().collect();
    if table.is_empty()
        && !src.contains("__has_")
        && (source_lines.is_empty() || !(src.contains("__LINE__") || src.contains("__FILE__")))
    {
        let lines = (1..=src_lines.len() as u32)
            .map(|l| ExpandedLine {
                src_line: l,
                segs: Vec::new(),
            })
            .collect();
        return Ok((src.to_string(), lines));
    }
    let mut out = String::with_capacity(src.len());
    let mut map: Vec<ExpandedLine> = Vec::new();
    let mut i = 0usize;
    while i < src_lines.len() {
        let mut sites = Vec::new();
        let add_line = |sites: &mut Vec<_>, index: usize, offset: usize| {
            if let Some(line) = source_lines.get(index) {
                sites.push((offset, (line.number, line.file)));
                sites.extend(
                    line.splices
                        .iter()
                        .map(|&(byte, number)| (offset + byte, (number, line.file))),
                );
            }
        };
        add_line(&mut sites, i, 0);
        let start = i + 1; // 1-based line the invocation starts on
        let mut buf = src_lines[i].to_string();
        // Did the scan pull in further source lines (a call split over lines)?
        let mut joined = false;
        // §6.10.3p4 does not care where a call's `(` sits: a function-like
        // macro name ending the line is invoked by an argument list on the next
        // one. `expand_line` only sees a single line, so pre-join before it
        // decides the name is just text. Apple's dispatch/time.h relies on this
        // (`DISPATCH_WALLTIME_NOW` then `(macos(10.14), …)` on the next line).
        while ends_with_call_name(&buf, table) {
            let next = match src_lines.get(i + 1) {
                Some(n) => n,
                None => break,
            };
            if !next.trim_start().starts_with('(') {
                break;
            }
            i += 1;
            buf.push('\n');
            add_line(&mut sites, i, buf.len());
            buf.push_str(next);
            joined = true;
        }
        // Streaming scan: an invocation still open at the end of the line pulls
        // in the next line and rescans from the start of the call, until it
        // closes or the input runs out.
        let (expanded, segs) = loop {
            match expand_line(
                &buf,
                table,
                &mut HashSet::new(),
                ExpansionSites::Bytes(&sites, 0),
            ) {
                Ok(Scan::Text { text, segs }) => break (text, segs),
                Ok(Scan::Unclosed) => {
                    i += 1;
                    if i >= src_lines.len() {
                        return Err(format!(
                            "line {}: macro invocation is not closed before the \
                            end of the input — the call must be closed with ')'",
                            start
                        ));
                    }
                    buf.push('\n');
                    add_line(&mut sites, i, buf.len());
                    buf.push_str(src_lines[i]);
                    joined = true;
                }
                Err(e) => return Err(format!("line {}: {}", start, e)),
            }
        };
        // One entry per output line. Splitting on '\n' by hand (rather than
        // `str::lines`) keeps each line's byte range so the run list can be
        // sliced to it; a trailing '\r' is dropped exactly as `lines` would.
        let mut off = 0usize;
        while off < expanded.len() {
            let end = expanded[off..]
                .find('\n')
                .map(|p| off + p)
                .unwrap_or(expanded.len());
            let (piece, cut) = match expanded[off..end].strip_suffix('\r') {
                Some(p) => (p, end - 1),
                None => (&expanded[off..end], end),
            };
            out.push_str(piece);
            out.push('\n');
            map.push(ExpandedLine {
                src_line: start as u32,
                segs: segs_in_range(&segs, off, cut, joined),
            });
            off = end + 1;
        }
        if expanded.is_empty() {
            // An invocation that expands to nothing still consumes its source
            // line: emit the (empty) line so `map` stays aligned with `out`.
            out.push('\n');
            map.push(ExpandedLine {
                src_line: start as u32,
                segs: Vec::new(),
            });
        }
        i += 1;
    }
    // Preserve a missing trailing newline exactly as the input had it (the map
    // is popped with it, so it keeps exactly one entry per emitted line).
    if !src.ends_with('\n') && out.ends_with('\n') {
        out.pop();
        map.pop();
    }
    Ok((out, map))
}

fn quote_filename(file: &str) -> String {
    use std::fmt::Write as _;

    let mut literal = String::with_capacity(file.len() + 2);
    literal.push('"');
    let mut previous = '\0';
    for ch in file.chars() {
        match ch {
            '"' | '\\' => {
                literal.push('\\');
                literal.push(ch);
            }
            '?' if previous == '?' => literal.push_str("\\?"),
            '\n' => literal.push_str("\\n"),
            '\r' => literal.push_str("\\r"),
            '\t' => literal.push_str("\\t"),
            ch if ch.is_ascii_control() => write!(literal, "\\{:03o}", ch as u32).unwrap(),
            ch => literal.push(ch),
        }
        previous = ch;
    }
    literal.push('"');
    literal
}

/// ASCII identifier bytes only: macro names are C identifiers, so any
/// non-ASCII byte (UTF-8 continuation/lead bytes of comments or string text)
/// must be passed through verbatim — never treated as identifier material.
/// (Slicing on byte indices is safe again because scanning stops at ASCII
/// boundaries.)
fn is_ident_byte(c: u8, first: bool) -> bool {
    c.is_ascii_alphabetic() || c == b'_' || (!first && c.is_ascii_digit())
}

/// Outcome of scanning a chunk of source for macro invocations.
enum Scan {
    /// The chunk was expanded in full, with the runs `text` was made of.
    Text { text: String, segs: Vec<Seg> },
    /// A function-like invocation was still open when the chunk ended, so the
    /// scan was inconclusive: more input is needed and the chunk must be
    /// rescanned as a whole — see `expand_mapped`, the only caller that can
    /// act on this. Everything else propagates it (a call the input never
    /// closes ends as an error at the top).
    Unclosed,
}

type PresumedLocation<'a> = (u32, &'a str);

#[derive(Clone, Copy)]
enum ExpansionSites<'a> {
    Bytes(&'a [(usize, PresumedLocation<'a>)], usize),
    Fixed(Option<PresumedLocation<'a>>),
}

impl<'a> ExpansionSites<'a> {
    fn shifted(self, offset: usize) -> Self {
        match self {
            Self::Bytes(points, base) => Self::Bytes(points, base + offset),
            Self::Fixed(_) => self,
        }
    }

    fn at(self, offset: usize) -> Option<PresumedLocation<'a>> {
        match self.shifted(offset) {
            Self::Bytes(points, byte) => points
                .partition_point(|&(start, _)| start <= byte)
                .checked_sub(1)
                .map(|index| points[index].1),
            Self::Fixed(line) => line,
        }
    }
}

/// Scan one line, expanding macros. `active` is the hide set: macro names in
/// it are left unexpanded (self-recursion freeze).
fn expand_line(
    line: &str,
    table: &HashMap<String, MacroDef>,
    active: &mut HashSet<String>,
    source_lines: ExpansionSites<'_>,
) -> Result<Scan, String> {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut segs: Vec<Seg> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'"' {
            let end = skip_string(bytes, i, b'"').min(bytes.len());
            push_verbatim(&mut out, &mut segs, &line[i..end], i as u32 + 1);
            i = end;
            continue;
        }
        if c == b'\'' {
            let end = skip_string(bytes, i, b'\'').min(bytes.len());
            push_verbatim(&mut out, &mut segs, &line[i..end], i as u32 + 1);
            i = end;
            continue;
        }
        if c == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            push_verbatim(&mut out, &mut segs, &line[i..], i as u32 + 1);
            break;
        }
        if c.is_ascii_digit() {
            // A preprocessing number (§6.4.8) starts with a digit: consume the
            // whole token so the identifier scan below can never split `0x7`
            // into `0` + `x7` (which would expand a macro named `x7`).
            let start = i;
            i += 1;
            while i < bytes.len() {
                let b = bytes[i];
                if b.is_ascii_alphanumeric() || b == b'_' || b == b'.' {
                    i += 1;
                } else if (b == b'+' || b == b'-')
                    && i > start
                    && matches!(bytes[i - 1], b'e' | b'E' | b'p' | b'P')
                {
                    i += 1;
                } else {
                    break;
                }
            }
            push_verbatim(&mut out, &mut segs, &line[start..i], start as u32 + 1);
            continue;
        }
        if is_ident_byte(c, true) {
            let start = i;
            while i < bytes.len() && is_ident_byte(bytes[i], false) {
                i += 1;
            }
            let name = &line[start..i];
            // A has-operator defined as a real macro (`#define
            // __has_attribute(x) 0` in old headers) keeps its definition; the
            // builtin answer only applies when no macro shadows it.
            if !table.contains_key(name) && has_operator_answer(name, "").is_some() {
                let mut j = i;
                while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'(' {
                    let (args, has_close, end) = collect_args(line, j)?;
                    if !has_close {
                        return Ok(Scan::Unclosed);
                    }
                    let argument = args.first().map(|&(text, _)| text).unwrap_or("");
                    if let Some(answer) = has_operator_answer(name, argument) {
                        i = end;
                        push_invocation(&mut out, &mut segs, answer, start as u32 + 1);
                        continue;
                    }
                }
            }
            match table.get(name) {
                None => {
                    // Clang clang/lib/Lex/PPMacroExpansion.cpp, ExpandBuiltinMacro: use the presumed expansion site.
                    let replacement = match name {
                        "__LINE__" => source_lines.at(start).map(|(number, _)| number.to_string()),
                        "__FILE__" => source_lines.at(start).map(|(_, file)| quote_filename(file)),
                        _ => None,
                    };
                    if let Some(text) = replacement {
                        push_invocation(&mut out, &mut segs, &text, start as u32 + 1);
                    } else {
                        push_verbatim(&mut out, &mut segs, name, start as u32 + 1);
                    }
                }
                // frozen: a name in the hide set stays verbatim source text
                Some(_) if active.contains(name) => {
                    push_verbatim(&mut out, &mut segs, name, start as u32 + 1)
                }
                Some(def) => {
                    match def.params {
                        None => {
                            // Object-like: expand body, then rescan it (the body
                            // may itself reference other macros).
                            active.insert(name.to_string());
                            let site = ExpansionSites::Fixed(source_lines.at(start));
                            let body = expand_line(&def.body, table, active, site)?;
                            active.remove(name);
                            match body {
                                // The body is expansion output: its bytes name
                                // the invocation, not the definition.
                                Scan::Text { text, .. } => {
                                    let (text, next) = match rescan_tail_call(
                                        text,
                                        line,
                                        i,
                                        table,
                                        active,
                                        source_lines,
                                    )? {
                                        TailScan::Keep(t, n) | TailScan::Expanded(t, n) => (t, n),
                                        TailScan::Unclosed => return Ok(Scan::Unclosed),
                                    };
                                    i = next;
                                    push_invocation(&mut out, &mut segs, &text, start as u32 + 1)
                                }
                                Scan::Unclosed => return Ok(Scan::Unclosed),
                            }
                        }
                        Some(_) => {
                            // Function-like: only a call (name followed by '('
                            // after optional whitespace) expands; a bare name
                            // (e.g. a function pointer reference) stays.
                            // §6.10.3p4: any whitespace, a newline included,
                            // may separate the name from its argument list —
                            // expand_mapped pre-joins the lines so the `(` and
                            // its arguments are part of this chunk.
                            let mut j = i;
                            while j < bytes.len()
                                && matches!(bytes[j], b' ' | b'\t' | b'\n' | b'\r')
                            {
                                j += 1;
                            }
                            if j >= bytes.len() || bytes[j] != b'(' {
                                push_verbatim(&mut out, &mut segs, name, start as u32 + 1);
                                continue;
                            }
                            let (args, has_close, end) = collect_args(line, j)?;
                            if !has_close {
                                // The chunk ended inside the argument list. The
                                // caller (expand_mapped) appends the next source
                                // line and rescans, so a call may span lines;
                                // if the input ends first, that becomes a clear
                                // "not closed before the end of the input".
                                return Ok(Scan::Unclosed);
                            }
                            i = end;
                            // §6.10.3.1: arguments are expanded before
                            // substitution — and before `name` joins the hide
                            // set, so `F(F(1))` expands its inner call; only the
                            // rescan of the substituted body freezes `name`.
                            let mut expanded_args: Vec<String> = Vec::with_capacity(args.len());
                            for &(argument, offset) in &args {
                                let site = source_lines.shifted(offset);
                                match expand_line(argument, table, active, site)? {
                                    // Argument runs are re-scanned inside the
                                    // body, so the caller records one run for
                                    // the whole substitution.
                                    Scan::Text { text, .. } => expanded_args.push(text),
                                    Scan::Unclosed => return Ok(Scan::Unclosed),
                                }
                            }
                            active.insert(name.to_string());
                            let site = ExpansionSites::Fixed(source_lines.at(end - 1));
                            let raw_args: Vec<_> = args.iter().map(|&(text, _)| text).collect();
                            let body = expand_function_like(
                                def,
                                &raw_args,
                                &expanded_args,
                                table,
                                active,
                                site,
                            )?;
                            active.remove(name);
                            match body {
                                // Body plus substituted arguments are all
                                // expansion output: they name the invocation.
                                Scan::Text { text, .. } => {
                                    let (text, next) = match rescan_tail_call(
                                        text,
                                        line,
                                        i,
                                        table,
                                        active,
                                        source_lines,
                                    )? {
                                        TailScan::Keep(t, n) | TailScan::Expanded(t, n) => (t, n),
                                        TailScan::Unclosed => return Ok(Scan::Unclosed),
                                    };
                                    i = next;
                                    push_invocation(&mut out, &mut segs, &text, start as u32 + 1)
                                }
                                Scan::Unclosed => return Ok(Scan::Unclosed),
                            }
                        }
                    }
                }
            }
            continue;
        }
        push_byte_verbatim(&mut out, &mut segs, c, i as u32 + 1);
        i += 1;
    }
    Ok(Scan::Text { text: out, segs })
}

/// Collect the comma-separated arguments of a macro call starting at `open`
/// (the '('). Returns (args, closed_on_line, index past the closing ')').
/// Respects nesting, string/char literals. Empty parens yield zero args —
/// `expand_function_like` maps that to a single empty argument when the
/// definition takes exactly one parameter (§6.10.3p4: `S()` is `S("")`).
fn collect_args(text: &str, open: usize) -> Result<(Vec<(&str, usize)>, bool, usize), String> {
    let bytes = text.as_bytes();
    let mut args = Vec::new();
    let mut start = open + 1;
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        let c = bytes[i];
        match c {
            b'"' | b'\'' => {
                i = skip_string(bytes, i, c).min(bytes.len());
                continue;
            }
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    let argument = text[start..i].trim_start();
                    if !argument.is_empty() || !args.is_empty() {
                        args.push((argument.trim_end(), i - argument.len()));
                    }
                    return Ok((args, true, i + 1));
                }
            }
            b',' if depth == 1 => {
                let argument = text[start..i].trim_start();
                let offset = i - argument.len();
                args.push((argument.trim_end(), offset));
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    Ok((args, false, bytes.len()))
}

/// Does `text` end with a function-like macro name (ignoring trailing
/// whitespace)? Used to pull the next source line into the chunk before
/// scanning: the call's `(` may sit on that following line.
fn ends_with_call_name(text: &str, table: &HashMap<String, MacroDef>) -> bool {
    let end = text.trim_end().len();
    let bytes = text.as_bytes();
    let mut start = end;
    while start > 0 && is_ident_byte(bytes[start - 1], false) {
        start -= 1;
    }
    if start == end {
        return false;
    }
    matches!(table.get(&text[start..end]), Some(def) if def.params.is_some())
}

/// Outcome of rescanning the tail of an expansion together with the tokens
/// that FOLLOW the invocation (§6.10.3.1: the replacement list is rescanned
/// *along with* the rest of the source).
enum TailScan {
    /// Nothing to do; the text stays as expanded and scanning continues at the
    /// returned source index.
    Keep(String, usize),
    /// The trailing name was invoked with the following tokens.
    Expanded(String, usize),
    /// The argument list a trailing name opened does not close on this chunk.
    Unclosed,
}

/// `##` can leave a function-like macro name at the END of an expansion —
/// `XPC_CONCAT(_XPC_CHOOSE_, 0)(attrs)` pastes to `_XPC_CHOOSE_0` — while the
/// argument list sits in the tokens that follow (source tokens, or tokens
/// later in the same expansion). The line-oriented loop never pairs them up,
/// so the tail is re-invoked here and the scan resumes after its arguments.
fn rescan_tail_call(
    mut text: String,
    line: &str,
    mut from: usize,
    table: &HashMap<String, MacroDef>,
    active: &mut HashSet<String>,
    source_lines: ExpansionSites<'_>,
) -> Result<TailScan, String> {
    let bytes = line.as_bytes();
    let mut expanded = false;
    loop {
        // Find the trailing identifier, ignoring trailing whitespace.
        let end = text.trim_end().len();
        let tbytes = text.as_bytes();
        let mut start = end;
        while start > 0 && is_ident_byte(tbytes[start - 1], false) {
            start -= 1;
        }
        if start == end {
            return Ok(if expanded {
                TailScan::Expanded(text, from)
            } else {
                TailScan::Keep(text, from)
            });
        }
        let tail = &text[start..end];
        let def = match table.get(tail) {
            Some(def) if def.params.is_some() && !active.contains(tail) => def,
            // Object-like names are rescanned by the caller's own loop; only a
            // call can consume the tokens that follow.
            _ => {
                return Ok(if expanded {
                    TailScan::Expanded(text, from)
                } else {
                    TailScan::Keep(text, from)
                })
            }
        };
        let mut j = from;
        while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t' || bytes[j] == b'\r') {
            j += 1;
        }
        if j >= bytes.len() || bytes[j] != b'(' {
            return Ok(if expanded {
                TailScan::Expanded(text, from)
            } else {
                TailScan::Keep(text, from)
            });
        }
        let def = def.clone();
        let (args, has_close, end_of_call) = collect_args(line, j)?;
        if !has_close {
            return Ok(TailScan::Unclosed);
        }
        let mut expanded_args: Vec<String> = Vec::with_capacity(args.len());
        for &(argument, offset) in &args {
            let site = source_lines.shifted(offset);
            match expand_line(argument, table, active, site)? {
                Scan::Text { text, .. } => expanded_args.push(text),
                Scan::Unclosed => return Ok(TailScan::Unclosed),
            }
        }
        active.insert(tail.to_string());
        let site = ExpansionSites::Fixed(source_lines.at(end_of_call - 1));
        let raw_args: Vec<_> = args.iter().map(|&(text, _)| text).collect();
        let body = expand_function_like(&def, &raw_args, &expanded_args, table, active, site)?;
        active.remove(tail);
        let call_text = match body {
            Scan::Text { text, .. } => text,
            Scan::Unclosed => return Ok(TailScan::Unclosed),
        };
        let mut combined = text[..start].to_string();
        combined.push_str(&call_text);
        text = combined;
        from = end_of_call;
        expanded = true;
    }
}

/// Substitute arguments into a function-like macro body (§6.10.3.1).
/// `args` is the raw argument text — what `#` and `##` operate on
/// (§6.10.3.2/.3) — and `expanded_args` its fully macro-expanded form, done by
/// the caller before `def.name` joined the hide set.
fn expand_function_like(
    def: &MacroDef,
    args: &[&str],
    expanded_args: &[String],
    table: &HashMap<String, MacroDef>,
    active: &mut HashSet<String>,
    source_lines: ExpansionSites<'_>,
) -> Result<Scan, String> {
    let params = def.params.as_deref().unwrap_or(&[]);
    let n_named = params.len();
    // §6.10.3p4: `M()` supplies one *empty* argument to a one-parameter macro
    // (`#define S(x) #x` / `S()` yields `""`), while for a zero-parameter macro
    // it is simply no arguments at all. `collect_args` reports zero args for the
    // empty parens, so widen it to the single empty argument the definition
    // needs — both spellings stay valid.
    let empty_call = args.is_empty() && n_named == 1;
    let normalized = if empty_call {
        Some((vec![""], vec![String::new()]))
    } else {
        None
    };
    let (args, expanded_args): (&[&str], &[String]) = match &normalized {
        Some((raw, exp)) => (raw.as_slice(), exp.as_slice()),
        None => (args, expanded_args),
    };
    if def.variadic {
        if args.len() < n_named {
            return Err(format!(
                "macro '{}' expects at least {} argument(s), got {}",
                def.name,
                n_named,
                args.len()
            ));
        }
    } else if args.len() != n_named {
        return Err(format!(
            "macro '{}' expects {} argument(s), got {}",
            def.name,
            n_named,
            args.len()
        ));
    }

    let va_raw: Vec<&str> = if def.variadic {
        args[n_named..].to_vec()
    } else {
        Vec::new()
    };
    let va_expanded: Vec<String> = if def.variadic {
        expanded_args[n_named..].to_vec()
    } else {
        Vec::new()
    };

    let raw_of = |idx: usize| -> String {
        if idx < n_named {
            args[idx].to_string()
        } else {
            va_raw.join(", ")
        } // __VA_ARGS__: raw trailing args
    };
    let exp_of = |idx: usize| -> String {
        if idx < n_named {
            expanded_args[idx].clone()
        } else {
            va_expanded.join(", ")
        }
    };
    let lookup = |pname: &str| -> Option<usize> {
        if pname == "__VA_ARGS__" && def.variadic {
            return Some(n_named);
        }
        params.iter().position(|p| p == pname)
    };

    let va_nonempty = va_expanded.len() > 1
        || va_expanded
            .first()
            .is_some_and(|arg| !strip_comments(arg).trim().is_empty());
    let out = substitute_macro_body(
        &def.body,
        def.variadic,
        va_nonempty,
        &lookup,
        &raw_of,
        &exp_of,
    )?;
    expand_line(&out.text, table, active, source_lines)
}

fn va_opt_body(body: &str, after_name: usize) -> Result<(&str, usize), String> {
    let bytes = body.as_bytes();
    let open = body.len() - body[after_name..].trim_start().len();
    if bytes.get(open) != Some(&b'(') {
        return Err("expected '(' after __VA_OPT__".into());
    }
    let mut i = open + 1;
    let mut depth = 1;
    while i < bytes.len() {
        match bytes[i] {
            quote @ (b'"' | b'\'') => {
                i = skip_string(bytes, i, quote);
                continue;
            }
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    let content = body[open + 1..i].trim();
                    if content.starts_with("##") || content.ends_with("##") {
                        return Err("'##' cannot appear at either end of __VA_OPT__".into());
                    }
                    return Ok((content, i + 1));
                }
            }
            byte if is_ident_byte(byte, false) => {
                let start = i;
                while i < bytes.len() && is_ident_byte(bytes[i], false) {
                    i += 1;
                }
                if &body[start..i] == "__VA_OPT__" {
                    return Err("__VA_OPT__ cannot be nested in __VA_OPT__".into());
                }
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    Err("unterminated __VA_OPT__".into())
}

#[derive(Default)]
struct MacroReplacement {
    text: String,
    leading_placemarker: bool,
    trailing_placemarker: bool,
}

fn substitute_macro_body(
    body: &str,
    variadic: bool,
    va_nonempty: bool,
    lookup: &impl Fn(&str) -> Option<usize>,
    raw_of: &impl Fn(usize) -> String,
    exp_of: &impl Fn(usize) -> String,
) -> Result<MacroReplacement, String> {
    let bytes = body.as_bytes();
    let mut out = String::new();
    let mut leading_placemarker = false;
    let mut trailing_placemarker_at = None;
    let mut i = 0;
    // pending_paste: text waiting to be pasted (## right operand merges without space).
    let mut prev_ends_paste = false;
    // §6.10.3.3: `##` may only merge when BOTH operands produced text — an empty
    // argument is a placemarker, so `a ## b` with `a` empty stays two tokens
    // instead of gluing `b` onto whatever precedes it.
    let mut paste_glue = true;
    // GNU `,##__VA_ARGS__`: the literal comma is dropped when the varargs are empty.
    let mut paste_comma = false;
    // Set when the token just substituted is the left operand of an upcoming ##.
    let mut paste_left_empty = false;
    let mut optional_trailing_placemarker = false;
    while i < bytes.len() {
        let c = bytes[i];
        // A pending paste consumes the surrounding whitespace: `a ## b`
        // concatenates with no space between the operands (§6.10.3.3).
        if prev_ends_paste && (c == b' ' || c == b'\t') {
            i += 1;
            continue;
        }
        if c == b'"' || c == b'\'' {
            let end = skip_string(bytes, i, c);
            push_token(&mut out, &body[i..end.min(bytes.len())], prev_ends_paste);
            prev_ends_paste = false;
            i = end.min(bytes.len());
            continue;
        }
        if c == b'#' && i + 1 < bytes.len() && bytes[i + 1] == b'#' {
            // ## paste: drop the space between out's tail and the next token.
            // (Spaces were emitted verbatim before we saw the ##; reclaim the
            // trailing run so `a ## b` truly concatenates, §6.10.3.3.)
            while out.ends_with(' ') {
                out.pop();
            }
            // An empty left operand is a placemarker, so the right one must not
            // be glued (§6.10.3.3). A literal comma on the left is remembered so
            // GNU's `,##__VA_ARGS__` can drop it when the varargs are empty.
            paste_glue = !paste_left_empty;
            paste_left_empty = false;
            paste_comma = paste_glue && out.ends_with(',');
            if optional_trailing_placemarker && !out.is_empty() {
                out.push(' ');
            }
            optional_trailing_placemarker = false;
            prev_ends_paste = true;
            i += 2;
            continue;
        }
        if c == b'#' {
            // #param stringify (raw argument, §6.10.3.2).
            let mut j = i + 1;
            while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
                j += 1;
            }
            let s = j;
            while j < bytes.len() && is_ident_byte(bytes[j], j == s) {
                j += 1;
            }
            let pname = &body[s..j];
            if pname == "__VA_OPT__" && variadic {
                let (content, end) = va_opt_body(body, j)?;
                let text = if va_nonempty {
                    substitute_macro_body(content, false, false, lookup, raw_of, exp_of)?
                } else {
                    MacroReplacement::default()
                };
                push_token(
                    &mut out,
                    &stringify(&text.text),
                    prev_ends_paste && paste_glue,
                );
                prev_ends_paste = false;
                paste_glue = true;
                paste_comma = false;
                paste_left_empty = false;
                i = end;
                continue;
            }
            match lookup(pname) {
                Some(idx) => {
                    push_token(
                        &mut out,
                        &stringify(&raw_of(idx)),
                        prev_ends_paste && paste_glue,
                    );
                    prev_ends_paste = false;
                    paste_glue = true;
                    paste_comma = false;
                    i = j;
                    continue;
                }
                None => {
                    out.push('#');
                    i += 1;
                    continue;
                }
            }
        }
        if c.is_ascii_digit() {
            // pp-number (§6.4.8): keep `0x7` as ONE token. Without this the
            // identifier scan below reads `x7` as a name, and `push_token`
            // separates it from the leading `0` with a space — the expansion
            // then emits `0 x7`, which is not a number (Apple's
            // `MPO_MAKE_PORT_TYPE` in `mach/port.h` hit exactly this).
            let start = i;
            i += 1;
            while i < bytes.len() {
                let b = bytes[i];
                if b.is_ascii_alphanumeric() || b == b'_' || b == b'.' {
                    i += 1;
                } else if (b == b'+' || b == b'-')
                    && i > start
                    && matches!(bytes[i - 1], b'e' | b'E' | b'p' | b'P')
                {
                    i += 1;
                } else {
                    break;
                }
            }
            out.push_str(&body[start..i]);
            prev_ends_paste = false;
            paste_glue = true;
            paste_comma = false;
            continue;
        }
        if is_ident_byte(c, true) {
            let start = i;
            while i < bytes.len() && is_ident_byte(bytes[i], false) {
                i += 1;
            }
            let word = &body[start..i];
            let optional = if word == "__VA_OPT__" && variadic {
                // Clang TokenLexer.cpp, ExpandFunctionArguments: an omitted group acts as a placemarker.
                let (content, end) = va_opt_body(body, i)?;
                i = end;
                Some(if va_nonempty {
                    substitute_macro_body(content, false, false, lookup, raw_of, exp_of)?
                } else {
                    MacroReplacement::default()
                })
            } else {
                None
            };
            // Left operand of ##: peek past whitespace for a following ##.
            let mut k = i;
            while k < bytes.len() && (bytes[k] == b' ' || bytes[k] == b'\t') {
                k += 1;
            }
            let is_left_paste = k + 1 < bytes.len() && bytes[k] == b'#' && bytes[k + 1] == b'#';
            match (optional, lookup(word)) {
                (Some(replacement), _) => {
                    let text = replacement.text.trim();
                    paste_left_empty = is_left_paste
                        && if text.is_empty() {
                            !(prev_ends_paste && paste_glue)
                        } else {
                            replacement.trailing_placemarker
                        };
                    optional_trailing_placemarker = paste_left_empty;
                    if !text.is_empty() {
                        if !prev_ends_paste || !paste_glue || replacement.leading_placemarker {
                            out.push(' ');
                        }
                        out.push_str(&text);
                        if !is_left_paste {
                            out.push(' ');
                        }
                    } else if !is_left_paste {
                        out.push(' ');
                    }
                }
                (None, Some(idx)) => {
                    // Operands of ## use the RAW argument (§6.10.3.3):
                    // not expanded before pasting.
                    let text = if prev_ends_paste || is_left_paste {
                        raw_of(idx)
                    } else {
                        exp_of(idx)
                    };
                    let pasted_to_left = prev_ends_paste && paste_glue;
                    if text.is_empty() && !pasted_to_left {
                        let end = out.trim_end().len();
                        leading_placemarker |= end == 0 && !is_left_paste;
                        trailing_placemarker_at = Some(end);
                    }
                    paste_left_empty = is_left_paste && text.is_empty() && !pasted_to_left;
                    push_token(&mut out, &text, pasted_to_left);
                    // `,##__VA_ARGS__` with no varargs: drop the comma entirely.
                    if paste_comma && text.is_empty() {
                        while out.ends_with(' ') {
                            out.pop();
                        }
                        if out.ends_with(',') {
                            out.pop();
                        }
                    }
                }
                (None, None) => {
                    paste_left_empty = false;
                    push_token(&mut out, word, prev_ends_paste && paste_glue);
                }
            }
            prev_ends_paste = false;
            paste_glue = true;
            paste_comma = false;
            continue;
        }
        out.push(c as char);
        i += 1;
    }
    Ok(MacroReplacement {
        trailing_placemarker: trailing_placemarker_at == Some(out.trim_end().len()),
        text: out,
        leading_placemarker,
    })
}

/// Append `tok`, separating from the previous token with a single space unless
/// a `##` paste is pending (paste concatenates directly) or no separator is
/// needed (start of output / punctuation that can't merge).
fn push_token(out: &mut String, tok: &str, paste: bool) {
    if tok.is_empty() {
        return;
    }
    let needs_space = !out.is_empty() && !paste && !can_glue(out, tok);
    if needs_space {
        out.push(' ');
    }
    out.push_str(tok);
}

/// True when appending `next` directly to `out` would not merge two distinct
/// preprocessor tokens into one (identifier chars, or `#`/`##` prefix).
fn can_glue(out: &str, next: &str) -> bool {
    let last = out.chars().last().unwrap_or(' ');
    let first = next.chars().next().unwrap_or(' ');
    let ident_last = last.is_alphanumeric() || last == '_';
    let ident_first = first.is_alphanumeric() || first == '_';
    !(ident_last && ident_first)
}

/// `#` stringification: escape `\` and `"` inside the raw argument text and
/// wrap in quotes; surrounding whitespace collapses to single spaces
/// (§6.10.3.2: each sequence of white space becomes one space).
fn stringify(raw: &str) -> String {
    let mut s = String::with_capacity(raw.len() + 2);
    s.push('"');
    let mut prev_space = true; // trims leading spaces
    for ch in raw.chars() {
        if ch == ' ' || ch == '\t' {
            if !prev_space {
                s.push(' ');
                prev_space = true;
            }
            continue;
        }
        prev_space = false;
        if ch == '\\' || ch == '"' {
            s.push('\\');
        }
        s.push(ch);
    }
    while s.ends_with(' ') {
        s.pop();
    }
    s.push('"');
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(src: &str) -> MacroDef {
        // parse_define receives the text AFTER "#define" (preprocessor strips
        // the directive keyword before calling), so mirror that here.
        let rest = src.strip_prefix("#define").unwrap_or(src);
        parse_define(rest).unwrap()
    }

    fn tbl(defs: &[&str]) -> HashMap<String, MacroDef> {
        defs.iter()
            .map(|d| {
                let m = def(d);
                (m.name.clone(), m)
            })
            .collect()
    }

    #[test]
    fn deprecated_message_capability_does_not_enable_objc_features() {
        let t = tbl(&[]);
        assert_eq!(
            expand("__has_extension(attribute_deprecated_with_message)", &t).unwrap(),
            "1"
        );
        for feature in ["objc_arc", "objc_fixed_enum", "unknown_feature"] {
            assert_eq!(has_operator_answer("__has_extension", feature), Some("0"));
        }
        let t = tbl(&["#define __has_extension(x) 7"]);
        assert_eq!(expand("__has_extension(anything)", &t).unwrap(), "7");
    }

    #[test]
    fn expansion_keeps_hex_literals_whole() {
        // `0x7` is one pp-number. The identifier scan must not read `x7` as a
        // name (a macro named `x7` would then expand inside the literal), and
        // push_token must not separate it from the leading `0` — `0 x7` is not
        // a number. Apple's `MPO_MAKE_PORT_TYPE` in mach/port.h is this shape.
        let t = tbl(&["#define M(a) ((a & 0x7) << 14)"]);
        assert_eq!(
            expand("int x = M(0);", &t).unwrap(),
            "int x = ((0 & 0x7) << 14);"
        );
    }

    #[test]
    fn named_variadic_parameter_is_parsed_as_variadic() {
        // clang's ptrauth.h spells a C++ pack as a named trailing parameter:
        // `#define M(key, addr, extra...)`. It must not be rejected as an
        // invalid definition (the body is empty in C builds).
        let m = def("#define M(key, addr, extra...)");
        assert_eq!(m.params, Some(vec!["key".into(), "addr".into()]));
        assert!(m.variadic);
    }

    #[test]
    fn object_like_message_send() {
        let t = tbl(&["#define SEND(v) [v tag]"]);
        assert_eq!(expand("int x = SEND(p);", &t).unwrap(), "int x = [p tag];");
    }

    #[test]
    fn object_like_plain_passthrough_not_expanded_here() {
        // A body without tuzo syntax is still fine to expand — but preprocessor
        // only routes tuzo-syntax bodies here.
        let t = tbl(&["#define TWICE(x) ((x) + (x))"]);
        assert_eq!(
            expand("int y = TWICE(3);", &t).unwrap(),
            "int y = ((3) + (3));"
        );
    }

    #[test]
    fn argument_expanded_before_substitution() {
        let t = tbl(&["#define TWICE(x) ((x) + (x))", "#define SEND(v) [v tag]"]);
        assert_eq!(
            expand("int z = TWICE(SEND(q));", &t).unwrap(),
            "int z = (([q tag]) + ([q tag]));"
        );
    }

    #[test]
    fn self_recursion_frozen() {
        let t = tbl(&["#define FOO FOO + 1"]);
        assert_eq!(expand("int a = FOO;", &t).unwrap(), "int a = FOO + 1;");
    }

    #[test]
    fn mutual_recursion_terminates() {
        let t = tbl(&["#define A B", "#define B A"]);
        let r = expand("int a = A;", &t).unwrap();
        // A -> B -> A(frozen): one cycle then stop.
        assert_eq!(r, "int a = A;");
    }

    #[test]
    fn string_literal_not_scanned() {
        let t = tbl(&["#define SEND(v) [v tag]"]);
        assert_eq!(
            expand("kputs(\"SEND(p)\");", &t).unwrap(),
            "kputs(\"SEND(p)\");"
        );
    }

    #[test]
    fn stringify_uses_raw_arg() {
        let t = tbl(&["#define STR(x) #x"]);
        assert_eq!(
            expand("const char *s = STR(SEND(p));", &t).unwrap(),
            "const char *s = \"SEND(p)\";"
        );
    }

    #[test]
    fn paste_builds_identifier() {
        let t = tbl(&["#define MK(a, b) a ## _ ## b"]);
        assert_eq!(
            expand("int mk = MK(foo, bar);", &t).unwrap(),
            "int mk = foo_bar;"
        );
    }

    #[test]
    fn paste_operand_not_expanded() {
        // Operands of ## are pasted RAW (§6.10.3.3): VAL must not become 42
        // before pasting, or the result would be `42_x` instead of `VAL_x`.
        // (The substituted body is then rescanned per §6.10.3.1 — but VAL_x
        // is not itself a macro, so it survives.)
        let t = tbl(&["#define VAL 42", "#define MK(a, b) a ## b"]);
        assert_eq!(
            expand("int mk = MK(VAL, _x);", &t).unwrap(),
            "int mk = VAL_x;"
        );
    }

    #[test]
    fn pasted_macro_name_takes_following_arguments() {
        // `##` can leave a function-like macro name at the END of an expansion
        // while its argument list follows in the source — the shape Apple's
        // XPC_ATTRIBUTE relies on (`XPC_CONCAT(_XPC_CHOOSE_, 0)(...)`). The
        // replacement list is rescanned *along with* the rest of the source
        // (§6.10.3.1), so the tail must be invoked with those tokens.
        let t = tbl(&[
            "#define CAT(a, b) a ## b",
            "#define CHOOSE_0(...)",
            "#define CHOOSE_1(...) __VA_ARGS__",
        ]);
        let out = expand("CAT(CHOOSE_, 0)(ignored) int x;", &t).unwrap();
        let compact: String = out.chars().filter(|c| !c.is_whitespace()).collect();
        assert_eq!(compact, "intx;");

        // An object-like expansion can paste the name too, in which case the
        // argument list is the next source token.
        let t = tbl(&[
            "#define CAT(a, b) a ## b",
            "#define CHOOSE_0(...)",
            "#define CHOOSE_1(...) __VA_ARGS__",
            "#define WHICH CAT(CHOOSE_, 1)",
        ]);
        let out = expand("WHICH(kept) int y;", &t).unwrap();
        let compact: String = out.chars().filter(|c| !c.is_whitespace()).collect();
        assert_eq!(compact, "keptinty;");
    }

    #[test]
    fn call_arguments_may_start_on_the_next_line() {
        // §6.10.3p4: whitespace — newlines included — may separate a
        // function-like macro name from its argument list. Apple's
        // dispatch/time.h writes an enumerator this way.
        let t = tbl(&["#define AVAIL(...)"]);
        let src = "enum {\n\tNOW AVAIL\n\t\t(macos(10.14)) = ~1ull,\n};\n";
        let out = expand(src, &t).unwrap();
        let compact: String = out.chars().filter(|c| !c.is_whitespace()).collect();
        assert_eq!(compact, "enum{NOW=~1ull,};");

        // The attribute form keeps its argument list intact.
        let t = tbl(&["#define AVAIL_CLANG(...) __attribute__((availability(__VA_ARGS__)))"]);
        let out = expand("int f(void) AVAIL_CLANG\n\t(macos(10.14));\n", &t).unwrap();
        let compact: String = out.chars().filter(|c| !c.is_whitespace()).collect();
        assert_eq!(
            compact,
            "intf(void)__attribute__((availability(macos(10.14))));"
        );
    }

    #[test]
    fn nested_same_macro_call_in_argument_expands() {
        // §6.10.3.1: arguments are expanded before the invoked macro joins the
        // hide set, so the inner call expands too — only the rescan of the
        // substituted body freezes the name, which is what keeps the
        // self-recursive `G(x) G(x)` finite.
        let t = tbl(&["#define F(x) ((x) + 1)"]);
        let out = expand("int n = F(F(1));", &t).unwrap();
        let compact: String = out.chars().filter(|c| !c.is_whitespace()).collect();
        // `((x) + 1)` around `((1) + 1)` — the argument keeps its own parens.
        assert_eq!(compact, "intn=((((1)+1))+1);");

        let rec = tbl(&["#define G(x) G(x)"]);
        assert_eq!(expand("G(1);", &rec).unwrap(), "G(1);");
    }

    #[test]
    fn stringify_and_paste_edges_match_iso() {
        // Reference semantics taken from `clang -E -P` on the same macro set
        // (`Log a ## b` instead of `[Log a ## b]`):
        //   MK(, tag)    -> Log tag     (empty operand = placemarker)
        //   MK(tag, )    -> Log tag
        //   MK(, )       -> Log
        //   MK3(x,y,z)   -> Log xyz
        //   STR(a   b)   -> "a b"       (whitespace collapsed)
        //   STR()        -> ""
        //   VA(1, 2)     -> "1, 2"
        let t = tbl(&[
            "#define MK(a, b) [Log a ## b]",
            "#define MK3(a, b, c) [Log a ## b ## c]",
            "#define STR(x) [Log log:#x]",
            "#define VA(...) [Log log:#__VA_ARGS__]",
        ]);
        // §6.10.3.3: an empty operand is a placemarker, so the paste cannot
        // glue the other operand onto the preceding token.
        assert_eq!(expand("r MK(, tag);", &t).unwrap(), "r [Log tag];");
        assert_eq!(expand("r MK(tag, );", &t).unwrap(), "r [Log tag];");
        assert_eq!(expand("r MK(, );", &t).unwrap(), "r [Log];");
        assert_eq!(expand("r MK3(x, y, z);", &t).unwrap(), "r [Log xyz];");
        assert_eq!(expand("r MK(tag, _x);", &t).unwrap(), "r [Log tag_x];");
        // §6.10.3.2: stringify the RAW argument, whitespace collapsed.
        assert_eq!(expand("r STR(a   b);", &t).unwrap(), "r [Log log:\"a b\"];");
        assert_eq!(expand("r STR();", &t).unwrap(), "r [Log log:\"\"];");
        assert_eq!(
            expand("r STR(\"q\\z\");", &t).unwrap(),
            "r [Log log:\"\\\"q\\\\z\\\"\"];"
        );
        assert_eq!(expand("r VA(1, 2);", &t).unwrap(), "r [Log log:\"1, 2\"];");
    }

    #[test]
    fn two_stage_stringify_sees_the_expanded_spelling() {
        // The usual XSTR/WRAP idiom: the inner call is expanded first and `#`
        // then stringifies the *spelling* of the result — so a placemarker
        // (`MK(, tag)`) shows up as the two separate tokens `Log tag`.
        let t = tbl(&[
            "#define STR(x) #x",
            "#define XSTR(x) STR(x)",
            "#define MK(pre, tag) Log pre ## tag",
        ]);
        assert_eq!(
            expand("r XSTR(MK(Log, tag));", &t).unwrap(),
            "r \"Log Logtag\";"
        );
        assert_eq!(expand("r XSTR(MK(, tag));", &t).unwrap(), "r \"Log tag\";");
    }

    #[test]
    fn gnu_comma_swallow_for_empty_varargs() {
        // GNU `,##__VA_ARGS__` (the shape every logging macro in the wild uses):
        // the comma must vanish when the varargs are empty, and survive when
        // they are present. Without this, `LOGF("a")` would expand to a call
        // with a trailing comma and fail to compile.
        let t = tbl(&["#define LOGF(fmt, ...) [Log log:fmt, ##__VA_ARGS__]"]);
        assert_eq!(expand("r LOGF(\"a\");", &t).unwrap(), "r [Log log:\"a\"];");
        let two = expand("r LOGF(\"a\", 1, 2);", &t).unwrap();
        let compact: String = two.chars().filter(|c| !c.is_whitespace()).collect();
        assert_eq!(compact, "r[Loglog:\"a\",1,2];");
    }

    #[test]
    fn variadic_args() {
        let t = tbl(&["#define LOG(fmt, ...) [Log log:fmt, __VA_ARGS__]"]);
        assert_eq!(
            expand("LOG(@\"x\", 1, 2);", &t).unwrap(),
            "[Log log:@\"x\", 1, 2];"
        );
    }

    #[test]
    fn variadic_empty() {
        let t = tbl(&["#define LOG(fmt, ...) [Log log:fmt, __VA_ARGS__]"]);
        assert_eq!(expand("LOG(@\"x\");", &t).unwrap(), "[Log log:@\"x\", ];");
    }

    #[test]
    fn bare_function_macro_name_stays() {
        let t = tbl(&["#define SEND(v) [v tag]"]);
        assert_eq!(
            expand("int (*f)(int) = SEND; // not a call", &t).unwrap(),
            "int (*f)(int) = SEND; // not a call"
        );
    }

    #[test]
    fn multiline_continuation_joined_by_caller() {
        // The preprocessor joins `\` continuations before parse_define; the
        // parser just sees the joined body.
        let t = tbl(&["#define BIG(v) [v tag] + 1"]);
        assert_eq!(
            expand("int b = BIG(w);", &t).unwrap(),
            "int b = [w tag] + 1;"
        );
    }

    #[test]
    fn arg_count_mismatch_is_error() {
        let t = tbl(&["#define SEND(v) [v tag]"]);
        let e = expand("SEND(p, q);", &t).unwrap_err();
        assert!(e.contains("expects 1 argument"), "{}", e);
    }

    #[test]
    fn body_has_tuzo_detection() {
        assert!(body_has_tuzo_syntax("[v tag]"));
        assert!(body_has_tuzo_syntax("do { [v tag]; } while (0)"));
        assert!(body_has_tuzo_syntax("@throw e"));
        assert!(body_has_tuzo_syntax("^{ return 1; }"));
        assert!(!body_has_tuzo_syntax("tab[x]"));
        assert!(!body_has_tuzo_syntax("((int *)p)[i]"));
        assert!(!body_has_tuzo_syntax("a[i] + b[j]"));
    }

    #[test]
    fn invocation_may_span_lines() {
        // §6.10.3: a function-like call is a token sequence — the newline
        // between arguments is whitespace, not a terminator. The scan pulls the
        // next source line in and expands the call as a whole.
        let t = tbl(&["#define SEND(v) [v tag]"]);
        assert_eq!(
            expand("int x = SEND(\n  p);", &t).unwrap(),
            "int x = [p tag];"
        );
        let t2 = tbl(&["#define ADD(a, b) ((a) + (b))"]);
        assert_eq!(
            expand("int s = ADD(1,\n            2);", &t2).unwrap(),
            "int s = ((1) + (2));"
        );
        let t3 = tbl(&["#define ADD3(a, b, c) ((a) + (b) + (c))"]);
        assert_eq!(
            expand("int s = ADD3(1,\n2,\n3);", &t3).unwrap(),
            "int s = ((1) + (2) + (3));"
        );
    }

    #[test]
    fn nested_call_spanning_lines() {
        let t = tbl(&["#define ID(v) v", "#define SEND(v) [v tag]"]);
        assert_eq!(
            expand("int x = ID(\n  SEND(\n    q));", &t).unwrap(),
            "int x = [q tag];"
        );
    }

    #[test]
    fn unclosed_call_reports_the_invocation_line() {
        let t = tbl(&["#define SEND(v) [v tag]"]);
        let e = expand("int a = 1;\nint x = SEND(p;\n", &t).unwrap_err();
        assert!(e.contains("line 2:"), "{}", e);
        assert!(e.contains("not closed"), "{}", e);
    }

    /// The source line each output line is attributed to.
    fn src_lines(map: &[ExpandedLine]) -> Vec<u32> {
        map.iter().map(|l| l.src_line).collect()
    }

    #[test]
    fn builtin_line_tracks_source_and_multiline_macro_sites() {
        let macros = ["AT_LINE() __LINE__", "PASS(x) x", "RAW(x) #x"]
            .into_iter()
            .map(|source| {
                let definition = parse_define(source).unwrap();
                (definition.name.clone(), definition)
            })
            .collect();
        let source = "__LINE__\nAT_LINE(\n)\nPASS(\n__LINE__\n)\nRAW(__LINE__)\n";
        let lines = [20, 22, 23, 30, 31, 32, 40].map(|number| PresumedLine {
            number,
            file: "test.c",
            splices: &[],
        });
        let (expanded, _) = expand_mapped_at_sites(source, &macros, &lines).unwrap();
        assert_eq!(expanded, "20\n23\n31\n\"__LINE__\"\n");
    }

    #[test]
    fn expand_mapped_records_column_provenance() {
        // `SHORT` (5 bytes) expands to 10, so the text after it shifts right by
        // 5 — while the bytes the expansion produced name the invocation.
        let t = tbl(&["#define SHORT 0123456789"]);
        let (text, map) = expand_mapped("x SHORT y\n", &t).unwrap();
        assert_eq!(text, "x 0123456789 y\n");
        assert_eq!(map[0].src_line, 1);
        assert_eq!(
            map[0].segs,
            vec![
                Seg {
                    len: 2,
                    kind: SegKind::Verbatim { src_col: 1 }
                },
                Seg {
                    len: 10,
                    kind: SegKind::Invocation { col: 3 }
                },
                Seg {
                    len: 2,
                    kind: SegKind::Verbatim { src_col: 8 }
                },
            ]
        );
    }

    #[test]
    fn expand_mapped_attributes_output_to_invocation_line() {
        // Three source lines collapse into one expanded line: the map has one
        // entry per output line, pointing at the line the call starts on.
        let t = tbl(&["#define PAIR(a, b) ((a) + (b))"]);
        let (text, map) = expand_mapped("int s =\n    PAIR(1,\n         2);\n", &t).unwrap();
        assert_eq!(text, "int s =\n    ((1) + (2));\n");
        assert_eq!(src_lines(&map), vec![1, 2]);
    }

    #[test]
    fn expand_mapped_keeps_untouched_lines_in_place() {
        let t = tbl(&["#define ONE 1"]);
        let (text, map) = expand_mapped("a\nONE\nb\n", &t).unwrap();
        assert_eq!(text, "a\n1\nb\n");
        assert_eq!(src_lines(&map), vec![1, 2, 3]);
    }

    #[test]
    fn expand_mapped_without_table_is_identity() {
        let empty = HashMap::new();
        let (text, map) = expand_mapped("a\n\nb\n", &empty).unwrap();
        assert_eq!(text, "a\n\nb\n");
        assert_eq!(src_lines(&map), vec![1, 2, 3]);
    }

    #[test]
    fn pragma_in_macro_body_survives_at_the_invocation_site() {
        // `_Pragma` (§6.10.9) takes effect where the macro is invoked, so the
        // expansion keeps the operator verbatim at that position; the consumer
        // that can act on a pragma (the parser skips it, the C compiler sees
        // the original header text) receives it in the right place. Apple's
        // os/availability.h builds API_*_BEGIN this way.
        let t = tbl(&["#define PUSH _Pragma(\"clang diagnostic push\")"]);
        let out = expand("PUSH int x = 1;", &t).unwrap();
        let compact: String = out.chars().filter(|c| !c.is_whitespace()).collect();
        assert_eq!(compact, "_Pragma(\"clangdiagnosticpush\")intx=1;");
    }

    #[test]
    fn pragma_in_string_literal_is_not_the_operator() {
        // The operator must be a whole token outside literals/comments; a body
        // that merely spells it inside a string expands normally.
        let t = tbl(&["#define MSG \"_Pragma(x)\"", "#define NAME MY_Pragma"]);
        assert_eq!(expand("kputs(MSG);", &t).unwrap(), "kputs(\"_Pragma(x)\");");
        assert_eq!(expand("int NAME;", &t).unwrap(), "int MY_Pragma;");
    }
}
