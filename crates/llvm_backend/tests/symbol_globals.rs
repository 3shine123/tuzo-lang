use tuir::{
    Block, Function, FunctionType, Global, GlobalData, GlobalItem, GlobalRef, GlobalSymbol,
    Instruction, Linkage, Module, Operand, StructField, Terminator, Type, Value, ValueKind,
};

/// Metadata-shaped globals: a selector constant (bytes + i32 hash), a table
/// holding a function pointer to a selector-mangled (`$`) symbol, and a small
/// `main` that reads both through `global.address` / `field.address`.
fn fixture() -> Module {
    let mut module = Module::new("metadata");
    let void_ty = module.add_type(Type::Void);
    let i32_ty = module.add_type(Type::I32);
    let i8_ty = module.add_type(Type::I8);
    let i64_ty = module.add_type(Type::I64);
    let ptr_i8 = module.add_type(Type::Pointer(i8_ty));
    let sel_ty = module.add_type(Type::Struct {
        name: "SEL".into(),
        is_union: false,
        packed: false,
        align: None,
        fields: vec![
            StructField {
                name: "name".into(),
                ty: ptr_i8,
                bit_width: None,
                align: None,
            },
            StructField {
                name: "hash".into(),
                ty: i32_ty,
                bit_width: None,
                align: None,
            },
        ],
    });
    let ptr_sel = module.add_type(Type::Pointer(sel_ty));
    let make_ty = module.add_type(Type::Function(FunctionType {
        params: vec![],
        result: i32_ty,
        result_ownership: tuir::ResultOwnership::Unspecified,
        variadic: false,
    }));
    let table_ty = module.add_type(Type::Struct {
        name: "Table".into(),
        is_union: false,
        packed: false,
        align: None,
        fields: vec![
            StructField {
                name: "make".into(),
                ty: make_ty,
                bit_width: None,
                align: None,
            },
            StructField {
                name: "tag".into(),
                ty: i32_ty,
                bit_width: None,
                align: None,
            },
            StructField {
                name: "extra".into(),
                ty: i64_ty,
                bit_width: None,
                align: None,
            },
        ],
    });
    let ptr_table = module.add_type(Type::Pointer(table_ty));

    module.globals.push(Global {
        data: GlobalData::Bytes(b"hi\0".to_vec()),
        origin: None,
    });
    module.globals.push(Global {
        data: GlobalData::Symbol(GlobalSymbol {
            name: "sel_make".into(),
            ty: sel_ty,
            linkage: Linkage::Internal,
            thread_local: false,
            align: None,
            init: vec![
                GlobalItem::Address(GlobalRef::Global(0)),
                GlobalItem::I32(42),
            ],
        }),
        origin: None,
    });
    module.globals.push(Global {
        data: GlobalData::Symbol(GlobalSymbol {
            name: "weak_table".into(),
            ty: table_ty,
            linkage: Linkage::Weak,
            thread_local: false,
            align: None,
            init: vec![
                GlobalItem::Address(GlobalRef::Function(0)),
                GlobalItem::I32(7),
                GlobalItem::I64(0),
            ],
        }),
        origin: None,
    });
    module.globals.push(Global {
        data: GlobalData::Symbol(GlobalSymbol {
            name: "peer".into(),
            ty: sel_ty,
            linkage: Linkage::External,
            thread_local: false,
            align: None,
            init: vec![GlobalItem::Zero, GlobalItem::I32(0)],
        }),
        origin: None,
    });

    let make = Function {
        external: None,
        linkage: tuir::Linkage::External,
        name: "CL_Meta$CM_make$A_0".into(),
        signature: FunctionType {
            params: vec![],
            result: i32_ty,
            result_ownership: tuir::ResultOwnership::Unspecified,
            variadic: false,
        },
        params: vec![],
        blocks: vec![Block {
            name: "entry".into(),
            params: vec![],
            instructions: vec![],
            terminator: Some(Terminator::Return(Some(Operand::I32(5)))),
            origin: None,
            terminator_origin: None,
        }],
        origin: None,
    };

    let sel_addr = module.add_value(Value {
        ty: ptr_sel,
        kind: ValueKind::Instruction {
            function: 1,
            block: 0,
            index: 0,
        },
        origin: None,
    });
    let ptr_i32 = module.add_type(Type::Pointer(i32_ty));
    let hash_addr = module.add_value(Value {
        ty: ptr_i32,
        kind: ValueKind::Instruction {
            function: 1,
            block: 0,
            index: 1,
        },
        origin: None,
    });
    let hash = module.add_value(Value {
        ty: i32_ty,
        kind: ValueKind::Instruction {
            function: 1,
            block: 0,
            index: 2,
        },
        origin: None,
    });
    let table_addr = module.add_value(Value {
        ty: ptr_table,
        kind: ValueKind::Instruction {
            function: 1,
            block: 0,
            index: 3,
        },
        origin: None,
    });
    let ptr_make = module.add_type(Type::Pointer(make_ty));
    let make_addr = module.add_value(Value {
        ty: ptr_make,
        kind: ValueKind::Instruction {
            function: 1,
            block: 0,
            index: 4,
        },
        origin: None,
    });
    let make_fn = module.add_value(Value {
        ty: make_ty,
        kind: ValueKind::Instruction {
            function: 1,
            block: 0,
            index: 5,
        },
        origin: None,
    });
    let made = module.add_value(Value {
        ty: i32_ty,
        kind: ValueKind::Instruction {
            function: 1,
            block: 0,
            index: 6,
        },
        origin: None,
    });
    let total = module.add_value(Value {
        ty: i32_ty,
        kind: ValueKind::Instruction {
            function: 1,
            block: 0,
            index: 7,
        },
        origin: None,
    });
    assert_eq!(void_ty, 0);

    let main = Function {
        external: None,
        linkage: tuir::Linkage::External,
        name: "main".into(),
        signature: FunctionType {
            params: vec![],
            result: i32_ty,
            result_ownership: tuir::ResultOwnership::Unspecified,
            variadic: false,
        },
        params: vec![],
        blocks: vec![Block {
            name: "entry".into(),
            params: vec![],
            instructions: vec![
                Instruction::GlobalAddress {
                    result: sel_addr,
                    global: 1,
                    origin: None,
                },
                Instruction::FieldAddress {
                    result: hash_addr,
                    base: Operand::Value(sel_addr),
                    field: 1,
                    origin: None,
                },
                Instruction::Load {
                    volatile: false,
                    result: hash,
                    address: Operand::Value(hash_addr),
                    origin: None,
                },
                Instruction::GlobalAddress {
                    result: table_addr,
                    global: 2,
                    origin: None,
                },
                Instruction::FieldAddress {
                    result: make_addr,
                    base: Operand::Value(table_addr),
                    field: 0,
                    origin: None,
                },
                Instruction::Load {
                    volatile: false,
                    result: make_fn,
                    address: Operand::Value(make_addr),
                    origin: None,
                },
                Instruction::CallIndirect {
                    result: Some(made),
                    callee: Operand::Value(make_fn),
                    args: vec![],
                    origin: None,
                },
                Instruction::Add {
                    result: total,
                    lhs: Operand::Value(hash),
                    rhs: Operand::Value(made),
                    origin: None,
                },
            ],
            terminator: Some(Terminator::Return(Some(Operand::Value(total)))),
            origin: None,
            terminator_origin: None,
        }],
        origin: None,
    };
    module.functions.push(make);
    module.functions.push(main);
    module
}

