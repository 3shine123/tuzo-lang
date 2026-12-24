//! C4b by-value aggregate ABI (`tuir_spec.md` §8.22).
//!
//! The reference is a hand-written clang C program, never generated C: it
//! declares the same aggregates and calls the lowered functions, so a wrong
//! classification shows up as a wrong register/stack shape at run time.

use tuir::{
    Block, ExternalSymbol, Function, FunctionType, Instruction, Linkage, Module, Operand,
    StructField, Terminator, Type, Value, ValueKind,
};

struct Ids {
    f2: usize,
    s24: usize,
}

fn aggregate(name: &str, fields: Vec<StructField>, packed: bool, align: Option<u64>) -> Type {
    Type::Struct {
        name: name.into(),
        is_union: false,
        packed,
        align,
        fields,
    }
}

/// Seven identity functions cover every class in the frozen table plus
/// `flip8`/`flip24`/`flip_f2` round trips through a C caller.
fn build() -> (Module, Ids) {
    let mut module = Module::new("c4b");
    let i32_ty = module.add_type(Type::I32);
    let f32_ty = module.add_type(Type::CFloat);
    let i64_ty = module.add_type(Type::I64);
    let cchar_ty = module.add_type(Type::CChar);
    let s1 = module.add_type(aggregate(
        "S1",
        vec![StructField::new("a", i32_ty), StructField::new("b", i32_ty)],
        false,
        None,
    ));
    let f2 = module.add_type(aggregate(
        "F2",
        vec![StructField::new("x", f32_ty), StructField::new("y", f32_ty)],
        false,
        None,
    ));
    let s12 = module.add_type(aggregate(
        "S12",
        vec![
            StructField::new("a", i32_ty),
            StructField::new("b", i32_ty),
            StructField::new("c", i32_ty),
        ],
        false,
        None,
    ));
    let s16a = module.add_type(aggregate(
        "S16a",
        vec![StructField::new("a", i64_ty), StructField::new("b", i64_ty)],
        false,
        Some(16),
    ));
    let mut aligned_field = StructField::new("a", i64_ty);
    aligned_field.align = Some(16);
    let s16m = module.add_type(aggregate(
        "S16m",
        vec![aligned_field, StructField::new("b", i64_ty)],
        false,
        None,
    ));
    let s24 = module.add_type(aggregate(
        "S24",
        vec![
            StructField::new("a", i32_ty),
            StructField::new("b", i32_ty),
            StructField::new("c", i32_ty),
            StructField::new("d", i32_ty),
            StructField::new("e", i32_ty),
            StructField::new("f", i32_ty),
        ],
        false,
        None,
    ));
    let p5 = module.add_type(aggregate(
        "P5",
        vec![
            StructField::new("c", cchar_ty),
            StructField::new("i", i32_ty),
        ],
        true,
        None,
    ));
    let ids = Ids { f2, s24 };
    append_identity(&mut module, "identity8", s1, &[]);
    append_identity(&mut module, "identity_f2", f2, &[]);
    append_identity(&mut module, "identity12", s12, &[]);
    append_identity(&mut module, "identity16a", s16a, &[]);
    append_identity(&mut module, "identity24", s24, &[]);
    append_identity(&mut module, "identity_p5", p5, &[]);
    append_identity(&mut module, "prefixed16a", s16a, &[i64_ty]);
    append_identity(&mut module, "prefixed16m", s16m, &[i64_ty]);
    append_identity(&mut module, "spilled_f2", f2, &[f32_ty; 9]);
    let flip8 = append_extern(&mut module, "flip8", s1);
    let flip_f2 = append_extern(&mut module, "flip_f2", f2);
    let flip24 = append_extern(&mut module, "flip24", s24);
    append_roundtrip(&mut module, "roundtrip8", s1, flip8);
    append_roundtrip(&mut module, "roundtrip_f2", f2, flip_f2);
    append_roundtrip(&mut module, "roundtrip24", s24, flip24);
    let s1_fn = module.add_type(Type::Function(FunctionType {
        params: vec![s1],
        result: s1,
        result_ownership: tuir::ResultOwnership::Unspecified,
        variadic: false,
    }));
    let s24_fn = module.add_type(Type::Function(FunctionType {
        params: vec![s24],
        result: s24,
        result_ownership: tuir::ResultOwnership::Unspecified,
        variadic: false,
    }));
    append_indirect(&mut module, "indirect8", s1, s1_fn);
    append_indirect(&mut module, "indirect24", s24, s24_fn);
    (module, ids)
}

