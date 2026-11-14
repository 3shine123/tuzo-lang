use std::collections::HashMap;

use tuzo_ast::{AstDecl, AstDeclData, AstExpr, AstExprData, AstStmt, AstStmtData, AstType};
use tuzo_cst::{CstParam, TypePrim};
use tuir::{
    Block, Function, FunctionType, Instruction, Module, Operand, SourceOrigin, Terminator, Type,
    Value, ValueKind,
};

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

        let Some(return_expr) = single_return(body) else {
            self.error(
                body.line,
                body.col,
                "TUIR slice supports only a single return statement",
            );
            return;
        };
        let Some(value) = self.build_expr(function_id, &mut function, return_expr, &names) else {
            return;
        };
        function.blocks[0].terminator = Some(Terminator::Return(Some(value)));
        function.blocks[0].terminator_origin = Some(SourceOrigin::new(
            &self.filename,
            return_expr.line as u32,
            return_expr.col as u32,
        ));
        self.module.functions.push(function);
    }

    fn build_expr(
        &mut self,
        function_id: usize,
        function: &mut Function,
        expr: &AstExpr,
        names: &HashMap<String, tuir::ValueId>,
    ) -> Option<Operand> {
        match &expr.data {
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
                names.get(name).copied().map(Operand::Value).or_else(|| {
                    self.error(expr.line, expr.col, format!("unknown parameter `{name}`"));
                    None
                })
            }
            AstExprData::Paren(inner) => self.build_expr(function_id, function, inner, names),
            AstExprData::FuncCall {
                name,
                callee,
                args,
                ..
            } => {
                let callee = if let Some(callee) = callee {
                    self.build_expr(function_id, function, callee, names)?
                } else {
                    names.get(name).copied().map(Operand::Value).or_else(|| {
                        self.error(expr.line, expr.col, format!("unknown block parameter `{name}`"));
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
                    operands.push(self.build_expr(function_id, function, arg, names)?);
                }
                if self.module.types.get(signature.result) == Some(&Type::Void) {
                    self.error(
                        expr.line,
                        expr.col,
                        "void Block calls are outside the expression-only TUIR slice",
                    );
                    return None;
                }
                let result = self.module.add_value(Value {
                    ty: signature.result,
                    kind: ValueKind::Instruction {
                        function: function_id,
                        block: 0,
                        index: function.blocks[0].instructions.len(),
                    },
                    origin: Some(SourceOrigin::new(
                        &self.filename,
                        expr.line as u32,
                        expr.col as u32,
                    )),
                });
                function.blocks[0].instructions.push(Instruction::CallBlock {
                    result: Some(result),
                    callee,
                    args: operands,
                    origin: Some(SourceOrigin::new(
                        &self.filename,
                        expr.line as u32,
                        expr.col as u32,
                    )),
                });
                Some(Operand::Value(result))
            }
            AstExprData::Binary { op: 4, left, right } => {
                let lhs = self.build_expr(function_id, function, left, names)?;
                let rhs = self.build_expr(function_id, function, right, names)?;
                let result = self.module.add_value(Value {
                    ty: 1,
                    kind: ValueKind::Instruction {
                        function: function_id,
                        block: 0,
                        index: function.blocks[0].instructions.len(),
                    },
                    origin: Some(SourceOrigin::new(
                        &self.filename,
                        expr.line as u32,
                        expr.col as u32,
                    )),
                });
                function.blocks[0].instructions.push(Instruction::Add {
                    result,
                    lhs,
                    rhs,
                    origin: Some(SourceOrigin::new(
                        &self.filename,
                        expr.line as u32,
                        expr.col as u32,
                    )),
                });
                Some(Operand::Value(result))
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
                self.error(line, col, "variadic Block signatures are outside the TUIR slice");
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
            self.error(line, col, "pointer, array, and function types are outside the TUIR slice");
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
    let mut result = Vec::new();
    while let Some(current) = param {
        if let Some(ref ty) = current.par_type {
            result.push((AstType::from_cst_type(ty), current.name.clone()));
        }
        param = current.next.as_deref();
    }
    result
}

fn single_return(stmt: &AstStmt) -> Option<&AstExpr> {
    match &stmt.data {
        AstStmtData::Return(expr) => expr.as_deref(),
        AstStmtData::Compound(stmts) if stmts.len() == 1 => single_return(&stmts[0]),
        AstStmtData::Attributed {
            statement: Some(inner),
            ..
        } => single_return(inner),
        _ => None,
    }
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
            data: AstStmtData::Return(Some(Box::new(expr(AstExprData::Bool(true), 7, 11)))),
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
