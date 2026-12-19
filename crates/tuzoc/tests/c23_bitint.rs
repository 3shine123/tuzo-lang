//! C23 `_BitInt(N)` survives the whole pipeline: the type keeps its width in
//! the generated C (there is no C99 equivalent, so emission is explicit
//! passthrough) and `-std=c17` still opts out of the dialect.
//!
//! Codegen's method metadata is a process-global `OnceLock`, so the emission
//! fixture is transpiled once.

use std::process::Command;

use tuzoc::pipeline::Pipeline;

fn c23_pipeline() -> Pipeline {
    let mut pipeline = Pipeline::new();
    pipeline.c23 = true;
    pipeline
}

fn c23_errors(src: &str) -> Vec<String> {
    c23_pipeline()
        .analyze(src, "c23_bitint.tuzo")
        .into_iter()
        .filter(|d| d.severity == cst::Severity::Error)
        .map(|d| d.message)
        .collect()
}

#[test]
fn bitint_is_re_emitted_verbatim() {
    let src = "\
typedef unsigned _BitInt(9) u9;

struct Pair {
    _BitInt(12) lo;
    _BitInt(12) hi;
};

int main(void) {
    _BitInt(17) a = -3;
    unsigned _BitInt(1) b = 1;
    u9 c = (u9)a;
    return (int)a + (int)b + (int)c + (int)sizeof(_BitInt(33));
}
";
    let c = c23_pipeline()
        .transpile(src, "c23_bitint.tuzo")
        .expect("transpile");

    assert!(
        c.contains("typedef unsigned _BitInt(9) u9;"),
        "typedef lost its bit-precise type:\n{c}"
    );
    assert!(
        c.contains("_BitInt(12) lo;") && c.contains("_BitInt(12) hi;"),
        "struct fields lost their bit-precise type:\n{c}"
    );
    assert!(
        c.contains("_BitInt(17) a = -3;"),
        "signed local lost its width:\n{c}"
    );
    assert!(
        c.contains("unsigned _BitInt(1) b = 1;"),
        "unsigned local lost its width:\n{c}"
    );
    assert!(
        c.contains("sizeof(_BitInt(33))"),
        "sizeof operand lost its bit-precise type:\n{c}"
    );
}

#[test]
fn c17_dialect_does_not_accept_bitint_types() {
    let mut pipeline = Pipeline::new();
    pipeline.c23 = false;
    let errors = pipeline
        .analyze(
            "int main(void) { _BitInt(17) a = 0; return (int)a; }",
            "c17.tuzo",
        )
        .into_iter()
        .filter(|d| d.severity == cst::Severity::Error)
        .map(|d| d.message)
        .collect::<Vec<_>>();
    assert!(
        !errors.is_empty(),
        "`_BitInt` must stay an ordinary identifier under -std=c17"
    );
}

#[test]
fn integer_conversions_between_bitint_types_are_accepted() {
    let src = "int main(void) { _BitInt(9) s = 200; unsigned _BitInt(8) u = s; _BitInt(17) t; t = u; return (int)t; }";
    let errors = c23_errors(src);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn constraints_are_reported_through_analysis() {
    let signed_one_bit = c23_errors("_BitInt(1) a;");
    assert!(
        signed_one_bit.iter().any(|m| m.contains("at least 2")),
        "{signed_one_bit:?}"
    );

    let too_wide = c23_errors("_BitInt(129) a;");
    assert!(
        too_wide.iter().any(|m| m.contains("BITINT_MAXWIDTH")),
        "{too_wide:?}"
    );

    let combined = c23_errors("int _BitInt(8) a;");
    assert!(
        combined.iter().any(|m| m.contains("cannot combine")),
        "{combined:?}"
    );

    let no_error = c23_errors("unsigned _BitInt(8) a;");
    assert!(no_error.is_empty(), "{no_error:?}");
}

/// The dialect switch takes clang's joined spelling. `-std c23` is not a
/// command line either compiler accepts, so it must fail as a usage error
/// (not as a file named `c23`).
#[test]
fn the_std_switch_takes_a_joined_value_like_clang() {
    let dir = std::env::temp_dir().join(format!("tuzo_std_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("probe.tuzo");
    let c = dir.join("probe.c");
    std::fs::write(
        &src,
        "unsigned _BitInt(9) g = 200;\nint main(void) { return (int)g; }\n",
    )
    .unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .env("LC_ALL", "C")
            .args(args)
            .output()
            .expect("tuzoc binary runs")
    };

    for flag in ["-std=c23", "--std=c23"] {
        let out = run(&[
            flag,
            "-rewrite-tuzo",
            src.to_str().unwrap(),
            "-o",
            c.to_str().unwrap(),
        ]);
        assert!(
            out.status.success(),
            "{flag} failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(std::fs::read_to_string(&c).unwrap().contains("_BitInt(9)"));
    }

    let spaced = run(&[
        "-std",
        "c23",
        "-rewrite-tuzo",
        src.to_str().unwrap(),
        "-o",
        c.to_str().unwrap(),
    ]);
    let stderr = String::from_utf8_lossy(&spaced.stderr);
    assert!(!spaced.status.success(), "-std c23 must be rejected");
    assert!(
        stderr.contains("joined with '='"),
        "expected the joined-form hint, got:\n{stderr}"
    );

    std::fs::remove_dir_all(&dir).ok();
}
