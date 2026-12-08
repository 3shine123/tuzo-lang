use cpp::MacroDef;
use cst::{ColOrigin, ColumnRegion};

pub(crate) fn column_region(line: usize, len: usize, directive: &str) -> ColumnRegion {
    ColumnRegion {
        out_line: line as u32,
        out_start: 1,
        out_end: len as u32 + 1,
        origin: ColOrigin::Invocation {
            col: (directive.len() - directive.trim_start().len()) as u32 + 1,
        },
    }
}
use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Path, PathBuf};

const MAX_BYTES: u64 = 1024 * 1024;
const STATUS_MACROS: [(&str, &str); 3] = [
    ("__STDC_EMBED_NOT_FOUND__", "0"),
    ("__STDC_EMBED_FOUND__", "1"),
    ("__STDC_EMBED_EMPTY__", "2"),
];

pub(crate) fn define_status_macros(macros: &mut HashMap<String, MacroDef>) {
    for (name, value) in STATUS_MACROS {
        let def = cpp::parse_define(&format!("{name} {value}")).unwrap();
        macros.insert(def.name.clone(), def);
    }
}

struct Resource<'a> {
    name: &'a str,
    quoted: bool,
    limit: u64,
    prefix: &'a str,
    suffix: &'a str,
    if_empty: &'a str,
    unsupported: Option<&'a str>,
}

fn identifier_end(text: &str) -> usize {
    text.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(text.len())
}

fn literal_end(bytes: &[u8], mut i: usize) -> usize {
    let quote = bytes[i];
    i += 1;
    while i < bytes.len() {
        let byte = bytes[i];
        i += 1;
        if byte == quote {
            break;
        }
        if byte == b'\\' && i < bytes.len() {
            i += 1;
        }
    }
    i
}

pub(crate) fn number_end(bytes: &[u8], mut i: usize) -> usize {
    i += 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' if bytes.get(i + 1).is_some_and(u8::is_ascii_alphanumeric) => i += 2,
            b'+' | b'-' if matches!(bytes[i - 1], b'e' | b'E' | b'p' | b'P') => i += 1,
            byte if byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_') => i += 1,
            _ => break,
        }
    }
    i
}

pub(crate) fn group(text: &str) -> Result<(&str, &str), String> {
    let Some(text) = text.strip_prefix('(') else {
        return Err("expected '(' in embed operand".into());
    };
    let bytes = text.as_bytes();
    let mut closers = vec![b')'];
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => {
                i = literal_end(bytes, i);
                continue;
            }
            byte if byte.is_ascii_digit() => {
                i = number_end(bytes, i);
                continue;
            }
            byte if byte.is_ascii_alphabetic() || byte == b'_' => {
                i += identifier_end(&text[i..]);
                continue;
            }
            b'(' => closers.push(b')'),
            b'[' => closers.push(b']'),
            b'{' => closers.push(b'}'),
            close @ (b')' | b']' | b'}') => {
                if closers.pop() != Some(close) {
                    return Err("mismatched delimiters in embed operand".into());
                }
                if closers.is_empty() {
                    return Ok((&text[..i], &text[i + 1..]));
                }
            }
            _ => {}
        }
        i += 1;
    }
    Err("unclosed parentheses in embed operand".into())
}

fn strip_comments(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut output = String::new();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => i = literal_end(bytes, i),
            byte if byte.is_ascii_digit() => i = number_end(bytes, i),
            byte if byte.is_ascii_alphabetic() || byte == b'_' => i += identifier_end(&text[i..]),
            b'/' if bytes[i..].starts_with(b"//") => break,
            b'/' if bytes[i..].starts_with(b"/*") => {
                output.push_str(&text[start..i]);
                output.push(' ');
                i = text[i + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |end| i + 4 + end);
                start = i;
            }
            _ => i += 1,
        }
    }
    output.push_str(&text[start..i]);
    output
}

fn split_name(text: &str) -> Option<(&str, bool, &str)> {
    let text = text.trim_start();
    let (quoted, end) = match text.as_bytes().first()? {
        b'"' => (true, '"'),
        b'<' => (false, '>'),
        _ => return None,
    };
    let (name, rest) = text[1..].split_once(end)?;
    Some((name, quoted, rest))
}

