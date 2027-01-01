// Damages finished proofs in one place at a time, to see whether the check of proofs finds it. For `new.ks alter PACK`.

use mir.mir_types.Lists
use mir.mir_types.Unit
use mir.lower_program.Program
use mir.summaries.Summaries
use parse.tree.NONE
use prove.proofs
use prove.prover.GoalKind
use prove.prover.Proof
use prove.prover.Prover
use prove.state.Known
use prove.terms
use prove.terms.Fact

comptime let KINDS: Array[Str, 9] = [
    "a step that says 1 more than is known", "a step left out", "a step taken twice", "a step that is only true at another place",
    "a goal that does not hold, shown by itself", "the proof of another goal", "a fact at the start of a block that says 1 more",
    "a fact at the start of a block that is only true at another one", "a step with the reason of another rule",
]

pub type Alter {
    made: Array[i64, 9],
    caught: Array[i64, 9],
    // Not found because it is true all the same: the check got steps for it that hold, or the program never gets to that block.
    follows: Array[i64, 9],
    pub text: String,
}

impl Alter {
    pub fn new() -> Alter {
        Alter(made: Array.filled(0), caught: Array.filled(0), follows: Array.filled(0), text: String.new())
    }

    pub fn show(self, inout buf: String) {
        for i in 0..KINDS.len() { buf.write_format(f"{KINDS[i]}\t{self.made[checked i]}\t{self.caught[checked i]}\t{self.follows[checked i]}\n") }
    }

    fn look(inout self, inout f: Prover, p: Program, m: Lists, u: Unit, s: Summaries, kind: usize, name: Str, number: usize, is_dead: bool) {
        let asked = f.asked
        f.check_unit(p, m, u, s)
        self.made[checked kind] += 1
        if f.wrongs.is_empty() && (f.asked > asked || is_dead) { self.follows[checked kind] += 1 } else if f.wrongs.is_empty() { self.text.write_format(f"not caught\t{name}\t{KINDS[checked kind]}\t{number}\n") } else { self.caught[checked kind] += 1 }
    }

    // Nothing is damaged any more. Otherwise all that comes next would be found, whatever it is.
    fn is_whole(self, inout f: Prover, p: Program, m: Lists, u: Unit, s: Summaries) {
        f.check_unit(p, m, u, s)
        assert(f.wrongs.is_empty())
    }

    // After `prove_unit`. All of it is as before afterwards.
    pub fn unit(inout self, inout f: Prover, p: Program, m: Lists, u: Unit, s: Summaries, name: Str) {
        if f.at_entry.is_empty() { return }
        for i in 0..f.proofs.len() {
            let proof = f.proofs[checked i]
            let of = f.why.of(proof.reason)
            let last = (of.first + of.count).to_usize()
            for k in of.first.to_usize()..last {
                let step = f.why.steps[checked k]
                f.why.steps[checked k].max = step.max - 1
                self.look(&f, p, m, u, s, 0, name, i, false)
                f.why.steps[checked k].max = step.max
                f.why.steps[checked k].times = step.times + 1
                self.look(&f, p, m, u, s, 2, name, i, false)
                f.why.steps[checked k].times = step.times
                // As if it were a rule that holds everywhere.
                if f.why.of(step.reason).why != proofs.Why.NonNegative && !(f.t.parts_of(step.sum).len() == 1 && f.t.parts_of(step.sum)[checked 0].factor < 0) {
                    f.why.steps[checked k].reason = proofs.NON_NEGATIVE
                    self.look(&f, p, m, u, s, 8, name, i, false)
                    f.why.steps[checked k].reason = step.reason
                }
                // The same sum with a stronger bound somewhere else in the function.
                var best = step.max
                for state in 0..f.store.saved.len().wrapping_to_u32() { for known in f.store.facts_of(state) { if known.sum == step.sum && known.max < best { best = known.max } } }
                if best < step.max {
                    f.why.steps[checked k].max = best
                    self.look(&f, p, m, u, s, 3, name, i, false)
                    f.why.steps[checked k].max = step.max
                }
            }
            if of.count > 0 {
                let left = f.why.steps[checked last - 1]
                f.why.reasons[checked proof.reason.to_usize()].count = of.count - 1
                self.look(&f, p, m, u, s, 1, name, i, false)
                f.why.reasons[checked proof.reason.to_usize()].count = of.count
                f.why.steps[checked last - 1] = left
            }
            let other = f.proofs[checked (i + 1) % checked f.proofs.len()]
            if other.fact.sum != proof.fact.sum || other.fact.max != proof.fact.max {
                f.proofs[checked i] = other
                self.look(&f, p, m, u, s, 5, name, i, false)
                f.proofs[checked i] = proof
            }
            self.is_whole(&f, p, m, u, s)
        }
        self.unproven(&f, p, m, u, s, name)
        self.starts(&f, p, m, u, s, name)
    }

