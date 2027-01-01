// Mistakes that would quietly do something else: a value that nobody uses, a variable that nobody reads, a condition that was
// false already, a value compared with itself, a shift by the whole width. And what is known about a value before the program
// runs.

use base.ids.NO_ROW
use base.names
use check.body.check_bodies
use check.ty.abilities.Answer
use check.ty.bounds
use check.body.check_bodies.Checker
use check.decl.decls.STD
use check.body.check_exprs
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir
use check.body.hir.Op
use check.diag.mistakes
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.eval.numbers
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files
use parse.files.File
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

impl Checker {
    // A node without the `checked` in front.
    pub fn bare(self, id: u32) -> u32 {
        if self.op(id) == Op.Checked { self.body.nodes[checked id.to_usize()].a } else { id }
    }

    // The value of a statement must be used, unless it is `()` or the statement never ends. Whether there is one that may be ignored.
    pub fn check_used(inout self, inout h: Heads, s: Sources, f: File, written: u32, made: u32) -> Result[bool, Fail] {
        let ty = self.ty(made)
        if ty == check_types.UNIT || ty == check_types.NEVER || self.ends[checked made.to_usize()] { return Ok(false) }
        if self.may_ignore(&h, s, made)? { return Ok(true) }
        let at = self.node(f, written)
        if self.holds_guard(&h, s, ty)? { return Err(self.wrong_type(Wrong.GuardDropped, at, ty)) }
        let item = h.pool.item(ty)
        if item.kind == Kind.Declared && item.row() == self.std.result { return Err(self.wrong_type(Wrong.UnusedResult, at, ty)) }
        if item.kind == Kind.FnItem || item.kind == Kind.Closure || h.callable_of(s, ty) != NONE { return Err(self.wrong(Wrong.UnusedFn, at)) }
        var e = BodyError.new(Wrong.Unused, at.first, at.last)
        e.ty = ty
        if at.kind == NodeKind.EqualTo { e.number = mistakes.EQUAL }
        // Without its value, arithmetic does nothing at all, and `x.wrapping_add(4)` neither: to ignore it cannot be what is meant.
        let node = self.body.node(made)
        if at.kind == NodeKind.Call && (node.op == Op.Call || node.op == Op.CallBuiltin) { e.number = mistakes.IGNORED }
        if at.kind == NodeKind.MethodCall && node.op == Op.Call {
            for arg in self.body.list(node.b) { if self.op(arg) == Op.Inout || !check_exprs.is_number(self.ty(arg)) { e.number = mistakes.IGNORED } }
        }
        Err(self.fail(e))
    }

    // Whether nobody has to use the value of this call, as it is only something more, like that of `xs.pop()`: the call can change
    // something that its caller still sees. That is so if it has an argument for an `inout` parameter, which is known from its head
    // alone, so another body never makes a caller wrong. An atomic changes without `inout`: there it is a method that gets a value.
    //
    // A `Result` always has to be used, and what is a view or a guard, for which the call was made. So has what a `Pool` says to a
    // `Handle`: whether its value was still there, and without it nothing changed.
    pub fn may_ignore(inout self, inout h: Heads, s: Sources, made: u32) -> Result[bool, Fail] {
        let node = self.body.node(self.bare(made))
        if node.op != Op.Call && node.op != Op.CallValue && node.op != Op.Inside { return Ok(false) }
        // Its types can be others, but the generic body is right.
        if self.is_again { return Ok(true) }
        if self.names_result(h, node.ty) || h.is_second_class(s, node.ty)? { return Ok(false) }
        // `with_mut` and its like: the closure gets an `inout`.
        if node.op == Op.Inside {
            if self.body.number(node.b + 1) == names.WITH_REF { return Ok(false) }
            // The address that a `Pool` gives for a handle.
            if h.pool.item(self.ty(node.a)).kind == Kind.Ptr { return Ok(false) }
            return Ok(self.is_seen(&h, s, node.a)? || bounds.holds_exclusive(&h, s, self.ty(node.a))?)
        }
        let count = self.body.list(node.b).len()
        if node.op == Op.Call && count > 1 && self.is_handle_of(h, s, self.body.list(node.b)[checked 0], self.body.list(node.b)[checked 1]) { return Ok(false) }
        for i in 0..count {
            let arg = self.body.list(node.b)[checked i]
            if self.op(arg) == Op.Inout && self.is_seen(&h, s, self.body.nodes[checked arg.to_usize()].a)? { return Ok(true) }
        }
        // `fetch_add(x, order)`, and not `load(order)`.
        if node.op != Op.Call || count < 3 || h.decls.module(h.decls.rows[checked h.pool.item(node.a).row()]) != STD { return Ok(false) }
        self.is_atomic(&h, s, self.ty(self.body.list(node.b)[checked 0]))
    }

