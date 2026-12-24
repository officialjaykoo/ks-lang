//! Expressions that the program writes more than once, as `if i + 1 < xs.len() { xs[i + 1] }` does.
//! Each time it is computed into another temporary value. As long as nothing in it changed, they are
//! the same number, whether or not it wrapped.

use std::collections::{HashMap, HashSet};

use ks_sema::Ty;
use ks_syntax::BinOp;

use crate::ir::*;

use super::arithmetic::{is_arithmetic, is_comparison};
use super::locals::{container, whole_local};
use super::state::{State, Sum};
use super::Facts;

/// Expressions with more steps than this in each other are not looked for.
const MAX_DEPTH: usize = 6;

/// `a op b`, or `a` converted if there is no operator. The type is that of the result: operators
/// wrap there.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Expr {
    pub(super) op: Option<BinOp>,
    pub(super) a: Sum,
    pub(super) b: Sum,
    ty: Ty,
}

/// What an expression looks like in the source. Only `State::same` says if two have the same value.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Look {
    Number(i128),
    Local(LocalId),
    Len(Term),
    Op(Option<u8>, Ty, Box<[Look; 2]>),
}

#[derive(Clone, Copy)]
enum Def<'b> {
    None,
    Value(&'b Rvalue),
    Call(&'b TerminatorKind),
    Many,
}

impl<'a> Facts<'a> {
    /// The locals that hold an expression which another one holds too, in groups. One of the
    /// group has to be in a comparison, and one in an index or another number of an access, which are
    /// the locals that are `used` so far.
    pub(super) fn find_repeats(&self, body: &MirBody) -> Vec<Vec<LocalId>> {
        let mut defs = vec![Def::None; body.locals.len()];
        body.params.iter().for_each(|p| defs[p.0 as usize] = Def::Many);
        let mut define = |p: &Place, new| {
            let d = &mut defs[p.local.0 as usize];
            *d = if matches!(d, Def::None) && p.projection.is_empty() { new } else { Def::Many };
        };
        let mut compared = Vec::new();
        for b in &body.blocks {
            for s in &b.statements {
                let StatementKind::Assign(p, rv) = &s.kind else { continue };
                define(p, Def::Value(rv));
                if let Rvalue::BinaryOp { op, lhs, rhs, .. } = rv
                    && is_comparison(*op)
                {
                    compared.extend([lhs, rhs].into_iter().filter_map(whole_local));
                }
            }
            if let Some(t) = &b.terminator
                && let TerminatorKind::Call { destination: Some(d), .. } = &t.kind
            {
                define(d, Def::Call(&t.kind));
            }
        }
        let looks: Vec<(LocalId, Look)> = (0..body.locals.len() as u32)
            .map(LocalId)
            .filter(|id| self.locals.ranges[id.0 as usize].is_some() && matches!(defs[id.0 as usize], Def::Value(_) | Def::Call(_)))
            .filter_map(|id| Some((id, self.look(id, &defs, body, 0)?)))
            .filter(|(_, look)| matches!(look, Look::Op(..)))
            .collect();
        if looks.len() < 2 {
            return Vec::new();
        }
        let mut groups: HashMap<&Look, Vec<LocalId>> = HashMap::new();
        looks.iter().for_each(|(id, look)| groups.entry(look).or_default().push(*id));
        // What is compared, what an access needs, and the parts of both. Only what is in both may help.
        let with_parts = |is_in: &dyn Fn(LocalId) -> bool| {
            let mut next: Vec<&Look> = looks.iter().filter(|(id, _)| is_in(*id)).map(|(_, look)| look).collect();
            let mut all = HashSet::new();
            while let Some(look) = next.pop() {
                if let Look::Op(_, _, parts) = look
                    && all.insert(look)
                {
                    next.extend(parts.iter());
                }
            }
            all
        };
        let compared = with_parts(&|id| compared.contains(&id));
        let needed = with_parts(&|id| self.used[id.0 as usize]);
        groups.retain(|look, group| group.len() > 1 && compared.contains(look) && needed.contains(look));
        groups.into_values().collect()
    }

    /// The value of a number in the program, whatever its type.
    fn literal(&self, op: &Operand) -> Option<i128> {
        match op {
            Operand::Const(MirConst::Int { val, .. }) => Some(*val),
            Operand::Const(MirConst::UInt { val, .. }) => i128::try_from(*val).ok(),
            Operand::Const(_) => None,
            op => self.locals.constant(whole_local(op)?),
        }
    }

    fn look(&self, id: LocalId, defs: &[Def<'_>], body: &MirBody, depth: usize) -> Option<Look> {
        if depth > MAX_DEPTH {
            return None;
        }
        let of = |op: &Operand| match self.literal(op) {
            Some(n) => Some(Look::Number(n)),
            None => self.look(whole_local(op)?, defs, body, depth + 1),
        };
        let ty = || body.locals[id.0 as usize].ty.clone();
        let binary = |op: BinOp, a: &Operand, b: &Operand| Some(Look::Op(Some(op as u8), ty(), Box::new([of(a)?, of(b)?])));
        let found = match defs[id.0 as usize] {
            Def::Value(Rvalue::BinaryOp { op, lhs, rhs, .. }) if is_arithmetic(*op) => binary(*op, lhs, rhs),
            Def::Value(Rvalue::Cast { operand, .. }) if operand.ty().is_int() => {
                Some(Look::Op(None, ty(), Box::new([of(operand)?, Look::Number(0)])))
            }
            Def::Value(Rvalue::Use(op)) => of(op),
            Def::Value(Rvalue::ContainerLen(p)) => container(p.local, &p.projection).map(|c| Look::Len(Term::Len(c))),
            Def::Call(t @ TerminatorKind::Call { callee, args, .. }) => match self.bit_op(t) {
                Some((_, op, a, b)) => binary(op, a, b),
                None => self.locals.len_of(callee, args).map(Look::Len),
            },
            _ => None,
        };
        Some(found.unwrap_or(Look::Local(id)))
    }

    /// `x`, a local of a group, got the value `a op b`. If another one of the group still has it, both
    /// are the same.
    pub(super) fn repeated(&self, x: LocalId, op: Option<BinOp>, a: &Operand, b: Option<&Operand>, block: usize, state: &mut State) {
        if self.repeats[x.0 as usize].is_empty() {
            return;
        }
        let (Some(t), Some(a)) = (self.local(x), self.number(a)) else { return };
        let b = match b {
            // The number of bits may have another type.
            Some(b) => match self.literal(b).map(|n| (None, n)).or_else(|| self.number(b)) {
                Some(b) => b,
                None => return,
            },
            None => (None, 0),
        };
        let expr = Expr { op, a: self.first_of(a, state), b: self.first_of(b, state), ty: self.decls[x.0 as usize].ty.clone() };
        let same = state.same.iter().find(|(y, e)| **y != t && **e == expr).map(|(y, _)| y.clone());
        if let Some(y) = same {
            self.learn_equal(&(Some(t.clone()), 0), &(Some(y), 0), block, state);
        }
        state.same.insert(t, expr);
    }

    /// The one that stands for all numbers that are known to be equal to `n`: a length, or the first
    /// local.
    fn first_of(&self, n: Sum, state: &State) -> Sum {
        let (Some(t), 0) = &n else { return n };
        if t.as_local().is_none_or(|id| !self.unnamed.get(id.0 as usize).copied().unwrap_or(false)) {
            return n;
        }
        let equal = state.about(t).filter(|(terms, max, _, factor)| *max == 0 && *factor == 1 && terms.len() == 2);
        let equal = equal.filter_map(|(terms, ..)| terms.iter().find(|(u, factor)| u != t && *factor == -1).map(|(u, _)| u));
        let equal = equal.filter(|u| state.has(&Fact::new([((*u).clone(), 1), (t.clone(), -1)], 0)));
        let best = equal.chain([t]).min_by_key(|u| (u.as_local().is_some(), *u)).cloned();
        (best, 0)
    }
}
