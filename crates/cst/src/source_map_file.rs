//! Sidecar source-map file (`.tuzo.map`) — the versioned JSON schema of 阶段 4
//! (`docs/plans/source_locations_debug_lsp_plan.md` lines 66-74).
//!
//! The file maps **generated C lines** back to **Tuzo source lines**. Its
//! ground truth is the `#line` directive stream in the generated C, which is
//! exactly what the C preprocessor consumes, so the map can never disagree
//! with what clang diagnostics show. Within one mapping the source line
//! increments by one per generated C line (CPP `#line` semantics), so a
//! mapping covering N C lines starting at `src_line_start` spans source lines
//! `src_line_start ..= src_line_start + N - 1` (stored as `src_line_end`).
//!
//! Schema (version 3):
//!
//! ```json
//! {
//!   "version": 3,
//!   "generator": "tuzoc",
//!   "primary_source": "main.tuzo",
//!   "generated": { "path": "main.c", "hash": "fnv1a64:…" },
//!   "sources": [ { "id": 0, "path": "main.tuzo", "hash": "fnv1a64:…" } ],
//!   "mappings": [
//!     { "c_start": 120, "c_end": 480,
//!       "c_start_line": 9, "c_start_col": 1, "c_end_line": 11, "c_end_col": 14,
//!       "src_id": 0, "src_line_start": 3, "src_line_end": 5,
//!       "kind": "source", "synthetic": false }
//!   ],
//!   "async_states": [
//!     { "function": "tuzo_async_state_compute_", "state": 2,
//!       "src_id": 0, "src_line": 33 }
//!   ],
//!   "expr_points": [
//!     { "c_line": 44, "c_col": 18, "src_id": 0, "src_line": 8, "src_col": 17 }
//!   ]
//! }
//! ```
//!
//! - `sources[]` — every file named by a `#line` directive (a TU may inline
//!   many). `id` is this file's own stable identifier: sources are sorted by
//!   path so the same build always assigns the same ids.
//! - `generated.hash` / `sources[].hash` — FNV-1a 64 content hashes. A
//!   consumer compares the generated-C hash before trusting the map; a stale
//!   map next to a new `.c` is thereby detected (plan: build identity).
//!   `hash_algo` is spelled inside the value (`fnv1a64:<hex>`) so a future
//!   stronger hash can coexist.
//! - Synthetic regions (compiler-generated code attributed to no source
//!   file) omit `src_id` / `src_line_start` / `src_line_end` entirely and
//!   carry `"synthetic": true`, `"kind": "synthetic"`.
//! - Lines before the first `#line` directive are not mapped at all.
//! - `kind` names the generation category; version 1 only ever emits
//!   `"source"` / `"synthetic"` (later phases add ARC/EH/pattern/async kinds
//!   — the field is a plain string so consumers must treat unknown kinds as
//!   synthetic-ish and keep parsing).
//! - `async_states[]` (version 2, optional) maps one state-machine state
//!   number to the `await` source line it belongs to. State numbers are
//!   per async function, so the key is `(function, state)`; the function is
//!   the generated `tuzo_async_state_*` symbol a debugger sees on the stack.
//! - `expr_points[]` (version 3, optional) records the source position of
//!   every expression start, keyed by the **generated-C** line/column DWARF
//!   reports. With `#line`, LLDB keeps the Tuzo file/line but the column is
//!   the physical generated-C column; a query `(source line, C column)`
//!   therefore resolves to the innermost expression at or before that
//!   column. This is what makes expression-level stepping possible without
//!   splitting a Tuzo statement into several C statements.
//!
//! JSON is written and read through `serde` (the reader is what the 阶段 6
//! LSP/debugger-adapter consumers use; the writer stays the compiler's). The
//! on-disk schema above is unchanged: `src_id` / `src_line_start` /
//! `src_line_end` are omitted for synthetic regions exactly as documented.
//!
//! Paths are stored exactly as emitted into the `#line` directives; on
//! Windows a backslash is JSON-escaped (`\\`), which is valid JSON and
//! round-trips.

use serde::{Deserialize, Serialize};

/// Bumped on any schema change; consumers must refuse unknown versions.
/// Version 2 adds the optional `async_states` table; version 3 adds
/// `expr_points`.
pub const SOURCE_MAP_VERSION: u64 = 3;

