// `Simd` and `Mask`: their functions, methods and operators.
//
// All functions and methods are one kind of node, `Lanes`: the backend has an instruction or two for each, and none of them can be
// declared in std. What is wrong with one is a `Wrong.Lanes`, whose number says what, for `lane_reports.ks`.

use base.names
use check.body.check_bodies
use check.body.check_calls.Mark
use check.body.check_calls.Named
use check.body.check_bodies.Checker
use check.body.check_exprs
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir.Op
use check.diag.lane_reports
use check.body.methods.Written
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files.File
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

// A call. `ty` is that of the `Simd` or `Mask`, which has `len` lanes of type `of`.
@derive(Copy)
type LaneCall {
    c: Written,
    at: tree.Node,
    ty: u32,
    of: u32,
    len: u32,
}

// How many arguments it takes. That of `from` and `shuffle` is the number of lanes.
pub fn count_of(name: u32, len: u32) -> u32 {
    if name == names.FROM || name == names.SHUFFLE { return len }
    if (name >= names.LOAD && name <= names.STORE_UNCHECKED) || name == names.SET_METHOD || name == names.MUL_ADD || name == names.SELECT { return 2 }
    let takes_one = name == names.SPLAT || name == names.GET || name == names.MIN || name == names.MAX || name == names.MIN_FAST || name == names.MAX_FAST
    if takes_one || name == names.TABLE_LOOKUP_16 || name == names.TABLE_LOOKUP_16_FAST { 1 } else { 0 }
}

fn is_function(name: u32) -> bool {
    name == names.SPLAT || name == names.FROM || name == names.LOAD || name == names.LOAD_UNCHECKED
}

fn is_method(name: u32, is_mask: bool) -> bool {
    if is_mask { return name == names.ANY || name == names.ALL || name == names.TO_BITMASK || name == names.SELECT }
    if name >= names.STORE && name < names.TO_BITMASK { return true }
    name == names.GET || name == names.SET_METHOD || name == names.MIN || name == names.MAX || name == names.SQRT || name == names.SUM
}

// What is wrong with the lanes for this method, or 0.
fn unfit(name: u32, of: u32, len: u32) -> u32 {
    if name == names.MIN_FAST || name == names.MAX_FAST { return if check_types.is_float(of) { 0 } else { lane_reports.ONLY_FAST } }
    if name == names.APPROX_RECIP || name == names.APPROX_RECIP_SQRT { return if of == check_types.F64 { 0 } else { lane_reports.NEEDS_F64 } }
    if name == names.SQRT || name == names.FLOOR || name == names.CEIL || name == names.ROUND || name == names.MUL_ADD {
        return if check_types.is_float(of) { 0 } else { lane_reports.NEEDS_FLOAT }
    }
    if name == names.TABLE_LOOKUP_16 || name == names.TABLE_LOOKUP_16_FAST { return if of == check_types.U8 && (len == 16 || len == 32) { 0 } else { lane_reports.NEEDS_BYTES } }
    0
}

impl Checker {
    // `Simd[T, N].f(..)`
    pub fn lane_function(inout self, inout h: Heads, s: Sources, f: File, c: Written, named: Named) -> Result[u32, Fail] {
        let ty = h.built_in(s, f, self.place(), c.id, named.name, named.from, named.count)?
        let call = self.lane_call(h, f, c, ty)?
        self.check_no_inout(f, c.from, c.count)?
        if !is_function(c.name) { return Err(self.lane_error(call, lane_reports.NO_FUNCTION, call.at, check_types.ERROR)) }
        if c.name == names.LOAD_UNCHECKED && self.flags & check_bodies.IN_UNSAFE == 0 { return Err(self.lane_error(call, lane_reports.UNSAFE, call.at, check_types.ERROR)) }
        self.check_lane_count(call)?
        let base = self.waiting.len()
        if c.name == names.LOAD || c.name == names.LOAD_UNCHECKED {
            let source = self.lane_arg(&h, s, f, call, 0, NONE)?
            let from = self.element(h, source)
            if from != call.of { return Err(self.lane_error(call, if from == NONE { lane_reports.NO_SOURCE } else { lane_reports.OTHER_ELEMENTS }, self.arg_at(f, c, 0), if from == NONE { self.ty(source) } else { from })) }
            self.waiting.push(source)
            let index = self.lane_index(&h, s, f, call)?
            self.waiting.push(index)
        } else {
            for i in 0..c.count {
                let made = self.typed_lane(&h, s, f, call, i, call.of)?
                self.waiting.push(made)
            }
        }
        self.end_lanes(f, call, base, List.new(), ty)
    }

