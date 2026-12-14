use std::fmt::Write;
use tuir::{Instruction, Module, Operand, Terminator, Type, ValueKind};

pub fn emit_c(module: &Module) -> Result<String, String> {
    module.verify().map_err(format_errors)?;
    if !module.constructors.is_empty() || !module.destructors.is_empty() {
        return Err("C backend does not support GNU constructor and destructor functions".into());
    }
    if module
        .values
        .iter()
        .any(|v| matches!(v.kind, ValueKind::Parameter { noalias: true, .. }))
    {
        return Err("C backend does not support noalias parameters".into());
    }
    if module.globals.iter().any(|g| g.cfstring_type().is_some()) {
        return Err("C backend does not support CFSTR (TUIR C5d)".into());
    }
    if module.types.contains(&Type::VaList) {
        return Err("C backend does not support va_list (TUIR C4c)".into());
    }
    if module.types.iter().any(|ty| matches!(ty, Type::Atomic(_)))
        || module.functions.iter().flat_map(|f| &f.blocks).any(|b| {
            b.instructions.iter().any(|instruction| {
                matches!(
                    instruction,
                    Instruction::AtomicInit { .. }
                        | Instruction::AtomicLoad { .. }
                        | Instruction::AtomicStore { .. }
                        | Instruction::AtomicRmw { .. }
                        | Instruction::AtomicFence { .. }
                        | Instruction::AtomicCmpXchg { .. }
                )
            })
        })
    {
        return Err("C backend does not support atomic types or instructions (TUIR C5c)".into());
    }
    if module
        .globals
        .iter()
        .any(|global| global.symbol().is_some() || global.extern_symbol().is_some())
    {
        return Err("C backend does not support relocatable symbol globals".into());
    }
    if module
        .functions
        .iter()
        .any(|function| function.linkage == tuir::Linkage::Internal)
    {
        return Err("C backend does not support internal function definitions (TUIR C5b)".into());
    }
    if module
        .functions
        .iter()
        .any(|function| function.linkage == tuir::Linkage::Weak)
    {
        return Err("C backend does not support weak function linkage".into());
    }
    if module.types.iter().any(|ty| matches!(ty, Type::Block(_)))
        || module.functions.iter().flat_map(|f| &f.blocks).any(|b| !b.params.is_empty())
        || module.functions.iter().flat_map(|f| &f.blocks).any(|b| {
            matches!(b.terminator, Some(Terminator::Branch { ref then_args, ref else_args, .. }) if !then_args.is_empty() || !else_args.is_empty())
                || matches!(b.terminator, Some(Terminator::Jump { ref args, .. }) if !args.is_empty())
        })
    {
        return Err("C backend does not support block parameters or Block types".into());
    }
    if module
        .functions
        .iter()
        .any(|function| function.signature.variadic)
    {
        return Err("C backend does not support variadic functions".into());
    }
    let mut out = String::new();
    writeln!(out, "#include <stdbool.h>\n#include <stdint.h>").unwrap();
    for function in &module.functions {
        if !valid_identifier(&function.link_name()) {
            return Err(format!(
                "unsupported C function name `{}`",
                function.link_name()
            ));
        }
        let params = function
            .signature
            .params
            .iter()
            .map(|ty| c_type(module, *ty))
            .collect::<Result<Vec<_>, _>>()?;
        writeln!(
            out,
            "{} {}({});",
            c_type(module, function.signature.result)?,
            function.link_name(),
            if params.is_empty() {
                "void".into()
            } else {
                params.join(", ")
            }
        )
        .unwrap();
    }
    for (function_id, function) in module.functions.iter().enumerate() {
        if function.external.is_some() {
            continue;
        }
        if !valid_identifier(&function.link_name()) {
            return Err(format!(
                "unsupported C function name `{}`",
                function.link_name()
            ));
        }
        write!(
            out,
            "{} {}(",
            c_type(module, function.signature.result)?,
            function.link_name()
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
                result,
                element,
                align,
                ..
            } = instruction
            {
                if align.is_some() {
                    return Err("explicit stack alignment requires the TUIR LLVM backend".into());
                }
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
                    Instruction::StackSave { .. }
                    | Instruction::StackRestore { .. }
                    | Instruction::ArrayAlloca { .. } => {
                        return Err("dynamic stack operations require the TUIR LLVM backend".into());
                    }
                    Instruction::IntConvert {
                        result,
                        value,
                        target,
                        ..
                    } => {
                        writeln!(
                            out,
                            "  v{result} = ({})({});",
                            c_type(module, *target)?,
                            operand(value)
                        )
                        .unwrap();
                    }
                    Instruction::Load { volatile: true, .. }
                    | Instruction::Store { volatile: true, .. } => {
                        return Err(
                            "volatile memory operations require the TUIR LLVM backend".into()
                        );
                    }
                    Instruction::Load {
                        result, address, ..
                    } => writeln!(out, "  v{result} = *{};", operand(address)).unwrap(),
                    Instruction::ArcLocal { .. } | Instruction::ArcSlot { .. } => {
                        return Err("local ARC requires the TUIR LLVM backend".into())
                    }
                    Instruction::ArcField { .. } => {
                        return Err("field ARC requires the TUIR LLVM backend".into());
                    }
                    Instruction::Store { address, value, .. } => {
                        writeln!(out, "  *{} = {};", operand(address), operand(value)).unwrap()
                    }
                    Instruction::IntConst { .. }
                    | Instruction::FloatConst { .. }
                    | Instruction::CheckedInt { .. }
                    | Instruction::IntBin { .. }
                    | Instruction::IntUn { .. }
                    | Instruction::IntCmp { .. }
                    | Instruction::FloatBin { .. }
                    | Instruction::FloatNeg { .. }
                    | Instruction::FloatCmp { .. }
                    | Instruction::FpConvert { .. }
                    | Instruction::IntToFloat { .. }
                    | Instruction::FloatToInt { .. }
                    | Instruction::FloatToBool { .. }
                    | Instruction::SizeOf { .. }
                    | Instruction::AlignOf { .. } => {
                        return Err("C backend does not support C1 scalar instructions".into())
                    }
                    Instruction::GlobalAddress { .. } => {
                        return Err("C backend does not support global addresses".into())
                    }
                    Instruction::FieldAddress { .. } => {
                        return Err("C backend does not support struct field addresses".into())
                    }
                    Instruction::ArrayDecay { .. } => {
                        return Err("C backend does not support array decay".into())
                    }
                    Instruction::BitfieldLoad { .. } | Instruction::BitfieldStore { .. } => {
                        return Err("C backend does not support bit-field access".into())
                    }
                    Instruction::NullPointer { .. } => {
                        return Err("C backend does not support null pointer constants".into())
                    }
                    Instruction::PtrCast { .. } | Instruction::PtrIntCast { .. } => {
                        return Err("C backend does not support pointer casts".into())
                    }
                    Instruction::PtrOffset { .. } => {
                        return Err("C backend does not support pointer arithmetic".into())
                    }
                    Instruction::CallBlock { .. } => {
                        return Err("C backend does not support Block calls".into())
                    }
                    Instruction::FnAddress { .. } => {
                        return Err("C backend does not support function addresses".into())
                    }
                    Instruction::CallIndirect { .. } => {
                        return Err("C backend does not support indirect calls".into())
                    }
                    Instruction::InlineAsm { .. } => {
                        return Err("C backend does not support TUIR inline assembly".into())
                    }
                    Instruction::VaStart { .. }
                    | Instruction::VaArg { .. }
                    | Instruction::VaCopy { .. }
                    | Instruction::VaEnd { .. } => {
                        return Err(
                            "C backend does not support va_list instructions (TUIR C4c)".into()
                        )
                    }
                    Instruction::AtomicInit { .. }
                    | Instruction::AtomicLoad { .. }
                    | Instruction::AtomicStore { .. }
                    | Instruction::AtomicRmw { .. }
                    | Instruction::AtomicFence { .. }
                    | Instruction::AtomicCmpXchg { .. } => {
                        return Err(
                            "C backend does not support atomic types or instructions (TUIR C5c)"
                                .into(),
                        )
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
                            writeln!(out, "  v{result} = {}({args});", target.link_name()).unwrap();
                        } else {
                            writeln!(out, "  {}({args});", target.link_name()).unwrap();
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
                Terminator::AsmGoto { .. } => {
                    return Err("C backend does not support TUIR asm goto".into())
                }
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
        Some(Type::Struct { .. }) => Err("C backend does not support struct types".into()),
        Some(Type::Array { .. }) => Err("C backend does not support array types".into()),
        Some(Type::Pointer(inner)) => Ok(match module.types.get(*inner) {
            Some(Type::Void) => "void *",
            Some(Type::I8) => "int8_t *",
            Some(Type::I32) => "int32_t *",
            Some(Type::Bool) => "bool *",
            _ => return Err("C backend does not support this pointer type".into()),
        }),
        Some(
            ty @ (Type::CChar
            | Type::CSChar
            | Type::CUChar
            | Type::CShort
            | Type::CUShort
            | Type::CInt
            | Type::CUInt
            | Type::CLong
            | Type::CULong
            | Type::CLongLong
            | Type::CULongLong
            | Type::CFloat
            | Type::CDouble
            | Type::CLongDouble),
        ) => Err(format!(
            "C backend does not support C1 type `{}`",
            ty.text_name()
        )),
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
