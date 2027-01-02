// Lowering of `par for`: what is done in front of it, the function that the threads run, and the one that joins two results.
//
// Sema has the body for a single number. The kernel here goes over a part of the range: its parameters are where that starts and ends, then
// the captures, and for a `reduce` the first value and the place of the result.

use base.names
use check.body.hir
use check.body.hir.Body
use check.body.hir.Node
use check.ty.check_types
use check.ty.check_types.Kind
use mir.mir_types
use mir.mir_types.ConstKind
use mir.mir_types.Op
use mir.mir_types.Step
use mir.known
use mir.lower.Around
use mir.lower.Lowering
use mir.lower_program.Inner
use mir.lower_program.Program
use parse.files.File
use parse.tree.NONE

// What the operator of a `reduce` is.
comptime let PLUS: u32 = 0
comptime let TIMES: u32 = 1
comptime let MIN: u32 = 2
comptime let MAX: u32 = 3

// A `ParFor` node with what it says.
@derive(Copy)
type Loop {
    kind: u32,
    start: u32,
    end: u32,
    grain: u32,
    init: u32,
    operator: u32,
    function: u32,
    // The numbers of the list and how many captures there are.
    list: u32,
    count: u32,
    // Where the captures and the strides are in `extra`.
    captures: u32,
    strides: u32,
}

fn loop_of(b: Body, node: Node) -> Loop {
    let at = node.b
    let count = b.number(at + 8)
    Loop(
        kind: b.number(at), start: b.number(at + 1), end: b.number(at + 2), grain: b.number(at + 3), init: b.number(at + 4), operator: b.number(at + 5),
        function: b.number(at + 6), list: b.number(at + 7), count: count, captures: at + 9, strides: at + 9 + count,
    )
}