    // A method of the value `on`.
    pub fn lane_method(inout self, inout h: Heads, s: Sources, f: File, c: Written, on: u32) -> Result[u32, Fail] {
        let ty = self.ty(on)
        let call = self.lane_call(h, f, c, ty)?
        let is_mask = h.pool.item(ty).kind == Kind.Mask
        let is_store = !is_mask && (c.name == names.STORE || c.name == names.STORE_UNCHECKED)
        if !is_method(c.name, is_mask) { return Err(self.lane_error(call, lane_reports.NO_METHOD, call.at, check_types.ERROR)) }
        if !is_store { self.check_no_inout(f, c.from, c.count)? }
        if c.name == names.STORE_UNCHECKED && self.flags & check_bodies.IN_UNSAFE == 0 { return Err(self.lane_error(call, lane_reports.UNSAFE, call.at, check_types.ERROR)) }
        let unfit = unfit(c.name, call.of, call.len)
        if unfit != 0 { return Err(self.lane_error(call, unfit, call.at, check_types.ERROR)) }
        self.check_lane_count(call)?
        let base = self.waiting.len()
        self.waiting.push(on)
        var numbers = List[u32].new()
        var result = ty
        if is_store {
            self.store_args(&h, s, f, call)?
            result = check_types.UNIT
        } else if is_mask {
            if c.name == names.SELECT {
                result = h.pool.sized(Kind.Simd, call.of, h.pool.item(ty).b)
                self.two_lanes(&h, s, f, call, result)?
            } else {
                result = if c.name == names.TO_BITMASK { check_types.U64 } else { check_types.BOOL }
            }
        } else if c.name == names.GET {
            numbers.push(self.lane_number(&h, s, f, call, 0)?)
            result = call.of
        } else if c.name == names.SET_METHOD {
            numbers.push(self.lane_number(&h, s, f, call, 0)?)
            let made = self.typed_lane(&h, s, f, call, 1, call.of)?
            self.waiting.push(made)
        } else if c.name == names.SHUFFLE {
            for i in 0..c.count { numbers.push(self.lane_number(&h, s, f, call, i)?) }
        } else if c.name == names.MUL_ADD {
            self.two_lanes(&h, s, f, call, ty)?
        } else if c.count == 1 {
            let made = self.typed_lane(&h, s, f, call, 0, ty)?
            self.waiting.push(made)
        } else if c.name == names.SUM || c.name == names.PRODUCT || c.name == names.REDUCE_MIN || c.name == names.REDUCE_MAX {
            result = call.of
        }
        self.end_lanes(f, call, base, move numbers, result)
    }

    fn lane_call(self, h: Heads, f: File, c: Written, ty: u32) -> Result[LaneCall, Fail] {
        if h.has_param(ty) { return Err(Fail.Open) }
        let item = h.pool.item(ty)
        Ok(LaneCall(c: c.clone(), at: self.node(f, c.id), ty: ty, of: item.a, len: h.pool.int_bits(h.pool.item(item.b)).wrapping_to_u32()))
    }

    fn lane_error(inout self, call: LaneCall, text: u32, at: tree.Node, found: u32) -> Fail {
        var e = BodyError.new(Wrong.Lanes, at.first, at.last)
        e.number = text
        e.name = call.c.name
        e.ty = call.ty
        e.ty2 = found
        e.other = call.c.count
        self.fail(e)
    }

    fn check_lane_count(inout self, call: LaneCall) -> Result[(), Fail] {
        if call.c.count == count_of(call.c.name, call.len) { Ok(()) } else { Err(self.lane_error(call, lane_reports.COUNT, call.at, check_types.ERROR)) }
    }

    fn arg_at(self, f: File, c: Written, i: u32) -> tree.Node {
        self.node(f, f.tree.number(self.part, c.from + i))
    }

