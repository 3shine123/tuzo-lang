use std::collections::HashMap;

use tuir::{
    Block, Function, FunctionType, Instruction, Module, Operand, SourceOrigin, Terminator, Type,
    Value, ValueKind,
};
use tuzo_ast::{AstDecl, AstDeclData, AstExpr, AstExprData, AstStmt, AstStmtData, AstType};
use tuzo_cst::{CstParam, TypePrim};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildError {
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl std::fmt::Display for BuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}:{}:{}: {}",
            self.file, self.line, self.column, self.message
        )
    }
}

pub fn build_module(unit: &tuzo_ast::AstUnit) -> Result<Module, Vec<BuildError>> {
    let mut builder = Builder {
        module: Module::new(&unit.filename),
        filename: unit.filename.clone(),
        errors: Vec::new(),
        typedefs: HashMap::new(),
        current_block: 0,
    };
    builder.module.add_type(Type::Void);
    builder.module.add_type(Type::I32);
    builder.module.add_type(Type::Bool);

    for decl in &unit.decls {
        if let AstDeclData::Typedef {
            aliased_type: Some(ty),
            ..
        } = &decl.data
        {
            if let Some(name) = &decl.name {
                builder.typedefs.insert(name.clone(), (**ty).clone());
            }
        }
    }

    for decl in &unit.decls {
        if matches!(decl.data, AstDeclData::Function { body: Some(_), .. }) {
            builder.build_function(decl);
        }
    }

    if builder.errors.is_empty() {
        builder.module.verify().map_err(|errors| {
            errors
                .into_iter()
                .map(|error| BuildError {
                    file: unit.filename.clone(),
                    line: 0,
                    column: 0,
                    message: error.to_string(),
                })
                .collect::<Vec<_>>()
        })?;
        Ok(builder.module)
    } else {
        Err(builder.errors)
    }
}

struct Builder {
    module: Module,
    filename: String,
    errors: Vec<BuildError>,
    typedefs: HashMap<String, AstType>,
    current_block: usize,
}

impl Builder {
    fn build_function(&mut self, decl: &AstDecl) {
        let AstDeclData::Function {
            return_type,
            params,
            body: Some(body),
            ..
        } = &decl.data
        else {
            return;
        };
        let function_id = self.module.functions.len();
        let Some(result_ty) = self.type_id(return_type.as_deref(), decl.line, decl.col) else {
            return;
        };
        let params = collect_params(params.as_deref());
        let mut param_types = Vec::with_capacity(params.len());
        let mut parameter_values = Vec::with_capacity(params.len());
        let mut names = HashMap::new();
        for (index, (ty, name)) in params.iter().enumerate() {
            let Some(ty_id) = self.type_id(Some(ty), decl.line, decl.col) else {
                return;
            };
            param_types.push(ty_id);
            let value_id = self.module.add_value(Value {
                ty: ty_id,
                kind: ValueKind::Parameter {
                    function: function_id,
                    index,
                },
                origin: Some(SourceOrigin::new(
                    &self.filename,
                    decl.line as u32,
                    decl.col as u32,
                )),
            });
            parameter_values.push(value_id);
            if let Some(name) = name {
                names.insert(name.clone(), value_id);
            }
        }

        let name = decl.name.clone().unwrap_or_else(|| "<anonymous>".into());
        let mut function = Function {
            name,
            signature: FunctionType {
                params: param_types,
                result: result_ty,
            },
            params: parameter_values,
            blocks: vec![Block {
                name: "entry".into(),
                params: Vec::new(),
                instructions: Vec::new(),
                terminator: None,
                origin: Some(SourceOrigin::new(
                    &self.filename,
                    body.line as u32,
                    body.col as u32,
                )),
                terminator_origin: None,
            }],
            origin: Some(SourceOrigin::new(
                &self.filename,
                decl.line as u32,
                decl.col as u32,
            )),
        };

        let mut locals = HashMap::new();
        self.current_block = 0;
        if !self.build_stmt(function_id, &mut function, 0, body, &mut names, &mut locals) {
            return;
        }
        if function
            .blocks
            .iter()
            .any(|block| block.terminator.is_none())
        {
            let block = function.blocks.len() - 1;
            self.error(
                body.line,
                body.col,
                format!("unterminated TUIR block {block}"),
            );
            return;
        }
        self.module.functions.push(function);
    }