    // Whether these are the first two arguments of a method of `Pool` that has a parameter `Handle[T]`, as `remove` and `set` do. The
    // `T` tells it from the value for `insert` in a pool of handles.
    fn is_handle_of(self, h: Heads, s: Sources, first: u32, second: u32) -> bool {
        let (pool, handle) = (h.pool.item(self.ty(first)), h.pool.item(self.ty(second)))
        if pool.kind != Kind.Declared || handle.kind != Kind.Declared { return false }
        if h.lang(s, pool.row()).0 != names.POOL || h.lang(s, handle.row()).0 != names.HANDLE { return false }
        h.pool.list(pool)[checked 0] == h.pool.list(handle)[checked 0]
    }

    // Whether there is a `Result` in the type as it is written: `Option[Result[i64, E]]` too.
    fn names_result(self, h: Heads, ty: u32) -> bool {
        let item = h.pool.item(ty)
        if item.kind == Kind.Array { return self.names_result(h, item.a) }
        if item.kind != Kind.Tuple && item.kind != Kind.Declared { return false }
        if item.kind == Kind.Declared && item.row() == self.std.result { return true }
        h.pool.list(item).iter().any(fn(part) => self.names_result(h, part))
    }

    // Whether what changes in this place is still there after the call: not in `List[i64].new().pop()`, but in `m.lock().swap(x)`.
    fn is_seen(self, inout h: Heads, s: Sources, id: u32) -> Result[bool, Fail] {
        let node = self.body.node(id)
        match node.op {
            Op.Local => Ok(true),
            Op.Call => {
                for i in 0..self.body.list(node.b).len() {
                    let arg = self.body.list(node.b)[checked i]
                    if self.op(arg) == Op.Inout && self.is_seen(&h, s, self.body.nodes[checked arg.to_usize()].a)? { return Ok(true) }
                }
                Ok(false)
            }
            Op.Field => self.is_seen(&h, s, node.a),
            Op.Index => self.is_seen(&h, s, node.a),
            Op.Deref => self.is_seen(&h, s, node.a),
            // A guard, or a view that writes.
            Op.CallPlace => Ok(self.holds_guard(&h, s, node.ty)? || bounds.holds_exclusive(&h, s, node.ty)?),
            _ => Ok(false),
        }
    }

    // One of std, with nothing in it but what changes while others read it.
    fn is_atomic(self, inout h: Heads, s: Sources, ty: u32) -> Result[bool, Fail] {
        let item = h.pool.item(ty)
        if item.kind != Kind.Declared || h.decls.module(h.decls.rows[checked item.row()]) != STD || h.fields_of(s, ty)? != 1 { return Ok(false) }
        let of = h.field(s, ty, 0)?
        let field = h.pool.item(of)
        Ok(field.kind == Kind.Declared && h.lang(s, field.row()).0 == names.UNSAFE_CELL)
    }