impl<'a> Resource<'a> {
    // Clang PPDirectives.cpp, LexEmbedParameters: normalize reserved spellings and parse limit as a directive expression.
    fn parse(name: &'a str, quoted: bool, params: &'a str) -> Result<Self, String> {
        if name.is_empty() {
            return Err("empty embed resource name".into());
        }
        let mut resource = Self {
            name,
            quoted,
            limit: u64::MAX,
            prefix: "",
            suffix: "",
            if_empty: "",
            unsupported: None,
        };
        let mut seen = [false; 4];
        let mut params = params.trim();
        while !params.is_empty() {
            let end = identifier_end(params);
            let (spelling, rest) = params.split_at(end);
            if !spelling.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
                return Err("expected an embed parameter name".into());
            }
            let rest = rest.trim_start();
            let (spelling, rest, namespaced) = if let Some(suffix) = rest.strip_prefix("::") {
                let suffix = suffix.trim_start();
                let end = identifier_end(suffix);
                if !suffix.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
                    return Err("expected a name after '::' in embed operand".into());
                }
                (
                    &params[..params.len() - suffix.len() + end],
                    &suffix[end..],
                    true,
                )
            } else {
                (spelling, rest, false)
            };
            let canonical = spelling
                .strip_prefix("__")
                .and_then(|name| name.strip_suffix("__"))
                .unwrap_or(spelling);
            let (tokens, rest) = if rest.trim_start().starts_with('(') {
                let (tokens, rest) = group(rest.trim_start())?;
                (Some(tokens), rest)
            } else {
                (None, rest)
            };
            params = rest.trim_start();
            let index = match (namespaced, canonical) {
                (false, "limit") => 0,
                (false, "prefix") => 1,
                (false, "suffix") => 2,
                (false, "if_empty") => 3,
                _ => {
                    resource.unsupported.get_or_insert(spelling);
                    continue;
                }
            };
            if std::mem::replace(&mut seen[index], true) {
                return Err(format!("duplicate embed parameter '{canonical}'"));
            }
            let tokens = tokens
                .ok_or_else(|| format!("expected '(' after embed parameter '{canonical}'"))?;
            match index {
                0 => resource.limit = crate::preprocessor::eval_embed_limit(tokens)?,
                1 => resource.prefix = tokens,
                2 => resource.suffix = tokens,
                _ => resource.if_empty = tokens,
            }
        }
        Ok(resource)
    }

    // Clang PPDirectives.cpp, LookupEmbedFile: only quoted operands search the including file's directory.
    fn path(&self, source: &Path, dirs: &[String]) -> Option<PathBuf> {
        let name = Path::new(self.name);
        if name.is_absolute() {
            return name.is_file().then(|| name.to_path_buf());
        }
        let local = self.quoted.then(|| source.with_file_name(name));
        local
            .into_iter()
            .chain(self.quoted.then(|| name.to_path_buf()))
            .chain(dirs.iter().map(|dir| Path::new(dir).join(name)))
            .find(|path| path.is_file())
    }
}

// Clang PPDirectives.cpp, HandleEmbedDirectiveImpl: empty resources select only if_empty.
pub(crate) fn expand(
    operand: &str,
    source: &Path,
    dirs: &[String],
    macros: &HashMap<String, MacroDef>,
) -> Result<String, String> {
    let operand = operand.trim_start();
    let expanded;
    let (name, quoted, params) = if let Some((name, quoted, params)) = split_name(operand) {
        expanded = cpp::expand(&strip_comments(params), macros)?;
        (name, quoted, expanded.as_str())
    } else {
        expanded = cpp::expand(&strip_comments(operand), macros)?;
        split_name(&expanded).ok_or("expected an embed resource name")?
    };
    let resource = Resource::parse(name, quoted, params)?;
    if let Some(parameter) = resource.unsupported {
        return Err(format!("unsupported embed parameter '{parameter}'"));
    }
    let path = resource
        .path(source, dirs)
        .ok_or_else(|| format!("embed resource '{name}' not found"))?;
    let file = File::open(&path)
        .map_err(|error| format!("cannot open embed resource '{name}': {error}"))?;
    let metadata = file
        .metadata()
        .map_err(|error| format!("cannot stat embed resource '{name}': {error}"))?;
    if !metadata.is_file() {
        return Err(format!("embed resource '{name}' must be a regular file"));
    }
    if metadata.len().min(resource.limit) > MAX_BYTES {
        return Err(format!(
            "embed resource '{name}' exceeds {MAX_BYTES} bytes; use limit()"
        ));
    }
    let mut bytes = Vec::new();
    file.take(resource.limit.min(MAX_BYTES + 1))
        .read_to_end(&mut bytes)
        .map_err(|error| format!("cannot read embed resource '{name}': {error}"))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(format!(
            "embed resource '{name}' exceeds {MAX_BYTES} bytes; use limit()"
        ));
    }
    let Some((first, rest)) = bytes.split_first() else {
        return Ok(resource.if_empty.to_string());
    };
    let mut output = String::from(resource.prefix);
    write!(output, " {first}").unwrap();
    for byte in rest {
        write!(output, ",{byte}").unwrap();
    }
    output.push(' ');
    output.push_str(resource.suffix);
    Ok(output)
}

// Clang PPMacroExpansion.cpp, EvaluateHasEmbed: unsupported parameters and absent resources yield NOT_FOUND.
pub(crate) fn substitute_queries(
    expr: &str,
    source: &Path,
    dirs: &[String],
) -> Result<String, String> {
    if !expr.contains("__has_embed") {
        return Ok(expr.to_owned());
    }
    let expr = strip_comments(expr);
    let mut output = String::new();
    let mut start = 0;
    let mut i = 0;
    let bytes = expr.as_bytes();
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => i = literal_end(bytes, i),
            byte if byte.is_ascii_digit() => i = number_end(bytes, i),
            byte if byte.is_ascii_alphabetic() || byte == b'_' => {
                let end = i + identifier_end(&expr[i..]);
                if &expr[i..end] != "__has_embed" {
                    i = end;
                    continue;
                }
                let (operand, rest) = group(expr[end..].trim_start())?;
                let (name, quoted, params) =
                    split_name(operand).ok_or("expected a resource name in __has_embed")?;
                let resource = Resource::parse(name, quoted, params)?;
                let metadata = if resource.unsupported.is_none() {
                    resource
                        .path(source, dirs)
                        .and_then(|path| fs::metadata(path).ok())
                } else {
                    None
                };
                let status = match metadata.filter(|m| m.is_file()) {
                    Some(metadata) => match metadata.len().min(resource.limit) {
                        0 => '2',
                        size if size <= MAX_BYTES => '1',
                        _ => '0',
                    },
                    None => '0',
                };
                output.push_str(&expr[start..i]);
                output.push(status);
                i = expr.len() - rest.len();
                start = i;
            }
            _ => i += 1,
        }
    }
    output.push_str(&expr[start..]);
    Ok(output)
}
