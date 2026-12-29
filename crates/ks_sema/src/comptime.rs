//! Compile-time HIR interpreter (`comptime`).
//!
//! Evaluates typed, monomorphized HIR expressions and blocks deterministically at
//! compile time with strict sandboxing (no I/O, no raw heap memory) and bounded
//! execution (`MAX_STEPS`, `MAX_RECURSION`).

use ks_syntax::{AssignOp, BinOp, Span, UnaryOp};

use crate::check::{err, SemaError};
use crate::hir::*;

pub const MAX_STEPS: usize = 1_000_000;
pub const MAX_RECURSION: usize = 64;

/// The error at a call of a function that failed its check, or that is being checked.
pub(crate) const NO_BODY: &str = "comptime error: called function body is not available at comptime";

/// A compile-time value produced by the HIR interpreter.
///
/// Implements `Eq` and `Hash` (floats stored as raw IEEE-754 `u64` bits) so
/// comptime values can directly key monomorphization caches.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ComptimeVal {
    Unit,
    Bool(bool),
    Char(u32),
    Int { val: i128, ty: Ty },
    UInt { val: u128, ty: Ty },
    Float { bits: u64, ty: Ty },
    Str(String),
    Tuple(Vec<ComptimeVal>),
    Array(Vec<ComptimeVal>),
    Struct {
        struct_id: usize,
        fields: Vec<ComptimeVal>,
    },
    Enum {
        enum_id: usize,
        variant_idx: usize,
        fields: Vec<ComptimeVal>,
    },
}

impl ComptimeVal {
    /// As a length or an index. One from 2^63 on is a difference below 0.
    pub fn as_usize(&self) -> Option<usize> {
        match self {
            ComptimeVal::UInt { val, .. } => i64::try_from(*val).ok().map(|n| n as usize),
            ComptimeVal::Int { val, .. } if *val >= 0 => usize::try_from(*val).ok(),
            _ => None,
        }
    }

    pub fn mangle_suffix(&self) -> String {
        match self {
            ComptimeVal::Unit => "unit".into(),
            ComptimeVal::Bool(b) => if *b { "true" } else { "false" }.into(),
            ComptimeVal::Char(c) => format!("c{c}"),
            ComptimeVal::Int { val, .. } => {
                if *val < 0 {
                    format!("n{}", val.unsigned_abs())
                } else {
                    format!("{val}")
                }
            }
            ComptimeVal::UInt { val, .. } => format!("{val}"),
            ComptimeVal::Float { bits, .. } => format!("f{bits:x}"),
            ComptimeVal::Str(s) => {
                let mut h: u64 = 0xcbf29ce484222325;
                for b in s.as_bytes() {
                    h ^= *b as u64;
                    h = h.wrapping_mul(0x100000001b3);
                }
                format!("s{h:x}")
            }
            ComptimeVal::Tuple(es) => {
                let parts: Vec<String> = es.iter().map(|e| e.mangle_suffix()).collect();
                format!("t_{}", parts.join("_"))
            }
            ComptimeVal::Array(es) => {
                let mut h: u64 = 0xcbf29ce484222325;
                for e in es {
                    for b in e.mangle_suffix().as_bytes() {
                        h ^= *b as u64;
                        h = h.wrapping_mul(0x100000001b3);
                    }
                    h ^= 0xff;
                    h = h.wrapping_mul(0x100000001b3);
                }
                format!("a{}_{h:x}", es.len())
            }
            ComptimeVal::Struct { struct_id, fields } => {
                let parts: Vec<String> = fields.iter().map(|e| e.mangle_suffix()).collect();
                format!("S{struct_id}_{}", parts.join("_"))
            }
            ComptimeVal::Enum {
                enum_id,
                variant_idx,
                fields,
            } => {
                let parts: Vec<String> = fields.iter().map(|e| e.mangle_suffix()).collect();
                format!("E{enum_id}v{variant_idx}_{}", parts.join("_"))
            }
        }
    }

    /// Converts a compile-time value into a pure HIR literal expression.
    pub fn to_hir_expr(&self, ty: &Ty, span: Span) -> HirExpr {
        let kind = match self {
            ComptimeVal::Unit => HirExprKind::UnitLit,
            ComptimeVal::Bool(b) => HirExprKind::BoolLit(*b),
            ComptimeVal::Char(c) => HirExprKind::CharLit(*c),
            ComptimeVal::Int { val, ty: ity } => match ity {
                Ty::I64 => HirExprKind::IntLit(*val as i64),
                _ => HirExprKind::IntVal(*val as u128),
            },
            ComptimeVal::UInt { val, ty: uty } => match uty {
                Ty::U8 => HirExprKind::U8Lit(*val as u8),
                Ty::Usize => HirExprKind::UsizeLit(*val as u64),
                _ => HirExprKind::IntVal(*val),
            },
            ComptimeVal::Float { bits, .. } => HirExprKind::FloatLit(f64::from_bits(*bits)),
            ComptimeVal::Str(s) => HirExprKind::StrLit(s.clone()),
            ComptimeVal::Tuple(elems) => {
                let Ty::Tuple(elem_tys) = ty else {
                    unreachable!("expected tuple type for ComptimeVal::Tuple");
                };
                HirExprKind::TupleLit(
                    elems
                        .iter()
                        .zip(elem_tys.iter())
                        .map(|(v, et)| v.to_hir_expr(et, span))
                        .collect(),
                )
            }
            ComptimeVal::Array(elems) => {
                let Ty::Array { elem, .. } = ty else {
                    unreachable!("expected array type for ComptimeVal::Array");
                };
                HirExprKind::ArrayLit(
                    elems
                        .iter()
                        .map(|v| v.to_hir_expr(elem, span))
                        .collect(),
                )
            }
            ComptimeVal::Struct { struct_id, fields } => {
                // Field types are resolved by callers that pass HirStruct metadata;
                // each ComptimeVal carries its own primitive/struct/enum type tag.
                HirExprKind::StructLit {
                    struct_id: *struct_id,
                    fields: fields
                        .iter()
                        .map(|v| {
                            let ft = v.inferred_ty();
                            v.to_hir_expr(&ft, span)
                        })
                        .collect(),
                    order: Vec::new(),
                }
            }
            ComptimeVal::Enum {
                enum_id,
                variant_idx,
                fields,
            } => HirExprKind::EnumLit {
                enum_id: *enum_id,
                variant_idx: *variant_idx,
                fields: fields
                    .iter()
                    .map(|v| {
                        let ft = v.inferred_ty();
                        v.to_hir_expr(&ft, span)
                    })
                    .collect(),
                order: Vec::new(),
            },
        };
        HirExpr {
            kind,
            ty: ty.clone(),
            span,
        }
    }