    // Argument `i` without its `checked`, about which `end_lanes` decides.
    fn lane_arg(inout self, inout h: Heads, s: Sources, f: File, call: LaneCall, i: u32, want: u32) -> Result[u32, Fail] {
        self.expr(&h, s, f, self.unmarked(f, call.c, i), want)
    }

    fn unmarked(self, f: File, c: Written, i: u32) -> u32 {
        let g = self.given(f, f.tree.number(self.part, c.from + i))
        let written = self.node(f, g.value)
        if written.kind == NodeKind.Checked { written.a } else { g.value }
    }

    fn typed_lane(inout self, inout h: Heads, s: Sources, f: File, call: LaneCall, i: u32, want: u32) -> Result[u32, Fail] {
        let made = self.lane_arg(&h, s, f, call, i, want)?
        if self.ty(made) != want { return Err(self.lane_error(call, lane_reports.OTHER_TYPE, self.arg_at(f, call.c, i), self.ty(made))) }
        Ok(made)
    }

    // Both arguments, about which there is one error.
    fn two_lanes(inout self, inout h: Heads, s: Sources, f: File, call: LaneCall, want: u32) -> Result[(), Fail] {
        let a = self.lane_arg(&h, s, f, call, 0, want)?
        let b = self.lane_arg(&h, s, f, call, 1, want)?
        if self.ty(a) != want || self.ty(b) != want { return Err(self.lane_error(call, lane_reports.NOT_TWO, call.at, want)) }
        self.waiting.push(a)
        self.waiting.push(b)
        Ok(())
    }

    // The index of a load or store, in front of which `checked` may stand.
    fn lane_index(inout self, inout h: Heads, s: Sources, f: File, call: LaneCall) -> Result[u32, Fail] {
        let made = self.lane_arg(&h, s, f, call, 1, check_types.USIZE)?
        if self.ty(made) != check_types.USIZE { return Err(self.lane_error(call, lane_reports.INDEX_TYPE, self.arg_at(f, call.c, 1), self.ty(made))) }
        let is_marked = self.node(f, self.given(f, f.tree.number(self.part, call.c.from + 1)).value).kind == NodeKind.Checked
        if !is_marked || call.c.name == names.LOAD_UNCHECKED || call.c.name == names.STORE_UNCHECKED { return Ok(made) }
        let inner = self.body.node(made)
        Ok(self.add(Op.Checked, made, 0, inner.ty, tree.Node(kind: NodeKind.Checked, first: inner.first, last: inner.last, a: 0, b: 0)))
    }

    // `&place, index`
    fn store_args(inout self, inout h: Heads, s: Sources, f: File, call: LaneCall) -> Result[(), Fail] {
        let at = self.arg_at(f, call.c, 0)
        let g = self.given(f, f.tree.number(self.part, call.c.from))
        if g.mark != Mark.Inout { return Err(self.lane_error(call, lane_reports.NO_MARK, at, check_types.ERROR)) }
        self.check_no_inout(f, call.c.from + 1, 1)?
        let place = self.place_of(&h, s, f, g.value)?
        self.check_may_change(h, s, f, place, g.value, at)?
        let ty = self.ty(place)
        let to = if h.pool.item(ty).kind == Kind.Slice { NONE } else { self.element(h, place) }
        if to != call.of { return Err(self.lane_error(call, if to == NONE { lane_reports.NO_TARGET } else { lane_reports.OTHER_ELEMENTS }, at, if to == NONE { ty } else { to })) }
        self.waiting.push(self.add(Op.Inout, place, 0, ty, at))
        let index = self.lane_index(&h, s, f, call)?
        self.waiting.push(index)
        Ok(())
    }

