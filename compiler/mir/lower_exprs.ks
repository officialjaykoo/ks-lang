// Lowering of expressions and places. An expression gives an operand, or `NONE` if nothing behind it runs.

use base.names
use check.body.hir
use check.body.hir.Body
use check.body.hir.Node
use check.ty.check_types
use check.ty.check_types.Kind
use mir.cleanups.OnError
use mir.cleanups.What
use mir.effects
use mir.effects.IS_COLD
use mir.mir_types
use mir.mir_types.ConstKind
use mir.mir_types.Op
use mir.mir_types.Step
use mir.known
use mir.lower.Lowering
use mir.lower_program.Program
use mir.lower_stmts.bare
use mir.lower_stmts.check_flag
use parse.files
use parse.files.File
use parse.tree.NONE

// A list of constants with at least this many is copied from static memory. Below it, single stores let LLVM keep the values in registers.
comptime let LEAST_TABLE: u32 = 5

impl Lowering {
    pub fn place_of(inout self, p: Program, f: File, b: Body, id: u32) -> u32 {
        let node = b.node(id)
        match node.op {
            hir.Op.Local => self.local_place(p, node.a),
            hir.Op.ExternGlobal => {
                let to = self.temp(p, node.b)
                self.push(Op.ExternGlobal, 0, to, node.a, NONE, id)
                self.part(p, to, Step.Deref, 0, node.ty)
            }
            hir.Op.Field => {
                let base = if is_rooted(b, node.a) || b.node(node.a).op != hir.Op.Field || !p.has(b.node(node.a).ty, known.DROPS) { self.place_of(p, f, b, node.a) } else {
                    let whole = self.expr(p, f, b, node.a)
                    self.stored(p, whole, node.a)
                }
                self.part(p, base, Step.Field, node.b, node.ty)
            }
            hir.Op.Index => self.element(p, f, b, node, id),
            hir.Op.Deref => {
                let pointer = self.place_of(p, f, b, node.a)
                self.part(p, pointer, Step.Deref, 0, node.ty)
            }
            hir.Op.CallPlace => {
                let value = self.expr(p, f, b, node.a)
                if self.has_ended { return NONE }
                if p.has(node.ty, known.DROPS) {
                    // It ends with the statement.
                    let of = self.stored(p, value, id)
                    self.hold_in(id, self.place(of).local)
                    return of
                }
                // A method may change it, and it may be the value of a variable.
                let to = self.held_place(id)
                self.push(Op.Use, 0, to, value, NONE, id)
                to
            }
            _ => {
                let value = self.expr(p, f, b, id)
                self.stored(p, if node.op == hir.Op.Move { value } else { self.looked_at(p, b, value, id) }, id)
            }
        }
    }

    fn part(inout self, p: Program, base: u32, step: Step, number: u32, ty: u32) -> u32 {
        if self.has_ended { NONE } else { self.part_of(p, base, step, number, ty) }
    }

    // The place where a value is, which it gets if it has none.
    pub fn stored(inout self, p: Program, value: u32, node: u32) -> u32 {
        if self.has_ended { return NONE }
        if mir_types.kind_of(value) != mir_types.CONST {
            let place = mir_types.number_of(value)
            if self.place(place).path == 0 { return place }
        }
        let ty = if mir_types.kind_of(value) == mir_types.CONST { self.made.types[checked self.made.consts[checked mir_types.number_of(value).to_usize()].ty.to_usize()] } else { self.type_of(mir_types.number_of(value)) }
        let to = self.temp(p, ty)
        self.push(Op.Use, 0, to, self.owned(p, value), NONE, node)
        self.ends_later(p, to, What.Moment)
        to
    }

    fn element(inout self, p: Program, f: File, b: Body, node: Node, id: u32) -> u32 {
        let of = b.node(node.a).ty
        if !p.has(of, known.HAS_ELEMENTS) {
            self.fail(id)
            return NONE
        }
        if p.has(of, known.HAS_COLUMNS) { self.has_columns = true }
        var base = self.place_of(p, f, b, node.a)
        if self.has_ended { return NONE }
        if self.may_write(node.b) { base = self.hold_indices(p, base, id) }
        let index = self.expr(p, f, b, node.b)
        if self.has_ended { return NONE }
        let is_checked = check_flag(b, node.b) != 0
        var local = NONE
        if mir_types.kind_of(index) != mir_types.CONST && !is_checked && self.place(mir_types.number_of(index)).path == 0 {
            local = self.place(mir_types.number_of(index)).local
        } else {
            let to = self.temp(p, check_types.USIZE)
            self.push(Op.Use, 0, to, index, NONE, node.b)
            local = self.place(to).local
        }
        self.part(p, base, if is_checked { Step.CheckedIndex } else { Step.Index }, local, node.ty)
    }

