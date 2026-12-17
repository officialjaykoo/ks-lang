use std::collections::HashMap;

use ks_syntax::{
    ArgMark, AssignOp, BinOp, Block, Expr, ExprKind, FnDef, ItemKind, Module, ParamConv, Span,
    Stmt, StmtKind, TypeArg, TypeExpr, TypeExprKind, UnaryOp,
};

use crate::hir::*;

#[derive(Debug, Clone)]
pub struct SemaError {
    pub message: String,
    pub span: Span,
}

fn err(message: impl Into<String>, span: Span) -> SemaError {
    SemaError {
        message: message.into(),
        span,
    }
}

struct FnSig {
    params: Vec<(ParamConv, Ty)>,
    ret_ty: Ty,
}

pub fn check_module(module: &Module) -> Result<HirModule, SemaError> {
    let mut struct_map: HashMap<String, usize> = HashMap::new();
    let mut structs: Vec<HirStruct> = Vec::new();

    // Pass 1: register struct names.
    for item in &module.items {
        if let ItemKind::Type(t) = &item.kind {
            if struct_map.contains_key(&t.name) {
                return Err(err(format!("duplicate type `{}`", t.name), t.span));
            }
            let id = structs.len();
            struct_map.insert(t.name.clone(), id);
            structs.push(HirStruct {
                name: t.name.clone(),
                fields: Vec::new(),
            });
        }
    }

    // Pass 2: resolve struct fields.
    for item in &module.items {
        if let ItemKind::Type(t) = &item.kind {
            let id = struct_map[&t.name];
            let mut fields = Vec::with_capacity(t.fields.len());
            for f in &t.fields {
                let ty = resolve_type(&f.ty, &struct_map)?;
                fields.push((f.name.clone(), ty));
            }
            structs[id].fields = fields;
        }
    }

    // Pass 3: register function signatures.
    let mut fn_map: HashMap<String, usize> = HashMap::new();
    let mut fn_sigs: Vec<FnSig> = Vec::new();
    let mut fn_asts: Vec<&FnDef> = Vec::new();

    for item in &module.items {
        if let ItemKind::Fn(f) = &item.kind {
            if fn_map.contains_key(&f.name) {
                return Err(err(format!("duplicate function `{}`", f.name), f.span));
            }
            let mut params = Vec::with_capacity(f.params.len());
            for p in &f.params {
                let ty = resolve_type(&p.ty, &struct_map)?;
                params.push((p.conv, ty));
            }
            let ret_ty = match &f.ret_ty {
                Some(t) => resolve_type(t, &struct_map)?,
                None => Ty::Unit,
            };
            let id = fn_sigs.len();
            fn_map.insert(f.name.clone(), id);
            fn_sigs.push(FnSig { params, ret_ty });
            fn_asts.push(f);
        }
    }

    // Pass 4: type-check each function body.
    let mut functions = Vec::with_capacity(fn_asts.len());
    for (fn_id, f) in fn_asts.iter().enumerate() {
        let mut checker = FnChecker {
            structs: &structs,
            struct_map: &struct_map,
            fn_map: &fn_map,
            fn_sigs: &fn_sigs,
            ret_ty: fn_sigs[fn_id].ret_ty.clone(),
            locals: Vec::new(),
            scopes: vec![HashMap::new()],
        };
        let mut hir_params = Vec::with_capacity(f.params.len());
        for (idx, p) in f.params.iter().enumerate() {
            let (conv, ty) = fn_sigs[fn_id].params[idx].clone();
            let is_param_ptr = matches!(conv, ParamConv::Inout) || ty.is_aggregate();
            let mutable = matches!(conv, ParamConv::Inout);
            let local_id = checker.add_local(p.name.clone(), ty.clone(), mutable, is_param_ptr);
            hir_params.push(HirParam {
                conv,
                name: p.name.clone(),
                ty,
                local_id,
            });
        }
        let body = checker.check_block(&f.body, Some(&checker.ret_ty.clone()))?;
        if body.ty != checker.ret_ty {
            return Err(err(
                format!(
                    "function `{}` returns `{}`, expected `{}`",
                    f.name,
                    body.ty.display(&structs),
                    checker.ret_ty.display(&structs)
                ),
                f.body.span,
            ));
        }
        functions.push(HirFn {
            name: f.name.clone(),
            params: hir_params,
            ret_ty: checker.ret_ty,
            locals: checker.locals,
            body,
        });
    }

    Ok(HirModule { structs, functions })
}

