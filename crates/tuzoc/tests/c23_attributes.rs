//! C23 `[[...]]` attributes are self-parsed into a semantic attribute model
//! (`tuzo-attrs`) and regenerated as canonical C23. Tuzo never substitutes a
//! private GNU spelling and never passes the source tokens through unchanged:
//! the emitted attribute is rebuilt from its resolved kind and arguments. A
//! translation unit using attributes therefore requires C23 at the C compiler;
//! attribute-free output stays C99.
//!
//! Codegen's method metadata is a process-global `OnceLock`, so the whole
//! fixture is transpiled once in a single test.

use std::fs;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use tuzoc::pipeline::Pipeline;

static NEXT_FILE: AtomicUsize = AtomicUsize::new(0);

fn run_tuzoc(source: &str, flags: &[&str]) -> Output {
    let id = NEXT_FILE.fetch_add(1, Ordering::Relaxed);
    let input = std::env::temp_dir().join(format!("tuzo_c23_attributes_{id}.tuzo"));
    fs::write(&input, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(flags)
        .arg("-rewrite-tuzo")
        .arg(&input)
        .arg("-o")
        .arg(input.with_extension("c"))
        .output()
        .unwrap();
    let _ = fs::remove_file(&input);
    let _ = fs::remove_file(input.with_extension("c"));
    output
}

#[test]
fn attribute_dialect_and_c89_output_rules_follow_the_frontend() {
    let source = "[[deprecated]] int old_value(void);";

    let tuzo_c89 = run_tuzoc(source, &["-x", "tuzo", "-std=c89"]);
    assert!(!tuzo_c89.status.success());
    assert!(String::from_utf8_lossy(&tuzo_c89.stderr)
        .contains("cannot be represented in strict C89 output"));

    let unchecked = run_tuzoc(source, &["-x", "tuzo", "-std=c89", "-fno-checker"]);
    assert!(!unchecked.status.success());
    assert!(String::from_utf8_lossy(&unchecked.stderr)
        .contains("cannot be represented in strict C89 output"));

    let pure_c_c89 = run_tuzoc(source, &["-x", "c", "-std=c89"]);
    assert!(!pure_c_c89.status.success());
    assert!(String::from_utf8_lossy(&pure_c_c89.stderr)
        .contains("require the C23 dialect in pure C mode"));

    let pure_c_c23 = run_tuzoc(source, &["-x", "c", "-std=c23"]);
    assert!(
        pure_c_c23.status.success(),
        "{}",
        String::from_utf8_lossy(&pure_c_c23.stderr)
    );

    let plain_c89 = run_tuzoc("int value(void) { return 1; }", &["-x", "tuzo", "-std=c89"]);
    assert!(
        plain_c89.status.success(),
        "{}",
        String::from_utf8_lossy(&plain_c89.stderr)
    );
}

#[test]
fn deprecated_enumerator_diagnostics_follow_lexical_bindings() {
    let src = r#"enum E { Old [[deprecated("use New")]] = 1, New = 2 };
int param(int Old) { return Old; }
int f(void) {
    int sum = Old + New;
    { int Old = 3; sum += Old; }
    { enum { Old = 4 }; sum += Old; }
    { enum { Old [[deprecated]] = 5 }; sum += Old; }
    return sum + Old;
}
"#;
    let mut pipeline = Pipeline::new();
    pipeline.c23 = true;
    let diagnostics = pipeline.analyze(src, "deprecated_enumerator.tuzo");
    assert!(diagnostics.iter().all(|d| d.severity != cst::Severity::Error), "{diagnostics:?}");
    let warnings: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.message.contains("is deprecated"))
        .map(|d| (d.line, d.col, d.message.as_str()))
        .collect();
    assert_eq!(warnings, [
        (4, 15, "'Old' is deprecated: use New"),
        (7, 47, "'Old' is deprecated"),
        (8, 18, "'Old' is deprecated: use New"),
    ]);

}

#[test]
fn deprecated_enumerator_diagnostics_in_checked_constant_expressions() {
    let src = r#"enum E { Old [[deprecated("use New")]] = 1 };
constexpr int Value = Old;
int a[Old];
int f(int x) { switch (x) { case Old: return Value; } return Old; }
static_assert(Old == 1);
enum Later { Other = Old };
enum Pair { First [[deprecated]] = 3, Second = First, Third };
enum Legacy { Alias [[deprecated]] = Old, Current = Old };
int shadow(void) { enum { Old = Old, Local = Old }; return Local; }
"#;
    let mut pipeline = Pipeline::new();
    pipeline.c23 = true;
    let diagnostics = pipeline.analyze(src, "deprecated_enum_constants.tuzo");
    assert!(diagnostics.iter().all(|d| d.severity != cst::Severity::Error), "{diagnostics:?}");
    let sites: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.severity == cst::Severity::Warning && d.message.contains("is deprecated"))
        .map(|d| (d.line, d.col, d.message.as_str()))
        .collect();
    let old = "'Old' is deprecated: use New";
    assert_eq!(sites, [
        (2, 23, old), (3, 7, old), (4, 34, old), (4, 62, old), (5, 15, old),
        (6, 22, old), (7, 48, "'First' is deprecated"), (8, 53, old), (9, 33, old),
    ]);
}

