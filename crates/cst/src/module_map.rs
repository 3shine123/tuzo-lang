//! Declaration model and parser for Tuzo's `.tuzomodmap` files.

use crate::Diagnostic;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderKind {
    Public,
    Private,
    Textual,
    Umbrella,
    Excluded,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleFile {
    pub kind: HeaderKind,
    pub path: PathBuf,
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleMapModule {
    pub name: String,
    pub full_name: String,
    pub line: usize,
    pub name_span: crate::SourceSpan,
    pub package: String,
    pub files: Vec<ModuleFile>,
    pub sources: Vec<ModuleFile>,
    pub uses: Vec<String>,
    pub exports: Vec<Option<String>>,
}

impl ModuleMapModule {
    pub fn resolved_uses(&self) -> Vec<String> {
        self.uses
            .iter()
            .map(|name| qualify_reference(&self.package, name))
            .collect()
    }

    pub fn resolved_exports(&self) -> Vec<String> {
        if self.exports.iter().any(Option::is_none) {
            return self.resolved_uses();
        }
        self.exports
            .iter()
            .filter_map(Option::as_deref)
            .map(|name| qualify_reference(&self.package, name))
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleMap {
    pub filename: PathBuf,
    pub text: String,
    pub modules: Vec<ModuleMapModule>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Token {
    text: String,
    line: usize,
    offset: usize,
}

fn tokenize(input: &str, filename: &Path) -> Result<Vec<Token>, Diagnostic> {
    let mut tokens = Vec::new();
    let mut chars = input.char_indices().peekable();
    let mut line = 1;
    while let Some((offset, ch)) = chars.next() {
        if ch.is_whitespace() {
            if ch == '\n' { line += 1; }
            continue;
        }
        if ch == '#' {
            while let Some((_, next)) = chars.next() {
                if next == '\n' { line += 1; break; }
            }
            continue;
        }
        if matches!(ch, '{' | '}' | '.') {
            tokens.push(Token { text: ch.to_string(), line, offset });
            continue;
        }
        if ch == '"' {
            let start = line;
            let mut value = String::new();
            let mut closed = false;
            while let Some((_, next)) = chars.next() {
                match next {
                    '"' => { closed = true; break; }
                    '\\' => {
                        let Some((_, escaped)) = chars.next() else { break };
                        value.push(match escaped { '"' => '"', '\\' => '\\', 'n' => '\n', 't' => '\t', other => other });
                    }
                    '\n' => { line += 1; value.push(next); }
                    other => value.push(other),
                }
            }
            if !closed {
                return Err(Diagnostic::error(filename.to_string_lossy(), start, 1, "unterminated string in module map"));
            }
            tokens.push(Token { text: format!("\0{value}"), line: start, offset });
            continue;
        }
        let start = line;
        let mut value = ch.to_string();
        while let Some((_, next)) = chars.peek().copied() {
            if next.is_whitespace() || matches!(next, '{' | '}' | '#' | '.') { break; }
            chars.next();
            value.push(next);
        }
        tokens.push(Token { text: value, line: start, offset });
    }
    Ok(tokens)
}

struct Parser<'a> {
    filename: &'a Path,
    input: &'a str,
    tokens: Vec<Token>,
    at: usize,
    modules: Vec<ModuleMapModule>,
    package_names: HashSet<String>,
}

impl<'a> Parser<'a> {
    fn new(filename: &'a Path, input: &'a str, tokens: Vec<Token>) -> Self {
        Self { filename, input, tokens, at: 0, modules: Vec::new(), package_names: HashSet::new() }
    }

    fn peek(&self) -> Option<&Token> { self.tokens.get(self.at) }
    fn take(&mut self) -> Option<Token> { let token = self.tokens.get(self.at).cloned(); self.at += usize::from(token.is_some()); token }
    fn expect(&mut self, expected: &str) -> Result<Token, Diagnostic> {
        let Some(token) = self.take() else { return Err(self.error(1, format!("expected '{expected}'"))); };
        if token.text != expected { return Err(self.error(token.line, format!("expected '{expected}', found '{}'", display_token(&token.text)))); }
        Ok(token)
    }
    fn error(&self, line: usize, message: impl Into<String>) -> Diagnostic { Diagnostic::error(self.filename.to_string_lossy(), line, 1, message) }
    fn name(&mut self, what: &str) -> Result<Token, Diagnostic> {
        let Some(token) = self.take() else { return Err(self.error(1, format!("expected {what}"))); };
        if token.text.is_empty() || token.text.starts_with('\0') || !token.text.bytes().enumerate().all(|(i, b)| b.is_ascii_alphanumeric() || b == b'_' && i > 0 || b == b'_' && i == 0) || token.text.bytes().next().is_some_and(|b| b.is_ascii_digit()) {
            return Err(self.error(token.line, format!("expected {what}, found '{}'", display_token(&token.text))));
        }
        Ok(token)
    }
    fn string(&mut self, what: &str) -> Result<Token, Diagnostic> {
        let Some(token) = self.take() else { return Err(self.error(1, format!("expected {what}"))); };
        if !token.text.starts_with('\0') { return Err(self.error(token.line, format!("expected {what}"))); }
        Ok(token)
    }
    fn parse(mut self) -> Result<ModuleMap, Vec<Diagnostic>> {
        let mut diagnostics = Vec::new();
        while self.peek().is_some() {
            match self.parse_package() { Ok(()) => {}, Err(error) => { diagnostics.push(error); self.recover_top(); } }
        }
        self.validate(&mut diagnostics);
        if diagnostics.is_empty() { Ok(ModuleMap { filename: self.filename.to_path_buf(), text: self.input.to_owned(), modules: self.modules }) } else { Err(diagnostics) }
    }
    fn parse_package(&mut self) -> Result<(), Diagnostic> {
        let keyword = self.expect("package")?;
        let package = self.name("package name")?;
        if !self.package_names.insert(package.text.clone()) { return Err(self.error(package.line, format!("duplicate package '{}'", package.text))); }
        self.expect("{")?;
        while self.peek().is_some_and(|token| token.text != "}") {
            self.parse_module(&package.text, "")?;
        }
        self.expect("}").map(|_| ()).map_err(|_| self.error(keyword.line, "unterminated package block"))
    }
    fn parse_module(&mut self, package: &str, parent: &str) -> Result<(), Diagnostic> {
        let keyword = self.expect("module")?;
        let local = self.name("module name")?;
        let local_name = if parent.is_empty() { local.text.clone() } else { format!("{parent}.{}", local.text) };
        let full = format!("{package}.{local_name}");
        if self.modules.iter().any(|module| module.full_name == full) { return Err(self.error(local.line, format!("duplicate module '{full}'"))); }
        self.expect("{")?;
        let start_col = crate::source_map::SourceFile::offset_to_col(self.input, local.offset);
        let name_span = crate::SourceSpan {
            file: 0,
            start_line: local.line as u32,
            start_col,
            end_line: local.line as u32,
            end_col: start_col + local.text.len() as u32,
            start_byte: Some(local.offset),
            end_byte: Some(local.offset + local.text.len()),
            origin: crate::source_map::SpanOrigin::Source,
        };
        let mut module = ModuleMapModule { name: local_name.clone(), full_name: full, line: local.line, name_span, package: package.into(), files: Vec::new(), sources: Vec::new(), uses: Vec::new(), exports: Vec::new() };
        while self.peek().is_some_and(|token| token.text != "}") {
            let Some(token) = self.peek().cloned() else { break };
            match token.text.as_str() {
                "header" | "private" | "textual" | "umbrella" | "exclude" => self.parse_file_decl(&mut module)?,
                "source" => { self.take(); let path = self.string("source path")?; module.sources.push(ModuleFile { kind: HeaderKind::Public, path: PathBuf::from(&path.text[1..]), line: path.line }); },
                "use" => { self.take(); module.uses.push(self.parse_module_ref()?); },
                "export" => { self.take(); let export = if self.peek().is_some_and(|t| t.text == "*") { self.take(); None } else { Some(self.parse_module_ref()?) }; module.exports.push(export); },
                "module" => self.parse_module(package, &local_name)?,
                "package" => return Err(self.error(token.line, "package blocks cannot be nested")),
                _ => return Err(self.error(token.line, format!("unknown module-map declaration '{}'", token.text))),
            }
        }
        self.expect("}").map_err(|_| self.error(keyword.line, "unterminated module block"))?;
        self.modules.push(module);
        Ok(())
    }
    fn parse_file_decl(&mut self, module: &mut ModuleMapModule) -> Result<(), Diagnostic> {
        let token = self.take().expect("peeked declaration");
        let (kind, path) = match token.text.as_str() {
            "header" => (HeaderKind::Public, self.string("header path")?),
            "private" => { self.expect("header")?; (HeaderKind::Private, self.string("private header path")?) },
            "textual" => { self.expect("header")?; (HeaderKind::Textual, self.string("textual header path")?) },
            "umbrella" => { self.expect("header")?; (HeaderKind::Umbrella, self.string("umbrella header path")?) },
            "exclude" => { self.expect("header")?; (HeaderKind::Excluded, self.string("excluded header path")?) },
            _ => unreachable!(),
        };
        module.files.push(ModuleFile { kind, path: PathBuf::from(&path.text[1..]), line: path.line });
        Ok(())
    }
    fn parse_module_ref(&mut self) -> Result<String, Diagnostic> {
        let mut name = self.name("module name")?.text;
        while self.peek().is_some_and(|t| t.text == ".") { self.take(); name.push('.'); name.push_str(&self.name("module name component")?.text); }
        Ok(name)
    }
    fn recover_top(&mut self) { while self.peek().is_some_and(|t| t.text != "package") { self.take(); } }
    fn validate(&self, diagnostics: &mut Vec<Diagnostic>) {
        let names: HashSet<_> = self.modules.iter().map(|module| module.full_name.as_str()).collect();
        let mut paths: HashMap<PathBuf, (&str, HeaderKind, usize)> = HashMap::new();
        for module in &self.modules {
            for file in module.files.iter().chain(module.sources.iter()) {
                let path = self.filename.parent().unwrap_or(Path::new(".")).join(&file.path);
                if let Some((owner, kind, line)) = paths.get(&path).copied() {
                    let exclusion_pair = kind == HeaderKind::Excluded || file.kind == HeaderKind::Excluded;
                    if owner != module.full_name || !exclusion_pair {
                        diagnostics.push(self.error(file.line, format!("path '{}' is already assigned to module '{}' (line {line})", path.display(), owner)));
                    }
                } else {
                    paths.insert(path.clone(), (&module.full_name, file.kind, file.line));
                }
                if file.path.is_absolute() {
                    diagnostics.push(self.error(file.line, format!("module path '{}' must be relative to the module map", file.path.display())));
                }
            }
            let mut seen = HashSet::new();
            for dependency in &module.uses {
                let full = qualify_reference(&module.package, dependency);
                if !names.contains(full.as_str()) { diagnostics.push(self.error(1, format!("module '{}' uses unknown module '{}'", module.full_name, dependency))); }
                if !seen.insert(full.clone()) { diagnostics.push(self.error(1, format!("module '{}' uses '{}' more than once", module.full_name, dependency))); }
            }
            let has_umbrella = module.files.iter().any(|file| file.kind == HeaderKind::Umbrella);
            if !has_umbrella && module.files.iter().any(|file| file.kind == HeaderKind::Excluded) { diagnostics.push(self.error(1, format!("module '{}' has exclude header without umbrella header", module.full_name))); }
            if module.files.iter().filter(|file| file.kind == HeaderKind::Umbrella).count() > 1 { diagnostics.push(self.error(1, format!("module '{}' has more than one umbrella header", module.full_name))); }
            for export in &module.exports {
                if let Some(reference) = export {
                    let full = qualify_reference(&module.package, reference);
                    if !module.uses.iter().any(|use_name| qualify_reference(&module.package, use_name) == full) { diagnostics.push(self.error(1, format!("module '{}' exports '{}' without using it", module.full_name, reference))); }
                }
            }
        }
        for module in &self.modules {
            let mut visiting = Vec::new();
            self.check_cycle(module, &names, &mut visiting, diagnostics);
        }
    }
    fn check_cycle(&self, module: &ModuleMapModule, names: &HashSet<&str>, visiting: &mut Vec<String>, diagnostics: &mut Vec<Diagnostic>) {
        if visiting.iter().any(|name| name == &module.full_name) { diagnostics.push(self.error(1, format!("cyclic module dependency involving '{}'", module.full_name))); return; }
        visiting.push(module.full_name.clone());
        for use_name in &module.uses { let full = qualify_reference(&module.package, use_name); if names.contains(full.as_str()) { if let Some(next) = self.modules.iter().find(|candidate| candidate.full_name == full) { self.check_cycle(next, names, visiting, diagnostics); } } }
        visiting.pop();
    }
}

fn qualify_reference(package: &str, reference: &str) -> String { if reference.contains('.') { reference.into() } else { format!("{package}.{reference}") } }
fn display_token(token: &str) -> String { token.strip_prefix('\0').map_or_else(|| token.to_owned(), |value| format!("\"{value}\"")) }

pub fn parse_module_map(filename: impl AsRef<Path>, input: &str) -> Result<ModuleMap, Vec<Diagnostic>> {
    let filename = filename.as_ref();
    tokenize(input, filename).map_err(|error| vec![error]).and_then(|tokens| Parser::new(filename, input, tokens).parse())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_files_dependencies_and_reexports() {
        let map = parse_module_map("Game.tuzomodmap", r#"package Game {
            module Core { header "Core/Object.htu" source "Core/Object.tuzo" export * }
            module UI { private header "UI/Private.htu" use Core export Core }
        }"#).unwrap();
        assert_eq!(map.modules[1].full_name, "Game.UI");
        assert_eq!(map.modules[1].uses, ["Core"]);
        assert_eq!(map.modules[1].exports, [Some("Core".into())]);
        assert_eq!(map.modules[0].sources[0].path, PathBuf::from("Core/Object.tuzo"));
    }

    #[test]
    fn rejects_semicolons_and_unknown_dependencies() {
        let errors = parse_module_map("Game.tuzomodmap", "package Game { module Core { header \"Core.htu\"; } }").unwrap_err();
        assert!(errors.iter().any(|error| error.message.contains("unknown module-map declaration")));
        let errors = parse_module_map("Game.tuzomodmap", "package Game { module UI { use Missing } }").unwrap_err();
        assert!(errors.iter().any(|error| error.message.contains("unknown module")));
    }

    #[test]
    fn resolves_relative_use_and_rejects_bad_export() {
        let errors = parse_module_map("Game.tuzomodmap", "package Game { module UI { export Core } module Core {} }").unwrap_err();
        assert!(errors.iter().any(|error| error.message.contains("without using it")));
        let map = parse_module_map("Game.tuzomodmap", "package Game { module Core {} module UI { use Other.Core } } package Other { module Core {} }").unwrap();
        assert_eq!(map.modules[1].uses, ["Other.Core"]);
    }

    #[test]
    fn umbrella_exclusions_can_name_explicit_headers() {
        let map = parse_module_map(
            "Game.tuzomodmap",
            "package Game { module Core { umbrella header \"Core.htu\" exclude header \"Generated.htu\" header \"Generated.htu\" } }",
        )
        .unwrap();
        assert_eq!(map.modules[0].files.len(), 3);
        assert!(map.modules[0].files.iter().any(|file| file.kind == HeaderKind::Excluded));
        assert!(map.modules[0].files.iter().any(|file| file.kind == HeaderKind::Public));
    }
}
