use std::fmt::Write as _;

use crate::{
    Block, Function, FunctionType, Instruction, Module, Operand, SourceOrigin, Terminator, Type,
    Value, ValueKind,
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
        module: None,
        target: None,
        value_ids: Vec::new(),
        function_ids: Vec::new(),
    }
    .parse()
}

pub fn print_text(
    module: &Module,
    target: Option<&str>,
) -> Result<String, Vec<crate::VerifyError>> {
    module.verify()?;
    let mut out = String::new();
    writeln!(out, "tuir 0.1").unwrap();
    writeln!(out, "module {}", quote(&module.name)).unwrap();
    if let Some(target) = target {
        writeln!(out, "target {}", quote(target)).unwrap();
    }
    out.push_str("\ntypes {\n");
    for (id, ty) in module.types.iter().enumerate() {
        writeln!(out, "  type %t{id} = {}", print_type(ty)).unwrap();
    }
    out.push_str("}\n");

    for (function_id, function) in module.functions.iter().enumerate() {
        write!(
            out,
            "\nfunction @f{function_id} {} (",
            quote(&function.name)
        )
        .unwrap();
        for (index, value_id) in function.params.iter().enumerate() {
            if index > 0 {
                out.push_str(", ");
            }
            let value = &module.values[*value_id];
            write!(out, "%v{value_id}: %t{}", value.ty).unwrap();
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
                print_instruction(&mut out, instruction);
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

fn print_type(ty: &Type) -> String {
    match ty {
        Type::Void => "void".into(),
        Type::I32 => "i32".into(),
        Type::Bool => "bool".into(),
        Type::Pointer(inner) => format!("ptr<%t{inner}>"),
        Type::Block(signature) => {
            let params = signature
                .params
                .iter()
                .map(|param| format!("%t{param}"))
                .collect::<Vec<_>>()
                .join(", ");
            format!("block({params}) -> %t{}", signature.result)
        }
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

fn print_instruction(out: &mut String, instruction: &Instruction) {
    match instruction {
        Instruction::Add { result, lhs, rhs, origin }
        | Instruction::Sub { result, lhs, rhs, origin }
        | Instruction::Mul { result, lhs, rhs, origin } => {
            let opcode = match instruction { Instruction::Add { .. } => "add", Instruction::Sub { .. } => "sub", _ => "mul" };
            write!(out, "%v{result} = {opcode} ").unwrap();
            print_operand(out, lhs);
            out.push_str(", ");
            print_operand(out, rhs);
            print_origin(out, origin.as_ref());
        }
        Instruction::CompareLt { result, lhs, rhs, origin } => {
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
        Instruction::Alloca { result, element, origin } => {
            write!(out, "%v{result} = alloca %t{element}").unwrap();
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
        if "{}(),:=<>".contains(ch) {
            tokens.push(Token {
                kind: TokenKind::Punct(ch),
                offset,
            });
            continue;
        }
        let start = offset;
        let mut word = String::from(ch);
        while let Some((_, next)) = chars.peek() {
            if next.is_whitespace() || "{}(),:=<>\"#".contains(*next) || *next == '-' {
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
    module: Option<Module>,
    target: Option<String>,
    value_ids: Vec<usize>,
    function_ids: Vec<usize>,
}

impl Parser {
    fn parse(mut self) -> Result<ParsedText, TextError> {
        self.word("tuir")?;
        self.word("0.1")?;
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

        while !self.is_eof() {
            self.function()?;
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

    fn function(&mut self) -> Result<(), TextError> {
        self.word("function")?;
        let id = self.func_id()?;
        if id != self.function_ids.len() {
            return self.fail("function IDs must be defined in order");
        }
        let name = self.string()?;
        self.punct('(')?;
        let mut params = Vec::new();
        let mut param_types = Vec::new();
        if !self.peek_punct(')') {
            loop {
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
        self.punct('{')?;
        let mut function = Function {
            name,
            signature: FunctionType {
                params: param_types,
                result,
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
        self.module_mut().functions.push(function);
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
        while !self.peek_word("return") && !self.peek_word("jump") && !self.peek_word("branch") && !self.peek_word("unreachable") {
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
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                self.define_result(
                    result,
                    function_id,
                    block_id,
                    index,
                    self.scalar_type(if matches!(opcode.as_str(), "cmp.eq" | "cmp.slt") {
                        Type::Bool
                    } else {
                        Type::I32
                    })?,
                    origin.clone(),
                )?;
                match opcode.as_str() {
                    "add" => Instruction::Add { result, lhs, rhs, origin },
                    "sub" => Instruction::Sub { result, lhs, rhs, origin },
                    "mul" => Instruction::Mul { result, lhs, rhs, origin },
                    "cmp.eq" => Instruction::CompareEq { result, lhs, rhs, origin },
                    _ => Instruction::CompareLt { result, lhs, rhs, origin },
                }
            }
            "alloca" => {
                let element = self.type_id()?;
                self.require_type(element)?;
                let origin = self.origin()?;
                let result = self.expect_result(result_id)?;
                let pointer_ty = Type::Pointer(element);
                let pointer = self.module().types.iter().position(|ty| *ty == pointer_ty).ok_or_else(|| self.error("alloca pointer type is not declared"))?;
                self.define_result(result, function_id, block_id, index, pointer, origin.clone())?;
                Instruction::Alloca { result, element, origin }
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

    fn operand(&mut self) -> Result<Operand, TextError> {
        if self.peek_word_prefix("%v") {
            let id = self.value_id()?;
            return self
                .value_ids
                .get(id)
                .copied()
                .map(Operand::Value)
                .ok_or_else(|| self.error("value must be defined before use"));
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
        let name = self.take_word()?;
        match name.as_str() {
            "void" => Ok(Type::Void),
            "i32" => Ok(Type::I32),
            "bool" => Ok(Type::Bool),
            "ptr" => {
                self.punct('<')?;
                let inner = self.type_id()?;
                self.require_type(inner)?;
                self.punct('>')?;
                Ok(Type::Pointer(inner))
            }
            "block" => {
                self.punct('(')?;
                let mut params = Vec::new();
                if !self.peek_punct(')') {
                    loop {
                        let param = self.type_id()?;
                        self.require_type(param)?;
                        params.push(param);
                        if !self.consume_punct(',') {
                            break;
                        }
                    }
                }
                self.punct(')')?;
                self.arrow()?;
                let result = self.type_id()?;
                self.require_type(result)?;
                Ok(Type::Block(FunctionType { params, result }))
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
        self.module()
            .functions
            .get(id)
            .map(|f| f.signature.result)
            .ok_or_else(|| self.error("call target must be defined before use"))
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
    fn preserves_canonical_sample_exactly() {
        let parsed = parse_text(ADD).unwrap();
        assert_eq!(
            print_text(&parsed.module, parsed.target.as_deref()).unwrap(),
            ADD.replace("block ^b0 ()", "block ^b0")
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
        let invalid = ADD.replace("= add", "= xor");
        let error = parse_text(&invalid).unwrap_err();
        assert!(error.message.contains("unknown opcode"));
    }
}
