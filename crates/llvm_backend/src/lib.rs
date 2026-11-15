use std::fmt::Write;
use tuir::{Instruction, Module, Operand, Terminator, Type};

pub fn emit_llvm_ir(module: &Module, target_triple: Option<&str>) -> Result<String, String> {
    module.verify().map_err(|errors| {
        errors
            .into_iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("; ")
    })?;
    if module.types.iter().any(|ty| matches!(ty, Type::Block(_)))
        || module.functions.iter().flat_map(|f| &f.blocks).any(|b| !b.params.is_empty())
        || module.functions.iter().flat_map(|f| &f.blocks).any(|b| matches!(b.terminator, Some(Terminator::Branch { ref then_args, ref else_args, .. }) if !then_args.is_empty() || !else_args.is_empty()) || matches!(b.terminator, Some(Terminator::Jump { ref args, .. }) if !args.is_empty())) {
        return Err("LLVM textual backend currently supports only i32 and bool scalar values".into());
    }
    let mut out = String::new();
    if let Some(triple) = target_triple {
        writeln!(out, "target triple = \"{triple}\"\n").unwrap();
    }
    for function in &module.functions {
        if !valid_identifier(&function.name) {
            return Err(format!(
                "unsupported LLVM function name `{}`",
                function.name
            ));
        }
        write!(
            out,
            "define {} @{}(",
            ty(module, function.signature.result)?,
            function.name
        )
        .unwrap();
        for (index, value) in function.params.iter().enumerate() {
            if index > 0 {
                out.push_str(", ");
            }
            write!(out, "{} %v{value}", ty(module, module.values[*value].ty)?).unwrap();
        }
        out.push_str(") {\n");
        for (block_id, block) in function.blocks.iter().enumerate() {
            writeln!(out, "bb{block_id}:").unwrap();
            for instruction in &block.instructions {
                match instruction {
                    Instruction::Add {
                        result, lhs, rhs, ..
                    } => writeln!(
                        out,
                        "  %v{result} = add i32 {}, {}",
                        operand(lhs),
                        operand(rhs)
                    )
                    .unwrap(),
                    Instruction::Sub {
                        result, lhs, rhs, ..
                    } => writeln!(
                        out,
                        "  %v{result} = sub i32 {}, {}",
                        operand(lhs),
                        operand(rhs)
                    )
                    .unwrap(),
                    Instruction::Mul {
                        result, lhs, rhs, ..
                    } => writeln!(
                        out,
                        "  %v{result} = mul i32 {}, {}",
                        operand(lhs),
                        operand(rhs)
                    )
                    .unwrap(),
                    Instruction::CompareEq {
                        result, lhs, rhs, ..
                    } => writeln!(
                        out,
                        "  %v{result} = icmp eq {} {}, {}",
                        ty(
                            module,
                            module.operand_type(lhs).ok_or("unknown comparison type")?
                        )?,
                        operand(lhs),
                        operand(rhs)
                    )
                    .unwrap(),
                    Instruction::CompareLt {
                        result, lhs, rhs, ..
                    } => writeln!(
                        out,
                        "  %v{result} = icmp slt i32 {}, {}",
                        operand(lhs),
                        operand(rhs)
                    )
                    .unwrap(),
                    Instruction::Alloca {
                        result, element, ..
                    } => {
                        writeln!(out, "  %v{result} = alloca {}", ty(module, *element)?).unwrap();
                    }
                    Instruction::Load {
                        result, address, ..
                    } => {
                        let ptr_ty = module
                            .operand_type(address)
                            .ok_or("unknown load address type")?;
                        let Some(Type::Pointer(element)) = module.types.get(ptr_ty) else {
                            return Err("load address is not a pointer".into());
                        };
                        writeln!(
                            out,
                            "  %v{result} = load {}, ptr {}",
                            ty(module, *element)?,
                            operand(address)
                        )
                        .unwrap();
                    }
                    Instruction::Store { address, value, .. } => {
                        let value_ty = module
                            .operand_type(value)
                            .ok_or("unknown store value type")?;
                        writeln!(
                            out,
                            "  store {} {}, ptr {}",
                            ty(module, value_ty)?,
                            operand(value),
                            operand(address)
                        )
                        .unwrap();
                    }
                    Instruction::Call {
                        result,
                        function: callee,
                        args,
                        ..
                    } => {
                        let target = &module.functions[*callee];
                        let args = args
                            .iter()
                            .enumerate()
                            .map(|(i, arg)| {
                                Ok(format!(
                                    "{} {}",
                                    ty(module, target.signature.params[i])?,
                                    operand(arg)
                                ))
                            })
                            .collect::<Result<Vec<_>, String>>()?
                            .join(", ");
                        if let Some(result) = result {
                            writeln!(
                                out,
                                "  %v{result} = call {} @{}({args})",
                                ty(module, target.signature.result)?,
                                target.name
                            )
                            .unwrap();
                        } else {
                            writeln!(
                                out,
                                "  call {} @{}({args})",
                                ty(module, target.signature.result)?,
                                target.name
                            )
                            .unwrap();
                        }
                    }
                    _ => {
                        return Err(
                            "LLVM backend opcode is not supported by this scalar backend".into(),
                        )
                    }
                }
            }
            match block.terminator.as_ref().unwrap() {
                Terminator::Return(Some(value)) => writeln!(
                    out,
                    "  ret {} {}",
                    ty(module, function.signature.result)?,
                    operand(value)
                )
                .unwrap(),
                Terminator::Return(None) => out.push_str("  ret void\n"),
                Terminator::Jump { target, .. } => writeln!(out, "  br label %bb{target}").unwrap(),
                Terminator::Branch {
                    condition,
                    then_block,
                    else_block,
                    ..
                } => writeln!(
                    out,
                    "  br i1 {}, label %bb{then_block}, label %bb{else_block}",
                    operand(condition)
                )
                .unwrap(),
                Terminator::Unreachable => out.push_str("  unreachable\n"),
            }
        }
        out.push_str("}\n\n");
    }
    Ok(out)
}

fn ty(module: &Module, id: usize) -> Result<&'static str, String> {
    match module.types.get(id) {
        Some(Type::Void) => Ok("void"),
        Some(Type::I32) => Ok("i32"),
        Some(Type::Bool) => Ok("i1"),
        _ => Err("unsupported LLVM backend type".into()),
    }
}
fn valid_identifier(value: &str) -> bool {
    let mut chars = value.chars();
    chars
        .next()
        .is_some_and(|c| c == '_' || c.is_ascii_alphabetic())
        && chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
}
fn operand(value: &Operand) -> String {
    match value {
        Operand::Value(id) => format!("%v{id}"),
        Operand::I32(value) => value.to_string(),
        Operand::Bool(value) => if *value { "true" } else { "false" }.into(),
    }
}
