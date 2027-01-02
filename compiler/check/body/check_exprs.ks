// Expressions: literals, names, operators, `if` and `return`.

use base.ids.FileId
use base.ids.NO_ROW
use base.names
use check.body.check_bodies
use check.body.check_calls
use check.body.check_columns
use check.body.check_bodies.Checker
use check.decl.decls
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Place
use check.decl.heads.Sources
use check.body.hir.Op
use check.diag.mistakes
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.borrow.moves
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files
use parse.files.File
use parse.lexer.FloatLit
use check.body.sym_index.SymKind
use check.body.sym_index.SymTarget
use parse.lexer.IntLit
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

// The kinds of binary operators, in the order of the `OPERATORS` in `reports.ks`.
comptime let BINARY: Array[Op, 18] = [
    Op.Add, Op.Sub, Op.Mul, Op.Div, Op.Rem, Op.BitAnd, Op.BitOr, Op.BitXor, Op.Shl, Op.Shr, Op.EqualTo, Op.NotEqual, Op.Less, Op.LessEq,
    Op.Greater, Op.GreaterEq, Op.And, Op.Or,
]

// The number of a binary operator there, or 18 for another node.
pub fn operator(kind: NodeKind) -> usize {
    match kind {
        NodeKind.Add => 0,
        NodeKind.Sub => 1,
        NodeKind.Mul => 2,
        NodeKind.Div => 3,
        NodeKind.Rem => 4,
        NodeKind.BitAnd => 5,
        NodeKind.BitOr => 6,
        NodeKind.BitXor => 7,
        NodeKind.Shl => 8,
        NodeKind.Shr => 9,
        NodeKind.EqualTo => 10,
        NodeKind.NotEqual => 11,
        NodeKind.Less => 12,
        NodeKind.LessEq => 13,
        NodeKind.Greater => 14,
        NodeKind.GreaterEq => 15,
        NodeKind.And => 16,
        NodeKind.Or => 17,
        _ => 18,
    }
}

// Of the types from `i8` to `usize`.
comptime let WIDTHS: Array[u32, 12] = [8, 16, 32, 64, 128, 64, 8, 16, 32, 64, 128, 64]

// The bits of an integer type, or 0 for another one.
pub fn int_width(ty: u32) -> u32 {
    if is_int(ty) { WIDTHS[checked (ty - check_types.I8).to_usize()] } else { 0 }
}

pub fn is_int(ty: u32) -> bool {
    ty >= check_types.I8 && ty <= check_types.USIZE
}

pub fn is_number(ty: u32) -> bool {
    ty >= check_types.I8 && ty <= check_types.F64
}

pub fn is_lanes(kind: Kind) -> bool {
    kind == Kind.Simd || kind == Kind.Mask
}

// The integer type with this name, or `NONE`.
pub fn int_named(name: u32) -> u32 {
    if !names.is_primitive(name) { return NONE }
    let ty = name - names.BOOL + check_types.BOOL
    if is_int(ty) { ty } else { NONE }
}

comptime let SHL_METHOD: u32 = names.SHL - names.ADD + names.ADD_METHOD

impl Checker {
    pub fn int_lit(self, f: File, token: u32) -> IntLit {
        files.int_at(f, self.part, token)
    }

    pub fn float_lit(self, f: File, token: u32) -> FloatLit {
        files.float_at(f, self.part, token)
    }

    // The character of a literal, as a number.
    pub fn char_lit(self, f: File, token: u32) -> u32 {
        let value = if token & tree.INNER != 0 {
            f.inner.chars[checked f.inner.list[checked files.inner_index(self.part, token)].value.to_usize()].value
        } else {
            f.tokens.chars[checked f.tokens.list[checked (self.part.token + token).to_usize()].value.to_usize()].value
        }
        value.to_u32()
    }

    // The place of the body, for types that are written in it.
    pub fn place(self) -> Place {
        Place(row: self.body.row, module: self.module, part: self.part, is_shown: true, is_form: false)
    }