fn resolve_type(ty: &TypeExpr, struct_map: &HashMap<String, usize>) -> Result<Ty, SemaError> {
    match &ty.kind {
        TypeExprKind::Unit => Ok(Ty::Unit),
        TypeExprKind::Named { name, args } => match name.as_str() {
            "bool" => Ok(Ty::Bool),
            "u8" => Ok(Ty::U8),
            "i64" => Ok(Ty::I64),
            "usize" => Ok(Ty::Usize),
            "f64" => Ok(Ty::F64),
            "Str" => Ok(Ty::Str),
            "Array" => {
                if args.len() != 2 {
                    return Err(err("`Array` expects 2 arguments: `Array[T, N]`", ty.span));
                }
                let elem = match &args[0] {
                    TypeArg::Type(t) => resolve_type(t, struct_map)?,
                    TypeArg::ConstInt(_, s) => {
                        return Err(err("first argument to `Array` must be a type", *s));
                    }
                };
                let len = match &args[1] {
                    TypeArg::ConstInt(n, _) => *n as usize,
                    TypeArg::Type(t) => {
                        return Err(err(
                            "second argument to `Array` must be a constant integer",
                            t.span,
                        ));
                    }
                };
                Ok(Ty::Array {
                    elem: Box::new(elem),
                    len,
                })
            }
            other => {
                if let Some(&id) = struct_map.get(other) {
                    Ok(Ty::Struct(id))
                } else {
                    Err(err(format!("unknown type `{other}`"), ty.span))
                }
            }
        },
        TypeExprKind::Tuple(_) => Err(err("tuple types are not yet implemented in stage 1", ty.span)),
    }
}

struct FnChecker<'a> {
    structs: &'a [HirStruct],
    struct_map: &'a HashMap<String, usize>,
    fn_map: &'a HashMap<String, usize>,
    fn_sigs: &'a [FnSig],
    ret_ty: Ty,
    locals: Vec<HirLocal>,
    scopes: Vec<HashMap<String, usize>>,
}

impl<'a> FnChecker<'a> {
    fn add_local(&mut self, name: String, ty: Ty, mutable: bool, is_param_ptr: bool) -> usize {
        let id = self.locals.len();
        self.locals.push(HirLocal {
            name: name.clone(),
            ty,
            mutable,
            is_param_ptr,
        });
        if name != "_" {
            self.scopes.last_mut().unwrap().insert(name, id);
        }
        id
    }

    fn lookup_local(&self, name: &str) -> Option<usize> {
        for scope in self.scopes.iter().rev() {
            if let Some(&id) = scope.get(name) {
                return Some(id);
            }
        }
        None
    }

    fn check_block(&mut self, block: &Block, expected: Option<&Ty>) -> Result<HirBlock, SemaError> {
        self.scopes.push(HashMap::new());
        let mut stmts = Vec::with_capacity(block.stmts.len());
        for s in &block.stmts {
            stmts.push(self.check_stmt(s)?);
        }
        let (tail, ty) = if let Some(t) = &block.tail {
            let e = self.check_expr(t, expected)?;
            let ty = e.ty.clone();
            (Some(Box::new(e)), ty)
        } else {
            (None, Ty::Unit)
        };
        self.scopes.pop();
        Ok(HirBlock { stmts, tail, ty })
    }