impl Lowering {
    pub fn par_for(inout self, p: Program, f: File, b: Body, node: Node, id: u32) -> u32 {
        let l = loop_of(b, node)
        let kernel = self.kernels + 2 * node.a
        for i in kernel..kernel + 2 { self.relaxed[checked i.to_usize()] = self.is_relaxed }
        if l.function != NONE && b.node(l.function).op == hir.Op.Closure { self.note_relaxed(p, b.node(l.function).ty) }
        let init_writes = l.init != NONE && self.may_write(l.init)
        let writes = init_writes || (l.grain != NONE && self.may_write(l.grain))
        var (start, end) = (NONE, NONE)
        if l.kind == hir.RANGE {
            start = self.expr(p, f, b, l.start)
            if self.has_ended { return NONE }
            start = self.hold(p, b, start, l.start, writes || self.may_write(l.end), false)
            end = self.expr(p, f, b, l.end)
            if self.has_ended { return NONE }
            end = self.hold(p, b, end, l.end, writes, false)
        } else {
            // The program stops there too.
            let at = b.number(l.captures + l.list)
            let list = self.place_of(p, f, b, at)
            let of = p.checked_program.heads.pool.item(b.node(at).ty)
            var count = NONE
            if of.kind == Kind.Array {
                // The prover has to know it.
                count = self.number(p, p.checked_program.heads.pool.int_bits(p.checked_program.heads.pool.item(of.b)).wrapping_to_u64(), check_types.USIZE)
            } else {
                let len = self.temp(p, check_types.USIZE)
                self.push(Op.Len, 0, len, list, NONE, id)
                count = mir_types.COPY | len
            }
            if l.kind != hir.ELEMENTS {
                let size = self.place_of(p, f, b, b.number(l.captures + l.list + 1))
                let len = mir_types.number_of(count)
                count = if l.kind == hir.CHUNKS { self.count_chunks(p, len, size, at) } else { self.check_offsets(p, len, size, at) }
            }
            start = self.number(p, 0, check_types.I64)
            end = self.made_by(p, Op.Cast, 0, count, NONE, check_types.I64, id)
        }
        if b.number(l.strides) > 0 {
            let is_literal = l.kind != hir.RANGE || b.node(l.start).op == hir.Op.Int
            for stride in b.list(l.strides) {
                let value = self.stride_value(p, f, b, l, p.nodes(p.inner(kernel).body, kernel), stride)
                self.check_stride(p, start, end, !is_literal, value, id)
            }
        }
        var grain = NONE
        if l.grain != NONE {
            grain = self.expr(p, f, b, l.grain)
            if self.has_ended { return NONE }
            grain = self.hold(p, b, grain, l.grain, init_writes, false)
        }
        let base = self.waiting.len()
        for i in 0..l.count {
            let from = b.number(l.captures + i)
            let of = p.nodes(p.inner(kernel).body, kernel).locals[checked i.to_usize()]
            let place = self.place_of(p, f, b, from)
            var value = mir_types.COPY | place
            if p.has(of.ty, known.IS_AGGREGATE) {
                let ty = p.pointer(of.ty, of.flags & hir.IS_VAR != 0)
                // Also of what a closure has as a pointer: the prover looks at what is named here.
                value = self.made_by(p, Op.Address, 0, place, NONE, ty, from)
            } else if init_writes { value = self.hold_now(p, value, from) }
            self.waiting.push(value)
        }
        var first = NONE
        let part = p.inner(kernel).ty
        if l.init != NONE {
            first = self.expr(p, f, b, l.init)
            if self.has_ended {
                self.waiting.truncate(base)
                return NONE
            }
            if l.function != NONE { first = mir_types.COPY | self.part_value(p, part, 1, first, id) }
        }
        let behind = self.new_block()
        let to = if part == NONE { NONE } else { self.temp(p, part) }
        let of = self.function_number(mir_types.INNER | kernel)
        let joins = if part == NONE { NONE } else { self.function_number(mir_types.INNER | (kernel + 1)) }
        let at = self.made.extra.len().wrapping_to_u32()
        for number in [behind, joins, start, end, grain, first][..] { self.made.extra.push(number) }
        let _ = self.take_waiting(base)
        self.end(Op.ParFor, 0, to, of, at, id)
        self.begin(behind)
        if part == NONE { return self.unit(p) }
        mir_types.COPY | (if l.function == NONE { to } else { self.part_of(p, to, Step.Field, 1, node.ty) })
    }

    // `(has_value, value)`, what a part of a loop gives if a function joins the values.
    fn part_value(inout self, p: Program, ty: u32, has_value: u64, value: u32, node: u32) -> u32 {
        let base = self.waiting.len()
        self.waiting.push(self.constant(p, ConstKind.Bool, check_types.BOOL, has_value, 0))
        self.waiting.push(value)
        let list = self.take_waiting(base)
        let to = self.temp(p, ty)
        self.push(Op.Tuple, 0, to, list, NONE, node)
        to
    }

    fn compare(inout self, p: Program, op: Op, left: u32, right: u32, node: u32) -> u32 {
        let to = self.temp(p, check_types.BOOL)
        self.push(op, 0, to, left, right, node)
        mir_types.COPY | to
    }

    fn compute(inout self, p: Program, op: Op, left: u32, right: u32, ty: u32, node: u32) -> u32 {
        let to = self.temp(p, ty)
        self.push(op, 0, to, left, right, node)
        mir_types.COPY | to
    }

    // The program ends if `wrong` is true.
    fn stop_if(inout self, p: Program, wrong: u32, reason: u64, node: u32) {
        let (stops, goes_on) = (self.new_block(), self.new_block())
        self.end(Op.Switch, mir_types.COLD_TRUE, wrong, stops, goes_on, node)
        self.begin(stops)
        let why = self.constant(p, ConstKind.Reason, check_types.STR, reason, 0)
        self.end(Op.Stop, 0, why, NONE, NONE, node)
        self.begin(goes_on)
    }