    // An expression where the type `want` is needed, or anything if that is `NONE`. The type can still be another one.
    pub fn expr(inout self, inout h: Heads, s: Sources, f: File, id: u32, want: u32) -> Result[u32, Fail] {
        if want != NONE {
            let kind = h.pool.item(want).kind
            if check_types.is_place(kind) && !is_control_flow(self.node(f, id).kind) {
                if want == self.body.result { return self.returned_place(&h, s, f, id, want) }
                // An element that an iterator of std lends, as in `Some(x)`: the pointer to it goes on.
                let made = self.expr(&h, s, f, id, NONE)?
                let lent = self.body.node(made)
                return if lent.op == Op.Deref && self.ty(lent.a) == want { Ok(lent.a) } else { Err(Fail.Open) }
            }
        }
        let made = self.expr_value(&h, s, f, id, want)?
        if self.ends_here(made) { return Ok(self.never_as(&h, made, if want == NONE { check_types.UNIT } else { want })) }
        // The same value; it only promises less.
        if want != NONE && drops_marks(h, self.ty(made), want) { self.body.nodes[checked made.to_usize()].ty = want }
        let node = self.body.node(made)
        if node.op != Op.Call && node.op != Op.CallValue && node.op != Op.Try && node.op != Op.CallBuiltin { return Ok(made) }
        // A function that returns a place.
        let item = h.pool.item(node.ty)
        if !check_types.is_place(item.kind) { return Ok(made) }
        Ok(self.add(Op.Deref, made, 0, item.a, tree.Node(kind: NodeKind.Call, first: node.first, last: node.last, a: 0, b: 0)))
    }

    // Whether it is a call that does not come back: to a function that returns `Never`, `assert(false)`, an abort.
    fn ends_here(self, id: u32) -> bool {
        let node = self.body.node(id)
        if node.op != Op.CallBuiltin { return node.ty == check_types.NEVER }
        if node.a == names.ABORT { return true }
        if node.a != names.ASSERT { return node.ty == check_types.NEVER }
        let first = self.body.node(self.body.list(node.b + 1)[checked 0])
        first.op == Op.Bool && first.a == 0
    }

    // Such a call as an expression of type `ty`. The abort behind it tells the later stages that the function ends here.
    fn never_as(inout self, inout h: Heads, call: u32, ty: u32) -> u32 {
        self.body.nodes[checked call.to_usize()].ty = check_types.UNIT
        let node = self.body.node(call)
        let at = tree.Node(kind: NodeKind.Call, first: node.first, last: node.last, a: 0, b: 0)
        let base = self.waiting.len()
        self.waiting.push(call)
        if !self.ends[checked call.to_usize()] {
            let abort = self.builtin(&h, names.ABORT, self.waiting.len(), check_types.UNIT, at)
            self.waiting.push(abort)
        }
        self.end_block(base, NONE, ty, at)
    }

    // A call of a function that only the compiler knows, without types, with the arguments that wait from `base` on.
    pub fn builtin(inout self, inout h: Heads, name: u32, base: usize, ty: u32, at: tree.Node) -> u32 {
        h.pool.start()
        let none = h.pool.end(Kind.Tuple, 0)
        let start = self.push_extra(none)
        let _ = self.end_list(base)
        self.add(Op.CallBuiltin, name, start, ty, at)
    }

