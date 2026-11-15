use tuir::{Block, Function, FunctionType, Instruction, Module, Operand, SourceOrigin, Terminator, Type, Value, ValueKind};

fn fixture() -> Module {
    let mut module = Module::new("choose");
    let i32_ty = module.add_type(Type::I32);
    let bool_ty = module.add_type(Type::Bool);
    let ptr_i32 = module.add_type(Type::Pointer(i32_ty));
    let params = [i32_ty, i32_ty];
    let mut values = Vec::new();
    for index in 0..2 {
        values.push(module.add_value(Value { ty: i32_ty, kind: ValueKind::Parameter { function: 0, index }, origin: Some(SourceOrigin::new("choose.tuzo", 1, (index + 1) as u32)) }));
    }
    let ptr = module.add_value(Value { ty: ptr_i32, kind: ValueKind::Instruction { function: 0, block: 0, index: 0 }, origin: None });
    let loaded = module.add_value(Value { ty: i32_ty, kind: ValueKind::Instruction { function: 0, block: 0, index: 2 }, origin: None });
    let sum = module.add_value(Value { ty: i32_ty, kind: ValueKind::Instruction { function: 0, block: 0, index: 3 }, origin: None });
    let cond = module.add_value(Value { ty: bool_ty, kind: ValueKind::Instruction { function: 0, block: 0, index: 4 }, origin: None });
    module.functions.push(Function {
        name: "choose".into(), signature: FunctionType { params: params.to_vec(), result: i32_ty }, params: values.clone(),
        blocks: vec![
            Block { name: "entry".into(), params: vec![], instructions: vec![
                Instruction::Alloca { result: ptr, element: i32_ty, origin: None },
                Instruction::Store { address: Operand::Value(ptr), value: Operand::Value(values[0]), origin: None },
                Instruction::Load { result: loaded, address: Operand::Value(ptr), origin: None },
                Instruction::Add { result: sum, lhs: Operand::Value(loaded), rhs: Operand::Value(values[1]), origin: None },
                Instruction::CompareLt { result: cond, lhs: Operand::Value(sum), rhs: Operand::I32(10), origin: None },
            ], terminator: Some(Terminator::Branch { condition: Operand::Value(cond), then_block: 1, then_args: vec![], else_block: 2, else_args: vec![] }), origin: None, terminator_origin: None },
            Block { name: "small".into(), params: vec![], instructions: vec![], terminator: Some(Terminator::Return(Some(Operand::Value(sum)))), origin: None, terminator_origin: None },
            Block { name: "large".into(), params: vec![], instructions: vec![], terminator: Some(Terminator::Return(Some(Operand::I32(10)))), origin: None, terminator_origin: None },
        ], origin: None,
    });
    module
}

#[test]
fn shared_scalar_fixture_emits_to_c_and_llvm_and_roundtrips() {
    let module = fixture();
    assert!(module.verify().is_ok(), "{:?}", module.verify());
    let text = tuir::print_text(&module, Some("x86_64-unknown-linux-gnu")).unwrap();
    let parsed = tuir::parse_text(&text).unwrap().module;
    assert!(parsed.verify().is_ok());
    assert!(parsed.dump().contains("cmp.slt"));
    assert!(parsed.dump().contains("alloca i32"));
    let c = tuzo_c_backend::emit_c(&module).unwrap();
    assert!(c.contains("int32_t choose"));
    assert!(c.contains("goto bb1"));
}
