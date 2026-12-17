use std::collections::HashMap;

use ks_syntax::{
    ArgMark, AssignOp, BinOp, Block, Expr, ExprKind, FnDef, ItemKind, Module, ParamConv,
    PatternKind, Span, Stmt, StmtKind, TypeArg, TypeExpr, TypeExprKind, UnaryOp,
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

struct MethodEntry {
    fn_id: usize,
    has_self: bool,
}

pub fn check_module(module: &Module) -> Result<HirModule, SemaError> {
    let mut struct_map: HashMap<String, usize> = HashMap::new();
    let mut structs: Vec<HirStruct> = Vec::new();
    let mut enum_map: HashMap<String, usize> = HashMap::new();
    let mut enums: Vec<HirEnum> = Vec::new();
    // Unqualified variant name -> (enum_id, variant_idx)
    let mut variant_map: HashMap<String, (usize, usize)> = HashMap::new();

    // Pass 1: register struct and enum names.
    for item in &module.items {
        match &item.kind {
            ItemKind::Type(t) => {
                if struct_map.contains_key(&t.name) || enum_map.contains_key(&t.name) {
                    return Err(err(format!("duplicate type `{}`", t.name), t.span));
                }
                let id = structs.len();
                struct_map.insert(t.name.clone(), id);
                structs.push(HirStruct {
                    name: t.name.clone(),
                    fields: Vec::new(),
                });
            }
            ItemKind::Enum(e) => {
                if struct_map.contains_key(&e.name) || enum_map.contains_key(&e.name) {
                    return Err(err(format!("duplicate type `{}`", e.name), e.span));
                }
                let id = enums.len();
                enum_map.insert(e.name.clone(), id);
                enums.push(HirEnum {
                    name: e.name.clone(),
                    variants: Vec::new(),
                });
            }
            _ => {}
        }
    }

    // Pass 2: resolve struct fields and enum variants.
    for item in &module.items {
        match &item.kind {
            ItemKind::Type(t) => {
                let id = struct_map[&t.name];
                let mut fields = Vec::with_capacity(t.fields.len());
                for f in &t.fields {
                    let ty = resolve_type(&f.ty, &struct_map, &enum_map)?;
                    fields.push((f.name.clone(), ty));
                }
                structs[id].fields = fields;
            }
            ItemKind::Enum(e) => {
                let eid = enum_map[&e.name];
                let mut variants = Vec::with_capacity(e.variants.len());
                for (vidx, v) in e.variants.iter().enumerate() {
                    let mut fields = Vec::with_capacity(v.fields.len());
                    for f in &v.fields {
                        let ty = resolve_type(&f.ty, &struct_map, &enum_map)?;
                        fields.push((f.name.clone(), ty));
                    }
                    variant_map.insert(v.name.clone(), (eid, vidx));
                    variants.push(HirVariant {
                        name: v.name.clone(),
                        fields,
                    });
                }
                enums[eid].variants = variants;
            }
            _ => {}
        }
    }

    // Pass 3: register free functions and impl methods.
    let mut fn_map: HashMap<String, usize> = HashMap::new();
    let mut method_map: HashMap<(Ty, String), MethodEntry> = HashMap::new();
    let mut fn_sigs: Vec<FnSig> = Vec::new();
    let mut fn_asts: Vec<(String, bool, &FnDef)> = Vec::new();

    for item in &module.items {
        match &item.kind {
            ItemKind::Fn(f) => {
                if fn_map.contains_key(&f.name) {
                    return Err(err(format!("duplicate function `{}`", f.name), f.span));
                }
                let is_test = item.attrs.iter().any(|a| a.name == "test");
                let mut params = Vec::with_capacity(f.params.len());
                for p in &f.params {
                    let ty = resolve_type(&p.ty, &struct_map, &enum_map)?;
                    params.push((p.conv, ty));
                }
                let ret_ty = match &f.ret_ty {
                    Some(t) => resolve_type(t, &struct_map, &enum_map)?,
                    None => Ty::Unit,
                };
                if is_test && (!params.is_empty() || ret_ty != Ty::Unit) {
                    return Err(err(
                        "`@test` functions must take no parameters and return `()`",
                        f.span,
                    ));
                }
                let id = fn_sigs.len();
                fn_map.insert(f.name.clone(), id);
                fn_sigs.push(FnSig { params, ret_ty });
                fn_asts.push((f.name.clone(), is_test, f));
            }
            ItemKind::Impl(imp) => {
                let target_ty = if let Some(&sid) = struct_map.get(&imp.target) {
                    Ty::Struct(sid)
                } else if let Some(&eid) = enum_map.get(&imp.target) {
                    Ty::Enum(eid)
                } else {
                    return Err(err(
                        format!("unknown impl target type `{}`", imp.target),
                        imp.span,
                    ));
                };
                for m in &imp.methods {
                    let key = (target_ty.clone(), m.name.clone());
                    if method_map.contains_key(&key) {
                        return Err(err(
                            format!("duplicate method `{}` on `{}`", m.name, imp.target),
                            m.span,
                        ));
                    }
                    let has_self = m.params.first().is_some_and(|p| p.is_self);
                    let mut params = Vec::with_capacity(m.params.len());
                    for p in &m.params {
                        let ty = resolve_type(&p.ty, &struct_map, &enum_map)?;
                        params.push((p.conv, ty));
                    }
                    let ret_ty = match &m.ret_ty {
                        Some(t) => resolve_type(t, &struct_map, &enum_map)?,
                        None => Ty::Unit,
                    };
                    let id = fn_sigs.len();
                    let mangled = format!("{}__{}", imp.target, m.name);
                    method_map.insert(
                        key,
                        MethodEntry {
                            fn_id: id,
                            has_self,
                        },
                    );
                    fn_sigs.push(FnSig { params, ret_ty });
                    fn_asts.push((mangled, false, m));
                }
            }
            _ => {}
        }
    }

    // Pass 4: type-check each function/method body.
    let mut functions = Vec::with_capacity(fn_asts.len());
    for (fn_id, (mangled_name, is_test, f)) in fn_asts.iter().enumerate() {
        let mut checker = FnChecker {
            structs: &structs,
            struct_map: &struct_map,
            enums: &enums,
            enum_map: &enum_map,
            variant_map: &variant_map,
            fn_map: &fn_map,
            method_map: &method_map,
            fn_sigs: &fn_sigs,
            ret_ty: fn_sigs[fn_id].ret_ty.clone(),
            locals: Vec::new(),
            moved: Vec::new(),
            scopes: vec![HashMap::new()],
        };
        let mut hir_params = Vec::with_capacity(f.params.len());
        for (idx, p) in f.params.iter().enumerate() {
            let (conv, ty) = fn_sigs[fn_id].params[idx].clone();
            let is_param_ptr = matches!(conv, ParamConv::Inout) || ty.is_aggregate();
            let mutable = matches!(conv, ParamConv::Inout | ParamConv::Sink);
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
                    body.ty.display(&structs, &enums),
                    checker.ret_ty.display(&structs, &enums)
                ),
                f.body.span,
            ));
        }
        functions.push(HirFn {
            name: mangled_name.clone(),
            is_test: *is_test,
            params: hir_params,
            ret_ty: checker.ret_ty,
            locals: checker.locals,
            body,
        });
    }

    Ok(HirModule {
        structs,
        enums,
        functions,
    })
}

