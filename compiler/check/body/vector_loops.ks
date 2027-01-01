// `vector for i in a..b`: a loop whose body runs for several `i` at once, one in each lane.
//
// It is checked like a loop over a range. Then a walk over the nodes of its body makes sure that lanes can run them: every value is a
// number or `bool`, every store goes to `xs[i + offset]`, and no lane reads what another one writes. The first walk only collects where
// the body writes, the second one compares the reads with that. If something is wrong there is an error, never a slower loop.

use base.names
use check.body.check_bodies.Checker
use check.body.check_exprs
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir
use check.body.hir.Op
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.ty.check_types
use parse.files.File
use parse.tree
use parse.tree.NONE

// The numbers of lanes that a loop can have, and the one of a loop that does not say it. No other place knows them, but for the text of the error.
comptime let WIDTHS: Array[u128, 4] = [2, 4, 8, 16]
comptime let USUAL_WIDTH: u128 = 4

// What is wrong, as the number of a text below.
comptime let WIDTH: u32 = 0
comptime let BOUND: u32 = 1
comptime let BOUNDS: u32 = 2
comptime let PLACE_RESULT: u32 = 3
comptime let LOCAL: u32 = 4
comptime let OUTER: u32 = 5
comptime let NOT_NUMERIC: u32 = 6
comptime let DIVERGENT: u32 = 7
comptime let STORE_IN: u32 = 8
comptime let STORE_OF: u32 = 9
comptime let STORE_INDEX: u32 = 10
comptime let INNER_INDEX: u32 = 11
comptime let WRITES_APART: u32 = 12
comptime let OTHER_TARGET: u32 = 13
comptime let INNER_BOUNDS: u32 = 14
comptime let ENDLESS: u32 = 15
comptime let DEFERS: u32 = 16
comptime let ITERATOR: u32 = 17
comptime let OTHER_LIST: u32 = 18
comptime let CALLS: u32 = 19
comptime let VARIABLE: u32 = 20
comptime let LOAD_IN: u32 = 21
comptime let LOAD_OF: u32 = 22
comptime let READS_APART: u32 = 23
comptime let READS_ONE: u32 = 24
comptime let READS_OTHER: u32 = 25
comptime let GATHERS: u32 = 26
comptime let PARTS: u32 = 27
comptime let CASTS: u32 = 28
comptime let IF_TYPE: u32 = 29
comptime let RETURNS: u32 = 30
comptime let JUMPS: u32 = 31
comptime let NESTED: u32 = 32
comptime let OTHER: u32 = 33

// `%n` and `%o` are the names `name` and `other`, `%t` is `ty`.
pub comptime let TEXTS: Array[Str, 34] = [
    "width must be 2, 4, 8, or 16, found `%t`",
    "range bounds must be `usize` or `i64`, found `%t`",
    "range bounds must both have type `%t`",
    "does not support place results (`%n` returns `%t`); read the value before the loop",
    "cannot vectorize local `%n` of non-primitive type `%t`",
    "cannot write to outer variable `%n` (loop-carried dependency)",
    "compound assignment requires numeric type",
    "cannot store to memory inside divergent `if`/`while` (assign to a local and store after)",
    "cannot store into unsupported container `%n`",
    "cannot vectorize stores of non-primitive element type `%t`",
    "requires unit-stride index (`%o` or `base + %o`) on store to `%n`",
    "cannot store to `%n` at an index with the inner loop variable `%o`: lanes would write the same element in another order",
    "has loop-carried dependency on `%n` (writes at different unit-stride offsets)",
    "only supports assignments to inner locals or unit-stride array/slice/list elements",
    "inner `for` loop bounds must be uniform (use `while` for lane-divergent loops)",
    "does not support unbounded `loop` (use `while` with a lane condition)",
    "does not support `defer`/`errdefer`",
    "does not support iterator loops inside vector body",
    "needs the same container in all lanes: the place in front of the last index on `%n` is another one in each",
    "cannot call non-vectorizable functions (only `sqrt` and primitive casts are allowed)",
    "cannot use non-primitive variable `%n` of type `%t`",
    "cannot index unsupported container `%n`",
    "cannot load non-primitive element type `%t`",
    "has loop-carried dependency on `%n` (read and write at different unit-stride offsets)",
    "has loop-carried dependency on `%n` (read at uniform index while written)",
    "has loop-carried dependency on `%n` (read at non-matching index)",
    "requires unit-stride or uniform index on `%n` (gather/indirect indexing is not supported)",
    "does not support struct/tuple field projections inside vector body",
    "only supports primitive numeric/bool casts",
    "`if` expression must return unit or a primitive type",
    "does not support `return` inside vector loop",
    "does not support `break`/`continue` (use `while` condition for lane exit)",
    "cannot contain nested `par for` or `vector for`",
    "contains an expression that cannot be vectorized",
]

