// Makes the MIR of a function out of its typed code, in one walk, in the order in which the program runs.
//
//     var made = Lists.new()
//     var l = Lowering.new()                       // one for each thread
//     let unit = l.lower(program, sources, item, number, &made)?
//
// The locals are made in the order in which Rust makes them, also those that only hold a value for a moment: see `form.Local`.

use base.names
use check.body.hir
use check.body.hir.Body
use check.decl.heads.Sources
use check.ty.check_types
use check.ty.check_types.Kind
use mir.effects
use mir.effects.WRITES
use mir.mir_types
use mir.mir_types.Block
use mir.mir_types.Const
use mir.mir_types.ConstKind
use mir.mir_types.Ins
use mir.mir_types.Lists
use mir.mir_types.Local
use mir.mir_types.Numbers
use mir.mir_types.Op
use mir.mir_types.Path
use mir.mir_types.Place
use mir.mir_types.Step
use mir.mir_types.Unit
use mir.lower_calls
use mir.lower_closures
use mir.lower_columns
use mir.lower_lanes
use mir.lower_parallel
use mir.cleanups
use mir.cleanups.Cleanup
use mir.cleanups.What
use mir.drops
use mir.drops.Drops
use mir.lower_exprs
use mir.lower_matches
use mir.lower_matches.Group
use mir.lower_matches.Row
use mir.lower_matches.Test
use mir.lower_stmts
use mir.jumps
use mir.known
use mir.lower_program.InnerKind
use mir.lower_program.Program
use mir.lower_program.Work
use mir.seal_unit.Sealer
use parse.tree
use parse.tree.NONE

// The birth of a local of an inner closure.
comptime let HIDDEN: u32 = 0xFFFF_FFFE
// In `Lowering.numbers`: what a closure took, and the number of the field with it.
pub comptime let TAKEN: u32 = 0x8000_0000
// It took the value, which can be a pointer itself, and not where it is.
pub comptime let TAKEN_ITSELF: u32 = 0x4000_0000

// Where `break` and `continue` go.
@derive(Copy)
pub type Around {
    pub behind: u32,
    pub next: u32,
    // How many `cleanups` there were in front of its block.
    pub base: usize,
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
    pub cleanups: List[Cleanup],
    // The function gives a `Result`.
    pub gives_result: bool,
    // There is a `Drop` or `Gone`.
    has_drops: bool,
    // There is an element of a list with columns: see `columns`.
    pub has_columns: bool,
    pub split: List[Ins],
    pub drops: Drops,
    // What evaluating a node can do: see `effects`. Of which body and which kernel in it.
    pub effects: List[u8],
    effects_of: (u32, u32),
    // Of each function inside of another one: whether it is in `@fast_math` or a block like that.
    pub relaxed: List[bool],
    // The first kernel of the body in `Program.inners`.
    pub kernels: u32,
    // The operands of calls and literals that are not written yet.
    pub waiting: List[u32],
    // The operands of literals that are written in another order: node, and its place in the list.
    pub order: List[(u32, u32)],
    // What a `match` has to find out: see `matches`.
    pub tests: List[Test],
    pub rows: List[Row],
    pub groups: List[Group],
    pub values: Numbers,
    // The local of each one of the typed code or what a closure took, and that of each `CallPlace`, in the order of the nodes. The locals from `first_temp` on
    // hold a value for a moment.
    numbers: List[u32],
    held: List[(u32, u32)],
    pub first_temp: u32,
    // The first node that a local is in, and the locals in the order in which Rust makes them.
    births: List[u32],
    sequence: List[u32],
    calls: List[u32],
    counters: List[(u32, u32)],
    // The node for which there is no MIR: a mistake of the compiler.
    pub open: Option[u32],
    paths: Numbers,
    places: Numbers,
    types: Numbers,
    functions: Numbers,
    pub sealer: Sealer,
}

impl Lowering {
    pub fn new() -> Lowering {
        Lowering(
            made: Lists.new(), part: tree.Part(token: 0, nodes: 0, node_count: 0, extra: 0, extra_count: 0, inner: 0, members: 0, close: 0), block: 0, has_ended: false, is_result: false, is_relaxed: false, around: List.new(), cleanups: List.new(), gives_result: false, has_drops: false, has_columns: false, split: List.new(), drops: Drops.new(), effects: List.new(), effects_of: (NONE, NONE), relaxed: List.new(), kernels: NONE, calls: List.new(), counters: List.new(),
            waiting: List.new(), order: List.new(), tests: List.new(), rows: List.new(), groups: List.new(), values: Numbers.new(), numbers: List.new(), held: List.new(), first_temp: 0, births: List.new(), sequence: List.new(), open: None, paths: Numbers.new(), places: Numbers.new(), types: Numbers.new(), functions: Numbers.new(), sealer: Sealer.new(),
        )
    }