fn signature(ty: usize) -> FunctionType {
    FunctionType {
        params: vec![ty],
        result: ty,
        result_ownership: tuir::ResultOwnership::Unspecified,
        variadic: false,
    }
}

/// `define <abi> @name(<abi>) { %slot = alloca %t; store; load; ret }`
fn append_identity(module: &mut Module, name: &str, ty: usize, prefix: &[usize]) {
    let function = module.functions.len();
    let ptr = Type::Pointer(ty);
    let ptr_ty = module
        .types
        .iter()
        .position(|existing| *existing == ptr)
        .unwrap_or_else(|| module.add_type(ptr));
    let mut params: Vec<_> = prefix
        .iter()
        .enumerate()
        .map(|(index, &ty)| {
            module.add_value(Value {
                ty,
                kind: ValueKind::Parameter {
                    function,
                    index,
                    noalias: false,
                },
                origin: None,
            })
        })
        .collect();
    let param = module.add_value(Value {
        ty,
        kind: ValueKind::Parameter {
            function,
            index: prefix.len(),
            noalias: false,
        },
        origin: None,
    });
    let slot = module.add_value(Value {
        ty: ptr_ty,
        kind: ValueKind::Instruction {
            function,
            block: 0,
            index: 0,
        },
        origin: None,
    });
    let loaded = module.add_value(Value {
        ty,
        kind: ValueKind::Instruction {
            function,
            block: 0,
            index: 2,
        },
        origin: None,
    });
    params.push(param);
    let mut sig = signature(ty);
    sig.params.splice(..0, prefix.iter().copied());
    module.functions.push(Function {
        external: None,
        linkage: Linkage::External,
        name: name.into(),
        signature: sig,
        params,
        blocks: vec![Block {
            name: "entry".into(),
            params: vec![],
            instructions: vec![
                Instruction::Alloca {
                    result: slot,
                    element: ty,
                    align: None,
                    origin: None,
                },
                Instruction::Store {
                    volatile: false,
                    address: Operand::Value(slot),
                    value: Operand::Value(param),
                    origin: None,
                },
                Instruction::Load {
                    volatile: false,
                    result: loaded,
                    address: Operand::Value(slot),
                    origin: None,
                },
            ],
            terminator: Some(Terminator::Return(Some(Operand::Value(loaded)))),
            origin: None,
            terminator_origin: None,
        }],
        origin: None,
    });
}

fn append_extern(module: &mut Module, name: &str, ty: usize) -> usize {
    let function = module.functions.len();
    module.functions.push(Function {
        external: Some(ExternalSymbol {
            domain: "c".into(),
            link_name: name.into(),
            calling_convention: "c".into(),
        }),
        linkage: Linkage::External,
        name: name.into(),
        signature: signature(ty),
        params: vec![],
        blocks: vec![],
        origin: None,
    });
    function
}

fn append_roundtrip(module: &mut Module, name: &str, ty: usize, callee: usize) {
    let function = module.functions.len();
    let param = module.add_value(Value {
        ty,
        kind: ValueKind::Parameter {
            function,
            index: 0,
            noalias: false,
        },
        origin: None,
    });
    let called = module.add_value(Value {
        ty,
        kind: ValueKind::Instruction {
            function,
            block: 0,
            index: 0,
        },
        origin: None,
    });
    module.functions.push(Function {
        external: None,
        linkage: Linkage::External,
        name: name.into(),
        signature: signature(ty),
        params: vec![param],
        blocks: vec![Block {
            name: "entry".into(),
            params: vec![],
            instructions: vec![Instruction::Call {
                result: Some(called),
                function: callee,
                args: vec![Operand::Value(param)],
                origin: None,
            }],
            terminator: Some(Terminator::Return(Some(Operand::Value(called)))),
            origin: None,
            terminator_origin: None,
        }],
        origin: None,
    });
}

