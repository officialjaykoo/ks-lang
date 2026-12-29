// Whether a unit is one: its blocks, places and operands. This finds mistakes of the compiler, never of a program.

use check.types
use mir.form
use mir.form.ConstKind
use mir.form.Lists
use mir.form.Op
use mir.form.Step
use mir.form.Unit
use parse.tree.NONE

// What is wrong first, or nothing.
pub fn check(l: Lists, u: Unit) -> Option[Str] {
    if u.blocks.count == 0 || u.locals.count <= u.params { return Some("no block, or no locals") }
    for number in 0..u.locals.count {
        let is_param = l.local(u, number).flags & form.IS_PARAM != 0
        if is_param != (number > 0 && number <= u.params) { return Some("the parameters are not behind the result") }
        if l.local(u, number).ty >= u.types.count { return Some("a local without a type") }
    }
    for number in 0..u.paths.count {
        let path = l.path(u, number)
        if (path.step == Step.Start) != (number == 0) || (number > 0 && path.before >= number) { return Some("a path is not behind the one it goes on from") }
        if path.step == Step.Index || path.step == Step.CheckedIndex || path.step == Step.SureIndex {
            if path.number >= u.locals.count || l.ty(u, l.local(u, path.number).ty) != types.USIZE { return Some("an index that is no local of type `usize`") }
        }
    }
    for number in 0..u.places.count {
        let place = l.place(u, number)
        if place.local >= u.locals.count || place.path >= u.paths.count || place.ty >= u.types.count { return Some("a place of nothing") }
        if place.path == 0 && place.ty != l.local(u, place.local).ty { return Some("a local with two types") }
    }
    for number in 0..u.consts.count {
        let of = l.constant(u, number)
        if of.ty >= u.types.count || (of.kind == ConstKind.Function && of.low >= u.functions.count.to_u64()) { return Some("a constant of nothing") }
    }
    var next = 0u32
    var preds = 0u32
    for number in 0..u.blocks.count {
        let block = l.block(u, number)
        if block.first != next || block.end <= next || block.end > u.ins.count { return Some("the blocks do not lie behind each other") }
        next = block.end
        for i in block.first..block.end {
            let ins = l.instruction(u, i)
            if form.is_end(ins.op) != (i + 1 == block.end) { return Some("an end that is not the last instruction of its block") }
            match operands(l, u, ins) {
                Some(wrong) => return Some(wrong),
                None => {}
            }
        }
        let last = l.instruction(u, block.end - 1)
        let extra = l.extra[checked u.extra.first.to_usize()..(u.extra.first + u.extra.count).to_usize()]
        for i in 0..form.target_count(extra, last) {
            let to = form.target(extra, last, i)
            if to >= u.blocks.count { return Some("a jump to no block") }
            if !has_pred(l, u, to, number) { return Some("a block does not know from where it is reached") }
        }
        if number > 0 && block.pred_count == 0 { return Some("a block that nothing reaches") }
        preds += block.pred_count
        match wrong_loop(l, u, number) {
            Some(wrong) => return Some(wrong),
            None => {}
        }
    }
    if next != u.ins.count || preds != u.preds.count { return Some("something is left over") }
    None
}

fn has_pred(l: Lists, u: Unit, block: u32, from: u32) -> bool {
    let of = l.block(u, block)
    for i in of.preds..of.preds + of.pred_count { if l.preds[checked (u.preds.first + i).to_usize()] == from { return true } }
    false
}

// A loop starts at a block that is reached from one in it. Of all others in the loop, each is reached only from its blocks.
fn wrong_loop(l: Lists, u: Unit, number: u32) -> Option[Str] {
    let block = l.block(u, number)
    if block.in_loop == NONE { return None }
    if block.in_loop > number { return Some("a loop starts behind a block in it") }
    var from_inside = false
    for i in block.preds..block.preds + block.pred_count {
        var from = l.preds[checked (u.preds.first + i).to_usize()]
        if from >= u.blocks.count { return Some("a block is reached from none") }
        // Up through the loops around it.
        from = l.block(u, from).in_loop
        while from != NONE && from != block.in_loop { from = l.block(u, from).around }
        if from != NONE { from_inside = true } else if block.in_loop != number { return Some("a loop is entered in its middle") }
    }
    if from_inside || block.in_loop != number { None } else { Some("a loop that does not go around") }
}

fn is_operand(u: Unit, operand: u32) -> bool {
    form.number_of(operand) < (if form.kind_of(operand) == form.CONST { u.consts.count } else { u.places.count })
}

fn is_value(u: Unit, operand: u32) -> bool {
    is_operand(u, operand) && form.kind_of(operand) != form.INOUT
}