// Where in a container a lane reads or writes: at `i + node`, or at `i - node`. About a node with the variable of an inner loop nothing
// can be said.
@derive(Copy)
type Offset {
    node: u32, // `NONE` for `i` alone
    is_minus: bool,
    is_known: bool,
}

// How an index depends on `i`.
enum Pattern {
    Uniform, // the same in all lanes
    Unit(Offset),
    Unsupported,
}

type VectorLoop {
    // The variable of the loop. All locals from there on are in the body, and another value in each lane, except for `uniform`.
    first: u32,
    // The variables of the inner loops around the node.
    uniform: List[u32],
    // The container, as the local in which it is, and where it is written.
    written: List[(u32, Offset)],
    collects: bool,
    // The values of the numbers in the body, by their nodes.
    numbers: Map[u32, u64],
    // The value of each variable with `IS_SAME`, and of each with `IS_STRIDE`.
    same: Map[u32, u32],
    strides: Map[u32, u32],
}

// The types that a lane can have.
pub comptime let LANE_TYPES: Array[u32, 10] = [check_types.F64, check_types.F32, check_types.I64, check_types.I32, check_types.U64, check_types.U32, check_types.U8, check_types.USIZE, check_types.ISIZE, check_types.BOOL]

fn is_lane(ty: u32) -> bool {
    LANE_TYPES[..].contains(ty)
}

impl VectorLoop {
    fn varies(self, local: u32) -> bool {
        local >= self.first && !self.uniform.contains(local) && !self.same.contains_key(local)
    }

    // What a variable is a name for, or `NONE` if it is no index.
    fn named(self, local: u32) -> u32 {
        match self.same.get(local) {
            Some(value) => value,
            None => self.strides.get(local).unwrap_or(NONE),
        }
    }

    fn has_written(self, root: u32) -> bool {
        self.written.iter().any(fn(w) => w.0 == root)
    }
}

impl Checker {
    pub fn vector_for(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node) -> Result[u32, Fail] {
        let at = f.tree.number(self.part, node.b + 3)
        let width = if at == NONE { USUAL_WIDTH } else { self.int_lit(f, at).value }
        if !WIDTHS[..].contains(width) { return Err(self.no_lanes(WIDTH, node, names.NO_NAME, h.pool.int(check_types.U128, width))) }
        let name = f.tree.number(self.part, node.b)
        self.check_variable(node, name)?
        let (from, to) = (f.tree.number(self.part, node.b + 1), f.tree.number(self.part, node.b + 2))
        let (start, end) = self.range_bounds(&h, s, f, name, from, to, to + 1, node.a)?
        let ty = self.ty(start)
        if ty != check_types.USIZE && ty != check_types.I64 { return Err(self.no_lanes(BOUND, node, names.NO_NAME, ty)) }
        if self.ty(end) != ty { return Err(self.no_lanes(BOUNDS, node, names.NO_NAME, ty)) }
        let scope = self.scope()
        let nodes = self.body.nodes.len()
        let first = self.add_local(name, ty, 0)
        let body = self.loop_body(&h, s, f, node.a)?.0
        self.leave(scope)
        self.check_place_results(h, nodes, self.node(f, node.a))?
        var v = VectorLoop(first: first, uniform: List.new(), written: List.new(), collects: true, numbers: Map.new(), same: Map.new(), strides: Map.new())
        for i in nodes..self.body.nodes.len() {
            let node = self.body.nodes[i]
            if (node.op != Op.Int && node.op != Op.Value) || (node.ty != check_types.USIZE && node.ty != check_types.I64) { continue }
            match self.int_value(h, f, i.wrapping_to_u32()) {
                Some(value) => { let _ = v.numbers.insert(i.wrapping_to_u32(), value.wrapping_to_u64()) }
                None => {}
            }
        }
        self.vector_block(h, &v, body, false)?
        v.collects = false
        self.vector_block(h, &v, body, false)?
        let list = self.push_extra(first)
        self.body.extra.push(start)
        self.body.extra.push(end)
        self.body.extra.push(width.wrapping_to_u32())
        Ok(self.add(Op.VectorFor, body, list, check_types.UNIT, node))
    }