/// One `#include`d / `#import`ed source file named by the `#line` stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceEntry {
    pub id: u64,
    pub path: String,
    /// Content hash, spelled `fnv1a64:<16 hex>`; empty string = unknown
    /// (file could not be re-read at map-assembly time).
    pub hash: String,
}

/// Identity of the generated C artifact the mappings refer to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeneratedArtifact {
    pub path: String,
    pub hash: String,
}

/// One contiguous generated-C line range attributed to one source position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mapping {
    /// Byte offset of the region's first character in the generated C.
    pub c_start: u64,
    /// Byte offset one past the region's last character (end of the last
    /// mapped line, including its newline).
    pub c_end: u64,
    /// 1-based generated-C line/column where the region starts (always
    /// column 1: regions are line-aligned by construction).
    pub c_start_line: u32,
    pub c_start_col: u32,
    /// 1-based generated-C line of the region's last mapped line, and the
    /// column ONE PAST its last character (exclusive end, mirroring `c_end`;
    /// 1 for an empty last line).
    pub c_end_line: u32,
    pub c_end_col: u32,
    /// Index into `sources[]`; `None` for synthetic regions (field omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub src_id: Option<u64>,
    /// 1-based source line the region starts at (the `#line` value); `None`
    /// for synthetic regions (field omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub src_line_start: Option<u32>,
    /// 1-based source line the region ends at (start + C line count - 1);
    /// `None` for synthetic regions (field omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub src_line_end: Option<u32>,
    /// Generation category; see the module docs for version-1 values.
    pub kind: String,
    pub synthetic: bool,
}

/// One async state-machine state and the `await` source line it represents.
///
/// State numbers restart per async function, so a lookup must match the
/// generated function name as well as the number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AsyncStateMapping {
    /// Generated state-machine symbol, e.g. `tuzo_async_state_compute_`.
    pub function: String,
    /// 1-based state value written before the awaited expression runs.
    pub state: u32,
    /// Index into `sources[]`.
    pub src_id: u64,
    /// 1-based source line of the `await`.
    pub src_line: u32,
}

/// One expression start recorded for expression-level stepping.
///
/// The generated position is where the expression's first C token lands
/// (1-based line/byte-column in the generated C, matching DWARF); the source
/// position is where the programmer wrote that expression.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExprPoint {
    pub c_line: u32,
    pub c_col: u32,
    pub src_id: u64,
    pub src_line: u32,
    pub src_col: u32,
}

/// A Tuzo-side position with a column, resolved from an expression point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceColumn {
    pub path: String,
    pub line: u32,
    pub col: u32,
}

/// The complete sidecar document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceMapFile {
    pub version: u64,
    pub generator: String,
    /// The main `.tuzo` translation unit this build compiled.
    pub primary_source: String,
    pub generated: GeneratedArtifact,
    /// Sorted by `path` at serialization; `id` follows the sorted order.
    pub sources: Vec<SourceEntry>,
    /// Sorted by `c_start` at serialization (stable: equal starts keep order).
    pub mappings: Vec<Mapping>,
    /// Exact token-level ranges. Unlike line mappings, these are emitted only
    /// when codegen can prove a one-to-one byte correspondence.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub column_mappings: Vec<ColumnMapping>,
    /// Async state numbers and the `await` lines they belong to. Optional:
    /// non-async builds omit the field entirely.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub async_states: Vec<AsyncStateMapping>,
    /// Expression starts keyed by generated-C position. Optional: maps built
    /// without debug line directives have none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expr_points: Vec<ExprPoint>,
}

/// A byte-for-byte token correspondence between generated C and source text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColumnMapping {
    pub c_start: u64,
    pub c_end: u64,
    pub src_id: u64,
    pub src_start: u64,
    pub src_end: u64,
}

impl ColumnMapping {
    /// Translate a generated-C byte offset only when it lies inside this exact
    /// half-open token range. The source and generated ranges must be equal in
    /// length; rewritten or synthetic text is never representable here.
    pub fn source_offset(&self, c_offset: u64) -> Option<u64> {
        if self.c_end <= self.c_start
            || self.src_end.saturating_sub(self.src_start) != self.c_end - self.c_start
            || c_offset < self.c_start
            || c_offset >= self.c_end
        {
            return None;
        }
        Some(self.src_start + (c_offset - self.c_start))
    }
}