    // The same for the last expression of a block whose value nobody gets. `block` has made a statement of one that may be ignored.
    pub fn check_tail_used(inout self, inout h: Heads, s: Sources, f: File, id: u32, made: u32) -> Result[(), Fail] {
        let block = self.node(f, id)
        if block.kind != NodeKind.ValueBlock { return Ok(()) }
        let tail = self.body.number(self.body.node(made).a)
        if tail == NONE { return Ok(()) }
        let _ = self.check_used(&h, s, f, f.tree.number(self.part, block.a + block.b - 1), tail)?
        Ok(())
    }

    // A variable that hides another one, or that is assigned later, must be read somewhere. Others may stay unread: nothing says
    // that something else was meant.
    pub fn check_read(inout self, inout h: Heads, s: Sources, f: File, from: usize) -> Result[(), Fail] {
        // A branch that was left out may read it.
        if self.skips_branch || self.is_again { return Ok(()) }
        for i in from..self.declared.len() {
            let d = self.declared[checked i]
            let state = self.states[checked d.local.to_usize()]
            if state & check_bodies.READ != 0 || (!d.hides && state & check_bodies.ASSIGNED == 0) { continue }
            let local = self.body.locals[checked d.local.to_usize()]
            match h.needs_drop(s, local.ty) {
                Answer.No => {}
                Answer.Unknown => return Err(Fail.Open),
                _ => continue,
            }
            let at = self.node(f, d.node)
            var e = BodyError.new(if d.hides { Wrong.Hides } else { Wrong.NeverRead }, at.first, at.last)
            e.name = local.name
            let item = h.pool.item(local.ty)
            if check_types.is_param(item.kind) || (item.kind == Kind.Declared && h.decls.rows[checked item.row()].kind == NodeKind.Type) { e.number = 1 }
            return Err(self.fail(e))
        }
        Ok(())
    }

    // Whether a value of the type holds a guard: a view, so it owns nothing, that still does something when it goes away. That can
    // only be to end the access that it stands for.
    pub fn holds_guard(self, inout h: Heads, s: Sources, ty: u32) -> Result[bool, Fail] {
        match h.needs_drop(s, ty) {
            Answer.No => return Ok(false),
            Answer.Unknown => return Err(Fail.Open),
            _ => {}
        }
        if !h.is_second_class(s, ty)? { return Ok(false) }
        var seen = List[u32].new()
        self.find_guard(&h, s, ty, &seen)
    }

    fn find_guard(self, inout h: Heads, s: Sources, ty: u32, inout seen: List[u32]) -> Result[bool, Fail] {
        for known in seen { if known == ty { return Ok(false) } }
        seen.push(ty)
        let item = h.pool.item(ty)
        match item.kind {
            Kind.Array => return self.find_guard(&h, s, item.a, &seen),
            Kind.Tuple => {
                for i in 0..h.pool.list(item).len() {
                    let part = h.pool.list(item)[checked i]
                    if self.find_guard(&h, s, part, &seen)? { return Ok(true) }
                }
            }
            Kind.Declared => {
                if h.lang(s, item.row()).1 && self.has_own_drop(h, ty) { return Ok(true) }
                for i in 0..h.fields_of(s, ty)? {
                    let part = h.field(s, ty, i)?
                    if self.find_guard(&h, s, part, &seen)? { return Ok(true) }
                }
            }
            _ => {}
        }
        Ok(false)
    }

    pub fn check_compared(inout self, h: Heads, f: File, op: Op, l: u32, r: u32, at: tree.Node) -> Result[(), Fail] {
        let is_true = op == Op.EqualTo || op == Op.LessEq || op == Op.GreaterEq
        if !is_true && op != Op.NotEqual && op != Op.Less && op != Op.Greater { return Ok(()) }
        // A float is not equal to itself if it is NaN.
        if self.is_instance || !check_exprs.is_int(self.ty(l)) || !self.is_place(l) || !self.is_place(r) || !self.is_same_place(h, f, l, r) { return Ok(()) }
        var e = BodyError.new(Wrong.ComparedWithItself, at.first, at.last)
        e.number = if is_true { 1 } else { 0 }
        Err(self.fail(e))
    }