    // An index that nothing shows to be in bounds gets a proof that says so.
    fn unproven(inout self, inout f: Prover, p: Program, m: Lists, u: Unit, s: Summaries, name: Str) {
        for i in 0..f.goals.len() {
            let goal = f.goals[checked i]
            if goal.is_proven || goal.kind != GoalKind.Index { continue }
            // Any of them that has its sum: the one of the place itself.
            for index in f.indices.clone().into_iter() {
                if !index.is_followed { continue }
                let first = f.why.found.len()
                f.why.found.push(proofs.step(index.fact, proofs.SAYS))
                let reason = f.why.reason(proofs.Why.Sum, 0, first)
                let at = f.proofs.len()
                f.proofs.push(Proof(fact: index.fact, reason: reason))
                f.goals[checked i].is_proven = true
                f.goals[checked i].first = at.wrapping_to_u32()
                f.goals[checked i].count = 1
                self.look(&f, p, m, u, s, 4, name, i, false)
                f.goals[checked i] = goal
                f.proofs.truncate(at)
            }
        }
        self.is_whole(&f, p, m, u, s)
    }

    fn starts(inout self, inout f: Prover, p: Program, m: Lists, u: Unit, s: Summaries, name: Str) {
        if !f.goals.iter().any(fn(goal) => goal.is_proven) { return }
        // Which blocks count is known now.
        f.check_unit(p, m, u, s)
        let is_needed = f.is_needed.clone()
        for b in 0..f.at_entry.len() {
            let entry = f.at_entry[checked b]
            if entry == NONE || !is_needed[checked b] { continue }
            // Any fact is true at the start of a block that the program never gets to. The check has to follow for it that `0 <= -1`.
            f.store.load(entry, &f.now)
            f.now.learn(f.t, Fact(sum: terms.NOTHING, max: -1), proofs.NON_NEGATIVE)
            f.at_entry[checked b] = f.store.save(f.now)
            f.check_unit(p, m, u, s)
            let is_dead = f.wrongs.is_empty()
            if is_dead { self.text.write_format(f"never runs\t{name}\t{b}\n") }
            f.at_entry[checked b] = entry
            var here = List[Known].new()
            for of in f.store.facts_of(entry) { here.push(move of) }
            for of in here {
                f.store.load(entry, &f.now)
                f.now.learn(f.t, Fact(sum: of.sum, max: of.max - 1), of.reason)
                f.at_entry[checked b] = f.store.save(f.now)
                self.look(&f, p, m, u, s, 6, name, b, is_dead)
            }
            var there = List[Known].new()
            for other in f.at_entry { if other != NONE && other != entry { for of in f.store.facts_of(other) { if there.len() < 12 && !here.iter().any(fn(x) => x.sum == of.sum) && !there.iter().any(fn(x) => x.sum == of.sum) { there.push(move of) } } } }
            for of in there {
                f.store.load(entry, &f.now)
                f.now.learn(f.t, Fact(sum: of.sum, max: of.max), of.reason)
                f.at_entry[checked b] = f.store.save(f.now)
                self.look(&f, p, m, u, s, 7, name, b, is_dead)
            }
            f.at_entry[checked b] = entry
            self.is_whole(&f, p, m, u, s)
        }
    }
}