    fn origin(&self, line: usize, column: usize) -> SourceOrigin {
        SourceOrigin::new(&self.filename, line as u32, column as u32)
    }

    fn new_block(&self, name: &str, line: usize, column: usize) -> Block {
        Block {
            name: name.into(),
            params: Vec::new(),
            instructions: Vec::new(),
            terminator: None,
            origin: Some(self.origin(line, column)),
            terminator_origin: None,
        }
    }

    fn build_stmt(
        &mut self,
        function_id: usize,
        function: &mut Function,
        mut block_id: usize,
        stmt: &AstStmt,
        names: &mut HashMap<String, tuir::ValueId>,
        locals: &mut HashMap<String, (Operand, usize)>,
    ) -> bool {
        match &stmt.data {
            AstStmtData::Compound(stmts) => {
                let mut scope_names = names.clone();
                let mut scope_locals = locals.clone();
                for child in stmts {
                    if function.blocks[self.current_block].terminator.is_some() {
                        break;
                    }
                    if !self.build_stmt(
                        function_id,
                        function,
                        block_id,
                        child,
                        &mut scope_names,
                        &mut scope_locals,
                    ) {
                        return false;
                    }
                    block_id = self.current_block;
                }
                true
            }
            AstStmtData::Attributed {
                statement: Some(inner),
                ..
            } => self.build_stmt(function_id, function, block_id, inner, names, locals),
            AstStmtData::Return(value) => {
                let block_id = self.current_block;
                let operand = if let Some(value) = value {
                    match self.build_expr(function_id, function, value, names, locals) {
                        Some(value) => Some(value),
                        None => return false,
                    }
                } else {
                    None
                };
                function.blocks[block_id].terminator = Some(Terminator::Return(operand));
                function.blocks[block_id].terminator_origin =
                    Some(self.origin(stmt.line, stmt.col));
                true
            }
            AstStmtData::Decl(decl) => {
                let AstDeclData::Variable { var_type, init, .. } = &decl.data else {
                    self.error(
                        decl.line,
                        decl.col,
                        "only scalar local variables are supported in this TUIR slice",
                    );
                    return false;
                };
                let Some(name) = decl.name.as_deref() else {
                    self.error(decl.line, decl.col, "local variable requires a name");
                    return false;
                };
                self.current_block = block_id;
                let Some(ty) = self.type_id(var_type.as_deref(), decl.line, decl.col) else {
                    return false;
                };
                let Some(Type::I32 | Type::Bool) = self.module.types.get(ty) else {
                    self.error(
                        decl.line,
                        decl.col,
                        "only i32 and bool locals are supported",
                    );
                    return false;
                };
                let pointer_ty = Type::Pointer(ty);
                let ptr = if let Some(existing) = self
                    .module
                    .types
                    .iter()
                    .position(|candidate| *candidate == pointer_ty)
                {
                    existing
                } else {
                    self.module.add_type(pointer_ty)
                };
                let address = self.module.add_value(Value {
                    ty: ptr,
                    kind: ValueKind::Instruction {
                        function: function_id,
                        block: block_id,
                        index: function.blocks[block_id].instructions.len(),
                    },
                    origin: Some(self.origin(decl.line, decl.col)),
                });
                function.blocks[block_id]
                    .instructions
                    .push(Instruction::Alloca {
                        result: address,
                        element: ty,
                        origin: Some(self.origin(decl.line, decl.col)),
                    });
                let address = Operand::Value(address);
                if let Some(init) = init {
                    let Some(value) = self.build_expr(function_id, function, init, names, locals)
                    else {
                        return false;
                    };
                    function.blocks[block_id]
                        .instructions
                        .push(Instruction::Store {
                            address: address.clone(),
                            value,
                            origin: Some(self.origin(init.line, init.col)),
                        });
                }
                names.remove(name);
                locals.insert(name.to_string(), (address, ty));
                true
            }
            AstStmtData::Expr(expr) => self
                .build_expr(function_id, function, expr, names, locals)
                .is_some(),
            AstStmtData::If { cond, then, else_ } => {
                let Some(condition) = self.build_expr(function_id, function, cond, names, locals)
                else {
                    return false;
                };
                if self.module.operand_type(&condition) != Some(2) {
                    self.error(
                        cond.line,
                        cond.col,
                        "TUIR branch condition must be an explicitly boolean value",
                    );
                    return false;
                }
                let then_block = function.blocks.len();
                function
                    .blocks
                    .push(self.new_block("if.then", stmt.line, stmt.col));
                let else_block = then_block + 1;
                function
                    .blocks
                    .push(self.new_block("if.else", stmt.line, stmt.col));
                let source_block = self.current_block;
                function.blocks[source_block].terminator = Some(Terminator::Branch {
                    condition,
                    then_block,
                    then_args: Vec::new(),
                    else_block,
                    else_args: Vec::new(),
                });
                function.blocks[source_block].terminator_origin =
                    Some(self.origin(cond.line, cond.col));
                let mut then_names = names.clone();
                let mut then_locals = locals.clone();
                self.current_block = then_block;
                if !self.build_stmt(
                    function_id,
                    function,
                    then_block,
                    then,
                    &mut then_names,
                    &mut then_locals,
                ) {
                    return false;
                }
                let then_end = self.current_block;
                let then_reaches_merge = function.blocks[then_end].terminator.is_none();
                let mut else_names = names.clone();
                let mut else_locals = locals.clone();
                self.current_block = else_block;
                if let Some(else_) = else_ {
                    if !self.build_stmt(
                        function_id,
                        function,
                        else_block,
                        else_,
                        &mut else_names,
                        &mut else_locals,
                    ) {
                        return false;
                    }
                }
                let else_end = self.current_block;
                let else_reaches_merge = function.blocks[else_end].terminator.is_none();
                if !then_reaches_merge && !else_reaches_merge {
                    self.current_block = else_end;
                    return true;
                }
                let merge_block = function.blocks.len();
                function
                    .blocks
                    .push(self.new_block("if.end", stmt.line, stmt.col));
                if then_reaches_merge {
                    function.blocks[then_end].terminator = Some(Terminator::Jump {
                        target: merge_block,
                        args: Vec::new(),
                    });
                }
                if else_reaches_merge {
                    function.blocks[else_end].terminator = Some(Terminator::Jump {
                        target: merge_block,
                        args: Vec::new(),
                    });
                }
                self.current_block = merge_block;
                true
            }
            _ => {
                self.error(
                    stmt.line,
                    stmt.col,
                    "statement is outside the current TUIR builder slice",
                );
                false
            }
        }
    }

