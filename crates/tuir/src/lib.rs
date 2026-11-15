use std::fmt::{self, Write};

mod text;
pub use text::{parse_text, print_text, ParsedText, TextError};

pub type TypeId = usize;
pub type FunctionId = usize;
pub type BlockId = usize;
pub type ValueId = usize;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceOrigin {
    pub file: String,
    pub line: u32,
    pub column: u32,
    pub synthetic: bool,
}

impl SourceOrigin {
    pub fn new(file: impl Into<String>, line: u32, column: u32) -> Self {
        Self {
            file: file.into(),
            line,
            column,
            synthetic: false,
        }
    }

    pub fn synthetic(file: impl Into<String>, line: u32, column: u32) -> Self {
        Self {
            file: file.into(),
            line,
            column,
            synthetic: true,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Type {
    Void,
    I32,
    Bool,
    Pointer(TypeId),
    Block(FunctionType),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FunctionType {
    pub params: Vec<TypeId>,
    pub result: TypeId,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ValueKind {
    Parameter {
        function: FunctionId,
        index: usize,
    },
    BlockParameter {
        function: FunctionId,
        block: BlockId,
        index: usize,
    },
    Instruction {
        function: FunctionId,
        block: BlockId,
        index: usize,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Value {
    pub ty: TypeId,
    pub kind: ValueKind,
    pub origin: Option<SourceOrigin>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Operand {
    Value(ValueId),
    I32(i32),
    Bool(bool),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Instruction {
    Add {
        result: ValueId,
        lhs: Operand,
        rhs: Operand,
        origin: Option<SourceOrigin>,
    },
    CompareEq {
        result: ValueId,
        lhs: Operand,
        rhs: Operand,
        origin: Option<SourceOrigin>,
    },
    CompareLt {
        result: ValueId,
        lhs: Operand,
        rhs: Operand,
        origin: Option<SourceOrigin>,
    },
    Sub {
        result: ValueId,
        lhs: Operand,
        rhs: Operand,
        origin: Option<SourceOrigin>,
    },
    Mul {
        result: ValueId,
        lhs: Operand,
        rhs: Operand,
        origin: Option<SourceOrigin>,
    },
    Alloca {
        result: ValueId,
        element: TypeId,
        origin: Option<SourceOrigin>,
    },
    Load {
        result: ValueId,
        address: Operand,
        origin: Option<SourceOrigin>,
    },
    Store {
        address: Operand,
        value: Operand,
        origin: Option<SourceOrigin>,
    },
    Call {
        result: Option<ValueId>,
        function: FunctionId,
        args: Vec<Operand>,
        origin: Option<SourceOrigin>,
    },
    CallBlock {
        result: Option<ValueId>,
        callee: Operand,
        args: Vec<Operand>,
        origin: Option<SourceOrigin>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Terminator {
    Return(Option<Operand>),
    Branch {
        condition: Operand,
        then_block: BlockId,
        then_args: Vec<Operand>,
        else_block: BlockId,
        else_args: Vec<Operand>,
    },
    Jump {
        target: BlockId,
        args: Vec<Operand>,
    },
    Unreachable,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Block {
    pub name: String,
    pub params: Vec<ValueId>,
    pub instructions: Vec<Instruction>,
    pub terminator: Option<Terminator>,
    pub origin: Option<SourceOrigin>,
    pub terminator_origin: Option<SourceOrigin>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Function {
    pub name: String,
    pub signature: FunctionType,
    pub params: Vec<ValueId>,
    pub blocks: Vec<Block>,
    pub origin: Option<SourceOrigin>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Module {
    pub name: String,
    pub types: Vec<Type>,
    pub functions: Vec<Function>,
    pub values: Vec<Value>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifyError {
    pub function: Option<FunctionId>,
    pub block: Option<BlockId>,
    pub message: String,
}

impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.function, self.block) {
            (Some(function), Some(block)) => {
                write!(f, "function {function}, block {block}: {}", self.message)
            }
            (Some(function), None) => write!(f, "function {function}: {}", self.message),
            _ => f.write_str(&self.message),
        }
    }
}

impl Module {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            types: Vec::new(),
            functions: Vec::new(),
            values: Vec::new(),
        }
    }

    pub fn add_type(&mut self, ty: Type) -> TypeId {
        let id = self.types.len();
        self.types.push(ty);
        id
    }

    pub fn add_value(&mut self, value: Value) -> ValueId {
        let id = self.values.len();
        self.values.push(value);
        id
    }

    fn verify_types(&self, errors: &mut Vec<VerifyError>) {
        let mut seen = Vec::<Type>::new();
        for (type_id, ty) in self.types.iter().enumerate() {
            if seen.contains(ty) {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!("type {type_id} duplicates an earlier type"),
                });
            }
            seen.push(ty.clone());
            match ty {
                Type::Pointer(inner) if *inner >= type_id || *inner >= self.types.len() => {
                    errors.push(VerifyError {
                        function: None,
                        block: None,
                        message: format!("pointer type {type_id} must reference an earlier type"),
                    });
                }
                Type::Pointer(inner) if self.types.get(*inner) == Some(&Type::Void) => {
                    errors.push(VerifyError {
                        function: None,
                        block: None,
                        message: format!("pointer type {type_id} cannot point to void"),
                    });
                }
                Type::Block(signature) => {
                    self.verify_signature(type_id, signature, errors);
                }
                _ => {}
            }
        }
        for (function_id, function) in self.functions.iter().enumerate() {
            self.verify_signature(function_id, &function.signature, errors);
        }
        for (value_id, value) in self.values.iter().enumerate() {
            if value.ty >= self.types.len() {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!("value {value_id} references missing type {}", value.ty),
                });
            } else if self.types[value.ty] == Type::Void {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!("value {value_id} cannot have void type"),
                });
            }
        }
    }

    fn verify_signature(
        &self,
        owner: usize,
        signature: &FunctionType,
        errors: &mut Vec<VerifyError>,
    ) {
        for parameter in &signature.params {
            if *parameter >= self.types.len() {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!(
                        "signature {owner} references missing parameter type {parameter}"
                    ),
                });
            } else if self.types[*parameter] == Type::Void {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!("signature {owner} cannot have void parameters"),
                });
            }
        }
        if signature.result >= self.types.len() {
            errors.push(VerifyError {
                function: None,
                block: None,
                message: format!(
                    "signature {owner} references missing result type {}",
                    signature.result
                ),
            });
        }
    }

