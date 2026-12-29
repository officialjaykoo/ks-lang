// The MIR of a program: which functions it has, and what all of them read while they are made.
//
//     let p = Program.of(checked, sources)
//     var made = Made.new()
//     made.lower(p, sources, &lowering)

use check.decls
use check.heads.Heads
use check.heads.Sources
use check.program.Checked
use check.types.Kind
use mir.form.Lists
use mir.form.Unit
use mir.known
use mir.known.Known
use mir.lower.Later
use mir.lower.Lowering
use parse.tree.NodeKind
use parse.tree.NONE

// What the threads only read.
pub type Program {
    pub checked_program: Checked,
    pub known: Known,
    // The `FnItem` and the number of the body of each function that is no form.
    pub functions: List[(u32, u32)],
}

impl Program {
    // The program is right.
    pub fn of(move checked_program: Checked, s: Sources) -> Program {
        var c = checked_program
        let functions = functions_of(&c, s)
        let known = known.answer_all(&c.heads, s)
        Program(checked_program: c, known: known, functions: functions)
    }

    pub fn has(self, ty: u32, mark: u8) -> bool {
        self.known.has(ty, mark)
    }

    pub fn kind(self, ty: u32) -> Kind {
        self.checked_program.heads.pool.item(ty).kind
    }

    // The number of the body of a function, or `NONE`.
    pub fn body_of(self, item: u32) -> u32 {
        match self.checked_program.bodies.instances.places.get(item) {
            Some(at) => return self.checked_program.bodies.instances.list[checked at.to_usize()].number,
            None => {}
        }
        let of = self.checked_program.heads.pool.item(item)
        if self.checked_program.heads.pool.list(of).is_empty() { self.checked_program.bodies.numbers[checked of.a.to_usize()] } else { NONE }
    }
}

fn functions_of(inout c: Checked, s: Sources) -> List[(u32, u32)] {
    var all = List[(u32, u32)].new()
    var is_there = List[bool].filled(c.bodies.bodies.len(), false)
    for it in c.bodies.instances.list {
        if it.number == NONE || c.heads.has_param(it.item) { continue }
        is_there[checked it.number.to_usize()] = true
        all.push((it.item, it.number))
    }
    for row in 0..c.bodies.numbers.len().wrapping_to_u32() {
        let number = c.bodies.numbers[checked row.to_usize()]
        if number == NONE || is_there[checked number.to_usize()] { continue }
        let item = item_of(&c.heads, s, row)
        if item != NONE && !c.heads.has_param(item) { all.push((item, number)) }
    }
    all
}

// The function of a row as others call it: a method of a trait is that of the trait, with the type as the argument.
fn item_of(inout h: Heads, s: Sources, row: u32) -> u32 {
    let of = h.decls.rows[checked row.to_usize()]
    if of.owner == NONE || h.decls.rows[checked of.owner.to_usize()].kind != NodeKind.Impl { return h.own_item(s, row) }
    let of_trait = h.trait_of(s, of.owner)
    if of_trait == NONE { return h.own_item(s, row) }
    let method = h.method_of(of_trait, of.name)
    if method == NONE || h.of(of.owner).is_empty() { return NONE }
    h.pool.start()
    h.pool.push(h.of(of.owner)[checked 0])
    h.pool.end(Kind.FnItem, method)
}

// A function that a later job lowers.
@derive(Copy)
pub type Open {
    pub item: u32,
    pub body: u32,
    pub why: Later,
    pub node: u32,
}

pub type Made {
    pub lists: Lists,
    pub units: List[Unit],
    pub open: List[Open],
}

impl Made {
    pub fn new() -> Made {
        Made(lists: Lists.new(), units: List.new(), open: List.new())
    }

    // Empty again, for another program. The memory stays.
    pub fn clear(inout self) {
        self.lists.clear()
        self.units.clear()
        self.open.clear()
    }

    pub fn lower(inout self, p: Program, s: Sources, inout l: Lowering) {
        for i in 0..p.functions.len() {
            let (item, body) = p.functions[i]
            match l.lower(p, s, item, body, &self.lists) {
                Some(unit) => self.units.push(move unit),
                None => {
                    let (why, node) = l.open.unwrap()
                    self.open.push(Open(item: item, body: body, why: why, node: node))
                }
            }
        }
    }
}
