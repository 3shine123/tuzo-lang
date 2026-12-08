//! C11 `_Alignas` alignment specifiers and the standard `_Alignof` spelling,
//! mirroring Clang: alignment may be written before/after the base type and on
//! struct fields, but not on typedefs, functions, parameters, or bit-fields.

use tuzoc::pipeline::Pipeline;

fn errors(src: &str) -> Vec<String> {
    Pipeline::new()
        .analyze(src, "alignas.tuzo")
        .into_iter()
        .filter(|d| d.severity == cst::Severity::Error)
        .map(|d| d.message)
        .collect()
}

fn assert_rejected(src: &str, needle: &str) {
    let messages = errors(src);
    assert!(
        messages.iter().any(|m| m.contains(needle)),
        "expected a diagnostic containing {needle:?}, got {messages:?}",
    );
}

fn assert_accepted(src: &str) {
    let messages = errors(src);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn alignas_accepts_specifier_placements() {
    assert_accepted(
        "\
_Alignas(16) int a;
int _Alignas(16) b;
static _Alignas(16) int c;
_Alignas(double) double d;
_Alignas(0) int zero;
",
    );
}

#[test]
fn alignas_rejects_invalid_constant_alignments() {
    assert_rejected("_Alignas(1) int x;", "less than minimum alignment");
    assert_rejected("_Alignas(3) int x;", "not a power of 2");
    assert_rejected("_Alignas(-2) int x;", "positive power of 2");
}

#[test]
fn alignas_checks_field_natural_alignment() {
    assert_rejected(
        "struct S { _Alignas(1) int x; };",
        "less than minimum alignment",
    );
}

#[test]
fn alignas_evaluates_integer_constant_expressions() {
    assert_accepted("_Alignas(2 + 2) int x;");
    assert_rejected("_Alignas(2 + 1) int x;", "not a power of 2");
    assert_rejected("_Alignas(1 << 1) int x;", "less than minimum alignment");
}

#[test]
fn alignas_resolves_enum_and_typename_operands() {
    assert_accepted("enum A { Align = 4 }; _Alignas(Align) int x;");
    assert_rejected(
        "typedef char C; _Alignas(C) int x;",
        "less than minimum alignment",
    );
}

#[test]
fn alignas_accepts_typedef_alignment_and_zero() {
    assert_accepted("typedef int I; _Alignas(4) I x; _Alignas(0) int y;");
}

#[test]
fn alignas_accepts_struct_fields_and_comma_declarators() {
    assert_accepted(
        "\
struct S { _Alignas(8) char c; int _Alignas(16) d; };
_Alignas(8) int a, b;
",
    );
}

#[test]
fn alignof_accepts_the_standard_spelling() {
    assert_accepted("int f(void) { return (int)sizeof(_Alignof(int)); }");
}

#[test]
fn c23_unprefixed_alignas_and_alignof_are_keywords() {
    assert_accepted("alignas(16) int a; int f(void) { return (int)alignof(double); }");
    assert_rejected("alignas(3) int x;", "not a power of 2");
}

#[test]
fn alignas_rejects_typedefs_and_functions() {
    assert_rejected(
        "_Alignas(8) typedef int T;",
        "only applies to variables and fields",
    );
    assert_rejected(
        "_Alignas(8) int f(void) { return 0; }",
        "only applies to variables and fields",
    );
}

#[test]
fn alignas_rejects_parameters_and_bitfields() {
    assert_rejected("void g(_Alignas(8) int x) {}", "function parameter");
    assert_rejected("struct B { _Alignas(8) int x : 3; };", "bit-field");
}

#[test]
fn alignas_rejects_register_variables() {
    assert_rejected(
        "register _Alignas(16) int x;",
        "cannot be applied to a register variable",
    );
    assert_rejected(
        "void f(void) { _Alignas(16) register int x; }",
        "cannot be applied to a register variable",
    );
}

#[test]
fn register_does_not_reject_following_aligned_declaration() {
    assert_accepted("void f(void) { register int x; _Alignas(16) int y; }");
}

#[test]
fn alignas_provenance_is_not_emitted_as_an_attribute() {
    let mut pipeline = Pipeline::new();
    let c = pipeline
        .transpile(
            "_Alignas(16) int x; int main(void) { return 0; }",
            "alignas.tuzo",
        )
        .expect("transpile");
    assert!(c.contains("__attribute__((aligned(16)))"), "{c}");
    assert!(!c.contains("__tuzo_alignas"), "{c}");
}