    fn verify_origins(&self, errors: &mut Vec<VerifyError>) {
        let mut check = |origin: &Option<SourceOrigin>, where_: String| {
            if let Some(origin) = origin {
                if origin.file.trim().is_empty() || origin.line == 0 || origin.column == 0 {
                    errors.push(VerifyError {
                        function: None,
                        block: None,
                        message: format!("{where_} has invalid source origin"),
                    });
                }
            }
        };
        for (value, entry) in self.values.iter().enumerate() {
            check(&entry.origin, format!("value {value}"));
        }
        for (function, entry) in self.functions.iter().enumerate() {
            check(&entry.origin, format!("function {function}"));
            for (block, entry) in entry.blocks.iter().enumerate() {
                check(&entry.origin, format!("block {block}"));
                check(
                    &entry.terminator_origin,
                    format!("terminator in block {block}"),
                );
                for (instruction, op) in entry.instructions.iter().enumerate() {
                    let origin = match op {
                        Instruction::Add { origin, .. }
                        | Instruction::Sub { origin, .. }
                        | Instruction::Mul { origin, .. }
                        | Instruction::CompareEq { origin, .. }
                        | Instruction::CompareLt { origin, .. }
                        | Instruction::Alloca { origin, .. }
                        | Instruction::Load { origin, .. }
                        | Instruction::Store { origin, .. }
                        | Instruction::Call { origin, .. }
                        | Instruction::CallBlock { origin, .. } => origin,
                    };
                    check(
                        origin,
                        format!("instruction {instruction} in block {block}"),
                    );
                }
            }
        }
    }

