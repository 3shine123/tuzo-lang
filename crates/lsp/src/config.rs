//! Project configuration files, read the way clangd reads them.
//!
//! - **`compile_commands.json`** — the compilation database: an array of
//!   `{directory, file, arguments | command}`. The entry whose `file` is the
//!   document wins; otherwise the entry whose `directory` is the closest
//!   ancestor of the document (clangd's inference), so a project with one entry
//!   still configures every file.
//! - **`compile_flags.txt`** — one flag per line, applied to every document.
//!   The simpler file, for projects whose flags do not vary per file.
//! - **`tuzoc.flags`** — tuzoc's own per-directory flags (the golden-test
//!   convention, whitespace-separated). Read because it *is* the project's
//!   statement of how the directory builds: a directory that pins `-std=c17`
//!   or adds `-I` must analyze the same way, or the editor would disagree with
//!   the build.
//!
//! All three are searched from the document's directory upwards, stopping at the
//! workspace root the client gave us (so a nested project does not pick up its
//! parent's file by accident). `compile_commands.json` wins in a directory that
//! has it; `tuzoc.flags` wins over `compile_flags.txt` there, being the
//! tuzoc-specific statement.
//!
//! Flags are read with [`crate::apply_flags`] — the same parser as the server's
//! own command line — so `-fno-tuzo-arc` means one thing everywhere. A database
//! entry is a full command line (`tuzoc -I include -fno-tuzo-arc src/a.tuzo`),
//! so a single parser covers it, and relative `-I` paths resolve against the
//! entry's own `directory`, as the format requires.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::Value;

use crate::{AnalysisOptions, SourceDialect, apply_flags};

/// The flags a project's configuration asks for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfigFlags {
    pub search_dirs: Vec<String>,
    pub no_arc: bool,
    pub no_checker: bool,
    /// `Some(true)` = `-eh checked`, `Some(false)` = a legacy backend.
    pub eh_checked: Option<bool>,
    pub source_dialect: Option<SourceDialect>,
    pub pure_c: Option<bool>,
    pub freestanding: bool,
    pub tuir_backend: Option<String>,
}

impl ConfigFlags {
    /// Fold these flags into the options an analysis will use.
    ///
    /// A project file *refines* the server's setup: directories add, a switch
    /// that turns something off stays off, and an explicit exception backend
    /// replaces the server's choice (the file is the more specific statement).
    pub fn merge_into(&self, options: &mut AnalysisOptions) {
        options.search_dirs.extend(self.search_dirs.iter().cloned());
        options.no_arc |= self.no_arc;
        options.no_checker |= self.no_checker;
        // Both ends of the dialect are meaningful (`-std=c17` must be able to
        // turn the C23 default off), so only an explicit choice overrides.
        if let Some(dialect) = self.source_dialect {
            options.source_dialect = dialect;
            options.c23 = dialect == SourceDialect::C23;
        }
        if let Some(pure_c) = self.pure_c {
            options.pure_c = Some(pure_c);
        }
        options.freestanding |= self.freestanding;
        if let Some(backend) = &self.tuir_backend {
            options.tuir_backend = Some(backend.clone());
        }
        if let Some(eh_checked) = self.eh_checked {
            options.eh_checked = eh_checked;
        }
    }
}

/// One `compile_commands.json` entry, with paths already resolved.
#[derive(Debug, Clone)]
struct DbEntry {
    directory: PathBuf,
    file: PathBuf,
    arguments: Vec<String>,
}

/// Parsed configuration, kept between analyses.
///
/// A real compilation database can be megabytes, and an analysis runs on every
/// keystroke, so parsed databases are cached per file and only re-read when the
/// file's modification time changes. `compile_flags.txt` is small enough to read
/// each time.
#[derive(Default)]
pub struct ConfigCache {
    databases: HashMap<PathBuf, (SystemTime, Vec<DbEntry>)>,
}

impl ConfigCache {
    /// Read the nearest JSON object on demand so edits need no server restart.
    pub(crate) fn inlay_hints_for(&self, document: &str, root: Option<&str>) -> Option<Value> {
        let document = canonical(document);
        let start = document.parent()?;
        let root = root.map(canonical);
        for directory in ancestors(start, root.as_deref()) {
            let path = directory.join("tuzo.inlay.json");
            let Ok(text) = std::fs::read_to_string(path) else { continue };
            let Ok(value) = serde_json::from_str::<Value>(&text) else { continue };
            return Some(value);
        }
        None
    }

