// Mistakes that would quietly do something else: a value that nobody uses, a variable that nobody reads, a condition that was
// false already, a value compared with itself, a shift by the whole width. And what is known about a value before the program
// runs.

use base.names
use check
use check.abilities.Answer
use check.Checker
use check.exprs
use check.heads.Fail
use check.heads.Heads
use check.heads.Sources
use check.hir
use check.hir.Op
use check.mistakes
use check.mistakes.BodyError
use check.mistakes.Wrong
use check.types
use check.types.Kind
use parse.files
use parse.files.File
use parse.lexer.StrLit
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

// The bits of an integer of this type, cut off as the type does, with the sign in all upper ones.
fn wrapped(bits: u128, ty: u32) -> u128 {
    let rest = (128u32 - exprs.int_width(ty)).to_u128()
    if exprs.is_signed(ty) { ((bits << rest).wrapping_to_i128() >> rest.wrapping_to_i128()).wrapping_to_u128() } else { bits << rest >> rest }
}

fn is_less(a: u128, b: u128, ty: u32) -> bool {
    if exprs.is_signed(ty) { a.wrapping_to_i128() < b.wrapping_to_i128() } else { a < b }
}

impl Checker {
    // A node without the `checked` in front.
    pub fn bare(self, id: u32) -> u32 {
        if self.op(id) == Op.Checked { self.body.nodes[checked id.to_usize()].a } else { id }
    }

    // The value of a statement must be used, unless it is `()` or the statement never ends.
    pub fn check_used(inout self, inout h: Heads, s: Sources, f: File, written: u32, made: u32) -> Result[(), Fail] {
        let ty = self.ty(made)
        if ty == types.UNIT || ty == types.NEVER || self.ends[checked made.to_usize()] { return Ok(()) }
        let at = self.node(f, written)
        if self.holds_guard(&h, s, ty)? { return Err(self.wrong_type(Wrong.GuardDropped, at, ty)) }
        let item = h.pool.item(ty)
        if item.kind == Kind.Declared && item.a == self.std.result { return Err(self.wrong_type(Wrong.UnusedResult, at, ty)) }
        if item.kind == Kind.FnItem || item.kind == Kind.Closure || h.callable_of(s, ty) != NONE { return Err(self.wrong(Wrong.UnusedFn, at)) }
        var e = BodyError.new(Wrong.Unused, at.first, at.last)
        e.ty = ty
        if at.kind == NodeKind.EqualTo { e.number = mistakes.EQUAL }
        // Without its value, arithmetic does nothing at all, and `x.wrapping_add(4)` neither: to ignore it cannot be what is meant.
        let node = self.body.node(made)
        if at.kind == NodeKind.Call && (node.op == Op.Call || node.op == Op.CallBuiltin) { e.number = mistakes.IGNORED }
        if at.kind == NodeKind.MethodCall && node.op == Op.Call {
            for arg in self.body.list(node.b) { if self.op(arg) == Op.Inout || !exprs.is_number(self.ty(arg)) { e.number = mistakes.IGNORED } }
        }
        Err(self.fail(e))
    }

    // The same for the last expression of a block whose value nobody gets.
    pub fn check_tail_used(inout self, inout h: Heads, s: Sources, f: File, id: u32, made: u32) -> Result[(), Fail] {
        let block = self.node(f, id)
        if block.kind != NodeKind.ValueBlock { return Ok(()) }
        let tail = self.body.number(self.body.node(made).a)
        self.check_used(&h, s, f, f.tree.number(self.part, block.a + block.b - 1), tail)
    }

