// The places and operands of an instruction.

use mir.form
use mir.form.Ins
use mir.form.Lists
use mir.form.Op
use mir.form.Unit
use parse.tree.NONE

// The place that gets the value of the instruction, or `NONE`.
pub fn result(ins: Ins) -> u32 {
    match ins.op {
        Op.Store => NONE,
        Op.Drop => NONE,
        Op.DropIf => NONE,
        Op.Gone => NONE,
        Op.Lend => NONE,
        Op.Goto => NONE,
        Op.Switch => NONE,
        Op.Choose => NONE,
        Op.Check => NONE,
        Op.Return => NONE,
        Op.Stop => NONE,
        Op.Unreachable => NONE,
        _ => ins.a,
    }
}

// Whether it has two operands, `b` and `c`.
pub fn is_binary(op: Op) -> bool {
    match op {
        Op.Add => true,
        Op.Sub => true,
        Op.Mul => true,
        Op.Div => true,
        Op.Rem => true,
        Op.BitAnd => true,
        Op.BitOr => true,
        Op.BitXor => true,
        Op.Shl => true,
        Op.Shr => true,
        _ => is_comparison(op),
    }
}

pub fn is_comparison(op: Op) -> bool {
    match op {
        Op.EqualTo => true,
        Op.NotEqual => true,
        Op.Less => true,
        Op.LessEq => true,
        Op.Greater => true,
        Op.GreaterEq => true,
        _ => false,
    }
}

// Whether the one operand is `b`, a number that becomes another one.
pub fn is_unary(op: Op) -> bool {
    match op {
        Op.Use => true,
        Op.Neg => true,
        Op.Not => true,
        _ => is_cast(op),
    }
}

pub fn is_cast(op: Op) -> bool {
    op == Op.Cast || op == Op.WrappingCast || op == Op.TruncatedCast
}

// The local that an operand is, if it is a whole one, or `NONE`.
pub fn whole(m: Lists, u: Unit, operand: u32) -> u32 {
    if operand == NONE || form.kind_of(operand) == form.CONST { return NONE }
    let place = m.place(u, form.number_of(operand))
    if place.path == 0 { place.local } else { NONE }
}

fn push(operand: u32, inout to: List[u32]) {
    if operand != NONE && form.kind_of(operand) != form.CONST { to.push(form.number_of(operand)) }
}

// The arguments of a call: where the list of them is.
pub fn arguments(ins: Ins) -> u32 {
    if ins.op == Op.CallBuiltin { ins.c + 3 } else { ins.c + 1 }
}

// All places in the order in which they are evaluated: the one of the result comes last.
pub fn of(m: Lists, u: Unit, ins: Ins, inout to: List[u32]) {
    to.clear()
    match ins.op {
        Op.Goto => return,
        Op.Return => return,
        Op.Unreachable => return,
        Op.Stop => return,
        Op.Gone => return,
        Op.Switch => return push(ins.a, &to),
        Op.Check => return push(ins.a, &to),
        Op.Choose => return to.push(ins.a),
        Op.Lend => return to.push(ins.b),
        Op.Drop => return to.push(ins.a),
        Op.DropIf => to.push(ins.b),
        Op.Address => to.push(ins.b),
        Op.Tag => to.push(ins.b),
        Op.Len => to.push(ins.b),
        Op.Make => { for operand in m.list(u, ins.b) { push(operand, &to) } }
        Op.Array => { for operand in m.list(u, ins.b) { push(operand, &to) } }
        Op.Tuple => { for operand in m.list(u, ins.b) { push(operand, &to) } }
        Op.Variant => { for operand in m.list(u, ins.b) { push(operand, &to) } }
        Op.AtMost => { for operand in m.list(u, ins.b) { push(operand, &to) } }
        Op.Simd => { for operand in m.list(u, ins.c) { push(operand, &to) } }
        Op.Load => {
            push(ins.b, &to)
            push(ins.c, &to)
        }
        Op.Store => {
            push(ins.b, &to)
            push(ins.c, &to)
        }
        Op.Slice => {
            push(ins.b, &to)
            push(m.number(u, ins.c), &to)
            push(m.number(u, ins.c + 1), &to)
        }
        Op.Select => {
            push(ins.b, &to)
            push(m.number(u, ins.c), &to)
            push(m.number(u, ins.c + 1), &to)
        }
        Op.Lanes => {
            push(ins.b, &to)
            push(m.number(u, ins.c), &to)
        }
        Op.Call => { for operand in m.list(u, ins.c + 1) { push(operand, &to) } }
        Op.CallBuiltin => { for operand in m.list(u, ins.c + 3) { push(operand, &to) } }
        Op.CallBoxed => {
            push(ins.b, &to)
            for operand in m.list(u, ins.c + 1) { push(operand, &to) }
        }
        Op.Inside => {
            push(ins.b, &to)
            push(m.number(u, ins.c + 4), &to)
        }
        Op.Spawn => {
            push(ins.b, &to)
            push(m.number(u, ins.c + 2), &to)
        }
        Op.ParFor => {
            for i in 2..5u32 { push(m.number(u, ins.c + i), &to) }
            for operand in m.list(u, ins.c + 6) { push(operand, &to) }
            push(m.number(u, ins.c + 5), &to)
        }
        _ => {
            push(ins.b, &to)
            if is_binary(ins.op) { push(ins.c, &to) }
        }
    }
    if ins.a != NONE { to.push(ins.a) }
}
