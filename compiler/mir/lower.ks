// Makes the MIR of a function out of its typed code, in one walk, in the order in which the program runs.
//
//     var made = Lists.new()
//     var l = Lowering.new()                       // one for each thread
//     let unit = l.lower(program, sources, item, number, &made)?
//
// The locals are made in the order in which Rust makes them, also those that only hold a value for a moment: see `form.Local`.

use base.names
use check.hir
use check.hir.Body
use check.heads.Sources
use check.types
use mir.effects
use mir.effects.WRITES
use mir.form
use mir.form.Block
use mir.form.Const
use mir.form.ConstKind
use mir.form.Ins
use mir.form.Lists
use mir.form.Local
use mir.form.Numbers
use mir.form.Op
use mir.form.Path
use mir.form.Place
use mir.form.Step
use mir.form.Unit
use mir.calls
use mir.exprs
use mir.matches
use mir.matches.Group
use mir.matches.Row
use mir.matches.Test
use mir.stmts
use mir.known
use mir.program.Program
use mir.seal.Sealer
use parse.tree
use parse.tree.NONE

// What a function needs that is not built yet.
@derive(Copy, Eq, Show)
pub enum Later {
    // A value or variable that has to be dropped.
    Drops,
    // `defer` and `errdefer`.
    Defers,
    Closures,
    Threads,
    // A function that only the compiler knows, or one whose body it makes.
    Builtins, Made,
    // An `@soa` list.
    Columns,
    // `Simd` and `vector for`.
    Lanes,
    // A mistake of the compiler.
    Unknown,
}

// Where `break` and `continue` go.
@derive(Copy)
pub type Around {
    pub behind: u32,
    pub next: u32,
}

pub type Lowering {
    // The function that is made. The blocks lie in the order in which they were started.
    pub made: Lists,
    pub part: tree.Part,
    // The number of the block whose instructions are written now. Nothing is, if it `has_ended`.
    pub block: u32,
    pub has_ended: bool,
    // The next call or literal writes its value to the result: see `to_result`.
    pub is_result: bool,
    pub is_relaxed: bool,
    pub around: List[Around],
    // What evaluating a node can do: see `effects`.
    pub effects: List[u8],
    // The operands of calls and literals that are not written yet.
    pub waiting: List[u32],
    // The operands of literals that are written in another order: node, and its place in the list.
    pub order: List[(u32, u32)],
    // What a `match` has to find out: see `matches`.
    pub tests: List[Test],
    pub rows: List[Row],
    pub groups: List[Group],
    pub values: Numbers,
    // The local of each one of the typed code, and that of each `CallPlace`, in the order of the nodes. The locals from `first_temp` on
    // hold a value for a moment.
    numbers: List[u32],
    held: List[(u32, u32)],
    pub first_temp: u32,
    // The first node that a local is in.
    births: List[u32],
    // Why there is no MIR yet, and at which node.
    pub open: Option[(Later, u32)],
    paths: Numbers,
    places: Numbers,
    types: Numbers,
    functions: Numbers,
    sealer: Sealer,
}

impl Lowering {
    pub fn new() -> Lowering {
        Lowering(
            made: Lists.new(), part: tree.Part(token: 0, nodes: 0, node_count: 0, extra: 0, extra_count: 0, inner: 0, members: 0, close: 0), block: 0, has_ended: false, is_result: false, is_relaxed: false, around: List.new(), effects: List.new(),
            waiting: List.new(), order: List.new(), tests: List.new(), rows: List.new(), groups: List.new(), values: Numbers.new(), numbers: List.new(), held: List.new(), first_temp: 0, births: List.new(), open: None, paths: Numbers.new(), places: Numbers.new(), types: Numbers.new(), functions: Numbers.new(), sealer: Sealer.new(),
        )
    }

    // The function `item`, whose body has the number `body`. Without the unit it is open: a later job does what `open` says.
    pub fn lower(inout self, p: Program, s: Sources, item: u32, body: u32, inout to: Lists) -> Option[Unit] {
        self.start(p, s, p.checked_program.bodies.bodies[checked body.to_usize()])
        let at = p.checked_program.heads.spot(s, p.checked_program.bodies.bodies[checked body.to_usize()].row)
        self.part = at.part
        if self.open.is_none() { self.function(p, s.file(at.which), p.checked_program.bodies.bodies[checked body.to_usize()]) }
        if self.open.is_some() { return None }
        Some(self.sealer.seal(self.made, item, body, p.checked_program.bodies.bodies[checked body.to_usize()].params, &to))
    }