    fn expr_value(inout self, inout h: Heads, s: Sources, f: File, id: u32, want: u32) -> Result[u32, Fail] {
        let node = self.node(f, id)
        if node.kind == NodeKind.Field || node.kind == NodeKind.TupleField || node.kind == NodeKind.Index {
            if self.is_standing(id) { return self.local_place(h, self.standing.1, node) }
            let made = self.table_part(&h, s, f, id, node, want)?
            if made != NONE { return Ok(made) }
        }
        match node.kind {
            NodeKind.Int => self.int(f, node, false, want),
            NodeKind.Float => {
                let suffix = self.float_lit(f, node.last).suffix
                if suffix == names.NO_NAME { return Ok(self.add(Op.Float, 0, 0, if want == check_types.F32 { want } else { check_types.F64 }, node)) }
                if suffix != names.F64 && suffix != names.F64 - 1 { return Err(self.wrong_name(Wrong.FloatSuffix, node, suffix)) }
                Ok(self.add(Op.Float, 0, 0, suffix - names.BOOL + check_types.BOOL, node))
            }
            NodeKind.Bool => Ok(self.add(Op.Bool, node.a, 0, check_types.BOOL, node)),
            NodeKind.Char => Ok(self.add(Op.Char, self.char_lit(f, node.last), 0, check_types.CHAR, node)),
            NodeKind.Str => Ok(self.add(Op.Str, 0, 0, check_types.STR, node)),
            NodeKind.Unit => Ok(self.add(Op.Unit, 0, 0, check_types.UNIT, node)),
            NodeKind.FStr => Err(self.wrong(Wrong.FStr, node)),
            NodeKind.Name => if self.is_standing(id) { self.local_place(h, self.standing.1, node) } else { self.name(&h, s, f, id, node, want) },
            NodeKind.TypeName => self.applied_name(&h, s, f, id, node),
            NodeKind.Comptime => self.comptime_value(&h, s, node, want),
            NodeKind.Checked => {
                let made = self.expr(&h, s, f, node.a, want)?
                let inner = self.body.node(made)
                let at = tree.Node(kind: NodeKind.Checked, first: inner.first, last: inner.last, a: 0, b: 0)
                Ok(self.add(Op.Checked, made, 0, inner.ty, at))
            }
            NodeKind.Neg => self.unary(&h, s, f, id, node, want),
            NodeKind.Not => self.unary(&h, s, f, id, node, want),
            NodeKind.If => self.if_else(&h, s, f, node, want),
            NodeKind.Block => self.block(&h, s, f, id, want),
            NodeKind.ValueBlock => self.block(&h, s, f, id, want),
            NodeKind.Unsafe => {
                let made = self.marked_block(&h, s, f, node, want, check_bodies.IN_UNSAFE)?
                let inner = self.body.node(made)
                Ok(self.add(Op.Block, inner.a, 0, inner.ty, node))
            }
            NodeKind.Relaxed => {
                let made = self.marked_block(&h, s, f, node, want, check_bodies.IN_RELAXED)?
                Ok(self.add(Op.Relaxed, made, 0, self.ty(made), node))
            }
            NodeKind.Region => self.region_block(&h, s, f, node, want),
            NodeKind.TaskGroup => self.group_block(&h, s, f, node, want),
            NodeKind.CancelShield => self.shield_block(&h, s, f, node, want),
            NodeKind.ParFor => self.par_for(&h, s, f, node, want),
            NodeKind.VectorFor => self.vector_for(&h, s, f, node),
            NodeKind.Return => self.returned(&h, s, f, node),
            NodeKind.Break => self.jump(node),
            NodeKind.Continue => self.jump(node),
            NodeKind.Try => self.try_value(&h, s, f, node),
            NodeKind.Match => self.match_value(&h, s, f, node, want),
            NodeKind.Field => self.member(&h, s, f, id, node, want),
            NodeKind.TupleField => self.tuple_part(&h, s, f, node),
            NodeKind.Index => self.index(&h, s, f, id, node),
            NodeKind.Slice => self.slice(&h, s, f, node),
            NodeKind.Tuple => self.tuple(&h, s, f, node, want),
            NodeKind.Array => self.array(&h, s, f, node, want),
            NodeKind.StructLit => self.struct_node(&h, s, f, id, node, want),
            NodeKind.Call => self.call(&h, s, f, id, node, want),
            NodeKind.CallValue => self.call_value(&h, s, f, node),
            NodeKind.Closure => self.closure(&h, s, f, id, want),
            NodeKind.MethodCall => {
                let made = self.method_call(&h, s, f, id, node, want)?
                let name = f.tree.number(self.part, node.b)
                if (name == SHL_METHOD || name == SHL_METHOD + 1) && self.op(made) == Op.Call {
                    let args = self.body.list(self.body.node(made).b)
                    if args.len() == 2 {
                        let (of, by) = (args[0], args[1])
                        let written = self.given(f, f.tree.number(self.part, node.b + 3 + f.tree.number(self.part, node.b + 1))).value
                        self.check_shift(&h, f, self.ty(of), self.node(f, written), by)?
                    }
                }
                Ok(made)
            }
            NodeKind.Move => {
                let made = self.expr(&h, s, f, node.a, want)?
                if !self.is_place(made) { return Ok(made) }
                let moved = self.moved(&h, s, made, moves.AS_MOVE, node)?
                if self.op(moved) == Op.Move {
                    self.body.nodes[checked moved.to_usize()].first = node.first
                    self.body.nodes[checked moved.to_usize()].last = node.last
                }
                Ok(moved)
            }
            _ => {
                let op = operator(node.kind)
                if op < 18 { self.binary(&h, s, f, id, node, op, want) } else { Err(Fail.Open) }
            }
        }
    }

