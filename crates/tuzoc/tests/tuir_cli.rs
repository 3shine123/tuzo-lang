use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

fn temp_dir() -> std::path::PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("tuzoc-tuir-{}-{id}", std::process::id()));
    fs::create_dir_all(&path).unwrap();
    path
}

#[test]
fn cli_backends_emit_link_and_preserve_outputs_on_failure() {
    let dir = temp_dir();
    let input = dir.join("main.tuzo");
    fs::write(&input, "int add(int a, int b) { return a + b; } int main(void) { if (add(2, 3) == 5) { return 0; } return 1; }").unwrap();
    for optimization in ["-O0", "-O2"] {
        let executable = dir.join(format!("app-llvm{optimization}"));
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(Command::new(&executable).status().unwrap().success());
    }
    for action in ["-c", "-emit-llvm"] {
        let output = dir.join(format!("artifact-llvm{action}"));
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["--pipeline=tuir", "--tuir-backend=llvm", action])
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(fs::metadata(output).unwrap().len() > 0);
    }
    let rejected = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-tuir-backend", "c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("rejected-c"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("C backend"),
        "{}",
        String::from_utf8_lossy(&rejected.stderr)
    );
    let support = dir.join("support.c");
    let support_object = dir.join("support.o");
    fs::write(&support, "int support(int x) { return x + 1; }").unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    assert!(Command::new(compiler)
        .arg("-c")
        .arg(&support)
        .arg("-o")
        .arg(&support_object)
        .status()
        .unwrap()
        .success());
    fs::write(
        &input,
        "int support(int); int main(void) { if (support(4) == 5) { return 0; } return 1; }",
    )
    .unwrap();
    for backend in ["llvm"] {
        let executable = dir.join(format!("external-{backend}"));
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-tuir-backend", backend])
            .arg(&input)
            .arg(&support_object)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(Command::new(executable).status().unwrap().success());
    }
    let output = dir.join("keep");
    for flags in [
        vec![
            "-pipeline",
            "tuir",
            "-tuir-backend",
            "llvm",
            "-backend",
            "gcc",
        ],
        vec!["-pipeline", "tuir", "-emit-llvm"],
        vec!["-pipeline", "tuir", "-target", "unknown-target"],
        vec!["-pipeline", "tuir", "-emit-c", "-c"],
        vec!["-pipeline", "tuir", "-g"],
    ] {
        fs::write(&output, "keep").unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(flags)
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert_eq!(fs::read_to_string(&output).unwrap(), "keep");
    }
    fs::write(
        &input,
        "int missing(int); int main(void) { return missing(1); }",
    )
    .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-tuir-backend", "llvm"])
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert_eq!(fs::read_to_string(&output).unwrap(), "keep");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn scalar_conversions_match_clang_c() {
    let dir = temp_dir();
    let input = dir.join("conversions.tuzo");
    fs::write(
        &input,
        r#"
int identity(int x) { return x; }
_Bool normalize(int x) { return x; }
int logical(int x) { return x && 3; }
int main(void) {
    _Bool b = 2;
    int n = b;
    b = 0;
    int promoted = true + true;
    if (promoted == 2) {} else { return 3; }
    _Bool negative = 0 - 7;
    if (negative == 1) {} else { return 4; }
    _Bool assigned = false;
    int assignment = (assigned = 42);
    if (assignment == 1) {} else { return 5; }
    if ((true && 2) + (false || 7) == 2) {} else { return 6; }
    int iterations = 0;
    while (n) { n = 0; iterations = iterations + 1; }
    if (b) { return 1; }
    if (identity(true) == 1) {
        if ((int)(_Bool)2 == 1) {
            if (normalize(7)) {
                if (logical(2) == 1) {
                    if (iterations == 1) { return 0; }
                }
            }
        }
    }
    return 2;
}
"#,
    )
    .unwrap();
    let reference = dir.join("reference.c");
    let source = fs::read_to_string(&input).unwrap();
    fs::write(&reference, format!("#include <stdbool.h>\n{source}")).unwrap();
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new("clang")
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        assert!(expected.status.success());
        let output = dir.join(format!("app-llvm{optimization}"));
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(output).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
        assert_eq!(actual.stderr, expected.stderr);
    }
    let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-emit-tuir")
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.contains("int.convert"));
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c1_scalar_matrix_matches_clang_c() {
    let dir = temp_dir();
    let input = dir.join("c1_matrix.tuzo");
    fs::write(
        &input,
        r#"
int main(void) {
    int a = 17;
    int b = 5;
    if (a + b == 22) {} else { return 1; }
    if (a - b == 12) {} else { return 2; }
    if (a * b == 85) {} else { return 3; }
    if (a / b == 3) {} else { return 4; }
    if (a % b == 2) {} else { return 5; }
    int na = 0 - 17;
    if (na / b == 0 - 3) {} else { return 6; }
    if (na % b == 0 - 2) {} else { return 7; }

    unsigned int ua = 17u;
    unsigned int ub = 5u;
    if (ua + ub == 22u) {} else { return 8; }
    if (ua - ub == 12u) {} else { return 9; }
    if (ua * ub == 85u) {} else { return 10; }
    if (ua / ub == 3u) {} else { return 11; }
    if (ua % ub == 2u) {} else { return 12; }

    if ((a << 2) == 68) {} else { return 13; }
    if ((a >> 2) == 4) {} else { return 14; }
    if ((na >> 2) == 0 - 5) {} else { return 15; }
    unsigned int ushift = 0x80000000u;
    if ((ushift >> 4) == 134217728u) {} else { return 16; }
    if ((1u << 31) == 2147483648u) {} else { return 17; }
    int shift = 3;
    if ((a << shift) == 136) {} else { return 18; }

    if (a == 17 && b == 5) {} else { return 19; }
    if (a != 17 || b != 5) { return 20; }
    if (a < 18 && b <= 5) {} else { return 21; }
    if (a > 16 && b >= 5) {} else { return 22; }
    if (ua < 18u && ub <= 5u) {} else { return 23; }
    if (ua > 16u && ub >= 5u) {} else { return 24; }
    unsigned int umax = 4294967295u;
    if (umax > 0u && umax != 0u && umax == 4294967295u) {} else { return 25; }
    if (umax >= 4294967295u && umax <= 4294967295u) {} else { return 26; }
    if ((a == b) == 0 && (a != b) == 1) {} else { return 27; }

    double d = 1.5;
    double e = 2.25;
    double nanv = 0.0 / 0.0;
    if (d == d && e == e) {} else { return 28; }
    if (d != e && !(d == e)) {} else { return 29; }
    if (d < e && e > d) {} else { return 30; }
    if (d <= d && e >= e) {} else { return 31; }
    if (!(nanv == nanv) && nanv != nanv) {} else { return 32; }
    if (!(nanv < d) && !(nanv <= d)) {} else { return 33; }
    if (!(nanv > d) && !(nanv >= d)) {} else { return 34; }

    char sc = 0 - 1;
    if (sc == (char)(0 - 1)) {} else { return 35; }
    signed char ssc = 0 - 100;
    int fromssc = ssc;
    if (fromssc == 0 - 100) {} else { return 36; }
    unsigned char ucc = 200u;
    int fromucc = ucc;
    if (fromucc == 200) {} else { return 37; }
    short sh = 0 - 30000;
    int fromsh = sh;
    if (fromsh == 0 - 30000) {} else { return 38; }
    unsigned short ush = 60000u;
    int fromush = ush;
    if (fromush == 60000) {} else { return 39; }
    long l = 9000000000L;
    if (l == 9000000000L) {} else { return 40; }
    long froml = (long)(int)l;
    if (froml == 410065408L) {} else { return 41; }
    long long ll = 0 - 9000000000LL;
    if (ll == 0 - 9000000000LL) {} else { return 42; }
    unsigned long ul = 18446744073709551615UL;
    if (ul == 18446744073709551615UL) {} else { return 43; }
    unsigned long long ull = 0xFFFFFFFFFFFFFFFFULL;
    if (ull == 18446744073709551615ULL) {} else { return 44; }
    unsigned long long big = 9223372036854775808ULL;
    if (big + big == 0ULL) {} else { return 45; }

    int truncd = (int)(0.0 - 2.9);
    if (truncd == 0 - 2) {} else { return 46; }
    int truncd2 = (int)2.9;
    if (truncd2 == 2) {} else { return 47; }
    double fromint = 16777216;
    if (fromint == 16777216.0) {} else { return 48; }
    unsigned int fromdouble = (unsigned int)3000000000.0;
    if (fromdouble == 3000000000u) {} else { return 49; }
    float fl = (float)1.25;
    if ((double)fl == 1.25) {} else { return 50; }
    float fl2 = (float)16777217;
    if ((double)fl2 == 16777216.0) {} else { return 51; }

    _Bool bt = 5;
    if (bt == 1) {} else { return 52; }
    int boolsum = bt + bt;
    if (boolsum == 2) {} else { return 53; }
    _Bool nanb = nanv;
    if (nanb == 1) {} else { return 54; }
    _Bool zb = 0.0;
    if (zb == 0) {} else { return 55; }

    if (sizeof(char) == 1) {} else { return 56; }
    if (sizeof(short) == 2) {} else { return 57; }
    if (sizeof(int) == 4) {} else { return 58; }
    if (sizeof(long) == 8) {} else { return 59; }
    if (sizeof(long long) == 8) {} else { return 60; }
    if (sizeof(float) == 4) {} else { return 61; }
    if (sizeof(double) == 8) {} else { return 62; }
    if (_Alignof(char) == 1) {} else { return 63; }
    if (_Alignof(short) == 2) {} else { return 64; }
    if (_Alignof(int) == 4) {} else { return 65; }
    if (_Alignof(long) == 8) {} else { return 66; }
    if (_Alignof(double) == 8) {} else { return 67; }
    if (sizeof(long double) >= sizeof(double)) {} else { return 68; }

    if (051 == 41 && 0x2A == 42) {} else { return 69; }
    if (1U == 1u && 2L == 2l) {} else { return 70; }
    if (3LL == 3ll && 4UL == 4ul && 5ULL == 5ull) {} else { return 71; }
    if (0xFFFFFFFFu == 4294967295u) {} else { return 72; }

    const char *text = "hi";
    if (text[0] == 104 && text[1] == 105) {} else { return 73; }
    int value = 9;
    int *p = &value;
    *p = *p + 1;
    if (value == 10 && *p == 10) {} else { return 74; }

    return 0;
}
"#,
    )
    .unwrap();
    let reference = dir.join("reference.c");
    let source = fs::read_to_string(&input).unwrap();
    fs::write(&reference, format!("#include <stdbool.h>\n{source}")).unwrap();
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new("clang")
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        assert!(expected.status.success());
        let output = dir.join(format!("app-llvm{optimization}"));
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(output).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
        assert_eq!(actual.stderr, expected.stderr);
    }
    let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-emit-tuir")
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.contains("size.of"), "{text}");
    assert!(text.contains("18446744073709551615"), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c1_constant_errors_are_explicit() {
    let dir = temp_dir();
    for (name, body, message) in [
        (
            "divide.tuzo",
            "int main(void) { int x = 7 / 0; return x; }",
            "division by zero",
        ),
        (
            "remainder.tuzo",
            "int main(void) { int x = 7 % (2 - 2); return x; }",
            "remainder by zero",
        ),
        (
            "shift.tuzo",
            "int main(void) { int x = 1 << 40; return x; }",
            "shift count",
        ),
        (
            "negative_shift.tuzo",
            "int main(void) { int x = 1 << (0 - 3); return x; }",
            "shift count",
        ),
    ] {
        let input = dir.join(name);
        fs::write(&input, body).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-tuir-backend", "llvm"])
            .arg(&input)
            .arg("-o")
            .arg(dir.join("app"))
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(message), "{name}: {stderr}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn scalar_pointers_match_clang_c() {
    let dir = temp_dir();
    let input = dir.join("pointers.tuzo");
    fs::write(
        &input,
        r#"
int add_via(int *p) { return *p + 1; }
int *pick(int *a, int *b) { return b; }
void bump(int *p) { *p = *p + 2; }
int main(void) {
    int x = 5;
    int y = 40;
    int *p = &x;
    *p = *p + 1;
    bump(p);
    int *q = pick(&x, &y);
    *q = *q + 1;
    int *r = &x;
    if (r == p) {} else { return 1; }
    if (p == q) { return 2; }
    if (p != q) {} else { return 4; }
    if (*p == 8) {
        if (*q == 41) {
            if (add_via(&x) == 9) { return 0; }
        }
    }
    return 3;
}
"#,
    )
    .unwrap();
    let reference = dir.join("reference.c");
    let source = fs::read_to_string(&input).unwrap();
    fs::write(&reference, format!("#include <stdbool.h>\n{source}")).unwrap();
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new("clang")
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let output = dir.join(format!("app-llvm{optimization}"));
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(output).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
    }
    let exported = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-emit-tuir")
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.contains("ptr<"));
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    let llvm = tuzo_llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
    assert!(llvm.contains("define ptr @pick(ptr %v"));
    fs::write(
        &input,
        "int main(void) { int *p; int *q; p = p - q; return 0; }\n",
    )
    .unwrap();
    let rejected = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("pointer arithmetic"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn external_c_pointer_calls_link_through_llvm() {
    let dir = temp_dir();
    let input = dir.join("external_pointers.tuzo");
    fs::write(
        &input,
        r#"
int bump_ref(int *p);
int *select_ref(int *a, int *b);
int main(void) {
    int x = 4;
    int y = 9;
    if (bump_ref(&x) == 7) {} else { return 1; }
    if (x == 7) {} else { return 2; }
    int *q = select_ref(&x, &y);
    *q = *q + 1;
    if (y == 10) { return 0; }
    return 3;
}
"#,
    )
    .unwrap();
    let emitted = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-emit-tuir")
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    let llvm = tuzo_llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
    assert!(llvm.contains("declare i32 @bump_ref(ptr)"), "{llvm}");
    assert!(llvm.contains("declare ptr @select_ref(ptr, ptr)"), "{llvm}");
    let support = dir.join("support.c");
    fs::write(
        &support,
        "int bump_ref(int *p) { return *p += 3; }\nint *select_ref(int *a, int *b) { return b; }\n",
    )
    .unwrap();
    let reference = dir.join("reference.c");
    let source = fs::read_to_string(&input).unwrap();
    fs::write(
        &reference,
        format!(
            "#include <stdbool.h>\nint bump_ref(int *p) {{ return *p += 3; }}\nint *select_ref(int *a, int *b) {{ return b; }}\n{source}"
        ),
    )
    .unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new(&compiler)
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let path = dir.join("external.ll");
        fs::write(&path, &llvm).unwrap();
        let executable = dir.join(format!("external{optimization}"));
        let compiled = Command::new(&compiler)
            .args([optimization, "-Werror=implicit-function-declaration"])
            .arg(&path)
            .arg(&support)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn comparisons_and_negation_match_clang_c() {
    let dir = temp_dir();
    let input = dir.join("comparisons.tuzo");
    fs::write(
        &input,
        r#"
int main(void) {
    int a = 3;
    int b = 5;
    if (a != b) {} else { return 1; }
    if (a == b) { return 2; }
    if (a < b) {} else { return 3; }
    if (b > a) {} else { return 4; }
    if (a <= a) {} else { return 5; }
    if (b >= b) {} else { return 6; }
    if (a <= b) {} else { return 7; }
    if (b >= a) {} else { return 8; }
    _Bool t = !0;
    _Bool f = !5;
    int n = !0 + !0;
    if (t && !f && n == 2) {
        int x = 0;
        if (!x) {
            if (!(a > b)) { return 0; }
        }
    }
    return 9;
}
"#,
    )
    .unwrap();
    let reference = dir.join("reference.c");
    let source = fs::read_to_string(&input).unwrap();
    fs::write(&reference, format!("#include <stdbool.h>\n{source}")).unwrap();
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new("clang")
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let output = dir.join(format!("app-llvm{optimization}"));
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(output).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
    }
    let exported = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-emit-tuir")
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c_strings_match_clang_output() {
    let dir = temp_dir();
    let input = dir.join("strings.tuzo");
    fs::write(
        &input,
        r#"
int puts(const char *text);
void show(const char *text) { puts(text); }
int main(void) {
    puts("hello from tuir");
    const char *text = "pointer local";
    show(text);
    show("hello from tuir");
    return 0;
}
"#,
    )
    .unwrap();
    let exported = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-emit-tuir")
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert_eq!(text.matches("data @g").count(), 2, "{text}");
    assert!(text.contains("global.address @g0"), "{text}");
    assert!(text.contains("global.address @g1"), "{text}");
    assert!(text.contains("= c_char"), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    let llvm = tuzo_llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
    assert!(
        llvm.contains("@.g0 = private unnamed_addr constant [16 x i8]"),
        "{llvm}"
    );
    assert!(
        llvm.contains("@.g1 = private unnamed_addr constant [14 x i8]"),
        "{llvm}"
    );
    assert!(
        llvm.contains("getelementptr inbounds [16 x i8], ptr @.g0, i64 0, i64 0"),
        "{llvm}"
    );
    assert!(llvm.contains("declare i32 @puts(ptr)"), "{llvm}");

    let rejected = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-tuir-backend", "c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("rejected"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("C backend"),
        "{}",
        String::from_utf8_lossy(&rejected.stderr)
    );

    let reference = dir.join("reference.c");
    let source = fs::read_to_string(&input).unwrap();
    fs::write(&reference, format!("#include <stdio.h>\n{source}")).unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new(&compiler)
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let executable = dir.join(format!("strings{optimization}"));
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c_structs_match_clang_output() {
    let dir = temp_dir();
    let input = dir.join("structs.tuzo");
    fs::write(
        &input,
        r#"
int puts(const char *text);
struct Point { int x; int y; };
struct Pair { struct Point first; struct Point second; };

int sum(struct Point *p) { return p->x + p->y; }

int main(void) {
    struct Point p;
    p.x = 3;
    p.y = 4;
    struct Point *q = &p;
    q->x = q->x + 1;
    struct Pair pair;
    pair.first.x = p.x;
    pair.first.y = p.y + 1;
    if (sum(&p) == 8 && pair.first.y == 5) {
        puts("structs ok");
        return 0;
    }
    return 1;
}
"#,
    )
    .unwrap();
    let exported = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-emit-tuir")
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.contains("struct \"Point\""), "{text}");
    assert!(text.contains("struct \"Pair\""), "{text}");
    assert!(text.contains("field.address"), "{text}");
    assert!(text.contains("field.address %v"), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    assert!(module.verify().is_ok());
    let llvm = tuzo_llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
    assert!(
        llvm
            .lines()
            .any(|line| line.starts_with("%t") && line.contains("= type { i32, i32 }")),
        "{llvm}"
    );
    assert!(
        llvm
            .lines()
            .any(|line| line.starts_with("%t") && line.contains("= type { %t")),
        "{llvm}"
    );
    assert!(
        llvm.contains("getelementptr inbounds %t"),
        "{llvm}"
    );

    let rejected = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-tuir-backend", "c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("rejected"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    let stderr = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        stderr.contains("C backend")
            || stderr.contains("struct field addresses"),
        "{stderr}"
    );

    let reference = dir.join("reference.c");
    let source = fs::read_to_string(&input).unwrap();
    fs::write(&reference, format!("#include <stdio.h>\n{source}")).unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new(&compiler)
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let executable = dir.join(format!("structs{optimization}"));
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
    }

    for source in [
        "struct P { int x; int y; }; int main(void) { struct P a; struct P b; if (a == b) { return 0; } return 1; }",
        "struct P { struct P next; int x; }; int main(void) { struct P p; p.x = 1; return 0; }",
        "struct P; int main(void) { struct P *p; return 0; }",
    ] {
        fs::write(&input, source).unwrap();
        let unsupported = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            !unsupported.status.success(),
            "accepted: {source}"
        );
        assert!(
            String::from_utf8_lossy(&unsupported.stderr).contains("structs.tuzo:"),
            "{}",
            String::from_utf8_lossy(&unsupported.stderr)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn void_pointers_and_null_constants_match_clang_output() {
    let dir = temp_dir();
    let input = dir.join("void_pointers.tuzo");
    fs::write(
        &input,
        r#"
void *pick(int *a, void *fallback);

int main(void) {
    int x = 7;
    void *raw = NULL;
    if (raw != NULL) { return 1; }
    raw = pick(&x, NULL);
    if (!raw) { return 2; }
    int *p = (int *)raw;
    int *q = raw;
    char *bytes = (char *)p;
    int *back = (int *)bytes;
    *back = *back + 5;
    if (p == q && p == back && p != NULL) {
        if (*p == 12) { return 0; }
        return 3;
    }
    return 4;
}
"#,
    )
    .unwrap();
    let exported = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-emit-tuir")
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.contains("null.ptr"), "{text}");
    assert!(text.contains("ptr.cast"), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    assert!(module.verify().is_ok());
    let llvm = tuzo_llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
    assert!(llvm.contains("inttoptr i64 0 to ptr"), "{llvm}");
    assert!(llvm.contains("bitcast ptr"), "{llvm}");
    assert!(llvm.contains("declare ptr @pick(ptr, ptr)"), "{llvm}");

    let rejected = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-tuir-backend", "c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("rejected"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    let stderr = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        stderr.contains("C backend")
            || stderr.contains("C backend does not support null pointer constants")
            || stderr.contains("C backend does not support pointer casts"),
        "{stderr}"
    );

    let support = dir.join("support.c");
    fs::write(
        &support,
        "void *pick(int *a, void *fallback) { (void)fallback; return a; }\n",
    )
    .unwrap();
    let reference = dir.join("reference.c");
    let source = fs::read_to_string(&input).unwrap();
    fs::write(
        &reference,
        format!(
            "#include <stddef.h>\nvoid *pick(int *a, void *fallback) {{ (void)fallback; return a; }}\n{}",
            source
        ),
    )
    .unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new(&compiler)
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let path = dir.join("void_pointers.ll");
        fs::write(&path, &llvm).unwrap();
        let executable = dir.join(format!("void_pointers{optimization}"));
        let compiled = Command::new(&compiler)
            .args([optimization, "-Werror=implicit-function-declaration"])
            .arg(&path)
            .arg(&support)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
    }

    for source in [
        "int main(void) { void *v = NULL; v = v + 1; return 0; }",
        "int main(void) { int x = 1; int *p = &x; int *q = p; p = p + q; return 0; }",
        "int main(void) { int x = 1; int *p = &x; void *v = p; return p < v; }",
        "int main(void) { void *v; int x = *v; return x; }",
    ] {
        fs::write(&input, source).unwrap();
        let unsupported = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(!unsupported.status.success(), "accepted: {source}");
        let stderr = String::from_utf8_lossy(&unsupported.stderr);
        assert!(stderr.contains("void_pointers.tuzo:"), "{stderr}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn pointer_arithmetic_and_subscripts_match_clang_output() {
    let dir = temp_dir();
    let input = dir.join("pointer_walk.tuzo");
    fs::write(
        &input,
        r#"
void *arena(void);

int walk(void) {
    int *p = (int *)arena();
    p[0] = 5;
    int total = 0;
    int i = 0;
    while (i < 4) {
        total = total + p[i];
        i = i + 1;
    }
    int *mid = &p[1];
    int *q = p + 1;
    int *front = 1 + p;
    int *back = q - 1;
    int *r = q + 2;
    if (mid == q && front == q && back == p && q < r && r > q && r != q) {
        total = total + *(r - 1);
    }
    return total;
}

int main(void) {
    int result = walk();
    if (result == 15) { return 0; }
    return 1;
}
"#,
    )
    .unwrap();
    let exported = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-emit-tuir")
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.contains("ptr.offset"), "{text}");
    assert!(text.contains("cmp.slt"), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    assert!(module.verify().is_ok());
    let llvm = tuzo_llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
    assert!(llvm.contains("getelementptr inbounds i32"), "{llvm}");
    assert!(llvm.contains("icmp ult ptr"), "{llvm}");
    assert!(llvm.contains("declare ptr @arena()"), "{llvm}");

    let rejected = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-tuir-backend", "c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("rejected"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    let stderr = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        stderr.contains("C backend")
            || stderr.contains("C backend does not support pointer arithmetic"),
        "{stderr}"
    );

    let support = dir.join("support.c");
    fs::write(
        &support,
        "void *arena(void) { static int data[4] = {3, 1, 4, 1}; return data; }\n",
    )
    .unwrap();
    let reference = dir.join("reference.c");
    let source = fs::read_to_string(&input).unwrap();
    fs::write(
        &reference,
        format!(
            "void *arena(void) {{ static int data[4] = {{3, 1, 4, 1}}; return data; }}\n{}",
            source
        ),
    )
    .unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new(&compiler)
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let path = dir.join("pointer_walk.ll");
        fs::write(&path, &llvm).unwrap();
        let executable = dir.join(format!("pointer_walk{optimization}"));
        let compiled = Command::new(&compiler)
            .args([optimization, "-Werror=implicit-function-declaration"])
            .arg(&path)
            .arg(&support)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn char_values_and_string_subscripts_match_clang_output() {
    let dir = temp_dir();
    let input = dir.join("chars.tuzo");
    fs::write(
        &input,
        r#"
char bump(char x) { return (char)(x + 1); }

int scan(void) {
    const char *s = "hello";
    char c = 'a';
    char d = c + 1;
    char t = (char)300;
    char n = -1;
    int total = 0;
    int i = 0;
    while (i < 5) {
        if (s[i] == 'l') { total = total + 1; }
        i = i + 1;
    }
    if (s[1] == 'e' && c < d && d == 'b') { total = total + 10; }
    if (t == 44) { total = total + 1; }
    if (n < 0) { total = total + 1; }
    if (c && n) { total = total + 1; }
    char e = bump(c);
    if (e == 'b') { total = total + 1; }
    int wide = d;
    return total + wide;
}

int main(void) {
    int result = scan();
    if (result == 114) { return 0; }
    return 1;
}
"#,
    )
    .unwrap();
    let exported = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-emit-tuir")
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.contains("int.convert"), "{text}");
    assert!(text.contains("ptr.offset"), "{text}");
    assert!(text.contains("c_char"), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    assert!(module.verify().is_ok());
    let llvm = tuzo_llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
    assert!(llvm.contains("sext i8"), "{llvm}");
    assert!(llvm.contains("trunc i32"), "{llvm}");
    assert!(llvm.contains("icmp ne i8"), "{llvm}");
    assert!(llvm.contains("getelementptr inbounds i8"), "{llvm}");

    let rejected = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-tuir-backend", "c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("rejected"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    let stderr = String::from_utf8_lossy(&rejected.stderr);
    assert!(stderr.contains("C backend"), "{stderr}");

    let unsigned_char = dir.join("unsigned_char.tuzo");
    fs::write(
        &unsigned_char,
        "int main(void) { unsigned char c = 1; return c; }",
    )
    .unwrap();
    let supported = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-emit-tuir")
        .arg(&unsigned_char)
        .output()
        .unwrap();
    assert!(
        supported.status.success(),
        "{}",
        String::from_utf8_lossy(&supported.stderr)
    );

    let u8_char = dir.join("u8_char.tuzo");
    fs::write(&u8_char, "int main(void) { int x = u8'a'; return x; }").unwrap();
    let supported = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-emit-tuir")
        .arg(&u8_char)
        .output()
        .unwrap();
    assert!(supported.status.success(), "{}", String::from_utf8_lossy(&supported.stderr));

    let reference = dir.join("reference.c");
    let source = fs::read_to_string(&input).unwrap();
    fs::write(&reference, &source).unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new(&compiler)
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let path = dir.join("chars.ll");
        fs::write(&path, &llvm).unwrap();
        let executable = dir.join(format!("chars{optimization}"));
        let compiled = Command::new(&compiler)
            .args([optimization, "-Werror=implicit-function-declaration"])
            .arg(&path)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn function_pointers_match_clang_output() {
    let dir = temp_dir();
    let input = dir.join("fnptr.tuzo");
    fs::write(
        &input,
        r#"
int add1(int x) { return x + 1; }
int twice(int x) { return x + x; }

int apply(int (*fn)(int), int value) { return fn(value); }

int main(void) {
    int (*fp)(int) = add1;
    int (*copy)(int) = &add1;
    if (fp(3) != 4) { return 1; }
    if (copy(4) != 5) { return 2; }
    if (apply(add1, 6) != 7) { return 3; }
    if (apply(twice, 6) != 12) { return 4; }
    fp = &twice;
    if (fp(3) != 6) { return 5; }
    if (fp == copy) { return 6; }
    if (!fp) { return 7; }
    int (*none)(int) = 0;
    if (none != 0) { return 8; }
    if (fp != 0) { return 0; }
    return 9;
}
"#,
    )
    .unwrap();
    let exported = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-emit-tuir")
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let parsed = tuir::parse_text(&text).unwrap().module;
    let function_type = parsed.types.iter().position(|ty| matches!(ty, tuir::Type::Function(_))).unwrap();
    assert!(text.contains(&format!("type %t{function_type} = func(")), "{text}");
    assert!(text.contains("fn.address"), "{text}");
    assert!(text.contains("call.indirect"), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    assert!(module.verify().is_ok());
    // Zero-cost shape: a function address is the bare symbol at every use,
    // and the indirect call is LLVM's ordinary `call`.
    let llvm = tuzo_llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
    assert!(llvm.contains("store ptr @add1, ptr"), "{llvm}");
    assert!(llvm.contains("store ptr @twice, ptr"), "{llvm}");
    assert!(llvm.contains("call i32 @apply(ptr @add1, i32 %"), "{llvm}");
    assert!(llvm.contains("call i32 @apply(ptr @twice, i32 %"), "{llvm}");
    assert!(llvm.contains("icmp eq ptr"), "{llvm}");

    let rejected = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-tuir-backend", "c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("rejected"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    let stderr = String::from_utf8_lossy(&rejected.stderr);
    assert!(stderr.contains("C backend"), "{stderr}");

    let variadic = dir.join("variadic.tuzo");
    fs::write(
        &variadic,
        "int main(void) { int (*fp)(int, ...) = 0; return fp == 0; }",
    )
    .unwrap();
    let unsupported = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-emit-tuir")
        .arg(&variadic)
        .output()
        .unwrap();
    assert!(!unsupported.status.success());
    let stderr = String::from_utf8_lossy(&unsupported.stderr);
    assert!(stderr.contains("variadic function pointer"), "{stderr}");

    let reference = dir.join("reference.c");
    let source = fs::read_to_string(&input).unwrap();
    fs::write(&reference, &source).unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new(&compiler)
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let path = dir.join("fnptr.ll");
        fs::write(&path, &llvm).unwrap();
        let executable = dir.join(format!("fnptr{optimization}"));
        let compiled = Command::new(&compiler)
            .args([optimization, "-Werror=implicit-function-declaration"])
            .arg(&path)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn scalar_loops_run_through_both_backends() {
    let dir = temp_dir();
    let input = dir.join("loops.tuzo");
    fs::write(
        &input,
        r#"int main(void) {
    int sum = 0;
    int i = 0;
    while (i < 4) { sum = sum + i; i = i + 1; }
    do { sum = sum + 1; i = i - 1; } while (0 < i);
    for (i = 0; i < 6; i = i + 1) {
        if (i == 2) { continue; }
        if (i == 5) { break; }
        sum = sum + 1;
    }
    do { break; } while (sum < 0);
    for (;;) { break; }
    while (false) { sum = 99; }
    for (int j = 0; j < 3; j = j + 1) {
        int k = 0;
        while (k < 3) { k = k + 1; if (k == 2) { continue; } sum = sum + 1; }
    }
    for (int unused = 0; unused < 1; unused = unused + 1) { break; }
    _Bool skipped = false && ((sum = 99) == 99);
    _Bool skipped_or = true || ((sum = 99) == 99);
    _Bool taken = true && ((sum = sum + 1) == 21);
    _Bool combined = skipped_or && taken;
    if (combined) { if (sum == 21) { return 0; } }
    return 1;
}
"#,
    )
    .unwrap();
    for (backend, optimization) in [("llvm", "-O0"), ("llvm", "-O2")] {
        let output = dir.join(format!("loops-{backend}{optimization}"));
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-tuir-backend", backend, optimization])
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(Command::new(&output).status().unwrap().success());
    }
    let exported = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-emit-tuir")
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    let llvm = tuzo_llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
    let mut entry = false;
    for line in llvm.lines() {
        if line.starts_with("bb") && line.ends_with(':') {
            entry = line == "bb0:";
        }
        if line.contains(" = alloca ") {
            assert!(entry, "{line}");
        }
    }
    for source in [
        "int main(void) { void *p = 0; return *p; }",
        "int main(void) { int *p; return p < (void *)p; }",
    ] {
        let unsupported = dir.join("unsupported.tuzo");
        fs::write(&unsupported, source).unwrap();
        let rejected = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir"])
            .arg(&unsupported)
            .output()
            .unwrap();
        assert!(!rejected.status.success());
        assert!(
            String::from_utf8_lossy(&rejected.stderr).contains("unsupported.tuzo:"),
            "{}",
            String::from_utf8_lossy(&rejected.stderr)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn source_origins_follow_imports_and_macro_source_columns() {
    let dir = temp_dir();
    let leaf = dir.join("leaf.htu");
    let middle = dir.join("middle.htu");
    let input = dir.join("main.tuzo");
    let line = "int imported(int x) { return EXPAND + x; }";
    fs::write(&leaf, format!("#define EXPAND (1 + 2 + 3)\n{line}\n")).unwrap();
    fs::write(&middle, "#import \"leaf.htu\"\n").unwrap();
    fs::write(
        &input,
        "#import \"middle.htu\"\nvoid noop(void) {}\nint main(void) { return imported(4); }\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-emit-tuir")
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    let imported = module
        .functions
        .iter()
        .find(|f| f.name == "imported")
        .unwrap();
    let origin = imported.origin.as_ref().unwrap();
    assert_eq!(
        std::path::Path::new(&origin.file).canonicalize().unwrap(),
        leaf.canonicalize().unwrap()
    );
    assert_eq!((origin.line, origin.column), (2, 1));
    let add = imported.blocks[0].instructions.last().unwrap();
    let tuir::Instruction::IntBin {
        op: tuir::IntBinOp::Add,
        origin: Some(origin),
        ..
    } = add
    else {
        panic!("{add:?}")
    };
    assert_eq!(origin.line, 2);
    assert_eq!(origin.column as usize, line.find("EXPAND").unwrap() + 1);
    let noop = module.functions.iter().find(|f| f.name == "noop").unwrap();
    assert!(noop.blocks[0].terminator_origin.as_ref().unwrap().synthetic);
    fs::write(&leaf, "int imported(int x) { int y = 1; return y + &y; }\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-emit-tuir")
        .arg(&input)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(
        diagnostic.contains(&format!("{}:1:", leaf.display())),
        "{diagnostic}"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn scalar_source_runs_through_both_backends() {
    let dir = temp_dir();
    let input = dir.join("choose.tuzo");
    fs::write(&input, "int choose(int a, int b) {\n  int x = a + b;\n  { int x = 99; x = x - 1; }\n  if (x < 10) { int y = x - 1; x = y; } else { x = 10; }\n  if (true) { return x; } else { return 99; }\n}\n").unwrap();
    let emitted = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("--emit-tuir")
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    for (index, block) in module.functions[0].blocks.iter().enumerate() {
        if index > 0 {
            assert!(block.origin.as_ref().unwrap().synthetic);
        }
        if matches!(block.terminator, Some(tuir::Terminator::Jump { .. })) {
            assert!(block.terminator_origin.as_ref().unwrap().synthetic);
        }
    }
    let harness = dir.join("harness.c");
    fs::write(&harness, "extern int choose(int, int);\nint main(void) { return choose(2, 3) != 4 || choose(8, 3) != 10 || choose(-7, 2) != -6; }\n").unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for (name, source) in [(
        "choose.ll",
        tuzo_llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap(),
    )] {
        let path = dir.join(name);
        fs::write(&path, source).unwrap();
        for optimization in ["-O0", "-O2"] {
            let executable = dir.join(format!("{name}{optimization}"));
            let compiled = Command::new(&compiler)
                .arg(optimization)
                .arg(&path)
                .arg(&harness)
                .arg("-o")
                .arg(&executable)
                .output()
                .unwrap();
            assert!(
                compiled.status.success(),
                "{name}: {}",
                String::from_utf8_lossy(&compiled.stderr)
            );
            assert!(
                Command::new(&executable).status().unwrap().success(),
                "{name} {optimization}"
            );
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn direct_calls_run_through_both_backends() {
    let dir = temp_dir();
    let input = dir.join("calls.tuzo");
    fs::write(&input, "void noop(void); int increment(int); _Bool small(int); int recurse(int); int even(int); int odd(int);\nvoid noop(void) {}\nint choose(int x) { noop(); increment(x); if (small(x)) { return increment(increment(x)); } else { return increment(10); } }\nint increment(int x) { return x + 1; }\n_Bool small(int x) { return x < 10; }\nint recurse(int n) { if (n < 1) { return 0; } return recurse(n - 1) + 1; }\nint even(int n) { if (n < 1) { return 1; } return odd(n - 1); }\nint odd(int n) { if (n < 1) { return 0; } return even(n - 1); }\n").unwrap();
    let emitted = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-emit-tuir")
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.contains("call @f0()"));
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    let harness = dir.join("harness.c");
    fs::write(&harness, "extern int choose(int), recurse(int), even(int), odd(int); int main(void) { return choose(3) != 5 || choose(20) != 11 || choose(-3) != -1 || recurse(7) != 7 || even(8) != 1 || odd(8) != 0 || odd(7) != 1; }\n").unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for (name, source) in [(
        "calls.ll",
        tuzo_llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap(),
    )] {
        let path = dir.join(name);
        fs::write(&path, source).unwrap();
        for optimization in ["-O0", "-O2"] {
            let executable = dir.join(format!("{name}{optimization}"));
            let compiled = Command::new(&compiler)
                .args([optimization, "-Werror=implicit-function-declaration"])
                .arg(&path)
                .arg(&harness)
                .arg("-o")
                .arg(&executable)
                .output()
                .unwrap();
            assert!(
                compiled.status.success(),
                "{name}: {}",
                String::from_utf8_lossy(&compiled.stderr)
            );
            assert!(
                Command::new(&executable).status().unwrap().success(),
                "{name} {optimization}"
            );
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn external_c_calls_link_through_both_backends() {
    let dir = temp_dir();
    let input = dir.join("external.tuzo");
    fs::write(&input, "int external_add(int, int); void external_set(int); int external_get(void); int external_add(int, int);\nint invoke(int x) { external_set(x); return external_add(external_get(), 7); }\n").unwrap();
    let emitted = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-emit-tuir")
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let mut module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    assert_eq!(
        module
            .functions
            .iter()
            .filter(|f| f.external.is_some())
            .count(),
        3
    );
    let add = module
        .functions
        .iter_mut()
        .find(|f| f.name == "external_add")
        .unwrap();
    add.external.as_mut().unwrap().link_name = "support_add".into();
    let text = tuir::print_text(&module, None).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    let support = dir.join("support.c");
    fs::write(&support, "static int stored; int support_add(int a, int b) { return a + b; } void external_set(int x) { stored = x; } int external_get(void) { return stored; } extern int invoke(int); int main(void) { return invoke(5) != 12 || invoke(-10) != -3; }\n").unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for (name, source) in [(
        "external.ll",
        tuzo_llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap(),
    )] {
        let path = dir.join(name);
        fs::write(&path, source).unwrap();
        for optimization in ["-O0", "-O2"] {
            let executable = dir.join(format!("{name}{optimization}"));
            let compiled = Command::new(&compiler)
                .args([optimization, "-Werror=implicit-function-declaration"])
                .arg(&path)
                .arg(&support)
                .arg("-o")
                .arg(&executable)
                .output()
                .unwrap();
            assert!(
                compiled.status.success(),
                "{name}: {}",
                String::from_utf8_lossy(&compiled.stderr)
            );
            assert!(
                Command::new(&executable).status().unwrap().success(),
                "{name} {optimization}"
            );
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn direct_calls_reject_unrepresented_signatures() {
    let dir = temp_dir();
    for (name, source, message) in [
        (
            "conflict",
            "int later(int); void later(int); int first(void) { return 0; }",
            "conflicting",
        ),
        (
            "external_pointer_to_array",
            "int later(int (*rows)[2]); int first(void) { return 0; }",
            "array types are outside the TUIR slice",
        ),
        (
            "external_bool",
            "_Bool later(int); int first(int x) { if (later(x)) { return 1; } return 0; }",
            "unsupported external C declaration",
        ),
        (
            "conversion",
            "int take(int x) { return x; } int first(void) { int x = 1; return take(&x); }",
            "outside the TUIR",
        ),
    ] {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, source).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .arg("-emit-tuir")
            .arg(&input)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!input.with_extension("tuir").exists());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn emit_tuir_writes_default_suffix_and_rejects_unsupported_source() {
    let dir = temp_dir();
    let input = dir.join("scalar.tuzo");
    fs::write(
        &input,
        "int add(int a, int b) { return a + b; }\nint main(void) { return 0; }\n",
    )
    .unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-emit-tuir")
        .arg(&input)
        .status()
        .unwrap();
    assert!(status.success());

    let output = input.with_extension("tuir");
    let text = fs::read_to_string(&output).unwrap();
    let parsed = tuir::parse_text(&text).unwrap();
    assert!(parsed.module.verify().is_ok());
    assert!(text.contains("add %v0, %v1"));
    let main = parsed
        .module
        .functions
        .iter()
        .find(|f| f.name == "main")
        .unwrap();
    assert!(main.signature.params.is_empty());
    assert!(main.params.is_empty());

    let unsupported = dir.join("unsupported.tuzo");
    fs::write(
        &unsupported,
        "int main(void) { puts(\"hello\"); return 0; }\n",
    )
    .unwrap();
    let output = unsupported.with_extension("tuir");
    let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .arg("-emit-tuir")
        .arg(&unsupported)
        .arg("-o")
        .arg(&output)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(!output.exists());

    fs::remove_dir_all(dir).unwrap();
}

/// The O1 object slice links the prebuilt runtime + Foundation archives, so the
/// dispatch tests skip when a dependency was never built in this checkout.
struct FoundationLibs {
    link: Vec<String>,
    slots: Option<PathBuf>,
}

fn foundation_libs() -> Option<FoundationLibs> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)?
        .to_path_buf();
    let runtime = root.join("target/debug/libtuzo.a");
    let library = root.join("target/foundation/libtuzofoundation.a");
    if !runtime.exists() || !library.exists() {
        return None;
    }
    let slots = root.join("target/foundation/libtuzofoundation.slots");
    Some(FoundationLibs {
        link: vec![
            "-L".into(),
            runtime.parent()?.display().to_string(),
            "-ltuzo".into(),
            "-L".into(),
            library.parent()?.display().to_string(),
            "-ltuzofoundation".into(),
        ],
        slots: slots.exists().then_some(slots),
    })
}

fn run_status(path: &Path) -> i32 {
    Command::new(path)
        .status()
        .unwrap()
        .code()
        .expect("program exited via signal")
}

#[test]
fn object_dispatch_matches_clang_c() {
    let Some(libs) = foundation_libs() else {
        eprintln!("skip: build target/debug/libtuzo.a and target/foundation/libtuzofoundation.a first");
        return;
    };
    let dir = temp_dir();
    let input = dir.join("counter.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>

@interface Counter : NPObject {
    int _value;
}
- (int)value;
- (void)setValue:(int)v;
- (int)add:(int)x;
@end

@implementation Counter
- (int)value { return _value; }
- (void)setValue:(int)v { _value = v; }
- (int)add:(int)x { _value = _value + x; return _value; }
@end

int main(void) {
    Counter *c = [[Counter alloc] init];
    [c setValue:40];
    return [c add:2];
}
"#,
    )
    .unwrap();
    let reference = dir.join("reference.c");
    fs::write(
        &reference,
        r#"
struct Counter { int value; };
static int counter_add(struct Counter *self, int x) {
    self->value = self->value + x;
    return self->value;
}
int main(void) {
    struct Counter c = {0};
    c.value = 40;
    return counter_add(&c, 2);
}
"#,
    )
    .unwrap();
    let expected_bin = dir.join("reference");
    assert!(Command::new("clang")
        .arg("-O0")
        .arg(&reference)
        .arg("-o")
        .arg(&expected_bin)
        .status()
        .unwrap()
        .success());
    let expected = run_status(&expected_bin);
    assert_eq!(expected, 42);

    for optimization in ["-O0", "-O2"] {
        let executable = dir.join(format!("app{optimization}"));
        let mut command = Command::new(env!("CARGO_BIN_EXE_tuzoc"));
        command.args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization]);
        if let Some(slots) = &libs.slots {
            command.arg("--slots").arg(slots);
        }
        let result = command
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(run_status(&executable), expected);
    }

    let mut command = Command::new(env!("CARGO_BIN_EXE_tuzoc"));
    command.arg("-emit-tuir");
    if let Some(slots) = &libs.slots {
        command.arg("--slots").arg(slots);
    }
    let result = command.arg(&input).output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.contains("TUZO_CLASS_$_Counter"));
    assert!(text.contains("TUZO_VTABLE_$_Counter"));
    assert!(text.contains("T_Counter$IM_setValue$A_1"));
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);

    let ir = tuzo_llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
    let ir_path = dir.join("counter.ll");
    fs::write(&ir_path, ir).unwrap();
    let executable = dir.join("roundtrip");
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let result = Command::new(compiler)
        .args(["-x", "ir"])
        .arg(&ir_path)
        .args(&libs.link)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(run_status(&executable), expected);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn object_inheritance_override_and_nil_messages_match_clang_c() {
    let Some(libs) = foundation_libs() else {
        eprintln!("skip: build target/debug/libtuzo.a and target/foundation/libtuzofoundation.a first");
        return;
    };
    let dir = temp_dir();
    let input = dir.join("inherit.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>

@interface Base : NPObject {
    int _b;
}
- (int)b;
- (void)setB:(int)v;
@end

@implementation Base
- (int)b { return _b; }
- (void)setB:(int)v { _b = v; }
@end

@interface Child : Base {
    int _c;
}
- (int)c;
- (void)setC:(int)v;
- (int)b;
@end

@implementation Child
- (int)c { return _c; }
- (void)setC:(int)v { _c = v; }
- (int)b { return _b + _c; }
@end

int touch(int *p) { *p = *p + 1; return 7; }

int main(void) {
    Child *x = [[Child alloc] init];
    [x setB:3];
    [x setC:4];
    Base *n = nil;
    int nil_value = [n b];
    if (nil_value != 0) { return 1; }
    [n setB:9];
    if ([x b] != 7) { return 2; }
    if ([x c] != 4) { return 3; }
    int calls = 0;
    [n setB:touch(&calls)];
    if (calls != 0) { return 5; }
    [x setB:touch(&calls)];
    if (calls != 1) { return 6; }
    if ([x b] != 11) { return 7; }
    return 0;
}
"#,
    )
    .unwrap();
    let reference = dir.join("reference.c");
    fs::write(
        &reference,
        r#"
struct Base { int b; };
struct Child { struct Base base; int c; };
static int base_b(struct Base *self) { return self->b; }
static void base_setb(struct Base *self, int v) { self->b = v; }
static int child_c(struct Child *self) { return self->c; }
static void child_setc(struct Child *self, int v) { self->c = v; }
static int child_b(struct Child *self) { return self->base.b + self->c; }
static int touch(int *p) { *p = *p + 1; return 7; }
int main(void) {
    struct Child x = {{0}, 0};
    base_setb(&x.base, 3);
    child_setc(&x, 4);
    struct Base *n = 0;
    int nil_value = n != 0 ? base_b(n) : 0;
    if (nil_value != 0) { return 1; }
    if (n != 0) { base_setb(n, 9); }
    if (child_b(&x) != 7) { return 2; }
    if (child_c(&x) != 4) { return 3; }
    int calls = 0;
    if (n != 0) { base_setb(n, touch(&calls)); }
    if (calls != 0) { return 5; }
    base_setb(&x.base, touch(&calls));
    if (calls != 1) { return 6; }
    if (child_b(&x) != 11) { return 7; }
    return 0;
}
"#,
    )
    .unwrap();
    let expected_bin = dir.join("reference");
    assert!(Command::new("clang")
        .arg("-O0")
        .arg(&reference)
        .arg("-o")
        .arg(&expected_bin)
        .status()
        .unwrap()
        .success());
    let expected = run_status(&expected_bin);
    assert_eq!(expected, 0);

    // No slot manifest on the first pass: exercises the alphabetical
    // public-first fallback ordering.
    for (index, optimization) in ["-O0", "-O2"].into_iter().enumerate() {
        let executable = dir.join(format!("app{optimization}"));
        let mut command = Command::new(env!("CARGO_BIN_EXE_tuzoc"));
        command.args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization]);
        if index > 0 {
            if let Some(slots) = &libs.slots {
                command.arg("--slots").arg(slots);
            }
        }
        let result = command
            .args(&libs.link)
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(run_status(&executable), expected);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn object_slice_rejections_are_explicit() {
    let Some(_libs) = foundation_libs() else {
        eprintln!("skip: build target/debug/libtuzo.a and target/foundation/libtuzofoundation.a first");
        return;
    };
    let dir = temp_dir();
    let cases: [(&str, &str, &str); 4] = [
        (
            "super",
            r#"
#import <Foundation/Foundation.htu>
@interface Base : NPObject
- (int)b;
@end
@implementation Base
- (int)b { return 0; }
@end
@interface Child : Base
- (int)c;
@end
@implementation Child
- (int)c { return [super b]; }
@end
int main(void) { Child *c = [[Child alloc] init]; return [c c]; }
"#,
            "`super` sends are outside the O1 slice",
        ),
        (
            "classmethod",
            r#"
#import <Foundation/Foundation.htu>
@interface Factory : NPObject
+ (id)make;
@end
@implementation Factory
+ (id)make { return nil; }
@end
int main(void) { return 0; }
"#,
            "class method `+make` implementation is outside the O1 slice",
        ),
        (
            "variadic",
            r#"
#import <Foundation/Foundation.htu>
@interface Logger : NPObject
- (void)log:(int)x, ...;
@end
@implementation Logger
- (void)log:(int)x, ... { }
@end
int main(void) { return 0; }
"#,
            "variadic method `log:` is outside the O1 slice",
        ),
        (
            "unity",
            r#"
#import <Foundation/Foundation.tuzo>
@interface Counter : NPObject { int _value; }
- (int)value;
@end
@implementation Counter
- (int)value { return _value; }
@end
int main(void) { Counter *c = [[Counter alloc] init]; return [c value]; }
"#,
            "is outside this TU's owner set; the O1 slice requires declaration-only Foundation",
        ),
    ];
    for (name, source, message) in cases {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, source).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir"])
            .arg("--emit-tuir")
            .arg(&input)
            .output()
            .unwrap();
        assert!(!result.status.success(), "{name} was accepted");
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains(message), "{name}: {stderr}");
    }
    fs::remove_dir_all(dir).unwrap();
}

const BLOCK_CAPTURE_SOURCE: &str = r#"
int putchar(int c);
int apply(int (^f)(int), int value) { return f(value); }

int main(void) {
    int base = 40;
    int (^inc)(int) = ^int(int v) { return base + v; };
    if (inc(2) != 42) { return 1; }

    int (^square)(int) = ^int(int v) { return v + v; };
    int (^pick)(int) = inc;
    pick = square;
    if (pick(5) != 10) { return 2; }

    if (apply(inc, 2) != 42) { return 3; }
    if (apply(^int(int v) { return v + 1; }, 41) != 42) { return 4; }

    char letter = 'A';
    _Bool flag = 1;
    int (^mix)(int) = ^int(int v) { if (flag) { return base + (int)letter; } return v + (int)letter; };
    if (mix(0) != 105) { return 5; }

    int value = 7;
    int *p = &value;
    int (^deref)(void) = ^int(void) { return *p; };
    if (deref() != 7) { return 6; }

    int snapshot = 1;
    int (^read)(void) = ^int(void) { return snapshot; };
    snapshot = 2;
    if (read() != 1) { return 7; }

    void (^emit)(int) = ^void(int v) { putchar(v); };
    emit(79);
    emit(75);
    putchar(10);

    if ((^int(int v) { return v + 1; })(41) != 42) { return 8; }
    if (apply(^int(int v) { return base + v; }, 2) != 42) { return 9; }
    return 0;
}
"#;

#[test]
fn block_captures_match_clang_c() {
    let dir = temp_dir();
    let input = dir.join("blocks.tuzo");
    fs::write(&input, BLOCK_CAPTURE_SOURCE).unwrap();

    let reference = dir.join("reference.c");
    fs::write(&reference, BLOCK_CAPTURE_SOURCE).unwrap();
    let reference_bin = dir.join("reference");
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    assert!(Command::new(&compiler)
        .args(["-fblocks", "-O0"])
        .arg(&reference)
        .arg("-o")
        .arg(&reference_bin)
        .status()
        .unwrap()
        .success());
    let expected = run_status(&reference_bin);
    assert_eq!(expected, 0);

    for optimization in ["-O0", "-O2"] {
        let executable = dir.join(format!("blocks{optimization}"));
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(run_status(&executable), expected);
    }

    let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.contains("\"__tuzo_block_invoke_"));
    assert!(text.contains("\" internal ("));
    assert!(text.contains("call.block"));
    let module = tuir::parse_text(&text).unwrap().module;
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);

    let ir = tuzo_llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
    let ir_path = dir.join("blocks.ll");
    fs::write(&ir_path, ir).unwrap();
    let executable = dir.join("roundtrip");
    let result = Command::new(&compiler)
        .args(["-x", "ir"])
        .arg(&ir_path)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(run_status(&executable), expected);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn block_captures_interop_with_clang_libclosure() {
    let dir = temp_dir();
    let support = dir.join("support.c");
    fs::write(
        &support,
        r#"
#include <Block.h>
typedef int (^IntBlock)(int);
int invoke_c(IntBlock f, int v) { return f(v); }
int copy_invoke(IntBlock f, int v) {
    IntBlock g = _Block_copy(f);
    int r = g(v);
    _Block_release(g);
    return r;
}
"#,
    )
    .unwrap();
    let support_object = dir.join("support.o");
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    assert!(Command::new(&compiler)
        .args(["-fblocks", "-c"])
        .arg(&support)
        .arg("-o")
        .arg(&support_object)
        .status()
        .unwrap()
        .success());

    let input = dir.join("interop.tuzo");
    fs::write(
        &input,
        r#"
typedef int (^IntBlock)(int);
int invoke_c(IntBlock f, int v);
int copy_invoke(IntBlock f, int v);
int main(void) {
    int base = 40;
    IntBlock inc = ^int(int v) { return base + v; };
    if (invoke_c(inc, 2) != 42) { return 1; }
    if (copy_invoke(inc, 2) != 42) { return 2; }
    return 0;
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let executable = dir.join(format!("interop{optimization}"));
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg(&support_object)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(run_status(&executable), 0);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn block_self_capture_in_method_body_runs() {
    let Some(libs) = foundation_libs() else {
        eprintln!("skip: build target/debug/libtuzo.a and target/foundation/libtuzofoundation.a first");
        return;
    };
    let dir = temp_dir();
    let input = dir.join("self_capture.tuzo");
    fs::write(
        &input,
        r#"
#import <Foundation/Foundation.htu>

@interface Counter : NPObject {
    int _value;
}
- (int)value;
- (int)run;
@end

@implementation Counter
- (int)value { return 42; }
- (int)run {
    int (^f)(void) = ^int(void) { return [self value]; };
    return f();
}
@end

int main(void) {
    Counter *c = [[Counter alloc] init];
    if ([c run] != 42) { return 1; }
    return 0;
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let executable = dir.join(format!("self_capture{optimization}"));
        let mut command = Command::new(env!("CARGO_BIN_EXE_tuzoc"));
        command.args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization]);
        if let Some(slots) = &libs.slots {
            command.arg("--slots").arg(slots);
        }
        let result = command
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(run_status(&executable), 0);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn block_slice_rejections_are_explicit() {
    let dir = temp_dir();
    let cases: [(&str, &str, &str); 9] = [
        (
            "block_qual",
            "int main(void) { __block int x = 1; int (^f)(void) = ^int(void) { return x; }; return f(); }",
            "`__block` declarations are outside the TUIR block slice",
        ),
        (
            "nested",
            "int main(void) { int (^f)(void) = ^int(void) { int (^g)(void) = ^int(void) { return 1; }; return g(); }; return f(); }",
            "nested block literals are outside the TUIR block slice",
        ),
        (
            "returned",
            "typedef int (^IntBlock)(int);\nIntBlock make(void) { return ^int(int v) { return v; }; }\nint main(void) { return make()(1); }",
            "returning a block value would escape the creating frame",
        ),
        (
            "static_local",
            "int main(void) { static int (^f)(void); return 0; }",
            "static Block locals are outside the TUIR block slice",
        ),
        (
            "global",
            "int (^saved)(void);\nint main(void) { return 0; }",
            "block-typed globals are outside the TUIR block slice",
        ),
        (
            "captured_assignment",
            "int main(void) { int x = 1; int (^f)(void) = ^int(void) { x = 2; return x; }; return f(); }",
            "assignment to a block-captured variable is outside the TUIR block slice",
        ),
        (
            "struct_capture",
            "struct Pair { int a; int b; };\nint main(void) { struct Pair p; p.a = 1; int (^f)(void) = ^int(void) { return p.a; }; return f(); }",
            "capturing a struct value is outside the TUIR block slice",
        ),
        (
            "block_capture",
            "int main(void) { int (^inner)(void) = ^int(void) { return 1; }; int (^outer)(void) = ^int(void) { return inner(); }; return outer(); }",
            "capturing a block value is outside the TUIR block slice",
        ),
        (
            "async_literal",
            "int apply(int (^f)(void)) { return f(); }\nint main(void) { return apply(async ^ int { return 1; }); }",
            "type is outside the TUIR minimum slice",
        ),
    ];
    for (name, source, message) in cases {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, source).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir"])
            .arg("--emit-tuir")
            .arg(&input)
            .output()
            .unwrap();
        assert!(!result.status.success(), "{name} was accepted");
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains(message), "{name}: {stderr}");
    }
    fs::remove_dir_all(dir).unwrap();
}

const C2_HEADER_PROGRAM: &str = r#"#import <stdlib.h>
#import <string.h>
#import <math.h>
#import <stdio.h>

int main(void) {
    char *buf = malloc(8);
    if (buf == 0) { return 1; }
    buf[0] = 104;
    buf[1] = 105;
    buf[2] = 0;
    puts(buf);
    if (strlen(buf) != 2) { free(buf); return 2; }
    if (sqrt(81.0) != 9.0) { free(buf); return 3; }
    free(buf);
    return 0;
}
"#;

#[test]
fn c2_header_externs_match_clang_c() {
    let dir = temp_dir();
    let input = dir.join("header.tuzo");
    fs::write(&input, C2_HEADER_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(
        &reference,
        C2_HEADER_PROGRAM.replace("#import", "#include"),
    )
    .unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new(&compiler)
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let executable = dir.join(format!("header{optimization}"));
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
        assert_eq!(actual.stderr, expected.stderr);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c2_header_externs_declare_only_referenced_functions() {
    let dir = temp_dir();
    let input = dir.join("header.tuzo");
    fs::write(&input, C2_HEADER_PROGRAM).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    let find = |name: &str| {
        module
            .functions
            .iter()
            .find(|function| function.name == name)
            .unwrap_or_else(|| panic!("missing TUIR function `{name}`: {text}"))
    };
    let mut externals: Vec<&str> = module
        .functions
        .iter()
        .filter(|function| function.external.is_some())
        .map(|function| function.name.as_str())
        .collect();
    externals.sort_unstable();
    assert_eq!(externals, ["free", "malloc", "puts", "sqrt", "strlen"]);
    for name in ["free", "malloc", "puts", "sqrt", "strlen"] {
        let function = find(name);
        let external = function.external.as_ref().unwrap();
        assert_eq!(external.domain, "c", "{name}");
        assert_eq!(external.link_name, name, "{name}");
        assert_eq!(external.calling_convention, "c", "{name}");
        assert_eq!(function.linkage, tuir::Linkage::External, "{name}");
        assert!(function.blocks.is_empty(), "{name}");
    }
    for absent in ["printf", "exit", "atoi", "abs", "sin"] {
        assert!(
            !module.functions.iter().any(|function| function.name == absent),
            "unreferenced header declaration `{absent}` leaked into TUIR: {text}"
        );
    }
    let value_ty = |ty: tuir::TypeId| module.types[ty].clone();
    let malloc = find("malloc");
    assert_eq!(malloc.signature.params.len(), 1);
    assert_eq!(value_ty(malloc.signature.params[0]), tuir::Type::CULong);
    assert!(matches!(
        value_ty(malloc.signature.result),
        tuir::Type::Pointer(_)
    ));
    let strlen = find("strlen");
    assert_eq!(value_ty(strlen.signature.result), tuir::Type::CULong);
    let sqrt = find("sqrt");
    assert_eq!(value_ty(sqrt.signature.params[0]), tuir::Type::CDouble);
    assert_eq!(value_ty(sqrt.signature.result), tuir::Type::CDouble);
    let puts = find("puts");
    assert!(matches!(
        value_ty(puts.signature.params[0]),
        tuir::Type::Pointer(_)
    ));
    assert_eq!(value_ty(puts.signature.result), tuir::Type::CInt);
    assert_eq!(module.functions[0].name, "main");
    assert!(find("main").external.is_none());
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c2_static_function_keeps_internal_linkage() {
    let dir = temp_dir();
    let input = dir.join("static_fn.tuzo");
    fs::write(
        &input,
        "static int twice(int v) { return v + v; }\n\
         static int unused(int v) { return v; }\n\
         int main(void) { if (twice(21) != 42) { return 1; } return 0; }\n",
    )
    .unwrap();
    let emit = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    let twice = module
        .functions
        .iter()
        .find(|function| function.name == "twice")
        .unwrap();
    assert_eq!(twice.linkage, tuir::Linkage::Internal, "{text}");
    assert!(twice.external.is_none(), "{text}");
    assert!(text.contains("function @f0 \"twice\" internal ("), "{text}");
    let llvm = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args([
            "-pipeline",
            "tuir",
            "-tuir-backend",
            "llvm",
            "-emit-llvm",
        ])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("static.ll"))
        .output()
        .unwrap();
    assert!(
        llvm.status.success(),
        "{}",
        String::from_utf8_lossy(&llvm.stderr)
    );
    let ir = fs::read_to_string(dir.join("static.ll")).unwrap();
    assert!(ir.contains("define internal i32 @twice(i32"), "{ir}");
    assert!(ir.contains("define internal i32 @unused(i32"), "{ir}");
    let executable = dir.join("static_fn");
    let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-tuir-backend", "llvm"])
        .arg(&input)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(run_status(&executable), 0);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c4c_source_va_list_operations_obey_dialect_rules() {
    let dir = temp_dir();
    let input = dir.join("va_list.tuzo");
    let source = "#import <stdarg.h>\nint collect(int count, ...) { va_list ap; va_list copy; va_start(ap, count); va_copy(copy, ap); int value = va_arg(copy, int); va_end(copy); va_end(ap); return value; }\n";
    fs::write(&input, source).unwrap();
    let emitted = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-std=c17", "-pipeline", "tuir", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(emitted.status.success(), "{}", String::from_utf8_lossy(&emitted.stderr));
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.9\n"), "{text}");
    let parsed = tuir::parse_text(&text).unwrap();
    let function = parsed.module.functions.iter().find(|function| function.name == "collect").unwrap();
    for opname in ["va.start", "va.copy", "va.arg", "va.end"] {
        assert!(text.contains(opname), "missing {opname}:\n{text}");
    }
    assert!(!text.contains("external @"), "unexpected external va_* declaration:\n{text}");
    assert!(function.blocks.iter().flat_map(|block| &block.instructions).all(|instruction| {
        !matches!(instruction, tuir::Instruction::VaStart { origin: None, .. }
            | tuir::Instruction::VaCopy { origin: None, .. }
            | tuir::Instruction::VaArg { origin: None, .. }
            | tuir::Instruction::VaEnd { origin: None, .. })
    }), "va_list operations must preserve source origins");

    let c23 = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-std=c23", "-pipeline", "tuir", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(c23.status.success(), "{}", String::from_utf8_lossy(&c23.stderr));

    fs::write(&input, "#import <stdarg.h>\nint collect(int count, ...) { va_list ap; va_start(ap); return 0; }\n").unwrap();
    let old_dialect = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-std=c17", "-pipeline", "tuir", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(!old_dialect.status.success());
    assert!(
        String::from_utf8_lossy(&old_dialect.stderr).contains("va_start expects 2 arguments"),
        "{}",
        String::from_utf8_lossy(&old_dialect.stderr)
    );
    let c23 = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-std=c23", "-pipeline", "tuir", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(c23.status.success(), "{}", String::from_utf8_lossy(&c23.stderr));

    for (invalid, diagnostic) in [
        (
            "#import <stdarg.h>\nint collect(int first, int last, ...) { va_list ap; va_start(ap, first); return 0; }\n",
            "must name the last fixed parameter",
        ),
        (
            "#import <stdarg.h>\nint collect(int count) { va_list ap; va_start(ap, count); return 0; }\n",
            "requires a variadic function definition",
        ),
    ] {
        fs::write(&input, invalid).unwrap();
        let rejected = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-std=c17", "-pipeline", "tuir", "-emit-tuir"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(!rejected.status.success());
        assert!(
            String::from_utf8_lossy(&rejected.stderr).contains(diagnostic),
            "{}",
            String::from_utf8_lossy(&rejected.stderr)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn c4c_variadic_signature_links_with_clang() {
    let dir = temp_dir();
    let source = dir.join("definition.tuzo");
    let caller = dir.join("caller.c");
    let reference = dir.join("reference.c");
    let definition = "int take_fixed(int n, ...) { return n * 2; }\n";
    fs::write(&source, definition).unwrap();
    fs::write(&reference, "int take_fixed(int n, ...) { return n + n; }\n").unwrap();
    fs::write(&caller, "#include <stdio.h>\nint take_fixed(int, ...);\nint main(void) { printf(\"%d\\n\", take_fixed(21, 1.5, 10)); return 0; }\n").unwrap();
    let emitted = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-emit-tuir"])
        .arg(&source)
        .output()
        .unwrap();
    assert!(emitted.status.success(), "{}", String::from_utf8_lossy(&emitted.stderr));
    let text = fs::read_to_string(source.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.9\n"), "{text}");
    let parsed = tuir::parse_text(&text).unwrap();
    assert_eq!(tuir::print_text(&parsed.module, parsed.target.as_deref()).unwrap(), text);
    assert!(tuir::parse_text(&text.replacen("0.9", "0.8", 1)).is_err());
    let ir = tuzo_llvm_backend::emit_llvm_ir(&parsed.module, Some("arm64-apple-darwin")).unwrap();
    assert!(ir.contains("define i32 @take_fixed(i32 %v0, ...)"), "{ir}");
    for target in [None, Some("x86_64-apple-darwin")] {
        assert!(tuzo_llvm_backend::emit_llvm_ir(&parsed.module, target).unwrap_err().contains("variadic definitions require arm64-apple-darwin"));
    }
    let ir_path = dir.join("definition.ll");
    fs::write(&ir_path, ir).unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for opt in ["-O0", "-O2"] {
        let run = |definition: &std::path::Path, name: &str| {
            let executable = dir.join(name);
            let built = Command::new(&clang)
                .arg(opt)
                .arg(definition)
                .arg(&caller)
                .arg("-o")
                .arg(&executable)
                .output()
                .unwrap();
            assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
            Command::new(executable).output().unwrap()
        };
        let expected = run(&reference, "reference");
        let actual = run(&ir_path, "actual");
        assert!(expected.status.success());
        assert_eq!(actual.status.code(), expected.status.code(), "{opt}");
        assert_eq!(actual.stdout, expected.stdout, "{opt}");
    }
    fs::remove_dir_all(dir).unwrap();
}

const C2_VARIADIC_PROGRAM: &str = r#"#import <stdio.h>

int main(void) {
    char c = 65;
    float f = 2.5f;
    long n = 7;
    printf("hi %d %c %s %f %ld\n", 42, c, "x", 1.5, n);
    printf("f=%f\n", f);
    return 0;
}
"#;

#[test]
fn c2_variadic_printf_matches_clang_c() {
    let dir = temp_dir();
    let input = dir.join("variadic.tuzo");
    fs::write(&input, C2_VARIADIC_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(
        &reference,
        C2_VARIADIC_PROGRAM.replace("#import", "#include"),
    )
    .unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new(&compiler)
            .args(["-std=c11", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let executable = dir.join(format!("variadic{optimization}"));
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
        assert_eq!(actual.stderr, expected.stderr);
    }

    let emit = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.3\n"), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    let printf = module
        .functions
        .iter()
        .find(|function| function.name == "printf")
        .unwrap();
    assert!(printf.signature.variadic, "{text}");
    assert_eq!(printf.signature.params.len(), 1);
    assert!(matches!(
        module.types[printf.signature.params[0]],
        tuir::Type::Pointer(_)
    ));
    let declaration = text
        .lines()
        .find(|line| line.contains("\"printf\""))
        .unwrap();
    assert!(declaration.contains(", ...) ->"), "{declaration}");
    assert!(
        declaration.ends_with("external \"c\" \"printf\" \"c\""),
        "{declaration}"
    );

    let call = module
        .functions
        .iter()
        .flat_map(|function| &function.blocks)
        .flat_map(|block| &block.instructions)
        .find_map(|instruction| match instruction {
            tuir::Instruction::Call {
                function, args, ..
            } if module.functions[*function].name == "printf" && args.len() == 6 => Some(args),
            _ => None,
        })
        .unwrap();
    let ty = |operand| {
        module
            .operand_type(operand)
            .map(|id| module.types[id].clone())
    };
    assert_eq!(ty(&call[1]), Some(tuir::Type::CInt));
    assert_eq!(ty(&call[2]), Some(tuir::Type::CInt));
    assert!(matches!(ty(&call[3]), Some(tuir::Type::Pointer(_))));
    assert_eq!(ty(&call[4]), Some(tuir::Type::CDouble));
    assert_eq!(ty(&call[5]), Some(tuir::Type::CLong));

    let llvm = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args([
            "-pipeline",
            "tuir",
            "-tuir-backend",
            "llvm",
            "-emit-llvm",
        ])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("variadic.ll"))
        .output()
        .unwrap();
    assert!(
        llvm.status.success(),
        "{}",
        String::from_utf8_lossy(&llvm.stderr)
    );
    let ir = fs::read_to_string(dir.join("variadic.ll")).unwrap();
    assert!(ir.contains("declare i32 @printf(ptr, ...)"), "{ir}");
    assert!(ir.contains("call i32 (ptr, ...) @printf("), "{ir}");
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);

    let c_backend = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-tuir-backend", "c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("variadic.c"))
        .output()
        .unwrap();
    assert!(!c_backend.status.success());
    assert!(
        String::from_utf8_lossy(&c_backend.stderr)
            .contains("C backend does not support variadic functions"),
        "{}",
        String::from_utf8_lossy(&c_backend.stderr)
    );
    fs::remove_dir_all(dir).unwrap();
}

const C2_ENUM_HEADER: &str = r#"#ifndef TUZO_ENUM_H
#define TUZO_ENUM_H
enum color { RED = 1, GREEN, BLUE = RED + 4 };
typedef enum color color_t;
typedef enum { FLAG_A = 8, FLAG_B = FLAG_A << 1 } flags_t;
enum wide { WIDE = 0x100000000LL };
enum small : unsigned char { SMALL_A = 200, SMALL_B = 255 };
enum neg { NEG = -3, NEG2 = -1 };
enum unused_tag { UNUSED = 9 };
#endif
"#;

const C2_ENUM_PROGRAM: &str = r#"#import <stdio.h>
#import <colors.h>

enum mode { MODE_A = 1, MODE_B = MODE_A << 3 };

int sum(enum color c, flags_t f) { return c + f; }

int main(void) {
    enum color c = BLUE;
    color_t c2 = GREEN;
    flags_t f = FLAG_B;
    enum small s = SMALL_B;
    enum neg n = NEG;
    if (c != 5) { return 1; }
    if (c2 != 2) { return 2; }
    if (f != 16) { return 3; }
    if (s != 255) { return 4; }
    if (n != -3) { return 5; }
    if (sum(c, f) != 21) { return 6; }
    if (WIDE != 4294967296L) { return 7; }
    if (MODE_B != 8) { return 8; }
    printf("%d %d %d %d %d\n", c, c2, f, s, n);
    return 0;
}
"#;

#[test]
fn c2_enum_constants_and_types_match_clang_c() {
    let dir = temp_dir();
    fs::write(dir.join("colors.h"), C2_ENUM_HEADER).unwrap();
    let input = dir.join("enums.tuzo");
    fs::write(&input, C2_ENUM_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(
        &reference,
        C2_ENUM_PROGRAM.replace("#import", "#include"),
    )
    .unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new(&compiler)
            .args(["-std=c23", optimization, "-I"])
            .arg(&dir)
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let executable = dir.join(format!("enums{optimization}"));
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization, "-I"])
            .arg(&dir)
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
        assert_eq!(actual.stderr, expected.stderr);
    }

    let emit = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-emit-tuir", "-I"])
        .arg(&dir)
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    let constants: Vec<(tuir::Type, String)> = module
        .functions
        .iter()
        .flat_map(|function| &function.blocks)
        .flat_map(|block| &block.instructions)
        .filter_map(|instruction| match instruction {
            tuir::Instruction::IntConst { ty, value, .. } => {
                Some((module.types[*ty].clone(), value.clone()))
            }
            _ => None,
        })
        .collect();
    assert!(constants.contains(&(tuir::Type::CInt, "5".into())), "{text}");
    assert!(constants.contains(&(tuir::Type::CInt, "2".into())), "{text}");
    assert!(constants.contains(&(tuir::Type::CUChar, "255".into())), "{text}");
    assert!(constants.contains(&(tuir::Type::CInt, "-3".into())), "{text}");
    assert!(
        constants.contains(&(tuir::Type::CLong, "4294967296".into())),
        "{text}"
    );
    assert!(constants.contains(&(tuir::Type::CInt, "8".into())), "{text}");

    let sum = module
        .functions
        .iter()
        .find(|function| function.name == "sum")
        .unwrap();
    let params: Vec<_> = sum
        .signature
        .params
        .iter()
        .map(|ty| module.types[*ty].clone())
        .collect();
    assert_eq!(params, vec![tuir::Type::CInt, tuir::Type::CInt]);

    // An unused enum emits nothing, and no enumerator becomes a symbol.
    assert!(!text.contains("UNUSED"), "{text}");
    assert!(!text.contains("unused_tag"), "{text}");
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    fs::remove_dir_all(dir).unwrap();
}

// C2d: `FILE *` travels through the header `struct __sFILE` tag; `stdout` is
// the header macro `__stdoutp`, `errno` is `(*__error())`. Both are lowered as
// the C compiler would, and the stream name never becomes a symbol of its own.
// C3a/C3b later import the `__sFILE` layout itself (function-pointer members
// included), while `struct __sFILEX` stays opaque behind its pointer.
const C2D_PROGRAM: &str = r#"#import <errno.h>
#import <stdio.h>

int main(void) {
    fputs("hi\n", stdout);
    fprintf(stdout, "n=%d\n", 7);
    errno = 0;
    FILE *missing = fopen("/definitely/not/here", "r");
    if (missing != 0) {
        return 2;
    }
    fprintf(stdout, "errno=%d\n", errno);
    if (errno == 2) {
        return 0;
    }
    return 1;
}
"#;

#[test]
fn c2d_external_objects_and_opaque_streams_match_clang_c() {
    let dir = temp_dir();
    let input = dir.join("streams.tuzo");
    fs::write(&input, C2D_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(&reference, C2D_PROGRAM.replace("#import", "#include")).unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new(&compiler)
            .args(["-std=c23", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let executable = dir.join(format!("streams{optimization}"));
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
        assert_eq!(actual.stderr, expected.stderr);
    }

    let emit = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.5"), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    assert!(module.verify().is_ok());
    assert!(text.contains("opaque \"__sFILEX\""), "{text}");
    let file_ty = module
        .types
        .iter()
        .position(|ty| matches!(ty, tuir::Type::Struct { name, .. } if name == "__sFILE"))
        .expect("a complete header struct __sFILE must lower to a real struct");
    let tuir::Type::Struct { fields, .. } = &module.types[file_ty] else {
        unreachable!();
    };
    let close = fields
        .iter()
        .find(|field| field.name == "_close")
        .expect("_close field");
    assert!(
        matches!(module.types[close.ty], tuir::Type::Function(_)),
        "{text}"
    );
    let stdout_ty = module
        .globals
        .iter()
        .find_map(|global| match &global.data {
            tuir::GlobalData::Extern(symbol) if symbol.name == "__stdoutp" => Some(symbol.ty),
            _ => None,
        })
        .expect("stdout must lower to the declared __stdoutp object");
    assert!(
        matches!(module.types[stdout_ty], tuir::Type::Pointer(inner) if inner == file_ty),
        "{text}"
    );
    assert!(
        module
            .functions
            .iter()
            .any(|function| function.name == "__error" && function.external.is_some()),
        "{text}"
    );
    // The macro names themselves are never emitted as symbols.
    assert!(!text.contains("\"stdout\""), "{text}");
    assert!(!text.contains("\"errno\""), "{text}");
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c2d_opaque_and_macro_rejections_are_explicit() {
    let dir = temp_dir();
    for (name, source, message) in [
        (
            "opaque_by_value",
            "#import <stdio.h>\nint main(void) { struct __sFILEX x; return 0; }\n",
            "incomplete struct `__sFILEX` is outside the TUIR struct slice",
        ),
        (
            "opaque_member",
            "#import <stdio.h>\nint main(void) { FILE *f = stdout; return f->_extra->_ldata; }\n",
            "requires its layout",
        ),
        (
            "layout_only_field",
            "#import <stdio.h>\nint main(void) { FILE *f = stdout; return f->_close != 0; }\n",
            "function-pointer struct fields are layout-only",
        ),
        (
            "macro_constant",
            "#import <stdio.h>\nint main(void) { return EOF; }\n",
            "outside the TUIR C2d slice",
        ),
    ] {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, source).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .arg("-emit-tuir")
            .arg(&input)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!input.with_extension("tuir").exists(), "{name}");
    }
    fs::remove_dir_all(dir).unwrap();
}

// C2e: a header `static inline` body is compiled by the C path (the header
// text is part of the TU), while TUIR registers the name and rejects any
// reference with a named capability error instead of emitting an external
// symbol. Header attributes are classified: diagnostics/inline hints are
// ignorable, ABI-shaping or unknown spellings are rejected when referenced.
const C2E_INLINE_HEADER: &str = r#"static inline int bump(int x) { return x * 2 + 1; }
"#;

const C2E_INLINE_PROGRAM: &str = r#"#import <inline.h>

int main(void) {
    return bump(20);
}
"#;

const C2E_ATTRIBUTE_HEADER: &str = r#"__attribute__((__noreturn__)) void stop(int code);
__attribute__((__format__(__printf__, 1, 2))) int say(const char *format, ...);
int plain(int x);
"#;

const C2E_ATTRIBUTE_PROGRAM: &str = r#"#import <attrs.h>

int main(void) {
    say("n=%d\n", plain(3));
    if (plain(0) != 0) { stop(2); }
    return 0;
}
"#;

#[test]
fn c2e_header_static_and_attributes() {
    let dir = temp_dir();
    fs::write(dir.join("inline.h"), C2E_INLINE_HEADER).unwrap();
    let input = dir.join("inline.tuzo");
    fs::write(&input, C2E_INLINE_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(&reference, C2E_INLINE_PROGRAM.replace("#import", "#include")).unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new(&compiler)
            .args(["-std=c23", optimization, "-I"])
            .arg(&dir)
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let executable = dir.join(format!("inline{optimization}"));
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args([optimization, "-I"])
            .arg(&dir)
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), Some(41));
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
    }

    fs::write(dir.join("attrs.h"), C2E_ATTRIBUTE_HEADER).unwrap();
    let annotated = dir.join("attrs.tuzo");
    fs::write(&annotated, C2E_ATTRIBUTE_PROGRAM).unwrap();
    let emit = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-emit-tuir", "-I"])
        .arg(&dir)
        .arg(&annotated)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(annotated.with_extension("tuir")).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    assert!(module.verify().is_ok());
    for name in ["say", "plain", "stop"] {
        assert!(
            module
                .functions
                .iter()
                .any(|function| function.name == name && function.external.is_some()),
            "{name}: {text}"
        );
    }
    // Accepted attributes shape the C declaration only; they never leak into
    // the TUIR text or add extra declarations.
    assert!(!text.contains("noreturn"), "{text}");
    assert!(!text.contains("format"), "{text}");
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);

    for (name, header, body, message) in [
        (
            "static_inline",
            "static inline int bump(int x) { return x * 2 + 1; }\n",
            "static_inline.tuzo",
            "requires inline compilation",
        ),
        (
            "static_proto",
            "static int hidden(int x);\n",
            "static_proto.tuzo",
            "requires inline compilation",
        ),
        (
            "vector_attribute",
            "int vec(int x) __attribute__((vector_size(16)));\n",
            "vector_attribute.tuzo",
            "vector_size",
        ),
        (
            "parameter_attribute",
            "int sized(char *p __attribute__((pass_object_size(0))));\n",
            "parameter_attribute.tuzo",
            "parameter attribute",
        ),
        (
            "unknown_attribute",
            "int odd(int x) __attribute__((frobnicate));\n",
            "unknown_attribute.tuzo",
            "frobnicate",
        ),
    ] {
        let header_path = dir.join(format!("{name}.h"));
        fs::write(&header_path, header).unwrap();
        let source = dir.join(body);
        fs::write(
            &source,
            format!(
                "#import <{name}.h>\n\nint main(void) {{\n    {call}\n    return 0;\n}}\n",
                call = match name {
                    "static_inline" => "return bump(20);",
                    "static_proto" => "return hidden(1);",
                    "vector_attribute" => "return vec(1);",
                    "parameter_attribute" => "char *p = 0; return sized(p);",
                    _ => "return odd(1);",
                }
            ),
        )
        .unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-emit-tuir", "-I"])
            .arg(&dir)
            .arg(&source)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!source.with_extension("tuir").exists(), "{name}");
    }
    fs::remove_dir_all(dir).unwrap();
}

// C2e: an extern parameter may itself be a function pointer (`qsort`'s
// comparator), which the verifier admits and LLVM prints as a plain `ptr`.
const C2E_QSORT_PROGRAM: &str = r#"#import <stdlib.h>

int compare(const void *a, const void *b) {
    return *(const int *)a - *(const int *)b;
}

int main(void) {
    int *values = (int *)malloc(3 * sizeof(int));
    values[0] = 3;
    values[1] = 1;
    values[2] = 2;
    qsort(values, 3, sizeof(int), compare);
    int ok = values[0] == 1 && values[1] == 2 && values[2] == 3;
    free(values);
    if (ok) { return 123; }
    return 1;
}
"#;

#[test]
fn c2e_extern_function_pointer_parameters() {
    let dir = temp_dir();
    let input = dir.join("qsort.tuzo");
    fs::write(&input, C2E_QSORT_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(&reference, C2E_QSORT_PROGRAM.replace("#import", "#include")).unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new(&compiler)
            .args(["-std=c23", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let executable = dir.join(format!("qsort{optimization}"));
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), Some(123));
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
        assert_eq!(actual.stderr, expected.stderr);
    }

    let emit = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    assert!(module.verify().is_ok());
    let qsort = module
        .functions
        .iter()
        .find(|function| function.name == "qsort" && function.external.is_some())
        .expect("qsort must be declared as an external C function");
    let comparator = *qsort.signature.params.last().unwrap();
    let tuir::Type::Function(signature) = &module.types[comparator] else {
        panic!("qsort comparator must be a function type: {text}");
    };
    assert_eq!(signature.params.len(), 2);
    assert!(!signature.variadic);
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    fs::remove_dir_all(dir).unwrap();
}

// C3a: a complete header aggregate supplies real layout, so `struct stat` can
// be held by value, passed by address and read through `.st_size`. The layout
// is differential-checked against clang, field by field, from the TUIR type
// table itself.
const C3A_STAT_PROGRAM: &str = r#"#import <sys/stat.h>

int main(void) {
    struct stat st;
    if (stat("/", &st) != 0) {
        return 2;
    }
    if (st.st_size >= 0) {
        return 0;
    }
    return 1;
}
"#;

const C3A_LAYOUT_REFERENCE: &str = r#"#include <stddef.h>
#include <stdio.h>
#include <sys/stat.h>

int main(void) {
    printf("%zu %zu %zu %zu\n",
           sizeof(struct stat),
           offsetof(struct stat, st_size),
           offsetof(struct stat, st_qspare),
           sizeof(struct timespec));
    return 0;
}
"#;

/// Natural LP64 layout of one TUIR type: (size, alignment). Only the types a
/// C3a header aggregate can contain are modeled; anything else yields `None`.
fn c3a_layout(module: &tuir::Module, id: usize) -> Option<(u64, u64)> {
    Some(match &module.types[id] {
        tuir::Type::CChar
        | tuir::Type::CSChar
        | tuir::Type::CUChar
        | tuir::Type::I8
        | tuir::Type::Bool => (1, 1),
        tuir::Type::CShort | tuir::Type::CUShort => (2, 2),
        tuir::Type::CInt | tuir::Type::CUInt | tuir::Type::CFloat | tuir::Type::I32 => (4, 4),
        tuir::Type::CLong
        | tuir::Type::CULong
        | tuir::Type::CLongLong
        | tuir::Type::CULongLong
        | tuir::Type::CDouble
        | tuir::Type::I64
        | tuir::Type::Pointer(_)
        | tuir::Type::Function(_) => (8, 8),
        tuir::Type::Array { element, length } => {
            let (size, align) = c3a_layout(module, *element)?;
            (size * length, align)
        }
        tuir::Type::Struct { fields, .. } => {
            let mut offset = 0u64;
            let mut align = 1u64;
            for field in fields {
                let (size, field_align) = c3a_layout(module, field.ty)?;
                offset = offset.div_ceil(field_align) * field_align + size;
                align = align.max(field_align);
            }
            (offset.div_ceil(align) * align, align)
        }
        _ => return None,
    })
}

fn c3a_field_offset(module: &tuir::Module, id: usize, name: &str) -> Option<u64> {
    let tuir::Type::Struct { fields, .. } = &module.types[id] else {
        return None;
    };
    let mut offset = 0u64;
    for field in fields {
        let (size, align) = c3a_layout(module, field.ty)?;
        offset = offset.div_ceil(align) * align;
        if field.name == name {
            return Some(offset);
        }
        offset += size;
    }
    None
}

#[test]
fn c3a_header_stat_layout_matches_clang() {
    let dir = temp_dir();
    let input = dir.join("stat.tuzo");
    fs::write(&input, C3A_STAT_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(&reference, C3A_STAT_PROGRAM.replace("#import", "#include")).unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new(&compiler)
            .args(["-std=c23", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let executable = dir.join(format!("stat{optimization}"));
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
        assert_eq!(actual.stderr, expected.stderr);
    }

    let emit = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.5"), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    assert!(module.verify().is_ok());
    let stat_ty = module
        .types
        .iter()
        .position(|ty| matches!(ty, tuir::Type::Struct { name, .. } if name == "stat"))
        .expect("a complete header struct stat must lower to a real struct");
    let tuir::Type::Struct { fields, .. } = &module.types[stat_ty] else {
        unreachable!();
    };
    assert_eq!(fields.len(), 18, "{text}");
    let spare = fields
        .iter()
        .find(|field| field.name == "st_qspare")
        .expect("st_qspare field");
    assert!(
        matches!(
            module.types[spare.ty],
            tuir::Type::Array { element, length: 2 }
                if module.types[element] == tuir::Type::CLongLong
        ),
        "{text}"
    );
    let stat_function = module
        .functions
        .iter()
        .find_map(|function| match &function.external {
            Some(external) if external.link_name == "stat" => Some(function),
            _ => None,
        })
        .expect("stat must be an external C function");
    let buffer = *stat_function.signature.params.last().unwrap();
    assert!(
        matches!(
            module.types[buffer],
            tuir::Type::Pointer(inner) if inner == stat_ty
        ),
        "{text}"
    );
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);

    // The layout must match clang exactly, field offsets included.
    let layout_reference = dir.join("layout.c");
    fs::write(&layout_reference, C3A_LAYOUT_REFERENCE).unwrap();
    let layout_binary = dir.join("layout");
    let layout_build = Command::new(&compiler)
        .args(["-std=c23"])
        .arg(&layout_reference)
        .arg("-o")
        .arg(&layout_binary)
        .output()
        .unwrap();
    assert!(
        layout_build.status.success(),
        "{}",
        String::from_utf8_lossy(&layout_build.stderr)
    );
    let clang_layout = Command::new(layout_binary).output().unwrap();
    assert!(clang_layout.status.success());
    let numbers: Vec<u64> = String::from_utf8_lossy(&clang_layout.stdout)
        .split_whitespace()
        .map(|value| value.parse().unwrap())
        .collect();
    let (stat_size, _) = c3a_layout(&module, stat_ty).unwrap();
    let size_offset = c3a_field_offset(&module, stat_ty, "st_size").unwrap();
    let spare_offset = c3a_field_offset(&module, stat_ty, "st_qspare").unwrap();
    assert_eq!(
        numbers,
        vec![stat_size, size_offset, spare_offset, 16],
        "{text}"
    );
    fs::remove_dir_all(dir).unwrap();
}

// C3d models header unions, bit-fields, packed fields and flexible array
// members; a non-literal array length remains a named capability error.
#[test]
fn c3a_header_aggregate_rejections_are_explicit() {
    let dir = temp_dir();
    fs::write(
        dir.join("bad.h"),
        r#"union U { int i; float f; };
struct WithUnion { union U u; int x; };
struct WithBitfield { unsigned a : 3; unsigned b : 5; };
struct WithFlexible { int count; char data[]; };
enum { N = 4 };
struct WithSymbolic { int values[N]; };
"#,
    )
    .unwrap();
    for (name, declaration, field, message) in [(
        "with_symbolic",
        "struct WithSymbolic v;",
        "v.values[0] = 1; return v.values[0];",
        "array length must be a positive integer literal",
    )] {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(
            &input,
            format!("#import <bad.h>\n\nint main(void) {{\n    {declaration}\n    {field}\n}}\n"),
        )
        .unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-emit-tuir", "-I"])
            .arg(&dir)
            .arg(&input)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!input.with_extension("tuir").exists(), "{name}");
    }
    fs::remove_dir_all(dir).unwrap();
}


const C3B_LOCAL_ARRAYS_PROGRAM: &str = r#"#import <stdio.h>

struct Row { int a[3]; };

int sum(int *a, int n) {
    int total = 0;
    int i = 0;
    while (i < n) { total = total + a[i]; i = i + 1; }
    return total;
}

int pick(int a[][3]) { return a[1][2]; }

int main(void) {
    int arr[4];
    int i = 0;
    while (i < 4) { arr[i] = i * i; i = i + 1; }
    struct Row row;
    row.a[0] = 10;
    row.a[1] = 20;
    row.a[2] = 30;
    int m[2][3];
    int r = 0;
    while (r < 2) {
        int c = 0;
        while (c < 3) { m[r][c] = r * 3 + c; c = c + 1; }
        r = r + 1;
    }
    char word[3];
    word[0] = 'T';
    word[1] = 'u';
    word[2] = 'z';
    printf("%d %d %d %d %c%c%c\n",
           sum(arr, 4), sum(row.a, 3), sum(m[0], 3), pick(m),
           word[0], word[1], word[2]);
    return 0;
}
"#;

// C3b: local arrays are objects, decay is the explicit `array.decay`
// conversion, array parameters are adjusted to pointers, and the whole
// surface agrees with clang C23 rather than with generated C.
#[test]
fn c3b_local_arrays_and_decay_match_clang() {
    let dir = temp_dir();
    let input = dir.join("arrays.tuzo");
    fs::write(&input, C3B_LOCAL_ARRAYS_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(
        &reference,
        C3B_LOCAL_ARRAYS_PROGRAM.replace("#import", "#include"),
    )
    .unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new(&compiler)
            .args(["-std=c23", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        assert!(expected.status.success());
        let executable = dir.join(format!("arrays{optimization}"));
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
        assert_eq!(actual.stderr, expected.stderr);
        assert_eq!(
            String::from_utf8_lossy(&actual.stdout).trim(),
            "14 60 3 5 Tuz"
        );
    }

    // The C backend stays frozen at its verified slice: array decay is an
    // explicit capability error, never a guessed translation.
    let rejected = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-tuir-backend", "c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("arrays-c"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("C backend"),
        "{}",
        String::from_utf8_lossy(&rejected.stderr)
    );

    let emit = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.6"), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    assert!(module.verify().is_ok());

    // Array parameters are adjusted (C 6.7.6.3p7): `int *a` and
    // `int a[][3]` both arrive as pointers, never as array signatures.
    let sum = module
        .functions
        .iter()
        .find(|function| function.name == "sum")
        .expect("sum");
    let some_int = module
        .types
        .iter()
        .position(|ty| *ty == tuir::Type::CInt)
        .unwrap();
    assert_eq!(
        module.types[sum.signature.params[0]],
        tuir::Type::Pointer(some_int),
        "{text}"
    );
    let pick = module
        .functions
        .iter()
        .find(|function| function.name == "pick")
        .expect("pick");
    let three_ints = module
        .types
        .iter()
        .position(|ty| matches!(ty, tuir::Type::Array { element, length: 3 } if *element == some_int))
        .expect("array<3, c_int>");
    assert_eq!(
        module.types[pick.signature.params[0]],
        tuir::Type::Pointer(three_ints),
        "{text}"
    );
    for function in &module.functions {
        assert!(
            !matches!(module.types[function.signature.result], tuir::Type::Array { .. }),
            "{}",
            function.name
        );
        for param in &function.signature.params {
            assert!(
                !matches!(module.types[*param], tuir::Type::Array { .. }),
                "{}",
                function.name
            );
        }
    }

    // Every local array object is an `alloca` of an array type, and the
    // multi-dimensional one keeps C's dimension order (outer 2, inner 3).
    let allocated: Vec<usize> = module
        .functions
        .iter()
        .flat_map(|function| &function.blocks)
        .flat_map(|block| &block.instructions)
        .filter_map(|instruction| match instruction {
            tuir::Instruction::Alloca { element, .. }
                if matches!(module.types[*element], tuir::Type::Array { .. }) =>
            {
                Some(*element)
            }
            _ => None,
        })
        .collect();
    assert!(allocated.len() >= 3, "{text}");
    assert!(
        allocated.iter().any(|element| matches!(
            module.types[*element],
            tuir::Type::Array { element: inner, length: 2 }
                if matches!(module.types[inner], tuir::Type::Array { element: base, length: 3 }
                    if base == some_int)
        )),
        "{text}"
    );
    assert!(
        allocated.iter().any(|element| matches!(
            module.types[*element],
            tuir::Type::Array { element: base, length: 3 }
                if module.types[base] == tuir::Type::CChar
        )),
        "{text}"
    );

    // Decay appears only as the dedicated instruction, once per C value
    // conversion: distinct from `ptr.cast` and from any array load/store.
    let decays = module
        .functions
        .iter()
        .flat_map(|function| &function.blocks)
        .flat_map(|block| &block.instructions)
        .filter(|instruction| matches!(instruction, tuir::Instruction::ArrayDecay { .. }))
        .count();
    assert!(decays >= 8, "{text}");
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    fs::remove_dir_all(dir).unwrap();
}

// C3b: everything local arrays cannot do in this slice is a named capability
// error, and never leaves a `.tuir` behind.
#[test]
fn c3b_array_rejections_are_explicit() {
    let dir = temp_dir();
    for (name, body, message) in [
        (
            "whole_assignment",
            "int a[3]; int b[3]; a = b; return 0;",
            "array values are not assignable in the TUIR C3b slice",
        ),
        (
            "sizeof_operand",
            "int a[3]; return (int)sizeof(a);",
            "sizeof/_Alignof of arrays is outside the TUIR C3b slice",
        ),
    ] {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, format!("int main(void) {{ {body} }}\n")).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-emit-tuir"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!input.with_extension("tuir").exists(), "{name}");
    }
    fs::remove_dir_all(dir).unwrap();
}

const C3C_GLOBALS_PROGRAM: &str = r#"#import <stdio.h>

struct Pair { int x; int y; };

static int counter = 3;
int table[5] = {1, 2, 3};
char greeting[] = "hi";
const char *message = "hello";
struct Pair origin = { .y = 9, .x = 7 };
int mirrored[4] = {[2] = 5};
int *pointer = &counter;
int *table_pointer = table;
_Thread_local int tls = 11;
int zeroed[3];
int function_table[2] = {0, 0};

int add(int a, int b) { return a + b; }

static int bump(void) {
    static int calls = 0;
    static char tag[] = "ab";
    calls = calls + 1;
    return calls + tag[0] - 97;
}

int main(void) {
    static int local = 4;
    int values[4] = {10, 20};
    struct Pair p = {1, 2};
    char buffer[4] = "xyz";
    int unsized[] = {5, 6, 7};
    printf("%d %d %d %s %s %d %d %d %d\n", counter, table[1], table[4], greeting, message, origin.x, origin.y, mirrored[2], *pointer);
    printf("%d %d %d %d %d\n", table_pointer[2], tls, zeroed[2], unsized[1], values[1]);
    printf("%d %d %d %d\n", p.x, p.y, buffer[2], local);
    printf("%d %d\n", bump(), bump());
    printf("%d\n", add(2, 3));
    return 0;
}
"#;

const C3C_FUNCTION_TABLE_PROGRAM: &str = r#"#import <stdio.h>

struct Node { int key; int value; };
struct Holder { struct Node *head; const char *label; double weight; float scale; };

int add(int a, int b) { return a + b; }
int mul(int a, int b) { return a * b; }

int (*op)(int, int) = add;
int (*op2)(int, int) = &mul;
const char *names[3] = {"alpha", "beta", 0};
struct Node first = {1, 0};
struct Node second;
int g;
extern int g;
extern int later;
int later = 42;
double ratio = 1.5 / 2.0;
float scale = 2;
const int fixed_value = 9;

_Thread_local int tls_counter = 5;
_Thread_local char tls_name[] = "tl";

static int with_tls(void) {
    static _Thread_local int visits = 0;
    visits = visits + 1;
    return visits + tls_counter;
}

int main(void) {
    extern int later;
    struct Holder holder = { &first, "node", 0.5, 1.25 };
    int grid[2][3] = {{1,2,3},{4,5}};
    int sparse[5] = {[1] = 7, [4] = 9};
    struct Node local_node = { .value = 8, .key = 3 };
    char local_name[] = "abc";
    static struct Node static_node = {7, 0};
    static _Thread_local int static_tls = 11;
    second.key = 2;
    second.value = 4;
    printf("%d %d %d %d %d\n", op(2,3), op2(4,5), later, g, fixed_value);
    printf("%s %s %d %d\n", names[0], names[1], names[2] == 0, first.key);
    printf("%.2f %.2f %d %d\n", ratio, (double)scale, tls_counter, (int)tls_name[0]);
    printf("%d %d\n", with_tls(), with_tls());
    printf("%d %d %d %d\n", holder.head->key, holder.label[0], (int)(holder.weight * 4), (int)(holder.scale * 4));
    printf("%d %d %d %d %d\n", grid[0][2], grid[1][1], sparse[1], sparse[4], local_node.key);
    printf("%d %d %d %d %d\n", local_name[1], static_node.key, static_tls, second.key, second.value);
    return 0;
}
"#;

const C3C_DESIGNATED_PROGRAM: &str = r#"#import <stdio.h>

struct Inner { int a; int b; };
struct Outer { struct Inner inner; int tail; };

static int negative = -5;
static long wide = 1234567890123;
static unsigned int uvalue = 4294967295;
static int truths = 7;
static _Bool flag = 3;
static char letter = 'Z';
static int empty = {};
static int designated[] = {[3] = 1, [1] = 2};
static struct Outer nested = { .inner.b = 6, .tail = 8 };
static struct Outer partial = { .inner = { 1, 2 } };

int main(void) {
    int empty_local = {};
    struct Outer copy = { .inner = { .b = 4 }, .tail = 2 };
    static char tail[] = "ab\0cd";
    printf("%d %ld %u %d %d %d %d\n", negative, wide, uvalue, truths, flag, (int)letter, empty);
    printf("%d %d %d %d\n", designated[0], designated[1], designated[3], 4);
    printf("%d %d %d %d %d\n", nested.inner.a, nested.inner.b, nested.tail, partial.inner.a, partial.inner.b);
    printf("%d %d %d %d\n", empty_local, copy.inner.a, copy.inner.b, copy.tail);
    printf("%d %d %d %d\n", (int)tail[0], (int)tail[1], (int)tail[2], (int)tail[3]);
    return 0;
}
"#;

fn c3c_global<'a>(module: &'a tuir::Module, name: &str) -> &'a tuir::GlobalSymbol {
    module
        .globals
        .iter()
        .find_map(|global| global.symbol().filter(|symbol| symbol.name == name))
        .unwrap_or_else(|| panic!("missing global `{name}`"))
}

// C3c: file-scope objects, `_Thread_local`, static locals and the constant
// initializer tree agree with clang C23 at -O0 and -O2, and the emitted
// `tuir 0.7` text carries that shape losslessly.
#[test]
fn c3c_static_globals_and_initializers_match_clang() {
    let dir = temp_dir();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let programs = [
        ("globals", C3C_GLOBALS_PROGRAM),
        ("function_table", C3C_FUNCTION_TABLE_PROGRAM),
        ("designated", C3C_DESIGNATED_PROGRAM),
        ("constant_semantics", r#"
#import <stdio.h>
int narrowed = (unsigned char)257;
unsigned int shifted = ~0u >> 31;
double quotient = 1 / 2;
double mixed = (1 / 2) + 0.25;
unsigned char byte = 255;
int signed_compare = -1 < 1u;
int *narrowed_null = (unsigned char)256;
int *cast_null = (void *)(unsigned char)256;
float rounded = (16777216.0f + 1.0f) - 16777216.0f;
struct ZeroTail { char c; unsigned int :0; char d; };
struct __attribute__((packed)) PackedProbe { char c; int n; };
int read_probe(int *p) { return *p; }
struct Bits { unsigned int n : 3; };
int main(void) {
    struct ZeroTail tail = {'a', 'b'};
    struct PackedProbe packed = {'c', 12345};
    packed.n += 7;
    printf("%lu %lu %d %d %d\n", sizeof(struct ZeroTail), _Alignof(struct ZeroTail), tail.d, packed.n, read_probe(&packed.n));
    struct Bits bits = {7};
    int pre = ++bits.n;
    bits.n = 7;
    int compound = (bits.n += 1);
    int selected = 0;
    switch (1) { case (unsigned char)257: selected = 1; break; default: break; }
    printf("%d %u %.2f %.2f %d %d %.0f %d %d %d %d %d\n", narrowed, shifted, quotient, mixed, byte, signed_compare, rounded, pre, compound, selected, narrowed_null == 0, cast_null == 0);
    return 0;
}
"#),
    ];
    for (name, program) in programs {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, program).unwrap();
        let reference = dir.join(format!("{name}.c"));
        fs::write(&reference, program.replace("#import", "#include")).unwrap();
        for optimization in ["-O0", "-O2"] {
            let expected = dir.join(format!("{name}-clang{optimization}"));
            let compiled = Command::new(&compiler)
                .args(["-std=c23", optimization])
                .arg(&reference)
                .arg("-o")
                .arg(&expected)
                .output()
                .unwrap();
            assert!(
                compiled.status.success(),
                "{name}: {}",
                String::from_utf8_lossy(&compiled.stderr)
            );
            let expected = Command::new(expected).output().unwrap();
            let executable = dir.join(format!("{name}-tuzo{optimization}"));
            let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
                .args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization])
                .arg(&input)
                .arg("-o")
                .arg(&executable)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{name} {optimization}: {}",
                String::from_utf8_lossy(&result.stderr)
            );
            let actual = Command::new(executable).output().unwrap();
            assert_eq!(
                actual.status.code(),
                expected.status.code(),
                "{name} {optimization}"
            );
            assert_eq!(actual.stdout, expected.stdout, "{name} {optimization}");
            assert_eq!(actual.stderr, expected.stderr, "{name} {optimization}");
        }
    }

    let mut modules = Vec::new();
    for (name, _) in programs {
        let input = dir.join(format!("{name}.tuzo"));
        let emit = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-emit-tuir"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            emit.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&emit.stderr)
        );
        let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
        assert!(text.starts_with(if name == "constant_semantics" { "tuir 0.8" } else { "tuir 0.7" }), "{name}: {text}");
        let module = tuir::parse_text(&text).unwrap().module;
        if name == "constant_semantics" {
            let llvm = tuzo_llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
            assert!(llvm.lines().any(|line| line.contains("load i32, ptr") && line.ends_with(", align 1")), "{llvm}");
            assert!(llvm.lines().any(|line| line.contains("store i32") && line.ends_with(", align 1")), "{llvm}");
        }
        assert!(module.verify().is_ok(), "{name}: {text}");
        assert_eq!(tuir::print_text(&module, None).unwrap(), text, "{name}");
        modules.push(module);
    }

    // Tentative, extern and static definitions merge into one object each.
    let globals = &modules[0];
    let counter = c3c_global(globals, "counter");
    assert_eq!(counter.linkage, tuir::Linkage::Internal);
    assert!(!counter.thread_local);
    assert_eq!(counter.init, vec![tuir::GlobalItem::I32(3)]);
    let table = c3c_global(globals, "table");
    assert_eq!(table.linkage, tuir::Linkage::External);
    assert_eq!(
        table.init,
        vec![
            tuir::GlobalItem::I32(1),
            tuir::GlobalItem::I32(2),
            tuir::GlobalItem::I32(3),
            tuir::GlobalItem::Zero,
            tuir::GlobalItem::Zero,
        ]
    );
    assert_eq!(
        c3c_global(globals, "origin").init,
        vec![tuir::GlobalItem::I32(7), tuir::GlobalItem::I32(9)]
    );
    assert_eq!(
        c3c_global(globals, "mirrored").init,
        vec![
            tuir::GlobalItem::Zero,
            tuir::GlobalItem::Zero,
            tuir::GlobalItem::I32(5),
            tuir::GlobalItem::Zero,
        ]
    );
    let message = c3c_global(globals, "message");
    let tuir::GlobalItem::Address(tuir::GlobalRef::Global(bytes)) = message.init[0] else {
        panic!("message must relocate to its string bytes")
    };
    assert_eq!(globals.globals[bytes].bytes(), Some(&b"hello\0"[..]));
    let counter_id = globals
        .globals
        .iter()
        .position(|global| global.symbol().is_some_and(|symbol| symbol.name == "counter"))
        .unwrap();
    assert_eq!(
        c3c_global(globals, "pointer").init,
        vec![tuir::GlobalItem::Address(tuir::GlobalRef::Global(counter_id))]
    );
    let table_id = globals
        .globals
        .iter()
        .position(|global| global.symbol().is_some_and(|symbol| symbol.name == "table"))
        .unwrap();
    assert_eq!(
        c3c_global(globals, "table_pointer").init,
        vec![tuir::GlobalItem::Address(tuir::GlobalRef::Global(table_id))]
    );
    assert!(c3c_global(globals, "tls").thread_local);
    assert_eq!(
        c3c_global(globals, "zeroed").init,
        vec![tuir::GlobalItem::Zero]
    );
    let calls = c3c_global(globals, "__tuzo.static.bump.1.calls");
    assert_eq!(calls.linkage, tuir::Linkage::Internal);
    assert_eq!(calls.init, vec![tuir::GlobalItem::I32(0)]);
    assert_eq!(
        c3c_global(globals, "__tuzo.static.bump.2.tag").init,
        vec![
            tuir::GlobalItem::I32(97),
            tuir::GlobalItem::I32(98),
            tuir::GlobalItem::Zero
        ]
    );
    assert_eq!(
        c3c_global(globals, "__tuzo.static.main.3.local").init,
        vec![tuir::GlobalItem::I32(4)]
    );

    // Function addresses, strings and floats keep their payload in the tree.
    let functions = &modules[1];
    let add = functions
        .functions
        .iter()
        .position(|function| function.name == "add")
        .unwrap();
    let mul = functions
        .functions
        .iter()
        .position(|function| function.name == "mul")
        .unwrap();
    assert_eq!(
        c3c_global(functions, "op").init,
        vec![tuir::GlobalItem::Address(tuir::GlobalRef::Function(add))]
    );
    assert_eq!(
        c3c_global(functions, "op2").init,
        vec![tuir::GlobalItem::Address(tuir::GlobalRef::Function(mul))]
    );
    let names = c3c_global(functions, "names");
    assert!(matches!(
        &names.init[..],
        [
            tuir::GlobalItem::Address(tuir::GlobalRef::Global(alpha)),
            tuir::GlobalItem::Address(tuir::GlobalRef::Global(beta)),
            tuir::GlobalItem::Zero,
        ] if functions.globals[*alpha].bytes() == Some(&b"alpha\0"[..])
            && functions.globals[*beta].bytes() == Some(&b"beta\0"[..])
    ));
    assert_eq!(
        c3c_global(functions, "ratio").init,
        vec![tuir::GlobalItem::F64(0.75f64.to_bits())]
    );
    assert_eq!(
        c3c_global(functions, "scale").init,
        vec![tuir::GlobalItem::F32(2.0f32.to_bits())]
    );
    let visits = c3c_global(functions, "__tuzo.static.with_tls.1.visits");
    assert!(visits.thread_local);
    assert_eq!(visits.linkage, tuir::Linkage::Internal);
    assert!(
        functions
            .globals
            .iter()
            .all(|global| global.extern_symbol().is_none()),
        "extern declarations must merge into their definitions"
    );

    // Nested aggregates, width-class payloads and the C 6.7.9 zero fill.
    let designated = &modules[2];
    assert_eq!(
        c3c_global(designated, "nested").init,
        vec![
            tuir::GlobalItem::Aggregate(vec![tuir::GlobalItem::Zero, tuir::GlobalItem::I32(6)]),
            tuir::GlobalItem::I32(8),
        ]
    );
    assert_eq!(
        c3c_global(designated, "partial").init,
        vec![
            tuir::GlobalItem::Aggregate(vec![
                tuir::GlobalItem::I32(1),
                tuir::GlobalItem::I32(2)
            ]),
            tuir::GlobalItem::Zero,
        ]
    );
    assert_eq!(
        c3c_global(designated, "wide").init,
        vec![tuir::GlobalItem::I64(1234567890123)]
    );
    assert_eq!(
        c3c_global(designated, "uvalue").init,
        vec![tuir::GlobalItem::I32(-1)]
    );
    assert_eq!(
        c3c_global(designated, "flag").init,
        vec![tuir::GlobalItem::I32(1)]
    );
    assert_eq!(
        c3c_global(designated, "empty").init,
        vec![tuir::GlobalItem::Zero]
    );
    assert_eq!(
        c3c_global(designated, "__tuzo.static.main.1.tail").init,
        vec![
            tuir::GlobalItem::I32(97),
            tuir::GlobalItem::I32(98),
            tuir::GlobalItem::I32(0),
            tuir::GlobalItem::I32(99),
            tuir::GlobalItem::I32(100),
            tuir::GlobalItem::Zero,
        ]
    );

    // The TUIR→C backend stays LLVM-only for relocatable globals.
    let rejected = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-tuir-backend", "c"])
        .arg(dir.join("globals.tuzo"))
        .arg("-o")
        .arg(dir.join("globals-c"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr)
            .contains("C backend does not support relocatable symbol globals"),
        "{}",
        String::from_utf8_lossy(&rejected.stderr)
    );
    fs::remove_dir_all(dir).unwrap();
}

// C3c: everything a static initializer cannot carry in this slice is a named
// capability error, and never leaves a `.tuir` behind.
#[test]
fn c3c_initializer_rejections_are_explicit() {
    let dir = temp_dir();
    for (name, program, message) in [
        (
            "dynamic",
            "int f(void) { return 1; }\nint g = f();\nint main(void) { return g; }\n",
            "initializer is not an integer constant expression in the TUIR C3c slice",
        ),
        (
            "address_arithmetic",
            "int table[3] = {1,2,3};\nint *p = table + 1;\nint main(void) { return *p; }\n",
            "pointer initializer is not a null pointer constant or a static address in the TUIR C3c slice",
        ),
        (
            "field_address",
            "struct S { int x; int y; };\nstruct S value = {1, 2};\nint *p = &value.y;\nint main(void) { return *p; }\n",
            "address arithmetic and subobject relocations are outside the TUIR C3c slice",
        ),
        (
            "brace_elision",
            "struct S { int x; int y; };\nstruct S values[2] = {1, 2, 3, 4};\nint main(void) { return values[0].x; }\n",
            "brace elision is outside the TUIR C3c slice",
        ),
        (
            "static_local_dynamic",
            "int main(void) { int x = 1; static int y = x; return y; }\n",
            "initializer is not an integer constant expression in the TUIR C3c slice",
        ),
        (
            "volatile_object",
            "volatile int counter = 1;\nint main(void) { return counter; }\n",
            "type qualifiers or representation are outside the TUIR slice",
        ),
    ] {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, program).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-emit-tuir"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!input.with_extension("tuir").exists(), "{name}");
    }
    fs::remove_dir_all(dir).unwrap();
}

// Layout-only slice: struct function-pointer fields enter the layout at the
// target pointer size, so `z_stream`-shaped aggregates (`alloc_func`,
// `free_func`, `zalloc`, `zfree`) can be modeled by value. Field access stays
// a named capability error; the layout itself is differential-checked against
// clang from the TUIR type table.
const FNPTR_STRUCT_HEADER: &str = r#"typedef void *(*alloc_func)(void *, unsigned int, unsigned int);
typedef void (*free_func)(void *, void *);

struct Ctx {
    int id;
    alloc_func alloc;
    free_func free_fn;
    int (*noargs)(void);
    long tail;
};
"#;

const FNPTR_STRUCT_PROGRAM: &str = r#"#import <stdio.h>
#import "ctx.h"

int main(void) {
    struct Ctx ctx;
    ctx.id = 7;
    ctx.tail = 11;
    printf("%d %ld\n", ctx.id, ctx.tail);
    return 0;
}
"#;

const FNPTR_STRUCT_LAYOUT: &str = r#"#include <stddef.h>
#include <stdio.h>
#include "ctx.h"

int main(void) {
    printf("%zu %zu %zu %zu\n",
           sizeof(struct Ctx),
           offsetof(struct Ctx, id),
           offsetof(struct Ctx, alloc),
           offsetof(struct Ctx, tail));
    return 0;
}
"#;

#[test]
fn fnptr_struct_fields_layout_matches_clang() {
    let dir = temp_dir();
    fs::write(dir.join("ctx.h"), FNPTR_STRUCT_HEADER).unwrap();
    let input = dir.join("ctx.tuzo");
    fs::write(&input, FNPTR_STRUCT_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(&reference, FNPTR_STRUCT_PROGRAM.replace("#import", "#include")).unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new(&compiler)
            .args(["-std=c23", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let executable = dir.join(format!("ctx{optimization}"));
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization, "-I"])
            .arg(&dir)
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code());
        assert_eq!(actual.stdout, expected.stdout);
        assert_eq!(actual.stderr, expected.stderr);
    }

    // The C backend stays frozen: this module is an explicit capability error.
    let rejected = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-tuir-backend", "c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("ctx-c"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("C backend"),
        "{}",
        String::from_utf8_lossy(&rejected.stderr)
    );

    let emit = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-emit-tuir", "-I"])
        .arg(&dir)
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.3"), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    assert!(module.verify().is_ok());
    let ctx_ty = module
        .types
        .iter()
        .position(|ty| matches!(ty, tuir::Type::Struct { name, .. } if name == "Ctx"))
        .expect("a header struct with function-pointer fields must import");
    let tuir::Type::Struct { fields, .. } = &module.types[ctx_ty] else {
        unreachable!();
    };
    assert_eq!(fields.len(), 5, "{text}");
    let alloc = fields.iter().find(|field| field.name == "alloc").unwrap();
    assert!(
        matches!(
            &module.types[alloc.ty],
            tuir::Type::Function(signature)
                if signature.params.len() == 3 && !signature.variadic
        ),
        "{text}"
    );
    let free_fn = fields.iter().find(|field| field.name == "free_fn").unwrap();
    assert!(
        matches!(
            &module.types[free_fn.ty],
            tuir::Type::Function(signature) if signature.params.len() == 2
        ),
        "{text}"
    );
    let noargs = fields.iter().find(|field| field.name == "noargs").unwrap();
    assert!(
        matches!(
            &module.types[noargs.ty],
            tuir::Type::Function(signature) if signature.params.is_empty()
        ),
        "{text}"
    );
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);

    // The layout must match clang exactly, function-pointer fields included.
    let layout_reference = dir.join("layout.c");
    fs::write(&layout_reference, FNPTR_STRUCT_LAYOUT).unwrap();
    let layout_binary = dir.join("layout");
    let layout_build = Command::new(&compiler)
        .args(["-std=c23"])
        .arg(&layout_reference)
        .arg("-o")
        .arg(&layout_binary)
        .output()
        .unwrap();
    assert!(
        layout_build.status.success(),
        "{}",
        String::from_utf8_lossy(&layout_build.stderr)
    );
    let clang_layout = Command::new(layout_binary).output().unwrap();
    assert!(clang_layout.status.success());
    let numbers: Vec<u64> = String::from_utf8_lossy(&clang_layout.stdout)
        .split_whitespace()
        .map(|value| value.parse().unwrap())
        .collect();
    let (ctx_size, _) = c3a_layout(&module, ctx_ty).unwrap();
    let id_offset = c3a_field_offset(&module, ctx_ty, "id").unwrap();
    let alloc_offset = c3a_field_offset(&module, ctx_ty, "alloc").unwrap();
    let tail_offset = c3a_field_offset(&module, ctx_ty, "tail").unwrap();
    assert_eq!(
        numbers,
        vec![ctx_size, id_offset, alloc_offset, tail_offset],
        "{text}"
    );
    fs::remove_dir_all(dir).unwrap();
}

// Everything beyond layout is a named capability error, never a guessed
// translation: field reads/writes/calls and arrays of function pointers.
#[test]
fn fnptr_struct_field_rejections_are_explicit() {
    let dir = temp_dir();
    fs::write(dir.join("ctx.h"), FNPTR_STRUCT_HEADER).unwrap();
    fs::write(
        dir.join("fnarray.h"),
        "struct WithFns { int (*fns[2])(void); };\n",
    )
    .unwrap();
    for (name, source, message) in [
        (
            "read",
            "#import \"ctx.h\"\nint main(void) { struct Ctx c; c.id = 1; void *x = c.alloc; return 0; }\n",
            "function-pointer struct fields are layout-only",
        ),
        (
            "write",
            "#import \"ctx.h\"\nint main(void) { struct Ctx c; c.alloc = 0; return 0; }\n",
            "function-pointer struct fields are layout-only",
        ),
        (
            "call",
            "#import \"ctx.h\"\nint main(void) { struct Ctx c; c.alloc(0, 1, 2); return 0; }\n",
            "function-pointer struct fields are layout-only",
        ),
        (
            "header_fn_array",
            "#import \"fnarray.h\"\nint main(void) { struct WithFns v; return 0; }\n",
            "arrays of function pointers are outside the TUIR struct slice",
        ),
        (
            "local_fn_array",
            "int main(void) { int (*fns[2])(void); return 0; }\n",
            "arrays of function pointers are outside the TUIR slice",
        ),
        (
            "param_fn_array",
            "int use(int (*fns[2])(void)) { return 0; }\nint main(void) { return 0; }\n",
            "arrays of function pointers are outside the TUIR slice",
        ),
    ] {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, source).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-emit-tuir", "-I"])
            .arg(&dir)
            .arg(&input)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!input.with_extension("tuir").exists(), "{name}");
    }
    fs::remove_dir_all(dir).unwrap();
}

// C3d: unions, bit-fields, packed/aligned layouts, flexible array members and
// nested/anonymous aggregates must agree with clang C23 in both the emitted
// object code and the `tuir 0.8` layout table.
const C3D_AGGREGATES_PROGRAM: &str = r#"#import <stdio.h>

struct Bits {
    signed int s : 5;
    unsigned int u : 7;
    unsigned int z : 3;
    _Bool b : 1;
    unsigned int : 0;
    int plain;
};
struct Cross { unsigned a : 4; unsigned b : 8; unsigned c : 4; };
struct PackedBits { unsigned a : 4; unsigned b : 12; } __attribute__((packed));
struct Aligned { char c; } __attribute__((aligned(16)));
struct FieldAligned { char c; int x __attribute__((aligned(16))); };
union Mix { int i; double d; char bytes[8]; struct { short lo; short hi; } parts; };
struct WithUnion { char tag; union Mix m; int tail; };
struct Anon { int head; struct { int x; int y; }; int tail; };
struct Flex { int count; char data[]; };

static struct Cross gcross;
static union Mix gmix = { 77 };
static struct WithUnion gwu = { .tag = 'k', .m = { 88 }, .tail = 9 };
static union Mix mixarr[2] = {{1}, {2}};

int main(void) {
    struct Bits bits = {0};
    struct Cross cross;
    struct PackedBits packed;
    struct Aligned aligned = {'m'};
    struct FieldAligned fa = {0};
    union Mix u;
    struct WithUnion wu;
    struct Anon anon = {0};
    struct Flex flex;
    bits.s = -3;
    bits.u = 100;
    bits.z = 5;
    bits.b = 2;
    bits.plain = -7;
    cross.a = 0xA;
    cross.b = 0xAB;
    cross.c = 0x5;
    packed.a = 0xF;
    packed.b = 0xABC;
    u.i = 0x11223344;
    wu.tag = 'w';
    wu.m.i = 0;
    wu.m.parts.lo = 0x11;
    wu.m.parts.hi = 0x22;
    wu.tail = 3;
    fa.x = 77;
    anon.x = 5;
    anon.y = 6;
    anon.tail = 7;
    flex.count = 4;
    gcross.a = 1;
    printf("%d %u %u %d %d\n", bits.s, bits.u, bits.z, (int)bits.b, bits.plain);
    printf("%x %x %x %x %x\n", cross.a, cross.b, cross.c, packed.a, packed.b);
    printf("%x %x %x %d %d\n", u.i, wu.m.i, (unsigned)wu.m.parts.hi, wu.tag == 0x77, wu.tail);
    printf("%d %d %d %d %d\n", gwu.tag == 'k', gwu.m.i, gwu.tail, aligned.c == 'm', fa.x);
    printf("%d %d %d %d %d %d\n", gcross.a, mixarr[0].i, mixarr[1].i, gmix.i, anon.x, anon.y);
    printf("%d %d\n", anon.tail, flex.count);
    return 0;
}
"#;

const C3D_LAYOUT_REFERENCE: &str = r#"#include <stdalign.h>
#include <stddef.h>
#include <stdio.h>

struct Bits {
    signed int s : 5;
    unsigned int u : 7;
    unsigned int z : 3;
    _Bool b : 1;
    unsigned int : 0;
    int plain;
};
struct Cross { unsigned a : 4; unsigned b : 8; unsigned c : 4; };
struct PackedBits { unsigned a : 4; unsigned b : 12; } __attribute__((packed));
struct Aligned { char c; } __attribute__((aligned(16)));
struct FieldAligned { char c; int x __attribute__((aligned(16))); };
union Mix { int i; double d; char bytes[8]; struct { short lo; short hi; } parts; };
struct WithUnion { char tag; union Mix m; int tail; };
struct Anon { int head; struct { int x; int y; }; int tail; };
struct Flex { int count; char data[]; };

int main(void) {
    printf("%zu %zu %zu\n", sizeof(struct Bits), _Alignof(struct Bits), offsetof(struct Bits, plain));
    printf("%zu %zu\n", sizeof(struct Cross), _Alignof(struct Cross));
    printf("%zu %zu\n", sizeof(struct PackedBits), _Alignof(struct PackedBits));
    printf("%zu %zu\n", sizeof(struct Aligned), _Alignof(struct Aligned));
    printf("%zu %zu %zu\n", sizeof(struct FieldAligned), _Alignof(struct FieldAligned), offsetof(struct FieldAligned, x));
    printf("%zu %zu\n", sizeof(union Mix), _Alignof(union Mix));
    printf("%zu %zu %zu %zu %zu\n", sizeof(struct WithUnion), _Alignof(struct WithUnion), offsetof(struct WithUnion, tag), offsetof(struct WithUnion, m), offsetof(struct WithUnion, tail));
    printf("%zu %zu %zu %zu %zu\n", sizeof(struct Anon), _Alignof(struct Anon), offsetof(struct Anon, head), offsetof(struct Anon, x), offsetof(struct Anon, tail));
    printf("%zu %zu %zu\n", sizeof(struct Flex), _Alignof(struct Flex), offsetof(struct Flex, data));
    return 0;
}
"#;

fn c3d_type(module: &tuir::Module, name: &str) -> usize {
    module
        .types
        .iter()
        .position(|ty| matches!(ty, tuir::Type::Struct { name: ty_name, .. } if ty_name == name))
        .unwrap_or_else(|| panic!("missing aggregate type `{name}`"))
}

/// The clang layout table from [`C3D_LAYOUT_REFERENCE`], in print order,
/// computed by the shared TUIR layout engine rather than re-derived here.
fn c3d_layout_numbers(module: &tuir::Module) -> Vec<u64> {
    let layout = |name: &str| {
        tuir::aggregate_layout(module, c3d_type(module, name), tuir::DataModel::host())
            .unwrap_or_else(|| panic!("no layout for `{name}`"))
    };
    let bits = layout("Bits");
    let cross = layout("Cross");
    let packed = layout("PackedBits");
    let aligned = layout("Aligned");
    let field_aligned = layout("FieldAligned");
    let mixed = layout("Mix");
    let with_union = layout("WithUnion");
    let anon = layout("Anon");
    let flex = layout("Flex");
    vec![
        bits.size,
        bits.align,
        bits.fields[5].offset,
        cross.size,
        cross.align,
        packed.size,
        packed.align,
        aligned.size,
        aligned.align,
        field_aligned.size,
        field_aligned.align,
        field_aligned.fields[1].offset,
        mixed.size,
        mixed.align,
        with_union.size,
        with_union.align,
        with_union.fields[0].offset,
        with_union.fields[1].offset,
        with_union.fields[2].offset,
        anon.size,
        anon.align,
        anon.fields[0].offset,
        anon.fields[1].offset,
        anon.fields[2].offset,
        flex.size,
        flex.align,
        flex.fields[1].offset,
    ]
}

#[test]
fn c3d_aggregates_match_clang_layout_and_output() {
    let dir = temp_dir();
    let input = dir.join("aggregates.tuzo");
    fs::write(&input, C3D_AGGREGATES_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(
        &reference,
        C3D_AGGREGATES_PROGRAM.replace("#import", "#include"),
    )
    .unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new(&compiler)
            .args(["-std=c23", optimization])
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        assert!(expected.status.success());
        let executable = dir.join(format!("aggregates{optimization}"));
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization])
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code(), "{optimization}");
        assert_eq!(actual.stdout, expected.stdout, "{optimization}");
        assert_eq!(actual.stderr, expected.stderr, "{optimization}");
    }

    // The C backend stays frozen: C3d aggregates are a named capability error.
    let rejected = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-tuir-backend", "c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("aggregates-c"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("C backend"),
        "{}",
        String::from_utf8_lossy(&rejected.stderr)
    );

    let emit = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.8"), "{text}");
    for needle in [
        r#"union "Mix""#,
        r#"packed struct "PackedBits""#,
        r#"struct "Aligned" align 16"#,
        r#""x": %t"#,
        " align 16",
        " bits 4",
        " bits 0",
        "array<0,",
        r#""": %t"#,
    ] {
        assert!(text.contains(needle), "missing `{needle}`: {text}");
    }
    let module = tuir::parse_text(&text).unwrap().module;
    assert!(module.verify().is_ok(), "{text}");
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);

    let mix = c3d_type(&module, "Mix");
    assert!(
        matches!(&module.types[mix], tuir::Type::Struct { is_union, fields, .. } if *is_union && fields.len() == 4),
        "{text}"
    );
    let packed = c3d_type(&module, "PackedBits");
    assert!(
        matches!(&module.types[packed], tuir::Type::Struct { packed: true, .. }),
        "{text}"
    );
    let bits = c3d_type(&module, "Bits");
    let tuir::Type::Struct { fields, .. } = &module.types[bits] else {
        unreachable!();
    };
    assert_eq!(fields[4].name, "");
    assert_eq!(fields[4].bit_width, Some(0));
    assert_eq!(fields[5].name, "plain");
    let flex = c3d_type(&module, "Flex");
    let tuir::Type::Struct { fields, .. } = &module.types[flex] else {
        unreachable!();
    };
    assert!(
        matches!(module.types[fields[1].ty], tuir::Type::Array { length: 0, .. }),
        "{text}"
    );
    let anon = c3d_type(&module, "Anon");
    assert!(
        matches!(&module.types[anon], tuir::Type::Struct { fields, .. }
            if fields[1].name.is_empty()
                && matches!(module.types[fields[1].ty], tuir::Type::Struct { .. })),
        "{text}"
    );

    // sizeof/_Alignof/offsetof from clang must equal the shared layout engine,
    // including bit-field storage units, union size and anonymous promotion.
    let layout_reference = dir.join("layout.c");
    fs::write(&layout_reference, C3D_LAYOUT_REFERENCE).unwrap();
    let layout_binary = dir.join("layout");
    let layout_build = Command::new(&compiler)
        .args(["-std=c23"])
        .arg(&layout_reference)
        .arg("-o")
        .arg(&layout_binary)
        .output()
        .unwrap();
    assert!(
        layout_build.status.success(),
        "{}",
        String::from_utf8_lossy(&layout_build.stderr)
    );
    let clang_layout = Command::new(layout_binary).output().unwrap();
    assert!(clang_layout.status.success());
    let numbers: Vec<u64> = String::from_utf8_lossy(&clang_layout.stdout)
        .split_whitespace()
        .map(|value| value.parse().unwrap())
        .collect();
    assert_eq!(numbers.len(), 27);
    assert_eq!(numbers, c3d_layout_numbers(&module), "{text}");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c3d_layout_rejections_are_explicit() {
    let dir = temp_dir();
    for (name, source, message) in [
        (
            "bitfield_address",
            "struct S { unsigned a : 3; };\nint main(void) { struct S s; unsigned *p = &s.a; return *p; }\n",
            "cannot take the address of a bit-field",
        ),
        (
            "static_bitfield",
            "struct S { unsigned a : 3; };\nstatic struct S s = { 1 };\nint main(void) { return s.a; }\n",
            "static bit-field initialization is outside the TUIR C3d slice",
        ),
        (
            "union_second_member",
            "union U { int i; int j; };\nstatic union U u = { .j = 1 };\nint main(void) { return u.i; }\n",
            "a union initializer may initialize only its first member",
        ),
        (
            "static_flexible",
            "struct F { int n; int d[]; };\nstatic struct F f = { 1, { 2 } };\nint main(void) { return f.n; }\n",
            "a flexible array member may only be initialized with zero elements in the TUIR C3d slice",
        ),
        (
            "wide_bitfield",
            "struct S { unsigned a : 33; };\nint main(void) { struct S s; s.a = 1; return s.a; }\n",
            "bit-field width 33 exceeds the 32 bits of its declared type",
        ),
        (
            "flexible_not_last",
            "struct S { int d[]; int n; };\nint main(void) { struct S s; s.n = 1; return s.n; }\n",
            "a flexible array member must be the last field of a struct (TUIR C3d)",
        ),
        (
            "flexible_in_union",
            "union U { int n; int d[]; };\nint main(void) { union U u; u.n = 1; return u.n; }\n",
            "a flexible array member is not allowed in a union (TUIR C3d)",
        ),
        (
            "anonymous_scalar",
            "struct S { int; };\nint main(void) { struct S s; return 0; }\n",
            "incomplete struct `S` is outside the TUIR struct slice",
        ),
    ] {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, source).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-emit-tuir"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!input.with_extension("tuir").exists(), "{name}");
    }
    fs::remove_dir_all(dir).unwrap();
}

// C3d: a header that declares a union, bit-fields and a flexible array member
// is modeled completely, not treated as opaque.
const C3D_HEADER: &str = r#"union U { int i; float f; };
struct WithUnion { union U u; int x; };
struct WithBitfield { unsigned a : 3; unsigned b : 5; };
struct WithFlexible { int count; char data[]; };
struct Nested { struct WithUnion wu; struct WithBitfield wb; };
"#;

const C3D_HEADER_PROGRAM: &str = r#"#import <c3d.h>
#import <stdio.h>

int main(void) {
    struct WithUnion v;
    v.u.i = 7;
    v.x = 2;
    struct WithBitfield b;
    b.a = 3;
    b.b = 9;
    struct WithFlexible f;
    f.count = 4;
    struct Nested n;
    n.wu.u.i = 5;
    printf("%d %d %d %d %d %d\n", v.u.i, v.x, b.a, b.b, f.count, n.wu.u.i);
    return 0;
}
"#;

#[test]
fn c3d_header_aggregates_are_modeled() {
    let dir = temp_dir();
    fs::write(dir.join("c3d.h"), C3D_HEADER).unwrap();
    let input = dir.join("header.tuzo");
    fs::write(&input, C3D_HEADER_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(
        &reference,
        C3D_HEADER_PROGRAM.replace("#import", "#include"),
    )
    .unwrap();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new(&compiler)
            .args(["-std=c23", optimization, "-I"])
            .arg(&dir)
            .arg(&reference)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        let executable = dir.join(format!("header{optimization}"));
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization, "-I"])
            .arg(&dir)
            .arg(&input)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code(), "{optimization}");
        assert_eq!(actual.stdout, expected.stdout, "{optimization}");
        assert_eq!(
            String::from_utf8_lossy(&actual.stdout).trim(),
            "7 2 3 9 4 5"
        );
    }

    let emit = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-emit-tuir", "-I"])
        .arg(&dir)
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.8"), "{text}");
    for needle in [r#"union "U""#, " bits 3", " bits 5", "array<0,"] {
        assert!(text.contains(needle), "missing `{needle}`: {text}");
    }
    let module = tuir::parse_text(&text).unwrap().module;
    assert!(module.verify().is_ok(), "{text}");
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);
    let union_ty = c3d_type(&module, "U");
    assert!(
        matches!(&module.types[union_ty], tuir::Type::Struct { is_union: true, .. }),
        "{text}"
    );
    fs::remove_dir_all(dir).unwrap();
}

// C4a: switch (fallthrough, nesting, default, break, continue), goto/label
// (forward, backward, out of a loop, into a loop body), do-while, comma,
// ++/-- (int/char/_Bool/pointer/bit-field, prefix/postfix), compound
// assignment (integer/float/pointer/bit-field) and `?:` (integer/float/
// pointer/null) must agree with clang C23 at O0 and O2.
const C4A_CONTROL_FLOW_PROGRAM: &str = r#"#import <stdio.h>

struct Flags { unsigned a : 4; unsigned b : 4; };
struct Bits { signed int s : 5; unsigned int u : 7; };
struct Pair { int x; int y; };

int side(int x) {
    printf("side %d\n", x);
    return x;
}

int main(void) {
    int i;
    for (i = 0; i < 6; i++) {
        switch (i) {
            case 0:
            case 1:
                printf("low %d\n", i);
                break;
            case 2:
                printf("two\n");
            case 3:
                printf("three-ish %d\n", i);
                break;
            default:
                printf("default %d\n", i);
                break;
        }
    }
    int q = 2;
    switch (q) {
        case 1: printf("one\n");
        default: printf("def\n");
        case 4: printf("four\n"); break;
    }
    int x = 1, y = 2;
    switch (x) {
        case 1:
            switch (y) {
                case 2: printf("nested two\n"); break;
                default: printf("nested other\n"); break;
            }
            printf("after nested\n");
            break;
        default: printf("outer default\n"); break;
    }
    switch (9) {
        case 1: printf("never\n"); break;
    }
    switch ((int)side(3)) {
        case 3: printf("side three\n"); break;
        default: printf("side other\n"); break;
    }
    int total = 0;
    for (i = 0; i < 6; i++) {
        switch (i) {
            case 3: continue;
            case 4: break;
            default: total += 1;
        }
        total += 10;
    }
    printf("total=%d\n", total);
    char ch = 'b';
    switch (ch) {
        case 'a': printf("A\n"); break;
        case 'b': printf("B\n"); break;
        case 'c': printf("C\n"); break;
    }
    unsigned uu = 0xFFFFFFFFu;
    switch (uu) {
        case 0xFFFFFFFFu: printf("unsigned max\n"); break;
        case 1: printf("u one\n"); break;
    }
    long lv = 5;
    switch (lv) {
        case 5: printf("long five\n"); break;
    }

    int n = 0;
loop:
    n++;
    if (n < 3) goto loop;
    printf("n=%d\n", n);
    goto skip;
    printf("unreachable\n");
skip:
    printf("skipped\n");

    int m;
    for (m = 0; m < 10; m++) {
        if (m == 4) goto out;
    }
out:
    printf("m=%d\n", m);

    int g = 0, z = 0;
    goto mid;
    for (z = 0; z < 3; z++) {
        printf("z %d\n", z);
        if (z == 1) {
        mid:
            g += 10;
            printf("mid g=%d\n", g);
        }
    }
    printf("g=%d\n", g);

    int s = 0;
    switch (n) {
        case 3: goto after;
        default: s = 99;
    }
after:
    printf("s=%d\n", s);

    int d = 0;
    do {
        d++;
    } while (d < 2);
    printf("d=%d\n", d);
    do {
        d--;
        if (d == 0) break;
    } while (1);
    printf("d2=%d\n", d);
    int dc = 5;
    do {
        dc++;
        continue;
    } while (dc < 3);
    printf("dc=%d\n", dc);

    int a = 0, b = 0;
    int r = (a = 1, b = 2, a + b);
    printf("r=%d a=%d b=%d\n", r, a, b);

    int iv = 5;
    int pre = ++iv;
    int post = iv++;
    printf("%d %d %d\n", pre, post, iv);
    char cc = 'a';
    char cc2 = cc++;
    printf("%d %d %c\n", (int)cc2, (int)cc, cc);
    cc--;
    _Bool bo = 0;
    bo++;
    printf("%d\n", (int)bo);
    bo++;
    printf("%d\n", (int)bo);
    bo--;
    printf("%d\n", (int)bo);
    bo--;
    printf("%d\n", (int)bo);
    int arr[5] = {10, 20, 30, 40, 50};
    int *p = arr;
    p++;
    printf("%d\n", *p);
    printf("%d\n", *p--);
    printf("%d\n", *++p);
    printf("%d\n", *(p += 2));
    printf("%d\n", *(p -= 1));

    struct Flags f = {0};
    f.a = 3;
    f.b = 7;
    f.a++;
    f.b--;
    f.a++;
    printf("%u %u\n", f.a, f.b);
    struct Bits bits = {0};
    bits.s = -3;
    bits.s++;
    printf("s=%d\n", bits.s);
    bits.s = 15;
    bits.s++;
    printf("s=%d\n", bits.s);
    bits.s = -16;
    bits.s--;
    printf("s=%d\n", bits.s);
    bits.u = 127;
    bits.u++;
    printf("u=%u\n", bits.u);
    bits.u--;
    printf("u=%u\n", bits.u);
    bits.s += 3;
    printf("s=%d\n", bits.s);
    bits.s *= 2;
    printf("s=%d\n", bits.s);

    struct Pair pr = {5, 6};
    struct Pair *pp = &pr;
    pp->x++;
    ++pp->y;
    printf("%d %d\n", pr.x, pr.y);
    int *np = 0;
    int cond = 0;
    int *null_arm = cond ? np : &pr.x;
    int *ptr_arm = 1 ? &pr.x : np;
    printf("null_arm=%d ptr_arm=%d\n", null_arm == 0, *ptr_arm);

    int ci = 10;
    ci += 5;
    ci -= 2;
    ci *= 3;
    ci /= 4;
    ci %= 7;
    ci <<= 2;
    ci >>= 1;
    ci &= 6;
    ci |= 9;
    ci ^= 3;
    printf("ci=%d\n", ci);
    double dv = 1.5;
    dv += 2.25;
    dv *= 4.0;
    dv -= 0.5;
    dv /= 2.0;
    printf("dv=%.3f\n", dv);
    float fv = 1.0f;
    fv /= 4.0f;
    printf("fv=%.3f\n", (double)fv);
    unsigned short us = 65535;
    us += 2;
    printf("us=%u\n", (unsigned)us);
    unsigned char uc = 250;
    uc += 10;
    printf("uc=%u\n", (unsigned)uc);
    long long ll = 1;
    ll -= 2;
    printf("%lld\n", ll);
    short sh = 1000;
    sh *= 40;
    printf("%d\n", (int)sh);

    int t1 = 1 ? 10 : 20;
    int t2 = 0 ? 10 : 20;
    double t3 = 1 ? 1 : 2.5;
    int t4 = (side(1), 0) ? side(2) : side(3);
    int t5 = 1 ? (a = 7, a + 1) : 0;
    int t6 = 1 ? (0 ? 4 : 5) : 6;
    int t7 = 0 ? 2 : 1.9;
    double t8 = 0 ? 2 : 1.9;
    long t9 = 1 ? 1 : 2L;
    printf("t1=%d t2=%d t3=%.2f t4=%d t5=%d t6=%d\n", t1, t2, t3, t4, t5, t6);
    printf("t7=%d t8=%.1f t9=%ld\n", t7, t8, t9);
    char *cs = 1 ? "yes" : "no";
    printf("cs=%s\n", cs);
    return 0;
}
"#;

// `case 0, 2:` is a Tuzo label-list extension with stacked-label semantics,
// which clang does not accept, so its oracle is the equivalent stacked form.
const C4A_MULTI_LABEL_PROGRAM: &str = r#"#import <stdio.h>

int main(void) {
    for (int i = 0; i < 5; i++) {
        switch (i) {
            case 0, 2:
                printf("even-ish %d\n", i);
                break;
            case 1, 3:
                printf("odd-ish %d\n", i);
                break;
        }
    }
    switch (2) {
        case 0, 1:
            printf("small\n");
            break;
        case 2, 3:
            printf("mid\n");
            break;
        default:
            printf("big\n");
            break;
    }
    return 0;
}
"#;

const C4A_MULTI_LABEL_REFERENCE: &str = r#"#include <stdio.h>

int main(void) {
    for (int i = 0; i < 5; i++) {
        switch (i) {
            case 0:
            case 2:
                printf("even-ish %d\n", i);
                break;
            case 1:
            case 3:
                printf("odd-ish %d\n", i);
                break;
        }
    }
    switch (2) {
        case 0:
        case 1:
            printf("small\n");
            break;
        case 2:
        case 3:
            printf("mid\n");
            break;
        default:
            printf("big\n");
            break;
    }
    return 0;
}
"#;

fn c4a_run_tuir(input: &Path, executable: &Path, optimization: &str) {
    let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization])
        .arg(input)
        .arg("-o")
        .arg(executable)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{optimization}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn c4a_control_flow_matches_clang() {
    let dir = temp_dir();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let input = dir.join("control_flow.tuzo");
    fs::write(&input, C4A_CONTROL_FLOW_PROGRAM).unwrap();
    let reference = dir.join("control_flow_ref.c");
    fs::write(
        &reference,
        C4A_CONTROL_FLOW_PROGRAM.replace("#import", "#include"),
    )
    .unwrap();
    let multi = dir.join("multi.tuzo");
    fs::write(&multi, C4A_MULTI_LABEL_PROGRAM).unwrap();
    let multi_reference = dir.join("multi_ref.c");
    fs::write(&multi_reference, C4A_MULTI_LABEL_REFERENCE).unwrap();
    for optimization in ["-O0", "-O2"] {
        for (source, oracle, tag) in [
            (&input, &reference, "control_flow"),
            (&multi, &multi_reference, "multi"),
        ] {
            let expected = dir.join(format!("{tag}_ref{optimization}"));
            let compiled = Command::new(&compiler)
                .args(["-std=c23", optimization])
                .arg(oracle)
                .arg("-o")
                .arg(&expected)
                .output()
                .unwrap();
            assert!(
                compiled.status.success(),
                "{}",
                String::from_utf8_lossy(&compiled.stderr)
            );
            let expected = Command::new(expected).output().unwrap();
            assert!(expected.status.success());
            let executable = dir.join(format!("{tag}{optimization}"));
            c4a_run_tuir(source, &executable, optimization);
            let actual = Command::new(executable).output().unwrap();
            assert_eq!(actual.status.code(), expected.status.code(), "{tag} {optimization}");
            assert_eq!(
                actual.stdout,
                expected.stdout,
                "{tag} {optimization}: {}",
                String::from_utf8_lossy(&actual.stderr)
            );
        }
    }

    // C4a adds no TUIR 0.8 record: the text stays 0.8 and round-trips.
    let emit = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-emit-tuir"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.8"), "{text}");
    let module = tuir::parse_text(&text).unwrap().module;
    assert!(module.verify().is_ok(), "{text}");
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);

    // The C backend stays frozen: C4a control flow is a named capability error.
    let rejected = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-tuir-backend", "c"])
        .arg(&input)
        .arg("-o")
        .arg(dir.join("control_flow_c"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("C backend"),
        "{}",
        String::from_utf8_lossy(&rejected.stderr)
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c4a_control_flow_rejections_are_explicit() {
    let dir = temp_dir();
    for (name, source, message) in [
        (
            "non_integer_switch",
            "int main(void) { double d = 1.5; switch (d) { case 1: return 0; } return 0; }\n",
            "statement requires expression of integer type",
        ),
        (
            "non_constant_case",
            "int main(void) { int x = 1; switch (x) { case x: return 0; } return 0; }\n",
            "case label must be an integer constant expression",
        ),
        (
            "duplicate_case",
            "int main(void) { int x = 1; switch (x) { case 1: return 0; case 1: return 1; } return 0; }\n",
            "duplicate case value '1'",
        ),
        (
            "multiple_default",
            "int main(void) { int x = 1; switch (x) { default: return 0; default: return 1; } return 0; }\n",
            "multiple default labels in one switch",
        ),
        (
            "break_outside",
            "int main(void) { break; return 0; }\n",
            "`break` is not inside a loop or switch",
        ),
        (
            "continue_outside",
            "int main(void) { continue; return 0; }\n",
            "`continue` is not inside a loop",
        ),
        (
            "duplicate_label",
            "int main(void) { goto x; x: return 0; x: return 1; }\n",
            "duplicate label `x`",
        ),
        (
            "undefined_label",
            "int main(void) { goto missing; return 0; }\n",
            "goto to undefined label `missing`",
        ),
        (
            "ternary_pointer_mismatch",
            "int main(void) { int c = 1; int *p = 0; double *d = 0; double *r = c ? p : d; return 0; }\n",
            "ternary branches of distinct pointer types are outside the TUIR C4a slice",
        ),
        (
            "ternary_void_arm",
            "void f(void) {}\nint main(void) { int c = 1; c ? f() : f(); return 0; }\n",
            "void function call cannot be used as a TUIR value",
        ),
        (
            "non_lvalue_compound",
            "int main(void) { 1 += 2; return 0; }\n",
            "compound assignment and increment require a modifiable lvalue",
        ),
        (
            "float_incdec",
            "int main(void) { double d = 1.0; d++; return 0; }\n",
            "increment and decrement of floating values is outside the TUIR C4a slice",
        ),
        (
            "case_outside_switch",
            "int main(void) { case 1: return 0; }\n",
            "`case` label is not inside a switch",
        ),
    ] {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, source).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-emit-tuir"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!input.with_extension("tuir").exists(), "{name}");
    }
    fs::remove_dir_all(dir).unwrap();
}

const C4B_HEADER: &str = r#"struct S8 { int a; int b; };
struct F2 { float x; float y; };
struct D2 { double x; double y; };
struct HFN { struct F2 p; struct F2 q; };
struct HFA4 { double v[4]; };
union U16 { int i; float f; };
struct S12 { int a; int b; int c; };
struct S9 { int a; int b; char c; };
struct S16a { long a; long b; } __attribute__((aligned(16)));
struct __attribute__((packed)) P5 { char c; int i; };
struct S24 { int v[6]; };

struct S8 flip8(struct S8 s);
struct F2 flipf2(struct F2 s);
struct D2 addd2(struct D2 a, struct D2 b);
struct HFN addhfn(struct HFN a, struct HFN b);
struct HFA4 scale4(struct HFA4 a, double k);
union U16 flipu(union U16 u);
struct S12 rot12(struct S12 s);
struct S9 rot9(struct S9 s);
struct S16a add16(struct S16a a, struct S16a b);
struct P5 addp5(struct P5 p);
struct S24 flip24(struct S24 s);

struct S8 twist8(struct S8 s);
struct S24 twist24(struct S24 s);
int check_from_c(void);
"#;

const C4B_SUPPORT: &str = r#"#include "c4b.h"

struct S8 flip8(struct S8 s) {
    int t = s.a;
    s.a = s.b;
    s.b = t;
    return s;
}

struct F2 flipf2(struct F2 s) {
    float t = s.x;
    s.x = s.y;
    s.y = t;
    return s;
}

struct D2 addd2(struct D2 a, struct D2 b) {
    struct D2 r = { a.x + b.x, a.y + b.y };
    return r;
}

struct HFN addhfn(struct HFN a, struct HFN b) {
    struct HFN r;
    r.p.x = a.p.x + b.p.x;
    r.p.y = a.p.y + b.p.y;
    r.q.x = a.q.x + b.q.x;
    r.q.y = a.q.y + b.q.y;
    return r;
}

struct HFA4 scale4(struct HFA4 a, double k) {
    for (int i = 0; i < 4; i = i + 1) {
        a.v[i] = a.v[i] * k;
    }
    return a;
}

union U16 flipu(union U16 u) {
    union U16 r;
    r.f = u.f + 1.0f;
    return r;
}

struct S12 rot12(struct S12 s) {
    int t = s.a;
    s.a = s.b;
    s.b = s.c;
    s.c = t;
    return s;
}

struct S9 rot9(struct S9 s) {
    int t = s.a;
    s.a = s.b;
    s.b = t;
    s.c = (char)(s.c + 1);
    return s;
}

struct S16a add16(struct S16a a, struct S16a b) {
    struct S16a r = { a.a + b.a, a.b + b.b };
    return r;
}

struct P5 addp5(struct P5 p) {
    p.i = p.i + p.c;
    p.c = (char)(p.c + 1);
    return p;
}

struct S24 flip24(struct S24 s) {
    for (int i = 0; i < 3; i = i + 1) {
        int t = s.v[i];
        s.v[i] = s.v[5 - i];
        s.v[5 - i] = t;
    }
    return s;
}

int check_from_c(void) {
    struct S8 s = { 3, 4 };
    struct S8 t = twist8(s);
    if (t.a != 30 || t.b != 40) { return 1; }
    struct S24 m = { { 1, 2, 3, 4, 5, 6 } };
    struct S24 n = twist24(m);
    if (n.v[0] != 6 || n.v[5] != 1) { return 2; }
    return 0;
}
"#;

const C4B_PROGRAM: &str = r#"#import <c4b.h>

struct S8 twist8(struct S8 s) { s.a = s.a * 10; s.b = s.b * 10; return s; }

struct S24 twist24(struct S24 s) {
    int i = 0;
    while (i < 3) {
        int t = s.v[i];
        s.v[i] = s.v[5 - i];
        s.v[5 - i] = t;
        i = i + 1;
    }
    return s;
}

int main(void) {
    struct S8 a; a.a = 1; a.b = 2;
    struct S8 b = flip8(a);
    if (b.a != 2 || b.b != 1) { return 1; }
    if (a.a != 1 || a.b != 2) { return 2; }
    if (flip8(a).a != 2) { return 3; }

    struct F2 f; f.x = 1.5f; f.y = 2.5f;
    struct F2 g = flipf2(f);
    if (g.x != 2.5f || g.y != 1.5f) { return 4; }

    struct D2 d1; d1.x = 1.0; d1.y = 2.0;
    struct D2 d2; d2.x = 10.0; d2.y = 20.0;
    struct D2 d3 = addd2(d1, d2);
    if (d3.x != 11.0 || d3.y != 22.0) { return 5; }

    struct HFN h1; h1.p.x = 1.0f; h1.p.y = 2.0f; h1.q.x = 3.0f; h1.q.y = 4.0f;
    struct HFN h2; h2.p.x = 10.0f; h2.p.y = 20.0f; h2.q.x = 30.0f; h2.q.y = 40.0f;
    struct HFN h3 = addhfn(h1, h2);
    if (h3.p.x != 11.0f || h3.p.y != 22.0f || h3.q.x != 33.0f || h3.q.y != 44.0f) { return 6; }

    struct HFA4 q; int i = 0;
    while (i < 4) { q.v[i] = i + 1.0; i = i + 1; }
    struct HFA4 r = scale4(q, 2.0);
    if (r.v[0] != 2.0 || r.v[3] != 8.0) { return 7; }

    union U16 u; u.f = 1.5f;
    union U16 v = flipu(u);
    if (v.f != 2.5f) { return 8; }

    struct S12 m; m.a = 1; m.b = 2; m.c = 3;
    struct S12 n = rot12(m);
    if (n.a != 2 || n.b != 3 || n.c != 1) { return 9; }

    struct S9 p; p.a = 7; p.b = 8; p.c = 9;
    struct S9 w = rot9(p);
    if (w.a != 8 || w.b != 7 || w.c != 10) { return 10; }

    struct S16a x; x.a = 5; x.b = 6;
    struct S16a y; y.a = 50; y.b = 60;
    struct S16a z = add16(x, y);
    if (z.a != 55 || z.b != 66) { return 11; }

    struct P5 c; c.c = 3; c.i = 100;
    struct P5 e = addp5(c);
    if (e.c != 4 || e.i != 103) { return 12; }

    struct S24 big; i = 0;
    while (i < 6) { big.v[i] = i + 1; i = i + 1; }
    struct S24 big2 = flip24(big);
    if (big2.v[0] != 6 || big2.v[5] != 1 || big.v[0] != 1) { return 13; }

    if (check_from_c() != 0) { return 14; }

    struct S8 copy = a;
    if (copy.a != 1 || copy.b != 2) { return 15; }
    struct S8 assigned; assigned = copy; assigned.a = 9;
    if (copy.a != 1 || assigned.b != 2) { return 16; }
    return 0;
}
"#;

#[test]
fn c4b_aggregate_by_value_matches_clang() {
    let dir = temp_dir();
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    fs::write(dir.join("c4b.h"), C4B_HEADER).unwrap();
    let support = dir.join("support.c");
    fs::write(&support, C4B_SUPPORT).unwrap();
    let input = dir.join("by_value.tuzo");
    fs::write(&input, C4B_PROGRAM).unwrap();
    let reference = dir.join("reference.c");
    fs::write(&reference, C4B_PROGRAM.replace("#import", "#include")).unwrap();

    for optimization in ["-O0", "-O2"] {
        let expected = dir.join(format!("reference{optimization}"));
        let compiled = Command::new(&compiler)
            .args(["-std=c23", optimization, "-I"])
            .arg(&dir)
            .arg(&reference)
            .arg(&support)
            .arg("-o")
            .arg(&expected)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let expected = Command::new(expected).output().unwrap();
        assert!(expected.status.success());

        let support_object = dir.join(format!("support{optimization}.o"));
        let built = Command::new(&compiler)
            .args(["-std=c23", optimization, "-I"])
            .arg(&dir)
            .arg("-c")
            .arg(&support)
            .arg("-o")
            .arg(&support_object)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );

        let executable = dir.join(format!("by_value{optimization}"));
        let result = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-tuir-backend", "llvm", optimization, "-I"])
            .arg(&dir)
            .arg(&input)
            .arg(&support_object)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{optimization}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = Command::new(executable).output().unwrap();
        assert_eq!(actual.status.code(), expected.status.code(), "{optimization}");
        assert_eq!(actual.stdout, expected.stdout, "{optimization}");
    }

    // C4b adds no TUIR 0.8 record: the text stays 0.8 and round-trips.
    let emit = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-emit-tuir", "-I"])
        .arg(&dir)
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        emit.status.success(),
        "{}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let text = fs::read_to_string(input.with_extension("tuir")).unwrap();
    assert!(text.starts_with("tuir 0.8"), "{text}");
    for needle in [
        r#"packed struct "P5""#,
        r#"struct "S16a" align 16"#,
        r#"union "U16""#,
        "array<6,",
        "array<4,",
    ] {
        assert!(text.contains(needle), "missing `{needle}`: {text}");
    }
    let module = tuir::parse_text(&text).unwrap().module;
    assert!(module.verify().is_ok(), "{text}");
    assert_eq!(tuir::print_text(&module, None).unwrap(), text);

    // The round-tripped module's LLVM links against the clang-compiled support
    // object in both directions: Tuzo calls C, and check_from_c calls Tuzo.
    let llvm = tuzo_llvm_backend::emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
    assert!(llvm.contains("sret("), "{llvm}");
    let path = dir.join("by_value.ll");
    fs::write(&path, &llvm).unwrap();
    for optimization in ["-O0", "-O2"] {
        let executable = dir.join(format!("by_value_ir{optimization}"));
        let compiled = Command::new(&compiler)
            .args([optimization, "-I"])
            .arg(&dir)
            .arg(&path)
            .arg(&support)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        assert!(Command::new(executable).status().unwrap().success());
    }

    // The C backend stays frozen: by-value aggregates are a named capability error.
    let rejected = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-pipeline", "tuir", "-tuir-backend", "c", "-I"])
        .arg(&dir)
        .arg(&input)
        .arg("-o")
        .arg(dir.join("by_value_c"))
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("C backend"),
        "{}",
        String::from_utf8_lossy(&rejected.stderr)
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c4b_aggregate_rejections_are_explicit() {
    let dir = temp_dir();
    fs::write(
        dir.join("c4b_fam.h"),
        "struct Fam { int n; char data[]; };\nstruct Fam echo_fam(struct Fam);\n",
    )
    .unwrap();
    fs::write(
        dir.join("c4b_hole.h"),
        "struct Hole { int : 0; };\nstruct Hole echo_hole(struct Hole);\n",
    )
    .unwrap();
    fs::write(dir.join("c4b_varargs.h"), "int consume(int n, ...);\n").unwrap();
    for (name, source, message) in [
        (
            "variadic_aggregate",
            "#import <c4b_varargs.h>\nstruct S { int a; int b; };\nint main(void) { struct S s; s.a = 1; s.b = 2; return consume(1, s); }\n",
            "aggregate variadic arguments are outside the TUIR C4b slice (C4c)",
        ),
        (
            "aggregate_ordering",
            "struct S { int a; int b; };\nint main(void) { struct S a; struct S b; if (a < b) { return 1; } return 0; }\n",
            "comparison of aggregate values is outside the TUIR C4b slice",
        ),
        (
            "aggregate_ternary",
            "struct S { int a; int b; };\nint main(void) { struct S a; struct S b; struct S c; c = 1 ? a : b; return 0; }\n",
            "aggregate values in `?:` are outside the TUIR C4b slice",
        ),
        (
            "aggregate_cast",
            "struct S { int a; int b; };\nint main(void) { struct S s; s.a = 1; s.b = 2; return (int)s; }\n",
            "aggregate cast is outside the TUIR C4b slice",
        ),
        (
            "fam_by_value",
            "#import <c4b_fam.h>\nint main(void) { struct Fam f; f.n = 1; return echo_fam(f).n; }\n",
            "by value: it contains a flexible array member",
        ),
        (
            "empty_by_value",
            "#import <c4b_hole.h>\nint main(void) { struct Hole h; return echo_hole(h), 0; }\n",
            "by value: it has no storage",
        ),
    ] {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, source).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-pipeline", "tuir", "-emit-tuir", "-I"])
            .arg(&dir)
            .arg(&input)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!input.with_extension("tuir").exists(), "{name}");
    }

    // Non-arm64 by-value aggregate signatures are rejected. The CLI refuses a
    // target that differs from the toolchain before the backend's classification
    // error; the classification gate itself is covered by the backend test
    // `c4b_rejects_aggregate_signatures_on_x86_64`.
    let non_arm64 = dir.join("non_arm64.tuzo");
    fs::write(
        &non_arm64,
        "struct S { int a; int b; };\nstruct S id(struct S s) { return s; }\nint main(void) { struct S s; s.a = 1; s.b = 2; return id(s).a - 1; }\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args([
            "-pipeline",
            "tuir",
            "-tuir-backend",
            "llvm",
            "-target",
            "x86_64-apple-darwin",
        ])
        .arg(&non_arm64)
        .arg("-o")
        .arg(dir.join("non_arm64"))
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("requires toolchain target"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!non_arm64.with_extension("tuir").exists());
    fs::remove_dir_all(dir).unwrap();
}