/// An Tuzo-side position resolved from a generated-C line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceLocation {
    /// Path exactly as it appeared in the `#line` stream.
    pub path: String,
    /// 1-based line in that file.
    pub line: u32,
}

impl SourceMapFile {
    /// Path of a `sources[]` entry, or `None` for an unknown id.
    pub fn source_path(&self, src_id: u64) -> Option<&str> {
        self.sources
            .iter()
            .find(|s| s.id == src_id)
            .map(|s| s.path.as_str())
    }

    /// Follow a 1-based generated-C line back to its Tuzo source position.
    ///
    /// CPP `#line` semantics: inside one mapping the source line advances one
    /// per generated line, so `src_line_start + (c_line - c_start_line)` — the
    /// same projection the C preprocessor itself applies, which is why clang's
    /// own diagnostics and this lookup never disagree.
    ///
    /// Synthetic regions (compiler-generated code attributed to no source
    /// file) answer `None`: the adapter's contract is "no source position
    /// rather than an invented one".
    pub fn source_location_for_c_line(&self, c_line: u32) -> Option<SourceLocation> {
        let mapping = self.mappings.iter().find(|m| {
            !m.synthetic && m.src_id.is_some() && c_line >= m.c_start_line && c_line <= m.c_end_line
        })?;
        let src_id = mapping.src_id?;
        let start = mapping.src_line_start?;
        let line = start + (c_line - mapping.c_start_line);
        let path = self.source_path(src_id)?;
        Some(SourceLocation {
            path: path.to_string(),
            line,
        })
    }

    /// Generated-C lines one 1-based Tuzo source line compiles to.
    ///
    /// A single source line may expand to several C lines and to several
    /// regions (a statement lowered into more than one site), so this returns
    /// every hit in `c_line` order. A debugger sets a breakpoint on each of
    /// them, or moves one to the next line when the first has no code.
    pub fn c_lines_for_source_line(&self, src_id: u64, src_line: u32) -> Vec<u32> {
        let mut lines = Vec::new();
        for m in &self.mappings {
            if m.synthetic || m.src_id != Some(src_id) {
                continue;
            }
            let (Some(start), Some(end)) = (m.src_line_start, m.src_line_end) else {
                continue;
            };
            if src_line < start || src_line > end {
                continue;
            }
            let first = m.c_start_line;
            let last = m.c_end_line;
            let offset = src_line - start;
            let line = first.saturating_add(offset);
            if line <= last {
                lines.push(line);
            }
        }
        lines.sort_unstable();
        lines.dedup();
        lines
    }

    /// `sources[]` id for a path, matching exactly or by file name as a
    /// fallback (`#line` stores whatever path the build used; a consumer may
    /// be handed an absolute path where the map stored a relative one).
    pub fn source_id_for_path(&self, path: &str) -> Option<u64> {
        if let Some(s) = self.sources.iter().find(|s| s.path == path) {
            return Some(s.id);
        }
        let name = std::path::Path::new(path).file_name()?;
        let hits: Vec<&SourceEntry> = self
            .sources
            .iter()
            .filter(|s| std::path::Path::new(&s.path).file_name() == Some(name))
            .collect();
        // Ambiguous file names (two `main.tuzo` in different dirs) fail closed.
        match hits.as_slice() {
            [only] => Some(only.id),
            _ => None,
        }
    }

    /// Does this map describe the generated C it sits next to?
    ///
    /// The hash is FNV-1a 64 over the artifact's bytes (see `hash_tag`); a
    /// mismatch means the `.c` was rebuilt without the sidecar, and trusting
    /// the map would point a debugger at the wrong lines. An empty/absent
    /// hash is treated as "unknown", not stale — the map was written without
    /// artifact identity, which older builds did.
    pub fn generated_is_current(&self, generated_c: &[u8]) -> bool {
        if self.generated.hash.is_empty() {
            return true;
        }
        self.generated.hash == hash_tag(generated_c)
    }
}

