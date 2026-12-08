use tuir::{
    Block, Function, FunctionType, Instruction, Module, Operand, Terminator, Type, Value, ValueKind,
};

fn fixture() -> Module {
    let i32_ty = 0;
    let bool_ty = 1;
    let ptr_i32 = 2;
    let mut module = Module::new("choose");
    module.add_type(Type::I32);
    module.add_type(Type::Bool);
    module.add_type(Type::Pointer(i32_ty));
    let a = module.add_value(Value {
        ty: i32_ty,
        kind: ValueKind::Parameter {
            function: 0,
            index: 0,
            noalias: false,
        },
        origin: None,
    });
    let b = module.add_value(Value {
        ty: i32_ty,
        kind: ValueKind::Parameter {
            function: 0,
            index: 1,
            noalias: false,
        },
        origin: None,
    });
    let ptr = module.add_value(Value {
        ty: ptr_i32,
        kind: ValueKind::Instruction {
            function: 0,
            block: 0,
            index: 0,
        },
        origin: None,
    });
    let loaded = module.add_value(Value {
        ty: i32_ty,
        kind: ValueKind::Instruction {
            function: 0,
            block: 0,
            index: 2,
        },
        origin: None,
    });
    let sum = module.add_value(Value {
        ty: i32_ty,
        kind: ValueKind::Instruction {
            function: 0,
            block: 0,
            index: 3,
        },
        origin: None,
    });
    let cond = module.add_value(Value {
        ty: bool_ty,
        kind: ValueKind::Instruction {
            function: 0,
            block: 0,
            index: 4,
        },
        origin: None,
    });
    module.functions.push(Function {
        external: None,
        linkage: tuir::Linkage::External,
        name: "choose".into(),
        signature: FunctionType {
            params: vec![i32_ty, i32_ty],
            result: i32_ty,
            result_ownership: tuir::ResultOwnership::Unspecified,
            variadic: false,
        },
        params: vec![a, b],
        blocks: vec![
            Block {
                name: "entry".into(),
                params: vec![],
                instructions: vec![
                    Instruction::Alloca {
                        result: ptr,
                        element: i32_ty,
                        align: None,
                        origin: None,
                    },
                    Instruction::Store {
                        volatile: false,
                        address: Operand::Value(ptr),
                        value: Operand::Value(a),
                        origin: None,
                    },
                    Instruction::Load {
                        volatile: false,
                        result: loaded,
                        address: Operand::Value(ptr),
                        origin: None,
                    },
                    Instruction::Add {
                        result: sum,
                        lhs: Operand::Value(loaded),
                        rhs: Operand::Value(b),
                        origin: None,
                    },
                    Instruction::CompareLt {
                        result: cond,
                        lhs: Operand::Value(sum),
                        rhs: Operand::I32(10),
                        origin: None,
                    },
                ],
                terminator: Some(Terminator::Branch {
                    condition: Operand::Value(cond),
                    then_block: 1,
                    then_args: vec![],
                    else_block: 2,
                    else_args: vec![],
                }),
                origin: None,
                terminator_origin: None,
            },
            Block {
                name: "small".into(),
                params: vec![],
                instructions: vec![],
                terminator: Some(Terminator::Return(Some(Operand::Value(sum)))),
                origin: None,
                terminator_origin: None,
            },
            Block {
                name: "large".into(),
                params: vec![],
                instructions: vec![],
                terminator: Some(Terminator::Return(Some(Operand::I32(10)))),
                origin: None,
                terminator_origin: None,
            },
        ],
        origin: None,
    });
    module
}

#[test]
fn c_and_llvm_execute_the_same_serialized_module() {
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let available = std::process::Command::new(&compiler)
        .arg("--version")
        .output();
    if matches!(&available, Err(error) if error.kind() == std::io::ErrorKind::NotFound) {
        eprintln!("skipping backend execution test: clang is unavailable");
        return;
    }
    assert!(available.unwrap().status.success());
    let text = tuir::print_text(&fixture(), None).unwrap();
    let module = tuir::parse_text(&text).unwrap().module;
    let dir = std::env::temp_dir().join(format!("tuir-backends-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let harness = dir.join("harness.c");
    std::fs::write(&harness, "#include <stdint.h>\nextern int32_t choose(int32_t, int32_t);\nint main(void) {\n  return choose(2, 3) != 5 || choose(8, 3) != 10 || choose(-7, 2) != -5 || choose(4, 6) != 10 || choose(INT32_MIN, 0) != INT32_MIN || choose(INT32_MAX, 0) != 10;\n}\n").unwrap();
    let sources = [
        ("scalar.c", c_backend::emit_c(&module).unwrap()),
        (
            "scalar.ll",
            tuzo_llvm_backend::emit_llvm_ir(&module, None).unwrap(),
        ),
    ];
    for (name, source) in sources {
        let path = dir.join(name);
        std::fs::write(&path, source).unwrap();
        for optimization in ["-O0", "-O2"] {
            let executable = dir.join(format!("{name}{optimization}"));
            let compiled = std::process::Command::new(&compiler)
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
            let result = std::process::Command::new(&executable).output().unwrap();
            assert!(result.status.success(), "{name} {optimization}: {result:?}");
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn shared_scalar_fixture_emits_validatable_llvm_ir() {
    let module = fixture();
    let ir = tuzo_llvm_backend::emit_llvm_ir(&module, Some("x86_64-unknown-linux-gnu")).unwrap();
    assert!(ir.contains("icmp slt i32"));
    assert!(ir.contains("br i1"));
    assert!(ir.contains("alloca i32"));
    assert!(ir.contains("load i32, ptr"));
    assert!(ir.contains("store i32"));
}