    fn start(inout self, p: Program, s: Sources, b: Body) {
        self.made.clear()
        self.paths.clear()
        self.places.clear()
        self.types.clear()
        self.functions.clear()
        self.around.clear()
        self.waiting.clear()
        self.order.clear()
        self.tests.clear()
        self.rows.clear()
        self.groups.clear()
        self.values.clear()
        self.has_ended = false
        self.is_result = false
        self.is_relaxed = p.checked_program.heads.has_attribute(s, b.row, names.FAST_MATH)
        self.open = None
        effects.find(b, &self.effects)
        let _ = self.paths.number(0)
        self.made.paths.push(Path(before: 0, step: Step.Start, number: 0))
        // Rust has `()` for the result `Never`.
        let result = if b.result == types.NEVER { types.UNIT } else { b.result }
        let _ = self.local(p, result, form.IS_VAR, NONE)
        self.find_births(b)
        self.numbers.clear()
        self.held.clear()
        // Of the next `CallPlace`.
        var next = 0u32
        for (i, of) in b.locals.iter().enumerate() {
            next = self.hold_calls(p, b, next, self.births[checked i])
            let is_param = i.wrapping_to_u32() < b.params
            var flags = 0u32
            if of.flags & hir.IS_VAR != 0 { flags |= form.IS_VAR }
            if of.flags & hir.IS_LENT != 0 { flags |= form.IS_LENT }
            if is_param { flags |= form.IS_PARAM }
            if is_param && of.flags & hir.IS_INOUT != 0 { flags |= form.IS_INOUT }
            if is_param && of.flags & hir.IS_MOVE != 0 { flags |= form.IS_MOVE }
            if p.has(of.ty, known.DROPS) && (flags & form.IS_MOVE != 0 || (!is_param && flags & form.IS_LENT == 0)) { self.fail(Later.Drops, b.root()) }
            let number = self.local(p, of.ty, flags, i.wrapping_to_u32())
            self.numbers.push(number)
        }
        let _ = self.hold_calls(p, b, next, b.nodes.len().wrapping_to_u32())
        self.first_temp = self.made.locals.len().wrapping_to_u32()
        self.block = self.new_block()
        self.begin(self.block)
    }

    fn find_births(inout self, b: Body) {
        self.births.clear()
        for i in 0..b.locals.len() { self.births.push(if i < b.params.to_usize() { 0 } else { NONE }) }
        for id in 0..b.nodes.len().wrapping_to_u32() {
            let node = b.node(id)
            var local = NONE
            if node.op == hir.Op.Local || node.op == hir.Op.Let || node.op == hir.Op.Lend || node.op == hir.Op.Bind { local = node.a }
            // It is there from the end of the range on.
            if node.op == hir.Op.For || node.op == hir.Op.VectorFor { self.births[checked b.number(node.b).to_usize()] = b.number(node.b + 2) + 1 }
            if local != NONE && self.births[checked local.to_usize()] == NONE { self.births[checked local.to_usize()] = id }
        }
        // They have numbers in the order in which they are made.
        for i in 1..self.births.len() {
            let at = self.births.len() - 1 - i
            if self.births[checked at] > self.births[at + 1] { self.births[checked at] = self.births[at + 1] }
        }
    }

    // Makes the locals for the values of calls that are places, from node `first` to before `end`. Gives the node behind.
    fn hold_calls(inout self, p: Program, b: Body, first: u32, end: u32) -> u32 {
        if end == NONE || end < first { return first }
        for id in first..end {
            if b.node(id).op != hir.Op.CallPlace { continue }
            if p.has(b.node(id).ty, known.DROPS) { self.fail(Later.Drops, id) }
            let local = self.local(p, b.node(id).ty, form.IS_VAR, NONE)
            self.held.push((id, local))
        }
        end
    }

    pub fn held_place(inout self, node: u32) -> u32 {
        // By halves.
        var (low, high) = (0usize, self.held.len())
        while low + 1 < high {
            let middle = low + (high - low) / 2
            if self.held[checked middle].0 <= node { low = middle } else { high = middle }
        }
        assert(self.held[checked low].0 == node)
        self.whole(self.held[checked low].1)
    }

    // The program is right, but this is not built yet.
    pub fn fail(inout self, why: Later, node: u32) {
        if self.open.is_none() { self.open = Some((why, node)) }
        self.has_ended = true
    }

    pub fn may_write(self, node: u32) -> bool {
        self.effects[checked node.to_usize()] & WRITES != 0
    }

    // Blocks and instructions.