    pub fn expr(inout self, p: Program, f: File, b: Body, id: u32) -> u32 {
        if self.has_ended { return NONE }
        let node = b.node(id)
        match node.op {
            hir.Op.Checked => self.expr(p, f, b, node.a),
            hir.Op.Int => self.literal(p, f, b, id),
            hir.Op.Float => self.literal(p, f, b, id),
            hir.Op.Str => self.literal(p, f, b, id),
            hir.Op.Bool => self.literal(p, f, b, id),
            hir.Op.Char => self.literal(p, f, b, id),
            hir.Op.Unit => self.literal(p, f, b, id),
            hir.Op.Value => {
                let value = self.literal(p, f, b, id)
                if !p.has(node.ty, known.IS_AGGREGATE) { return value }
                let to = self.temp(p, node.ty)
                self.push(Op.Use, 0, to, value, NONE, id)
                mir_types.COPY | to
            }
            hir.Op.ExternGlobal => {
                let place = self.place_of(p, f, b, id)
                self.read_now(p, mir_types.COPY | place, id)
            }
            hir.Op.Function => {
                let of = self.function_number(node.a)
                self.constant(p, ConstKind.Function, node.ty, of.to_u64(), 0)
            }
            hir.Op.Move => {
                let place = self.place_of(p, f, b, node.a)
                if self.has_ended { NONE } else { mir_types.MOVE | place }
            }
            hir.Op.Address => {
                let place = self.place_of(p, f, b, node.a)
                self.made_by(p, Op.Address, 0, place, NONE, node.ty, id)
            }
            hir.Op.Block => self.block_value(p, f, b, id),
            hir.Op.Relaxed => {
                let before = self.is_relaxed
                self.is_relaxed = true
                let value = self.expr(p, f, b, node.a)
                self.is_relaxed = before
                value
            }
            hir.Op.If => self.branches(p, f, b, id, false),
            hir.Op.Match => self.choose(p, f, b, id, false),
            hir.Op.Try => self.try_value(p, f, b, node, id),
            hir.Op.And => self.and_or(p, f, b, node, id),
            hir.Op.Or => self.and_or(p, f, b, node, id),
            hir.Op.Make => self.literal_of(p, f, b, Op.Make, node, id),
            hir.Op.Tuple => self.literal_of(p, f, b, Op.Tuple, node, id),
            hir.Op.Variant => self.literal_of(p, f, b, Op.Variant, node, id),
            hir.Op.Array => {
                if constants_in(p, b, id) < LEAST_TABLE { return self.literal_of(p, f, b, Op.Array, node, id) }
                let table = self.table(p, f, b, id)
                self.made_by(p, Op.Use, 0, table, NONE, node.ty, id)
            }
            hir.Op.Filled => {
                let value = self.expr(p, f, b, node.a)
                self.made_by(p, Op.Filled, 0, value, NONE, node.ty, id)
            }
            hir.Op.Slice => self.slice(p, f, b, node, id),
            hir.Op.Call => self.call(p, f, b, id),
            hir.Op.CallBuiltin => self.builtin(p, f, b, id),
            hir.Op.CallValue => self.call_value(p, f, b, node, id),
            hir.Op.Closure => self.closure(p, b, node, id),
            hir.Op.BoxClosure => {
                let value = self.expr(p, f, b, node.a)
                self.made_by(p, Op.Box, 0, self.owned(p, value), NONE, node.ty, id)
            }
            hir.Op.Inside => self.inside(p, f, b, node, id),
            hir.Op.Spawn => self.spawn(p, f, b, node, id),
            hir.Op.ParFor => self.par_for(p, f, b, node, id),
            hir.Op.Lanes => self.lanes(p, f, b, node, id),
            hir.Op.VectorFor => {
                self.vector_for(p, f, b, node, id)
                self.unit(p)
            }
            hir.Op.SortColumns => self.sort_columns(p, f, b, node, id),
            hir.Op.Return => {
                if node.a != NONE { self.to_result(p, f, b, node.a) } else { self.set_result(self.unit(p), id) }
                self.clean(p, f, b, 0, self.at_result(), id)
                self.end(Op.Return, 0, NONE, NONE, NONE, id)
                NONE
            }
            hir.Op.Break => {
                let to = self.around[checked self.around.len() - 1]
                self.clean(p, f, b, to.base, OnError.Never, id)
                self.jump(to.behind, id)
                NONE
            }
            hir.Op.Continue => {
                let to = self.around[checked self.around.len() - 1]
                self.clean(p, f, b, to.base, OnError.Never, id)
                self.jump(to.next, id)
                NONE
            }
            _ => {
                if effects.is_place(node.op) { return self.read(p, f, b, node, id) }
                if hir.is_binary(node.op) { return self.binary(p, f, b, node, id) }
                let op = match node.op {
                    hir.Op.Neg => Op.Neg,
                    hir.Op.Not => Op.Not,
                    hir.Op.Cast => Op.Cast,
                    hir.Op.WrappingCast => Op.WrappingCast,
                    hir.Op.TruncatedCast => Op.TruncatedCast,
                    hir.Op.TryCast => Op.TryCast,
                    _ => {
                        self.fail(id)
                        return NONE
                    }
                }
                let value = self.expr(p, f, b, node.a)
                // In `-128i8` the number behind the sign is one too large, and only with it the value fits.
                let flags = if node.op == hir.Op.Neg && b.node(node.a).op == hir.Op.Int { mir_types.WRAPS } else { 0u8 }
                self.made_by(p, op, flags, value, NONE, node.ty, id)
            }
        }
    }