    // The memory stays, but all that is known about the last program is gone.
    pub fn start_program(inout self, p: Program) {
        self.relaxed.clear()
        for _ in 0..p.inners.len() { self.relaxed.push(false) }
        self.effects_of = (NONE, NONE)
    }

    // One function. Without the unit, `open` says at which node something was wrong.
    pub fn lower(inout self, p: Program, s: Sources, work: Work, inout to: Lists) -> Option[Unit] {
        self.clear()
        let row = p.nodes(work.body, NONE).row
        let at = p.checked_program.heads.spot(s, row)
        self.part = at.part
        self.kernels = work.kernels
        var params = 0u32
        if work.inner == NONE {
            self.is_relaxed = p.checked_program.heads.has_attribute(s, row, names.FAST_MATH)
            params = p.nodes(work.body, NONE).params
            self.find_effects(p, work.body, NONE)
            self.start(p, p.nodes(work.body, NONE))
            self.function(p, s.file(at.which), p.nodes(work.body, NONE))
        } else {
            let of = p.inner(work.inner)
            self.is_relaxed = self.relaxed[checked work.inner.to_usize()]
            params = match of.kind {
                InnerKind.Closure => {
                    self.find_effects(p, work.body, of.kernel)
                    self.closure_function(p, s.file(at.which), p.nodes(work.body, of.kernel), of)
                }
                InnerKind.Kernel => {
                    self.find_effects(p, work.body, work.inner)
                    self.kernel_function(p, s.file(at.which), p.nodes(work.body, of.kernel), p.nodes(work.body, work.inner), of)
                }
                InnerKind.Join => self.join_function(p, p.nodes(work.body, of.kernel), of),
            }
        }
        if self.open.is_some() { return None }
        if self.has_columns { self.split_elements(p) }
        self.sealer.find_ends(self.made)
        let _ = jumps.shorten(p, &self.made, self.sealer.ends)
        self.sealer.order_blocks(self.made)
        if self.has_drops {
            self.decide_drops(p)
            if self.open.is_some() { return None }
            // A block that only jumps now is left out.
            self.sealer.order_blocks(self.made)
        }
        Some(self.sealer.seal(self.made, work.item, work.body, work.inner, params, &to))
    }

    // Closures share those of the body that they are in.
    fn find_effects(inout self, p: Program, body: u32, kernel: u32) {
        if self.effects_of == (body, kernel) { return }
        effects.find(p.nodes(body, kernel), &self.effects)
        self.effects_of = (body, kernel)
    }

    // Nothing is left of the last function.
    pub fn clear(inout self) {
        self.made.clear()
        self.paths.clear()
        self.places.clear()
        self.types.clear()
        self.functions.clear()
        self.around.clear()
        self.cleanups.clear()
        self.has_drops = false
        self.has_columns = false
        self.waiting.clear()
        self.order.clear()
        self.tests.clear()
        self.rows.clear()
        self.groups.clear()
        self.values.clear()
        self.has_ended = false
        self.is_result = false
        self.open = None
        let _ = self.paths.number(0)
        self.made.paths.push(Path(before: 0, step: Step.Start, number: 0))
    }

    fn start(inout self, p: Program, b: Body) {
        self.start_result(p, b.result)
        for i in 0..b.params { self.param(p, b, i) }
        self.make_locals(p, b, b.params, b.locals.len().wrapping_to_u32(), 0, b.nodes.len().wrapping_to_u32())
        self.start_code()
    }

    pub fn start_result(inout self, p: Program, ty: u32) {
        self.gives_result = p.kind(ty) == Kind.Declared && p.checked_program.heads.pool.item(ty).row() == p.checked_program.heads.decls.std_item(names.RESULT)
        // Rust has `()` for the result `Never`.
        let _ = self.local(p, if ty == check_types.NEVER { check_types.UNIT } else { ty }, mir_types.IS_VAR, NONE)
        self.held.clear()
    }

    pub fn start_code(inout self) {
        self.first_temp = self.made.locals.len().wrapping_to_u32()
        self.block = self.new_block()
        self.begin(self.block)
    }

