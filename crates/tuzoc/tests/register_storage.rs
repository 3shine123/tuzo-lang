//! ISO C `register` storage class (C 6.7.1, 6.5.3.2p1).
//!
//! The shared front end attaches `register` to the declaration it appears on,
//! so address-of rejection follows the actual binding (including a shadowing
//! inner declaration) instead of a name set. Generated C keeps `register` on
//! legal declarations; LLVM/TUIR lowers it as ordinary automatic storage.

use std::process::Command;

use tuzoc::pipeline::Pipeline;

fn errors(src: &str) -> Vec<String> {
    Pipeline::new()
        .analyze(src, "register.tuzo")
        .into_iter()
        .filter(|d| d.severity == cst::Severity::Error)
        .map(|d| d.message)
        .collect()
}

fn assert_accepted(src: &str) {
    let messages = errors(src);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

fn assert_rejected(src: &str, needle: &str) {
    let messages = errors(src);
    assert!(
        messages.iter().any(|m| m.contains(needle)),
        "expected a diagnostic containing {needle:?}, got {messages:?} for {src}",
    );
}

#[test]
fn register_accepts_locals_and_parameters() {
    assert_accepted(
        "\
int add(register int a, register int b) { return a + b; }
int mid(int register a, int register b) { return a + b; }
int main(void) {
    register int x = 3;
    int v = 5;
    register int *p = &v;
    return add(x, 4) + mid(x, *p) + *&p[0];
}
",
    );
}

#[test]
fn register_pointer_takes_its_pointee_address() {
    // `&*p` and `&p[i]` address the pointee, not the register pointer.
    assert_accepted(
        "\
int f(register int *p) {
    *&p[0] = 1;
    return *&*p;
}
",
    );
}

#[test]
fn register_does_not_leak_to_other_declarators() {
    // The storage class belongs to the parameter/declarator it was written
    // on, not to the declaration's neighbors.
    assert_accepted(
        "\
int f(int register a, int b) {
    int *p = &b;
    return a + *p;
}
int main(void) {
    register int x = 1, y = 2;
    return f(x, y);
}
",
    );
}

#[test]
fn register_rejects_address_of_its_own_object() {
    assert_rejected(
        "int main(void) { register int x = 1; int *p = &x; (void)p; return 0; }",
        "address of register variable requested",
    );
    assert_rejected(
        "int f(register int x) { int *p = &x; (void)p; return 0; }",
        "address of register variable requested",
    );
    assert_rejected(
        "int main(void) { register int a[2] = {1, 2}; int *p = &a[0]; (void)p; return 0; }",
        "address of register variable requested",
    );
    assert_rejected(
        "struct S { int m; }; int f(void) { struct S register s; return *&s.m; }",
        "address of register variable requested",
    );
}

#[test]
fn register_address_of_follows_binding_not_name() {
    // The inner `x` is an ordinary local, so `&x` is legal; the outer
    // register `x` must still be rejected at its own address-of.
    assert_accepted(
        "\
int main(void) {
    register int x = 1;
    {
        int x = 2;
        int *p = &x;
        return *p;
    }
}
",
    );
    assert_rejected(
        "\
int main(void) {
    register int x = 1;
    {
        int x = 2;
        int *p = &x;
        (void)p;
    }
    return *&x;
}
",
        "address of register variable requested",
    );
}

#[test]
fn register_rejects_file_scope_and_function_declarations() {
    assert_rejected(
        "register int g = 1;",
        "illegal storage class on file-scoped variable",
    );
    assert_rejected(
        "register int f(void) { return 0; }",
        "illegal storage class on function",
    );
}

#[test]
fn register_conflicts_with_alignas() {
    assert_rejected(
        "int main(void) { _Alignas(16) register int x = 1; return x; }",
        "'_Alignas' attribute cannot be applied to a register variable",
    );
}

#[test]
fn register_array_decay_is_checked_at_implicit_conversions() {
    for expr in [
        "a[0]",
        "0[a]",
        "take(a)",
        "p = a",
        "p == a",
        "(void *)a",
        "sizeof(a[0])",
        "sizeof(a + 1)",
        "&a[0]",
        "&*a",
    ] {
        assert_rejected(
            &format!("void take(int *); void f(void) {{ register int a[3]; int *p = 0; {expr}; }}"),
            "address of register variable requested",
        );
    }
    assert_rejected(
        "int *f(void) { register int a[3]; return a; }",
        "address of register variable requested",
    );
    for init in [
        "int *p = a;",
        "int *p[2] = { 0, a };",
        "int *p[2] = { [1] = a };",
    ] {
        assert_rejected(
            &format!("void f(void) {{ register int a[3]; {init} }}"),
            "address of register variable requested",
        );
    }
    assert_accepted("int f(register int p[3]) { register int a[3]; { int a[3]; int *q = a; (void)q; } return sizeof a + *p; }");
    assert_rejected(
        "void f(register int a[3]) { (void)&a; }",
        "address of register variable requested",
    );
}