    // A new value of type `ty`.
    pub fn made_by(inout self, p: Program, op: Op, flags: u8, b: u32, c: u32, ty: u32, node: u32) -> u32 {
        if self.has_ended { return NONE }
        let to = self.temp(p, ty)
        self.push(op, flags, to, b, c, node)
        self.ends_later(p, to, What.Moment)
        mir_types.COPY | to
    }

    fn read(inout self, p: Program, f: File, b: Body, node: Node, id: u32) -> u32 {
        if node.op == hir.Op.Field && p.has(node.ty, known.DROPS) && !is_rooted(b, id) {
            // The part moves out of a value that nothing else can use. The rest of it ends here.
            let whole = self.expr(p, f, b, node.a)
            let base = self.stored(p, whole, node.a)
            if self.has_ended { return NONE }
            let part = self.part_of(p, base, Step.Field, node.b, node.ty)
            let to = self.temp(p, node.ty)
            self.push(Op.Use, 0, to, mir_types.MOVE | part, NONE, id)
            self.push(Op.Drop, 0, base, NONE, NONE, id)
            self.ends_later(p, to, What.Moment)
            return mir_types.COPY | to
        }
        let place = self.place_of(p, f, b, id)
        if self.has_ended { return NONE }
        if p.has(node.ty, known.IS_AGGREGATE | known.DROPS) || !is_of_call(b, id) { return mir_types.COPY | place }
        // Read now: an operand behind it may free what the pointer points at. The check of loans only looks after what is passed by pointer.
        self.read_now(p, mir_types.COPY | place, id)
    }

    fn binary(inout self, p: Program, f: File, b: Body, node: Node, id: u32) -> u32 {
        var left = self.expr(p, f, b, node.a)
        if self.has_ended { return NONE }
        left = self.hold(p, b, left, bare(b, node.a), self.may_write(node.b), false)
        let right = self.expr(p, f, b, node.b)
        self.made_by(p, binary_of(node.op), check_flag(b, node.b), left, right, node.ty, id)
    }

