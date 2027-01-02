// Which locals an index may depend on, and which are alive. Facts about others are not kept.

use base.names
use check.body.check_exprs
use check.ty.check_types
use mir.mir_types
use mir.mir_types.Ins
use mir.mir_types.Lists
use mir.mir_types.Op
use mir.mir_types.Unit
use mir.lower_program.Program
use parse.tree.NONE
use prove.entry.required_body
use prove.locals
use prove.locals.IS_FLAG
use prove.locals.IS_TRACKED
use prove.locals.IS_USED
use prove.locals.Locals
use prove.prove_places
use prove.promises.Effect
use prove.promises.Measure
use prove.prover.Prover
use prove.repeats.is_arithmetic

// The operand that divides, unless it is a number that is not 0, or `NONE`.
pub fn divisor(l: Locals, m: Lists, u: Unit, ins: Ins) -> u32 {
    if (ins.op != Op.Div && ins.op != Op.Rem) || !check_exprs.is_int(m.ty(u, m.place(u, ins.a).ty)) { return NONE }
    if mir_types.kind_of(ins.c) != mir_types.CONST { return ins.c }
    let at = mir_types.number_of(ins.c).to_usize()
    if l.kinds[checked at] == locals.IS_LARGE || (l.kinds[checked at] == locals.IS_NUMBER && l.numbers[checked at] != 0) { NONE } else { ins.c }
}

impl Prover {
    fn mark(inout self, m: Lists, u: Unit, operand: u32, mark: u32) -> bool {
        let local = prove_places.whole(m, u, operand)
        local != NONE && self.l.mark(local, mark)
    }

    // If facts can be about its value.
    fn mark_number(inout self, m: Lists, u: Unit, operand: u32) {
        let local = prove_places.whole(m, u, operand)
        if local != NONE && locals.has_range(self.l.types[checked local.to_usize()]) { let _ = self.l.mark(local, IS_USED) }
    }

    fn mark_lengths(inout self, m: Lists, u: Unit, at: u32) {
        for operand in m.list(u, at) {
            let local = prove_places.whole(m, u, operand)
            if local != NONE && self.l.types[checked local.to_usize()] == check_types.USIZE { let _ = self.l.mark(local, IS_USED) }
        }
    }

    fn is_used(self, m: Lists, u: Unit, operand: u32) -> bool {
        let local = prove_places.whole(m, u, operand)
        local != NONE && self.l.has(local, IS_USED)
    }

    fn mark_all(inout self, m: Lists, u: Unit, at: u32) {
        for operand in m.list(u, at) { let _ = self.mark(m, u, operand, IS_USED) }
    }

    // What accesses need, and what decides a branch. Then what these come from and are compared with.
    pub fn find_used(inout self, p: Program, m: Lists, u: Unit) {
        self.links.clear()
        for i in 0..self.n.largest.len() { let _ = self.l.mark(self.n.largest[i].1, IS_USED) }
        if !self.given.is_empty() || (u.inner == NONE && u.body != NONE && required_body(p, u.item) != NONE) { for i in 1..u.params + 1 { let _ = self.l.mark(i, IS_USED) } }
        // The steps that a place in the function has.
        for i in 0..u.places.count {
            var at = m.place(u, i).path
            while at != 0 {
                let of = m.path(u, at)
                if mir_types.is_index(of.step) { let _ = self.l.mark(of.number, IS_USED) }
                at = of.before
            }
        }
        for i in 0..u.ins.count {
            let ins = m.instruction(u, i)
            match ins.op {
                Op.Slice => {
                    let _ = self.mark(m, u, m.number(u, ins.c), IS_USED)
                    let _ = self.mark(m, u, m.number(u, ins.c + 1), IS_USED)
                }
                Op.Load => { let _ = self.mark(m, u, ins.c, IS_USED) }
                Op.Store => { let _ = self.mark(m, u, ins.c, IS_USED) }
                Op.Make => self.mark_lengths(m, u, ins.b),
                Op.Tuple => self.mark_lengths(m, u, ins.b),
                Op.Switch => { let _ = self.mark(m, u, ins.a, IS_FLAG) }
                Op.Check => { let _ = self.mark(m, u, ins.a, IS_FLAG | locals.IS_CHECK) }
                Op.ParFor => {
                    self.mark_number(m, u, m.number(u, ins.c + 2))
                    self.mark_number(m, u, m.number(u, ins.c + 3))
                    for operand in m.list(u, ins.c + 6) { self.mark_number(m, u, operand) }
                }
                Op.CallBuiltin => {
                    let all = m.list(u, prove_places.arguments(ins))
                    if ins.b == names.ASSERT { let _ = self.mark(m, u, all[checked 0], IS_FLAG) }
                    if ins.b == names.SLICE_FROM_PARTS || ins.b == names.SLICE_MUT_FROM_PARTS { self.mark_number(m, u, all[checked 1]) }
                    if (ins.b == names.SLICE_LEN || ins.b == names.SLICE_MUT_LEN) && ins.a != NONE { let _ = self.mark(m, u, mir_types.COPY | ins.a, IS_USED) }
                }
                Op.Call => {
                    let promise = self.l.promises[checked ins.b.to_usize()]
                    if promise.effect == Effect.Filled || promise.effect == Effect.Truncate || self.l.requires [checked ins.b.to_usize()] != NONE { self.mark_all(m, u, prove_places.arguments(ins)) }
                    // Lengths can be compared with each other, so all of them count.
                    if promise.measure != Measure.No && !promise.is_empty && ins.a != NONE { let _ = self.mark(m, u, mir_types.COPY | ins.a, IS_USED) }
                    if promise.op != Op.Use { self.links.push(i) }
                }
                Op.Div => {
                    self.mark_number(m, u, divisor(self.l, m, u, ins))
                    self.links.push(i)
                }
                Op.Rem => {
                    self.mark_number(m, u, divisor(self.l, m, u, ins))
                    self.links.push(i)
                }
                Op.Select => self.links.push(i),
                Op.Lanes => self.links.push(i),
                Op.AtMost => self.links.push(i),
                _ => { if prove_places.is_unary(ins.op) || prove_places.is_binary(ins.op) { self.links.push(i) } }
            }
        }
        self.find_repeats(m, u)
        var goes_on = true
        while goes_on {
            goes_on = self.use_groups()
            for i in 0..self.links.len() { if self.follow(m, u, m.instruction(u, self.links[checked i])) { goes_on = true } }
        }
        for i in 0..u.locals.count {
            if self.l.has(i, IS_USED | IS_FLAG) || !self.l.has(i, locals.IS_PLAIN) { let _ = self.l.mark(i, IS_TRACKED) }
        }
    }

