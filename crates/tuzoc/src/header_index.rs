use cst::{CstDecl, CstDeclData, Diagnostic, SourceMap, TranslationUnit};
use parser::Parser;
use preprocessor::Preprocessor;

pub struct HeaderDeclarations {
    pub unit: Option<TranslationUnit>,
    pub diagnostics: Vec<Diagnostic>,
    pub source_map: SourceMap,
    /// Object-like macros the headers define (`stdout` → `__stdoutp`,
    /// `errno` → `(*__error())`). C-header macros are never expanded into the
    /// Tuzo AST, so the TUIR builder needs this table to lower references by
    /// name.
    pub macros: Vec<(String, String)>,
}

pub fn parse_header(source: &str, filename: &str, type_names: &[String]) -> HeaderDeclarations {
    parse_included_headers(source, filename, &[], &[], type_names)
}

pub fn parse_included_headers(
    source: &str,
    filename: &str,
    search_dirs: &[String],
    predefined: &[&str],
    type_names: &[String],
) -> HeaderDeclarations {
    parse_included_headers_with_prelude(
        source,
        filename,
        search_dirs,
        predefined,
        &[],
        type_names,
        true,
    )
}

/// Same as [`parse_included_headers`], with the C compiler's predefined macro
/// table (`cc -dM -E` lines) seeded before the header text. System headers
/// depend on it: `sys/cdefs.h` refuses an unknown architecture and other
/// guards select declaration shapes by `__GNUC__` / `__STDC_VERSION__`.
///
/// `c23` must match the TU's source dialect: a C23 header using
/// `enum E : unsigned` is a parse error in C17 mode, and one parse error
/// discards the whole index (declaration-only clients then see no names).
pub fn parse_included_headers_with_prelude(
    source: &str,
    filename: &str,
    search_dirs: &[String],
    predefined: &[&str],
    prelude: &[String],
    type_names: &[String],
    c23: bool,
) -> HeaderDeclarations {
    let pre = match Preprocessor::process_c_header_with_prelude(
        source,
        filename,
        search_dirs,
        predefined,
        prelude,
    ) {
        Ok(pre) => pre,
        Err(message) => {
            return HeaderDeclarations {
                unit: None,
                diagnostics: vec![Diagnostic::error(filename, 0, 0, message)],
                source_map: SourceMap::default(),
                macros: Vec::new(),
            };
        }
    };
    let mut parser = Parser::with_c_type_names(&pre.resolved_tuzo, type_names, false);
    parser.set_pure_c(true);
    parser.set_c23_mode(c23);
    parser.set_source_map(pre.source_map.clone());
    let mut unit = parser.parse_translation_unit();
    let diagnostics = parser.diagnostics().to_vec();
    let failed = parser.has_error();
    drop(parser);
    if failed {
        unit = None;
    }
    if let Some(unit) = &mut unit {
        unit.filename = filename.to_string();
    }
    HeaderDeclarations {
        unit,
        diagnostics,
        source_map: pre.source_map,
        macros: pre.object_macros,
    }
}

pub fn typedef_names(unit: &TranslationUnit) -> Vec<String> {
    let mut names = Vec::new();
    collect_typedefs(&unit.decls, &mut names);
    names.sort();
    names.dedup();
    names
}

/// Names the headers declare for use by other translation units: external
/// function prototypes, non-static objects, and enum constants. An tuzo source
/// that calls or mentions one of these names reaches the C compiler through
/// the passthrough header, so the checker must treat it as declared even
/// though its declaration never enters the AST.
pub fn extern_names(unit: &TranslationUnit) -> Vec<String> {
    let mut names = Vec::new();
    collect_externs(&unit.decls, &mut names);
    names.sort();
    names.dedup();
    names
}

/// Function names a header declares with `static` linkage. The header text is
/// included in the TU, so these are ordinary visible declarations for the
/// checker and the C backend; only the TUIR path must reject them (it does not
/// compile inline bodies yet).
pub fn static_function_names(unit: &TranslationUnit) -> Vec<String> {
    let mut names = Vec::new();
    collect_static_functions(&unit.decls, &mut names);
    names.sort();
    names.dedup();
    names
}

fn collect_static_functions(declarations: &[CstDecl], names: &mut Vec<String>) {
    for declaration in declarations {
        let mut current = Some(declaration);
        while let Some(declaration) = current {
            if matches!(
                &declaration.data,
                CstDeclData::Function {
                    is_static: true,
                    ..
                }
            ) {
                if let Some(name) = &declaration.name {
                    names.push(name.clone());
                }
            }
            current = declaration.next.as_deref();
        }
    }
}

fn collect_externs(declarations: &[CstDecl], names: &mut Vec<String>) {
    for declaration in declarations {
        let mut current = Some(declaration);
        while let Some(declaration) = current {
            let export = match &declaration.data {
                CstDeclData::Function {
                    body,
                    is_static: false,
                    is_inline,
                    ..
                } => body.is_none() || *is_inline,
                CstDeclData::Variable {
                    is_static: false, ..
                } => true,
                CstDeclData::Enum { members, .. } => {
                    names.extend(members.iter().cloned());
                    false
                }
                _ => false,
            };
            if export {
                if let Some(name) = &declaration.name {
                    names.push(name.clone());
                }
            }
            current = declaration.next.as_deref();
        }
    }
}

