//! C23 `nullptr` through the whole pipeline: the constant keeps its own type
//! (`nullptr_t`) for conversion checking and lowers to a C17 null pointer
//! constant. `_Generic` selections it controls are resolved by tuzoc, because
//! the C17 backend cannot name `nullptr_t`.
//!
//! Evidence and the clang probe table are in
//! `docs/plans/c23_nullptr_evidence.md`.

use std::process::Command;

use tuzoc::pipeline::Pipeline;

fn c23_pipeline() -> Pipeline {
    let mut pipeline = Pipeline::new();
    pipeline.c23 = true;
    pipeline
}

fn c23_errors(src: &str) -> Vec<String> {
    c23_pipeline()
        .analyze(src, "c23_nullptr.tuzo")
        .into_iter()
        .filter(|d| d.severity == cst::Severity::Error)
        .map(|d| d.message)
        .collect()
}

/// Codegen's method metadata is a process-global `OnceLock`, so the whole
/// emission fixture is transpiled once.
#[test]
fn nullptr_lowers_to_a_c17_null_pointer_constant() {
    let src = "\
static void *gp = nullptr;

int main(void) {
    void *p = nullptr;
    int *q = nullptr;
    _Bool b = nullptr;
    int ga = _Generic(nullptr, void *: 1, default: 0);
    int gb = _Generic(nullptr, nullptr_t: 2, default: 0);
    int gc = _Generic((nullptr), void *: 1, const nullptr_t: 4, default: 0);
    p = nullptr;
    if (p == nullptr) {
        return b ? (int)sizeof(nullptr) : ga + gb + gc;
    }
    return q != nullptr || gp == nullptr;
}
";
    let c = c23_pipeline()
        .transpile(src, "c23_nullptr.tuzo")
        .expect("transpile");

    assert!(
        c.contains("void * gp = ((void *)0);"),
        "static initializer not lowered:\n{c}"
    );
    assert!(
        c.contains("void * p = ((void *)0);"),
        "local initializer not lowered:\n{c}"
    );
    assert!(
        c.contains("sizeof(((void *)0))"),
        "sizeof operand not lowered:\n{c}"
    );
    assert!(
        !c.contains("= nullptr") && !c.contains("!= nullptr"),
        "C17 output must not spell nullptr as an expression:\n{c}"
    );
    // `_Generic` controlled by nullptr: C17 cannot name the type, so the
    // selection is resolved here (clang: 0, 2, 0).
    assert!(c.contains("int ga = 0;"), "void * must not match:\n{c}");
    assert!(
        c.contains("int gb = 2;"),
        "nullptr_t association lost:\n{c}"
    );
    assert!(
        c.contains("int gc = 0;"),
        "a qualified nullptr_t association can never be selected:\n{c}"
    );
    assert!(!c.contains("_Generic"), "selection must be resolved:\n{c}");
}

#[test]
fn c17_dialect_does_not_accept_nullptr() {
    let mut pipeline = Pipeline::new();
    pipeline.c23 = false;
    let errors = pipeline
        .analyze(
            "int main(void) { void *p = nullptr; return p != 0; }",
            "c17.tuzo",
        )
        .into_iter()
        .filter(|d| d.severity == cst::Severity::Error)
        .map(|d| d.message)
        .collect::<Vec<_>>();
    assert!(
        errors
            .iter()
            .any(|m| m.contains("undeclared identifier 'nullptr'")),
        "C17 must keep nullptr an ordinary identifier: {errors:?}"
    );
}

#[test]
fn scalar_conversions_are_rejected_with_clang_wording() {
    for (src, expected) in [
        (
            "int main(void) { int x = nullptr; return x; }",
            "initializing 'int' with an expression of incompatible type 'nullptr_t'",
        ),
        (
            "int main(void) { int x; x = nullptr; return x; }",
            "assigning to 'int' from incompatible type 'nullptr_t'",
        ),
        (
            "int main(void) { long x = (long)nullptr; return (int)x; }",
            "cannot cast an object of type 'nullptr_t' to 'long'",
        ),
    ] {
        let errors = c23_errors(src);
        assert!(
            errors.iter().any(|m| m == expected),
            "missing `{expected}` in {errors:?}"
        );
    }

    // Pointer and _Bool conversions stay legal (6.3.2.3p2).
    let accepted = c23_errors(
        "int main(void) { _Bool b = nullptr; void *p = nullptr; int *q = nullptr; \
         b = nullptr; p = nullptr; return b || p != q; }",
    );
    assert!(accepted.is_empty(), "{accepted:?}");
}

