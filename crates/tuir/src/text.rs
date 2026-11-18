use std::fmt::Write as _;

use crate::{
    Block, ExternGlobal, ExternalSymbol, FloatBinOp, FloatCmpOp, Function, FunctionType, Global,
    GlobalData, GlobalItem, GlobalRef, GlobalSymbol, Instruction, IntBinOp, IntCmpOp, IntUnOp,
    Linkage, Module, Operand, SourceOrigin, StructField, Terminator, Type, Value, ValueId, ValueKind,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TextError {
    pub offset: usize,
    pub message: String,
}

impl std::fmt::Display for TextError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TUIR text at byte {}: {}", self.offset, self.message)
    }
}

impl std::error::Error for TextError {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParsedText {
    pub target: Option<String>,
    pub module: Module,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum TokenKind {
    Word(String),
    String(String),
    Punct(char),
    Arrow,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Token {
    kind: TokenKind,
    offset: usize,
}

pub fn parse_text(input: &str) -> Result<ParsedText, TextError> {
    let tokens = tokenize(input)?;
    Parser {
        tokens,
        cursor: 0,
        version: 1,
        module: None,
        target: None,
        value_ids: Vec::new(),
        function_ids: Vec::new(),
        declarations: Vec::new(),
    }
    .parse()
}

pub fn print_text(
    module: &Module,
    target: Option<&str>,
) -> Result<String, Vec<crate::VerifyError>> {
    module.verify()?;
    let mut canonical = module.clone();
    canonicalize_values(&mut canonical);
    let module = &canonical;
    let mut out = String::new();
    writeln!(
        out,
        "tuir {}",
        if module.functions.iter().any(|f| f.external.is_none() && f.signature.variadic)
            || module.types.iter().any(|ty| matches!(ty, Type::VaList))
            || module.functions.iter().flat_map(|f| &f.blocks).flat_map(|b| &b.instructions).any(|instruction| matches!(instruction, Instruction::VaStart { .. } | Instruction::VaArg { .. } | Instruction::VaCopy { .. } | Instruction::VaEnd { .. }))
        {
            "0.9"
        } else if module_uses_c3d(module) {
            "0.8"
        } else if module_uses_c3c_globals(module) {
            "0.7"
        } else if module_uses_array_decay(module) {
            "0.6"
        } else if module_uses_array(module) {
            "0.5"
        } else if module_uses_opaque(module) {
            "0.4"
        } else if module_uses_variadic(module) {
            "0.3"
        } else if module_uses_c1(module) {
            "0.2"
        } else {
            "0.1"
        }
    )
    .unwrap();
    writeln!(out, "module {}", quote(&module.name)).unwrap();
    if let Some(target) = target {
        writeln!(out, "target {}", quote(target)).unwrap();
    }
    out.push_str("\ntypes {\n");
    for (id, ty) in module.types.iter().enumerate() {
        writeln!(out, "  type %t{id} = {}", print_type(ty)).unwrap();
    }
    out.push_str("}\n");
    for (id, global) in module.globals.iter().enumerate() {
        match &global.data {
            GlobalData::Bytes(bytes) => {
                write!(out, "data @g{id} bytes [").unwrap();
                for (index, byte) in bytes.iter().enumerate() {
                    if index > 0 {
                        out.push_str(", ");
                    }
                    write!(out, "{byte}").unwrap();
                }
                out.push(']');
            }
            GlobalData::Symbol(symbol) => {
                write!(
                    out,
                    "global @g{id} {}{}%t{} {} {{",
                    linkage_word(symbol.linkage),
                    if symbol.thread_local {
                        " thread_local "
                    } else {
                        " "
                    },
                    symbol.ty,
                    quote(&symbol.name)
                )
                .unwrap();
                for (index, item) in symbol.init.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    out.push(' ');
                    print_global_item(&mut out, item);
                }
                out.push_str(" }");
            }
            GlobalData::Extern(symbol) => {
                write!(
                    out,
                    "extern @g{id} {}%t{} {}",
                    if symbol.thread_local {
                        "thread_local "
                    } else {
                        ""
                    },
                    symbol.ty,
                    quote(&symbol.name)
                )
                .unwrap();
            }
        }
        print_origin(&mut out, global.origin.as_ref());
        out.push('\n');
    }

    for (id, function) in module.functions.iter().enumerate() {
        write!(out, "\ndeclare @f{id} {} (", quote(&function.name)).unwrap();
        out.push_str(&print_type_list(
            &function.signature.params,
            function.signature.variadic,
        ));
        write!(out, ") -> %t{}", function.signature.result).unwrap();
        if let Some(symbol) = &function.external {
            write!(
                out,
                " external {} {} {}",
                quote(&symbol.domain),
                quote(&symbol.link_name),
                quote(&symbol.calling_convention)
            )
            .unwrap();
            print_origin(&mut out, function.origin.as_ref());
        }
        out.push('\n');
    }
    for (function_id, function) in module.functions.iter().enumerate() {
        if function.external.is_some() {
            continue;
        }
        write!(
            out,
            "\nfunction @f{function_id} {} ",
            quote(&function.name)
        )
        .unwrap();
        if function.linkage != Linkage::External {
            out.push_str(linkage_word(function.linkage));
            out.push(' ');
        }
        out.push('(');
        for (index, value_id) in function.params.iter().enumerate() {
            if index > 0 {
                out.push_str(", ");
            }
            let value = &module.values[*value_id];
            write!(out, "%v{value_id}: %t{}", value.ty).unwrap();
        }
        if function.signature.variadic {
            if !function.params.is_empty() {
                out.push_str(", ");
            }
            out.push_str("...");
        }
        write!(out, ") -> %t{}", function.signature.result).unwrap();
        print_origin(&mut out, function.origin.as_ref());
        out.push_str(" {\n");
        for (block_id, block) in function.blocks.iter().enumerate() {
            write!(out, "  block ^b{block_id}").unwrap();
            if !block.params.is_empty() {
                out.push_str(" (");
                for (index, id) in block.params.iter().enumerate() {
                    if index > 0 {
                        out.push_str(", ");
                    }
                    write!(out, "%v{id}: %t{}", module.values[*id].ty).unwrap();
                }
                out.push(')');
            }
            print_origin(&mut out, block.origin.as_ref());
            out.push_str(" {\n");
            for instruction in &block.instructions {
                out.push_str("    ");
                print_instruction(module, &mut out, instruction);
                out.push('\n');
            }
            if let Some(term) = &block.terminator {
                out.push_str("    ");
                print_terminator(&mut out, term);
                print_origin(&mut out, block.terminator_origin.as_ref());
                out.push('\n');
            }
            out.push_str("  }\n");
        }
        out.push_str("}\n");
    }
    Ok(out)
}

fn linkage_word(linkage: Linkage) -> &'static str {
    match linkage {
        Linkage::Internal => "internal",
        Linkage::External => "external",
        Linkage::Weak => "weak",
    }
}

fn print_global_item(out: &mut String, item: &GlobalItem) {
    match item {
        GlobalItem::I32(value) => write!(out, "i32 {value}").unwrap(),
        GlobalItem::I64(value) => write!(out, "i64 {value}").unwrap(),
        GlobalItem::F32(bits) => write!(out, "f32 {:?}", f32::from_bits(*bits)).unwrap(),
        GlobalItem::F64(bits) => write!(out, "f64 {:?}", f64::from_bits(*bits)).unwrap(),
        GlobalItem::Zero => out.push_str("zero"),
        GlobalItem::Address(GlobalRef::Function(function)) => {
            write!(out, "address @f{function}").unwrap()
        }
        GlobalItem::Address(GlobalRef::Global(global)) => {
            write!(out, "address @g{global}").unwrap()
        }
        GlobalItem::Aggregate(items) => {
            out.push('{');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push(' ');
                print_global_item(out, item);
            }
            if !items.is_empty() {
                out.push(' ');
            }
            out.push('}');
        }
    }
}

fn module_uses_c3d(module: &Module) -> bool {
    let type_uses = module.types.iter().any(|ty| match ty {
        Type::Struct {
            is_union,
            packed,
            align,
            fields,
            ..
        } => {
            *is_union
                || *packed
                || align.is_some()
                || fields
                    .iter()
                    .any(|field| field.bit_width.is_some() || field.align.is_some())
        }
        Type::Array { length: 0, .. } => true,
        _ => false,
    });
    type_uses
        || module.functions.iter().any(|function| {
            function.blocks.iter().any(|block| {
                block.instructions.iter().any(|instruction| {
                    matches!(
                        instruction,
                        Instruction::BitfieldLoad { .. } | Instruction::BitfieldStore { .. }
                    )
                })
            })
        })
}

fn module_uses_c1(module: &Module) -> bool {
    module.uses_c1()
}

fn module_uses_opaque(module: &Module) -> bool {
    module
        .types
        .iter()
        .any(|ty| matches!(ty, Type::Opaque(_)))
}

fn module_uses_array(module: &Module) -> bool {
    module
        .types
        .iter()
        .any(|ty| matches!(ty, Type::Array { .. }))
}

fn module_uses_array_decay(module: &Module) -> bool {
    module.functions.iter().any(|function| {
        function.blocks.iter().any(|block| {
            block
                .instructions
                .iter()
                .any(|instruction| matches!(instruction, Instruction::ArrayDecay { .. }))
        })
    })
}

/// `tuir 0.7`: thread-local storage, floating-point and braced aggregate
/// initializers, and definition globals of non-struct object types.
fn module_uses_c3c_globals(module: &Module) -> bool {
    module.globals.iter().any(|global| match &global.data {
        GlobalData::Symbol(symbol) => {
            symbol.thread_local
                || !matches!(module.types.get(symbol.ty), Some(Type::Struct { .. }))
                || symbol.init.iter().any(|item| {
                    matches!(
                        item,
                        GlobalItem::F32(_) | GlobalItem::F64(_) | GlobalItem::Aggregate(_)
                    )
                })
        }
        GlobalData::Extern(symbol) => symbol.thread_local,
        GlobalData::Bytes(_) => false,
    })
}

fn module_uses_variadic(module: &Module) -> bool {
    module.functions.iter().any(|function| function.signature.variadic)
        || module.types.iter().any(|ty| match ty {
            Type::Block(signature) | Type::Function(signature) => signature.variadic,
            _ => false,
        })
}

fn print_type_list(params: &[usize], variadic: bool) -> String {
    let mut text = params
        .iter()
        .map(|param| format!("%t{param}"))
        .collect::<Vec<_>>()
        .join(", ");
    if variadic {
        if !text.is_empty() {
            text.push_str(", ");
        }
        text.push_str("...");
    }
    text
}

fn print_type(ty: &Type) -> String {
    match ty {
        Type::Pointer(inner) => format!("ptr<%t{inner}>"),
        Type::Block(signature) => format!(
            "block({}) -> %t{}",
            print_type_list(&signature.params, signature.variadic),
            signature.result
        ),
        Type::Function(signature) => format!(
            "func({}) -> %t{}",
            print_type_list(&signature.params, signature.variadic),
            signature.result
        ),
        Type::Struct {
            name,
            is_union,
            packed,
            align,
            fields,
        } => {
            let fields = fields
                .iter()
                .map(|field| {
                    let mut text = format!("{}: %t{}", quote(&field.name), field.ty);
                    if let Some(width) = field.bit_width {
                        write!(text, " bits {width}").unwrap();
                    }
                    if let Some(align) = field.align {
                        write!(text, " align {align}").unwrap();
                    }
                    text
                })
                .collect::<Vec<_>>()
                .join(", ");
            let mut text = String::new();
            if *packed {
                text.push_str("packed ");
            }
            text.push_str(if *is_union { "union " } else { "struct " });
            text.push_str(&quote(name));
            if let Some(align) = align {
                write!(text, " align {align}").unwrap();
            }
            write!(text, " {{ {fields} }}").unwrap();
            text
        }
        Type::Opaque(name) => format!("opaque {}", quote(name)),
        Type::VaList => "va_list".into(),
        Type::Array { element, length } => format!("array<{length}, %t{element}>"),
        scalar => scalar.text_name().into(),
    }
}

fn print_origin(out: &mut String, origin: Option<&SourceOrigin>) {
    if let Some(origin) = origin {
        write!(
            out,
            " origin {}:{}:{}{}",
            quote(&origin.file),
            origin.line,
            origin.column,
            if origin.synthetic { " synthetic" } else { "" }
        )
        .unwrap();
    }
}

fn print_operand(out: &mut String, operand: &Operand) {
    match operand {
        Operand::Value(id) => write!(out, "%v{id}").unwrap(),
        Operand::I32(value) => write!(out, "{value}").unwrap(),
        Operand::Bool(value) => write!(out, "{value}").unwrap(),
    }
}

fn operand_type_id(module: &Module, operand: &Operand) -> Option<usize> {
    match operand {
        Operand::Value(id) => module.values.get(*id).map(|value| value.ty),
        Operand::I32(_) => module.types.iter().position(|ty| *ty == Type::I32),
        Operand::Bool(_) => module.types.iter().position(|ty| *ty == Type::Bool),
    }
}

/// C1 arithmetic prints its `: %tN` annotation whenever one exists, and falls
/// back to the operand value type when the builder omitted it, so a 0.2 module
/// never re-reads as the untyped v0.1 form.
fn annotation_type(
    module: &Module,
    ty: Option<usize>,
    lhs: &Operand,
    rhs: Option<&Operand>,
) -> Option<usize> {
    ty.or_else(|| operand_type_id(module, lhs))
        .or_else(|| rhs.and_then(|rhs| operand_type_id(module, rhs)))
}

