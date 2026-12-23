//! C23 lexical additions (ISO/IEC 9899:2024 6.4.4.2, 6.4.4.4): binary
//! constants, digit separators and UTF-8 character constants carry their
//! values into the CST, and malformed spellings are diagnosed at parse time.
//! Evidence and the clang probe table are in `docs/plans/c23_lexical_evidence.md`.

use cst::{CstDecl, CstDeclData, CstExpr, CstExprData, TypePrim};

fn parse(src: &str, c23: bool) -> (Vec<CstDecl>, bool, Vec<String>) {
    let mut parser = tuzo_parser::Parser::with_dialect(src, c23);
    let unit = parser.parse_translation_unit().expect("translation unit");
    let errors = parser
        .diagnostics()
        .iter()
        .filter(|d| d.severity == cst::Severity::Error)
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
fn binary_constants_and_separators_carry_their_values() {
    let (decls, has_error, errors) = parse(
        "int a = 0b1010; int b = 1'000'000; int c = 0x1'FF; int d = 0b1010'0101;",
        true,
    );
    assert!(!has_error, "{errors:?}");

    for (name, value) in [("a", 10), ("b", 1_000_000), ("c", 511), ("d", 165)] {
        match initializer(&decls, name).data {
            CstExprData::Integer(v) => assert_eq!(v, value, "{name}"),
            ref other => panic!("{name} is not an integer literal: {other:?}"),
        }
    }
}

#[test]
fn separators_carry_the_float_value() {
    let (decls, has_error, errors) = parse("double d = 1'234.5;", true);
    assert!(!has_error, "{errors:?}");
    match initializer(&decls, "d").data {
        CstExprData::Float(v) => assert_eq!(v, 1234.5),
        ref other => panic!("not a float literal: {other:?}"),
    }
}

#[test]
fn long_double_literals_keep_their_type_spelling_and_span() {
    let src = "long double a = 1.000'000000000000000000000000001L; long double b = 0x1.0000000000000000000000001p0l;";
    let (decls, has_error, errors) = parse(src, true);
    assert!(!has_error, "{errors:?}");
    for (name, spelling) in [
        ("a", "1.000'000000000000000000000000001L"),
        ("b", "0x1.0000000000000000000000001p0l"),
    ] {
        let init = initializer(&decls, name);
        assert_eq!((init.line, init.end_line), (1, 1));
        assert_eq!(
            &src[(init.col - 1) as usize..(init.end_col - 1) as usize],
            spelling
        );
        let ty = init.expr_type.as_ref().expect("long double type");
        assert_eq!(ty.prim, TypePrim::Double);
        assert!(ty.is_long_double && !ty.is_complex);
        match &init.data {
            CstExprData::FloatRaw(raw) => assert_eq!(*raw, spelling.replace('\'', "")),
            other => panic!("not a raw float literal: {other:?}"),
        }
    }
}

#[test]
fn imaginary_literal_keeps_its_spelling_without_separators() {
    let (decls, has_error, errors) = parse("double z = 1'000.0i;", true);
    assert!(!has_error, "{errors:?}");
    match &initializer(&decls, "z").data {
        CstExprData::FloatRaw(raw) => assert_eq!(raw, "1000.0i"),
        other => panic!("not a raw float literal: {other:?}"),
    }
}

#[test]
fn u8_character_constant_is_typed_unsigned_char() {
    let (decls, has_error, errors) = parse("char c = u8'a';", true);
    assert!(!has_error, "{errors:?}");
    let init = initializer(&decls, "c");
    match init.data {
        CstExprData::Char(v) => assert_eq!(v, 97),
        ref other => panic!("not a character constant: {other:?}"),
    }
    let ty = init.expr_type.as_ref().expect("u8 constant keeps its type");
    assert_eq!(ty.prim, TypePrim::Char);
    assert!(ty.is_unsigned, "u8 constants have type char8_t");
}

#[test]
fn malformed_c23_literals_are_diagnosed() {
    for literal in ["0b102", "0b", "1''000", "08", "0x'FF", "1.'5"] {
        let src = format!("int x = {literal};");
        let (_, has_error, errors) = parse(&src, true);
        assert!(has_error, "{literal} must be rejected");
        assert!(
            errors.iter().any(|m| m.contains("invalid numeric literal")),
            "{literal}: {errors:?}"
        );
    }

    for literal in ["u8'ab'", "u8''"] {
        let src = format!("int x = {literal};");
        let (_, has_error, errors) = parse(&src, true);
        assert!(has_error, "{literal} must be rejected");
        assert!(
            errors
                .iter()
                .any(|m| m.contains("invalid character constant")),
            "{literal}: {errors:?}"
        );
    }
}

#[test]
fn c23_literals_need_the_c23_dialect() {
    for src in ["int a = 0b1010;", "int a = 1'000;", "char c = u8'a';"] {
        let (_, has_error, _) = parse(src, false);
        assert!(has_error, "the C17 dialect must reject: {src}");
    }
}
