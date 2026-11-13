use tuzo_cst::{CstDeclData, CstDeclKind};
use tuzo_parser::Parser;

fn aggregate(src: &str) -> tuzo_cst::CstDecl {
    let mut parser = Parser::new(src);
    let unit = parser.parse_translation_unit().expect("translation unit");
    assert!(!parser.has_error(), "{}", parser.last_error());
    unit.decls
        .into_iter()
        .find(|decl| decl.kind == CstDeclKind::Struct)
        .expect("aggregate declaration")
}

#[test]
fn packed_attribute_before_tag_stays_on_aggregate() {
    let decl = aggregate("struct __attribute__((packed)) Packed { char c; int i; };");
    assert_eq!(decl.name.as_deref(), Some("Packed"));
    assert_eq!(decl.attributes, ["packed"]);
    match decl.data {
        CstDeclData::Aggregate {
            fields, is_union, ..
        } => {
            assert!(!is_union);
            assert_eq!(fields.len(), 2);
        }
        other => panic!("expected aggregate, got {other:?}"),
    }
}

#[test]
fn post_body_packed_attribute_stays_on_aggregate() {
    let decl = aggregate("struct Packed { char c; int i; } __attribute__((packed));");
    assert_eq!(decl.name.as_deref(), Some("Packed"));
    assert_eq!(decl.attributes, ["packed"]);
}

#[test]
fn anonymous_aggregate_keeps_pre_and_post_body_attributes() {
    let decl = aggregate("struct __attribute__((aligned(8))) { char c; } __attribute__((packed));");
    assert_eq!(decl.attributes, ["aligned (8 )", "packed"]);
    assert!(matches!(
        decl.data,
        CstDeclData::Aggregate {
            is_union: false,
            ..
        }
    ));
}

#[test]
fn typedef_tagged_aggregate_keeps_definition_attributes() {
    let mut parser = Parser::new(
        "typedef struct __attribute__((packed, aligned(8))) T { char c; int i; } Alias;",
    );
    let unit = parser.parse_translation_unit().expect("translation unit");
    assert!(!parser.has_error(), "{}", parser.last_error());
    let decl = &unit.decls[0];
    assert_eq!(decl.name.as_deref(), Some("Alias"));
    assert_eq!(decl.attributes, ["packed", "aligned (8 )"]);
    assert!(matches!(decl.data, CstDeclData::Typedef { .. }));
}

#[test]
fn packed_attribute_before_union_tag_stays_on_aggregate() {
    let decl = aggregate("union __attribute__((packed)) Packed { char c; int i; };");
    assert_eq!(decl.name.as_deref(), Some("Packed"));
    assert_eq!(decl.attributes, ["packed"]);
    assert!(matches!(
        decl.data,
        CstDeclData::Aggregate { is_union: true, .. }
    ));
}