    // How many parts of `size` elements there are. The last one can be shorter.
    fn count_chunks(inout self, p: Program, len: u32, size: u32, node: u32) -> u32 {
        let (zero, one) = (self.number(p, 0, check_types.USIZE), self.number(p, 1, check_types.USIZE))
        let is_zero = self.compare(p, Op.EqualTo, mir_types.COPY | size, zero, node)
        self.stop_if(p, is_zero, 0, node)
        let is_empty = self.compare(p, Op.EqualTo, mir_types.COPY | len, zero, node)
        let count = self.temp(p, check_types.USIZE)
        let (none, some, behind) = (self.new_block(), self.new_block(), self.new_block())
        self.end(Op.Switch, 0, is_empty, none, some, node)
        self.begin(none)
        self.push(Op.Use, 0, count, zero, NONE, node)
        self.jump(behind, node)
        self.begin(some)
        let sum = self.compute(p, Op.Add, mir_types.COPY | len, mir_types.COPY | size, check_types.USIZE, node)
        let last = self.compute(p, Op.Sub, sum, one, check_types.USIZE, node)
        self.push(Op.Div, 0, count, last, mir_types.COPY | size, node)
        self.jump(behind, node)
        self.begin(behind)
        mir_types.COPY | count
    }

    fn offset(inout self, p: Program, offsets: u32, index: u32) -> u32 {
        mir_types.COPY | self.part_of(p, offsets, Step.SureIndex, self.place(mir_types.number_of(index)).local, check_types.USIZE)
    }

    // The offsets go up to at most `len`. Gives how many parts there are between them.
    fn check_offsets(inout self, p: Program, len: u32, offsets: u32, node: u32) -> u32 {
        let (zero, one) = (self.number(p, 0, check_types.USIZE), self.number(p, 1, check_types.USIZE))
        let all = self.temp(p, check_types.USIZE)
        self.push(Op.Len, 0, all, offsets, NONE, node)
        let count = self.temp(p, check_types.USIZE)
        self.push(Op.Use, 0, count, zero, NONE, node)
        let (some, test, inside, last, behind) = (self.new_block(), self.new_block(), self.new_block(), self.new_block(), self.new_block())
        let is_empty = self.compare(p, Op.EqualTo, mir_types.COPY | all, zero, node)
        self.end(Op.Switch, 0, is_empty, behind, some, node)
        self.begin(some)
        self.push(Op.Sub, 0, count, mir_types.COPY | all, one, node)
        let at = self.temp(p, check_types.USIZE)
        self.push(Op.Use, 0, at, zero, NONE, node)
        self.jump(test, node)
        self.begin(test)
        let goes_on = self.compare(p, Op.Less, mir_types.COPY | at, mir_types.COPY | count, node)
        self.end(Op.Switch, 0, goes_on, inside, last, node)
        self.begin(inside)
        let next = self.compute(p, Op.Add, mir_types.COPY | at, one, check_types.USIZE, node)
        let falls = self.compare(p, Op.Greater, self.offset(p, offsets, mir_types.COPY | at), self.offset(p, offsets, next), node)
        self.stop_if(p, falls, 1, node)
        self.push(Op.Use, 0, at, next, NONE, node)
        self.jump(test, node)
        self.begin(last)
        let is_behind = self.compare(p, Op.Greater, self.offset(p, offsets, mir_types.COPY | count), mir_types.COPY | len, node)
        self.stop_if(p, is_behind, 2, node)
        self.jump(behind, node)
        self.begin(behind)
        mir_types.COPY | count
    }

