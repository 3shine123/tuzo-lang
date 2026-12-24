use std::collections::HashMap;
use std::fmt::Write;
use tuir::{
    DataModel, FloatBinOp, FloatCmpOp, Function, FunctionType, GlobalData, GlobalItem, GlobalRef,
    Instruction, IntBinOp, IntUnOp, Module, Operand, Terminator, Type, ValueId,
};

#[cfg(all(
    feature = "in-process-llvm",
    target_os = "macos",
    target_arch = "aarch64"
))]
pub mod native;

const CFSTRING_LAYOUT: &str = "{ ptr, i32, ptr, i64 }";

fn emit_cfstring(out: &mut String, id: usize, text: &str) {
    let (flags, length) = if text.is_ascii() && !text.as_bytes().contains(&0) {
        write!(
            out,
            "@.cfstr.bytes{id} = private unnamed_addr constant [{} x i8] c\"",
            text.len() + 1
        )
        .unwrap();
        for byte in text.bytes().chain(std::iter::once(0)) {
            write!(out, "\\{byte:02X}").unwrap();
        }
        out.push_str("\", section \"__TEXT,__cstring,cstring_literals\", align 1\n");
        (1992, text.len())
    } else {
        let length = text.encode_utf16().count();
        let units = text
            .encode_utf16()
            .chain(std::iter::once(0))
            .map(|unit| format!("i16 {unit}"))
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(out, "@.cfstr.bytes{id} = private unnamed_addr constant [{} x i16] [{units}], section \"__TEXT,__ustring\", align 2", length + 1).unwrap();
        (2000, length)
    };
    writeln!(out, "@.g{id} = private global {CFSTRING_LAYOUT} {{ ptr @__CFConstantStringClassReference, i32 {flags}, ptr @.cfstr.bytes{id}, i64 {length} }}, section \"__DATA,__cfstring\", align 8 #0").unwrap();
}

fn is_apple_arm64(triple: &str) -> bool {
    let os = triple
        .strip_prefix("arm64-apple-")
        .or_else(|| triple.strip_prefix("aarch64-apple-"));
    os.is_some_and(|os| os.starts_with("darwin") || os.starts_with("macosx"))
}

fn is_aarch64_linux(triple: &str) -> bool {
    matches!(triple, "aarch64-unknown-linux-gnu" | "aarch64-linux-gnu")
}

pub fn emit_llvm_ir(module: &Module, target_triple: Option<&str>) -> Result<String, String> {
    emit_llvm_ir_with_debug(module, target_triple, None)
}

