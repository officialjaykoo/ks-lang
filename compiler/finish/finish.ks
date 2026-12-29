// The last changes to a unit in front of code generation: checks that a proof makes needless go away, nests of loops get a copy without checks,
// a loop keeps the memory of its regions, and a recursion does its base case where it calls.
//
//     prover.prove_unit(p, s, made.lists, made.units, i, summaries, promises)
//     prover.check_unit(p, made.lists, made.units[i], summaries)
//     let done = finisher.finish(p, s, &made.lists, made.units, i, summaries, promises, &prover)
//
// All errors are found before. The unit stays as it is; the changed one stands behind all others in the same lists. Without a change it is the
// same unit.

use check.heads.Sources
use finish.base_cases.BaseCases
use finish.copies.Copies
use finish.draft.Draft
use finish.marks
use finish.regions.Regions
use mir.form.Lists
use mir.form.Unit
use mir.program.Program
use mir.seal.Sealer
use mir.summaries.Summaries
use prove.nests.Nest
use prove.promises.Promises
use prove.prover.Prover
use parse.tree.NONE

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
}

impl Finisher {
    pub fn new(p: Program, units: List[Unit]) -> Finisher {
        Finisher(draft: Draft.new(), sealer: Sealer.new(), copies: Copies.new(), regions: Regions.new(p, units), bases: BaseCases.new(), copied: 0, kept: 0, peeled: 0)
    }

    // `prover` has just proven and checked the unit. If the copies are proven too, what the check says about them is in `prover.wrongs`.
    // The last step: the unit that `finish` gave, with its base case where it calls itself.
    pub fn peel(inout self, p: Program, src: Sources, inout m: Lists, last: Unit, units: List[Unit], number: u32, s: Summaries) -> Unit {
        self.peeled = 0
        if !self.bases.plan(p, src, m, last, units, number, s) { return last }
        self.draft.start(m, last)
        self.bases.write(p, last, &self.draft)
        self.peeled = self.bases.calls.len()
        self.draft.seal(&self.sealer, &m)
    }

    pub fn finish(inout self, p: Program, src: Sources, inout m: Lists, units: List[Unit], number: u32, s: Summaries, all: Promises, inout prover: Prover) -> Unit {
        let u = units[checked number.to_usize()]
        self.copied = 0
        self.kept = 0
        if !prover.wrongs.is_empty() { return u }
        let has_marks = marks.is_needed(prover)
        let has_copies = self.copies.plan(p, m, u, s, &prover)
        let has_regions = self.regions.is_needed(m, u)
        if !has_marks && !has_copies && !has_regions { return u }
        self.draft.start(m, u)
        if has_marks { marks.write(p, m, u, prover, &self.draft) }
        if has_copies {
            self.copies.write(m, u, prover, &self.draft)
            self.copied = self.copies.made.len()
            let copy = self.draft.seal(&self.sealer, &m)
            for of in self.copies.made { prover.n.all.push(Nest(entry: self.sealer.new_number(of.0), largest: of.1)) }
            for of in self.copies.largest { prover.n.largest.push(move of) }
            prover.n.find_parents(m, copy)
            prover.prove_copy(p, src, m, units, copy, number, s, all)
            prover.check_unit(p, m, copy, s)
            self.draft.start(m, copy)
            if prover.wrongs.is_empty() { marks.write(p, m, copy, prover, &self.draft) }
        }
        if has_regions {
            let _ = self.regions.write(p, s, number, &self.draft)
            self.kept = self.regions.kept
        }
        self.draft.seal(&self.sealer, &m)
    }
}