fn print_instruction(module: &Module, out: &mut String, instruction: &Instruction) {
    match instruction {
        Instruction::IntConst {
            result,
            ty,
            value,
            origin,
        } => {
            write!(out, "%v{result} = int.const %t{ty}, {value}").unwrap();
            print_origin(out, origin.as_ref());
        }
        Instruction::FloatConst {
            result,
            ty,
            value,
            origin,
        } => {
            write!(out, "%v{result} = float.const %t{ty}, {value}").unwrap();
            print_origin(out, origin.as_ref());
        }
        Instruction::IntBin {
            result,
            op,
            lhs,
            rhs,
            ty,
            origin,
        } => {
            write!(out, "%v{result} = {} ", op.opcode()).unwrap();
            print_operand(out, lhs);
            out.push_str(", ");
            print_operand(out, rhs);
            if let Some(ty) = annotation_type(module, *ty, lhs, Some(rhs)) {
                write!(out, " : %t{ty}").unwrap();
            }
            print_origin(out, origin.as_ref());
        }
        Instruction::IntUn {
            result,
            op,
            value,
            ty,
            origin,
        } => {
            write!(out, "%v{result} = {} ", op.opcode()).unwrap();
            print_operand(out, value);
            if let Some(ty) = annotation_type(module, *ty, value, None) {
                write!(out, " : %t{ty}").unwrap();
            }
            print_origin(out, origin.as_ref());
        }
        Instruction::IntCmp {
            result,
            op,
            lhs,
            rhs,
            ty,
            origin,
        } => {
            write!(out, "%v{result} = {} ", op.opcode()).unwrap();
            print_operand(out, lhs);
            out.push_str(", ");
            print_operand(out, rhs);
            if let Some(ty) = annotation_type(module, *ty, lhs, Some(rhs)) {
                write!(out, " : %t{ty}").unwrap();
            }
            print_origin(out, origin.as_ref());
        }
        Instruction::FloatBin {
            result,
            op,
            lhs,
            rhs,
            ty,
            origin,
        } => {
            write!(out, "%v{result} = {} ", op.opcode()).unwrap();
            print_operand(out, lhs);
            out.push_str(", ");
            print_operand(out, rhs);
            if let Some(ty) = annotation_type(module, *ty, lhs, Some(rhs)) {
                write!(out, " : %t{ty}").unwrap();
            }
            print_origin(out, origin.as_ref());
        }
        Instruction::FloatNeg {
            result,
            value,
            ty,
            origin,
        } => {
            write!(out, "%v{result} = fneg ").unwrap();
            print_operand(out, value);
            if let Some(ty) = annotation_type(module, *ty, value, None) {
                write!(out, " : %t{ty}").unwrap();
            }
            print_origin(out, origin.as_ref());
        }
        Instruction::FloatCmp {
            result,
            op,
            lhs,
            rhs,
            ty,
            origin,
        } => {
            write!(out, "%v{result} = {} ", op.opcode()).unwrap();
            print_operand(out, lhs);
            out.push_str(", ");
            print_operand(out, rhs);
            if let Some(ty) = annotation_type(module, *ty, lhs, Some(rhs)) {
                write!(out, " : %t{ty}").unwrap();
            }
            print_origin(out, origin.as_ref());
        }
        Instruction::FpConvert {
            result,
            value,
            target,
            origin,
        } => {
            write!(out, "%v{result} = fp.convert ").unwrap();
            print_operand(out, value);
            write!(out, " to %t{target}").unwrap();
            print_origin(out, origin.as_ref());
        }
        Instruction::IntToFloat {
            result,
            value,
            target,
            origin,
        } => {
            write!(out, "%v{result} = int.to_fp ").unwrap();
            print_operand(out, value);
            write!(out, " to %t{target}").unwrap();
            print_origin(out, origin.as_ref());
        }
        Instruction::FloatToInt {
            result,
            value,
            target,
            origin,
        } => {
            write!(out, "%v{result} = fp.to_int ").unwrap();
            print_operand(out, value);
            write!(out, " to %t{target}").unwrap();
            print_origin(out, origin.as_ref());
        }
        Instruction::FloatToBool {
            result,
            value,
            origin,
        } => {
            write!(out, "%v{result} = fp.to_bool ").unwrap();
            print_operand(out, value);
            print_origin(out, origin.as_ref());
        }
        Instruction::SizeOf {
            result,
            source,
            target,
            origin,
        } => {
            write!(out, "%v{result} = size.of %t{source} to %t{target}").unwrap();
            print_origin(out, origin.as_ref());
        }
        Instruction::AlignOf {
            result,
            source,
            target,
            origin,
        } => {
            write!(out, "%v{result} = align.of %t{source} to %t{target}").unwrap();
            print_origin(out, origin.as_ref());
        }
        Instruction::Add {
            result,
            lhs,
            rhs,
            origin,
        }
        | Instruction::Sub {
            result,
            lhs,
            rhs,
            origin,
        }
        | Instruction::Mul {
            result,
            lhs,
            rhs,
            origin,
        } => {
            let opcode = match instruction {
                Instruction::Add { .. } => "add",
                Instruction::Sub { .. } => "sub",
                _ => "mul",
            };
            write!(out, "%v{result} = {opcode} ").unwrap();
            print_operand(out, lhs);
            out.push_str(", ");
            print_operand(out, rhs);
            print_origin(out, origin.as_ref());
        }
        Instruction::CompareLt {
            result,
            lhs,
            rhs,
            origin,
        } => {
            write!(out, "%v{result} = cmp.slt ").unwrap();
            print_operand(out, lhs);
            out.push_str(", ");
            print_operand(out, rhs);
            print_origin(out, origin.as_ref());
        }
        Instruction::CompareEq {
            result,
            lhs,
            rhs,
            origin,
        } => {
            write!(out, "%v{result} = cmp.eq ").unwrap();
            print_operand(out, lhs);
            out.push_str(", ");
            print_operand(out, rhs);
            print_origin(out, origin.as_ref());
        }
        Instruction::Alloca {
            result,
            element,
            origin,
        } => {
            write!(out, "%v{result} = alloca %t{element}").unwrap();
            print_origin(out, origin.as_ref());
        }
        Instruction::IntConvert {
            result,
            value,
            target,
            origin,
        } => {
            write!(out, "%v{result} = int.convert ").unwrap();
            print_operand(out, value);
            write!(out, " to %t{target}").unwrap();
            print_origin(out, origin.as_ref());
        }
        Instruction::Load {
            result,
            address,
            origin,
        } => {
            write!(out, "%v{result} = load ").unwrap();
            print_operand(out, address);
            print_origin(out, origin.as_ref());
        }
        Instruction::Store {
            address,
            value,
            origin,
        } => {
            out.push_str("store ");
            print_operand(out, address);
            out.push_str(", ");
            print_operand(out, value);
            print_origin(out, origin.as_ref());
        }
        Instruction::BitfieldLoad {
            result,
            address,
            ty,
            bit_offset,
            bit_width,
            signed,
            origin,
        } => {
            write!(out, "%v{result} = bitfield.load ").unwrap();
            print_operand(out, address);
            write!(out, ", %t{ty}, {bit_offset}, {bit_width}").unwrap();
            if *signed {
                out.push_str(" signed");
            }
            print_origin(out, origin.as_ref());
        }
        Instruction::BitfieldStore {
            address,
            value,
            ty,
            bit_offset,
            bit_width,
            origin,
        } => {
            out.push_str("bitfield.store ");
            print_operand(out, address);
            out.push_str(", ");
            print_operand(out, value);
            write!(out, ", %t{ty}, {bit_offset}, {bit_width}").unwrap();
            print_origin(out, origin.as_ref());
        }
        Instruction::GlobalAddress {
            result,
            global,
            origin,
        } => {
            write!(out, "%v{result} = global.address @g{global}").unwrap();
            print_origin(out, origin.as_ref());
        }
        Instruction::FieldAddress {
            result,
            base,
            field,
            origin,
        } => {
            write!(out, "%v{result} = field.address ").unwrap();
            print_operand(out, base);
            write!(out, ", {field}").unwrap();
            print_origin(out, origin.as_ref());
        }
        Instruction::ArrayDecay {
            result,
            address,
            origin,
        } => {
            write!(out, "%v{result} = array.decay ").unwrap();
            print_operand(out, address);
            print_origin(out, origin.as_ref());
        }
        Instruction::NullPointer {
            result,
            pointer,
            origin,
        } => {
            write!(out, "%v{result} = null.ptr %t{pointer}").unwrap();
            print_origin(out, origin.as_ref());
        }
        Instruction::PtrCast {
            result,
            value,
            target,
            origin,
        } => {
            write!(out, "%v{result} = ptr.cast ").unwrap();
            print_operand(out, value);
            write!(out, " to %t{target}").unwrap();
            print_origin(out, origin.as_ref());
        }
        Instruction::PtrOffset {
            result,
            base,
            index,
            origin,
        } => {
            write!(out, "%v{result} = ptr.offset ").unwrap();
            print_operand(out, base);
            out.push_str(", ");
            print_operand(out, index);
            print_origin(out, origin.as_ref());
        }
        Instruction::Call {
            result,
            function,
            args,
            origin,
        } => {
            if let Some(result) = result {
                write!(out, "%v{result} = ").unwrap();
            }
            write!(out, "call @f{function}(").unwrap();
            for (index, arg) in args.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                print_operand(out, arg);
            }
            out.push(')');
            print_origin(out, origin.as_ref());
        }
        Instruction::FnAddress {
            result,
            function,
            origin,
        } => {
            write!(out, "%v{result} = fn.address @f{function}").unwrap();
            print_origin(out, origin.as_ref());
        }
        Instruction::VaStart { list, origin } => {
            write!(out, "va.start %v{list}").unwrap();
            print_origin(out, origin.as_ref());
        }
        Instruction::VaArg { result, list, origin } => {
            write!(out, "%v{result} = va.arg %v{list}, %t{}", module.values[*result].ty).unwrap();
            print_origin(out, origin.as_ref());
        }
        Instruction::VaCopy { dst, src, origin } => {
            write!(out, "va.copy %v{dst}, %v{src}").unwrap();
            print_origin(out, origin.as_ref());
        }
        Instruction::VaEnd { list, origin } => {
            write!(out, "va.end %v{list}").unwrap();
            print_origin(out, origin.as_ref());
        }
        Instruction::CallIndirect {
            result,
            callee,
            args,
            origin,
        } => {
            if let Some(result) = result {
                write!(out, "%v{result} = ").unwrap();
            }
            out.push_str("call.indirect ");
            print_operand(out, callee);
            out.push('(');
            for (index, arg) in args.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                print_operand(out, arg);
            }
            out.push(')');
            print_origin(out, origin.as_ref());
        }
        Instruction::CallBlock {
            result,
            callee,
            args,
            origin,
        } => {
            if let Some(result) = result {
                write!(out, "%v{result} = ").unwrap();
            }
            out.push_str("call.block ");
            print_operand(out, callee);
            out.push('(');
            for (index, arg) in args.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                print_operand(out, arg);
            }
            out.push(')');
            print_origin(out, origin.as_ref());
        }
    }
}

fn print_terminator(out: &mut String, term: &Terminator) {
    match term {
        Terminator::Return(value) => {
            out.push_str("return");
            if let Some(value) = value {
                out.push(' ');
                print_operand(out, value);
            }
        }
        Terminator::Branch {
            condition,
            then_block,
            then_args,
            else_block,
            else_args,
        } => {
            out.push_str("branch ");
            print_operand(out, condition);
            out.push_str(", ");
            print_edge(out, *then_block, then_args);
            out.push_str(", ");
            print_edge(out, *else_block, else_args);
        }
        Terminator::Jump { target, args } => {
            out.push_str("jump ");
            print_edge(out, *target, args);
        }
        Terminator::Unreachable => out.push_str("unreachable"),
    }
}

fn print_edge(out: &mut String, target: usize, args: &[Operand]) {
    write!(out, "^b{target}").unwrap();
    if !args.is_empty() {
        out.push('(');
        for (index, arg) in args.iter().enumerate() {
            if index > 0 {
                out.push_str(", ");
            }
            print_operand(out, arg);
        }
        out.push(')');
    }
}

fn canonicalize_values(module: &mut Module) {
    let mut order = Vec::new();
    for function in &module.functions {
        order.extend(function.params.iter().copied());
        for block in &function.blocks {
            order.extend(block.params.iter().copied());
            for instruction in &block.instructions {
                order.extend(crate::instruction_results(instruction));
            }
        }
    }
    let mut remap = vec![0; module.values.len()];
    for (new, &old) in order.iter().enumerate() {
        remap[old] = new;
    }
    for function in &mut module.functions {
        for id in &mut function.params {
            *id = remap[*id];
        }
        for block in &mut function.blocks {
            for id in &mut block.params {
                *id = remap[*id];
            }
            for instruction in &mut block.instructions {
                remap_instruction(instruction, &remap);
            }
            remap_terminator(block.terminator.as_mut(), &remap);
        }
    }
    let old_values = module.values.clone();
    module.values = order
        .into_iter()
        .map(|old| old_values[old].clone())
        .collect();
}

fn remap_operand(operand: &mut Operand, remap: &[usize]) {
    if let Operand::Value(id) = operand {
        *id = remap[*id];
    }
}
fn remap_instruction(instruction: &mut Instruction, remap: &[usize]) {
    match instruction {
        Instruction::Add { result, .. }
        | Instruction::Sub { result, .. }
        | Instruction::Mul { result, .. }
        | Instruction::CompareEq { result, .. }
        | Instruction::CompareLt { result, .. }
        | Instruction::IntConst { result, .. }
        | Instruction::FloatConst { result, .. }
        | Instruction::IntBin { result, .. }
        | Instruction::IntUn { result, .. }
        | Instruction::IntCmp { result, .. }
        | Instruction::FloatBin { result, .. }
        | Instruction::FloatNeg { result, .. }
        | Instruction::FloatCmp { result, .. }
        | Instruction::FpConvert { result, .. }
        | Instruction::IntToFloat { result, .. }
        | Instruction::FloatToInt { result, .. }
        | Instruction::FloatToBool { result, .. }
        | Instruction::SizeOf { result, .. }
        | Instruction::AlignOf { result, .. }
        | Instruction::Alloca { result, .. }
        | Instruction::IntConvert { result, .. }
        | Instruction::Load { result, .. }
        | Instruction::BitfieldLoad { result, .. }
        | Instruction::GlobalAddress { result, .. }
        | Instruction::FieldAddress { result, .. }
        | Instruction::NullPointer { result, .. }
        | Instruction::PtrCast { result, .. }
        | Instruction::PtrOffset { result, .. }
        | Instruction::ArrayDecay { result, .. }
        | Instruction::VaArg { result, .. }
        | Instruction::FnAddress { result, .. } => *result = remap[*result],
        _ => {}
    }
    match instruction {
        Instruction::Add { lhs, rhs, .. }
        | Instruction::Sub { lhs, rhs, .. }
        | Instruction::Mul { lhs, rhs, .. }
        | Instruction::CompareEq { lhs, rhs, .. }
        | Instruction::CompareLt { lhs, rhs, .. }
        | Instruction::IntBin { lhs, rhs, .. }
        | Instruction::IntCmp { lhs, rhs, .. }
        | Instruction::FloatBin { lhs, rhs, .. }
        | Instruction::FloatCmp { lhs, rhs, .. } => {
            remap_operand(lhs, remap);
            remap_operand(rhs, remap);
        }
        Instruction::IntConst { .. } | Instruction::FloatConst { .. } => {}
        Instruction::IntUn { value, .. }
        | Instruction::FloatNeg { value, .. }
        | Instruction::FloatToBool { value, .. } => remap_operand(value, remap),
        Instruction::FpConvert { value, .. }
        | Instruction::IntToFloat { value, .. }
        | Instruction::FloatToInt { value, .. } => remap_operand(value, remap),
        Instruction::SizeOf { .. } | Instruction::AlignOf { .. } => {}
        Instruction::Alloca { .. } => {}
        Instruction::IntConvert { value, .. } => remap_operand(value, remap),
        Instruction::Load { address, .. } => remap_operand(address, remap),
        Instruction::BitfieldLoad { address, .. } => remap_operand(address, remap),
        Instruction::Store { address, value, .. }
        | Instruction::BitfieldStore { address, value, .. } => {
            remap_operand(address, remap);
            remap_operand(value, remap);
        }
        Instruction::GlobalAddress { .. } => {}
        Instruction::FieldAddress { base, .. } => remap_operand(base, remap),
        Instruction::NullPointer { .. } => {}
        Instruction::PtrCast { value, .. } => remap_operand(value, remap),
        Instruction::ArrayDecay { address, .. } => remap_operand(address, remap),
        Instruction::PtrOffset { base, index, .. } => {
            remap_operand(base, remap);
            remap_operand(index, remap);
        }
        Instruction::Call { args, result, .. } => {
            for arg in args {
                remap_operand(arg, remap);
            }
            if let Some(id) = result {
                *id = remap[*id];
            }
        }
        Instruction::CallBlock {
            callee,
            args,
            result,
            ..
        }
        | Instruction::CallIndirect {
            callee,
            args,
            result,
            ..
        } => {
            remap_operand(callee, remap);
            for arg in args {
                remap_operand(arg, remap);
            }
            if let Some(id) = result {
                *id = remap[*id];
            }
        }
        Instruction::VaStart { list, .. } | Instruction::VaEnd { list, .. } => *list = remap[*list],
        Instruction::VaArg { list, .. } => *list = remap[*list],
        Instruction::VaCopy { dst, src, .. } => {
            *dst = remap[*dst];
            *src = remap[*src];
        }
        Instruction::FnAddress { .. } => {}
    }
}
fn remap_terminator(terminator: Option<&mut Terminator>, remap: &[usize]) {
    match terminator {
        Some(Terminator::Return(Some(value))) => remap_operand(value, remap),
        Some(Terminator::Branch {
            condition,
            then_args,
            else_args,
            ..
        }) => {
            remap_operand(condition, remap);
            for value in then_args.iter_mut().chain(else_args) {
                remap_operand(value, remap);
            }
        }
        Some(Terminator::Jump { args, .. }) => {
            for value in args {
                remap_operand(value, remap)
            }
        }
        _ => {}
    }
}

fn quote(value: &str) -> String {
    let mut result = String::from("\"");
    for ch in value.chars() {
        match ch {
            '\\' => result.push_str("\\\\"),
            '"' => result.push_str("\\\""),
            '\n' => result.push_str("\\n"),
            _ => result.push(ch),
        }
    }
    result.push('"');
    result
}