    pub fn set_number(inout self, local: u32, number: u32) {
        while self.numbers.len() <= local.to_usize() { self.numbers.push(NONE) }
        self.numbers[checked local.to_usize()] = number
    }

    pub fn param(inout self, p: Program, b: Body, i: u32) {
        let of = b.locals[checked i.to_usize()]
        var flags = mir_types.IS_PARAM
        if of.flags & hir.IS_VAR != 0 { flags |= mir_types.IS_VAR }
        if of.flags & hir.IS_INOUT != 0 { flags |= mir_types.IS_INOUT }
        if of.flags & hir.IS_MOVE != 0 { flags |= mir_types.IS_MOVE }
        let number = self.local(p, of.ty, flags, i)
        self.set_number(i, number)
        if flags & mir_types.IS_MOVE != 0 { self.ends_later(p, self.whole(number), What.Variable) }
    }

    // The locals from `first` to before `behind` and those for the values of calls that are places, all of the nodes from `from` to before
    // `to`. What belongs to a closure in these is left out.
    pub fn make_locals(inout self, p: Program, b: Body, first: u32, behind: u32, from: u32, to: u32) {
        self.find_births(b, first, behind, from, to)
        for turn in 0..self.sequence.len() {
            let i = self.sequence[checked turn].to_usize()
            let of = b.locals[checked i]
            self.hold_calls(p, b, self.births[checked i])
            var flags = 0u32
            if of.flags & hir.IS_VAR != 0 { flags |= mir_types.IS_VAR }
            if of.flags & hir.IS_LENT != 0 { flags |= mir_types.IS_LENT }
            let number = self.local(p, of.ty, flags, i.wrapping_to_u32())
            self.set_number(i.wrapping_to_u32(), number)
        }
        self.hold_calls(p, b, to)
    }

    fn find_births(inout self, b: Body, first: u32, behind: u32, from: u32, to: u32) {
        while self.births.len() < b.locals.len() { self.births.push(NONE) }
        for i in first.to_usize()..behind.to_usize() { self.births[checked i] = NONE }
        self.calls.clear()
        self.counters.clear()
        // Backward, so the first node that a local is in comes last, and a closure in front of what is in it.
        var id = to
        while id > from {
            id -= 1
            let node = b.node(id)
            match node.op {
                hir.Op.CallPlace => self.calls.push(id),
                hir.Op.Local => self.born(node.a, id, first, behind),
                hir.Op.Let => self.born(node.a, id, first, behind),
                hir.Op.Lend => self.born(node.a, id, first, behind),
                hir.Op.Bind => self.born(node.a, id, first, behind),
                hir.Op.HoldElements => if node.b != 0 { self.born(node.b + 1, id, first, behind) },
                hir.Op.HoldOthers => self.born(node.b + 1, id, first, behind),
                // It is there from the end of the range on.
                hir.Op.For => self.counters.push((b.number(node.b), b.number(node.b + 2) + 1)),
                hir.Op.VectorFor => self.counters.push((b.number(node.b), b.number(node.b + 2) + 1)),
                hir.Op.Closure => {
                    for i in b.number(node.b)..b.number(node.b + 1) { self.births[checked i.to_usize()] = HIDDEN }
                    id = b.number(node.b + 4 + b.number(node.b + 2))
                }
                _ => {}
            }
        }
        self.calls.reverse()
        for i in 0..self.counters.len() {
            let (local, at) = self.counters[i]
            if self.births[checked local.to_usize()] != HIDDEN { self.births[checked local.to_usize()] = at }
        }
        // They have numbers in the order in which they are made. Only those for what a pattern does not take are made behind all arms, and in
        // Rust with the pattern.
        self.sequence.clear()
        var birth = NONE
        var has_untaken = false
        var i = behind.to_usize()
        while i > first.to_usize() {
            i -= 1
            if self.births[checked i] == HIDDEN { continue }
            if self.is_untaken(b, i) {
                has_untaken = true
                continue
            }
            if self.births[checked i] > birth { self.births[checked i] = birth }
            birth = self.births[checked i]
        }
        for i in first.to_usize()..behind.to_usize() { if self.births[checked i] != HIDDEN && !self.is_untaken(b, i) { self.sequence.push(i.wrapping_to_u32()) } }
        if !has_untaken { return }
        for i in first.to_usize()..behind.to_usize() {
            if self.births[checked i] == HIDDEN || !self.is_untaken(b, i) { continue }
            var at = self.sequence.len()
            while at > 0 && self.births[checked self.sequence[checked at - 1].to_usize()] > self.births[checked i] { at -= 1 }
            self.sequence.insert(checked at, i.wrapping_to_u32())
        }
    }