    // A variable that hides another one, or that is assigned later, must be read somewhere. Others may stay unread: nothing says
    // that something else was meant.
    pub fn check_read(inout self, inout h: Heads, s: Sources, f: File, from: usize) -> Result[(), Fail] {
        // A branch that was left out may read it.
        if self.skips_branch || self.is_again { return Ok(()) }
        for i in from..self.declared.len() {
            let d = self.declared[checked i]
            let state = self.states[checked d.local.to_usize()]
            if state & check.READ != 0 || (!d.hides && state & check.ASSIGNED == 0) { continue }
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
            if types.is_param(item.kind) || (item.kind == Kind.Declared && h.decls.rows[checked item.a.to_usize()].kind == NodeKind.Type) { e.number = 1 }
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
                if h.lang(s, item.a).1 && self.has_own_drop(h, ty) { return Ok(true) }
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
        if !exprs.is_int(self.ty(l)) || !self.is_place(l) || !self.is_place(r) || !self.is_same_place(h, f, l, r) { return Ok(()) }
        var e = BodyError.new(Wrong.ComparedWithItself, at.first, at.last)
        e.number = if is_true { 1 } else { 0 }
        Err(self.fail(e))
    }

    pub fn check_shift(inout self, inout h: Heads, f: File, ty: u32, written: tree.Node, amount: u32) -> Result[(), Fail] {
        let bits = exprs.int_width(ty)
        if bits == 0 { return Ok(()) }
        match self.int_value(h, f, amount) {
            Some(by) => {
                if by >= 0 && by < bits.to_i128() { return Ok(()) }
                var e = BodyError.new(Wrong.TooFar, written.first, written.last)
                e.ty = ty
                e.ty2 = h.pool.int(types.I128, by.wrapping_to_u128())
                e.number = bits
                Err(self.fail(e))
            }
            None => Ok(()),
        }
    }

    // The value of an integer of less than 128 bits that is known before the program runs, and that does not wrap.
    pub fn int_value(self, h: Heads, f: File, id: u32) -> Option[i128] {
        let node = self.body.node(self.bare(id))
        let bits = exprs.int_width(node.ty)
        if bits == 0 || bits == 128 { return None }
        let value = match node.op {
            Op.Int => self.int_lit(f, node.last).value.wrapping_to_i128(),
            // The length of an array.
            Op.Value => {
                let item = h.pool.item(node.a)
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
        let end = 1i128 << (if exprs.is_signed(node.ty) { bits - 1 } else { bits }).to_i128()
        // `128` in `-128i8`.
        let fits = if exprs.is_signed(node.ty) { value >= -end && value <= end } else { value >= 0 && value < end }
        if fits { Some(value) } else { None }
    }

    // The value of a condition that has only literals in it, if that is known.
    pub fn known_bool(self, f: File, id: u32) -> Option[bool] {
        if !self.is_literal(id) { return None }
        Some(self.value(f, id)? != 0)
    }

    fn is_literal(self, id: u32) -> bool {
        let node = self.body.node(id)
        match node.op {
            Op.Bool => true,
            Op.Int => true,
            Op.Float => true,
            Op.Char => true,
            Op.Str => true,
            Op.Unit => true,
            Op.CallBuiltin => self.is_sort_kind(node.a),
            Op.Checked => self.is_literal(node.a),
            Op.Neg => self.is_literal(node.a),
            Op.Not => self.is_literal(node.a),
            Op.Cast => self.is_literal(node.a),
            Op.WrappingCast => self.is_literal(node.a),
            Op.TruncatedCast => self.is_literal(node.a),
            _ => is_binary(node.op) && self.is_literal(node.a) && self.is_literal(node.b),
        }
    }

    // The bits of what `is_literal` and no float.
    fn value(self, f: File, id: u32) -> Option[u128] {
        let node = self.body.node(self.bare(id))
        match node.op {
            Op.Bool => return Some(node.a.to_u128()),
            Op.Char => return Some(node.a.to_u128()),
            Op.Int => return Some(self.int_lit(f, node.last).value),
            Op.CallBuiltin => return Some(self.body.number(node.b + 2).to_u128()),
            Op.Neg => return if exprs.is_int(node.ty) { Some(wrapped(0u128 - self.value(f, node.a)?, node.ty)) } else { None },
            Op.Not => {
                let bits = self.value(f, node.a)?
                return Some(if node.ty == types.BOOL { 1 - bits } else { wrapped(!bits, node.ty) })
            }
            _ => {}
        }
        if node.op == Op.Cast || node.op == Op.WrappingCast || node.op == Op.TruncatedCast { return self.cast_value(f, node) }
        if !is_binary(node.op) { return None }
        let ty = self.ty(node.a)
        if exprs.is_float(ty) {
            let (a, b) = (self.float_value(f, node.a)?, self.float_value(f, node.b)?)
            return match node.op {
                Op.EqualTo => Some(if a == b { 1 } else { 0 }),
                Op.NotEqual => Some(if a != b { 1 } else { 0 }),
                Op.Less => Some(if a < b { 1 } else { 0 }),
                Op.LessEq => Some(if a <= b { 1 } else { 0 }),
                Op.Greater => Some(if a > b { 1 } else { 0 }),
                Op.GreaterEq => Some(if a >= b { 1 } else { 0 }),
                _ => None,
            }
        }
        let a = self.value(f, node.a)?
        if node.op == Op.And && a == 0 { return Some(0) }
        if node.op == Op.Or && a != 0 { return Some(1) }
        let b = self.value(f, node.b)?
        if ty == types.BOOL && (node.op == Op.Less || node.op == Op.LessEq || node.op == Op.Greater || node.op == Op.GreaterEq) { return None }
        let truth = match node.op {
            Op.And => b != 0,
            Op.Or => b != 0,
            Op.EqualTo => a == b,
            Op.NotEqual => a != b,
            Op.Less => is_less(a, b, ty),
            Op.LessEq => !is_less(b, a, ty),
            Op.Greater => is_less(b, a, ty),
            Op.GreaterEq => !is_less(a, b, ty),
            _ => {
                if !exprs.is_int(ty) && ty != types.BOOL { return None }
                return self.calculated(node.op, a, b, ty)
            }
        }
        Some(if truth { 1 } else { 0 })
    }

    fn cast_value(self, f: File, node: hir.Node) -> Option[u128] {
        let from = self.ty(node.a)
        if !exprs.is_float(from) {
            let bits = self.value(f, node.a)?
            return Some(if exprs.is_int(node.ty) { wrapped(bits, node.ty) } else { bits })
        }
        if !exprs.is_int(node.ty) { return None }
        let value = self.float_value(f, node.a)?
        let rest = 128u32 - exprs.int_width(node.ty)
        // It stops at the limits.
        if !exprs.is_signed(node.ty) {
            let (bits, most) = (value.truncated_to_u128(), !0u128 >> rest.to_u128())
            return Some(if bits > most { most } else { bits })
        }
        let most = (!0u128 >> (rest + 1).to_u128()).wrapping_to_i128()
        let bits = value.truncated_to_i128()
        Some((if bits > most { most } else if bits < -most - 1 { -most - 1 } else { bits }).wrapping_to_u128())
    }

    fn calculated(self, op: Op, a: u128, b: u128, ty: u32) -> Option[u128] {
        if ty == types.BOOL {
            return match op {
                Op.BitAnd => Some(a & b),
                Op.BitOr => Some(a | b),
                Op.BitXor => Some(a ^ b),
                _ => None,
            }
        }
        let is_signed = exprs.is_signed(ty)
        let shift = b & (exprs.int_width(ty) - 1).to_u128()
        if (op == Op.Div || op == Op.Rem) && b == 0 { return None }
        // The smallest number by -1.
        let wraps = is_signed && b == !0u128
        Some(wrapped(match op {
            Op.Add => a + b,
            Op.Sub => a - b,
            Op.Mul => a * b,
            Op.Div => if wraps { 0u128 - a } else if is_signed { (a.wrapping_to_i128() / checked b.wrapping_to_i128()).wrapping_to_u128() } else { a / checked b },
            Op.Rem => if wraps { 0u128 } else if is_signed { (a.wrapping_to_i128() % checked b.wrapping_to_i128()).wrapping_to_u128() } else { a % checked b },
            Op.BitAnd => a & b,
            Op.BitOr => a | b,
            Op.BitXor => a ^ b,
            Op.Shl => a << shift,
            Op.Shr => if is_signed { (a.wrapping_to_i128() >> shift.wrapping_to_i128()).wrapping_to_u128() } else { a >> shift },
            _ => return None,
        }, ty))
    }

    fn float_value(self, f: File, id: u32) -> Option[f64] {
        let node = self.body.node(self.bare(id))
        if node.op == Op.Cast && !exprs.is_float(self.ty(node.a)) {
            let bits = self.value(f, node.a)?
            // Straight to `f32`: through `f64` it would be rounded twice.
            let is_signed = exprs.is_signed(self.ty(node.a))
            return Some(if node.ty == types.F64 {
                if is_signed { bits.wrapping_to_i128().to_f64() } else { bits.to_f64() }
            } else {
                (if is_signed { bits.wrapping_to_i128().to_f32() } else { bits.to_f32() }).to_f64()
            })
        }
        let value = match node.op {
            Op.Cast => self.float_value(f, node.a)?,
            Op.WrappingCast => self.float_value(f, node.a)?,
            Op.TruncatedCast => self.float_value(f, node.a)?,
            Op.Float => self.float_lit(f, node.last).value,
            Op.Neg => -self.float_value(f, node.a)?,
            Op.Add => self.float_value(f, node.a)? + self.float_value(f, node.b)?,
            Op.Sub => self.float_value(f, node.a)? - self.float_value(f, node.b)?,
            Op.Mul => self.float_value(f, node.a)? * self.float_value(f, node.b)?,
            Op.Div => self.float_value(f, node.a)? / self.float_value(f, node.b)?,
            Op.Rem => self.float_value(f, node.a)? % self.float_value(f, node.b)?,
            _ => return None,
        }
        // Rounded twice, a result is the same as calculated with 32 bits.
        Some(if node.ty == types.F32 { value.to_f32().to_f64() } else { value })
    }

    // `cond` was false when a condition in `rest`, the `else` of its `if`, is tested. So the same condition there is false too,
    // unless one in between may change it.
    pub fn check_conditions(inout self, h: Heads, s: Sources, f: File, cond: u32, rest: u32) -> Result[(), Fail] {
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
            _ => !is_binary(node.op) || (self.is_constant(node.a) && self.is_constant(node.b)),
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
        if a.ty != b.ty || a.op != b.op { return false }
        match a.op {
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
                if is_binary(a.op) { return self.is_same(h, f, a.a, b.a) && self.is_same(h, f, a.b, b.b) }
                self.is_place(left) && self.is_place(right) && self.is_same_place(h, f, left, right)
            }
        }
    }

    // The length of something of std, or a function of std from text to text or a length, or that compares two texts.
    fn is_plain_call(self, h: Heads, call: hir.Node) -> bool {
        let row = h.decls.rows[checked h.pool.item(call.a).a.to_usize()]
        if h.decls.module(row) != 0 { return false }
        if row.owner != NONE && (row.name == names.LEN || row.name == names.IS_EMPTY || row.name == names.CAPACITY) { return true }
        let args = self.body.list(call.b)
        if call.ty != types.STR && call.ty != types.USIZE && (call.ty != types.BOOL || args.len() != 2) { return false }
        for arg in args {
            let ty = self.ty(arg)
            if ty != types.STR && h.pool.item(ty).a != self.std.string { return false }
            if ty != types.STR && h.pool.item(ty).kind != Kind.Declared { return false }
        }
        true
    }

    pub fn str_lit(self, f: File, token: u32) -> StrLit {
        if token & tree.INNER != 0 { return f.inner.strs[checked f.inner.list[checked files.inner_index(self.part, token)].value.to_usize()] }
        f.tokens.strs[checked f.tokens.list[checked (self.part.token + token).to_usize()].value.to_usize()]
    }

    fn is_same_text(self, f: File, a: u32, b: u32) -> bool {
        let (x, y) = (self.str_lit(f, a), self.str_lit(f, b))
        let left = if a & tree.INNER != 0 { f.inner.str_text(x, f.src.as_str()) } else { f.tokens.str_text(x, f.src.as_str()) }
        let right = if b & tree.INNER != 0 { f.inner.str_text(y, f.src.as_str()) } else { f.tokens.str_text(y, f.src.as_str()) }
        left == right
    }
}

pub fn is_binary(op: Op) -> bool {
    match op {
        Op.Add => true,
        Op.Sub => true,
        Op.Mul => true,
        Op.Div => true,
        Op.Rem => true,
        Op.BitAnd => true,
        Op.BitOr => true,
        Op.BitXor => true,
        Op.Shl => true,
        Op.Shr => true,
        Op.EqualTo => true,
        Op.NotEqual => true,
        Op.Less => true,
        Op.LessEq => true,
        Op.Greater => true,
        Op.GreaterEq => true,
        Op.And => true,
        Op.Or => true,
        _ => false,
    }
}