    pub fn flags_for(&mut self, document: &str, root: Option<&str>) -> Option<ConfigFlags> {
        let document = canonical(document);
        let start = document.parent()?;
        let root = root.map(canonical);
        for directory in ancestors(start, root.as_deref()) {
            let database = directory.join("compile_commands.json");
            if let Some(entries) = self.database(&database) {
                // A database is authoritative for the tree it was found in: if
                // it has no entry for this file, the closest entry's flags are
                // used (clangd's inference) rather than falling through to
                // another directory's file.
                if let Some(entry) = closest_entry(&entries, &document) {
                    let mut options = AnalysisOptions::default();
                    options.search_dirs.clear();
                    apply_flags(
                        &entry.arguments,
                        Some(&entry.directory),
                        Some(&entry.file.to_string_lossy()),
                        &mut options,
                    );
                    return Some(ConfigFlags {
                        search_dirs: options.search_dirs,
                        no_arc: options.no_arc,
                        no_checker: options.no_checker,
                        eh_checked: Some(options.eh_checked),
                        source_dialect: picks_dialect(&entry.arguments)
                            .then_some(options.source_dialect),
                        pure_c: options.pure_c,
                        freestanding: options.freestanding,
                        tuir_backend: options.tuir_backend,
                    });
                }
            }
            let flags_file = directory.join("tuzoc.flags");
            if let Some(flags) = self.tuzoc_flags_file(&flags_file) {
                return Some(flags);
            }
            let flags_file = directory.join("compile_flags.txt");
            if let Some(flags) = self.flags_file(&flags_file) {
                return Some(flags);
            }
        }
        None
    }

    /// The parsed database at `path`, re-read when it changes.
    fn database(&mut self, path: &Path) -> Option<Vec<DbEntry>> {
        let modified = std::fs::metadata(path).ok()?.modified().ok()?;
        if let Some((cached_at, entries)) = self.databases.get(path) {
            if *cached_at == modified {
                return Some(entries.clone());
            }
        }
        let text = std::fs::read_to_string(path).ok()?;
        let entries = parse_database(&text)?;
        self.databases
            .insert(path.to_path_buf(), (modified, entries.clone()));
        Some(entries)
    }

    /// Read a `tuzoc.flags`: tuzoc's own per-directory flags, whitespace
    /// separated (`test_all.py` passes the file through `str.split()`, so one
    /// line may hold several flags — the same rule here). `#` starts a comment.
    ///
    /// An empty file says nothing, exactly like a comment-only
    /// `compile_flags.txt`.
    fn tuzoc_flags_file(&self, path: &Path) -> Option<ConfigFlags> {
        let text = std::fs::read_to_string(path).ok()?;
        let arguments: Vec<String> = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.starts_with('#'))
            .flat_map(str::split_whitespace)
            .map(str::to_string)
            .collect();
        if arguments.is_empty() {
            return None;
        }
        let mut argv = vec!["tuzoc".to_string()];
        argv.extend(arguments);
        let mut options = AnalysisOptions::default();
        options.search_dirs.clear();
        apply_flags(&argv, path.parent(), None, &mut options);
        Some(ConfigFlags {
            search_dirs: options.search_dirs,
            no_arc: options.no_arc,
            no_checker: options.no_checker,
            eh_checked: Some(options.eh_checked),
            source_dialect: picks_dialect(&argv).then_some(options.source_dialect),
            pure_c: options.pure_c,
            freestanding: options.freestanding,
            tuir_backend: options.tuir_backend,
        })
    }

    /// Read a `compile_flags.txt`: one flag per line, the whole line being one
    /// argument (clangd's rule — `-I src` on one line is a single argument, which
    /// is why the joined form is trimmed).
    ///
    /// `#` starts a comment. That is a tuzoc extension: clangd reads the same
    /// file and passes every line to the compiler, so a comment line would make
    /// *its* command unusable — a directory shared with clangd should keep
    /// comments out of this file.
    fn flags_file(&self, path: &Path) -> Option<ConfigFlags> {
        let text = std::fs::read_to_string(path).ok()?;
        let arguments: Vec<String> = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(str::to_string)
            .collect();
        // Nothing but comments and blank lines: the project has said nothing.
        if arguments.is_empty() {
            return None;
        }
        // A synthetic argv: the first entry is the "compiler", which
        // `apply_flags` skips.
        let mut argv = vec!["tuzoc".to_string()];
        argv.extend(arguments);
        let mut options = AnalysisOptions::default();
        options.search_dirs.clear();
        apply_flags(&argv, path.parent(), None, &mut options);
        Some(ConfigFlags {
            search_dirs: options.search_dirs,
            no_arc: options.no_arc,
            no_checker: options.no_checker,
            eh_checked: Some(options.eh_checked),
            source_dialect: picks_dialect(&argv).then_some(options.source_dialect),
            pure_c: options.pure_c,
            freestanding: options.freestanding,
            tuir_backend: options.tuir_backend,
        })
    }
}