    // A call that returns a place would run for each lane.
    fn check_place_results(inout self, h: Heads, from: usize, at: tree.Node) -> Result[(), Fail] {
        for i in from..self.body.nodes.len() {
            let node = self.body.nodes[i]
            if node.op != Op.Deref || self.op(node.a) != Op.Call { continue }
            let call = self.body.node(node.a)
            return Err(self.no_lanes(PLACE_RESULT, at, h.decls.rows[checked h.pool.item(call.a).row()].name, call.ty))
        }
        Ok(())
    }

    fn no_lanes(inout self, text: u32, at: tree.Node, name: u32, ty: u32) -> Fail {
        self.no_lanes_for(text, at.first, at.last, name, names.NO_NAME, ty)
    }

    fn no_lanes_for(inout self, text: u32, first: u32, last: u32, name: u32, other: u32, ty: u32) -> Fail {
        var e = BodyError.new(Wrong.VectorLoop, first, last)
        e.number = text
        e.name = name
        e.other = other
        e.ty = ty
        self.fail(e)
    }

    // An error at a node. The name is that of the local `local`.
    fn vector_error(inout self, text: u32, id: u32, local: u32, ty: u32) -> Result[(), Fail] {
        let at = self.body.node(id)
        Err(self.no_lanes_for(text, at.first, at.last, self.local_name(local), names.NO_NAME, ty))
    }

    fn local_name(self, local: u32) -> u32 {
        if local == NONE { names.NO_NAME } else { self.body.locals[checked local.to_usize()].name }
    }

    // The local that a place is in, or `NONE`.
    fn vector_root(self, place: u32) -> u32 {
        let node = self.body.node(place)
        match node.op {
            Op.Local => node.a,
            Op.Field => self.vector_root(node.a),
            Op.Index => self.vector_root(node.a),
            Op.Deref => self.vector_root(node.a),
            _ => NONE,
        }
    }

    // `is_divergent` is whether only some of the lanes run it.
    fn vector_block(inout self, h: Heads, inout v: VectorLoop, id: u32, is_divergent: bool) -> Result[(), Fail] {
        let node = self.body.node(id)
        let tail = self.body.number(node.a)
        for i in 0..self.body.number(node.a + 1) { self.vector_node(h, &v, self.body.number(node.a + 2 + i), is_divergent)? }
        if tail == NONE { Ok(()) } else { self.vector_node(h, &v, tail, is_divergent) }
    }