    // Marks what an instruction leads to. True if any of it is new.
    fn follow(inout self, m: Lists, u: Unit, ins: Ins) -> bool {
        let to = m.place(u, ins.a)
        var is_new = false
        if to.path != 0 {
            let is_field = m.ty(u, to.ty) == check_types.USIZE && self.l.ways[checked to.path.to_usize()].whole != NONE && !self.l.has(to.local, locals.IS_SHARED | locals.IS_FAR)
            return ins.op == Op.Use && is_field && self.mark(m, u, ins.b, IS_USED)
        }
        let (is_used, is_flag) = (self.l.has(to.local, IS_USED), self.l.has(to.local, IS_FLAG))
        let ty = self.l.types[checked to.local.to_usize()]
        if ins.op == Op.Call {
            let all = m.list(u, prove_places.arguments(ins))
            if !is_used || all.len() != 2 { return false }
            for operand in all { if self.mark(m, u, operand, IS_USED) { is_new = true } }
            return is_new
        }
        if ins.op == Op.AtMost {
            if self.l.has(to.local, locals.IS_CHECK) { for operand in m.list(u, ins.b) { if self.mark(m, u, operand, IS_USED) { is_new = true } } }
            return is_new
        }
        if self.l.has(to.local, locals.IS_CHECK) {
            if self.mark(m, u, ins.b, IS_USED) { is_new = true }
            if prove_places.is_binary(ins.op) && self.mark(m, u, ins.c, IS_USED) { is_new = true }
        }
        if ins.op == Op.Lanes {
            let end = m.number(u, ins.c)
            if is_used {
                if self.mark(m, u, ins.b, IS_USED) { is_new = true }
                if self.mark(m, u, end, IS_USED) { is_new = true }
            } else if (ty == check_types.USIZE || ty == check_types.U64) && self.is_used(m, u, ins.b) { is_new = self.l.mark(to.local, IS_USED) }
            return is_new
        }
        if ins.op == Op.Select {
            if !is_used { return is_new }
            if self.mark(m, u, ins.b, IS_FLAG) { is_new = true }
            for i in 0..2u32 { if self.mark(m, u, m.number(u, ins.c + i), IS_USED) { is_new = true } }
            return is_new
        }
        if prove_places.is_binary(ins.op) {
            let mark = if is_arithmetic(ins.op) && is_used { IS_USED } else if (ins.op == Op.BitAnd || ins.op == Op.BitOr) && is_flag { IS_FLAG } else if prove_places.is_comparison(ins.op) && is_flag && (self.is_used(m, u, ins.b) || self.is_used(m, u, ins.c)) { IS_USED } else { 0 }
            // `i + 1` may be what a condition is about.
            if mark == 0 {
                let is_step = (ins.op == Op.Add || ins.op == Op.Sub) && (ty == check_types.USIZE || ty == check_types.U64) && (self.is_used(m, u, ins.b) || self.is_used(m, u, ins.c))
                return (is_step && self.l.mark(to.local, IS_USED)) || is_new
            }
            if self.mark(m, u, ins.b, mark) { is_new = true }
            if self.mark(m, u, ins.c, mark) { is_new = true }
            return is_new
        }
        if ins.op == Op.Use {
            // A condition may be about either one.
            if self.is_used(m, u, ins.b) && self.l.mark(to.local, IS_USED) { is_new = true }
            if (is_used && self.mark(m, u, ins.b, IS_USED)) || (is_flag && self.mark(m, u, ins.b, IS_FLAG)) { is_new = true }
            return is_new
        }
        if ins.op == Op.Neg { return (is_used && check_types.is_signed(ty) && self.mark(m, u, ins.b, IS_USED)) || is_new }
        if ins.op == Op.Not { return (is_flag && self.mark(m, u, ins.b, IS_FLAG)) || is_new }
        // Other numbers count for an index through a cast.
        let from = prove_places.whole(m, u, ins.b)
        let is_number = from != NONE && locals.has_range(ty) && locals.has_range(self.l.types[checked from.to_usize()])
        (is_used && is_number && self.l.mark(from, IS_USED)) || is_new
    }

