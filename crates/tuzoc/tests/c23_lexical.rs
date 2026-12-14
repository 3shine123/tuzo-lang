//! C23 lexical additions — binary constants, digit separators and UTF-8
//! character constants — are interpreted by the front end and lowered to
//! C17-valid spellings in the generated C (the backend is not required to
//! understand them). The same fixture is compiled by clang as a differential
//! fixture; `-std=c17` still opts out of the C23 dialect.
//!
//! Codegen's method metadata is a process-global `OnceLock`, so each source is
//! transpiled once per test.

use std::path::{Path, PathBuf};
use std::process::Command;

use cst::Severity;
use tuzoc::pipeline::Pipeline;

fn c23_pipeline() -> Pipeline {
    let mut pipeline = Pipeline::new();
    pipeline.c23 = true;
    pipeline
}

fn errors(pipeline: &mut Pipeline, src: &str, name: &str) -> Vec<cst::Diagnostic> {
    pipeline
        .analyze(src, name)
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .collect()
}

const LOWERED_SOURCE: &str = "\
int main(void) {
    int dec = 1'000'000;
    int bin = 0b1010'0101;
    int hex = 0x1'FF;
    double d = 1'234.5;
    char utf8 = u8'q';
    int is_uchar = _Generic(u8'q', unsigned char: 1, default: 0);
    return dec + bin + hex + (int)d + (int)utf8 + is_uchar + (int)sizeof(u8'q');
}
";

const DIFF_SOURCE: &str = "\
#include <stdio.h>

int main(void) {
    int dec = 1'000'000;
    int bin = 0b1010'0101;
    int hex = 0x1'FF;
    double d = 1'234.5;
    char utf8 = u8'q';
    int is_uchar = _Generic(u8'q', unsigned char: 1, default: 0);
    printf(\"%d %d %d %.1f %d %d %zu\\n\",
           dec, bin, hex, d, (int)utf8, is_uchar, sizeof(u8'q'));
    return 0;
}
";

#[test]
fn c23_literals_lower_to_c17_spellings() {
    let c = c23_pipeline()
        .transpile(LOWERED_SOURCE, "c23_lexical.tuzo")
        .expect("transpile");

    assert!(c.contains("int dec = 1000000;"), "separator kept:\n{c}");
    assert!(c.contains("int bin = 165;"), "binary value wrong:\n{c}");
    assert!(c.contains("int hex = 511;"), "hex separator kept:\n{c}");
    assert!(c.contains("double d = 1234.5;"), "float wrong:\n{c}");
    assert!(
        c.contains("char utf8 = (unsigned char)'q';"),
        "u8 constant must lower to an unsigned-char cast:\n{c}"
    );
    assert!(
        !c.contains("0b") && !c.contains("1'") && !c.contains("u8'"),
        "C23 spelling leaked into C17 output:\n{c}"
    );
}

#[test]
fn c17_dialect_does_not_accept_c23_literals() {
    let mut pipeline = Pipeline::new();
    pipeline.c23 = false;
    for src in [
        "int main(void) { int a = 0b1010; return a; }",
        "int main(void) { int a = 1'000; return a; }",
        "int main(void) { char a = u8'x'; return a; }",
    ] {
        let diags = errors(&mut pipeline, src, "c17.tuzo");
        assert!(
            !diags.is_empty(),
            "under -std=c17 this must not parse silently: {src}"
        );
    }
}

#[test]
fn malformed_literals_are_diagnosed_at_their_span() {
    for (literal, message) in [
        ("0b102", "invalid numeric literal `0b102`"),
        ("0b", "invalid numeric literal `0b`"),
        ("1''000", "invalid numeric literal `1''000`"),
        ("08", "invalid numeric literal `08`"),
        ("0x'FF", "invalid numeric literal `0x'FF`"),
        ("1.'5", "invalid numeric literal `1.'5`"),
        ("u8'ab'", "invalid character constant `u8'ab'`"),
        ("u8''", "invalid character constant `u8''`"),
    ] {
        let src = format!("int main(void) {{ return {literal}; }}");
        let diags = errors(&mut c23_pipeline(), &src, "c23_lexical.tuzo");
        let found = diags
            .iter()
            .find(|d| d.message == message)
            .unwrap_or_else(|| panic!("missing `{message}` in {diags:?}"));
        assert_eq!(found.line, 1, "{literal}: {found:?}");
        assert_eq!(found.col, 25, "{literal}: {found:?}");
        assert_eq!(
            found.end_col,
            Some(25 + literal.len()),
            "{literal}: {found:?}"
        );
    }
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tuzo_c23_lexical_{}_{}", tag, std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn compile_with_c23_clang(src: &Path, out: &Path) -> Option<()> {
    for cc in ["clang", "cc"] {
        let output = match Command::new(cc)
            .args(["-std=c23", "-x", "c"])
            .arg(src)
            .arg("-o")
            .arg(out)
            .output()
        {
            Ok(output) => output,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => panic!("running {cc} failed: {e}"),
        };
        assert!(
            output.status.success(),
            "{cc} rejected the fixture:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return Some(());
    }
    None
}

/// Differential fixture: the same C23 lexical program compiled by clang and by
/// tuzoc must print the same values. Skipped only when no C compiler exists.
#[test]
fn c23_literals_run_matches_clang() {
    let dir = temp_dir("diff");
    let tuzo = dir.join("probe.tuzo");
    let c = dir.join("probe.c");
    let bin = dir.join("probe");
    std::fs::write(&tuzo, DIFF_SOURCE).unwrap();
    std::fs::write(&c, DIFF_SOURCE).unwrap();

    if compile_with_c23_clang(&c, &bin).is_none() {
        eprintln!("no clang/cc available; differential fixture skipped");
        std::fs::remove_dir_all(&dir).ok();
        return;
    }
    let expected = Command::new(&bin).output().expect("clang binary runs");
    assert!(expected.status.success(), "clang fixture failed");

    let run = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .env("LC_ALL", "C")
        .args(["-std=c23", "run"])
        .arg(&tuzo)
        .output()
        .expect("tuzoc binary runs");
    assert!(
        run.status.success(),
        "tuzoc run failed:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&expected.stdout),
        "tuzoc and clang disagree on the C23 literals"
    );

    std::fs::remove_dir_all(&dir).ok();
}