fn tokenize(input: &str) -> Result<Vec<Token>, TextError> {
    let mut tokens = Vec::new();
    let mut chars = input.char_indices().peekable();
    while let Some((offset, ch)) = chars.next() {
        if ch.is_whitespace() {
            continue;
        }
        if ch == '#' {
            while let Some((_, next)) = chars.next() {
                if next == '\n' {
                    break;
                }
            }
            continue;
        }
        if ch == '"' {
            let mut value = String::new();
            let mut closed = false;
            while let Some((at, next)) = chars.next() {
                match next {
                    '"' => {
                        closed = true;
                        break;
                    }
                    '\\' => match chars.next() {
                        Some((_, '"')) => value.push('"'),
                        Some((_, '\\')) => value.push('\\'),
                        Some((_, 'n')) => value.push('\n'),
                        Some((escape_offset, other)) => {
                            return Err(TextError {
                                offset: escape_offset,
                                message: format!("unsupported escape \\{other}"),
                            });
                        }
                        None => {
                            return Err(TextError {
                                offset: at,
                                message: "unterminated escape".into(),
                            })
                        }
                    },
                    other => value.push(other),
                }
            }
            if !closed {
                return Err(TextError {
                    offset,
                    message: "unterminated string".into(),
                });
            }
            tokens.push(Token {
                kind: TokenKind::String(value),
                offset,
            });
            continue;
        }
        if ch == '-' && chars.peek().is_some_and(|(_, next)| *next == '>') {
            chars.next();
            tokens.push(Token {
                kind: TokenKind::Arrow,
                offset,
            });
            continue;
        }
        if "{}(),:=<>[]".contains(ch) {
            tokens.push(Token {
                kind: TokenKind::Punct(ch),
                offset,
            });
            continue;
        }
        let start = offset;
        let mut word = String::from(ch);
        while let Some((_, next)) = chars.peek() {
            if next.is_whitespace() || "{}(),:=<>[]\"#".contains(*next) {
                break;
            }
            if *next == '-' {
                // Keep a signed exponent (`1e-3`) inside one word; every other
                // `-` still starts its own token (negative literals, arrows).
                let mut after = chars.clone();
                after.next();
                if (word.ends_with('e') || word.ends_with('E'))
                    && after.peek().is_some_and(|(_, digit)| digit.is_ascii_digit())
                {
                    word.push('-');
                    chars.next();
                    continue;
                }
                break;
            }
            word.push(*next);
            chars.next();
        }
        tokens.push(Token {
            kind: TokenKind::Word(word),
            offset: start,
        });
    }
    Ok(tokens)
}

struct Parser {
    tokens: Vec<Token>,
    cursor: usize,
    version: u32,
    module: Option<Module>,
    target: Option<String>,
    value_ids: Vec<usize>,
    function_ids: Vec<usize>,
    declarations: Vec<(String, FunctionType, Option<ExternalSymbol>)>,
}

impl Parser {
    fn parse(mut self) -> Result<ParsedText, TextError> {
        self.word("tuir")?;
        self.version = match self.take_word()?.as_str() {
            "0.1" => 1,
            "0.2" => 2,
            "0.3" => 3,
            "0.4" => 4,
            "0.5" => 5,
            "0.6" => 6,
            "0.7" => 7,
            "0.8" => 8,
            "0.9" => 9,
            other => {
                return self.fail_at_previous(format!("unsupported tuir version `{other}`"))
            }
        };
        self.word("module")?;
        let name = self.string()?;
        self.module = Some(Module::new(name));
        if self.peek_word("target") {
            self.word("target")?;
            self.target = Some(self.string()?);
        }
        self.word("types")?;
        self.punct('{')?;
        while !self.peek_punct('}') {
            self.word("type")?;
            let id = self.type_id()?;
            self.punct('=')?;
            if id != self.module().types.len() {
                return self.fail("type IDs must be defined in order");
            }
            let ty = self.type_expr()?;
            self.module_mut().add_type(ty);
        }
        self.punct('}')?;

        loop {
            if self.peek_word("data") {
                self.word("data")?;
                let id = self.id("@g", "global")?;
                if id != self.module().globals.len() {
                    return self.fail("global IDs must be defined in order");
                }
                self.word("bytes")?;
                self.punct('[')?;
                let mut bytes = Vec::new();
                if !self.peek_punct(']') {
                    loop {
                        let word = self.take_word()?;
                        let byte = word.parse::<u8>().map_err(|_| TextError {
                            offset: self.previous_offset(),
                            message: format!("invalid global byte `{word}`"),
                        })?;
                        bytes.push(byte);
                        if !self.consume_punct(',') {
                            break;
                        }
                    }
                }
                self.punct(']')?;
                let origin = self.origin()?;
                self.module_mut().globals.push(Global {
                    data: GlobalData::Bytes(bytes),
                    origin,
                });
                continue;
            }
            if self.peek_word("extern") {
                self.word("extern")?;
                let id = self.id("@g", "global")?;
                if id != self.module().globals.len() {
                    return self.fail("global IDs must be defined in order");
                }
                let thread_local = self.thread_local_keyword()?;
                let ty = self.type_id()?;
                let name = self.string()?;
                let origin = self.origin()?;
                self.module_mut().globals.push(Global {
                    data: GlobalData::Extern(ExternGlobal {
                        name,
                        ty,
                        thread_local,
                    }),
                    origin,
                });
                continue;
            }
            if self.peek_word("global") {
                self.word("global")?;
                let id = self.id("@g", "global")?;
                if id != self.module().globals.len() {
                    return self.fail("global IDs must be defined in order");
                }
                let linkage = if self.peek_word("internal")
                    || self.peek_word("external")
                    || self.peek_word("weak")
                {
                    let word = self.take_word()?;
                    match word.as_str() {
                        "internal" => Linkage::Internal,
                        "external" => Linkage::External,
                        "weak" => Linkage::Weak,
                        _ => unreachable!(),
                    }
                } else {
                    Linkage::Internal
                };
                let thread_local = self.thread_local_keyword()?;
                let ty = self.type_id()?;
                let name = self.string()?;
                self.punct('{')?;
                let mut init = Vec::new();
                if !self.peek_punct('}') {
                    loop {
                        init.push(self.global_item()?);
                        if !self.consume_punct(',') {
                            break;
                        }
                    }
                }
                self.punct('}')?;
                let origin = self.origin()?;
                self.module_mut().globals.push(Global {
                    data: GlobalData::Symbol(GlobalSymbol {
                        name,
                        ty,
                        linkage,
                        thread_local,
                        init,
                    }),
                    origin,
                });
                continue;
            }
            break;
        }

        while self.peek_word("declare") {
            self.declaration()?;
        }
        while !self.is_eof() {
            self.function()?;
        }
        if self
            .declarations
            .iter()
            .enumerate()
            .any(|(id, (_, _, external))| external.is_none() && !self.function_ids.contains(&id))
        {
            return self.fail("every function declaration requires a definition");
        }
        let module = self.module.take().unwrap();
        module.verify().map_err(|errors| TextError {
            offset: self.current_offset(),
            message: errors
                .into_iter()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
                .join("; "),
        })?;
        Ok(ParsedText {
            target: self.target,
            module,
        })
    }

    /// Parse `(%tN, ...)`, where a trailing `...` marks a C variadic
    /// signature. `...` is only meaningful from `tuir 0.3` on.
    fn type_list(&mut self) -> Result<(Vec<usize>, bool), TextError> {
        self.punct('(')?;
        let mut params = Vec::new();
        let mut variadic = false;
        if !self.peek_punct(')') {
            loop {
                if self.peek_word("...") {
                    if self.version < 3 {
                        return self.fail("`...` requires tuir 0.3");
                    }
                    self.word("...")?;
                    variadic = true;
                    break;
                }
                let ty = self.type_id()?;
                self.require_type(ty)?;
                params.push(ty);
                if !self.consume_punct(',') {
                    break;
                }
            }
        }
        self.punct(')')?;
        Ok((params, variadic))
    }

    fn declaration(&mut self) -> Result<(), TextError> {
        self.word("declare")?;
        let id = self.func_id()?;
        if id != self.declarations.len() {
            return self.fail("function declarations must be numbered in order");
        }
        let name = self.string()?;
        if self
            .declarations
            .iter()
            .any(|(existing, _, _)| existing == &name)
        {
            return self.fail("duplicate function declaration name");
        }
        let (params, variadic) = self.type_list()?;
        self.arrow()?;
        let result = self.type_id()?;
        self.require_type(result)?;
        let external = if self.peek_word("external") {
            self.word("external")?;
            Some(ExternalSymbol {
                domain: self.string()?,
                link_name: self.string()?,
                calling_convention: self.string()?,
            })
        } else {
            None
        };
        let origin = if external.is_some() {
            self.origin()?
        } else {
            None
        };
        let signature = FunctionType {
            params,
            result,
            variadic,
        };
        self.module_mut().functions.push(Function {
            external: external.clone(),
            linkage: Linkage::External,
            name: name.clone(),
            signature: signature.clone(),
            params: Vec::new(),
            blocks: Vec::new(),
            origin,
        });
        self.declarations.push((name, signature, external));
        Ok(())
    }

    fn function(&mut self) -> Result<(), TextError> {
        self.word("function")?;
        let id = self.func_id()?;
        let expected = if self.declarations.is_empty() {
            self.module.as_ref().unwrap().functions.len()
        } else if let Some((pending, _)) = self
            .declarations
            .iter()
            .enumerate()
            .find(|(id, (_, _, external))| {
                external.is_none() && !self.function_ids.contains(id)
            })
        {
            pending
        } else {
            self.module.as_ref().unwrap().functions.len()
        };
        if id != expected || self.function_ids.contains(&id) {
            return self.fail("function IDs must be defined in order");
        }
        let name = self.string()?;
        let linkage = if self.peek_word("weak") {
            self.word("weak")?;
            Linkage::Weak
        } else if self.peek_word("internal") {
            self.word("internal")?;
            Linkage::Internal
        } else {
            Linkage::External
        };
        self.punct('(')?;
        let mut params = Vec::new();
        let mut param_types = Vec::new();
        let mut variadic = false;
        if !self.peek_punct(')') {
            loop {
                if self.peek_word("...") {
                    if self.version < 9 {
                        return self.fail("variadic function definitions require tuir 0.9");
                    }
                    self.word("...")?;
                    variadic = true;
                    break;
                }
                let (value_id, ty) = self.param()?;
                if value_id != self.value_ids.len() {
                    return self.fail("value IDs must be defined in order");
                }
                let value = self.module_mut().add_value(Value {
                    ty,
                    kind: ValueKind::Parameter {
                        function: id,
                        index: params.len(),
                    },
                    origin: None,
                });
                self.value_ids.push(value);
                params.push(value);
                param_types.push(ty);
                if !self.consume_punct(',') {
                    break;
                }
            }
        }
        self.punct(')')?;
        self.arrow()?;
        let result = self.type_id()?;
        self.require_type(result)?;
        let origin = self.origin()?;
        if id < self.declarations.len() {
            let signature = FunctionType {
                params: param_types.clone(),
                result,
                variadic,
            };
            if self
                .declarations
                .get(id)
                .map(|(decl_name, decl_signature, external)| (decl_name, decl_signature, external))
                != Some((&name, &signature, &None))
            {
                return self.fail("function definition does not match its declaration");
            }
        }
        self.punct('{')?;
        let mut function = Function {
            external: None,
            linkage,
            name,
            signature: FunctionType {
                params: param_types,
                result,
                variadic,
            },
            params,
            blocks: Vec::new(),
            origin,
        };
        while !self.peek_punct('}') {
            let block_id = function.blocks.len();
            let block = self.block(id, block_id)?;
            function.blocks.push(block);
        }
        self.punct('}')?;
        if function.blocks.is_empty() {
            return self.fail("function must define at least one block");
        }
        if id < self.module.as_ref().unwrap().functions.len() {
            self.module_mut().functions[id] = function;
        } else {
            self.module_mut().functions.push(function);
        }
        self.function_ids.push(id);
        Ok(())
    }

    fn block(&mut self, function_id: usize, expected: usize) -> Result<Block, TextError> {
        self.word("block")?;
        let id = self.block_id()?;
        if id != expected {
            return self.fail("block IDs must be defined in order within their function");
        }
        let mut params = Vec::new();
        if self.consume_punct('(') {
            if !self.peek_punct(')') {
                loop {
                    let (value_id, ty) = self.param()?;
                    if value_id != self.value_ids.len() {
                        return self.fail("value IDs must be defined in order");
                    }
                    let value = self.module_mut().add_value(Value {
                        ty,
                        kind: ValueKind::BlockParameter {
                            function: function_id,
                            block: id,
                            index: params.len(),
                        },
                        origin: None,
                    });
                    self.value_ids.push(value);
                    params.push(value);
                    if !self.consume_punct(',') {
                        break;
                    }
                }
            }
            self.punct(')')?;
        }
        let origin = self.origin()?;
        self.punct('{')?;
        let mut block = Block {
            name: format!("b{id}"),
            params,
            instructions: Vec::new(),
            terminator: None,
            origin,
            terminator_origin: None,
        };
        while !self.peek_word("return")
            && !self.peek_word("jump")
            && !self.peek_word("branch")
            && !self.peek_word("unreachable")
        {
            block
                .instructions
                .push(self.instruction(function_id, id, block.instructions.len())?);
        }
        let (terminator, terminator_origin) = self.terminator()?;
        block.terminator = Some(terminator);
        block.terminator_origin = terminator_origin;
        self.punct('}')?;
        Ok(block)
    }

