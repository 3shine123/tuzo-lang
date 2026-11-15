//! C23 fixed underlying type for enumerations (ISO/IEC 9899:2024 6.7.3.3):
//! `enum E : type-specifier-list { ... }` / `enum E : type-specifier-list;`.
//! The parser preserves the underlying type plus its source span; whether the
//! spelling names a legal integer type is the checker's decision. Evidence and
//! the clang probe table are in `docs/plans/c23_enum_evidence.md`.

use tuzo_cst::{CstDecl, CstDeclData, TagKind};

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

fn enum_decl<'a>(decls: &'a [CstDecl], name: &str) -> &'a CstDecl {
    decls
        .iter()
        .find(|d| d.name.as_deref() == Some(name) && matches!(d.data, CstDeclData::Enum { .. }))
        .unwrap_or_else(|| panic!("no enum {name} in {decls:?}"))
}

#[test]
fn fixed_underlying_type_is_preserved_with_its_span() {
    let (decls, has_error, errors) = parse("enum E : unsigned char { A = 1, B = 255 };", true);
    assert!(!has_error, "{errors:?}");
    let decl = enum_decl(&decls, "E");
    match &decl.data {
        CstDeclData::Enum {
            members,
            underlying,
            underlying_line,
            underlying_col,
            underlying_end_line,
            underlying_end_col,
            ..
        } => {
            assert_eq!(members, &["A".to_string(), "B".to_string()]);
            let ut = underlying.as_deref().expect("underlying type");
            assert_eq!(ut.tag, TagKind::None, "a primitive carries no tag keyword");
            assert_eq!(ut.prim, tuzo_cst::TypePrim::Char);
            assert!(ut.is_unsigned);
            assert_eq!((*underlying_line, *underlying_col), (1, 10));
            assert_eq!(*underlying_end_line, 1);
            assert!(*underlying_end_col >= *underlying_col);
        }
        other => panic!("not an enum: {other:?}"),
    }
}

#[test]
fn forward_declaration_carries_the_underlying_type_and_no_members() {
    let (decls, has_error, errors) = parse("enum E : short;\nenum E : short { A = 1 };", true);
    assert!(!has_error, "{errors:?}");
    assert_eq!(decls.len(), 2);
    match &decls[0].data {
        CstDeclData::Enum {
            members,
            underlying,
            ..
        } => {
            assert!(members.is_empty());
            let ut = underlying.as_deref().expect("underlying type");
            assert_eq!(ut.prim, tuzo_cst::TypePrim::Short);
        }
        other => panic!("not an enum: {other:?}"),
    }
}

#[test]
fn anonymous_fixed_enum_keeps_its_body() {
    let (decls, has_error, errors) = parse("enum : int { A = 3 };", true);
    assert!(!has_error, "{errors:?}");
    assert!(decls[0].name.is_none());
    match &decls[0].data {
        CstDeclData::Enum {
            members,
            underlying,
            ..
        } => {
            assert_eq!(members, &["A".to_string()]);
            assert!(underlying.is_some());
        }
        other => panic!("not an enum: {other:?}"),
    }
}

#[test]
fn typedef_spelling_and_applied_atomic_form_parse() {
    let (decls, has_error, errors) =
        parse("typedef unsigned char uc;\nenum E : uc { A = 255 };", true);
    assert!(!has_error, "{errors:?}");
    let decl = enum_decl(&decls, "E");
    match &decl.data {
        CstDeclData::Enum { underlying, .. } => {
            let ut = underlying.as_deref().expect("underlying type");
            assert_eq!(ut.name.as_deref(), Some("uc"));
        }
        other => panic!("not an enum: {other:?}"),
    }

    let (decls, has_error, errors) = parse("enum A : _Atomic(short) { X = 1 };", true);
    assert!(!has_error, "{errors:?}");
    let decl = enum_decl(&decls, "A");
    match &decl.data {
        CstDeclData::Enum { underlying, .. } => {
            let ut = underlying.as_deref().expect("underlying type");
            assert!(ut.is_atomic_type, "applied _Atomic must survive parsing");
        }
        other => panic!("not an enum: {other:?}"),
    }
}

#[test]
fn trailing_declarator_after_a_fixed_body_is_rejected() {
    let (_decls, has_error, errors) = parse("enum E : int x;", true);
    assert!(has_error);
    assert!(
        errors.iter().any(|m| m
            == "non-defining declaration of enumeration with a fixed underlying type is only permitted as a standalone declaration; missing list of enumerators?"),
        "{errors:?}"
    );
}

#[test]
fn default_dialect_reports_the_c23_requirement() {
    let (_decls, has_error, errors) = parse("enum E : unsigned char { A = 1 };", false);
    assert!(has_error);
    assert!(
        errors
            .iter()
            .any(|m| m.contains("fixed underlying type are a C23 extension")),
        "{errors:?}"
    );
    // Recovery leaves nothing behind: the trailing function is still parsed.
    let (decls, _has_error, errors) = parse(
        "enum E : unsigned char { A = 1 };\nint main(void) { return 0; }\n",
        false,
    );
    assert!(
        errors
            .iter()
            .any(|m| m.contains("fixed underlying type are a C23 extension")),
        "{errors:?}"
    );
    assert!(
        decls.iter().any(|d| d.name.as_deref() == Some("main")),
        "the declaration after the rejected enum must still parse: {decls:?}"
    );
}

#[test]
fn plain_enums_are_untouched_in_both_dialects() {
    for c23 in [false, true] {
        let (decls, has_error, errors) = parse("enum E { A = 1, B };", c23);
        assert!(!has_error, "c23={c23}: {errors:?}");
        let decl = enum_decl(&decls, "E");
        match &decl.data {
            CstDeclData::Enum {
                members,
                underlying,
                ..
            } => {
                assert_eq!(members.len(), 2);
                assert!(underlying.is_none());
            }
            other => panic!("not an enum: {other:?}"),
        }
    }
}
