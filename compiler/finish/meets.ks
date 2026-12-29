// Loops where one index goes up from zero and another one down until they meet, as in
//
//     while lo < hi {
//         swap(&a[lo], &a[hi])
//         lo += 1
//         hi -= 1
//     }
//
// If a proof shows that `hi` is in an array of `n`, then `lo` is below half of `n` in each round: the first round shows that `hi` starts below
// `n`, and in round `r` it is `r < hi - r` with that first `hi`. LLVM cannot count such a loop. So a compare with that number stands in front of each round. It never fails, LLVM takes from it how
// often the loop runs at most, and it is gone once the loop is unrolled.

use check.types
use check.types.Kind
use finish.draft.Draft
use mir.form
use mir.form.Lists
use mir.form.Op
use mir.form.Unit
use mir.program.Program
use parse.tree.NONE
use prove.locals
use prove.places
use prove.prover.GoalKind
use prove.prover.Prover

// Loops with more rounds are not unrolled anyway.
comptime let MAX_ROUNDS: i128 = 16

@derive(Copy)
type Meeting {
    header: u32,
    low: u32,
    rounds: u64,
}

// `d` has the unit that `prover` has proven last, with all its blocks where they were.
pub fn write(p: Program, m: Lists, u: Unit, inout prover: Prover, inout d: Draft) {
    for header in 0..u.blocks.count {
        if m.block(u, header).in_loop != header { continue }
        match find(p, m, u, &prover, header) {
            Some(of) => {
                let first = d.way(of.header, 0)
                let stop = d.new_block()
                d.node = m.instruction(u, m.block(u, header).first).node
                d.end(Op.Stop, NONE, NONE, NONE)
                let block = d.new_block()
                let low = d.whole_place(of.low)
                let most = d.number(types.USIZE, of.rounds)
                let holds = d.make(Op.Less, types.BOOL, low, most)
                d.end(Op.Switch, holds, first, stop)
                d.set_way(of.header, 0, block)
            }
            None => {}
        }
    }
}

fn find(p: Program, m: Lists, u: Unit, inout prover: Prover, header: u32) -> Option[Meeting] {
    // One way in, and one back.
    let of = m.block(u, header)
    if of.pred_count != 2 { return None }
    var (before, back) = (m.pred(u, of, 0), m.pred(u, of, 1))
    if prover.o.is_in(m, u, before, header) { swap(&before, &back) }
    if prover.o.is_in(m, u, before, header) || !prover.o.is_in(m, u, back, header) { return None }
    let test = m.instruction(u, of.end - 1)
    if test.op != Op.Switch || of.end - of.first < 2 { return None }
    let less = m.instruction(u, of.end - 2)
    if less.op != Op.Less || places.whole(m, u, form.COPY | less.a) != places.whole(m, u, test.a) { return None }
    let (low, high) = (places.whole(m, u, less.b), places.whole(m, u, less.c))
    if low == NONE || high == NONE || low == high { return None }
    if !starts_at_zero(m, u, &prover, low, before) { return None }
    let down = step(m, u, &prover, high, Op.Sub, header)
    if down == NONE { return None }
    let up = step(m, u, &prover, low, Op.Add, header)
    if up == NONE { return None }
    let to_step = block_of(m, u, down)
    for b in [test.b, block_of(m, u, up), to_step][..] { if !is_on_way(m, u, prover, b, back, header) { return None } }
    // An access with `high` in each round, before that goes down.
    var len = NONE.to_i128()
    for goal in prover.goals {
        if goal.kind != GoalKind.Index || !goal.is_proven || goal.ins >= down && block_of(m, u, goal.ins) == to_step { continue }
        let (local, path) = places.with_index(m, u, goal.ins, goal.number)
        if m.path(u, path).number != high { continue }
        let at = block_of(m, u, goal.ins)
        if !prover.o.is_in(m, u, at, header) || !is_on_way(m, u, prover, at, to_step, header) { continue }
        let ty = locals.type_behind(p, m, u, m.path(u, path).before, prover.l.types[checked local.to_usize()])
        if p.kind(ty) == Kind.Array && locals.array_len(p, ty) < len { len = locals.array_len(p, ty) }
    }
    let rounds = (len + 1) / 2
    if rounds == 0 || rounds > MAX_ROUNDS { None } else { Some(Meeting(header: header, low: low, rounds: rounds.wrapping_to_u64())) }
}

// Where the only change of the local in the loop is, if that is one step and comes once in a round, or `NONE`. Nothing but whole values may
// change it anywhere.
fn step(m: Lists, u: Unit, inout prover: Prover, local: u32, op: Op, header: u32) -> u32 {
    if prover.l.has(local, locals.IS_SHARED) || prover.l.types[checked local.to_usize()] != types.USIZE { return NONE }
    // Its start and the step. The end of most loops is set once.
    if prover.l.writes[checked local.to_usize()] < 2 { return NONE }
    if prover.l.lent.iter().any(fn(of) => of.0 == local || m.place(u, of.1).local == local) { return NONE }
    var (at, count) = (NONE, if local <= u.params { 1u32 } else { 0u32 })
    for i in 0..u.ins.count {
        let ins = m.instruction(u, i)
        let to = places.result(ins)
        if to == NONE || places.whole(m, u, form.COPY | to) != local { continue }
        count += 1
        let block = block_of(m, u, i)
        if !prover.o.is_in(m, u, block, header) { continue }
        if at != NONE || m.block(u, block).in_loop != header || ins.op != op || places.whole(m, u, ins.b) != local || !prover.is_number(m, u, ins.c, 1) { return NONE }
        at = i
    }
    if count == prover.l.writes[checked local.to_usize()] { at } else { NONE }
}

fn starts_at_zero(m: Lists, u: Unit, inout prover: Prover, local: u32, block: u32) -> bool {
    let of = m.block(u, block)
    for k in 0..of.end - of.first {
        let ins = m.instruction(u, of.end - 1 - k)
        let to = places.result(ins)
        if to != NONE && places.whole(m, u, form.COPY | to) == local { return ins.op == Op.Use && form.kind_of(ins.b) == form.CONST && prover.is_number(m, u, ins.b, 0) }
    }
    false
}

fn block_of(m: Lists, u: Unit, at: u32) -> u32 {
    for b in 0..u.blocks.count { if at >= m.block(u, b).first && at < m.block(u, b).end { return b } }
    NONE
}

// Whether each way from the start of the loop to the block `to` goes through `by`.
fn is_on_way(m: Lists, u: Unit, prover: Prover, by: u32, to: u32, header: u32) -> bool {
    if by == to || by == header { return true }
    if to == header { return false }
    var seen = List[u32].new()
    seen.push(to)
    var next = 0usize
    while next < seen.len() {
        let of = m.block(u, seen[next])
        next += 1
        for k in 0..of.pred_count {
            let from = m.pred(u, of, k)
            if from == by { continue }
            if from == header { return false }
            if !seen.iter().any(fn(b) => b == from) { seen.push(from) }
        }
    }
    true
}
