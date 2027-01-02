// The last changes to a unit in front of code generation: checks that a proof makes needless go away, nests of loops get a copy without checks,
// a loop keeps the memory of its regions, and a recursion does its base case where it calls.
//
//     prover.prove_unit(p, s, lists, units, i, summaries, promises)
//     prover.check_unit(p, lists, units[i], summaries)
//     let done = finisher.finish(p, s, lists, &others, units, i, summaries, promises, &prover)
//     let last = finisher.peel(p, s, lists, &others, done, units, i, summaries)
//
// All errors are found before. The unit stays as it is; the changed one goes to `others`, and then `is_new` is true. Without a change it is the
// same unit.

use check.decl.heads.Sources
use finish.base_cases.BaseCases
use finish.loop_copies.Copies
use finish.draft.Draft
use finish.marks
use finish.meets
use finish.reuse_regions.Regions
use mir.mir_types.Lists
use mir.mir_types.Unit
use mir.lower_program.Program
use mir.seal_unit.Sealer
use mir.summaries.Summaries
use prove.nests.Nest
use prove.promises.Promises
use prove.prover.Prover

pub type Finisher {
    draft: Draft,
    sealer: Sealer,
    copies: Copies,
    regions: Regions,
    bases: BaseCases,
    // Of the last unit: how many nests have a copy, and how many regions stay in a loop.
    pub copied: usize,
    pub kept: usize,
    // At how many calls the base case stands.
    pub peeled: usize,
    // Whether the unit that came out is another one.
    pub is_new: bool,
}

impl Finisher {
    pub fn new() -> Finisher {
        Finisher(draft: Draft.new(), sealer: Sealer.new(), copies: Copies.new(), regions: Regions.new(), bases: BaseCases.new(), copied: 0, kept: 0, peeled: 0, is_new: false)
    }

    // `calls` is what `region_calls` says of the program.
    pub fn start_program(inout self, calls: (u32, u32)) {
        self.regions.start_program(calls)
    }

    // `prover` has just proven and checked the unit. If the copies are proven too, what the check says about them is in `prover.wrongs`.
    pub fn finish(inout self, p: Program, src: Sources, m: Lists, inout to: Lists, units: List[Unit], number: u32, s: Summaries, all: Promises, inout prover: Prover) -> Unit {
        let u = units[checked number.to_usize()]
        self.copied = 0
        self.kept = 0
        self.is_new = false
        if !prover.wrongs.is_empty() { return u }
        let has_marks = marks.is_needed(prover)
        let has_copies = self.copies.plan(p, m, u, s, &prover)
        let has_regions = self.regions.is_needed(m, u)
        if !has_marks && !has_copies && !has_regions { return u }
        self.is_new = true
        self.draft.start(m, u)
        if has_marks {
            marks.write(p, m, u, prover, &self.draft)
            if !has_copies { meets.write(p, m, u, &prover, &self.draft) }
        }
        if has_copies {
            self.copies.write(m, u, prover, &self.draft)
            self.copied = self.copies.made.len()
            let copy = self.draft.seal(&self.sealer, &to)
            for of in self.copies.made { prover.n.all.push(Nest(entry: self.sealer.new_number(of.0), largest: of.1)) }
            for of in self.copies.largest { prover.n.largest.push(move of) }
            prover.n.find_parents(to, copy)
            prover.prove_copy(p, src, to, units, copy, number, s, all)
            prover.check_unit(p, to, copy, s)
            self.draft.start(to, copy)
            if prover.wrongs.is_empty() {
                marks.write(p, to, copy, prover, &self.draft)
                meets.write(p, to, copy, &prover, &self.draft)
            }
        }
        if has_regions {
            let _ = self.regions.write(p, s, number, &self.draft)
            self.kept = self.regions.kept
        }
        self.draft.seal(&self.sealer, &to)
    }

    // The last step: the unit that `finish` gave, with its base case where it calls itself.
    pub fn peel(inout self, p: Program, src: Sources, m: Lists, inout to: Lists, last: Unit, units: List[Unit], number: u32, s: Summaries) -> Unit {
        self.peeled = 0
        let is_worth = if self.is_new { self.bases.plan(p, src, to, last, units, number, s) } else { self.bases.plan(p, src, m, last, units, number, s) }
        if !is_worth { return last }
        if self.is_new { self.draft.start(to, last) } else { self.draft.start(m, last) }
        self.bases.write(p, last, &self.draft)
        self.peeled = self.bases.calls.len()
        self.is_new = true
        self.draft.seal(&self.sealer, &to)
    }
}
