use tuzo_cst::{CstDeclData, CstExprData, CstGenericAssoc};
use tuzo_parser::Parser;

fn generic(src: &str) -> (tuzo_cst::CstExpr, Vec<CstGenericAssoc>) {
    let mut parser = Parser::new(src);
    let unit = parser.parse_translation_unit().expect("translation unit");
    assert!(!parser.has_error(), "{}", parser.last_error());
    let decl = unit
        .decls
        .into_iter()
        .find(|d| matches!(d.data, CstDeclData::Variable { .. }))
        .expect("variable declaration");
    let init = match decl.data {
        CstDeclData::Variable {
            initializer: Some(i),
            ..
        } => *i,
        other => panic!("expected initialized variable, got {other:?}"),
    };
    match init.data {
        CstExprData::Generic { control, assocs } => (*control, assocs),
        other => panic!("expected generic selection, got {other:?}"),
    }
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
fn generic_selection_keeps_associations_in_order() {
    let (control, assocs) = generic("int x = _Generic(a, int: 1, long: 2, default: 3);");
    assert!(matches!(control.data, CstExprData::Ident(ref n) if n == "a"));
    assert_eq!(assocs.len(), 3);
    assert_eq!(
        assocs[0].type_name.as_ref().map(|t| t.prim),
        Some(tuzo_cst::TypePrim::Int)
    );
    assert_eq!(
        assocs[1].type_name.as_ref().map(|t| t.prim),
        Some(tuzo_cst::TypePrim::Long)
    );
    assert!(
        assocs[2].type_name.is_none(),
        "third association must be default"
    );
    assert!(matches!(assocs[0].expr.data, CstExprData::Integer(1)));
    assert!(matches!(assocs[2].expr.data, CstExprData::Integer(3)));
}

#[test]
fn generic_selection_accepts_pointer_and_function_pointer_types() {
    let (_, assocs) = generic("int x = _Generic(p, int *: 1, int (*)(int): 2, default: 3);");
    assert_eq!(assocs.len(), 3);
    let pointer = assocs[0].type_name.as_ref().expect("pointer type");
    assert!(pointer.is_pointer);
    let fn_ptr = assocs[1].type_name.as_ref().expect("function pointer type");
    assert!(fn_ptr.is_fn_ptr);
}

#[test]
fn generic_selection_rejects_duplicate_default() {
    let err = errors("int x = _Generic(a, int: 1, default: 2, default: 3);");
    assert!(
        err.contains("duplicate default generic association"),
        "{err}"
    );
}

#[test]
fn generic_selection_rejects_duplicate_type_association() {
    let err = errors("int x = _Generic(a, int: 1, int: 2, default: 3);");
    assert!(
        err.contains("compatible with previously specified type"),
        "{err}"
    );
}

#[test]
fn generic_selection_requires_a_closing_paren() {
    let err = errors("int x = _Generic(a, int: 1, default: 3;");
    assert!(err.contains("expected ')'"), "{err}");
}