    pub fn check_shift(inout self, inout h: Heads, f: File, ty: u32, written: tree.Node, amount: u32) -> Result[(), Fail] {
        let item = h.pool.item(ty)
        let bits = check_exprs.int_width(if check_exprs.is_lanes(item.kind) { item.a } else { ty })
        // In another instance it can be right.
        if bits == 0 || self.is_instance { return Ok(()) }
        match self.int_value(h, f, amount) {
            Some(by) => {
                if by >= 0 && by < bits.to_i128() { return Ok(()) }
                var e = BodyError.new(Wrong.TooFar, written.first, written.last)
                e.ty = ty
                e.ty2 = h.pool.int(check_types.I128, by.wrapping_to_u128())
                e.number = bits
                Err(self.fail(e))
            }
            None => Ok(()),
        }
    }

    // The value of an integer of less than 128 bits that is known before the program runs, and that does not wrap.
    pub fn int_value(self, h: Heads, f: File, id: u32) -> Option[i128] {
        let node = self.body.node(self.bare(id))
        let bits = check_exprs.int_width(node.ty)
        if bits == 0 || bits == 128 { return None }
        let value = match node.op {
            Op.Int => self.int_lit(f, node.last).value.wrapping_to_i128(),
            // The length of an array.
            Op.Value => {
                let item = h.pool.item(node.a)
                if self.varies { return None }
                if item.kind != Kind.SmallInt && item.kind != Kind.BigInt { return None }
                h.pool.int_bits(item).wrapping_to_i128()
            }
            Op.Neg => -self.int_value(h, f, node.a)?,
            Op.Add => self.int_value(h, f, node.a)? + self.int_value(h, f, node.b)?,
            Op.Sub => self.int_value(h, f, node.a)? - self.int_value(h, f, node.b)?,
            // A product of two that fit in 64 bits is below 2^128, so one that is too large for an `i128` is negative here.
            Op.Mul => self.int_value(h, f, node.a)? * self.int_value(h, f, node.b)?,
            _ => return None,
        }
        let end = 1i128 << (if check_types.is_signed(node.ty) { bits - 1 } else { bits }).to_i128()
        // `128` in `-128i8`.
        let fits = if check_types.is_signed(node.ty) { value >= -end && value <= end } else { value >= 0 && value < end }
        if fits { Some(value) } else { None }
    }

    // The value of a condition that has only literals in it, if that is known.
    pub fn known_bool(self, h: Heads, f: File, id: u32) -> Option[bool] {
        if !self.is_literal(h, id) { return None }
        Some(self.value(h, f, id)? != 0)
    }

    fn is_literal(self, h: Heads, id: u32) -> bool {
        let node = self.body.node(id)
        match node.op {
            Op.Bool => true,
            Op.Int => true,
            Op.Float => true,
            Op.Char => true,
            Op.Str => true,
            Op.Unit => true,
            // No tuples and the like.
            Op.Value => is_scalar(h.pool.item(node.a).kind),
            Op.CallBuiltin => h.is_sort_kind(node.a),
            Op.Checked => self.is_literal(h, node.a),
            Op.Neg => self.is_literal(h, node.a),
            Op.Not => self.is_literal(h, node.a),
            Op.Cast => self.is_literal(h, node.a),
            Op.WrappingCast => self.is_literal(h, node.a),
            Op.TruncatedCast => self.is_literal(h, node.a),
            _ => hir.is_binary(node.op) && self.is_literal(h, node.a) && self.is_literal(h, node.b),
        }
    }

