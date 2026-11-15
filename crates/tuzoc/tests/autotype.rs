//! `autotype` local type deduction (`docs/plans/autotype_design.md`): the
//! marker is recognized only in a declaration's type position, the deduced
//! static type is the initializer's checker type (never a fallback guess), and
//! every lowering pass downstream sees the resolved type — no `autotype`
//! placeholder survives into generated C.
//!
//! Generated-C checks go through the CLI: codegen initializes process-global
//! metadata (`METHOD_METADATA`), so one process can emit only once.
//!
//! Object/ARC/generic behavior is covered by `tests/autotype_test.tuzo` (the
//! integration runner) because it needs the Foundation library.

use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use tuzoc::pipeline::Pipeline;

static CASE: AtomicUsize = AtomicUsize::new(0);

fn analyze_errors(src: &str, c23: bool) -> Vec<String> {
    let mut pipeline = Pipeline::new();
    pipeline.c23 = c23;
    pipeline
        .analyze(src, "autotype.tuzo")
        .into_iter()
        .filter(|d| d.severity == tuzo_cst::Severity::Error)
        .map(|d| d.message)
        .collect()
}

fn errors(src: &str) -> Vec<String> {
    analyze_errors(src, false)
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
    autotype s = a;
    double y = 2.5;
    autotype dy = y;
    autotype cp = &ci;
    int x = 3;
    int *p = &x;
    autotype pp = &p;
    autotype pa = &arr;
    autotype ap = arr;
    autotype ch = 'z';
    autotype ul = 5UL;
    autotype b = ^int(int v) { return v + 1; };
    autotype c = ^(int v) { int t = v; return t * 2; };
    autotype d = ^void(void) { };
    void (*fp)(int) = 0;
    autotype g = fp;
    autotype f1 = add_one;
    autotype f2 = &add_one;
    autotype f3 = printf_like;
    autotype f4 = sum3;
    d();
    return b(1) + c(2) + s.x + (int)dy + (*cp) + **pp + (*pa)[1] + ap[2]
         + (int)ch + (int)ul + (g == 0) + f1(1) + f2(2) + f3(\"x\");
}
";
    let c = rewrite(src);
    assert!(
        !c.contains("autotype"),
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
        "@interface Counter : NPObject { int _value; }\n- (autotype)value;\n@end\n\
         @implementation Counter\n- (autotype)value { return _value; }\n@end\n\
         int main(void) { return [[Counter alloc] value]; }",
    );
    assert!(c.contains("int (*value)(NPObject *, SEL);"), "{c}");
    assert!(!c.contains("autotype"), "{c}");
}

