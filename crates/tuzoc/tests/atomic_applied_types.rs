//! C11 `_Atomic` applied-type constraints, mirroring Clang's
//! `Sema::BuildAtomicType` disallowed-type list (array / qualified / atomic
//! / incomplete). `Pipeline::analyze` is safe here: it never runs codegen,
//! whose class metadata table is a process-global OnceLock.

use tuzoc::pipeline::Pipeline;

fn errors(src: &str) -> Vec<String> {
    Pipeline::new()
        .analyze(src, "atomic.tuzo")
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
fn atomic_wrapper_rejects_arrays() {
    assert_rejected("_Atomic(int[3]) a;", "array type 'int[3]'");
    assert_rejected("typedef int A3[3]; _Atomic(A3) a;", "array type 'A3'");
    assert_rejected("typedef _Atomic(int[3]) A;", "array type 'int[3]'");
    assert_rejected(
        "int main(void) { _Atomic(int[3]) a; return 0; }",
        "array type 'int[3]'",
    );
}

#[test]
fn atomic_wrapper_rejects_qualified_types() {
    assert_rejected("_Atomic(const int) a;", "qualified type 'const int'");
    assert_rejected("_Atomic(volatile int) a;", "qualified type 'volatile int'");
    assert_rejected(
        "typedef const int CI; _Atomic(CI) a;",
        "qualified type 'CI'",
    );
    assert_rejected("_Atomic(int * const) a;", "qualified type 'int * const'");
    assert_rejected(
        "typedef int *const CP; _Atomic(CP) a;",
        "qualified type 'CP'",
    );
}

#[test]
fn atomic_wrapper_rejects_atomic_types() {
    assert_rejected("_Atomic(_Atomic(int)) a;", "atomic type '_Atomic(int)'");
    assert_rejected("_Atomic(int * _Atomic) a;", "atomic type 'int * _Atomic'");
    assert_rejected("typedef int _Atomic IA; _Atomic(IA) a;", "atomic type 'IA'");
}

#[test]
fn atomic_wrapper_rejects_incomplete_types() {
    assert_rejected("_Atomic(void) v;", "incomplete type 'void'");
    assert_rejected("_Atomic(const void) v;", "incomplete type 'const void'");
    assert_rejected(
        "struct S; _Atomic(struct S) s;",
        "incomplete type 'struct S'",
    );
    assert_rejected(
        "struct S; typedef struct S SA; _Atomic(SA) s;",
        "incomplete type 'SA'",
    );
}

#[test]
fn atomic_qualifier_strips_cv_but_not_arrays_or_incompleteness() {
    // BuildQualifiedType strips the base's const/volatile before
    // BuildAtomicType, so a qualified ALIAS is legal as a qualifier.
    assert_accepted("typedef const int CI; CI _Atomic ok;");
    assert_accepted("typedef int _Atomic AI; AI _Atomic ok;");
    // Arrays and incomplete aggregates stay rejected.
    assert_rejected("typedef int A3[3]; A3 _Atomic a;", "array type 'A3'");
    assert_rejected(
        "struct S; struct S _Atomic s;",
        "incomplete type 'struct S'",
    );
}

#[test]
fn atomic_wrapper_rejects_function_types() {
    assert_rejected("_Atomic(int (void)) f;", "function type 'int (void)'");
}

#[test]
fn atomic_accepts_pointers_and_arrays_of_atomic_values() {
    assert_accepted(
        "\
_Atomic(int) *p;
int _Atomic *q;
int *_Atomic r;
const _Atomic(int) ca = 1;
_Atomic(int) arr[3];
int _Atomic a[3];
_Atomic(int *) c;
_Atomic(int _Atomic *) e;
_Atomic(int (*)(void)) fp;
_Atomic(float _Complex) cx;
typedef int T;
_Atomic(T) ta = 2;
",
    );
}
