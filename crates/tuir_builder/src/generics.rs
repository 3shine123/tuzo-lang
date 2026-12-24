use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;

use ast::{
    AstDecl, AstDeclData, AstDesignator, AstExpr, AstExprData, AstPattern, AstStmt, AstStmtData,
    AstType, AstUnit,
};
use cst::{CstParam, SourceMap, TypePrim};

use crate::{BuildError, ObjectOptions};

pub(super) fn specialize(
    unit: &AstUnit,
    options: &ObjectOptions,
    source_map: &SourceMap,
) -> Result<Option<(AstUnit, ObjectOptions)>, Vec<BuildError>> {
    specialize_with_demands(unit, options, source_map, &mut BTreeMap::new())
}

/// Close the set of concrete generic demands across separately analyzed TUs.
/// Each TU retains its own declarations, source origins, and implementation owners.
pub fn specialize_translation_units(
    units: &[(&AstUnit, &ObjectOptions, &SourceMap)],
) -> Result<Vec<Option<(AstUnit, ObjectOptions)>>, Vec<BuildError>> {
    let mut demands = BTreeMap::new();
    loop {
        let previous_count = demands.len();
        let specialized = units
            .iter()
            .map(|(unit, options, source_map)| {
                specialize_with_demands(unit, options, source_map, &mut demands)
            })
            .collect::<Result<Vec<_>, _>>()?;
        if units.len() <= 1 || demands.len() == previous_count {
            return Ok(specialized);
        }
    }
}

type Demands = BTreeMap<String, (String, Vec<AstType>, usize)>;

fn specialize_with_demands(
    unit: &AstUnit,
    options: &ObjectOptions,
    source_map: &SourceMap,
    demands: &mut Demands,
) -> Result<Option<(AstUnit, ObjectOptions)>, Vec<BuildError>> {
    if options.emit_c {
        return Ok(None);
    }
    let templates: HashMap<_, _> = unit
        .decls
        .iter()
        .filter_map(|decl| {
            let name = decl.name.as_deref()?;
            match &decl.data {
                AstDeclData::Class {
                    type_params,
                    is_category: false,
                    ..
                } if !type_params.is_empty() => Some((name, type_params.as_slice())),
                _ => None,
            }
        })
        .collect();
    if templates.is_empty() {
        return Ok(None);
    }
    let strong_templates = &options.owned_classes;
    let mut output = unit.clone();
    let mut options = options.clone();
    let mut visitor = Specializer {
        templates,
        substitutions: HashMap::new(),
        current_class: None,
        seen: HashSet::new(),
        pending: Vec::new(),
        depth: 0,
        exceeded_limit: false,
    };
    output.decls.retain(|decl| {
        let template = matches!(decl.data, AstDeclData::Class { .. })
            && decl
                .name
                .as_deref()
                .is_some_and(|name| visitor.templates.contains_key(name));
        !template
    });
    options
        .owned_classes
        .retain(|name| !visitor.templates.contains_key(name.as_str()));
    let limit_error = |decl: &AstDecl| {
        let (path, line) = source_map.locate(decl.line);
        vec![BuildError {
            file: if path.is_empty() {
                unit.filename.clone()
            } else {
                path
            },
            line: line as usize,
            column: decl.col.max(1),
            chinese_message: None,
            message: "TUIR generic specialization exceeded its expansion limit".into(),
        }]
    };
    for decl in &mut output.decls {
        visitor.decl(decl);
        if visitor.exceeded_limit {
            return Err(limit_error(decl));
        }
    }
    for (name, (base, args, depth)) in demands.iter() {
        if let Some((&base, params)) = visitor.templates.get_key_value(base.as_str()) {
            if params.len() == args.len() && visitor.seen.insert(name.clone()) {
                visitor
                    .pending
                    .push((base, name.clone(), args.clone(), *depth));
            }
        }
    }
    while let Some((base, name, args, depth)) = visitor.pending.pop() {
        if name != base {
            demands
                .entry(name.clone())
                .or_insert_with(|| (base.into(), args.clone(), depth));
        }
        visitor.depth = depth;
        visitor.substitutions = visitor.templates[base].iter().cloned().zip(args).collect();
        if strong_templates.contains(base) {
            options.owned_classes.insert(name.clone());
        }
        for decl in &unit.decls {
            if decl.name.as_deref() != Some(base) || !matches!(decl.data, AstDeclData::Class { .. })
            {
                continue;
            }
            let mut instance = decl.clone();
            instance.name = Some(name.clone());
            if let AstDeclData::Class {
                type_params,
                type_bounds,
                ..
            } = &mut instance.data
            {
                type_params.clear();
                type_bounds.clear();
            }
            visitor.current_class = Some((base, name.clone()));
            visitor.decl(&mut instance);
            if visitor.exceeded_limit {
                return Err(limit_error(decl));
            }
            output.decls.push(instance);
        }
    }
    Ok(Some((output, options)))
}

