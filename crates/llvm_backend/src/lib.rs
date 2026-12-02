use std::collections::HashMap;
use std::fmt::Write;
use tuir::{
    DataModel, FloatBinOp, FloatCmpOp, Function, FunctionType, GlobalData, GlobalItem, GlobalRef,
    Instruction, IntBinOp, IntUnOp, Module, Operand, Terminator, Type, ValueId,
};

pub fn emit_llvm_ir(module: &Module, target_triple: Option<&str>) -> Result<String, String> {
    module.verify().map_err(|errors| {
        errors
            .into_iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("; ")
    })?;
    let c1 = module.uses_c1();
    let variadic_definition = module
        .functions
        .iter()
        .any(|f| f.external.is_none() && f.signature.variadic);
    let uses_va_list = module.types.contains(&Type::VaList);
    let uses_va_instructions = module.functions.iter().flat_map(|f| &f.blocks).flat_map(|b| &b.instructions)
        .any(|instruction| matches!(instruction, Instruction::VaStart { .. } | Instruction::VaArg { .. } | Instruction::VaCopy { .. } | Instruction::VaEnd { .. }));
    let c4c = variadic_definition || uses_va_list || uses_va_instructions;
    if c4c && !target_triple.is_some_and(|triple| {
        triple.starts_with("arm64-apple-darwin") || triple.starts_with("aarch64-apple-darwin")
    }) {
        let feature = if variadic_definition { "variadic definitions" } else { "va_list operations and storage" };
        return Err(format!("{feature} require arm64-apple-darwin (TUIR C4c)"));
    }
    let target = match (c1 || c4c, target_triple) {
        (true, Some(triple)) => Some(Target::parse(triple)?),
        (true, None) => {
            return Err(
                "C1 modules need an explicit target; the host default is never used".into(),
            )
        }
        (false, _) => None,
    };
    if c1 {
        for function in &module.functions {
            if function.external.as_ref().is_none_or(|external| external.domain == "method") {
                continue;
            }
            let has_bool = function
                .signature
                .params
                .iter()
                .chain(std::iter::once(&function.signature.result))
                .any(|id| module.types.get(*id) == Some(&Type::Bool));
            if has_bool {
                return Err(
                    "extern _Bool parameters and results are outside C1's ABI contract".into(),
                );
            }
        }
    }
    let llvm_ty = |id: usize| ty(module, id, target.as_ref());
    let data_model = target
        .as_ref()
        .map(Target::data_model)
        .unwrap_or_else(DataModel::host);
    // The frozen C4b ABI exists only for Darwin arm64; other targets reject a
    // by-value aggregate signature instead of approximating it.
    let abi_enabled = target.as_ref().is_some_and(|target| target.arm64);
    if target.is_some()
        && !abi_enabled
        && module
            .functions
            .iter()
            .any(|function| signature_contains_aggregate(module, &function.signature))
    {
        return Err(
            "by-value aggregate signatures require arm64-apple-darwin (`tuir_spec.md` §8.22)"
                .into(),
        );
    }
    if module
        .functions
        .iter()
        .flat_map(|f| &f.blocks)
        .any(|b| !b.params.is_empty())
        || module.functions.iter().flat_map(|f| &f.blocks).any(|b| matches!(b.terminator, Some(Terminator::Branch { ref then_args, ref else_args, .. }) if !then_args.is_empty() || !else_args.is_empty()) || matches!(b.terminator, Some(Terminator::Jump { ref args, .. }) if !args.is_empty()))
    {
        return Err("LLVM textual backend does not support CFG block parameters".into());
    }
    let mut out = String::new();
    if let Some(triple) = target_triple {
        writeln!(out, "target triple = \"{triple}\"\n").unwrap();
    }
    for (id, ty_entry) in module.types.iter().enumerate() {
        if let Type::Struct { fields, .. } = ty_entry {
            if struct_is_custom(module, id, data_model) {
                let skeleton = struct_skeleton(module, id, data_model, target.as_ref())?;
                let body = skeleton.members.join(", ");
                if skeleton.packed {
                    writeln!(out, "%t{id} = type <{{ {body} }}>").unwrap();
                } else {
                    writeln!(out, "%t{id} = type {{ {body} }}").unwrap();
                }
            } else {
                let fields = fields
                    .iter()
                    .map(|field| llvm_ty(field.ty))
                    .collect::<Result<Vec<_>, _>>()?
                    .join(", ");
                writeln!(out, "%t{id} = type {{ {fields} }}").unwrap();
            }
        }
    }
    if uses_va_list {
        out.push_str("declare void @llvm.va_start(ptr)\ndeclare void @llvm.va_copy(ptr, ptr)\ndeclare void @llvm.va_end(ptr)\n\n");
    }
    if module.types.iter().any(|ty| matches!(ty, Type::Struct { .. })) {
        out.push('\n');
    }
    for (id, global) in module.globals.iter().enumerate() {
        match &global.data {
            GlobalData::Bytes(bytes) => {
                write!(
                    out,
                    "@.g{id} = private unnamed_addr constant [{} x i8] c\"",
                    bytes.len()
                )
                .unwrap();
                for byte in bytes {
                    write!(out, "\\{byte:02X}").unwrap();
                }
                out.push_str("\"\n");
            }
            GlobalData::Symbol(symbol) => {
                let linkage = match symbol.linkage {
                    tuir::Linkage::Internal => "internal ",
                    tuir::Linkage::External => "",
                    tuir::Linkage::Weak => "weak ",
                };
                let init = global_initializer(module, symbol, data_model, target.as_ref())?;
                let align = explicit_align(module, symbol.ty, data_model)
                    .map(|align| format!(", align {align}"))
                    .unwrap_or_default();
                writeln!(
                    out,
                    "@{} = {linkage}{}global {} {init}{align}",
                    llvm_symbol(&symbol.name)?,
                    if symbol.thread_local {
                        "thread_local "
                    } else {
                        ""
                    },
                    llvm_ty(symbol.ty)?
                )
                .unwrap();
            }
            GlobalData::Extern(symbol) => {
                writeln!(
                    out,
                    "@{} = external {}global {}",
                    llvm_symbol(&symbol.name)?,
                    if symbol.thread_local {
                        "thread_local "
                    } else {
                        ""
                    },
                    llvm_ty(symbol.ty)?
                )
                .unwrap();
            }
        }
    }
    if module.globals.iter().any(|global| match &global.data {
        GlobalData::Symbol(symbol) => symbol.thread_local,
        GlobalData::Extern(symbol) => symbol.thread_local,
        GlobalData::Bytes(_) => false,
    }) {
        out.push_str("declare ptr @llvm.threadlocal.address.p0(ptr)\n");
    }
    if !module.globals.is_empty() {
        out.push('\n');
    }
    for function in &module.functions {
        let abi = signature_abi(
            module,
            &function.signature,
            target.as_ref(),
            data_model,
            abi_enabled,
        )?;
        if let Some(symbol) = &function.external {
            let link = llvm_symbol(&symbol.link_name)?;
            let mut params: Vec<String> = Vec::new();
            if let ResultAbi::Sret { ty, align } = &abi.result {
                params.push(format!("ptr sret({ty}) align {align}"));
            }
            for (index, param) in function.signature.params.iter().enumerate() {
                params.push(match abi.params[index] {
                    ParamAbi::Plain => llvm_ty(*param)?,
                    ParamAbi::Aggregate(info) => info.class.param_ty(),
                });
            }
            let params = if function.signature.variadic {
                if params.is_empty() {
                    "...".to_string()
                } else {
                    format!("{}, ...", params.join(", "))
                }
            } else {
                params.join(", ")
            };
            writeln!(out, "declare {} @{link}({params})", abi.result.llvm_ty()).unwrap();
            continue;
        }
        let symbol = llvm_symbol(&function.name)?;
        let linkage = match function.linkage {
            tuir::Linkage::Internal => "internal ",
            tuir::Linkage::External => "",
            tuir::Linkage::Weak => "weak ",
        };
        write!(out, "define {linkage}{} @{symbol}(", abi.result.llvm_ty()).unwrap();
        let mut first_param = true;
        if let ResultAbi::Sret { ty, align } = &abi.result {
            write!(out, "ptr sret({ty}) align {align} %sret").unwrap();
            first_param = false;
        }
        for (index, value) in function.params.iter().enumerate() {
            if !first_param {
                out.push_str(", ");
            }
            first_param = false;
            match abi.params[index] {
                ParamAbi::Plain => {
                    write!(out, "{} %v{value}", llvm_ty(module.values[*value].ty)?).unwrap();
                }
                ParamAbi::Aggregate(info) => {
                    write!(out, "{} %a{value}", info.class.param_ty()).unwrap();
                }
            }
        }
        if function.signature.variadic {
            if !first_param {
                out.push_str(", ");
            }
            out.push_str("...");
        }
        out.push_str(") {\n");
        let fn_symbols = fn_symbols(module, function)?;
        let operand = |value: &Operand| operand(value, &fn_symbols);
        let mut call_block_seq = 0usize;
        let mut lowering_seq = 0usize;
        let abi_slots = abi_slot_declarations(
            module,
            function,
            &abi,
            target.as_ref(),
            data_model,
            abi_enabled,
        )?;
        for (block_id, block) in function.blocks.iter().enumerate() {
            writeln!(out, "bb{block_id}:").unwrap();
            if block_id == 0 {
                for instruction in function.blocks.iter().flat_map(|block| &block.instructions) {
                    if let Instruction::Alloca {
                        result, element, ..
                    } = instruction
                    {
                        let align = explicit_align(module, *element, data_model)
                            .map(|align| format!(", align {align}"))
                            .unwrap_or_default();
                        writeln!(
                            out,
                            "  %v{result} = alloca {}{align}",
                            llvm_ty(*element)?
                        )
                        .unwrap();
                    }
                }
                // Aggregate parameters arrive in their ABI form; rebuild the
                // TUIR value from a staging slot of the required capacity
                // (`tuir_spec.md` §8.22). Indirect parameters already point at
                // the caller's aligned copy.
                for (index, &value) in function.params.iter().enumerate() {
                    let ParamAbi::Aggregate(info) = &abi.params[index] else {
                        continue;
                    };
                    let aggregate_ty = llvm_ty(module.values[value].ty)?;
                    match info.class {
                        AggregateAbi::Indirect => {
                            writeln!(
                                out,
                                "  %v{value} = load {aggregate_ty}, ptr %a{value}, align {}",
                                info.align
                            )
                            .unwrap();
                        }
                        class => {
                            let class_ty = class.class_ty();
                            writeln!(
                                out,
                                "  %sp{value} = alloca {class_ty}, align {}",
                                info.align
                            )
                            .unwrap();
                            writeln!(
                                out,
                                "  store {class_ty} %a{value}, ptr %sp{value}, align {}",
                                info.align
                            )
                            .unwrap();
                            writeln!(
                                out,
                                "  %v{value} = load {aggregate_ty}, ptr %sp{value}, align {}",
                                info.align
                            )
                            .unwrap();
                        }
                    }
                }
                for slot in &abi_slots {
                    out.push_str(slot);
                    out.push('\n');
                }
            }
            for (instruction_index, instruction) in block.instructions.iter().enumerate() {
                match instruction {
                    Instruction::IntConst {
                        result,
                        ty: const_ty,
                        value,
                        ..
                    } => {
                        let parsed = tuir::parse_decimal_integer(value)
                            .ok_or_else(|| format!("invalid int.const `{value}`"))?;
                        let width = integer_width(module, *const_ty)
                            .ok_or("int.const requires an integer type")?;
                        let signed = match module.types.get(*const_ty) {
                            Some(Type::CChar) => true,
                            Some(ty) => ty.signed_integer().unwrap_or(false),
                            None => false,
                        };
                        let (low, high) = if signed {
                            let half = 1i128 << (width - 1);
                            (-half, half - 1)
                        } else {
                            (0, (1i128 << width) - 1)
                        };
                        if parsed < low || parsed > high {
                            return Err(format!(
                                "int.const {value} does not fit its {width}-bit type"
                            ));
                        }
                        writeln!(out, "  %v{result} = add {} {value}, 0", llvm_ty(*const_ty)?)
                            .unwrap();
                    }
                    Instruction::FloatConst {
                        result,
                        ty: const_ty,
                        value,
                        ..
                    } => {
                        let llvm = llvm_ty(*const_ty)?;
                        let literal = if matches!(module.types.get(*const_ty), Some(Type::CFloat))
                        {
                            let parsed: f32 = value
                                .parse()
                                .map_err(|_| format!("invalid float.const `{value}`"))?;
                            if !parsed.is_finite() {
                                return Err(format!("float.const {value} rounds to infinity"));
                            }
                            llvm_float_literal(parsed as f64)
                        } else {
                            let parsed: f64 = value
                                .parse()
                                .map_err(|_| format!("invalid float.const `{value}`"))?;
                            if !parsed.is_finite() {
                                return Err(format!("float.const {value} rounds to infinity"));
                            }
                            llvm_float_literal(parsed)
                        };
                        writeln!(out, "  %v{result} = fadd {llvm} {literal}, 0.0").unwrap();
                    }
                    Instruction::IntBin {
                        result,
                        op,
                        lhs,
                        rhs,
                        ty,
                        ..
                    } => {
                        let ty_id = ty
                            .or_else(|| module.operand_type_in(lhs, *ty))
                            .ok_or("int arithmetic needs a resolvable type")?;
                        let llvm = llvm_ty(ty_id)?;
                        let signed = module
                            .types
                            .get(ty_id)
                            .and_then(integer_signedness)
                            .unwrap_or(false);
                        let opcode = match op {
                            IntBinOp::Add => {
                                if signed {
                                    "add nsw"
                                } else {
                                    "add"
                                }
                            }
                            IntBinOp::Sub => {
                                if signed {
                                    "sub nsw"
                                } else {
                                    "sub"
                                }
                            }
                            IntBinOp::Mul => {
                                if signed {
                                    "mul nsw"
                                } else {
                                    "mul"
                                }
                            }
                            IntBinOp::Sdiv => "sdiv",
                            IntBinOp::Udiv => "udiv",
                            IntBinOp::Srem => "srem",
                            IntBinOp::Urem => "urem",
                            IntBinOp::Shl => "shl",
                            IntBinOp::Ashr => "ashr",
                            IntBinOp::Lshr => "lshr",
                            IntBinOp::And => "and",
                            IntBinOp::Or => "or",
                            IntBinOp::Xor => "xor",
                        };
                        writeln!(
                            out,
                            "  %v{result} = {opcode} {llvm} {}, {}",
                            operand(lhs),
                            operand(rhs)
                        )
                        .unwrap();
                    }
                    Instruction::IntUn {
                        result,
                        op,
                        value,
                        ty,
                        ..
                    } => {
                        let ty_id = ty
                            .or_else(|| module.operand_type_in(value, *ty))
                            .ok_or("int unary operation needs a resolvable type")?;
                        let llvm = llvm_ty(ty_id)?;
                        match op {
                            IntUnOp::Not => writeln!(
                                out,
                                "  %v{result} = xor {llvm} {}, -1",
                                operand(value)
                            )
                            .unwrap(),
                            IntUnOp::Neg => {
                                let signed = module
                                    .types
                                    .get(ty_id)
                                    .and_then(integer_signedness)
                                    .unwrap_or(false);
                                let opcode = if signed { "sub nsw" } else { "sub" };
                                writeln!(
                                    out,
                                    "  %v{result} = {opcode} {llvm} 0, {}",
                                    operand(value)
                                )
                                .unwrap();
                            }
                        }
                    }
                    Instruction::IntCmp {
                        result,
                        op,
                        lhs,
                        rhs,
                        ty,
                        ..
                    } => {
                        let ty_id = ty
                            .or_else(|| module.operand_type_in(lhs, *ty))
                            .ok_or("int comparison needs a resolvable type")?;
                        let predicate = op.opcode().trim_start_matches("cmp.");
                        writeln!(
                            out,
                            "  %v{result} = icmp {predicate} {} {}, {}",
                            llvm_ty(ty_id)?,
                            operand(lhs),
                            operand(rhs)
                        )
                        .unwrap();
                    }
                    Instruction::FloatBin {
                        result,
                        op,
                        lhs,
                        rhs,
                        ty,
                        ..
                    } => {
                        let ty_id = ty
                            .or_else(|| module.operand_type_in(lhs, *ty))
                            .ok_or("float arithmetic needs a resolvable type")?;
                        let opcode = match op {
                            FloatBinOp::Add => "fadd",
                            FloatBinOp::Sub => "fsub",
                            FloatBinOp::Mul => "fmul",
                            FloatBinOp::Div => "fdiv",
                        };
                        writeln!(
                            out,
                            "  %v{result} = {opcode} {} {}, {}",
                            llvm_ty(ty_id)?,
                            operand(lhs),
                            operand(rhs)
                        )
                        .unwrap();
                    }
                    Instruction::FloatNeg {
                        result,
                        value,
                        ty,
                        ..
                    } => {
                        let ty_id = ty
                            .or_else(|| module.operand_type_in(value, *ty))
                            .ok_or("fneg needs a resolvable type")?;
                        writeln!(
                            out,
                            "  %v{result} = fneg {} {}",
                            llvm_ty(ty_id)?,
                            operand(value)
                        )
                        .unwrap();
                    }
                    Instruction::FloatCmp {
                        result,
                        op,
                        lhs,
                        rhs,
                        ty,
                        ..
                    } => {
                        let ty_id = ty
                            .or_else(|| module.operand_type_in(lhs, *ty))
                            .ok_or("float comparison needs a resolvable type")?;
                        // C `!=` is true for NaN; ordered predicates elsewhere.
                        let predicate = match op {
                            FloatCmpOp::Eq => "oeq",
                            FloatCmpOp::Ne => "une",
                            FloatCmpOp::Lt => "olt",
                            FloatCmpOp::Le => "ole",
                            FloatCmpOp::Gt => "ogt",
                            FloatCmpOp::Ge => "oge",
                        };
                        writeln!(
                            out,
                            "  %v{result} = fcmp {predicate} {} {}, {}",
                            llvm_ty(ty_id)?,
                            operand(lhs),
                            operand(rhs)
                        )
                        .unwrap();
                    }
                    Instruction::FpConvert {
                        result,
                        value,
                        target: target_ty,
                        ..
                    } => {
                        let source = module
                            .operand_type(value)
                            .ok_or("unknown fp.convert source")?;
                        let source_llvm = llvm_ty(source)?;
                        let target_llvm = llvm_ty(*target_ty)?;
                        let opcode = match (
                            float_width(module, source),
                            float_width(module, *target_ty),
                        ) {
                            _ if source == *target_ty => "bitcast",
                            (Some(source), Some(target)) if target > source => "fpext",
                            (Some(source), Some(target)) if target < source => "fptrunc",
                            (Some(_), Some(_)) => "bitcast",
                            _ => return Err("fp.convert requires floating types".into()),
                        };
                        writeln!(
                            out,
                            "  %v{result} = {opcode} {source_llvm} {} to {target_llvm}",
                            operand(value)
                        )
                        .unwrap();
                    }
                    Instruction::IntToFloat {
                        result,
                        value,
                        target: target_ty,
                        ..
                    } => {
                        let source = module
                            .operand_type(value)
                            .ok_or("unknown int.to_fp source")?;
                        let opcode = if module.types.get(source) == Some(&Type::Bool) {
                            "uitofp"
                        } else if module
                            .types
                            .get(source)
                            .and_then(integer_signedness)
                            == Some(true)
                        {
                            "sitofp"
                        } else {
                            "uitofp"
                        };
                        writeln!(
                            out,
                            "  %v{result} = {opcode} {} {} to {}",
                            llvm_ty(source)?,
                            operand(value),
                            llvm_ty(*target_ty)?
                        )
                        .unwrap();
                    }
                    Instruction::FloatToInt {
                        result,
                        value,
                        target: target_ty,
                        ..
                    } => {
                        let source = module
                            .operand_type(value)
                            .ok_or("unknown fp.to_int source")?;
                        let opcode = if module
                            .types
                            .get(*target_ty)
                            .and_then(integer_signedness)
                            == Some(true)
                        {
                            "fptosi"
                        } else {
                            "fptoui"
                        };
                        writeln!(
                            out,
                            "  %v{result} = {opcode} {} {} to {}",
                            llvm_ty(source)?,
                            operand(value),
                            llvm_ty(*target_ty)?
                        )
                        .unwrap();
                    }
                    Instruction::FloatToBool {
                        result, value, ..
                    } => {
                        let source = module
                            .operand_type(value)
                            .ok_or("unknown fp.to_bool source")?;
                        writeln!(
                            out,
                            "  %v{result} = fcmp une {} {}, 0.0",
                            llvm_ty(source)?,
                            operand(value)
                        )
                        .unwrap();
                    }
                    Instruction::SizeOf {
                        result,
                        source,
                        target: size_ty,
                        ..
                    }
                    | Instruction::AlignOf {
                        result,
                        source,
                        target: size_ty,
                        ..
                    } => {
                        let source_ty = module
                            .types
                            .get(*source)
                            .ok_or("size.of/align.of reference a missing type")?;
                        let (size, align) = tuir::type_size_align(module, *source, data_model)
                            .or_else(|| {
                                matches!(source_ty, Type::Function(_)).then_some((8, 8))
                            })
                            .ok_or(
                                "size.of/align.of source must be a complete object type \
                                 (C3d layout)",
                            )?;
                        let value = if matches!(instruction, Instruction::SizeOf { .. }) {
                            size
                        } else {
                            align
                        };
                        writeln!(out, "  %v{result} = add {} {value}, 0", llvm_ty(*size_ty)?)
                            .unwrap();
                    }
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
                        llvm_ty(
                            module.operand_type(lhs).ok_or("unknown comparison type")?
                        )?,
                        operand(lhs),
                        operand(rhs)
                    )
                    .unwrap(),
                    Instruction::CompareLt {
                        result, lhs, rhs, ..
                    } => {
                        let lhs_ty = module
                            .operand_type(lhs)
                            .ok_or("unknown comparison type")?;
                        if matches!(module.types.get(lhs_ty), Some(Type::Pointer(_))) {
                            writeln!(
                                out,
                                "  %v{result} = icmp ult ptr {}, {}",
                                operand(lhs),
                                operand(rhs)
                            )
                            .unwrap();
                        } else {
                            writeln!(
                                out,
                                "  %v{result} = icmp slt i32 {}, {}",
                                operand(lhs),
                                operand(rhs)
                            )
                            .unwrap();
                        }
                    }
                    Instruction::VaStart { list, .. } => {
                        writeln!(out, "  call void @llvm.va_start(ptr %v{list})").unwrap();
                    }
                    Instruction::VaArg { result, list, .. } => {
                        let ty = module.values[*result].ty;
                        writeln!(out, "  %v{result} = va_arg ptr %v{list}, {}", llvm_ty(ty)?).unwrap();
                    }
                    Instruction::VaCopy { dst, src, .. } => {
                        writeln!(out, "  call void @llvm.va_copy(ptr %v{dst}, ptr %v{src})").unwrap();
                    }
                    Instruction::VaEnd { list, .. } => {
                        writeln!(out, "  call void @llvm.va_end(ptr %v{list})").unwrap();
                    }
                    Instruction::Alloca { .. } => {}
                    Instruction::IntConvert {
                        result,
                        value,
                        target,
                        ..
                    } => {
                        let source = module
                            .operand_type(value)
                            .ok_or("unknown conversion source")?;
                        let source_ty = module
                            .types
                            .get(source)
                            .ok_or("conversion source type is missing")?;
                        let target_ty = module
                            .types
                            .get(*target)
                            .ok_or("conversion target type is missing")?;
                        let source_llvm = llvm_ty(source)?;
                        let target_llvm = llvm_ty(*target)?;
                        if source == *target {
                            writeln!(
                                out,
                                "  %v{result} = bitcast {source_llvm} {} to {target_llvm}",
                                operand(value)
                            )
                            .unwrap();
                        } else if *target_ty == Type::Bool {
                            writeln!(
                                out,
                                "  %v{result} = icmp ne {source_llvm} {}, 0",
                                operand(value)
                            )
                            .unwrap();
                        } else if *source_ty == Type::Bool {
                            writeln!(
                                out,
                                "  %v{result} = zext i1 {} to {target_llvm}",
                                operand(value)
                            )
                            .unwrap();
                        } else {
                            let source_bits = integer_width(module, source)
                                .ok_or("int.convert requires integer types")?;
                            let target_bits = integer_width(module, *target)
                                .ok_or("int.convert requires integer types")?;
                            let opcode = if target_bits < source_bits {
                                "trunc"
                            } else if target_bits > source_bits {
                                if integer_signedness(source_ty) == Some(true) {
                                    "sext"
                                } else {
                                    "zext"
                                }
                            } else {
                                "bitcast"
                            };
                            writeln!(
                                out,
                                "  %v{result} = {opcode} {source_llvm} {} to {target_llvm}",
                                operand(value)
                            )
                            .unwrap();
                        }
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
                        let align = format!(", align {}", address_alignment(module, address, data_model));
                        writeln!(
                            out,
                            "  %v{result} = load {}, ptr {}{align}",
                            llvm_ty(*element)?,
                            operand(address)
                        )
                        .unwrap();
                    }
                    Instruction::Store { address, value, .. } => {
                        let value_ty = module
                            .operand_type(value)
                            .ok_or("unknown store value type")?;
                        let align = format!(", align {}", address_alignment(module, address, data_model));
                        writeln!(
                            out,
                            "  store {} {}, ptr {}{align}",
                            llvm_ty(value_ty)?,
                            operand(value),
                            operand(address)
                        )
                        .unwrap();
                    }
                    Instruction::BitfieldLoad {
                        result,
                        address,
                        ty: declared,
                        bit_offset,
                        bit_width,
                        signed,
                        ..
                    } => {
                        let declared_bits = integer_width(module, *declared)
                            .ok_or("bit-field load requires an integer declared type")?;
                        lower_bitfield_load(
                            &mut out,
                            &operand(address),
                            *result,
                            declared_bits,
                            *bit_offset,
                            *bit_width,
                            *signed,
                        );
                    }
                    Instruction::BitfieldStore {
                        address,
                        value,
                        bit_offset,
                        bit_width,
                        ..
                    } => {
                        let value_ty = module
                            .operand_type(value)
                            .ok_or("unknown bit-field store value type")?;
                        let value_bits = integer_width(module, value_ty)
                            .ok_or("bit-field store value must be an integer")?;
                        let name = format!("bf{lowering_seq}");
                        lowering_seq += 1;
                        lower_bitfield_store(
                            &mut out,
                            &name,
                            &operand(address),
                            &operand(value),
                            value_bits,
                            *bit_offset,
                            *bit_width,
                        );
                    }
                    Instruction::GlobalAddress { result, global, .. } => {
                        let entry = module
                            .globals
                            .get(*global)
                            .ok_or("global address references missing global")?;
                        match &entry.data {
                            GlobalData::Bytes(bytes) => writeln!(
                                out,
                                "  %v{result} = getelementptr inbounds [{} x i8], ptr @.g{global}, i64 0, i64 0",
                                bytes.len()
                            )
                            .unwrap(),
                            GlobalData::Symbol(symbol) if symbol.thread_local => writeln!(
                                out,
                                "  %v{result} = call ptr @llvm.threadlocal.address.p0(ptr @{})",
                                llvm_symbol(&symbol.name)?
                            )
                            .unwrap(),
                            GlobalData::Symbol(symbol) => writeln!(
                                out,
                                "  %v{result} = getelementptr inbounds {}, ptr @{}, i32 0",
                                llvm_ty(symbol.ty)?,
                                llvm_symbol(&symbol.name)?
                            )
                            .unwrap(),
                            GlobalData::Extern(symbol) if symbol.thread_local => writeln!(
                                out,
                                "  %v{result} = call ptr @llvm.threadlocal.address.p0(ptr @{})",
                                llvm_symbol(&symbol.name)?
                            )
                            .unwrap(),
                            GlobalData::Extern(symbol) => writeln!(
                                out,
                                "  %v{result} = getelementptr inbounds {}, ptr @{}, i32 0",
                                llvm_ty(symbol.ty)?,
                                llvm_symbol(&symbol.name)?
                            )
                            .unwrap(),
                        }
                    }
                    Instruction::FieldAddress {
                        result,
                        base,
                        field,
                        ..
                    } => {
                        let base_ty = module
                            .operand_type(base)
                            .ok_or("unknown field address base type")?;
                        let Some(Type::Pointer(struct_ty)) = module.types.get(base_ty) else {
                            return Err("field address base is not a pointer".into());
                        };
                        if !matches!(module.types.get(*struct_ty), Some(Type::Struct { .. })) {
                            return Err("field address base is not a pointer to a struct".into());
                        }
                        if struct_is_custom(module, *struct_ty, data_model) {
                            let layout = tuir::aggregate_layout(module, *struct_ty, data_model)
                                .ok_or("field address base struct has no complete layout")?;
                            let offset = layout
                                .fields
                                .get(*field)
                                .ok_or("field address index is out of range")?
                                .offset;
                            writeln!(
                                out,
                                "  %v{result} = getelementptr inbounds i8, ptr {}, i64 {offset}",
                                operand(base)
                            )
                            .unwrap();
                        } else {
                            writeln!(
                                out,
                                "  %v{result} = getelementptr inbounds %t{struct_ty}, ptr {}, i32 0, i32 {field}",
                                operand(base)
                            )
                            .unwrap();
                        }
                    }
                    Instruction::ArrayDecay {
                        result,
                        address,
                        ..
                    } => {
                        let base_ty = module
                            .operand_type(address)
                            .ok_or("unknown array decay address type")?;
                        let Some(Type::Pointer(array_ty)) = module.types.get(base_ty) else {
                            return Err("array decay address is not a pointer".into());
                        };
                        if !matches!(module.types.get(*array_ty), Some(Type::Array { .. })) {
                            return Err("array decay address is not a pointer to an array".into());
                        }
                        writeln!(
                            out,
                            "  %v{result} = getelementptr inbounds {}, ptr {}, i64 0, i64 0",
                            llvm_ty(*array_ty)?,
                            operand(address)
                        )
                        .unwrap();
                    }
                    Instruction::NullPointer { result, .. } => {
                        writeln!(out, "  %v{result} = inttoptr i64 0 to ptr").unwrap();
                    }
                    Instruction::PtrCast {
                        result, value, ..
                    } => {
                        writeln!(
                            out,
                            "  %v{result} = bitcast ptr {} to ptr",
                            operand(value)
                        )
                        .unwrap();
                    }
                    Instruction::PtrOffset {
                        result,
                        base,
                        index,
                        ..
                    } => {
                        let base_ty = module
                            .operand_type(base)
                            .ok_or("unknown pointer offset base type")?;
                        let Some(Type::Pointer(element)) = module.types.get(base_ty) else {
                            return Err("pointer offset base is not a pointer".into());
                        };
                        writeln!(
                            out,
                            "  %v{result} = getelementptr inbounds {}, ptr {}, i32 {}",
                            llvm_ty(*element)?,
                            operand(base),
                            operand(index)
                        )
                        .unwrap();
                    }
                    Instruction::Call {
                        result,
                        function: callee,
                        args,
                        ..
                    } => {
                        let target_fn = &module.functions[*callee];
                        let symbol = llvm_symbol(target_fn.link_name())?;
                        emit_lowered_call(
                            &mut out,
                            module,
                            &target_fn.signature,
                            &format!("@{symbol}"),
                            args,
                            *result,
                            block_id,
                            instruction_index,
                            target.as_ref(),
                            data_model,
                            abi_enabled,
                            &fn_symbols,
                        )?;
                    }
                    Instruction::FnAddress { .. } => {}
                    Instruction::CallIndirect {
                        result,
                        callee,
                        args,
                        ..
                    } => {
                        let callee_ty = module
                            .operand_type(callee)
                            .ok_or("unknown indirect call callee type")?;
                        let Some(Type::Function(signature)) = module.types.get(callee_ty) else {
                            return Err("indirect call callee is not a function type".into());
                        };
                        emit_lowered_call(
                            &mut out,
                            module,
                            signature,
                            &operand(callee),
                            args,
                            *result,
                            block_id,
                            instruction_index,
                            target.as_ref(),
                            data_model,
                            abi_enabled,
                            &fn_symbols,
                        )?;
                    }
                    Instruction::CallBlock {
                        result,
                        callee,
                        args,
                        ..
                    } => {
                        let callee_ty = module
                            .operand_type(callee)
                            .ok_or("unknown block call callee type")?;
                        let Some(Type::Block(signature)) = module.types.get(callee_ty) else {
                            return Err("block call callee is not a block type".into());
                        };
                        let seq = call_block_seq;
                        call_block_seq += 1;
                        writeln!(
                            out,
                            "  %bc{seq}.slot = getelementptr i8, ptr {}, i64 16",
                            operand(callee)
                        )
                        .unwrap();
                        writeln!(out, "  %bc{seq}.invoke = load ptr, ptr %bc{seq}.slot").unwrap();
                        let args = args
                            .iter()
                            .enumerate()
                            .map(|(i, arg)| {
                                Ok(format!(
                                    "{} {}",
                                    llvm_ty(signature.params[i])?,
                                    operand(arg)
                                ))
                            })
                            .collect::<Result<Vec<_>, String>>()?
                            .join(", ");
                        let args = if args.is_empty() {
                            String::new()
                        } else {
                            format!(", {args}")
                        };
                        if let Some(result) = result {
                            writeln!(
                                out,
                                "  %v{result} = call {} %bc{seq}.invoke(ptr {}{args})",
                                llvm_ty(signature.result)?,
                                operand(callee)
                            )
                            .unwrap();
                        } else {
                            writeln!(
                                out,
                                "  call {} %bc{seq}.invoke(ptr {}{args})",
                                llvm_ty(signature.result)?,
                                operand(callee)
                            )
                            .unwrap();
                        }
                    }
                }
            }
            match block.terminator.as_ref().unwrap() {
                Terminator::Return(Some(value)) => {
                    let value = operand(value);
                    match &abi.result {
                        ResultAbi::Plain(ty) => {
                            writeln!(out, "  ret {ty} {value}").unwrap();
                        }
                        ResultAbi::Hfa(ty) => {
                            writeln!(out, "  ret {ty} {value}").unwrap();
                        }
                        ResultAbi::Direct { ty, align } => {
                            let aggregate_ty = llvm_ty(function.signature.result)?;
                            let slot = format!("%abi{block_id}.ret");
                            writeln!(out, "  store {ty} zeroinitializer, ptr {slot}, align {align}")
                                .unwrap();
                            writeln!(
                                out,
                                "  store {aggregate_ty} {value}, ptr {slot}, align {align}"
                            )
                            .unwrap();
                            writeln!(
                                out,
                                "  {slot}.val = load {ty}, ptr {slot}, align {align}"
                            )
                            .unwrap();
                            writeln!(out, "  ret {ty} {slot}.val").unwrap();
                        }
                        ResultAbi::Sret { ty, align } => {
                            writeln!(out, "  store {ty} {value}, ptr %sret, align {align}")
                                .unwrap();
                            out.push_str("  ret void\n");
                        }
                    }
                }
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

/// C1 target data model. Only Darwin LP64 is frozen; anything else is rejected
/// rather than inferred from "same width".
struct Target {
    arm64: bool,
    long_double_is_double: bool,
}

impl Target {
    fn parse(triple: &str) -> Result<Self, String> {
        if triple.starts_with("arm64-apple-darwin") || triple.starts_with("aarch64-apple-darwin")
        {
            Ok(Self {
                arm64: true,
                long_double_is_double: true,
            })
        } else if triple.starts_with("x86_64-apple-darwin") {
            Ok(Self {
                arm64: false,
                long_double_is_double: false,
            })
        } else {
            Err(format!(
                "C1 supports Darwin LP64 targets only, got `{triple}`"
            ))
        }
    }

    fn data_model(&self) -> DataModel {
        if self.long_double_is_double {
            DataModel::AARCH64
        } else {
            DataModel::X86_64
        }
    }
}

/// Darwin arm64 by-value aggregate class (`tuir_spec.md` §8.22). The classes
/// are a pure function of the aggregate's layout; definitions, declarations,
/// direct calls and indirect calls all read them from here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AggregateAbi {
    /// 1–4 float/double members: parameters pass as `[N x float|double]`,
    /// results keep the original aggregate type.
    Hfa { base: HfaBase, count: u32 },
    /// Non-HFA, 1–8 bytes: parameters widen to `i64`, results are `size × 8`
    /// bits (clang's asymmetry, measured against arm64-apple-macos).
    Small { size: u64 },
    /// Non-HFA, 9–16 bytes with alignment below 16.
    Pair,
    /// Non-HFA, exactly 16 bytes with alignment 16.
    I128,
    /// Non-HFA, larger than 16 bytes: pointer parameter, `sret` result.
    Indirect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HfaBase {
    Float,
    Double,
}

impl HfaBase {
    fn llvm(self) -> &'static str {
        match self {
            Self::Float => "float",
            Self::Double => "double",
        }
    }

    fn size(self) -> u64 {
        match self {
            Self::Float => 4,
            Self::Double => 8,
        }
    }
}

#[derive(Clone, Copy)]
struct AggregateInfo {
    align: u64,
    class: AggregateAbi,
}

impl AggregateAbi {
    /// LLVM parameter type for this class.
    fn param_ty(self) -> String {
        match self {
            Self::Hfa { base, count } => format!("[{count} x {}]", base.llvm()),
            Self::Small { .. } => "i64".into(),
            Self::Pair => "[2 x i64]".into(),
            Self::I128 => "i128".into(),
            Self::Indirect => "ptr".into(),
        }
    }

    /// Byte-exact staging type. `Small` uses `i64` so the slot always covers
    /// `max(size, class size)`; copying only `size` bytes is the caller's job.
    fn class_ty(self) -> String {
        match self {
            Self::Hfa { base, count } => format!("[{count} x {}]", base.llvm()),
            Self::Small { .. } => "i64".into(),
            Self::Pair => "[2 x i64]".into(),
            Self::I128 => "i128".into(),
            Self::Indirect => "ptr".into(),
        }
    }

    /// LLVM result type, or `None` when the result is the aggregate itself
    /// (HFA) or hidden behind `sret`.
    fn result_ty(self) -> Option<String> {
        match self {
            Self::Hfa { .. } | Self::Indirect => None,
            Self::Small { size } => Some(format!("i{}", size * 8)),
            Self::Pair => Some("[2 x i64]".into()),
            Self::I128 => Some("i128".into()),
        }
    }
}

/// Classifies one aggregate for the Darwin arm64 by-value ABI. Rejects what C
/// cannot pass by value: empty, incomplete and flexible-array aggregates.
fn aggregate_info(
    module: &Module,
    id: usize,
    model: DataModel,
    long_double_is_double: bool,
) -> Result<AggregateInfo, String> {
    let Some(Type::Struct { .. }) = module.types.get(id) else {
        return Err(format!("type %t{id} is not an aggregate"));
    };
    let layout = tuir::aggregate_layout(module, id, model)
        .ok_or_else(|| format!("aggregate %t{id} is incomplete and cannot be passed by value"))?;
    if layout.size == 0 {
        return Err(format!(
            "aggregate %t{id} has no storage and cannot be passed by value"
        ));
    }
    if aggregate_contains_flexible_array(module, id) {
        return Err(format!(
            "aggregate %t{id} contains a flexible array member and cannot be passed by value"
        ));
    }
    if let Some((base, count)) = hfa_info(module, id, long_double_is_double) {
        if layout.size == u64::from(count) * base.size() {
            return Ok(AggregateInfo {
                align: layout.align,
                class: AggregateAbi::Hfa { base, count },
            });
        }
    }
    let class = if layout.size <= 8 {
        AggregateAbi::Small {
            size: layout.size,
        }
    } else if layout.size <= 16 {
        if layout.align >= 16 {
            AggregateAbi::I128
        } else {
            AggregateAbi::Pair
        }
    } else {
        AggregateAbi::Indirect
    };
    Ok(AggregateInfo {
        align: layout.align,
        class,
    })
}

fn aggregate_contains_flexible_array(module: &Module, id: usize) -> bool {
    let Some(Type::Struct { fields, .. }) = module.types.get(id) else {
        return false;
    };
    fields.iter().any(|field| match module.types.get(field.ty) {
        Some(Type::Array { length: 0, .. }) => true,
        Some(Type::Array { element, .. }) => aggregate_contains_flexible_array(module, *element),
        Some(Type::Struct { .. }) => aggregate_contains_flexible_array(module, field.ty),
        _ => false,
    })
}

/// HFA membership: homogeneous `CFloat`/`CDouble` (Darwin `long double` is a
/// double) with 1–4 effective members. Zero-width anonymous bit-fields are
/// skipped; any other bit-field, FAM or mixed base fails the classification.
fn hfa_info(
    module: &Module,
    id: usize,
    long_double_is_double: bool,
) -> Option<(HfaBase, u32)> {
    match module.types.get(id)? {
        Type::CFloat => Some((HfaBase::Float, 1)),
        Type::CDouble => Some((HfaBase::Double, 1)),
        Type::CLongDouble if long_double_is_double => Some((HfaBase::Double, 1)),
        Type::Array { element, length } => {
            let (base, count) = hfa_info(module, *element, long_double_is_double)?;
            let total = count.checked_mul(u32::try_from(*length).ok()?)?;
            (total > 0 && total <= 4).then_some((base, total))
        }
        Type::Struct { fields, is_union, .. } => {
            let mut base = None;
            let mut count = 0u32;
            for field in fields {
                if field.bit_width == Some(0) {
                    continue;
                }
                if field.bit_width.is_some() {
                    return None;
                }
                let (field_base, field_count) =
                    hfa_info(module, field.ty, long_double_is_double)?;
                if base.is_some_and(|base| base != field_base) {
                    return None;
                }
                base = Some(field_base);
                count = if *is_union {
                    count.max(field_count)
                } else {
                    count.checked_add(field_count)?
                };
                if count > 4 {
                    return None;
                }
            }
            base.map(|base| (base, count))
        }
        _ => None,
    }
}

/// Per-callable lowering derived once from its `FunctionType`. Call sites read
/// this plan instead of re-deriving the ABI.
enum ParamAbi {
    Plain,
    Aggregate(AggregateInfo),
}

enum ResultAbi {
    /// Scalar, pointer, `void`, or (with ABI lowering disabled) an aggregate
    /// passed through unchanged.
    Plain(String),
    /// HFA results keep the aggregate's LLVM type.
    Hfa(String),
    /// Non-HFA direct result: caller stores the raw class value into a slot
    /// and loads the aggregate bytes back.
    Direct { ty: String, align: u64 },
    /// Large aggregate: hidden first pointer parameter, `void` return.
    Sret { ty: String, align: u64 },
}

struct SignatureAbi {
    params: Vec<ParamAbi>,
    result: ResultAbi,
}

fn signature_abi(
    module: &Module,
    signature: &FunctionType,
    target: Option<&Target>,
    model: DataModel,
    lower_aggregates: bool,
) -> Result<SignatureAbi, String> {
    let long_double_is_double = target.is_none_or(|target| target.long_double_is_double);
    let mut params = Vec::with_capacity(signature.params.len());
    for id in &signature.params {
        if lower_aggregates && matches!(module.types.get(*id), Some(Type::Struct { .. })) {
            params.push(ParamAbi::Aggregate(aggregate_info(
                module,
                *id,
                model,
                long_double_is_double,
            )?));
        } else {
            params.push(ParamAbi::Plain);
        }
    }
    let result = if lower_aggregates
        && matches!(module.types.get(signature.result), Some(Type::Struct { .. }))
    {
        let info = aggregate_info(module, signature.result, model, long_double_is_double)?;
        match info.class {
            AggregateAbi::Hfa { .. } => ResultAbi::Hfa(ty(module, signature.result, target)?),
            AggregateAbi::Indirect => ResultAbi::Sret {
                ty: ty(module, signature.result, target)?,
                align: info.align,
            },
            class => ResultAbi::Direct {
                ty: class.result_ty().unwrap_or_default(),
                align: info.align,
            },
        }
    } else {
        ResultAbi::Plain(ty(module, signature.result, target)?)
    };
    Ok(SignatureAbi { params, result })
}

impl ResultAbi {
    fn llvm_ty(&self) -> &str {
        match self {
            Self::Plain(ty) | Self::Direct { ty, .. } | Self::Hfa(ty) => ty,
            Self::Sret { .. } => "void",
        }
    }
}

fn signature_contains_aggregate(module: &Module, signature: &FunctionType) -> bool {
    signature
        .params
        .iter()
        .chain(std::iter::once(&signature.result))
        .any(|id| matches!(module.types.get(*id), Some(Type::Struct { .. })))
}

/// Slot names are derived from the call site's position, so the entry-block
/// declarations and the call site agree without sharing a counter.
fn call_slot(block: usize, index: usize, suffix: &str) -> String {
    format!("%ca{block}.{index}.{suffix}")
}

/// Entry-block declarations for every by-value aggregate staging slot the
/// function needs. Hoisting them keeps the stack frame static when a call sits
/// inside a loop, the same reason `Alloca` instructions are hoisted.
fn abi_slot_declarations(
    module: &Module,
    function: &Function,
    function_abi: &SignatureAbi,
    target: Option<&Target>,
    data_model: DataModel,
    abi_enabled: bool,
) -> Result<Vec<String>, String> {
    let mut slots = Vec::new();
    for (block_id, block) in function.blocks.iter().enumerate() {
        for (index, instruction) in block.instructions.iter().enumerate() {
            let (signature, args, result) = match instruction {
                Instruction::Call {
                    result,
                    function: callee,
                    args,
                    ..
                } => (&module.functions[*callee].signature, args.as_slice(), *result),
                Instruction::CallIndirect {
                    result,
                    callee,
                    args,
                    ..
                } => {
                    let callee_ty = module
                        .operand_type(callee)
                        .ok_or("unknown indirect call callee type")?;
                    let Some(Type::Function(signature)) = module.types.get(callee_ty) else {
                        return Err("indirect call callee is not a function type".into());
                    };
                    (signature, args.as_slice(), *result)
                }
                _ => continue,
            };
            let abi = signature_abi(module, signature, target, data_model, abi_enabled)?;
            if let ResultAbi::Sret { ty, align } = &abi.result {
                slots.push(format!(
                    "  {} = alloca {ty}, align {align}",
                    call_slot(block_id, index, "sret")
                ));
            }
            if result.is_some() {
                if let ResultAbi::Direct { ty, align } = &abi.result {
                    slots.push(format!(
                        "  {} = alloca {ty}, align {align}",
                        call_slot(block_id, index, "r")
                    ));
                }
            }
            for (arg_index, param) in abi.params.iter().enumerate() {
                let ParamAbi::Aggregate(info) = param else {
                    continue;
                };
                let Some(arg) = args.get(arg_index) else {
                    continue;
                };
                let value_ty = module
                    .operand_type(arg)
                    .ok_or("unknown aggregate call argument type")?;
                let slot = call_slot(block_id, index, &format!("a{arg_index}"));
                let slot_ty = match info.class {
                    AggregateAbi::Indirect => ty(module, value_ty, target)?,
                    class => class.class_ty(),
                };
                slots.push(format!(
                    "  {slot} = alloca {slot_ty}, align {}",
                    info.align
                ));
            }
        }
        if matches!(
            block.terminator,
            Some(Terminator::Return(Some(_)))
        ) {
            if let ResultAbi::Direct { ty, align } = &function_abi.result {
                slots.push(format!(
                    "  %abi{block_id}.ret = alloca {ty}, align {align}"
                ));
            }
        }
    }
    Ok(slots)
}

/// Emits one call with its arguments and result lowered through the shared
/// signature ABI (`tuir_spec.md` §8.22). Direct and indirect calls differ only
/// in the callee operand, which the caller has already rendered.
#[allow(clippy::too_many_arguments)]
fn emit_lowered_call(
    out: &mut String,
    module: &Module,
    signature: &FunctionType,
    callee: &str,
    args: &[Operand],
    result: Option<ValueId>,
    block_id: usize,
    index: usize,
    target: Option<&Target>,
    data_model: DataModel,
    abi_enabled: bool,
    fn_symbols: &HashMap<ValueId, String>,
) -> Result<(), String> {
    let abi = signature_abi(module, signature, target, data_model, abi_enabled)?;
    let result_ty = abi.result.llvm_ty();
    let callee_ty = if signature.variadic {
        let mut params = Vec::with_capacity(signature.params.len() + 1);
        if matches!(abi.result, ResultAbi::Sret { .. }) {
            params.push("ptr".to_string());
        }
        for (param, lowered) in signature.params.iter().zip(&abi.params) {
            params.push(match lowered {
                ParamAbi::Plain => ty(module, *param, target)?,
                ParamAbi::Aggregate(info) => info.class.param_ty(),
            });
        }
        let list = if params.is_empty() {
            "...".to_string()
        } else {
            format!("{}, ...", params.join(", "))
        };
        format!("{result_ty} ({list})")
    } else {
        result_ty.to_string()
    };

    let mut lowered_args = Vec::with_capacity(args.len() + 1);
    if let ResultAbi::Sret { ty, align } = &abi.result {
        // The `sret` attribute is what places the pointer in the ABI's
        // indirect-result register (x8 on arm64); an indirect call has no
        // declaration to inherit it from.
        lowered_args.push(format!(
            "ptr sret({ty}) align {align} {}",
            call_slot(block_id, index, "sret")
        ));
    }
    for (arg_index, arg) in args.iter().enumerate() {
        let text = operand(arg, fn_symbols);
        match abi.params.get(arg_index) {
            Some(ParamAbi::Aggregate(info)) => {
                let value_ty = module
                    .operand_type(arg)
                    .ok_or("unknown aggregate call argument type")?;
                let aggregate_ty = ty(module, value_ty, target)?;
                let slot = call_slot(block_id, index, &format!("a{arg_index}"));
                match info.class {
                    AggregateAbi::Indirect => {
                        writeln!(
                            out,
                            "  store {aggregate_ty} {text}, ptr {slot}, align {}",
                            info.align
                        )
                        .unwrap();
                        lowered_args.push(format!("ptr {slot}"));
                    }
                    class => {
                        let class_ty = class.class_ty();
                        // The slot covers `max(size, class size)`; zero it so a
                        // short aggregate leaves no stale bytes in the class
                        // value (`tuir_spec.md` §8.22).
                        writeln!(
                            out,
                            "  store {class_ty} zeroinitializer, ptr {slot}, align {}",
                            info.align
                        )
                        .unwrap();
                        writeln!(
                            out,
                            "  store {aggregate_ty} {text}, ptr {slot}, align {}",
                            info.align
                        )
                        .unwrap();
                        writeln!(
                            out,
                            "  {slot}.v = load {class_ty}, ptr {slot}, align {}",
                            info.align
                        )
                        .unwrap();
                        lowered_args.push(format!("{class_ty} {slot}.v"));
                    }
                }
            }
            Some(ParamAbi::Plain) => {
                let value_ty = signature
                    .params
                    .get(arg_index)
                    .copied()
                    .or_else(|| module.operand_type(arg))
                    .ok_or("unknown call argument type")?;
                lowered_args.push(format!("{} {text}", ty(module, value_ty, target)?));
            }
            None => {
                let value_ty = module
                    .operand_type(arg)
                    .ok_or("unknown variadic call argument type")?;
                lowered_args.push(format!("{} {text}", ty(module, value_ty, target)?));
            }
        }
    }
    let args = lowered_args.join(", ");
    match (&abi.result, result) {
        (ResultAbi::Direct { ty: class_ty, align }, Some(value)) => {
            let raw = call_slot(block_id, index, "rv");
            let slot = call_slot(block_id, index, "r");
            writeln!(out, "  {raw} = call {callee_ty} {callee}({args})").unwrap();
            writeln!(out, "  store {class_ty} {raw}, ptr {slot}, align {align}").unwrap();
            writeln!(
                out,
                "  %v{value} = load {}, ptr {slot}, align {align}",
                ty(module, signature.result, target)?
            )
            .unwrap();
        }
        (ResultAbi::Sret { align, .. }, Some(value)) => {
            writeln!(out, "  call {callee_ty} {callee}({args})").unwrap();
            writeln!(
                out,
                "  %v{value} = load {}, ptr {}, align {align}",
                ty(module, signature.result, target)?,
                call_slot(block_id, index, "sret")
            )
            .unwrap();
        }
        (_, Some(value)) => {
            writeln!(out, "  %v{value} = call {callee_ty} {callee}({args})").unwrap();
        }
        (_, None) => {
            writeln!(out, "  call {callee_ty} {callee}({args})").unwrap();
        }
    }
    Ok(())
}

/// One member of a layout-generated (`tuir_spec.md` §8.20) aggregate skeleton.
struct Skeleton {
    members: Vec<String>,
    /// Per-member provenance for constants: whole C fields keep their item,
    /// padding and bit-field byte runs are always zero.
    slots: Vec<InitSlot>,
    packed: bool,
}

enum InitSlot {
    Field(usize),
    /// Padding member's LLVM type; aggregate constants need it spelled out.
    Zero(String),
}

/// Whether the struct's LLVM type must be derived from the shared layout
/// engine instead of the plain `{ fields... }` encoding.
fn struct_is_custom(module: &Module, id: usize, model: DataModel) -> bool {
    let Some(Type::Struct {
        is_union,
        packed,
        align,
        fields,
        ..
    }) = module.types.get(id)
    else {
        return false;
    };
    if *is_union || *packed || align.is_some() {
        return true;
    }
    if fields.iter().any(|field| field.bit_width.is_some()) {
        return true;
    }
    if fields
        .iter()
        .any(|field| field.align.is_some() || field.name.is_empty())
    {
        return true;
    }
    if let Some(last) = fields.last() {
        if matches!(module.types.get(last.ty), Some(Type::Array { length: 0, .. })) {
            return true;
        }
    }
    fields
        .iter()
        .any(|field| value_contains_custom(module, field.ty, model))
}

fn value_contains_custom(module: &Module, id: usize, model: DataModel) -> bool {
    match module.types.get(id) {
        Some(Type::Struct { .. }) => struct_is_custom(module, id, model),
        Some(Type::Array { element, .. }) => value_contains_custom(module, *element, model),
        _ => false,
    }
}

/// Builds the explicit byte skeleton: every C field lands at its layout
/// offset, gaps become `[N x i8]` padding, bit-field storage is byte runs, and
/// a union keeps its first member plus trailing padding.
fn struct_skeleton(
    module: &Module,
    id: usize,
    model: DataModel,
    target: Option<&Target>,
) -> Result<Skeleton, String> {
    let Some(Type::Struct {
        is_union,
        packed,
        fields,
        ..
    }) = module.types.get(id)
    else {
        return Err(format!("type %t{id} is not a struct"));
    };
    let layout = tuir::aggregate_layout(module, id, model)
        .ok_or_else(|| format!("struct %t{id} has an incomplete layout"))?;
    let mut members = Vec::new();
    let mut slots = Vec::new();
    let mut cursor = 0u64;

    let first_only = *is_union;
    for (index, field) in fields.iter().enumerate() {
        if first_only && index > 0 {
            break;
        }
        let entry = layout
            .fields
            .get(index)
            .ok_or_else(|| format!("struct %t{id} layout is missing field {index}"))?;
        match field.bit_width {
            // Zero-width bit-fields only align the next allocation unit.
            Some(0) => {}
            Some(width) => {
                let start = entry.offset;
                let end = entry.offset + (u64::from(entry.bit_offset) + u64::from(width) + 7) / 8;
                if start > cursor {
                    push_padding(&mut members, &mut slots, start - cursor);
                    cursor = start;
                }
                if end > cursor {
                    push_padding(&mut members, &mut slots, end - cursor);
                    cursor = end;
                }
            }
            None => {
                let (size, _) = tuir::type_size_align(module, field.ty, model).ok_or_else(|| {
                    format!("struct %t{id} has a field without a complete object type")
                })?;
                if entry.offset > cursor {
                    push_padding(&mut members, &mut slots, entry.offset - cursor);
                    cursor = entry.offset;
                }
                // A flexible array member stores nothing; its alignment is
                // already reflected in `layout.size`.
                if size > 0 {
                    members.push(ty(module, field.ty, target)?);
                    slots.push(InitSlot::Field(index));
                    cursor = entry.offset + size;
                }
            }
        }
    }
    if layout.size > cursor {
        push_padding(&mut members, &mut slots, layout.size - cursor);
    }
    Ok(Skeleton {
        members,
        slots,
        packed: *packed,
    })
}

fn push_padding(members: &mut Vec<String>, slots: &mut Vec<InitSlot>, bytes: u64) {
    if bytes > 0 {
        let member = format!("[{bytes} x i8]");
        members.push(member.clone());
        slots.push(InitSlot::Zero(member));
    }
}

fn address_alignment(module: &Module, address: &Operand, model: DataModel) -> u64 {
    let Operand::Value(id) = address else { return 1; };
    let Some(value) = module.values.get(*id) else { return 1; };
    let tuir::ValueKind::Instruction { function, block, index } = value.kind else { return 1; };
    let instruction = &module.functions[function].blocks[block].instructions[index];
    match instruction {
        Instruction::Alloca { element, .. } => tuir::type_size_align(module, *element, model).map_or(1, |(_, align)| align),
        Instruction::FieldAddress { base, field, .. } => {
            let Some(Type::Pointer(aggregate)) = module.operand_type(base).and_then(|ty| module.types.get(ty)) else { return 1; };
            let Some(layout) = tuir::aggregate_layout(module, *aggregate, model) else { return 1; };
            let offset = layout.fields[*field].offset;
            let base_align = address_alignment(module, base, model);
            if offset == 0 { base_align } else { base_align.min(1u64 << offset.trailing_zeros()) }
        }
        Instruction::ArrayDecay { address, .. } => address_alignment(module, address, model),
        Instruction::PtrCast { value, .. } => address_alignment(module, value, model),
        Instruction::PtrOffset { base, .. } => {
            let Some(Type::Pointer(element)) = module.operand_type(base).and_then(|ty| module.types.get(ty)) else { return 1; };
            let Some((size, _)) = tuir::type_size_align(module, *element, model) else { return 1; };
            if size == 0 { address_alignment(module, base, model) }
            else { address_alignment(module, base, model).min(1u64 << size.trailing_zeros()) }
        }
        _ => 1,
    }
}

/// Alignment attribute to emit when the LLVM skeleton's guaranteed alignment
/// is below the C alignment (`tuir_spec.md` §8.20).
fn explicit_align(module: &Module, id: usize, model: DataModel) -> Option<u64> {
    let (_, align) = tuir::type_size_align(module, id, model)?;
    (align > llvm_natural_align(module, id, model)).then_some(align)
}

/// Alignment LLVM itself guarantees for the generated type.
fn llvm_natural_align(module: &Module, id: usize, model: DataModel) -> u64 {
    match module.types.get(id) {
        Some(Type::Void) => 1,
        Some(Type::Struct {
            is_union,
            packed,
            fields,
            ..
        }) => {
            if struct_is_custom(module, id, model) {
                if *packed {
                    1
                } else if *is_union {
                    fields.first().map_or(1, |field| {
                        if field.bit_width.is_some()
                            || tuir::type_size_align(module, field.ty, model)
                                .is_none_or(|(size, _)| size == 0)
                        {
                            1
                        } else {
                            llvm_natural_align(module, field.ty, model)
                        }
                    })
                } else {
                    fields
                        .iter()
                        .filter(|field| field.bit_width.is_none())
                        .filter(|field| {
                            tuir::type_size_align(module, field.ty, model)
                                .is_some_and(|(size, _)| size > 0)
                        })
                        .map(|field| llvm_natural_align(module, field.ty, model))
                        .max()
                        .unwrap_or(1)
                }
            } else {
                fields
                    .iter()
                    .map(|field| llvm_natural_align(module, field.ty, model))
                    .max()
                    .unwrap_or(1)
            }
        }
        Some(Type::Array { element, .. }) => llvm_natural_align(module, *element, model),
        _ => tuir::type_size_align(module, id, model)
            .map(|(_, align)| align)
            .unwrap_or(1),
    }
}

/// Byte-oriented bit-field read: `address` points at the byte containing the
/// first bit, `bit_offset` is that bit's index inside the byte.
fn lower_bitfield_load(
    out: &mut String,
    address: &str,
    result: ValueId,
    declared_bits: u32,
    bit_offset: u32,
    bit_width: u32,
    signed: bool,
) {
    let shift = bit_offset % 8;
    let nbytes = (shift + bit_width + 7) / 8;
    let mut acc = String::new();
    for byte in 0..nbytes {
        writeln!(
            out,
            "  %v{result}.p{byte} = getelementptr inbounds i8, ptr {address}, i64 {byte}"
        )
        .unwrap();
        writeln!(
            out,
            "  %v{result}.b{byte} = load i8, ptr %v{result}.p{byte}, align 1"
        )
        .unwrap();
        writeln!(
            out,
            "  %v{result}.z{byte} = zext i8 %v{result}.b{byte} to i64"
        )
        .unwrap();
        let piece = if byte == 0 {
            format!("%v{result}.z0")
        } else {
            writeln!(
                out,
                "  %v{result}.s{byte} = shl i64 %v{result}.z{byte}, {}",
                byte * 8
            )
            .unwrap();
            format!("%v{result}.s{byte}")
        };
        acc = if acc.is_empty() {
            piece
        } else {
            writeln!(out, "  %v{result}.o{byte} = or i64 {acc}, {piece}").unwrap();
            format!("%v{result}.o{byte}")
        };
    }
    let mut value = acc;
    if shift > 0 {
        writeln!(out, "  %v{result}.r = lshr i64 {value}, {shift}").unwrap();
        value = format!("%v{result}.r");
    }
    if bit_width < 64 {
        let mask = (1u64 << bit_width) - 1;
        writeln!(out, "  %v{result}.m = and i64 {value}, {mask}").unwrap();
        value = format!("%v{result}.m");
    }
    if signed && bit_width < 64 {
        let extend = 64 - bit_width;
        writeln!(out, "  %v{result}.l = shl i64 {value}, {extend}").unwrap();
        writeln!(out, "  %v{result}.f = ashr i64 %v{result}.l, {extend}").unwrap();
        value = format!("%v{result}.f");
    }
    if declared_bits == 64 {
        writeln!(out, "  %v{result} = add i64 {value}, 0").unwrap();
    } else {
        writeln!(out, "  %v{result} = trunc i64 {value} to i{declared_bits}").unwrap();
    }
}

/// Byte-oriented bit-field write that preserves every bit outside
/// `[bit_offset, bit_offset + bit_width)`.
fn lower_bitfield_store(
    out: &mut String,
    name: &str,
    address: &str,
    value: &str,
    value_bits: u32,
    bit_offset: u32,
    bit_width: u32,
) {
    let shift = bit_offset % 8;
    let nbytes = (shift + bit_width + 7) / 8;
    let mask: u64 = if bit_width >= 64 {
        u64::MAX
    } else {
        ((1u64 << bit_width) - 1) << shift
    };
    let wide = if value_bits == 64 {
        value.to_string()
    } else {
        writeln!(out, "  %{name}.x = zext i{value_bits} {value} to i64").unwrap();
        format!("%{name}.x")
    };
    let shifted = if shift == 0 {
        wide
    } else {
        writeln!(out, "  %{name}.s = shl i64 {wide}, {shift}").unwrap();
        format!("%{name}.s")
    };
    writeln!(out, "  %{name}.v = and i64 {shifted}, {mask}").unwrap();
    for byte in 0..nbytes {
        let byte_mask = ((mask >> (byte * 8)) & 0xFF) as u8;
        if byte_mask == 0 {
            continue;
        }
        let clear = !byte_mask;
        writeln!(
            out,
            "  %{name}.p{byte} = getelementptr inbounds i8, ptr {address}, i64 {byte}"
        )
        .unwrap();
        writeln!(
            out,
            "  %{name}.o{byte} = load i8, ptr %{name}.p{byte}, align 1"
        )
        .unwrap();
        writeln!(
            out,
            "  %{name}.c{byte} = and i8 %{name}.o{byte}, {clear}"
        )
        .unwrap();
        if byte == 0 {
            writeln!(out, "  %{name}.t0 = trunc i64 %{name}.v to i8").unwrap();
        } else {
            writeln!(out, "  %{name}.q{byte} = lshr i64 %{name}.v, {}", byte * 8).unwrap();
            writeln!(
                out,
                "  %{name}.t{byte} = trunc i64 %{name}.q{byte} to i8"
            )
            .unwrap();
        }
        writeln!(
            out,
            "  %{name}.n{byte} = or i8 %{name}.c{byte}, %{name}.t{byte}"
        )
        .unwrap();
        writeln!(
            out,
            "  store i8 %{name}.n{byte}, ptr %{name}.p{byte}, align 1"
        )
        .unwrap();
    }
}

/// Signedness used by target lowering. Plain `char` is signed on Darwin.
fn integer_signedness(ty: &Type) -> Option<bool> {
    match ty {
        Type::CChar => Some(true),
        other => other.signed_integer(),
    }
}

fn integer_width(module: &Module, id: usize) -> Option<u32> {
    match module.types.get(id) {
        Some(Type::Bool) => Some(1),
        Some(Type::I8 | Type::CChar | Type::CSChar | Type::CUChar) => Some(8),
        Some(Type::CShort | Type::CUShort) => Some(16),
        Some(Type::I32 | Type::CInt | Type::CUInt | Type::CFloat) => Some(32),
        Some(Type::I64
        | Type::CLong
        | Type::CULong
        | Type::CLongLong
        | Type::CULongLong
        | Type::CDouble
        | Type::CLongDouble) => Some(64),
        _ => None,
    }
}

fn float_width(module: &Module, id: usize) -> Option<u32> {
    match module.types.get(id) {
        Some(Type::CFloat) => Some(32),
        Some(Type::CDouble | Type::CLongDouble) => Some(64),
        _ => None,
    }
}

fn llvm_float_literal(value: f64) -> String {
    let mut text = format!("{value:?}");
    if !text.contains('.') && !text.contains('e') && !text.contains('E') {
        text.push_str(".0");
    }
    text
}

fn ty(module: &Module, id: usize, target: Option<&Target>) -> Result<String, String> {
    match module.types.get(id) {
        Some(Type::Void) => Ok("void".into()),
        Some(Type::I32) => Ok("i32".into()),
        Some(Type::I64) => Ok("i64".into()),
        Some(Type::I8) => Ok("i8".into()),
        Some(Type::Bool) => Ok("i1".into()),
        Some(Type::CChar | Type::CSChar | Type::CUChar) => Ok("i8".into()),
        Some(Type::CShort | Type::CUShort) => Ok("i16".into()),
        Some(Type::CInt | Type::CUInt) => Ok("i32".into()),
        Some(Type::CLong | Type::CULong | Type::CLongLong | Type::CULongLong) => Ok("i64".into()),
        Some(Type::CFloat) => Ok("float".into()),
        Some(Type::CDouble) => Ok("double".into()),
        Some(Type::CLongDouble) => match target {
            Some(target) if target.long_double_is_double => Ok("double".into()),
            _ => Err("c_longdouble has no value semantics on this target".into()),
        },
        Some(Type::VaList) => Ok("ptr".into()),
        Some(Type::Pointer(_)) => Ok("ptr".into()),
        Some(Type::Function(_)) => Ok("ptr".into()),
        Some(Type::Block(_)) => Ok("ptr".into()),
        Some(Type::Struct { .. }) => Ok(format!("%t{id}")),
        Some(Type::Array { element, length }) => {
            Ok(format!("[{length} x {}]", ty(module, *element, target)?))
        }
        Some(Type::Opaque(name)) => Err(format!(
            "opaque struct `{name}` has no LLVM value type; only pointers to it are supported"
        )),
        None => Err("unsupported LLVM backend type".into()),
    }
}

fn int_width(ty: &Type) -> Option<u32> {
    Some(match ty {
        Type::I8 | Type::CChar | Type::CSChar | Type::CUChar => 8,
        Type::CShort | Type::CUShort => 16,
        Type::I32 | Type::CInt | Type::CUInt => 32,
        Type::I64
        | Type::CLong
        | Type::CULong
        | Type::CLongLong
        | Type::CULongLong => 64,
        _ => return None,
    })
}

fn llvm_float(value: f64) -> String {
    let mut text = format!("{value:?}");
    if let Some(position) = text.find('e') {
        if !text[..position].contains('.') {
            text.insert(position, '.');
            text.insert(position + 1, '0');
        }
    } else if !text.contains('.') {
        text.push_str(".0");
    }
    text
}

fn zero_literal(ty: &Type) -> Result<String, String> {
    Ok(match ty {
        Type::Bool => "i1 false".into(),
        Type::CFloat => "float 0.0".into(),
        Type::CDouble | Type::CLongDouble => "double 0.0".into(),
        Type::Pointer(_) | Type::Function(_) | Type::Block(_) => "ptr null".into(),
        Type::Struct { .. } | Type::Array { .. } => "zeroinitializer".into(),
        other => match int_width(other) {
            Some(width) => format!("i{width} 0"),
            None => return Err("zero initializer requires a complete object type".into()),
        },
    })
}

fn global_initializer(
    module: &Module,
    symbol: &tuir::GlobalSymbol,
    model: DataModel,
    target: Option<&Target>,
) -> Result<String, String> {
    let Some(ty) = module.types.get(symbol.ty) else {
        return Err("global references a missing type".into());
    };
    if symbol.init.len() == 1 && matches!(symbol.init[0], GlobalItem::Zero) {
        return Ok("zeroinitializer".into());
    }
    match ty {
        Type::Struct { fields, .. } => {
            if struct_is_custom(module, symbol.ty, model) {
                return custom_struct_initializer(module, symbol.ty, &symbol.init, model, target);
            }
            if symbol.init.len() != fields.len() {
                return Err("global struct initializer arity mismatch".into());
            }
            let items = symbol
                .init
                .iter()
                .zip(fields)
                .map(|(item, field)| global_value(module, item, field.ty, model, target))
                .collect::<Result<Vec<_>, String>>()?
                .join(", ");
            Ok(format!("{{ {items} }}"))
        }
        Type::Array { element, length } => {
            if symbol.init.len() as u64 != *length {
                return Err("global array initializer arity mismatch".into());
            }
            let items = symbol
                .init
                .iter()
                .map(|item| global_value(module, item, *element, model, target))
                .collect::<Result<Vec<_>, String>>()?
                .join(", ");
            Ok(format!("[{items}]"))
        }
        _ => {
            if symbol.init.len() != 1 {
                return Err("scalar global requires exactly one initializer".into());
            }
            // The declaration already spells `global <type>`; a scalar's
            // initializer is a bare literal there, not a typed constant.
            bare_global_value(module, &symbol.init[0], symbol.ty)
        }
    }
}

/// Constant for a layout-generated aggregate: every skeleton member takes its
/// field's value, while padding and bit-field byte runs are zero.
fn custom_struct_initializer(
    module: &Module,
    ty: usize,
    init: &[GlobalItem],
    model: DataModel,
    target: Option<&Target>,
) -> Result<String, String> {
    let Some(Type::Struct {
        fields, is_union, ..
    }) = module.types.get(ty)
    else {
        return Err("custom initializer requires a struct type".into());
    };
    let expected = if *is_union { 1 } else { fields.len() };
    if init.len() != expected {
        return Err("global struct initializer arity mismatch".into());
    }
    let skeleton = struct_skeleton(module, ty, model, target)?;
    if skeleton.members.is_empty() {
        return Ok("zeroinitializer".into());
    }
    let mut values = Vec::with_capacity(skeleton.members.len());
    for slot in &skeleton.slots {
        match slot {
            InitSlot::Field(index) => {
                let field = fields
                    .get(*index)
                    .ok_or("custom initializer references a missing field")?;
                let item = init
                    .get(*index)
                    .ok_or("custom initializer is missing a field item")?;
                values.push(global_value(module, item, field.ty, model, target)?);
            }
            InitSlot::Zero(member) => values.push(format!("{member} zeroinitializer")),
        }
    }
    let body = values.join(", ");
    // The declaration already spells the global's type; nested constants go
    // through `global_value`, which prefixes this body with `%tN`.
    Ok(if skeleton.packed {
        format!("<{{ {body} }}>")
    } else {
        format!("{{ {body} }}")
    })
}

fn bare_global_value(module: &Module, item: &GlobalItem, ty: usize) -> Result<String, String> {
    let Some(expected) = module.types.get(ty) else {
        return Err("global initializer references a missing type".into());
    };
    match item {
        GlobalItem::Zero => Ok("zeroinitializer".into()),
        GlobalItem::I32(value) => {
            if *expected == Type::Bool {
                return Ok((*value != 0).to_string());
            }
            int_width(expected).ok_or("integer initializer requires an integer field")?;
            Ok(value.to_string())
        }
        GlobalItem::I64(value) => {
            int_width(expected).ok_or("integer initializer requires an integer field")?;
            Ok(value.to_string())
        }
        GlobalItem::F32(bits) => {
            if *expected != Type::CFloat {
                return Err("f32 initializer requires a c_float field".into());
            }
            Ok(llvm_float(f32::from_bits(*bits) as f64))
        }
        GlobalItem::F64(bits) => {
            if !matches!(expected, Type::CDouble | Type::CLongDouble) {
                return Err("f64 initializer requires a c_double field".into());
            }
            Ok(llvm_float(f64::from_bits(*bits)))
        }
        GlobalItem::Address(GlobalRef::Function(function)) => {
            let target = module
                .functions
                .get(*function)
                .ok_or("global initializer references a missing function")?;
            Ok(format!("@{}", llvm_symbol(target.link_name())?))
        }
        GlobalItem::Address(GlobalRef::Global(global)) => {
            let target = module
                .globals
                .get(*global)
                .ok_or("global initializer references a missing global")?;
            match &target.data {
                GlobalData::Bytes(_) => Ok(format!("@.g{global}")),
                GlobalData::Symbol(symbol) => Ok(format!("@{}", llvm_symbol(&symbol.name)?)),
                GlobalData::Extern(symbol) => Ok(format!("@{}", llvm_symbol(&symbol.name)?)),
            }
        }
        GlobalItem::Aggregate(_) => Err("aggregate initializer requires a composite type".into()),
    }
}

fn global_value(
    module: &Module,
    item: &GlobalItem,
    ty: usize,
    model: DataModel,
    target: Option<&Target>,
) -> Result<String, String> {
    let Some(expected) = module.types.get(ty) else {
        return Err("global initializer references a missing type".into());
    };
    match item {
        // LLVM aggregate constants spell the type of every element
        // (LangRef "Array constants" / "Structure constants": each element is
        // `<ty> <val>`), so a nested zero row needs its own type prefix and a
        // bare `zeroinitializer` is only valid where the declaration already
        // supplies the type.
        GlobalItem::Zero if matches!(expected, Type::Struct { .. } | Type::Array { .. }) => {
            Ok(format!("{} zeroinitializer", crate::ty(module, ty, target)?))
        }
        GlobalItem::Zero => zero_literal(expected),
        GlobalItem::I32(value) => {
            if *expected == Type::Bool {
                return Ok(format!("i1 {}", *value != 0));
            }
            let width = int_width(expected).ok_or("integer initializer requires an integer field")?;
            Ok(format!("i{width} {value}"))
        }
        GlobalItem::I64(value) => {
            let width = int_width(expected).ok_or("integer initializer requires an integer field")?;
            Ok(format!("i{width} {value}"))
        }
        GlobalItem::F32(bits) => {
            if *expected != Type::CFloat {
                return Err("f32 initializer requires a c_float field".into());
            }
            Ok(format!("float {}", llvm_float(f32::from_bits(*bits) as f64)))
        }
        GlobalItem::F64(bits) => {
            if !matches!(expected, Type::CDouble | Type::CLongDouble) {
                return Err("f64 initializer requires a c_double field".into());
            }
            Ok(format!("double {}", llvm_float(f64::from_bits(*bits))))
        }
        GlobalItem::Address(GlobalRef::Function(function)) => {
            let target = module
                .functions
                .get(*function)
                .ok_or("global initializer references a missing function")?;
            Ok(format!("ptr @{}", llvm_symbol(target.link_name())?))
        }
        GlobalItem::Address(GlobalRef::Global(global)) => {
            let target = module
                .globals
                .get(*global)
                .ok_or("global initializer references a missing global")?;
            match &target.data {
                GlobalData::Bytes(_) => Ok(format!("ptr @.g{global}")),
                GlobalData::Symbol(symbol) => Ok(format!("ptr @{}", llvm_symbol(&symbol.name)?)),
                GlobalData::Extern(symbol) => Ok(format!("ptr @{}", llvm_symbol(&symbol.name)?)),
            }
        }
        GlobalItem::Aggregate(items) => match expected {
            Type::Struct { .. } if struct_is_custom(module, ty, model) => Ok(format!(
                "%t{ty} {}",
                custom_struct_initializer(module, ty, items, model, target)?
            )),
            Type::Struct { fields, .. } => {
                if items.len() != fields.len() {
                    return Err("aggregate initializer arity mismatch".into());
                }
                let values = items
                    .iter()
                    .zip(fields)
                    .map(|(item, field)| global_value(module, item, field.ty, model, target))
                    .collect::<Result<Vec<_>, String>>()?
                    .join(", ");
                // A nested named-struct constant needs its type spelled out;
                // a bare `{ ... }` only works where the context type is literal.
                Ok(format!("%t{ty} {{ {values} }}"))
            }
            Type::Array { element, length } => {
                if items.len() as u64 != *length {
                    return Err("aggregate initializer arity mismatch".into());
                }
                let values = items
                    .iter()
                    .map(|item| global_value(module, item, *element, model, target))
                    .collect::<Result<Vec<_>, String>>()?
                    .join(", ");
                // A nested array constant carries its own type; the caller's
                // declaration only spells the outermost global type.
                Ok(format!("{} [{values}]", crate::ty(module, ty, target)?))
            }
            _ => Err("aggregate initializer requires an aggregate field".into()),
        },
    }
}

fn fn_symbols(module: &Module, function: &Function) -> Result<HashMap<ValueId, String>, String> {
    let mut symbols = HashMap::new();
    for block in &function.blocks {
        for instruction in &block.instructions {
            if let Instruction::FnAddress {
                result,
                function: callee,
                ..
            } = instruction
            {
                let target = module
                    .functions
                    .get(*callee)
                    .ok_or("fn.address references a missing function")?;
                symbols.insert(*result, llvm_symbol(target.link_name())?);
            }
        }
    }
    Ok(symbols)
}

/// Renders a link name as an LLVM symbol. Names outside the bare identifier
/// alphabet (selector-mangled `$` method symbols, for example) are quoted so
/// they stay one token; LLVM only forbids `"` and `\` inside quoted names.
fn llvm_symbol(value: &str) -> Result<String, String> {
    if value.is_empty() {
        return Err("empty LLVM symbol name".into());
    }
    if valid_identifier(value) {
        return Ok(value.to_string());
    }
    let mut quoted = String::from("\"");
    for character in value.chars() {
        match character {
            '"' => quoted.push_str("\\22"),
            '\\' => quoted.push_str("\\5C"),
            character if character.is_ascii_graphic() => quoted.push(character),
            _ => return Err(format!("unsupported LLVM symbol name `{value}`")),
        }
    }
    quoted.push('"');
    Ok(quoted)
}

fn valid_identifier(value: &str) -> bool {
    let mut chars = value.chars();
    chars
        .next()
        .is_some_and(|c| c == '_' || c.is_ascii_alphabetic())
        && chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
}
fn operand(value: &Operand, fn_symbols: &HashMap<ValueId, String>) -> String {
    match value {
        Operand::Value(id) => fn_symbols
            .get(id)
            .map_or_else(|| format!("%v{id}"), |symbol| format!("@{symbol}")),
        Operand::I32(value) => value.to_string(),
        Operand::Bool(value) => if *value { "true" } else { "false" }.into(),
    }
}