    fn build_expr(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
        locals: &HashMap<String, (Operand, usize)>,
    ) -> Option<Operand> {
        match &expr.data {
            AstExprData::Bool(value) => Some(Operand::Bool(*value)),
            AstExprData::Int(value) => i32::try_from(*value).ok().map_or_else(
                || {
                    self.error(
                        expr.line,
                        expr.col,
                        "integer constant is outside the TUIR i32 slice",
                    );
                    None
                },
                |value| Some(Operand::I32(value)),
            ),
            AstExprData::VarRef { name, .. } => {
                if let Some(value) = names.get(name) {
                    return Some(Operand::Value(*value));
                }
                if let Some((address, ty)) = locals.get(name) {
                    let block = self.current_block;
                    let index = function.blocks[block].instructions.len();
                    let result = self.module.add_value(Value {
                        ty: *ty,
                        kind: ValueKind::Instruction {
                            function: function_id,
                            block,
                            index,
                        },
                        origin: Some(self.origin(expr.line, expr.col)),
                    });
                    function.blocks[block].instructions.push(Instruction::Load {
                        result,
                        address: address.clone(),
                        origin: Some(self.origin(expr.line, expr.col)),
                    });
                    return Some(Operand::Value(result));
                }
                if name == "true" || name == "false" {
                    return Some(Operand::Bool(name == "true"));
                }
                self.error(expr.line, expr.col, format!("unknown TUIR value `{name}`"));
                None
            }
            AstExprData::Paren(inner) => {
                self.build_expr(function_id, function, inner, names, locals)
            }
            AstExprData::FuncCall {
                name, callee, args, ..
            } => {
                let callee = if let Some(callee) = callee {
                    self.build_expr(function_id, function, callee, names, locals)?
                } else {
                    names.get(name).copied().map(Operand::Value).or_else(|| {
                        self.error(
                            expr.line,
                            expr.col,
                            format!("unknown block parameter `{name}`"),
                        );
                        None
                    })?
                };
                let callee_ty = match callee {
                    Operand::Value(value) => self.module.values[value].ty,
                    _ => {
                        self.error(expr.line, expr.col, "block callee must be a value");
                        return None;
                    }
                };
                let signature = match self.module.types.get(callee_ty) {
                    Some(Type::Block(signature)) => signature.clone(),
                    _ => {
                        self.error(expr.line, expr.col, "called value is not a Block");
                        return None;
                    }
                };
                if signature.params.len() != args.len() {
                    self.error(
                        expr.line,
                        expr.col,
                        format!(
                            "Block call expects {} arguments, got {}",
                            signature.params.len(),
                            args.len()
                        ),
                    );
                    return None;
                }
                let mut operands = Vec::with_capacity(args.len());
                for arg in args {
                    operands.push(self.build_expr(function_id, function, arg, names, locals)?);
                }
                if self.module.types.get(signature.result) == Some(&Type::Void) {
                    self.error(
                        expr.line,
                        expr.col,
                        "void Block calls are outside the expression-only TUIR slice",
                    );
                    return None;
                }
                let block = self.current_block;
                let index = function.blocks[block].instructions.len();
                let origin = Some(self.origin(expr.line, expr.col));
                let result = self.module.add_value(Value {
                    ty: signature.result,
                    kind: ValueKind::Instruction {
                        function: function_id,
                        block,
                        index,
                    },
                    origin: origin.clone(),
                });
                function.blocks[block]
                    .instructions
                    .push(Instruction::CallBlock {
                        result: Some(result),
                        callee,
                        args: operands,
                        origin,
                    });
                Some(Operand::Value(result))
            }
            AstExprData::Binary { op, left, right } if matches!(op, 4 | 5 | 8 | 12) => {
                let lhs = self.build_expr(function_id, function, left, names, locals)?;
                let rhs = self.build_expr(function_id, function, right, names, locals)?;
                let comparison = matches!(op, 8 | 12);
                let result_ty = if comparison { 2 } else { 1 };
                if self.module.operand_type(&lhs) != Some(1)
                    || self.module.operand_type(&rhs) != Some(1)
                {
                    self.error(
                        expr.line,
                        expr.col,
                        "TUIR scalar operation requires exact i32 operands",
                    );
                    return None;
                }
                let block = self.current_block;
                let index = function.blocks[block].instructions.len();
                let origin = Some(self.origin(expr.line, expr.col));
                let result = self.module.add_value(Value {
                    ty: result_ty,
                    kind: ValueKind::Instruction {
                        function: function_id,
                        block,
                        index,
                    },
                    origin: origin.clone(),
                });
                let instruction = match op {
                    4 => Instruction::Add {
                        result,
                        lhs,
                        rhs,
                        origin,
                    },
                    5 => Instruction::Sub {
                        result,
                        lhs,
                        rhs,
                        origin,
                    },
                    8 => Instruction::CompareLt {
                        result,
                        lhs,
                        rhs,
                        origin,
                    },
                    _ => Instruction::CompareEq {
                        result,
                        lhs,
                        rhs,
                        origin,
                    },
                };
                function.blocks[block].instructions.push(instruction);
                Some(Operand::Value(result))
            }
            AstExprData::Assign { target, value } => {
                let AstExprData::VarRef { name, .. } = &target.data else {
                    self.error(
                        expr.line,
                        expr.col,
                        "only local scalar assignment is supported",
                    );
                    return None;
                };
                let Some((address, ty)) = locals.get(name) else {
                    self.error(expr.line, expr.col, format!("unknown local `{name}`"));
                    return None;
                };
                let address = address.clone();
                let ty = *ty;
                let value = self.build_expr(function_id, function, value, names, locals)?;
                if self.module.operand_type(&value) != Some(ty) {
                    self.error(
                        expr.line,
                        expr.col,
                        "assignment type does not match local type",
                    );
                    return None;
                }
                let block = self.current_block;
                function.blocks[block]
                    .instructions
                    .push(Instruction::Store {
                        address,
                        value: value.clone(),
                        origin: Some(self.origin(expr.line, expr.col)),
                    });
                Some(value)
            }
            _ => {
                self.error(
                    expr.line,
                    expr.col,
                    "expression is outside the TUIR minimum slice",
                );
                None
            }
        }
    }