#[test]
fn return_and_argument_conversions_match_clang() {
    // 6.3.2.3p2: `nullptr_t` reaches pointer and `_Bool` contexts only.
    for (src, expected) in [
        (
            "int f(void) { return nullptr; }",
            "returning 'nullptr_t' from a function with incompatible result type 'int'",
        ),
        (
            "void f(void) { return nullptr; }",
            "void function 'f' should not return a value",
        ),
        (
            "void g(int x); int main(void) { g(nullptr); return 0; }",
            "passing 'nullptr_t' to parameter of incompatible type 'int'",
        ),
        (
            "int main(void) { int (^b)(int) = ^int(int x) { return x; }; return b(nullptr); }",
            "passing 'nullptr_t' to parameter of incompatible type 'int'",
        ),
        (
            "int main(void) { int (^b)(void) = ^int(void) { return nullptr; }; return b(); }",
            "returning 'nullptr_t' from a function with incompatible result type 'int'",
        ),
        (
            "@interface Foo\n+ (void)takeInt:(int)x;\n@end\n\
             @implementation Foo\n+ (void)takeInt:(int)x {}\n@end\n\
             int main(void) { [Foo takeInt:nullptr]; return 0; }",
            "sending 'nullptr_t' to parameter of incompatible type 'int'",
        ),
    ] {
        let errors = c23_errors(src);
        assert!(
            errors.iter().any(|m| m == expected),
            "missing `{expected}` in {errors:?}"
        );
    }

    // Pointer, function/block pointer and `_Bool` targets stay legal. A
    // typedef-to-pointer target is unresolved by the front end and must not be
    // guessed incompatible; message sends use the same rule.
    let accepted = c23_errors(
        "typedef void *Handle; \
         void g(int *p); void h(void *p); void k(_Bool b); \
         @interface Foo\n+ (void)takePtr:(int *)p;\n@end\n\
         @implementation Foo\n+ (void)takePtr:(int *)p {}\n@end\n\
         int *f(void) { return nullptr; } \
         void *m(void) { return nullptr; } \
         _Bool n(void) { return nullptr; } \
         int main(void) { \
             void (^b)(void) = nullptr; \
             void (*fp)(void) = nullptr; \
             Handle hd = nullptr; hd = (Handle)nullptr; \
             g(nullptr); h(nullptr); k(nullptr); [Foo takePtr:nullptr]; \
             b = nullptr; fp = nullptr; \
             return hd != nullptr || b == nullptr || fp == nullptr || f() != nullptr || m() != nullptr || n(); \
         }",
    );
    assert!(accepted.is_empty(), "{accepted:?}");

    // `struct S` parameters are values; clang rejects them too. (`type_display`
    // prints the bare tag name, so our message says 'S'.)
    let struct_param = c23_errors(
        "struct S { int x; }; void take(struct S s); \
         void take(struct S s) { (void)s; } \
         int main(void) { take(nullptr); return 0; }",
    );
    assert!(
        struct_param
            .iter()
            .any(|m| m == "passing 'nullptr_t' to parameter of incompatible type 'S'"),
        "{struct_param:?}"
    );
}

#[test]
fn generic_selection_without_a_matching_association_is_rejected() {
    let errors = c23_errors("int main(void) { return _Generic(nullptr, void *: 1); }");
    assert!(
        errors.iter().any(|m| m
            == "controlling expression type 'nullptr_t' not compatible with any generic association type"),
        "{errors:?}"
    );
}

/// The same program compiled by clang with `-std=c23` must produce the same
/// output as `tuzoc -std=c23 run` on the `.tuzo` source.
#[test]
fn c23_nullptr_run_matches_clang() {
    let dir = std::env::temp_dir().join(format!("tuzo_nullptr_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = "\
#include <stdio.h>

int main(void) {
    void *p = nullptr;
    int *q = nullptr;
    _Bool b = nullptr;
    printf(\"%d %d %d %d\\n\",
           (int)sizeof nullptr,
           p == nullptr,
           q != nullptr,
           b);
    printf(\"%d\\n\", _Generic(nullptr, void *: 1, default: 0));
    return 0;
}
";
    let tuzo = dir.join("nullptr.tuzo");
    std::fs::write(&tuzo, source).unwrap();

    let tuzoc_out = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .env("LC_ALL", "C")
        .args(["-std=c23", "run", tuzo.to_str().unwrap()])
        .output()
        .expect("tuzoc runs");
    assert!(
        tuzoc_out.status.success(),
        "tuzoc failed:\n{}",
        String::from_utf8_lossy(&tuzoc_out.stderr)
    );

    let c = dir.join("nullptr.c");
    std::fs::write(&c, source).unwrap();
    let clang = Command::new("clang")
        .args(["-std=c23", c.to_str().unwrap(), "-o"])
        .arg(dir.join("clang_out"))
        .output();
    let Ok(clang) = clang else {
        eprintln!("clang unavailable; skipping the differential half");
        std::fs::remove_dir_all(&dir).ok();
        return;
    };
    assert!(
        clang.status.success(),
        "clang rejected the fixture:\n{}",
        String::from_utf8_lossy(&clang.stderr)
    );
    let clang_out = Command::new(dir.join("clang_out")).output().unwrap();

    assert_eq!(
        String::from_utf8_lossy(&tuzoc_out.stdout),
        String::from_utf8_lossy(&clang_out.stdout),
        "tuzoc and clang disagree"
    );

    std::fs::remove_dir_all(&dir).ok();
}