fn collect_typedefs(declarations: &[CstDecl], names: &mut Vec<String>) {
    for declaration in declarations {
        let mut current = Some(declaration);
        while let Some(declaration) = current {
            if matches!(declaration.data, CstDeclData::Typedef { .. }) {
                if let Some(name) = &declaration.name {
                    names.push(name.clone());
                }
            }
            current = declaration.next.as_deref();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_declarations_and_retains_source_extents() {
        let parsed = parse_header(
            "typedef unsigned long Count;\nstruct Node;\nextern Count count;\nint consume(Count value);\n",
            "api.h", &[],
        );
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let unit = parsed.unit.unwrap();
        assert_eq!(unit.filename, "api.h");
        assert_eq!(parsed.source_map.locate(4), ("api.h".to_string(), 4));
        assert!(parsed
            .source_map
            .source_text("api.h")
            .unwrap()
            .contains("consume"));
        assert_eq!(unit.decls.len(), 4);
        assert_eq!(unit.decls[3].line, 4);
        assert!(unit.decls[3].end_column > 0);
        assert!(matches!(
            unit.decls[3].data,
            CstDeclData::Function { body: None, .. }
        ));
        assert_eq!(typedef_names(&unit), vec!["Count"]);
    }

    #[test]
    fn does_not_register_function_pointer_parameters_or_struct_tags() {
        let parsed = parse_header(
            "typedef void (*Callback)(int argument);\nstruct OnlyATag;\n",
            "callback.h",
            &[],
        );
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        assert_eq!(typedef_names(&parsed.unit.unwrap()), vec!["Callback"]);
    }

    #[test]
    fn exposes_external_declarations_for_the_checker() {
        let parsed = parse_header(
            "extern int counter;\nint consume(int value);\nstatic int hidden(int value);\nstatic int inline_body(int value) { return value; }\nenum { FLAG_A = 1, FLAG_B = 2 };\n",
            "api.h",
            &[],
        );
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        assert_eq!(
            extern_names(&parsed.unit.unwrap()),
            vec!["FLAG_A", "FLAG_B", "consume", "counter"]
        );
    }

    #[test]
    fn c23_enum_underlying_type_keeps_the_index() {
        let parsed = parse_header(
            "enum small : unsigned char { SMALL_A = 200 };\nenum plain { PLAIN = 1 };\ntypedef enum plain plain_t;\n",
            "c23.h",
            &[],
        );
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let unit = parsed.unit.unwrap();
        assert_eq!(extern_names(&unit), vec!["PLAIN", "SMALL_A"]);
        assert_eq!(typedef_names(&unit), vec!["plain_t"]);
    }

    #[test]
    fn conditional_declarations_are_preprocessed() {
        let parsed = parse_header(
            "#if 0\ntypedef int Hidden;\n#else\ntypedef int Visible;\n#endif\n",
            "guard.h",
            &[],
        );
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        assert_eq!(typedef_names(&parsed.unit.unwrap()), vec!["Visible"]);
    }

    #[test]
    fn tuzo_imports_retain_relative_c_header_resolution() {
        let root = std::env::temp_dir().join(format!(
            "tuzo-mixed-import-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let headers = root.join("headers");
        std::fs::create_dir_all(&headers).unwrap();
        std::fs::write(
            headers.join("api.htu"),
            "#import \"types.h\"\ntypedef int TuzoType;\n@interface ImportedObject\n@end\n",
        )
        .unwrap();
        std::fs::write(
            headers.join("types.h"),
            "typedef unsigned long HeaderCount;\n",
        )
        .unwrap();
        let filename = root.join("main.tuzo");
        let pre = Preprocessor::process(
            "#import \"headers/api.htu\"\n#import \"headers/api.htu\"\n",
            filename.to_str().unwrap(),
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(pre.resolved_tuzo.matches("TuzoType").count(), 1);
        assert_eq!(
            pre.resolved_tuzo
                .matches("@interface ImportedObject")
                .count(),
            1
        );
        let mut parser =
            Parser::with_c_type_names(&pre.resolved_tuzo, &["HeaderCount".into()], false);
        parser.set_source_map(pre.source_map.clone());
        assert!(parser.parse_translation_unit().is_some());
        assert!(!parser.has_error(), "{:?}", parser.diagnostics());
        let parsed = parse_included_headers(
            &pre.c_headers.join("\n"),
            filename.to_str().unwrap(),
            &[],
            &[],
            &[],
        );
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        assert_eq!(typedef_names(&parsed.unit.unwrap()), vec!["HeaderCount"]);
        assert!(parsed
            .source_map
            .source_text(
                std::fs::canonicalize(headers.join("types.h"))
                    .unwrap()
                    .to_str()
                    .unwrap()
            )
            .is_some());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn syntax_errors_discard_recovered_declarations() {
        let parsed = parse_header("typedef int Valid;\nint broken( ;", "broken.h", &[]);
        assert!(parsed.unit.is_none());
        assert!(!parsed.diagnostics.is_empty());
        assert!(parsed.diagnostics.iter().all(|d| d.file == "broken.h"));
    }
}
