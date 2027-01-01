// Whether two units are the same but for the numbers of their types and functions. For an instance that shares its code, and the one made by itself.

use mir.mir_types.ConstKind
use mir.mir_types.Lists
use mir.mir_types.Op
use mir.mir_types.Unit

fn has_type(l: Lists, u: Unit, m: Lists, v: Unit, a: u32, b: u32) -> bool { l.ty(u, a) == m.ty(v, b) }

fn has_function(l: Lists, u: Unit, m: Lists, v: Unit, a: u32, b: u32) -> bool { l.function(u, a) == m.function(v, b) }

// What is not the same first, or nothing.
pub fn difference(l: Lists, u: Unit, m: Lists, v: Unit) -> Option[Str] {
    if u.item != v.item || u.body != v.body || u.inner != v.inner || u.params != v.params { return Some("another function") }
    if u.ins.count != v.ins.count || u.blocks.count != v.blocks.count || u.locals.count != v.locals.count || u.places.count != v.places.count || u.paths.count != v.paths.count || u.consts.count != v.consts.count || u.extra.count != v.extra.count || u.preds.count != v.preds.count { return Some("another size") }
    for i in 0..u.locals.count {
        let (a, b) = (l.local(u, i), m.local(v, i))
        if a.flags != b.flags || a.from != b.from || !has_type(l, u, m, v, a.ty, b.ty) { return Some("a local") }
    }
    for i in 0..u.paths.count {
        let (a, b) = (l.path(u, i), m.path(v, i))
        if a.before != b.before || a.step != b.step || a.number != b.number { return Some("a path") }
    }
    for i in 0..u.places.count {
        let (a, b) = (l.place(u, i), m.place(v, i))
        if a.local != b.local || a.path != b.path || !has_type(l, u, m, v, a.ty, b.ty) { return Some("a place") }
    }
    for i in 0..u.consts.count {
        let (a, b) = (l.constant(u, i), m.constant(v, i))
        if a.kind != b.kind || a.high != b.high || !has_type(l, u, m, v, a.ty, b.ty) { return Some("a constant") }
        if a.kind == ConstKind.Function { if !has_function(l, u, m, v, a.low.wrapping_to_u32(), b.low.wrapping_to_u32()) { return Some("a function that is a value") } } else if a.low != b.low { return Some("the value of a constant") }
    }
    for i in 0..u.blocks.count {
        let (a, b) = (l.block(u, i), m.block(v, i))
        if a.first != b.first || a.end != b.end || a.preds != b.preds || a.pred_count != b.pred_count || a.in_loop != b.in_loop || a.around != b.around { return Some("a block") }
    }
    for i in 0..u.preds.count { if l.preds[checked (u.preds.first + i).to_usize()] != m.preds[checked (v.preds.first + i).to_usize()] { return Some("where a block is reached from") } }
    // How many numbers of `extra` stand for types and functions, and are not the same.
    var differ = 0u32
    for i in 0..u.ins.count {
        let (a, b) = (l.instruction(u, i), m.instruction(v, i))
        if a.op != b.op || a.flags != b.flags || a.a != b.a || a.c != b.c || a.node != b.node { return Some("an instruction") }
        if a.op == Op.Call { if !has_function(l, u, m, v, a.b, b.b) { return Some("what is called") } } else if a.b != b.b { return Some("an operand") }
        if a.op == Op.CallBuiltin {
            for at in a.c + 1..a.c + 3 {
                let (x, y) = (l.number(u, at), m.number(v, at))
                if x == 0xFFFF_FFFF || y == 0xFFFF_FFFF { if x != y { return Some("the types of a builtin") } } else if !has_type(l, u, m, v, x, y) { return Some("a type of a builtin") }
                if x != y { differ += 1 }
            }
        }
        if a.op == Op.Check || a.op == Op.Inside || a.op == Op.Spawn {
            let at = if a.op == Op.Check { a.c } else if a.op == Op.Inside { a.c + 3 } else { a.c + 1 }
            let (x, y) = (l.number(u, at), m.number(v, at))
            if !has_function(l, u, m, v, x, y) { return Some("a function beside a call") }
            if x != y { differ += 1 }
        }
    }
    for i in 0..u.extra.count { if l.number(u, i) != m.number(v, i) {
        if differ == 0 { return Some("the lists") }
        differ -= 1
    } }
    if differ == 0 { None } else { Some("the lists") }
}