    fn and_or(inout self, p: Program, f: File, b: Body, node: Node, id: u32) -> u32 {
        let is_and = node.op == hir.Op.And
        match if is_and { known_condition(p, b, node.a) } else { None } {
            Some(true) => return self.expr(p, f, b, node.b),
            Some(false) => return self.constant(p, ConstKind.Bool, check_types.BOOL, 0, 0),
            None => {}
        }
        let left = self.expr(p, f, b, node.a)
        if self.has_ended { return NONE }
        let to = self.temp(p, check_types.BOOL)
        // `x == A || x == B`: as jumps, LLVM makes a switch of such chains that ends up as an indirect jump, and not as a look into a table.
        if compares_constant(b, node.b) {
            let right = self.expr(p, f, b, node.b)
            self.push(if is_and { Op.BitAnd } else { Op.BitOr }, 0, to, left, right, id)
            return mir_types.COPY | to
        }
        let (second, first_only, behind) = (self.new_block(), self.new_block(), self.new_block())
        self.end(Op.Switch, 0, left, if is_and { second } else { first_only }, if is_and { first_only } else { second }, id)
        self.begin(first_only)
        let known_value = self.constant(p, ConstKind.Bool, check_types.BOOL, if is_and { 0 } else { 1 }, 0)
        self.push(Op.Use, 0, to, known_value, NONE, id)
        self.jump(behind, id)
        self.begin(second)
        let base = self.cleanups.len()
        let right = self.expr(p, f, b, node.b)
        self.push(Op.Use, 0, to, right, NONE, node.b)
        self.leave(p, f, b, base, node.b)
        self.jump(behind, node.b)
        self.begin(behind)
        mir_types.COPY | to
    }

    // An `if`. Its value goes to the result of the function if `to_result`.
    pub fn branches(inout self, p: Program, f: File, b: Body, id: u32, to_result: bool) -> u32 {
        let node = b.node(id)
        let (then, other) = (b.number(node.b), b.number(node.b + 1))
        match known_condition(p, b, node.a) {
            Some(holds) => {
                let way = if holds { then } else { other }
                if way == NONE { return self.unit(p) }
                if !to_result { return self.expr(p, f, b, way) }
                self.to_result(p, f, b, way)
                return NONE
            }
            None => {}
        }
        let test = self.expr(p, f, b, node.a)
        if self.has_ended { return NONE }
        let (on_true, on_false, behind) = (self.new_block(), self.new_block(), self.new_block())
        let (true_cold, false_cold) = (self.is_cold(then), other != NONE && self.is_cold(other))
        let flags = if true_cold && !false_cold { mir_types.COLD_TRUE } else if false_cold && !true_cold { mir_types.COLD_FALSE } else { 0u8 }
        let to = if node.ty != check_types.UNIT && !to_result { self.temp(p, node.ty) } else { NONE }
        self.end(Op.Switch, flags, test, on_true, on_false, id)
        self.begin(on_true)
        let first_comes = self.way(p, f, b, then, to, to_result, behind, id, NONE)
        self.begin(on_false)
        let second_comes = if other != NONE { self.way(p, f, b, other, to, to_result, behind, other, NONE) } else {
            self.jump(behind, id)
            true
        }
        self.begin(behind)
        if !first_comes && !second_comes {
            self.end(Op.Unreachable, 0, NONE, NONE, NONE, id)
            return NONE
        }
        if to == NONE { return self.unit(p) }
        self.ends_later(p, to, What.Moment)
        mir_types.COPY | to
    }

    // One way of an `if` or `match`, and whether it goes on behind it. For an arm, `base` says where its cleanups start.
    pub fn way(inout self, p: Program, f: File, b: Body, id: u32, to: u32, to_result: bool, behind: u32, node: u32, base: u32) -> bool {
        if to_result { self.to_result(p, f, b, id) } else {
            let value = self.expr(p, f, b, id)
            if to != NONE && !self.has_ended { self.push(Op.Use, 0, to, self.owned(p, value), NONE, node) }
        }
        if base != NONE { self.leave(p, f, b, base.to_usize(), node) }
        let comes = !self.has_ended
        self.jump(behind, node)
        comes
    }

    pub fn is_cold(self, id: u32) -> bool {
        self.effects[checked id.to_usize()] & IS_COLD != 0
    }