/// Whether a command line states a dialect — the joined spelling is the only
/// one [`crate::apply_flags`] understands.
fn picks_dialect(arguments: &[String]) -> bool {
    arguments
        .iter()
        .filter_map(|argument| {
            argument
                .strip_prefix("-std=")
                .or_else(|| argument.strip_prefix("--std="))
        })
        .any(|value| SourceDialect::from_flag(value).is_some())
}

/// The directories from `start` up to `root` (inclusive), or to the filesystem
/// root when the client gave no root.
fn ancestors(start: &Path, root: Option<&Path>) -> Vec<PathBuf> {
    let mut directories = Vec::new();
    let mut current = Some(start.to_path_buf());
    while let Some(directory) = current {
        directories.push(directory.clone());
        if root.is_some_and(|root| root == directory) {
            break;
        }
        current = directory.parent().map(Path::to_path_buf);
    }
    directories
}

/// The entry to use for `document`: its own, or the closest ancestor directory
/// that has one.
///
/// When a directory holds several entries, the *first* of the deepest wins — a
/// deterministic choice, and the same fallback clangd documents ("the first
/// entry"), which matters because a project's first entry usually carries the
/// project-wide flags.
fn closest_entry(entries: &[DbEntry], document: &Path) -> Option<DbEntry> {
    if let Some(entry) = entries.iter().find(|entry| entry.file == document) {
        return Some(entry.clone());
    }
    let mut best: Option<&DbEntry> = None;
    let mut best_depth = 0;
    for entry in entries
        .iter()
        .filter(|entry| document.starts_with(&entry.directory))
    {
        let depth = entry.directory.components().count();
        if best.is_none() || depth > best_depth {
            best = Some(entry);
            best_depth = depth;
        }
    }
    best.cloned()
}

/// Parse a compilation database. `None` when the file is not a JSON array of
/// entries (a hand-written file with the wrong shape is reported as absent
/// rather than half-applied).
fn parse_database(text: &str) -> Option<Vec<DbEntry>> {
    let value: Value = serde_json::from_str(text).ok()?;
    let entries = value.as_array()?;
    Some(
        entries
            .iter()
            .filter_map(|entry| {
                let file = entry.get("file").and_then(Value::as_str)?;
                let directory = entry
                    .get("directory")
                    .and_then(Value::as_str)
                    .map(canonical)
                    .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
                let arguments: Vec<String> = match entry.get("arguments") {
                    Some(Value::Array(items)) => items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect(),
                    // Either `command` is the spelling used, or `arguments` is
                    // absent: `command` is a shell line, and splitting on
                    // whitespace is what clangd does (quoting is rare enough in
                    // a Tuzo build to not warrant a shell parser).
                    _ => match entry.get("command").and_then(Value::as_str) {
                        Some(command) => command.split_whitespace().map(str::to_string).collect(),
                        None => return None,
                    },
                };
                // A relative `file` is relative to `directory`, like a relative
                // `-I` path.
                let path = Path::new(file);
                Some(DbEntry {
                    file: if path.is_absolute() {
                        path.to_path_buf()
                    } else {
                        directory.join(path)
                    },
                    directory,
                    arguments,
                })
            })
            .collect(),
    )
}

