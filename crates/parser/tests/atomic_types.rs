use tuzo_cst::{CstDeclData, CstStmtData};
use tuzo_parser::Parser;

fn local_types(src: &str) -> Vec<(String, tuzo_cst::CstType)> {
    let mut parser = Parser::new(src);
    let unit = parser.parse_translation_unit().expect("translation unit");
    assert!(!parser.has_error(), "{}", parser.last_error());
    let function = unit
        .decls
        .iter()
        .find(|decl| decl.name.as_deref() == Some("main"))
        .expect("main function");
    let body = match &function.data {
        CstDeclData::Function {
            body: Some(body), ..
        } => body,
        other => panic!("expected function body, got {other:?}"),
    };
    let statements = match &body.data {
        CstStmtData::Compound(statements) => statements,
        other => panic!("expected compound body, got {other:?}"),
    };
    statements
        .iter()
        .filter_map(|statement| match &statement.data {
            CstStmtData::Decl(decl) => match &decl.data {
                CstDeclData::Variable {
                    var_type: Some(ty), ..
                } => Some((decl.name.clone().unwrap_or_default(), (**ty).clone())),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[test]
fn atomic_specifier_keeps_array_value_type() {
    let types = local_types("int main(void) { _Atomic(int[3]) a; return 0; }");
    assert_eq!(types.len(), 1);
    let a = &types[0].1;
    assert!(a.is_atomic_type);
    let value = a.subtype.as_ref().expect("atomic value type");
    assert!(value.is_array);
    assert_eq!(value.array_size, 3);
    assert_eq!(
        value.subtype.as_ref().map(|ty| ty.prim),
        Some(tuzo_cst::TypePrim::Int)
    );
}

#[test]
fn atomic_function_type_keeps_function_declarator_shape() {
    let types = local_types("int main(void) { _Atomic(int (void)) f; return 0; }");
    let function = &types[0].1;
    assert!(function.is_atomic_type);
    let function = function.subtype.as_deref().expect("atomic value type");
    assert!(function.is_function_type);
    assert!(!function.is_fn_ptr);
    assert_eq!(
        function.subtype.as_ref().map(|ty| ty.prim),
        Some(tuzo_cst::TypePrim::Int)
    );
}

#[test]
fn atomic_specifier_and_qualifier_keep_distinct_type_layers() {
    let types = local_types(
        "int main(void) { _Atomic(int) a; int _Atomic b; _Atomic(int *) c; int *_Atomic d; int _Atomic *e; _Atomic(int) *f; return 0; }",
    );
    assert_eq!(types.len(), 6);

    let a = &types[0].1;
    assert!(a.is_atomic_type);
    assert!(!a.is_atomic);
    assert_eq!(
        a.subtype.as_ref().map(|ty| ty.prim),
        Some(tuzo_cst::TypePrim::Int)
    );

    let b = &types[1].1;
    assert!(b.is_atomic);
    assert!(!b.is_atomic_type);
    assert!(!b.is_pointer);

    let c = &types[2].1;
    assert!(c.is_atomic_type);
    assert!(c.subtype.as_ref().is_some_and(|ty| ty.is_pointer));
    assert!(!c.subtype.as_ref().expect("pointer value type").is_atomic);

    let d = &types[3].1;
    assert!(d.is_pointer);
    assert!(d.is_atomic);
    assert!(!d.subtype.as_ref().expect("pointee").is_atomic);

    let e = &types[4].1;
    assert!(e.is_pointer);
    assert!(!e.is_atomic);
    assert!(e.subtype.as_ref().expect("pointee").is_atomic);

    let f = &types[5].1;
    assert!(f.is_pointer);
    let atomic_pointee = f.subtype.as_ref().expect("atomic pointee");
    assert!(atomic_pointee.is_atomic_type);
    assert_eq!(
        atomic_pointee.subtype.as_ref().map(|ty| ty.prim),
        Some(tuzo_cst::TypePrim::Int)
    );
}
