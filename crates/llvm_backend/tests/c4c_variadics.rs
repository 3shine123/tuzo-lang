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
fn c4c_indirect_variadic_call_supports_aarch64_apple_and_linux() {
    let module = parse_text(
        r#"tuir 0.9
module "indirect-varargs"
types {
  type %t0 = c_int
  type %t1 = func(%t0, ...) -> %t0
}
declare @f0 "relay" (%t1, %t0) -> %t0
function @f0 "relay" (%v0: %t1, %v1: %t0) -> %t0 {
  block ^b0 {
    %v2 = call.indirect %v0(%v1)
    return %v2
  }
}
"#,
    )
    .unwrap()
    .module;

    for target in [TARGET, "aarch64-unknown-linux-gnu", "aarch64-linux-gnu"] {
        let llvm = emit_llvm_ir(&module, Some(target)).unwrap();
        assert!(llvm.contains("call i32 (i32, ...)"), "{target}: {llvm}");
    }
    for target in [None, Some("x86_64-apple-darwin"), Some("aarch64-linux-gnu_ilp32")] {
        let error = emit_llvm_ir(&module, target).unwrap_err();
        assert!(error.contains("variadic indirect calls require"), "{error}");
    }
}

#[test]
fn c4c_round_trip_and_rejections() {
    let module = parse_text(IR).unwrap().module;
    assert!(c_backend::emit_c(&module)
        .unwrap_err()
        .contains("va_list (TUIR C4c)"));
    let printed = print_text(&module, Some(TARGET)).unwrap();
    assert!(printed.starts_with("tuir 0.9\n"));
    let parsed = parse_text(&printed).unwrap();
    assert_eq!(print_text(&parsed.module, Some(TARGET)).unwrap(), printed);
    let linux = emit_llvm_ir(&module, Some("aarch64-unknown-linux-gnu")).unwrap();
    assert!(
        linux.contains("%tuzo.va_list = type { ptr, ptr, ptr, i32, i32 }"),
        "{linux}"
    );
    assert!(!linux.contains("va_arg ptr"), "{linux}");
    for target in [None, Some("x86_64-apple-darwin")] {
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

#[cfg(all(target_arch = "aarch64", any(target_os = "macos", target_os = "linux")))]
#[test]
fn c4c_scalar_va_list_matches_handwritten_clang() {
    use std::{fs, process::Command};

    let source = if cfg!(target_os = "linux") {
        IR.replace(
            "function @f0",
            "declare @f1 \"clang_take_one\" (%t1) -> %t0 external \"c\" \"clang_take_one\" \"c\"\nfunction @f0",
        )
        .replace(
            "    return %v12",
            r#"    va.start %v2
    %v13 = load %v2
    %v14 = call @f1(%v13)
    %v15 = va.arg %v2, %t0
    va.end %v2
    %v16 = xor %v14, %v3 : %t0
    %v17 = xor %v15, %v3 : %t0
    %v18 = or %v16, %v17 : %t0
    %v19 = xor %v12, %v18 : %t0
    return %v19"#,
        )
    } else {
        IR.to_owned()
    };
    let module = parse_text(&source).unwrap().module;
    let target = if cfg!(target_os = "linux") {
        "aarch64-unknown-linux-gnu"
    } else {
        TARGET
    };
    let ir = emit_llvm_ir(&module, Some(target)).unwrap();
    if cfg!(target_os = "linux") {
        assert!(ir.contains("getelementptr %tuzo.va_list"), "{ir}");
    }
    for instruction in [
        "@llvm.va_start",
        "@llvm.va_copy",
        "@llvm.va_end",
        if cfg!(target_os = "linux") {
            "phi ptr"
        } else {
            "va_arg ptr"
        },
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
            .args(["-target", target, "-Wno-override-module", opt])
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

#[cfg(all(target_arch = "aarch64", target_os = "linux"))]
#[test]
fn c4c_linux_calls_clang_variadic() {
    use std::{fmt::Write, fs, process::Command};

    let mut source = String::from(
        r#"tuir 0.9
module "c4c-linux-caller"
types {
  type %t0 = c_int
  type %t1 = c_double
}
declare @f0 "clang_probe" (%t0, ...) -> %t0 external "c" "clang_probe" "c"
function @f1 "main" () -> %t0 {
  block ^b0 {
    %v0 = int.const %t0, 9
"#,
    );
    let mut args = vec!["%v0".to_owned()];
    for i in 1..=9 {
        let gp = 2 * i - 1;
        let fp = 2 * i;
        writeln!(source, "    %v{gp} = int.const %t0, {i}").unwrap();
        writeln!(source, "    %v{fp} = int.to_fp %v{gp} to %t1").unwrap();
        args.extend([format!("%v{gp}"), format!("%v{fp}")]);
    }
    writeln!(source, "    %v19 = call @f0({})", args.join(", ")).unwrap();
    source.push_str("    return %v19\n  }\n}\n");
    let module = parse_text(&source).unwrap().module;
    let target = "aarch64-unknown-linux-gnu";
    let ir = emit_llvm_ir(&module, Some(target)).unwrap();

    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let dir = std::env::temp_dir().join(format!("tuir-c4c-linux-caller-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let llvm = dir.join("caller.ll");
    let c = dir.join("callee.c");
    fs::write(&llvm, ir).unwrap();
    fs::write(
        &c,
        r#"#include <stdarg.h>

int clang_probe(int count, ...) {
    va_list ap;
    va_start(ap, count);
    int bad = count != 9;
    for (int i = 1; i <= 9; ++i) {
        int gp = va_arg(ap, int);
        double fp = va_arg(ap, double);
        bad |= gp != i || fp != (double)i;
    }
    va_end(ap);
    return bad;
}
"#,
    )
    .unwrap();
    for opt in ["-O0", "-O2"] {
        let exe = dir.join(format!("probe{opt}"));
        let compile = Command::new(&clang)
            .args(["-target", target, "-std=c99", opt])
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

const AGGREGATE_IR: &str = r#"tuir 0.9
module "c4c-aggregates"
types {
  type %t0 = i32
  type %t1 = i64
  type %t2 = c_float
  type %t3 = c_double
  type %t4 = va_list
  type %t5 = ptr<%t4>
  type %t6 = ptr<%t0>
  type %t7 = ptr<%t1>
  type %t8 = ptr<%t2>
  type %t9 = ptr<%t3>
  type %t10 = struct "S1" { "a": %t0, "b": %t0 }
  type %t11 = struct "S2" { "a": %t1, "b": %t1 }
  type %t12 = struct "S3" { "a": %t1, "b": %t1, "c": %t1 }
  type %t13 = struct "F1" { "x": %t2, "y": %t2 }
  type %t14 = struct "F1D" { "x": %t3, "y": %t3 }
  type %t15 = packed struct "P" { "a": %t0 }
  type %t16 = ptr<%t10>
  type %t17 = ptr<%t11>
  type %t18 = ptr<%t12>
  type %t19 = ptr<%t13>
  type %t20 = ptr<%t14>
  type %t21 = ptr<%t15>
  type %t22 = struct "A16" align 16 { "lo": %t1, "hi": %t1 }
  type %t23 = ptr<%t22>
}
declare @f0 "probe" (%t0, ...) -> %t1
function @f0 "probe" (%v0: %t0, ...) -> %t1 {
  block ^b0 {
    %v1 = alloca %t4
    %v2 = alloca %t4
    va.start %v1
    va.copy %v2, %v1
    %v3 = va.arg %v1, %t0
    %v4 = va.arg %v2, %t0
    %v5 = va.arg %v1, %t10
    %v6 = alloca %t10
    store %v6, %v5
    %v7 = va.arg %v2, %t10
    %v8 = alloca %t10
    store %v8, %v7
    %v9 = va.arg %v1, %t3
    %v10 = va.arg %v1, %t11
    %v11 = alloca %t11
    store %v11, %v10
    %v12 = va.arg %v1, %t12
    %v13 = alloca %t12
    store %v13, %v12
    %v14 = va.arg %v1, %t13
    %v15 = alloca %t13
    store %v15, %v14
    %v16 = va.arg %v1, %t14
    %v17 = alloca %t14
    store %v17, %v16
    %v18 = va.arg %v1, %t15
    %v19 = alloca %t15
    store %v19, %v18
    %v20 = va.arg %v1, %t22
    %v21 = alloca %t22
    store %v21, %v20
    va.end %v2
    va.end %v1
    %v22 = int.convert %v3 to %t1
    %v23 = int.convert %v4 to %t1
    %v24 = add %v22, %v23 : %t1
    %v25 = field.address %v6, 0
    %v26 = load %v25
    %v27 = int.convert %v26 to %t1
    %v28 = add %v24, %v27 : %t1
    %v29 = field.address %v6, 1
    %v30 = load %v29
    %v31 = int.convert %v30 to %t1
    %v32 = add %v28, %v31 : %t1
    %v33 = field.address %v8, 0
    %v34 = load %v33
    %v35 = int.convert %v34 to %t1
    %v36 = add %v32, %v35 : %t1
    %v37 = field.address %v8, 1
    %v38 = load %v37
    %v39 = int.convert %v38 to %t1
    %v40 = add %v36, %v39 : %t1
    %v41 = fp.to_int %v9 to %t1
    %v42 = add %v40, %v41 : %t1
    %v43 = field.address %v11, 0
    %v44 = load %v43
    %v45 = add %v42, %v44 : %t1
    %v46 = field.address %v11, 1
    %v47 = load %v46
    %v48 = add %v45, %v47 : %t1
    %v49 = field.address %v13, 0
    %v50 = load %v49
    %v51 = add %v48, %v50 : %t1
    %v52 = field.address %v13, 1
    %v53 = load %v52
    %v54 = add %v51, %v53 : %t1
    %v55 = field.address %v13, 2
    %v56 = load %v55
    %v57 = add %v54, %v56 : %t1
    %v58 = field.address %v15, 0
    %v59 = load %v58
    %v60 = fp.to_int %v59 to %t1
    %v61 = add %v57, %v60 : %t1
    %v62 = field.address %v15, 1
    %v63 = load %v62
    %v64 = fp.to_int %v63 to %t1
    %v65 = add %v61, %v64 : %t1
    %v66 = field.address %v17, 0
    %v67 = load %v66
    %v68 = fp.to_int %v67 to %t1
    %v69 = add %v65, %v68 : %t1
    %v70 = field.address %v17, 1
    %v71 = load %v70
    %v72 = fp.to_int %v71 to %t1
    %v73 = add %v69, %v72 : %t1
    %v74 = field.address %v19, 0
    %v75 = load %v74
    %v76 = int.convert %v75 to %t1
    %v77 = add %v73, %v76 : %t1
    %v78 = field.address %v21, 0
    %v79 = load %v78
    %v80 = add %v77, %v79 : %t1
    %v81 = field.address %v21, 1
    %v82 = load %v81
    %v83 = add %v80, %v82 : %t1
    return %v83
  }
}
"#;

const FAM_IR: &str = r#"tuir 0.9
module "c4c-fam"
types {
  type %t0 = i32
  type %t1 = va_list
  type %t2 = ptr<%t1>
  type %t3 = array<0, %t0>
  type %t4 = struct "F" { "n": %t0, "a": %t3 }
}
declare @f0 "probe" (%t0, ...) -> %t0
function @f0 "probe" (%v0: %t0, ...) -> %t0 {
  block ^b0 {
    %v1 = alloca %t1
    va.start %v1
    %v2 = va.arg %v1, %t4
    va.end %v1
    return %v0
  }
}
"#;

#[test]
fn c4c_aggregate_va_arg_rejections_and_round_trip() {
    let module = parse_text(AGGREGATE_IR).unwrap().module;
    assert!(c_backend::emit_c(&module)
        .unwrap_err()
        .contains("va_list (TUIR C4c)"));
    let printed = print_text(&module, Some(TARGET)).unwrap();
    let reparsed = parse_text(&printed).unwrap().module;
    assert_eq!(print_text(&reparsed, Some(TARGET)).unwrap(), printed);

    let ir = emit_llvm_ir(&module, Some(TARGET)).unwrap();
    assert!(ir.contains("declare void @llvm.memcpy.p0.p0.i64(ptr, ptr, i64, i1)"));
    assert!(ir.contains("declare ptr @llvm.ptrmask.p0.i64(ptr, i64)"));
    assert!(ir.contains("call ptr @llvm.ptrmask.p0.i64"));
    for aggregate in ["%t10", "%t11", "%t12", "%t13", "%t14", "%t15", "%t22"] {
        for list in ["%v1", "%v2"] {
            assert!(
                !ir.contains(&format!("va_arg ptr {list}, {aggregate}")),
                "aggregate {aggregate} must not use the va_arg instruction"
            );
        }
    }

    for target in [None, Some("x86_64-apple-darwin")] {
        assert!(emit_llvm_ir(&module, target).unwrap_err().contains("C4c"));
    }
    for target in ["aarch64-unknown-linux-gnu", "aarch64-linux-gnu"] {
        let error = emit_llvm_ir(&module, Some(target)).unwrap_err();
        assert!(
            error.contains("aggregate variadic arguments require arm64-apple-darwin"),
            "{target}: {error}"
        );
    }

    let family = parse_text(FAM_IR).unwrap().module;
    assert!(emit_llvm_ir(&family, Some(TARGET))
        .unwrap_err()
        .contains("flexible array member"));
}

#[cfg(all(target_arch = "aarch64", target_os = "macos"))]
#[test]
fn c4c_aggregate_va_arg_matches_handwritten_clang() {
    use std::{fs, process::Command};

    let module = parse_text(AGGREGATE_IR).unwrap().module;
    let ir = emit_llvm_ir(&module, Some(TARGET)).unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let dir = std::env::temp_dir().join(format!("tuir-c4c-agg-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let llvm = dir.join("probe.ll");
    let c = dir.join("harness.c");
    fs::write(&llvm, ir).unwrap();
    fs::write(&c, HARNESS_AGGREGATES).unwrap();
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
const HARNESS_AGGREGATES: &str = r#"
#include <stdarg.h>
#include <stdio.h>
struct S1 { int a; int b; };
struct S2 { long a; long b; };
struct S3 { long a; long b; long c; };
struct F1 { float x; float y; };
struct F1D { double x; double y; };
struct P { int a; } __attribute__((packed));
struct A16 { long lo; long hi; } __attribute__((aligned(16)));
extern long probe(int tag, ...);
static long reference(int tag, ...) {
    va_list ap, cp;
    va_start(ap, tag);
    va_copy(cp, ap);
    int x = va_arg(ap, int);
    int cx = va_arg(cp, int);
    struct S1 s1 = va_arg(ap, struct S1);
    struct S1 cs1 = va_arg(cp, struct S1);
    double d = va_arg(ap, double);
    struct S2 s2 = va_arg(ap, struct S2);
    struct S3 s3 = va_arg(ap, struct S3);
    struct F1 f1 = va_arg(ap, struct F1);
    struct F1D fd = va_arg(ap, struct F1D);
    struct P p = va_arg(ap, struct P);
    struct A16 a16 = va_arg(ap, struct A16);
    va_end(cp);
    va_end(ap);
    return x + cx + s1.a + s1.b + cs1.a + cs1.b + (long)d
        + s2.a + s2.b + s3.a + s3.b + s3.c
        + (long)f1.x + (long)f1.y + (long)fd.x + (long)fd.y + p.a
        + a16.lo + a16.hi;
}
int main(void) {
    struct S1 s1 = {1, 2};
    struct S2 s2 = {5, 6};
    struct S3 s3 = {7, 8, 9};
    struct F1 f1 = {1.25f, 2.75f};
    struct F1D fd = {3.5, 4.5};
    struct P p = {11};
    struct A16 a16 = {12, 13};
    long expected = reference(0, 3, s1, 4.5, s2, s3, f1, fd, p, a16);
    long actual = probe(0, 3, s1, 4.5, s2, s3, f1, fd, p, a16);
    printf("%ld %ld\n", actual, expected);
    if (actual == expected && expected == 97) return 0;
    return 1;
}
"#;

#[cfg(all(target_arch = "aarch64", any(target_os = "macos", target_os = "linux")))]
const HARNESS: &str = r#"
#include <stdarg.h>

extern int probe(int tag, ...);
#if defined(__linux__)
int clang_take_one(va_list ap) {
    return va_arg(ap, int);
}
#endif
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
    return 1;
}
"#;
