// Whether a unit is one: its blocks, places and operands. This finds mistakes of the compiler, never of a program.

use check.ty.check_types
use mir.lower_columns
use mir.mir_types
use mir.mir_types.ConstKind
use mir.mir_types.Lists
use mir.mir_types.Op
use mir.mir_types.Step
use mir.mir_types.Unit
use mir.lower_program.Program
use parse.tree.NONE

// What is wrong first, or nothing.
pub fn check(p: Program, l: Lists, u: Unit) -> Option[Str] {
    if u.blocks.count == 0 || u.locals.count <= u.params { return Some("no block, or no locals") }
    for number in 0..u.locals.count {
        let is_param = l.local(u, number).flags & mir_types.IS_PARAM != 0
        if is_param != (number > 0 && number <= u.params) { return Some("the parameters are not behind the result") }
        if l.local(u, number).ty >= u.types.count { return Some("a local without a type") }
    }
    for number in 0..u.paths.count {
        let path = l.path(u, number)
        if (path.step == Step.Start) != (number == 0) || (number > 0 && path.before >= number) { return Some("a path is not behind the one it goes on from") }
        if mir_types.is_index(path.step) {
            if path.number >= u.locals.count || l.ty(u, l.local(u, path.number).ty) != check_types.USIZE { return Some("an index that is no local of type `usize`") }
        }
    }
    // Which of the places an instruction can name: an element with columns has none, only its fields do.
    var names = List[bool].new()
    for number in 0..u.places.count {
        let place = l.place(u, number)
        if place.local >= u.locals.count || place.path >= u.paths.count || place.ty >= u.types.count { return Some("a place of nothing") }
        if place.path == 0 && place.ty != l.local(u, place.local).ty { return Some("a local with two types") }
        let paths = l.paths[checked u.paths.first.to_usize()..(u.paths.first + u.paths.count).to_usize()]
        names.push(!lower_columns.is_whole(p, paths, place.path, l.ty(u, l.local(u, place.local).ty)))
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
            if mir_types.is_end(ins.op) != (i + 1 == block.end) { return Some("an end that is not the last instruction of its block") }
            match operands(names[..], l, u, ins) {
                Some(wrong) => return Some(wrong),
                None => {}
            }
        }
        let last = l.instruction(u, block.end - 1)
        let extra = l.extra[checked u.extra.first.to_usize()..(u.extra.first + u.extra.count).to_usize()]
        for i in 0..mir_types.target_count(extra, last) {
            let to = mir_types.target(extra, last, i)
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

fn is_place(names: Slice[bool], number: u32) -> bool {
    number.to_usize() < names.len() && names[checked number.to_usize()]
}

fn is_operand(names: Slice[bool], u: Unit, operand: u32) -> bool {
    let number = mir_types.number_of(operand)
    if mir_types.kind_of(operand) == mir_types.CONST { number < u.consts.count } else { is_place(names, number) }
}

fn is_value(names: Slice[bool], u: Unit, operand: u32) -> bool {
    is_operand(names, u, operand) && mir_types.kind_of(operand) != mir_types.INOUT
}

fn is_list(names: Slice[bool], l: Lists, u: Unit, at: u32, for_call: bool) -> bool {
    if at >= u.extra.count || at + l.number(u, at) >= u.extra.count { return false }
    for operand in l.list(u, at) { if !is_operand(names, u, operand) || (!for_call && !is_value(names, u, operand)) { return false } }
    true
}

fn operands(names: Slice[bool], l: Lists, u: Unit, ins: mir_types.Ins) -> Option[Str] {
    let has_target = !mir_types.is_end(ins.op) || (mir_types.is_call(ins.op) && ins.a != NONE)
    if has_target && !(if ins.op == Op.Lend { ins.a < u.locals.count } else { is_place(names, ins.a) }) { return Some("a value that goes nowhere") }
    let is_right = match ins.op {
        Op.Make => is_list(names, l, u, ins.b, false),
        Op.Array => is_list(names, l, u, ins.b, false),
        Op.Tuple => is_list(names, l, u, ins.b, false),
        Op.Variant => is_list(names, l, u, ins.b, false),
        Op.AtMost => is_list(names, l, u, ins.b, false) && ins.c + 4 + 4 * l.number(u, ins.b) <= u.extra.count,
        Op.Slice => {
            let (start, end) = (l.number(u, ins.c), l.number(u, ins.c + 1))
            is_value(names, u, ins.b) && (start == NONE || is_value(names, u, start)) && (end == NONE || is_value(names, u, end))
        }
        Op.Simd => is_list(names, l, u, ins.c, false) && ins.c + 1 + l.number(u, ins.c) + l.number(u, ins.c + 1 + l.number(u, ins.c)) < u.extra.count,
        Op.Select => is_value(names, u, ins.b) && is_value(names, u, l.number(u, ins.c)) && is_value(names, u, l.number(u, ins.c + 1)),
        Op.Lanes => is_value(names, u, ins.b) && is_value(names, u, l.number(u, ins.c)) && l.number(u, ins.c + 1) > 0,
        Op.Len => is_place(names, ins.b),
        Op.Tag => is_place(names, ins.b),
        Op.Address => is_place(names, ins.b),
        Op.ExternGlobal => true,
        Op.Lend => is_place(names, ins.b) && l.local(u, ins.a).flags & mir_types.IS_LENT != 0,
        Op.Drop => true,
        Op.DropIf => is_bool(names, l, u, ins.b),
        Op.Gone => false,
        Op.Goto => true,
        Op.Return => true,
        Op.Unreachable => true,
        Op.Stop => ins.a == NONE || (is_value(names, u, ins.a) && mir_types.kind_of(ins.a) == mir_types.CONST),
        Op.Switch => is_bool(names, l, u, ins.a),
        Op.Choose => is_place(names, ins.a) && l.number(u, ins.c) > 0 && ins.c + 4 * l.number(u, ins.c) - 2 < u.extra.count,
        Op.Check => is_bool(names, l, u, ins.a) && l.number(u, ins.c) < u.functions.count,
        Op.Call => ins.b < u.functions.count && is_list(names, l, u, ins.c + 1, true),
        Op.CallBuiltin => is_type(l, u, ins.c + 1) && is_type(l, u, ins.c + 2) && is_list(names, l, u, ins.c + 3, true),
        Op.CallBoxed => is_value(names, u, ins.b) && is_list(names, l, u, ins.c + 1, true),
        Op.Inside => is_operand(names, u, ins.b) && is_function(l, u, ins.c + 2, true) && is_function(l, u, ins.c + 3, false) && is_value(names, u, l.number(u, ins.c + 4)),
        Op.Spawn => (ins.b == NONE || is_operand(names, u, ins.b)) && is_function(l, u, ins.c + 1, false) && is_value(names, u, l.number(u, ins.c + 2)),
        Op.ParFor => {
            let (grain, first) = (l.number(u, ins.c + 4), l.number(u, ins.c + 5))
            ins.b < u.functions.count && is_function(l, u, ins.c + 1, true) && is_value(names, u, l.number(u, ins.c + 2)) && is_value(names, u, l.number(u, ins.c + 3)) && (grain == NONE || is_value(names, u, grain)) && (first == NONE || is_value(names, u, first)) && is_list(names, l, u, ins.c + 6, false)
        }
        _ => is_value(names, u, ins.b) && (!has_two(ins.op) || is_value(names, u, ins.c)),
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

fn is_bool(names: Slice[bool], l: Lists, u: Unit, operand: u32) -> bool {
    if !is_value(names, u, operand) { return false }
    let number = mir_types.number_of(operand)
    l.ty(u, if mir_types.kind_of(operand) == mir_types.CONST { l.constant(u, number).ty } else { l.place(u, number).ty }) == check_types.BOOL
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