    fn instruction(
        &mut self,
        function_id: usize,
        block_id: usize,
        index: usize,
    ) -> Result<Instruction, TextError> {
        let result_id = if self.peek_word_prefix("%v") {
            let id = self.value_id()?;
            self.punct('=')?;
            Some(id)
        } else {
            None
        };
        let opcode = self.take_word()?;
        let instruction = match opcode.as_str() {
            "add" | "sub" | "mul" | "cmp.eq" | "cmp.slt" => {
                let lhs = self.operand()?;
                self.punct(',')?;
                let rhs = self.operand()?;
                let annotation = if self.consume_punct(':') {
                    Some(self.type_id()?)
                } else {
                    None
                };
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                let comparator = matches!(opcode.as_str(), "cmp.eq" | "cmp.slt");
                let c1 = match annotation {
                    Some(annotation) => {
                        self.require_c1(&opcode)?;
                        self.require_type(annotation)?;
                        true
                    }
                    None => {
                        self.version >= 2
                            && (self.c1_operand(&lhs) || self.c1_operand(&rhs))
                    }
                };
                if c1 {
                    if comparator {
                        let op = if opcode == "cmp.eq" {
                            IntCmpOp::Eq
                        } else {
                            IntCmpOp::Slt
                        };
                        let bool_ty = self.scalar_type(Type::Bool)?;
                        self.define_result(
                            result,
                            function_id,
                            block_id,
                            index,
                            bool_ty,
                            origin.clone(),
                        )?;
                        Instruction::IntCmp {
                            result,
                            op,
                            lhs,
                            rhs,
                            ty: annotation,
                            origin,
                        }
                    } else {
                        let ty = annotation
                            .or_else(|| self.operand_type_id(&lhs))
                            .or_else(|| self.operand_type_id(&rhs))
                            .ok_or_else(|| {
                                self.error("integer arithmetic needs a type annotation")
                            })?;
                        self.require_type(ty)?;
                        self.define_result(
                            result,
                            function_id,
                            block_id,
                            index,
                            ty,
                            origin.clone(),
                        )?;
                        let op = match opcode.as_str() {
                            "add" => IntBinOp::Add,
                            "sub" => IntBinOp::Sub,
                            _ => IntBinOp::Mul,
                        };
                        Instruction::IntBin {
                            result,
                            op,
                            lhs,
                            rhs,
                            ty: annotation,
                            origin,
                        }
                    }
                } else {
                    self.define_result(
                        result,
                        function_id,
                        block_id,
                        index,
                        self.scalar_type(if comparator {
                            Type::Bool
                        } else {
                            Type::I32
                        })?,
                        origin.clone(),
                    )?;
                    match opcode.as_str() {
                        "add" => Instruction::Add {
                            result,
                            lhs,
                            rhs,
                            origin,
                        },
                        "sub" => Instruction::Sub {
                            result,
                            lhs,
                            rhs,
                            origin,
                        },
                        "mul" => Instruction::Mul {
                            result,
                            lhs,
                            rhs,
                            origin,
                        },
                        "cmp.eq" => Instruction::CompareEq {
                            result,
                            lhs,
                            rhs,
                            origin,
                        },
                        _ => Instruction::CompareLt {
                            result,
                            lhs,
                            rhs,
                            origin,
                        },
                    }
                }
            }
            "cmp.ne" | "cmp.sle" | "cmp.sgt" | "cmp.sge" | "cmp.ult" | "cmp.ule"
            | "cmp.ugt" | "cmp.uge" => {
                self.require_c1(&opcode)?;
                let lhs = self.operand()?;
                self.punct(',')?;
                let rhs = self.operand()?;
                let annotation = if self.consume_punct(':') {
                    Some(self.type_id()?)
                } else {
                    None
                };
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                if let Some(annotation) = annotation {
                    self.require_type(annotation)?;
                }
                let bool_ty = self.scalar_type(Type::Bool)?;
                self.define_result(result, function_id, block_id, index, bool_ty, origin.clone())?;
                let op = match opcode.as_str() {
                    "cmp.ne" => IntCmpOp::Ne,
                    "cmp.sle" => IntCmpOp::Sle,
                    "cmp.sgt" => IntCmpOp::Sgt,
                    "cmp.sge" => IntCmpOp::Sge,
                    "cmp.ult" => IntCmpOp::Ult,
                    "cmp.ule" => IntCmpOp::Ule,
                    "cmp.ugt" => IntCmpOp::Ugt,
                    _ => IntCmpOp::Uge,
                };
                Instruction::IntCmp {
                    result,
                    op,
                    lhs,
                    rhs,
                    ty: annotation,
                    origin,
                }
            }
            "sdiv" | "udiv" | "srem" | "urem" | "shl" | "ashr" | "lshr" | "and" | "or"
            | "xor" => {
                self.require_c1(&opcode)?;
                let lhs = self.operand()?;
                self.punct(',')?;
                let rhs = self.operand()?;
                let annotation = if self.consume_punct(':') {
                    Some(self.type_id()?)
                } else {
                    None
                };
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                let ty = annotation
                    .or_else(|| self.operand_type_id(&lhs))
                    .or_else(|| self.operand_type_id(&rhs))
                    .ok_or_else(|| self.error(format!("{opcode} needs a type annotation")))?;
                self.require_type(ty)?;
                self.define_result(result, function_id, block_id, index, ty, origin.clone())?;
                let op = match opcode.as_str() {
                    "sdiv" => IntBinOp::Sdiv,
                    "udiv" => IntBinOp::Udiv,
                    "srem" => IntBinOp::Srem,
                    "urem" => IntBinOp::Urem,
                    "shl" => IntBinOp::Shl,
                    "ashr" => IntBinOp::Ashr,
                    "lshr" => IntBinOp::Lshr,
                    "and" => IntBinOp::And,
                    "or" => IntBinOp::Or,
                    _ => IntBinOp::Xor,
                };
                Instruction::IntBin {
                    result,
                    op,
                    lhs,
                    rhs,
                    ty: annotation,
                    origin,
                }
            }
            "not" | "ineg" => {
                self.require_c1(&opcode)?;
                let value = self.operand()?;
                let annotation = if self.consume_punct(':') {
                    Some(self.type_id()?)
                } else {
                    None
                };
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                let ty = annotation
                    .or_else(|| self.operand_type_id(&value))
                    .ok_or_else(|| self.error(format!("{opcode} needs a type annotation")))?;
                self.require_type(ty)?;
                self.define_result(result, function_id, block_id, index, ty, origin.clone())?;
                let op = if opcode == "not" {
                    IntUnOp::Not
                } else {
                    IntUnOp::Neg
                };
                Instruction::IntUn {
                    result,
                    op,
                    value,
                    ty: annotation,
                    origin,
                }
            }
            "fneg" => {
                self.require_c1(&opcode)?;
                let value = self.operand()?;
                let annotation = if self.consume_punct(':') {
                    Some(self.type_id()?)
                } else {
                    None
                };
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                let ty = annotation
                    .or_else(|| self.operand_type_id(&value))
                    .ok_or_else(|| self.error("fneg needs a type annotation"))?;
                self.require_type(ty)?;
                self.define_result(result, function_id, block_id, index, ty, origin.clone())?;
                Instruction::FloatNeg {
                    result,
                    value,
                    ty: annotation,
                    origin,
                }
            }
            "fadd" | "fsub" | "fmul" | "fdiv" => {
                self.require_c1(&opcode)?;
                let lhs = self.operand()?;
                self.punct(',')?;
                let rhs = self.operand()?;
                let annotation = if self.consume_punct(':') {
                    Some(self.type_id()?)
                } else {
                    None
                };
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                let ty = annotation
                    .or_else(|| self.operand_type_id(&lhs))
                    .or_else(|| self.operand_type_id(&rhs))
                    .ok_or_else(|| self.error(format!("{opcode} needs a type annotation")))?;
                self.require_type(ty)?;
                self.define_result(result, function_id, block_id, index, ty, origin.clone())?;
                let op = match opcode.as_str() {
                    "fadd" => FloatBinOp::Add,
                    "fsub" => FloatBinOp::Sub,
                    "fmul" => FloatBinOp::Mul,
                    _ => FloatBinOp::Div,
                };
                Instruction::FloatBin {
                    result,
                    op,
                    lhs,
                    rhs,
                    ty: annotation,
                    origin,
                }
            }
            "fcmp.eq" | "fcmp.ne" | "fcmp.lt" | "fcmp.le" | "fcmp.gt" | "fcmp.ge" => {
                self.require_c1(&opcode)?;
                let lhs = self.operand()?;
                self.punct(',')?;
                let rhs = self.operand()?;
                let annotation = if self.consume_punct(':') {
                    Some(self.type_id()?)
                } else {
                    None
                };
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                if let Some(annotation) = annotation {
                    self.require_type(annotation)?;
                }
                let bool_ty = self.scalar_type(Type::Bool)?;
                self.define_result(result, function_id, block_id, index, bool_ty, origin.clone())?;
                let op = match opcode.as_str() {
                    "fcmp.eq" => FloatCmpOp::Eq,
                    "fcmp.ne" => FloatCmpOp::Ne,
                    "fcmp.lt" => FloatCmpOp::Lt,
                    "fcmp.le" => FloatCmpOp::Le,
                    "fcmp.gt" => FloatCmpOp::Gt,
                    _ => FloatCmpOp::Ge,
                };
                Instruction::FloatCmp {
                    result,
                    op,
                    lhs,
                    rhs,
                    ty: annotation,
                    origin,
                }
            }
            "int.const" => {
                self.require_c1(&opcode)?;
                let ty = self.type_id()?;
                self.require_type(ty)?;
                self.punct(',')?;
                let value = self.take_word()?;
                if crate::parse_decimal_integer(&value).is_none() {
                    return self.fail_at_previous(format!(
                        "int.const value `{value}` is not a decimal integer"
                    ));
                }
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                self.define_result(result, function_id, block_id, index, ty, origin.clone())?;
                Instruction::IntConst {
                    result,
                    ty,
                    value,
                    origin,
                }
            }
            "float.const" => {
                self.require_c1(&opcode)?;
                let ty = self.type_id()?;
                self.require_type(ty)?;
                self.punct(',')?;
                let value = self.take_word()?;
                if !crate::is_finite_decimal_float(&value) {
                    return self.fail_at_previous(format!(
                        "float.const value `{value}` is not a finite decimal"
                    ));
                }
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                self.define_result(result, function_id, block_id, index, ty, origin.clone())?;
                Instruction::FloatConst {
                    result,
                    ty,
                    value,
                    origin,
                }
            }
            "fp.convert" | "int.to_fp" | "fp.to_int" => {
                self.require_c1(&opcode)?;
                let value = self.operand()?;
                self.word("to")?;
                let target = self.type_id()?;
                self.require_type(target)?;
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                self.define_result(result, function_id, block_id, index, target, origin.clone())?;
                match opcode.as_str() {
                    "fp.convert" => Instruction::FpConvert {
                        result,
                        value,
                        target,
                        origin,
                    },
                    "int.to_fp" => Instruction::IntToFloat {
                        result,
                        value,
                        target,
                        origin,
                    },
                    _ => Instruction::FloatToInt {
                        result,
                        value,
                        target,
                        origin,
                    },
                }
            }
            "fp.to_bool" => {
                self.require_c1(&opcode)?;
                let value = self.operand()?;
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                let bool_ty = self.scalar_type(Type::Bool)?;
                self.define_result(result, function_id, block_id, index, bool_ty, origin.clone())?;
                Instruction::FloatToBool {
                    result,
                    value,
                    origin,
                }
            }
            "size.of" | "align.of" => {
                self.require_c1(&opcode)?;
                let source = self.type_id()?;
                self.require_type(source)?;
                self.word("to")?;
                let target = self.type_id()?;
                self.require_type(target)?;
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                self.define_result(result, function_id, block_id, index, target, origin.clone())?;
                if opcode == "size.of" {
                    Instruction::SizeOf {
                        result,
                        source,
                        target,
                        origin,
                    }
                } else {
                    Instruction::AlignOf {
                        result,
                        source,
                        target,
                        origin,
                    }
                }
            }
            "alloca" => {
                let element = self.type_id()?;
                self.require_type(element)?;
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                let pointer_ty = Type::Pointer(element);
                let pointer = self
                    .module()
                    .types
                    .iter()
                    .position(|ty| *ty == pointer_ty)
                    .ok_or_else(|| self.error("alloca pointer type is not declared"))?;
                self.define_result(
                    result,
                    function_id,
                    block_id,
                    index,
                    pointer,
                    origin.clone(),
                )?;
                Instruction::Alloca {
                    result,
                    element,
                    origin,
                }
            }
            "global.address" => {
                let global = self.id("@g", "global")?;
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                let pointer = self
                    .module()
                    .globals
                    .get(global)
                    .and_then(|entry| match &entry.data {
                        GlobalData::Bytes(_) => {
                            let types = &self.module().types;
                            let bytes = types.iter().position(|ty| *ty == Type::I8);
                            let c_char = types.iter().position(|ty| *ty == Type::CChar);
                            c_char.into_iter().chain(bytes).find_map(|element| {
                                types.iter().position(|ty| *ty == Type::Pointer(element))
                            })
                        }
                        GlobalData::Symbol(symbol) => self
                            .module()
                            .types
                            .iter()
                            .position(|ty| *ty == Type::Pointer(symbol.ty)),
                        GlobalData::Extern(symbol) => self
                            .module()
                            .types
                            .iter()
                            .position(|ty| *ty == Type::Pointer(symbol.ty)),
                    });
                let Some(pointer) = pointer else {
                    return self.fail("global address requires an interned pointer type of the global");
                };
                self.define_result(
                    result,
                    function_id,
                    block_id,
                    index,
                    pointer,
                    origin.clone(),
                )?;
                Instruction::GlobalAddress {
                    result,
                    global,
                    origin,
                }
            }
            "field.address" => {
                let base = self.operand()?;
                self.punct(',')?;
                let field = self.number_u32()? as usize;
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                let field_ty = self
                    .module()
                    .operand_type(&base)
                    .and_then(|id| self.module().types.get(id))
                    .and_then(|ty| match ty {
                        Type::Pointer(element) => self.module().types.get(*element),
                        _ => None,
                    })
                    .and_then(|ty| match ty {
                        Type::Struct { fields, .. } => fields.get(field).map(|field| field.ty),
                        _ => None,
                    });
                let Some(field_ty) = field_ty else {
                    return self.fail(
                        "field.address requires a pointer to a struct with an in-range field",
                    );
                };
                let pointer = self
                    .module()
                    .types
                    .iter()
                    .position(|ty| *ty == Type::Pointer(field_ty));
                let Some(pointer) = pointer else {
                    return self.fail("field.address requires an interned pointer type");
                };
                self.define_result(
                    result,
                    function_id,
                    block_id,
                    index,
                    pointer,
                    origin.clone(),
                )?;
                Instruction::FieldAddress {
                    result,
                    base,
                    field,
                    origin,
                }
            }
            "va.start" => {
                if result_id.is_some() {
                    return self.fail("va.start cannot define a result");
                }
                if self.version < 9 {
                    return self.fail_at_previous("va_list instructions require tuir 0.9");
                }
                let list = self.defined_value()?;
                let origin = self.origin()?;
                Instruction::VaStart { list, origin }
            }
            "va.arg" => {
                if self.version < 9 {
                    return self.fail_at_previous("va_list instructions require tuir 0.9");
                }
                let list = self.defined_value()?;
                self.punct(',')?;
                let ty = self.type_id()?;
                self.require_type(ty)?;
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                self.define_result(result, function_id, block_id, index, ty, origin.clone())?;
                Instruction::VaArg { result, list, origin }
            }
            "va.copy" => {
                if result_id.is_some() {
                    return self.fail("va.copy cannot define a result");
                }
                if self.version < 9 {
                    return self.fail_at_previous("va_list instructions require tuir 0.9");
                }
                let dst = self.defined_value()?;
                self.punct(',')?;
                let src = self.defined_value()?;
                let origin = self.origin()?;
                Instruction::VaCopy { dst, src, origin }
            }
            "va.end" => {
                if result_id.is_some() {
                    return self.fail("va.end cannot define a result");
                }
                if self.version < 9 {
                    return self.fail_at_previous("va_list instructions require tuir 0.9");
                }
                let list = self.defined_value()?;
                let origin = self.origin()?;
                Instruction::VaEnd { list, origin }
            }
            "array.decay" => {
                if self.version < 6 {
                    return self.fail_at_previous("array.decay requires tuir 0.6".to_string());
                }
                let address = self.operand()?;
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                let element = self
                    .module()
                    .operand_type(&address)
                    .and_then(|id| self.module().types.get(id))
                    .and_then(|ty| match ty {
                        Type::Pointer(inner) => self.module().types.get(*inner),
                        _ => None,
                    })
                    .and_then(|ty| match ty {
                        Type::Array { element, .. } => Some(*element),
                        _ => None,
                    });
                let Some(element) = element else {
                    return self.fail("array.decay requires a pointer to an array");
                };
                let pointer = self
                    .module()
                    .types
                    .iter()
                    .position(|ty| *ty == Type::Pointer(element));
                let Some(pointer) = pointer else {
                    return self.fail("array.decay requires an interned element pointer type");
                };
                self.define_result(
                    result,
                    function_id,
                    block_id,
                    index,
                    pointer,
                    origin.clone(),
                )?;
                Instruction::ArrayDecay {
                    result,
                    address,
                    origin,
                }
            }
            "int.convert" => {
                let value = self.operand()?;
                self.word("to")?;
                let target = self.type_id()?;
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                self.define_result(result, function_id, block_id, index, target, origin.clone())?;
                Instruction::IntConvert {
                    result,
                    value,
                    target,
                    origin,
                }
            }
            "null.ptr" => {
                let pointer = self.type_id()?;
                self.require_type(pointer)?;
                if !matches!(
                    self.module().types.get(pointer),
                    Some(Type::Pointer(_) | Type::Function(_) | Type::Block(_))
                ) {
                    return self.fail("null.ptr requires a pointer, function or block type");
                }
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                self.define_result(result, function_id, block_id, index, pointer, origin.clone())?;
                Instruction::NullPointer {
                    result,
                    pointer,
                    origin,
                }
            }
            "ptr.cast" => {
                let value = self.operand()?;
                self.word("to")?;
                let target = self.type_id()?;
                self.require_type(target)?;
                if !matches!(
                    self.module().types.get(target),
                    Some(Type::Pointer(_) | Type::Function(_) | Type::Block(_))
                ) {
                    return self.fail("ptr.cast requires a pointer, function or block target type");
                }
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                self.define_result(result, function_id, block_id, index, target, origin.clone())?;
                Instruction::PtrCast {
                    result,
                    value,
                    target,
                    origin,
                }
            }
            "ptr.offset" => {
                let base = self.operand()?;
                self.punct(',')?;
                let offset = self.operand()?;
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                let base_ty = self.module().operand_type(&base);
                if !matches!(
                    base_ty.and_then(|id| self.module().types.get(id)),
                    Some(Type::Pointer(_))
                ) {
                    return self.fail("ptr.offset base must be a pointer");
                }
                self.define_result(
                    result,
                    function_id,
                    block_id,
                    index,
                    base_ty.unwrap(),
                    origin.clone(),
                )?;
                Instruction::PtrOffset {
                    result,
                    base,
                    index: offset,
                    origin,
                }
            }
            "load" => {
                let address = self.operand()?;
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                let address_type = self.module().operand_type(&address);
                let Some(Type::Pointer(element)) =
                    address_type.and_then(|id| self.module().types.get(id))
                else {
                    return self.fail("load address must be a pointer");
                };
                self.define_result(
                    result,
                    function_id,
                    block_id,
                    index,
                    *element,
                    origin.clone(),
                )?;
                Instruction::Load {
                    result,
                    address,
                    origin,
                }
            }
            "store" => {
                if result_id.is_some() {
                    return self.fail("store cannot define a result");
                }
                let address = self.operand()?;
                self.punct(',')?;
                let value = self.operand()?;
                let origin = self.origin()?;
                Instruction::Store {
                    address,
                    value,
                    origin,
                }
            }
            "bitfield.load" => {
                if self.version < 8 {
                    return self.fail_at_previous("bitfield.load requires tuir 0.8".to_string());
                }
                let address = self.operand()?;
                self.punct(',')?;
                let ty = self.type_id()?;
                self.require_type(ty)?;
                self.punct(',')?;
                let bit_offset = self.number_u32()?;
                self.punct(',')?;
                let bit_width = self.number_u32()?;
                let signed = if self.peek_word("signed") {
                    self.word("signed")?;
                    true
                } else {
                    false
                };
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                self.define_result(result, function_id, block_id, index, ty, origin.clone())?;
                Instruction::BitfieldLoad {
                    result,
                    address,
                    ty,
                    bit_offset,
                    bit_width,
                    signed,
                    origin,
                }
            }
            "bitfield.store" => {
                if self.version < 8 {
                    return self.fail_at_previous("bitfield.store requires tuir 0.8".to_string());
                }
                if result_id.is_some() {
                    return self.fail("bitfield.store cannot define a result");
                }
                let address = self.operand()?;
                self.punct(',')?;
                let value = self.operand()?;
                self.punct(',')?;
                let ty = self.type_id()?;
                self.require_type(ty)?;
                self.punct(',')?;
                let bit_offset = self.number_u32()?;
                self.punct(',')?;
                let bit_width = self.number_u32()?;
                let origin = self.origin()?;
                Instruction::BitfieldStore {
                    address,
                    value,
                    ty,
                    bit_offset,
                    bit_width,
                    origin,
                }
            }
            "fn.address" => {
                let function = self.func_id()?;
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                let Some(target) = self.module().functions.get(function) else {
                    return self.fail("fn.address references a missing function");
                };
                let function_type = Type::Function(target.signature.clone());
                let Some(ty) = self
                    .module()
                    .types
                    .iter()
                    .position(|candidate| *candidate == function_type)
                else {
                    return self.fail("fn.address requires the callee signature type");
                };
                self.define_result(
                    result,
                    function_id,
                    block_id,
                    index,
                    ty,
                    origin.clone(),
                )?;
                Instruction::FnAddress {
                    result,
                    function,
                    origin,
                }
            }
            "call.indirect" => {
                let callee = self.operand()?;
                self.punct('(')?;
                let mut args = Vec::new();
                if !self.peek_punct(')') {
                    loop {
                        args.push(self.operand()?);
                        if !self.consume_punct(',') {
                            break;
                        }
                    }
                }
                self.punct(')')?;
                let origin = self.origin()?;
                let callee_ty = self
                    .module()
                    .operand_type(&callee)
                    .and_then(|id| self.module().types.get(id));
                let Some(Type::Function(signature)) = callee_ty else {
                    return self.fail("call.indirect callee must have Function type");
                };
                let signature = signature.clone();
                let result = result_id;
                match (signature.result == self.module().void_type(), result) {
                    (true, None) => {}
                    (false, Some(result)) => self.define_result(
                        result,
                        function_id,
                        block_id,
                        index,
                        signature.result,
                        origin.clone(),
                    )?,
                    (true, Some(_)) => {
                        return self.fail("void indirect call must not have a result")
                    }
                    (false, None) => {
                        return self.fail("non-void indirect call must have a result")
                    }
                }
                Instruction::CallIndirect {
                    result,
                    callee,
                    args,
                    origin,
                }
            }
            "call" => {
                let function = self.func_id()?;
                self.punct('(')?;
                let mut args = Vec::new();
                if !self.peek_punct(')') {
                    loop {
                        args.push(self.operand()?);
                        if !self.consume_punct(',') {
                            break;
                        }
                    }
                }
                self.punct(')')?;
                let origin = self.origin()?;
                let result = result_id;
                if let Some(result) = result {
                    let result_ty = self.function_result_type(function)?;
                    self.define_result(
                        result,
                        function_id,
                        block_id,
                        index,
                        result_ty,
                        origin.clone(),
                    )?;
                }
                Instruction::Call {
                    result,
                    function,
                    args,
                    origin,
                }
            }
            "call.block" => {
                let callee = self.operand()?;
                self.punct('(')?;
                let mut args = Vec::new();
                if !self.peek_punct(')') {
                    loop {
                        args.push(self.operand()?);
                        if !self.consume_punct(',') {
                            break;
                        }
                    }
                }
                self.punct(')')?;
                let origin = self.origin()?;
                let callee_ty = self
                    .module()
                    .operand_type(&callee)
                    .and_then(|id| self.module().types.get(id));
                let Some(Type::Block(signature)) = callee_ty else {
                    return self.fail("call.block callee must have Block type");
                };
                let result = result_id;
                match (signature.result == self.module().void_type(), result) {
                    (true, None) => {}
                    (false, Some(result)) => self.define_result(
                        result,
                        function_id,
                        block_id,
                        index,
                        signature.result,
                        origin.clone(),
                    )?,
                    (true, Some(_)) => return self.fail("void block call must not have a result"),
                    (false, None) => return self.fail("non-void block call must have a result"),
                }
                Instruction::CallBlock {
                    result,
                    callee,
                    args,
                    origin,
                }
            }
            _ => return self.fail_at_previous(format!("unknown opcode `{opcode}`")),
        };
        Ok(instruction)
    }

