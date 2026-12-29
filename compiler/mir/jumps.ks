// A loop that is only a `match` on a state: a way around it on which the next state is a constant goes to the arm of that at once.
//
//     state = State.Word      // and then to the start of the loop, which looks at `state`
//
// LLVM does this too, but only if the function is small, and the prover would have to know nothing about the lengths at the start of the loop
// that does not hold in every state.

use check.types
use mir.form
use mir.form.ConstKind
use mir.form.Lists
use mir.form.Op
use mir.program.Program
use parse.tree.NONE
use prove.places

// How often the value may come from another local.
comptime let MAX_COPIES: usize = 4

// `made` has one function that is not sealed yet, and `ends` says where a jump to each block ends up. Says whether something changed.
pub fn shorten(p: Program, inout made: Lists, ends: List[u32]) -> bool {
    var is_new = false
    for b in 0..made.blocks.len() {
        if ends[checked b].to_usize() != b || made.blocks[b].end == made.blocks[b].first { continue }
        let at = made.blocks[b].end.to_usize() - 1
        let last = made.ins[checked at]
        if last.op != Op.Goto { continue }
        let start = made.blocks[checked ends[checked last.a.to_usize()].to_usize()]
        if start.end != start.first + 1 { continue }
        let choice = made.ins[checked start.first.to_usize()]
        if choice.op != Op.Choose { continue }
        let state = made.places[checked choice.a.to_usize()]
        if state.path != 0 || is_lent(made, state.local) { continue }
        match next_state(p, made, made.blocks[b].first.to_usize(), at, state.local) {
            Some(value) => {
                made.ins[checked at].a = arm(made, choice.c, value)
                is_new = true
            }
            None => {}
        }
    }
    is_new
}

// Whether something may change the local without its name.
fn is_lent(made: Lists, local: u32) -> bool {
    if made.locals[checked local.to_usize()].flags & (form.IS_LENT | form.IS_INOUT) != 0 { return true }
    for ins in made.ins { if (ins.op == Op.Address || ins.op == Op.Lend) && made.places[checked ins.b.to_usize()].local == local { return true } }
    false
}

// The value that the local has behind the instructions, if they give it one that is the same each time.
fn next_state(p: Program, made: Lists, first: usize, end: usize, state: u32) -> Option[u64] {
    var (local, copies) = (state, 0usize)
    var i = end
    while i > first {
        i -= 1
        let ins = made.ins[checked i]
        let to = places.result(ins)
        if to == NONE || made.places[checked to.to_usize()].local != local { continue }
        if made.places[checked to.to_usize()].path != 0 { return None }
        if ins.op == Op.Variant { return if made.extra[checked ins.b.to_usize()] == 0 { Some(ins.c.to_u64()) } else { None } }
        if ins.op != Op.Use { return None }
        let number = form.number_of(ins.b).to_usize()
        if form.kind_of(ins.b) == form.CONST { return value_of(p, made, number) }
        let from = made.places[checked number]
        if from.path != 0 || copies == MAX_COPIES { return None }
        local = from.local
        copies += 1
    }
    None
}

// The bits that a `Choose` compares.
fn value_of(p: Program, made: Lists, number: usize) -> Option[u64] {
    let of = made.consts[checked number]
    let ty = made.types[checked of.ty.to_usize()]
    match of.kind {
        ConstKind.Int => if ty == types.I128 || ty == types.U128 { None } else { Some(of.low) },
        ConstKind.Char => Some(of.low),
        ConstKind.Make => if made.extra[checked of.low.to_usize()] == 0 && !p.known.variants_of(ty).is_empty() { Some(of.high) } else { None },
        _ => None,
    }
}

// Where a `Choose` goes with this value.
fn arm(made: Lists, at: u32, value: u64) -> u32 {
    let first = at.to_usize()
    let count = made.extra[checked first].to_usize()
    for i in 0..count - 1 {
        let low = first + 1 + 2 * count + 2 * i
        if made.extra[checked low].to_u64() | made.extra[checked low + 1].to_u64() << 32u64 == value { return made.extra[checked first + 1 + i] }
    }
    made.extra[checked first + count]
}
