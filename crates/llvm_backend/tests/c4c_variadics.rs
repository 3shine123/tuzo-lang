use tuir::{parse_text, print_text};
use tuzo_llvm_backend::emit_llvm_ir;

const TARGET: &str = "arm64-apple-darwin";
const IR: &str = r#"tuir 0.9
module "c4c"
types {
  type %t0 = i32
  type %t1 = va_list
  type %t2 = ptr<%t1>
  type %t3 = c_double
  type %t4 = ptr<%t0>
}
declare @f0 "probe" (%t0, ...) -> %t0
function @f0 "probe" (%v0: %t0, ...) -> %t0 {
  block ^b0 {
    %v1 = alloca %t1
    %v2 = alloca %t1
    va.start %v1
    va.copy %v2, %v1
    %v3 = va.arg %v1, %t0
    %v4 = va.arg %v1, %t3
    %v5 = va.arg %v2, %t0
    va.end %v2
    %v6 = va.arg %v1, %t4
    va.end %v1
    %v7 = fp.to_int %v4 to %t0
    %v8 = load %v6
    %v9 = add %v0, %v3
    %v10 = add %v9, %v5
    %v11 = add %v10, %v7
    %v12 = add %v11, %v8
    return %v12
  }
}
"#;

#[test]
fn c4c_round_trip_and_rejections() {
    let module = parse_text(IR).unwrap().module;
    assert!(tuzo_c_backend::emit_c(&module)
        .unwrap_err()
        .contains("va_list (TUIR C4c)"));
    let printed = print_text(&module, Some(TARGET)).unwrap();
    assert!(printed.starts_with("tuir 0.9\n"));
    let parsed = parse_text(&printed).unwrap();
    assert_eq!(print_text(&parsed.module, Some(TARGET)).unwrap(), printed);
    for target in [
        None,
        Some("x86_64-apple-darwin"),
        Some("aarch64-unknown-linux-gnu"),
    ] {
        assert!(emit_llvm_ir(&module, target).unwrap_err().contains("C4c"));
    }
    for (input, expected) in [
        (IR.replace("tuir 0.9", "tuir 0.8"), "requires tuir 0.9"),
        (
            IR.replace("va.start %v1", "va.start %v2")
                .replace("    %v2 = alloca %t1\n", ""),
            "defined before use",
        ),
        (
            IR.replace("va.start %v1", "va.start %v0"),
            "pointing to va_list",
        ),
        (IR.replace(", ...", ""), "requires a variadic function"),
        (
            IR.replace("va.arg %v1, %t0", "va.arg %v1, %t1"),
            "cannot hold va_list storage by value",
        ),
        (
            IR.replace(
                "  type %t4 = ptr<%t0>",
                "  type %t4 = ptr<%t0>\n  type %t5 = void",
            )
            .replace("va.arg %v1, %t0", "va.arg %v1, %t5"),
            "cannot have void type",
        ),
        (
            IR.replace("va.end %v2", "%v6 = va.end %v2"),
            "cannot define a result",
        ),
    ] {
        let error = parse_text(&input).unwrap_err();
        assert!(error.message.contains(expected), "{error}");
    }

    let mut invalid = module;
    let instructions = &mut invalid.functions[0].blocks[0].instructions;
    instructions.swap(0, 2);
    let tuir::ValueKind::Instruction { index, .. } = &mut invalid.values[1].kind else {
        panic!("expected alloca result");
    };
    *index = 2;
    assert!(invalid
        .verify()
        .unwrap_err()
        .iter()
        .any(|e| e.message.contains("no dominating definition")));
}

#[cfg(all(target_arch = "aarch64", target_os = "macos"))]
#[test]
fn c4c_scalar_va_list_matches_handwritten_clang() {
    use std::{fs, process::Command};

    let module = parse_text(IR).unwrap().module;
    let ir = emit_llvm_ir(&module, Some(TARGET)).unwrap();
    for instruction in [
        "@llvm.va_start",
        "@llvm.va_copy",
        "@llvm.va_end",
        "va_arg ptr",
    ] {
        assert!(ir.contains(instruction), "missing {instruction}");
    }
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let dir = std::env::temp_dir().join(format!("tuir-c4c-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let llvm = dir.join("probe.ll");
    let c = dir.join("harness.c");
    fs::write(&llvm, ir).unwrap();
    fs::write(&c, HARNESS).unwrap();
    for opt in ["-O0", "-O2"] {
        let exe = dir.join(format!("probe{opt}"));
        let compile = Command::new(&clang)
            .args(["-target", TARGET, "-Wno-override-module", opt])
            .arg(&llvm)
            .arg(&c)
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(
            compile.status.success(),
            "{opt}: {}",
            String::from_utf8_lossy(&compile.stderr)
        );
        let run = Command::new(exe).output().unwrap();
        assert!(run.status.success(), "{opt}: {run:?}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(target_arch = "aarch64", target_os = "macos"))]
const HARNESS: &str = r#"
#include <stdarg.h>
#include <stdio.h>
extern int probe(int tag, ...);
static int reference(int tag, ...) {
    va_list ap, copy;
    va_start(ap, tag);
    va_copy(copy, ap);
    int a = va_arg(ap, int);
    double b = va_arg(ap, double);
    int c = va_arg(copy, int);
    va_end(copy);
    int *d = va_arg(ap, int *);
    va_end(ap);
    return tag + a + c + (int)b + *d;
}
int main(void) {
    int value = 21;
    int expected = reference(1, -5, 2.75, &value);
    int actual = probe(1, -5, 2.75, &value);
    if (actual == expected && expected == 14) return 0;
    fprintf(stderr, "actual %d, expected %d\n", actual, expected);
    return 1;
}
"#;
