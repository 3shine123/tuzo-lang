use cst::{CstDeclData, CstStmtData};
use tuzo_parser::Parser;

fn parse(src: &str) -> (cst::TranslationUnit, bool, String) {
    let mut parser = Parser::new(src);
    let unit = parser.parse_translation_unit().expect("translation unit");
    (unit, parser.has_error(), parser.last_error().to_string())
}

#[test]
fn source_imports_are_recorded_without_module_identity_directives() {
    let (unit, has_error, last_error) = parse("@import Core.Numbers;\nint add(int a, int b);\n");
    assert!(!has_error, "{last_error}");
    assert_eq!(unit.package_name, None);
    assert_eq!(unit.module_name, None);
    assert_eq!(unit.imports.len(), 1);
    assert_eq!(unit.imports[0].name, "Core.Numbers");
}

#[test]
fn removed_module_organization_directives_are_rejected() {
    for source in [
        "@module Math.Basic;",
        "@package Acme.Runtime;",
        "@export int add(int a, int b);",
    ] {
        let (_, has_error, last_error) = parse(source);
        assert!(has_error, "expected removed directive to fail: {source}");
        assert!(last_error.contains("removed"), "{last_error}");
    }
}

#[test]
fn malformed_import_names_are_rejected() {
    for source in ["@import Math.;", "@import Math::Basic;"] {
        let (_, has_error, _) = parse(source);
        assert!(has_error, "expected malformed import to fail: {source}");
    }
}

#[test]
fn function_body_does_not_consume_following_prototype() {
    let src = "int impl(void) { return 1; }\nint api(void);\n";
    let (unit, has_error, last_error) = parse(src);
    assert!(!has_error, "{last_error}");
    let functions: Vec<_> = unit
        .decls
        .iter()
        .filter(|decl| matches!(decl.data, CstDeclData::Function { .. }))
        .collect();
    assert_eq!(functions.len(), 2);
    assert!(!functions.iter().any(|decl| decl.attributes.iter().any(|a| a == "__tuzo_export")));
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
        "@module Math.Basic",
        "@import Math.;",
        "@package Math.Basic",
        "@package Math::Basic;",
        "@package One; @package Two;",
        "@module One; @package Two;",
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
fn malformed_package_directive_does_not_install_an_identity() {
    for source in ["@package Acme.Runtime", "@package Acme.;", "@package Acme::Runtime;"] {
        let (unit, has_error, _) = parse(source);
        assert!(has_error, "{source}");
        assert_eq!(unit.package_name, None, "{source}");
    }
}

#[test]
fn internal_labels_are_recorded_separately_for_ivars_and_methods() {
    let (unit, has_error, last_error) = parse("@interface Widget : NPObject { @internal int hidden; @public int shown; } @internal - (void)reset; @end");
    assert!(!has_error, "{last_error}");
    let class = unit.decls.iter().find_map(|decl| match &decl.data {
        CstDeclData::Class { ivars, methods, .. } => Some((ivars, methods)),
        _ => None,
    }).unwrap();
    assert!(matches!(&class.0[0].data, CstDeclData::Ivar { access: Some(cst::MethodAccess::Internal), .. }));
    assert!(matches!(&class.0[1].data, CstDeclData::Ivar { access: Some(cst::MethodAccess::Public), .. }));
    assert!(matches!(&class.1[0].data, CstDeclData::Method { access: Some(cst::MethodAccess::Internal), .. }));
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
fn removed_directives_and_linkage_reject_invalid_scopes() {
    for src in [
        "@export int f(void);",
        "@module Sample;",
        "@package Sample;",
        "@namespace N @import Other; @endns",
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
fn namespace_and_class_interface_parse_without_module_exports() {
    let (unit, has_error, last_error) = parse(
        "@namespace Game @interface Player : NPObject @end @endns",
    );
    assert!(!has_error, "{last_error}");
    let namespace = unit
        .decls
        .iter()
        .find(|decl| decl.name.as_deref() == Some("Game"))
        .unwrap();
    assert!(!namespace
        .attributes
        .iter()
        .any(|attr| attr == "__tuzo_export"));
}