    // `operands` is a list of nodes. Puts their values behind `waiting`, evaluated in the order of the nodes, as the program has them.
    pub fn operands(inout self, p: Program, f: File, b: Body, list: u32) {
        let nodes = b.list(list)
        let base = self.waiting.len()
        for _ in 0..nodes.len() { self.waiting.push(NONE) }
        var (last_write, last_exit) = (0u32, 0u32)
        var is_sorted = true
        for (i, node) in nodes.iter().enumerate() {
            if self.may_write(node) && node > last_write { last_write = node }
            if self.may_exit(node) && node > last_exit { last_exit = node }
            if i > 0 && nodes[checked i - 1] > node { is_sorted = false }
        }
        // Almost always they are in order.
        let start = self.order.len()
        if !is_sorted {
            for (i, node) in nodes.iter().enumerate() { self.order.push((node, i.wrapping_to_u32())) }
            let written = self.order.as_slice_mut()
            var last = written[checked start..]
            last.sort_unstable()
        }
        for turn in 0..nodes.len() {
            let next = if is_sorted { turn } else { self.order[checked start + turn].1.to_usize() }
            let id = nodes[checked next]
            let value = self.expr(p, f, b, id)
            if self.has_ended { break }
            let own = self.taken(p, value, id, id < last_exit)
            let held = self.hold(p, b, own, bare(b, id), id < last_write, false)
            self.waiting[checked base + next] = held
        }
        self.order.truncate(start)
    }

    fn literal_of(inout self, p: Program, f: File, b: Body, op: Op, node: Node, id: u32) -> u32 {
        let base = self.waiting.len()
        self.operands(p, f, b, node.a)
        if self.has_ended {
            self.waiting.truncate(base)
            return NONE
        }
        let list = self.take_waiting(base)
        self.made_by(p, op, 0, list, if op == Op.Variant { node.b } else { NONE }, node.ty, id)
    }

    fn slice(inout self, p: Program, f: File, b: Body, node: Node, id: u32) -> u32 {
        let (first, last) = (b.number(node.b), b.number(node.b + 1))
        let end_writes = last != NONE && self.may_write(last)
        let writes = end_writes || (first != NONE && self.may_write(first))
        var base = NONE
        if p.kind(b.node(node.a).ty) == Kind.Array {
            let place = self.place_of(p, f, b, node.a)
            if self.has_ended { return NONE }
            base = if effects.is_place(b.node(node.a).op) { self.hold_place(p, place, node.a, writes) } else { place }
        } else {
            let value = self.expr(p, f, b, node.a)
            if self.has_ended { return NONE }
            base = self.hold(p, b, value, node.a, writes, false)
        }
        var (start, end) = (NONE, NONE)
        if first != NONE {
            let value = self.expr(p, f, b, first)
            if self.has_ended { return NONE }
            start = self.hold(p, b, value, bare(b, first), end_writes, false)
        }
        if last != NONE { end = self.expr(p, f, b, last) }
        if self.has_ended { return NONE }
        let at = self.made.extra.len().wrapping_to_u32()
        self.made.extra.push(start)
        self.made.extra.push(end)
        self.made_by(p, Op.Slice, check_flag(b, first) | check_flag(b, last), base, at, node.ty, id)
    }

    // The value of a literal, as an operand.
    pub fn literal(inout self, p: Program, f: File, b: Body, id: u32) -> u32 {
        let node = b.node(id)
        match node.op {
            hir.Op.Int => {
                let value = files.int_at(f, self.part, node.last).value
                self.constant(p, ConstKind.Int, node.ty, value.wrapping_to_u64(), (value >> 64).wrapping_to_u64())
            }
            hir.Op.Float => {
                let value = files.float_at(f, self.part, node.last).value
                self.constant(p, ConstKind.Float, node.ty, unsafe { ptr_of(&value).cast[u64]().read() }, 0)
            }
            hir.Op.Str => self.constant(p, ConstKind.Text, node.ty, id.to_u64(), 0),
            hir.Op.Bool => self.constant(p, ConstKind.Bool, node.ty, node.a.to_u64(), 0),
            hir.Op.Char => self.constant(p, ConstKind.Char, node.ty, node.a.to_u64(), 0),
            hir.Op.Value => self.constant(p, ConstKind.Value, node.ty, node.a.to_u64(), 0),
            _ => self.unit(p),
        }
    }

    // One constant out of a literal that has only constants in it.
    fn table(inout self, p: Program, f: File, b: Body, id: u32) -> u32 {
        let node = b.node(id)
        if node.op != hir.Op.Make && node.op != hir.Op.Variant && node.op != hir.Op.Array && node.op != hir.Op.Tuple { return self.literal(p, f, b, id) }
        let base = self.waiting.len()
        for part in b.list(node.a) {
            let made = self.table(p, f, b, part)
            self.waiting.push(made)
        }
        let list = self.take_waiting(base)
        self.constant(p, ConstKind.Make, node.ty, list.to_u64(), if node.op == hir.Op.Variant { node.b.to_u64() } else { 0 })
    }
}