    fn check_stmt(&mut self, stmt: &Stmt) -> Result<HirStmt, SemaError> {
        match &stmt.kind {
            StmtKind::Binding {
                mutable,
                name,
                ty,
                value,
            } => {
                let expected = match ty {
                    Some(t) => Some(resolve_type(t, self.struct_map)?),
                    None => None,
                };
                let val = self.check_expr(value, expected.as_ref())?;
                if let Some(exp) = &expected
                    && &val.ty != exp
                {
                    return Err(err(
                        format!(
                            "type mismatch: expected `{}`, found `{}`",
                            exp.display(self.structs),
                            val.ty.display(self.structs)
                        ),
                        value.span,
                    ));
                }
                let local_id = self.add_local(name.clone(), val.ty.clone(), *mutable, false);
                Ok(HirStmt::Let {
                    local_id,
                    value: val,
                })
            }
            StmtKind::Assign { target, op, value } => {
                let place = self.check_place(target)?;
                let root = place_root_local(&place);
                if !self.locals[root].mutable {
                    return Err(err(
                        format!(
                            "cannot mutate immutable binding `{}` (declare it with `var`)",
                            self.locals[root].name
                        ),
                        target.span,
                    ));
                }
                let val = self.check_expr(value, Some(&place.ty))?;
                if val.ty != place.ty {
                    return Err(err(
                        format!(
                            "assignment type mismatch: expected `{}`, found `{}`",
                            place.ty.display(self.structs),
                            val.ty.display(self.structs)
                        ),
                        value.span,
                    ));
                }
                if *op != AssignOp::Assign
                    && !matches!(place.ty, Ty::F64 | Ty::I64 | Ty::Usize | Ty::U8)
                {
                    return Err(err(
                        "compound assignment requires a numeric type",
                        stmt.span,
                    ));
                }
                Ok(HirStmt::Assign {
                    target: place,
                    op: *op,
                    value: val,
                })
            }
            StmtKind::For {
                var,
                start,
                end,
                body,
            } => {
                // Infer loop index type from start/end, or from body index usage (SPEC §4).
                let end_hint = self
                    .infer_int_hint(end)
                    .or_else(|| self.infer_int_hint(start))
                    .or_else(|| {
                        if block_uses_var_as_index(body, var) {
                            Some(Ty::Usize)
                        } else {
                            None
                        }
                    });
                let loop_ty = end_hint.unwrap_or(Ty::I64);
                let s = self.check_expr(start, Some(&loop_ty))?;
                let e = self.check_expr(end, Some(&loop_ty))?;
                if s.ty != loop_ty || e.ty != loop_ty {
                    return Err(err(
                        format!(
                            "`for` range bounds must both have type `{}`",
                            loop_ty.display(self.structs)
                        ),
                        stmt.span,
                    ));
                }
                self.scopes.push(HashMap::new());
                let var_local = self.add_local(var.clone(), loop_ty, false, false);
                let hir_body = self.check_block(body, Some(&Ty::Unit))?;
                self.scopes.pop();
                Ok(HirStmt::For {
                    var_local,
                    start: s,
                    end: e,
                    body: hir_body,
                })
            }
            StmtKind::While { cond, body } => {
                let c = self.check_expr(cond, Some(&Ty::Bool))?;
                if c.ty != Ty::Bool {
                    return Err(err("`while` condition must be `bool`", cond.span));
                }
                let b = self.check_block(body, Some(&Ty::Unit))?;
                Ok(HirStmt::While { cond: c, body: b })
            }
            StmtKind::Loop { body } => {
                let b = self.check_block(body, Some(&Ty::Unit))?;
                Ok(HirStmt::Loop { body: b })
            }
            StmtKind::Expr(e) => Ok(HirStmt::Expr(self.check_expr(e, None)?)),
        }
    }

    fn infer_int_hint(&self, expr: &Expr) -> Option<Ty> {
        match &expr.kind {
            ExprKind::IntLit(_, Some(suf)) => match suf.as_str() {
                "usize" => Some(Ty::Usize),
                "i64" => Some(Ty::I64),
                _ => None,
            },
            ExprKind::Ident(name) => self
                .lookup_local(name)
                .map(|id| self.locals[id].ty.clone())
                .filter(|t| matches!(t, Ty::Usize | Ty::I64)),
            ExprKind::Binary { lhs, rhs, .. } => {
                self.infer_int_hint(lhs).or_else(|| self.infer_int_hint(rhs))
            }
            _ => None,
        }
    }

