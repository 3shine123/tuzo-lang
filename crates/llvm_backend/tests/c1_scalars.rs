use tuir::parse_text;
use tuzo_llvm_backend::emit_llvm_ir;

const MIX: &str = r#"tuir 0.2
module "c1"

types {
  type %t0 = void
  type %t1 = c_int
  type %t2 = c_uint
  type %t3 = c_double
  type %t4 = bool
  type %t5 = c_ulong
  type %t6 = c_char
  type %t7 = c_longdouble
  type %t8 = c_float
}

function @f0 "mix" (%v0: %t1, %v1: %t2, %v2: %t3) -> %t1 {
  block ^b0 {
    %v3 = int.const %t1, -7
    %v4 = add %v0, %v3 : %t1
    %v5 = udiv %v1, %v1 : %t2
    %v6 = cmp.ult %v5, %v1 : %t2
    %v7 = fadd %v2, %v2 : %t3
    %v8 = fcmp.ne %v7, %v7 : %t3
    %v9 = fp.to_int %v7 to %t1
    %v10 = int.convert %v9 to %t6
    %v11 = int.to_fp %v10 to %t3
    %v12 = fp.to_bool %v11
    %v13 = int.const %t5, 18446744073709551615
    %v14 = size.of %t3 to %t5
    %v15 = align.of %t6 to %t5
    %v16 = size.of %t7 to %t5
    %v17 = fneg %v2 : %t3
    %v18 = float.const %t3, 1e-10
    %v19 = float.const %t8, 1e-20
    %v20 = float.const %t3, 0.0
    %v21 = fneg %v20 : %t3
    return %v4
  }
}
"#;

fn module() -> tuir::Module {
    parse_text(MIX).unwrap().module
}

#[test]
fn lowers_c1_scalars_to_llvm() {
    let ir = emit_llvm_ir(&module(), Some("arm64-apple-darwin")).unwrap();
    assert!(
        ir.contains("target triple = \"arm64-apple-darwin\""),
        "{ir}"
    );
    assert!(ir.contains("add nsw i32"), "{ir}");
    assert!(ir.contains("add i32 -7, 0"), "{ir}");
    assert!(ir.contains("udiv i32"), "{ir}");
    assert!(ir.contains("icmp ult i32"), "{ir}");
    assert!(ir.contains("fadd double"), "{ir}");
    assert!(ir.contains("fcmp une double"), "{ir}");
    assert!(ir.contains("fptosi double"), "{ir}");
    assert!(ir.contains("trunc i32"), "{ir}");
    assert!(ir.contains("sitofp i8"), "{ir}");
    assert!(ir.contains("fcmp une double"), "{ir}");
    assert!(ir.contains("18446744073709551615"), "{ir}");
    assert!(ir.contains("add i64 8, 0"), "{ir}");
    assert!(ir.contains("add i64 1, 0"), "{ir}");
    assert!(ir.contains("fneg double"), "{ir}");
    assert!(
        ir.contains("bitcast i64 4457293557087583675 to double"),
        "{ir}"
    );
    assert!(ir.contains("bitcast i32 507307272 to float"), "{ir}");
    assert!(ir.contains("%v20 = bitcast i64 0 to double"), "{ir}");
    assert!(ir.contains("%v21 = fneg double %v20"), "{ir}");
}

#[test]
fn c1_requires_an_explicit_target() {
    let error = emit_llvm_ir(&module(), None).unwrap_err();
    assert!(error.contains("explicit target"), "{error}");
}

#[test]
fn c1_rejects_unsupported_targets() {
    for triple in [
        "x86_64-unknown-linux-gnux32",
        "i386-apple-darwin",
        "aarch64-unknown-linux-gnu_ilp32",
    ] {
        let error = emit_llvm_ir(&module(), Some(triple)).unwrap_err();
        assert!(error.contains("unsupported C1 data model"), "{triple}: {error}");
    }
}

#[test]
fn c1_accepts_aarch64_linux_scalar_target() {
    let ir = emit_llvm_ir(&module(), Some("aarch64-unknown-linux-gnu")).unwrap();
    assert!(
        ir.contains("target triple = \"aarch64-unknown-linux-gnu\""),
        "{ir}"
    );
    assert!(ir.contains("uitofp i8"), "{ir}");
    assert!(ir.contains("add i64 16, 0"), "{ir}");
}

