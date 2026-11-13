//! C99 `restrict` placement rules, mirroring Clang: only pointer types may be
//! restrict-qualified, and a pointer to a function type may not be.

use tuzoc::pipeline::Pipeline;

fn errors(src: &str) -> Vec<String> {
    Pipeline::new()
        .analyze(src, "restrict.tuzo")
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
fn restrict_accepts_pointer_forms() {
    assert_accepted(
        "\
int *restrict p;
void *restrict vp;
int *const restrict cp;
int *restrict *pp;
typedef int *IP;
IP restrict ip;
void f(int *restrict dst, int *restrict src);
",
    );
}

#[test]
fn restrict_rejects_non_pointer_positions() {
    assert_rejected(
        "int restrict x;",
        "restrict requires a pointer ('int' is invalid)",
    );
    assert_rejected(
        "int restrict *p;",
        "restrict requires a pointer ('int' is invalid)",
    );
    assert_rejected(
        "typedef int IA[3]; void g(IA restrict a);",
        "restrict requires a pointer ('IA' is invalid)",
    );
}

#[test]
fn restrict_rejects_function_pointers() {
    assert_rejected(
        "int (*restrict fp)(void);",
        "pointer to function type 'int (void)' may not be 'restrict' qualified",
    );
}

#[test]
fn atomic_wrapper_treats_restrict_as_a_qualifier() {
    assert_rejected(
        "_Atomic(int *restrict) q;",
        "_Atomic cannot be applied to qualified type 'int * restrict'",
    );
}

#[test]
fn restrict_accepts_array_parameter_declarators() {
    assert_accepted(
        "\
void f1(int a[restrict]);
void f2(int a[restrict 3]);
void f3(int a[static restrict 3]);
void f4(int a[restrict static 3]);
void f5(int a[restrict][3]);
void f6(int a[const restrict 3]);
void f7(int a[restrict *]);
void f8(int a[const 3][4]);
void f9(int [restrict]);
",
    );
}

#[test]
fn restrict_array_declarators_are_rejected_outside_prototypes() {
    let message = "type qualifier used in array declarator outside of function prototype";
    assert_rejected("int g[restrict];", message);
    assert_rejected("int g[const];", message);
    assert_rejected("typedef int T[restrict];", message);
    assert_rejected("struct S { int f[restrict]; };", message);
    assert_rejected("void h(void) { int l[restrict]; }", message);
    assert_rejected(
        "int g[static 3];",
        "'static' used in array declarator outside of function prototype",
    );
}

#[test]
fn restrict_array_qualifiers_are_rejected_on_inner_brackets() {
    assert_rejected(
        "void h(int a[3][restrict 4]);",
        "type qualifier used in non-outermost array type derivation",
    );
    assert_rejected(
        "void h(int a[3][static 4]);",
        "'static' used in non-outermost array type derivation",
    );
}
