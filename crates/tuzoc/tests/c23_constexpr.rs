//! C23 `constexpr` and `typeof_unqual` survive the whole pipeline: the
//! specifier is re-emitted (the C backend is compiled as C23 whenever
//! `-std=c23` is active) and the constraints are reported through analysis.
//!
//! Codegen's method metadata is a process-global `OnceLock`, so the emission
//! fixture is transpiled once.

use tuzoc::pipeline::Pipeline;

fn c23_pipeline() -> Pipeline {
    let mut pipeline = Pipeline::new();
    pipeline.c23 = true;
    pipeline
}

fn c23_errors(src: &str) -> Vec<String> {
    c23_pipeline()
        .analyze(src, "c23_constexpr.tuzo")
        .into_iter()
        .filter(|d| d.severity == cst::Severity::Error)
        .map(|d| d.message)
        .collect()
}

#[test]
fn constexpr_and_typeof_unqual_survive_into_c() {
    let src = "\
constexpr int n = 3;
constexpr const char *p = 0;
constexpr int arr[3] = { 1, 2, 3 };
int main(void) {
    static constexpr int s = 4;
    constexpr int local = n + 1;
    typeof_unqual(const int) t = 7;
    int matrix[2][3] = {{0}};
    typeof_unqual(matrix[0][0]) element = 8;
    typeof_unqual(matrix[0][0]) elements[2] = {9, 10};
    return s + local + t + arr[0] + (p == 0) + element + elements[0];
}
";
    let c = c23_pipeline()
        .transpile(src, "c23_constexpr.tuzo")
        .expect("transpile");

    assert!(
        c.contains("constexpr int n = 3;"),
        "file-scope constexpr lost its specifier:\n{c}"
    );
    assert!(
        c.contains("constexpr const char * p = 0;"),
        "explicit const must stay on the pointee:\n{c}"
    );
    assert!(
        c.contains("constexpr int arr[3] = { 1, 2, 3 };"),
        "aggregate constexpr lost its specifier:\n{c}"
    );
    assert!(
        c.contains("static constexpr int s = 4;"),
        "static local lost its constexpr specifier:\n{c}"
    );
    assert!(
        c.contains("typeof_unqual(const int) t = 7;"),
        "typeof_unqual must reach the C23 backend verbatim:\n{c}"
    );
    assert!(
        c.contains("typeof_unqual(matrix[0][0]) element = 8;"),
        "{c}"
    );
    assert!(c.contains("typeof_unqual(matrix[0][0]) elements[2]"), "{c}");
    assert!(
        !c.contains("constexpr constexpr"),
        "the specifier was duplicated:\n{c}"
    );
}

#[test]
fn constraints_are_reported_through_analysis() {
    let cases = [
        (
            "constexpr int x;",
            "must be initialized by a constant expression",
        ),
        (
            "void f(void) { int n = 1; constexpr int x = n; }",
            "must be initialized by a constant expression",
        ),
        ("constexpr int *p = 1;", "pointer initializer is not null"),
        (
            "extern constexpr int g = 1;",
            "cannot combine 'constexpr' with 'extern'",
        ),
        (
            "constexpr _Thread_local int g = 1;",
            "cannot combine 'constexpr' with '_Thread_local'",
        ),
        (
            "constexpr volatile int v = 1;",
            "cannot be volatile-qualified",
        ),
        (
            "constexpr int f(void);",
            "only be used in variable declarations",
        ),
        (
            "void f(constexpr int x) {}",
            "function parameter cannot be constexpr",
        ),
        (
            "struct S { constexpr int x; };",
            "type name does not allow constexpr specifier",
        ),
        ("typedef constexpr int T;", "typedef cannot be constexpr"),
    ];
    for (src, needle) in cases {
        let errors = c23_errors(src);
        assert!(
            errors.iter().any(|m| m.contains(needle)),
            "{src}: {errors:?}"
        );
    }
}

#[test]
fn valid_declarations_produce_no_errors() {
    let errors = c23_errors(
        "\
constexpr int n = 3;
constexpr int *a = 0;
constexpr int *b = nullptr;
constexpr char c = 'A';
constexpr unsigned long s = sizeof(int);
int main(void) {
    constexpr int local = n + 1;
    typeof_unqual(const int) t = local;
    return t;
}
",
    );
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn c17_dialect_keeps_c23_spellings_as_identifiers() {
    let mut pipeline = Pipeline::new();
    pipeline.c23 = false;
    let errors = pipeline
        .analyze(
            "int main(void) { int constexpr = 3; int typeof_unqual = 4; return constexpr + typeof_unqual; }",
            "c17.tuzo",
        )
        .into_iter()
        .filter(|d| d.severity == cst::Severity::Error)
        .map(|d| d.message)
        .collect::<Vec<_>>();
    assert!(
        errors.is_empty(),
        "`constexpr` / `typeof_unqual` must be ordinary identifiers under -std=c17: {errors:?}"
    );
}

#[test]
fn the_default_dialect_is_c23() {
    let mut pipeline = Pipeline::new();
    assert!(
        pipeline.c23,
        "Pipeline::new must default to the C23 dialect"
    );
    let errors = pipeline
        .analyze(
            "constexpr int n = 3;\nint main(void) { typeof_unqual(const int) t = n; return t; }",
            "default.tuzo",
        )
        .into_iter()
        .filter(|d| d.severity == cst::Severity::Error)
        .map(|d| d.message)
        .collect::<Vec<_>>();
    assert!(
        errors.is_empty(),
        "the default dialect must accept C23-only spellings: {errors:?}"
    );
}