#[test]
fn aarch64_linux_long_double_lowers_to_binary128() {
    let text = MIX
        .replace("%v16 = size.of %t7 to %t5", "%v16 = fp.convert %v2 to %t7")
        .replace("    return %v4", "    %v22 = float.const %t7, 0x1.0000000000000000000000000001p0\n    return %v4");
    let module = parse_text(&text).unwrap().module;
    for triple in ["aarch64-unknown-linux-gnu", "aarch64-linux-gnu"] {
        let ir = emit_llvm_ir(&module, Some(triple)).unwrap();
        assert!(ir.contains("fpext double %v2 to fp128"), "{ir}");
        assert!(ir.contains("bitcast i128 85065399433376081038215121361612832769 to fp128"), "{ir}");
    }
}

#[test]
fn linux_long_double_uses_sixteen_byte_layout() {
    let layout_only = r#"tuir 0.2
module "ld"
types {
  type %t0 = void
  type %t1 = c_longdouble
  type %t2 = c_ulong
}
function @f0 "size" () -> %t2 {
  block ^b0 {
    %v0 = size.of %t1 to %t2
    return %v0
  }
}
"#;
    let module = parse_text(layout_only).unwrap().module;
    let ir = emit_llvm_ir(&module, Some("aarch64-unknown-linux-gnu")).unwrap();
    assert!(ir.contains("add i64 16, 0"), "{ir}");

    let value_use = MIX.replace(
        "return %v4",
        "%v22 = fp.convert %v2 to %t7\n    %v23 = float.const %t7, 0x1.0000000000000000000000001p0\n    %v24 = fadd %v22, %v23 : %t7\n    %v25 = fp.convert %v24 to %t3\n    %v26 = fp.to_bool %v24\n    return %v4",
    );
    let module = parse_text(&value_use).unwrap().module;
    let ir = emit_llvm_ir(&module, Some("aarch64-unknown-linux-gnu")).unwrap();
    let bits = (0x3fffu128 << 112) | (1 << 12);
    assert!(ir.contains(&format!("bitcast i128 {bits} to fp128")), "{ir}");
    assert!(ir.contains("fpext double %v2 to fp128"), "{ir}");
    assert!(ir.contains("fadd fp128 %v22, %v23"), "{ir}");
    assert!(ir.contains("fptrunc fp128 %v24 to double"), "{ir}");
    assert!(ir.contains("fcmp une fp128 %v24, zeroinitializer"), "{ir}");

    let ir = emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
    assert!(ir.contains("bitcast i64 4607182418800017408 to double"), "{ir}");
    assert!(!ir.contains("fp128"), "{ir}");
}

#[test]
fn c1_accepts_aggregate_signatures_on_aarch64_linux() {
    let module = parse_text(
        r#"tuir 0.2
module "aggregate"
types {
  type %t0 = void
  type %t1 = c_int
  type %t2 = struct "Pair" { "a": %t1, "b": %t1 }
}
function @f0 "aggregate" (%v0: %t2) -> %t0 {
  block ^b0 {
    return
  }
}
"#,
    )
    .unwrap()
    .module;
    let ir = emit_llvm_ir(&module, Some("aarch64-unknown-linux-gnu")).unwrap();
    assert!(ir.contains("define void @aggregate(i64 "), "{ir}");
}

#[test]
fn darwin_x86_64_long_double_is_layout_only() {
    let layout_only = r#"tuir 0.2
module "ld"
types {
  type %t0 = void
  type %t1 = c_longdouble
  type %t2 = c_ulong
}
function @f0 "size" () -> %t2 {
  block ^b0 {
    %v0 = size.of %t1 to %t2
    %v1 = align.of %t1 to %t2
    return %v1
  }
}
"#;
    let module = parse_text(layout_only).unwrap().module;
    let ir = emit_llvm_ir(&module, Some("x86_64-apple-darwin")).unwrap();
    assert!(ir.contains("add i64 16, 0"), "{ir}");

    let value_use = MIX
        .replace("type %t7 = c_longdouble", "type %t7 = c_longdouble")
        .replace("%v16 = size.of %t7 to %t5", "%v16 = fp.convert %v2 to %t7");
    let module = parse_text(&value_use).unwrap().module;
    let error = emit_llvm_ir(&module, Some("x86_64-apple-darwin")).unwrap_err();
    assert!(error.contains("c_longdouble"), "{error}");
    assert!(emit_llvm_ir(&module, Some("arm64-apple-darwin")).is_ok());
}