    // A statement or an expression.
    fn vector_node(inout self, h: Heads, inout v: VectorLoop, id: u32, is_divergent: bool) -> Result[(), Fail] {
        let node = self.body.node(id)
        if hir.is_assign(node.op) { return self.vector_assign(h, &v, node, is_divergent) }
        if hir.is_binary(node.op) {
            self.vector_node(h, &v, node.a, is_divergent)?
            return self.vector_node(h, &v, node.b, is_divergent)
        }
        match node.op {
            Op.Let => {
                let ty = self.body.locals[checked node.a.to_usize()].ty
                // A table that is known before the program runs.
                if self.local_name(node.a) == names.NO_NAME && !is_lane(ty) { return self.vector_error(OTHER, node.b, NONE, check_types.ERROR) }
                if !is_lane(ty) { return self.vector_error(LOCAL, node.b, node.a, ty) }
                self.vector_node(h, &v, node.b, is_divergent)?
                if v.collects && (!is_divergent || self.can_run(node.b)) { self.note_index(&v, node) }
                Ok(())
            }
            Op.For => {
                let (local, start, end) = (self.body.number(node.b), self.body.number(node.b + 1), self.body.number(node.b + 2))
                if self.uses(v, start, NONE) || self.uses(v, end, NONE) { return self.vector_error(INNER_BOUNDS, start, NONE, check_types.ERROR) }
                self.vector_node(h, &v, start, is_divergent)?
                self.vector_node(h, &v, end, is_divergent)?
                v.uniform.push(local)
                let made = self.vector_block(h, &v, node.a, is_divergent)
                let _ = v.uniform.pop()
                made
            }
            Op.While => {
                self.vector_node(h, &v, node.a, true)?
                self.vector_block(h, &v, node.b, true)
            }
            Op.Loop => self.vector_error(ENDLESS, id, NONE, check_types.ERROR),
            Op.Defer => self.vector_error(DEFERS, id, NONE, check_types.ERROR),
            Op.ErrDefer => self.vector_error(DEFERS, id, NONE, check_types.ERROR),
            Op.Lend => self.vector_error(ITERATOR, node.b, NONE, check_types.ERROR),
            Op.HoldLen => Ok(()),
            Op.HoldElements => Ok(()),
            Op.HoldOthers => Ok(()),
            Op.Int => Ok(()),
            Op.Float => Ok(()),
            Op.Bool => Ok(()),
            Op.Unit => Ok(()),
            Op.Value => if is_lane(node.ty) { Ok(()) } else { self.vector_error(OTHER, id, NONE, check_types.ERROR) },
            Op.Local => if is_lane(node.ty) { Ok(()) } else { self.vector_error(VARIABLE, id, node.a, node.ty) },
            Op.Index => self.vector_load(h, v, id),
            Op.Field => self.vector_error(if self.is_place(id) { PARTS } else { OTHER }, id, NONE, check_types.ERROR),
            Op.Deref => self.vector_error(PARTS, id, NONE, check_types.ERROR),
            Op.CallPlace => self.vector_node(h, &v, node.a, is_divergent),
            Op.Checked => self.vector_node(h, &v, node.a, is_divergent),
            Op.Neg => self.vector_node(h, &v, node.a, is_divergent),
            Op.Not => self.vector_node(h, &v, node.a, is_divergent),
            Op.Cast => self.vector_cast(h, &v, id, is_divergent),
            Op.WrappingCast => self.vector_cast(h, &v, id, is_divergent),
            Op.TruncatedCast => self.vector_cast(h, &v, id, is_divergent),
            Op.If => {
                if node.ty != check_types.UNIT && !is_lane(node.ty) { return self.vector_error(IF_TYPE, id, NONE, check_types.ERROR) }
                self.vector_node(h, &v, node.a, true)?
                self.vector_block(h, &v, self.body.number(node.b), true)?
                let other = self.body.number(node.b + 1)
                if other == NONE { Ok(()) } else { self.vector_node(h, &v, other, true) }
            }
            Op.Block => self.vector_block(h, &v, id, is_divergent),
            Op.Relaxed => self.vector_block(h, &v, node.a, is_divergent),
            Op.CallBuiltin => if node.a == names.SQRT { self.vector_node(h, &v, self.body.number(node.b + 2), is_divergent) } else { self.vector_error(CALLS, id, NONE, check_types.ERROR) },
            Op.Call => self.vector_error(CALLS, id, NONE, check_types.ERROR),
            Op.CallValue => self.vector_error(CALLS, id, NONE, check_types.ERROR),
            Op.Return => self.vector_error(RETURNS, id, NONE, check_types.ERROR),
            Op.Break => self.vector_error(JUMPS, id, NONE, check_types.ERROR),
            Op.Continue => self.vector_error(JUMPS, id, NONE, check_types.ERROR),
            Op.ParFor => self.vector_error(NESTED, id, NONE, check_types.ERROR),
            Op.VectorFor => self.vector_error(NESTED, id, NONE, check_types.ERROR),
            _ => self.vector_error(OTHER, id, NONE, check_types.ERROR),
        }
    }