    fn check_place(&mut self, expr: &Expr) -> Result<HirPlace, SemaError> {
        match &expr.kind {
            ExprKind::Ident(name) => {
                let id = self
                    .lookup_local(name)
                    .ok_or_else(|| err(format!("undefined variable `{name}`"), expr.span))?;
                Ok(HirPlace {
                    kind: HirPlaceKind::Local(id),
                    ty: self.locals[id].ty.clone(),
                    span: expr.span,
                })
            }
            ExprKind::Field { base, field } => {
                let b = self.check_place(base)?;
                let Ty::Struct(sid) = b.ty else {
                    return Err(err(
                        format!(
                            "field access `.{field}` on non-struct type `{}`",
                            b.ty.display(self.structs)
                        ),
                        expr.span,
                    ));
                };
                let (idx, (_, fty)) = self.structs[sid]
                    .fields
                    .iter()
                    .enumerate()
                    .find(|(_, (n, _))| n == field)
                    .ok_or_else(|| {
                        err(
                            format!("no field `{field}` on type `{}`", self.structs[sid].name),
                            expr.span,
                        )
                    })?;
                Ok(HirPlace {
                    kind: HirPlaceKind::Field {
                        base: Box::new(b),
                        field_idx: idx,
                    },
                    ty: fty.clone(),
                    span: expr.span,
                })
            }
            ExprKind::Index { base, index } => {
                let b = self.check_place(base)?;
                let Ty::Array { elem, .. } = &b.ty else {
                    return Err(err(
                        format!("cannot index type `{}`", b.ty.display(self.structs)),
                        expr.span,
                    ));
                };
                let elem_ty = (**elem).clone();
                let idx = self.check_expr(index, Some(&Ty::Usize))?;
                if idx.ty != Ty::Usize {
                    return Err(err(
                        format!(
                            "array index must be `usize`, found `{}`",
                            idx.ty.display(self.structs)
                        ),
                        index.span,
                    ));
                }
                Ok(HirPlace {
                    kind: HirPlaceKind::Index {
                        base: Box::new(b),
                        index: Box::new(idx),
                    },
                    ty: elem_ty,
                    span: expr.span,
                })
            }
            _ => Err(err("expression is not a mutable place", expr.span)),
        }
    }