    // The value of what `is_literal`, as `numbers.ks` has it. `None` for text and for what has no result.
    fn value(self, h: Heads, f: File, id: u32) -> Option[u128] {
        let node = self.body.node(self.bare(id))
        match node.op {
            Op.Bool => return Some(node.a.to_u128()),
            Op.Char => return Some(node.a.to_u128()),
            Op.Int => return Some(self.int_lit(f, node.last).value),
            Op.Float => return Some(numbers.of_float(self.float_lit(f, node.last).value, node.ty)),
            Op.Value => {
                let item = h.pool.item(node.a)
                if item.kind == Kind.Float { return Some(h.pool.float_bits(item).to_u128()) }
                return if item.kind == Kind.SmallInt || item.kind == Kind.BigInt { Some(h.pool.int_bits(item)) } else { None }
            }
            Op.CallBuiltin => return Some(self.body.number(node.b + 2).to_u128()),
            Op.Neg => {
                let bits = self.value(h, f, node.a)?
                return Some(if check_exprs.is_int(node.ty) { numbers.wrapped(0u128 - bits, node.ty) } else { numbers.of_float(-numbers.to_float(bits), node.ty) })
            }
            Op.Not => {
                let bits = self.value(h, f, node.a)?
                return Some(if node.ty == check_types.BOOL { 1 - bits } else { numbers.wrapped(!bits, node.ty) })
            }
            _ => {}
        }
        if node.op == Op.Cast || node.op == Op.WrappingCast || node.op == Op.TruncatedCast { return numbers.cast(self.value(h, f, node.a)?, self.ty(node.a), node.ty) }
        if !hir.is_binary(node.op) { return None }
        let a = self.value(h, f, node.a)?
        if node.op == Op.And && a == 0 { return Some(0) }
        if node.op == Op.Or && a != 0 { return Some(1) }
        let b = self.value(h, f, node.b)?
        if node.op == Op.And || node.op == Op.Or { Some(b) } else { numbers.calculated(node.op, a, b, self.ty(node.a)) }
    }

    // `cond` was false when a condition in `rest`, the `else` of its `if`, is tested. So the same condition there is false too,
    // unless one in between may change it.
    pub fn check_conditions(inout self, h: Heads, f: File, cond: u32, rest: u32) -> Result[(), Fail] {
        if self.op(rest) != Op.If || !self.is_same(h, f, cond, cond) { return Ok(()) }
        var at = rest
        while at != NONE && self.op(at) == Op.If {
            let node = self.body.node(at)
            if self.is_same(h, f, cond, node.a) {
                let other = self.body.node(node.a)
                return Err(self.fail(BodyError.new(Wrong.SameCondition, other.first, other.last)))
            }
            if !self.is_same(h, f, node.a, node.a) && !self.is_constant(cond) { break }
            at = self.body.number(node.b + 1)
        }
        Ok(())
    }

    // Whether nothing can change the variables in an expression that is the same as itself.
    fn is_constant(self, id: u32) -> bool {
        let node = self.body.node(id)
        match node.op {
            Op.Local => self.body.locals[checked node.a.to_usize()].flags & hir.IS_VAR == 0,
            Op.Field => self.is_constant(node.a),
            Op.Index => false,
            Op.Deref => false,
            Op.CallPlace => false,
            Op.Call => {
                for arg in self.body.list(node.b) { if !self.is_constant(arg) { return false } }
                true
            }
            Op.Checked => self.is_constant(node.a),
            Op.Neg => self.is_constant(node.a),
            Op.Not => self.is_constant(node.a),
            Op.Cast => self.is_constant(node.a),
            Op.WrappingCast => self.is_constant(node.a),
            Op.TruncatedCast => self.is_constant(node.a),
            _ => !hir.is_binary(node.op) || (self.is_constant(node.a) && self.is_constant(node.b)),
        }
    }