// How many numbers and the like are in a literal with nothing else in it, or 0.
fn constants_in(p: Program, b: Body, id: u32) -> u32 {
    let node = b.node(id)
    match node.op {
        hir.Op.Int => 1,
        hir.Op.Float => 1,
        hir.Op.Str => 1,
        hir.Op.Bool => 1,
        hir.Op.Char => 1,
        hir.Op.Unit => 1,
        hir.Op.Value => if p.has(node.ty, known.IS_AGGREGATE) { LEAST_TABLE } else { 1 },
        hir.Op.Variant => if p.known.fields(node.ty).is_empty() { 1 } else { 0 },
        _ => {
            if node.op != hir.Op.Make && node.op != hir.Op.Array && node.op != hir.Op.Tuple { return 0 }
            var count = 0u32
            for part in b.list(node.a) {
                let inner = constants_in(p, b, part)
                if inner == 0 { return 0 }
                count += inner
            }
            count
        }
    }
}

// Whether it is a place, or a part of one, and not of a value.
pub fn is_rooted(b: Body, id: u32) -> bool {
    let node = b.node(id)
    if node.op == hir.Op.Field { is_rooted(b, node.a) } else { effects.is_place(node.op) }
}

// Whether the place starts at what a call gave.
fn is_of_call(b: Body, id: u32) -> bool {
    let node = b.node(id)
    match node.op {
        hir.Op.CallPlace => true,
        hir.Op.Field => effects.is_place(b.node(node.a).op) && is_of_call(b, node.a),
        hir.Op.Index => is_of_call(b, node.a),
        hir.Op.Deref => !effects.is_place(b.node(node.a).op) || is_of_call(b, node.a),
        _ => false,
    }
}

// A comparison of a variable with a literal: it cannot stop the program and costs one instruction, so it may always run.
fn compares_constant(b: Body, id: u32) -> bool {
    let node = b.node(id)
    let is_comparison = match node.op {
        hir.Op.EqualTo => true,
        hir.Op.NotEqual => true,
        hir.Op.Less => true,
        hir.Op.LessEq => true,
        hir.Op.Greater => true,
        hir.Op.GreaterEq => true,
        _ => false,
    }
    if !is_comparison { return false }
    let ty = b.node(node.a).ty
    if ty != check_types.BOOL && ty != check_types.CHAR && (ty < check_types.I8 || ty > check_types.USIZE) { return false }
    let (left, right) = (b.node(node.a).op, b.node(node.b).op)
    // What a closure took is no variable of it.
    (is_variable(b, node.a) && is_number(right)) || (is_number(left) && is_variable(b, node.b))
}

fn is_variable(b: Body, id: u32) -> bool {
    b.node(id).op == hir.Op.Local && b.locals[checked b.node(id).a.to_usize()].flags & hir.IS_CAPTURED == 0
}

fn is_number(op: hir.Op) -> bool {
    op == hir.Op.Int || op == hir.Op.Bool || op == hir.Op.Char || op == hir.Op.Value
}

pub fn binary_of(op: hir.Op) -> Op {
    match op {
        hir.Op.Add => Op.Add,
        hir.Op.Sub => Op.Sub,
        hir.Op.Mul => Op.Mul,
        hir.Op.Div => Op.Div,
        hir.Op.Rem => Op.Rem,
        hir.Op.BitAnd => Op.BitAnd,
        hir.Op.BitOr => Op.BitOr,
        hir.Op.BitXor => Op.BitXor,
        hir.Op.Shl => Op.Shl,
        hir.Op.Shr => Op.Shr,
        hir.Op.EqualTo => Op.EqualTo,
        hir.Op.NotEqual => Op.NotEqual,
        hir.Op.Less => Op.Less,
        hir.Op.LessEq => Op.LessEq,
        hir.Op.Greater => Op.Greater,
        _ => Op.GreaterEq,
    }
}

// The value of a condition that depends on whether something in the program can be canceled. What only that needs is left out, so no wait
// keeps it in its frame.
fn known_condition(p: Program, b: Body, id: u32) -> Option[bool] {
    let node = b.node(id)
    if node.op == hir.Op.CallBuiltin && node.a == names.CANCELS { return Some(p.cancels) }
    if node.op != hir.Op.And { return None }
    if known_condition(p, b, node.a)? { known_condition(p, b, node.b) } else { Some(false) }
}