    pub fn inferred_ty(&self) -> Ty {
        match self {
            ComptimeVal::Unit => Ty::Unit,
            ComptimeVal::Bool(_) => Ty::Bool,
            ComptimeVal::Char(_) => Ty::Char,
            ComptimeVal::Int { ty, .. } => ty.clone(),
            ComptimeVal::UInt { ty, .. } => ty.clone(),
            ComptimeVal::Float { ty, .. } => ty.clone(),
            ComptimeVal::Str(_) => Ty::Str,
            ComptimeVal::Tuple(es) => Ty::Tuple(es.iter().map(|e| e.inferred_ty()).collect()),
            ComptimeVal::Array(es) => Ty::Array {
                elem: Box::new(es.first().map(|e| e.inferred_ty()).unwrap_or(Ty::Unit)),
                len: es.len(),
            },
            ComptimeVal::Struct { struct_id, .. } => Ty::Struct(*struct_id),
            ComptimeVal::Enum { enum_id, .. } => Ty::Enum(*enum_id),
        }
    }
}

enum Flow {
    Val(ComptimeVal),
    Return(ComptimeVal),
    Break,
    Continue,
}

pub struct ComptimeEval<'a> {
    functions: &'a [Option<HirFn>],
    /// The module of the code that runs, or `None` for std.
    module: Option<usize>,
    steps: usize,
    depth: usize,
}

impl<'a> ComptimeEval<'a> {
    pub fn new(functions: &'a [Option<HirFn>], module: Option<usize>) -> Self {
        Self {
            functions,
            module,
            steps: 0,
            depth: 0,
        }
    }

    pub fn eval_expr(
        &mut self,
        expr: &HirExpr,
        locals: &mut Vec<ComptimeVal>,
    ) -> Result<ComptimeVal, SemaError> {
        match self.eval_expr_flow(expr, locals)? {
            Flow::Val(v) | Flow::Return(v) => Ok(v),
            Flow::Break | Flow::Continue => Err(err(
                "comptime error: `break`/`continue` escaped enclosing loop",
                expr.span,
            )),
        }
    }

    pub fn eval_block(
        &mut self,
        block: &HirBlock,
        locals: &mut Vec<ComptimeVal>,
    ) -> Result<ComptimeVal, SemaError> {
        match self.eval_block_flow(block, locals)? {
            Flow::Val(v) | Flow::Return(v) => Ok(v),
            Flow::Break | Flow::Continue => Err(err(
                "comptime error: `break`/`continue` escaped enclosing loop",
                Span { start: 0, end: 0 },
            )),
        }
    }

    fn tick(&mut self, span: Span) -> Result<(), SemaError> {
        self.steps += 1;
        if self.steps > MAX_STEPS {
            return Err(err(
                format!("comptime evaluation limit exceeded ({MAX_STEPS} steps)"),
                span,
            ));
        }
        Ok(())
    }

    fn ensure_local(locals: &mut Vec<ComptimeVal>, id: usize) {
        if id >= locals.len() {
            locals.resize(id + 1, ComptimeVal::Unit);
        }
    }

    fn eval_block_flow(
        &mut self,
        block: &HirBlock,
        locals: &mut Vec<ComptimeVal>,
    ) -> Result<Flow, SemaError> {
        for stmt in &block.stmts {
            match self.eval_stmt_flow(stmt, locals)? {
                Flow::Val(_) => {}
                other => return Ok(other),
            }
        }
        if let Some(tail) = &block.tail {
            self.eval_expr_flow(tail, locals)
        } else {
            Ok(Flow::Val(ComptimeVal::Unit))
        }
    }

    fn eval_stmt_flow(
        &mut self,
        stmt: &HirStmt,
        locals: &mut Vec<ComptimeVal>,
    ) -> Result<Flow, SemaError> {
        match stmt {
            HirStmt::Let { local_id, value } => {
                self.tick(value.span)?;
                let v = match self.eval_expr_flow(value, locals)? {
                    Flow::Val(v) => v,
                    other => return Ok(other),
                };
                Self::ensure_local(locals, *local_id);
                locals[*local_id] = v;
                Ok(Flow::Val(ComptimeVal::Unit))
            }
            HirStmt::Assign { target, op, value, .. } => {
                self.tick(target.span)?;
                let rhs = match self.eval_expr_flow(value, locals)? {
                    Flow::Val(v) => v,
                    other => return Ok(other),
                };
                let new_val = if *op == AssignOp::Assign {
                    rhs
                } else {
                    let cur = self.read_place(target, locals)?;
                    let bin = match op {
                        AssignOp::AddAssign => BinOp::Add,
                        AssignOp::SubAssign => BinOp::Sub,
                        AssignOp::MulAssign => BinOp::Mul,
                        AssignOp::DivAssign => BinOp::Div,
                        AssignOp::RemAssign => BinOp::Rem,
                        AssignOp::BitAndAssign => BinOp::BitAnd,
                        AssignOp::BitOrAssign => BinOp::BitOr,
                        AssignOp::BitXorAssign => BinOp::BitXor,
                        AssignOp::ShlAssign => BinOp::Shl,
                        AssignOp::ShrAssign => BinOp::Shr,
                        AssignOp::Assign => unreachable!(),
                    };
                    eval_binary(bin, cur, rhs, &target.ty, target.span)?
                };
                self.write_place(target, new_val, locals)?;
                Ok(Flow::Val(ComptimeVal::Unit))
            }
            HirStmt::For {
                var_local,
                start,
                end,
                body,
            } => {
                let s = match self.eval_expr_flow(start, locals)? {
                    Flow::Val(v) => v,
                    other => return Ok(other),
                };
                let e = match self.eval_expr_flow(end, locals)? {
                    Flow::Val(v) => v,
                    other => return Ok(other),
                };
                let (mut cur, limit, is_signed) = match (&s, &e) {
                    (ComptimeVal::Int { val: a, .. }, ComptimeVal::Int { val: b, .. }) => {
                        (*a, *b, true)
                    }
                    (ComptimeVal::UInt { val: a, .. }, ComptimeVal::UInt { val: b, .. }) => {
                        (*a as i128, *b as i128, false)
                    }
                    _ => {
                        return Err(err(
                            "comptime error: `for` range bounds must be integers",
                            start.span,
                        ))
                    }
                };
                Self::ensure_local(locals, *var_local);
                while cur < limit {
                    self.tick(start.span)?;
                    locals[*var_local] = if is_signed {
                        ComptimeVal::Int {
                            val: cur,
                            ty: start.ty.clone(),
                        }
                    } else {
                        ComptimeVal::UInt {
                            val: cur as u128,
                            ty: start.ty.clone(),
                        }
                    };
                    match self.eval_block_flow(body, locals)? {
                        Flow::Val(_) | Flow::Continue => {}
                        Flow::Break => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                    }
                    cur += 1;
                }
                Ok(Flow::Val(ComptimeVal::Unit))
            }
            HirStmt::While { cond, body } => {
                loop {
                    self.tick(cond.span)?;
                    let c = match self.eval_expr_flow(cond, locals)? {
                        Flow::Val(ComptimeVal::Bool(b)) => b,
                        Flow::Val(_) => {
                            return Err(err("comptime error: `while` condition must be `bool`", cond.span))
                        }
                        other => return Ok(other),
                    };
                    if !c {
                        break;
                    }
                    match self.eval_block_flow(body, locals)? {
                        Flow::Val(_) | Flow::Continue => {}
                        Flow::Break => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                    }
                }
                Ok(Flow::Val(ComptimeVal::Unit))
            }
            HirStmt::Loop { body, .. } => {
                loop {
                    self.tick(Span { start: 0, end: 0 })?;
                    match self.eval_block_flow(body, locals)? {
                        Flow::Val(_) | Flow::Continue => {}
                        Flow::Break => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                    }
                }
                Ok(Flow::Val(ComptimeVal::Unit))
            }
            HirStmt::Hold { .. } => Ok(Flow::Val(ComptimeVal::Unit)),
            HirStmt::BindBorrow { place, .. } => Err(err(
                "comptime error: borrowed iteration is not supported in `comptime`",
                place.span,
            )),
            HirStmt::Defer(_, span) | HirStmt::ErrDefer(_, span) => Err(err(
                "comptime error: `defer`/`errdefer` is not supported at comptime",
                *span,
            )),
            HirStmt::Expr(e) => self.eval_expr_flow(e, locals),
        }
    }

