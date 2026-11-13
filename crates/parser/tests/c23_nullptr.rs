//! C23 `nullptr` (ISO/IEC 9899:2024 6.4.4.6): the keyword exists only in the
//! opt-in C23 dialect and parses to its own expression kind — never a plain
//! `0` literal. Evidence and the clang probe table are in
//! `docs/plans/c23_nullptr_evidence.md`.

use tuzo_cst::{CstDecl, CstDeclData, CstExpr, CstExprData, CstExprKind};

fn parse(src: &str, c23: bool) -> (Vec<CstDecl>, bool, Vec<String>) {
    let mut parser = tuzo_parser::Parser::with_dialect(src, c23);
    let unit = parser.parse_translation_unit().expect("translation unit");
    let errors = parser
        .diagnostics()
        .iter()
        .filter(|d| d.severity == tuzo_cst::Severity::Error)
        .map(|d| d.message.clone())
        .collect();
    (unit.decls, parser.has_error(), errors)
}

fn initializer<'a>(decls: &'a [CstDecl], name: &str) -> &'a CstExpr {
    for decl in decls {
        if let CstDeclData::Variable {
            initializer: Some(expr),
            ..
        } = &decl.data
        {
            if decl.name.as_deref() == Some(name) {
                return expr;
            }
        }
    }
    panic!("no initialized variable {name} in {decls:?}");
}

#[test]
fn nullptr_parses_to_its_own_expression_kind() {
    let (decls, has_error, errors) = parse("void *p = nullptr;", true);
    assert!(!has_error, "{errors:?}");
    let init = initializer(&decls, "p");
    assert_eq!(init.kind, CstExprKind::Nullptr);
    match init.data {
        CstExprData::Integer(0) => {}
        ref other => panic!("nullptr payload must stay 0, got {other:?}"),
    }
    // The type is attached by the elaborator, not the parser.
    assert!(init.expr_type.is_none());
}

#[test]
fn nullptr_is_an_ordinary_identifier_without_the_c23_dialect() {
    let (decls, has_error, errors) = parse("int nullptr = 1;", false);
    assert!(!has_error, "{errors:?}");
    assert_eq!(decls.len(), 1);
    assert_eq!(decls[0].name.as_deref(), Some("nullptr"));

    let (decls, has_error, errors) = parse("void *p = nullptr;", false);
    assert!(!has_error, "{errors:?}");
    let init = initializer(&decls, "p");
    assert_eq!(init.kind, CstExprKind::Ident);
}

#[test]
fn nullptr_keeps_its_kind_inside_larger_expressions() {
    let (decls, has_error, errors) = parse(
        "int g = _Generic(nullptr, void *: 1, default: 0);\n\
         unsigned long s = sizeof(nullptr);\n\
         int c = nullptr == 0;\n\
         void *q = (void *)nullptr;\n",
        true,
    );
    assert!(!has_error, "{errors:?}");

    match &initializer(&decls, "g").data {
        CstExprData::Generic { control, .. } => assert_eq!(control.kind, CstExprKind::Nullptr),
        other => panic!("not a generic selection: {other:?}"),
    }
    match &initializer(&decls, "s").data {
        CstExprData::Sizeof { expr: Some(op), .. } => {
            assert_eq!(op.kind, CstExprKind::Nullptr)
        }
        other => panic!("not a sizeof expression: {other:?}"),
    }
    match &initializer(&decls, "c").data {
        CstExprData::Binary { left, .. } => assert_eq!(left.kind, CstExprKind::Nullptr),
        other => panic!("not a binary expression: {other:?}"),
    }
    match &initializer(&decls, "q").data {
        CstExprData::Cast { expr, .. } => assert_eq!(expr.kind, CstExprKind::Nullptr),
        other => panic!("not a cast expression: {other:?}"),
    }
}
