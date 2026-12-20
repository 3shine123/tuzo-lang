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
constexpr unsigned char mixed_remainder = -1 % 3U;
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
    assert!(c.contains("(-1 % 3U)"), "unsigned operand changed type:\n{c}");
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
fn constexpr_initializer_exactness_uses_target_subobject_type() {
    for (src, initializer) in [
        ("constexpr float scalar = 16777217;", "16777217"),
        ("struct S { float values[2]; }; constexpr struct S item = {.values[1] = 16777217};", "16777217"),
        ("struct S { float values[2]; }; constexpr struct S item = {0, 16777217};", "16777217"),
        ("constexpr float first = 16777216, second = {16777217};", "16777217"),
        ("struct S { float values[2]; }; constexpr struct S item = {0, 16777216 + 1};", "16777216 + 1"),
    ] {
        let diagnostics = c23_pipeline().analyze(src, "constexpr_exactness.tuzo");
        let errors = diagnostics
            .iter()
            .filter(|d| d.severity == cst::Severity::Error)
            .collect::<Vec<_>>();
        let col = src.find(initializer).unwrap() + 1;
        assert_eq!(errors.len(), 1, "{src}: {diagnostics:?}");
        assert!(errors[0].message.contains("not exactly representable"));
        assert_eq!((errors[0].line, errors[0].col), (1, col));
        assert_eq!(errors[0].end_col, Some(col + initializer.len()));
    }
    let accepted = c23_errors(
        "constexpr float rounded = 16777217.0f; constexpr float casted = (float)16777217;",
    );
    assert!(accepted.is_empty(), "{accepted:?}");
    let rewrite = c23_pipeline().transpile(
        "constexpr float scalar = 16777217;",
        "constexpr_rewrite.tuzo",
    );
    assert!(
        rewrite.is_err(),
        "rewrite-only transpilation must fail before emitting C: {rewrite:?}"
    );
}

#[test]
fn constexpr_long_width_matches_clang_target() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    for (target, wide) in [
        ("arm64-apple-macosx15", true),
        ("x86_64-pc-windows-msvc", false),
        ("i686-unknown-linux-gnu", false),
    ] {
        let mut pipeline = c23_pipeline();
        pipeline.c_cc = vec![clang.clone(), "-target".into(), target.into()];
        for (source, accepted) in [
            ("constexpr long x = 2147483647L;", true),
            ("constexpr long x = 2147483648LL;", wide),
            ("constexpr unsigned long x = 4294967296ULL;", wide),
            ("constexpr unsigned long x = -1;", false),
            ("constexpr float x = 4294967296UL;", true),
            ("constexpr float x = 4294967297UL;", false),
            ("constexpr float x = 16777216 + 1;", false),
            ("constexpr float x = (16777216 + 1) - 1;", true),
            ("constexpr float x = 16777216.0 + 1;", false),
            ("constexpr float x = 16777216.0f + 1;", true),
            ("constexpr float x = (16777216.0f + 1) + 1.0;", false),
            ("constexpr unsigned char x = 128 * 2;", false),
            ("constexpr unsigned char x = 512 / 2;", false),
            ("constexpr unsigned char x = 769 % 513;", false),
            ("constexpr unsigned char x = 255 + 1 - 1;", true),
            ("constexpr unsigned char x = -1 + 1U;", true),
        ] {
            let mut oracle = Command::new(&clang)
                .args(["-target", target, "-std=c23", "-pedantic-errors", "-fsyntax-only", "-x", "c", "-"])
                .stdin(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            oracle.stdin.take().unwrap().write_all(source.as_bytes()).unwrap();
            let oracle = oracle.wait_with_output().unwrap();
            let clang_stderr = String::from_utf8_lossy(&oracle.stderr);
            assert_eq!(oracle.status.success(), accepted, "{target}: {source}: {clang_stderr}");
            let diagnostics = pipeline.analyze(source, "constexpr_long.tuzo");
            let errors: Vec<_> = diagnostics.iter().filter(|d| d.severity == cst::Severity::Error).collect();
            assert_eq!(errors.len(), usize::from(!accepted), "{target}: {source}: {diagnostics:?}");
            if let Some(error) = errors.first() {
                assert!(clang_stderr.contains("not exactly representable"), "{clang_stderr}");
                assert!(error.message.contains("not exactly representable"), "{error:?}");
                assert_eq!(
                    (error.line, error.col),
                    (1, source.find(" = ").unwrap() + 4),
                    "{target}: {source}: {error:?}"
                );
                assert!(pipeline.transpile(source, "constexpr_long.tuzo").is_err());
            }
        }
    }
}