    fn eval_expr_flow(
        &mut self,
        expr: &HirExpr,
        locals: &mut Vec<ComptimeVal>,
    ) -> Result<Flow, SemaError> {
        self.tick(expr.span)?;
        match &expr.kind {
            HirExprKind::IntLit(v) => Ok(Flow::Val(ComptimeVal::Int {
                val: *v as i128,
                ty: expr.ty.clone(),
            })),
            HirExprKind::U8Lit(v) => Ok(Flow::Val(ComptimeVal::UInt {
                val: *v as u128,
                ty: Ty::U8,
            })),
            HirExprKind::UsizeLit(v) => Ok(Flow::Val(ComptimeVal::UInt {
                val: *v as u128,
                ty: Ty::Usize,
            })),
            HirExprKind::IntVal(v) => {
                if expr.ty.is_signed_int() {
                    Ok(Flow::Val(ComptimeVal::Int {
                        val: *v as i128,
                        ty: expr.ty.clone(),
                    }))
                } else {
                    Ok(Flow::Val(ComptimeVal::UInt {
                        val: *v,
                        ty: expr.ty.clone(),
                    }))
                }
            }
            HirExprKind::FloatLit(f) => Ok(Flow::Val(ComptimeVal::Float {
                bits: if expr.ty == Ty::F32 { f64::from(*f as f32) } else { *f }.to_bits(),
                ty: expr.ty.clone(),
            })),
            HirExprKind::BoolLit(b) => Ok(Flow::Val(ComptimeVal::Bool(*b))),
            HirExprKind::CharLit(c) => Ok(Flow::Val(ComptimeVal::Char(*c))),
            HirExprKind::StrLit(s) => Ok(Flow::Val(ComptimeVal::Str(s.clone()))),
            HirExprKind::UnitLit => Ok(Flow::Val(ComptimeVal::Unit)),
            HirExprKind::Place(p) | HirExprKind::MoveField(p) => Ok(Flow::Val(self.read_place(p, locals)?)),
            HirExprKind::MoveLocal(id) => {
                Self::ensure_local(locals, *id);
                Ok(Flow::Val(locals[*id].clone()))
            }
            HirExprKind::ArrayLit(es) => {
                let mut out = Vec::with_capacity(es.len());
                for e in es {
                    match self.eval_expr_flow(e, locals)? {
                        Flow::Val(v) => out.push(v),
                        other => return Ok(other),
                    }
                }
                Ok(Flow::Val(ComptimeVal::Array(out)))
            }
            HirExprKind::ArrayFilled { value, len } => {
                let v = match self.eval_expr_flow(value, locals)? {
                    Flow::Val(v) => v,
                    other => return Ok(other),
                };
                Ok(Flow::Val(ComptimeVal::Array(vec![v; *len])))
            }
            HirExprKind::TupleLit(es) => {
                let mut out = Vec::with_capacity(es.len());
                for e in es {
                    match self.eval_expr_flow(e, locals)? {
                        Flow::Val(v) => out.push(v),
                        other => return Ok(other),
                    }
                }
                Ok(Flow::Val(ComptimeVal::Tuple(out)))
            }
            HirExprKind::TupleIndex { base, index } => {
                let b = match self.eval_expr_flow(base, locals)? {
                    Flow::Val(v) => v,
                    other => return Ok(other),
                };
                let ComptimeVal::Tuple(es) = b else {
                    return Err(err("comptime error: tuple index on non-tuple", expr.span));
                };
                Ok(Flow::Val(es[*index].clone()))
            }
            HirExprKind::StructLit { struct_id, fields, order } => {
                let mut out = vec![ComptimeVal::Unit; fields.len()];
                for (i, f) in in_order(fields, order) {
                    match self.eval_expr_flow(f, locals)? {
                        Flow::Val(v) => out[i] = v,
                        other => return Ok(other),
                    }
                }
                Ok(Flow::Val(ComptimeVal::Struct {
                    struct_id: *struct_id,
                    fields: out,
                }))
            }
            HirExprKind::EnumLit {
                enum_id,
                variant_idx,
                fields,
                order,
            } => {
                let mut out = vec![ComptimeVal::Unit; fields.len()];
                for (i, f) in in_order(fields, order) {
                    match self.eval_expr_flow(f, locals)? {
                        Flow::Val(v) => out[i] = v,
                        other => return Ok(other),
                    }
                }
                Ok(Flow::Val(ComptimeVal::Enum {
                    enum_id: *enum_id,
                    variant_idx: *variant_idx,
                    fields: out,
                }))
            }
            HirExprKind::Unary { op, expr: inner } => {
                let v = match self.eval_expr_flow(inner, locals)? {
                    Flow::Val(v) => v,
                    other => return Ok(other),
                };
                Ok(Flow::Val(eval_unary(*op, v, expr.span)?))
            }
            HirExprKind::Binary { op, lhs, rhs } => {
                if *op == BinOp::And {
                    let lv = match self.eval_expr_flow(lhs, locals)? {
                        Flow::Val(ComptimeVal::Bool(b)) => b,
                        Flow::Val(_) => {
                            return Err(err("comptime error: `&&` requires `bool`", expr.span))
                        }
                        other => return Ok(other),
                    };
                    if !lv {
                        return Ok(Flow::Val(ComptimeVal::Bool(false)));
                    }
                    return self.eval_expr_flow(rhs, locals);
                }
                if *op == BinOp::Or {
                    let lv = match self.eval_expr_flow(lhs, locals)? {
                        Flow::Val(ComptimeVal::Bool(b)) => b,
                        Flow::Val(_) => {
                            return Err(err("comptime error: `||` requires `bool`", expr.span))
                        }
                        other => return Ok(other),
                    };
                    if lv {
                        return Ok(Flow::Val(ComptimeVal::Bool(true)));
                    }
                    return self.eval_expr_flow(rhs, locals);
                }
                let l = match self.eval_expr_flow(lhs, locals)? {
                    Flow::Val(v) => v,
                    other => return Ok(other),
                };
                let r = match self.eval_expr_flow(rhs, locals)? {
                    Flow::Val(v) => v,
                    other => return Ok(other),
                };
                Ok(Flow::Val(eval_binary(*op, l, r, &expr.ty, expr.span)?))
            }
            HirExprKind::Cast {
                expr: inner,
                to,
                kind,
            } => {
                let v = match self.eval_expr_flow(inner, locals)? {
                    Flow::Val(v) => v,
                    other => return Ok(other),
                };
                Ok(Flow::Val(eval_cast(v, to, *kind, expr.span)?))
            }
            HirExprKind::TryCast {
                expr: inner,
                to,
                option_enum_id,
            } => {
                let v = match self.eval_expr_flow(inner, locals)? {
                    Flow::Val(v) => v,
                    other => return Ok(other),
                };
                match eval_try_cast(v, to, expr.span)? {
                    Some(ok) => Ok(Flow::Val(ComptimeVal::Enum {
                        enum_id: *option_enum_id,
                        variant_idx: 0,
                        fields: vec![ok],
                    })),
                    None => Ok(Flow::Val(ComptimeVal::Enum {
                        enum_id: *option_enum_id,
                        variant_idx: 1,
                        fields: Vec::new(),
                    })),
                }
            }
            HirExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                let c = match self.eval_expr_flow(cond, locals)? {
                    Flow::Val(ComptimeVal::Bool(b)) => b,
                    Flow::Val(_) => {
                        return Err(err("comptime error: `if` condition must be `bool`", cond.span))
                    }
                    other => return Ok(other),
                };
                if c {
                    self.eval_block_flow(then_block, locals)
                } else if let Some(eb) = else_branch {
                    self.eval_expr_flow(eb, locals)
                } else {
                    Ok(Flow::Val(ComptimeVal::Unit))
                }
            }
            HirExprKind::Match { scrutinee, arms } => {
                let sv = match self.eval_expr_flow(scrutinee, locals)? {
                    Flow::Val(v) => v,
                    other => return Ok(other),
                };
                for arm in arms {
                    if match_pattern(&arm.pattern, &sv, locals) {
                        return self.eval_expr_flow(&arm.body, locals);
                    }
                }
                Err(err("comptime error: non-exhaustive `match`", expr.span))
            }
            HirExprKind::Try {
                expr: inner,
                ok_variant,
                err_variant,
                ret_enum_id,
                ..
            } => {
                let v = match self.eval_expr_flow(inner, locals)? {
                    Flow::Val(v) => v,
                    other => return Ok(other),
                };
                let ComptimeVal::Enum {
                    variant_idx,
                    fields,
                    ..
                } = v
                else {
                    return Err(err("comptime error: `?` on non-enum", expr.span));
                };
                if variant_idx == *ok_variant {
                    Ok(Flow::Val(fields.into_iter().next().unwrap_or(ComptimeVal::Unit)))
                } else {
                    Ok(Flow::Return(ComptimeVal::Enum {
                        enum_id: *ret_enum_id,
                        variant_idx: *err_variant,
                        fields,
                    }))
                }
            }
            HirExprKind::Block(b) | HirExprKind::Relaxed(b) => self.eval_block_flow(b, locals),
            HirExprKind::Return { value: val, .. } => {
                let v = match val {
                    Some(e) => match self.eval_expr_flow(e, locals)? {
                        Flow::Val(v) => v,
                        other => return Ok(other),
                    },
                    None => ComptimeVal::Unit,
                };
                Ok(Flow::Return(v))
            }
            HirExprKind::Break { .. } => Ok(Flow::Break),
            HirExprKind::Continue { .. } => Ok(Flow::Continue),
            HirExprKind::Call { callee, args } => self.eval_call(callee, args, expr.span, locals),
            _ => Err(err(
                "comptime error: expression is not supported at comptime (closures/slices/raw pointers are runtime-only)",
                expr.span,
            )),
        }
    }

    fn eval_call(
        &mut self,
        callee: &HirCallee,
        args: &[HirArg],
        span: Span,
        caller_locals: &mut Vec<ComptimeVal>,
    ) -> Result<Flow, SemaError> {
        match callee {
            HirCallee::Builtin(b) => self.eval_builtin(b, args, span, caller_locals),
            HirCallee::Fn(fid) => {
                if self.depth >= MAX_RECURSION {
                    return Err(err(
                        format!("comptime evaluation limit exceeded ({MAX_RECURSION} nested calls)"),
                        span,
                    ));
                }
                let Some(hfn) = self.functions.get(*fid).and_then(|o| o.as_ref()) else {
                    return Err(err(NO_BODY, span));
                };
                let mut arg_vals = Vec::with_capacity(args.len());
                let mut inout_places: Vec<(usize, &HirPlace)> = Vec::new();
                for (idx, a) in args.iter().enumerate() {
                    match a {
                        HirArg::Value(e) => match self.eval_expr_flow(e, caller_locals)? {
                            Flow::Val(v) => arg_vals.push(v),
                            other => return Ok(other),
                        },
                        HirArg::Inout(p) => {
                            let v = self.read_place(p, caller_locals)?;
                            inout_places.push((idx, p));
                            arg_vals.push(v);
                        }
                    }
                }
                let mut callee_locals = vec![ComptimeVal::Unit; hfn.locals.len()];
                for (p, v) in hfn.params.iter().zip(arg_vals.into_iter()) {
                    callee_locals[p.local_id] = v;
                }
                self.depth += 1;
                let caller = std::mem::replace(&mut self.module, hfn.mod_idx);
                let res = self.eval_block_flow(&hfn.body, &mut callee_locals);
                self.module = caller;
                self.depth -= 1;
                // The error belongs to the module that asked: a place in another one is no place there.
                let flow = res.map_err(|mut e| {
                    if hfn.mod_idx != caller {
                        e.span = span;
                    }
                    e
                })?;
                for (idx, place) in inout_places {
                    let lid = hfn.params[idx].local_id;
                    self.write_place(place, callee_locals[lid].clone(), caller_locals)?;
                }
                match flow {
                    Flow::Val(v) | Flow::Return(v) => Ok(Flow::Val(v)),
                    Flow::Break | Flow::Continue => Err(err(
                        "comptime error: `break`/`continue` escaped function body",
                        span,
                    )),
                }
            }
            HirCallee::ExternFn(_) => Err(err(
                "comptime error: calling `extern \"C\" fn` is not allowed at compile time",
                span,
            )),
        }
    }

    fn eval_builtin(
        &mut self,
        b: &Builtin,
        args: &[HirArg],
        span: Span,
        locals: &mut Vec<ComptimeVal>,
    ) -> Result<Flow, SemaError> {
        let mut vals = Vec::with_capacity(args.len());
        for a in args {
            let HirArg::Value(e) = a else {
                return Err(err(
                    "comptime error: unsupported `inout` builtin argument at comptime",
                    span,
                ));
            };
            match self.eval_expr_flow(e, locals)? {
                Flow::Val(v) => vals.push(v),
                other => return Ok(other),
            }
        }
        match b {
            Builtin::Assert => {
                if let Some(ComptimeVal::Bool(true)) = vals.first() {
                    Ok(Flow::Val(ComptimeVal::Unit))
                } else {
                    Err(err("comptime assertion failed", span))
                }
            }
            Builtin::ColdPath => Ok(Flow::Val(ComptimeVal::Unit)),
            Builtin::TySortKind(ty) => Ok(Flow::Val(ComptimeVal::Int { val: i128::from(ty.sort_kind()), ty: Ty::I32 })),
            Builtin::CompileError => {
                let msg = match vals.first() {
                    Some(ComptimeVal::Str(s)) => s.clone(),
                    _ => "compile_error triggered".into(),
                };
                Err(err(format!("comptime error: {msg}"), span))
            }
            Builtin::Sqrt => {
                let ComptimeVal::Float { bits, .. } = vals[0] else {
                    return Err(err("comptime error: `sqrt` expects `f64`", span));
                };
                Ok(Flow::Val(ComptimeVal::Float {
                    bits: f64::from_bits(bits).sqrt().to_bits(),
                    ty: Ty::F64,
                }))
            }
            Builtin::BitAndU64
            | Builtin::BitOrU64
            | Builtin::BitXorU64
            | Builtin::BitShlU64
            | Builtin::BitShrU64
            | Builtin::WrappingMulU64
            | Builtin::WrappingAddU64 => {
                let (ComptimeVal::UInt { val: a, .. }, ComptimeVal::UInt { val: bval, .. }) =
                    (&vals[0], &vals[1])
                else {
                    return Err(err("comptime error: expected `u64` operands", span));
                };
                let (a, bval) = (*a as u64, *bval as u64);
                let out = match b {
                    Builtin::BitAndU64 => a & bval,
                    Builtin::BitOrU64 => a | bval,
                    Builtin::BitXorU64 => a ^ bval,
                    Builtin::BitShlU64 => a.wrapping_shl(bval as u32),
                    Builtin::BitShrU64 => a.wrapping_shr(bval as u32),
                    Builtin::WrappingMulU64 => a.wrapping_mul(bval),
                    Builtin::WrappingAddU64 => a.wrapping_add(bval),
                    _ => unreachable!(),
                };
                Ok(Flow::Val(ComptimeVal::UInt {
                    val: out as u128,
                    ty: Ty::U64,
                }))
            }
            Builtin::BitAndU8 | Builtin::BitOrU8 | Builtin::BitShlU8 | Builtin::BitShrU8 => {
                let (ComptimeVal::UInt { val: a, .. }, ComptimeVal::UInt { val: bval, .. }) =
                    (&vals[0], &vals[1])
                else {
                    return Err(err("comptime error: expected `u8` operands", span));
                };
                let (a, bval) = (*a as u8, *bval as u8);
                let out = match b {
                    Builtin::BitAndU8 => a & bval,
                    Builtin::BitOrU8 => a | bval,
                    Builtin::BitShlU8 => a.wrapping_shl(bval as u32),
                    Builtin::BitShrU8 => a.wrapping_shr(bval as u32),
                    _ => unreachable!(),
                };
                Ok(Flow::Val(ComptimeVal::UInt {
                    val: out as u128,
                    ty: Ty::U8,
                }))
            }
            Builtin::Abort => Err(err("comptime error: `__abort()` reached at comptime", span)),
            _ => Err(err(
                format!(
                    "comptime error: `{}` is not allowed at comptime (I/O and raw heap memory are runtime-only)",
                    // Without its types, which have only numbers there.
                    format!("{b:?}").split('(').next().unwrap_or_default()
                ),
                span,
            )),
        }
    }

    fn read_place(
        &mut self,
        place: &HirPlace,
        locals: &mut Vec<ComptimeVal>,
    ) -> Result<ComptimeVal, SemaError> {
        match &place.kind {
            HirPlaceKind::Local(id) => {
                Self::ensure_local(locals, *id);
                Ok(locals[*id].clone())
            }
            HirPlaceKind::Field { base, field_idx } => {
                let b = self.read_place(base, locals)?;
                let ComptimeVal::Struct { fields, .. } = b else {
                    return Err(err("comptime error: field access on non-struct", place.span));
                };
                Ok(fields[*field_idx].clone())
            }
            HirPlaceKind::TupleIndex { base, index } => {
                let b = self.read_place(base, locals)?;
                let ComptimeVal::Tuple(es) = b else {
                    return Err(err("comptime error: tuple index on non-tuple", place.span));
                };
                Ok(es[*index].clone())
            }
            HirPlaceKind::Index { base, index } => {
                let b = self.read_place(base, locals)?;
                let idx_v = self.eval_expr(index, locals)?;
                let Some(idx) = idx_v.as_usize() else {
                    return Err(err("comptime error: negative or invalid array index", place.span));
                };
                let ComptimeVal::Array(es) = b else {
                    return Err(err("comptime error: indexing non-array at comptime", place.span));
                };
                es.get(idx).cloned().ok_or_else(|| {
                    err(
                        format!(
                            "comptime error: array index {idx} out of bounds (len {})",
                            es.len()
                        ),
                        place.span,
                    )
                })
            }
            HirPlaceKind::Call { call, .. } if !matches!(place.ty, Ty::CapturePtr { .. }) => {
                self.eval_expr(call, locals)
            }
            HirPlaceKind::Call { .. } => {
                Err(err("comptime error: place results are not supported at comptime", place.span))
            }
            HirPlaceKind::DerefCapture(base) if base.root_call().is_some() => {
                self.read_place(base, locals)
            }
            HirPlaceKind::DerefCapture(_) => Err(err(
                "comptime error: closure capture dereference is not supported at comptime",
                place.span,
            )),
        }
    }

    fn write_place(
        &mut self,
        place: &HirPlace,
        val: ComptimeVal,
        locals: &mut Vec<ComptimeVal>,
    ) -> Result<(), SemaError> {
        // Resolve any index expressions before mutating the place chain.
        let mut steps = Vec::new();
        let mut cur = place;
        let root_id = loop {
            match &cur.kind {
                HirPlaceKind::Local(id) => break *id,
                HirPlaceKind::Field { base, field_idx } => {
                    steps.push(PlaceStep::Field(*field_idx));
                    cur = base;
                }
                HirPlaceKind::TupleIndex { base, index } => {
                    steps.push(PlaceStep::Tuple(*index));
                    cur = base;
                }
                HirPlaceKind::Index { base, index } => {
                    let iv = self.eval_expr(index, locals)?;
                    let Some(idx) = iv.as_usize() else {
                        return Err(err("comptime error: invalid array index", cur.span));
                    };
                    steps.push(PlaceStep::Index(idx));
                    cur = base;
                }
                HirPlaceKind::DerefCapture(_) | HirPlaceKind::Call { .. } => {
                    return Err(err(
                        "comptime error: cannot write through a place result or closure capture at comptime",
                        cur.span,
                    ))
                }
            }
        };
        steps.reverse();
        Self::ensure_local(locals, root_id);
        let mut slot = &mut locals[root_id];
        for step in steps {
            slot = match (slot, step) {
                (ComptimeVal::Struct { fields, .. }, PlaceStep::Field(i)) => &mut fields[i],
                (ComptimeVal::Tuple(es), PlaceStep::Tuple(i)) => &mut es[i],
                (ComptimeVal::Array(es), PlaceStep::Index(i)) => {
                    let len = es.len();
                    es.get_mut(i).ok_or_else(|| {
                        err(
                            format!("comptime error: array index {i} out of bounds (len {len})"),
                            place.span,
                        )
                    })?
                }
                _ => return Err(err("comptime error: invalid assignment target", place.span)),
            };
        }
        *slot = val;
        Ok(())
    }
}