    fn marked_block(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, want: u32, flag: u32) -> Result[u32, Fail] {
        let before = self.flags
        self.flags |= flag
        let made = self.block(&h, s, f, node.a, want)
        self.flags = before
        made
    }

    // An integer, behind a `-` if it `is_negated`.
    fn int(inout self, f: File, node: tree.Node, is_negated: bool, want: u32) -> Result[u32, Fail] {
        let lit = self.int_lit(f, node.last)
        var ty = if want != NONE && is_int(want) { want } else { check_types.I64 }
        if lit.suffix != names.NO_NAME {
            ty = int_named(lit.suffix)
            if ty == NONE { return Err(self.wrong_name(Wrong.IntSuffix, node, lit.suffix)) }
        }
        let bits = int_width(ty)
        let most = if check_types.is_signed(ty) { (1u128 << (bits - 1).to_u128()) - (if is_negated { 0u128 } else { 1u128 }) } else { !0u128 >> (128 - bits).to_u128() }
        if lit.value > most {
            var e = BodyError.new(Wrong.TooLarge, node.first, node.last)
            e.ty = ty
            e.number = if is_negated { 1 } else { 0 }
            return Err(self.fail(e))
        }
        let made = self.add(Op.Int, 0, 0, ty, node)
        if self.in_requires && !is_negated { let _ = self.literals.insert(made, lit.value) }
        Ok(made)
    }

    pub fn name(inout self, inout h: Heads, s: Sources, f: File, id: u32, node: tree.Node, want: u32) -> Result[u32, Fail] {
        let name = node.a
        if h.code.probe_name != names.NO_NAME && name == h.code.probe_name {
            self.record_scope_probe(&h)
            return Err(Fail.Reported)
        }
        match self.use_local(name) {
            Some(lid) => {
                if h.code.record_syms { self.note_local_use(&h, f, lid, name, node.first) }
                return self.local_place(h, lid, node)
            }
            None => {}
        }
        let known = self.named_value(&h, s, f, NONE, name, names.NO_NAME, node)?
        if known != NONE { return Ok(known) }
        if name >= names.SOME && name <= names.ERR {
            let row = if name <= names.NONE_VARIANT { self.std.option } else { self.std.result }
            match h.member_of(s, row, name) {
                Some(variant) => {
                    if h.code.record_syms {
                        self.note_sym_tok(&h, f, node.first, SymTarget(kind: SymKind.Variant, row: row, index: variant.number, name: name), false)
                    }
                    return self.unit_variant(&h, s, f, id, row, variant, check_calls.Named(qualifier: names.NO_NAME, name: name, from: 0, count: 0), want)
                }
                None => return Err(Fail.Open),
            }
        }
        let of = variant_owner(h, s, self.which, name)
        if of != names.NO_NAME {
            var e = BodyError.new(Wrong.Unqualified, node.first, node.last)
            e.name = name
            e.other = of
            return Err(self.fail(e))
        }
        let row = h.find_fn(s, self.place(), id, name, names.NO_NAME)?
        if row != NO_ROW {
            let made = self.fn_value(&h, s, node, row, want)?
            if made != NONE {
                if h.code.record_syms {
                    self.note_sym_tok(&h, f, node.first, SymTarget(kind: SymKind.Decl, row: row, index: 0, name: name), false)
                }
                return Ok(made)
            }
        }
        Err(self.wrong_name(Wrong.Undefined, node, name))
    }