    // A stride is a node of the kernel, with captures for its variables.
    fn stride_value(inout self, p: Program, f: File, b: Body, l: Loop, of: Body, id: u32) -> u32 {
        let node = of.node(id)
        match node.op {
            hir.Op.Local => {
                if node.a < l.count { return mir_types.COPY | self.place_of(p, f, b, b.number(l.captures + node.a)) }
                // One of the body that never changes.
                for made in of.nodes { if made.op == hir.Op.Let && made.a == node.a { return self.stride_value(p, f, b, l, of, made.b) } }
                self.no_stride(id)
            }
            hir.Op.Field => {
                let base = self.stride_value(p, f, b, l, of, node.a)
                if self.has_ended { NONE } else { mir_types.COPY | self.part_of(p, mir_types.number_of(base), Step.Field, node.b, node.ty) }
            }
            hir.Op.Checked => self.stride_value(p, f, b, l, of, node.a),
            hir.Op.Int => self.literal(p, f, of, id),
            hir.Op.Value => self.literal(p, f, of, id),
            _ => {
                let op = match node.op {
                    hir.Op.Cast => Op.WrappingCast,
                    hir.Op.WrappingCast => Op.WrappingCast,
                    hir.Op.TruncatedCast => Op.TruncatedCast,
                    hir.Op.Add => Op.Add,
                    hir.Op.Mul => Op.Mul,
                    hir.Op.Div => Op.Div,
                    hir.Op.Rem => Op.Rem,
                    _ => return self.no_stride(id),
                }
                let left = self.stride_value(p, f, b, l, of, node.a)
                let right = if node.op == hir.Op.Add || node.op == hir.Op.Mul || node.op == hir.Op.Div || node.op == hir.Op.Rem { self.stride_value(p, f, b, l, of, node.b) } else { NONE }
                if self.has_ended { return NONE }
                // Without iterations nothing may fail. With one, it fails there.
                let to = self.temp(p, node.ty)
                self.push(op, if op == Op.Add || op == Op.Mul { mir_types.WRAPS } else { 0u8 }, to, left, right, id)
                mir_types.COPY | to
            }
        }
    }

    fn no_stride(inout self, id: u32) -> u32 {
        self.fail(id)
        NONE
    }

    // The program ends if a number of the range times the stride does not fit. With a stride of zero or less, no index is the one of an iteration.
    fn check_stride(inout self, p: Program, start: u32, end: u32, may_be_negative: bool, stride: u32, node: u32) {
        if self.has_ended { return }
        let ty = self.type_of_value(stride)
        let is_same = self.type_of_value(end) == ty
        let (try_stride, try_end, wrong, behind) = (self.new_block(), self.new_block(), self.new_block(), self.new_block())
        let is_empty = self.compare(p, Op.GreaterEq, start, end, node)
        self.end(Op.Switch, 0, is_empty, behind, try_stride, node)
        self.begin(try_stride)
        let zero = self.number(p, 0, ty)
        let is_unused = self.compare(p, Op.LessEq, stride, zero, node)
        self.end(Op.Switch, 0, is_unused, behind, try_end, node)
        self.begin(try_end)
        let most = self.number(p, 0x7FFF_FFFF_FFFF_FFFF, ty)
        let largest = self.compute(p, Op.Div, most, stride, ty, node)
        let last = if is_same { end } else { self.compute(p, Op.WrappingCast, end, NONE, ty, node) }
        let fits = self.compare(p, Op.LessEq, last, largest, node)
        if may_be_negative && ty == check_types.I64 && is_same {
            let try_start = self.new_block()
            self.end(Op.Switch, mir_types.COLD_FALSE, fits, try_start, wrong, node)
            self.begin(try_start)
            let least = self.compute(p, Op.Sub, zero, largest, ty, node)
            let starts = self.compare(p, Op.GreaterEq, start, least, node)
            self.end(Op.Switch, mir_types.COLD_FALSE, starts, behind, wrong, node)
        } else {
            self.end(Op.Switch, mir_types.COLD_FALSE, fits, behind, wrong, node)
        }
        self.begin(wrong)
        let no = self.constant(p, ConstKind.Bool, check_types.BOOL, 0, 0)
        let at = self.made.extra.len().wrapping_to_u32()
        for number in [behind, NONE, NONE, 1, no][..] { self.made.extra.push(number) }
        self.end(Op.CallBuiltin, 0, NONE, names.ASSERT, at, node)
        self.begin(behind)
    }