pub fn emit_llvm_ir_with_debug(
    module: &Module,
    target_triple: Option<&str>,
    debug_optimized: Option<bool>,
) -> Result<String, String> {
    let mut debug = debug_optimized.map(|optimized| DebugInfo::new(&module.name, optimized));
    module.verify().map_err(|errors| {
        errors
            .into_iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("; ")
    })?;
    if target_triple == Some("aarch64-none-elf") {
        fn floating_storage(module: &Module, id: usize) -> bool {
            match &module.types[id] {
                Type::CFloat | Type::CDouble | Type::CLongDouble | Type::Complex(_) => true,
                Type::Array { element, .. } | Type::Atomic(element) => floating_storage(module, *element),
                Type::Struct { fields, .. } => fields.iter().any(|field| floating_storage(module, field.ty)),
                _ => false,
            }
        }
        let floating = |id| floating_storage(module, id);
        if module.values.iter().any(|value| floating(value.ty))
            || module.functions.iter().any(|function| {
                floating(function.signature.result) || function.signature.params.iter().copied().any(floating)
            })
        {
            return Err("aarch64-none-elf currently supports only general-purpose registers; floating-point values are unsupported".into());
        }
    }
    let c1 = module.uses_c1();
    let variadic_definition = module
        .functions
        .iter()
        .any(|f| f.external.is_none() && f.signature.variadic);
    let uses_va_list = module.types.contains(&Type::VaList);
    let uses_va_instructions = module
        .functions
        .iter()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.instructions)
        .any(|instruction| {
            matches!(
                instruction,
                Instruction::VaStart { .. }
                    | Instruction::VaArg { .. }
                    | Instruction::VaCopy { .. }
                    | Instruction::VaEnd { .. }
            )
        });
    let variadic_indirect_call = module
        .functions
        .iter()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.instructions)
        .any(|instruction| {
            let Instruction::CallIndirect { callee, .. } = instruction else {
                return false;
            };
            matches!(
                module.operand_type(callee).and_then(|ty| module.types.get(ty)),
                Some(Type::Function(signature)) if signature.variadic
            )
        });
    let c4c = variadic_definition || variadic_indirect_call || uses_va_list || uses_va_instructions;
    let aapcs64 = target_triple.is_some_and(is_aarch64_linux);
    if c4c && !aapcs64 && !target_triple.is_some_and(is_apple_arm64) {
        let feature = if variadic_definition {
            "variadic definitions"
        } else if variadic_indirect_call {
            "variadic indirect calls"
        } else {
            "va_list operations and storage"
        };
        return Err(format!(
            "{feature} require arm64-apple-darwin, aarch64-unknown-linux-gnu, or aarch64-linux-gnu (TUIR C4c)"
        ));
    }
    let uses_atomics = module.types.iter().any(|ty| matches!(ty, Type::Atomic(_)))
        || module.functions.iter().flat_map(|f| &f.blocks).any(|b| {
            b.instructions.iter().any(|instruction| {
                matches!(
                    instruction,
                    Instruction::AtomicInit { .. }
                        | Instruction::AtomicLoad { .. }
                        | Instruction::AtomicStore { .. }
                        | Instruction::AtomicRmw { .. }
                        | Instruction::AtomicCmpXchg { .. }
                )
            })
        });
    if uses_atomics
        && !target_triple.is_some_and(|triple| is_apple_arm64(triple) || is_aarch64_linux(triple))
    {
        return Err(
            "atomic types and operations require arm64-apple-darwin or AArch64 Linux (TUIR C5c)"
                .into(),
        );
    }
    let uses_cfstring = module.globals.iter().any(|g| g.cfstring_type().is_some());
    if uses_cfstring && !target_triple.is_some_and(is_apple_arm64) {
        return Err("CFSTR requires arm64-apple-darwin (TUIR C5d)".into());
    }
    let uses_bitint = module
        .types
        .iter()
        .any(|ty| matches!(ty, Type::BitInt { .. }));
    let external_c_bool = module.functions.iter().any(|function| {
        function.external.as_ref().is_some_and(|external| {
            external.domain == "c" && external.link_name != "llvm.memset.p0.i64"
        }) && function
            .signature
            .params
            .iter()
            .chain(std::iter::once(&function.signature.result))
            .any(|&id| module.types[id] == Type::Bool)
    });
    let target = match (
        c1 || c4c || uses_atomics || uses_cfstring || uses_bitint || external_c_bool,
        target_triple,
    ) {
        (true, Some(triple)) => Some(Target::parse(triple)?),
        (true, None) => {
            return Err("C1 modules need an explicit target; the host default is never used".into())
        }
        (false, _) => None,
    };
    let integer_signedness = |ty: &Type| match ty {
        // Clang Driver/ToolChains/Clang.cpp:isSignedCharDefault uses unsigned char on non-Darwin AArch64.
        Type::CChar => Some(!target.as_ref().is_some_and(|target| target.aapcs64)),
        other => other.signed_integer(),
    };
    let llvm_ty = |id: usize| ty(module, id, target.as_ref());
    let llvm_storage = |id: usize| storage_ty(module, id, target.as_ref());
    let data_model = target
        .as_ref()
        .map(Target::data_model)
        .unwrap_or_else(DataModel::host);
    // The frozen C4b ABI exists only for Darwin arm64; other targets reject a
    // by-value aggregate signature instead of approximating it.
    let abi_enabled = target
        .as_ref()
        .is_some_and(|target| target.arm64 || target.aapcs64);
    if module
        .functions
        .iter()
        .flat_map(|f| &f.blocks)
        .any(|b| !b.params.is_empty())
        || module.functions.iter().flat_map(|f| &f.blocks).any(|b| matches!(b.terminator, Some(Terminator::Branch { ref then_args, ref else_args, .. }) if !then_args.is_empty() || !else_args.is_empty()) || matches!(b.terminator, Some(Terminator::Jump { ref args, .. }) if !args.is_empty()))
    {
        return Err("LLVM textual backend does not support CFG block parameters".into());
    }
    // Aggregate `va_arg` is expanded inline (LLVM's `va_arg` cannot carry an
    // aggregate type on this target), so the memcpy every expansion needs is
    // declared here; 16-byte-aligned aggregates also round the cursor with
    // `llvm.ptrmask`.
    let mut va_memcpy = false;
    let mut va_ptrmask = false;
    if target.is_some() && !aapcs64 {
        for function in &module.functions {
            for block in &function.blocks {
                for instruction in &block.instructions {
                    let Instruction::VaArg { result, .. } = instruction else {
                        continue;
                    };
                    let value_ty = module.values[*result].ty;
                    if !matches!(
                        module.types.get(value_ty),
                        Some(Type::Struct { .. } | Type::Complex(_))
                    ) {
                        continue;
                    }
                    let info =
                        variadic_aggregate_info(module, value_ty, target.as_ref(), data_model)?;
                    va_memcpy = true;
                    va_ptrmask |= matches!(info.class, AggregateAbi::I128);
                }
            }
        }
    }
    let mut out = String::new();
    if let Some(triple) = target_triple {
        writeln!(out, "target triple = \"{triple}\"\n").unwrap();
    }
    if data_model.aapcs64 && uses_va_list {
        out.push_str("%tuzo.va_list = type { ptr, ptr, ptr, i32, i32 }\n");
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
                    .map(|field| llvm_storage(field.ty))
                    .collect::<Result<Vec<_>, _>>()?
                    .join(", ");
                writeln!(out, "%t{id} = type {{ {fields} }}").unwrap();
            }
        }
    }
    let arc_instructions = || {
        module
            .functions
            .iter()
            .flat_map(|f| &f.blocks)
            .flat_map(|b| &b.instructions)
    };
    for (runtime, returns_pointer, used) in [
        (
            "tuzo_release",
            false,
            arc_instructions().any(|inst| {
                matches!(
                    inst,
                    Instruction::ArcLocal {
                        op: tuir::ArcLocalOp::Release,
                        ..
                    } | Instruction::ArcSlot {
                        op: tuir::ArcSlotOp::Drop
                            | tuir::ArcSlotOp::ReplaceOwned(_)
                            | tuir::ArcSlotOp::ReplaceBorrowed(_),
                        ..
                    } | Instruction::ArcField { .. }
                )
            }),
        ),
        (
            "tuzo_retain",
            true,
            arc_instructions().any(|inst| {
                matches!(
                    inst,
                    Instruction::ArcSlot {
                        op: tuir::ArcSlotOp::ReplaceBorrowed(_),
                        ..
                    } | Instruction::ArcField {
                        op: tuir::ArcFieldOp::ReplaceBorrowed(_),
                        ..
                    }
                )
            }),
        ),
    ] {
        if !used {
            continue;
        }
        let result = if returns_pointer { "ptr" } else { "void" };
        let mut declared = false;
        for function in &module.functions {
            let symbol = function
                .external
                .as_ref()
                .map_or(function.name.as_str(), |ext| ext.link_name.as_str());
            if symbol == runtime {
                let result_ok = match module.types[function.signature.result] {
                    Type::Pointer(_) => returns_pointer,
                    Type::Void => !returns_pointer,
                    _ => false,
                };
                if function.external.is_none()
                    || function.signature.variadic
                    || function.signature.params.len() != 1
                    || !matches!(module.types[function.signature.params[0]], Type::Pointer(_))
                    || !result_ok
                {
                    return Err(format!(
                        "local ARC requires the runtime signature {result} {runtime}(ptr)"
                    ));
                }
                declared = true;
            }
        }
        if !declared {
            writeln!(out, "declare {result} @{runtime}(ptr)").unwrap();
        }
    }
    if module
        .functions
        .iter()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.instructions)
        .any(|inst| matches!(inst, Instruction::StackSave { .. }))
    {
        out.push_str(
            "declare ptr @llvm.stacksave.p0()\ndeclare void @llvm.stackrestore.p0(ptr)\n\n",
        );
    }
    if uses_va_list {
        out.push_str("declare void @llvm.va_start(ptr)\ndeclare void @llvm.va_copy(ptr, ptr)\ndeclare void @llvm.va_end(ptr)\n\n");
    }
    if va_memcpy {
        out.push_str("declare void @llvm.memcpy.p0.p0.i64(ptr, ptr, i64, i1)\n");
    }
    if va_ptrmask {
        out.push_str("declare ptr @llvm.ptrmask.p0.i64(ptr, i64)\n");
    }
    if va_memcpy || va_ptrmask {
        out.push('\n');
    }
    if module
        .types
        .iter()
        .any(|ty| matches!(ty, Type::Struct { .. }))
    {
        out.push('\n');
    }
    if uses_cfstring {
        if module.globals.iter().any(|g| {
            g.symbol()
                .is_some_and(|s| s.name == "__CFConstantStringClassReference")
                || g.extern_symbol()
                    .is_some_and(|s| s.name == "__CFConstantStringClassReference")
        }) || module
            .functions
            .iter()
            .any(|f| f.link_name() == "__CFConstantStringClassReference")
        {
            return Err(
                "CFSTR conflicts with a declaration of __CFConstantStringClassReference".into(),
            );
        }
        out.push_str("@__CFConstantStringClassReference = external global [0 x i32]\n");
    }
    for (id, global) in module.globals.iter().enumerate() {
        match &global.data {
            GlobalData::CfString { text, .. } => emit_cfstring(&mut out, id, text),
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
                let selected_union = symbol.init.iter().any(GlobalItem::contains_selected_union);
                let init = if selected_union {
                    let root = match symbol.init.as_slice() {
                        [item @ GlobalItem::Union { .. }]
                            if matches!(
                                module.types[symbol.ty],
                                Type::Struct { is_union: true, .. }
                            ) =>
                        {
                            item.clone()
                        }
                        items => GlobalItem::Aggregate(items.to_vec()),
                    };
                    selected_union_storage(module, &root, symbol.ty, data_model, target.as_ref())?.1
                } else {
                    format!(
                        "{} {}",
                        llvm_storage(symbol.ty)?,
                        global_initializer(module, symbol, data_model, target.as_ref())?
                    )
                };
                let align = symbol
                    .align
                    .or(selected_union.then_some(1))
                    .map(|align| {
                        let natural = tuir::type_size_align(module, symbol.ty, data_model)
                            .map_or(1, |(_, align)| align);
                        align.max(natural)
                    })
                    .or_else(|| explicit_align(module, symbol.ty, data_model))
                    .map(|align| format!(", align {align}"))
                    .unwrap_or_default();
                writeln!(
                    out,
                    "@{} = {linkage}{}global {init}{align}",
                    llvm_symbol(&symbol.name)?,
                    if symbol.thread_local {
                        "thread_local "
                    } else {
                        ""
                    },
                )
                .unwrap();
            }
            GlobalData::Extern(symbol) => {
                writeln!(
                    out,
                    "@{} = {} {}global {}",
                    llvm_symbol(&symbol.name)?,
                    if symbol.weak {
                        "extern_weak"
                    } else {
                        "external"
                    },
                    if symbol.thread_local {
                        "thread_local "
                    } else {
                        ""
                    },
                    llvm_storage(symbol.ty)?
                )
                .unwrap();
            }
        }
    }
    if module.globals.iter().any(|global| match &global.data {
        GlobalData::Symbol(symbol) => symbol.thread_local,
        GlobalData::Extern(symbol) => symbol.thread_local,
        GlobalData::Bytes(_) | GlobalData::CfString { .. } => false,
    }) {
        out.push_str("declare ptr @llvm.threadlocal.address.p0(ptr)\n");
    }
    let mut constructors = Vec::new();
    let mut destructors = Vec::new();
    for (entries, list) in [
        (&module.constructors, &mut constructors),
        (&module.destructors, &mut destructors),
    ] {
        for &(id, priority) in entries {
            list.push((priority, llvm_symbol(&module.functions[id].name)?));
        }
    }
    if !destructors.is_empty() && target_triple.is_some_and(is_apple_arm64) {
        // ItaniumCXXABI.cpp:registerGlobalDtorsWithAtExit registers callbacks in constructor priority order on Darwin.
        out.push_str(
            "@__dso_handle = external hidden global i8\ndeclare i32 @__cxa_atexit(ptr, ptr, ptr)\n",
        );
        for (index, (priority, symbol)) in destructors.drain(..).enumerate() {
            let wrapper = format!(".tuzo.dtor.{index}");
            writeln!(out, "define internal void @{wrapper}() {{\n  call i32 @__cxa_atexit(ptr @{symbol}, ptr null, ptr @__dso_handle)\n  ret void\n}}")
                .unwrap();
            constructors.push((priority, wrapper));
        }
    }
    for (name, entries) in [("ctors", &constructors), ("dtors", &destructors)] {
        if entries.is_empty() {
            continue;
        }
        let rendered = entries
            .iter()
            .map(|(priority, symbol)| {
                format!("{{ i32, ptr, ptr }} {{ i32 {priority}, ptr @{symbol}, ptr null }}")
            })
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(
            out,
            "@llvm.global_{name} = appending global [{} x {{ i32, ptr, ptr }}] [{rendered}]",
            entries.len()
        )
        .unwrap();
    }
    if !module.globals.is_empty() || !module.constructors.is_empty() {
        out.push('\n');
    }
    for (function_id, function) in module.functions.iter().enumerate() {
        let abi = signature_abi(
            module,
            &function.signature,
            target.as_ref(),
            data_model,
            abi_enabled,
        )?;
        let result_extension =
            scalar_abi_extension(module, function.signature.result, target.as_ref());
        if let Some(symbol) = &function.external {
            let link = llvm_symbol(&symbol.link_name)?;
            let mut params: Vec<String> = Vec::new();
            if let ResultAbi::Sret { ty, align } = &abi.result {
                params.push(format!("ptr sret({ty}) align {align}"));
            }
            for (index, param) in function.signature.params.iter().enumerate() {
                params.push(match abi.params[index] {
                    ParamAbi::Plain => format!(
                        "{} {}",
                        llvm_ty(*param)?,
                        scalar_abi_extension(module, *param, target.as_ref())
                    )
                    .trim_end()
                    .to_string(),
                    ParamAbi::Aggregate(info) => info.param_ty_with_attrs(),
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
            let linkage = if function.linkage == tuir::Linkage::Weak {
                "extern_weak "
            } else {
                ""
            };
            writeln!(
                out,
                "declare {linkage}{result_extension}{} @{link}({params})",
                abi.result.llvm_ty()
            )
            .unwrap();
            continue;
        }
        let symbol = llvm_symbol(&function.name)?;
        let linkage = match function.linkage {
            tuir::Linkage::Internal => "internal ",
            tuir::Linkage::External => "",
            tuir::Linkage::Weak => "weak ",
        };
        write!(
            out,
            "define {linkage}{result_extension}{} @{symbol}(",
            abi.result.llvm_ty()
        )
        .unwrap();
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
                ParamAbi::Plain if data_model.aapcs64 && module.types[module.values[*value].ty] == Type::VaList => {
                    write!(out, "ptr %v{value}").unwrap();
                }
                ParamAbi::Plain => {
                    let parameter = &module.values[*value];
                    let attr = if matches!(
                        parameter.kind,
                        tuir::ValueKind::Parameter { noalias: true, .. }
                    ) {
                        " noalias"
                    } else {
                        ""
                    };
                    write!(
                        out,
                        "{}{attr} {}%v{value}",
                        llvm_ty(parameter.ty)?,
                        scalar_abi_extension(module, parameter.ty, target.as_ref())
                    )
                    .unwrap();
                }
                ParamAbi::Aggregate(info) => {
                    write!(out, "{} %a{value}", info.param_ty_with_attrs()).unwrap();
                }
            }
        }
        if function.signature.variadic {
            if !first_param {
                out.push_str(", ");
            }
            out.push_str("...");
        }
        out.push(')');
        let scope = debug.as_mut().and_then(|debug| {
            let origin = function.origin.as_ref()?;
            let name = module.debug_names.get(&function_id);
            if origin.synthetic && name.is_none() {
                return None;
            }
            Some(debug.subprogram(function, name.map(String::as_str), origin))
        });
        if let Some(scope) = scope {
            write!(out, " !dbg !{scope}").unwrap();
        }
        out.push_str(" {\n");
        let fn_symbols = fn_symbols(module, function)?;
        let local_pointer_sources = local_pointer_sources(module, function);
        let address_alignment =
            |address| address_alignment(module, address, data_model, &local_pointer_sources);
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
                        result,
                        element,
                        align,
                        ..
                    } = instruction
                    {
                        // Clang CGDecl.cpp, EmitAutoVarAlloca: use the declaration alignment for stack storage.
                        let align = (*align)
                            .max(explicit_align(module, *element, data_model))
                            .map(|align| format!(", align {align}"))
                            .unwrap_or_default();
                        writeln!(
                            out,
                            "  %v{result} = alloca {}{align}",
                            llvm_storage(*element)?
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
                // Aggregate `va_arg` results are rebuilt in a fixed slot, so
                // the cursor walk never leaves an alloca inside a loop body.
                for instruction in function.blocks.iter().flat_map(|block| &block.instructions) {
                    let Instruction::VaArg { result, .. } = instruction else {
                        continue;
                    };
                    let value_ty = module.values[*result].ty;
                    if target.is_none()
                        || !matches!(
                            module.types.get(value_ty),
                            Some(Type::Struct { .. } | Type::Complex(_))
                        )
                    {
                        continue;
                    }
                    let info =
                        variadic_aggregate_info(module, value_ty, target.as_ref(), data_model)?;
                    writeln!(
                        out,
                        "  %vas{result} = alloca {}, align {}",
                        llvm_ty(value_ty)?,
                        info.align
                    )
                    .unwrap();
                }
                for slot in &abi_slots {
                    out.push_str(slot);
                    out.push('\n');
                }
            }
            for (instruction_index, instruction) in block.instructions.iter().enumerate() {
                let start = out.len();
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
                        let signed = module
                            .types
                            .get(*const_ty)
                            .and_then(integer_signedness)
                            .unwrap_or(false);
                        let (low, high) = if width == 128 {
                            (i128::MIN, i128::MAX)
                        } else if signed {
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
                        // Clang CGExprScalar.cpp VisitFloatingLiteral preserves the rounded bits in ConstantFP.
                        let (int_ty, bits) =
                            if matches!(module.types.get(*const_ty), Some(Type::CFloat)) {
                                let parsed: f32 = value
                                    .parse()
                                    .map_err(|_| format!("invalid float.const `{value}`"))?;
                                if !parsed.is_finite() {
                                    return Err(format!("float.const {value} rounds to infinity"));
                                }
                                ("i32", u128::from(parsed.to_bits()))
                            } else if llvm == "fp128" {
                                use rustc_apfloat::{ieee::Quad, Float};
                                let parsed: Quad = value
                                    .parse()
                                    .map_err(|_| format!("invalid float.const `{value}`"))?;
                                if !parsed.is_finite() {
                                    return Err(format!("float.const {value} rounds to infinity"));
                                }
                                ("i128", parsed.to_bits())
                            } else if llvm == "x86_fp80" {
                                use rustc_apfloat::{ieee::X87DoubleExtended, Float};
                                let parsed: X87DoubleExtended = value
                                    .parse()
                                    .map_err(|_| format!("invalid float.const `{value}`"))?;
                                if !parsed.is_finite() {
                                    return Err(format!("float.const {value} rounds to infinity"));
                                }
                                ("i80", parsed.to_bits())
                            } else if matches!(module.types.get(*const_ty), Some(Type::CLongDouble)) {
                                use rustc_apfloat::{ieee::Double, Float};
                                let parsed: Double = value
                                    .parse()
                                    .map_err(|_| format!("invalid float.const `{value}`"))?;
                                if !parsed.is_finite() {
                                    return Err(format!("float.const {value} rounds to infinity"));
                                }
                                ("i64", parsed.to_bits())
                            } else {
                                let parsed: f64 = value
                                    .parse()
                                    .map_err(|_| format!("invalid float.const `{value}`"))?;
                                if !parsed.is_finite() {
                                    return Err(format!("float.const {value} rounds to infinity"));
                                }
                                ("i64", u128::from(parsed.to_bits()))
                            };
                        writeln!(out, "  %v{result} = bitcast {int_ty} {bits} to {llvm}").unwrap();
                    }
                    Instruction::CheckedInt {
                        result,
                        op,
                        address,
                        lhs,
                        rhs,
                        volatile,
                        ..
                    } => {
                        let lhs_ty = module.operand_type(lhs).unwrap();
                        let rhs_ty = module.operand_type(rhs).unwrap();
                        let Type::Pointer(dest_ty) =
                            module.types[module.operand_type(address).unwrap()]
                        else {
                            unreachable!("verified checked arithmetic address")
                        };
                        let signed = |id| integer_signedness(&module.types[id]) == Some(true);
                        let width = |id| integer_width(module, id).unwrap();
                        let lhs_bits = width(lhs_ty);
                        let rhs_bits = width(rhs_ty);
                        let dest_bits = width(dest_ty);
                        let unsigned_product =
                            *op == IntBinOp::Mul && !signed(lhs_ty) && !signed(rhs_ty);
                        // Clang CGBuiltin.cpp, EmitBuiltinExpr: compare the mathematical result with the destination range and store the low bits unconditionally.
                        let exact_bits = if *op == IntBinOp::Mul {
                            lhs_bits + rhs_bits
                        } else {
                            (lhs_bits + u32::from(!signed(lhs_ty)))
                                .max(rhs_bits + u32::from(!signed(rhs_ty)))
                                + 1
                        };
                        let wide = exact_bits
                            .max(dest_bits + u32::from(!unsigned_product && !signed(dest_ty)));
                        let stem = format!("%checked.{result}");
                        for (label, input, ty) in [("lhs", lhs, lhs_ty), ("rhs", rhs, rhs_ty)] {
                            let ext = if signed(ty) { "sext" } else { "zext" };
                            writeln!(
                                out,
                                "  {stem}.{label} = {ext} i{} {} to i{wide}",
                                width(ty),
                                operand(input)
                            )
                            .unwrap();
                        }
                        writeln!(
                            out,
                            "  {stem}.exact = {} i{wide} {stem}.lhs, {stem}.rhs",
                            op.opcode()
                        )
                        .unwrap();
                        let upper = (1u128 << (dest_bits - u32::from(signed(dest_ty)))) - 1;
                        if unsigned_product {
                            writeln!(out, "  %v{result} = icmp ugt i{wide} {stem}.exact, {upper}")
                                .unwrap();
                        } else {
                            let lower = if signed(dest_ty) {
                                -(1i128 << (dest_bits - 1))
                            } else {
                                0
                            };
                            writeln!(out, "  {stem}.low = icmp slt i{wide} {stem}.exact, {lower}")
                                .unwrap();
                            writeln!(
                                out,
                                "  {stem}.high = icmp sgt i{wide} {stem}.exact, {upper}"
                            )
                            .unwrap();
                            writeln!(out, "  %v{result} = or i1 {stem}.low, {stem}.high").unwrap();
                        }
                        let mut stored = format!("{stem}.exact");
                        let mut storage_ty = format!("i{dest_bits}");
                        if wide != dest_bits {
                            writeln!(
                                out,
                                "  {stem}.narrow = trunc i{wide} {stored} to {storage_ty}"
                            )
                            .unwrap();
                            stored = format!("{stem}.narrow");
                        }
                        let storage = if module.types[dest_ty] == Type::Bool {
                            Some(("i8".into(), "zext"))
                        } else {
                            bitint_storage(module, dest_ty)
                        };
                        if let Some((storage, extend)) = storage {
                            writeln!(
                                out,
                                "  {stem}.store = {extend} {storage_ty} {stored} to {storage}"
                            )
                            .unwrap();
                            stored = format!("{stem}.store");
                            storage_ty = storage;
                        }
                        let qualifier = if *volatile { " volatile" } else { "" };
                        writeln!(
                            out,
                            "  store{qualifier} {storage_ty} {stored}, ptr {}, align {}",
                            operand(address),
                            address_alignment(address)
                        )
                        .unwrap();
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
                            IntUnOp::Not => {
                                writeln!(out, "  %v{result} = xor {llvm} {}, -1", operand(value))
                                    .unwrap()
                            }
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
                        result, value, ty, ..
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
                        let opcode =
                            match (float_width(&source_llvm), float_width(&target_llvm)) {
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
                        } else if module.types.get(source).and_then(integer_signedness)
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
                        let opcode = if module.types.get(*target_ty).and_then(integer_signedness)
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
                    Instruction::FloatToBool { result, value, .. } => {
                        let source = module
                            .operand_type(value)
                            .ok_or("unknown fp.to_bool source")?;
                        writeln!(
                            out,
                            "  %v{result} = fcmp une {} {}, zeroinitializer",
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
                            .or_else(|| matches!(source_ty, Type::Function(_)).then_some((8, 8)))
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
                        llvm_ty(module.operand_type(lhs).ok_or("unknown comparison type")?)?,
                        operand(lhs),
                        operand(rhs)
                    )
                    .unwrap(),
                    Instruction::CompareLt {
                        result, lhs, rhs, ..
                    } => {
                        let lhs_ty = module.operand_type(lhs).ok_or("unknown comparison type")?;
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
                        let is_aggregate = target.is_some()
                            && matches!(
                                module.types.get(ty),
                                Some(Type::Struct { .. } | Type::Complex(_))
                            );
                        if aapcs64 {
                            emit_aapcs64_va_arg(
                                &mut out,
                                module,
                                ty,
                                *result,
                                *list,
                                target.as_ref(),
                                data_model,
                            )?;
                        } else if let Some((storage, _)) = bitint_storage(module, ty) {
                            writeln!(
                                out,
                                "  %va{result}.integer = va_arg ptr %v{list}, {storage}"
                            )
                            .unwrap();
                            writeln!(
                                out,
                                "  %v{result} = trunc {storage} %va{result}.integer to {}",
                                llvm_ty(ty)?
                            )
                            .unwrap();
                        } else if !is_aggregate {
                            writeln!(out, "  %v{result} = va_arg ptr %v{list}, {}", llvm_ty(ty)?)
                                .unwrap();
                        } else {
                            // LLVM's `va_arg` cannot carry an aggregate type on
                            // this target; expand the Darwin arm64 anonymous-
                            // argument walk (advance, optional realignment,
                            // then a byte copy) exactly as clang does.
                            let info =
                                variadic_aggregate_info(module, ty, target.as_ref(), data_model)?;
                            let aggregate_ty = llvm_ty(ty)?;
                            let advance = vararg_advance(&info);
                            writeln!(out, "  %va{result}.cur = load ptr, ptr %v{list}").unwrap();
                            let base = if matches!(info.class, AggregateAbi::I128) {
                                writeln!(
                                    out,
                                    "  %va{result}.off = getelementptr i8, ptr %va{result}.cur, i64 15"
                                )
                                .unwrap();
                                writeln!(
                                    out,
                                    "  %va{result}.al = call ptr @llvm.ptrmask.p0.i64(ptr %va{result}.off, i64 -16)"
                                )
                                .unwrap();
                                format!("%va{result}.al")
                            } else {
                                format!("%va{result}.cur")
                            };
                            writeln!(
                                out,
                                "  %va{result}.next = getelementptr i8, ptr {base}, i64 {advance}"
                            )
                            .unwrap();
                            writeln!(out, "  store ptr %va{result}.next, ptr %v{list}").unwrap();
                            let source = match info.class {
                                AggregateAbi::Indirect => {
                                    writeln!(
                                        out,
                                        "  %va{result}.ptr = load ptr, ptr %va{result}.cur"
                                    )
                                    .unwrap();
                                    format!("%va{result}.ptr")
                                }
                                _ => base,
                            };
                            writeln!(
                                out,
                                "  call void @llvm.memcpy.p0.p0.i64(ptr %vas{result}, ptr {source}, i64 {}, i1 false)",
                                info.size
                            )
                            .unwrap();
                            writeln!(
                                out,
                                "  %v{result} = load {aggregate_ty}, ptr %vas{result}, align {}",
                                info.align
                            )
                            .unwrap();
                        }
                    }
                    Instruction::VaCopy { dst, src, .. } => {
                        writeln!(out, "  call void @llvm.va_copy(ptr %v{dst}, ptr %v{src})")
                            .unwrap();
                    }
                    Instruction::InlineAsm {
                        result,
                        template,
                        constraints,
                        args,
                        side_effect,
                        ..
                    } => {
                        out.push_str("  ");
                        if let Some(id) = result {
                            write!(out, "%v{id} = ").unwrap();
                        }
                        let result_ty = match result {
                            Some(id) => llvm_ty(module.values[*id].ty)?,
                            None => "void".into(),
                        };
                        let effect = if *side_effect { " sideeffect" } else { "" };
                        write!(
                            out,
                            "call {result_ty} asm{effect} {}, {}(",
                            debug_string(template),
                            debug_string(constraints)
                        )
                        .unwrap();
                        for (index, arg) in args.iter().enumerate() {
                            if index != 0 {
                                out.push_str(", ");
                            }
                            let arg_ty = module
                                .operand_type(arg)
                                .ok_or("unknown asm argument type")?;
                            write!(out, "{} {}", llvm_ty(arg_ty)?, operand(arg)).unwrap();
                        }
                        out.push_str(")\n");
                    }
                    Instruction::VaEnd { list, .. } => {
                        writeln!(out, "  call void @llvm.va_end(ptr %v{list})").unwrap();
                    }
                    Instruction::Alloca { .. } => {}
                    Instruction::StackSave { result, .. } => {
                        writeln!(out, "  %v{result} = call ptr @llvm.stacksave.p0()").unwrap();
                    }
                    Instruction::StackRestore { token, .. } => {
                        writeln!(
                            out,
                            "  call void @llvm.stackrestore.p0(ptr {})",
                            operand(token)
                        )
                        .unwrap();
                    }
                    Instruction::ArrayAlloca {
                        result,
                        element,
                        count,
                        align,
                        ..
                    } => {
                        let (_, natural) = tuir::type_size_align(module, *element, data_model)
                            .ok_or("alloca.array requires a complete element type")?;
                        let align = natural.max(align.unwrap_or(1));
                        let count_ty = module
                            .operand_type(count)
                            .ok_or("alloca.array has an untyped count")?;
                        writeln!(
                            out,
                            "  %v{result} = alloca {}, {} {}, align {align}",
                            llvm_storage(*element)?,
                            llvm_storage(count_ty)?,
                            operand(count)
                        )
                        .unwrap();
                    }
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
                        result,
                        address,
                        volatile,
                        ..
                    } => {
                        let qualifier = if *volatile { " volatile" } else { "" };
                        let ptr_ty = module
                            .operand_type(address)
                            .ok_or("unknown load address type")?;
                        let Some(Type::Pointer(element)) = module.types.get(ptr_ty) else {
                            return Err("load address is not a pointer".into());
                        };
                        let alignment = address_alignment(address);
                        let align = format!(", align {alignment}");
                        let address = operand(address);
                        let value_ty = llvm_ty(*element)?;
                        if let (true, Type::Complex(component)) = (*volatile, &module.types[*element]) {
                            // Clang CGExprComplex.cpp, EmitLoadOfLValue: both components are volatile reads.
                            let component_ty = llvm_ty(*component)?;
                            let (size, _) = tuir::type_size_align(module, *component, data_model)
                                .ok_or("unknown complex component layout")?;
                            let imag_align = alignment.min(1u64 << size.trailing_zeros());
                            writeln!(out, "  %cx.real.{result} = load volatile {component_ty}, ptr {address}{align}").unwrap();
                            writeln!(out, "  %cx.imag.addr.{result} = getelementptr inbounds {value_ty}, ptr {address}, i32 0, i32 1").unwrap();
                            writeln!(out, "  %cx.imag.{result} = load volatile {component_ty}, ptr %cx.imag.addr.{result}, align {imag_align}").unwrap();
                            writeln!(out, "  %cx.pair.{result} = insertvalue {value_ty} poison, {component_ty} %cx.real.{result}, 0").unwrap();
                            writeln!(out, "  %v{result} = insertvalue {value_ty} %cx.pair.{result}, {component_ty} %cx.imag.{result}, 1").unwrap();
                        } else if module.types.get(*element) == Some(&Type::VaList)
                            && target.as_ref().is_some_and(|target| target.aapcs64)
                        {
                            writeln!(out, "  %v{result} = load{qualifier} %tuzo.va_list, ptr {address}{align}").unwrap();
                        } else if let Some((storage, _)) = bitint_storage(module, *element) {
                            writeln!(out, "  %bitint.load.{result} = load{qualifier} {storage}, ptr {address}{align}").unwrap();
                            writeln!(out, "  %v{result} = trunc {storage} %bitint.load.{result} to {value_ty}").unwrap();
                        } else {
                            writeln!(
                                out,
                                "  %v{result} = load{qualifier} {value_ty}, ptr {address}{align}"
                            )
                            .unwrap();
                        }
                    }
                    Instruction::ArcLocal {
                        op: tuir::ArcLocalOp::Release,
                        value,
                        ..
                    } => {
                        writeln!(out, "  call void @tuzo_release(ptr {})", operand(value)).unwrap();
                    }
                    Instruction::ArcLocal { .. } => {}
                    Instruction::ArcField { address, op, .. } => {
                        use tuir::ArcFieldOp;
                        let align = address_alignment(address);
                        let address = operand(address);
                        let old = format!("%arc.old.{block_id}.{instruction_index}");
                        let replacement = match op {
                            ArcFieldOp::ReplaceOwned(value) => operand(value),
                            ArcFieldOp::ReplaceBorrowed(value) => {
                                let value = operand(value);
                                writeln!(out, "  call ptr @tuzo_retain(ptr {value})").unwrap();
                                value
                            }
                            ArcFieldOp::Drop => "null".into(),
                        };
                        writeln!(out, "  {old} = load ptr, ptr {address}, align {align}").unwrap();
                        writeln!(
                            out,
                            "  store ptr {replacement}, ptr {address}, align {align}"
                        )
                        .unwrap();
                        writeln!(out, "  call void @tuzo_release(ptr {old})").unwrap();
                    }
                    Instruction::ArcSlot { address, op, .. } => {
                        use tuir::ArcSlotOp;
                        let address = operand(address);
                        let old = format!("%arc.old.{block_id}.{instruction_index}");
                        match op {
                            ArcSlotOp::Init(value) => {
                                writeln!(out, "  store ptr {}, ptr {address}", operand(value))
                                    .unwrap();
                            }
                            ArcSlotOp::ReplaceOwned(value) | ArcSlotOp::ReplaceBorrowed(value) => {
                                let value = operand(value);
                                if matches!(op, ArcSlotOp::ReplaceBorrowed(_)) {
                                    writeln!(out, "  call ptr @tuzo_retain(ptr {value})").unwrap();
                                }
                                writeln!(out, "  {old} = load ptr, ptr {address}").unwrap();
                                writeln!(out, "  store ptr {value}, ptr {address}").unwrap();
                                writeln!(out, "  call void @tuzo_release(ptr {old})").unwrap();
                            }
                            ArcSlotOp::Drop => {
                                writeln!(out, "  {old} = load ptr, ptr {address}").unwrap();
                                writeln!(out, "  call void @tuzo_release(ptr {old})").unwrap();
                            }
                            ArcSlotOp::Transfer => {}
                        }
                    }
                    Instruction::Store {
                        address,
                        value,
                        volatile,
                        ..
                    } => {
                        let qualifier = if *volatile { " volatile" } else { "" };
                        let value_ty = module
                            .operand_type(value)
                            .ok_or("unknown store value type")?;
                        let alignment = address_alignment(address);
                        let align = format!(", align {alignment}");
                        let address = operand(address);
                        let value = operand(value);
                        let scalar_ty = llvm_ty(value_ty)?;
                        if let (true, Type::Complex(component)) = (*volatile, &module.types[value_ty]) {
                            // Clang CGExprComplex.cpp, EmitStoreOfComplex: store real then imaginary.
                            let component_ty = llvm_ty(*component)?;
                            let (size, _) = tuir::type_size_align(module, *component, data_model)
                                .ok_or("unknown complex component layout")?;
                            let imag_align = alignment.min(1u64 << size.trailing_zeros());
                            let label = format!("{block_id}.{instruction_index}");
                            writeln!(out, "  %cx.store.real.{label} = extractvalue {scalar_ty} {value}, 0").unwrap();
                            writeln!(out, "  %cx.store.imag.{label} = extractvalue {scalar_ty} {value}, 1").unwrap();
                            writeln!(out, "  %cx.store.addr.{label} = getelementptr inbounds {scalar_ty}, ptr {address}, i32 0, i32 1").unwrap();
                            writeln!(out, "  store volatile {component_ty} %cx.store.real.{label}, ptr {address}{align}").unwrap();
                            writeln!(out, "  store volatile {component_ty} %cx.store.imag.{label}, ptr %cx.store.addr.{label}, align {imag_align}").unwrap();
                        } else if let Some((storage, extend)) = bitint_storage(module, value_ty) {
                            let stored = format!("%bitint.store.{block_id}.{instruction_index}");
                            writeln!(
                                out,
                                "  {stored} = {extend} {scalar_ty} {value} to {storage}"
                            )
                            .unwrap();
                            writeln!(
                                out,
                                "  store{qualifier} {storage} {stored}, ptr {address}{align}"
                            )
                            .unwrap();
                        } else {
                            writeln!(
                                out,
                                "  store{qualifier} {scalar_ty} {value}, ptr {address}{align}"
                            )
                            .unwrap();
                        }
                    }
                    Instruction::AtomicFence { order, scope, .. } => {
                        // Clang CGBuiltin.cpp, EmitBuiltinExpr: signal fences have single-thread scope.
                        let scope = match scope {
                            tuir::AtomicFenceScope::System => "",
                            tuir::AtomicFenceScope::SingleThread => "syncscope(\"singlethread\") ",
                        };
                        writeln!(out, "  fence {scope}{}", order.llvm_name()).unwrap();
                    }
                    Instruction::AtomicInit {
                        volatile,
                        address,
                        value,
                        ..
                    } => {
                        let qualifier = if *volatile { " volatile" } else { "" };
                        let (element, is_bool) = atomic_element(module, address)?;
                        let align = address_alignment(address);
                        if is_bool {
                            let seq = lowering_seq;
                            lowering_seq += 1;
                            writeln!(out, "  %as{seq} = zext i1 {} to i8", operand(value)).unwrap();
                            writeln!(
                                out,
                                "  store{qualifier} i8 %as{seq}, ptr {}, align {align}",
                                operand(address)
                            )
                            .unwrap();
                        } else {
                            writeln!(
                                out,
                                "  store{qualifier} {} {}, ptr {}, align {align}",
                                llvm_ty(element)?,
                                operand(value),
                                operand(address)
                            )
                            .unwrap();
                        }
                    }
                    Instruction::AtomicLoad {
                        volatile,
                        result,
                        address,
                        order,
                        ..
                    } => {
                        let qualifier = if *volatile { " volatile" } else { "" };
                        let (element, is_bool) = scalar_atomic_element(module, address)?;
                        let order = order.llvm_name();
                        let align = address_alignment(address);
                        if is_bool {
                            let seq = lowering_seq;
                            lowering_seq += 1;
                            writeln!(
                                out,
                                "  %al{seq} = load atomic{qualifier} i8, ptr {} {order}, align {align}",
                                operand(address)
                            )
                            .unwrap();
                            writeln!(out, "  %v{result} = trunc i8 %al{seq} to i1").unwrap();
                        } else {
                            writeln!(
                                out,
                                "  %v{result} = load atomic{qualifier} {}, ptr {} {order}, align {align}",
                                llvm_ty(element)?,
                                operand(address)
                            )
                            .unwrap();
                        }
                    }
                    Instruction::AtomicStore {
                        volatile,
                        address,
                        value,
                        order,
                        ..
                    } => {
                        let qualifier = if *volatile { " volatile" } else { "" };
                        let (element, is_bool) = scalar_atomic_element(module, address)?;
                        let order = order.llvm_name();
                        let align = address_alignment(address);
                        if is_bool {
                            let seq = lowering_seq;
                            lowering_seq += 1;
                            writeln!(out, "  %as{seq} = zext i1 {} to i8", operand(value)).unwrap();
                            writeln!(
                                out,
                                "  store atomic{qualifier} i8 %as{seq}, ptr {} {order}, align {align}",
                                operand(address)
                            )
                            .unwrap();
                        } else {
                            writeln!(
                                out,
                                "  store atomic{qualifier} {} {}, ptr {} {order}, align {align}",
                                llvm_ty(element)?,
                                operand(value),
                                operand(address)
                            )
                            .unwrap();
                        }
                    }
                    Instruction::AtomicRmw {
                        volatile,
                        result,
                        op,
                        order,
                        address,
                        value,
                        ..
                    } => {
                        let qualifier = if *volatile { " volatile" } else { "" };
                        let (element, is_bool) = scalar_atomic_element(module, address)?;
                        let order = order.llvm_name();
                        let align = address_alignment(address);
                        let opcode = op.text_name();
                        if let Type::Pointer(pointee) = module.types[element] {
                            if matches!(op, tuir::AtomicRmwOp::Add | tuir::AtomicRmwOp::Sub) {
                                let (stride, _) = tuir::type_size_align(
                                    module, pointee, data_model,
                                )
                                .ok_or("atomic pointer RMW requires a complete pointee (C5c)")?;
                                let label = format!("bb{block_id}.rmw{instruction_index}");
                                let address = operand(address);
                                let mut step = operand(value);
                                writeln!(out, "  br label %{label}.start\n{label}.start:").unwrap();
                                if *op == tuir::AtomicRmwOp::Sub {
                                    writeln!(out, "  %{label}.step = sub i64 0, {step}").unwrap();
                                    step = format!("%{label}.step");
                                }
                                let retry_order = if order == "seq_cst" {
                                    order
                                } else {
                                    "monotonic"
                                };
                                writeln!(out, "  %{label}.initial = load atomic{qualifier} ptr, ptr {address} {retry_order}, align {align}").unwrap();
                                writeln!(out, "  br label %{label}.retry\n{label}.retry:").unwrap();
                                writeln!(out, "  %v{result} = phi ptr [ %{label}.initial, %{label}.start ], [ %{label}.observed, %{label}.retry ]").unwrap();
                                // The C layout stride can include padding absent from the LLVM skeleton.
                                writeln!(out, "  %{label}.next = getelementptr [{stride} x i8], ptr %v{result}, i64 {step}").unwrap();
                                writeln!(out, "  %{label}.pair = cmpxchg{qualifier} ptr {address}, ptr %v{result}, ptr %{label}.next {order} {retry_order}, align {align}").unwrap();
                                writeln!(out, "  %{label}.observed = extractvalue {{ ptr, i1 }} %{label}.pair, 0").unwrap();
                                writeln!(
                                    out,
                                    "  %{label}.ok = extractvalue {{ ptr, i1 }} %{label}.pair, 1"
                                )
                                .unwrap();
                                writeln!(out, "  br i1 %{label}.ok, label %{label}.done, label %{label}.retry\n{label}.done:").unwrap();
                                if let (Some(debug), Some(scope)) = (&mut debug, scope) {
                                    debug.annotate(
                                        &mut out,
                                        start,
                                        scope,
                                        tuir::instruction_origin(instruction),
                                    );
                                }
                                continue;
                            }
                        }
                        if is_bool {
                            let seq = lowering_seq;
                            lowering_seq += 1;
                            writeln!(out, "  %ar{seq} = zext i1 {} to i8", operand(value)).unwrap();
                            writeln!(
                                out,
                                "  %al{seq} = atomicrmw{qualifier} {opcode} ptr {}, i8 %ar{seq} {order}, align {align}",
                                operand(address)
                            )
                            .unwrap();
                            writeln!(out, "  %v{result} = trunc i8 %al{seq} to i1").unwrap();
                        } else {
                            // The operand's own type carries the step: element
                            // type for integer updates, `c_long` for pointer
                            // add/sub, the pointer type for `xchg`.
                            let value_ty = module
                                .operand_type(value)
                                .ok_or("unknown atomic rmw value type")?;
                            writeln!(
                                out,
                                "  %v{result} = atomicrmw{qualifier} {opcode} ptr {}, {} {} {order}, align {align}",
                                operand(address),
                                llvm_ty(value_ty)?,
                                operand(value)
                            )
                            .unwrap();
                        }
                    }
                    Instruction::AtomicCmpXchg {
                        volatile,
                        result,
                        weak,
                        address,
                        expected,
                        desired,
                        success_order,
                        failure_order,
                        ..
                    } => {
                        let success_order = success_order.llvm_name();
                        let failure_order = failure_order.llvm_name();
                        let qualifier = if *volatile { " volatile" } else { "" };
                        let (element, is_bool) = atomic_element(module, address)?;
                        let storage = if is_bool {
                            "i8".to_string()
                        } else {
                            llvm_ty(element)?
                        };
                        let expected_align = address_alignment(expected);
                        let seq = lowering_seq;
                        lowering_seq += 1;
                        // `expected` is read exactly once, and only rewritten on
                        // the failure edge (`tuir_spec.md` §8.24).
                        let expected_value = if is_bool {
                            writeln!(
                                out,
                                "  %ac{seq}.exp.b = load i1, ptr {}, align {expected_align}",
                                operand(expected)
                            )
                            .unwrap();
                            writeln!(out, "  %ac{seq}.exp = zext i1 %ac{seq}.exp.b to i8").unwrap();
                            format!("%ac{seq}.exp")
                        } else {
                            writeln!(
                                out,
                                "  %ac{seq}.exp = load {storage}, ptr {}, align {expected_align}",
                                operand(expected)
                            )
                            .unwrap();
                            format!("%ac{seq}.exp")
                        };
                        let desired_value = if is_bool {
                            writeln!(out, "  %ac{seq}.des = zext i1 {} to i8", operand(desired))
                                .unwrap();
                            format!("%ac{seq}.des")
                        } else {
                            operand(desired)
                        };
                        writeln!(
                            out,
                            "  %ac{seq}.cmp = cmpxchg {weak}{vol}ptr {}, {storage} {expected_value}, {storage} {desired_value} {success_order} {failure_order}",
                            operand(address),
                            weak = if *weak { "weak " } else { "" },
                            vol = if qualifier.is_empty() { "" } else { "volatile " }
                        )
                        .unwrap();
                        let cont = format!("bb{block_id}.cx{instruction_index}");
                        writeln!(
                            out,
                            "  %v{result} = extractvalue {{ {storage}, i1 }} %ac{seq}.cmp, 1"
                        )
                        .unwrap();
                        writeln!(out, "  br i1 %v{result}, label %{cont}, label %{cont}.fail")
                            .unwrap();
                        writeln!(out, "{cont}.fail:").unwrap();
                        writeln!(
                            out,
                            "  %ac{seq}.obs = extractvalue {{ {storage}, i1 }} %ac{seq}.cmp, 0"
                        )
                        .unwrap();
                        if is_bool {
                            writeln!(out, "  %ac{seq}.obs.b = trunc i8 %ac{seq}.obs to i1")
                                .unwrap();
                            writeln!(
                                out,
                                "  store i1 %ac{seq}.obs.b, ptr {}, align {expected_align}",
                                operand(expected)
                            )
                            .unwrap();
                        } else {
                            writeln!(
                                out,
                                "  store {storage} %ac{seq}.obs, ptr {}, align {expected_align}",
                                operand(expected)
                            )
                            .unwrap();
                        }
                        writeln!(out, "  br label %{cont}").unwrap();
                        writeln!(out, "{cont}:").unwrap();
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
                            GlobalData::CfString { .. } => writeln!(out, "  %v{result} = getelementptr inbounds {CFSTRING_LAYOUT}, ptr @.g{global}, i32 0").unwrap(),
                            GlobalData::Symbol(symbol) if symbol.thread_local => writeln!(
                                out,
                                "  %v{result} = call ptr @llvm.threadlocal.address.p0(ptr @{})",
                                llvm_symbol(&symbol.name)?
                            )
                            .unwrap(),
                            GlobalData::Symbol(symbol) => writeln!(
                                out,
                                "  %v{result} = getelementptr inbounds {}, ptr @{}, i32 0",
                                llvm_storage(symbol.ty)?,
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
                                llvm_storage(symbol.ty)?,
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
                        if !matches!(
                            module.types.get(*struct_ty),
                            Some(Type::Struct { .. } | Type::Complex(_))
                        ) {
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
                                "  %v{result} = getelementptr inbounds {}, ptr {}, i32 0, i32 {field}",
                                ty(module, *struct_ty, target.as_ref())?, operand(base)
                            )
                            .unwrap();
                        }
                    }
                    Instruction::ArrayDecay {
                        result, address, ..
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
                    Instruction::PtrIntCast {
                        result,
                        value,
                        target,
                        ..
                    } => {
                        let source = module
                            .operand_type(value)
                            .ok_or("unknown cast operand type")?;
                        // Clang CGExprScalar.cpp VisitCastExpr uses ptrtoint for function pointers too.
                        let opcode =
                            if matches!(module.types[source], Type::Pointer(_) | Type::Function(_))
                            {
                                "ptrtoint"
                            } else {
                                "inttoptr"
                            };
                        writeln!(
                            out,
                            "  %v{result} = {opcode} {} {} to {}",
                            llvm_ty(source)?,
                            operand(value),
                            llvm_ty(*target)?
                        )
                        .unwrap();
                    }
                    Instruction::PtrCast { result, value, .. } => {
                        writeln!(out, "  %v{result} = bitcast ptr {} to ptr", operand(value))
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
                        let index_ty = module
                            .operand_type(index)
                            .ok_or("unknown pointer offset index type")?;
                        writeln!(
                            out,
                            "  %v{result} = getelementptr inbounds {}, ptr {}, {} {}",
                            llvm_storage(*element)?,
                            operand(base),
                            llvm_ty(index_ty)?,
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
                if let (Some(debug), Some(scope)) = (&mut debug, scope) {
                    debug.annotate(
                        &mut out,
                        start,
                        scope,
                        tuir::instruction_origin(instruction),
                    );
                }
            }
            let start = out.len();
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
                            writeln!(
                                out,
                                "  store {ty} zeroinitializer, ptr {slot}, align {align}"
                            )
                            .unwrap();
                            writeln!(
                                out,
                                "  store {aggregate_ty} {value}, ptr {slot}, align {align}"
                            )
                            .unwrap();
                            writeln!(out, "  {slot}.val = load {ty}, ptr {slot}, align {align}")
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
                Terminator::AsmGoto {
                    template,
                    constraints,
                    args,
                    fallthrough,
                    targets,
                } => {
                    write!(
                        out,
                        "  callbr void asm sideeffect {}, {}(",
                        debug_string(template),
                        debug_string(constraints)
                    )
                    .unwrap();
                    for (index, arg) in args.iter().enumerate() {
                        if index != 0 {
                            out.push_str(", ");
                        }
                        let arg_ty = module
                            .operand_type(arg)
                            .ok_or("unknown asm argument type")?;
                        write!(out, "{} {}", llvm_ty(arg_ty)?, operand(arg)).unwrap();
                    }
                    write!(out, ") to label %bb{fallthrough} [").unwrap();
                    for (index, target) in targets.iter().enumerate() {
                        if index != 0 {
                            out.push_str(", ");
                        }
                        write!(out, "label %bb{target}").unwrap();
                    }
                    out.push_str("]\n");
                }
                Terminator::Unreachable => out.push_str("  unreachable\n"),
            }
            if let (Some(debug), Some(scope)) = (&mut debug, scope) {
                debug.annotate(&mut out, start, scope, block.terminator_origin.as_ref());
            }
        }
        out.push_str("}\n\n");
    }
    if uses_cfstring {
        out.push_str("\nattributes #0 = { \"objc_arc_inert\" }\n");
    }
    if let Some(debug) = debug {
        debug.finish(&mut out);
    }
    Ok(out)
}

struct DebugInfo {
    nodes: Vec<String>,
    files: HashMap<String, usize>,
    locations: HashMap<(usize, u32, u32), usize>,
    file_scopes: HashMap<(usize, usize), usize>,
    optimized: bool,
    compilation_dir: String,
}

impl DebugInfo {
    fn new(module: &str, optimized: bool) -> Self {
        let mut debug = Self {
            nodes: Vec::new(),
            files: HashMap::new(),
            locations: HashMap::new(),
            file_scopes: HashMap::new(),
            optimized,
            compilation_dir: std::env::current_dir()
                .map(|dir| dir.to_string_lossy().into_owned())
                .unwrap_or_default(),
        };
        let file = debug.file(module);
        debug.node(format!("distinct !DICompileUnit(language: DW_LANG_C, file: !{file}, producer: \"tuzoc\", isOptimized: {optimized}, runtimeVersion: 0, emissionKind: FullDebug)"));
        debug.node("!{i32 2, !\"Debug Info Version\", i32 3}".into());
        debug.node("!{}".into());
        debug.node("!DISubroutineType(types: !3)".into());
        debug
    }

    fn node(&mut self, text: String) -> usize {
        let id = self.nodes.len();
        self.nodes.push(text);
        id
    }

    fn file(&mut self, path: &str) -> usize {
        if let Some(&id) = self.files.get(path) {
            return id;
        }
        let directory = if std::path::Path::new(path).is_relative() {
            &self.compilation_dir
        } else {
            ""
        };
        let id = self.node(format!(
            "!DIFile(filename: {}, directory: {})",
            debug_string(path),
            debug_string(directory),
        ));
        self.files.insert(path.to_owned(), id);
        id
    }

    fn subprogram(
        &mut self,
        function: &tuir::Function,
        name: Option<&str>,
        origin: &tuir::SourceOrigin,
    ) -> usize {
        let file = self.file(&origin.file);
        let optimized = if self.optimized {
            " | DISPFlagOptimized"
        } else {
            ""
        };
        let local = if function.linkage == tuir::Linkage::Internal {
            " | DISPFlagLocalToUnit"
        } else {
            ""
        };
        // Clang CGDebugInfo.cpp, EmitFunctionStart: the source name is independent of the symbol; omit linkageName so LLDB prefers the source name.
        self.node(format!("distinct !DISubprogram(name: {}, scope: !{file}, file: !{file}, line: {line}, type: !4, scopeLine: {line}, spFlags: DISPFlagDefinition{optimized}{local}, unit: !1)", debug_string(name.unwrap_or(&function.name)), line = origin.line))
    }

    fn annotate(
        &mut self,
        out: &mut String,
        start: usize,
        scope: usize,
        origin: Option<&tuir::SourceOrigin>,
    ) {
        if start == out.len() {
            return;
        }
        let (scope, line, column) = if let Some(origin) = origin.filter(|origin| !origin.synthetic)
        {
            let file = self.file(&origin.file);
            let key = (scope, file);
            let file_scope = if let Some(&id) = self.file_scopes.get(&key) {
                id
            } else {
                let id = self.node(format!(
                    "!DILexicalBlockFile(scope: !{scope}, file: !{file}, discriminator: 0)"
                ));
                self.file_scopes.insert(key, id);
                id
            };
            (file_scope, origin.line, origin.column)
        } else {
            // Inlinable calls still require a location, even when generated by lowering.
            (scope, 0, 0)
        };
        let id = if let Some(&id) = self.locations.get(&(scope, line, column)) {
            id
        } else {
            let id = self.node(format!(
                "!DILocation(line: {line}, column: {column}, scope: !{scope})"
            ));
            self.locations.insert((scope, line, column), id);
            id
        };
        let emitted = out.split_off(start);
        // Instruction lowerings emit one instruction per indented line, with labels unindented.
        for line in emitted.lines() {
            if line.starts_with("  ") {
                writeln!(out, "{line}, !dbg !{id}").unwrap();
            } else {
                writeln!(out, "{line}").unwrap();
            }
        }
    }

    fn finish(self, out: &mut String) {
        if self.nodes.len() == 5 {
            return;
        }
        out.push_str("\n!llvm.dbg.cu = !{!1}\n!llvm.module.flags = !{!2}\n");
        for (id, node) in self.nodes.iter().enumerate() {
            writeln!(out, "!{id} = {node}").unwrap();
        }
    }
}

fn debug_string(value: &str) -> String {
    let mut quoted = String::from("\"");
    for byte in value.bytes() {
        match byte {
            b' '..=b'~' if !matches!(byte, b'"' | b'\\') => quoted.push(char::from(byte)),
            _ => write!(quoted, "\\{byte:02X}").unwrap(),
        }
    }
    quoted.push('"');
    quoted
}

/// C1 data model for the supported targets, including the verified Darwin arm64 and Linux AArch64 ABI subsets.
struct Target {
    arm64: bool,
    aapcs64: bool,
    long_double_is_double: bool,
    long_double_x87: bool,
}

impl Target {
    fn parse(triple: &str) -> Result<Self, String> {
        if is_apple_arm64(triple) {
            Ok(Self {
                arm64: true,
                aapcs64: false,
                long_double_is_double: true,
                long_double_x87: false,
            })
        } else if is_aarch64_linux(triple) || triple == "aarch64-none-elf" {
            Ok(Self {
                arm64: false,
                aapcs64: true,
                long_double_is_double: false,
                long_double_x87: false,
            })
        } else if matches!(triple, "x86_64-unknown-linux-gnu" | "x86_64-pc-linux-gnu" | "x86_64-linux-gnu") {
            Ok(Self {
                arm64: false,
                aapcs64: false,
                long_double_is_double: false,
                long_double_x87: true,
            })
        } else if triple.starts_with("x86_64-apple-darwin")
            || triple.starts_with("x86_64-apple-macosx")
        {
            Ok(Self {
                arm64: false,
                aapcs64: false,
                long_double_is_double: false,
                long_double_x87: false,
            })
        } else {
            Err(format!("unsupported C1 data model for `{triple}`"))
        }
    }

    fn data_model(&self) -> DataModel {
        if self.aapcs64 {
            DataModel::AARCH64_ELF
        } else if self.long_double_x87 {
            DataModel::X86_64_LINUX
        } else if self.long_double_is_double {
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
    Quad,
}

impl HfaBase {
    fn llvm(self) -> &'static str {
        match self {
            Self::Float => "float",
            Self::Double => "double",
            Self::Quad => "fp128",
        }
    }

    fn size(self) -> u64 {
        match self {
            Self::Float => 4,
            Self::Double => 8,
            Self::Quad => 16,
        }
    }
}

#[derive(Clone, Copy)]
struct AggregateInfo {
    align: u64,
    size: u64,
    class: AggregateAbi,
    stack_align: Option<u64>,
}

impl AggregateInfo {
    fn param_ty_with_attrs(self) -> String {
        let ty = self.class.param_ty();
        match self.stack_align {
            Some(align) => format!("{ty} alignstack({align})"),
            None => ty,
        }
    }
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

/// Pure layout classification shared by the fixed-parameter (§8.22) and
/// anonymous-argument (§8.23) ABI paths. The classes are shape tags only:
/// each caller applies its own parameter/result or vararg coercion.
fn classify_aggregate_shape(
    module: &Module,
    id: usize,
    model: DataModel,
    long_double_base: Option<HfaBase>,
) -> Result<AggregateInfo, String> {
    if matches!(module.types.get(id), Some(Type::Complex(_))) {
        // clang/lib/CodeGen/Targets/AArch64.cpp, classifyArgumentType: complex values use the HFA argument ABI.
        let (base, count) = hfa_info(module, id, long_double_base)
            .ok_or("unsupported complex aggregate element")?;
        return Ok(AggregateInfo {
            align: base.size(),
            size: base.size() * u64::from(count),
            class: AggregateAbi::Hfa { base, count },
            stack_align: None,
        });
    }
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
    if let Some((base, count)) = hfa_info(module, id, long_double_base) {
        if layout.size == u64::from(count) * base.size() {
            return Ok(AggregateInfo {
                align: layout.align,
                size: layout.size,
                class: AggregateAbi::Hfa { base, count },
                stack_align: None,
            });
        }
    }
    let class = if layout.size <= 8 {
        AggregateAbi::Small { size: layout.size }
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
        size: layout.size,
        class,
        stack_align: None,
    })
}

fn aapcs64_aggregate_param(
    module: &Module,
    id: usize,
    model: DataModel,
    info: &mut AggregateInfo,
) -> u64 {
    // Clang AArch64.cpp classifyArgumentType uses member alignment before the record-level override.
    let member_align = match &module.types[id] {
        Type::Struct { fields, packed, .. } => fields
            .iter()
            .filter(|field| field.bit_width != Some(0))
            .map(|field| {
                let natural = if *packed {
                    1
                } else {
                    tuir::type_size_align(module, field.ty, model).unwrap().1
                };
                natural.max(field.align.unwrap_or(1))
            })
            .max()
            .unwrap_or(1),
        _ => info.align,
    };
    match info.class {
        AggregateAbi::Hfa { .. } => {
            info.stack_align = Some(if member_align >= 16 { 16 } else { 8 });
        }
        AggregateAbi::I128 if member_align < 16 => info.class = AggregateAbi::Pair,
        _ => {}
    }
    member_align
}

fn variadic_aggregate_info(
    module: &Module,
    id: usize,
    target: Option<&Target>,
    model: DataModel,
) -> Result<AggregateInfo, String> {
    if target.is_some_and(|target| !target.arm64 && !target.aapcs64) {
        return Err("aggregate variadic arguments require arm64-apple-darwin or AArch64 Linux (TUIR C4c)".into());
    }
    let mut info = classify_aggregate_shape(module, id, model, long_double_hfa_base(target))?;
    if target.is_some_and(|target| target.aapcs64) {
        aapcs64_aggregate_param(module, id, model, &mut info);
    }
    Ok(info)
}

/// Variadic coercion derived from a classified aggregate. `advance` is the
/// cursor step for the stack argument area: every direct value starts and
/// ends on an 8-byte boundary, indirect values occupy one pointer slot, and
/// 16-byte-aligned aggregates realign the cursor first.
fn vararg_class_ty(info: &AggregateInfo) -> String {
    info.class.param_ty()
}

fn vararg_advance(info: &AggregateInfo) -> u64 {
    match info.class {
        AggregateAbi::Indirect => 8,
        _ => info.size.div_ceil(8) * 8,
    }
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
fn long_double_hfa_base(target: Option<&Target>) -> Option<HfaBase> {
    match target {
        Some(target) if target.aapcs64 => Some(HfaBase::Quad),
        Some(target) if !target.long_double_is_double => None,
        _ => Some(HfaBase::Double),
    }
}

fn hfa_info(module: &Module, id: usize, long_double_base: Option<HfaBase>) -> Option<(HfaBase, u32)> {
    match module.types.get(id)? {
        Type::CFloat => Some((HfaBase::Float, 1)),
        Type::CDouble => Some((HfaBase::Double, 1)),
        Type::CLongDouble => long_double_base.map(|base| (base, 1)),
        Type::Complex(element) => {
            let (base, _) = hfa_info(module, *element, long_double_base)?;
            Some((base, 2))
        }
        Type::Array { element, length } => {
            let (base, count) = hfa_info(module, *element, long_double_base)?;
            let total = count.checked_mul(u32::try_from(*length).ok()?)?;
            (total > 0 && total <= 4).then_some((base, total))
        }
        Type::Struct {
            fields, is_union, ..
        } => {
            let mut base = None;
            let mut count = 0u32;
            for field in fields {
                if field.bit_width == Some(0) {
                    continue;
                }
                if field.bit_width.is_some() {
                    return None;
                }
                let (field_base, field_count) = hfa_info(module, field.ty, long_double_base)?;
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

fn scalar_abi_extension(module: &Module, id: usize, target: Option<&Target>) -> &'static str {
    // Clang CodeGen/Targets/AArch64.cpp classifyArgumentType/classifyReturnType omit scalar extension attributes under AAPCS64.
    if target.is_some_and(|target| target.aapcs64) {
        return "";
    }
    match module.types.get(id) {
        Some(Type::Bool) if target.is_some() => "zeroext ",
        Some(Type::BitInt {
            bits: 1..=31,
            unsigned: true,
        }) => "zeroext ",
        Some(Type::BitInt {
            bits: 2..=31,
            unsigned: false,
        }) => "signext ",
        _ => "",
    }
}

fn signature_abi(
    module: &Module,
    signature: &FunctionType,
    target: Option<&Target>,
    model: DataModel,
    lower_aggregates: bool,
) -> Result<SignatureAbi, String> {
    if signature
        .params
        .iter()
        .chain(std::iter::once(&signature.result))
        .any(|id| {
            matches!(
                module.types.get(*id),
                Some(Type::BitInt { bits: 33..=63, .. })
            )
        })
        && !target.is_some_and(|target| target.arm64)
    {
        return Err(
            "_BitInt parameters and results of 33 to 63 bits require arm64-apple-darwin".into(),
        );
    }
    if target.is_some() && !lower_aggregates && signature_contains_aggregate(module, signature) {
        return Err("by-value aggregate signatures require arm64-apple-darwin or AArch64 Linux (`tuir_spec.md` §8.22)".into());
    }
    let long_double_base = long_double_hfa_base(target);
    let mut params = Vec::with_capacity(signature.params.len());
    for id in &signature.params {
        if lower_aggregates
            && matches!(
                module.types.get(*id),
                Some(Type::Struct { .. } | Type::Complex(_))
            )
        {
            let mut info = classify_aggregate_shape(module, *id, model, long_double_base)?;
            if target.is_some_and(|target| target.aapcs64) {
                aapcs64_aggregate_param(module, *id, model, &mut info);
            }
            params.push(ParamAbi::Aggregate(info));
        } else {
            params.push(ParamAbi::Plain);
        }
    }
    let result = if lower_aggregates
        && matches!(
            module.types.get(signature.result),
            Some(Type::Struct { .. } | Type::Complex(_))
        ) {
        let info =
            classify_aggregate_shape(module, signature.result, model, long_double_base)?;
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
        .any(|id| {
            matches!(
                module.types.get(*id),
                Some(Type::Struct { .. } | Type::Complex(_))
            )
        })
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
                } => (
                    &module.functions[*callee].signature,
                    args.as_slice(),
                    *result,
                ),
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
                if data_model.aapcs64 && module.types[signature.params[arg_index]] == Type::VaList {
                    let slot = call_slot(block_id, index, &format!("a{arg_index}"));
                    slots.push(format!("  {slot} = alloca %tuzo.va_list, align 8"));
                    continue;
                }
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
                slots.push(format!("  {slot} = alloca {slot_ty}, align {}", info.align));
            }
            for (arg_index, arg) in args.iter().enumerate().skip(abi.params.len()) {
                let Some(value_ty) = module.operand_type(arg) else {
                    continue;
                };
                if target.is_none()
                    || !matches!(
                        module.types.get(value_ty),
                        Some(Type::Struct { .. } | Type::Complex(_))
                    )
                {
                    continue;
                }
                let info = variadic_aggregate_info(module, value_ty, target, data_model)?;
                let slot_ty = if matches!(info.class, AggregateAbi::Indirect) {
                    ty(module, value_ty, target)?
                } else {
                    vararg_class_ty(&info)
                };
                slots.push(format!(
                    "  {} = alloca {slot_ty}, align {}",
                    call_slot(block_id, index, &format!("va{arg_index}")),
                    info.align
                ));
            }
        }
        if matches!(block.terminator, Some(Terminator::Return(Some(_)))) {
            if let ResultAbi::Direct { ty, align } = &function_abi.result {
                slots.push(format!("  %abi{block_id}.ret = alloca {ty}, align {align}"));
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
    let result_extension = scalar_abi_extension(module, signature.result, target);
    let callee_ty = if signature.variadic {
        let mut params = Vec::with_capacity(signature.params.len() + 1);
        if matches!(abi.result, ResultAbi::Sret { .. }) {
            params.push("ptr".to_string());
        }
        for (param, lowered) in signature.params.iter().zip(&abi.params) {
            params.push(match lowered {
                ParamAbi::Plain if data_model.aapcs64 && module.types[*param] == Type::VaList => "ptr".into(),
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
        if abi.params.get(arg_index).is_some()
            && data_model.aapcs64
            && module.types[signature.params[arg_index]] == Type::VaList
        {
            let slot = call_slot(block_id, index, &format!("a{arg_index}"));
            writeln!(out, "  store %tuzo.va_list {text}, ptr {slot}, align 8").unwrap();
            lowered_args.push(format!("ptr {slot}"));
            continue;
        }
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
                        lowered_args.push(format!("{} {slot}.v", info.param_ty_with_attrs()));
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
                lowered_args.push(format!(
                    "{} {}{text}",
                    ty(module, value_ty, target)?,
                    scalar_abi_extension(module, value_ty, target)
                ));
            }
            None => {
                let value_ty = module
                    .operand_type(arg)
                    .ok_or("unknown variadic call argument type")?;
                let is_aggregate = target.is_some()
                    && matches!(
                        module.types.get(value_ty),
                        Some(Type::Struct { .. } | Type::Complex(_))
                    );
                if matches!(
                    module.types.get(value_ty),
                    Some(Type::BitInt { bits: 33..=63, .. })
                ) && !target.is_some_and(|target| target.arm64)
                {
                    return Err(
                        "variadic _BitInt arguments of 33 to 63 bits require arm64-apple-darwin"
                            .into(),
                    );
                }
                if !is_aggregate {
                    lowered_args.push(format!(
                        "{} {}{text}",
                        ty(module, value_ty, target)?,
                        scalar_abi_extension(module, value_ty, target)
                    ));
                } else {
                    // Anonymous arguments use the §8.23 stack-area coercion:
                    // HFAs stay packed float/double arrays, small and pair
                    // aggregates widen to integer classes, and everything
                    // larger passes through a pointer to a private copy.
                    let info = variadic_aggregate_info(module, value_ty, target, data_model)?;
                    let aggregate_ty = ty(module, value_ty, target)?;
                    let slot = call_slot(block_id, index, &format!("va{arg_index}"));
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
                        _ => {
                            let class_ty = vararg_class_ty(&info);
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
                            lowered_args.push(format!("{} {slot}.v", info.param_ty_with_attrs()));
                        }
                    }
                }
            }
        }
    }
    let args = lowered_args.join(", ");
    match (&abi.result, result) {
        (
            ResultAbi::Direct {
                ty: class_ty,
                align,
            },
            Some(value),
        ) => {
            let raw = call_slot(block_id, index, "rv");
            let slot = call_slot(block_id, index, "r");
            writeln!(
                out,
                "  {raw} = call {result_extension}{callee_ty} {callee}({args})"
            )
            .unwrap();
            writeln!(out, "  store {class_ty} {raw}, ptr {slot}, align {align}").unwrap();
            writeln!(
                out,
                "  %v{value} = load {}, ptr {slot}, align {align}",
                ty(module, signature.result, target)?
            )
            .unwrap();
        }
        (ResultAbi::Sret { align, .. }, Some(value)) => {
            writeln!(out, "  call {result_extension}{callee_ty} {callee}({args})").unwrap();
            writeln!(
                out,
                "  %v{value} = load {}, ptr {}, align {align}",
                ty(module, signature.result, target)?,
                call_slot(block_id, index, "sret")
            )
            .unwrap();
        }
        (_, Some(value)) => {
            writeln!(
                out,
                "  %v{value} = call {result_extension}{callee_ty} {callee}({args})"
            )
            .unwrap();
        }
        (_, None) => {
            writeln!(out, "  call {result_extension}{callee_ty} {callee}({args})").unwrap();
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
    Bytes { offset: u64, len: u64 },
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
        if matches!(
            module.types.get(last.ty),
            Some(Type::Array { length: 0, .. })
        ) {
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
                    push_padding(&mut members, &mut slots, cursor, start - cursor);
                    cursor = start;
                }
                if end > cursor {
                    push_padding(&mut members, &mut slots, cursor, end - cursor);
                    cursor = end;
                }
            }
            None => {
                let (size, _) =
                    tuir::type_size_align(module, field.ty, model).ok_or_else(|| {
                        format!("struct %t{id} has a field without a complete object type")
                    })?;
                if entry.offset > cursor {
                    push_padding(&mut members, &mut slots, cursor, entry.offset - cursor);
                    cursor = entry.offset;
                }
                // A flexible array member stores nothing; its alignment is
                // already reflected in `layout.size`.
                if size > 0 {
                    members.push(storage_ty(module, field.ty, target)?);
                    slots.push(InitSlot::Field(index));
                    cursor = entry.offset + size;
                }
            }
        }
    }
    if layout.size > cursor {
        push_padding(&mut members, &mut slots, cursor, layout.size - cursor);
    }
    Ok(Skeleton {
        members,
        slots,
        packed: *packed,
    })
}

fn push_padding(members: &mut Vec<String>, slots: &mut Vec<InitSlot>, offset: u64, bytes: u64) {
    if bytes > 0 {
        members.push(format!("[{bytes} x i8]"));
        slots.push(InitSlot::Bytes { offset, len: bytes });
    }
}

/// Element type of a `ptr<atomic<T>>` address and whether T is `_Bool`
/// (whose atomic storage is i8, `tuir_spec.md` §8.24 C5c).
fn atomic_element(module: &Module, address: &Operand) -> Result<(usize, bool), String> {
    let ptr_ty = module
        .operand_type(address)
        .ok_or("unknown atomic address type")?;
    let Some(Type::Pointer(inner)) = module.types.get(ptr_ty) else {
        return Err("atomic address is not a pointer".into());
    };
    let Some(Type::Atomic(element)) = module.types.get(*inner) else {
        return Err("atomic address is not a pointer to an atomic object".into());
    };
    Ok((*element, module.types.get(*element) == Some(&Type::Bool)))
}

fn scalar_atomic_element(module: &Module, address: &Operand) -> Result<(usize, bool), String> {
    let element = module
        .scalar_atomic_pointer_element(address)
        .ok_or("invalid scalar atomic address")?;
    Ok((element, module.types[element] == Type::Bool))
}

fn local_pointer_sources(module: &Module, function: &Function) -> HashMap<ValueId, Operand> {
    let mut slots: HashMap<_, _> = function
        .blocks
        .iter()
        .flat_map(|block| &block.instructions)
        .filter_map(|inst| match inst {
            Instruction::Alloca {
                result, element, ..
            } if matches!(module.types[*element], Type::Pointer(_)) => Some((*result, None)),
            _ => None,
        })
        .collect();
    if slots.is_empty() {
        return HashMap::new();
    }
    let mut escaped = std::collections::HashSet::new();
    for (block_id, block) in function.blocks.iter().enumerate() {
        for (index, inst) in block.instructions.iter().enumerate() {
            let operands = match inst {
                Instruction::Store {
                    address: Operand::Value(slot),
                    value,
                    ..
                } => {
                    if let Some(previous) = slots.get_mut(slot) {
                        if previous.is_some() {
                            escaped.insert(*slot);
                        } else {
                            *previous = Some((block_id, index, value));
                        }
                    }
                    vec![value]
                }
                Instruction::Load { .. } => Vec::new(),
                _ => tuir::instruction_operands(inst),
            };
            for operand in operands {
                if let Operand::Value(id) = operand {
                    if slots.contains_key(id) {
                        escaped.insert(*id);
                    }
                }
            }
        }
        let operands: Vec<_> = match &block.terminator {
            Some(Terminator::Return(Some(value))) => vec![value],
            Some(Terminator::Jump { args, .. }) => args.iter().collect(),
            Some(Terminator::Branch {
                condition,
                then_args,
                else_args,
                ..
            }) => std::iter::once(condition)
                .chain(then_args)
                .chain(else_args)
                .collect(),
            _ => Vec::new(),
        };
        for operand in operands {
            if let Operand::Value(id) = operand {
                escaped.insert(*id);
            }
        }
    }

    let mut sources = HashMap::new();
    for (block_id, block) in function.blocks.iter().enumerate() {
        for (index, inst) in block.instructions.iter().enumerate() {
            let Instruction::Load {
                result,
                address: Operand::Value(slot),
                ..
            } = inst
            else {
                continue;
            };
            if let Some(Some((store_block, store_index, value))) = slots.get(slot) {
                let store_dominates = if *store_block == block_id {
                    *store_index < index
                } else {
                    *store_block == 0
                };
                if !escaped.contains(slot) && store_dominates {
                    sources.insert(*result, (*value).clone());
                }
            }
        }
    }
    sources
}

fn address_alignment(
    module: &Module,
    address: &Operand,
    model: DataModel,
    local_pointer_sources: &HashMap<ValueId, Operand>,
) -> u64 {
    let Operand::Value(id) = address else {
        return 1;
    };
    let Some(value) = module.values.get(*id) else {
        return 1;
    };
    let (function, block, index) = match value.kind {
        tuir::ValueKind::Parameter { .. } => {
            let Some(Type::Pointer(pointee)) = module.types.get(value.ty) else {
                return 1;
            };
            let mut row = *pointee;
            while let Some((element, _)) = module
                .types
                .get(row)
                .and_then(Type::vla_parameter_dimension)
            {
                if element >= row {
                    return 1;
                }
                row = element;
            }
            if row == *pointee {
                return 1;
            }
            return tuir::type_size_align(module, row, model).map_or(1, |(_, align)| align);
        }
        tuir::ValueKind::Instruction {
            function,
            block,
            index,
        } => (function, block, index),
        tuir::ValueKind::BlockParameter { .. } => return 1,
    };
    let instruction = &module.functions[function].blocks[block].instructions[index];
    match instruction {
        Instruction::Alloca { element, align, .. }
        | Instruction::ArrayAlloca { element, align, .. } => {
            tuir::type_size_align(module, *element, model)
                .map_or(1, |(_, natural)| natural)
                .max(align.unwrap_or(1))
        }
        Instruction::GlobalAddress { global, .. } => {
            let Some(entry) = module.globals.get(*global) else {
                return 1;
            };
            let global_ty = match &entry.data {
                GlobalData::Symbol(symbol) => symbol.ty,
                GlobalData::Extern(symbol) => symbol.ty,
                GlobalData::Bytes(_) => return 1,
                GlobalData::CfString { .. } => return 8,
            };
            tuir::type_size_align(module, global_ty, model).map_or(1, |(_, align)| align)
        }
        Instruction::Load { .. } => local_pointer_sources.get(id).map_or(1, |source| {
            address_alignment(module, source, model, local_pointer_sources)
        }),
        Instruction::FieldAddress { base, field, .. } => {
            let Some(Type::Pointer(aggregate)) = module
                .operand_type(base)
                .and_then(|ty| module.types.get(ty))
            else {
                return 1;
            };
            let Some(layout) = tuir::aggregate_layout(module, *aggregate, model) else {
                return 1;
            };
            let offset = layout.fields[*field].offset;
            let base_align = address_alignment(module, base, model, local_pointer_sources);
            if offset == 0 {
                base_align
            } else {
                base_align.min(1u64 << offset.trailing_zeros())
            }
        }
        Instruction::ArrayDecay { address, .. } | Instruction::PtrCast { value: address, .. } => {
            address_alignment(module, address, model, local_pointer_sources)
        }
        Instruction::PtrOffset { base, .. } => {
            let Some(Type::Pointer(element)) = module
                .operand_type(base)
                .and_then(|ty| module.types.get(ty))
            else {
                return 1;
            };
            let Some((size, _)) = tuir::type_size_align(module, *element, model) else {
                return 1;
            };
            let base_align = address_alignment(module, base, model, local_pointer_sources);
            if size == 0 {
                base_align
            } else {
                base_align.min(1u64 << size.trailing_zeros())
            }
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
        writeln!(out, "  %{name}.c{byte} = and i8 %{name}.o{byte}, {clear}").unwrap();
        if byte == 0 {
            writeln!(out, "  %{name}.t0 = trunc i64 %{name}.v to i8").unwrap();
        } else {
            writeln!(out, "  %{name}.q{byte} = lshr i64 %{name}.v, {}", byte * 8).unwrap();
            writeln!(out, "  %{name}.t{byte} = trunc i64 %{name}.q{byte} to i8").unwrap();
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

fn integer_width(module: &Module, id: usize) -> Option<u32> {
    match module.types.get(id) {
        Some(Type::Bool) => Some(1),
        Some(Type::BitInt { bits, .. }) => Some(*bits),
        Some(Type::I8 | Type::CChar | Type::CSChar | Type::CUChar) => Some(8),
        Some(Type::CShort | Type::CUShort) => Some(16),
        Some(Type::I32 | Type::CInt | Type::CUInt | Type::CFloat) => Some(32),
        Some(
            Type::I64
            | Type::CLong
            | Type::CULong
            | Type::CLongLong
            | Type::CULongLong
            | Type::CDouble
            | Type::CLongDouble,
        ) => Some(64),
        _ => None,
    }
}

fn float_width(llvm_ty: &str) -> Option<u32> {
    match llvm_ty {
        "float" => Some(32),
        "double" => Some(64),
        "x86_fp80" => Some(80),
        "fp128" => Some(128),
        _ => None,
    }
}

fn bitint_storage(module: &Module, id: usize) -> Option<(String, &'static str)> {
    let Type::BitInt { bits, unsigned } = module.types.get(id)? else {
        return None;
    };
    let storage_bits = bits.div_ceil(8).next_power_of_two() * 8;
    (storage_bits != *bits).then(|| {
        (
            format!("i{storage_bits}"),
            if *unsigned { "zext" } else { "sext" },
        )
    })
}

fn emit_aapcs64_va_arg(
    out: &mut String,
    module: &Module,
    id: usize,
    result: usize,
    list: usize,
    target: Option<&Target>,
    model: DataModel,
) -> Result<(), String> {
    // Clang AArch64.cpp, EmitAAPCSVAArg: a failed multi-register allocation exhausts that bank.
    let aggregate = matches!(module.types[id], Type::Struct { .. } | Type::Complex(_));
    let (size, mut align) = tuir::type_size_align(module, id, model)
        .ok_or("unknown Linux AArch64 va_arg layout")?;
    let mut hfa = None;
    let mut indirect = false;
    let (top, offset, stride) = if aggregate {
        let mut info = variadic_aggregate_info(module, id, target, model)?;
        align = aapcs64_aggregate_param(module, id, model, &mut info).clamp(1, 16);
        match info.class {
            AggregateAbi::Hfa { base, count } => {
                hfa = Some((base, count, info.align));
                (2, 4, 16 * u64::from(count))
            }
            AggregateAbi::Indirect => {
                indirect = true;
                align = 8;
                (1, 3, 8)
            }
            _ => (1, 3, vararg_advance(&info)),
        }
    } else {
        match module.types[id] {
            Type::CDouble | Type::CLongDouble => (2, 4, 16),
            Type::I32 | Type::CInt | Type::CUInt | Type::I64 | Type::CLong
            | Type::CULong | Type::CLongLong | Type::CULongLong | Type::Pointer(_)
            | Type::Nullptr => (1, 3, 8),
            _ => return Err("Linux AArch64 va.arg requires a supported promoted scalar or aggregate type (TUIR C4c)".into()),
        }
    };
    let value_ty = ty(module, id, target)?;
    let b = format!("va{result}");
    let v = format!("%{b}");
    let advance = if indirect { 8 } else { size.div_ceil(8) * 8 };
    writeln!(out, "  {v}.offs = getelementptr %tuzo.va_list, ptr %v{list}, i32 0, i32 {offset}
  {v}.offset = load i32, ptr {v}.offs, align 4
  {v}.available = icmp slt i32 {v}.offset, 0
  br i1 {v}.available, label %{b}.reserve, label %{b}.stack
{b}.reserve:").unwrap();
    let reg_offset = if top == 1 && align > 8 {
        writeln!(out, "  {v}.reg.round = add i32 {v}.offset, {}
  {v}.reg.align = and i32 {v}.reg.round, -{align}", align - 1).unwrap();
        format!("{v}.reg.align")
    } else {
        format!("{v}.offset")
    };
    writeln!(out, "  {v}.nextoff = add i32 {reg_offset}, {stride}
  store i32 {v}.nextoff, ptr {v}.offs, align 4
  {v}.fits = icmp sle i32 {v}.nextoff, 0
  br i1 {v}.fits, label %{b}.reg, label %{b}.stack
{b}.reg:
  {v}.top = getelementptr %tuzo.va_list, ptr %v{list}, i32 0, i32 {top}
  {v}.base = load ptr, ptr {v}.top, align 8
  {v}.regarg = getelementptr i8, ptr {v}.base, i32 {reg_offset}").unwrap();
    let reg_arg = if let Some((base, count @ 2..=4, buffer_align)) = hfa {
        let slot_ty = format!("[{count} x {}]", base.llvm());
        for index in 0..count {
            let byte_offset = index * 16;
            let scalar = base.llvm();
            let scalar_align = base.size().min(buffer_align);
            writeln!(out, "  {v}.member.src.{index} = getelementptr i8, ptr {v}.regarg, i64 {byte_offset}
  {v}.member.{index} = load {scalar}, ptr {v}.member.src.{index}, align 16
  {v}.member.dst.{index} = getelementptr {slot_ty}, ptr %vas{result}, i32 0, i32 {index}
  store {scalar} {v}.member.{index}, ptr {v}.member.dst.{index}, align {scalar_align}").unwrap();
        }
        format!("%vas{result}")
    } else {
        format!("{v}.regarg")
    };
    writeln!(out, "  br label %{b}.end
{b}.stack:
  {v}.stackbase = load ptr, ptr %v{list}, align 8").unwrap();
    let stack_arg = if align > 8 {
        writeln!(out, "  {v}.stackint = ptrtoint ptr {v}.stackbase to i64
  {v}.stackoff = add i64 {v}.stackint, {}
  {v}.stackaligned = and i64 {v}.stackoff, -{align}
  {v}.stackarg = inttoptr i64 {v}.stackaligned to ptr", align - 1).unwrap();
        format!("{v}.stackarg")
    } else {
        format!("{v}.stackbase")
    };
    writeln!(out, "  {v}.nextstack = getelementptr i8, ptr {stack_arg}, i64 {advance}
  store ptr {v}.nextstack, ptr %v{list}, align 8
  br label %{b}.end
{b}.end:
  {v}.arg = phi ptr [ {reg_arg}, %{b}.reg ], [ {stack_arg}, %{b}.stack ]").unwrap();
    let address = if indirect {
        writeln!(out, "  {v}.object = load ptr, ptr {v}.arg, align 8").unwrap();
        format!("{v}.object")
    } else {
        format!("{v}.arg")
    };
    let load_align = if aggregate { 1 } else { align };
    writeln!(out, "  %v{result} = load {value_ty}, ptr {address}, align {load_align}").unwrap();
    Ok(())
}

fn storage_ty(module: &Module, id: usize, target: Option<&Target>) -> Result<String, String> {
    if module.types.get(id) == Some(&Type::VaList)
        && target.is_some_and(|target| target.aapcs64)
    {
        return Ok("%tuzo.va_list".into());
    }
    match bitint_storage(module, id) {
        Some((storage, _)) => Ok(storage),
        None => ty(module, id, target),
    }
}

fn ty(module: &Module, id: usize, target: Option<&Target>) -> Result<String, String> {
    match module.types.get(id) {
        Some(Type::Void) => Ok("void".into()),
        Some(Type::I32) => Ok("i32".into()),
        Some(Type::I64) => Ok("i64".into()),
        Some(Type::I8) => Ok("i8".into()),
        Some(Type::Bool) => Ok("i1".into()),
        Some(Type::BitInt { bits, .. }) => Ok(format!("i{bits}")),
        Some(Type::Nullptr) => Ok("ptr".into()),
        Some(Type::CChar | Type::CSChar | Type::CUChar) => Ok("i8".into()),
        Some(Type::CShort | Type::CUShort) => Ok("i16".into()),
        Some(Type::CInt | Type::CUInt) => Ok("i32".into()),
        Some(Type::CLong | Type::CULong | Type::CLongLong | Type::CULongLong) => Ok("i64".into()),
        Some(Type::CFloat) => Ok("float".into()),
        Some(Type::CDouble) => Ok("double".into()),
        Some(Type::CLongDouble) => match target {
            Some(target) if target.long_double_is_double => Ok("double".into()),
            // clang/lib/Basic/Targets/AArch64.cpp, AArch64TargetInfo: AAPCS64 uses IEEE quad.
            Some(target) if target.aapcs64 => Ok("fp128".into()),
            // clang/lib/Basic/Targets/X86.h, X86TargetInfo: SysV uses x87 extended precision.
            Some(target) if target.long_double_x87 => Ok("x86_fp80".into()),
            _ => Err("c_longdouble has no value semantics on this target".into()),
        },
        Some(Type::VaList) => Ok("ptr".into()),
        // `_Atomic _Bool` storage is i8 (C5c); every other atomic object keeps
        // its element's storage type.
        Some(Type::Atomic(inner)) => match module.types.get(*inner) {
            Some(Type::Bool) => Ok("i8".into()),
            _ => ty(module, *inner, target),
        },
        Some(Type::Pointer(_)) => Ok("ptr".into()),
        Some(Type::Function(_)) => Ok("ptr".into()),
        Some(Type::Block(_)) => Ok("ptr".into()),
        Some(Type::Struct { .. }) => Ok(format!("%t{id}")),
        Some(Type::Complex(element)) => {
            // Clang CodeGen/ABIInfo.cpp ABIInfo::isHomogeneousAggregate counts complex values as two elements.
            if !target.is_some_and(|target| target.arm64 || target.aapcs64) {
                return Err("C complex values require AArch64".into());
            }
            let component = ty(module, *element, target)?;
            Ok(format!("{{ {component}, {component} }}"))
        }
        Some(Type::Array { element, length }) => Ok(format!(
            "[{length} x {}]",
            storage_ty(module, *element, target)?
        )),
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
        Type::BitInt { bits, .. } => *bits,
        Type::I32 | Type::CInt | Type::CUInt => 32,
        Type::I64 | Type::CLong | Type::CULong | Type::CLongLong | Type::CULongLong => 64,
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

fn llvm_quad(bits: u128) -> String {
    format!("0xL{:016X}{:016X}", bits as u64, (bits >> 64) as u64)
}

fn zero_literal(ty: &Type, target: Option<&Target>) -> Result<String, String> {
    Ok(match ty {
        Type::Bool => "i1 false".into(),
        Type::CFloat => "float 0.0".into(),
        Type::CLongDouble if target.is_some_and(|t| t.aapcs64) => "fp128 zeroinitializer".into(),
        Type::CLongDouble if target.is_some_and(|t| t.long_double_x87) => "x86_fp80 zeroinitializer".into(),
        Type::CDouble | Type::CLongDouble => "double 0.0".into(),
        Type::Pointer(_) | Type::Function(_) | Type::Block(_) | Type::Nullptr => "ptr null".into(),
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
            bare_global_value(module, &symbol.init[0], symbol.ty, target)
        }
    }
}

// Opaque pointers let initialized globals use a storage type distinct from the C access type.
fn selected_union_storage(
    module: &Module,
    item: &GlobalItem,
    ty: usize,
    model: DataModel,
    target: Option<&Target>,
) -> Result<(String, String), String> {
    if !item.contains_selected_union() {
        return Ok((
            storage_ty(module, ty, target)?,
            global_value(module, item, ty, model, target)?,
        ));
    }
    if let (GlobalItem::Aggregate(items), Type::Array { element, .. }) = (item, &module.types[ty]) {
        let parts = items
            .iter()
            .map(|item| selected_union_storage(module, item, *element, model, target))
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(packed_initializer(parts));
    }
    let Type::Struct { fields, .. } = &module.types[ty] else {
        return Err("selected union initializer requires an aggregate".into());
    };
    let layout =
        tuir::aggregate_layout(module, ty, model).ok_or("incomplete global aggregate layout")?;
    let mut parts = Vec::new();
    let mut cursor = 0;
    let mut bits = std::collections::BTreeMap::new();
    let mut members = Vec::new();
    match item {
        GlobalItem::Union { member, value } => members.push((*member, value.as_ref())),
        GlobalItem::Aggregate(items) => members.extend(items.iter().enumerate()),
        _ => return Err("expected an aggregate initializer".into()),
    }
    for (index, item) in members {
        let field = &fields[index];
        let entry = &layout.fields[index];
        if let Some(width) = field.bit_width {
            collect_bit_bytes(&mut bits, item, width, entry.offset, entry.bit_offset)?;
            continue;
        }
        let (size, _) = tuir::type_size_align(module, field.ty, model)
            .ok_or("incomplete global member layout")?;
        if size == 0 {
            continue;
        }
        if cursor < entry.offset {
            parts.push(byte_initializer(&bits, cursor, entry.offset - cursor));
        }
        parts.push(selected_union_storage(
            module, item, field.ty, model, target,
        )?);
        cursor = entry.offset + size;
    }
    if cursor < layout.size {
        parts.push(byte_initializer(&bits, cursor, layout.size - cursor));
    }
    Ok(packed_initializer(parts))
}

fn packed_initializer(parts: Vec<(String, String)>) -> (String, String) {
    let (types, values): (Vec<_>, Vec<_>) = parts.into_iter().unzip();
    let ty = format!("<{{ {} }}>", types.join(", "));
    let value = format!("{ty} <{{ {} }}>", values.join(", "));
    (ty, value)
}

fn collect_bit_bytes(
    bytes: &mut std::collections::BTreeMap<u64, u8>,
    item: &GlobalItem,
    width: u64,
    offset: u64,
    bit_offset: u32,
) -> Result<(), String> {
    let bits = match item {
        GlobalItem::Zero => return Ok(()),
        GlobalItem::I32(value) => *value as u32 as u64,
        GlobalItem::I64(value) => *value,
        GlobalItem::I128(value) => *value as u64,
        _ => return Err("bit-field initializer requires integer bits".into()),
    };
    for bit in 0..width {
        if (bits >> bit) & 1 != 0 {
            let position = u64::from(bit_offset) + u64::from(bit);
            *bytes.entry(offset + position / 8).or_default() |= 1 << (position % 8);
        }
    }
    Ok(())
}

fn byte_initializer(
    bytes: &std::collections::BTreeMap<u64, u8>,
    offset: u64,
    len: u64,
) -> (String, String) {
    let ty = format!("[{len} x i8]");
    let end = offset + len;
    let value = if bytes.range(offset..end).next().is_none() {
        format!("{ty} zeroinitializer")
    } else {
        let bytes = (offset..end)
            .map(|byte| format!("i8 {}", bytes.get(&byte).copied().unwrap_or(0)))
            .collect::<Vec<_>>()
            .join(", ");
        format!("{ty} [ {bytes} ]")
    };
    (ty, value)
}

/// Constant for a layout-generated aggregate: every skeleton member takes its
/// field's value, with bit-fields packed into their layout byte runs.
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
    let layout =
        tuir::aggregate_layout(module, ty, model).ok_or("incomplete global aggregate layout")?;
    let mut bit_bytes = std::collections::BTreeMap::<u64, u8>::new();
    for ((field, entry), item) in fields.iter().zip(&layout.fields).zip(init) {
        let Some(width) = field.bit_width else {
            continue;
        };
        collect_bit_bytes(&mut bit_bytes, item, width, entry.offset, entry.bit_offset)?;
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
            InitSlot::Bytes { offset, len } => {
                values.push(byte_initializer(&bit_bytes, *offset, *len).1);
            }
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

fn bare_global_value(module: &Module, item: &GlobalItem, id: usize, target: Option<&Target>) -> Result<String, String> {
    let ty = id;
    let Some(reference) = module.types.get(ty) else {
        return Err("global initializer references a missing type".into());
    };
    // An atomic object's initializer is T's constant; `_Bool` storage is i8,
    // so its literal is 0/1 rather than `false`/`true` (C5c).
    let (expected, atomic) = match reference {
        Type::Atomic(inner) => (
            module
                .types
                .get(*inner)
                .ok_or("atomic global references a missing element type")?,
            true,
        ),
        other => (other, false),
    };
    if let Type::BitInt { bits, unsigned } = expected {
        let value = match item {
            GlobalItem::Zero => 0,
            GlobalItem::I32(value) => *value as u128,
            GlobalItem::I64(value) => u128::from(*value),
            GlobalItem::I128(value) => *value,
            _ => return Err("_BitInt initializer requires an integer".into()),
        };
        let mask = if *bits == 128 {
            u128::MAX
        } else {
            (1u128 << bits) - 1
        };
        let value = value & mask;
        return Ok(if *unsigned || *bits == 128 {
            value.to_string()
        } else {
            (((value << (128 - bits)) as i128) >> (128 - bits)).to_string()
        });
    }
    match item {
        GlobalItem::Zero => Ok("zeroinitializer".into()),
        GlobalItem::Aggregate(items) if matches!(expected, Type::Complex(_)) => {
            let Type::Complex(component) = expected else {
                unreachable!()
            };
            let [real, imaginary] = items.as_slice() else {
                return Err("complex initializer requires two components".into());
            };
            let component_ty = self::ty(module, *component, target)?;
            let real = bare_global_value(module, real, *component, target)?;
            let imaginary = bare_global_value(module, imaginary, *component, target)?;
            Ok(format!(
                "{{ {component_ty} {real}, {component_ty} {imaginary} }}"
            ))
        }
        GlobalItem::I32(value) => {
            if *expected == Type::Bool {
                let truth = *value != 0;
                return Ok(if atomic {
                    u8::from(truth).to_string()
                } else {
                    truth.to_string()
                });
            }
            int_width(expected).ok_or("integer initializer requires an integer field")?;
            Ok(value.to_string())
        }
        GlobalItem::I64(value) => {
            int_width(expected).ok_or("integer initializer requires an integer field")?;
            Ok(value.to_string())
        }
        GlobalItem::I128(value) => {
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
            if *expected == Type::CLongDouble && target.is_some_and(|t| t.aapcs64) {
                return Err("binary128 storage requires an f128 initializer".into());
            }
            if *expected == Type::CLongDouble && target.is_some_and(|t| t.long_double_x87) {
                return Err("x87 storage requires an f80 initializer".into());
            }
            Ok(llvm_float(f64::from_bits(*bits)))
        }
        GlobalItem::F80(bits) => {
            if *expected != Type::CLongDouble || !target.is_some_and(|t| t.long_double_x87) {
                return Err("f80 initializer requires x87 long double storage".into());
            }
            Ok(format!("0xK{bits:020X}"))
        }
        GlobalItem::F128(bits) => {
            if *expected != Type::CLongDouble || !target.is_some_and(|t| t.aapcs64) {
                return Err("f128 initializer requires binary128 long double storage".into());
            }
            Ok(llvm_quad(*bits))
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
                GlobalData::Bytes(_) | GlobalData::CfString { .. } => Ok(format!("@.g{global}")),
                GlobalData::Symbol(symbol) => Ok(format!("@{}", llvm_symbol(&symbol.name)?)),
                GlobalData::Extern(symbol) => Ok(format!("@{}", llvm_symbol(&symbol.name)?)),
            }
        }
        GlobalItem::Aggregate(_) | GlobalItem::Union { .. } => {
            Err("aggregate initializer requires a composite type".into())
        }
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
    if matches!(expected, Type::BitInt { .. } | Type::Atomic(_)) {
        return Ok(format!(
            "{} {}",
            storage_ty(module, ty, target)?,
            bare_global_value(module, item, ty, target)?
        ));
    }
    match item {
        GlobalItem::Zero
            if matches!(
                expected,
                Type::Struct { .. } | Type::Array { .. } | Type::Complex(_)
            ) =>
        {
            Ok(format!(
                "{} zeroinitializer",
                storage_ty(module, ty, target)?
            ))
        }
        GlobalItem::Zero => zero_literal(expected, target),
        GlobalItem::I32(value) => {
            if *expected == Type::Bool {
                return Ok(format!("i1 {}", *value != 0));
            }
            let width =
                int_width(expected).ok_or("integer initializer requires an integer field")?;
            Ok(format!("i{width} {value}"))
        }
        GlobalItem::I64(value) => {
            let width =
                int_width(expected).ok_or("integer initializer requires an integer field")?;
            Ok(format!("i{width} {value}"))
        }
        GlobalItem::I128(value) => {
            let width =
                int_width(expected).ok_or("integer initializer requires an integer field")?;
            Ok(format!("i{width} {value}"))
        }
        GlobalItem::F32(bits) => {
            if *expected != Type::CFloat {
                return Err("f32 initializer requires a c_float field".into());
            }
            Ok(format!(
                "float {}",
                llvm_float(f32::from_bits(*bits) as f64)
            ))
        }
        GlobalItem::F64(_) | GlobalItem::F128(_) | GlobalItem::F80(_) => Ok(format!(
            "{} {}",
            storage_ty(module, ty, target)?,
            bare_global_value(module, item, ty, target)?
        )),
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
                GlobalData::Bytes(_) | GlobalData::CfString { .. } => {
                    Ok(format!("ptr @.g{global}"))
                }
                GlobalData::Symbol(symbol) => Ok(format!("ptr @{}", llvm_symbol(&symbol.name)?)),
                GlobalData::Extern(symbol) => Ok(format!("ptr @{}", llvm_symbol(&symbol.name)?)),
            }
        }
        GlobalItem::Union { .. } => {
            Err("union initializer requires layout-specific storage".into())
        }
        GlobalItem::Aggregate(items) => match expected {
            Type::Complex(_) => Ok(format!(
                "{} {}",
                storage_ty(module, ty, target)?,
                bare_global_value(module, item, ty, target)?
            )),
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
                Ok(format!("{} [{values}]", storage_ty(module, ty, target)?))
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