#[test]
fn unsupported_method_return_inference_is_rejected() {
    for src in [
        "@interface F : NPObject\n- (int)value;\n@end\n@implementation F\n- (autotype)value { return [self value]; }\n@end",
        "@interface F : NPObject\n- (int)value;\n@end\n@implementation F\n- (autotype)value { if (1) return 1; return 1.0; }\n@end",
        "@interface F : NPObject\n- (int)value;\n@end\n@implementation F\n- (autotype)value { if (1) return 1; return; }\n@end",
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
             autotype c = [[Counter alloc] initWithValue:9];\n\
             autotype gb = [[Box<NPString *> alloc] initWithItem:@\"x\"];\n\
             autotype s = @\"hi\";\n\
             autotype ps = &s;\n\
             return [c value] + (int)[s length] + ([gb item] != 0) + (ps != 0);\n\
         }",
    );
    // `instancetype` resolves against the known receiver class, so the
    // deduced variable keeps typed dispatch; a string literal deduces the
    // model's erased object type (`id`), never a guessed concrete class.
    assert!(c.contains("Counter * c = "), "{c}");
    assert!(c.contains("Box_NPString_ptr * gb = "), "{c}");
    assert!(c.contains("NPObject * s = "), "{c}");
    // `&` on an erased object variable adds a real pointer level.
    assert!(c.contains("NPObject * * ps = "), "{c}");
    assert!(!c.contains("autotype"), "{c}");
}

#[test]
fn deduction_is_target_independent() {
    let src = "\
struct S { int x; };
int add_one(int v) { return v + 1; }
int main(void) {
    autotype i = 42;
    int arr[2] = {1, 2};
    autotype a = arr;
    autotype f = add_one;
    autotype b = ^int(int v) { return v; };
    struct S v;
    autotype w = v;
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
            "int main(void) { autotype x = nil; return 0; }",
            "cannot deduce a type from this initializer",
        ),
        (
            "int main(void) { autotype x = {}; return 0; }",
            "cannot deduce a type from this initializer",
        ),
        (
            "int main(void) { autotype x = (void)0; return 0; }",
            "cannot deduce a type from a 'void' expression",
        ),
        (
            "int main(void) { autotype x; return 0; }",
            "'autotype' requires an initializer to deduce a type",
        ),
        (
            "void cb(int x) { } int main(void) { void (*fp)(int) = cb; autotype g = &fp; return 0; }",
            "cannot deduce a type from this initializer",
        ),
        (
            "int main(void) { int (^b)(int) = ^int(int v) { return v; }; autotype c = &b; return 0; }",
            "cannot deduce a type from this initializer",
        ),
        (
            "#include <stdio.h>\nint main(void) { autotype p = printf; return 0; }",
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
            "autotype g = 1; int main(void) { return g; }",
            "can only be used on a local variable declaration or a static field",
        ),
        (
            "int main(void) { static autotype x = 1; return x; }",
            "cannot be combined with 'static'",
        ),
        (
            "int main(void) { const autotype x = 1; return x; }",
            "cannot be combined with 'const'",
        ),
        (
            "int main(void) { autotype *p = 0; return 0; }",
            "cannot be combined with pointer, array, block or qualifier declarators",
        ),
        (
            "int main(void) { autotype x = 1, y = 2; return x + y; }",
            "cannot be used with multiple declarators",
        ),
        (
            "void f(autotype x); int main(void) { return 0; }",
            "cannot be used in a parameter type",
        ),
        (
            "autotype f(void); int main(void) { return 0; }",
            "cannot be used as a return type",
        ),
        (
            "@interface F\n@property autotype x;\n@end\nint main(void) { return 0; }",
            "cannot be used in a property type",
        ),
        (
            "struct S { autotype x; }; int main(void) { return 0; }",
            "cannot be used in a struct or union field type",
        ),
        (
            "typedef autotype T; int main(void) { return 0; }",
            "cannot be used in a typedef",
        ),
    ] {
        assert_rejected(src, needle);
    }
    // The fixed-underlying-type spelling itself is C23-gated.
    let messages = analyze_errors(
        "enum E : autotype { A }; int main(void) { return 0; }",
        true,
    );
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
             autotype _value = 41;\n\
             autotype _tag = 'z';\n\
         }\n\
         - (int)value;\n\
         @end\n\
         @implementation Counter\n\
         static autotype _bump = 1;\n\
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
    assert!(!c.contains("autotype"), "{c}");
}

#[test]
fn fields_require_an_initializer_and_reject_undeducible_values() {
    assert_rejected(
        "@interface F : NPObject { autotype _x; }\n@end\nint main(void) { return 0; }",
        "'autotype' requires an initializer to deduce a type",
    );
    assert_rejected(
        "@interface F : NPObject { autotype _x = nil; }\n@end\nint main(void) { return 0; }",
        "cannot deduce a type from this initializer",
    );
    // The class header anchor is the ivar itself, not the opening brace.
    let mut pipeline = Pipeline::new();
    let diags = pipeline.analyze(
        "@interface F : NPObject {\n    autotype _x;\n}\n@end\nint main(void) { return 0; }",
        "field_diag.tuzo",
    );
    let diag = diags
        .iter()
        .find(|d| d.message.contains("requires an initializer"))
        .expect("ivar diagnostic");
    assert_eq!(diag.line, 2, "diagnostic must sit on the ivar line: {diag:?}");
}

