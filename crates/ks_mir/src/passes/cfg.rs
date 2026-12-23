//! The control-flow graph of a body.

use crate::ir::*;

pub struct Cfg {
    pub preds: Vec<Vec<usize>>,
    /// The blocks that can run, each before the ones it leads to except along a loop.
    pub order: Vec<usize>,
    /// The place of a block in `order`.
    position: Vec<Option<usize>>,
    /// The closest block that every path to this one goes through.
    parent: Vec<usize>,
}

impl Cfg {
    pub fn new(body: &MirBody) -> Self {
        let n = body.blocks.len();
        let next: Vec<Vec<usize>> = (body.blocks.iter())
            .map(|b| b.terminator.iter().flat_map(|t| t.kind.successors()).map(|t| t.0 as usize).collect())
            .collect();
        let mut order = Vec::new();
        let mut seen = vec![false; n];
        seen[0] = true;
        let mut stack = vec![(0, 0)];
        while let Some((b, i)) = stack.last_mut() {
            // The last one first: it ends up behind the others, and that is where a loop goes on after its
            // body.
            if let Some(&s) = next[*b].iter().rev().nth(*i) {
                *i += 1;
                if !std::mem::replace(&mut seen[s], true) {
                    stack.push((s, 0));
                }
            } else {
                order.push(*b);
                stack.pop();
            }
        }
        order.reverse();
        let mut position = vec![None; n];
        let mut preds = vec![Vec::new(); n];
        for (i, &b) in order.iter().enumerate() {
            position[b] = Some(i);
            for &s in &next[b] {
                preds[s].push(b);
            }
        }

        // Cooper, Harvey, Kennedy: "A Simple, Fast Dominance Algorithm".
        let mut parent: Vec<Option<usize>> = vec![None; n];
        parent[0] = Some(0);
        let mut changed = true;
        while changed {
            changed = false;
            for &b in &order[1..] {
                let mut known = preds[b].iter().copied().filter(|&p| parent[p].is_some());
                let first = known.next().expect("a block before this one in the order");
                let meet = known.fold(first, |mut x, mut y| {
                    while x != y {
                        if position[x] > position[y] {
                            x = parent[x].expect("known");
                        } else {
                            y = parent[y].expect("known");
                        }
                    }
                    x
                });
                if parent[b] != Some(meet) {
                    parent[b] = Some(meet);
                    changed = true;
                }
            }
        }
        let parent = parent.into_iter().map(|p| p.unwrap_or(0)).collect();
        Self { preds, order, position, parent }
    }

    /// True if every path to `b` goes through `a`, and there is one.
    pub fn dominates(&self, a: usize, mut b: usize) -> bool {
        let (Some(at), Some(_)) = (self.position[a], self.position[b]) else {
            return false;
        };
        while self.position[b] > Some(at) {
            b = self.parent[b];
        }
        a == b
    }

    /// The loops: a header, and the blocks from where it can be reached again without leaving.
    pub fn loops(&self) -> Vec<(usize, Vec<usize>)> {
        let mut loops = Vec::new();
        for &header in &self.order {
            let mut todo: Vec<usize> =
                self.preds[header].iter().copied().filter(|&p| self.dominates(header, p)).collect();
            if todo.is_empty() {
                continue;
            }
            let mut blocks = vec![header];
            while let Some(b) = todo.pop() {
                if !blocks.contains(&b) {
                    blocks.push(b);
                    todo.extend(&self.preds[b]);
                }
            }
            loops.push((header, blocks));
        }
        loops
    }
}