    fn check_expr(&mut self, expr: &Expr, expected: Option<&Ty>) -> Result<HirExpr, SemaError> {
        let span = expr.span;
        match &expr.kind {
            ExprKind::IntLit(v, suffix) => {
                let ty = match suffix.as_deref() {
                    Some("u8") => Ty::U8,
                    Some("usize") => Ty::Usize,
                    Some("i64") => Ty::I64,
                    Some(other) => {
                        return Err(err(format!("unsupported integer suffix `{other}`"), span));
                    }
                    None => match expected {
                        Some(Ty::U8) => Ty::U8,
                        Some(Ty::Usize) => Ty::Usize,
                        _ => Ty::I64,
                    },
                };
                let kind = match ty {
                    Ty::U8 => HirExprKind::U8Lit(*v as u8),
                    Ty::Usize => HirExprKind::UsizeLit(*v as u64),
                    _ => HirExprKind::IntLit(*v as i64),
                };
                Ok(HirExpr { kind, ty, span })
            }
            ExprKind::FloatLit(v) => Ok(HirExpr {
                kind: HirExprKind::FloatLit(*v),
                ty: Ty::F64,
                span,
            }),
            ExprKind::BoolLit(v) => Ok(HirExpr {
                kind: HirExprKind::BoolLit(*v),
                ty: Ty::Bool,
                span,
            }),
            ExprKind::StrLit(s) => Ok(HirExpr {
                kind: HirExprKind::StrLit(s.clone()),
                ty: Ty::Str,
                span,
            }),
            ExprKind::UnitLit => Ok(HirExpr {
                kind: HirExprKind::UnitLit,
                ty: Ty::Unit,
                span,
            }),
            ExprKind::Ident(_) | ExprKind::Field { .. } | ExprKind::Index { .. } => {
                let place = self.check_place(expr)?;
                let ty = place.ty.clone();
                Ok(HirExpr {
                    kind: HirExprKind::Place(place),
                    ty,
                    span,
                })
            }
            ExprKind::ArrayLit(elems) => {
                if elems.is_empty() {
                    return Err(err("empty array literals are not supported", span));
                }
                let exp_elem = match expected {
                    Some(Ty::Array { elem, .. }) => Some(elem.as_ref()),
                    _ => None,
                };
                let mut hir_elems = Vec::with_capacity(elems.len());
                let first = self.check_expr(&elems[0], exp_elem)?;
                let elem_ty = first.ty.clone();
                hir_elems.push(first);
                for e in &elems[1..] {
                    let he = self.check_expr(e, Some(&elem_ty))?;
                    if he.ty != elem_ty {
                        return Err(err(
                            format!(
                                "array element mismatch: expected `{}`, found `{}`",
                                elem_ty.display(self.structs),
                                he.ty.display(self.structs)
                            ),
                            e.span,
                        ));
                    }
                    hir_elems.push(he);
                }
                let len = hir_elems.len();
                Ok(HirExpr {
                    kind: HirExprKind::ArrayLit(hir_elems),
                    ty: Ty::Array {
                        elem: Box::new(elem_ty),
                        len,
                    },
                    span,
                })
            }
            ExprKind::StructLit { name, fields } => {
                let &sid = self
                    .struct_map
                    .get(name)
                    .ok_or_else(|| err(format!("unknown struct `{name}`"), span))?;
                let sdef = &self.structs[sid];
                if fields.len() != sdef.fields.len() {
                    return Err(err(
                        format!(
                            "struct `{name}` has {} fields, got {}",
                            sdef.fields.len(),
                            fields.len()
                        ),
                        span,
                    ));
                }
                let mut ordered: Vec<Option<HirExpr>> = vec![None; sdef.fields.len()];
                for f in fields {
                    let (idx, (_, fty)) = sdef
                        .fields
                        .iter()
                        .enumerate()
                        .find(|(_, (n, _))| n == &f.name)
                        .ok_or_else(|| {
                            err(format!("no field `{}` on struct `{name}`", f.name), f.span)
                        })?;
                    if ordered[idx].is_some() {
                        return Err(err(format!("duplicate field `{}`", f.name), f.span));
                    }
                    let val = self.check_expr(&f.value, Some(fty))?;
                    if &val.ty != fty {
                        return Err(err(
                            format!(
                                "field `{}` expects `{}`, found `{}`",
                                f.name,
                                fty.display(self.structs),
                                val.ty.display(self.structs)
                            ),
                            f.value.span,
                        ));
                    }
                    ordered[idx] = Some(val);
                }
                Ok(HirExpr {
                    kind: HirExprKind::StructLit {
                        struct_id: sid,
                        fields: ordered.into_iter().map(Option::unwrap).collect(),
                    },
                    ty: Ty::Struct(sid),
                    span,
                })
            }
            ExprKind::Call { callee, args } => self.check_call(callee, args, span),
            ExprKind::MethodCall { base, method, args } => {
                self.check_method_call(base, method, args, expected, span)
            }
            ExprKind::Unary { op, expr: inner } => {
                let he = self.check_expr(inner, expected)?;
                match op {
                    UnaryOp::Neg => {
                        if !matches!(he.ty, Ty::F64 | Ty::I64) {
                            return Err(err("unary `-` requires `f64` or `i64`", span));
                        }
                    }
                    UnaryOp::Not => {
                        if he.ty != Ty::Bool {
                            return Err(err("unary `!` requires `bool`", span));
                        }
                    }
                }
                let ty = he.ty.clone();
                Ok(HirExpr {
                    kind: HirExprKind::Unary {
                        op: *op,
                        expr: Box::new(he),
                    },
                    ty,
                    span,
                })
            }
            ExprKind::Binary { op, lhs, rhs } => {
                let hint = expected
                    .filter(|t| matches!(t, Ty::U8 | Ty::Usize | Ty::I64 | Ty::F64))
                    .cloned()
                    .or_else(|| self.infer_int_hint(lhs))
                    .or_else(|| self.infer_int_hint(rhs));
                let l = self.check_expr(lhs, hint.as_ref())?;
                let r = self.check_expr(rhs, Some(&l.ty))?;
                if l.ty != r.ty {
                    return Err(err(
                        format!(
                            "binary operator `{op:?}` type mismatch: `{}` vs `{}`",
                            l.ty.display(self.structs),
                            r.ty.display(self.structs)
                        ),
                        span,
                    ));
                }
                let ty = match op {
                    BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                        if !matches!(l.ty, Ty::F64 | Ty::I64 | Ty::Usize | Ty::U8) {
                            return Err(err("arithmetic operator requires numeric operands", span));
                        }
                        l.ty.clone()
                    }
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        Ty::Bool
                    }
                    BinOp::And | BinOp::Or => {
                        if l.ty != Ty::Bool {
                            return Err(err("logical operator requires `bool` operands", span));
                        }
                        Ty::Bool
                    }
                };
                Ok(HirExpr {
                    kind: HirExprKind::Binary {
                        op: *op,
                        lhs: Box::new(l),
                        rhs: Box::new(r),
                    },
                    ty,
                    span,
                })
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                let c = self.check_expr(cond, Some(&Ty::Bool))?;
                if c.ty != Ty::Bool {
                    return Err(err("`if` condition must be `bool`", cond.span));
                }
                let tb = self.check_block(then_block, expected)?;
                let eb = match else_branch {
                    Some(e) => {
                        let he = self.check_expr(e, Some(&tb.ty))?;
                        if he.ty != tb.ty {
                            return Err(err(
                                format!(
                                    "`if`/`else` branch mismatch: `{}` vs `{}`",
                                    tb.ty.display(self.structs),
                                    he.ty.display(self.structs)
                                ),
                                e.span,
                            ));
                        }
                        Some(Box::new(he))
                    }
                    None => None,
                };
                let ty = if eb.is_some() { tb.ty.clone() } else { Ty::Unit };
                Ok(HirExpr {
                    kind: HirExprKind::If {
                        cond: Box::new(c),
                        then_block: tb,
                        else_branch: eb,
                    },
                    ty,
                    span,
                })
            }
            ExprKind::Block(b) => {
                let hb = self.check_block(b, expected)?;
                let ty = hb.ty.clone();
                Ok(HirExpr {
                    kind: HirExprKind::Block(hb),
                    ty,
                    span,
                })
            }
            ExprKind::Return(val) => {
                let expected_ret = self.ret_ty.clone();
                let hv = match val {
                    Some(e) => {
                        let he = self.check_expr(e, Some(&expected_ret))?;
                        if he.ty != expected_ret {
                            return Err(err(
                                format!(
                                    "return type mismatch: expected `{}`, found `{}`",
                                    expected_ret.display(self.structs),
                                    he.ty.display(self.structs)
                                ),
                                e.span,
                            ));
                        }
                        Some(Box::new(he))
                    }
                    None => {
                        if expected_ret != Ty::Unit {
                            return Err(err("missing return value", span));
                        }
                        None
                    }
                };
                Ok(HirExpr {
                    kind: HirExprKind::Return(hv),
                    ty: expected_ret,
                    span,
                })
            }
            ExprKind::Break => Ok(HirExpr {
                kind: HirExprKind::Break,
                ty: Ty::Unit,
                span,
            }),
            ExprKind::Continue => Ok(HirExpr {
                kind: HirExprKind::Continue,
                ty: Ty::Unit,
                span,
            }),
        }
    }

    fn check_call(
        &mut self,
        callee: &str,
        args: &[ks_syntax::CallArg],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let (hir_callee, param_sigs, ret_ty): (HirCallee, Vec<(ParamConv, Ty)>, Ty) = match callee {
            "sqrt" => (
                HirCallee::Builtin(Builtin::Sqrt),
                vec![(ParamConv::Let, Ty::F64)],
                Ty::F64,
            ),
            "arg_i64" => (
                HirCallee::Builtin(Builtin::ArgI64),
                vec![(ParamConv::Let, Ty::I64), (ParamConv::Let, Ty::I64)],
                Ty::I64,
            ),
            "print_f64" => (
                HirCallee::Builtin(Builtin::PrintF64),
                vec![(ParamConv::Let, Ty::F64), (ParamConv::Let, Ty::I64)],
                Ty::Unit,
            ),
            "print_i64" => (
                HirCallee::Builtin(Builtin::PrintI64),
                vec![(ParamConv::Let, Ty::I64)],
                Ty::Unit,
            ),
            "print_i64_inline" => (
                HirCallee::Builtin(Builtin::PrintI64Inline),
                vec![(ParamConv::Let, Ty::I64)],
                Ty::Unit,
            ),
            "print_str" => (
                HirCallee::Builtin(Builtin::PrintStr),
                vec![(ParamConv::Let, Ty::Str)],
                Ty::Unit,
            ),
            _ => {
                let &fid = self
                    .fn_map
                    .get(callee)
                    .ok_or_else(|| err(format!("undefined function `{callee}`"), span))?;
                let sig = &self.fn_sigs[fid];
                (HirCallee::Fn(fid), sig.params.clone(), sig.ret_ty.clone())
            }
        };

        if args.len() != param_sigs.len() {
            return Err(err(
                format!(
                    "`{callee}` expects {} arguments, got {}",
                    param_sigs.len(),
                    args.len()
                ),
                span,
            ));
        }

        // Exclusivity tracking (SPEC §6 item 5): no inout argument may overlap any other argument.
        let mut inout_roots: Vec<(usize, Span)> = Vec::new();
        let mut read_roots: Vec<(usize, Span)> = Vec::new();
        let mut hir_args = Vec::with_capacity(args.len());

        for (arg, (conv, pty)) in args.iter().zip(param_sigs.iter()) {
            match (conv, arg.mark) {
                (ParamConv::Inout, ArgMark::Inout) => {
                    let place = self.check_place(&arg.expr)?;
                    let root = place_root_local(&place);
                    if !self.locals[root].mutable {
                        return Err(err(
                            format!(
                                "cannot pass immutable `{}` as `inout` (`&`)",
                                self.locals[root].name
                            ),
                            arg.span,
                        ));
                    }
                    if &place.ty != pty {
                        return Err(err(
                            format!(
                                "argument type mismatch: expected `{}`, found `{}`",
                                pty.display(self.structs),
                                place.ty.display(self.structs)
                            ),
                            arg.span,
                        ));
                    }
                    inout_roots.push((root, arg.span));
                    hir_args.push(HirArg::Inout(place));
                }
                (ParamConv::Inout, _) => {
                    return Err(err(
                        "parameter is `inout`; call site must mark the argument with `&`",
                        arg.span,
                    ));
                }
                (_, ArgMark::Inout) => {
                    return Err(err(
                        "unexpected `&` on argument for non-`inout` parameter",
                        arg.span,
                    ));
                }
                _ => {
                    if let Some(root) = try_expr_root_local(&arg.expr, self) {
                        read_roots.push((root, arg.span));
                    }
                    let val = self.check_expr(&arg.expr, Some(pty))?;
                    if &val.ty != pty {
                        return Err(err(
                            format!(
                                "argument type mismatch: expected `{}`, found `{}`",
                                pty.display(self.structs),
                                val.ty.display(self.structs)
                            ),
                            arg.span,
                        ));
                    }
                    hir_args.push(HirArg::Value(val));
                }
            }
        }

        // Check exclusivity: no two inout args share a root, and no inout arg shares a root with a read arg.
        for i in 0..inout_roots.len() {
            let (r1, s1) = inout_roots[i];
            for &(r2, s2) in &inout_roots[(i + 1)..] {
                if r1 == r2 {
                    return Err(err(
                        format!(
                            "exclusivity violation: `{}` passed as `inout` more than once in the same call",
                            self.locals[r1].name
                        ),
                        s1.merge(s2),
                    ));
                }
            }
            for &(r2, s2) in &read_roots {
                if r1 == r2 {
                    return Err(err(
                        format!(
                            "exclusivity violation: `{}` cannot be both read and mutated (`&`) in the same call",
                            self.locals[r1].name
                        ),
                        s1.merge(s2),
                    ));
                }
            }
        }

        Ok(HirExpr {
            kind: HirExprKind::Call {
                callee: hir_callee,
                args: hir_args,
            },
            ty: ret_ty,
            span,
        })
    }

    fn check_method_call(
        &mut self,
        base: &Expr,
        method: &str,
        args: &[ks_syntax::CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        // Array.filled(x) with N taken from the expected Array[T, N] type (SPEC §4).
        if let ExprKind::Ident(name) = &base.kind
            && name == "Array"
            && method == "filled"
        {
            if args.len() != 1 {
                return Err(err("`Array.filled` expects 1 argument", span));
            }
            let Some(Ty::Array { elem, len }) = expected else {
                return Err(err(
                    "`Array.filled` requires a known `Array[T, N]` type from context",
                    span,
                ));
            };
            let val = self.check_expr(&args[0].expr, Some(elem))?;
            if &val.ty != elem.as_ref() {
                return Err(err(
                    format!(
                        "`Array.filled` element mismatch: expected `{}`, found `{}`",
                        elem.display(self.structs),
                        val.ty.display(self.structs)
                    ),
                    args[0].span,
                ));
            }
            return Ok(HirExpr {
                kind: HirExprKind::ArrayFilled {
                    value: Box::new(val),
                    len: *len,
                },
                ty: Ty::Array {
                    elem: elem.clone(),
                    len: *len,
                },
                span,
            });
        }

        // Numeric conversion methods (SPEC §3): to_T, wrapping_to_T, truncated_to_T.
        let target_ty = match method {
            "to_f64" => Some(Ty::F64),
            "to_usize" | "wrapping_to_usize" | "truncated_to_usize" => Some(Ty::Usize),
            "to_i64" | "wrapping_to_i64" | "truncated_to_i64" => Some(Ty::I64),
            "to_u8" | "wrapping_to_u8" | "truncated_to_u8" => Some(Ty::U8),
            _ => None,
        };
        if let Some(to) = target_ty {
            if !args.is_empty() {
                return Err(err(format!("`.{method}()` takes no arguments"), span));
            }
            let recv = self.check_expr(base, None)?;
            if !matches!(recv.ty, Ty::U8 | Ty::I64 | Ty::Usize | Ty::F64) {
                return Err(err(
                    format!(
                        "cannot call `.{method}()` on `{}`",
                        recv.ty.display(self.structs)
                    ),
                    span,
                ));
            }
            return Ok(HirExpr {
                kind: HirExprKind::Cast {
                    expr: Box::new(recv),
                    to: to.clone(),
                },
                ty: to,
                span,
            });
        }

        Err(err(format!("unknown method `.{method}()`"), span))
    }
}