    pub fn new_block(inout self) -> u32 {
        self.made.blocks.push(Block(first: NONE, end: NONE, preds: 0, pred_count: 0, in_loop: NONE, around: NONE))
        self.made.blocks.len().wrapping_to_u32() - 1
    }

    // Goes on with this block.
    pub fn begin(inout self, block: u32) {
        assert(self.made.blocks[checked block.to_usize()].first == NONE)
        self.made.blocks[checked block.to_usize()].first = self.made.ins.len().wrapping_to_u32()
        self.block = block
        self.has_ended = self.open.is_some()
    }

    pub fn push(inout self, op: Op, flags: u8, a: u32, b: u32, c: u32, node: u32) {
        if self.has_ended { return }
        self.made.ins.push(Ins(op: op, flags: if self.is_relaxed { flags | form.RELAXED } else { flags }, a: a, b: b, c: c, node: node))
    }

    // The end of the block. Nothing runs until the next `begin`.
    pub fn end(inout self, op: Op, flags: u8, a: u32, b: u32, c: u32, node: u32) {
        if self.has_ended { return }
        self.push(op, flags, a, b, c, node)
        self.made.blocks[checked self.block.to_usize()].end = self.made.ins.len().wrapping_to_u32()
        self.has_ended = true
    }

    pub fn jump(inout self, block: u32, node: u32) {
        self.end(Op.Goto, 0, block, NONE, NONE, node)
    }

    // The number in `extra` of what waits from `base` on, as `[n, operands]`.
    pub fn take_waiting(inout self, base: usize) -> u32 {
        let at = self.made.extra.len().wrapping_to_u32()
        self.made.extra.push((self.waiting.len() - base).wrapping_to_u32())
        for i in base..self.waiting.len() { self.made.extra.push(self.waiting[i]) }
        self.waiting.truncate(base)
        at
    }

    // Types, locals and places.

    pub fn type_number(inout self, p: Program, ty: u32) -> u32 {
        let (number, is_new) = self.types.number(ty.to_u64())
        if is_new { self.made.types.push(ty) }
        // Sema leaves none of them.
        if p.has(ty, known.HAS_PARAM | known.IS_UNKNOWN) { self.fail(Later.Unknown, 0) }
        number
    }

    pub fn function_number(inout self, item: u32) -> u32 {
        let (number, is_new) = self.functions.number(item.to_u64())
        if is_new { self.made.functions.push(item) }
        number
    }

    fn local(inout self, p: Program, ty: u32, flags: u32, from: u32) -> u32 {
        let number = self.made.locals.len().wrapping_to_u32()
        let of = self.type_number(p, ty)
        self.made.locals.push(Local(ty: of, flags: flags, from: from))
        number
    }

    // The place of a new local that holds a value for a moment.
    pub fn temp(inout self, p: Program, ty: u32, node: u32) -> u32 {
        if p.has(ty, known.DROPS) { self.fail(Later.Drops, node) }
        self.whole(self.local(p, ty, form.IS_VAR, NONE))
    }

    // The same for one that is another name of a place.
    fn lent(inout self, p: Program, place: u32, node: u32) -> u32 {
        let local = self.local(p, self.type_of(place), form.IS_LENT, NONE)
        self.push(Op.Lend, 0, local, place, NONE, node)
        self.whole(local)
    }

    pub fn whole(inout self, local: u32) -> u32 {
        self.place_at(local, 0, self.made.locals[checked local.to_usize()].ty)
    }

    // The place of a local of the typed code.
    pub fn number_of(self, local: u32) -> u32 {
        self.numbers[checked local.to_usize()]
    }

    pub fn local_place(inout self, local: u32) -> u32 {
        self.whole(self.numbers[checked local.to_usize()])
    }

    fn place_at(inout self, local: u32, path: u32, ty: u32) -> u32 {
        let (number, is_new) = self.places.number(local.to_u64() << 32u64 | path.to_u64())
        if is_new { self.made.places.push(Place(local: local, path: path, ty: ty)) }
        number
    }

    fn path(inout self, before: u32, step: Step, number: u32) -> u32 {
        let kind = match step { Step.Start => 0u64, Step.Field => 1u64, Step.Index => 2u64, Step.CheckedIndex => 3u64, Step.Deref => 4u64, Step.Variant => 5u64 }
        assert(before < 0x1000_0000)
        let (path, is_new) = self.paths.number(before.to_u64() << 35u64 | kind << 32u64 | number.to_u64())
        if is_new { self.made.paths.push(Path(before: before, step: step, number: number)) }
        path
    }