    pub fn verify(&self) -> Result<(), Vec<VerifyError>> {
        let mut errors = Vec::new();
        self.verify_types(&mut errors);
        self.verify_origins(&mut errors);
        if !errors.is_empty() {
            return Err(errors);
        }
        let mut definitions = vec![0usize; self.values.len()];
        for function in &self.functions {
            for &parameter in &function.params {
                if let Some(count) = definitions.get_mut(parameter) {
                    *count += 1;
                }
            }
            for block in &function.blocks {
                for &parameter in &block.params {
                    if let Some(count) = definitions.get_mut(parameter) {
                        *count += 1;
                    }
                }
                for instruction in &block.instructions {
                    for result in instruction_results(instruction) {
                        if let Some(count) = definitions.get_mut(result) {
                            *count += 1;
                        }
                    }
                }
            }
        }
        for (value, count) in definitions.into_iter().enumerate() {
            if count != 1 {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!("value {value} must have exactly one definition, got {count}"),
                });
            }
        }
        for (function_id, function) in self.functions.iter().enumerate() {
            if function.signature.params.len() != function.params.len() {
                errors.push(VerifyError {
                    function: Some(function_id),
                    block: None,
                    message: "parameter count does not match function type".into(),
                });
            }
            for (index, &value_id) in function.params.iter().enumerate() {
                match self.values.get(value_id) {
                    Some(value)
                        if function.signature.params.get(index) == Some(&value.ty)
                            && value.kind
                                == (ValueKind::Parameter {
                                    function: function_id,
                                    index,
                                }) => {}
                    Some(_) => errors.push(VerifyError {
                        function: Some(function_id),
                        block: None,
                        message: format!("parameter {index} has invalid value metadata"),
                    }),
                    None => errors.push(VerifyError {
                        function: Some(function_id),
                        block: None,
                        message: format!("parameter {index} references missing value {value_id}"),
                    }),
                }
            }
            self.verify_value_uses(function_id, function, &mut errors);
            for (block_id, block) in function.blocks.iter().enumerate() {
                if block_id == 0 && !block.params.is_empty() {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "entry block cannot have parameters".into(),
                    });
                }
                for (index, &id) in block.params.iter().enumerate() {
                    let valid = self.values.get(id).is_some_and(|value| {
                        self.types.get(value.ty).is_some()
                            && value.kind
                                == (ValueKind::BlockParameter {
                                    function: function_id,
                                    block: block_id,
                                    index,
                                })
                    });
                    if !valid {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: format!("block parameter {index} has invalid value metadata or type (value {id})"),
                        });
                    }
                }
                if block.terminator.is_none() {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "block has no terminator".into(),
                    });
                }
                for (instruction_index, instruction) in block.instructions.iter().enumerate() {
                    self.verify_instruction(
                        function_id,
                        block_id,
                        instruction_index,
                        instruction,
                        &mut errors,
                    );
                }
                if let Some(term) = &block.terminator {
                    self.verify_terminator(function_id, block_id, function, term, &mut errors);
                }
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    fn verify_value_uses(
        &self,
        function_id: FunctionId,
        function: &Function,
        errors: &mut Vec<VerifyError>,
    ) {
        let count = function.blocks.len();
        if count == 0 {
            errors.push(VerifyError {
                function: Some(function_id),
                block: None,
                message: "function has no entry block".into(),
            });
            return;
        }
        let mut predecessors = vec![Vec::new(); count];
        for (block_id, block) in function.blocks.iter().enumerate() {
            let targets = match &block.terminator {
                Some(Terminator::Jump { target, .. }) => vec![*target],
                Some(Terminator::Branch {
                    then_block,
                    else_block,
                    ..
                }) => vec![*then_block, *else_block],
                Some(Terminator::Unreachable) => Vec::new(),
                _ => Vec::new(),
            };
            for target in targets {
                if target < count {
                    predecessors[target].push(block_id);
                }
            }
        }
        let mut reachable = vec![false; count];
        reachable[0] = true;
        loop {
            let mut changed = false;
            for block in 1..count {
                if !reachable[block] && predecessors[block].iter().any(|&p| reachable[p]) {
                    reachable[block] = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let mut dominators = vec![reachable.clone(); count];
        for block in 0..count {
            if block == 0 || !reachable[block] {
                dominators[block].fill(false);
                dominators[block][block] = true;
            }
        }
        loop {
            let mut changed = false;
            for block in 1..count {
                if !reachable[block] {
                    continue;
                }
                let mut next = reachable.clone();
                for &predecessor in &predecessors[block] {
                    if reachable[predecessor] {
                        for (candidate, present) in next.iter_mut().enumerate() {
                            *present &= dominators[predecessor][candidate];
                        }
                    }
                }
                next[block] = true;
                if next != dominators[block] {
                    dominators[block] = next;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        for (block_id, block) in function.blocks.iter().enumerate() {
            let check = |operand: &Operand, use_index: usize, errors: &mut Vec<VerifyError>| {
                let Operand::Value(id) = operand else {
                    return;
                };
                let valid = self.values.get(*id).is_some_and(|value| match value.kind {
                    ValueKind::Parameter { function, index } => {
                        function == function_id
                            && self.functions[function_id].params.get(index) == Some(id)
                    }
                    ValueKind::BlockParameter {
                        function: owner,
                        block: definition_block,
                        index,
                    } => {
                        owner == function_id
                            && function
                                .blocks
                                .get(definition_block)
                                .and_then(|block| block.params.get(index))
                                == Some(id)
                            && (definition_block == block_id
                                || (reachable[block_id]
                                    && dominators[block_id].get(definition_block) == Some(&true)))
                    }
                    ValueKind::Instruction {
                        function: owner,
                        block: definition_block,
                        index,
                    } => {
                        owner == function_id
                            && function
                                .blocks
                                .get(definition_block)
                                .and_then(|block| block.instructions.get(index))
                                .is_some_and(|instruction| {
                                    instruction_results(instruction).contains(id)
                                })
                            && if definition_block == block_id {
                                index < use_index
                            } else {
                                reachable[block_id]
                                    && dominators[block_id].get(definition_block) == Some(&true)
                            }
                    }
                });
                if !valid {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: format!(
                            "value {id} has no dominating definition in this function"
                        ),
                    });
                }
            };
            for (index, instruction) in block.instructions.iter().enumerate() {
                for operand in instruction_operands(instruction) {
                    check(operand, index, errors);
                }
            }
            match &block.terminator {
                Some(Terminator::Return(Some(value))) => {
                    check(value, block.instructions.len(), errors)
                }
                Some(Terminator::Branch {
                    condition,
                    then_args,
                    else_args,
                    ..
                }) => {
                    check(condition, block.instructions.len(), errors);
                    for operand in then_args.iter().chain(else_args) {
                        check(operand, block.instructions.len(), errors);
                    }
                }
                Some(Terminator::Jump { args, .. }) => {
                    for operand in args {
                        check(operand, block.instructions.len(), errors);
                    }
                }
                _ => {}
            }
        }
    }

    fn verify_instruction(
        &self,
        function_id: FunctionId,
        block_id: BlockId,
        instruction_index: usize,
        instruction: &Instruction,
        errors: &mut Vec<VerifyError>,
    ) {
        let check_operand = |operand: &Operand, expected: TypeId, errors: &mut Vec<VerifyError>| {
            let actual = self.operand_type(operand);
            if actual != Some(expected) {
                errors.push(VerifyError {
                    function: Some(function_id),
                    block: Some(block_id),
                    message: format!(
                        "operand type mismatch: expected {}, got {:?}",
                        self.type_name(expected),
                        actual.map(|id| self.type_name(id))
                    ),
                });
            }
        };
        match instruction {
            Instruction::Add { result, lhs, rhs, .. }
            | Instruction::Sub { result, lhs, rhs, .. }
            | Instruction::Mul { result, lhs, rhs, .. } => {
                check_operand(lhs, self.i32_type(), errors);
                check_operand(rhs, self.i32_type(), errors);
                self.check_result(function_id, block_id, *result, self.i32_type(), errors);
            }
            Instruction::CompareEq { result, lhs, rhs, .. }
            | Instruction::CompareLt { result, lhs, rhs, .. } => {
                check_operand(lhs, self.i32_type(), errors);
                check_operand(rhs, self.i32_type(), errors);
                self.check_result(function_id, block_id, *result, self.bool_type(), errors);
            }
            Instruction::Alloca { result, element, .. } => {
                if *element >= self.types.len() || self.types.get(*element) == Some(&Type::Void) {
                    errors.push(VerifyError { function: Some(function_id), block: Some(block_id), message: "alloca element type is invalid".into() });
                }
                let pointer = self.types.iter().position(|ty| *ty == Type::Pointer(*element));
                if pointer.is_none() {
                    errors.push(VerifyError { function: Some(function_id), block: Some(block_id), message: "alloca requires an interned pointer type".into() });
                } else {
                    self.check_result(function_id, block_id, *result, pointer.unwrap(), errors);
                }
            }
            Instruction::Load {
                result, address, ..
            } => {
                let Some(pointer) = self.operand_type(address).and_then(|id| self.types.get(id))
                else {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "load address must be a pointer".into(),
                    });
                    return;
                };
                let Type::Pointer(element) = pointer else {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "load address must be a pointer".into(),
                    });
                    return;
                };
                self.check_result(function_id, block_id, *result, *element, errors);
            }
            Instruction::Store { address, value, .. } => {
                let Some(pointer) = self.operand_type(address).and_then(|id| self.types.get(id))
                else {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "store address must be a pointer".into(),
                    });
                    return;
                };
                if let Type::Pointer(element) = pointer {
                    check_operand(value, *element, errors);
                } else {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "store address must be a pointer".into(),
                    });
                }
            }
            Instruction::CallBlock {
                result,
                callee,
                args,
                ..
            } => {
                let signature = match self.operand_type(callee).and_then(|ty| self.types.get(ty)) {
                    Some(Type::Block(signature)) => signature,
                    _ => {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: "block call callee must have Block type".into(),
                        });
                        return;
                    }
                };
                if signature.result >= self.types.len()
                    || signature.params.iter().any(|ty| *ty >= self.types.len())
                {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "block call signature references missing type".into(),
                    });
                }
                if args.len() != signature.params.len() {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "block call argument count does not match signature".into(),
                    });
                }
                for (arg, expected) in args.iter().zip(&signature.params) {
                    check_operand(arg, *expected, errors);
                }
                if signature.result == self.void_type() {
                    if result.is_some() {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: "void block call must not have a result".into(),
                        });
                    }
                } else if let Some(result) = result {
                    self.check_result(function_id, block_id, *result, signature.result, errors);
                } else {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "non-void block call must have a result".into(),
                    });
                }
            }
            Instruction::Call {
                result,
                function: callee,
                args,
                ..
            } => {
                let Some(target) = self.functions.get(*callee) else {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: format!("call references missing function {callee}"),
                    });
                    return;
                };
                if args.len() != target.signature.params.len() {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "call argument count does not match callee".into(),
                    });
                }
                for (arg, expected) in args.iter().zip(&target.signature.params) {
                    check_operand(arg, *expected, errors);
                }
                if let Some(result) = result {
                    self.check_result(
                        function_id,
                        block_id,
                        *result,
                        target.signature.result,
                        errors,
                    );
                }
            }
        }
        for value_id in instruction_results(instruction) {
            if let Some(value) = self.values.get(value_id) {
                if value.kind
                    != (ValueKind::Instruction {
                        function: function_id,
                        block: block_id,
                        index: instruction_index,
                    })
                {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: format!(
                            "result value {value_id} has invalid instruction metadata"
                        ),
                    });
                }
            }
        }
    }

    fn verify_terminator(
        &self,
        function_id: FunctionId,
        block_id: BlockId,
        function: &Function,
        term: &Terminator,
        errors: &mut Vec<VerifyError>,
    ) {
        match term {
            Terminator::Return(value) => match value {
                Some(value) => {
                    if self.operand_type(value) != Some(function.signature.result) {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: "return type does not match function result".into(),
                        });
                    }
                }
                None if function.signature.result != self.void_type() => errors.push(VerifyError {
                    function: Some(function_id),
                    block: Some(block_id),
                    message: "non-void function must return a value".into(),
                }),
                None => {}
            },
            Terminator::Branch {
                condition,
                then_block,
                then_args,
                else_block,
                else_args,
            } => {
                if self.operand_type(condition) != Some(self.bool_type()) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "branch condition must be bool".into(),
                    });
                }
                for (target, args) in [(then_block, then_args), (else_block, else_args)] {
                    self.verify_edge(
                        function_id,
                        block_id,
                        function,
                        *target,
                        args,
                        "branch",
                        errors,
                    );
                }
            }
            Terminator::Unreachable => {}
            Terminator::Jump { target, args } => {
                self.verify_edge(
                    function_id,
                    block_id,
                    function,
                    *target,
                    args,
                    "jump",
                    errors,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn verify_edge(
        &self,
        function_id: FunctionId,
        block_id: BlockId,
        function: &Function,
        target: BlockId,
        args: &[Operand],
        kind: &str,
        errors: &mut Vec<VerifyError>,
    ) {
        let mut report = |message| {
            errors.push(VerifyError {
                function: Some(function_id),
                block: Some(block_id),
                message,
            })
        };
        let Some(block) = function.blocks.get(target) else {
            report(format!("{kind} references missing block {target}"));
            return;
        };
        if args.len() != block.params.len() {
            report(format!(
                "edge to block {target} argument count mismatch: expected {}, got {}",
                block.params.len(),
                args.len()
            ));
        }
        for (index, (arg, param)) in args.iter().zip(&block.params).enumerate() {
            let expected = self.values.get(*param).map(|value| value.ty);
            if expected.is_none() || self.operand_type(arg) != expected {
                report(format!(
                    "edge to block {target} argument {index} type mismatch"
                ));
            }
        }
    }

    fn check_result(
        &self,
        function: FunctionId,
        block: BlockId,
        value: ValueId,
        expected: TypeId,
        errors: &mut Vec<VerifyError>,
    ) {
        match self.values.get(value) {
            Some(v) if v.ty == expected => {}
            Some(v) => errors.push(VerifyError {
                function: Some(function),
                block: Some(block),
                message: format!(
                    "result value {value} has type {}, expected {}",
                    self.type_name(v.ty),
                    self.type_name(expected)
                ),
            }),
            None => errors.push(VerifyError {
                function: Some(function),
                block: Some(block),
                message: format!("instruction references missing result value {value}"),
            }),
        }
    }

    pub fn operand_type(&self, operand: &Operand) -> Option<TypeId> {
        match operand {
            Operand::Value(id) => self.values.get(*id).map(|v| v.ty),
            Operand::I32(_) => Some(self.i32_type()),
            Operand::Bool(_) => Some(self.bool_type()),
        }
    }
    fn type_name(&self, id: TypeId) -> String {
        match self.types.get(id) {
            Some(Type::Void) => "void".into(),
            Some(Type::I32) => "i32".into(),
            Some(Type::Bool) => "bool".into(),
            Some(Type::Pointer(inner)) => format!("{}*", self.type_name(*inner)),
            Some(Type::Block(signature)) => {
                let params = signature
                    .params
                    .iter()
                    .map(|param| self.type_name(*param))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("block ({params}) -> {}", self.type_name(signature.result))
            }
            None => format!("type#{id}"),
        }
    }
    fn void_type(&self) -> TypeId {
        self.types
            .iter()
            .position(|t| *t == Type::Void)
            .unwrap_or(usize::MAX)
    }
    fn i32_type(&self) -> TypeId {
        self.types
            .iter()
            .position(|t| *t == Type::I32)
            .unwrap_or(usize::MAX)
    }
    fn bool_type(&self) -> TypeId {
        self.types
            .iter()
            .position(|t| *t == Type::Bool)
            .unwrap_or(usize::MAX)
    }

    pub fn dump(&self) -> String {
        let mut out = String::new();
        writeln!(out, "module {}", self.name).unwrap();
        for (id, function) in self.functions.iter().enumerate() {
            write!(out, "fn @{}#{} (", function.name, id).unwrap();
            for (index, ty) in function.signature.params.iter().enumerate() {
                if index != 0 {
                    out.push_str(", ");
                }
                write!(out, "{} %arg{}", self.type_name(*ty), index).unwrap();
            }
            writeln!(out, ") -> {} {{", self.type_name(function.signature.result)).unwrap();
            for (block_id, block) in function.blocks.iter().enumerate() {
                write!(out, "  bb{} ({})", block_id, block.name).unwrap();
                if !block.params.is_empty() {
                    let params = block
                        .params
                        .iter()
                        .map(|id| format!("%{id}: {}", self.type_name(self.values[*id].ty)))
                        .collect::<Vec<_>>()
                        .join(", ");
                    write!(out, " ({params})").unwrap();
                }
                out.push_str(":\n");
                for instruction in &block.instructions {
                    writeln!(out, "    {}", self.dump_instruction(instruction)).unwrap();
                }
                if let Some(term) = &block.terminator {
                    writeln!(out, "    {}", self.dump_terminator(term)).unwrap();
                }
            }
            out.push_str("}\n");
        }
        out
    }

    fn dump_instruction(&self, instruction: &Instruction) -> String {
        match instruction {
            Instruction::Add { result, lhs, rhs, .. }
            | Instruction::Sub { result, lhs, rhs, .. }
            | Instruction::Mul { result, lhs, rhs, .. } => format!(
                "%{} = {} {}, {}",
                result,
                match instruction { Instruction::Add { .. } => "add", Instruction::Sub { .. } => "sub", _ => "mul" },
                self.dump_operand(lhs),
                self.dump_operand(rhs)
            ),
            Instruction::CompareLt { result, lhs, rhs, .. } => format!(
                "%{} = cmp.slt {}, {}",
                result,
                self.dump_operand(lhs),
                self.dump_operand(rhs)
            ),
            Instruction::CompareEq {
                result, lhs, rhs, ..
            } => format!(
                "%{} = cmp.eq {}, {}",
                result,
                self.dump_operand(lhs),
                self.dump_operand(rhs)
            ),
            Instruction::Alloca { result, element, .. } => format!("%{result} = alloca {}", self.type_name(*element)),
            Instruction::Load {
                result, address, ..
            } => format!("%{} = load {}", result, self.dump_operand(address)),
            Instruction::Store { address, value, .. } => format!(
                "store {}, {}",
                self.dump_operand(address),
                self.dump_operand(value)
            ),
            Instruction::CallBlock {
                result,
                callee,
                args,
                ..
            } => {
                let args = args
                    .iter()
                    .map(|a| self.dump_operand(a))
                    .collect::<Vec<_>>()
                    .join(", ");
                let call = format!("call.block {}({args})", self.dump_operand(callee));
                match result {
                    Some(id) => format!("%{id} = {call}"),
                    None => call,
                }
            }
            Instruction::Call {
                result,
                function,
                args,
                ..
            } => {
                let args = args
                    .iter()
                    .map(|a| self.dump_operand(a))
                    .collect::<Vec<_>>()
                    .join(", ");
                match result {
                    Some(id) => format!(
                        "%{} = call @{}#{}({})",
                        id,
                        self.functions
                            .get(*function)
                            .map(|f| f.name.as_str())
                            .unwrap_or("<missing>"),
                        function,
                        args
                    ),
                    None => format!(
                        "call @{}#{}({})",
                        self.functions
                            .get(*function)
                            .map(|f| f.name.as_str())
                            .unwrap_or("<missing>"),
                        function,
                        args
                    ),
                }
            }
        }
    }
    fn dump_operand(&self, operand: &Operand) -> String {
        match operand {
            Operand::Value(id) => format!("%{id}"),
            Operand::I32(v) => v.to_string(),
            Operand::Bool(v) => v.to_string(),
        }
    }
    fn dump_terminator(&self, term: &Terminator) -> String {
        match term {
            Terminator::Return(v) => format!(
                "return{}",
                v.as_ref()
                    .map(|v| format!(" {}", self.dump_operand(v)))
                    .unwrap_or_default()
            ),
            Terminator::Branch {
                condition,
                then_block,
                then_args,
                else_block,
                else_args,
            } => format!(
                "branch {}, {}, {}",
                self.dump_operand(condition),
                self.dump_edge(*then_block, then_args),
                self.dump_edge(*else_block, else_args)
            ),
            Terminator::Jump { target, args } => format!("jump {}", self.dump_edge(*target, args)),
            Terminator::Unreachable => "unreachable".into(),
        }
    }

    fn dump_edge(&self, target: BlockId, args: &[Operand]) -> String {
        if args.is_empty() {
            format!("bb{target}")
        } else {
            format!(
                "bb{target}({})",
                args.iter()
                    .map(|arg| self.dump_operand(arg))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
    }
}

fn instruction_operands(instruction: &Instruction) -> Vec<&Operand> {
    match instruction {
        Instruction::Add { lhs, rhs, .. }
        | Instruction::Sub { lhs, rhs, .. }
        | Instruction::Mul { lhs, rhs, .. }
        | Instruction::CompareEq { lhs, rhs, .. }
        | Instruction::CompareLt { lhs, rhs, .. } => vec![lhs, rhs],
        Instruction::Alloca { .. } => Vec::new(),
        Instruction::Load { address, .. } => vec![address],
        Instruction::Store { address, value, .. } => vec![address, value],
        Instruction::Call { args, .. } => args.iter().collect(),
        Instruction::CallBlock { callee, args, .. } => {
            let mut operands = Vec::with_capacity(args.len() + 1);
            operands.push(callee);
            operands.extend(args);
            operands
        }
    }
}

fn instruction_results(instruction: &Instruction) -> Vec<ValueId> {
    match instruction {
        Instruction::Add { result, .. }
        | Instruction::Sub { result, .. }
        | Instruction::Mul { result, .. }
        | Instruction::CompareEq { result, .. }
        | Instruction::CompareLt { result, .. }
        | Instruction::Alloca { result, .. }
        | Instruction::Load { result, .. } => vec![*result],
        Instruction::Store { .. } => Vec::new(),
        Instruction::Call { result, .. } | Instruction::CallBlock { result, .. } => {
            result.iter().copied().collect()
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Module {
        let mut module = Module::new("add");
        let i32_ty = module.add_type(Type::I32);
        let mut function = Function {
            name: "add".into(),
            signature: FunctionType {
                params: vec![i32_ty, i32_ty],
                result: i32_ty,
            },
            params: Vec::new(),
            blocks: vec![Block {
                name: "entry".into(),
                params: Vec::new(),
                instructions: Vec::new(),
                terminator: Some(Terminator::Return(Some(Operand::I32(3)))),
                origin: None,
                terminator_origin: None,
            }],
            origin: Some(SourceOrigin::new("add.tuzo", 1, 1)),
        };
        for index in 0..2 {
            function.params.push(module.add_value(Value {
                ty: i32_ty,
                kind: ValueKind::Parameter { function: 0, index },
                origin: Some(SourceOrigin::new("add.tuzo", 1, 5 + index as u32)),
            }));
        }
        module.functions.push(function);
        module
    }

    #[test]
    fn verifies_minimal_function() {
        assert!(sample().verify().is_ok());
    }

    #[test]
    fn rejects_add_with_non_i32_operand() {
        let mut module = sample();
        let bool_ty = module.add_type(Type::Bool);
        module.functions[0].signature.params[0] = bool_ty;
        module.values[0].ty = bool_ty;
        let i32_ty = module.types.iter().position(|ty| *ty == Type::I32).unwrap();
        let result = module.add_value(Value {
            ty: i32_ty,
            kind: ValueKind::Instruction {
                function: 0,
                block: 0,
                index: 0,
            },
            origin: None,
        });
        module.functions[0].blocks[0]
            .instructions
            .push(Instruction::Add {
                result,
                lhs: Operand::Value(0),
                rhs: Operand::Value(1),
                origin: None,
            });
        let messages = module
            .verify()
            .unwrap_err()
            .into_iter()
            .map(|error| error.message)
            .collect::<Vec<_>>();
        assert!(messages
            .iter()
            .any(|message| message.contains("operand type mismatch")));
    }

    #[test]
    fn rejects_duplicate_and_invalid_types() {
        let mut duplicate = sample();
        duplicate.add_type(Type::I32);
        assert!(duplicate
            .verify()
            .unwrap_err()
            .iter()
            .any(|error| error.message.contains("duplicates")));

        let mut invalid_pointer = Module::new("invalid-pointer");
        invalid_pointer.add_type(Type::Void);
        invalid_pointer.add_type(Type::Pointer(0));
        assert!(invalid_pointer
            .verify()
            .unwrap_err()
            .iter()
            .any(|error| error.message.contains("cannot point to void")));
    }

    #[test]
    fn rejects_void_value_parameter_and_invalid_origin() {
        let mut module = sample();
        let void_ty = module.add_type(Type::Void);
        module.values[0].ty = void_ty;
        module.functions[0].origin = Some(SourceOrigin::new("", 0, 0));
        let messages = module
            .verify()
            .unwrap_err()
            .into_iter()
            .map(|error| error.message)
            .collect::<Vec<_>>();
        assert!(messages.iter().any(|message| message.contains("void type")));
        assert!(messages
            .iter()
            .any(|message| message.contains("invalid source origin")));

        let mut void_parameter = sample();
        let void_ty = void_parameter.add_type(Type::Void);
        void_parameter.functions[0].signature.params[0] = void_ty;
        void_parameter.values[0].ty = void_ty;
        let messages = void_parameter
            .verify()
            .unwrap_err()
            .into_iter()
            .map(|error| error.message)
            .collect::<Vec<_>>();
        assert!(messages
            .iter()
            .any(|message| message.contains("void parameters")));
    }

    #[test]
    fn dump_is_stable_and_has_no_addresses() {
        let dump = sample().dump();
        assert_eq!(dump, "module add\nfn @add#0 (i32 %arg0, i32 %arg1) -> i32 {\n  bb0 (entry):\n    return 3\n}\n");
        assert!(!dump.contains("0x"));
    }

    #[test]
    fn instruction_metadata_is_block_local() {
        let mut module = Module::new("blocks");
        let i32_ty = module.add_type(Type::I32);
        let first = module.add_value(Value {
            ty: i32_ty,
            kind: ValueKind::Instruction {
                function: 0,
                block: 0,
                index: 0,
            },
            origin: None,
        });
        let second = module.add_value(Value {
            ty: i32_ty,
            kind: ValueKind::Instruction {
                function: 0,
                block: 1,
                index: 0,
            },
            origin: None,
        });
        module.functions.push(Function {
            name: "blocks".into(),
            signature: FunctionType {
                params: Vec::new(),
                result: i32_ty,
            },
            params: Vec::new(),
            blocks: vec![
                Block {
                    name: "entry".into(),
                    params: Vec::new(),
                    instructions: vec![Instruction::Add {
                        result: first,
                        lhs: Operand::I32(1),
                        rhs: Operand::I32(2),
                        origin: None,
                    }],
                    terminator: Some(Terminator::Jump {
                        target: 1,
                        args: Vec::new(),
                    }),
                    origin: None,
                    terminator_origin: None,
                },
                Block {
                    name: "exit".into(),
                    params: Vec::new(),
                    instructions: vec![Instruction::Add {
                        result: second,
                        lhs: Operand::I32(3),
                        rhs: Operand::I32(4),
                        origin: None,
                    }],
                    terminator: Some(Terminator::Return(Some(Operand::Value(second)))),
                    origin: None,
                    terminator_origin: None,
                },
            ],
            origin: None,
        });
        assert!(module.verify().is_ok());
    }

    #[test]
    fn rejects_orphan_and_duplicate_definitions() {
        let mut module = sample();
        module.add_value(Value {
            ty: 0,
            kind: ValueKind::Parameter {
                function: 0,
                index: 2,
            },
            origin: None,
        });
        assert!(module
            .verify()
            .unwrap_err()
            .iter()
            .any(|error| error.message.contains("got 0")));
        module.functions[0].params.push(2);
        module.functions[0].signature.params.push(0);
        assert!(module.verify().is_ok());
        module.functions[0].params.push(2);
        assert!(module
            .verify()
            .unwrap_err()
            .iter()
            .any(|error| error.message.contains("got 2")));
    }

    #[test]
    fn rejects_use_before_definition_in_same_block() {
        let mut module = sample();
        let value = module.add_value(Value {
            ty: 0,
            kind: ValueKind::Instruction {
                function: 0,
                block: 0,
                index: 0,
            },
            origin: None,
        });
        module.functions[0].blocks[0]
            .instructions
            .push(Instruction::Add {
                result: value,
                lhs: Operand::Value(value),
                rhs: Operand::I32(1),
                origin: None,
            });
        assert!(module
            .verify()
            .unwrap_err()
            .iter()
            .any(|error| error.message.contains("dominating definition")));
    }

    #[test]
    fn rejects_missing_terminator() {
        let mut module = sample();
        module.functions[0].blocks[0].terminator = None;
        let errors = module.verify().unwrap_err();
        assert!(errors
            .iter()
            .any(|error| error.message == "block has no terminator"));
    }

    fn block_call_module() -> Module {
        let mut module = Module::new("block-call");
        let i32_ty = module.add_type(Type::I32);
        let block_ty = module.add_type(Type::Block(FunctionType {
            params: vec![i32_ty],
            result: i32_ty,
        }));
        let callee = module.add_value(Value {
            ty: block_ty,
            kind: ValueKind::Parameter {
                function: 0,
                index: 0,
            },
            origin: None,
        });
        let argument = module.add_value(Value {
            ty: i32_ty,
            kind: ValueKind::Parameter {
                function: 0,
                index: 1,
            },
            origin: None,
        });
        let result = module.add_value(Value {
            ty: i32_ty,
            kind: ValueKind::Instruction {
                function: 0,
                block: 0,
                index: 0,
            },
            origin: None,
        });
        module.functions.push(Function {
            name: "invoke".into(),
            signature: FunctionType {
                params: vec![block_ty, i32_ty],
                result: i32_ty,
            },
            params: vec![callee, argument],
            blocks: vec![Block {
                name: "entry".into(),
                params: Vec::new(),
                instructions: vec![Instruction::CallBlock {
                    result: Some(result),
                    callee: Operand::Value(callee),
                    args: vec![Operand::Value(argument)],
                    origin: None,
                }],
                terminator: Some(Terminator::Return(Some(Operand::Value(result)))),
                origin: None,
                terminator_origin: None,
            }],
            origin: None,
        });
        module
    }

    #[test]
    fn verifies_legal_block_call() {
        let module = block_call_module();
        assert!(module.verify().is_ok());
        assert!(module.dump().contains("call.block %0(%1)"));
    }

    #[test]
    fn rejects_block_call_with_wrong_arity() {
        let mut module = block_call_module();
        if let Instruction::CallBlock { args, .. } =
            &mut module.functions[0].blocks[0].instructions[0]
        {
            args.clear();
        }
        assert!(module
            .verify()
            .unwrap_err()
            .iter()
            .any(|error| error.message.contains("block call argument count")));
    }

    #[test]
    fn rejects_non_block_call_callee() {
        let mut module = block_call_module();
        module.values[0].ty = 0;
        assert!(module
            .verify()
            .unwrap_err()
            .iter()
            .any(|error| error.message.contains("callee must have Block type")));
    }
}