    pub fn local_place(inout self, h: Heads, id: u32, node: tree.Node) -> Result[u32, Fail] {
        if self.states[checked id.to_usize()] & check_bodies.BROKEN != 0 { return Err(Fail.Reported) }
        let ty = self.body.locals[checked id.to_usize()].ty
        if self.states[checked id.to_usize()] & check_bodies.VIRTUAL != 0 {
            for of in self.virtuals.iter().rev() {
                if of.local != id { continue }
                if of.kind == check_columns.LENDS { return Err(self.whole_element(node, self.body.locals[checked id.to_usize()].name)) }
                return Ok(self.add(Op.Index, of.list, self.add(Op.Local, of.index, 0, check_types.USIZE, node), ty, node))
            }
        }
        let made = self.add(Op.Local, id, 0, ty, node)
        // A name for an element that an iterator lends is the element.
        let item = h.pool.item(ty)
        if check_types.is_place(item.kind) { return Ok(self.add(Op.Deref, made, 0, item.a, node)) }
        Ok(made)
    }

    fn unary(inout self, inout h: Heads, s: Sources, f: File, id: u32, node: tree.Node, want: u32) -> Result[u32, Fail] {
        let inner = self.node(f, node.a)
        let is_neg = node.kind == NodeKind.Neg
        let made = if is_neg && inner.kind == NodeKind.Int { self.int(f, inner, true, want)? } else { self.expr(&h, s, f, node.a, want)? }
        let ty = self.ty(made)
        let is_plain = if is_neg { check_types.is_signed(ty) || check_types.is_float(ty) } else { ty == check_types.BOOL || is_int(ty) }
        if !is_plain { return if is_lanes(h.pool.item(ty).kind) { self.lane_unary(h, node, made) } else { self.unary_call(&h, s, id, node, made) } }
        Ok(self.add(if is_neg { Op.Neg } else { Op.Not }, made, 0, ty, node))
    }

    // The integer type that an operand gives the other one: that of a suffix or a local, or `NONE`.
    pub fn int_hint(inout self, f: File, id: u32) -> u32 {
        let node = self.node(f, id)
        match node.kind {
            NodeKind.Int => {
                let suffix = self.int_lit(f, node.last).suffix
                if suffix == names.NO_NAME { NONE } else { int_named(suffix) }
            }
            NodeKind.Name => {
                match self.use_local(node.a) {
                    Some(local) => {
                        let ty = self.body.locals[checked local.to_usize()].ty
                        if is_int(ty) { ty } else { NONE }
                    }
                    None => NONE,
                }
            }
            NodeKind.Neg => self.int_hint(f, node.a),
            NodeKind.Not => self.int_hint(f, node.a),
            NodeKind.Checked => self.int_hint(f, node.a),
            _ => {
                // A comparison has another type than its numbers.
                if operator(node.kind) >= 10 { return NONE }
                let left = self.int_hint(f, node.a)
                if left != NONE || node.kind == NodeKind.Shl || node.kind == NodeKind.Shr { left } else { self.int_hint(f, node.b) }
            }
        }
    }

    // Whether an expression consists of numbers without a type, and each of them can be a `ty`.
    fn fits_numbers(self, f: File, id: u32, ty: u32) -> bool {
        let node = self.node(f, id)
        match node.kind {
            NodeKind.Int => is_int(ty) && self.int_lit(f, node.last).suffix == names.NO_NAME,
            NodeKind.Float => check_types.is_float(ty) && self.float_lit(f, node.last).suffix == names.NO_NAME,
            NodeKind.Neg => (check_types.is_signed(ty) || check_types.is_float(ty)) && self.fits_numbers(f, node.a, ty),
            NodeKind.Not => is_int(ty) && self.fits_numbers(f, node.a, ty),
            // A comparison has another type than its numbers.
            _ => operator(node.kind) < 10 && self.fits_numbers(f, node.a, ty) && self.fits_numbers(f, node.b, ty),
        }
    }