#[test]
fn symbol_globals_emit_quoted_symbols_and_relocations() {
    let module = fixture();
    let ir = tuzo_llvm_backend::emit_llvm_ir(&module, None).unwrap();
    assert!(ir.contains("@\"CL_Meta$CM_make$A_0\""), "{ir}");
    assert!(ir.contains("internal global %t5"), "{ir}");
    assert!(ir.contains("weak global %t8"), "{ir}");
    assert!(ir.contains("ptr @.g0"), "{ir}");
    assert!(ir.contains("ptr @\"CL_Meta$CM_make$A_0\""), "{ir}");
    assert!(
        ir.contains("getelementptr inbounds %t8, ptr @weak_table"),
        "{ir}"
    );
}

#[test]
fn nested_global_array_constants_include_each_row_type() {
    let mut module = Module::new("nested_globals");
    let i32_ty = module.add_type(Type::I32);
    let row = module.add_type(Type::Array {
        element: i32_ty,
        length: 2,
    });
    let matrix = module.add_type(Type::Array {
        element: row,
        length: 3,
    });
    module.globals.push(Global {
        data: GlobalData::Symbol(GlobalSymbol {
            name: "matrix".into(),
            ty: matrix,
            linkage: Linkage::Internal,
            thread_local: false,
            align: None,
            init: vec![
                GlobalItem::Aggregate(vec![GlobalItem::I32(1), GlobalItem::I32(2)]),
                GlobalItem::Zero,
                GlobalItem::Aggregate(vec![GlobalItem::I32(3), GlobalItem::Zero]),
            ],
        }),
        origin: None,
    });

    let ir = tuzo_llvm_backend::emit_llvm_ir(&module, None).unwrap();
    assert!(
        ir.contains(concat!(
            "@matrix = internal global [3 x [2 x i32]] ",
            "[[2 x i32] [i32 1, i32 2], [2 x i32] zeroinitializer, [2 x i32] [i32 3, i32 0]]"
        )),
        "{ir}"
    );
}