    // A name for an index, or for a part of one, is as good as what it stands for.
    fn note_index(inout self, inout v: VectorLoop, node: hir.Node) {
        let of = self.body.locals[checked node.a.to_usize()]
        if of.flags & hir.IS_VAR != 0 || !check_exprs.is_int(of.ty) { return }
        match self.pattern(v, node.b) {
            Pattern.Uniform => {
                let _ = v.same.insert(node.a, node.b)
                self.body.locals[checked node.a.to_usize()].flags |= hir.IS_SAME
            }
            Pattern.Unit(offset) => {
                let _ = v.strides.insert(node.a, node.b)
                self.body.locals[checked node.a.to_usize()].flags |= hir.IS_STRIDE | (if offset.is_minus { hir.IS_BELOW } else { 0 })
            }
            Pattern.Unsupported => {}
        }
    }

    // Whether a number can be computed even if no lane is in: nothing in it reads memory or can stop the program.
    fn can_run(self, id: u32) -> bool {
        let node = self.body.node(self.bare(id))
        if hir.is_binary(node.op) { return node.op != Op.Div && node.op != Op.Rem && self.can_run(node.a) && self.can_run(node.b) }
        match node.op {
            Op.Local => true,
            Op.Int => true,
            Op.Value => true,
            Op.Neg => self.can_run(node.a),
            Op.Cast => self.can_run(node.a),
            Op.WrappingCast => self.can_run(node.a),
            _ => false,
        }
    }

    // What a node stands for: that of the variable, if it is a name for an index.
    fn source(self, v: VectorLoop, id: u32) -> u32 {
        var at = self.bare(id)
        while self.op(at) == Op.Local {
            let local = self.body.node(at).a
            let value = v.named(local)
            if value == NONE { return at }
            at = self.bare(value)
        }
        at
    }

    fn vector_cast(inout self, h: Heads, inout v: VectorLoop, id: u32, is_divergent: bool) -> Result[(), Fail] {
        let node = self.body.node(id)
        if !is_lane(node.ty) || !is_lane(self.ty(node.a)) { return self.vector_error(CASTS, id, NONE, check_types.ERROR) }
        self.vector_node(h, &v, node.a, is_divergent)
    }

    fn vector_assign(inout self, h: Heads, inout v: VectorLoop, node: hir.Node, is_divergent: bool) -> Result[(), Fail] {
        self.vector_node(h, &v, node.b, is_divergent)?
        let place = node.a
        let to = self.body.node(place)
        if to.op == Op.Local {
            if to.a < v.first { return self.vector_error(OUTER, place, to.a, check_types.ERROR) }
            return if node.op == Op.Assign || to.ty != check_types.BOOL { Ok(()) } else { self.vector_error(NOT_NUMERIC, place, NONE, check_types.ERROR) }
        }
        if to.op != Op.Index { return self.vector_error(OTHER_TARGET, place, NONE, check_types.ERROR) }
        if is_divergent { return self.vector_error(DIVERGENT, place, NONE, check_types.ERROR) }
        let root = self.vector_root(to.a)
        let of = self.element(h, to.a)
        if of == NONE { return self.vector_error(STORE_IN, place, root, check_types.ERROR) }
        if !is_lane(of) { return self.vector_error(STORE_OF, place, NONE, of) }
        self.check_container(v, to.a, to.b)?
        let index = self.bare(to.b)
        let offset = match self.pattern(v, index) {
            Pattern.Unit(offset) => if self.op(self.source(v, index)) == Op.Sub { Option[Offset].None } else { Some(offset) },
            _ => None,
        }
        let offset = match offset {
            Some(offset) => offset,
            None => {
                let at = self.body.node(index)
                return Err(self.no_lanes_for(STORE_INDEX, at.first, at.last, self.local_name(root), self.local_name(v.first), check_types.ERROR))
            }
        }
        // Lane by lane, the last write to an element is the one of the last lane, and not of the last round of the inner loop.
        for i in 0..v.uniform.len() {
            let inner = v.uniform[i]
            if self.uses(v, index, inner) {
                let at = self.body.node(index)
                return Err(self.no_lanes_for(INNER_INDEX, at.first, at.last, self.local_name(root), self.local_name(inner), check_types.ERROR))
            }
        }
        if v.collects {
            v.written.push((root, offset))
            return Ok(())
        }
        for i in 0..v.written.len() {
            if v.written[i].0 == root && !self.is_same_offset(v, v.written[i].1, offset) { return self.vector_error(WRITES_APART, place, root, check_types.ERROR) }
        }
        Ok(())
    }