#[test]
fn register_array_subobject_address_preserves_pointer_boundaries() {
    for (decl, expr) in [
        ("register int m[2][3];", "&m[0][0]"),
        ("register struct S s;", "&s.a[0][0]"),
        ("register struct S s;", "&0[s.a][0]"),
    ] {
        assert_rejected(
            &format!(
                "struct S {{ int a[2][3]; int *p; }}; void f(void) {{ {decl} (void){expr}; }}"
            ),
            "address of register variable requested",
        );
    }
    assert_accepted("struct S { int *p; }; int *f(void) { register struct S s; return &s.p[0]; }");
}

#[test]
fn register_storage_class_combinations() {
    for other in [
        "static",
        "extern",
        "auto",
        "typedef",
        "_Thread_local",
        "thread_local",
    ] {
        for spec in [format!("register {other}"), format!("{other} register")] {
            assert_rejected(
                &format!("void f(void) {{ {spec} int x; }}"),
                "cannot combine with previous",
            );
        }
    }
    for other in ["static", "extern"] {
        assert_rejected(
            &format!("void f(register {other} int x);"),
            "cannot combine with previous 'register'",
        );
    }
    let diagnostics = Pipeline::new().analyze(
        "int f(register int register p) { register int register a = 1; return a + p; }",
        "register.tuzo",
    );
    assert_eq!(
        diagnostics
            .iter()
            .filter(|d| d.severity == cst::Severity::Warning
                && d.message.contains("duplicate 'register'"))
            .count(),
        2,
        "{diagnostics:?}"
    );
    assert_accepted(
        "int f(void) { register constexpr int x = 1; constexpr register int y = 2; return x + y; }",
    );
}

#[test]
fn c17_keeps_constexpr_as_an_identifier() {
    let mut pipeline = Pipeline::new();
    pipeline.c23 = false;
    for spec in ["register constexpr", "constexpr register"] {
        let src = format!("void f(void) {{ {spec} int x = 1; }}");
        let diagnostics = pipeline.analyze(&src, "register.tuzo");
        assert!(
            diagnostics
                .iter()
                .any(|d| d.severity == cst::Severity::Error),
            "{src}"
        );
    }
    let diagnostics = pipeline.analyze(
        "int f(void) { register int constexpr = 1; return constexpr; }",
        "register.tuzo",
    );
    assert!(
        diagnostics
            .iter()
            .all(|d| d.severity != cst::Severity::Error),
        "{diagnostics:?}"
    );
}

#[test]
fn generated_c_keeps_register_on_legal_declarations() {
    let dir = std::env::temp_dir().join(format!("tuzo_register_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let tuzo = dir.join("keep.tuzo");
    let c = dir.join("keep.c");
    std::fs::write(
        &tuzo,
        "\
int add(register int a, int register b) { return a + b; }
int main(void) {
    register int x = 3;
    int v = 5;
    register int *p = &v;
    return add(x, 4) + *p;
}
",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .env("LC_ALL", "C")
        .args(["-rewrite-tuzo", tuzo.to_str().unwrap(), "-o"])
        .arg(&c)
        .output()
        .expect("tuzoc runs");
    assert!(
        out.status.success(),
        "tuzoc failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let generated = std::fs::read_to_string(&c).unwrap();
    assert!(generated.contains("register int a"), "{generated}");
    assert!(generated.contains("register int b"), "{generated}");
    assert!(generated.contains("register int x"), "{generated}");
    assert!(generated.contains("register int * p"), "{generated}");
    assert!(!generated.contains("__tuzo_register"), "{generated}");
    std::fs::remove_file(&tuzo).ok();
    std::fs::remove_file(&c).ok();
    std::fs::remove_dir(&dir).ok();
}

#[test]
fn register_programs_run_on_both_pipelines() {
    let dir = std::env::temp_dir().join(format!("tuzo_register_run_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let tuzo = dir.join("run.tuzo");
    std::fs::write(
        &tuzo,
        "\
int add(register int a, int register b) { return a + b; }
int main(void) {
    register int x = 3;
    int v = 5;
    register int *p = &v;
    return add(x, 4) + *p;
}
",
    )
    .unwrap();
    for flags in [&["-pipeline", "legacy"][..], &["-tuir-backend", "llvm"][..]] {
        let out = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .env("LC_ALL", "C")
            .args(["run"])
            .args(flags)
            .arg(&tuzo)
            .output()
            .expect("tuzoc runs");
        assert_eq!(
            out.status.code(),
            Some(12),
            "{flags:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    std::fs::remove_file(&tuzo).ok();
    std::fs::remove_dir(&dir).ok();
}
