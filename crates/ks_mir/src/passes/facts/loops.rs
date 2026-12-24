//! What a loop does to numbers: steps, and the main loop of a `vector for`.

use ks_sema::{LenEffect, Ty};
use ks_syntax::BinOp;

use crate::passes::cfg::Cfg;
use crate::ir::*;

use super::locals::{Change, whole_local};
use super::Facts;

/// Products follow a variable that takes steps up to this one.
pub(super) const MAX_STEP: i128 = 1 << 20;

/// The main loop of a `vector for`, which goes from `start` to `split` in steps of `width`:
/// `split = start + (max(end - start, 0) & -width)`. In a round `split - counter` is above zero and
/// a multiple of `width`, and `split` is not after `end`, so `counter + width <= end`. After
/// the loop `start <= split`.
pub(super) struct Stride {
    pub(super) header: usize,
    pub(super) counter: LocalId,
    pub(super) split: LocalId,
    pub(super) start: Operand,
    pub(super) end: Operand,
    pub(super) width: i128,
}

impl<'a> Facts<'a> {
    pub(super) fn find_strides(&self, body: &MirBody, cfg: &Cfg) -> Vec<Stride> {
        let is_and = |s: &Statement| matches!(&s.kind, StatementKind::Assign(_, Rvalue::BinaryOp { op: BinOp::BitAnd, .. }));
        if !body.blocks.iter().flat_map(|b| &b.statements).any(is_and) {
            return Vec::new();
        }
        cfg.loops().into_iter().filter_map(|(header, blocks)| self.stride(body, cfg, header, &blocks)).collect()
    }