    // The number of a lane, which is known before the program runs.
    fn lane_number(inout self, inout h: Heads, s: Sources, f: File, call: LaneCall, i: u32) -> Result[u32, Fail] {
        let id = self.unmarked(f, call.c, i)
        let at = self.node(f, id)
        var value = 0u128
        if at.kind == NodeKind.Int {
            value = self.int_lit(f, at.last).value
            if value >> 64u128 != 0 { return Err(self.lane_error(call, lane_reports.LARGE_LANE, at, h.pool.int(check_types.U128, value))) }
        } else {
            var quiet = self.place()
            quiet.is_shown = false
            let count = h.error_count()
            let found = h.evaluate(s, quiet, id, check_types.USIZE)
            h.hide_from(count, self.body.row)
            match found {
                Ok((_, number)) => match h.as_length(number) {
                    Some(length) => { value = h.pool.int_bits(h.pool.item(length)) }
                    None => return Err(self.lane_error(call, lane_reports.NEGATIVE_LANE, at, check_types.ERROR)),
                },
                Err(Fail.Open) => return Err(Fail.Open),
                Err(_) => return Err(self.lane_error(call, lane_reports.UNKNOWN_LANE, at, check_types.ERROR)),
            }
        }
        if value >= call.len.to_u128() { return Err(self.lane_error(call, lane_reports.NO_LANE, at, h.pool.int(check_types.USIZE, value))) }
        Ok(value.wrapping_to_u32())
    }

    // The node, whose arguments wait from `base` on.
    fn end_lanes(inout self, f: File, call: LaneCall, base: usize, move numbers: List[u32], ty: u32) -> Result[u32, Fail] {
        for i in 0..call.c.count {
            let written = self.node(f, self.given(f, f.tree.number(self.part, call.c.from + i)).value)
            if written.kind == NodeKind.Checked && !(i == 1 && (call.c.name == names.LOAD || call.c.name == names.STORE)) { return Err(self.wrong(Wrong.UselessChecked, written)) }
        }
        if call.c.types > 0 { return Err(self.wrong_name(Wrong.NoTypeArgs, call.at, call.c.name)) }
        let start = self.end_list(base)
        self.body.extra.push(numbers.len().wrapping_to_u32())
        for number in numbers { self.body.extra.push(number) }
        Ok(self.add(Op.Lanes, call.c.name, start, ty, call.at))
    }

    // An operator with one side. For this and the next one there is no trait: the lanes are numbers.
    pub fn lane_unary(inout self, h: Heads, node: tree.Node, made: u32) -> Result[u32, Fail] {
        let ty = self.ty(made)
        let item = h.pool.item(ty)
        let is_neg = node.kind == NodeKind.Neg
        let fits = if item.kind == Kind.Mask { !is_neg } else if is_neg { check_types.is_float(item.a) || check_types.is_signed(item.a) } else { check_exprs.is_int(item.a) }
        if fits { return Ok(self.add(if is_neg { Op.Neg } else { Op.Not }, made, 0, ty, node)) }
        var e = BodyError.new(Wrong.Lanes, node.first, node.last)
        e.number = if is_neg { lane_reports.NO_NEG } else { lane_reports.NO_NOT }
        e.ty = ty
        Err(self.fail(e))
    }

    // `op` is the number of the operator in `reports.OPERATORS`.
    pub fn lane_binary(inout self, inout h: Heads, made: Op, op: usize, l: u32, r: u32, node: tree.Node) -> Result[u32, Fail] {
        let (ty, other) = (self.ty(l), self.ty(r))
        let item = h.pool.item(ty)
        let is_mask = item.kind == Kind.Mask
        var e = BodyError.new(Wrong.Lanes, node.first, node.last)
        e.ty = ty
        e.ty2 = other
        e.other = op.wrapping_to_u32()
        if !is_mask && (op == 8 || op == 9) {
            e.number = if !check_exprs.is_int(item.a) { lane_reports.SHIFTS_NO_INT } else { lane_reports.SHIFT_BY }
            return if check_exprs.is_int(item.a) && (other == ty || check_exprs.is_int(other)) { Ok(self.add(made, l, r, ty, node)) } else { Err(self.fail(e)) }
        }
        e.number = lane_reports.OPERANDS
        if ty != other { return Err(self.fail(e)) }
        let is_bitwise = op >= 5 && op < 8
        let compares = op >= 10 && op < 16
        let fits = if is_mask { is_bitwise || op == 10 || op == 11 } else { op < 3 || compares || (op == 3 && check_types.is_float(item.a)) || (is_bitwise && check_exprs.is_int(item.a)) }
        e.number = lane_reports.NO_OPERATOR
        if !fits { return Err(self.fail(e)) }
        Ok(self.add(made, l, r, if compares && !is_mask { h.pool.sized(Kind.Mask, item.a, item.b) } else { ty }, node))
    }
}