#[test]
fn deduced_field_type_is_visible_to_method_return_inference() {
    // The ivar type table is collected before deduction; the deduced type
    // must be written back or a method returning the field probes the stale
    // marker and reports "no resolved type".
    let c = rewrite(
        "@interface Counter : NPObject {\n\
             autotype _value = 0;\n\
         }\n\
         - (autotype)value;\n\
         @end\n\
         @implementation Counter\n\
         - (autotype)value { return _value; }\n\
         @end\n\
         int main(void) { return [[Counter alloc] value]; }",
    );
    assert!(c.contains("int _value;"), "{c}");
    assert!(c.contains("int (*value)(NPObject *, SEL);"), "{c}");
    assert!(c.contains("Counter__tuzo_init_instance"), "{c}");
    assert!(!c.contains("autotype"), "{c}");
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
             autotype _value;\n\
         }\n\
         - (autotype)value;\n\
         @end\n\
         @implementation Counter\n\
         - (autotype)value { return _value; }\n\
         @end\n\
         int main(void) { return 0; }",
        "cascade.tuzo",
    );
    let errors: Vec<_> = diags
        .iter()
        .filter(|d| d.severity == tuzo_cst::Severity::Error)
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
fn static_fields_deduce_but_file_scope_globals_do_not() {
    let c = rewrite(
        "@interface F : NPObject\n@end\n\
         @implementation F\nstatic autotype s = 2.5;\n@end\n\
         int main(void) { return (int)s; }",
    );
    assert!(c.contains("static double s = 2.5;"), "{c}");
    assert!(!c.contains("autotype"), "{c}");
}

#[test]
fn autotype_stays_an_ordinary_identifier() {
    // Not a reserved word: names, parameters, fields and typedefs still use
    // the spelling freely.
    assert_accepted("int main(void) { int autotype = 5; return autotype - 5; }");
    assert_accepted("int f(int autotype) { return autotype; }");
    assert_accepted("struct S { int autotype; }; int main(void) { return 0; }");
    // A typedef shadows the marker: `autotype x` is a plain declaration of the
    // alias type, so the spelling survives as an ordinary C type name.
    let c = rewrite("typedef int autotype; int main(void) { autotype x = 5; return x - 5; }");
    assert!(c.contains("typedef int autotype;"), "{c}");
    assert!(c.contains("autotype x = 5;"), "{c}");
}

#[test]
fn c_auto_storage_class_is_unchanged() {
    let c = rewrite("int main(void) { auto int x = 5; return x - 5; }");
    assert!(c.contains("int x = 5;"), "{c}");
    assert!(!c.contains("autotype"), "{c}");
}

#[test]
fn deduction_is_local_and_scopes_nest() {
    assert_accepted(
        "int main(void) {\n\
         int x = 1;\n\
         {\n\
             autotype x = 2.5;\n\
             if (x > 1) { autotype y = x + 1; if (y < 1) { return 1; } }\n\
         }\n\
         return x - 1;\n\
         }",
    );
    // `for` initialization declarations are block-scope declarations.
    let c = rewrite("int main(void) { for (autotype i = 0; i < 3; i++) { } return 0; }");
    assert!(c.contains("int i = 0;"), "{c}");
}

#[test]
fn no_checker_still_resolves_and_rejects() {
    let c = rewrite_with(
        "int main(void) { autotype b = ^int(int v) { return v; }; return b(1) - 1; }",
        &["-fno-checker"],
    );
    assert!(c.contains("int (^b)(int) = "), "{c}");
    assert!(!c.contains("autotype"), "{c}");

    // An undeducible type is never emitted as a placeholder: the CLI refuses
    // the file even with the checker off.
    let n = CASE.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tuzo_deduce_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let tuzo = dir.join(format!("case{n}_nil.tuzo"));
    let c_path = dir.join(format!("case{n}_nil.c"));
    std::fs::write(&tuzo, "int main(void) { autotype x = nil; return 0; }").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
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
        "int main(void) { _BitInt(8) v = 5; autotype x = v; \
         autotype n = nullptr; return (int)x + (n == nullptr); }",
        &["-std=c23"],
    );
    assert!(c.contains("_BitInt(8) x = v;"), "{c}");
    // `nullptr_t` has no C17 name; codegen lowers it like an explicit one.
    assert!(c.contains("void * n = ((void *)0);"), "{c}");

    // The deduced type is `nullptr_t`, not a pointer or integer: scalar
    // initialization is rejected with the C23 wording.
    let messages = analyze_errors(
        "int main(void) { autotype n = nullptr; int x = n; return x; }",
        true,
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("incompatible type 'nullptr_t'")),
        "{messages:?}"
    );
}
