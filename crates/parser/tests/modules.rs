use cst::{CstDeclData, CstStmtData};
use tuzo_parser::Parser;

fn parse(src: &str) -> (cst::TranslationUnit, bool, String) {
    let mut parser = Parser::new(src);
    let unit = parser.parse_translation_unit().expect("translation unit");
    (unit, parser.has_error(), parser.last_error().to_string())
}

#[test]
fn module_directives_and_function_exports_are_recorded() {
    let src = "@module Math.Basic;\n@import Core.Numbers;\n@export int add(int a, int b);\n";
    let (unit, has_error, last_error) = parse(src);
    assert!(!has_error, "{last_error}");
    assert_eq!(unit.module_name.as_deref(), Some("Math.Basic"));
    assert_eq!(unit.imports.len(), 1);
    assert_eq!(unit.imports[0].name, "Core.Numbers");
    assert!(unit.decls.iter().any(|decl| {
        decl.name.as_deref() == Some("add") && decl.attributes.iter().any(|a| a == "__tuzo_export")
    }));
}

#[test]
fn function_body_does_not_make_later_export_a_local_declaration() {
    let src = "@module Math.Basic;\nint impl(void) { return 1; }\n@export int api(void);\n";
    let (unit, has_error, last_error) = parse(src);
    assert!(!has_error, "{last_error}");
    let functions: Vec<_> = unit
        .decls
        .iter()
        .filter(|decl| matches!(decl.data, CstDeclData::Function { .. }))
        .collect();
    assert_eq!(functions.len(), 2);
    assert!(functions[1].attributes.iter().any(|a| a == "__tuzo_export"));
    match &functions[0].data {
        CstDeclData::Function {
            body: Some(body), ..
        } => {
            assert!(matches!(body.data, CstStmtData::Compound(_)));
        }
        other => panic!("expected function definition: {other:?}"),
    }
}

#[test]
fn malformed_module_names_are_rejected() {
    for src in [
        "@module Math::Basic;",
        "@import Math.;",
        "@module Math.Basic",
    ] {
        let mut parser = Parser::new(src);
        let _ = parser.parse_translation_unit();
        assert!(
            parser.has_error(),
            "expected invalid module directive: {src}"
        );
    }
}

#[test]
fn extern_c_marks_function_declarations() {
    let src = "extern \"C\" int add(int a, int b);\nextern \"C\" { int sub(int a, int b); }\n";
    let (unit, has_error, last_error) = parse(src);
    assert!(!has_error, "{last_error}");
    let functions: Vec<_> = unit
        .decls
        .iter()
        .filter_map(|decl| match &decl.data {
            CstDeclData::Function { .. } => Some(decl),
            _ => None,
        })
        .collect();
    assert_eq!(functions.len(), 2);
    assert!(functions
        .iter()
        .all(|decl| decl.attributes.iter().any(|a| a == "__tuzo_extern_c")));
}

#[test]
fn extern_c_rejects_static_functions() {
    let mut parser = Parser::new("extern \"C\" static int local(void);\n");
    let _ = parser.parse_translation_unit();
    assert!(parser.has_error());
}

#[test]
fn directives_and_linkage_reject_invalid_scopes() {
    for src in [
        "@export int f(void);",
        "@module Sample; @export static int f(void);",
        "@module Sample; @export int global;",
        "@module Sample; @namespace N @import Other; @endns",
        "extern \"C\" { @module Sample; }",
        "extern \"C++\" int f(void);",
        "int f(void) { extern \"C\" int g(void); return 0; }",
    ] {
        let (_, has_error, _) = parse(src);
        assert!(has_error, "expected parser error: {src}");
    }
}

#[test]
fn namespaces_require_endns() {
    let (_, has_error, last_error) = parse("@namespace Outer @namespace Inner @endns @endns");
    assert!(!has_error, "{last_error}");
    for src in [
        "@namespace Outer @namespace Inner @endns",
        "@module Sample; @export @namespace Outer int item;",
    ] {
        let (_, has_error, last_error) = parse(src);
        assert!(
            has_error && last_error.contains("expected '@endns'"),
            "{last_error}"
        );
    }
}

#[test]
fn namespace_and_class_interface_can_be_exported() {
    let (unit, has_error, last_error) = parse(
        "@module GameEngine; @export @namespace Game @interface Player : NPObject @end @endns",
    );
    assert!(!has_error, "{last_error}");
    let namespace = unit
        .decls
        .iter()
        .find(|decl| decl.name.as_deref() == Some("Game"))
        .unwrap();
    assert!(namespace
        .attributes
        .iter()
        .any(|attr| attr == "__tuzo_export"));
    let (_, has_error, _) = parse("@export @module GameEngine;");
    assert!(has_error);
}