fn append_indirect(module: &mut Module, name: &str, ty: usize, fn_ty: usize) {
    let function = module.functions.len();
    let value = module.add_value(Value {
        ty,
        kind: ValueKind::Parameter {
            function,
            index: 0,
            noalias: false,
        },
        origin: None,
    });
    let callee = module.add_value(Value {
        ty: fn_ty,
        kind: ValueKind::Parameter {
            function,
            index: 1,
            noalias: false,
        },
        origin: None,
    });
    let called = module.add_value(Value {
        ty,
        kind: ValueKind::Instruction {
            function,
            block: 0,
            index: 0,
        },
        origin: None,
    });
    module.functions.push(Function {
        external: None,
        linkage: Linkage::External,
        name: name.into(),
        signature: FunctionType {
            params: vec![ty, fn_ty],
            result: ty,
            result_ownership: tuir::ResultOwnership::Unspecified,
            variadic: false,
        },
        params: vec![value, callee],
        blocks: vec![Block {
            name: "entry".into(),
            params: vec![],
            instructions: vec![Instruction::CallIndirect {
                result: Some(called),
                callee: Operand::Value(callee),
                args: vec![Operand::Value(value)],
                origin: None,
            }],
            terminator: Some(Terminator::Return(Some(Operand::Value(called)))),
            origin: None,
            terminator_origin: None,
        }],
        origin: None,
    });
}

const TRIPLE: &str = "arm64-apple-darwin";

#[test]
fn c4b_signature_lowering_matches_arm64_clang() {
    let (module, ids) = build();
    let ir = tuzo_llvm_backend::emit_llvm_ir(&module, Some(TRIPLE)).unwrap();
    assert!(ir.contains("define i64 @identity8(i64 "), "{ir}");
    assert!(
        ir.contains(&format!("define %t{} @identity_f2([2 x float] ", ids.f2)),
        "{ir}"
    );
    assert!(
        ir.contains("define [2 x i64] @identity12([2 x i64] "),
        "{ir}"
    );
    assert!(ir.contains("define i128 @identity16a(i128 "), "{ir}");
    assert!(
        ir.contains(&format!(
            "define void @identity24(ptr sret(%t{}) align 4 ",
            ids.s24
        )),
        "{ir}"
    );
    assert!(ir.contains("define i40 @identity_p5(i64 "), "{ir}");
    assert!(ir.contains("declare void @flip24(ptr sret("), "{ir}");
}

const LINUX_TRIPLE: &str = "aarch64-unknown-linux-gnu";

#[test]
fn c4b_signature_lowering_matches_aapcs64() {
    let (module, _) = build();
    let ir = tuzo_llvm_backend::emit_llvm_ir(&module, Some(LINUX_TRIPLE)).unwrap();
    assert!(ir.contains("define i128 @identity16a([2 x i64] "), "{ir}");
    assert!(
        ir.lines()
            .any(|line| line.starts_with("define i128 @prefixed16m(i64 ")
                && line.contains(", i128 ")),
        "{ir}"
    );
    assert!(ir.contains("([2 x float] alignstack(8) "), "{ir}");
    assert!(
        ir.lines()
            .any(|line| line.contains("call ")
                && line.contains("@flip_f2([2 x float] alignstack(8) ")),
        "{ir}"
    );
}

#[test]
fn c4b_rejects_aggregate_signatures_on_x86_64() {
    let (module, _) = build();
    let error = tuzo_llvm_backend::emit_llvm_ir(&module, Some("x86_64-apple-darwin"))
        .expect_err("x86_64 must not approximate the aggregate ABI");
    assert!(error.contains("arm64-apple-darwin"), "{error}");
}