    fn vector_load(inout self, h: Heads, v: VectorLoop, id: u32) -> Result[(), Fail] {
        let node = self.body.node(id)
        let root = self.vector_root(node.a)
        let of = self.element(h, node.a)
        if of == NONE { return self.vector_error(LOAD_IN, id, root, check_types.ERROR) }
        if !is_lane(of) { return self.vector_error(LOAD_OF, id, NONE, of) }
        self.check_container(v, node.a, node.b)?
        let index = self.bare(node.b)
        let found = self.pattern(v, index)
        let is_checked = !v.collects && v.has_written(root)
        match found {
            Pattern.Unit(offset) => {
                if !is_checked { return Ok(()) }
                for i in 0..v.written.len() {
                    if v.written[i].0 == root && !self.is_same_offset(v, v.written[i].1, offset) { return self.vector_error(READS_APART, id, root, check_types.ERROR) }
                }
                Ok(())
            }
            Pattern.Uniform => if is_checked { self.vector_error(READS_ONE, id, root, check_types.ERROR) } else { Ok(()) },
            Pattern.Unsupported => if is_checked { self.vector_error(READS_OTHER, id, root, check_types.ERROR) } else { self.vector_error(GATHERS, index, root, check_types.ERROR) },
        }
    }

    // The container in front of an index has to be the same one for all lanes, and what is computed for it and for the index runs once
    // for all of them.
    fn check_container(inout self, v: VectorLoop, base: u32, index: u32) -> Result[(), Fail] {
        if self.uses(v, base, NONE) { return self.vector_error(OTHER_LIST, base, self.vector_root(base), check_types.ERROR) }
        var (place, last) = (base, index)
        loop {
            if last != NONE && self.may_write(last)? { return self.vector_error(CALLS, self.bare(last), NONE, check_types.ERROR) }
            let node = self.body.node(place)
            if node.op == Op.CallPlace { return self.vector_error(CALLS, place, NONE, check_types.ERROR) }
            if node.op != Op.Index && node.op != Op.Field && node.op != Op.Deref { return Ok(()) }
            last = if node.op == Op.Index { node.b } else { NONE }
            place = node.a
        }
    }

    fn pattern(self, v: VectorLoop, index: u32) -> Pattern {
        if !self.uses(v, index, NONE) { return Pattern.Uniform }
        let node = self.body.node(self.source(v, index))
        let is_variable = fn(id: u32) -> bool => self.op(self.source(v, id)) == Op.Local && self.body.node(self.source(v, id)).a == v.first
        if is_variable(index) { return Pattern.Unit(Offset(node: NONE, is_minus: false, is_known: true)) }
        if node.op != Op.Add && node.op != Op.Sub { return Pattern.Unsupported }
        if is_variable(node.a) && !self.uses(v, node.b, NONE) { return Pattern.Unit(self.offset(v, node.b, node.op == Op.Sub)) }
        if node.op == Op.Add && is_variable(node.b) && !self.uses(v, node.a, NONE) { Pattern.Unit(self.offset(v, node.a, false)) } else { Pattern.Unsupported }
    }

    fn offset(self, v: VectorLoop, node: u32, is_minus: bool) -> Offset {
        if v.numbers.get(self.source(v, node)).unwrap_or(1) == 0 { return Offset(node: NONE, is_minus: false, is_known: true) }
        Offset(node: node, is_minus: is_minus, is_known: self.is_plain_offset(v, node))
    }

    // Whether it is the same whenever it runs: it has only numbers and variables from outside of the loop, and operators.
    fn is_plain_offset(self, v: VectorLoop, id: u32) -> bool {
        let at = self.source(v, id)
        let node = self.body.node(at)
        if hir.is_binary(node.op) { return self.is_plain_offset(v, node.a) && self.is_plain_offset(v, node.b) }
        match node.op {
            Op.Local => node.a < v.first,
            Op.Int => v.numbers.contains_key(at),
            Op.Value => v.numbers.contains_key(at),
            Op.Neg => self.is_plain_offset(v, node.a),
            Op.Not => self.is_plain_offset(v, node.a),
            Op.Cast => self.is_plain_offset(v, node.a),
            Op.WrappingCast => self.is_plain_offset(v, node.a),
            Op.TruncatedCast => self.is_plain_offset(v, node.a),
            _ => false,
        }
    }