fn block_uses_var_as_index(block: &Block, var: &str) -> bool {
    block.stmts.iter().any(|s| stmt_uses_var_as_index(s, var))
        || block
            .tail
            .as_ref()
            .is_some_and(|e| expr_uses_var_as_index(e, var))
}

fn stmt_uses_var_as_index(stmt: &Stmt, var: &str) -> bool {
    match &stmt.kind {
        StmtKind::Binding { value, .. } => expr_uses_var_as_index(value, var),
        StmtKind::Assign { target, value, .. } => {
            expr_uses_var_as_index(target, var) || expr_uses_var_as_index(value, var)
        }
        StmtKind::For {
            start, end, body, ..
        } => {
            expr_uses_var_as_index(start, var)
                || expr_uses_var_as_index(end, var)
                || block_uses_var_as_index(body, var)
        }
        StmtKind::While { cond, body } => {
            expr_uses_var_as_index(cond, var) || block_uses_var_as_index(body, var)
        }
        StmtKind::Loop { body } => block_uses_var_as_index(body, var),
        StmtKind::Expr(e) => expr_uses_var_as_index(e, var),
    }
}

fn expr_contains_ident(expr: &Expr, var: &str) -> bool {
    match &expr.kind {
        ExprKind::Ident(n) => n == var,
        ExprKind::Binary { lhs, rhs, .. } => {
            expr_contains_ident(lhs, var) || expr_contains_ident(rhs, var)
        }
        ExprKind::Unary { expr, .. } => expr_contains_ident(expr, var),
        _ => false,
    }
}