#[test]
fn llvm_symbol_globals_execute() {
    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    let available = std::process::Command::new(&compiler)
        .arg("--version")
        .output();
    if matches!(&available, Err(error) if error.kind() == std::io::ErrorKind::NotFound) {
        eprintln!("skipping backend execution test: clang is unavailable");
        return;
    }
    assert!(available.unwrap().status.success());
    let module = fixture();
    let ir = tuzo_llvm_backend::emit_llvm_ir(&module, None).unwrap();
    let dir = std::env::temp_dir().join(format!("tuir-symbol-globals-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("metadata.ll");
    std::fs::write(&path, ir).unwrap();
    let executable = dir.join("metadata");
    let compiled = std::process::Command::new(&compiler)
        .arg(&path)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        compiled.status.success(),
        "{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let result = std::process::Command::new(&executable).output().unwrap();
    // main returns hash(42) + CL_Meta$CM_make$A_0()(5)
    assert_eq!(result.status.code(), Some(47));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn llvm_arc_fields_match_clang_reference() {
    use std::{fs, process::Command};

    let compiler = std::env::var("TUZO_TEST_CLANG").unwrap_or_else(|_| "clang".into());
    match Command::new(&compiler).arg("--version").output() {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        result => assert!(result.unwrap().status.success()),
    }
    let input = r#"tuir 0.16
module "arc-field"
types {
  type %t0 = void
  type %t1 = i32
  type %t2 = struct "@class Child" { "id": %t1, "refs": %t1 }
  type %t3 = ptr<%t2>
  type %t4 = ptr<%t3>
  type %t5 = struct "@class Owner" { "child": %t3 }
  type %t6 = ptr<%t5>
}
declare @f0 "make_child" () -> %t3 external "c" "make_child" "c"
declare @f1 "exercise" (%t6) -> %t0
function @f1 "exercise" (%v0: %t6) -> %t0 {
  block ^b0 {
    %v1 = field.address %v0, 0
    %v2 = load %v1
    arc.field.replace_borrowed %v1, %v2
    %v3 = call @f0()
    arc.acquire %v3
    arc.field.replace_owned %v1, %v3
    %v4 = null.ptr %t3
    arc.field.replace_borrowed %v1, %v4
    %v5 = call @f0()
    arc.acquire %v5
    arc.field.replace_owned %v1, %v5
    arc.field.drop %v1
    arc.field.drop %v1
    return
  }
}
"#;
    let reference = r#"
#include <assert.h>
#include <stdio.h>

struct Child { int id, refs; };
struct Owner { struct Child *child; };
static struct Child first = {1, 1}, second = {2, 0};
static struct Owner owner = {&first};

struct Child *make_child(void) {
    assert(second.refs == 0);
    second.refs = 1;
    return &second;
}

struct Child *tuzo_retain(struct Child *child) {
    if (child) {
        assert(child->refs > 0);
        ++child->refs;
    }
    printf("retain %d\n", child ? child->id : 0);
    return child;
}

void tuzo_release(struct Child *child) {
    if (child) {
        assert(child->refs > 0);
        --child->refs;
    }
    printf("release %d; field %d\n", child ? child->id : 0,
           owner.child ? owner.child->id : 0);
}

#ifdef REFERENCE
static void set_owned(struct Owner *object, struct Child *next) {
    struct Child *previous = object->child;
    object->child = next;
    tuzo_release(previous);
}

static void exercise(struct Owner *object) {
    set_owned(object, tuzo_retain(object->child));
    set_owned(object, make_child());
    set_owned(object, tuzo_retain(NULL));
    set_owned(object, make_child());
    set_owned(object, NULL);
    set_owned(object, NULL);
}
#else
extern void exercise(struct Owner *);
#endif

int main(void) {
    exercise(&owner);
    assert(owner.child == NULL && first.refs == 0 && second.refs == 0);
    return 0;
}
"#;
    let module = tuir::parse_text(input).unwrap().module;
    let ir = tuzo_llvm_backend::emit_llvm_ir(&module, None).unwrap();
    let dir = std::env::temp_dir().join(format!("tuir-arc-fields-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("arc.ll"), ir).unwrap();
    fs::write(dir.join("reference.c"), reference).unwrap();

    let compile_and_run = |input: &str, output: &str| {
        let compiled = Command::new(&compiler)
            .current_dir(&dir)
            .args(["-O2", "reference.c", input, "-o", output])
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let result = Command::new(dir.join(output)).output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        result.stdout
    };
    let expected = compile_and_run("-DREFERENCE", "oracle");
    let actual = compile_and_run("arc.ll", "actual");
    assert_eq!(
        String::from_utf8(actual).unwrap(),
        String::from_utf8(expected).unwrap()
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c_backend_rejects_symbol_globals() {
    let module = fixture();
    let error = c_backend::emit_c(&module).unwrap_err();
    assert!(error.contains("relocatable symbol globals"), "{error}");
}
