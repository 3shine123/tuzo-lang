//! Regression: an array declarator's DIMENSIONS and SIZE must behave the same in
//! every declaration position.
//!
//! Ivar declarations used to be parsed by a hand-rolled single-dimension routine
//! that accepted only an integer literal or a bare identifier, so two shapes of
//! legal C failed to parse:
//!
//! ```text
//! @interface S : NPObject { int m[4][3]; }        // "expected ';' after ivar"
//! @interface S : NPObject { int b[(4 * 2 + 1)]; } // "expected ']'"
//! ```
//!
//! The shared `parse_array_bound()` keeps the source text for C codegen and the
//! expression tree for TUIR constant evaluation.
//!
//! The end-to-end runtime check (sizeof + element read-back for ivar, struct
//! field and local arrays, plus the generated-C spelling) lives in
//! tests/golden/53_array_dims/.

use cst::{CstDeclData, CstType};
use tuzo_parser::Parser;

/// Dimensions in **C declaration order** — `int m[4][3]` → `[4, 3]`.
///
/// The CST nests them the other way round: each `[n]` written in the source
/// becomes a NEW node whose `subtype` is the type built so far, and codegen
/// (`cst_type_to_c_str`) formats the subtype first and appends the current
/// node's own size. So the ROOT node holds the RIGHTMOST dimension and walking
/// `subtype` heads left, toward the element type. That convention is shared by
/// the declarator, struct-field and ivar paths alike; reversing the chain
/// recovers the order a C programmer reads.
fn c_dims(t: &CstType) -> Vec<i32> {
    let mut out = Vec::new();
    let mut cur = Some(t);
    while let Some(n) = cur {
        if !n.is_array {
            break;
        }
        out.push(n.array_size);
        cur = n.subtype.as_deref();
    }
    out.reverse();
    out
}

/// The element type at the bottom of the array chain.
fn base_type(t: &CstType) -> &CstType {
    let mut cur = t;
    while let Some(next) = cur.subtype.as_deref() {
        if !next.is_array && next.subtype.is_none() {
            return next;
        }
        cur = next;
    }
    cur
}

/// Parse `src` and return the type of the named ivar of its (single) class.
fn ivar_type(src: &str, want: &str) -> CstType {
    let mut p = Parser::new(src);
    let unit = p.parse_translation_unit().expect("parse");
    for d in &unit.decls {
        if let CstDeclData::Class { ivars, .. } = &d.data {
            for v in ivars {
                if v.name.as_deref() == Some(want) {
                    if let CstDeclData::Ivar {
                        ivar_type: Some(t), ..
                    } = &v.data
                    {
                        return (**t).clone();
                    }
                }
            }
        }
    }
    panic!("ivar `{want}` not found in parsed unit");
}

fn class_with(body: &str) -> String {
    format!("@interface S : NPObject {{\n{body}\n}}\n@end\n")
}

/// `int m[4][3];` used to die at the second `[` with "expected ';' after ivar".
#[test]
fn ivar_array_keeps_both_dimensions_in_c_order() {
    let t = ivar_type(&class_with("    int m[4][3];"), "m");
    assert!(t.is_array, "an ivar array is still an array");
    assert_eq!(
        c_dims(&t),
        vec![4, 3],
        "dimensions outermost-first, as written"
    );
    assert!(!base_type(&t).is_array, "exactly two dimensions");
}

#[test]
fn ivar_array_nests_three_dimensions() {
    let t = ivar_type(&class_with("    int h[4][3][2];"), "h");
    assert_eq!(c_dims(&t), vec![4, 3, 2], "all three dimensions, in order");
    assert!(!base_type(&t).is_array, "exactly three dimensions");
}

/// `int b[(4 * 2 + 1)];` used to die at the first `[` with "expected ']'".
#[test]
fn ivar_array_size_keeps_a_constant_expression_as_source_text() {
    let t = ivar_type(&class_with("    int b[(4 * 2 + 1)];"), "b");
    assert!(t.is_array, "an expression size is still an array");
    assert_eq!(
        t.array_size, 0,
        "an unfolded expression has no literal extent"
    );
    assert_eq!(
        t.array_size_name.as_deref(),
        Some("(4 * 2 + 1)"),
        "source text is kept so codegen emits it verbatim and C folds it"
    );
}

#[test]
fn ivar_array_size_keeps_a_bare_name() {
    let t = ivar_type(&class_with("    int c[MAX_CHILDREN];"), "c");
    assert_eq!(t.array_size, 0, "a symbolic size has no literal extent");
    assert_eq!(t.array_size_name.as_deref(), Some("MAX_CHILDREN"));
}

/// The two fixes have to work TOGETHER: an expression dimension followed by a
/// literal one is exactly `int b[EXPR][N];`, the shape the maze example needed.
#[test]
fn ivar_expression_size_nests_with_a_second_dimension() {
    let t = ivar_type(&class_with("    int b[(4 * 2 + 1)][4];"), "b");
    assert_eq!(t.array_size, 4, "root holds the rightmost dimension");
    let first = t.subtype.as_deref().expect("first dimension");
    assert!(first.is_array, "the first dimension is an array too");
    assert_eq!(first.array_size, 0, "it is an expression, not a literal");
    assert_eq!(first.array_size_name.as_deref(), Some("(4 * 2 + 1)"));
    assert!(first.array_bound.is_some());
    assert!(!base_type(&t).is_array, "exactly two dimensions");
}

#[test]
fn property_array_preserves_each_bound_expression() {
    let mut parser =
        Parser::new("@interface S : NPObject\n@property int values[(2 + 2)][(1 + 2)];\n@end\n");
    let unit = parser.parse_translation_unit().expect("parse");
    let CstDeclData::Class { properties, .. } = &unit.decls[0].data else {
        panic!("expected class declaration");
    };
    let CstDeclData::Property {
        prop_type: Some(ty),
        ..
    } = &properties[0].data
    else {
        panic!("expected typed property");
    };
    let first = ty.subtype.as_deref().expect("first dimension");
    assert_eq!(ty.array_size_name.as_deref(), Some("(1 + 2)"));
    assert_eq!(first.array_size_name.as_deref(), Some("(2 + 2)"));
    assert!(ty.array_bound.is_some());
    assert!(first.array_bound.is_some());
}
