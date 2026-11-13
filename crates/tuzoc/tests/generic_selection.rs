//! C11 `_Generic` generic selection (§6.5.1): parsed structurally, carried
//! through the AST, and emitted for the C compiler to resolve. Mirrors the
//! Clang diagnostics for duplicate associations.

use tuzoc::pipeline::Pipeline;

fn errors(src: &str) -> Vec<String> {
    Pipeline::new()
        .analyze(src, "generic.tuzo")
        .into_iter()
        .filter(|d| d.severity == tuzo_cst::Severity::Error)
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
fn generic_selection_accepts_scalar_and_default_associations() {
    assert_accepted("int f(int x) { return _Generic(x, int: 1, long: 2, default: 3); }");
}

#[test]
fn generic_selection_accepts_struct_pointer_and_function_pointer_types() {
    assert_accepted(
        "\
struct S { int a; };
int twice(int x) { return x * 2; }
int f(struct S s, int *p, int (*fp)(int)) {
    return _Generic(s, struct S: 1, default: 0)
         + _Generic(p, int *: 1, const char *: 2, default: 3)
         + _Generic(fp, int (*)(int): 1, default: 0);
}
",
    );
}

#[test]
fn generic_selection_rejects_duplicate_default() {
    assert_rejected(
        "int f(int x) { return _Generic(x, int: 1, default: 2, default: 3); }",
        "duplicate default generic association",
    );
}

#[test]
fn generic_selection_rejects_duplicate_type_association() {
    assert_rejected(
        "int f(int x) { return _Generic(x, int: 1, int: 2, default: 3); }",
        "compatible with previously specified type",
    );
}