    fn type_id(&mut self, ty: Option<&AstType>, line: usize, col: usize) -> Option<usize> {
        let Some(ty) = ty else {
            self.error(line, col, "missing type is outside the TUIR minimum slice");
            return None;
        };
        if ty.prim == TypePrim::Named && !ty.is_pointer {
            if let Some(name) = &ty.name {
                if let Some(alias) = self.typedefs.get(name).cloned() {
                    return self.type_id(Some(&alias), line, col);
                }
            }
        }
        if ty.is_block {
            if ty.is_variadic {
                self.error(
                    line,
                    col,
                    "variadic Block signatures are outside the TUIR slice",
                );
                return None;
            }
            let mut params = Vec::new();
            let mut param = ty.block_params.as_deref();
            while let Some(current) = param {
                params.push(self.type_id(Some(current), line, col)?);
                param = current.next.as_deref();
            }
            let Some(result) = self.type_id(ty.subtype.as_deref(), line, col) else {
                return None;
            };
            let block_type = Type::Block(FunctionType { params, result });
            if let Some(id) = self
                .module
                .types
                .iter()
                .position(|candidate| *candidate == block_type)
            {
                return Some(id);
            }
            return Some(self.module.add_type(block_type));
        }
        if ty.is_pointer || ty.is_array || ty.is_fn_ptr || ty.is_function_type {
            self.error(
                line,
                col,
                "pointer, array, and function types are outside the TUIR slice",
            );
            return None;
        }
        match ty.prim {
            TypePrim::Void => Some(0),
            TypePrim::Int => Some(1),
            TypePrim::Bool => Some(2),
            _ => {
                self.error(line, col, "type is outside the TUIR minimum slice");
                None
            }
        }
    }