    fn binary(inout self, inout h: Heads, s: Sources, f: File, id: u32, node: tree.Node, op: usize, want: u32) -> Result[u32, Fail] {
        let is_shift = node.kind == NodeKind.Shl || node.kind == NodeKind.Shr
        var hint = NONE
        if want != NONE && (is_number(want) || (!is_shift && is_lanes(h.pool.item(want).kind))) { hint = want }
        if hint == NONE { hint = self.int_hint(f, node.a) }
        if hint == NONE && !is_shift { hint = self.int_hint(f, node.b) }
        var l = self.expr(&h, s, f, node.a, hint)?
        var ty = self.ty(l)
        let written = self.node(f, node.b)
        if written.kind == NodeKind.Checked && !is_int(ty) { return Err(self.wrong(Wrong.UselessChecked, written)) }
        let r = self.expr(&h, s, f, node.b, if is_shift && is_int(ty) { NONE } else { ty })?
        let other = self.ty(r)
        if is_shift {
            let _ = self.check_shift(&h, f, ty, written, r)?
        }
        if is_lanes(h.pool.item(ty).kind) { return self.lane_binary(&h, BINARY[checked op], op, l, r, node) }
        if !is_shift && ty != other && self.fits_numbers(f, node.a, other) {
            // `12 + f(x)`: only now is it known what type the number needs. Without this it would be an error.
            l = self.expr(&h, s, f, node.a, other)?
            ty = self.ty(l)
        }
        if is_shift && is_int(ty) {
            if !is_int(other) { return Err(self.wrong_type(Wrong.ShiftAmount, written, other)) }
        } else if ty != other {
            var e = BodyError.new(Wrong.OpTypes, node.first, node.last)
            e.ty = ty
            e.ty2 = other
            e.number = op.wrapping_to_u32()
            e.node = if ty == check_types.STR { node.b } else { node.a }
            return Err(self.fail(e))
        }
        self.binary_of(&h, s, id, node, op, l, r)
    }

    // The same for two values of a type that fits.
    pub fn binary_of(inout self, inout h: Heads, s: Sources, id: u32, node: tree.Node, op: usize, l: u32, r: u32) -> Result[u32, Fail] {
        let ty = self.ty(l)
        let made = BINARY[checked op]
        if is_lanes(h.pool.item(ty).kind) { return self.lane_binary(&h, made, op, l, r, node) }
        let is_logical = made == Op.And || made == Op.Or
        if !is_logical && has_operator_traits(h.pool.item(ty).kind, ty) { return self.operator_call(&h, s, id, node, op, l, r) }
        let which = self.which
        let _ = self.check_compared(h, s.file(which), made, l, r, node)?
        if op < 5 {
            if !is_number(ty) { return Err(self.wrong(Wrong.Arithmetic, node)) }
        } else if op < 8 {
            if !is_int(ty) && ty != check_types.BOOL { return Err(self.wrong(Wrong.Bitwise, node)) }
        } else if op < 10 {
            if !is_int(ty) { return Err(self.wrong(Wrong.ShiftLeft, node)) }
        } else if is_logical {
            if ty != check_types.BOOL { return Err(self.wrong(Wrong.Logical, node)) }
        }
        Ok(self.add(made, l, r, if op < 10 { ty } else { check_types.BOOL }, node))
    }

