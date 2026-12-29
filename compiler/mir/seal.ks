// The last step of lowering: puts the blocks of a function in reverse postorder and copies it to where it stays. Blocks that nothing
// reaches and jumps to jumps are left out, and what comes before each block and which loops there are is written down.

use mir.form
use mir.form.Block
use mir.form.Lists
use mir.form.Op
use mir.form.Unit
use mir.form.range_of
use parse.tree.NONE

// What it needs for a moment.
pub type Sealer {
    // By old number: where a jump there ends up.
    ends: List[u32],
    // The new number, or `NONE`.
    numbers: List[u32],
    // The old numbers in postorder.
    order: List[u32],
    // Old number, and which way out comes next.
    open: List[(u32, u32)],
    // New numbers of the blocks of a loop that are not looked at yet.
    waiting: List[u32],
}

impl Sealer {
    pub fn new() -> Sealer {
        Sealer(ends: List.new(), numbers: List.new(), order: List.new(), open: List.new(), waiting: List.new())
    }

    // Comes before `seal`: which blocks there are, and in which order.
    pub fn order_blocks(inout self, from: Lists) {
        self.find_ends(from)
        self.find_order(from)
    }

    pub fn count(self) -> usize {
        self.order.len()
    }

    // The block that will have this number.
    pub fn at(self, number: usize) -> u32 {
        self.order[checked self.order.len() - 1 - number]
    }

    // `from` has one function, whose blocks have no `preds` yet. Its other lists are copied as they are.
    pub fn seal(inout self, from: Lists, item: u32, body: u32, inner: u32, params: u32, inout to: Lists) -> Unit {
        let blocks = to.blocks.len()
        let preds = to.preds.len()
        let ins = to.ins.len()
        self.write_blocks(from, ins, &to)
        let extra = self.write_extra(from, ins, &to)
        write_preds(blocks, ins, extra.first.to_usize(), &to)
        self.write_loops(blocks, preds, &to)
        Unit(
            item: item, body: body, inner: inner, params: params, ins: range_of(ins, to.ins.len()), blocks: range_of(blocks, to.blocks.len()), preds: range_of(preds, to.preds.len()),
            locals: move_all(from.locals, &to.locals), places: move_all(from.places, &to.places), paths: move_all(from.paths, &to.paths), consts: move_all(from.consts, &to.consts),
            extra: extra, types: move_all(from.types, &to.types), functions: move_all(from.functions, &to.functions),
        )
    }

    fn find_ends(inout self, from: Lists) {
        self.ends.clear()
        for number in 0..from.blocks.len() {
            var at = number.wrapping_to_u32()
            // An empty loop goes around for ever.
            var steps = 0usize
            while steps < from.blocks.len() && only_jumps(from, at) {
                at = from.ins[checked from.blocks[checked at.to_usize()].first.to_usize()].a
                steps += 1
            }
            self.ends.push(if steps < from.blocks.len() { at } else { number.wrapping_to_u32() })
        }
    }

    pub fn end_of(self, block: u32) -> u32 {
        self.ends[checked block.to_usize()]
    }

    fn find_order(inout self, from: Lists) {
        self.numbers.clear()
        for _ in 0..from.blocks.len() { self.numbers.push(NONE) }
        self.order.clear()
        self.open.clear()
        let start = self.end_of(0)
        self.numbers[checked start.to_usize()] = 0
        self.open.push((start, 0))
        while !self.open.is_empty() {
            let last = self.open.len() - 1
            let (block, next) = self.open[checked last]
            let end = from.ins[checked from.blocks[checked block.to_usize()].end.to_usize() - 1]
            // The last way first: so the one for `true` comes right behind the switch.
            let count = form.target_count(from.extra[..], end)
            if next == count {
                self.order.push(block)
                self.open.truncate(last)
                continue
            }
            self.open[checked last].1 = next + 1
            let to = self.end_of(form.target(from.extra[..], end, count - 1 - next))
            if self.numbers[checked to.to_usize()] == NONE {
                self.numbers[checked to.to_usize()] = 0
                self.open.push((to, 0))
            }
        }
        let count = self.order.len()
        for i in 0..count { self.numbers[checked self.order[i].to_usize()] = (count - 1 - i).wrapping_to_u32() }
    }

    pub fn has(self, block: usize) -> bool {
        self.ends[checked block].to_usize() == block && self.numbers[checked block] != NONE
    }

    pub fn new_number(self, block: u32) -> u32 {
        self.numbers[checked self.end_of(block).to_usize()]
    }

