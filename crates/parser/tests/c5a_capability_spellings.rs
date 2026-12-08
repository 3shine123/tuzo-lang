//! C5a front-end prerequisites: spellings the TUIR capability fence names
//! must first exist in the AST. A leading `_Complex` used to be consumed and
//! dropped (the whole declaration vanished), `_Atomic int` errored on the
//! expected `(`, `unsigned __int128` failed to parse, and a GNU asm label was
//! discarded before any consumer saw it.

use cst::{CstDeclData, TypePrim};
use tuzo_parser::Parser;

fn parse(src: &str) -> cst::TranslationUnit {
    let mut parser = Parser::new(src);
    let unit = parser.parse_translation_unit().expect("translation unit");
    assert!(!parser.has_error(), "{}", parser.last_error());
    unit
}

fn global_type(src: &str, name: &str) -> cst::CstType {
    let unit = parse(src);
    let decl = unit
        .decls
        .iter()
        .find(|decl| decl.name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("declaration `{name}` missing: {unit:?}"));
    match &decl.data {
        CstDeclData::Variable {
            var_type: Some(ty), ..
        } => (**ty).clone(),
        other => panic!("expected variable declaration, got {other:?}"),
    }
}

#[test]
fn leading_complex_reaches_the_ast() {
    let ty = global_type("_Complex double g;\n", "g");
    assert!(ty.is_complex);
    assert_eq!(ty.prim, TypePrim::Double);

    let ty = global_type("_Complex float h;\n", "h");
    assert!(ty.is_complex);
    assert_eq!(ty.prim, TypePrim::Float);

    let ty = global_type("int _Complex k;\n", "k");
    assert!(ty.is_complex);
    assert_eq!(ty.prim, TypePrim::Int);

    // C99 6.7.2.2p5: bare `_Complex` means `_Complex double` (clang warns,
    // Tuzo accepts it as that type).
    let ty = global_type("_Complex b;\n", "b");
    assert!(ty.is_complex);
    assert_eq!(ty.prim, TypePrim::Double);
}

#[test]
fn atomic_qualifier_spelling_parses() {
    let ty = global_type("_Atomic int a;\n", "a");
    assert!(ty.is_atomic);
    assert_eq!(ty.prim, TypePrim::Int);

    let ty = global_type("int _Atomic b;\n", "b");
    assert!(ty.is_atomic);

    let ty = global_type("_Atomic(int) c;\n", "c");
    assert!(ty.is_atomic_type);
}

#[test]
fn unsigned_int128_parses_as_a_named_type() {
    let ty = global_type("unsigned __int128 u;\n", "u");
    assert!(ty.is_unsigned);
    assert_eq!(ty.prim, TypePrim::Named);
    assert_eq!(ty.name.as_deref(), Some("__int128"));
}

#[test]
fn vector_size_attribute_stays_on_the_typedef() {
    let unit = parse("typedef int v4si __attribute__((vector_size(16)));\n");
    let decl = unit
        .decls
        .iter()
        .find(|decl| decl.name.as_deref() == Some("v4si"))
        .expect("typedef");
    assert!(
        decl.attributes
            .iter()
            .any(|attribute| attribute.contains("vector_size")),
        "{:?}",
        decl.attributes
    );
}

#[test]
fn gnu_asm_label_is_captured_without_quotes() {
    let unit = parse("int g __asm(\"_\" \"g\");\n");
    let decl = unit
        .decls
        .iter()
        .find(|decl| decl.name.as_deref() == Some("g"))
        .expect("global");
    assert!(
        decl.attributes
            .iter()
            .any(|attribute| attribute == "__tuzo_asm_label(_g)"),
        "{:?}",
        decl.attributes
    );
}