    fn if_else(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, want: u32) -> Result[u32, Fail] {
        let c = self.expr(&h, s, f, node.a, check_types.BOOL)?
        if self.ty(c) != check_types.BOOL { return Err(self.wrong(Wrong.NoBool, self.node(f, node.a))) }
        let (block, other) = (f.tree.number(self.part, node.b), f.tree.number(self.part, node.b + 1))
        match self.known_bool(h, f, c) {
            Some(is_taken) => {
                self.skips_branch = true
                if !is_taken {
                    if other == NONE { return Ok(self.add(Op.Unit, 0, 0, check_types.UNIT, node)) }
                    let made = self.expr(&h, s, f, other, want)?
                    self.body.nodes[checked made.to_usize()].first = node.first
                    self.body.nodes[checked made.to_usize()].last = node.last
                    return Ok(made)
                }
                let made = self.block(&h, s, f, block, if other == NONE { check_types.UNIT } else { want })?
                if other == NONE { let _ = self.check_tail_used(&h, s, f, block, made)? }
                let inner = self.body.node(made)
                return Ok(self.add(Op.Block, inner.a, 0, inner.ty, node))
            }
            None => {}
        }
        let flags = self.flags
        self.flags |= check_bodies.IN_BRANCH
        let made = self.branches(&h, s, f, node, c, want)
        self.flags = flags
        made
    }

    // The same where the condition is not known: it is the node `c`.
    fn branches(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, c: u32, want: u32) -> Result[u32, Fail] {
        let (block, other) = (f.tree.number(self.part, node.b), f.tree.number(self.part, node.b + 1))
        let r = self.block(&h, s, f, block, if other == NONE { check_types.UNIT } else if want == NONE { self.type_from(&h, s, f, block, other)? } else { want })
        if r.is_err() {
            // The other branch has its own errors, unless the first one ends the check.
            if self.flags & check_bodies.IN_PEEK == 0 && self.pending.is_none() && other != NONE { self.look_for_errors(&h, s, f, other, want, want != NONE) }
            return r
        }
        let then = r?
        let base = self.body.extra.len().wrapping_to_u32()
        if other == NONE {
            let _ = self.check_tail_used(&h, s, f, block, then)?
            self.body.extra.push(then)
            self.body.extra.push(NONE)
            return Ok(self.add(Op.If, c, base, check_types.UNIT, node))
        }
        let then_ends = self.ends[checked then.to_usize()]
        let made = self.expr(&h, s, f, other, if then_ends { want } else { self.ty(then) })?
        let _ = self.check_conditions(h, f, c, made)?
        let (ty, other_ty) = (self.ty(then), self.ty(made))
        if !then_ends && !self.ends[checked made.to_usize()] && ty != other_ty {
            let at = self.node(f, other)
            var e = BodyError.new(Wrong.Branches, at.first, at.last)
            e.ty = ty
            e.ty2 = other_ty
            return Err(self.fail(e))
        }
        let start = self.push_extra(then)
        self.body.extra.push(made)
        Ok(self.add(Op.If, c, start, if then_ends { other_ty } else { ty }, node))
    }

    // Whether nothing in an expression says which type it has: numbers without one, and `None`.
    pub fn is_untyped(self, f: File, id: u32) -> bool {
        self.can_have(f, id, fn(at) => self.is_none(f, at) || self.fits_numbers(f, at, check_types.I64) || self.fits_numbers(f, at, check_types.F64))
    }

    // Whether one that is untyped can be a `ty`.
    pub fn can_be(self, h: Heads, f: File, id: u32, ty: u32) -> bool {
        let item = h.pool.item(ty)
        let is_option = item.kind == Kind.Declared && item.row() == self.std.option
        self.can_have(f, id, fn(at) => if self.is_none(f, at) { is_option } else { self.fits_numbers(f, at, ty) })
    }

    fn is_none(self, f: File, id: u32) -> bool {
        let node = self.node(f, id)
        node.kind == NodeKind.Name && node.a == names.NONE_VARIANT
    }

    // Whether `fits` holds for all that the value of an expression can be.
    fn can_have(self, f: File, id: u32, fits: fn(u32) -> bool) -> bool {
        let node = self.node(f, id)
        match node.kind {
            NodeKind.ValueBlock => self.can_have(f, f.tree.number(self.part, node.a + node.b - 1), fits),
            NodeKind.If => {
                let other = f.tree.number(self.part, node.b + 1)
                other != NONE && self.can_have(f, f.tree.number(self.part, node.b), fits) && self.can_have(f, other, fits)
            }
            _ => fits(id),
        }
    }