    fn error(&mut self, line: usize, column: usize, message: impl Into<String>) {
        self.errors.push(BuildError {
            file: self.filename.clone(),
            line,
            column,
            message: message.into(),
        });
    }
}

fn collect_params(mut param: Option<&CstParam>) -> Vec<(AstType, Option<String>)> {
    if let Some(single) = param {
        if single.next.is_none()
            && single.name.is_none()
            && single
                .par_type
                .as_ref()
                .is_some_and(|ty| ty.prim == TypePrim::Void && !ty.is_pointer && !ty.is_block)
        {
            return Vec::new();
        }
    }
    let mut result = Vec::new();
    while let Some(current) = param {
        if let Some(ref ty) = current.par_type {
            result.push((AstType::from_cst_type(ty), current.name.clone()));
        }
        param = current.next.as_deref();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn int_type() -> AstType {
        AstType::new(TypePrim::Int)
    }

    fn expr(data: AstExprData, line: usize, col: usize) -> AstExpr {
        AstExpr {
            kind: match data {
                AstExprData::Int(_) => tuzo_ast::AstExprKind::Int,
                AstExprData::VarRef { .. } => tuzo_ast::AstExprKind::VarRef,
                AstExprData::Binary { .. } => tuzo_ast::AstExprKind::Binary,
                AstExprData::Bool(_) => tuzo_ast::AstExprKind::Bool,
                _ => tuzo_ast::AstExprKind::Paren,
            },
            expr_type: Some(Box::new(int_type())),
            line,
            col,
            end_line: line,
            end_col: col + 1,
            data,
        }
    }

    fn bool_param(name: &str, line: usize, col: usize) -> AstExpr {
        let mut expr = expr(
            AstExprData::VarRef {
                sym: None,
                name: name.into(),
            },
            line,
            col,
        );
        expr.expr_type = Some(Box::new(AstType::new(TypePrim::Bool)));
        expr
    }

    fn minimal_unit_with_bool_param(body: AstStmt) -> tuzo_ast::AstUnit {
        let mut unit = minimal_unit(body);
        let AstDeclData::Function { params, .. } = &mut unit.decls[0].data else {
            unreachable!()
        };
        *params = Some(Box::new(CstParam {
            par_type: Some(Box::new(AstType::new(TypePrim::Bool).to_cst_type())),
            name: Some("condition".into()),
            external_name: None,
            next: None,
            attributes: Vec::new(),
            std_attributes: Vec::new(),
        }));
        unit
    }

    fn return_stmt(value: AstExpr, line: usize) -> AstStmt {
        AstStmt {
            kind: tuzo_ast::AstStmtKind::Return,
            line,
            col: 1,
            end_line: line,
            end_col: 8,
            data: AstStmtData::Return(Some(Box::new(value))),
        }
    }

    fn if_stmt(cond: AstExpr, then: AstStmt, else_: Option<AstStmt>, line: usize) -> AstStmt {
        AstStmt {
            kind: tuzo_ast::AstStmtKind::If,
            line,
            col: 1,
            end_line: line,
            end_col: 12,
            data: AstStmtData::If {
                cond: Box::new(cond),
                then: Box::new(then),
                else_: else_.map(Box::new),
            },
        }
    }

    #[test]
    fn builds_nested_if_with_two_terminating_branches() {
        let nested = if_stmt(
            bool_param("condition", 3, 5),
            return_stmt(expr(AstExprData::Int(1), 4, 12), 4),
            Some(return_stmt(expr(AstExprData::Int(2), 5, 12), 5)),
            3,
        );
        let body = AstStmt {
            kind: tuzo_ast::AstStmtKind::Compound,
            line: 1,
            col: 1,
            end_line: 6,
            end_col: 2,
            data: AstStmtData::Compound(vec![
                if_stmt(
                    bool_param("condition", 2, 5),
                    nested,
                    Some(return_stmt(expr(AstExprData::Int(3), 6, 12), 6)),
                    2,
                ),
                return_stmt(expr(AstExprData::Int(4), 7, 12), 7),
            ]),
        };
        let module = build_module(&minimal_unit_with_bool_param(body)).unwrap();
        assert!(module.verify().is_ok());
        let function = &module.functions[0];
        assert_eq!(function.blocks.len(), 5);
        assert!(function
            .blocks
            .iter()
            .all(|block| block.terminator.is_some()));
        assert!(function
            .blocks
            .iter()
            .all(|block| block.name != "if.unreachable"));
    }

    #[test]
    fn builds_int_add_function() {
        let add = expr(
            AstExprData::Binary {
                op: 4,
                left: Box::new(expr(
                    AstExprData::VarRef {
                        sym: None,
                        name: "a".into(),
                    },
                    2,
                    10,
                )),
                right: Box::new(expr(
                    AstExprData::VarRef {
                        sym: None,
                        name: "b".into(),
                    },
                    2,
                    14,
                )),
            },
            2,
            10,
        );
        let body = AstStmt {
            kind: tuzo_ast::AstStmtKind::Return,
            line: 2,
            col: 3,
            end_line: 2,
            end_col: 16,
            data: AstStmtData::Return(Some(Box::new(add))),
        };
        let mut first = CstParam {
            par_type: Some(Box::new(int_type().to_cst_type())),
            name: Some("a".into()),
            external_name: None,
            next: None,
            attributes: Vec::new(),
            std_attributes: Vec::new(),
        };
        first.next = Some(Box::new(CstParam {
            par_type: Some(Box::new(int_type().to_cst_type())),
            name: Some("b".into()),
            external_name: None,
            next: None,
            attributes: Vec::new(),
            std_attributes: Vec::new(),
        }));
        let unit = tuzo_ast::AstUnit {
            decls: vec![AstDecl {
                kind: tuzo_ast::AstDeclKind::Function,
                name: Some("add".into()),
                line: 1,
                col: 1,
                end_line: 2,
                end_col: 16,
                attributes: Vec::new(),
                std_attributes: Vec::new(),
                data: AstDeclData::Function {
                    func_sym: None,
                    return_type: Some(Box::new(int_type())),
                    params: Some(Box::new(first)),
                    body: Some(Box::new(body)),
                    has_variadic: false,
                    is_static: false,
                    name_line: 1,
                    name_col: 5,
                    throws: None,
                    async_marker: false,
                },
            }],
            filename: "add.tuzo".into(),
            namespaces: Vec::new(),
            usings: Vec::new(),
        };
        let module = build_module(&unit).unwrap();
        assert_eq!(module.dump(), "module add.tuzo\nfn @add#0 (i32 %arg0, i32 %arg1) -> i32 {\n  bb0 (entry):\n    %2 = add %0, %1\n    return %2\n}\n");
        assert!(module.verify().is_ok());
    }

    #[test]
    fn rejects_unsupported_expression_with_origin() {
        let body = AstStmt {
            kind: tuzo_ast::AstStmtKind::Return,
            line: 7,
            col: 4,
            end_line: 7,
            end_col: 10,
            data: AstStmtData::Return(Some(Box::new(expr(AstExprData::Float(1.0), 7, 11)))),
        };
        let unit = minimal_unit(body);
        let errors = build_module(&unit).unwrap_err();
        assert_eq!(errors[0].line, 7);
        assert!(errors[0].message.contains("outside the TUIR minimum slice"));
    }

    fn minimal_unit(body: AstStmt) -> tuzo_ast::AstUnit {
        tuzo_ast::AstUnit {
            decls: vec![AstDecl {
                kind: tuzo_ast::AstDeclKind::Function,
                name: Some("f".into()),
                line: 1,
                col: 1,
                end_line: 1,
                end_col: 1,
                attributes: Vec::new(),
                std_attributes: Vec::new(),
                data: AstDeclData::Function {
                    func_sym: None,
                    return_type: Some(Box::new(int_type())),
                    params: None,
                    body: Some(Box::new(body)),
                    has_variadic: false,
                    is_static: false,
                    name_line: 1,
                    name_col: 1,
                    throws: None,
                    async_marker: false,
                },
            }],
            filename: "test.tuzo".into(),
            namespaces: Vec::new(),
            usings: Vec::new(),
        }
    }
}
