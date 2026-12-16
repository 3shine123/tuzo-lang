//! Tuzo standard I/O builtins lower checked source formats to libc conversions.

#[test]
fn println_rejects_invalid_brace_formats() {
    for (call, expected) in [
        (r#"NPPrintln(@"x=%d", 1)"#, "unused arguments"),
        (r#"NPPrintln(@"{} {1}", 1, 2)"#, "cannot mix"),
        (r#"NPPrintln(@"{1}", 1)"#, "out of range"),
        (r#"NPPrintln(@"{00}", 1)"#, "without leading zeros"),
        (r#"NPPrintln(@"{")"#, "unterminated replacement field"),
        (r#"NPPrintln(@"}")"#, "unmatched '}'"),
        (r#"NPPrintln(@"{:.2f}", 1)"#, "unsupported for this argument type"),
        (r#"NPPrintln(@"{:\303\251}", 1)"#, "unsupported for this argument type"),
        (r#"NPPrintln(fmt, 1)"#, "requires an NPString * format literal"),
        (r#"(void)&NPPrintln"#, "must be called directly"),
    ] {
        let errors = messages(&format!("{PROTOS}\nvoid demo(NPString *fmt) {{ {call}; }}"));
        assert!(errors.iter().any(|error| error.contains(expected)), "{call}: {errors:?}");
    }
}

#[test]
fn println_brace_formats_preserve_values_and_evaluation() {
    let dir = temp_dir();
    let input = dir.join("println.tuzo");
    fs::write(&input, r#"
#import <tuzo/runtime.h>
struct Point { int x; int y; };
int next(int *p) { return (*p)++; }
int main(void) {
    struct Point p = {42, 7};
    int n = 0;
    NPPrintln();
    NPPrintln(@"{{}} 100% {1}/{0}/{1}", next(&n), next(&n));
    NPPrintln(@"point={} pi={:.2f} n={:>5d}", p, 3.14159, n);
    NPPrintln(@"caf\303\251 %d");
    return 0;
}
"#).unwrap();
    for (pipeline, opt) in [("tuir", "-O0"), ("tuir", "-O2"), ("legacy", "-O0")] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tuzoc"));
        command.env("LC_ALL", "C").arg("run");
        if pipeline == "legacy" {
            command.args(["-pipeline", "legacy"]);
        }
        let run = command.arg(opt).arg(&input).output().unwrap();
        assert!(run.status.success(), "{pipeline} {opt}: {}", String::from_utf8_lossy(&run.stderr));
        assert_eq!(run.stdout, "\n{} 100% 1/0/1\npoint={42 7} pi=3.14 n=    2\ncafé %d\n".as_bytes(), "{pipeline} {opt}");
    }
    fs::remove_dir_all(dir).unwrap();
}

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use tuzoc::pipeline::Pipeline;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

fn temp_dir() -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("tuzoc-stdio-{}-{id}", std::process::id()));
    fs::create_dir_all(&path).unwrap();
    path
}

const PROTOS: &str = "\
typedef struct NPString NPString;
void NPPrintf(NPString *format, ...);
void NPPrintln(NPString *format, ...);
int NPScanf(NPString *format, ...);
";

fn diagnostics(src: &str) -> Vec<cst::Diagnostic> {
    let mut pipeline = Pipeline::new();
    pipeline.analyze(src, "stdio.tuzo")
}

fn messages(src: &str) -> Vec<String> {
    diagnostics(src).into_iter().map(|d| d.message).collect()
}

#[test]
fn percent_question_lowers_from_the_static_type() {
    let src = format!(
        "{PROTOS}
int main(void) {{
    short sh = -2;
    unsigned short us = 3;
    int n = 4;
    unsigned u = 5;
    long l = 6;
    unsigned long ul = 7;
    long long ll = 8;
    unsigned long long ull = 9;
    float f = 1.5f;
    double d = 2.5;
    char c = 'x';
    char *s = \"str\";
    bool b = true;
    size_t z = 10;
    NPPrintf(@\"%? %? %? %? %? %? %? %? %? %? %? %? %? %?\\n\", sh, us, n, u, l, ul, ll, ull, f, d, c, s, b, z);
    NPScanf(@\"%? %? %? %? %? %? %? %? %? %? %?\", &sh, &us, &n, &u, &l, &ul, &ll, &ull, &f, &d, &c);
    NPPrintf(@\"%d %.2f %zu %%\\n\", n, d, z);
    return 0;
}}
"
    );
    let mut pipeline = Pipeline::new();
    let c = pipeline.transpile(&src, "stdio.tuzo").expect("transpile");
    assert!(
        c.contains(
            "__tuzo_NPPrintfBytes(\"%hd %hu %d %u %ld %lu %lld %llu %g %g %c %s %s %zu\\n\", sh, us, n, u, l, ul, ll, ull, f, d, c, s, b ? \"true\" : \"false\", z);"
        ),
        "output conversions:\n{c}"
    );
    assert!(
        c.contains(
            "__tuzo_NPScanfBytes(\"%hd %hu %d %u %ld %lu %lld %llu %f %lf %c\", &sh, &us, &n, &u, &l, &ul, &ll, &ull, &f, &d, &c);"
        ),
        "input conversions:\n{c}"
    );
    // Ordinary conversions keep their flags/width/precision verbatim.
    assert!(
        c.contains("__tuzo_NPPrintfBytes(\"%d %.2f %zu %%\\n\", n, d, z);"),
        "ordinary conversions must pass through unchanged:\n{c}"
    );
}

#[test]
fn object_conversions_use_the_compile_time_description() {
    let dir = temp_dir();
    let input = dir.join("stdio_obj.tuzo");
    fs::write(
        &input,
        format!(
            "{PROTOS}
@interface NPObject
@end
@interface NPString : NPObject
- (const char *)UTF8String;
@end
@interface Foo : NPObject
- (NPString)description;
@end
int main(void) {{
    Foo f = 0;
    NPPrintf(@\"%? / %@\\n\", f, f);
    return 0;
}}
"
        ),
    )
    .unwrap();
    // A separate process: codegen's method metadata is a OnceLock, and this
    // test binary already transpiled once.
    let output = dir.join("stdio_obj.c");
    let run = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .env("LC_ALL", "C")
        .arg("-rewrite-tuzo")
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let c = fs::read_to_string(&output).unwrap();
    assert!(
        c.contains("__tuzo_NPPrintfBytes(\"%s / %s\\n\", f ? "),
        "object conversions lower to %s:\n{c}"
    );
    assert!(
        c.contains("__tuzo_sel_description") && c.contains("__tuzo_sel_UTF8String"),
        "static description dispatch:\n{c}"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn formats_round_trip_through_real_stdin_and_stdout() {
    let dir = temp_dir();
    let input = dir.join("stdio_run.tuzo");
    fs::write(
        &input,
        "#import <tuzo/runtime.h>\n\
         int main(void) {\n\
             int n = 0;\n\
             double d = 0;\n\
             char c = 0;\n\
             char word[16] = {0};\n\
             bool b = false;\n\
             int got = NPScanf(@\"%? %? %? %15s\", &n, &d, &c, word);\n\
             NPPrintf(@\"n=%? d=%? c=%? w=%? b=%?\\n\", n, d, c, word, b);\n\
             return got == 4 && n == 42 && d == 2.5 && c == 'Z' && word[0] == 'h' && !b ? 0 : 1;\n\
         }\n",
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .env("LC_ALL", "C")
        .args(["run", "-tuir-backend", "llvm"])
        .arg(&input)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"42 2.5 Z hello\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "n=42 d=2.5 c=Z w=hello b=false\n"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn printf_values_expand_structs_and_evaluate_each_once() {
    let dir = temp_dir();
    let input = dir.join("stdio_values.tuzo");
    fs::write(
        &input,
        r#"
#import <tuzo/runtime.h>
struct Point { int x; int y; };
struct Box { struct Point point; int count; };
int calls;
struct Point make(void) {
    ++calls;
    struct Point p = {42, 7};
    return p;
}
int main(void) {
    struct Box b = {{42, 7}, 9};
    NPPrintf(@"\045d | %v | %+v | \045v | %*d | \045%v | %d", calls, make(), b, 5, 3, 4, calls);
    NPPrintln(@"{}", '!');
    return calls != 1;
}
"#,
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let out = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .env("LC_ALL", "C")
            .args(["run", "-tuir-backend", "llvm", opt])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{opt}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            out.stdout,
            b"0 | {42 7} | {point:{x:42 y:7} count:9} | 5 |   4 | %v | 1!\n"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn printf_values_reject_unsupported_formats_and_types() {
    for (format, argument, expected) in [
        ("%5v", ", 1", "accepts only %v or %+v"),
        ("\\045m %v", ", 1", "unsupported conversions"),
        ("%1$d %v", ", 1, 2", "positional arguments"),
        ("%m %v", ", 1", "unsupported conversions"),
        ("%+v", "", "more conversions than arguments"),
        ("%v", ", value", "struct with printable fields"),
    ] {
        let src = format!(
            "{PROTOS} union Value {{ int n; double d; }};\n\
             void test(void) {{ union Value value; NPPrintf(@\"{format}\"{argument}); }}"
        );
        let diagnostics = diagnostics(&src);
        assert!(
            diagnostics
                .iter()
                .any(|d| d.severity == cst::Severity::Error && d.message.contains(expected)),
            "{format}: {diagnostics:?}"
        );
    }
}

#[test]
fn dynamic_npstring_formats_round_trip() {
    let dir = temp_dir();
    let input = dir.join("stdio_dynamic.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>
int main(void) {
    NPString input = @"%d";
    NPString output = @"dynamic=%d";
    int n = 0;
    if (NPScanf(input, &n) != 1) return 1;
    NPPrintf(output, n);
    NPPrintf((@" literal=%?"), n);
    NPPrintln(@" done");
    return 0;
}
"#,
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .env("LC_ALL", "C")
        .args(["run", "-tuir-backend", "llvm"])
        .arg(&input)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"42\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.stdout, b"dynamic=42 literal=42 done\n");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn unprintable_and_unscannable_targets_are_rejected() {
    let cases: &[(&str, &str)] = &[
        (
            "struct P { int x; }; int main(void) { struct P p = {1}; NPPrintf(@\"%?\\n\", p); return 0; }",
            "cannot print struct P",
        ),
        (
            "int main(void) { int x = 1; NPScanf(@\"%?\", x); return 0; }",
            "needs the address of a storage location (&target)",
        ),
        (
            "int main(void) { const int c = 1; NPScanf(@\"%?\", &c); return 0; }",
            "cannot write into const storage",
        ),
        (
            "int main(void) { bool b = true; NPScanf(@\"%?\", &b); return 0; }",
            "cannot read bool",
        ),
        (
            "int main(void) { char *s = \"x\"; NPScanf(@\"%?\", &s); return 0; }",
            "cannot read char *",
        ),
        (
            "int main(void) { int x = 1; NPScanf(@\"%@\", &x); return 0; }",
            "does not support %@",
        ),
        (
            "int main(void) { int x = 1; NPScanf(@\"%b\", &x); return 0; }",
            "does not support %b",
        ),
        (
            "int main(void) { int x = 1; NPPrintf(@\"%n\\n\", &x); return 0; }",
            "does not support %n",
        ),
        (
            "int main(void) { NPPrintln(\"%d\", 1); return 0; }",
            "requires an NPString * format",
        ),
        (
            "int main(void) { NPString *p = 0; NPPrintf(&p); return 0; }",
            "requires an NPString * format",
        ),
    ];
    for (body, expected) in cases {
        let src = format!("{PROTOS}int main(void) {{ {body} }}\n");
        let msgs = messages(&src);
        assert!(
            msgs.iter().any(|m| m.contains(expected)),
            "missing `{expected}` in {msgs:?} for {body}"
        );
    }
}

#[test]
fn specifier_count_mismatches_stay_warnings() {
    let src =
        format!("{PROTOS}int main(void) {{ int x = 1; NPPrintf(@\"%? %?\\n\", x); return 0; }}\n");
    let diags = diagnostics(&src);
    assert!(
        diags.iter().any(|d| d.severity == cst::Severity::Warning
            && d.message.contains("more format specifiers than arguments")),
        "{diags:?}"
    );
    assert!(
        !diags.iter().any(|d| d.severity == cst::Severity::Error),
        "{diags:?}"
    );
}

#[test]
fn binary_conversions_lower_to_the_portable_helper() {
    let dir = temp_dir();
    let input = dir.join("stdio_bin.c.tuzo");
    let src = format!(
        "{PROTOS}
int main(void) {{
    unsigned n = 37;
    NPPrintf(@\"[%b] [%#B] [%012b] [%.*b] [%hhb]\\n\", n, n, n, 8, n, n);
    return 0;
}}
"
    );
    fs::write(&input, src).unwrap();
    // A separate process: codegen's method metadata is a OnceLock.
    let output = dir.join("stdio_bin.c");
    let run = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .env("LC_ALL", "C")
        .arg("-rewrite-tuzo")
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let c = fs::read_to_string(&output).unwrap();
    assert!(
        c.contains("__tuzo_NPPrintfBytes(\"[%s] [%s] [%s] [%s] [%s]\\n\", tuzo_np_bin("),
        "binary conversions lower to %s + tuzo_np_bin:\n{c}"
    );
    for want in [
        "tuzo_np_bin((unsigned long long)(unsigned int)n, 0, -1, 0, 0)",
        "tuzo_np_bin((unsigned long long)(unsigned int)n, 0, -1, 1, 1)",
        "tuzo_np_bin((unsigned long long)(unsigned int)n, 12, -1, 4, 0)",
        "tuzo_np_bin((unsigned long long)(unsigned int)n, 0, 8, 0, 0)",
        "tuzo_np_bin((unsigned long long)(unsigned char)n, 0, -1, 0, 0)",
    ] {
        assert!(c.contains(want), "missing {want}:\n{c}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn binary_output_matches_c23_formatting() {
    let dir = temp_dir();
    let input = dir.join("stdio_bin.tuzo");
    fs::write(
        &input,
        "#import <tuzo/runtime.h>\n\
         int main(void) {\n\
             NPPrintf(@\"[%b] [%5b] [%05b] [%#b] [%#B]\\n\", 5u, 5u, 5u, 5u, 5u);\n\
             NPPrintf(@\"[%.8b] [%-6b] [%.0b] [%#.0b]\\n\", 5u, 5u, 0u, 0u);\n\
             NPPrintf(@\"[%hhb] [%hb] [%llb]\\n\", -1, -1, 37ULL);\n\
             return 0;\n\
         }\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .env("LC_ALL", "C")
        .args(["run", "-tuir-backend", "llvm"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "[101] [  101] [00101] [0b101] [0B101]\n\
         [00000101] [101   ] [] []\n\
         [11111111] [1111111111111111] [100101]\n"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn question_mark_uses_autotype_deduced_types() {
    let dir = temp_dir();
    let input = dir.join("stdio_auto.tuzo");
    let src = format!(
        "{PROTOS}
@interface NPObject
@end
@interface NPString : NPObject
+ (NPString *)stringWithUTF8String:(const char *)s;
- (const char *)UTF8String;
@end
enum Mode {{ ModeA, ModeB }};

int main(void) {{
    auto n = 42;
    auto d = 2.5;
    bool truth = true;
    auto ok = truth;
    auto ch = 'q';
    auto mode = ModeB;
    size_t page = 4096;
    auto pages = page;
    auto s = [NPString stringWithUTF8String:\"hi\"];
    auto mask = 0xF0u;
    NPPrintf(@\"%? %? %? %? %? %? %?\\n\", n, d, ok, ch, mode, pages, s);
    NPPrintf(@\"%b\\n\", mask);
    return 0;
}}
"
    );
    fs::write(&input, src).unwrap();
    // A separate process: codegen's method metadata is a OnceLock.
    let output = dir.join("stdio_auto.c");
    let run = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .env("LC_ALL", "C")
        .arg("-rewrite-tuzo")
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let c = fs::read_to_string(&output).unwrap();
    assert!(
        c.contains(
            "__tuzo_NPPrintfBytes(\"%d %g %s %c %d %zu %s\\n\", n, d, ok ? \"true\" : \"false\", ch, mode, pages, s ? "
        ),
        "auto deductions must survive into %? lowering:\n{c}"
    );
    assert!(
        c.contains("__tuzo_NPPrintfBytes(\"%s\\n\", tuzo_np_bin((unsigned long long)(unsigned int)mask, 0, -1, 0, 0));"),
        "auto integer keeps its width through %b:\n{c}"
    );
    assert!(
        !c.lines()
            .any(|line| line.split_ascii_whitespace().next() == Some("auto")),
        "an auto declaration reached generated C:\n{c}"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn plain_question_marks_stay_text() {
    let dir = temp_dir();
    let input = dir.join("stdio_q.tuzo");
    let src = PROTOS.to_string()
        + r#"
int main(void) {
    int n = 0;
    NPPrintln(@"ready? no placeholder");
    NPPrintln(@"ready? value={}", n);
    NPPrintln(@"100%? literal");
    NPScanf(@" value? %?", &n);
    return n;
}
"#;
    fs::write(&input, src).unwrap();
    let output = dir.join("stdio_q.c");
    let run = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .env("LC_ALL", "C")
        .arg("-rewrite-tuzo")
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let c = fs::read_to_string(&output).unwrap();
    for want in [
        "__tuzo_NPPrintlnBytes(\"ready? no placeholder\");",
        "__tuzo_NPPrintlnBytes(\"ready? value=%d\", n);",
        "__tuzo_NPPrintlnBytes(\"100%%? literal\");",
        "__tuzo_NPScanfBytes(\" value? %d\", &n);",
    ] {
        assert!(c.contains(want), "missing {want}:\n{c}");
    }
    fs::remove_dir_all(dir).unwrap();
}
