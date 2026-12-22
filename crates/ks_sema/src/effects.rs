//! Which expressions can write memory that a neighbouring operand reads.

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