enum PlaceStep {
    Field(usize),
    Tuple(usize),
    Index(usize),
}

fn match_pattern(pat: &HirPattern, val: &ComptimeVal, locals: &mut Vec<ComptimeVal>) -> bool {
    match (pat, val) {
        (HirPattern::Wildcard, _) => true,
        (HirPattern::Bind(id), v) => {
            ComptimeEval::ensure_local(locals, *id);
            locals[*id] = v.clone();
            true
        }
        (HirPattern::BoolLit(b), ComptimeVal::Bool(vb)) => b == vb,
        (HirPattern::CharLit(c), ComptimeVal::Char(vc)) => c == vc,
        (HirPattern::IntLit(n), ComptimeVal::Int { val, .. }) => *n as i128 == *val,
        (HirPattern::IntLit(n), ComptimeVal::UInt { val, .. }) => {
            *n >= 0 && *n as u128 == *val
        }
        (HirPattern::Tuple(ps), ComptimeVal::Tuple(vs)) if ps.len() == vs.len() => ps
            .iter()
            .zip(vs.iter())
            .all(|(p, v)| match_pattern(p, v, locals)),
        (
            HirPattern::Variant {
                variant_idx,
                fields: ps,
                ..
            },
            ComptimeVal::Enum {
                variant_idx: vv,
                fields,
                ..
            },
        ) if variant_idx == vv => ps
            .iter()
            .zip(fields.iter())
            .all(|(p, v)| match_pattern(p, v, locals)),
        (HirPattern::Struct(ps), ComptimeVal::Struct { fields, .. }) => ps
            .iter()
            .zip(fields.iter())
            .all(|(p, v)| match_pattern(p, v, locals)),
        _ => false,
    }
}

