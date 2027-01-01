// Constants in the kernels of `par for`.
//
// The scheduler calls a kernel, so LLVM cannot follow a captured value into it. A capture that is the same constant at every start of the loop is
// passed as one, which gives inner loops a known number of steps.
//
//     let known = constants.find(whole)           // by kernel << 32 | capture: the unit that has the constant, and its number there

use code.whole.Whole
use mir.mir_types
use mir.mir_types.Const
use mir.mir_types.ConstKind
use mir.mir_types.Op
use parse.tree.NONE
use prove.locals.Locals
use prove.prove_places

pub fn find(w: Whole) -> Map[u64, (u32, u32)] {
    var known: Map[u64, (u32, u32)] = Map.new()
    var is_kernel = List[bool].filled(w.unit_count(), false)
    var starts = List[u32].new()
    for unit in 0..w.unit_count().wrapping_to_u32() {
        var has_loop = false
        for (kernel, _) in loops(w, unit).into_iter() {
            is_kernel[checked kernel.to_usize()] = true
            has_loop = true
        }
        if has_loop { starts.push(unit) }
    }
    // One inside of a kernel comes after what is known of that.
    var locals = Locals.new()
    var next = List[u32].new()
    for unit in starts { if !is_kernel[checked unit.to_usize()] { next.push(unit) } }
    while true {
        match next.pop() {
            Some(unit) => spread(w, unit, &locals, &known, &next),
            None => break,
        }
    }
    known
}

// The kernels that a unit starts, and where.
fn loops(w: Whole, unit: u32) -> List[(u32, u32)] {
    var found = List[(u32, u32)].new()
    let u = w.unit(unit)
    for i in 0..u.blocks.count {
        let at = w.lists(unit).block(u, i).end - 1
        let ins = w.lists(unit).instruction(u, at)
        if ins.op == Op.ParFor { found.push((w.middle.summaries.unit_of(w.lists(unit).function(u, ins.b)), at)) }
    }
    found
}

fn spread(w: Whole, unit: u32, inout locals: Locals, inout known: Map[u64, (u32, u32)], inout next: List[u32]) {
    let starts = loops(w, unit)
    if starts.is_empty() { return }
    let u = w.unit(unit)
    locals.find_values(w.p, w.lists(unit), u)
    for (i, start) in starts.iter().enumerate() {
        // The block of a `defer` is there once for each exit, with one kernel for all of them.
        if starts[checked ..i].iter().any(fn(other) => other.0 == start.0) { continue }
        let count = w.lists(unit).list(u, w.lists(unit).instruction(u, start.1).c + 6).len()
        for k in 0..count {
            var same: Option[(u32, u32)] = None
            var is_one = true
            for other in starts[checked i..] {
                if other.0 != start.0 { continue }
                let operand = w.lists(unit).list(u, w.lists(unit).instruction(u, other.1).c + 6)[checked k]
                let found = constant_of(w, unit, operand, locals, known)
                match found {
                    Some(it) => {
                        match same {
                            Some(first) => { if !is_same(of(w, first), of(w, it)) { is_one = false } }
                            None => {}
                        }
                    }
                    None => { is_one = false }
                }
                same = found
            }
            if !is_one { continue }
            match same {
                Some(it) => { let _ = known.insert(start.0.to_u64() << 32 | k.to_u64(), move it) }
                None => {}
            }
        }
        next.push(start.0)
    }
}

pub fn of(w: Whole, at: (u32, u32)) -> Const {
    w.lists(at.0).constant(w.unit(at.0), at.1)
}

fn is_same(a: Const, b: Const) -> bool {
    a.kind == b.kind && a.low == b.low && a.high == b.high
}

fn constant_of(w: Whole, unit: u32, operand: u32, locals: Locals, known: Map[u64, (u32, u32)]) -> Option[(u32, u32)] {
    let u = w.unit(unit)
    var value = operand
    // No chain of copies is longer than this.
    for _ in 0..u.locals.count + 1 {
        if mir_types.kind_of(value) == mir_types.CONST {
            let it = (unit, mir_types.number_of(value))
            return match of(w, it).kind {
                ConstKind.Int => Some(it),
                ConstKind.Float => Some(it),
                ConstKind.Bool => Some(it),
                ConstKind.Char => Some(it),
                ConstKind.Value => Some(it),
                _ => None,
            }
        }
        let local = prove_places.whole(w.lists(unit), u, value)
        if local == NONE || locals.writes[checked local.to_usize()] != 1 { return None }
        // The first two parameters of a kernel are its part of the loop.
        if local > 2 && local <= u.params {
            return match known.get(unit.to_u64() << 32 | (local - 3).to_u64()) {
                Some(it) => Some(it),
                None => None,
            }
        }
        value = locals.values[checked local.to_usize()]
        if value == NONE { return None }
    }
    None
}
