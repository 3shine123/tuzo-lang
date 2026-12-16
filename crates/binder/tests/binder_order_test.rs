use parser::Parser;
use tuzo_binder::Binder;

#[test]
fn standalone_implementations_warn_but_still_bind() {
    for (source, expected) in [
        ("@implementation Foo\n@end", "Foo"),
        ("struct Ring { int count; };\n@implementation struct Ring\n@end", "struct Ring"),
    ] {
        let mut parser = Parser::new(source);
        let mut unit = parser.parse_translation_unit().expect("parse");
        let mut binder = Binder::new(symbol::SymbolTable::new());
        assert_eq!(binder.bind(&mut unit), 0, "{}", binder.last_error());
        assert_eq!(binder.diagnostics().len(), 1);
        assert_eq!(binder.diagnostics()[0].severity, cst::Severity::Warning);
        assert!(binder.diagnostics()[0].message.contains(expected));
    }
}

#[test]
fn subclass_impl_after_empty_base_impl_is_found() {
    let src = r#"
@interface Base : NPObject
@end

@implementation Base : NPObject
@end

@interface Sub : Base
- (void)m;
@end

@implementation Sub : Base
- (void)m { }
@end

int main() { return 0; }
"#;
    let mut p = Parser::new(src);
    let mut unit = p.parse_translation_unit().expect("parse");
    let mut binder = Binder::new(symbol::SymbolTable::new());
    let rc = binder.bind(&mut unit);
    assert_eq!(rc, 0, "binder errors: {}", binder.last_error());
}

#[test]
fn category_generic_selection_binds_reference_types() {
    use cst::{CstDeclData, CstDeclKind, CstExprData, CstStmtData};

    let src = r#"
@interface Widget : NPObject
@end
@interface Widget (Check)
- (int)check;
@end
@implementation Widget (Check)
- (int)check { return _Generic(self, Widget: 1, default: 0); }
@end
"#;
    let mut parser = Parser::new(src);
    let mut unit = parser.parse_translation_unit().expect("parse");
    assert!(!parser.has_error(), "{}", parser.last_error());
    let mut binder = Binder::new(symbol::SymbolTable::new());
    assert_eq!(binder.bind(&mut unit), 0, "{}", binder.last_error());

    let category = unit
        .decls
        .iter()
        .find(|d| d.kind == CstDeclKind::CategoryImplementation)
        .unwrap();
    let CstDeclData::Class { methods, .. } = &category.data else {
        panic!("category")
    };
    let CstDeclData::Method {
        body: Some(body), ..
    } = &methods[0].data
    else {
        panic!("method body")
    };
    let CstStmtData::Compound(stmts) = &body.data else {
        panic!("compound")
    };
    let CstStmtData::Return(Some(expr)) = &stmts[0].data else {
        panic!("return")
    };
    let CstExprData::Generic { assocs, .. } = &expr.data else {
        panic!("generic selection")
    };
    let ty = assocs[0].type_name.as_ref().unwrap();
    assert!(ty.is_pointer);
    let base = ty.subtype.as_ref().unwrap();
    assert_eq!(base.name.as_deref(), Some("Widget"));
    assert!(!base.is_pointer);
}