    fn terminator(&mut self) -> Result<(Terminator, Option<SourceOrigin>), TextError> {
        let opcode = self.take_word()?;
        match opcode.as_str() {
            "return" => {
                let value = if self.at_origin_or_block_end() {
                    None
                } else {
                    Some(self.operand()?)
                };
                let origin = self.origin()?;
                Ok((Terminator::Return(value), origin))
            }
            "jump" => {
                let target = self.block_id()?;
                let args = self.edge_args()?;
                let origin = self.origin()?;
                Ok((Terminator::Jump { target, args }, origin))
            }
            "unreachable" => {
                let origin = self.origin()?;
                Ok((Terminator::Unreachable, origin))
            }
            "branch" => {
                let condition = self.operand()?;
                self.punct(',')?;
                let then_block = self.block_id()?;
                let then_args = self.edge_args()?;
                self.punct(',')?;
                let else_block = self.block_id()?;
                let else_args = self.edge_args()?;
                let origin = self.origin()?;
                Ok((
                    Terminator::Branch {
                        condition,
                        then_block,
                        then_args,
                        else_block,
                        else_args,
                    },
                    origin,
                ))
            }
            _ => self.fail_at_previous(format!("unknown terminator `{opcode}`")),
        }
    }

    fn edge_args(&mut self) -> Result<Vec<Operand>, TextError> {
        let mut args = Vec::new();
        if self.consume_punct('(') {
            if !self.peek_punct(')') {
                loop {
                    args.push(self.operand()?);
                    if !self.consume_punct(',') {
                        break;
                    }
                }
            }
            self.punct(')')?;
        }
        Ok(args)
    }

    fn require_c1(&self, what: &str) -> Result<(), TextError> {
        if self.version < 2 {
            return Err(self.error(format!("`{what}` requires tuir 0.2")));
        }
        Ok(())
    }

    fn c1_operand(&self, operand: &Operand) -> bool {
        self.operand_value_type(operand).is_some_and(|ty| {
            ty.is_c_integer() || ty.is_float() || matches!(ty, Type::I8 | Type::I64)
        })
    }

    fn operand_value_type(&self, operand: &Operand) -> Option<&Type> {
        match operand {
            Operand::Value(id) => self
                .module()
                .values
                .get(*id)
                .and_then(|value| self.module().types.get(value.ty)),
            Operand::I32(_) => Some(&Type::I32),
            Operand::Bool(_) => Some(&Type::Bool),
        }
    }

    fn operand_type_id(&self, operand: &Operand) -> Option<usize> {
        match operand {
            Operand::Value(id) => self.module().values.get(*id).map(|value| value.ty),
            Operand::I32(_) => self.module().types.iter().position(|ty| *ty == Type::I32),
            Operand::Bool(_) => self
                .module()
                .types
                .iter()
                .position(|ty| *ty == Type::Bool),
        }
    }

    fn defined_value(&mut self) -> Result<ValueId, TextError> {
        let id = self.value_id()?;
        self.value_ids
            .get(id)
            .copied()
            .ok_or_else(|| self.error("value must be defined before use"))
    }

