//! `autotype` local type deduction (`docs/plans/autotype_design.md`): the
//! marker is recognized only in a declaration's type position, the deduced
//! static type is the initializer's checker type (never a fallback guess), and
//! every lowering pass downstream sees the resolved type — no `auto`
//! placeholder survives into generated C.
//!
//! Generated-C checks go through the CLI: codegen initializes process-global
//! metadata (`METHOD_METADATA`), so one process can emit only once.
//!
//! Object/ARC/generic behavior is covered by `tests/standalone/autotype_test.tuzo` (the
//! integration runner) because it needs the Foundation library.

use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use tuzoc::pipeline::Pipeline;

static CASE: AtomicUsize = AtomicUsize::new(0);

#[test]
fn llvm_auto_language_modes() {
    let dir = std::env::temp_dir().join(format!("tuzo_auto_modes_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let input = dir.join("probe.c");
    let probe = |language, standard, source: &str, error: Option<&str>| {
        std::fs::write(&input, source).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .env("LC_ALL", "C")
            .args(["run", "-x", language, standard])
            .arg(&input)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        if let Some(message) = error {
            assert!(
                !output.status.success() && stderr.contains(message),
                "{stderr}"
            );
        } else {
            assert!(output.status.success(), "{language} {standard}: {stderr}");
        }
    };
    for standard in ["-std=c89", "-std=c99", "-std=c11", "-std=c17", "-std=c23"] {
        probe("tuzo", standard, "auto f(void) { return 4294967296L; } int main(void) { auto int zero = 0; auto x = f(); return zero + (x != 4294967296L); }", None);
        probe(
            "c",
            standard,
            "int main(void) { auto int x = 1; __auto_type y = 2L; return x + y != 3; }",
            None,
        );
    }
    probe("c", "-std=c23", "auto g = 3; int main(void) { static auto x = 4; const auto y = 5; register auto z = 6; return g + x + y + z != 18; }", None);
    for (specifiers, diagnostic) in [
        (
            "auto register int",
            "cannot combine with previous 'register' declaration specifier",
        ),
        (
            "register auto int",
            "cannot combine with previous 'register' declaration specifier",
        ),
        (
            "auto static int",
            "cannot combine with previous 'static' declaration specifier",
        ),
        (
            "static int auto",
            "cannot combine with previous 'static' declaration specifier",
        ),
        ("auto auto int", "duplicate 'auto' declaration specifier"),
    ] {
        let source = format!("int main(void) {{ {specifiers} x = 1; return 0; }}");
        for (language, standard) in [("c", "-std=c17"), ("c", "-std=c23"), ("tuzo", "-std=c23")] {
            probe(language, standard, &source, Some(diagnostic));
        }
    }
    probe(
        "c",
        "-std=c23",
        "typedef long T; int main(void) { auto T x = 4294967296L; return x != 4294967296L; }",
        None,
    );
    probe(
        "c",
        "-std=c17",
        "int main(void) { auto x = 3; return x; }",
        Some("requires C23"),
    );
    probe(
        "c",
        "-std=c23",
        "auto f(void) { return 1; } int main(void) { return 0; }",
        Some("only available for object definitions"),
    );
    probe("tuzo", "-std=c23", "auto f(void) { int x = 0; { auto x = 4294967296L; return x; } } int main(void) { return f() != 4294967296L; }", None);
    probe("tuzo", "-std=c23", "auto f(void) { for (long x = 4294967296L;;) { return x; } } int main(void) { return f() != 4294967296L; }", None);
    probe("tuzo", "-std=c23", "#import <Foundation/NPObject.htu>
@interface Probe : NPObject\n+ (auto)value;\n@end\n@implementation Probe\n+ (auto)value { long x = 4294967296L; return x; }\n@end\nint main(void) { return [Probe value] != 4294967296L; }", None);
    std::fs::remove_file(input).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

fn analyze_errors(src: &str, c23: bool) -> Vec<String> {
    let mut pipeline = Pipeline::new();
    pipeline.c23 = c23;
    pipeline
        .analyze(src, "autotype.tuzo")
        .into_iter()
        .filter(|d| d.severity == cst::Severity::Error)
        .map(|d| d.message)
        .collect()
}

fn errors(src: &str) -> Vec<String> {
    analyze_errors(src, false)
}

#[test]
fn tuzo_bool_spellings_share_the_c_type() {
    let source = "BOOL short_name(tuzo_BOOL value) { return value; }\n\
                  tuzo_BOOL full_name(BOOL value) { return value; }\n\
                  _Bool c_name(_Bool value) { return value; }\n\
                  struct { BOOL short_value; tuzo_BOOL full_value; } flags;\n\
                  struct Flags { union { const BOOL ready; _Bool raw; } state; } tagged;";
    for flags in [&[][..], &["-eh", "legacy"][..]] {
        let c = rewrite_with(source, flags);
        assert!(c.contains("tuzo_BOOL short_name(tuzo_BOOL value)"), "{c}");
        assert!(c.contains("tuzo_BOOL full_name(tuzo_BOOL value)"), "{c}");
        assert!(c.contains("_Bool c_name(_Bool value)"), "{c}");
        assert!(
            c.contains("tuzo_BOOL short_value; tuzo_BOOL full_value;"),
            "{c}"
        );
        assert!(c.contains("const tuzo_BOOL ready; _Bool raw;"), "{c}");
    }
}

#[test]
fn inline_selector_fields_use_the_runtime_type() {
    let source = "#include <tuzo/runtime.h>\n\
                  struct { SEL value; int SEL_count; } flags;\n\
                  struct Tagged { union { const SEL *ptr; tuzo_SEL raw; } state; } tagged;\n\
                  struct { char label[sizeof(\"SEL\")]; } literal;";
    for flags in [&[][..], &["-eh", "legacy"][..]] {
        let c = rewrite_with(source, flags);
        assert!(c.contains("tuzo_SEL value; int SEL_count;"), "{c}");
        assert!(c.contains("const tuzo_SEL *ptr; tuzo_SEL raw;"), "{c}");
        assert!(c.contains("sizeof(\"SEL\")"), "{c}");
    }
}

/// Transpile `src` through the real CLI and return the generated C.
fn rewrite(src: &str) -> String {
    rewrite_with(src, &[])
}

fn rewrite_with(src: &str, flags: &[&str]) -> String {
    let n = CASE.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tuzo_deduce_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let tuzo = dir.join(format!("case{n}.tuzo"));
    let c = dir.join(format!("case{n}.c"));
    std::fs::write(&tuzo, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .env("LC_ALL", "C")
        .args(flags)
        .args(["-rewrite-tuzo", tuzo.to_str().unwrap(), "-o"])
        .arg(&c)
        .output()
        .expect("tuzoc runs");
    assert!(
        out.status.success(),
        "tuzoc failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let generated = std::fs::read_to_string(&c).expect("generated C");
    std::fs::remove_file(&tuzo).ok();
    std::fs::remove_file(&c).ok();
    generated
}

fn assert_rejected(src: &str, needle: &str) {
    let messages = errors(src);
    assert!(
        messages.iter().any(|m| m.contains(needle)),
        "expected a diagnostic containing {needle:?}, got {messages:?}"
    );
}

fn assert_accepted(src: &str) {
    let messages = errors(src);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn deduced_types_survive_to_generated_c() {
    let src = "\
struct S { int x; };
const int ci = 7;
int arr[3] = {1, 2, 3};
int add_one(int v) { return v + 1; }
int printf_like(const char *fmt, ...) { return (int)fmt[0]; }
int sum3(int a[3]) { return a[0] + a[1] + a[2]; }

int main(void) {
    struct S a;
    a.x = 4;
    auto s = a;
    double y = 2.5;
    auto dy = y;
    auto cp = &ci;
    int x = 3;
    int *p = &x;
    auto pp = &p;
    auto pa = &arr;
    auto ap = arr;
    auto ch = 'z';
    auto ul = 5UL;
    auto b = ^int(int v) { return v + 1; };
    auto c = ^(int v) { int t = v; return t * 2; };
    auto d = ^void(void) { };
    void (*fp)(int) = 0;
    auto g = fp;
    auto f1 = add_one;
    auto f2 = &add_one;
    auto f3 = printf_like;
    auto f4 = sum3;
    d();
    return b(1) + c(2) + s.x + (int)dy + (*cp) + **pp + (*pa)[1] + ap[2]
         + (int)ch + (int)ul + (g == 0) + f1(1) + f2(2) + f3(\"x\");
}
";
    let c = rewrite(src);
    assert!(
        !c.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
            .any(|word| word == "auto"),
        "the marker reached generated C:\n{c}"
    );
    for expected in [
        // scalars keep their exact width/signedness
        "double dy = y;",
        "char ch = 'z';",
        "unsigned long ul = 5UL;",
        // aggregate initializer
        "struct S s = a;",
        // `&` qualifies the POINTEE, nests pointer levels, and keeps array
        // identity; a bare array decays to a pointer to its element
        "const int * cp = &ci;",
        "int * * pp = &p;",
        "int (*pa)[3] = &arr;",
        "int * ap = arr;",
        // block literals deduce their written signature; an omitted return
        // type is inferred from the body's returns
        "int (^b)(int) = (^int(int v) { return (v + 1); });",
        "int (^c)(int) = (^int(int v) { int t = v; return (t * 2); });",
        "void (^d)(void) = (^void() { });",
        // a function-pointer variable copies its declarator
        "void (*g)(int) = fp;",
        // a function designator (and `&function`) decays to a pointer whose
        // signature is the declared one, ellipsis included
        "int (*f1)(int) = add_one;",
        "int (*f2)(int) = &add_one;",
        "int (*f3)(const char *, ...) = printf_like;",
        // C parameter adjustment (6.7.6.3p7): the array parameter is a
        // pointer in the function type, not the element type
        "int (*f4)(int *) = sum3;",
    ] {
        assert!(c.contains(expected), "missing `{expected}`:\n{c}");
    }
}

#[test]
fn method_return_types_are_deduced_from_all_value_returns() {
    let c = rewrite(
        "@interface Counter : NPObject { int _value; }\n- (auto)value;\n@end\n\
         @implementation Counter\n- (auto)value { return _value; }\n@end\n\
         int main(void) { return [[Counter alloc] value]; }",
    );
    assert!(c.contains("int (*value)(NPObject *, tuzo_SEL);"), "{c}");
    assert!(
        !c.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
            .any(|word| word == "auto"),
        "{c}"
    );
}

#[test]
fn unsupported_method_return_inference_is_rejected() {
    for src in [
        "@interface F : NPObject\n- (int)value;\n@end\n@implementation F\n- (auto)value { return [self value]; }\n@end",
        "@interface F : NPObject\n- (int)value;\n@end\n@implementation F\n- (auto)value { if (1) return 1; return 1.0; }\n@end",
        "@interface F : NPObject\n- (int)value;\n@end\n@implementation F\n- (auto)value { if (1) return 1; return; }\n@end",
    ] {
        assert_rejected(src, "consistent, non-recursive value returns");
    }
}

#[test]
fn object_initializers_deduce_their_static_type() {
    let c = rewrite(
        "#import <Foundation/Foundation.htu>\n\
         @interface Counter : NPObject\n\
         - (instancetype)initWithValue:(int)v;\n\
         - (int)value;\n\
         @end\n\
         @implementation Counter\n\
         - (instancetype)initWithValue:(int)v { self = [super init]; return self; }\n\
         - (int)value { return 0; }\n\
         @end\n\
         @interface Box<T> : NPObject {\n\
             T _storage;\n\
         }\n\
         - (instancetype)initWithItem:(T)v;\n\
         - (T)item;\n\
         @end\n\
         @implementation Box<T>\n\
         - (instancetype)initWithItem:(T)v { self = [super init]; return self; }\n\
         - (T)item { return _storage; }\n\
         @end\n\
         int main(void) {\n\
             auto c = [[Counter alloc] initWithValue:9];\n\
             auto gb = [[Box<NPString> alloc] initWithItem:@\"x\"];\n\
             auto s = @\"hi\";\n\
             auto ps = &s;\n\
             return [c value] + (int)[s length] + ([gb item] != 0) + (ps != 0);\n\
         }",
    );
    // `instancetype` resolves against the known receiver class, so the
    // deduced variable keeps typed dispatch; a string literal deduces the
    // model's erased object type (`id`), never a guessed concrete class.
    assert!(c.contains("Counter * c = "), "{c}");
    assert!(c.contains("Box_NPString_ptr * gb = "), "{c}");
    assert!(c.contains("NPObject * s = "), "{c}");
    // The deduced `s` is a class value; taking its address preserves a real
    // pointer level in the generated C representation.
    assert!(c.contains("NPObject * * ps = "), "{c}");
    assert!(
        !c.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
            .any(|word| word == "auto"),
        "{c}"
    );
}

#[test]
fn deduction_is_target_independent() {
    let src = "\
struct S { int x; };
int add_one(int v) { return v + 1; }
int main(void) {
    auto i = 42;
    int arr[2] = {1, 2};
    auto a = arr;
    auto f = add_one;
    auto b = ^int(int v) { return v; };
    struct S v;
    auto w = v;
    return i + a[0] + f(1) + b(2) + w.x;
}";
    let hosted = rewrite(src);
    let freestanding = rewrite_with(src, &["-ffreestanding"]);
    for expected in [
        "int i = 42;",
        "int * a = arr;",
        "int (*f)(int) = add_one;",
        "int (^b)(int) = ",
        "struct S w = v;",
    ] {
        assert!(
            hosted.contains(expected),
            "hosted missing `{expected}`:\n{hosted}"
        );
        assert!(
            freestanding.contains(expected),
            "freestanding missing `{expected}`:\n{freestanding}"
        );
    }
}

#[test]
fn undeducible_initializers_are_rejected() {
    for (src, needle) in [
        (
            "int main(void) { auto x = nil; return 0; }",
            "cannot deduce a type from this initializer",
        ),
        (
            "int main(void) { auto x = {}; return 0; }",
            "cannot deduce a type from this initializer",
        ),
        (
            "int main(void) { auto x = (void)0; return 0; }",
            "cannot deduce a type from a 'void' expression",
        ),
        (
            "int main(void) { auto x; return 0; }",
            "'auto' requires an initializer to deduce a type",
        ),
        (
            "void cb(int x) { } int main(void) { void (*fp)(int) = cb; auto g = &fp; return 0; }",
            "cannot deduce a type from this initializer",
        ),
        (
            "int main(void) { int (^b)(int) = ^int(int v) { return v; }; auto c = &b; return 0; }",
            "cannot deduce a type from this initializer",
        ),
        (
            "#include <stdio.h>\nint main(void) { auto p = printf; return 0; }",
            "declared by a C header without a Tuzo-visible type",
        ),
    ] {
        assert_rejected(src, needle);
    }
}

#[test]
fn illegal_positions_are_rejected() {
    for (src, needle) in [
        (
            "int main(void) { auto *p = 0; return 0; }",
            "cannot be combined with pointer, array, block or qualifier declarators",
        ),
        (
            "int main(void) { auto x = 1, y = 2; return x + y; }",
            "cannot be used with multiple declarators",
        ),
        (
            "void f(auto x); int main(void) { return 0; }",
            "cannot be used in a parameter type",
        ),
        (
            "auto f(void); int main(void) { return 0; }",
            "function return type requires a definition",
        ),
        (
            "@interface F\n@property auto x;\n@end\nint main(void) { return 0; }",
            "cannot be used in a property type",
        ),
        (
            "struct S { auto x; }; int main(void) { return 0; }",
            "cannot be used in a struct or union field type",
        ),
        (
            "typedef auto T; int main(void) { return 0; }",
            "cannot be used in a typedef",
        ),
    ] {
        assert_rejected(src, needle);
    }
    // The fixed-underlying-type spelling itself is C23-gated.
    let messages = analyze_errors("enum E : auto { A }; int main(void) { return 0; }", true);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("cannot be used as an enum underlying type")),
        "{messages:?}"
    );
}

#[test]
fn field_initializers_are_deduced_and_run_from_the_class_hook() {
    let c = rewrite(
        "@interface Counter : NPObject {\n\
             auto _value = 41;\n\
             auto _tag = 'z';\n\
         }\n\
         - (int)value;\n\
         @end\n\
         @implementation Counter\n\
         static auto _bump = 1;\n\
         - (int)value { return _value + _bump; }\n\
         @end\n\
         int main(void) { return [[Counter alloc] value]; }",
    );
    // The deduced types reach the struct layout, the static field keeps its
    // deduced type, and the defaults are real runtime assignments inside the
    // per-class hook (never a C static initializer).
    assert!(c.contains("int _value;"), "{c}");
    assert!(c.contains("char _tag;"), "{c}");
    assert!(c.contains("static int _bump = 1;"), "{c}");
    assert!(c.contains("((struct Counter *)self)->_value = 41;"), "{c}");
    assert!(c.contains("((struct Counter *)self)->_tag = 'z';"), "{c}");
    assert!(
        c.contains(".init_instance = Counter__tuzo_init_instance,"),
        "{c}"
    );
    assert!(
        !c.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
            .any(|word| word == "auto"),
        "{c}"
    );
}

#[test]
fn fields_require_an_initializer_and_reject_undeducible_values() {
    assert_rejected(
        "@interface F : NPObject { auto _x; }\n@end\nint main(void) { return 0; }",
        "'auto' requires an initializer to deduce a type",
    );
    assert_rejected(
        "@interface F : NPObject { auto _x = nil; }\n@end\nint main(void) { return 0; }",
        "cannot deduce a type from this initializer",
    );
    // The class header anchor is the ivar itself, not the opening brace.
    let mut pipeline = Pipeline::new();
    let diags = pipeline.analyze(
        "@interface F : NPObject {\n    auto _x;\n}\n@end\nint main(void) { return 0; }",
        "field_diag.tuzo",
    );
    let diag = diags
        .iter()
        .find(|d| d.message.contains("requires an initializer"))
        .expect("ivar diagnostic");
    assert_eq!(
        diag.line, 2,
        "diagnostic must sit on the ivar line: {diag:?}"
    );
}

#[test]
fn deduced_field_type_is_visible_to_method_return_inference() {
    // The ivar type table is collected before deduction; the deduced type
    // must be written back or a method returning the field probes the stale
    // marker and reports "no resolved type".
    let c = rewrite(
        "@interface Counter : NPObject {\n\
             auto _value = 0;\n\
         }\n\
         - (auto)value;\n\
         @end\n\
         @implementation Counter\n\
         - (auto)value { return _value; }\n\
         @end\n\
         int main(void) { return [[Counter alloc] value]; }",
    );
    assert!(c.contains("int _value;"), "{c}");
    assert!(c.contains("int (*value)(NPObject *, tuzo_SEL);"), "{c}");
    assert!(c.contains("Counter__tuzo_init_instance"), "{c}");
    assert!(
        !c.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
            .any(|word| word == "auto"),
        "{c}"
    );
}

#[test]
fn failed_field_deduction_is_reported_once_at_the_definition() {
    // The ivar's own error is the root cause; the method definition reports
    // that its return expression has no resolved type. The interface
    // declaration must not claim the definition is missing — it is right
    // there and already diagnosed.
    let mut pipeline = Pipeline::new();
    let diags = pipeline.analyze(
        "@interface Counter : NPObject {\n\
             auto _value;\n\
         }\n\
         - (auto)value;\n\
         @end\n\
         @implementation Counter\n\
         - (auto)value { return _value; }\n\
         @end\n\
         int main(void) { return 0; }",
        "cascade.tuzo",
    );
    let errors: Vec<_> = diags
        .iter()
        .filter(|d| d.severity == cst::Severity::Error)
        .collect();
    assert!(
        errors
            .iter()
            .any(|d| d.message.contains("requires an initializer") && d.line == 2),
        "ivar error missing: {errors:?}"
    );
    assert!(
        errors
            .iter()
            .any(|d| d.message.contains("no resolved type") && d.line == 7),
        "definition error missing: {errors:?}"
    );
    assert!(
        !errors
            .iter()
            .any(|d| d.message.contains("visible non-virtual")),
        "declaration must not report a missing definition: {errors:?}"
    );
}

#[test]
fn static_fields_deduce() {
    let c = rewrite(
        "@interface F : NPObject\n@end\n\
         @implementation F\nstatic auto s = 2.5;\n@end\n\
         int main(void) { return (int)s; }",
    );
    assert!(c.contains("static double s = 2.5;"), "{c}");
    assert!(
        !c.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
            .any(|word| word == "auto"),
        "{c}"
    );
}

#[test]
fn autotype_stays_an_ordinary_identifier() {
    // Not a reserved word: names, parameters, fields and typedefs still use
    // the spelling freely.
    assert_accepted("int main(void) { int autotype = 5; return autotype - 5; }");
    assert_accepted("int f(int autotype) { return autotype; }");
    assert_accepted("struct S { int autotype; }; int main(void) { return 0; }");
    // A typedef shadows the marker: `auto x` is a plain declaration of the
    // alias type, so the spelling survives as an ordinary C type name.
    let c = rewrite("typedef int autotype; int main(void) { autotype x = 5; return x - 5; }");
    assert!(c.contains("typedef int autotype;"), "{c}");
    assert!(c.contains("autotype x = 5;"), "{c}");
}

#[test]
fn c_auto_storage_class_is_unchanged() {
    let c = rewrite("int main(void) { auto int x = 5; return x - 5; }");
    assert!(c.contains("int x = 5;"), "{c}");
    assert!(
        !c.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
            .any(|word| word == "auto"),
        "{c}"
    );
}

#[test]
fn deduction_is_local_and_scopes_nest() {
    assert_accepted(
        "int main(void) {\n\
         int x = 1;\n\
         {\n\
             auto x = 2.5;\n\
             if (x > 1) { auto y = x + 1; if (y < 1) { return 1; } }\n\
         }\n\
         return x - 1;\n\
         }",
    );
    // `for` initialization declarations are block-scope declarations.
    let c = rewrite("int main(void) { for (auto i = 0; i < 3; i++) { } return 0; }");
    assert!(c.contains("int i = 0;"), "{c}");
}

#[test]
fn no_checker_still_resolves_and_rejects() {
    let c = rewrite_with(
        "int main(void) { auto b = ^int(int v) { return v; }; return b(1) - 1; }",
        &["-fno-checker"],
    );
    assert!(c.contains("int (^b)(int) = "), "{c}");
    assert!(
        !c.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
            .any(|word| word == "auto"),
        "{c}"
    );

    // An undeducible type is never emitted as a placeholder: the CLI refuses
    // the file even with the checker off.
    let n = CASE.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tuzo_deduce_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let tuzo = dir.join(format!("case{n}_nil.tuzo"));
    let c_path = dir.join(format!("case{n}_nil.c"));
    std::fs::write(&tuzo, "int main(void) { auto x = nil; return 0; }").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .env("LC_ALL", "C")
        .args([
            "-fno-checker",
            "-rewrite-tuzo",
            tuzo.to_str().unwrap(),
            "-o",
        ])
        .arg(&c_path)
        .output()
        .expect("tuzoc runs");
    assert!(!out.status.success(), "must refuse to emit a placeholder");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("cannot deduce a type from this initializer"),
        "{stderr}"
    );
    std::fs::remove_file(&tuzo).ok();
    std::fs::remove_file(&c_path).ok();
}

#[test]
fn c23_bitint_and_nullptr_deduce_their_own_types() {
    let c = rewrite_with(
        "int main(void) { _BitInt(8) v = 5; auto x = v; \
         auto n = nullptr; return (int)x + (n == nullptr); }",
        &["-std=c23"],
    );
    assert!(c.contains("_BitInt(8) x = v;"), "{c}");
    // `nullptr_t` has no C17 name; codegen lowers it like an explicit one.
    assert!(c.contains("void * n = ((void *)0);"), "{c}");

    // The deduced type is `nullptr_t`, not a pointer or integer: scalar
    // initialization is rejected with the C23 wording.
    let messages = analyze_errors(
        "int main(void) { auto n = nullptr; int x = n; return x; }",
        true,
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("incompatible type 'nullptr_t'")),
        "{messages:?}"
    );
}
