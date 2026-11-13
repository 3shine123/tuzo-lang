//! C23 `[[...]]` attributes survive `-rewrite-tuzo` at the positions C23
//! allows: declaration prefixes, after a tag keyword, and before `typedef`.
//! Semantics are Clang's; this pins the emission shape only.
//!
//! Codegen's method metadata is a process-global `OnceLock`, so the whole
//! fixture is transpiled once.

use tuzoc::pipeline::Pipeline;

#[test]
fn c23_attributes_are_re_emitted_at_valid_positions() {
    let src = "\
[[deprecated]] int old_value(void) { return 1; }

[[gnu::packed]] struct Packed { char c; int i; };

[[deprecated]] typedef int T;

int main(void) {
    [[deprecated]] int local = old_value();
    T t = local;
    return t + (int)sizeof(struct Packed);
}
";
    let c = Pipeline::new()
        .transpile(src, "c23_attributes.tuzo")
        .expect("transpile");

    assert!(
        c.contains("[[deprecated]] int old_value(void"),
        "function attribute lost:\n{c}"
    );
    assert!(
        c.contains("struct [[gnu::packed]] Packed {"),
        "tag attribute must follow the `struct` keyword:\n{c}"
    );
    assert!(
        c.contains("[[deprecated]] typedef int T;"),
        "typedef attribute must lead the declaration:\n{c}"
    );
    assert!(
        c.contains("[[deprecated]]") && c.contains("int local"),
        "statement-local attribute lost:\n{c}"
    );
    assert_eq!(
        c.matches("[[deprecated]]").count(),
        4,
        "attribute counts changed:\n{c}"
    );
}