fn eval_unary(op: UnaryOp, val: ComptimeVal, span: Span) -> Result<ComptimeVal, SemaError> {
    match (op, val) {
        (UnaryOp::Not, ComptimeVal::Bool(b)) => Ok(ComptimeVal::Bool(!b)),
        (UnaryOp::Not, ComptimeVal::Int { val, ty }) => Ok(ComptimeVal::Int {
            val: truncate_signed(!val, &ty),
            ty,
        }),
        (UnaryOp::Not, ComptimeVal::UInt { val, ty }) => Ok(ComptimeVal::UInt {
            val: truncate_unsigned(!val, &ty),
            ty,
        }),
        (UnaryOp::Neg, ComptimeVal::Int { val, ty }) => Ok(ComptimeVal::Int {
            val: truncate_signed(val.wrapping_neg(), &ty),
            ty,
        }),
        (UnaryOp::Neg, ComptimeVal::Float { bits, ty }) => Ok(ComptimeVal::Float {
            bits: (-f64::from_bits(bits)).to_bits(),
            ty,
        }),
        _ => Err(err("comptime error: invalid unary operand", span)),
    }
}

fn eval_binary(
    op: BinOp,
    l: ComptimeVal,
    r: ComptimeVal,
    res_ty: &Ty,
    span: Span,
) -> Result<ComptimeVal, SemaError> {
    if matches!(op, BinOp::Shl | BinOp::Shr) {
        let shift_bits = match &r {
            ComptimeVal::Int { val, .. } => *val as u32,
            ComptimeVal::UInt { val, .. } => *val as u32,
            _ => return Err(err("comptime error: shift amount must be an integer", span)),
        };
        return match l {
            ComptimeVal::Int { val: a, ty } => {
                let bits = ty.int_bits().unwrap();
                let sh = shift_bits & (bits - 1);
                let v = if op == BinOp::Shl {
                    a.wrapping_shl(sh)
                } else {
                    a >> sh
                };
                Ok(ComptimeVal::Int {
                    val: truncate_signed(v, &ty),
                    ty,
                })
            }
            ComptimeVal::UInt { val: a, ty } => {
                let bits = ty.int_bits().unwrap();
                let sh = shift_bits & (bits - 1);
                let v = if op == BinOp::Shl {
                    a.wrapping_shl(sh)
                } else {
                    a >> sh
                };
                Ok(ComptimeVal::UInt {
                    val: truncate_unsigned(v, &ty),
                    ty,
                })
            }
            _ => Err(err("comptime error: shift requires integer left operand", span)),
        };
    }
    match (l, r) {
        (ComptimeVal::Int { val: a, ty }, ComptimeVal::Int { val: b, .. }) => match op {
            BinOp::Add => Ok(ComptimeVal::Int {
                val: truncate_signed(a.wrapping_add(b), &ty),
                ty,
            }),
            BinOp::Sub => Ok(ComptimeVal::Int {
                val: truncate_signed(a.wrapping_sub(b), &ty),
                ty,
            }),
            BinOp::Mul => Ok(ComptimeVal::Int {
                val: truncate_signed(a.wrapping_mul(b), &ty),
                ty,
            }),
            BinOp::Div => {
                if b == 0 {
                    return Err(err("comptime error: division by zero", span));
                }
                Ok(ComptimeVal::Int {
                    val: truncate_signed(a.wrapping_div(b), &ty),
                    ty,
                })
            }
            BinOp::Rem => {
                if b == 0 {
                    return Err(err("comptime error: remainder by zero", span));
                }
                Ok(ComptimeVal::Int {
                    val: truncate_signed(a.wrapping_rem(b), &ty),
                    ty,
                })
            }
            BinOp::BitAnd => Ok(ComptimeVal::Int {
                val: truncate_signed(a & b, &ty),
                ty,
            }),
            BinOp::BitOr => Ok(ComptimeVal::Int {
                val: truncate_signed(a | b, &ty),
                ty,
            }),
            BinOp::BitXor => Ok(ComptimeVal::Int {
                val: truncate_signed(a ^ b, &ty),
                ty,
            }),
            BinOp::Eq => Ok(ComptimeVal::Bool(a == b)),
            BinOp::Ne => Ok(ComptimeVal::Bool(a != b)),
            BinOp::Lt => Ok(ComptimeVal::Bool(a < b)),
            BinOp::Le => Ok(ComptimeVal::Bool(a <= b)),
            BinOp::Gt => Ok(ComptimeVal::Bool(a > b)),
            BinOp::Ge => Ok(ComptimeVal::Bool(a >= b)),
            _ => Err(err("comptime error: unsupported integer binary op", span)),
        },
        (ComptimeVal::UInt { val: a, ty }, ComptimeVal::UInt { val: b, .. }) => match op {
            BinOp::Add => Ok(ComptimeVal::UInt {
                val: truncate_unsigned(a.wrapping_add(b), &ty),
                ty,
            }),
            BinOp::Sub => Ok(ComptimeVal::UInt {
                val: truncate_unsigned(a.wrapping_sub(b), &ty),
                ty,
            }),
            BinOp::Mul => Ok(ComptimeVal::UInt {
                val: truncate_unsigned(a.wrapping_mul(b), &ty),
                ty,
            }),
            BinOp::Div => {
                if b == 0 {
                    return Err(err("comptime error: division by zero", span));
                }
                Ok(ComptimeVal::UInt {
                    val: truncate_unsigned(a / b, &ty),
                    ty,
                })
            }
            BinOp::Rem => {
                if b == 0 {
                    return Err(err("comptime error: remainder by zero", span));
                }
                Ok(ComptimeVal::UInt {
                    val: truncate_unsigned(a % b, &ty),
                    ty,
                })
            }
            BinOp::BitAnd => Ok(ComptimeVal::UInt {
                val: truncate_unsigned(a & b, &ty),
                ty,
            }),
            BinOp::BitOr => Ok(ComptimeVal::UInt {
                val: truncate_unsigned(a | b, &ty),
                ty,
            }),
            BinOp::BitXor => Ok(ComptimeVal::UInt {
                val: truncate_unsigned(a ^ b, &ty),
                ty,
            }),
            BinOp::Eq => Ok(ComptimeVal::Bool(a == b)),
            BinOp::Ne => Ok(ComptimeVal::Bool(a != b)),
            BinOp::Lt => Ok(ComptimeVal::Bool(a < b)),
            BinOp::Le => Ok(ComptimeVal::Bool(a <= b)),
            BinOp::Gt => Ok(ComptimeVal::Bool(a > b)),
            BinOp::Ge => Ok(ComptimeVal::Bool(a >= b)),
            _ => Err(err("comptime error: unsupported unsigned binary op", span)),
        },
        (ComptimeVal::Float { bits: ab, ty }, ComptimeVal::Float { bits: bb, .. }) => {
            let (a, b) = (f64::from_bits(ab), f64::from_bits(bb));
            let round = |v: f64, t: &Ty| -> u64 {
                if *t == Ty::F32 {
                    ((v as f32) as f64).to_bits()
                } else {
                    v.to_bits()
                }
            };
            match op {
                BinOp::Add => Ok(ComptimeVal::Float {
                    bits: round(a + b, &ty),
                    ty,
                }),
                BinOp::Sub => Ok(ComptimeVal::Float {
                    bits: round(a - b, &ty),
                    ty,
                }),
                BinOp::Mul => Ok(ComptimeVal::Float {
                    bits: round(a * b, &ty),
                    ty,
                }),
                BinOp::Div => Ok(ComptimeVal::Float {
                    bits: round(a / b, &ty),
                    ty,
                }),
                BinOp::Rem => Ok(ComptimeVal::Float {
                    bits: round(a % b, &ty),
                    ty,
                }),
                BinOp::Eq => Ok(ComptimeVal::Bool(a == b)),
                BinOp::Ne => Ok(ComptimeVal::Bool(a != b)),
                BinOp::Lt => Ok(ComptimeVal::Bool(a < b)),
                BinOp::Le => Ok(ComptimeVal::Bool(a <= b)),
                BinOp::Gt => Ok(ComptimeVal::Bool(a > b)),
                BinOp::Ge => Ok(ComptimeVal::Bool(a >= b)),
                _ => Err(err("comptime error: unsupported float binary op", span)),
            }
        }
        (ComptimeVal::Bool(a), ComptimeVal::Bool(b)) => match op {
            BinOp::BitAnd => Ok(ComptimeVal::Bool(a & b)),
            BinOp::BitOr => Ok(ComptimeVal::Bool(a | b)),
            BinOp::BitXor => Ok(ComptimeVal::Bool(a ^ b)),
            BinOp::Eq => Ok(ComptimeVal::Bool(a == b)),
            BinOp::Ne => Ok(ComptimeVal::Bool(a != b)),
            BinOp::And => Ok(ComptimeVal::Bool(a && b)),
            BinOp::Or => Ok(ComptimeVal::Bool(a || b)),
            _ => Err(err("comptime error: unsupported bool binary op", span)),
        },
        (ComptimeVal::Char(a), ComptimeVal::Char(b)) => match op {
            BinOp::Eq => Ok(ComptimeVal::Bool(a == b)),
            BinOp::Ne => Ok(ComptimeVal::Bool(a != b)),
            BinOp::Lt => Ok(ComptimeVal::Bool(a < b)),
            BinOp::Le => Ok(ComptimeVal::Bool(a <= b)),
            BinOp::Gt => Ok(ComptimeVal::Bool(a > b)),
            BinOp::Ge => Ok(ComptimeVal::Bool(a >= b)),
            _ => Err(err("comptime error: unsupported char binary op", span)),
        },
        _ => {
            let _ = res_ty;
            Err(err("comptime error: unsupported binary operands", span))
        }
    }
}

