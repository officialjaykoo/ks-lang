// What code generation may tell LLVM about memory: which parameters nothing else reaches, which are never written, and which lists in
// parameters keep their elements apart from each other for the whole function.
//
//     let summaries = Summaries.of(p, made.lists, made.units, &walk)
//     let facts = Aliases.of(p, made.lists, made.units, summaries, walk)
//
// A wrong answer here breaks no rule that the check of proofs knows: the program only does something else once it is optimized. So a fact stands
// only where all of these hold, and nothing is guessed from what a function is for.
//
// - No other language calls the function: it may pass anything.
// - `noalias` is for what goes by a pointer and has no pointer, view or cell in it. Of parameters that are lent, one call may get the same
//   value twice. That does no harm unless a closure among them changes what it took, so then none of them has it.
// - `readonly` is for what is lent, has no cell in it, and is not written: see `summaries.WRITES`.
// - A list is apart from the others if it is never replaced, and its elements cannot go to another list of the same type in the parameters.
//
// They belong to an instance and not to its code, like the summaries that they come from.

use base.names
use check.types.Kind
use mir.form
use mir.form.Lists
use mir.form.Unit
use mir.known
use mir.program.Program
use mir.summaries
use mir.summaries.Own
use mir.summaries.Summaries
use mir.summaries.Walk
use parse.tree.NONE

pub comptime let NO_ALIAS: u8 = 1
pub comptime let READ_ONLY: u8 = 2

pub type Aliases {
    // For each parameter of each unit, one behind the other, and where those of each unit end.
    pub params: List[u8],
    pub param_ends: List[u32],
    // The lists that stay apart, in the same way. None of a unit, or two and more; one with columns counts as many as these are.
    pub apart: List[Own],
    pub apart_ends: List[u32],
}

impl Aliases {
    // `w` is what `Summaries.of` left there.
    pub fn of(p: Program, l: Lists, units: List[Unit], s: Summaries, w: Walk) -> Aliases {
        var all = Aliases(params: List.new(), param_ends: List.new(), apart: List.new(), apart_ends: List.new())
        var cells = List[u8].filled(p.checked_program.heads.pool.len(), 0)
        var closed = List[bool].filled(units.len(), false)
        for unit in w.shared { closed[checked unit.to_usize()] = true }
        var first = 0usize
        for (i, u) in units.iter().enumerate() {
            let number = i.wrapping_to_u32()
            let is_outside = w.is_outside(number)
            var changes_lent = false
            for k in 0..u.params {
                let of = l.local(u, k + 1)
                if is_lent(of.flags) && p.has(l.ty(u, of.ty), known.IS_AGGREGATE) && s.does(number, k, summaries.WRITES) { changes_lent = true }
            }
            for k in 0..u.params {
                let of = l.local(u, k + 1)
                let ty = l.ty(u, of.ty)
                // The value that a closure looks at is behind what it took.
                let is_known = !is_outside && (k != 1 || !closed[checked i]) && (of.flags & form.IS_INOUT != 0 || p.has(ty, known.IS_AGGREGATE))
                var facts = 0u8
                if is_known && !(changes_lent && is_lent(of.flags)) && !p.has(ty, known.MAY_ALIAS) { facts |= NO_ALIAS }
                if is_known && is_lent(of.flags) && !s.does(number, k, summaries.WRITES) && !has_cell(p, ty, &cells) { facts |= READ_ONLY }
                all.params.push(facts)
            }
            all.param_ends.push(all.params.len().wrapping_to_u32())
            let end = w.own_ends[checked i].to_usize()
            if !is_outside && !closed[checked i] { all.keep_apart(p, w.own[checked first..end]) }
            all.apart_ends.push(all.apart.len().wrapping_to_u32())
            first = end
        }
        all
    }

    fn keep_apart(inout self, p: Program, lists: Slice[Own]) {
        let before = self.apart.len()
        var count = 0usize
        for (i, of) in lists.iter().enumerate() {
            if of.moves & summaries.REPLACED != 0 { continue }
            // Elements that left matter only where another list can take them.
            var goes = false
            if of.moves & summaries.LEAVES != 0 { for (k, other) in lists.iter().enumerate() { if k != i && other.ty == of.ty && other.moves & summaries.ENTERS != 0 { goes = true } } }
            if goes { continue }
            // That the columns of a list in a field are apart from each other is not said: no program can try it before code generation is there.
            count += if of.field == NONE { columns(p, of.ty) } else { 1 }
            self.apart.push(move of)
        }
        if count < 2 { self.apart.truncate(before) }
    }
}

fn is_lent(flags: u32) -> bool {
    flags & (form.IS_INOUT | form.IS_MOVE) == 0
}

// How many arrays a list has.
pub fn columns(p: Program, list: u32) -> usize {
    // A pointer for each, the length and the capacity.
    if p.has(list, known.HAS_COLUMNS) { p.known.fields(list).len() - 2 } else { 1 }
}

// Whether others may write a value of the type while it is lent. In `answers`, 1 says that it is not so and 2 that it is.
fn has_cell(p: Program, ty: u32, inout answers: List[u8]) -> bool {
    let at = ty.to_usize()
    if answers[checked at] != 0 { return answers[checked at] == 2 }
    answers[checked at] = 1
    let item = p.checked_program.heads.pool.item(ty)
    var found = item.kind == Kind.Declared && item.a == p.checked_program.heads.decls.std_item(names.UNSAFE_CELL)
    if item.kind == Kind.Array { found = has_cell(p, item.a, &answers) }
    if item.kind == Kind.Declared || item.kind == Kind.Tuple || item.kind == Kind.Closure { for part in p.known.fields(ty) { found = has_cell(p, part, &answers) || found } }
    if found { answers[checked at] = 2 }
    found
}