    /// What `Stride` says, if the loop with these `blocks` is one. All of it is read off the
    /// statements: those before the loop have to be the ones that `vector for` starts with.
    fn stride(&self, body: &MirBody, cfg: &Cfg, header: usize, blocks: &[usize]) -> Option<Stride> {
        let mut outside = cfg.preds[header].iter().filter(|p| !blocks.contains(p));
        let (Some(&before), None) = (outside.next(), outside.next()) else { return None };
        if !matches!(body.blocks[before].terminator.as_ref()?.kind, TerminatorKind::Goto { .. }) {
            return None;
        }
        let first = body.blocks[before].statements.len().checked_sub(6)?;
        let [runs, len, some, whole, split, counter] = &body.blocks[before].statements[first..] else { return None };
        let assigned = |s: &Statement| match &s.kind {
            StatementKind::Assign(dst, _) if dst.projection.is_empty() && !self.locals.is_shared(dst.local) => Some(dst.local),
            _ => None,
        };
        let all = [assigned(runs)?, assigned(len)?, assigned(some)?, assigned(whole)?, assigned(split)?, assigned(counter)?];
        let [is_running, all_len, some_len, whole_len, split_id, counter_id] = all;
        let is = |op: &Operand, id: LocalId| whole_local(op) == Some(id);
        let value = |s: &'_ Statement| match &s.kind {
            StatementKind::Assign(_, rv) => Some(rv.clone()),
            _ => None,
        };
        let binary = |s: &Statement, wanted: BinOp| match value(s)? {
            Rvalue::BinaryOp { op, lhs, rhs, .. } if op == wanted => Some((lhs, rhs)),
            _ => None,
        };
        let (start, end) = binary(runs, BinOp::Lt)?;
        // They keep their values while the six run.
        let is_apart = |op: &Operand| match op {
            Operand::Const(_) => true,
            op => whole_local(op).is_some_and(|id| !all.contains(&id) && !self.locals.is_shared(id)),
        };
        let is_number = |ty: &Ty| matches!(ty, Ty::Usize | Ty::I64);
        if !is_apart(&start) || !is_apart(&end) || !is_number(start.ty()) || (1..6).any(|i| all[..i].contains(&all[i])) {
            return None;
        }
        let same = |a: &Operand, b: &Operand| match (whole_local(a), whole_local(b)) {
            (None, None) => a == b,
            (a, b) => a == b,
        };
        let (a, b) = binary(len, BinOp::Sub)?;
        let zero = |op: &Operand| self.number(op) == Some((None, 0));
        let is_len = matches!(value(some)?, Rvalue::Select { cond, on_true, on_false }
            if is(&cond, is_running) && is(&on_true, all_len) && zero(&on_false));
        if !same(&a, &end) || !same(&b, &start) || !is_len {
            return None;
        }
        let (a, mask) = binary(whole, BinOp::BitAnd)?;
        let width = match mask {
            Operand::Const(MirConst::UInt { val, ty: Ty::Usize }) => (1i128 << 64) - i128::try_from(val).ok()?,
            Operand::Const(MirConst::Int { val, ty: Ty::I64 }) => -val,
            _ => return None,
        };
        let (from, more) = binary(split, BinOp::Add)?;
        let starts = matches!(value(counter)?, Rvalue::Use(op) if same(&op, &start));
        let is_power = (1..=1 << 20).contains(&width) && width & (width - 1) == 0;
        if !is(&a, some_len) || !same(&from, &start) || !is(&more, whole_len) || !starts || !is_power {
            return None;
        }
        // In the loop only the counter changes, by one step in one place.
        let mut steps = 0;
        let mut others = false;
        let fixed = [Some(split_id), Some(counter_id), whole_local(&start), whole_local(&end)];
        let mut look = |change: Change| others |= fixed.iter().flatten().any(|id| change.is_local(*id));
        for block in blocks.iter().map(|b| &body.blocks[*b]) {
            for s in &block.statements {
                let is_step = assigned(s) == Some(counter_id)
                    && binary(s, BinOp::Add).is_some_and(|(a, by)| is(&a, counter_id) && self.number(&by) == Some((None, width)));
                if is_step {
                    steps += 1;
                    // Other names of the counter are not locals that may be `fixed`.
                    continue;
                }
                self.locals.statement_changes(&s.kind, &mut look);
            }
            block.terminator.iter().for_each(|t| self.locals.terminator_changes(&t.kind, &mut look));
        }
        let named = self.locals.names.iter().any(|(name, of)| [*name, of.local].iter().any(|l| fixed.contains(&Some(*l))));
        (steps == 1 && !others && !named).then_some(Stride { header, counter: counter_id, split: split_id, start, end, width })
    }

    /// For the first block of each loop, the numbers that the loop steps up (`true`) or down.
    pub(super) fn steps(&self, body: &MirBody, cfg: &Cfg) -> Vec<Vec<(Term, bool)>> {
        let mut steps = vec![Vec::new(); body.blocks.len()];
        for (header, blocks) in cfg.loops() {
            for block in blocks.into_iter().map(|b| &body.blocks[b]) {
                for s in &block.statements {
                    if let StatementKind::Assign(dst, Rvalue::BinaryOp { op: op @ (BinOp::Add | BinOp::Sub), lhs, .. }) = &s.kind
                        && matches!(lhs, Operand::Copy(p) | Operand::Move(p) if p == dst)
                        && let Some(t) = self.term(dst)
                    {
                        steps[header].push((t, *op == BinOp::Add));
                    }
                }
                if let Some(TerminatorKind::Call { callee, args, .. }) = block.terminator.as_ref().map(|t| &t.kind)
                    && let (Some(effect @ (LenEffect::Push | LenEffect::Remove | LenEffect::Pop)), Some(MirArg::Inout(p))) =
                        (self.locals.effect(callee), args.first())
                    && let Some((Some(len), _)) = self.place_len(p)
                {
                    steps[header].push((len, effect == LenEffect::Push));
                }
            }
        }
        steps
    }

    /// For the first block of each loop, the numbers in `steps` that it also sets to a constant.
    pub(super) fn rings(&self, body: &MirBody, cfg: &Cfg, steps: &[Vec<(Term, bool)>]) -> Vec<Vec<Term>> {
        let mut rings = vec![Vec::new(); body.blocks.len()];
        for (header, blocks) in cfg.loops() {
            for s in blocks.iter().flat_map(|b| &body.blocks[*b].statements) {
                if let StatementKind::Assign(dst, Rvalue::Use(Operand::Const(_))) = &s.kind
                    && let Some(t) = self.term(dst)
                    && steps[header].contains(&(t.clone(), true))
                {
                    rings[header].push(t);
                }
            }
        }
        rings
    }
}
