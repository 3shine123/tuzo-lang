//! C99 6.7.5.2 array-parameter declarators: qualifiers inside the brackets of
//! a prototype parameter are legal and qualify the adjusted POINTER. Outside a
//! prototype clang rejects them, and only the outermost bracket may carry them.

use tuzo_cst::{CstDeclData, CstType};
use tuzo_parser::Parser;

fn first_param(src: &str) -> CstType {
    let mut parser = Parser::new(src);
    let unit = parser.parse_translation_unit().expect("translation unit");
    assert!(!parser.has_error(), "{}", parser.last_error());
    let params = unit
        .decls
        .iter()
        .find_map(|decl| match &decl.data {
            CstDeclData::Function { params, .. } => params.as_ref(),
            _ => None,
        })
        .expect("function params");
    params
        .par_type
        .as_ref()
        .map(|ty| (**ty).clone())
        .expect("parameter type")
}

fn assert_rejected(src: &str, needle: &str) {
    let mut parser = Parser::new(src);
    let _ = parser.parse_translation_unit();
    assert!(parser.has_error(), "expected a parse error for {src:?}");
    assert!(
        parser.last_error().contains(needle),
        "expected {needle:?} in {:?}",
        parser.last_error()
    );
}

#[test]
fn bracket_qualifiers_decay_the_parameter_to_a_qualified_pointer() {
    for src in [
        "void f(int a[restrict]);",
        "void f(int a[restrict 3]);",
        "void f(int a[static restrict 3]);",
        "void f(int a[restrict static 3]);",
        "void f(int a[restrict *]);",
        "void f(int [restrict]);",
    ] {
        let ty = first_param(src);
        assert!(ty.is_pointer, "{src}");
        assert!(ty.is_restrict, "{src}");
        assert_eq!(
            ty.subtype.as_ref().map(|t| t.prim),
            Some(tuzo_cst::TypePrim::Int),
            "{src}"
        );
    }
}

#[test]
fn const_and_volatile_inside_brackets_qualify_the_pointer() {
    let ty = first_param("void f(int a[const restrict 3]);");
    assert!(ty.is_pointer && ty.is_const && ty.is_restrict);
    assert_eq!(
        ty.subtype.as_ref().map(|t| t.prim),
        Some(tuzo_cst::TypePrim::Int)
    );

    let ty = first_param("void f(int a[volatile]);");
    assert!(ty.is_pointer && ty.is_volatile && !ty.is_restrict);

    let ty = first_param("void f(int a[_Atomic]);");
    assert!(ty.is_pointer && ty.is_atomic && !ty.is_atomic_type);
}

#[test]
fn static_without_an_array_size_is_rejected() {
    assert_rejected(
        "void f(int a[static]);",
        "'static' may not be used without an array size",
    );
    assert_rejected(
        "void f(int a[restrict static]);",
        "'static' may not be used without an array size",
    );
}

#[test]
fn a_qualified_outer_array_decays_to_pointer_to_inner_array() {
    let ty = first_param("void f(int a[restrict][3]);");
    assert!(ty.is_pointer && ty.is_restrict);
    let inner = ty.subtype.as_ref().expect("pointee");
    assert!(inner.is_array);
    assert_eq!(inner.array_size, 3);
    assert_eq!(
        inner.subtype.as_ref().map(|t| t.prim),
        Some(tuzo_cst::TypePrim::Int)
    );

    // `const` on the outermost bracket is legal too (clang accepts it) and
    // const-qualifies the pointer, not the elements.
    let ty = first_param("void f(int a[const 3][4]);");
    assert!(ty.is_pointer && ty.is_const);
    let inner = ty.subtype.as_ref().expect("pointee");
    assert!(inner.is_array);
    assert_eq!(inner.array_size, 4);
}

#[test]
fn unqualified_array_parameters_keep_their_array_shape() {
    let ty = first_param("void f(int a[3]);");
    assert!(ty.is_array);
    assert_eq!(ty.array_size, 3);
    assert!(!ty.is_pointer);
}

#[test]
fn qualifiers_outside_a_prototype_are_rejected() {
    for src in [
        "int g[restrict];",
        "int g[const];",
        "int g[_Atomic];",
        "int g[restrict 3];",
        "typedef int T[restrict];",
        "struct S { int f[restrict]; };",
        "void h(void) { int l[restrict]; }",
    ] {
        assert_rejected(
            src,
            "type qualifier used in array declarator outside of function prototype",
        );
    }
    assert_rejected(
        "int g[static 3];",
        "'static' used in array declarator outside of function prototype",
    );
}

#[test]
fn qualifiers_on_non_outermost_brackets_are_rejected() {
    assert_rejected(
        "void h(int a[3][restrict 4]);",
        "type qualifier used in non-outermost array type derivation",
    );
    assert_rejected(
        "void h(int a[3][static 4]);",
        "'static' used in non-outermost array type derivation",
    );
}