    fn born(inout self, local: u32, id: u32, first: u32, behind: u32) {
        if local >= first && local < behind && self.births[checked local.to_usize()] != HIDDEN { self.births[checked local.to_usize()] = id }
    }

    fn is_untaken(self, b: Body, local: usize) -> bool {
        b.locals[checked local].name == names.UNDERSCORE && self.is_bound(b, local)
    }

    // Whether a pattern gives the local its value.
    fn is_bound(self, b: Body, local: usize) -> bool {
        let birth = self.births[checked local]
        birth.to_usize() < b.nodes.len() && b.node(birth).op == hir.Op.Bind && b.node(birth).a.to_usize() == local
    }

    // Makes the locals for the values of calls that are places, of those in front of node `end`.
    fn hold_calls(inout self, p: Program, b: Body, end: u32) {
        while end != NONE && self.held.len() < self.calls.len() && self.calls[checked self.held.len()] < end {
            let id = self.calls[checked self.held.len()]
            let local = self.local(p, b.node(id).ty, mir_types.IS_VAR, NONE)
            self.held.push((id, local))
        }
    }

    pub fn held_place(inout self, node: u32) -> u32 {
        self.whole(self.held[checked self.number_held(node)].1)
    }

    // The value of the call is in this local.
    pub fn hold_in(inout self, node: u32, local: u32) {
        let at = self.number_held(node)
        self.held[checked at].1 = local
    }

    fn number_held(self, node: u32) -> usize {
        // By halves.
        var (low, high) = (0usize, self.held.len())
        while low + 1 < high {
            let middle = low + (high - low) / 2
            if self.held[checked middle].0 <= node { low = middle } else { high = middle }
        }
        assert(self.held[checked low].0 == node)
        low
    }

    // Sema should not have let this through.
    pub fn fail(inout self, node: u32) {
        if self.open.is_none() { self.open = Some(node) }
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
        if op == Op.Drop || op == Op.Gone { self.has_drops = true }
        self.made.ins.push(Ins(op: op, flags: if self.is_relaxed { flags | mir_types.RELAXED } else { flags }, a: a, b: b, c: c, node: node))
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
        if p.has(ty, known.HAS_PARAM | known.IS_UNKNOWN) { self.fail(0) }
        number
    }

    pub fn function_number(inout self, item: u32) -> u32 {
        let (number, is_new) = self.functions.number(item.to_u64())
        if is_new { self.made.functions.push(item) }
        number
    }

    pub fn local(inout self, p: Program, ty: u32, flags: u32, from: u32) -> u32 {
        let number = self.made.locals.len().wrapping_to_u32()
        let of = self.type_number(p, ty)
        self.made.locals.push(Local(ty: of, flags: flags, from: from))
        number
    }

    // The place of a new local that holds a value for a moment.
    pub fn temp(inout self, p: Program, ty: u32) -> u32 {
        self.whole(self.local(p, ty, mir_types.IS_VAR, NONE))
    }

    pub fn new_flag(inout self, p: Program) -> u32 {
        self.whole(self.local(p, check_types.BOOL, mir_types.IS_VAR, NONE))
    }

    // The same for one that is another name of a place.
    fn lent(inout self, p: Program, place: u32, node: u32) -> u32 {
        let local = self.local(p, self.type_of(place), mir_types.IS_LENT, NONE)
        self.push(Op.Lend, 0, local, place, NONE, node)
        self.whole(local)
    }

    pub fn whole(inout self, local: u32) -> u32 {
        self.place_at(local, 0, self.made.locals[checked local.to_usize()].ty)
    }

    // The number of a local of the typed code.
    pub fn number_of(self, local: u32) -> u32 {
        self.numbers[checked local.to_usize()]
    }

    // Its place.
    pub fn local_place(inout self, p: Program, local: u32) -> u32 {
        let number = self.numbers[checked local.to_usize()]
        if number & TAKEN == 0 { return self.whole(number) }
        let field = self.taken_field(p, number & !(TAKEN | TAKEN_ITSELF))
        if number & TAKEN_ITSELF != 0 { return field }
        self.part_of(p, field, Step.Deref, 0, p.checked_program.heads.pool.item(self.type_of(field)).a)
    }