#[test]
fn extern_bool_uses_target_abi() {
    let mut module = tuir::Module::new("abi");
    let bool_ty = module.add_type(tuir::Type::Bool);
    module.functions.push(tuir::Function {
        external: Some(tuir::ExternalSymbol {
            domain: "c".into(),
            link_name: "flag".into(),
            calling_convention: "c".into(),
        }),
        linkage: tuir::Linkage::External,
        name: "flag".into(),
        signature: tuir::FunctionType {
            params: vec![bool_ty],
            result: bool_ty,
            result_ownership: tuir::ResultOwnership::Unspecified,
            variadic: false,
        },
        params: vec![],
        blocks: vec![],
        origin: None,
    });
    for triple in ["arm64-apple-darwin", "x86_64-apple-darwin"] {
        let ir = emit_llvm_ir(&module, Some(triple)).unwrap();
        assert!(ir.contains("declare zeroext i1 @flag(i1 zeroext)"), "{ir}");
    }
    let ir = emit_llvm_ir(&module, Some("aarch64-unknown-linux-gnu")).unwrap();
    assert!(ir.contains("declare i1 @flag(i1)"), "{ir}");
    let error = emit_llvm_ir(&module, None).unwrap_err();
    assert!(error.contains("explicit target"), "{error}");
}

const ORACLE_TUIR: &str = r#"tuir 0.2
module "c1-oracle"

types {
  type %t0 = void
  type %t1 = c_int
  type %t2 = c_uint
  type %t3 = c_double
  type %t4 = c_char
  type %t5 = c_ulong
  type %t6 = c_longlong
  type %t7 = bool
  type %t8 = c_uchar
  type %t9 = c_short
}

function @f0 "c1_mix" (%v0: %t1, %v1: %t2, %v2: %t3) -> %t1 {
  block ^b0 {
    %v3 = int.const %t1, -7
    %v4 = add %v0, %v3 : %t1
    %v5 = sdiv %v4, %v3 : %t1
    %v6 = int.const %t2, 3
    %v7 = udiv %v1, %v6 : %t2
    %v8 = urem %v1, %v6 : %t2
    %v9 = shl %v7, %v6 : %t2
    %v10 = lshr %v9, %v6 : %t2
    %v11 = xor %v10, %v8 : %t2
    %v12 = int.convert %v11 to %t6
    %v13 = int.const %t6, 5
    %v14 = mul %v12, %v13 : %t6
    %v15 = int.convert %v14 to %t1
    %v16 = int.convert %v10 to %t4
    %v17 = int.convert %v16 to %t1
    %v18 = add %v5, %v15 : %t1
    %v19 = add %v18, %v17 : %t1
    %v20 = cmp.slt %v0, %v3 : %t1
    %v21 = int.convert %v20 to %t1
    %v22 = add %v19, %v21 : %t1
    %v23 = fadd %v2, %v2 : %t3
    %v24 = fp.to_int %v23 to %t1
    %v25 = add %v22, %v24 : %t1
    %v26 = int.convert %v1 to %t8
    %v27 = int.convert %v26 to %t9
    %v28 = int.convert %v27 to %t5
    %v29 = int.convert %v28 to %t1
    %v30 = add %v25, %v29 : %t1
    %v31 = srem %v4, %v3 : %t1
    %v32 = add %v30, %v31 : %t1
    %v33 = int.const %t1, 3
    %v34 = ashr %v4, %v33 : %t1
    %v35 = add %v32, %v34 : %t1
    %v36 = and %v4, %v3 : %t1
    %v37 = or %v36, %v35 : %t1
    %v38 = ineg %v37 : %t1
    %v39 = not %v38 : %t1
    %v40 = cmp.sge %v39, %v3 : %t1
    %v41 = int.convert %v40 to %t1
    %v42 = add %v39, %v41 : %t1
    return %v42
  }
}
"#;