    fn write_blocks(self, from: Lists, start: usize, inout to: Lists) {
        for i in 0..self.order.len() {
            let old = from.blocks[checked self.order[self.order.len() - 1 - i].to_usize()]
            let first = to.ins.len()
            for k in old.first.to_usize()..old.end.to_usize() { to.ins.push(move from.ins[checked k]) }
            let last = to.ins.len() - 1
            var end = to.ins[checked last]
            match end.op {
                Op.Goto => { end.a = self.new_number(end.a) }
                Op.Check => { end.b = self.new_number(end.b) }
                Op.Switch => {
                    end.b = self.new_number(end.b)
                    end.c = self.new_number(end.c)
                }
                _ => {}
            }
            to.ins[checked last] = end
            to.blocks.push(Block(first: (first - start).wrapping_to_u32(), end: (last + 1 - start).wrapping_to_u32(), preds: 0, pred_count: 0, in_loop: NONE, around: NONE))
        }
    }

    // The blocks behind calls are in `extra`.
    fn write_extra(self, from: Lists, ins: usize, inout to: Lists) -> form.Range {
        let made = move_all(from.extra, &to.extra)
        for i in ins..to.ins.len() {
            let at = to.ins[i]
            let place = (made.first + at.c).to_usize()
            if at.op == Op.Choose { for k in 0..to.extra[checked place].to_usize() { to.extra[checked place + 1 + k] = self.new_number(to.extra[checked place + 1 + k]) } }
            if form.is_call(at.op) { to.extra[checked place] = self.new_number(to.extra[checked place]) }
        }
        made
    }

    // From the last start of a loop to the first, so inner ones are known before those around them.
    fn write_loops(inout self, first: usize, preds: usize, inout to: Lists) {
        let count = to.blocks.len() - first
        for i in 0..count {
            let start = (count - 1 - i).wrapping_to_u32()
            self.waiting.clear()
            let block = to.blocks[checked first + start.to_usize()]
            for k in block.preds.to_usize()..(block.preds + block.pred_count).to_usize() {
                let from = to.preds[checked preds + k]
                if from >= start { self.waiting.push(from) }
            }
            if self.waiting.is_empty() { continue }
            while !self.waiting.is_empty() {
                var at = self.waiting.pop().unwrap()
                var of = to.blocks[checked first + at.to_usize()].in_loop
                // The start of the outermost loop around it that is known.
                while of != NONE && of != start {
                    at = of
                    of = to.blocks[checked first + at.to_usize()].around
                }
                if of == start || at == start { continue }
                let inner = to.blocks[checked first + at.to_usize()]
                if inner.in_loop == NONE { to.blocks[checked first + at.to_usize()].in_loop = start } else { to.blocks[checked first + at.to_usize()].around = start }
                for k in inner.preds.to_usize()..(inner.preds + inner.pred_count).to_usize() { self.waiting.push(to.preds[checked preds + k]) }
            }
            to.blocks[checked first + start.to_usize()].in_loop = start
        }
    }
}

fn only_jumps(from: Lists, block: u32) -> bool {
    let of = from.blocks[checked block.to_usize()]
    of.end == of.first + 1 && from.ins[checked of.first.to_usize()].op == Op.Goto
}

fn write_preds(first: usize, ins: usize, extra: usize, inout to: Lists) {
    // First how many, then where they end, and going back over them where they start.
    let count = to.blocks.len() - first
    let start = to.preds.len()
    for block in 0..count {
        let end = to.ins[checked ins + to.blocks[checked first + block].end.to_usize() - 1]
        for i in 0..form.target_count(to.extra[checked extra..], end) { to.blocks[checked first + form.target(to.extra[checked extra..], end, i).to_usize()].pred_count += 1 }
    }
    var sum = 0u32
    for block in 0..count {
        sum += to.blocks[checked first + block].pred_count
        to.blocks[checked first + block].preds = sum
    }
    for _ in 0..sum { to.preds.push(NONE) }
    for i in 0..count {
        let block = count - 1 - i
        let end = to.ins[checked ins + to.blocks[checked first + block].end.to_usize() - 1]
        for k in 0..form.target_count(to.extra[checked extra..], end) {
            let at = first + form.target(to.extra[checked extra..], end, k).to_usize()
            let place = to.blocks[checked at].preds - 1
            to.blocks[checked at].preds = place
            to.preds[checked start + place.to_usize()] = block.wrapping_to_u32()
        }
    }
}

fn move_all[T: Copy](from: List[T], inout to: List[T]) -> form.Range {
    let first = to.len()
    for i in 0..from.len() { to.push(move from[i]) }
    range_of(first, to.len())
}