#[test]
fn c4b_aggregates_execute_against_a_handwritten_clang_harness() {
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let available = std::process::Command::new(&compiler)
        .arg("--version")
        .output();
    if matches!(&available, Err(error) if error.kind() == std::io::ErrorKind::NotFound) {
        eprintln!("skipping C4b execution test: clang is unavailable");
        return;
    }
    assert!(available.unwrap().status.success());

    let triple = if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        LINUX_TRIPLE
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        TRIPLE
    } else {
        return;
    };
    let (module, _) = build();
    let ir = tuzo_llvm_backend::emit_llvm_ir(&module, Some(triple)).unwrap();
    let dir = std::env::temp_dir().join(format!("tuir-c4b-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let module_path = dir.join("aggregates.ll");
    std::fs::write(&module_path, ir).unwrap();
    let harness_path = dir.join("harness.c");
    std::fs::write(&harness_path, HARNESS).unwrap();

    for optimization in ["-O0", "-O2"] {
        let executable = dir.join(format!("c4b{optimization}"));
        let compiled = std::process::Command::new(&compiler)
            .arg(optimization)
            .arg(&module_path)
            .arg(&harness_path)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{optimization}: {}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let result = std::process::Command::new(&executable).output().unwrap();
        assert!(result.status.success(), "{optimization}: {result:?}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

const HARNESS: &str = r#"
#include <stdio.h>

struct S1 { int a; int b; };
struct F2 { float x; float y; };
struct S12 { int a; int b; int c; };
struct __attribute__((aligned(16))) S16a { long a; long b; };
struct S16m { _Alignas(16) long a; long b; };
struct S24 { int a; int b; int c; int d; int e; int f; };
struct __attribute__((packed)) P5 { char c; int i; };

struct S1 identity8(struct S1);
struct F2 identity_f2(struct F2);
struct S12 identity12(struct S12);
struct S16a identity16a(struct S16a);
struct S16a prefixed16a(long, struct S16a);
struct S16m prefixed16m(long, struct S16m);
struct F2 spilled_f2(float, float, float, float, float, float, float, float, float, struct F2);
struct S24 identity24(struct S24);
struct P5 identity_p5(struct P5);
struct S1 roundtrip8(struct S1);
struct F2 roundtrip_f2(struct F2);
struct S24 roundtrip24(struct S24);
struct S1 indirect8(struct S1, struct S1 (*)(struct S1));
struct S24 indirect24(struct S24, struct S24 (*)(struct S24));

struct S1 flip8(struct S1 s) { struct S1 r = { s.b, s.a }; return r; }
struct F2 flip_f2(struct F2 s) { struct F2 r = { s.y, s.x }; return r; }
struct S24 flip24(struct S24 s) {
  struct S24 r = { s.f, s.e, s.d, s.c, s.b, s.a };
  return r;
}

int main(void) {
  struct S1 s1 = { 11, -22 };
  struct S1 r1 = identity8(s1);
  struct S1 t1 = roundtrip8(s1);
  if (r1.a != 11 || r1.b != -22 || t1.a != -22 || t1.b != 11) return 1;

  struct F2 f = { 1.5f, -2.5f };
  struct F2 rf = identity_f2(f);
  struct F2 tf = roundtrip_f2(f);
  if (rf.x != 1.5f || rf.y != -2.5f || tf.x != -2.5f || tf.y != 1.5f) return 2;

  struct S12 s12 = { 1, 2, 3 };
  struct S12 r12 = identity12(s12);
  if (r12.a != 1 || r12.b != 2 || r12.c != 3) return 3;

  struct S16a s16 = { 0x1122334455667788L, -9L };
  struct S16a r16 = identity16a(s16);
  if (r16.a != s16.a || r16.b != s16.b) return 4;

  struct S24 s24 = { 1, 2, 3, 4, 5, 6 };
  struct S24 r24 = identity24(s24);
  struct S24 t24 = roundtrip24(s24);
  if (r24.a != 1 || r24.f != 6 || t24.a != 6 || t24.f != 1) return 5;

  struct P5 p = { 'A', 0x12345678 };
  struct P5 rp = identity_p5(p);
  if (rp.c != 'A' || rp.i != 0x12345678) return 6;

  struct S1 i1 = indirect8(s1, flip8);
  if (i1.a != -22 || i1.b != 11) return 7;
  struct S24 i24 = indirect24(s24, flip24);
  if (i24.a != 6 || i24.f != 1) return 8;

  struct S16a pa = prefixed16a(5L, s16);
  struct S16m pm = prefixed16m(5L, (struct S16m){s16.a, s16.b});
  struct F2 sf = spilled_f2(1, 2, 3, 4, 5, 6, 7, 8, 9, f);
  if (pa.a != s16.a || pa.b != s16.b) return 9;
  if (pm.a != s16.a || pm.b != s16.b) return 10;
  if (sf.x != f.x || sf.y != f.y) return 11;
  return 0;
}
"#;
