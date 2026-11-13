use tuzo_cst::{CstDeclData, CstType};
use tuzo_parser::Parser;

fn file_var(src: &str, name: &str) -> CstType {
    let mut parser = Parser::new(src);
    let unit = parser.parse_translation_unit().expect("translation unit");
    assert!(!parser.has_error(), "{}", parser.last_error());
    unit.decls
        .iter()
        .find_map(|decl| match &decl.data {
            CstDeclData::Variable {
                var_type: Some(ty), ..
            } if decl.name.as_deref() == Some(name) => Some((**ty).clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no variable {name}"))
}

#[test]
fn restrict_qualifies_the_pointer_star_it_follows() {
    let pointer = file_var("int *restrict p;", "p");
    assert!(pointer.is_pointer);
    assert!(pointer.is_restrict);
    assert!(!pointer.subtype.as_ref().expect("pointee").is_restrict);

    let inner = file_var("int *restrict *q;", "q");
    assert!(inner.is_pointer);
    assert!(!inner.is_restrict);
    let middle = inner.subtype.as_ref().expect("inner pointer");
    assert!(middle.is_pointer);
    assert!(middle.is_restrict);
}

#[test]
fn restrict_combines_with_const_on_the_same_pointer() {
    let pointer = file_var("int *const restrict p;", "p");
    assert!(pointer.is_pointer);
    assert!(pointer.is_const);
    assert!(pointer.is_restrict);
}

#[test]
fn restrict_on_a_non_pointer_is_kept_for_the_checker() {
    let base = file_var("int restrict x;", "x");
    assert!(!base.is_pointer);
    assert!(base.is_restrict);

    let alias = file_var("typedef int *IP; IP restrict r;", "r");
    assert_eq!(alias.prim, tuzo_cst::TypePrim::Named);
    assert_eq!(alias.name.as_deref(), Some("IP"));
    assert!(alias.is_restrict);
    assert!(!alias.is_pointer);
}

#[test]
fn restrict_on_a_function_pointer_keeps_the_function_shape() {
    let pointer = file_var("int (*restrict fp)(void);", "fp");
    assert!(pointer.is_fn_ptr);
    assert!(pointer.is_restrict);
}
