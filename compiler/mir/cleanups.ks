// What has to be done when the program leaves a block, a statement or an arm: values end and `defer` runs, the last one first.
//
// Lowering keeps them on a stack, and whatever leaves writes all from the top to where it goes. It does not ask whether a value is still
// there: `drops` finds that out for the whole function.

use check.body.hir
use check.body.hir.Body
use mir.drops
use mir.effects.EXITS
use mir.mir_types
use mir.mir_types.Op
use mir.known
use mir.lower.Lowering
use mir.lower_program.Program
use parse.files.File
use parse.tree.NONE

@derive(Copy, Eq)
pub enum What {
    // The value of a variable, or one that is only there for a moment, ends.
    Variable, Moment, // place
    Defer, ErrDefer, // `Block`
}

@derive(Copy)
pub type Cleanup {
    pub what: What,
    pub at: u32,
    pub is_relaxed: bool,
}

// Whether an `errdefer` runs.
@derive(Copy, Eq)
pub enum OnError {
    Never, Always,
    // If the result of the function is an `Err`.
    ByResult,
}

impl Lowering {
    pub fn ends_later(inout self, p: Program, place: u32, what: What) {
        if self.has_ended || !p.has(self.type_of(place), known.DROPS) { return }
        self.cleanups.push(Cleanup(what: what, at: place, is_relaxed: false))
    }

    pub fn run_later(inout self, what: What, block: u32) {
        self.cleanups.push(Cleanup(what: what, at: block, is_relaxed: self.is_relaxed))
    }

    // For the way out of a block, statement or arm: what was added from `base` on is done and forgotten.
    pub fn leave(inout self, p: Program, f: File, b: Body, base: usize, node: u32) {
        self.clean(p, f, b, base, OnError.Never, node)
        self.cleanups.truncate(base)
    }

    pub fn at_result(self) -> OnError {
        if self.gives_result { OnError.ByResult } else { OnError.Never }
    }

    // Does it, but forgets nothing: other ways still have to do it.
    pub fn clean(inout self, p: Program, f: File, b: Body, base: usize, on_error: OnError, node: u32) {
        var next = self.cleanups.len()
        while next > base && !self.has_ended {
            next -= 1
            let of = self.cleanups[checked next]
            match of.what {
                What.Defer => self.deferred(p, f, b, of),
                What.ErrDefer => match on_error {
                    OnError.Never => {}
                    OnError.Always => self.deferred(p, f, b, of),
                    OnError.ByResult => {
                        let (runs, skips) = (self.new_block(), self.new_block())
                        let result = self.whole(mir_types.RESULT)
                        let at = self.made.extra.len().wrapping_to_u32()
                        // 1 is the number of `Err`.
                        for number in [2u32, runs, skips, 1, 0, 1, 0][..] { self.made.extra.push(number) }
                        self.end(Op.Choose, 0, result, NONE, at, node)
                        self.begin(runs)
                        self.deferred(p, f, b, of)
                        self.jump(skips, node)
                        self.begin(skips)
                    }
                },
                _ => self.push(Op.Drop, 0, of.at, NONE, NONE, node),
            }
        }
    }

    fn deferred(inout self, p: Program, f: File, b: Body, of: Cleanup) {
        let before = self.is_relaxed
        self.is_relaxed = of.is_relaxed
        let _ = self.block_value(p, f, b, of.at)
        self.is_relaxed = before
    }

    // The value of a block is read before what is in the block ends. Gives the value and, if it lives on, its place.
    pub fn leave_with(inout self, p: Program, f: File, b: Body, base: usize, value: u32, node: u32) -> u32 {
        if self.has_ended {
            self.cleanups.truncate(base)
            return NONE
        }
        var out = value
        var stays = NONE
        if mir_types.kind_of(value) != mir_types.CONST && self.cleanups.len() > base {
            let drops = p.has(self.type_of(mir_types.number_of(value)), known.DROPS)
            let runs_code = self.cleanups[checked base..].iter().any(fn(c) => c.what == What.Defer || c.what == What.ErrDefer)
            let is_moved = mir_types.kind_of(value) == mir_types.MOVE
            if if drops || is_moved { is_moved && runs_code } else { true } { out = self.hold_now(p, value, node) }
            let place = mir_types.number_of(out)
            if drops { for i in base..self.cleanups.len() { if self.cleanups[i].at == place && (self.cleanups[i].what == What.Moment || self.cleanups[i].what == What.Variable) { stays = i.wrapping_to_u32() } } }
        }
        if stays != NONE {
            // Whoever uses it is outside.
            let _ = self.cleanups.remove(checked stays.to_usize())
        } else if self.cleanups.len() > base && mir_types.kind_of(out) == mir_types.MOVE && p.has(self.type_of(mir_types.number_of(out)), known.DROPS) {
            // A part of a variable of this block: it has moved before the rest ends.
            self.push(Op.Gone, 0, mir_types.number_of(out), NONE, NONE, node)
        }
        self.leave(p, f, b, base, node)
        if stays != NONE { self.ends_later(p, mir_types.number_of(out), What.Moment) }
        out
    }

    // For something that takes the value: a value that is not `Copy` moves there.
    pub fn owned(self, p: Program, value: u32) -> u32 {
        if value != NONE && mir_types.kind_of(value) == mir_types.COPY && p.has(self.type_of(mir_types.number_of(value)), known.DROPS) { mir_types.MOVE | value } else { value }
    }

    // The same with others to be evaluated behind it. If one of them `exits`, the value ends there.
    pub fn taken(inout self, p: Program, value: u32, node: u32, exits: bool) -> u32 {
        let out = self.owned(p, value)
        if self.has_ended || !exits || mir_types.kind_of(out) != mir_types.MOVE { return out }
        let of = self.place(mir_types.number_of(out))
        if (of.path == 0 && of.local >= self.first_temp) || !p.has(self.type_of(mir_types.number_of(out)), known.DROPS) { return out }
        self.read_now(p, out, node)
    }

    // For something that only looks at the value. What a block gives away has no other owner then.
    pub fn looked_at(inout self, p: Program, b: Body, value: u32, node: u32) -> u32 {
        if self.has_ended || mir_types.kind_of(value) != mir_types.MOVE || !p.has(self.type_of(mir_types.number_of(value)), known.DROPS) { return value }
        let place = mir_types.number_of(value)
        let op = b.node(node).op
        if (op == hir.Op.Block || op == hir.Op.Relaxed) && !self.cleanups.iter().any(fn(c) => c.what == What.Moment && c.at == place) {
            return mir_types.COPY | mir_types.number_of(self.read_now(p, value, node))
        }
        mir_types.COPY | place
    }

    pub fn may_exit(self, node: u32) -> bool {
        self.effects[checked node.to_usize()] & EXITS != 0
    }
}
