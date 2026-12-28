//! What evaluating an operand can do to the operands next to it.

use crate::hir::*;

/// True unless evaluating `e` surely writes nothing that another operand could read.
pub fn may_write(e: &HirExpr) -> bool {
    match &e.kind {
        HirExprKind::IntLit(_)
        | HirExprKind::U8Lit(_)
        | HirExprKind::UsizeLit(_)
        | HirExprKind::IntVal(_)
        | HirExprKind::FloatLit(_)
        | HirExprKind::BoolLit(_)
        | HirExprKind::CharLit(_)
        | HirExprKind::StrLit(_)
        | HirExprKind::UnitLit
        | HirExprKind::FnItemLit(_)
        | HirExprKind::CFnPtr(_)
        | HirExprKind::MoveLocal(_)
        | HirExprKind::AddrOfLocal(_) => false,
        HirExprKind::Place(p) | HirExprKind::MoveField(p) | HirExprKind::AddrOf(p) => place_may_write(p),
        HirExprKind::Unary { expr, .. }
        | HirExprKind::Cast { expr, .. }
        | HirExprKind::TryCast { expr, .. }
        | HirExprKind::TupleIndex { base: expr, .. }
        | HirExprKind::ArrayFilled { value: expr, .. } => may_write(expr),
        HirExprKind::Binary { lhs, rhs, .. } => may_write(lhs) || may_write(rhs),
        HirExprKind::ArrayLit(es)
        | HirExprKind::TupleLit(es)
        | HirExprKind::StructLit { fields: es, .. }
        | HirExprKind::EnumLit { fields: es, .. }
        | HirExprKind::ClosureLit { fields: es, .. }
        | HirExprKind::SimdOp { args: es, .. } => es.iter().any(may_write),
        HirExprKind::Slice { base, start, end } => {
            may_write(base) || [start, end].into_iter().flatten().any(|e| may_write(e))
        }
        HirExprKind::SimdLoad { src, idx, .. } => may_write(src) || may_write(idx),
        HirExprKind::Block(b) | HirExprKind::Relaxed(b) => block_may_write(b),
        HirExprKind::If { cond, then_block, else_branch } => {
            may_write(cond)
                || block_may_write(then_block)
                || else_branch.as_deref().is_some_and(may_write)
        }
        HirExprKind::Call { callee: HirCallee::Builtin(Builtin::Sqrt), args } => args.iter().any(arg_may_write),
        _ => true,
    }
}

pub fn arg_may_write(a: &HirArg) -> bool {
    match a {
        HirArg::Value(e) => may_write(e),
        HirArg::Inout(p) => place_may_write(p),
    }
}

pub fn place_may_write(p: &HirPlace) -> bool {
    match &p.kind {
        HirPlaceKind::Local(_) => false,
        HirPlaceKind::Field { base, .. }
        | HirPlaceKind::TupleIndex { base, .. }
        | HirPlaceKind::DerefCapture(base) => place_may_write(base),
        HirPlaceKind::Index { base, index } => place_may_write(base) || may_write(index),
        HirPlaceKind::Call { .. } => true,
    }
}

fn block_may_write(b: &HirBlock) -> bool {
    !b.stmts.is_empty() || b.tail.as_deref().is_some_and(may_write)
}

