//! Tuzo + C23 grammar interop: the C23 spellings that used to be silently
//! swallowed (unprefixed `alignas`/`alignof`, tag attributes on enums and
//! structs, attributes on ivars) and disambiguation of `auto` declarations.

use cst::{CstDecl, CstDeclData, CstDeclKind};
use tuzo_parser::Parser;

fn parse_c23(src: &str) -> (Vec<CstDecl>, Vec<String>) {
    let mut parser = Parser::with_dialect(src, true);
    let unit = parser.parse_translation_unit().expect("translation unit");
    let errors = parser
        .diagnostics()
        .iter()
        .filter(|d| d.severity == cst::Severity::Error)
        .map(|d| d.message.clone())
        .collect();
    (unit.decls, errors)
}

fn parse_ok(src: &str) -> Vec<CstDecl> {
    let (decls, errors) = parse_c23(src);
    assert!(errors.is_empty(), "{errors:?}");
    decls
}

fn public_attrs(decl: &CstDecl) -> Vec<&str> {
    decl.attributes
        .iter()
        .filter(|a| !a.starts_with("__tuzo_"))
        .map(String::as_str)
        .collect()
}

#[test]
fn unprefixed_alignas_and_alignof_are_keywords_under_c23() {
    let decls = parse_ok("alignas(16) int x; int y = alignof(double);");
    let x = decls
        .iter()
        .find(|d| d.name.as_deref() == Some("x"))
        .expect("x");
    assert_eq!(public_attrs(x), ["aligned(16)"]);
    assert!(x.attributes.iter().any(|a| a == "__tuzo_alignas"));
}

#[test]
fn unprefixed_alignas_stays_an_identifier_under_c17() {
    let mut parser = Parser::with_dialect("int alignas = 1;", false);
    let unit = parser.parse_translation_unit().expect("translation unit");
    assert!(!parser.has_error(), "{}", parser.last_error());
    assert!(unit
        .decls
        .iter()
        .any(|d| d.name.as_deref() == Some("alignas")));
}

#[test]
fn c23_auto_inference_reaches_the_shared_type_resolver() {
    let decls = parse_ok("auto (count) = 5;");
    let count = decls
        .iter()
        .find(|d| d.name.as_deref() == Some("count"))
        .unwrap();
    let CstDeclData::Variable {
        var_type,
        initializer,
        ..
    } = &count.data
    else {
        panic!("expected variable declaration");
    };
    assert_eq!(
        var_type.as_deref().and_then(|t| t.name.as_deref()),
        Some("auto")
    );
    assert!(initializer.is_some());
}

#[test]
fn auto_storage_class_is_still_accepted() {
    parse_ok("int main(void) { auto int count = 5; return count; }");
}

#[test]
fn enum_tag_attributes_keep_their_enumerators() {
    let decls = parse_ok("enum [[deprecated]] E { A = 1, B = 2 };");
    let e = decls
        .iter()
        .find(|d| d.kind == CstDeclKind::Enum)
        .expect("enum");
    assert!(!e.std_attributes.is_empty(), "{:?}", e.std_attributes);
    match &e.data {
        CstDeclData::Enum { members, .. } => assert_eq!(members.len(), 2),
        other => panic!("expected enum, got {other:?}"),
    }
}

#[test]
fn struct_tag_attributes_survive_a_trailing_declarator() {
    let decls = parse_ok("struct [[gnu::packed]] S { char c; int i; } g;");
    assert!(
        decls.iter().any(|d| d.name.as_deref() == Some("g")),
        "{decls:?}"
    );
}

#[test]
fn ivar_attributes_are_recorded() {
    let decls = parse_ok(
        "\
@interface Holder : NPObject {
@public
    alignas(16) int aligned;
    [[maybe_unused]] int tagged;
}
@end",
    );
    let class = decls
        .iter()
        .find(|d| d.kind == CstDeclKind::ClassInterface)
        .expect("class");
    let CstDeclData::Class { ivars, .. } = &class.data else {
        panic!("expected class ivars");
    };
    let aligned = ivars
        .iter()
        .find(|d| d.name.as_deref() == Some("aligned"))
        .expect("aligned ivar");
    assert_eq!(public_attrs(aligned), ["aligned(16)"]);
    assert!(aligned.attributes.iter().any(|a| a == "__tuzo_alignas"));

    let tagged = ivars
        .iter()
        .find(|d| d.name.as_deref() == Some("tagged"))
        .expect("tagged ivar");
    assert_eq!(
        tagged.std_attributes.len(),
        1,
        "{:?}",
        tagged.std_attributes
    );
    assert_eq!(tagged.std_attributes[0].items[0].name, "maybe_unused");
}