    fn is_same_offset(self, v: VectorLoop, a: Offset, b: Offset) -> bool {
        if !a.is_known || !b.is_known || a.is_minus != b.is_minus { return false }
        if a.node == NONE || b.node == NONE { return a.node == b.node }
        self.is_same_value(v, a.node, b.node)
    }

    fn is_same_value(self, v: VectorLoop, a: u32, b: u32) -> bool {
        let (first, second) = (self.source(v, a), self.source(v, b))
        let (l, r) = (self.body.node(first), self.body.node(second))
        match (v.numbers.get(first), v.numbers.get(second)) {
            (Some(x), Some(y)) => return x == y,
            _ => {}
        }
        if l.op != r.op || l.ty != r.ty { return false }
        if hir.is_binary(l.op) { return self.is_same_value(v, l.a, r.a) && self.is_same_value(v, l.b, r.b) }
        if l.op == Op.Local { l.a == r.a } else if l.op == Op.Int || l.op == Op.Value { false } else { self.is_same_value(v, l.a, r.a) }
    }

    // Whether a node uses a local that is another value in each lane, or with `only` that one.
    fn uses(self, v: VectorLoop, id: u32, only: u32) -> bool {
        if id == NONE { return false }
        let node = self.body.node(id)
        if hir.is_binary(node.op) || hir.is_assign(node.op) { return self.uses(v, node.a, only) || self.uses(v, node.b, only) }
        match node.op {
            Op.Local => {
                if only == NONE { return v.varies(node.a) }
                node.a == only || self.uses(v, v.named(node.a), only)
            }
            Op.Int => false,
            Op.Float => false,
            Op.Str => false,
            Op.Bool => false,
            Op.Char => false,
            Op.Value => false,
            Op.Unit => false,
            Op.Function => false,
            Op.ExternGlobal => false,
            Op.HoldLen => false,
            Op.HoldElements => false,
            Op.HoldOthers => false,
            Op.Index => self.uses(v, node.a, only) || self.uses(v, node.b, only),
            Op.Make => self.list_uses(v, node.a, only),
            Op.Variant => self.list_uses(v, node.a, only),
            Op.Array => self.list_uses(v, node.a, only),
            Op.Tuple => self.list_uses(v, node.a, only),
            Op.Call => self.list_uses(v, node.b, only),
            Op.CallBuiltin => self.list_uses(v, node.b + 1, only),
            Op.Let => self.uses(v, node.b, only),
            Op.Lend => self.uses(v, node.b, only),
            Op.If => self.uses(v, node.a, only) || self.uses(v, self.body.number(node.b), only) || self.uses(v, self.body.number(node.b + 1), only),
            Op.Block => self.uses(v, self.body.number(node.a), only) || self.list_uses(v, node.a + 1, only),
            Op.For => self.uses(v, node.a, only) || self.uses(v, self.body.number(node.b + 1), only) || self.uses(v, self.body.number(node.b + 2), only),
            Op.While => self.uses(v, node.a, only) || self.uses(v, node.b, only),
            Op.Field => self.uses(v, node.a, only),
            Op.Deref => self.uses(v, node.a, only),
            Op.CallPlace => self.uses(v, node.a, only),
            Op.Move => self.uses(v, node.a, only),
            Op.Address => self.uses(v, node.a, only),
            Op.Inout => self.uses(v, node.a, only),
            Op.Checked => self.uses(v, node.a, only),
            Op.Neg => self.uses(v, node.a, only),
            Op.Not => self.uses(v, node.a, only),
            Op.Cast => self.uses(v, node.a, only),
            Op.WrappingCast => self.uses(v, node.a, only),
            Op.TruncatedCast => self.uses(v, node.a, only),
            Op.Relaxed => self.uses(v, node.a, only),
            Op.Return => self.uses(v, node.a, only),
            Op.Loop => self.uses(v, node.a, only),
            Op.Defer => self.uses(v, node.a, only),
            Op.ErrDefer => self.uses(v, node.a, only),
            _ => true,
        }
    }

    fn list_uses(self, v: VectorLoop, list: u32, only: u32) -> bool {
        for id in self.body.list(list) { if self.uses(v, id, only) { return true } }
        false
    }
}