fn truncate_signed(v: i128, ty: &Ty) -> i128 {
    match ty {
        Ty::I8 => (v as i8) as i128,
        Ty::I16 => (v as i16) as i128,
        Ty::I32 => (v as i32) as i128,
        Ty::I64 | Ty::Isize => (v as i64) as i128,
        Ty::I128 => v,
        _ => v,
    }
}

fn truncate_unsigned(v: u128, ty: &Ty) -> u128 {
    match ty {
        Ty::U8 => (v as u8) as u128,
        Ty::U16 => (v as u16) as u128,
        Ty::U32 => (v as u32) as u128,
        Ty::U64 | Ty::Usize => (v as u64) as u128,
        Ty::U128 => v,
        _ => v,
    }
}

fn eval_cast(v: ComptimeVal, to: &Ty, _kind: CastKind, span: Span) -> Result<ComptimeVal, SemaError> {
    if to.is_signed_int() {
        let raw: i128 = match v {
            ComptimeVal::Int { val, .. } => val,
            ComptimeVal::UInt { val, .. } => val as i128,
            // Stops at the limits of `to`, and NaN is 0, as at run time.
            ComptimeVal::Float { bits, .. } => {
                let unused = 128 - to.int_bits().unwrap_or(128);
                (f64::from_bits(bits) as i128).clamp(i128::MIN >> unused, i128::MAX >> unused)
            }
            ComptimeVal::Char(c) => c as i128,
            ComptimeVal::Bool(b) => i128::from(b),
            _ => return Err(err("comptime error: invalid cast to signed int", span)),
        };
        Ok(ComptimeVal::Int {
            val: truncate_signed(raw, to),
            ty: to.clone(),
        })
    } else if to.is_unsigned_int() {
        let raw: u128 = match v {
            ComptimeVal::Int { val, .. } => val as u128,
            ComptimeVal::UInt { val, .. } => val,
            ComptimeVal::Float { bits, .. } => {
                (f64::from_bits(bits) as u128).min(u128::MAX >> (128 - to.int_bits().unwrap_or(128)))
            }
            ComptimeVal::Char(c) => c as u128,
            ComptimeVal::Bool(b) => u128::from(b),
            _ => return Err(err("comptime error: invalid cast to unsigned int", span)),
        };
        Ok(ComptimeVal::UInt {
            val: truncate_unsigned(raw, to),
            ty: to.clone(),
        })
    } else if to.is_float() {
        // Straight to `f32`: through `f64` it would be rounded twice.
        let single = *to == Ty::F32;
        let f: f64 = match v {
            ComptimeVal::Int { val, .. } => if single { val as f32 as f64 } else { val as f64 },
            ComptimeVal::UInt { val, .. } => if single { val as f32 as f64 } else { val as f64 },
            ComptimeVal::Char(c) => f64::from(c),
            ComptimeVal::Float { bits, .. } => f64::from_bits(bits),
            _ => return Err(err("comptime error: invalid cast to float", span)),
        };
        let f = if single { (f as f32) as f64 } else { f };
        Ok(ComptimeVal::Float {
            bits: f.to_bits(),
            ty: to.clone(),
        })
    } else if *to == Ty::Char {
        let c = match v {
            ComptimeVal::UInt { val, .. } => val as u32,
            ComptimeVal::Int { val, .. } => val as u32,
            ComptimeVal::Char(c) => c,
            _ => return Err(err("comptime error: invalid cast to char", span)),
        };
        Ok(ComptimeVal::Char(c))
    } else {
        Err(err("comptime error: unsupported cast target", span))
    }
}