fn is_list(l: Lists, u: Unit, at: u32, for_call: bool) -> bool {
    if at >= u.extra.count || at + l.number(u, at) >= u.extra.count { return false }
    for operand in l.list(u, at) { if !is_operand(u, operand) || (!for_call && !is_value(u, operand)) { return false } }
    true
}

fn operands(l: Lists, u: Unit, ins: form.Ins) -> Option[Str] {
    let has_target = !form.is_end(ins.op) || (form.is_call(ins.op) && ins.a != NONE)
    if has_target && ins.a >= (if ins.op == Op.Lend { u.locals.count } else { u.places.count }) { return Some("a value that goes nowhere") }
    let is_right = match ins.op {
        Op.Make => is_list(l, u, ins.b, false),
        Op.Array => is_list(l, u, ins.b, false),
        Op.Tuple => is_list(l, u, ins.b, false),
        Op.Variant => is_list(l, u, ins.b, false),
        Op.AtMost => is_list(l, u, ins.b, false) && ins.c + 4 + 4 * l.number(u, ins.b) <= u.extra.count,
        Op.Slice => {
            let (start, end) = (l.number(u, ins.c), l.number(u, ins.c + 1))
            is_value(u, ins.b) && (start == NONE || is_value(u, start)) && (end == NONE || is_value(u, end))
        }
        Op.Len => ins.b < u.places.count,
        Op.Tag => ins.b < u.places.count,
        Op.Address => ins.b < u.places.count,
        Op.Lend => ins.b < u.places.count && l.local(u, ins.a).flags & form.IS_LENT != 0,
        Op.Drop => true,
        Op.DropIf => is_bool(l, u, ins.b),
        Op.Gone => false,
        Op.Goto => true,
        Op.Return => true,
        Op.Unreachable => true,
        Op.Stop => ins.a == NONE || (is_value(u, ins.a) && form.kind_of(ins.a) == form.CONST),
        Op.Switch => is_bool(l, u, ins.a),
        Op.Choose => ins.a < u.places.count && l.number(u, ins.c) > 0 && ins.c + 4 * l.number(u, ins.c) - 2 < u.extra.count,
        Op.Check => is_bool(l, u, ins.a) && l.number(u, ins.c) < u.functions.count,
        Op.Call => ins.b < u.functions.count && is_list(l, u, ins.c + 1, true),
        Op.CallBuiltin => is_type(l, u, ins.c + 1) && is_type(l, u, ins.c + 2) && is_list(l, u, ins.c + 3, true),
        Op.CallBoxed => is_value(u, ins.b) && is_list(l, u, ins.c + 1, true),
        Op.Inside => is_operand(u, ins.b) && is_function(l, u, ins.c + 2, true) && is_function(l, u, ins.c + 3, false) && is_value(u, l.number(u, ins.c + 4)),
        Op.Spawn => (ins.b == NONE || is_operand(u, ins.b)) && is_function(l, u, ins.c + 1, false) && is_value(u, l.number(u, ins.c + 2)),
        Op.ParFor => {
            let (grain, first) = (l.number(u, ins.c + 4), l.number(u, ins.c + 5))
            ins.b < u.functions.count && is_function(l, u, ins.c + 1, true) && is_value(u, l.number(u, ins.c + 2)) && is_value(u, l.number(u, ins.c + 3)) && (grain == NONE || is_value(u, grain)) && (first == NONE || is_value(u, first)) && is_list(l, u, ins.c + 6, false)
        }
        _ => is_value(u, ins.b) && (!has_two(ins.op) || is_value(u, ins.c)),
    }
    if is_right { None } else { Some("an instruction with a wrong operand") }
}

fn is_type(l: Lists, u: Unit, at: u32) -> bool {
    l.number(u, at) == NONE || l.number(u, at) < u.types.count
}

fn is_function(l: Lists, u: Unit, at: u32, or_none: bool) -> bool {
    let number = l.number(u, at)
    number < u.functions.count || (or_none && number == NONE)
}

fn is_bool(l: Lists, u: Unit, operand: u32) -> bool {
    if !is_value(u, operand) { return false }
    let number = form.number_of(operand)
    l.ty(u, if form.kind_of(operand) == form.CONST { l.constant(u, number).ty } else { l.place(u, number).ty }) == types.BOOL
}

fn has_two(op: Op) -> bool {
    match op {
        Op.Use => false,
        Op.Neg => false,
        Op.Not => false,
        Op.Filled => false,
        Op.Box => false,
        Op.Cast => false,
        Op.WrappingCast => false,
        Op.TruncatedCast => false,
        Op.TryCast => false,
        _ => true,
    }
}