    // A part of a place. `ty` is an id of the pool.
    pub fn part_of(inout self, p: Program, place: u32, step: Step, number: u32, ty: u32) -> u32 {
        let of = self.place(place)
        let path = self.path(of.path, step, number)
        let part = self.type_number(p, ty)
        self.place_at(of.local, path, part)
    }

    pub fn place(self, number: u32) -> Place {
        self.made.places[checked number.to_usize()]
    }

    // The id of the pool.
    pub fn type_of(self, place: u32) -> u32 {
        self.made.types[checked self.place(place).ty.to_usize()]
    }

    pub fn constant(inout self, p: Program, kind: ConstKind, ty: u32, low: u64, high: u64) -> u32 {
        let of = self.type_number(p, ty)
        self.made.consts.push(Const(kind: kind, ty: of, low: low, high: high))
        form.CONST | (self.made.consts.len().wrapping_to_u32() - 1)
    }

    pub fn unit(inout self, p: Program) -> u32 {
        self.constant(p, ConstKind.Unit, types.UNIT, 0, 0)
    }

    pub fn number(inout self, p: Program, value: u64, ty: u32) -> u32 {
        self.constant(p, ConstKind.Int, ty, value, 0)
    }

    // The order of evaluation. An operand can name a variable, which is only read by the instruction that uses it. If an operand behind
    // it can write something, that is too late: it is read, or its address is taken, where it is evaluated.

    // Makes sure that `value`, that of `node`, does not change while those behind it are evaluated, if one `later` can write. If it
    // is passed `by_pointer`, the check of loans says that nobody writes to it, so only its address is computed now.
    pub fn hold(inout self, p: Program, b: Body, value: u32, node: u32, later: bool, by_pointer: bool) -> u32 {
        if !later || self.has_ended || form.kind_of(value) == form.CONST { return value }
        let place = form.number_of(value)
        if self.is_settled(place) { return value }
        if !by_pointer { return self.read_now(p, value, node) }
        if form.kind_of(value) == form.MOVE || !effects.is_place(b.node(node).op) { return value }
        form.COPY | self.hold_place(p, place, node, true)
    }

    // The same for something that is used as a place: the addresses of elements are computed, and their indices checked, now.
    pub fn hold_place(inout self, p: Program, place: u32, node: u32, later: bool) -> u32 {
        if !later || self.has_ended || !self.has_index(self.place(place).path) { return place }
        self.lent(p, place, node)
    }

    fn has_index(self, path: u32) -> bool {
        var at = self.made.paths[checked path.to_usize()]
        while at.step != Step.Start {
            if at.step == Step.Index || at.step == Step.CheckedIndex { return true }
            at = self.made.paths[checked at.before.to_usize()]
        }
        false
    }

    // The place with copies of the indices that may still change.
    pub fn hold_indices(inout self, p: Program, place: u32, node: u32) -> u32 {
        let of = self.place(place)
        let path = self.settled_path(p, of.path, node)
        if path == of.path { place } else { self.place_at(of.local, path, of.ty) }
    }

    fn settled_path(inout self, p: Program, path: u32, node: u32) -> u32 {
        let of = self.made.paths[checked path.to_usize()]
        if of.step == Step.Start { return path }
        let before = self.settled_path(p, of.before, node)
        if of.step != Step.Index && of.step != Step.CheckedIndex { return self.path(before, of.step, of.number) }
        let index = self.whole(of.number)
        if self.is_settled(index) { return self.path(before, of.step, of.number) }
        let held = self.read_now(p, form.COPY | index, node)
        self.path(before, of.step, self.place(form.number_of(held)).local)
    }

    pub fn read_now(inout self, p: Program, value: u32, node: u32) -> u32 {
        let to = self.temp(p, self.type_of(form.number_of(value)), node)
        self.push(Op.Use, 0, to, value, NONE, node)
        form.kind_of(value) | to
    }

    // Whether nothing can change the value in a place: it is held for a moment, or in a variable that never changes.
    fn is_settled(self, place: u32) -> bool {
        let of = self.place(place)
        var at = self.made.paths[checked of.path.to_usize()]
        while at.step != Step.Start {
            if at.step != Step.Field && at.step != Step.Variant { return false }
            at = self.made.paths[checked at.before.to_usize()]
        }
        let local = self.made.locals[checked of.local.to_usize()]
        if local.flags & form.IS_LENT != 0 { return false }
        of.local >= self.first_temp || local.flags & (form.IS_VAR | form.IS_INOUT | form.IS_MOVE) == 0
    }
}