// Regression for `char s[4][5] = {{"abcd"}, ...}` and the equivalent
// brace-elided form: a single string literal may initialize a character
// array with one optional pair of braces (C11 6.7.9p14). An open leftmost
// dimension (`char a[] = {"abcd"}`) infers the decoded bytes plus the
// terminating NUL, including embedded NULs. Both the TUIR/LLVM
// pipeline (-O0 and -O2) and the legacy C pipeline must agree on the
// resulting bytes, for file-scope/static and automatic objects alike.
#[test]
fn braced_string_initializes_fixed_char_arrays_on_both_pipelines() {
    let dir = temp_dir();
    let input = dir.join("braced_char.tuzo");
    fs::write(
        &input,
        r#"
#include <stdio.h>
#include <string.h>

static char g_nul[4] = {"a\0bc"};
static char g_fit[4] = {"abcd"};
static char g_pad[6] = {"ab"};
static int  g_nums[3] = {1, 2, 3};
static const char *g_ptrs[2] = {"x", "yy"};
struct S { char name[4]; int n; };
static char g_open[] = {"abcd"};
static char g_open_paren[] = {("wxyz")};
static char g_open_nul[] = {"a\0b"};
static const char *g_open_ptrs[] = {"abc", "de"};
static int  g_open_nums[] = {1, 2, 3};

int main(void) {
    char l_braced[2][5] = {{"abcd"}, {"asde"}};
    char l_fit[4] = {"wxyz"};
    char l_pad[6] = {"hi"};
    char l_nul[4] = {"a\0bc"};
    int  l_nums[3] = {4, 5, 6};
    const char *l_ptrs[2] = {"q", "rr"};
    struct S l_s = {{"amy"}, 9};
    char l_open[] = {"a\0b"};
    static char l_open_static[] = {"qrs"};
    char l_more_braced[3][5] = {{"abcd"}, {"asde"}, {"trbc"}};
    char l_elided[2][4] = {"ab", "cd"};
    char l_short[3][3] = {{"a"}, {"b"}};
    char l_open_rows[][5] = {"ab", "cd"};
    int bad = 0;

    if (strcmp(l_more_braced[0], "abcd") || strcmp(l_more_braced[1], "asde") || strcmp(l_more_braced[2], "trbc")) bad |= 1;
    if (strcmp(l_elided[0], "ab") || strcmp(l_elided[1], "cd")) bad |= 2;
    if (memcmp(g_nul, "a\0bc", 4)) bad |= 4;
    if (memcmp(g_fit, "abcd", 4)) bad |= 8;
    if (g_pad[0] != 'a' || g_pad[1] != 'b' || g_pad[2] != 0 || g_pad[5] != 0) bad |= 16;
    if (g_nums[0] != 1 || g_nums[1] != 2 || g_nums[2] != 3) bad |= 32;
    if (strcmp(g_ptrs[0], "x") || strcmp(g_ptrs[1], "yy")) bad |= 64;
    if (strcmp(l_short[0], "a") || strcmp(l_short[1], "b") || l_short[2][0] != 0) bad |= 128;

    if (strcmp(l_braced[0], "abcd") || strcmp(l_braced[1], "asde")) bad |= 512;
    if (memcmp(l_fit, "wxyz", 4)) bad |= 1024;
    if (l_pad[0] != 'h' || l_pad[1] != 'i' || l_pad[2] != 0) bad |= 2048;
    if (memcmp(l_nul, "a\0bc", 4)) bad |= 4096;
    if (l_nums[0] != 4 || l_nums[1] != 5 || l_nums[2] != 6) bad |= 8192;
    if (strcmp(l_ptrs[0], "q") || strcmp(l_ptrs[1], "rr")) bad |= 16384;
    if (strcmp(l_s.name, "amy") || l_s.n != 9) bad |= 32768;

    if (g_open[3] != 'd' || g_open[4] != 0) bad |= 65536;
    if (g_open_paren[3] != 'z' || g_open_paren[4] != 0) bad |= 131072;
    if (g_open_nul[1] != 0 || g_open_nul[2] != 'b' || g_open_nul[3] != 0) bad |= 262144;
    if (strcmp(g_open_ptrs[0], "abc") || g_open_ptrs[1][1] != 'e') bad |= 524288;
    if (g_open_nums[2] != 3) bad |= 1048576;
    if (l_open_rows[1][1] != 'd' || l_open_rows[0][2] != 0) bad |= 2097152;
    if (l_open[0] != 'a' || l_open[1] != 0 || l_open[2] != 'b' || l_open[3] != 0) bad |= 4194304;
    if (l_open_static[2] != 's' || l_open_static[3] != 0) bad |= 8388608;

    printf("bad=%d\n", bad);
    return bad != 0;
}
"#,
    )
    .unwrap();

    for (flags, name) in [
        (&["-pipeline", "tuir", "-tuir-backend", "llvm", "-O0"][..], "probe"),
        (&["-pipeline", "tuir", "-tuir-backend", "llvm", "-O2"][..], "probe-o2"),
        (&["-pipeline", "legacy"][..], "probe-legacy"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(flags)
            .args(["braced_char.tuzo", "-o", name])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let run = Command::new(dir.join(name)).output().unwrap();
        assert_eq!(run.status.code(), Some(0));
        assert_eq!(String::from_utf8_lossy(&run.stdout), "bad=0\n");
    }

    fs::remove_dir_all(dir).unwrap();
}

// The same initializer shape must reject over-long literals and anything that
// follows the string instead of silently accepting it.
#[test]
fn braced_string_rejects_overlong_and_excess_initializers() {
    let dir = temp_dir();
    for (name, source, message) in [
        ("too_long", "int main(void) { char a[4] = {\"abcde\"}; return a[0]; }\n", "initializer-string is too long for the array"),
        ("excess", "int main(void) { char a[5] = {\"abcd\", 1}; return a[0]; }\n", "excess elements in char array initializer"),
    ] {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, source).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["-pipeline", "tuir", "-tuir-backend", "llvm"])
            .arg(format!("{name}.tuzo"))
            .arg("-o")
            .arg(format!("{name}.out"))
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name} unexpectedly compiled");
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(combined.contains(message), "{name}: {combined}");
        assert!(!dir.join(format!("{name}.out")).exists());
    }
    fs::remove_dir_all(dir).unwrap();
}

// An inferred open dimension follows the same braced-string rule: anything
// after the literal is excess (never a silent resize), reported at the
// offending element's source position. The first element may be wrapped in
// transparent parentheses.
#[test]
fn inferred_braced_string_rejects_excess_elements_at_source_position() {
    let dir = temp_dir();
    for (name, source) in [
        (
            "inferred_excess",
            "int main(void) { char a[] = {\"abcd\", 1}; return a[0]; }\n",
        ),
        (
            "inferred_paren_excess",
            "int main(void) { char a[] = {(\"ab\"), \"cd\"}; return a[0]; }\n",
        ),
    ] {
        let input = dir.join(format!("{name}.tuzo"));
        fs::write(&input, source).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .current_dir(&dir)
            .args(["-pipeline", "tuir", "-tuir-backend", "llvm"])
            .arg(format!("{name}.tuzo"))
            .arg("-o")
            .arg(format!("{name}.out"))
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name} unexpectedly compiled");
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            combined.contains("excess elements in char array initializer"),
            "{name}: {combined}"
        );
        assert!(combined.contains(":1:38:"), "{name}: {combined}");
        assert!(!dir.join(format!("{name}.out")).exists());
    }
    fs::remove_dir_all(dir).unwrap();
}