impl SourceMapFile {
    pub fn new(generator: &str, primary_source: &str, generated: GeneratedArtifact) -> Self {
        SourceMapFile {
            version: SOURCE_MAP_VERSION,
            generator: generator.to_string(),
            primary_source: primary_source.to_string(),
            generated,
            sources: Vec::new(),
            mappings: Vec::new(),
            column_mappings: Vec::new(),
            async_states: Vec::new(),
            expr_points: Vec::new(),
        }
    }

    /// Serialize to pretty JSON (2-space indent). Ordering is enforced here so
    /// the same build always produces byte-identical output.
    pub fn to_json(&self) -> String {
        let mut doc = self.clone();
        doc.sources.sort_by_key(|s| s.id);
        doc.mappings.sort_by_key(|m| m.c_start);
        doc.expr_points
            .sort_by_key(|p| (p.c_line, p.c_col, p.src_line, p.src_col));
        serde_json::to_string_pretty(&doc).expect("SourceMapFile always serializes")
    }

    /// Parse a sidecar document. An unknown `version` is refused so a consumer
    /// never trusts a schema it does not understand (阶段 6 LSP/debugger).
    /// Version 1 is still accepted: `async_states` defaults to empty.
    pub fn from_json(text: &str) -> Result<SourceMapFile, String> {
        let doc: SourceMapFile = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if doc.version == 0 || doc.version > SOURCE_MAP_VERSION {
            return Err(format!(
                "unsupported source-map version {} (expected 1..={})",
                doc.version, SOURCE_MAP_VERSION
            ));
        }
        Ok(doc)
    }

    /// Resolve a DWARF `(Tuzo line, generated C column)` pair to the source
    /// column of the innermost expression starting at or before that column.
    ///
    /// LLDB reports the `#line` file/line but keeps the physical generated-C
    /// column. Expression points are recorded in source order, so the greatest
    /// `c_col <= column` on that source line is the expression the instruction
    /// belongs to. If two generated lines mapped to the same source line
    /// disagree about that column, the answer is ambiguous and fails closed.
    pub fn source_column_for_c_column(
        &self,
        src_id: u64,
        src_line: u32,
        c_col: u32,
    ) -> Option<SourceColumn> {
        let mut best: Option<&ExprPoint> = None;
        for point in self.expr_points.iter().filter(|point| {
            point.src_id == src_id && point.src_line == src_line && point.c_col <= c_col
        }) {
            match best {
                Some(current) if point.c_col < current.c_col => {}
                Some(current) if point.c_col == current.c_col => {
                    if point.src_col != current.src_col {
                        return None;
                    }
                }
                _ => best = Some(point),
            }
        }
        let point = best?;
        let path = self.source_path(point.src_id)?.to_string();
        Some(SourceColumn {
            path,
            line: point.src_line,
            col: point.src_col,
        })
    }

    /// Resolve an exact generated-C `(line, column)` to a source column. Used
    /// by tools that consume the C file directly rather than DWARF.
    pub fn source_column_for_c_position(
        &self,
        c_line: u32,
        c_col: u32,
    ) -> Option<SourceColumn> {
        let point = self
            .expr_points
            .iter()
            .find(|point| point.c_line == c_line && point.c_col == c_col)?;
        let path = self.source_path(point.src_id)?.to_string();
        Some(SourceColumn {
            path,
            line: point.src_line,
            col: point.src_col,
        })
    }

    /// Resolve a generated-C byte offset only when exactly one proven token
    /// mapping covers it. Overlaps are ambiguous and intentionally fail closed.
    pub fn source_offset(&self, c_offset: u64) -> Option<(u64, u64)> {
        let mut matches = self.column_mappings.iter().filter_map(|mapping| {
            mapping
                .source_offset(c_offset)
                .map(|offset| (mapping.src_id, offset))
        });
        let found = matches.next()?;
        if matches.next().is_some() {
            None
        } else {
            Some(found)
        }
    }
}

