use tuir::parse_text;
use tuzo_llvm_backend::emit_llvm_ir;

const TARGET: &str = "arm64-apple-darwin";
const IR: &str = r#"tuir 0.11
module "c5c"
types {
  type %t0 = c_int
  type %t1 = ptr<%t0>
  type %t2 = atomic<%t1>
  type %t3 = ptr<%t2>
  type %t4 = c_long
  type %t5 = bool
  type %t6 = ptr<%t5>
  type %t7 = atomic<%t5>
  type %t8 = ptr<%t7>
}
global @g0 internal %t7 "flag" { i32 1 }
declare @f0 "probe" (%t1) -> %t0
function @f0 "probe" (%v0: %t1) -> %t0 {
  block ^b0 {
    %v1 = alloca %t2
    atomic.init %v1, %v0
    %v2 = int.const %t4, 2
    %v3 = atomic.rmw add %v1, %v2
    %v4 = int.const %t4, 1
    %v5 = atomic.rmw sub %v1, %v4
    %v6 = atomic.load %v1
    %v7 = atomic.rmw xchg %v1, %v0
    %v8 = global.address @g0
    %v9 = alloca %t5
    store %v9, false
    %v10 = atomic.cmpxchg weak %v8, %v9, false
    %v11 = atomic.load %v8
    atomic.store %v8, %v11
    %v12 = atomic.rmw xor %v8, false
    %v13 = load %v6
    return %v13
  }
}
"#;

#[test]
fn c5c_lowering_structure_and_target_gate() {
    let module = parse_text(IR).unwrap().module;
    for target in [
        None,
        Some("x86_64-apple-darwin"),
        Some("x86_64-unknown-linux-gnu"),
    ] {
        assert!(emit_llvm_ir(&module, target).unwrap_err().contains("C5c"));
    }
    assert!(c_backend::emit_c(&module).unwrap_err().contains("C5c"));

    let ir = emit_llvm_ir(&module, Some(TARGET)).unwrap();
    for fragment in [
        "@flag = internal global i8 1",
        "store ptr %v0, ptr %v1, align 8",
        "getelementptr [4 x i8], ptr %v3, i64 %v2",
        "getelementptr [4 x i8], ptr %v5, i64 %bb0.rmw5.step",
        "atomicrmw xchg ptr %v1, ptr %v0 seq_cst, align 8",
        "load atomic i8, ptr %v8 seq_cst, align 1",
        "store atomic i8",
        "atomicrmw xor ptr %v8, i8",
        "load i1, ptr %v9, align 1",
        "cmpxchg weak ptr %v8, i8",
        "seq_cst seq_cst",
    ] {
        assert!(ir.contains(fragment), "missing {fragment}\n{ir}");
    }
    assert_eq!(ir.matches("cmpxchg weak").count(), 1);
    assert_eq!(ir.matches("load i1, ptr %v9").count(), 1);
    assert_eq!(ir.matches(" = phi ptr ").count(), 2);
    assert_eq!(ir.matches(" = load atomic ptr").count(), 3);
    assert_eq!(ir.matches(" = getelementptr [4 x i8]").count(), 2);
    let (branch, failure) = ir.split_once(".fail:\n").unwrap();
    assert!(branch.contains("br i1 %v10, label %bb0.cx11, label %bb0.cx11.fail"));
    let (failure, continuation) = failure.split_once("bb0.cx11:\n").unwrap();
    assert!(failure.contains("store i1 %ac"));
    assert!(failure.contains(", ptr %v9, align 1"));
    assert!(!continuation.contains("store i1"));
}

#[test]
fn c5c_verifier_rejects_void_pointer_steps() {
    let input = IR
        .replace("type %t0 = c_int", "type %t0 = void")
        .replace(
            "  type %t8 = ptr<%t7>",
            "  type %t8 = ptr<%t7>\n  type %t9 = c_int",
        )
        .replace("-> %t0", "-> %t9")
        .replace("    %v13 = load %v6", "    %v13 = int.const %t9, 0");
    let error = parse_text(&input).unwrap_err();
    assert!(
        error
            .message
            .contains("complete nonzero-sized object pointee"),
        "{error}"
    );
}

#[test]
fn c5c_verifier_rejects_global_atomic_address_escape() {
    let input = IR.replace(
        "declare @f0",
        "global @g1 internal %t8 \"saved\" { address @g0 }\ndeclare @f0",
    );
    let error = parse_text(&input).unwrap_err();
    assert!(
        error
            .message
            .contains("cannot save an atomic object address"),
        "{error}"
    );
}

#[cfg(all(target_arch = "aarch64", target_os = "linux"))]
#[test]
fn c5c_pointer_rmw_matches_handwritten_clang_on_linux() {
    c5c_pointer_rmw_matches_clang("aarch64-unknown-linux-gnu");
}

#[cfg(all(target_arch = "aarch64", target_os = "macos"))]
#[test]
fn c5c_pointer_rmw_matches_handwritten_clang() {
    c5c_pointer_rmw_matches_clang(TARGET);
}

fn c5c_pointer_rmw_matches_clang(target: &str) {
    use std::{fs, process::Command};

    let module = parse_text(IR).unwrap().module;
    let ir = emit_llvm_ir(&module, Some(target)).unwrap();
    let clang = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let dir = std::env::temp_dir().join(format!("tuir-c5c-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let llvm = dir.join("probe.ll");
    let driver = dir.join("driver.c");
    let oracle = dir.join("oracle.c");
    fs::write(&llvm, ir).unwrap();
    fs::write(
        &driver,
        r#"
#include <stdio.h>
int probe(int *p);
int main(void) {
    int values[] = { 11, 22, 33 };
    printf("%d\n", probe(values));
}
"#,
    )
    .unwrap();
    fs::write(
        &oracle,
        r#"
#include <stdatomic.h>
int probe(int *p) {
    _Atomic(int *) cursor = p;
    __c11_atomic_fetch_add(&cursor, 2, __ATOMIC_SEQ_CST);
    __c11_atomic_fetch_sub(&cursor, 1, __ATOMIC_SEQ_CST);
    int *current = atomic_load(&cursor);
    atomic_exchange(&cursor, p);
    return *current;
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let run = |source: &std::path::Path, name| {
            let program = dir.join(name);
            let result = Command::new(&clang)
                .args(["-std=c23", optimization])
                .arg(source)
                .arg(&driver)
                .arg("-o")
                .arg(&program)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            Command::new(program).output().unwrap()
        };
        let reference = run(&oracle, "reference");
        let actual = run(&llvm, "actual");
        assert!(reference.status.success());
        assert_eq!(reference.stdout, b"22\n");
        assert_eq!(actual.status, reference.status);
        assert_eq!(actual.stdout, reference.stdout);
    }
    fs::remove_dir_all(dir).unwrap();
}