    // The function that the threads run, out of the body `b` and what the function around it says. Gives the number of its parameters.
    pub fn kernel_function(inout self, p: Program, f: File, outer: Body, b: Body, of: Inner) -> u32 {
        let l = loop_of(outer, outer.node(of.node))
        let root = b.root()
        let is_range = l.kind == hir.RANGE
        let ty = if is_range { b.locals[checked l.count.to_usize()].ty } else { check_types.I64 }
        self.start_result(p, check_types.UNIT)
        let low = self.whole(self.local(p, ty, mir_types.IS_PARAM, NONE))
        let high = self.whole(self.local(p, ty, mir_types.IS_PARAM, NONE))
        for i in 0..l.count { self.param(p, b, i) }
        var (first, out, sum) = (NONE, NONE, NONE)
        if of.ty != NONE {
            first = self.whole(self.local(p, of.ty, mir_types.IS_PARAM, NONE))
            out = self.whole(self.local(p, of.ty, mir_types.IS_PARAM | mir_types.IS_INOUT | mir_types.IS_VAR, NONE))
            sum = self.whole(self.local(p, of.ty, mir_types.IS_VAR, NONE))
        }
        var count = NONE
        if !is_range { count = self.whole(self.local(p, ty, 0, NONE)) }
        // Where a list is, the index comes behind the test.
        for i in (if is_range { l.count } else { l.count + 1 })..b.params {
            let number = self.local(p, b.locals[checked i.to_usize()].ty, if b.locals[checked i.to_usize()].flags & hir.IS_VAR != 0 { mir_types.IS_VAR } else { 0 }, i)
            self.set_number(i, number)
        }
        if is_range { count = self.local_place(p, l.count) }
        self.make_locals(p, b, b.params, b.locals.len().wrapping_to_u32(), 0, b.nodes.len().wrapping_to_u32())
        // What an iteration gives.
        let held = if of.ty == NONE { NONE } else { self.whole(self.local(p, b.node(root).ty, mir_types.IS_VAR, NONE)) }
        self.start_code()
        if of.ty != NONE { self.start_sum(p, l, of.ty, first, sum, root) }
        let from = self.temp(p, ty)
        let to = self.temp(p, ty)
        self.push(Op.Use, 0, from, mir_types.COPY | low, NONE, root)
        self.push(Op.Use, 0, to, mir_types.COPY | high, NONE, root)
        self.push(Op.Use, 0, count, mir_types.COPY | from, NONE, root)
        let (test, inside, step, behind) = (self.new_block(), self.new_block(), self.new_block(), self.new_block())
        self.jump(test, root)
        self.begin(test)
        let goes_on = self.compare(p, Op.Less, mir_types.COPY | count, mir_types.COPY | to, root)
        self.end(Op.Switch, 0, goes_on, inside, behind, root)
        self.begin(inside)
        self.around.push(Around(behind: behind, next: step, base: self.cleanups.len()))
        if !is_range {
            let index = self.whole(self.local(p, check_types.USIZE, mir_types.IS_VAR, l.count))
            self.set_number(l.count, self.place(index).local)
            self.push(Op.Cast, 0, index, mir_types.COPY | count, NONE, root)
            if l.kind != hir.ELEMENTS { self.take_part(p, l, index, root) }
        }
        let value = self.block_value(p, f, b, root)
        if of.ty != NONE && !self.has_ended {
            // An index in the value is checked here, so this is where the program stops.
            let last = b.number(b.node(root).a)
            self.push(Op.Use, 0, held, value, NONE, if last == NONE { root } else { last })
            self.join_value(p, outer, l, sum, mir_types.COPY | held, root)
        }
        let _ = self.around.pop()
        self.jump(step, root)
        self.begin(step)
        let one = self.number(p, 1, ty)
        self.push(Op.Add, 0, count, mir_types.COPY | count, one, root)
        self.jump(test, root)
        self.begin(behind)
        if of.ty != NONE { self.push(Op.Use, 0, out, mir_types.COPY | sum, NONE, root) }
        self.set_result(self.unit(p), root)
        self.end(Op.Return, 0, NONE, NONE, NONE, root)
        2 + l.count + (if of.ty != NONE { 2 } else { 0 })
    }

