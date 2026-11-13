use tuzo_cst::{CstDecl, CstDeclData, CstDeclKind};
use tuzo_parser::Parser;

fn parse(src: &str) -> Vec<CstDecl> {
    let mut parser = Parser::new(src);
    let unit = parser.parse_translation_unit().expect("translation unit");
    assert!(!parser.has_error(), "{}", parser.last_error());
    unit.decls
}

fn first_var(src: &str) -> CstDecl {
    parse(src)
        .into_iter()
        .find(|d| d.kind == CstDeclKind::Variable)
        .expect("variable declaration")
}

fn public_attrs(decl: &CstDecl) -> Vec<&str> {
    decl.attributes
        .iter()
        .filter(|a| !a.starts_with("__tuzo_"))
        .map(String::as_str)
        .collect()
}

fn errors(src: &str) -> String {
    let mut parser = Parser::new(src);
    let _ = parser.parse_translation_unit();
    assert_eq!(
        parser.error_count(),
        1,
        "expected exactly one error, got {:?}",
        parser.last_error()
    );
    parser.last_error().to_string()
}

#[test]
fn leading_alignas_lowers_to_aligned_attribute() {
    let decl = first_var("_Alignas(16) int x;");
    assert_eq!(decl.name.as_deref(), Some("x"));
    assert_eq!(public_attrs(&decl), ["aligned(16)"]);
    assert!(decl.attributes.iter().any(|a| a == "__tuzo_alignas"));
}

#[test]
fn alignas_among_specifiers_and_after_the_base_type() {
    let decl = first_var("static _Alignas(16) int x;");
    assert_eq!(public_attrs(&decl), ["aligned(16)"]);
    assert!(decl.attributes.iter().any(|a| a == "__tuzo_alignas"));
    match decl.data {
        CstDeclData::Variable { is_static, .. } => assert!(is_static),
        other => panic!("expected variable, got {other:?}"),
    }

    let decl = first_var("int _Alignas(16) y;");
    assert_eq!(public_attrs(&decl), ["aligned(16)"]);
    assert!(decl.attributes.iter().any(|a| a == "__tuzo_alignas"));
}

#[test]
fn alignas_with_a_type_name_uses_alignof() {
    let decl = first_var("_Alignas(double) double d;");
    assert_eq!(public_attrs(&decl), ["aligned(__alignof__(double))"]);
    assert!(decl.attributes.iter().any(|a| a == "__tuzo_alignas"));
}

#[test]
fn alignas_zero_is_dropped() {
    let decl = first_var("_Alignas(0) int x;");
    assert!(public_attrs(&decl).is_empty(), "{:?}", decl.attributes);
    assert!(decl.attributes.iter().any(|a| a == "__tuzo_alignas"));

    let decl = first_var("_Alignas(((0))) int y;");
    assert!(public_attrs(&decl).is_empty(), "{:?}", decl.attributes);
    assert!(decl.attributes.iter().any(|a| a == "__tuzo_alignas"));
}

#[test]
fn alignas_applies_to_struct_fields() {
    let decl = parse("struct S { _Alignas(8) char c; int _Alignas(16) d; };")
        .into_iter()
        .find(|d| d.kind == CstDeclKind::Struct)
        .expect("struct");
    match decl.data {
        CstDeclData::Aggregate { fields, .. } => {
            let attrs: Vec<_> = fields.iter().map(public_attrs).collect();
            assert_eq!(attrs, [vec!["aligned(8)"], vec!["aligned(16)"]]);
            assert!(fields
                .iter()
                .all(|f| f.attributes.iter().any(|a| a == "__tuzo_alignas")));
        }
        other => panic!("expected aggregate, got {other:?}"),
    }
}

#[test]
fn alignas_applies_to_every_declarator_in_the_comma_list() {
    let decl = first_var("_Alignas(8) int a, b;");
    assert_eq!(public_attrs(&decl), ["aligned(8)"]);
    assert!(decl.attributes.iter().any(|a| a == "__tuzo_alignas"));
    assert!(decl.next.is_some(), "tail declarator missing");
}

#[test]
fn register_marker_does_not_leak_to_following_declarations() {
    let decls = parse("register int x; _Alignas(16) int y;");
    let x = decls
        .iter()
        .find(|d| d.name.as_deref() == Some("x"))
        .expect("x");
    let y = decls
        .iter()
        .find(|d| d.name.as_deref() == Some("y"))
        .expect("y");
    assert!(x.attributes.iter().any(|a| a == "__tuzo_register"));
    assert!(!y.attributes.iter().any(|a| a == "__tuzo_register"));
    assert!(y.attributes.iter().any(|a| a == "__tuzo_alignas"));
}

#[test]
fn alignas_after_pointer_is_a_syntax_error() {
    let err = errors("int * _Alignas(16) p;");
    assert!(err.contains("expected identifier"), "{err}");
}

#[test]
fn alignas_on_typedef_is_rejected() {
    let err = errors("_Alignas(8) typedef int T;");
    assert!(
        err.contains("only applies to variables and fields"),
        "{err}"
    );
}

#[test]
fn alignas_on_function_is_rejected() {
    let err = errors("_Alignas(8) int f(void) { return 0; }");
    assert!(
        err.contains("only applies to variables and fields"),
        "{err}"
    );
}

#[test]
fn alignas_on_parameter_is_rejected() {
    let err = errors("void g(_Alignas(8) int x) {}");
    assert!(err.contains("function parameter"), "{err}");
}

#[test]
fn alignas_on_bitfield_is_rejected() {
    let err = errors("struct B { _Alignas(8) int x : 3; };");
    assert!(err.contains("bit-field"), "{err}");
}