#[test]
fn constexpr_named_values_follow_lexical_bindings() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let outer = "constexpr int n = 16777217;\n";
    for (body, expected) in [
        ("constexpr float x = n;", Some((2, " = n"))),
        ("constexpr float x = 2 + n;", Some((2, " = 2"))),
        ("constexpr float x = 1 + n;", None),
        ("constexpr unsigned u = 4294967295U; constexpr unsigned char x = u + 1;", None),
        ("constexpr unsigned u = 250; constexpr unsigned char x = u + 10;", Some((2, " = u"))),
        ("constexpr unsigned u = 0; constexpr unsigned char x = -1 + u;", Some((2, " = -"))),
        ("constexpr unsigned u = 1; constexpr unsigned char x = -1 + u;", None),
        ("constexpr unsigned u = 1; constexpr unsigned char x = -u;", Some((2, " = -"))),
        ("constexpr unsigned u = 1; constexpr unsigned char x = -u / u;", Some((2, " = -"))),
        ("constexpr unsigned u = 3; constexpr unsigned char x = -1 % u;", None),
        ("constexpr int a = {n}, b = a;\nconstexpr float x = b;", Some((3, " = b"))),
        ("void f(void) { constexpr int n = 1; constexpr float x = n; }", None),
        ("void f(void) { { constexpr int n = 1; }\nconstexpr float x = n; }", Some((3, " = n"))),
        ("void f(void) { for (constexpr int n = 1; ; ) { constexpr float x = n; break; }\nconstexpr float x = n; }", Some((3, " = n"))),
        ("void f(void) { enum { n = 1 }; constexpr float x = n; }", None),
        ("void f(void) { enum { n = 1 } value; constexpr float x = n; }", None),
        ("void f(void) { for (int n = 1; n; --n) {}\nconstexpr float x = n; }", Some((3, " = n"))),
        ("void f(void) { for (constexpr int m = 1; ; ) break;\nconstexpr float x = m; }", Some((3, ""))),
        ("void f(void) { int n = 1; constexpr float x = n; }", Some((2, ""))),
        ("void f(int n) { constexpr float x = n; }", Some((2, ""))),
        ("void f(void) { constexpr int n = n; }", Some((2, ""))),
        ("constexpr double d = n;\nconstexpr int x = d;", Some((3, " = d"))),
        ("constexpr int x = 1.5 + 1.5;", Some((2, " = 1"))),
        ("typedef float F; constexpr F f = 16777216.0f; constexpr float x = f + 1;", None),
        ("typedef float F; constexpr F f = 16777216.0f; constexpr float x = (f + 1) + 1.0;", Some((2, " = ("))),
        ("constexpr float x = (n - 16777216.0f) + 16777216.0;", None),
        ("typedef int Count; constexpr Count count = 16777217; constexpr float x = 2 + count;", Some((2, " = 2"))),
        ("typedef int Count; constexpr Count count = 16777217; constexpr float x = 1 + count;", None),
        ("typedef int Count; constexpr Count first = 1, count = 16777217;\nvoid f(void) { typedef unsigned Count;\nconstexpr float x = 2 + count; }", Some((4, " = 2"))),
        ("typedef unsigned Count; constexpr Count count = 4294967295U;\nvoid f(void) { typedef int Count; constexpr unsigned char x = count + 1; }", None),
        ("typedef int T;\nvoid f(void) { typedef float T;\nconstexpr T x = n; }", Some((4, " = n"))),
        ("typedef float T;\nvoid f(void) { typedef int T; constexpr T x = n; }", None),
        ("typedef int T;\nvoid f(void) { typedef double T; constexpr T d = 1;\nconstexpr int x = d; }", Some((4, " = d"))),
    ] {
        let source = format!("{outer}{body}\n");
        let mut child = Command::new(&clang)
            .args(["-std=c23", "-pedantic-errors", "-fsyntax-only", "-x", "c", "-"])
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(source.as_bytes()).unwrap();
        let oracle = child.wait_with_output().unwrap();
        let stderr = String::from_utf8_lossy(&oracle.stderr);
        assert_eq!(oracle.status.success(), expected.is_none(), "{source}: {stderr}");
        let diagnostics = c23_pipeline().analyze(&source, "constexpr_binding.tuzo");
        let errors: Vec<_> = diagnostics.iter().filter(|d| d.severity == cst::Severity::Error).collect();
        assert_eq!(errors.len(), usize::from(expected.is_some()), "{source}: {diagnostics:?}");
        if let Some((line, marker)) = expected {
            assert_eq!(errors[0].line, line, "{source}: {diagnostics:?}");
            if marker.is_empty() {
                assert!(errors[0].message.contains("constant expression"), "{diagnostics:?}");
            } else {
                let col = source.lines().nth(line - 1).unwrap().find(marker).unwrap() + 4;
                assert!(stderr.contains(&format!("<stdin>:{line}:{col}: error:")), "{stderr}");
                assert_eq!(errors[0].col, col, "{source}: {diagnostics:?}");
                assert!(errors[0].message.contains("not exactly representable"), "{diagnostics:?}");
            }
            assert!(c23_pipeline().transpile(&source, "constexpr_binding.tuzo").is_err());
        }
    }
}