    pub fn is_same_place(self, h: Heads, f: File, x: u32, y: u32) -> bool {
        let (a, b) = (self.body.node(x), self.body.node(y))
        if a.op != b.op { return false }
        match a.op {
            Op.Local => a.a == b.a,
            Op.Field => a.b == b.b && self.is_same_place(h, f, a.a, b.a),
            // What a raw pointer names may be a device.
            Op.Index => h.pool.item(self.ty(a.a)).kind != Kind.Ptr && self.is_same(h, f, a.b, b.b) && self.is_same_place(h, f, a.a, b.a),
            Op.Deref => self.is_same_place(h, f, a.a, b.a),
            _ => false,
        }
    }

    // Whether these are the same code without effects.
    fn is_same(self, h: Heads, f: File, x: u32, y: u32) -> bool {
        let (left, right) = (self.bare(x), self.bare(y))
        let (a, b) = (self.body.node(left), self.body.node(right))
        if a.ty != b.ty { return false }
        // A constant and its value are the same.
        if a.op != b.op { return (a.op == Op.Value || b.op == Op.Value) && self.is_number(left) && self.is_number(right) && self.has_same_value(h, f, left, right) }
        match a.op {
            Op.Value => a.a == b.a && is_scalar(h.pool.item(a.a).kind),
            Op.Int => self.int_lit(f, a.last).value == self.int_lit(f, b.last).value,
            Op.Float => self.float_lit(f, a.last).value == self.float_lit(f, b.last).value,
            Op.Bool => a.a == b.a,
            Op.Char => a.a == b.a,
            Op.Str => self.is_same_text(f, a.last, b.last),
            Op.Neg => self.is_same(h, f, a.a, b.a),
            Op.Not => self.is_same(h, f, a.a, b.a),
            Op.Cast => self.is_same(h, f, a.a, b.a),
            Op.WrappingCast => self.is_same(h, f, a.a, b.a),
            Op.TruncatedCast => self.is_same(h, f, a.a, b.a),
            Op.Call => {
                if a.a != b.a || !self.is_plain_call(h, a) { return false }
                let (xs, ys) = (self.body.list(a.b), self.body.list(b.b))
                if xs.len() != ys.len() { return false }
                for i in 0..xs.len() { if !self.is_same(h, f, xs[i], ys[i]) { return false } }
                true
            }
            _ => {
                if hir.is_binary(a.op) { return self.is_same(h, f, a.a, b.a) && self.is_same(h, f, a.b, b.b) }
                self.is_place(left) && self.is_place(right) && self.is_same_place(h, f, left, right)
            }
        }
    }

    fn has_same_value(self, h: Heads, f: File, a: u32, b: u32) -> bool {
        match (self.value(h, f, a), self.value(h, f, b)) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        }
    }

    fn is_number(self, id: u32) -> bool {
        let op = self.op(id)
        op == Op.Int || op == Op.Float || op == Op.Value
    }

    // The length of something of std, or a function of std from text to text or a length, or that compares two texts.
    fn is_plain_call(self, h: Heads, call: hir.Node) -> bool {
        let row = h.decls.rows[checked h.pool.item(call.a).row()]
        if h.decls.module(row) != STD { return false }
        if row.owner != NO_ROW && (row.name == names.LEN || row.name == names.IS_EMPTY || row.name == names.CAPACITY) { return true }
        let args = self.body.list(call.b)
        if call.ty != check_types.STR && call.ty != check_types.USIZE && (call.ty != check_types.BOOL || args.len() != 2) { return false }
        for arg in args {
            let ty = self.ty(arg)
            if ty != check_types.STR && h.pool.item(ty).row() != self.std.string { return false }
            if ty != check_types.STR && h.pool.item(ty).kind != Kind.Declared { return false }
        }
        true
    }

    fn is_same_text(self, f: File, a: u32, b: u32) -> bool {
        files.text_at(f, self.part, a) == files.text_at(f, self.part, b)
    }
}

fn is_scalar(kind: Kind) -> bool {
    kind == Kind.SmallInt || kind == Kind.BigInt || kind == Kind.Float || kind == Kind.StrValue
}