    // The type that branch `id` needs because the branch `other` has it, or `NONE`.
    fn type_from(inout self, inout h: Heads, s: Sources, f: File, id: u32, other: u32) -> Result[u32, Fail] {
        if !self.is_untyped(f, id) || self.is_untyped(f, other) { return Ok(NONE) }
        let ty = self.value_type(&h, s, f, other, None)?
        Ok(if ty != NONE && self.can_be(h, f, id, ty) { ty } else { NONE })
    }

    fn returned(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node) -> Result[u32, Fail] {
        if self.in_place.is_some() { return Err(self.column_error(check_columns.RETURNS, node, names.NO_NAME)) }
        if self.flags & check_bodies.IN_PAR != 0 { return Err(self.wrong(Wrong.ParReturn, node)) }
        if self.flags & check_bodies.IN_DEFER != 0 { return Err(self.wrong(Wrong.ReturnInDefer, node)) }
        let result = self.body.result
        if result == check_types.NEVER { return Err(self.wrong(Wrong.ReturnNever, node)) }
        if node.a == NONE {
            if result != check_types.UNIT { return Err(self.wrong(Wrong.NoReturnValue, node)) }
            return Ok(self.add(Op.Return, NONE, 0, result, node))
        }
        let made = self.owned(&h, s, f, node.a, result, mistakes.RETURN)?
        if self.ty(made) != result { return Err(self.mismatch(h, f, node.a, result, made, mistakes.RETURN)) }
        Ok(self.add(Op.Return, made, 0, result, node))
    }
}

// Those whose parts have the type that is wanted of all.
pub fn is_control_flow(kind: NodeKind) -> bool {
    match kind {
        NodeKind.If => true,
        NodeKind.Match => true,
        NodeKind.Block => true,
        NodeKind.ValueBlock => true,
        NodeKind.Unsafe => true,
        NodeKind.Relaxed => true,
        NodeKind.Region => true,
        NodeKind.TaskGroup => true,
        NodeKind.CancelShield => true,
        NodeKind.Return => true,
        NodeKind.Break => true,
        NodeKind.Continue => true,
        _ => false,
    }
}

// Whether a value of the type is one of the type `want` too: a `Box[fn]` that promises more, as `Box[fn() + Sync]` does for `Box[fn()]`.
fn drops_marks(h: Heads, ty: u32, want: u32) -> bool {
    let (has, wanted) = (h.pool.item(ty), h.pool.item(want))
    if ty == want || has.kind != Kind.BoxedFn || wanted.kind != Kind.BoxedFn || wanted.a & !has.a != 0 { return false }
    h.pool.list(has)[..] == h.pool.list(wanted)[..]
}

fn has_operator_traits(kind: Kind, ty: u32) -> bool {
    ty == check_types.STR || check_types.is_param(kind) || kind == Kind.Declared || kind == Kind.Tuple || kind == Kind.Array || kind == Kind.Slice || kind == Kind.SliceMut
}

// The name of the first `enum` in a file with this variant. Only for names that mean nothing else.
pub fn variant_owner(h: Heads, s: Sources, which: FileId, name: u32) -> u32 {
    let first = h.decls.files[checked which].first
    for i in 0..s.file(which).tree.parts.len() {
        let row = h.decls.rows[checked first.plus(i.wrapping_to_u32())]
        if row.kind != NodeKind.Enum || row.flags & decls.WRONG != 0 { continue }
        let part = s.file(which).tree.parts[checked i]
        let (from, count) = s.file(which).tree.inside(part, s.file(which).tree.declaration(part))
        for v in 0..count { if s.file(which).tree.node(part, s.file(which).tree.number(part, from + v)).a == name { return row.name } }
    }
    names.NO_NAME
}