/// True if evaluating `e` can leave the expression it is part of: `?`, `return`, `break` or
/// `continue`. Closure bodies do not count.
pub fn may_exit(e: &HirExpr) -> bool {
    match &e.kind {
        HirExprKind::IntLit(_)
        | HirExprKind::U8Lit(_)
        | HirExprKind::UsizeLit(_)
        | HirExprKind::IntVal(_)
        | HirExprKind::FloatLit(_)
        | HirExprKind::BoolLit(_)
        | HirExprKind::CharLit(_)
        | HirExprKind::StrLit(_)
        | HirExprKind::UnitLit
        | HirExprKind::FnItemLit(_)
        | HirExprKind::CFnPtr(_)
        | HirExprKind::MoveLocal(_)
        | HirExprKind::AddrOfLocal(_) => false,
        HirExprKind::Try { .. }
        | HirExprKind::Return { .. }
        | HirExprKind::Break { .. }
        | HirExprKind::Continue { .. } => true,
        HirExprKind::Place(p) | HirExprKind::MoveField(p) | HirExprKind::AddrOf(p) => place_may_exit(p),
        HirExprKind::Unary { expr, .. }
        | HirExprKind::Cast { expr, .. }
        | HirExprKind::TryCast { expr, .. }
        | HirExprKind::TupleIndex { base: expr, .. }
        | HirExprKind::ArrayFilled { value: expr, .. }
        | HirExprKind::BoxClosure { closure_expr: expr, .. }
        | HirExprKind::ThreadSpawn { closure_expr: expr, .. } => may_exit(expr),
        HirExprKind::Binary { lhs: a, rhs: b, .. }
        | HirExprKind::SimdLoad { src: a, idx: b, .. }
        | HirExprKind::MutElemAccess { elem_expr: a, closure_expr: b, .. }
        | HirExprKind::RcAccess { rc_expr: a, closure_expr: b, .. }
        | HirExprKind::AddrAccess { addr_expr: a, closure_expr: b, .. }
        | HirExprKind::ScopeSpawn { scope_expr: a, closure_expr: b, .. }
        | HirExprKind::TaskGroupSpawn { group_expr: a, closure_expr: b, .. } => may_exit(a) || may_exit(b),
        HirExprKind::ArrayLit(es)
        | HirExprKind::TupleLit(es)
        | HirExprKind::StructLit { fields: es, .. }
        | HirExprKind::EnumLit { fields: es, .. }
        | HirExprKind::ClosureLit { fields: es, .. }
        | HirExprKind::SimdOp { args: es, .. } => es.iter().any(may_exit),
        HirExprKind::CallBoxedFn { callee, args } => may_exit(callee) || args.iter().any(may_exit),
        HirExprKind::Call { args, .. } => args.iter().any(arg_may_exit),
        HirExprKind::Slice { base, start, end } => {
            may_exit(base) || [start, end].into_iter().flatten().any(|e| may_exit(e))
        }
        HirExprKind::Block(b) | HirExprKind::Relaxed(b) => block_may_exit(b),
        HirExprKind::If { cond, then_block, else_branch } => {
            may_exit(cond)
                || block_may_exit(then_block)
                || else_branch.as_deref().is_some_and(may_exit)
        }
        HirExprKind::Match { scrutinee, arms } => {
            may_exit(scrutinee) || arms.iter().any(|a| may_exit(&a.body))
        }
        HirExprKind::SimdStore { .. } | HirExprKind::ParFor { .. } | HirExprKind::VectorFor { .. } => true,
    }
}

pub fn arg_may_exit(a: &HirArg) -> bool {
    match a {
        HirArg::Value(e) => may_exit(e),
        HirArg::Inout(p) => place_may_exit(p),
    }
}

pub fn place_may_exit(p: &HirPlace) -> bool {
    match &p.kind {
        HirPlaceKind::Local(_) => false,
        HirPlaceKind::Field { base, .. }
        | HirPlaceKind::TupleIndex { base, .. }
        | HirPlaceKind::DerefCapture(base) => place_may_exit(base),
        HirPlaceKind::Index { base, index } => place_may_exit(base) || may_exit(index),
        HirPlaceKind::Call { call, .. } => may_exit(call),
    }
}

pub(crate) fn block_may_exit(b: &HirBlock) -> bool {
    b.stmts.iter().any(stmt_may_exit) || b.tail.as_deref().is_some_and(may_exit)
}

fn stmt_may_exit(s: &HirStmt) -> bool {
    match s {
        HirStmt::Let { value, .. } | HirStmt::Expr(value) => may_exit(value),
        HirStmt::Assign { target, value, .. } => may_exit(value) || place_may_exit(target),
        HirStmt::BindBorrow { place, .. } => place_may_exit(place),
        HirStmt::Hold { .. } | HirStmt::Defer(..) | HirStmt::ErrDefer(..) => false,
        HirStmt::For { start, end, body, .. } => may_exit(start) || may_exit(end) || block_may_exit(body),
        HirStmt::While { cond, body } => may_exit(cond) || block_may_exit(body),
        HirStmt::Loop { body, .. } => block_may_exit(body),
    }
}