    fn operand(&mut self) -> Result<Operand, TextError> {
        if self.peek_word_prefix("%v") {
            return self.defined_value().map(Operand::Value);
        }
        if self.peek_word("true") {
            self.word("true")?;
            return Ok(Operand::Bool(true));
        }
        if self.peek_word("false") {
            self.word("false")?;
            return Ok(Operand::Bool(false));
        }
        let word = self.take_word()?;
        let digits = word.strip_prefix('-').unwrap_or(&word);
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return self.fail_at_previous(
                "integer operands require decimal digits and an optional minus sign",
            );
        }
        let value = word.parse::<i32>().map_err(|_| TextError {
            offset: self.previous_offset(),
            message: format!("invalid operand `{word}`"),
        })?;
        Ok(Operand::I32(value))
    }

    fn define_result(
        &mut self,
        id: usize,
        function: usize,
        block: usize,
        index: usize,
        ty: usize,
        origin: Option<SourceOrigin>,
    ) -> Result<(), TextError> {
        if id != self.value_ids.len() {
            return self.fail("value IDs must be defined in order");
        }
        let value = self.module_mut().add_value(Value {
            ty,
            kind: ValueKind::Instruction {
                function,
                block,
                index,
            },
            origin,
        });
        self.value_ids.push(value);
        Ok(())
    }

    fn param(&mut self) -> Result<(usize, usize), TextError> {
        let value = self.value_id()?;
        self.punct(':')?;
        let ty = self.type_id()?;
        self.require_type(ty)?;
        Ok((value, ty))
    }

    fn type_expr(&mut self) -> Result<Type, TextError> {
        let mut name = self.take_word()?;
        let mut packed = false;
        if name == "packed" {
            if self.version < 8 {
                return self.fail_at_previous("type `packed` requires tuir 0.8".to_string());
            }
            packed = true;
            name = self.take_word()?;
            if name != "struct" && name != "union" {
                return self.fail_at_previous("`packed` must precede a struct or union".to_string());
            }
        }
        let c_scalar = match name.as_str() {
            "c_char" => Some(Type::CChar),
            "c_schar" => Some(Type::CSChar),
            "c_uchar" => Some(Type::CUChar),
            "c_short" => Some(Type::CShort),
            "c_ushort" => Some(Type::CUShort),
            "c_int" => Some(Type::CInt),
            "c_uint" => Some(Type::CUInt),
            "c_long" => Some(Type::CLong),
            "c_ulong" => Some(Type::CULong),
            "c_longlong" => Some(Type::CLongLong),
            "c_ulonglong" => Some(Type::CULongLong),
            "c_float" => Some(Type::CFloat),
            "c_double" => Some(Type::CDouble),
            "c_longdouble" => Some(Type::CLongDouble),
            _ => None,
        };
        if let Some(ty) = c_scalar {
            if self.version < 2 {
                return self.fail_at_previous(format!(
                    "type `{name}` requires tuir 0.2"
                ));
            }
            return Ok(ty);
        }
        match name.as_str() {
            "void" => Ok(Type::Void),
            "i32" => Ok(Type::I32),
            "i64" => Ok(Type::I64),
            "i8" => Ok(Type::I8),
            "bool" => Ok(Type::Bool),
            "ptr" => {
                self.punct('<')?;
                let inner = self.type_id()?;
                self.require_type(inner)?;
                self.punct('>')?;
                Ok(Type::Pointer(inner))
            }
            "block" => {
                let (params, variadic) = self.type_list()?;
                self.arrow()?;
                let result = self.type_id()?;
                self.require_type(result)?;
                Ok(Type::Block(FunctionType {
                    params,
                    result,
                    variadic,
                }))
            }
            "func" => {
                let (params, variadic) = self.type_list()?;
                self.arrow()?;
                let result = self.type_id()?;
                self.require_type(result)?;
                Ok(Type::Function(FunctionType {
                    params,
                    result,
                    variadic,
                }))
            }
            "va_list" => {
                if self.version < 9 {
                    return self.fail_at_previous("type `va_list` requires tuir 0.9");
                }
                Ok(Type::VaList)
            }
            "opaque" => {
                if self.version < 4 {
                    return self
                        .fail_at_previous("type `opaque` requires tuir 0.4".to_string());
                }
                let name = self.string()?;
                Ok(Type::Opaque(name))
            }
            "array" => {
                if self.version < 5 {
                    return self
                        .fail_at_previous("type `array` requires tuir 0.5".to_string());
                }
                self.punct('<')?;
                let length = self.take_word()?.parse::<u64>().map_err(|_| TextError {
                    offset: self.previous_offset(),
                    message: "array length must be a positive integer".into(),
                })?;
                if length == 0 && self.version < 8 {
                    return self.fail_at_previous("array length must be positive".to_string());
                }
                self.punct(',')?;
                let element = self.type_id()?;
                self.require_type(element)?;
                self.punct('>')?;
                Ok(Type::Array { element, length })
            }
            "struct" | "union" => {
                let is_union = name == "union";
                if (is_union || packed) && self.version < 8 {
                    return self.fail_at_previous(format!(
                        "type `{name}` requires tuir 0.8"
                    ));
                }
                let name = self.string()?;
                let align = if self.peek_word("align") {
                    if self.version < 8 {
                        return self.fail_at_previous("type `align` requires tuir 0.8".to_string());
                    }
                    self.word("align")?;
                    Some(self.take_word()?.parse::<u64>().map_err(|_| TextError {
                        offset: self.previous_offset(),
                        message: "alignment must be a power of two".into(),
                    })?)
                } else {
                    None
                };
                self.punct('{')?;
                let mut fields = Vec::new();
                if !self.peek_punct('}') {
                    loop {
                        let field = self.string()?;
                        self.punct(':')?;
                        let ty = self.type_id()?;
                        self.require_type(ty)?;
                        let bit_width = if self.peek_word("bits") {
                            if self.version < 8 {
                                return self
                                    .fail_at_previous("bit-field requires tuir 0.8".to_string());
                            }
                            self.word("bits")?;
                            Some(self.take_word()?.parse::<u64>().map_err(|_| TextError {
                                offset: self.previous_offset(),
                                message: "bit-field width must be an integer".into(),
                            })?)
                        } else {
                            None
                        };
                        let align = if self.peek_word("align") {
                            if self.version < 8 {
                                return self.fail_at_previous(
                                    "field `align` requires tuir 0.8".to_string(),
                                );
                            }
                            self.word("align")?;
                            Some(self.take_word()?.parse::<u64>().map_err(|_| TextError {
                                offset: self.previous_offset(),
                                message: "alignment must be a power of two".into(),
                            })?)
                        } else {
                            None
                        };
                        fields.push(StructField {
                            name: field,
                            ty,
                            bit_width,
                            align,
                        });
                        if !self.consume_punct(',') {
                            break;
                        }
                    }
                }
                self.punct('}')?;
                Ok(Type::Struct {
                    name,
                    is_union,
                    packed,
                    align,
                    fields,
                })
            }
            _ => self.fail_at_previous(format!("unknown type `{name}`")),
        }
    }

    fn origin(&mut self) -> Result<Option<SourceOrigin>, TextError> {
        if !self.peek_word("origin") {
            return Ok(None);
        }
        self.word("origin")?;
        let file = self.string()?;
        self.punct(':')?;
        let line = self.number_u32()?;
        self.punct(':')?;
        let column = self.number_u32()?;
        if file.is_empty() || line == 0 || column == 0 {
            return self.fail("origin requires a file and 1-based line and byte column");
        }
        let synthetic = if self.peek_word("synthetic") {
            self.word("synthetic")?;
            true
        } else {
            false
        };
        Ok(Some(if synthetic {
            SourceOrigin::synthetic(file, line, column)
        } else {
            SourceOrigin::new(file, line, column)
        }))
    }

    fn require_type(&self, id: usize) -> Result<(), TextError> {
        if self.module().types.get(id).is_none() {
            return self.fail("type must be defined before use");
        }
        Ok(())
    }

    fn scalar_type(&self, ty: Type) -> Result<usize, TextError> {
        self.module()
            .types
            .iter()
            .position(|candidate| *candidate == ty)
            .ok_or_else(|| self.error("required scalar type is missing from the type table"))
    }

    fn function_result_type(&self, id: usize) -> Result<usize, TextError> {
        self.declarations
            .get(id)
            .map(|(_, signature, _)| signature.result)
            .or_else(|| self.module().functions.get(id).map(|f| f.signature.result))
            .ok_or_else(|| self.error("call target must be declared before use"))
    }

    fn expect_result(&self, result: Option<usize>) -> Result<usize, TextError> {
        result.ok_or_else(|| self.error("instruction requires a result ID"))
    }

    fn type_id(&mut self) -> Result<usize, TextError> {
        let word = self.take_word()?;
        word.strip_prefix("%t")
            .and_then(|id| id.parse().ok())
            .ok_or_else(|| TextError {
                offset: self.previous_offset(),
                message: format!("expected type ID, got `{word}`"),
            })
    }

    fn value_id(&mut self) -> Result<usize, TextError> {
        self.id("%v", "value")
    }
    fn block_id(&mut self) -> Result<usize, TextError> {
        self.id("^b", "block")
    }
    fn func_id(&mut self) -> Result<usize, TextError> {
        self.id("@f", "function")
    }

    fn id(&mut self, prefix: &str, kind: &str) -> Result<usize, TextError> {
        let word = self.take_word()?;
        word.strip_prefix(prefix)
            .and_then(|id| id.parse().ok())
            .ok_or_else(|| TextError {
                offset: self.previous_offset(),
                message: format!("expected {kind} ID, got `{word}`"),
            })
    }

    fn number_u32(&mut self) -> Result<u32, TextError> {
        let word = self.take_word()?;
        word.parse().map_err(|_| TextError {
            offset: self.previous_offset(),
            message: format!("invalid unsigned integer `{word}`"),
        })
    }

    fn arrow(&mut self) -> Result<(), TextError> {
        match self.next_kind() {
            Some(TokenKind::Arrow) => Ok(()),
            _ => self.fail("expected `->`"),
        }
    }

    fn string(&mut self) -> Result<String, TextError> {
        match self.next_kind() {
            Some(TokenKind::String(value)) => Ok(value),
            _ => self.fail("expected quoted string"),
        }
    }

    fn word(&mut self, expected: &str) -> Result<(), TextError> {
        let actual = self.take_word()?;
        if actual == expected {
            Ok(())
        } else {
            self.fail_at_previous(format!("expected `{expected}`, got `{actual}`"))
        }
    }

    fn take_word(&mut self) -> Result<String, TextError> {
        match self.next_kind() {
            Some(TokenKind::Word(word)) => Ok(word),
            _ => self.fail("expected identifier or integer"),
        }
    }

    fn thread_local_keyword(&mut self) -> Result<bool, TextError> {
        if !self.peek_word("thread_local") {
            return Ok(false);
        }
        if self.version < 7 {
            return self.fail("`thread_local` requires tuir 0.7");
        }
        self.word("thread_local")?;
        Ok(true)
    }

    fn global_item(&mut self) -> Result<GlobalItem, TextError> {
        if self.peek_punct('{') {
            if self.version < 7 {
                return self.fail("aggregate initializers require tuir 0.7");
            }
            self.punct('{')?;
            let mut items = Vec::new();
            if !self.peek_punct('}') {
                loop {
                    items.push(self.global_item()?);
                    if !self.consume_punct(',') {
                        break;
                    }
                }
            }
            self.punct('}')?;
            return Ok(GlobalItem::Aggregate(items));
        }
        let word = self.take_word()?;
        Ok(match word.as_str() {
            "i32" => {
                let value = self.take_word()?;
                GlobalItem::I32(value.parse().map_err(|_| TextError {
                    offset: self.previous_offset(),
                    message: format!("invalid i32 initializer `{value}`"),
                })?)
            }
            "i64" => {
                let value = self.take_word()?;
                GlobalItem::I64(value.parse().map_err(|_| TextError {
                    offset: self.previous_offset(),
                    message: format!("invalid i64 initializer `{value}`"),
                })?)
            }
            "f32" => {
                if self.version < 7 {
                    return self.fail("`f32` initializers require tuir 0.7");
                }
                let value = self.take_word()?;
                let parsed = value.parse::<f32>().map_err(|_| TextError {
                    offset: self.previous_offset(),
                    message: format!("invalid f32 initializer `{value}`"),
                })?;
                if !parsed.is_finite() {
                    return self.fail("f32 initializers must be finite");
                }
                GlobalItem::F32(parsed.to_bits())
            }
            "f64" => {
                if self.version < 7 {
                    return self.fail("`f64` initializers require tuir 0.7");
                }
                let value = self.take_word()?;
                let parsed = value.parse::<f64>().map_err(|_| TextError {
                    offset: self.previous_offset(),
                    message: format!("invalid f64 initializer `{value}`"),
                })?;
                if !parsed.is_finite() {
                    return self.fail("f64 initializers must be finite");
                }
                GlobalItem::F64(parsed.to_bits())
            }
            "zero" => GlobalItem::Zero,
            "address" => {
                let target = self.take_word()?;
                if let Some(function) = target.strip_prefix("@f") {
                    GlobalItem::Address(GlobalRef::Function(
                        function.parse().map_err(|_| TextError {
                            offset: self.previous_offset(),
                            message: format!("invalid function address `{target}`"),
                        })?,
                    ))
                } else if let Some(global) = target.strip_prefix("@g") {
                    GlobalItem::Address(GlobalRef::Global(
                        global.parse().map_err(|_| TextError {
                            offset: self.previous_offset(),
                            message: format!("invalid global address `{target}`"),
                        })?,
                    ))
                } else {
                    return self.fail("expected a function or global address");
                }
            }
            _ => {
                return self.fail("unknown global initializer");
            }
        })
    }

    fn punct(&mut self, expected: char) -> Result<(), TextError> {
        match self.next_kind() {
            Some(TokenKind::Punct(actual)) if actual == expected => Ok(()),
            _ => self.fail(&format!("expected `{expected}`")),
        }
    }

    fn consume_punct(&mut self, expected: char) -> bool {
        if self.peek_punct(expected) {
            self.cursor += 1;
            true
        } else {
            false
        }
    }

    fn peek_punct(&self, expected: char) -> bool {
        matches!(self.tokens.get(self.cursor).map(|t| &t.kind), Some(TokenKind::Punct(actual)) if *actual == expected)
    }

    fn peek_word(&self, expected: &str) -> bool {
        matches!(self.tokens.get(self.cursor).map(|t| &t.kind), Some(TokenKind::Word(word)) if word == expected)
    }

    fn peek_word_prefix(&self, prefix: &str) -> bool {
        matches!(self.tokens.get(self.cursor).map(|t| &t.kind), Some(TokenKind::Word(word)) if word.starts_with(prefix))
    }

    fn at_origin_or_block_end(&self) -> bool {
        self.peek_word("origin") || self.peek_punct('}')
    }
    fn is_eof(&self) -> bool {
        self.cursor == self.tokens.len()
    }
    fn next_kind(&mut self) -> Option<TokenKind> {
        let token = self.tokens.get(self.cursor)?.kind.clone();
        self.cursor += 1;
        Some(token)
    }
    fn current_offset(&self) -> usize {
        self.tokens.get(self.cursor).map_or(0, |token| token.offset)
    }
    fn previous_offset(&self) -> usize {
        self.tokens
            .get(self.cursor.saturating_sub(1))
            .map_or(0, |token| token.offset)
    }
    fn error(&self, message: impl Into<String>) -> TextError {
        TextError {
            offset: self.current_offset(),
            message: message.into(),
        }
    }
    fn fail<T>(&self, message: impl Into<String>) -> Result<T, TextError> {
        Err(self.error(message))
    }
    fn fail_at_previous<T>(&self, message: impl Into<String>) -> Result<T, TextError> {
        Err(TextError {
            offset: self.previous_offset(),
            message: message.into(),
        })
    }
    fn module(&self) -> &Module {
        self.module.as_ref().unwrap()
    }
    fn module_mut(&mut self) -> &mut Module {
        self.module.as_mut().unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADD: &str = r#"tuir 0.1
module "add"
target "aarch64-apple-darwin"

types {
  type %t0 = i32
}

function @f0 "add" (%v0: %t0, %v1: %t0) -> %t0 origin "add.tuzo":1:1 {
  block ^b0 () origin "add.tuzo":1:1 {
    %v2 = add %v0, %v1 origin "add.tuzo":1:10
    return %v2 origin "add.tuzo":1:10
  }
}
"#;

    #[test]
    fn parses_minimal_sample_and_prints_stably() {
        let parsed = parse_text(ADD).unwrap();
        assert_eq!(parsed.target.as_deref(), Some("aarch64-apple-darwin"));
        assert_eq!(parsed.module.functions[0].name, "add");
        assert_eq!(parsed.module.values.len(), 3);
        let printed = print_text(&parsed.module, parsed.target.as_deref()).unwrap();
        assert_eq!(parse_text(&printed).unwrap().module, parsed.module);
        assert!(printed.starts_with("tuir 0.1\nmodule "));
    }

    #[test]
    fn rejects_inconsistent_function_declarations() {
        let declared = print_text(&parse_text(ADD).unwrap().module, None).unwrap();
        for text in [
            declared.replace(
                "declare @f0 \"add\" (%t0, %t0)",
                "declare @f0 \"other\" (%t0, %t0)",
            ),
            declared.replace(
                "declare @f0 \"add\" (%t0, %t0)",
                "declare @f0 \"add\" (%t0)",
            ),
            declared.replace(
                "\nfunction @f0",
                "\ndeclare @f1 \"missing\" () -> %t0\n\nfunction @f0",
            ),
            declared.replace(
                "\nfunction @f0",
                "\ndeclare @f1 \"add\" () -> %t0\n\nfunction @f0",
            ),
        ] {
            assert!(parse_text(&text).is_err(), "{text}");
        }
    }

    #[test]
    fn round_trips_function_addresses_and_indirect_calls() {
        let text = r#"tuir 0.1
module "fnptr"

types {
  type %t0 = i32
  type %t1 = func(%t0) -> %t0
  type %t2 = ptr<%t1>
  type %t3 = bool
}

declare @f0 "add" (%t0) -> %t0
declare @f1 "pick" (%t1) -> %t0
declare @f2 "main" () -> %t0

function @f0 "add" (%v0: %t0) -> %t0 {
  block ^b0 {
    %v1 = add %v0, 1
    return %v1
  }
}

function @f1 "pick" (%v2: %t1) -> %t0 {
  block ^b0 {
    %v3 = alloca %t1
    %v4 = fn.address @f0
    store %v3, %v4
    %v5 = load %v3
    %v6 = null.ptr %t1
    %v7 = cmp.eq %v5, %v6
    branch %v7, ^b1, ^b2
  }
  block ^b1 {
    %v8 = call.indirect %v2(4)
    return %v8
  }
  block ^b2 {
    %v9 = call.indirect %v5(4)
    return %v9
  }
}

function @f2 "main" () -> %t0 {
  block ^b0 {
    %v10 = fn.address @f0
    %v11 = call @f1(%v10)
    return %v11
  }
}
"#;
        let module = round_trip(text);
        assert!(module.verify().is_ok());
        assert!(matches!(module.types[1], Type::Function(_)));

        for invalid in [
            // call.indirect needs a Function-typed callee (not its address).
            text.replace("call.indirect %v2(4)", "call.indirect %v3(4)"),
            // fn.address must name a declared function.
            text.replace("fn.address @f0\n    store", "fn.address @f9\n    store"),
            // null.ptr needs a pointer or function type.
            text.replace("%v6 = null.ptr %t1", "%v6 = null.ptr %t0"),
        ] {
            let result = parse_text(&invalid);
            let rejected = match result {
                Ok(parsed) => parsed.module.verify().is_err(),
                Err(_) => true,
            };
            assert!(rejected, "accepted: {invalid}");
        }
    }

    #[test]
    fn round_trips_variadic_declarations_and_promoted_extras() {
        let text = r#"tuir 0.3
module "variadic"
types {
  type %t0 = c_int
  type %t1 = c_char
  type %t2 = ptr<%t1>
  type %t3 = c_double
  type %t4 = func(%t2, ...) -> %t0
}
declare @f0 "main" () -> %t0
declare @f1 "printf" (%t2, ...) -> %t0 external "c" "printf" "c"
function @f0 "main" () -> %t0 {
  block ^b0 {
    %v0 = null.ptr %t2
    %v1 = int.const %t0, 42
    %v2 = float.const %t3, 1.5
    %v3 = call @f1(%v0, %v1, %v2)
    return %v1
  }
}
"#;
        let module = round_trip(text);
        let printed = print_text(&module, None).unwrap();
        assert!(printed.starts_with("tuir 0.3\n"));
        assert!(printed.contains("type %t4 = func(%t2, ...) -> %t0"));
        assert!(printed.contains("\"printf\" (%t2, ...) -> %t0 external"));
        assert!(module.functions[1].signature.variadic);

        let unpromoted = text.replace(
            "%v3 = call @f1(%v0, %v1, %v2)",
            "%v3 = int.convert %v1 to %t1\n    %v4 = call @f1(%v0, %v3)",
        );
        let error = parse_text(&unpromoted).unwrap_err();
        assert!(error.message.contains("default-promoted"), "{error}");

        let indirect = r#"tuir 0.3
module "variadic-indirect"
types {
  type %t0 = i32
  type %t1 = c_char
  type %t2 = ptr<%t1>
  type %t3 = func(%t2, ...) -> %t0
  type %t4 = ptr<%t3>
}
declare @f0 "main" () -> %t0
function @f0 "main" () -> %t0 {
  block ^b0 {
    %v0 = null.ptr %t4
    %v1 = load %v0
    %v2 = null.ptr %t2
    %v3 = int.const %t0, 42
    %v4 = call.indirect %v1(%v2, %v3)
    return %v3
  }
}
"#;
        let error = parse_text(indirect).unwrap_err();
        assert!(
            error.message.contains("variadic indirect calls"),
            "{error}"
        );

        let definition = text.replace(
            "function @f0 \"main\" () -> %t0 {",
            "function @f0 \"main\" (%v0: %t2, ...) -> %t0 {",
        );
        let error = parse_text(&definition).unwrap_err();
        assert!(
            error
                .message
                .contains("variadic function definitions require tuir 0.9"),
            "{error}"
        );

        let older = text.replace("tuir 0.3", "tuir 0.2");
        let error = parse_text(&older).unwrap_err();
        assert!(error.message.contains("requires tuir 0.3"), "{error}");
    }

    #[test]
    fn external_declarations_preserve_ids_and_reject_invalid_identity() {
        let text = "tuir 0.1\nmodule \"extern\"\ntypes { type %t0 = void type %t1 = i32 }\ndeclare @f0 \"display\" (%t1) -> %t1 external \"c\" \"linked\" \"c\"\ndeclare @f1 \"entry\" () -> %t1\nfunction @f1 \"entry\" () -> %t1 { block ^b0 { %v0 = call @f0(4) return %v0 } }\n";
        let module = parse_text(text).unwrap().module;
        assert_eq!(module.functions[0].link_name(), "linked");
        let mut invalid_body = module.clone();
        invalid_body.functions[0].blocks = module.functions[1].blocks.clone();
        assert!(invalid_body.verify().is_err());
        let mut invalid_params = module.clone();
        invalid_params.functions[0].params.push(0);
        assert!(invalid_params.verify().is_err());
        let canonical = print_text(&module, None).unwrap();
        assert_eq!(
            print_text(&parse_text(&canonical).unwrap().module, None).unwrap(),
            canonical
        );
        for invalid in [
            text.replace("external \"c\"", "external \"unknown\""),
            text.replace("\"linked\" \"c\"", "\"linked\" \"fastcall\""),
            text.replace("\"linked\"", "\"entry\""),
            text.replace("\"linked\"", "\"\""),
            text.replace(
                "declare @f0 \"display\" (%t1) -> %t1 external \"c\" \"linked\" \"c\"",
                "declare @f0 \"display\" (%t1) -> %t1",
            ),
        ] {
            assert!(parse_text(&invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn preserves_canonical_sample_exactly() {
        let parsed = parse_text(ADD).unwrap();
        assert_eq!(
            print_text(&parsed.module, parsed.target.as_deref()).unwrap(),
            ADD.replace("block ^b0 ()", "block ^b0").replace(
                "\nfunction @f0",
                "\ndeclare @f0 \"add\" (%t0, %t0) -> %t0\n\nfunction @f0"
            )
        );
    }

    #[test]
    fn loads_pointer_element_type_and_preserves_branch_origins() {
        let input = r#"tuir 0.1
module "pointer"
types { type %t0 = bool type %t1 = ptr<%t0> }
function @f0 "read" (%v0: %t1) -> %t0 {
  block ^b0 () {
    %v1 = load %v0
    branch %v1, ^b1, ^b2 origin "read.tuzo":2:3
  }
  block ^b1 () { return true }
  block ^b2 () { return false }
}
"#;
        let parsed = parse_text(input).unwrap();
        assert_eq!(parsed.module.values[1].ty, 0);
        let printed = print_text(&parsed.module, None).unwrap();
        assert_eq!(parse_text(&printed).unwrap(), parsed);
    }

    #[test]
    fn round_trips_byte_globals_and_addresses() {
        let input = r#"tuir 0.1
module "strings"
types { type %t0 = void type %t1 = i8 type %t2 = ptr<%t1> }
data @g0 bytes [104, 105, 0] origin "str.tuzo":1:10
declare @f0 "show" (%t2) -> %t0 external "c" "show" "c"
declare @f1 "main" () -> %t0
function @f1 "main" () -> %t0 {
  block ^b0 () {
    %v0 = global.address @g0 origin "str.tuzo":1:10
    call @f0(%v0) origin "str.tuzo":1:10
    return
  }
}
"#;
        let module = round_trip(input);
        assert_eq!(module.globals[0].bytes(), Some(&b"hi\0"[..]));
        assert!(print_text(&module, None).unwrap().contains("data @g0 bytes [104, 105, 0]"));
        assert!(module.dump().contains("data @g0 [104, 105, 0]"));
        assert!(module.dump().contains("global.address @g0"));

        for invalid in [
            input.replace("[104, 105, 0]", "[104, 105, 300]"),
            input.replace("[104, 105, 0]", "[104, 105]"),
            input.replace("data @g0", "data @g1"),
            input.replace("global.address @g0", "global.address @g4"),
        ] {
            assert!(parse_text(&invalid).is_err(), "accepted: {invalid}");
        }
    }

    #[test]
    fn round_trips_symbol_globals_with_relocations() {
        let input = r#"tuir 0.1
module "metadata"
types { type %t0 = void type %t1 = i32 type %t2 = i64 type %t3 = i8 type %t4 = ptr<%t3> type %t5 = func() -> %t0 type %t6 = struct "Metadata" { "name": %t4, "hash": %t1, "callback": %t5, "peer": %t4, "extra": %t2 } type %t7 = ptr<%t6> }
data @g0 bytes [104, 105, 0]
global @g1 external %t6 "T_Meta$CM_make$A_0" { address @g0, i32 7, address @f0, address @g0, i64 300 }
global @g2 weak %t6 "weak_meta" { zero, zero, zero, zero, zero }
declare @f0 "make" () -> %t0
function @f0 "make" () -> %t0 {
  block ^b0 () {
    %v0 = global.address @g1
    return
  }
}
"#;
        let module = round_trip(input);
        let printed = print_text(&module, None).unwrap();
        assert!(printed.contains(r#"global @g1 external %t6 "T_Meta$CM_make$A_0""#));
        assert!(printed.contains(r#"global @g2 weak %t6 "weak_meta""#));
        assert!(printed.contains("i64 300"));
        assert!(module.dump().contains("global @g1"));
        assert_eq!(
            module.globals[0].bytes(),
            Some(&b"hi\0"[..]),
            "byte data keeps its own form"
        );

        for invalid in [
            input.replace("i64 300", "i64 300,"),
            input.replace("i32 7", "f32 1.5"),
            input.replace("address @f0", "address @f9"),
            input.replace("address @g0", "address @g7"),
            input.replace(r#"external %t6 "T_Meta$CM_make$A_0""#, r#"external %t3 "T_Meta$CM_make$A_0""#),
            input.replace(r#""T_Meta$CM_make$A_0""#, r#""""#),
        ] {
            let result = parse_text(&invalid);
            let rejected = match result {
                Err(_) => true,
                Ok(parsed) => parsed.module.verify().is_err(),
            };
            assert!(rejected, "accepted: {invalid}");
        }
    }

    #[test]
    fn round_trips_c3c_globals_thread_local_floats_and_aggregates() {
        let input = r#"tuir 0.7
module "globals-07"
types {
  type %t0 = void
  type %t1 = c_int
  type %t2 = c_float
  type %t3 = c_double
  type %t4 = array<4, %t1>
  type %t5 = struct "Pair" { "x": %t1, "y": %t1 }
  type %t6 = func(%t1) -> %t1
  type %t7 = ptr<%t6>
  type %t8 = c_char
  type %t9 = ptr<%t8>
  type %t10 = ptr<%t1>
}
data @g0 bytes [104, 105, 0]
global @g1 external thread_local %t1 "tls_counter" { i32 5 }
global @g2 internal %t2 "scale" { f32 2.0 }
global @g3 external %t3 "ratio" { f64 0.75 }
global @g4 external %t4 "table" { i32 1, i32 2, zero, zero }
global @g5 external %t5 "pair" { i32 7, i32 9 }
global @g6 internal %t6 "op" { address @f0 }
global @g7 external %t7 "callback" { address @f0 }
global @g8 external %t9 "message" { address @g0 }
extern @g9 thread_local %t1 "shared_tls"
declare @f0 "add" (%t1) -> %t1
function @f0 "add" (%v0: %t1) -> %t1 {
  block ^b0 () {
    return %v0
  }
}
"#;
        let module = round_trip(input);
        let printed = print_text(&module, None).unwrap();
        assert!(printed.starts_with("tuir 0.7"));
        assert!(printed.contains(r#"global @g1 external thread_local %t1 "tls_counter""#));
        assert!(printed.contains("{ f32 2.0 }"));
        assert!(printed.contains("{ f64 0.75 }"));
        assert!(printed.contains("{ i32 1, i32 2, zero, zero }"));
        assert!(printed.contains(r#"extern @g9 thread_local %t1 "shared_tls""#));
        let symbol = |index: usize| module.globals[index].symbol().unwrap();
        assert!(symbol(1).thread_local);
        assert_eq!(symbol(1).linkage, Linkage::External);
        assert_eq!(symbol(1).init, vec![GlobalItem::I32(5)]);
        assert_eq!(symbol(2).init, vec![GlobalItem::F32(2.0f32.to_bits())]);
        assert_eq!(symbol(3).init, vec![GlobalItem::F64(0.75f64.to_bits())]);
        assert_eq!(
            symbol(4).init,
            vec![GlobalItem::I32(1), GlobalItem::I32(2), GlobalItem::Zero, GlobalItem::Zero]
        );
        assert_eq!(
            symbol(5).init,
            vec![GlobalItem::I32(7), GlobalItem::I32(9)]
        );
        assert_eq!(
            symbol(6).init,
            vec![GlobalItem::Address(GlobalRef::Function(0))]
        );
        assert_eq!(
            symbol(8).init,
            vec![GlobalItem::Address(GlobalRef::Global(0))]
        );
        assert_eq!(module.globals[0].bytes(), Some(&b"hi\0"[..]));
        let shared = module.globals[9].extern_symbol().unwrap();
        assert_eq!(shared.name, "shared_tls");
        assert!(shared.thread_local);
        assert!(module.dump().contains("global @g1"));
        assert!(module.verify().is_ok());

        for (invalid, message) in [
            (
                input.replace("tuir 0.7", "tuir 0.6"),
                "requires tuir 0.7",
            ),
            (
                input.replace("f32 2.0", "i32 2"),
                "requires an integer field",
            ),
            (
                input.replace("i32 7, i32 9", "i32 7"),
                "initializes 1 of 2 fields",
            ),
            (
                input.replace(
                    r#"global @g8 external %t9 "message" { address @g0 }"#,
                    r#"global @g8 external %t10 "message" { address @g3 }"#,
                ),
                "incompatible global address initializer",
            ),
        ] {
            let rejected = match parse_text(&invalid) {
                Err(error) => error.message.contains(message),
                Ok(parsed) => parsed
                    .module
                    .verify()
                    .unwrap_err()
                    .iter()
                    .any(|error| error.message.contains(message)),
            };
            assert!(rejected, "missing `{message}` in: {invalid}");
        }
    }

    #[test]
    fn round_trips_c3d_unions_bitfields_packed_align_and_fam() {
        let input = r#"tuir 0.8
module "c3d-types"
types {
  type %t0 = void
  type %t1 = c_char
  type %t2 = c_uint
  type %t3 = c_int
  type %t4 = c_double
  type %t5 = array<0, %t1>
  type %t6 = packed struct "P" { "a": %t2 bits 4, "b": %t2 bits 12 }
  type %t7 = union "U" { "i": %t3, "d": %t4 }
  type %t8 = struct "F" { "n": %t3, "data": %t5 }
  type %t9 = struct "S" align 16 { "c": %t1, "x": %t3 align 16 }
  type %t10 = struct "A" { "head": %t3, "": %t9, "tail": %t3 }
}
declare @f0 "main" () -> %t3
function @f0 "main" () -> %t3 {
  block ^b0 () {
    %v0 = int.const %t3, 0
    return %v0
  }
}
"#;
        let module = round_trip(input);
        let printed = print_text(&module, None).unwrap();
        assert!(printed.starts_with("tuir 0.8"));
        assert!(printed.contains(r#"packed struct "P" { "a": %t2 bits 4, "b": %t2 bits 12 }"#));
        assert!(printed.contains(r#"union "U""#));
        assert!(printed.contains(r#"struct "F" { "n": %t3, "data": %t5 }"#));
        assert!(printed.contains(r#"struct "S" align 16 { "c": %t1, "x": %t3 align 16 }"#));
        assert!(printed.contains(r#""": %t9"#));
        assert_eq!(
            module.types[5],
            Type::Array {
                element: 1,
                length: 0
            }
        );
        assert!(module.verify().is_ok());

        for (invalid, message) in [
            (input.replace("tuir 0.8", "tuir 0.7"), "array length must be positive"),
            (
                input.replace("\"a\": %t2 bits 4", "\"a\": %t2 bits 33"),
                "exceeds its type",
            ),
            (
                input.replace("\"a\": %t2 bits 4", "\"a\": %t2 bits 0"),
                "zero-width bit-field `a` cannot be named",
            ),
            (
                input.replace(
                    r#"struct "F" { "n": %t3, "data": %t5 }"#,
                    r#"struct "F" { "data": %t5, "n": %t3 }"#,
                ),
                "flexible array member `data` must be the last field",
            ),
            (
                input.replace(
                    r#"union "U" { "i": %t3, "d": %t4 }"#,
                    r#"union "U" { "i": %t3, "d": %t5 }"#,
                ),
                "cannot have a flexible array member",
            ),
            (
                input.replace(r#""": %t9"#, r#""": %t3"#),
                "anonymous member 1 must be a struct or union",
            ),
            (
                input.replace("\"x\": %t3 align 16", "\"x\": %t3 align 3"),
                "alignment 3 is not a power of two",
            ),
            (
                input.replace(r#"struct "S" align 16"#, r#"struct "S" align 24"#),
                "alignment 24 is not a power of two",
            ),
        ] {
            let rejected = match parse_text(&invalid) {
                Err(error) => error.message.contains(message),
                Ok(parsed) => parsed
                    .module
                    .verify()
                    .unwrap_err()
                    .iter()
                    .any(|error| error.message.contains(message)),
            };
            assert!(rejected, "missing `{message}` in: {invalid}");
        }
    }

    #[test]
    fn round_trips_internal_definitions_after_declarations() {
        let input = r#"tuir 0.1
module "blocks"
types { type %t0 = void type %t1 = i32 }
declare @f0 "main" () -> %t1
declare @f1 "thunk" (%t1) -> %t1
function @f0 "main" () -> %t1 {
  block ^b0 () {
    %v0 = call @f1(41)
    return %v0
  }
}
function @f1 "thunk" internal (%v1: %t1) -> %t1 {
  block ^b0 () {
    %v2 = add %v1, 1
    return %v2
  }
}
"#;
        let module = round_trip(input);
        assert_eq!(module.functions[0].linkage, Linkage::External);
        assert_eq!(module.functions[1].linkage, Linkage::Internal);
        let printed = print_text(&module, None).unwrap();
        assert!(printed.contains(r#""thunk" internal ("#));
        let invalid = input.replace(" internal", " external");
        assert!(parse_text(&invalid).is_err(), "accepted: {invalid}");
    }

    #[test]
    fn round_trips_struct_types_and_field_addresses() {
        let input = r#"tuir 0.1
module "structs"
types { type %t0 = void type %t1 = i32 type %t2 = struct "Point" { "x": %t1, "y": %t1 } type %t3 = ptr<%t2> type %t4 = ptr<%t1> }
declare @f0 "main" () -> %t1
function @f0 "main" () -> %t1 {
  block ^b0 () {
    %v0 = alloca %t2 origin "structs.tuzo":2:5
    %v1 = field.address %v0, 1 origin "structs.tuzo":3:5
    store %v1, 7 origin "structs.tuzo":3:5
    %v2 = field.address %v0, 1 origin "structs.tuzo":4:5
    %v3 = load %v2 origin "structs.tuzo":4:5
    return %v3 origin "structs.tuzo":4:5
  }
}
"#;
        let module = round_trip(input);
        assert_eq!(
            module.types[2],
            Type::Struct {
                name: "Point".into(),
                is_union: false,
                packed: false,
                align: None,
                fields: vec![
                    StructField {
                        name: "x".into(),
                        ty: 1,
                        bit_width: None,
                        align: None,
                    },
                    StructField {
                        name: "y".into(),
                        ty: 1,
                        bit_width: None,
                        align: None,
                    },
                ],
            }
        );
        assert!(module.dump().contains("struct \"Point\""));
        assert!(module.dump().contains("field.address %0, 1"));

        for invalid in [
            input.replace("\"x\": %t1, \"y\": %t1", "\"x\": %t9"),
            input.replace("field.address %v0, 1", "field.address %v0, 5"),
            input.replace("field.address %v0, 1", "field.address %v1, 1"),
            input.replace("\"y\": %t1 }", "}"),
            input.replace("\"x\": %t1, \"y\": %t1", "\"x\": %t1, \"x\": %t1"),
            input.replace(
                "struct \"Point\" { \"x\": %t1, \"y\": %t1 }",
                "struct \"Point\" { }",
            ),
        ] {
            assert!(parse_text(&invalid).is_err(), "accepted: {invalid}");
        }
        assert!(parse_text(&input.replace(
            "\"x\": %t1, \"y\": %t1",
            "\"x\": %t1, \"y\": %t1, \"z\": %t1"
        ))
        .is_ok());
    }

    #[test]
    fn round_trips_null_pointers_and_pointer_casts() {
        let input = r#"tuir 0.1
module "pointers"
types { type %t0 = void type %t1 = i32 type %t2 = ptr<%t0> type %t3 = ptr<%t1> }
declare @f0 "main" () -> %t1
function @f0 "main" () -> %t1 {
  block ^b0 () {
    %v0 = null.ptr %t2 origin "pointers.tuzo":2:5
    %v1 = ptr.cast %v0 to %t3 origin "pointers.tuzo":3:5
    store %v1, 7 origin "pointers.tuzo":3:5
    return 0 origin "pointers.tuzo":4:5
  }
}
"#;
        let module = round_trip(input);
        assert_eq!(module.types[2], Type::Pointer(0));
        let dump = module.dump();
        assert!(dump.contains("null.ptr"), "{dump}");
        assert!(dump.contains("ptr.cast"), "{dump}");

        for invalid in [
            input.replace("null.ptr %t2", "null.ptr %t1"),
            input.replace("null.ptr %t2", "null.ptr %t9"),
            input.replace("ptr.cast %v0 to %t3", "ptr.cast %v0 to %t1"),
            input.replace("ptr.cast %v0 to %t3", "ptr.cast %v0 to %t9"),
            input.replace("ptr.cast %v0 to %t3", "ptr.cast 7 to %t3"),
        ] {
            assert!(parse_text(&invalid).is_err(), "accepted: {invalid}");
        }
    }

    #[test]
    fn round_trips_pointer_offsets_and_pointer_comparisons() {
        let input = r#"tuir 0.1
module "offsets"
types { type %t0 = i32 type %t1 = bool type %t2 = ptr<%t0> }
declare @f0 "walk" (%t2) -> %t0
function @f0 "walk" (%v0: %t2) -> %t0 {
  block ^b0 () {
    %v1 = ptr.offset %v0, 2 origin "offsets.tuzo":2:12
    %v2 = cmp.slt %v0, %v1 origin "offsets.tuzo":3:9
    %v3 = load %v1 origin "offsets.tuzo":4:10
    return 0 origin "offsets.tuzo":5:3
  }
}
"#;
        let module = round_trip(input);
        let dump = module.dump();
        assert!(dump.contains("ptr.offset"), "{dump}");
        assert!(dump.contains("cmp.slt"), "{dump}");

        for invalid in [
            input.replace("ptr.offset %v0, 2", "ptr.offset 3, 2"),
            input.replace("ptr.offset %v0, 2", "ptr.offset %v3, 2"),
        ] {
            assert!(parse_text(&invalid).is_err(), "accepted: {invalid}");
        }
    }

    #[test]
    fn round_trips_i8_conversions() {
        let input = r#"tuir 0.1
module "narrow"
types { type %t0 = i32 type %t1 = bool type %t2 = i8 }
function @f0 "narrow" (%v0: %t0) -> %t0 {
  block ^b0 () {
    %v1 = int.convert %v0 to %t2 origin "narrow.tuzo":2:11
    %v2 = int.convert %v1 to %t0 origin "narrow.tuzo":3:11
    %v3 = int.convert %v1 to %t1 origin "narrow.tuzo":4:11
    %v4 = int.convert %v3 to %t2 origin "narrow.tuzo":5:11
    return %v2 origin "narrow.tuzo":6:3
  }
}
"#;
        let module = round_trip(input);
        let dump = module.dump();
        assert!(dump.contains("int.convert"), "{dump}");
        assert!(dump.contains("i8"), "{dump}");
    }

    #[test]
    fn rejects_malformed_inputs_without_panicking() {
        for input in [
            ADD.replace("return %v2 origin", "origin"),
            ADD.replace("return %v2", "return true"),
            ADD.replace("%v2 = add", "%v1 = add"),
            ADD.replace("return %v2", "jump ^b99"),
            ADD.replace("add %v0", "add %v99"),
            ADD.replace("return %v2", "return 2147483648"),
            ADD.replace("return %v2", "return +1"),
            ADD.replace("tuir 0.1", "tuir 99.0"),
            ADD.replace("-> %t0", "-> %t99"),
            ADD.replace("%v0: %t0", "%v0: %t99"),
            ADD.replace(":1:10", ":0:10"),
        ] {
            assert!(parse_text(&input).is_err(), "accepted: {input}");
        }
    }

    #[test]
    fn checks_dominance_at_branch_merges() {
        let input = r#"tuir 0.1
module "diamond"
types { type %t0 = i32 type %t1 = bool }
function @f0 "choose" () -> %t0 {
  block ^b0 () { branch true, ^b1, ^b2 }
  block ^b1 () { %v0 = add 1, 2 jump ^b3 }
  block ^b2 () { jump ^b3 }
  block ^b3 () { return %v0 }
}
"#;
        let error = parse_text(input).unwrap_err();
        assert!(error.message.contains("dominating definition"));
        let valid = input
            .replace(
                "block ^b0 () { branch true, ^b1, ^b2 }",
                "block ^b0 () { %v0 = add 1, 2 branch true, ^b1, ^b2 }",
            )
            .replace(
                "block ^b1 () { %v0 = add 1, 2 jump ^b3 }",
                "block ^b1 () { jump ^b3 }",
            );
        assert!(parse_text(&valid).is_ok());
    }

    #[test]
    fn rejects_cross_function_value_uses() {
        let input = r#"tuir 0.1
module "cross"
types { type %t0 = i32 }
function @f0 "first" (%v0: %t0) -> %t0 { block ^b0 () { return %v0 } }
function @f1 "second" () -> %t0 { block ^b0 () { return %v0 } }
"#;
        assert!(parse_text(input)
            .unwrap_err()
            .message
            .contains("dominating definition"));
    }

    #[test]
    fn accepts_loop_with_entry_definition() {
        let input = r#"tuir 0.1
module "loop"
types { type %t0 = i32 type %t1 = bool }
function @f0 "loop" () -> %t0 {
  block ^b0 () { %v0 = add 1, 2 jump ^b1 }
  block ^b1 () { branch true, ^b1, ^b2 }
  block ^b2 () { return %v0 }
}
"#;
        assert!(parse_text(input).is_ok());
    }

    const DIAMOND: &str = r#"tuir 0.1
module "diamond"
types { type %t0 = i32 type %t1 = bool }
function @f0 "choose" () -> %t0 {
  block ^b0 { branch true, ^b1(), ^b2 }
  block ^b1 { %v0 = add 1, 2 jump ^b3(%v0) }
  block ^b2 { %v1 = add 3, 4 jump ^b3(%v1) }
  block ^b3 (%v2: %t0) origin "choose.tuzo":4:1 {
    return %v2 origin "choose.tuzo":4:5
  }
}
"#;

    fn round_trip(input: &str) -> Module {
        let parsed = parse_text(input).unwrap();
        let printed = print_text(&parsed.module, None).unwrap();
        assert_eq!(parse_text(&printed).unwrap(), parsed);
        assert_eq!(
            print_text(&parse_text(&printed).unwrap().module, None).unwrap(),
            printed
        );
        parsed.module
    }

    #[test]
    fn diamond_passes_values_to_merge_parameter() {
        let module = round_trip(DIAMOND);
        assert_eq!(module.functions[0].blocks[3].params, vec![2]);
        assert_eq!(
            module.values[2].kind,
            ValueKind::BlockParameter {
                function: 0,
                block: 3,
                index: 0,
            }
        );
        let printed = print_text(&module, None).unwrap();
        assert!(printed.contains("block ^b3 (%v2: %t0)"));
        assert!(printed.contains("jump ^b3(%v0)"));
        assert!(printed.contains("branch true, ^b1, ^b2"));
        assert!(module.dump().contains("bb3 (b3) (%2: i32):"));
        assert!(module.dump().contains("jump bb3(%0)"));
    }

    #[test]
    fn loop_parameter_accepts_backedge_and_dominates_exit() {
        let input = r#"tuir 0.1
module "loop"
types { type %t0 = i32 type %t1 = bool }
function @f0 "loop" () -> %t0 {
  block ^b0 { jump ^b1(0) }
  block ^b1 (%v0: %t0) {
    %v1 = add %v0, 1
    branch true, ^b2, ^b3
  }
  block ^b2 { jump ^b1(%v1) }
  block ^b3 { return %v0 }
}
function @f1 "next" (%v2: %t0) -> %t0 {
  block ^b0 { return %v2 }
}
"#;
        round_trip(input);
    }

    #[test]
    fn branch_edges_to_same_target_keep_distinct_arguments() {
        let input = r#"tuir 0.1
module "edges"
types { type %t0 = i32 type %t1 = bool }
function @f0 "choose" () -> %t0 {
  block ^b0 { branch true, ^b1(11), ^b1(22) }
  block ^b1 (%v0: %t0) { return %v0 }
}
"#;
        let module = round_trip(input);
        assert!(print_text(&module, None)
            .unwrap()
            .contains("branch true, ^b1(11), ^b1(22)"));
        assert!(module.dump().contains("branch true, bb1(11), bb1(22)"));
        for (edge, bad, message) in [
            ("^b1(11)", "^b1", "argument count mismatch"),
            ("^b1(22)", "^b1(22, 33)", "argument count mismatch"),
            ("^b1(11)", "^b1(false)", "type mismatch"),
            ("^b1(22)", "^b1(true)", "type mismatch"),
        ] {
            assert!(parse_text(&input.replace(edge, bad))
                .unwrap_err()
                .message
                .contains(message));
        }
    }

    #[test]
    fn rejects_invalid_edge_arguments_and_parameter_definitions() {
        for (input, message) in [
            (
                DIAMOND.replace("jump ^b3(%v0)", "jump ^b3"),
                "argument count mismatch",
            ),
            (
                DIAMOND.replace("jump ^b3(%v1)", "jump ^b3(true)"),
                "type mismatch",
            ),
            (
                DIAMOND.replace("jump ^b3(%v1)", "jump ^b3(%v0)"),
                "dominating definition",
            ),
            (
                DIAMOND.replace("%v2: %t0", "%v1: %t0"),
                "value IDs must be defined in order",
            ),
            (
                DIAMOND.replace("%v2: %t0", "%v2: %t0, %v2: %t0"),
                "value IDs must be defined in order",
            ),
            (
                DIAMOND.replace("%v2: %t0", "%v3: %t0"),
                "value IDs must be defined in order",
            ),
        ] {
            assert!(
                parse_text(&input).unwrap_err().message.contains(message),
                "{input}"
            );
        }
        let mut module = parse_text(DIAMOND).unwrap().module;
        module.functions[0].blocks[3].params.push(2);
        assert!(module
            .verify()
            .unwrap_err()
            .iter()
            .any(|error| error.message.contains("got 2")));
    }

    #[test]
    fn rejects_non_dominating_operands_on_each_branch_edge() {
        for edges in ["^b3(%v0), ^b3(%v1)", "^b3(%v1), ^b3(%v0)"] {
            let input = DIAMOND.replace("jump ^b3(%v1)", &format!("branch true, {edges}"));
            assert!(parse_text(&input)
                .unwrap_err()
                .message
                .contains("dominating definition"));
        }
        let input = r#"tuir 0.1
module "bypass"
types { type %t0 = i32 type %t1 = bool }
function @f0 "bypass" () -> %t0 {
  block ^b0 { branch true, ^b1(0), ^b2 }
  block ^b1 (%v0: %t0) { jump ^b2 }
  block ^b2 { return %v0 }
}
"#;
        assert!(parse_text(input)
            .unwrap_err()
            .message
            .contains("dominating definition"));
    }

    #[test]
    fn verifies_block_parameter_metadata_and_entry_restriction() {
        let module = parse_text(DIAMOND).unwrap().module;
        for kind in [
            ValueKind::BlockParameter {
                function: 1,
                block: 3,
                index: 0,
            },
            ValueKind::BlockParameter {
                function: 0,
                block: 2,
                index: 0,
            },
            ValueKind::BlockParameter {
                function: 0,
                block: 3,
                index: 1,
            },
        ] {
            let mut invalid = module.clone();
            invalid.values[2].kind = kind;
            assert!(invalid
                .verify()
                .unwrap_err()
                .iter()
                .any(|error| error.message.contains("invalid value metadata")));
        }
        let mut invalid = module;
        invalid.functions[0].blocks[3].params.clear();
        invalid.functions[0].blocks[0].params.push(2);
        invalid.values[2].kind = ValueKind::BlockParameter {
            function: 0,
            block: 0,
            index: 0,
        };
        assert!(invalid
            .verify()
            .unwrap_err()
            .iter()
            .any(|error| error.message.contains("entry block cannot have parameters")));
    }

    #[test]
    fn round_trips_block_types_and_calls() {
        let input = r#"tuir 0.1
module "block-call"
types {
  type %t0 = void
  type %t1 = i32
  type %t2 = block(%t1) -> %t1
}
function @f0 "apply" (%v0: %t2, %v1: %t1) -> %t1 {
  block ^b0 {
    %v2 = call.block %v0(%v1) origin "block-call.tuzo":1:10
    return %v2
  }
}
"#;
        let parsed = parse_text(input).unwrap();
        let printed = print_text(&parsed.module, None).unwrap();
        assert_eq!(parse_text(&printed).unwrap(), parsed);
        assert!(printed.contains("block(%t1) -> %t1"));
        assert!(printed.contains("call.block %v0(%v1)"));

        for invalid in [
            input.replace("%v2 = call.block", "call.block"),
            input.replace("call.block %v0(%v1)", "call.block %v1(%v1)"),
        ] {
            assert!(parse_text(&invalid).is_err(), "accepted: {invalid}");
        }
    }

    #[test]
    fn accepts_comments_and_rejects_unknown_opcode() {
        let commented = ADD.replace("types {", "# module types\ntypes {");
        assert!(parse_text(&commented).is_ok());
        let invalid = ADD.replace("= add", "= zzz");
        let error = parse_text(&invalid).unwrap_err();
        assert!(error.message.contains("unknown opcode"));
    }

    const C1: &str = r#"tuir 0.2
module "c1"

types {
  type %t0 = void
  type %t1 = c_int
  type %t2 = c_uint
  type %t3 = bool
  type %t4 = c_double
  type %t5 = c_ulong
  type %t6 = ptr<%t1>
}

function @f0 "mix" (%v0: %t1, %v1: %t2, %v2: %t4) -> %t1 {
  block ^b0 {
    %v3 = int.const %t1, -7
    %v4 = add %v0, %v3 : %t1
    %v5 = udiv %v1, %v1 : %t2
    %v6 = cmp.ult %v5, %v5 : %t2
    %v7 = fadd %v2, %v2 : %t4
    %v8 = fp.to_bool %v7
    %v9 = int.convert %v4 to %t2
    %v10 = int.to_fp %v9 to %t4
    %v11 = fp.convert %v10 to %t4
    %v12 = fp.to_int %v11 to %t1
    %v13 = int.convert %v8 to %t1
    %v14 = size.of %t1 to %t5
    %v15 = align.of %t6 to %t5
    %v16 = float.const %t4, 1.5e-3
    %v17 = fneg %v16 : %t4
    %v18 = fcmp.ne %v17, %v16 : %t4
    %v19 = not %v1 : %t2
    %v20 = ineg %v0 : %t1
    %v21 = shl %v1, %v5 : %t2
    %v22 = ashr %v0, %v0 : %t1
    %v23 = lshr %v1, %v1 : %t2
    %v24 = and %v1, %v1 : %t2
    %v25 = or %v1, %v1 : %t2
    %v26 = xor %v1, %v1 : %t2
    %v27 = sdiv %v0, %v0 : %t1
    %v28 = srem %v0, %v0 : %t1
    %v29 = urem %v1, %v1 : %t2
    %v30 = sub %v0, %v0 : %t1
    %v31 = mul %v0, %v0 : %t1
    %v32 = cmp.sge %v0, %v0 : %t1
    %v33 = cmp.ne %v1, %v1 : %t2
    %v34 = fsub %v2, %v2 : %t4
    %v35 = fmul %v2, %v2 : %t4
    %v36 = fdiv %v2, %v2 : %t4
    %v37 = fcmp.le %v2, %v2 : %t4
    return %v4
  }
}
"#;

    #[test]
    fn round_trips_c1_instructions_and_types() {
        let parsed = parse_text(C1).unwrap();
        let printed = print_text(&parsed.module, None).unwrap();
        assert!(printed.starts_with("tuir 0.2\n"));
        assert!(printed.contains("type %t1 = c_int"));
        assert!(printed.contains("%v3 = int.const %t1, -7"));
        assert!(printed.contains("%v16 = float.const %t4, 1.5e-3"));
        assert!(printed.contains("size.of %t1 to %t5"));
        assert_eq!(parse_text(&printed).unwrap().module, parsed.module);
    }

    #[test]
    fn literal_operands_adopt_the_annotation() {
        let text = C1.replace("%v4 = add %v0, %v3 : %t1", "%v4 = add %v0, 5 : %t1");
        let module = parse_text(&text).unwrap().module;
        module.verify().unwrap();
    }

    #[test]
    fn rejects_c1_constructs_in_version_0_1() {
        for text in [
            C1.replace("tuir 0.2", "tuir 0.1"),
            ADD.replace("type %t0 = i32", "type %t0 = c_int"),
            ADD.replace("= add", "= sdiv"),
        ] {
            let error = parse_text(&text).unwrap_err();
            assert!(error.message.contains("requires tuir 0.2"), "{error}");
        }
    }

    #[test]
    fn rejects_unsigned_negative_and_non_finite_constants() {
        let unsigned = C1.replace("int.const %t1, -7", "int.const %t2, -1");
        let error = parse_text(&unsigned).unwrap_err();
        assert!(error.message.contains("cannot be negative"));
        let non_finite = C1.replace("float.const %t4, 1.5e-3", "float.const %t4, 1.5e");
        assert!(parse_text(&non_finite).is_err());
    }
}