    // Before the first iteration: what changes nothing. The first of equal values wins in `min` and `max`, so for these the first value may
    // take part more than once.
    fn start_sum(inout self, p: Program, l: Loop, ty: u32, first: u32, sum: u32, node: u32) {
        if l.function != NONE {
            let value = mir_types.COPY | self.part_of(p, first, Step.Field, 1, p.known.fields(ty)[checked 1])
            let made = self.part_value(p, ty, 0, value, node)
            return self.push(Op.Use, 0, sum, mir_types.COPY | made, NONE, node)
        }
        var value = mir_types.COPY | first
        if l.operator == PLUS || l.operator == TIMES {
            let is_float = ty == check_types.F32 || ty == check_types.F64
            // `0.0 + -0.0` is `0.0`.
            let bits = if l.operator == PLUS { 0x8000_0000_0000_0000u64 } else { 0x3FF0_0000_0000_0000u64 }
            value = if is_float { self.constant(p, ConstKind.Float, ty, bits, 0) } else { self.number(p, l.operator.to_u64(), ty) }
        }
        self.push(Op.Use, 0, sum, value, NONE, node)
    }

    // The elements of this iteration of `chunks_mut` or `split_at_offsets_mut`.
    fn take_part(inout self, p: Program, l: Loop, index: u32, node: u32) {
        let (list, size, part) = (self.local_place(p, l.list), self.local_place(p, l.list + 1), self.local_place(p, l.count + 1))
        var (start, count) = (NONE, NONE)
        if l.kind == hir.CHUNKS {
            start = self.compute(p, Op.Mul, mir_types.COPY | index, mir_types.COPY | size, check_types.USIZE, node)
            let len = self.temp(p, check_types.USIZE)
            self.push(Op.Len, 0, len, list, NONE, node)
            let rest = self.compute(p, Op.Sub, mir_types.COPY | len, start, check_types.USIZE, node)
            let most = self.temp(p, check_types.USIZE)
            self.push(Op.Use, 0, most, mir_types.COPY | size, NONE, node)
            let is_last = self.compare(p, Op.Less, rest, mir_types.COPY | size, node)
            let (short, behind) = (self.new_block(), self.new_block())
            self.end(Op.Switch, 0, is_last, short, behind, node)
            self.begin(short)
            self.push(Op.Use, 0, most, rest, NONE, node)
            self.jump(behind, node)
            self.begin(behind)
            count = mir_types.COPY | most
        } else {
            let one = self.number(p, 1, check_types.USIZE)
            let next = self.compute(p, Op.Add, mir_types.COPY | index, one, check_types.USIZE, node)
            start = self.read_now(p, self.offset(p, size, mir_types.COPY | index), node)
            let end = self.read_now(p, self.offset(p, size, next), node)
            count = self.compute(p, Op.Sub, end, start, check_types.USIZE, node)
        }
        // In two steps, so that the length of the part is a number that is there.
        let rest = self.temp(p, self.type_of(part))
        self.cut(rest, list, start, NONE, node)
        self.cut(part, rest, NONE, count, node)
    }

    fn cut(inout self, to: u32, of: u32, start: u32, end: u32, node: u32) {
        let at = self.made.extra.len().wrapping_to_u32()
        self.made.extra.push(start)
        self.made.extra.push(end)
        self.push(Op.Slice, mir_types.IS_SURE, to, mir_types.COPY | of, at, node)
    }