fn resolve_type(
    ty: &TypeExpr,
    struct_map: &HashMap<String, usize>,
    enum_map: &HashMap<String, usize>,
) -> Result<Ty, SemaError> {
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
                    TypeArg::Type(t) => resolve_type(t, struct_map, enum_map)?,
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
                } else if let Some(&id) = enum_map.get(other) {
                    Ok(Ty::Enum(id))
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
    enums: &'a [HirEnum],
    enum_map: &'a HashMap<String, usize>,
    variant_map: &'a HashMap<String, (usize, usize)>,
    fn_map: &'a HashMap<String, usize>,
    method_map: &'a HashMap<(Ty, String), MethodEntry>,
    fn_sigs: &'a [FnSig],
    ret_ty: Ty,
    locals: Vec<HirLocal>,
    moved: Vec<bool>,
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
        self.moved.push(false);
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

    fn check_not_moved(&self, local_id: usize, span: Span) -> Result<(), SemaError> {
        if self.moved[local_id] {
            return Err(err(
                format!("use of moved value `{}`", self.locals[local_id].name),
                span,
            ));
        }
        Ok(())
    }

    fn mark_moved(&mut self, local_id: usize) {
        self.moved[local_id] = true;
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
                    Some(t) => Some(resolve_type(t, self.struct_map, self.enum_map)?),
                    None => None,
                };
                let val = self.check_expr(value, expected.as_ref())?;
                if let Some(exp) = &expected
                    && &val.ty != exp
                {
                    return Err(err(
                        format!(
                            "type mismatch: expected `{}`, found `{}`",
                            exp.display(self.structs, self.enums),
                            val.ty.display(self.structs, self.enums)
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
                // Direct reassignment (`x = val`) reinitializes a moved `var` binding.
                let is_direct_reinit =
                    *op == AssignOp::Assign && matches!(target.kind, ExprKind::Ident(_));
                let place = self.check_place_inner(target, !is_direct_reinit)?;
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
                            place.ty.display(self.structs, self.enums),
                            val.ty.display(self.structs, self.enums)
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
                if is_direct_reinit {
                    self.moved[root] = false;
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
                            loop_ty.display(self.structs, self.enums)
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
                "u8" => Some(Ty::U8),
                _ => None,
            },
            ExprKind::Ident(name) => self
                .lookup_local(name)
                .map(|id| self.locals[id].ty.clone())
                .filter(|t| matches!(t, Ty::Usize | Ty::I64 | Ty::U8)),
            ExprKind::Binary { lhs, rhs, .. } => {
                self.infer_int_hint(lhs).or_else(|| self.infer_int_hint(rhs))
            }
            _ => None,
        }
    }

    fn check_place(&mut self, expr: &Expr) -> Result<HirPlace, SemaError> {
        self.check_place_inner(expr, true)
    }

    fn check_place_inner(
        &mut self,
        expr: &Expr,
        require_live: bool,
    ) -> Result<HirPlace, SemaError> {
        match &expr.kind {
            ExprKind::Ident(name) => {
                let id = self
                    .lookup_local(name)
                    .ok_or_else(|| err(format!("undefined variable `{name}`"), expr.span))?;
                if require_live {
                    self.check_not_moved(id, expr.span)?;
                }
                Ok(HirPlace {
                    kind: HirPlaceKind::Local(id),
                    ty: self.locals[id].ty.clone(),
                    span: expr.span,
                })
            }
            ExprKind::Field { base, field } => {
                let b = self.check_place_inner(base, require_live)?;
                let Ty::Struct(sid) = b.ty else {
                    return Err(err(
                        format!(
                            "field access `.{field}` on non-struct type `{}`",
                            b.ty.display(self.structs, self.enums)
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
                let b = self.check_place_inner(base, require_live)?;
                let Ty::Array { elem, .. } = &b.ty else {
                    return Err(err(
                        format!(
                            "cannot index type `{}`",
                            b.ty.display(self.structs, self.enums)
                        ),
                        expr.span,
                    ));
                };
                let elem_ty = (**elem).clone();
                let idx = self.check_expr(index, Some(&Ty::Usize))?;
                if idx.ty != Ty::Usize {
                    return Err(err(
                        format!(
                            "array index must be `usize`, found `{}`",
                            idx.ty.display(self.structs, self.enums)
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
            ExprKind::Move(inner) => {
                let val = self.check_expr(inner, expected)?;
                if let Some(root) = try_expr_root_local(inner, self) {
                    self.mark_moved(root);
                }
                Ok(val)
            }
            ExprKind::Ident(name) => {
                if self.lookup_local(name).is_some() {
                    let place = self.check_place(expr)?;
                    let ty = place.ty.clone();
                    return Ok(HirExpr {
                        kind: HirExprKind::Place(place),
                        ty,
                        span,
                    });
                }
                // Check unit enum variant (e.g. `Empty`)
                if let Some(&(eid, vidx)) = self.variant_map.get(name) {
                    if !self.enums[eid].variants[vidx].fields.is_empty() {
                        return Err(err(
                            format!("enum variant `{name}` requires field arguments"),
                            span,
                        ));
                    }
                    return Ok(HirExpr {
                        kind: HirExprKind::EnumLit {
                            enum_id: eid,
                            variant_idx: vidx,
                            fields: Vec::new(),
                        },
                        ty: Ty::Enum(eid),
                        span,
                    });
                }
                Err(err(format!("undefined variable `{name}`"), span))
            }
            ExprKind::Field { base, field } => {
                // Qualified unit enum variant: `Shape.Empty`
                if let ExprKind::Ident(ename) = &base.kind
                    && let Some(&eid) = self.enum_map.get(ename)
                {
                    let (vidx, vdef) = self.enums[eid]
                        .variants
                        .iter()
                        .enumerate()
                        .find(|(_, v)| v.name == *field)
                        .ok_or_else(|| {
                            err(format!("no variant `{field}` on enum `{ename}`"), span)
                        })?;
                    if !vdef.fields.is_empty() {
                        return Err(err(
                            format!("enum variant `{ename}.{field}` requires field arguments"),
                            span,
                        ));
                    }
                    return Ok(HirExpr {
                        kind: HirExprKind::EnumLit {
                            enum_id: eid,
                            variant_idx: vidx,
                            fields: Vec::new(),
                        },
                        ty: Ty::Enum(eid),
                        span,
                    });
                }
                let place = self.check_place(expr)?;
                let ty = place.ty.clone();
                Ok(HirExpr {
                    kind: HirExprKind::Place(place),
                    ty,
                    span,
                })
            }
            ExprKind::Index { .. } => {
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
                                elem_ty.display(self.structs, self.enums),
                                he.ty.display(self.structs, self.enums)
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
                if let Some(&sid) = self.struct_map.get(name) {
                    let sdef = &self.structs[sid];
                    let ordered = self.check_named_fields(name, &sdef.fields, fields, span)?;
                    return Ok(HirExpr {
                        kind: HirExprKind::StructLit {
                            struct_id: sid,
                            fields: ordered,
                        },
                        ty: Ty::Struct(sid),
                        span,
                    });
                }
                if let Some(&(eid, vidx)) = self.variant_map.get(name) {
                    let vdef = &self.enums[eid].variants[vidx];
                    let ordered = self.check_named_fields(name, &vdef.fields, fields, span)?;
                    return Ok(HirExpr {
                        kind: HirExprKind::EnumLit {
                            enum_id: eid,
                            variant_idx: vidx,
                            fields: ordered,
                        },
                        ty: Ty::Enum(eid),
                        span,
                    });
                }
                Err(err(format!("unknown struct or variant `{name}`"), span))
            }
            ExprKind::Call { callee, args } => {
                // Check positional enum variant constructor (e.g. `Circle(2.0)`).
                if !self.fn_map.contains_key(callee)
                    && let Some(&(eid, vidx)) = self.variant_map.get(callee)
                {
                    return self.check_variant_call(eid, vidx, args, span);
                }
                self.check_call(callee, args, span)
            }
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
                            l.ty.display(self.structs, self.enums),
                            r.ty.display(self.structs, self.enums)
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
                let saved_moved = self.moved.clone();
                let tb = self.check_block(then_block, expected)?;
                let then_moved = self.moved.clone();

                self.moved[..saved_moved.len()].copy_from_slice(&saved_moved);
                let eb = match else_branch {
                    Some(e) => {
                        let he = self.check_expr(e, Some(&tb.ty))?;
                        if he.ty != tb.ty {
                            return Err(err(
                                format!(
                                    "`if`/`else` branch mismatch: `{}` vs `{}`",
                                    tb.ty.display(self.structs, self.enums),
                                    he.ty.display(self.structs, self.enums)
                                ),
                                e.span,
                            ));
                        }
                        Some(Box::new(he))
                    }
                    None => None,
                };
                // Conservatively merge moved states: moved in either branch -> moved after if.
                for i in 0..saved_moved.len() {
                    self.moved[i] = then_moved[i] || self.moved[i];
                }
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
            ExprKind::Match { scrutinee, arms } => {
                self.check_match(scrutinee, arms, expected, span)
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
                                    expected_ret.display(self.structs, self.enums),
                                    he.ty.display(self.structs, self.enums)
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

    fn check_named_fields(
        &mut self,
        owner: &str,
        expected_fields: &[(String, Ty)],
        inits: &[ks_syntax::FieldInit],
        span: Span,
    ) -> Result<Vec<HirExpr>, SemaError> {
        if inits.len() != expected_fields.len() {
            return Err(err(
                format!(
                    "`{owner}` expects {} fields, got {}",
                    expected_fields.len(),
                    inits.len()
                ),
                span,
            ));
        }
        let mut ordered: Vec<Option<HirExpr>> = vec![None; expected_fields.len()];
        for f in inits {
            let (idx, (_, fty)) = expected_fields
                .iter()
                .enumerate()
                .find(|(_, (n, _))| n == &f.name)
                .ok_or_else(|| err(format!("no field `{}` on `{owner}`", f.name), f.span))?;
            if ordered[idx].is_some() {
                return Err(err(format!("duplicate field `{}`", f.name), f.span));
            }
            let val = self.check_expr(&f.value, Some(fty))?;
            if &val.ty != fty {
                return Err(err(
                    format!(
                        "field `{}` expects `{}`, found `{}`",
                        f.name,
                        fty.display(self.structs, self.enums),
                        val.ty.display(self.structs, self.enums)
                    ),
                    f.value.span,
                ));
            }
            ordered[idx] = Some(val);
        }
        Ok(ordered.into_iter().map(Option::unwrap).collect())
    }

    fn check_variant_call(
        &mut self,
        eid: usize,
        vidx: usize,
        args: &[ks_syntax::CallArg],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let vdef = &self.enums[eid].variants[vidx];
        if args.len() != vdef.fields.len() {
            return Err(err(
                format!(
                    "variant `{}` expects {} arguments, got {}",
                    vdef.name,
                    vdef.fields.len(),
                    args.len()
                ),
                span,
            ));
        }
        let mut ordered: Vec<Option<HirExpr>> = vec![None; vdef.fields.len()];
        for (pos, arg) in args.iter().enumerate() {
            let (idx, fty) = if let Some(name) = &arg.name {
                let (i, (_, t)) = vdef
                    .fields
                    .iter()
                    .enumerate()
                    .find(|(_, (n, _))| n == name)
                    .ok_or_else(|| {
                        err(format!("no field `{name}` on variant `{}`", vdef.name), arg.span)
                    })?;
                (i, t.clone())
            } else {
                (pos, vdef.fields[pos].1.clone())
            };
            let val = self.check_expr(&arg.expr, Some(&fty))?;
            if val.ty != fty {
                return Err(err(
                    format!(
                        "variant field type mismatch: expected `{}`, found `{}`",
                        fty.display(self.structs, self.enums),
                        val.ty.display(self.structs, self.enums)
                    ),
                    arg.span,
                ));
            }
            ordered[idx] = Some(val);
        }
        Ok(HirExpr {
            kind: HirExprKind::EnumLit {
                enum_id: eid,
                variant_idx: vidx,
                fields: ordered.into_iter().map(Option::unwrap).collect(),
            },
            ty: Ty::Enum(eid),
            span,
        })
    }

    fn check_match(
        &mut self,
        scrutinee: &Expr,
        arms: &[ks_syntax::MatchArm],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        if arms.is_empty() {
            return Err(err("`match` must have at least one arm", span));
        }
        let scr = self.check_expr(scrutinee, None)?;
        let scr_ty = scr.ty.clone();
        let saved_moved = self.moved.clone();
        let mut merged_moved = saved_moved.clone();

        let mut hir_arms = Vec::with_capacity(arms.len());
        let mut result_ty: Option<Ty> = expected.cloned();

        for arm in arms {
            self.moved[..saved_moved.len()].copy_from_slice(&saved_moved);
            self.scopes.push(HashMap::new());
            let hir_pat = self.check_pattern(&arm.pattern, &scr_ty)?;
            let body = self.check_expr(&arm.body, result_ty.as_ref())?;
            self.scopes.pop();

            if let Some(ref rt) = result_ty {
                if &body.ty != rt {
                    return Err(err(
                        format!(
                            "`match` arm type mismatch: expected `{}`, found `{}`",
                            rt.display(self.structs, self.enums),
                            body.ty.display(self.structs, self.enums)
                        ),
                        arm.body.span,
                    ));
                }
            } else {
                result_ty = Some(body.ty.clone());
            }

            for i in 0..saved_moved.len() {
                merged_moved[i] |= self.moved[i];
            }
            hir_arms.push(HirMatchArm {
                pattern: hir_pat,
                body,
            });
        }

        self.moved[..saved_moved.len()].copy_from_slice(&merged_moved);
        check_exhaustiveness(&scr_ty, &hir_arms, self.enums, span)?;

        Ok(HirExpr {
            kind: HirExprKind::Match {
                scrutinee: Box::new(scr),
                arms: hir_arms,
            },
            ty: result_ty.unwrap_or(Ty::Unit),
            span,
        })
    }

    fn check_pattern(
        &mut self,
        pat: &ks_syntax::Pattern,
        scr_ty: &Ty,
    ) -> Result<HirPattern, SemaError> {
        match &pat.kind {
            PatternKind::Wildcard => Ok(HirPattern::Wildcard),
            PatternKind::Ident(name) => {
                let id = self.add_local(name.clone(), scr_ty.clone(), false, false);
                Ok(HirPattern::Bind(id))
            }
            PatternKind::BoolLit(b) => {
                if *scr_ty != Ty::Bool {
                    return Err(err("bool pattern on non-`bool` scrutinee", pat.span));
                }
                Ok(HirPattern::BoolLit(*b))
            }
            PatternKind::IntLit(n) => {
                if !matches!(scr_ty, Ty::I64 | Ty::Usize | Ty::U8) {
                    return Err(err("integer pattern on non-integer scrutinee", pat.span));
                }
                Ok(HirPattern::IntLit(*n))
            }
            PatternKind::Variant {
                enum_name,
                variant,
                bindings,
            } => {
                let Ty::Enum(eid) = *scr_ty else {
                    return Err(err(
                        format!(
                            "variant pattern `{variant}` on non-enum type `{}`",
                            scr_ty.display(self.structs, self.enums)
                        ),
                        pat.span,
                    ));
                };
                if let Some(en) = enum_name
                    && en != &self.enums[eid].name
                {
                    return Err(err(
                        format!(
                            "pattern enum `{en}` does not match scrutinee `{}`",
                            self.enums[eid].name
                        ),
                        pat.span,
                    ));
                }
                let (vidx, vdef) = self.enums[eid]
                    .variants
                    .iter()
                    .enumerate()
                    .find(|(_, v)| v.name == *variant)
                    .ok_or_else(|| {
                        err(
                            format!("no variant `{variant}` on enum `{}`", self.enums[eid].name),
                            pat.span,
                        )
                    })?;
                if bindings.len() != vdef.fields.len() {
                    return Err(err(
                        format!(
                            "variant `{variant}` has {} fields, pattern has {}",
                            vdef.fields.len(),
                            bindings.len()
                        ),
                        pat.span,
                    ));
                }
                let mut hir_bindings = Vec::with_capacity(bindings.len());
                for (bname, (_, fty)) in bindings.iter().zip(vdef.fields.iter()) {
                    if bname == "_" {
                        hir_bindings.push(None);
                    } else {
                        let id = self.add_local(bname.clone(), fty.clone(), false, false);
                        hir_bindings.push(Some(id));
                    }
                }
                Ok(HirPattern::Variant {
                    enum_id: eid,
                    variant_idx: vidx,
                    bindings: hir_bindings,
                })
            }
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
            "assert" => (
                HirCallee::Builtin(Builtin::Assert),
                vec![(ParamConv::Let, Ty::Bool)],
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

        self.check_call_with_sig(callee, hir_callee, &param_sigs, ret_ty, args, span)
    }

    fn check_call_with_sig(
        &mut self,
        callee_name: &str,
        hir_callee: HirCallee,
        param_sigs: &[(ParamConv, Ty)],
        ret_ty: Ty,
        args: &[ks_syntax::CallArg],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        if args.len() != param_sigs.len() {
            return Err(err(
                format!(
                    "`{callee_name}` expects {} arguments, got {}",
                    param_sigs.len(),
                    args.len()
                ),
                span,
            ));
        }

        let mut inout_roots: Vec<(usize, Span)> = Vec::new();
        let mut read_roots: Vec<(usize, Span)> = Vec::new();
        let mut to_move: Vec<usize> = Vec::new();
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
                                pty.display(self.structs, self.enums),
                                place.ty.display(self.structs, self.enums)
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
                (ParamConv::Sink, mark) => {
                    let is_place = try_expr_root_local(&arg.expr, self);
                    if is_place.is_some() && mark != ArgMark::Move {
                        return Err(err(
                            "parameter is `sink`; call site must mark moved variable with `move`",
                            arg.span,
                        ));
                    }
                    let val = self.check_expr(&arg.expr, Some(pty))?;
                    if &val.ty != pty {
                        return Err(err(
                            format!(
                                "argument type mismatch: expected `{}`, found `{}`",
                                pty.display(self.structs, self.enums),
                                val.ty.display(self.structs, self.enums)
                            ),
                            arg.span,
                        ));
                    }
                    if let Some(root) = is_place {
                        read_roots.push((root, arg.span));
                        to_move.push(root);
                    }
                    hir_args.push(HirArg::Value(val));
                }
                (ParamConv::Let, _) => {
                    if let Some(root) = try_expr_root_local(&arg.expr, self) {
                        read_roots.push((root, arg.span));
                    }
                    let val = self.check_expr(&arg.expr, Some(pty))?;
                    if &val.ty != pty {
                        return Err(err(
                            format!(
                                "argument type mismatch: expected `{}`, found `{}`",
                                pty.display(self.structs, self.enums),
                                val.ty.display(self.structs, self.enums)
                            ),
                            arg.span,
                        ));
                    }
                    hir_args.push(HirArg::Value(val));
                }
            }
        }

        // Check exclusivity: no overlapping inout arguments.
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

        for root in to_move {
            self.mark_moved(root);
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
        // 1. `Array.filled(x)`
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
                        elem.display(self.structs, self.enums),
                        val.ty.display(self.structs, self.enums)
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

        // 2. Qualified enum variant constructor: `Shape.Circle(r: 2.0)` or `Shape.Circle(2.0)`
        if let ExprKind::Ident(ename) = &base.kind
            && let Some(&eid) = self.enum_map.get(ename)
            && let Some(vidx) = self.enums[eid]
                .variants
                .iter()
                .position(|v| v.name == method)
        {
            return self.check_variant_call(eid, vidx, args, span);
        }

        // 3. Associated function on a type: `Point.new(...)`
        if let ExprKind::Ident(tname) = &base.kind {
            let assoc_ty = self
                .struct_map
                .get(tname)
                .map(|&id| Ty::Struct(id))
                .or_else(|| self.enum_map.get(tname).map(|&id| Ty::Enum(id)));
            if let Some(tty) = assoc_ty
                && let Some(entry) = self.method_map.get(&(tty, method.to_string()))
                && !entry.has_self
            {
                let fid = entry.fn_id;
                let sig = &self.fn_sigs[fid];
                let params = sig.params.clone();
                let ret = sig.ret_ty.clone();
                return self.check_call_with_sig(
                    method,
                    HirCallee::Fn(fid),
                    &params,
                    ret,
                    args,
                    span,
                );
            }
        }

        // 4. Explicit `.copy()` (SPEC §6 item 2)
        if method == "copy" {
            if !args.is_empty() {
                return Err(err("`.copy()` takes no arguments", span));
            }
            return self.check_expr(base, expected);
        }

        // 5. Numeric conversion methods (SPEC §3)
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
                        recv.ty.display(self.structs, self.enums)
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

        // 6. Instance method on struct/enum (`impl T { fn m(self / inout self / sink self, ...) }`)
        let recv_ty = self.peek_expr_type(base)?;
        if let Some(entry) = self.method_map.get(&(recv_ty.clone(), method.to_string()))
            && entry.has_self
        {
            let fid = entry.fn_id;
            let sig = &self.fn_sigs[fid];
            let recv_conv = sig.params[0].0;
            let rest_params = sig.params[1..].to_vec();
            let ret_ty = sig.ret_ty.clone();

            if args.len() != rest_params.len() {
                return Err(err(
                    format!(
                        "method `{method}` expects {} arguments, got {}",
                        rest_params.len(),
                        args.len()
                    ),
                    span,
                ));
            }

            let mut all_args = Vec::with_capacity(args.len() + 1);
            let mut move_recv: Option<usize> = None;
            let mut recv_inout_root: Option<usize> = None;

            match recv_conv {
                ParamConv::Inout => {
                    // SPEC §3: mutating method call `list.push(x)` has no `&`, but receiver must be `var`/`inout`.
                    let place = self.check_place(base)?;
                    let root = place_root_local(&place);
                    if !self.locals[root].mutable {
                        return Err(err(
                            format!(
                                "cannot call mutating method `{method}` on immutable `{}` (declare with `var`)",
                                self.locals[root].name
                            ),
                            base.span,
                        ));
                    }
                    recv_inout_root = Some(root);
                    all_args.push(HirArg::Inout(place));
                }
                ParamConv::Sink => {
                    let root = try_expr_root_local(base, self);
                    let val = self.check_expr(base, Some(&recv_ty))?;
                    move_recv = root;
                    all_args.push(HirArg::Value(val));
                }
                ParamConv::Let => {
                    let val = self.check_expr(base, Some(&recv_ty))?;
                    all_args.push(HirArg::Value(val));
                }
            }

            // Check remaining arguments via check_call_with_sig's rules.
            let dummy = self.check_call_with_sig(
                method,
                HirCallee::Fn(fid),
                &rest_params,
                ret_ty.clone(),
                args,
                span,
            )?;
            if let HirExprKind::Call {
                args: mut rest_hir, ..
            } = dummy.kind
            {
                // Check exclusivity between `inout self` and remaining args
                if let Some(r_self) = recv_inout_root {
                    for a in args {
                        if try_expr_root_local(&a.expr, self) == Some(r_self) {
                            return Err(err(
                                format!(
                                    "exclusivity violation: `{}` is mutated as `inout self` and also passed as an argument",
                                    self.locals[r_self].name
                                ),
                                a.span,
                            ));
                        }
                    }
                }
                all_args.append(&mut rest_hir);
            }

            if let Some(r) = move_recv {
                self.mark_moved(r);
            }

            return Ok(HirExpr {
                kind: HirExprKind::Call {
                    callee: HirCallee::Fn(fid),
                    args: all_args,
                },
                ty: ret_ty,
                span,
            });
        }

        Err(err(format!("unknown method `.{method}()`"), span))
    }

    fn peek_expr_type(&mut self, expr: &Expr) -> Result<Ty, SemaError> {
        // Non-consuming type lookup for method receiver dispatch.
        let saved_moved = self.moved.clone();
        let res = self.check_expr(expr, None).map(|e| e.ty);
        self.moved[..saved_moved.len()].copy_from_slice(&saved_moved);
        res
    }
}

/// Maranget-style pattern exhaustiveness check (SPEC §3: non-exhaustive match is a compile error).
fn check_exhaustiveness(
    scr_ty: &Ty,
    arms: &[HirMatchArm],
    enums: &[HirEnum],
    span: Span,
) -> Result<(), SemaError> {
    let has_wildcard = arms
        .iter()
        .any(|a| matches!(a.pattern, HirPattern::Wildcard | HirPattern::Bind(_)));
    if has_wildcard {
        return Ok(());
    }

    match scr_ty {
        Ty::Bool => {
            let has_true = arms
                .iter()
                .any(|a| matches!(a.pattern, HirPattern::BoolLit(true)));
            let has_false = arms
                .iter()
                .any(|a| matches!(a.pattern, HirPattern::BoolLit(false)));
            if !has_true || !has_false {
                return Err(err("non-exhaustive `match` on `bool`", span));
            }
            Ok(())
        }
        Ty::Enum(eid) => {
            let edef = &enums[*eid];
            let mut covered = vec![false; edef.variants.len()];
            for arm in arms {
                if let HirPattern::Variant { variant_idx, .. } = arm.pattern {
                    covered[variant_idx] = true;
                }
            }
            let missing: Vec<&str> = edef
                .variants
                .iter()
                .enumerate()
                .filter(|(i, _)| !covered[*i])
                .map(|(_, v)| v.name.as_str())
                .collect();
            if !missing.is_empty() {
                return Err(err(
                    format!(
                        "non-exhaustive `match` on `{}`: missing {}",
                        edef.name,
                        missing.join(", ")
                    ),
                    span,
                ));
            }
            Ok(())
        }
        _ => Err(err(
            "non-exhaustive `match`: add a wildcard `_ => ...` arm",
            span,
        )),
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
        ExprKind::Match { scrutinee, arms } => {
            expr_uses_var_as_index(scrutinee, var)
                || arms.iter().any(|a| expr_uses_var_as_index(&a.body, var))
        }
        ExprKind::Block(b) => block_uses_var_as_index(b, var),
        ExprKind::Return(Some(e)) => expr_uses_var_as_index(e, var),
        ExprKind::Move(e) => expr_uses_var_as_index(e, var),
        _ => false,
    }
}