    // For each block, the locals that may be read before they get a new value.
    pub fn find_live(inout self, m: Lists, u: Unit) {
        self.live.slots.clear()
        self.live.bits.clear()
        self.sets.clear()
        var count = 0u32
        for i in 0..u.locals.count {
            let is_tracked = self.l.has(i, IS_TRACKED)
            self.live.slots.push(if is_tracked { count } else { NONE })
            if is_tracked { count += 1 }
        }
        let width = count.to_usize() / 64 + 1
        self.live.at = width
        for _ in 0..width * u.blocks.count.to_usize() {
            self.live.bits.push(0)
            self.sets.push(0)
        }
        for b in 0..u.blocks.count {
            let block = m.block(u, b)
            let base = b.to_usize() * width
            for i in block.first..block.end {
                let ins = m.instruction(u, i)
                let to = prove_places.result(ins)
                let whole = if to != NONE && m.place(u, to).path == 0 { m.place(u, to).local } else { NONE }
                prove_places.of(m, u, ins, &self.l.places)
                // The result is not read, unless the value reads it too.
                var own = 0u32
                for k in 0..self.l.places.len() {
                    let place = m.place(u, self.l.places[checked k])
                    if place.local == whole { own += 1 }
                    if place.local != whole || own > 1 { self.read(base, place.local) }
                    var at = place.path
                    while at != 0 {
                        let of = m.path(u, at)
                        if mir_types.is_index(of.step) {
                            if of.number == whole { own += 1 }
                            if of.number != whole || own > 1 { self.read(base, of.number) }
                        }
                        at = of.before
                    }
                }
                if whole == NONE { continue }
                // It is compared with what the same expression was before.
                if self.l.has(whole, locals.IS_REPEATED) {
                    for k in 0..self.r.members.len() {
                        let other = self.r.members[checked k]
                        if other != whole && self.r.group[checked other.to_usize()] == self.r.group[checked whole.to_usize()] { self.read(base, other) }
                    }
                }
                self.set(base, whole)
            }
            // Names read what they name.
            for k in 0..self.l.lent.len() {
                let (name, place) = self.l.lent[checked k]
                self.keep(base, name)
                self.keep(base, m.place(u, place).local)
            }
            // Proofs in a nest need these anywhere in it.
            for k in 0..self.n.largest.len() { self.keep(base, self.n.largest[k].1) }
            // Nothing reads what a copy in a product stands for.
            if self.t.has_products() { for i in 0..u.locals.count { if self.t.root(i) != i { self.keep(base, self.t.root(i)) } } }
        }
        var goes_on = true
        while goes_on {
            goes_on = false
            for i in 0..u.blocks.count {
                let b = u.blocks.count - 1 - i
                let base = b.to_usize() * width
                let last = m.instruction(u, m.block(u, b).end - 1)
                let extra = m.extra_of(u)
                for k in 0..mir_types.target_count(extra, last) {
                    let next = mir_types.target(extra, last, k).to_usize() * width
                    for word in 0..width {
                        let before = self.live.bits[checked base + word]
                        let new = before | (self.live.bits[checked next + word] & !self.sets[checked base + word])
                        if new == before { continue }
                        self.live.bits[checked base + word] = new
                        goes_on = true
                    }
                }
            }
        }
    }

    fn read(inout self, base: usize, local: u32) {
        let slot = self.live.slots[checked local.to_usize()]
        if slot == NONE { return }
        let (word, bit) = (base + slot.to_usize() / 64, 1u64 << (slot & 63).to_u64())
        if self.sets[checked word] & bit == 0 { self.live.bits[checked word] |= bit }
    }

    fn set(inout self, base: usize, local: u32) {
        let slot = self.live.slots[checked local.to_usize()]
        if slot != NONE { self.sets[checked base + slot.to_usize() / 64] |= 1u64 << (slot & 63).to_u64() }
    }

    fn keep(inout self, base: usize, local: u32) {
        let slot = self.live.slots[checked local.to_usize()]
        if slot != NONE { self.live.bits[checked base + slot.to_usize() / 64] |= 1u64 << (slot & 63).to_u64() }
    }

    // `live` is about the start of this block now.
    pub fn look_at(inout self, u: Unit, block: u32) {
        self.live.at = block.to_usize() * (self.live.bits.len() / checked u.blocks.count.to_usize())
    }
}