    // Adds a value to `sum`, or joins them with the function of the `reduce`. Then `sum` also says if it has a value.
    fn join_value(inout self, p: Program, b: Body, l: Loop, sum: u32, value: u32, node: u32) {
        if l.function == NONE && (l.operator == PLUS || l.operator == TIMES) {
            return self.push(if l.operator == PLUS { Op.Add } else { Op.Mul }, 0, sum, mir_types.COPY | sum, value, node)
        }
        let (first, second, behind) = (self.new_block(), self.new_block(), self.new_block())
        if l.function == NONE {
            let is_better = self.compare(p, if l.operator == MIN { Op.Less } else { Op.Greater }, value, mir_types.COPY | sum, node)
            self.end(Op.Switch, 0, is_better, first, behind, node)
            self.begin(first)
            self.push(Op.Use, 0, sum, value, NONE, node)
            self.jump(behind, node)
            return self.begin(behind)
        }
        let ty = b.node(l.function).ty
        let has_value = self.part_of(p, sum, Step.Field, 0, check_types.BOOL)
        let before = self.part_of(p, sum, Step.Field, 1, self.type_of_value(value))
        self.end(Op.Switch, 0, mir_types.COPY | has_value, second, first, node)
        self.begin(first)
        self.push(Op.Use, 0, before, value, NONE, node)
        let yes = self.constant(p, ConstKind.Bool, check_types.BOOL, 1, 0)
        self.push(Op.Use, 0, has_value, yes, NONE, node)
        self.jump(behind, node)
        self.begin(second)
        let base = self.waiting.len()
        if p.kind(ty) == Kind.Closure {
            // It took nothing.
            let nothing = self.take_waiting(base)
            let closure = self.temp(p, ty)
            self.push(Op.Make, 0, closure, nothing, NONE, node)
            self.waiting.push(mir_types.INOUT | closure)
        }
        self.waiting.push(mir_types.COPY | before)
        self.waiting.push(value)
        let of = self.function_number(ty)
        let to = self.temp(p, self.type_of_value(value))
        let returns = self.new_block()
        let at = self.made.extra.len().wrapping_to_u32()
        self.made.extra.push(returns)
        let _ = self.take_waiting(base)
        self.end(Op.Call, 0, to, of, at, node)
        self.begin(returns)
        self.push(Op.Use, 0, before, mir_types.COPY | to, NONE, node)
        self.jump(behind, node)
        self.begin(behind)
    }

    // The function that joins the result of a part of the loop with that of the next one.
    pub fn join_function(inout self, p: Program, b: Body, of: Inner) -> u32 {
        let l = loop_of(b, b.node(of.node))
        self.start_result(p, check_types.UNIT)
        let sum = self.whole(self.local(p, of.ty, mir_types.IS_PARAM | mir_types.IS_INOUT | mir_types.IS_VAR, NONE))
        let next = self.whole(self.local(p, of.ty, mir_types.IS_PARAM, NONE))
        self.start_code()
        if l.function == NONE { self.join_value(p, b, l, sum, mir_types.COPY | next, of.node) } else {
            let (joins, behind) = (self.new_block(), self.new_block())
            let has_value = self.part_of(p, next, Step.Field, 0, check_types.BOOL)
            self.end(Op.Switch, 0, mir_types.COPY | has_value, joins, behind, of.node)
            self.begin(joins)
            let value = self.part_of(p, next, Step.Field, 1, p.known.fields(of.ty)[checked 1])
            self.join_value(p, b, l, sum, mir_types.COPY | value, of.node)
            self.jump(behind, of.node)
            self.begin(behind)
        }
        self.set_result(self.unit(p), of.node)
        self.end(Op.Return, 0, NONE, NONE, NONE, of.node)
        2
    }
}