/// `try_to_T`: `None` if the value does not fit. `emit_try_cast_value` of `ks_codegen` is the same at run time.
fn eval_try_cast(v: ComptimeVal, to: &Ty, span: Span) -> Result<Option<ComptimeVal>, SemaError> {
    let no_check = || err(format!("internal error: no range check for `try_to` from `{v:?}` to `{to:?}`"), span);
    let fits = if let ComptimeVal::Float { bits, .. } = &v {
        let f = f64::from_bits(*bits);
        match to {
            Ty::F64 => true,
            // An infinity stays one and NaN stays NaN; a number must not become infinite.
            Ty::F32 => !f.is_finite() || (f as f32).is_finite(),
            _ => {
                let (min, end) = to.float_range().ok_or_else(no_check)?;
                f >= min && f < end && !(*to == Ty::Char && (0xD800 as f64..0xE000 as f64).contains(&f))
            }
        }
    } else {
        let (signed, unsigned) = match &v {
            ComptimeVal::Int { val, .. } => (Some(*val), u128::try_from(*val).ok()),
            ComptimeVal::UInt { val, .. } => (i128::try_from(*val).ok(), Some(*val)),
            ComptimeVal::Char(c) => (Some(i128::from(*c)), Some(u128::from(*c))),
            _ => return Err(no_check()),
        };
        match to {
            Ty::F64 => true,
            Ty::F32 => unsigned.is_none_or(|n| (n as f32).is_finite()),
            Ty::Char => unsigned.and_then(|n| u32::try_from(n).ok()).and_then(char::from_u32).is_some(),
            _ if to.is_signed_int() => signed.is_some_and(|n| truncate_signed(n, to) == n),
            _ if to.is_unsigned_int() => unsigned.is_some_and(|n| truncate_unsigned(n, to) == n),
            _ => return Err(no_check()),
        }
    };
    Ok(match v {
        _ if !fits => None,
        ComptimeVal::Float { bits, .. } if *to == Ty::Char => Some(ComptimeVal::Char(f64::from_bits(bits) as u32)),
        v => Some(eval_cast(v, to, CastKind::Normal, span)?),
    })
}