    // What the closure that is made took as this number.
    pub fn taken_field(inout self, p: Program, number: u32) -> u32 {
        let own = self.whole(1)
        self.part_of(p, own, Step.Field, number, p.known.fields(self.type_of(own))[checked number.to_usize()])
    }

    pub fn place_at(inout self, local: u32, path: u32, ty: u32) -> u32 {
        let (number, is_new) = self.places.number(local.to_u64() << 32u64 | path.to_u64())
        if is_new { self.made.places.push(Place(local: local, path: path, ty: ty)) }
        number
    }

    // If a place is what a pointer points at, the place of that, or else `NONE`.
    pub fn pointer_to(inout self, place: u32) -> u32 {
        let of = self.place(place)
        let path = self.made.paths[checked of.path.to_usize()]
        // That is there already, with its type.
        if path.step == Step.Deref { self.place_at(of.local, path.before, of.ty) } else { NONE }
    }

    pub fn path(inout self, before: u32, step: Step, number: u32) -> u32 {
        let kind = match step { Step.Start => 0u64, Step.Field => 1u64, Step.Index => 2u64, Step.CheckedIndex => 3u64, Step.Deref => 4u64, Step.Variant => 5u64, Step.SureIndex => 6u64 }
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
        mir_types.CONST | (self.made.consts.len().wrapping_to_u32() - 1)
    }

    pub fn unit(inout self, p: Program) -> u32 {
        self.constant(p, ConstKind.Unit, check_types.UNIT, 0, 0)
    }

    pub fn number(inout self, p: Program, value: u64, ty: u32) -> u32 {
        self.constant(p, ConstKind.Int, ty, value, 0)
    }

    // The order of evaluation. An operand can name a variable, which is only read by the instruction that uses it. If an operand behind
    // it can write something, that is too late: it is read, or its address is taken, where it is evaluated.

    // Makes sure that `value`, that of `node`, does not change while those behind it are evaluated, if one `later` can write. If it
    // is passed `by_pointer`, the check of loans says that nobody writes to it, so only its address is computed now.
    pub fn hold(inout self, p: Program, b: Body, value: u32, node: u32, later: bool, by_pointer: bool) -> u32 {
        if !later || self.has_ended || mir_types.kind_of(value) == mir_types.CONST { return value }
        let place = mir_types.number_of(value)
        if self.is_settled(place) { return value }
        if !by_pointer { return self.read_now(p, value, node) }
        if mir_types.kind_of(value) == mir_types.MOVE || !effects.is_place(b.node(node).op) { return value }
        // A whole element of a list with columns has no address.
        if self.is_element(p, place) && !p.has(self.type_of(place), known.DROPS) { return self.read_now(p, value, node) }
        mir_types.COPY | self.hold_place(p, place, node, true)
    }

    // The same for something that is used as a place: the addresses of elements are computed, and their indices checked, now.
    pub fn hold_place(inout self, p: Program, place: u32, node: u32, later: bool) -> u32 {
        if !later || self.has_ended || !self.has_index(self.place(place).path) { return place }
        if self.is_element(p, place) { return self.hold_indices(p, place, node) }
        self.lent(p, place, node)
    }

    fn has_index(self, path: u32) -> bool {
        var at = self.made.paths[checked path.to_usize()]
        while at.step != Step.Start {
            if mir_types.is_index(at.step) { return true }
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
        let held = self.read_now(p, mir_types.COPY | index, node)
        self.path(before, of.step, self.place(mir_types.number_of(held)).local)
    }

    pub fn read_now(inout self, p: Program, value: u32, node: u32) -> u32 {
        let to = self.temp(p, self.type_of(mir_types.number_of(value)))
        self.push(Op.Use, 0, to, value, NONE, node)
        if mir_types.kind_of(value) == mir_types.MOVE { self.ends_later(p, to, What.Moment) }
        mir_types.kind_of(value) | to
    }

    // The same, if something can still change it.
    pub fn hold_now(inout self, p: Program, value: u32, node: u32) -> u32 {
        if self.is_settled(mir_types.number_of(value)) { value } else { self.read_now(p, value, node) }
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
        if local.flags & mir_types.IS_LENT != 0 { return false }
        of.local >= self.first_temp || local.flags & (mir_types.IS_VAR | mir_types.IS_INOUT | mir_types.IS_MOVE) == 0
    }
}