/// FNV-1a 64-bit content hash. Not cryptographic — it only has to detect
/// *accidental* staleness (a map left next to a rebuilt artifact), which is
/// the plan's stated threat model for the sidecar's build identity.
pub fn fnv1a64(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in data {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Hash formatted for the `hash` fields: `fnv1a64:<16 lowercase hex>`.
pub fn hash_tag(data: &[u8]) -> String {
    format!("fnv1a64:{:016x}", fnv1a64(data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv1a64_known_vectors() {
        assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(hash_tag(b"a"), "fnv1a64:af63dc4c8601ec8c");
    }

    #[test]
    fn column_mapping_translates_only_inside_equal_length_ranges() {
        let mapping = ColumnMapping {
            c_start: 100,
            c_end: 103,
            src_id: 7,
            src_start: 20,
            src_end: 23,
        };
        assert_eq!(mapping.source_offset(100), Some(20));
        assert_eq!(mapping.source_offset(102), Some(22));
        assert_eq!(mapping.source_offset(103), None);
        assert_eq!(mapping.source_offset(99), None);

        let rewritten = ColumnMapping {
            src_end: 24,
            ..mapping
        };
        assert_eq!(rewritten.source_offset(101), None);

        let mut doc = SourceMapFile::new(
            "tuzoc",
            "main.tuzo",
            GeneratedArtifact {
                path: "main.c".into(),
                hash: String::new(),
            },
        );
        doc.column_mappings.push(mapping);
        let json = doc.to_json();
        let parsed = SourceMapFile::from_json(&json).unwrap();
        assert_eq!(parsed.column_mappings, doc.column_mappings);

        let empty = SourceMapFile::new(
            "tuzoc",
            "main.tuzo",
            GeneratedArtifact {
                path: "main.c".into(),
                hash: String::new(),
            },
        );
        assert!(!empty.to_json().contains("column_mappings"));
    }

    #[test]
    fn document_column_lookup_refuses_ambiguous_overlaps() {
        let mut map = SourceMapFile::new(
            "tuzoc",
            "main.tuzo",
            GeneratedArtifact {
                path: "main.c".into(),
                hash: String::new(),
            },
        );
        map.column_mappings = vec![
            ColumnMapping {
                c_start: 5,
                c_end: 8,
                src_id: 0,
                src_start: 10,
                src_end: 13,
            },
            ColumnMapping {
                c_start: 7,
                c_end: 9,
                src_id: 1,
                src_start: 30,
                src_end: 32,
            },
        ];
        assert_eq!(map.source_offset(6), Some((0, 11)));
        assert_eq!(map.source_offset(7), None);
        assert_eq!(map.source_offset(9), None);
    }

    /// Two regions + one synthetic: enough to pin CPP `#line` arithmetic,
    /// multi-site source lines, and synthetic/out-of-range refusal.
    fn lookup_fixture() -> SourceMapFile {
        let mut map = SourceMapFile::new(
            "tuzoc",
            "main.tuzo",
            GeneratedArtifact {
                path: "main.c".into(),
                hash: hash_tag(b"int main(void){}\n"),
            },
        );
        map.sources = vec![
            SourceEntry {
                id: 0,
                path: "main.tuzo".into(),
                hash: String::new(),
            },
            SourceEntry {
                id: 1,
                path: "lib/lib.htu".into(),
                hash: String::new(),
            },
        ];
        map.mappings = vec![
            Mapping {
                c_start: 0,
                c_end: 100,
                c_start_line: 2,
                c_start_col: 1,
                c_end_line: 6,
                c_end_col: 1,
                src_id: Some(0),
                src_line_start: Some(10),
                src_line_end: Some(14),
                kind: "source".into(),
                synthetic: false,
            },
            Mapping {
                c_start: 100,
                c_end: 200,
                c_start_line: 7,
                c_start_col: 1,
                c_end_line: 9,
                c_end_col: 1,
                src_id: None,
                src_line_start: None,
                src_line_end: None,
                kind: "synthetic".into(),
                synthetic: true,
            },
            Mapping {
                c_start: 200,
                c_end: 300,
                c_start_line: 10,
                c_start_col: 1,
                c_end_line: 12,
                c_end_col: 1,
                src_id: Some(0),
                src_line_start: Some(10),
                src_line_end: Some(12),
                kind: "source".into(),
                synthetic: false,
            },
        ];
        map
    }

    #[test]
    fn c_line_maps_back_through_line_directive_arithmetic() {
        let map = lookup_fixture();
        // Within one mapping the source line advances one per generated line.
        let at2 = map
            .source_location_for_c_line(2)
            .expect("c line 2 is mapped");
        assert_eq!((at2.path.as_str(), at2.line), ("main.tuzo", 10));
        let at6 = map
            .source_location_for_c_line(6)
            .expect("c line 6 is mapped");
        assert_eq!((at6.path.as_str(), at6.line), ("main.tuzo", 14));
        // Synthetic, before the first #line, and past the last region answer
        // None — the adapter must not invent a source position.
        assert_eq!(map.source_location_for_c_line(7), None);
        assert_eq!(map.source_location_for_c_line(1), None);
        assert_eq!(map.source_location_for_c_line(13), None);
    }

    #[test]
    fn one_source_line_reports_every_generated_site() {
        let map = lookup_fixture();
        // Source line 10 starts both regions -> two breakpoint sites, in C order.
        assert_eq!(map.c_lines_for_source_line(0, 10), vec![2, 10]);
        assert_eq!(map.c_lines_for_source_line(0, 14), vec![6]);
        assert!(map.c_lines_for_source_line(0, 15).is_empty());
        // A source file that contributes nothing answers empty rather than
        // borrowing another file's lines.
        assert!(map.c_lines_for_source_line(1, 10).is_empty());
    }

    #[test]
    fn source_lookup_falls_back_to_file_name_and_fails_closed_when_ambiguous() {
        let map = lookup_fixture();
        assert_eq!(map.source_id_for_path("main.tuzo"), Some(0));
        assert_eq!(map.source_id_for_path("/abs/dir/main.tuzo"), Some(0));
        assert_eq!(map.source_id_for_path("lib/lib.htu"), Some(1));
        assert_eq!(map.source_id_for_path("nope.tuzo"), None);

        // Two sources with the same base name: the fallback refuses, an exact
        // path still resolves.
        let mut ambiguous = map.clone();
        ambiguous.sources.push(SourceEntry {
            id: 2,
            path: "elsewhere/main.tuzo".into(),
            hash: String::new(),
        });
        assert_eq!(ambiguous.source_id_for_path("/abs/dir/main.tuzo"), None);
        assert_eq!(ambiguous.source_id_for_path("elsewhere/main.tuzo"), Some(2));
    }

    #[test]
    fn stale_detection_compares_the_generated_hash() {
        let map = lookup_fixture();
        assert!(map.generated_is_current(b"int main(void){}\n"));
        assert!(!map.generated_is_current(b"different"));
        // A map written without artifact identity is "unknown", not stale.
        let mut unknown = map.clone();
        unknown.generated.hash = String::new();
        assert!(unknown.generated_is_current(b"whatever"));
    }

    /// Paths and hashes with quotes / backslashes / newlines survive a
    /// serialize → parse round trip (serde owns the escaping now).
    #[test]
    fn json_round_trips_awkward_paths() {
        let mut f = SourceMapFile::new(
            "tuzoc",
            "dir with \"quotes\"/main.tuzo",
            GeneratedArtifact {
                path: "a\\b\\main.c".into(),
                hash: hash_tag(b"C"),
            },
        );
        f.sources = vec![SourceEntry {
            id: 0,
            path: "weird\tname\n.tuzo".into(),
            hash: String::new(),
        }];
        let json = f.to_json();
        assert!(json.contains("\\t") && json.contains("\\n"));
        let back = SourceMapFile::from_json(&json).expect("round trip");
        assert_eq!(back, f);
        assert_eq!(back.primary_source, "dir with \"quotes\"/main.tuzo");
        assert_eq!(back.generated.path, "a\\b\\main.c");
    }

    #[test]
    fn from_json_refuses_unknown_version() {
        let f = SourceMapFile::new(
            "tuzoc",
            "main.tuzo",
            GeneratedArtifact {
                path: "main.c".into(),
                hash: String::new(),
            },
        );
        let json = f.to_json().replace("\"version\": 3", "\"version\": 99");
        let err = SourceMapFile::from_json(&json).unwrap_err();
        assert!(
            err.contains("unsupported source-map version 99"),
            "got: {err}"
        );
    }

    #[test]
    fn from_json_accepts_v1_without_async_states() {
        let f = SourceMapFile::new(
            "tuzoc",
            "main.tuzo",
            GeneratedArtifact {
                path: "main.c".into(),
                hash: String::new(),
            },
        );
        let json = f.to_json().replace("\"version\": 3", "\"version\": 1");
        let back = SourceMapFile::from_json(&json).expect("version 1 is still readable");
        assert!(back.async_states.is_empty());
        assert!(back.expr_points.is_empty());
    }

    #[test]
    fn expression_column_lookup_picks_innermost_point_and_fails_closed() {
        let mut f = SourceMapFile::new(
            "tuzoc",
            "main.tuzo",
            GeneratedArtifact {
                path: "main.c".into(),
                hash: String::new(),
            },
        );
        f.sources = vec![SourceEntry {
            id: 0,
            path: "main.tuzo".into(),
            hash: String::new(),
        }];
        f.expr_points = vec![
            ExprPoint {
                c_line: 44,
                c_col: 13,
                src_id: 0,
                src_line: 8,
                src_col: 13,
            },
            ExprPoint {
                c_line: 44,
                c_col: 18,
                src_id: 0,
                src_line: 8,
                src_col: 17,
            },
            ExprPoint {
                c_line: 44,
                c_col: 22,
                src_id: 0,
                src_line: 8,
                src_col: 21,
            },
        ];
        assert_eq!(
            f.source_column_for_c_column(0, 8, 20),
            Some(SourceColumn {
                path: "main.tuzo".into(),
                line: 8,
                col: 17,
            })
        );
        assert_eq!(
            f.source_column_for_c_position(44, 22).map(|p| p.col),
            Some(21)
        );
        assert_eq!(f.source_column_for_c_column(0, 9, 20), None);
        f.expr_points.push(ExprPoint {
            c_line: 46,
            c_col: 22,
            src_id: 0,
            src_line: 8,
            src_col: 99,
        });
        assert_eq!(
            f.source_column_for_c_column(0, 8, 22),
            None,
            "same column from two generated lines with different sources is ambiguous"
        );
    }

    #[test]
    fn to_json_orders_and_omits_synthetic_source_fields() {
        let mut f = SourceMapFile::new(
            "tuzoc",
            "main.tuzo",
            GeneratedArtifact {
                path: "main.c".into(),
                hash: hash_tag(b"C"),
            },
        );
        f.sources = vec![
            SourceEntry {
                id: 0,
                path: "main.tuzo".into(),
                hash: String::new(),
            },
            SourceEntry {
                id: 1,
                path: "lib.htu".into(),
                hash: hash_tag(b"L"),
            },
        ];
        f.mappings = vec![
            Mapping {
                c_start: 500,
                c_end: 600,
                c_start_line: 40,
                c_start_col: 1,
                c_end_line: 45,
                c_end_col: 3,
                src_id: None,
                src_line_start: None,
                src_line_end: None,
                kind: "synthetic".into(),
                synthetic: true,
            },
            Mapping {
                c_start: 10,
                c_end: 499,
                c_start_line: 2,
                c_start_col: 1,
                c_end_line: 39,
                c_end_col: 42,
                src_id: Some(0),
                src_line_start: Some(3),
                src_line_end: Some(40),
                kind: "source".into(),
                synthetic: false,
            },
        ];
        let json = f.to_json();
        // Mappings serialized in c_start order even though insertion differed.
        assert!(json.find("\"c_start\": 10,").unwrap() < json.find("\"c_start\": 500,").unwrap());
        // Synthetic mapping carries no src_* fields.
        let syn = &json[json.find("500,").unwrap()..];
        assert!(!syn.contains("src_id"));
        assert!(syn.contains("\"kind\": \"synthetic\""));
        // Source mapping keeps its span.
        assert!(json.contains("\"src_line_start\": 3,"));
        assert!(json.contains("\"src_line_end\": 40,"));
        // Document closes and parses back; serialization normalized the
        // mapping order, so the parsed document is the sorted form.
        assert!(json.trim_end().ends_with('}'));
        let back = SourceMapFile::from_json(&json).unwrap();
        assert_eq!(back.sources, f.sources);
        assert_eq!(back.mappings.len(), 2);
        assert_eq!(
            (back.mappings[0].c_start, back.mappings[1].c_start),
            (10, 500)
        );
        assert_eq!(back.mappings[0].src_line_start, Some(3));
        assert_eq!(back.mappings[0].src_line_end, Some(40));
        assert!(back.mappings[1].synthetic);
        assert_eq!(back.mappings[1].src_id, None);
    }
}