type Specialization<'a> = (&'a str, String, Vec<AstType>, usize);

struct Specializer<'a> {
    templates: HashMap<&'a str, &'a [String]>,
    substitutions: HashMap<String, AstType>,
    current_class: Option<(&'a str, String)>,
    seen: HashSet<String>,
    pending: Vec<Specialization<'a>>,
    depth: usize,
    exceeded_limit: bool,
}

const MAX_SPECIALIZATION_DEPTH: usize = 64;
const MAX_SPECIALIZATION_KEY_BYTES: usize = 16 * 1024;

fn encode_type(ty: &AstType, key: &mut String) {
    let _ = write!(
        key,
        "{:?}{:?}{}{}{}{}{}{}{}{}{}{}{}{}{}{}{}[{}][{:?}]",
        ty.prim,
        ty.tag,
        u8::from(ty.is_pointer),
        u8::from(ty.is_const),
        u8::from(ty.is_volatile),
        u8::from(ty.is_restrict),
        u8::from(ty.is_unsigned),
        u8::from(ty.is_array),
        u8::from(ty.is_block),
        u8::from(ty.is_fn_ptr),
        u8::from(ty.is_function_type),
        u8::from(ty.is_variadic),
        u8::from(ty.is_complex),
        u8::from(ty.is_atomic),
        u8::from(ty.is_atomic_type),
        u8::from(ty.is_tuzo_bool),
        u8::from(ty.is_nullptr_t),
        ty.array_size,
        ty.bitint_width,
    );
    if ty.is_signed_char {
        key.push('s');
    }
    if !ty.is_pointer || ty.subtype.is_none() {
        let name = ty
            .class_ref
            .as_deref()
            .filter(|name| !name.contains('<'))
            .or(ty.name.as_deref());
        let _ = write!(key, "{:?}", name);
    }
    for nested in [&ty.subtype, &ty.block_params, &ty.next, &ty.typeof_type] {
        key.push('(');
        if let Some(nested) = nested {
            encode_type(nested, key);
        }
        key.push(')');
    }
    key.push('<');
    for arg in &ty.type_args {
        encode_type(arg, key);
    }
    key.push('>');
}

