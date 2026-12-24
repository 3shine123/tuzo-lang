//! C23 fixed underlying type for enumerations (ISO/IEC 9899:2024 6.7.3.3)
//! through the whole pipeline: the spelling survives to the generated C (the
//! backend then compiles it as C23), the underlying type decides the
//! enumerators' type and the enumeration's ABI, and the constraints from
//! 6.7.3.3p3/p5/p6/p7/p8 are enforced.
//!
//! Evidence and the clang probe table are in `docs/plans/c23_enum_evidence.md`.

use std::process::Command;

use tuzoc::pipeline::Pipeline;

fn c23_pipeline() -> Pipeline {
    let mut pipeline = Pipeline::new();
    pipeline.c23 = true;
    pipeline
}

fn c23_errors(src: &str) -> Vec<String> {
    c23_pipeline()
        .analyze(src, "c23_enum.tuzo")
        .into_iter()
        .filter(|d| d.severity == cst::Severity::Error)
        .map(|d| d.message)
        .collect()
}

#[test]
fn fixed_enum_spelling_survives_to_the_generated_c() {
    let src = "\
typedef unsigned char uc;
enum E : uc { A = 255 };
enum F : short;
enum F : short { B = 1 };
int main(void) { enum E e = A; return (int)e + B - 256; }
";
    let dir = std::env::temp_dir().join(format!("tuzo_fixed_enum_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("fixed_enum.tuzo");
    let output = dir.join("fixed_enum.c");
    std::fs::write(&source, src).unwrap();
    let rewrite = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-std=c23", "-rewrite-tuzo", source.to_str().unwrap(), "-o", output.to_str().unwrap()])
        .output().expect("rewrite runs");
    assert!(rewrite.status.success(), "rewrite failed:\n{}", String::from_utf8_lossy(&rewrite.stderr));
    let c = std::fs::read_to_string(output).unwrap();

    // Enums are hoisted ahead of typedefs (an ivar may name the enum type), so
    // the underlying typedef is expanded to its own integer spelling.
    assert!(
        c.contains("enum E : unsigned char {"),
        "underlying typedef not expanded for the hoisted enum:\n{c}"
    );
    assert!(
        c.contains("typedef unsigned char uc;"),
        "the typedef still needs to be emitted:\n{c}"
    );
    assert!(
        c.contains("enum F : short;"),
        "forward declaration lost:\n{c}"
    );
    assert!(
        c.contains("enum F : short {"),
        "definition spelling lost:\n{c}"
    );
    assert!(c.contains("    A = 255"), "enumerator value lost:\n{c}");
}

#[test]
fn empty_enum_definitions_are_rejected_at_the_closing_brace() {
    for (src, column) in [
        ("enum E {};", 9),
        ("static enum E {} x;", 16),
        ("struct S { enum E {} x; };", 20),
        ("int f(enum E {} arg) { return 0; }", 15),
        ("typedef enum {} E;", 15),
        ("enum E : unsigned {};", 20),
        ("int main(void) { enum E {}; return 0; }", 26),
    ] {
        let diagnostics = c23_pipeline().analyze(src, "empty_enum.tuzo");
        let diagnostic = diagnostics
            .iter()
            .find(|d| d.message == "use of empty enum")
            .unwrap_or_else(|| panic!("{src}: {diagnostics:?}"));
        assert_eq!(diagnostic.line, 1, "{src}");
        assert_eq!(diagnostic.col, column, "{src}");
    }
}

#[test]
fn constraint_violations_use_the_clang_diagnostics() {
    for (src, expected) in [
        (
            "enum F : float { FA };\nint main(void) { return 0; }",
            "non-integral type 'float' is an invalid underlying type",
        ),
        (
            "enum B : _BitInt(8) { X = 1 };\nint main(void) { return 0; }",
            "'_BitInt(8)' is an invalid underlying type",
        ),
        (
            "enum A : _Atomic(short) { X = 1 };\nint main(void) { return 0; }",
            "'_Atomic' qualifier ignored; operations involving the enumeration type will be non-atomic",
        ),
        (
            "enum R : unsigned char { RA = 256 };\nint main(void) { return 0; }",
            "enumerator value 256 is not representable in the underlying type 'unsigned char'",
        ),
        (
            "enum B : _Bool { X = 2 };\nint main(void) { return 0; }",
            "enumerator value 2 is not representable in the underlying type 'bool'",
        ),
        (
            "enum E : int { A = 1 };\nenum E : short { B = 2 };\nint main(void) { return 0; }",
            "enumeration redeclared with different underlying type 'short' (was 'int')",
        ),
        (
            "enum E;\nenum E : short;\nint main(void) { return 0; }",
            "enumeration previously declared with nonfixed underlying type",
        ),
        (
            "enum E : short;\nenum E;\nint main(void) { return 0; }",
            "enumeration previously declared with fixed underlying type",
        ),
    ] {
        let errors = c23_errors(src);
        assert!(
            errors.iter().any(|m| m == expected),
            "missing `{expected}` in {errors:?} (source: {src})"
        );
    }
}

#[test]
fn typedef_noninteger_underlying_type_is_rejected_by_analysis() {
    let errors = c23_errors("typedef float fl; enum E : fl { A = 1 };");
    assert!(
        errors.iter().any(|message| message.contains("non-integral type")),
        "{errors:?}"
    );
}

#[test]
fn representable_values_and_qualifiers_are_accepted() {
    // Clang's representability rule is the N-bit two's-complement range:
    // -128..255 for unsigned char, 0..65535 for unsigned short.
    let errors = c23_errors(
        "enum A : unsigned char { X = -1, Y = 255 };\n\
         enum B : unsigned short { Z = 65535 };\n\
         enum C : const unsigned char { W = 1 };\n\
         enum D : volatile short;\n\
         int main(void) { return (int)X + Y + Z + W; }",
    );
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn c17_dialect_rejects_the_fixed_underlying_type() {
    let mut pipeline = Pipeline::new();
    pipeline.c23 = false;
    let errors = pipeline
        .analyze(
            "enum E : unsigned char { A = 1 };\nint main(void) { return A - 1; }",
            "c17.tuzo",
        )
        .into_iter()
        .filter(|d| d.severity == cst::Severity::Error)
        .map(|d| d.message)
        .collect::<Vec<_>>();
    assert!(
        errors
            .iter()
            .any(|m| m.contains("fixed underlying type are a C23 extension")),
        "C17 must report the dialect requirement: {errors:?}"
    );
}

/// The same program compiled by clang with `-std=c23` must print the same
/// values as `tuzoc -std=c23 run` on the `.tuzo` source.
#[test]
fn c23_enum_run_matches_clang() {
    let dir = std::env::temp_dir().join(format!("tuzo_enum_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = "\
#include <stdio.h>

enum E : unsigned char { A = 1, B = 255 };
struct S { char c; enum E e; };
enum W : unsigned long long { WA = 1ULL };
typedef enum E E2;

int main(void) {
    enum E e = B;
    E2 e2 = A;
    int g1 = _Generic(A, unsigned char: 10, int: 20, default: 30);
    int g2 = _Generic(WA, unsigned long long: 10, default: 30);
    printf(\"%d %d %d %d %d %d %d %d\\n\",
           g1,
           g2,
           (int)sizeof(enum E),
           (int)sizeof(struct S),
           (int)_Alignof(enum W),
           (int)sizeof(enum W),
           (int)e,
           (int)e2);
    return 0;
}
";
    let tuzo = dir.join("enum.tuzo");
    std::fs::write(&tuzo, source).unwrap();

    let tuzoc_out = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .env("LC_ALL", "C")
        .args(["-std=c23", "run", tuzo.to_str().unwrap()])
        .output()
        .expect("tuzoc runs");
    assert!(
        tuzoc_out.status.success(),
        "tuzoc failed:\n{}",
        String::from_utf8_lossy(&tuzoc_out.stderr)
    );

    let c = dir.join("enum.c");
    std::fs::write(&c, source).unwrap();
    let clang = Command::new("clang")
        .args(["-std=c23", c.to_str().unwrap(), "-o"])
        .arg(dir.join("clang_out"))
        .output();
    let Ok(clang) = clang else {
        eprintln!("clang unavailable; skipping the differential half");
        std::fs::remove_dir_all(&dir).ok();
        return;
    };
    assert!(
        clang.status.success(),
        "clang rejected the fixture:\n{}",
        String::from_utf8_lossy(&clang.stderr)
    );
    let clang_out = Command::new(dir.join("clang_out")).output().unwrap();

    assert_eq!(
        String::from_utf8_lossy(&tuzoc_out.stdout),
        String::from_utf8_lossy(&clang_out.stdout),
        "tuzoc and clang disagree"
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn enum_definition_keeps_trailing_declarators_in_the_same_scope() {
    let src = "\
int main(void) {
    enum { Value = 40 } local = Value, *p = &local;
    enum Mode : unsigned char { Next = 2 } step = Next;
    {
        enum { Value = 9 } shadow = Value;
        if (shadow != 9) return 10;
    }
    enum Plain { PlainValue = 3 } ordinary = PlainValue, *ordinary_ptr = &ordinary;
    return *p + step != 42 || sizeof(step) != 1 || Value != 40
        || *ordinary_ptr != 3;
}
";
    let mut c17 = Pipeline::new();
    c17.c23 = false;
    let c17_source = "int main(void) { enum Plain { PlainValue = 3 } ordinary = PlainValue, *p = &ordinary; return *p != 3; }";
    let c17_generated = c17.transpile(c17_source, "enum_c17_declarators.tuzo").expect("ordinary C17 enum declarators");
    assert!(c17_generated.contains("enum Plain ordinary"), "C17 tag identity was lost:\n{c17_generated}");

    let dir = std::env::temp_dir().join(format!("tuzo_enum_decl_group_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("enum_group.tuzo");
    std::fs::write(&source, src).unwrap();
    for optimization in ["-O0", "-O2"] {
        let output = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
            .args(["-std=c23", optimization, "run", source.to_str().unwrap()])
            .output()
            .expect("tuzoc runs");
        assert!(output.status.success(), "tuzoc {optimization} failed:\n{}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(output.status.code(), Some(0));
    }
    let rewritten = dir.join("enum_group.c");
    let rewrite = Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .args(["-std=c23", "-rewrite-tuzo", source.to_str().unwrap(), "-o", rewritten.to_str().unwrap()])
        .output().expect("rewrite runs");
    assert!(rewrite.status.success(), "rewrite failed:\n{}", String::from_utf8_lossy(&rewrite.stderr));
    let generated = std::fs::read_to_string(&rewritten).unwrap();
    assert!(generated.contains("__tuzo_anon_enum_"), "anonymous enum needs a stable synthetic tag:\n{generated}");
    assert!(generated.contains("* p = &local"), "pointer declarator was lost:\n{generated}");
    for optimization in ["-O0", "-O2"] {
        let exe = dir.join(format!("clang_{optimization}"));
        let compile = Command::new("clang")
            .args(["-I", concat!(env!("CARGO_MANIFEST_DIR"), "/../../include")])
            .args(["-std=c23", optimization, rewritten.to_str().unwrap(), "-o", exe.to_str().unwrap()])
            .output().expect("clang compiles rewritten source");
        assert!(compile.status.success(), "clang {optimization} rejected generated C:\n{}", String::from_utf8_lossy(&compile.stderr));
        assert_eq!(Command::new(exe).status().unwrap().code(), Some(0));
    }
    std::fs::remove_dir_all(&dir).ok();
}