#[test]
fn c1_executes_like_a_handwritten_c_oracle() {
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    match std::process::Command::new(&compiler)
        .arg("--version")
        .output()
    {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("skipping C1 oracle test: clang is unavailable");
            return;
        }
        Err(error) => panic!("cannot run clang: {error}"),
        Ok(output) => assert!(output.status.success()),
    }
    let module = parse_text(ORACLE_TUIR).unwrap().module;
    let ir = emit_llvm_ir(&module, Some("arm64-apple-darwin")).unwrap();
    let dir = std::env::temp_dir().join(format!("tuir-c1-oracle-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("c1.ll"), ir).unwrap();
    std::fs::write(dir.join("oracle.c"), ORACLE_C).unwrap();
    for optimization in ["-O0", "-O2"] {
        let executable = dir.join(format!("oracle{optimization}"));
        let compiled = std::process::Command::new(&compiler)
            .arg(optimization)
            .arg("-ffp-contract=off")
            .arg(dir.join("c1.ll"))
            .arg(dir.join("oracle.c"))
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{optimization}: {}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let run = std::process::Command::new(&executable).output().unwrap();
        assert!(
            run.status.success(),
            "{optimization}: {}",
            String::from_utf8_lossy(&run.stderr)
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

const ORACLE_C: &str = r#"#include <stdint.h>
#include <stdio.h>

extern int32_t c1_mix(int32_t a, uint32_t b, double d);

static int32_t oracle(int32_t a, uint32_t b, double d) {
  int32_t v4 = a + (-7);
  int32_t v5 = v4 / (-7);
  uint32_t v7 = b / 3u;
  uint32_t v8 = b % 3u;
  uint32_t v9 = v7 << 3u;
  uint32_t v10 = v9 >> 3u;
  uint32_t v11 = v10 ^ v8;
  int64_t v12 = (int64_t)v11;
  int64_t v14 = v12 * 5;
  int32_t v15 = (int32_t)v14;
  char v16 = (char)v10;
  int32_t v17 = (int32_t)v16;
  int32_t v18 = v5 + v15;
  int32_t v19 = v18 + v17;
  int32_t v20 = (a < -7) ? 1 : 0;
  int32_t v22 = v19 + v20;
  int32_t v24 = (int32_t)(d + d);
  int32_t v25 = v22 + v24;
  unsigned char v26 = (unsigned char)b;
  short v27 = (short)v26;
  unsigned long v28 = (unsigned long)v27;
  int32_t v29 = (int32_t)v28;
  int32_t v30 = v25 + v29;
  int32_t v31 = v4 % (-7);
  int32_t v32 = v30 + v31;
  int32_t v33 = v4 >> 3;
  int32_t v34 = v32 + v33;
  int32_t v35 = v4 & (-7);
  int32_t v36 = v35 | v34;
  int32_t v37 = -v36;
  int32_t v38 = ~v37;
  int32_t v39 = (v38 >= -7) ? 1 : 0;
  int32_t v41 = v38 + v39;
  return v41;
}

int main(void) {
  static const int32_t as[] = {-1000, -8, -7, -1, 0, 5, 1234, 100000};
  static const uint32_t bs[] = {0u, 1u, 7u, 0xFFFFFFFFu, 123456789u};
  static const double ds[] = {0.0, 1.5, -2.25, 3.75};
  for (unsigned i = 0; i < sizeof(as) / sizeof(as[0]); i++) {
    for (unsigned j = 0; j < sizeof(bs) / sizeof(bs[0]); j++) {
      for (unsigned k = 0; k < sizeof(ds) / sizeof(ds[0]); k++) {
        int32_t expect = oracle(as[i], bs[j], ds[k]);
        int32_t got = c1_mix(as[i], bs[j], ds[k]);
        if (expect != got) {
          fprintf(stderr, "mismatch a=%d b=%u d=%g: oracle %d got %d\n",
                  as[i], bs[j], ds[k], expect, got);
          return 1;
        }
      }
    }
  }
  return 0;
}
"#;