impl Specializer<'_> {
    fn require_erased(&mut self, name: &str) {
        let Some((&base, params)) = self.templates.get_key_value(name) else {
            return;
        };
        if self.seen.insert(base.into()) {
            let args = vec![AstType::new(TypePrim::Id); params.len()];
            self.pending.push((base, base.into(), args, self.depth + 1));
        }
    }

    fn ty(&mut self, ty: &mut AstType) {
        self.rewrite_type(ty, true);
    }

    fn rewrite_type(&mut self, ty: &mut AstType, allow_erasure: bool) {
        if ty.prim == TypePrim::Param && ty.subtype.is_none() {
            if let Some(arg) = ty
                .name
                .as_ref()
                .and_then(|name| self.substitutions.get(name))
            {
                let mut replacement = arg.clone();
                if ty.is_pointer {
                    let mut pointer = AstType::new(replacement.prim);
                    pointer.is_pointer = true;
                    pointer.subtype = Some(Box::new(replacement));
                    replacement = pointer;
                }
                replacement.is_const |= ty.is_const;
                replacement.is_volatile |= ty.is_volatile;
                replacement.is_restrict |= ty.is_restrict;
                replacement.next = ty.next.take();
                *ty = replacement;
            }
        }
        let concrete = !ty.type_args.is_empty();
        if let Some(subtype) = ty.subtype.as_mut() {
            self.rewrite_type(subtype, !concrete);
        }
        for nested in [&mut ty.block_params, &mut ty.next, &mut ty.typeof_type]
            .into_iter()
            .flatten()
        {
            self.ty(nested);
        }
        if ty.prim == TypePrim::Param {
            if let Some(sub) = ty.subtype.as_deref() {
                ty.prim = sub.prim;
            }
        }
        for bound in [&mut ty.array_bound, &mut ty.typeof_expr]
            .into_iter()
            .flatten()
        {
            self.expr(bound);
        }
        self.decls(&mut ty.anon_struct_fields);
        for arg in &mut ty.type_args {
            self.ty(arg);
        }
        if ty.type_args.is_empty() {
            if let Some(name) = ty.class_ref.as_deref().or(ty.name.as_deref()) {
                if let Some((base, instance)) = &self.current_class {
                    if name == *base {
                        ty.class_ref = Some(instance.clone());
                        ty.name = Some(instance.clone());
                        return;
                    }
                }
                if allow_erasure && !ty.is_struct {
                    self.require_erased(name);
                }
            }
            return;
        }
        let Some(base) = ty.class_ref.as_deref().or(ty.name.as_deref()) else {
            return;
        };
        let base = base.split('<').next().unwrap();
        let Some((&base, params)) = self.templates.get_key_value(base) else {
            return;
        };
        if params.len() != ty.type_args.len() {
            return;
        }
        let mut key = String::new();
        for arg in &ty.type_args {
            encode_type(arg, &mut key);
        }
        let mut name = format!("{base}$G");
        for byte in key.bytes() {
            let _ = write!(name, "{byte:02x}");
        }
        if !self.seen.contains(&name) {
            if self.depth >= MAX_SPECIALIZATION_DEPTH || key.len() > MAX_SPECIALIZATION_KEY_BYTES {
                self.exceeded_limit = true;
                return;
            }
            self.seen.insert(name.clone());
            self.pending.push((
                base,
                name.clone(),
                std::mem::take(&mut ty.type_args),
                self.depth + 1,
            ));
        } else {
            ty.type_args.clear();
        }
        ty.class_ref = Some(name.clone());
        ty.name = Some(name);
    }

    fn params(&mut self, mut param: Option<&mut CstParam>) {
        while let Some(current) = param {
            if let Some(ty) = current.par_type.as_deref_mut() {
                self.cst_type(ty);
            }
            param = current.next.as_deref_mut();
        }
    }

    fn cst_type(&mut self, ty: &mut cst::CstType) {
        let mut ast = AstType::from_cst_type(ty);
        self.ty(&mut ast);
        if ty.prim == TypePrim::Param && ty.subtype.is_none() {
            *ty = ast.to_cst_type();
            return;
        }
        ty.prim = ast.prim;
        ty.name = ast.name;
        for nested in [
            &mut ty.subtype,
            &mut ty.block_params,
            &mut ty.next,
            &mut ty.typeof_type,
        ]
        .into_iter()
        .flatten()
        {
            self.cst_type(nested);
        }
        if ast.type_args.is_empty() {
            ty.type_args.clear();
        } else {
            for arg in &mut ty.type_args {
                self.cst_type(arg);
            }
        }
    }

    fn decls(&mut self, decls: &mut [AstDecl]) {
        for decl in decls {
            self.decl(decl);
        }
    }

    fn decl(&mut self, decl: &mut AstDecl) {
        match &mut decl.data {
            AstDeclData::Class {
                super_name,
                methods,
                ivars,
                properties,
                impl_vars,
                ..
            } => {
                if let Some(parent) = super_name {
                    self.require_erased(parent);
                }
                for members in [methods, ivars, properties, impl_vars] {
                    self.decls(members);
                }
            }
            AstDeclData::Method {
                return_type,
                params,
                body,
                throws,
                ..
            }
            | AstDeclData::Function {
                return_type,
                params,
                body,
                throws,
                ..
            } => {
                for ty in [return_type, throws].into_iter().flatten() {
                    self.ty(ty);
                }
                self.params(params.as_deref_mut());
                if let Some(body) = body {
                    self.stmt(body);
                }
                if let AstDeclData::Function {
                    param_array_bounds, ..
                } = &mut decl.data
                {
                    for (_, bound) in param_array_bounds {
                        self.expr(bound);
                    }
                }
            }
            AstDeclData::Ivar {
                ivar_type: ty,
                initializer: init,
                ..
            }
            | AstDeclData::Variable {
                var_type: ty, init, ..
            } => {
                if let Some(ty) = ty.as_deref_mut() {
                    self.ty(ty);
                }
                if let Some(init) = init {
                    if let Some(class) = ty
                        .as_deref()
                        .filter(|ty| ty.is_pointer && !ty.is_array)
                        .and_then(|ty| {
                            let pointee =
                                ty.subtype.as_deref().filter(|inner| !inner.is_pointer)?;
                            [ty.class_ref.as_deref(), pointee.class_ref.as_deref()]
                                .into_iter()
                                .flatten()
                                .find(|class| class.contains("$G") && self.seen.contains(*class))
                        })
                    {
                        if let Some((base, _)) = class.split_once("$G") {
                            Self::specialize_initializer(init, base, class);
                        }
                    }
                    self.expr(init);
                }
                if let AstDeclData::Variable {
                    next: Some(next), ..
                } = &mut decl.data
                {
                    self.decl(next);
                }
            }
            AstDeclData::Property { prop_type, .. } => {
                if let Some(ty) = prop_type {
                    self.ty(ty);
                }
            }
            AstDeclData::Typedef {
                aliased_type,
                struct_fields,
                ..
            } => {
                if let Some(ty) = aliased_type {
                    self.ty(ty);
                }
                self.decls(struct_fields);
            }
            AstDeclData::Aggregate { fields, .. }
            | AstDeclData::Namespace(fields)
            | AstDeclData::Protocol {
                methods: fields, ..
            } => self.decls(fields),
            AstDeclData::Enum {
                underlying, values, ..
            } => {
                if let Some(ty) = underlying {
                    self.ty(ty);
                }
                values.iter_mut().for_each(|expr| self.expr(expr));
            }
            AstDeclData::Asm {
                outputs, inputs, ..
            } => {
                outputs
                    .iter_mut()
                    .chain(inputs)
                    .for_each(|op| self.expr(&mut op.expr));
            }
            AstDeclData::StaticAssert { condition, .. } => self.expr(condition),
            AstDeclData::ForwardClass { .. } | AstDeclData::RawLine(_) => {}
        }
    }

    fn specialize_initializer(expr: &mut AstExpr, base: &str, class: &str) -> bool {
        let rewritten = match &mut expr.data {
            AstExprData::Paren(inner) => Self::specialize_initializer(inner, base, class),
            AstExprData::MsgSend {
                receiver,
                selector,
                is_class_method: true,
                is_super: false,
                ..
            } if selector == "alloc" || selector == "new" => {
                if let AstExprData::VarRef { name, .. } = &mut receiver.data {
                    if name != base {
                        return false;
                    }
                    *name = class.into();
                    receiver.expr_type = None;
                    true
                } else {
                    false
                }
            }
            AstExprData::MsgSend {
                receiver,
                selector,
                is_class_method: false,
                is_super: false,
                ..
            } if selector.starts_with("init") => {
                Self::specialize_initializer(receiver, base, class)
            }
            _ => false,
        };
        if rewritten {
            if let Some(ty) = expr.expr_type.as_deref_mut() {
                if ty.class_ref.as_deref() == Some(base) {
                    ty.class_ref = Some(class.into());
                    if ty.name.as_deref() == Some(base) {
                        ty.name = Some(class.into());
                    }
                }
            }
        }
        rewritten
    }

    fn stmt(&mut self, stmt: &mut AstStmt) {
        match &mut stmt.data {
            AstStmtData::Expr(expr) => self.expr(expr),
            AstStmtData::Compound(stmts) => stmts.iter_mut().for_each(|stmt| self.stmt(stmt)),
            AstStmtData::If { cond, then, else_ } => {
                self.expr(cond);
                self.stmt(then);
                if let Some(stmt) = else_ {
                    self.stmt(stmt);
                }
            }
            AstStmtData::Switch { expr, body }
            | AstStmtData::Case { value: expr, body }
            | AstStmtData::While { cond: expr, body }
            | AstStmtData::Do { cond: expr, body }
            | AstStmtData::Synchronized { lock: expr, body } => {
                self.expr(expr);
                self.stmt(body);
            }
            AstStmtData::SwitchPat {
                expr,
                arms,
                default_body,
                ..
            } => {
                self.expr(expr);
                for arm in arms {
                    match &mut arm.pattern {
                        AstPattern::Const(expr) | AstPattern::Cond(expr) => self.expr(expr),
                        AstPattern::Bind { ty, .. } => self.ty(ty),
                    }
                    if let Some(guard) = &mut arm.guard {
                        self.expr(guard);
                    }
                    self.stmt(&mut arm.body);
                }
                if let Some(body) = default_body {
                    self.stmt(body);
                }
            }
            AstStmtData::For {
                init,
                cond,
                incr,
                body,
            } => {
                if let Some(init) = init {
                    self.stmt(init);
                }
                for expr in [cond, incr].into_iter().flatten() {
                    self.expr(expr);
                }
                self.stmt(body);
            }
            AstStmtData::ForIn {
                var,
                binding_type,
                collection,
                body,
                ..
            } => {
                self.expr(var);
                if let Some(ty) = binding_type {
                    self.ty(ty);
                }
                self.expr(collection);
                self.stmt(body);
            }
            AstStmtData::Return(expr) | AstStmtData::Throw(expr) => {
                if let Some(expr) = expr {
                    self.expr(expr);
                }
            }
            AstStmtData::Try {
                try_block,
                catches,
                finally_block,
            } => {
                self.stmt(try_block);
                catches.iter_mut().for_each(|stmt| self.stmt(stmt));
                if let Some(stmt) = finally_block {
                    self.stmt(stmt);
                }
            }
            AstStmtData::Catch { param, body } => {
                self.params(Some(param));
                self.stmt(body);
            }
            AstStmtData::Finally(body)
            | AstStmtData::Default(body)
            | AstStmtData::Autoreleasepool(body)
            | AstStmtData::NoArc(body)
            | AstStmtData::Defer(body) => self.stmt(body),
            AstStmtData::Asm {
                outputs, inputs, ..
            } => {
                outputs
                    .iter_mut()
                    .chain(inputs)
                    .for_each(|op| self.expr(&mut op.expr));
            }
            AstStmtData::Decl(decl) => self.decl(decl),
            AstStmtData::Attributed { statement, .. } => {
                if let Some(stmt) = statement {
                    self.stmt(stmt);
                }
            }
            AstStmtData::Goto(_) | AstStmtData::Label(_) => {}
        }
    }

    fn expr(&mut self, expr: &mut AstExpr) {
        if let Some(ty) = &mut expr.expr_type {
            self.ty(ty);
        }
        match &mut expr.data {
            AstExprData::MsgSend { receiver, args, .. } => {
                self.expr(receiver);
                args.iter_mut().for_each(|arg| self.expr(arg));
            }
            AstExprData::FuncCall { callee, args, .. } => {
                if let Some(callee) = callee {
                    self.expr(callee);
                }
                args.iter_mut().for_each(|arg| self.expr(arg));
            }
            AstExprData::Unary { operand, .. }
            | AstExprData::Paren(operand)
            | AstExprData::Await { inner: operand, .. }
            | AstExprData::Boxed(operand) => self.expr(operand),
            AstExprData::TaskAwait { task, cancel_exit, .. } => {
                self.expr(task);
                self.stmt(cancel_exit);
            }
            AstExprData::TaskObserve { task, cancel_exit, .. } => {
                self.expr(task);
                if let Some(exit) = cancel_exit {
                    self.stmt(exit);
                }
            },
            AstExprData::IvarRef { cls, obj, .. } | AstExprData::PropRef { cls, obj, .. } => {
                self.expr(obj);
                if let Some(class) = obj
                    .expr_type
                    .as_deref()
                    .and_then(|ty| ty.subtype.as_deref().unwrap_or(ty).class_ref.as_ref())
                    .filter(|name| self.seen.contains(*name))
                {
                    *cls = Some(class.clone());
                } else if let Some((base, instance)) = &self.current_class {
                    if cls.as_deref() == Some(base) {
                        *cls = Some(instance.clone());
                    }
                }
            }
            AstExprData::Binary { left, right, .. }
            | AstExprData::Assign {
                target: left,
                value: right,
            }
            | AstExprData::Subscript {
                object: left,
                key: right,
            } => {
                self.expr(left);
                self.expr(right);
            }
            AstExprData::Cast { target_type, expr } => {
                self.ty(target_type);
                self.expr(expr);
            }
            AstExprData::Sizeof { type_expr, expr } => {
                self.ty(type_expr);
                if let Some(expr) = expr {
                    self.expr(expr);
                }
            }
            AstExprData::Alignof(ty) | AstExprData::TypeLiteral(ty) => self.ty(ty),
            AstExprData::Block {
                params,
                return_type,
                body,
                ..
            } => {
                for (ty, _) in params {
                    self.ty(ty);
                }
                if let Some(ty) = return_type {
                    self.ty(ty);
                }
                if let Some(body) = body {
                    self.stmt(body);
                }
            }
            AstExprData::Ternary { cond, then, else_ } => {
                for expr in [cond, then, else_] {
                    self.expr(expr);
                }
            }
            AstExprData::ArrayLit(items)
            | AstExprData::InitList(items)
            | AstExprData::Comma(items) => {
                items.iter_mut().for_each(|item| self.expr(item));
            }
            AstExprData::DesignatedInit { designators, expr } => {
                for designator in designators {
                    if let AstDesignator::Index(index) = designator {
                        self.expr(index);
                    }
                }
                self.expr(expr);
            }
            AstExprData::DictLit { keys, values } => {
                keys.iter_mut()
                    .chain(values)
                    .for_each(|item| self.expr(item));
            }
            AstExprData::StmtExpr(stmts) => stmts.iter_mut().for_each(|stmt| self.stmt(stmt)),
            AstExprData::Generic { control, assocs } => {
                self.expr(control);
                for assoc in assocs {
                    if let Some(ty) = &mut assoc.type_name {
                        self.ty(ty);
                    }
                    self.expr(&mut assoc.expr);
                }
            }
            AstExprData::VarRef { .. }
            | AstExprData::Int(_)
            | AstExprData::Float(_)
            | AstExprData::FloatRaw(_)
            | AstExprData::Char(_)
            | AstExprData::String(_)
            | AstExprData::AtString(_)
            | AstExprData::Bool(_)
            | AstExprData::Selector(_) => {}
        }
    }
}
