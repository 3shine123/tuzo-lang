use std::fmt::Write;
use tuir::{Instruction, Module, Operand, Terminator, Type, ValueKind};

pub fn emit_c(module: &Module) -> Result<String, String> {
    module.verify().map_err(format_errors)?;
    if module.types.iter().any(|ty| matches!(ty, Type::Block(_)))
        || module.functions.iter().flat_map(|f| &f.blocks).any(|b| !b.params.is_empty())
        || module.functions.iter().flat_map(|f| &f.blocks).any(|b| {
            matches!(b.terminator, Some(Terminator::Branch { ref then_args, ref else_args, .. }) if !then_args.is_empty() || !else_args.is_empty())
                || matches!(b.terminator, Some(Terminator::Jump { ref args, .. }) if !args.is_empty())
        })
    {
        return Err("C backend does not support block parameters or Block types".into());
    }
    let mut out = String::new();
    writeln!(out, "#include <stdbool.h>\n#include <stdint.h>").unwrap();
    for (function_id, function) in module.functions.iter().enumerate() {
        if !valid_identifier(&function.name) {
            return Err(format!("unsupported C function name `{}`", function.name));
        }
        write!(
            out,
            "{} {}(",
            c_type(module, function.signature.result)?,
            function.name
        )
        .unwrap();
        for (index, ty) in function.signature.params.iter().enumerate() {
            if index > 0 {
                out.push_str(", ");
            }
            write!(out, "{} v{}", c_type(module, *ty)?, function.params[index]).unwrap();
        }
        if function.params.is_empty() {
            out.push_str("void");
        }
        out.push_str(") {\n");
        for (id, value) in module.values.iter().enumerate() {
            if matches!(value.kind, ValueKind::Instruction { function: owner, .. } if owner == function_id)
                && !function
                    .blocks
                    .iter()
                    .flat_map(|block| &block.instructions)
                    .any(|inst| matches!(inst, Instruction::Alloca { result, .. } if *result == id))
            {
                writeln!(out, "  {} v{id};", c_type(module, value.ty)?).unwrap();
            }
        }
        for instruction in function.blocks.iter().flat_map(|block| &block.instructions) {
            if let Instruction::Alloca {
                result, element, ..
            } = instruction
            {
                writeln!(
                    out,
                    "  {} slot{result};\n  {} *v{result};",
                    c_type(module, *element)?,
                    c_type(module, *element)?
                )
                .unwrap();
            }
        }
        for (block_id, block) in function.blocks.iter().enumerate() {
            writeln!(out, "bb{block_id}:").unwrap();
            for instruction in &block.instructions {
                match instruction {
                    Instruction::Add {
                        result, lhs, rhs, ..
                    } => {
                        writeln!(out, "  v{result} = {} + {};", operand(lhs), operand(rhs)).unwrap()
                    }
                    Instruction::Sub {
                        result, lhs, rhs, ..
                    } => {
                        writeln!(out, "  v{result} = {} - {};", operand(lhs), operand(rhs)).unwrap()
                    }
                    Instruction::Mul {
                        result, lhs, rhs, ..
                    } => {
                        writeln!(out, "  v{result} = {} * {};", operand(lhs), operand(rhs)).unwrap()
                    }
                    Instruction::CompareEq {
                        result, lhs, rhs, ..
                    } => writeln!(out, "  v{result} = {} == {};", operand(lhs), operand(rhs))
                        .unwrap(),
                    Instruction::CompareLt {
                        result, lhs, rhs, ..
                    } => {
                        writeln!(out, "  v{result} = {} < {};", operand(lhs), operand(rhs)).unwrap()
                    }
                    Instruction::Alloca { result, .. } => {
                        writeln!(out, "  v{result} = &slot{result};").unwrap()
                    }
                    Instruction::Load {
                        result, address, ..
                    } => writeln!(out, "  v{result} = *{};", operand(address)).unwrap(),
                    Instruction::Store { address, value, .. } => {
                        writeln!(out, "  *{} = {};", operand(address), operand(value)).unwrap()
                    }
                    Instruction::CallBlock { .. } => {
                        return Err("C backend does not support Block calls".into())
                    }
                    Instruction::Call {
                        result,
                        function: callee,
                        args,
                        ..
                    } => {
                        let target = &module.functions[*callee];
                        let args = args.iter().map(operand).collect::<Vec<_>>().join(", ");
                        if let Some(result) = result {
                            writeln!(out, "  v{result} = {}({args});", target.name).unwrap();
                        } else {
                            writeln!(out, "  {}({args});", target.name).unwrap();
                        }
                    }
                }
            }
            match block.terminator.as_ref().unwrap() {
                Terminator::Return(Some(value)) => {
                    writeln!(out, "  return {};", operand(value)).unwrap()
                }
                Terminator::Return(None) => out.push_str("  return;\n"),
                Terminator::Jump { target, .. } => writeln!(out, "  goto bb{target};").unwrap(),
                Terminator::Branch {
                    condition,
                    then_block,
                    else_block,
                    ..
                } => writeln!(
                    out,
                    "  if ({}) goto bb{then_block}; else goto bb{else_block};",
                    operand(condition)
                )
                .unwrap(),
                Terminator::Unreachable => out.push_str("  __builtin_unreachable();\n"),
            }
        }
        out.push_str("}\n");
    }
    Ok(out)
}

fn format_errors(errors: Vec<tuir::VerifyError>) -> String {
    errors
        .into_iter()
        .map(|e| e.to_string())
        .collect::<Vec<_>>()
        .join("; ")
}
fn c_type(module: &Module, ty: usize) -> Result<&'static str, String> {
    match module.types.get(ty) {
        Some(Type::Void) => Ok("void"),
        Some(Type::I32) => Ok("int32_t"),
        Some(Type::Bool) => Ok("bool"),
        _ => Err("unsupported C backend type".into()),
    }
}
fn operand(value: &Operand) -> String {
    match value {
        Operand::Value(id) => format!("v{id}"),
        Operand::I32(value) => value.to_string(),
        Operand::Bool(value) => value.to_string(),
    }
}
fn valid_identifier(value: &str) -> bool {
    let mut chars = value.chars();
    chars
        .next()
        .is_some_and(|c| c == '_' || c.is_ascii_alphabetic())
        && chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
}
