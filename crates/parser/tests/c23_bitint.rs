//! C23 `_BitInt(N)` (ISO/IEC 9899:2024 6.7.3.1): the keyword is part of the
//! opt-in C23 dialect only, the width is an integer constant expression, and
//! each width is its own type. Diagnostics follow the standard constraints
//! (unsigned N >= 1, signed N >= 2, N <= BITINT_MAXWIDTH). Evidence and the
//! target-limit table are in `docs/plans/c23_bitint_evidence.md`.

use tuzo_cst::{CstDecl, CstDeclData, CstType};

fn parse_c23(src: &str) -> Vec<CstDecl> {
    let mut parser = tuzo_parser::Parser::with_dialect(src, true);
    let unit = parser.parse_translation_unit().expect("translation unit");
    assert!(!parser.has_error(), "{}", parser.last_error());
    unit.decls
}

fn parse_errors(src: &str) -> Vec<String> {
    let mut parser = tuzo_parser::Parser::with_dialect(src, true);
    let _ = parser.parse_translation_unit();
    assert!(parser.has_error());
    parser
        .diagnostics()
        .iter()
        .map(|d| d.message.clone())
        .collect()
}

fn variable_type<'a>(decls: &'a [CstDecl], name: &str) -> &'a CstType {
    for decl in decls {
        if let CstDeclData::Variable {
            var_type: Some(ty), ..
        } = &decl.data
        {
            if decl.name.as_deref() == Some(name) {
                return ty;
            }
        }
    }
    panic!("no variable {name} in {decls:?}");
}

#[test]
fn width_and_signedness_are_recorded() {
    let decls = parse_c23("_BitInt(17) a; unsigned _BitInt(9) b; _BitInt(9) unsigned c;");
    let a = variable_type(&decls, "a");
    assert!(a.is_bitint);
    assert_eq!(a.bitint_width, Some(17));
    assert_eq!(a.bitint_width_text.as_deref(), Some("17"));
    assert!(!a.is_unsigned);
    assert_eq!(a.prim, tuzo_cst::TypePrim::Int);

    for name in ["b", "c"] {
        let ty = variable_type(&decls, name);
        assert!(ty.is_bitint, "{name}");
        assert!(ty.is_unsigned, "{name} must be unsigned");
        assert_eq!(ty.bitint_width, Some(9), "{name}");
    }
}

#[test]
fn width_may_be_a_constant_expression() {
    let decls = parse_c23("enum { W = 12 }; _BitInt(W) a; _BitInt(8 + 9) b;");
    let a = variable_type(&decls, "a");
    assert_eq!(a.bitint_width, Some(12), "enum constant width must fold");
    let b = variable_type(&decls, "b");
    assert_eq!(b.bitint_width, Some(17));
    assert_eq!(b.bitint_width_text.as_deref(), Some("8 + 9"));
}

#[test]
fn width_needing_layout_is_kept_as_text() {
    let decls = parse_c23("struct S { char c; }; _BitInt(sizeof(struct S) * 8) a;");
    let a = variable_type(&decls, "a");
    assert!(a.is_bitint);
    assert_eq!(a.bitint_width, None);
    assert_eq!(
        a.bitint_width_text.as_deref(),
        Some("sizeof(struct S) * 8"),
        "unfolded widths keep their spelling for re-emission"
    );
}

#[test]
fn unsigned_one_bit_is_legal_signed_one_bit_is_not() {
    assert!(parse_errors("_BitInt(1) a;")
        .iter()
        .any(|m| m.contains("at least 2")));
    assert!(parse_errors("_BitInt(0) a;")
        .iter()
        .any(|m| m.contains("at least 2")));
    let decls = parse_c23("unsigned _BitInt(1) a;");
    assert_eq!(variable_type(&decls, "a").bitint_width, Some(1));
}

#[test]
fn width_must_be_an_integer_constant_expression() {
    let errors = parse_errors("void f(void) { int n = 8; _BitInt(n) x; }");
    assert!(
        errors
            .iter()
            .any(|m| m.contains("integer constant expression")),
        "{errors:?}"
    );
}

#[test]
fn bitint_cannot_combine_with_other_type_specifiers() {
    for src in [
        "int _BitInt(8) a;",
        "_BitInt(8) long a;",
        "_BitInt(8) char a;",
        "signed char _BitInt(8) a;",
    ] {
        let errors = parse_errors(src);
        assert!(
            errors.iter().any(|m| m.contains("cannot combine")),
            "{src}: {errors:?}"
        );
    }
}

#[test]
fn target_maximum_is_enforced() {
    let errors = parse_errors("_BitInt(129) a;");
    assert!(
        errors.iter().any(|m| m.contains("BITINT_MAXWIDTH (128)")),
        "{errors:?}"
    );

    // On a target whose BITINT_MAXWIDTH admits the width, the front end still
    // refuses to lay it out (modeled range is N <= 128).
    let mut parser = tuzo_parser::Parser::with_dialect("_BitInt(129) a;", true);
    parser.set_bitint_max_width(8_388_608);
    let _ = parser.parse_translation_unit();
    let messages: Vec<String> = parser
        .diagnostics()
        .iter()
        .map(|d| d.message.clone())
        .collect();
    assert!(
        messages.iter().any(|m| m.contains("not modeled")),
        "{messages:?}"
    );
}

#[test]
fn default_dialect_keeps_bitint_an_identifier() {
    let mut parser = tuzo_parser::Parser::new("int _BitInt = 3;");
    let unit = parser.parse_translation_unit().expect("translation unit");
    assert!(!parser.has_error(), "{}", parser.last_error());
    let decl = &unit.decls[0];
    assert_eq!(decl.name.as_deref(), Some("_BitInt"));
    let CstDeclData::Variable {
        var_type: Some(ty), ..
    } = &decl.data
    else {
        panic!("expected a variable: {:?}", decl.data);
    };
    assert!(!ty.is_bitint);
}