/// Canonicalize as much of `path` as exists, so a file that is opened before it
/// is saved still resolves like the directory it will live in (`/tmp` is
/// `/private/tmp` on macOS, and a database's `directory` is canonical).
fn canonical(path: impl AsRef<Path>) -> PathBuf {
    let path = path.as_ref();
    if let Ok(canonical) = path.canonicalize() {
        return canonical;
    }
    let mut missing: Vec<PathBuf> = Vec::new();
    let mut current = path.to_path_buf();
    while let Some(parent) = current.parent().map(Path::to_path_buf) {
        if let Some(name) = current.file_name() {
            missing.push(PathBuf::from(name));
        }
        if let Ok(canonical) = parent.canonicalize() {
            let mut rebuilt = canonical;
            for name in missing.iter().rev() {
                rebuilt.push(name);
            }
            return rebuilt;
        }
        current = parent;
    }
    path.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_root(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("tuzo_lsp_config_{}_{name}", std::process::id()))
    }

    fn write(path: &Path, text: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create dir");
        }
        std::fs::write(path, text).expect("write");
    }

    #[test]
    fn an_inlay_json_file_controls_hint_categories() {
        let root = test_root("inlay");
        let _ = std::fs::remove_dir_all(&root);
        write(&root.join("tuzo.inlay.json"), r#"{
            "parameterNames": "all",
            "variableTypes": false,
            "blockEnd": false
        }"#);
        let document = root.join("src/a.tuzo");
        write(&document, "");
        let cache = ConfigCache::default();
        let value = cache.inlay_hints_for(&document.to_string_lossy(), None).expect("hint config");
        assert_eq!(value["parameterNames"], "all");
        assert_eq!(value["variableTypes"], false);
        assert_eq!(value["blockEnd"], false);
        assert!(value.get("inferredTypes").is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_flags_file_applies_to_every_document_below_it() {
        let root = test_root("flags");
        let _ = std::fs::remove_dir_all(&root);
        write(
            &root.join("compile_flags.txt"),
            "-I include\n-fno-tuzo-arc\n\n-g\n",
        );
        write(&root.join("src/deep/a.tuzo"), "");

        let mut cache = ConfigCache::default();
        let document = root.join("src/deep/a.tuzo").to_string_lossy().to_string();
        let flags = cache.flags_for(&document, None).expect("flags");
        assert!(flags.no_arc);
        assert!(!flags.no_checker);
        // `-g` is not a diagnostic switch: ignored, not treated as a directory.
        assert_eq!(flags.search_dirs.len(), 1);
        assert!(flags.search_dirs[0].ends_with("include"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn comments_let_a_flag_sit_there_until_it_is_wanted() {
        let fixture = test_root("comments");
        let _ = std::fs::remove_dir_all(&fixture);
        write(&fixture.join("compile_flags.txt"), "-std=c17\n");
        let root = fixture.join("project");
        let workspace = root.to_string_lossy();
        write(
            &root.join("compile_flags.txt"),
            "# kept here until the project moves to MRC\n# -fno-tuzo-arc\n",
        );
        write(&root.join("src/a.tuzo"), "");

        let mut cache = ConfigCache::default();
        let document = root.join("src/a.tuzo").to_string_lossy().to_string();
        // Nothing but comments: the project has said nothing, so the editor's
        // own settings stand.
        assert!(cache.flags_for(&document, Some(&workspace)).is_none());

        // Uncommenting is all it takes.
        write(
            &root.join("compile_flags.txt"),
            "# -fno-tuzo-arc\n-fno-tuzo-arc\n",
        );
        let flags = cache.flags_for(&document, Some(&workspace)).expect("flags");
        assert!(flags.no_arc);
        let _ = std::fs::remove_dir_all(&fixture);
    }

    #[test]
    fn a_joined_include_path_is_trimmed() {
        let root = test_root("joined");
        let _ = std::fs::remove_dir_all(&root);
        // One argument per line, so a space after `-I` is part of the same line.
        write(&root.join("compile_flags.txt"), "-I include\n-Isrc\n");
        write(&root.join("src/a.tuzo"), "");

        let mut cache = ConfigCache::default();
        let flags = cache
            .flags_for(&root.join("src/a.tuzo").to_string_lossy(), None)
            .expect("flags");
        assert_eq!(flags.search_dirs.len(), 2, "{:?}", flags.search_dirs);
        assert!(
            flags.search_dirs[0].ends_with("include"),
            "{:?}",
            flags.search_dirs
        );
        assert!(
            flags.search_dirs[1].ends_with("src"),
            "{:?}",
            flags.search_dirs
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_database_entry_wins_for_its_own_file() {
        let root = test_root("db");
        let _ = std::fs::remove_dir_all(&root);
        let database = format!(
            r#"[
              {{ "directory": "{root}", "file": "src/a.tuzo",
                 "arguments": ["tuzoc", "-I", "include", "-fno-tuzo-arc", "src/a.tuzo", "-o", "a"] }},
              {{ "directory": "{root}", "file": "src/b.tuzo",
                 "command": "tuzoc -I other -eh legacy src/b.tuzo" }}
            ]"#,
            root = root.display()
        );
        write(&root.join("compile_commands.json"), &database);
        write(&root.join("src/a.tuzo"), "");
        write(&root.join("src/b.tuzo"), "");

        let mut cache = ConfigCache::default();
        let a = cache
            .flags_for(&root.join("src/a.tuzo").to_string_lossy(), None)
            .expect("a's flags");
        assert!(a.no_arc);
        assert_eq!(a.search_dirs.len(), 1);
        assert!(a.search_dirs[0].ends_with("include"), "{:?}", a.search_dirs);
        assert_eq!(a.eh_checked, Some(true), "no -eh means the default backend");

        let b = cache
            .flags_for(&root.join("src/b.tuzo").to_string_lossy(), None)
            .expect("b's flags");
        assert!(!b.no_arc);
        assert_eq!(b.eh_checked, Some(false), "-eh legacy");
        assert!(b.search_dirs[0].ends_with("other"), "{:?}", b.search_dirs);

        // A file the database does not name uses its closest entry's flags --
        // and `-o`'s value is never mistaken for a directory.
        let c = cache
            .flags_for(&root.join("src/new.tuzo").to_string_lossy(), None)
            .expect("inferred flags");
        assert!(c.no_arc);
        assert_eq!(c.search_dirs.len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_search_stops_at_the_workspace_root() {
        let root = test_root("root");
        let _ = std::fs::remove_dir_all(&root);
        // Outside the workspace: the flags file above the root must not apply.
        write(&root.join("compile_flags.txt"), "-fno-tuzo-arc\n");
        write(&root.join("project/src/a.tuzo"), "");

        let mut cache = ConfigCache::default();
        let document = root
            .join("project/src/a.tuzo")
            .to_string_lossy()
            .to_string();
        let workspace = root.join("project");
        assert!(
            cache
                .flags_for(&document, Some(&workspace.to_string_lossy()))
                .is_none()
        );
        assert!(cache.flags_for(&document, None).is_some());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_malformed_database_is_treated_as_absent() {
        assert!(parse_database("{ not json").is_none());
        assert!(parse_database("{}").is_none());
        assert!(parse_database("[]").unwrap().is_empty());
    }

    #[test]
    fn tuzoc_flags_select_the_c23_dialect_for_their_directory() {
        let root = test_root("tuzoc_flags");
        let _ = std::fs::remove_dir_all(&root);
        // The golden-test convention: one line, whitespace-separated, `#`
        // comment. `-I` is resolved against the file's own directory.
        write(
            &root.join("c23/tuzoc.flags"),
            "# the build passes this\n-std=c23 -I shared\n",
        );
        write(&root.join("c23/a.tuzo"), "");
        write(&root.join("plain/a.tuzo"), "");

        let mut cache = ConfigCache::default();
        let c23 = cache
            .flags_for(&root.join("c23/a.tuzo").to_string_lossy(), None)
            .expect("c23 flags");
        assert_eq!(c23.source_dialect, Some(SourceDialect::C23));
        assert_eq!(c23.search_dirs.len(), 1, "{:?}", c23.search_dirs);
        assert!(
            c23.search_dirs[0].ends_with("shared"),
            "{:?}",
            c23.search_dirs
        );

        // Siblings without the file inherit the compiler default (C23).
        assert!(
            cache
                .flags_for(
                    &root.join("plain/a.tuzo").to_string_lossy(),
                    Some(&root.to_string_lossy()),
                )
                .is_none()
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn tuzoc_flags_win_over_compile_flags_in_the_same_directory() {
        let root = test_root("tuzoc_precedence");
        let _ = std::fs::remove_dir_all(&root);
        write(&root.join("compile_flags.txt"), "-std=c17\n");
        write(&root.join("tuzoc.flags"), "-std=c23\n");
        write(&root.join("a.tuzo"), "");

        let mut cache = ConfigCache::default();
        let flags = cache
            .flags_for(&root.join("a.tuzo").to_string_lossy(), None)
            .expect("flags");
        assert_eq!(flags.source_dialect, Some(SourceDialect::C23));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_project_file_can_opt_back_out_of_the_c23_default() {
        let root = test_root("c17_optout");
        let _ = std::fs::remove_dir_all(&root);
        write(&root.join("a.tuzo"), "");

        for (flags_text, expected) in [
            ("-std=c90\n", SourceDialect::C89),
            ("-std=c90\n-std=c17\n", SourceDialect::C17),
        ] {
            write(&root.join("compile_flags.txt"), flags_text);
            let mut cache = ConfigCache::default();
            let flags = cache
                .flags_for(&root.join("a.tuzo").to_string_lossy(), None)
                .expect("flags");
            assert_eq!(flags.source_dialect, Some(expected));
            let mut options = AnalysisOptions::default();
            flags.merge_into(&mut options);
            assert_eq!(options.source_dialect, expected);
            assert!(!options.c23);
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