#[test]
fn c23_attributes_are_self_parsed_and_regenerated_as_c23() {
    let src = "\
[[deprecated]] int old_value(void) { return 1; }

[[gnu::packed]] struct Packed { char c; int i; };

[[deprecated]] typedef int T;

typedef int OldWidth;

typedef int Width [[deprecated]];

[[gnu::packed]] struct P2 { char c; int i; };

[[nodiscard]] static int answer(void) { return 42; }

[[noreturn]] static void spin(void) {
    for (;;) { }
}

int main(void) {
    [[deprecated]] int local = old_value();
    T t = local;
    OldWidth w = t;
    Width width = w;
    int y = 1;
    switch (y) {
    case 0:
        [[fallthrough]];
    case 1:
        break;
    }
    [[likely]] if (y) { y++; }
    [[maybe_unused]] lbl: y += 2;
    if (y == 4) goto lbl;
    if (y == 6) spin();
    return width + answer() + y
        + (int)sizeof(struct Packed) + (int)sizeof(struct P2);
}
";
    let c = Pipeline::new()
        .transpile(src, "c23_attributes.tuzo")
        .expect("transpile");

    // Every attribute is emitted in canonical C23 form, rebuilt from the
    // resolved semantic kind rather than copied from the source spelling.
    assert!(
        c.contains("[[deprecated]] typedef int T;"),
        "type attribute was not regenerated:\n{c}"
    );
    assert!(
        c.contains("[[deprecated]] typedef int Width;"),
        "trailing typedef attribute was not regenerated:\n{c}"
    );
    assert!(
        c.contains("struct [[gnu::packed]] Packed {"),
        "tag layout attribute must follow the `struct` keyword:\n{c}"
    );
    assert!(
        c.contains("struct [[gnu::packed]] P2 {"),
        "the struct after the typedef lost its layout attribute:\n{c}"
    );
    assert!(
        c.contains("[[deprecated]] int old_value(void )"),
        "function attribute was not regenerated:\n{c}"
    );
    assert!(
        c.contains("[[nodiscard]] static int answer(void )"),
        "nodiscard attribute was not regenerated:\n{c}"
    );
    assert!(
        c.contains("[[noreturn]] static void spin(void )"),
        "noreturn attribute was not regenerated:\n{c}"
    );
    assert!(
        c.contains("[[deprecated]] int local"),
        "the statement-local declaration lost its attribute:\n{c}"
    );
    assert!(
        c.contains("[[fallthrough]];"),
        "attribute declaration was not regenerated:\n{c}"
    );
    assert!(
        c.contains("[[likely]] if (y)"),
        "statement attribute must prefix the statement:\n{c}"
    );
    assert!(
        c.contains("[[maybe_unused]] lbl:"),
        "label attribute must prefix the label:\n{c}"
    );

    assert_eq!(
        c.matches("[[deprecated]]").count(),
        5,
        "an attribute was duplicated or lost:\n{c}"
    );
    assert_eq!(
        c.matches("[[gnu::packed]]").count(),
        2,
        "layout attribute duplicated or lost:\n{c}"
    );
    assert_eq!(
        c.matches("[[").count(),
        14,
        "unexpected C23 attributes in output:\n{c}"
    );

    // No attribute is rewritten to a compiler-private GNU spelling and none
    // is copied through verbatim from the source.
    assert!(
        !c.contains("__attribute__((deprecated))"),
        "deprecated was rewritten to a GNU spelling:\n{c}"
    );
    assert!(
        !c.contains("__attribute__((packed))"),
        "packed was rewritten to a GNU spelling:\n{c}"
    );
    assert!(
        !c.contains("__attribute__((warn_unused_result))"),
        "nodiscard was rewritten to a GNU spelling:\n{c}"
    );
    assert!(
        !c.contains("__attribute__((noreturn))"),
        "noreturn was rewritten to a GNU spelling:\n{c}"
    );
    assert!(
        !c.contains("__attribute__((unused))"),
        "maybe_unused was rewritten to a GNU spelling:\n{c}"
    );
    assert!(
        !c.contains("__attribute__((fallthrough))"),
        "fallthrough was rewritten to a GNU spelling:\n{c}"
    );
}