fn expr_uses_var_as_index(expr: &Expr, var: &str) -> bool {
    match &expr.kind {
        ExprKind::Index { base, index } => {
            expr_contains_ident(index, var)
                || expr_uses_var_as_index(base, var)
                || expr_uses_var_as_index(index, var)
        }
        ExprKind::Field { base, .. } => expr_uses_var_as_index(base, var),
        ExprKind::MethodCall { base, args, .. } => {
            expr_uses_var_as_index(base, var)
                || args.iter().any(|a| expr_uses_var_as_index(&a.expr, var))
        }
        ExprKind::Call { args, .. } => args.iter().any(|a| expr_uses_var_as_index(&a.expr, var)),
        ExprKind::ArrayLit(elems) => elems.iter().any(|e| expr_uses_var_as_index(e, var)),
        ExprKind::StructLit { fields, .. } => {
            fields.iter().any(|f| expr_uses_var_as_index(&f.value, var))
        }
        ExprKind::Unary { expr, .. } => expr_uses_var_as_index(expr, var),
        ExprKind::Binary { lhs, rhs, .. } => {
            expr_uses_var_as_index(lhs, var) || expr_uses_var_as_index(rhs, var)
        }
        ExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            expr_uses_var_as_index(cond, var)
                || block_uses_var_as_index(then_block, var)
                || else_branch
                    .as_ref()
                    .is_some_and(|e| expr_uses_var_as_index(e, var))
        }
        ExprKind::Block(b) => block_uses_var_as_index(b, var),
        ExprKind::Return(Some(e)) => expr_uses_var_as_index(e, var),
        _ => false,
    }
}

fn place_root_local(place: &HirPlace) -> usize {
    match &place.kind {
        HirPlaceKind::Local(id) => *id,
        HirPlaceKind::Field { base, .. } | HirPlaceKind::Index { base, .. } => {
            place_root_local(base)
        }
    }
}

fn try_expr_root_local(expr: &Expr, checker: &FnChecker<'_>) -> Option<usize> {
    match &expr.kind {
        ExprKind::Ident(name) => checker.lookup_local(name),
        ExprKind::Field { base, .. } | ExprKind::Index { base, .. } => {
            try_expr_root_local(base, checker)
        }
        _ => None,
    }
}
