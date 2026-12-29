// Why facts hold. A reason is there once and points to steps written before it, so a fact has only its number. A proof is read out of them
// only for a goal that needs it.

use prove.terms.Fact

@derive(Copy, Eq, Show)
pub enum Why {
    // No number without a sign is below zero.
    NonNegative,
    // The local always has this value.
    Constant,
    // Nothing of its type is larger.
    Largest,
    // The `bool` is the comparison that says so, and the steps, if there are any, are added to that.
    Says,
    // The condition at the end of the block went this way.
    Branch,
    // The `assert` at the end of the block passed.
    Assert,
    // A value or a length got its value in the block.
    Assign,
    // It was computed in the block. Operators wrap: the steps show that this did not.
    Computed,
    // An access in the block had an index that is in bounds.
    Index,
    // The number is above zero, or below it, as the steps show, so it is not zero.
    Sign,
    // The step, multiplied with the local whose number is in place of the block.
    Times,
    // The function requires it, so its callers prove it.
    Requires,
    // It holds about the parameters of a kernel or closure wherever that is started or made.
    Outside,
    // The index never gets smaller as the loops of its nest go on, and this is its last value: see `nests.ks`.
    Nest,
    // Added up from the steps, before something in them changed.
    Sum,
}

// Those that are the same everywhere.
pub comptime let NON_NEGATIVE: u32 = 0
pub comptime let CONSTANT: u32 = 1
pub comptime let LARGEST: u32 = 2
pub comptime let SAYS: u32 = 3

@derive(Copy)
pub type Reason {
    pub why: Why,
    pub block: u32,
    // In `Proofs.steps`.
    pub first: u32,
    pub count: u32,
}

// `times` this fact, one line of a proof.
@derive(Copy)
pub type Step {
    pub times: i64,
    pub sum: u32,
    pub reason: u32,
    pub max: i128,
}

pub type Proofs {
    pub reasons: List[Reason],
    pub steps: List[Step],
    // The steps that were found last, until `reason` takes them.
    pub found: List[Step],
}

pub fn step(of: Fact, reason: u32) -> Step {
    Step(times: 1, sum: of.sum, reason: reason, max: of.max)
}

impl Proofs {
    pub fn new() -> Proofs {
        Proofs(reasons: List.new(), steps: List.new(), found: List.new())
    }

    // For another function. The memory stays.
    pub fn clear(inout self) {
        self.reasons.clear()
        self.steps.clear()
        self.found.clear()
        for why in [Why.NonNegative, Why.Constant, Why.Largest, Why.Says][..] { self.reasons.push(Reason(why: why, block: 0, first: 0, count: 0)) }
    }

    // Takes the steps in `found` from `first` on.
    pub fn reason(inout self, why: Why, block: u32, first: usize) -> u32 {
        let start = self.steps.len()
        for i in first..self.found.len() { self.steps.push(move self.found[i]) }
        self.found.truncate(first)
        // The last one can be the same.
        let last = self.reasons[checked self.reasons.len() - 1]
        if start == self.steps.len() && last.why == why && last.block == block && last.count == 0 { return self.reasons.len().wrapping_to_u32() - 1 }
        self.reasons.push(Reason(why: why, block: block, first: start.wrapping_to_u32(), count: (self.steps.len() - start).wrapping_to_u32()))
        self.reasons.len().wrapping_to_u32() - 1
    }

    pub fn simple(inout self, why: Why, block: u32) -> u32 {
        let first = self.found.len()
        self.reason(why, block, first)
    }

    pub fn of(self, reason: u32) -> Reason {
        self.reasons[checked reason.to_usize()]
    }
}