#[test]
fn constexpr_named_members_check_exact_representation() {
    let declarations = "struct I { int n; }; struct S { struct I i; }; union U { int n; double d; };\n";
    for (body, expected) in [
        ("constexpr struct S s = {16777217}; constexpr float x = s.i.n;", true),
        ("constexpr struct S s = {.i.n = 16777217}, t = s; constexpr float x = (t).i.n;", true),
        ("constexpr union U u = {.n = 16777217}; constexpr float x = u.n;", true),
        ("constexpr struct S s = {{16777217}}; constexpr float x = s.i.n + 1;", false),
        ("constexpr struct S s = {.i.n = 16777217, .i = {1}}; constexpr float x = s.i.n;", false),
        ("constexpr struct S s = {{16777217}}; void f(void) { constexpr struct S s = {{1}}; constexpr float x = s.i.n; }", false),
    ] {
        let source = format!("{declarations}{body}");
        let errors = c23_errors(&source);
        assert_eq!(errors.len(), usize::from(expected), "{body}: {errors:?}");
        if expected {
            assert!(errors[0].contains("not exactly representable"), "{errors:?}");
        }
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
fn typeof_assignment_checks_resolved_const_qualification() {
    for declaration in [
        "const int source = 0; typeof(source) value = 0;",
        "typeof(CI) value = 0;",
        "const typeof_unqual(const int) value = 0;",
    ] {
        let source = format!("typedef const int CI;\nvoid f(void) {{ {declaration}\n    value = 1;\n}}");
        let mut pipeline = c23_pipeline();
        pipeline.pure_c = true;
        let diagnostics = pipeline.analyze(&source, "typeof_assignment.c");
        assert!(diagnostics.iter().any(|d| {
            d.severity == cst::Severity::Error
                && d.line == 3
                && d.col == 5
                && d.message.contains("cannot assign to variable 'value' with const-qualified type")
        }), "{source}: {diagnostics:?}");
    }
    for declaration in [
        "const int source = 0; typeof_unqual(source) value = 0;",
        "typedef const int CI; typeof_unqual(CI) value = 0;",
        "typeof_unqual(const typeof_unqual(int)) value = 0;",
    ] {
        let source = format!("typedef const int CI;\nvoid f(void) {{ {declaration} value = 1; }}");
        let errors = c23_errors(&source);
        assert!(errors.is_empty(), "{source}: {errors:?}");
    }
}

#[test]
fn typeof_binds_block_typedefs_at_the_declaration() {
    for (declarations, rejected) in [
        ("typedef const int CI; typeof(CI) value = 0; value = 1;", true),
        ("typedef const int CI; CI value = 0; { typedef int CI; value = 1; }", true),
        ("typedef const int CI; CI first = 0, value = 0; value = 1;", true),
        ("typedef int CI; CI value = 0; { typedef const int CI; value = 1; }", false),
        ("typedef const int CI; typeof_unqual(CI) value = 0; value = 1;", false),
        ("typedef const int CI; const typeof_unqual(CI) value = 0; value = 1;", true),
        ("typedef int CI; { typedef const int CI; typeof(CI) value = 0; value = 1; }", true),
        ("typedef const int CI; { typedef int CI; typeof(CI) value = 0; value = 1; }", false),
        ("typedef const int CI; typeof(CI) value = 0; { typedef int CI; value = 1; }", true),
        ("typedef const int CI; typedef CI Chain; { typedef int CI; typeof(Chain) value = 0; value = 1; }", true),
        ("typedef const int CI; { typedef int CI; } typeof(CI) value = 0; value = 1;", true),
    ] {
        let source = format!("void probe(void) {{ {declarations} }}\n");
        let errors = c23_errors(&source);
        if rejected {
            assert_eq!(errors.len(), 1, "{source}: {errors:?}");
            assert!(errors[0].contains("cannot assign to variable 'value' with const-qualified type"));
        } else {
            assert!(errors.is_empty(), "{source}: {errors:?}");
        }
    }
}

#[test]
fn typeof_unqual_rejects_bit_field_designators_but_accepts_values() {
    let declarations = "struct Bits { unsigned flags : 3; unsigned plain; };\nstruct Bits bits;\nstruct Bits *ptr;\n";
    for body in [
        "typeof_unqual(bits.flags) value = 0;",
        "typeof_unqual((ptr->flags)) value = 0;",
        "int f(typeof_unqual(bits.flags) value);",
        "struct Holder { typeof_unqual(bits.flags) value; };",
        "typedef typeof_unqual(bits.flags) Invalid;",
        "typeof_unqual(bits.flags) values[2];",
        "(void)sizeof(typeof_unqual(bits.flags));",
        "(void)(typeof_unqual(bits.flags))0;",
        "int f(struct Bits *p, typeof_unqual(p->flags) value);",
        "int (*f)(typeof_unqual(bits.flags)) = 0;",
        "(void)_Generic(0u, typeof_unqual(bits.flags): 0, default: 1);",
        "struct Nested { union { struct { unsigned flags : 3; }; }; } nested; typeof_unqual(nested.flags) value;",
    ] {
        let source = format!("{declarations}void probe(void) {{\n    {body}\n}}\n");
        let mut pipeline = c23_pipeline();
        pipeline.pure_c = true;
        let diagnostics = pipeline.analyze(&source, "typeof_bit_field.c");
        let errors: Vec<_> = diagnostics
            .iter()
            .filter(|d| d.severity == cst::Severity::Error)
            .collect();
        assert_eq!(errors.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(errors[0].line, 5, "{source}: {diagnostics:?}");
        assert_eq!(errors[0].message, "invalid application of 'typeof_unqual' to bit-field");
        assert!(errors[0].end_col.is_some_and(|end| end > errors[0].col));
    }
    for body in [
        "typeof_unqual(bits.plain) value = 0;",
        "typeof_unqual(bits.flags + 0) value = 0;",
        "typeof_unqual((unsigned)bits.flags) value = 0;",
        "typeof_unqual((0, bits.flags)) value = 0;",
        "typeof_unqual((bits.flags = 1)) value = 0;",
        "typeof_unqual(++bits.flags) value = 0;",
        "typeof_unqual(bits.flags++) value = 0;",
        "struct Plain { unsigned flags; } plain; typeof_unqual(plain.flags) value = 0;",
        "struct Bits { unsigned flags; } local; typeof_unqual(local.flags) value = 0;",
    ] {
        let source = format!("{declarations}void probe(void) {{ {body} }}");
        let errors = c23_errors(&source);
        assert!(errors.is_empty(), "{source}: {errors:?}");
    }
}

#[test]
fn typeof_rejects_bit_fields_without_changing_dialect_spelling() {
    let declarations = "struct Bits { unsigned flags : 3; } bits;\n";
    for (c23, spelling) in [(true, "typeof"), (false, "__typeof__")] {
        let mut pipeline = c23_pipeline();
        pipeline.c23 = c23;
        pipeline.pure_c = true;
        for (body, line) in [
            (format!("{spelling}(bits.flags) value;"), 2),
            (format!("void f(void) {{\n    {spelling}((bits.flags)) value;\n}}"), 3),
            (format!("void f({spelling}(bits.flags) value);"), 2),
        ] {
            let source = format!("{declarations}{body}");
            let diagnostics = pipeline.analyze(&source, "typeof_bit_field.c");
            let errors: Vec<_> = diagnostics.iter().filter(|d| d.severity == cst::Severity::Error).collect();
            assert_eq!(errors.len(), 1, "{source}: {diagnostics:?}");
            assert_eq!(errors[0].message, "invalid application of 'typeof' to bit-field");
            assert_eq!(errors[0].line, line);
            assert!(errors[0].end_col.is_some_and(|end| end > errors[0].col));
        }
        let valid = format!("{declarations}void f(void) {{ {spelling}(bits.flags + 0) value = 0; }}");
        let diagnostics = pipeline.analyze(&valid, "typeof_value.c");
        assert!(!diagnostics.iter().any(|d| d.severity == cst::Severity::Error), "{diagnostics:?}");
    }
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
