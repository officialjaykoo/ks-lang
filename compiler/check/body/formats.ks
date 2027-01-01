// F-strings: `f"..".to_string()`, `buf.write_format(f"..")` and `io.println(f"..")`, and `show` and `debug` of a tuple that has no
// `impl` for them.
//
// An f-string becomes a block of calls, one for each piece, so nothing of it is left to do when the program runs. What it is written
// to is found once, before the pieces. A type parameter has no calls of its own in a line that is printed, as those depend on the
// type: an instance of such a body is always checked again (`Question.Prints`).

use base.ids.NO_ROW
use base.names
use check.ty.bounds
use check.body.check_calls.Mark
use check.body.check_bodies.Checker
use check.decl.decls.STD
use check.body.check_exprs
use check.decl.heads
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir
use check.body.hir.Op
use check.body.hir.Question
use check.borrow.loan_calls
use check.decl.lookup
use check.decl.lookup.Method
use check.body.methods.Counts
use check.body.methods.method_item
use check.body.methods.Written
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files
use parse.files.File
use parse.fstr
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

// What stands behind the `:` of a placeholder.
@derive(Copy)
type Format {
    flags: u32,
    fill: u32,
    width: u64,
    precision: u64,
}

// Where a line that is printed goes: the `Io` and the line, both places.
@derive(Copy)
type Line {
    io: u32,
    line: u32,
}

// The next `{..}` in a text from byte `from` on, as its first and last byte. `{{` is none.
pub fn next_braces(text: Str, from: usize) -> Option[(usize, usize)] {
    let bytes = text.as_bytes()
    var i = from
    while i < bytes.len() {
        if bytes[i] != 123u8 {
            i += 1
            continue
        }
        let next = if i + 1 < bytes.len() { bytes[i + 1] } else { 32u8 }
        if next == 123u8 {
            i += 2
            continue
        }
        if next == 32u8 || next == 9u8 || next == 10u8 || next == 12u8 || next == 13u8 {
            i += 1
            continue
        }
        var depth = 0usize
        for k in i..bytes.len() {
            if bytes[k] == 123u8 { depth += 1 }
            if bytes[k] == 125u8 { depth -= 1 }
            if depth == 0 { return Some((i, k)) }
        }
        i += 1
    }
    None
}

impl Checker {
    // The methods of an f-string itself.
    pub fn fstr_method(inout self, inout h: Heads, s: Sources, f: File, c: Written) -> Result[u32, Fail] {
        let node = self.node(f, c.id)
        if c.name != names.TO_STRING || c.count > 0 || c.types > 0 { return Err(self.wrong_name(Wrong.FStrMethod, node, c.name)) }
        let parts = self.node(f, c.base)
        var room = 0u128
        for i in 0..parts.b {
            let piece = self.node(f, f.tree.number(self.part, parts.a + i))
            room += if piece.kind == NodeKind.FStrText { self.piece_text(f, piece).byte_len().to_u128() } else { 24u128 }
        }
        if room < 16u128 { room = 16 }
        let base = self.waiting.len()
        let of = self.string_type(&h)
        let buf = self.add_local(names.NO_NAME, of, hir.IS_VAR)
        let size = self.int_node(&h, check_types.USIZE, room, node)
        let made = self.string_call(&h, names.WITH_CAPACITY, of, [size][..], of, node)?
        self.waiting.push(self.add(Op.Let, buf, made, check_types.UNIT, node))
        let place = self.add(Op.Local, buf, 0, of, node)
        self.write_parts(&h, s, f, place, parts, node)?
        let tail = self.add(Op.Move, self.add(Op.Local, buf, 0, of, node), 0, of, node)
        Ok(self.end_block(base, tail, of, node))
    }

    // `buf.write_format(f"..")` of a `String`, a place to print to, or a tuple without an `impl`, or `None` if `c` is no such call.
    pub fn format_call(inout self, inout h: Heads, s: Sources, f: File, c: Written, made: u32, before: Counts) -> Result[Option[u32], Fail] {
        let ty = self.ty(made)
        let item = h.pool.item(ty)
        let is_write = c.name == names.WRITE_FORMAT
        let prints = !is_write && is_print(c.name) && bounds.implements(&h, s, h.decls.std_item(names.IO), ty)?
        var value = tree.Node(kind: NodeKind.Unit, first: 0, last: 0, a: 0, b: 0)
        if c.count == 1 { value = self.node(f, self.given(f, f.tree.number(self.part, c.from)).value) }
        if (is_write || prints) && value.kind == NodeKind.Str { self.check_no_placeholder(&h, s, f, value)? }
        let node = self.node(f, c.id)
        if is_write && item.kind == Kind.Declared && item.row() == self.std.string {
            if c.count != 1 { return Err(self.wrong_count(Wrong.FormatCount, node, c.name, 1, c.count)) }
            if value.kind != NodeKind.FStr { return Err(self.wrong(Wrong.FormatArg, self.node(f, f.tree.number(self.part, c.from)))) }
            self.back_to(before)
            let place = self.place_of(&h, s, f, c.base)?
            self.check_written(&h, f, place, c)?
            let base = self.waiting.len()
            let buf = self.settled(place, has_value(f, self.part, value))?
            self.write_parts(&h, s, f, buf, value, node)?
            return Ok(Some(self.end_block(base, NONE, check_types.UNIT, node)))
        }
        if prints && value.kind == NodeKind.FStr { return Ok(Some(self.print_parts(&h, s, f, c, made, value)?)) }
        if item.kind == Kind.Tuple && (c.name == names.SHOW_METHOD || c.name == names.DEBUG_METHOD) && (h.pool.list(item).len() > 12 || loan_calls.holds_lent(h, ty)) {
            return Ok(Some(self.tuple_shown(&h, s, f, c, made)?))
        }
        Ok(None)
    }

    // Whether a place can be written to. Unlike for other methods, there is one error for all that cannot.
    fn check_written(inout self, inout h: Heads, f: File, place: u32, c: Written) -> Result[(), Fail] {
        let at = self.node(f, c.base)
        let root = self.start_of(place)
        let writable = self.check_writable(h, f, place, c.base, at)
        let is_wrong = writable.is_err()
        if root.op != Op.Local { return writable }
        let local = self.body.locals[checked root.a.to_usize()]
        if !is_wrong { self.check_in_place(place, at)? }
        if !is_wrong && (local.flags & hir.IS_VAR != 0 || self.check_captured(h, place, at)?) { return Ok(()) }
        var e = BodyError.new(Wrong.ImmutableReceiver, at.first, at.last)
        e.name = local.name
        e.other = c.name
        e.number = if h.pool.item(local.ty).kind == Kind.SliceMut { 1 } else { 0 }
        Err(self.fail(e))
    }

    // A place for any number of uses. Its calls run now, as statements that wait, and so does each index that runs code, or that
    // another expression could change before the last use (`changes`).
    fn settled(inout self, place: u32, changes: bool) -> Result[u32, Fail] {
        let node = self.body.node(place)
        let at = tree.Node(kind: NodeKind.Index, first: node.first, last: node.last, a: 0, b: 0)
        match node.op {
            Op.Local => Ok(place),
            Op.Field => {
                let base = self.settled(node.a, changes)?
                Ok(if base == node.a { place } else { self.add(Op.Field, base, node.b, node.ty, at) })
            }
            Op.CallPlace => Ok(self.kept_now(node.a)),
            Op.Deref => {
                let of = self.op(node.a)
                let base = if of == Op.Local || of == Op.Field || of == Op.Index || of == Op.Deref { self.settled(node.a, changes)? } else { self.kept_now(node.a) }
                Ok(if base == node.a { place } else { self.add(Op.Deref, base, node.b, node.ty, at) })
            }
            Op.Index => {
                let writes = self.may_write(node.b)?
                let base = self.settled(node.a, changes || writes)?
                if !writes && (!changes || self.is_fixed(node.b)) {
                    return Ok(if base == node.a { place } else { self.add(Op.Index, base, node.b, node.ty, at) })
                }
                let index = self.kept_now(node.b)
                Ok(self.add(Op.Index, base, index, node.ty, at))
            }
            _ => Err(Fail.Open),
        }
    }

    // Puts a value in a new local, as a statement that waits. If it is `checked`, so is the local.
    fn kept_now(inout self, value: u32) -> u32 {
        let node = self.body.node(value)
        let at = tree.Node(kind: NodeKind.Name, first: node.first, last: node.last, a: 0, b: 0)
        let local = self.add_local(names.NO_NAME, node.ty, 0)
        self.waiting.push(self.add(Op.Let, local, value, check_types.UNIT, at))
        self.like(node.op, self.add(Op.Local, local, 0, node.ty, at), at)
    }

    // Whether an index has the same value whatever runs before it.
    fn is_fixed(self, index: u32) -> bool {
        var node = self.body.node(index)
        if node.op == Op.Checked { node = self.body.node(node.a) }
        if node.op == Op.Int || node.op == Op.Value { return true }
        if node.op != Op.Local { return false }
        let flags = self.body.locals[checked node.a.to_usize()].flags
        flags & hir.IS_VAR == 0 && (flags & hir.IS_CAPTURED == 0 || flags & (hir.IS_MOVE | hir.IS_COPIED) != 0)
    }

    fn string_type(self, inout h: Heads) -> u32 {
        h.pool.start()
        h.pool.end_row(Kind.Declared, self.std.string)
    }

    fn int_node(inout self, inout h: Heads, ty: u32, value: u128, at: tree.Node) -> u32 {
        let id = h.pool.int(ty, value)
        self.add(Op.Value, id, 0, ty, at)
    }

    fn str_node(inout self, inout h: Heads, text: Str, at: tree.Node) -> u32 {
        let id = h.pool.str_value(text)
        self.add(Op.Value, id, 0, check_types.STR, at)
    }

    // A call of a function or method of `String`, whose type is `of`.
    fn string_call(inout self, inout h: Heads, name: u32, of: u32, args: Slice[u32], ty: u32, at: tree.Node) -> Result[u32, Fail] {
        let row = lookup.own(h, STD, self.std.string.n, name)
        if row == NO_ROW { return Err(Fail.Open) }
        let base = self.waiting.len()
        for arg in args { self.waiting.push(arg) }
        let start = self.end_list(base)
        let callee = method_item(&h, Method(row: row, of: NO_ROW, imp: h.decls.rows[checked row].owner, own: NONE), of, name)
        Ok(self.add(Op.Call, callee, start, ty, at))
    }

    // A call of a function of std that programs cannot use, as a statement that waits.
    fn push_own_call(inout self, inout h: Heads, name: u32, type_args: Slice[u32], args: Slice[u32], at: tree.Node) -> Result[(), Fail] {
        let row = h.decls.std_own(name)
        if row == NO_ROW { return Err(Fail.Open) }
        h.pool.start()
        for arg in type_args { h.pool.push(arg) }
        let callee = h.pool.end_row(Kind.FnItem, row)
        let base = self.waiting.len()
        for arg in args { self.waiting.push(arg) }
        let start = self.end_list(base)
        self.waiting.push(self.add(Op.Call, callee, start, check_types.UNIT, at))
        Ok(())
    }

    fn inout_of(inout self, place: u32) -> u32 {
        let node = self.body.node(place)
        self.add(Op.Inout, place, 0, node.ty, tree.Node(kind: NodeKind.Name, first: node.first, last: node.last, a: 0, b: 0))
    }

    fn piece_text(self, f: File, piece: tree.Node) -> String {
        var text = String.new()
        fstr.unescaped(files.text_at(f, self.part, piece.first)[checked piece.a.to_usize()..piece.b.to_usize()], &text)
        text
    }

    fn format_of(self, f: File, piece: tree.Node) -> Format {
        if piece.kind != NodeKind.FStrFormat { return Format(flags: 0, fill: 32, width: 0, precision: 0) }
        let number = fn(i: u32) => f.tree.number(self.part, piece.b + 2 + i)
        Format(flags: number(0), fill: number(1), width: tree.join_u64(number(2), number(3)), precision: tree.join_u64(number(4), number(5)))
    }

    // Adds the statements that write the pieces of the f-string `parts` to the `String` at `buf`.
    fn write_parts(inout self, inout h: Heads, s: Sources, f: File, buf: u32, parts: tree.Node, node: tree.Node) -> Result[(), Fail] {
        for i in 0..parts.b {
            let id = f.tree.number(self.part, parts.a + i)
            let piece = self.node(f, id)
            if piece.kind == NodeKind.FStrText {
                let text = self.piece_text(f, piece)
                self.push_text_to(&h, buf, text.as_str(), node)?
                continue
            }
            let value = self.expr(&h, s, f, piece.a, NONE)?
            let at = tree.Node(kind: NodeKind.FStrValue, first: tree.PIECE | id, last: tree.PIECE | id, a: 0, b: 0)
            self.write_value(&h, s, f, buf, piece.a, value, self.format_of(f, piece), at)?
        }
        Ok(())
    }

    fn push_text_to(inout self, inout h: Heads, buf: u32, text: Str, at: tree.Node) -> Result[(), Fail] {
        if text.is_empty() { return Ok(()) }
        let args = [self.inout_of(buf), self.str_node(&h, text, at)]
        self.waiting.push(self.string_call(&h, names.PUSH_STR, self.ty(buf), args[..], check_types.UNIT, at)?)
        Ok(())
    }

    fn write_value(inout self, inout h: Heads, s: Sources, f: File, buf: u32, id: u32, value: u32, format: Format, at: tree.Node) -> Result[(), Fail] {
        let ty = self.ty(value)
        let has_width = format.flags & tree.HAS_WIDTH != 0
        var start = NONE
        if has_width {
            let len = self.string_call(&h, names.BYTE_LEN, self.ty(buf), [self.again(buf, at)][..], check_types.USIZE, at)?
            start = self.add_local(names.NO_NAME, check_types.USIZE, 0)
            self.waiting.push(self.add(Op.Let, start, len, check_types.UNIT, at))
        }
        if format.flags & (tree.LOWER_HEX | tree.UPPER_HEX | tree.BINARY) != 0 {
            self.check_integer(ty, format, at)?
            let bits = self.unsigned(value)
            let of = if check_exprs.int_width(ty) == 128 { check_types.U128 } else { check_types.U64 }
            let args = [self.cast_to(Op.WrappingCast, bits, of, at), self.int_node(&h, of, base_of(format), at), self.bool(format.flags & tree.UPPER_HEX != 0, at), self.inout_of(buf)]
            self.push_own_call(&h, if of == check_types.U128 { names.FMT_U128_BASE } else { names.FMT_U64_BASE }, [NONE][checked ..0], args[..], at)?
        } else if format.flags & tree.HAS_PRECISION != 0 {
            self.check_float(ty, format, at)?
            let args = [self.cast_to(Op.Cast, value, check_types.F64, at), self.int_node(&h, check_types.I32, format.precision.to_u128(), at), self.inout_of(buf)]
            self.push_own_call(&h, names.FMT_F64, [NONE][checked ..0], args[..], at)?
        } else {
            self.show(&h, s, f, buf, id, value, format.flags & tree.DEBUG != 0, at)?
        }
        if !has_width { return Ok(()) }
        let from = self.add(Op.Local, start, 0, check_types.USIZE, at)
        let pad = self.pad(&h, ty, format, at)
        self.push_own_call(&h, names.FMT_PAD, [NONE][checked ..0], [self.inout_of(buf), from, pad[0], pad[1], pad[2]][..], at)
    }

    fn check_integer(inout self, ty: u32, format: Format, at: tree.Node) -> Result[(), Fail] {
        if check_exprs.is_int(ty) { return Ok(()) }
        var e = BodyError.new(Wrong.NotInteger, at.first, at.last)
        e.ty = ty
        e.number = format.flags
        Err(self.fail(e))
    }

    fn check_float(inout self, ty: u32, format: Format, at: tree.Node) -> Result[(), Fail] {
        if check_types.is_float(ty) { return Ok(()) }
        // The text says it as it is written.
        if format.precision > 0xFFFF_FFFFu64 { return Err(Fail.Open) }
        var e = BodyError.new(Wrong.NotFloat, at.first, at.last)
        e.ty = ty
        e.number = format.precision.wrapping_to_u32()
        Err(self.fail(e))
    }

    // The width, how to align in it, and what fills it. Numbers stand at the right if nothing else is written.
    fn pad(inout self, inout h: Heads, ty: u32, format: Format, at: tree.Node) -> Array[u32, 3] {
        if check_types.is_param(h.pool.item(ty).kind) && format.flags & tree.ALIGN == 0 { h.ask_later(Question.Shows, ty) }
        let align = match format.flags & tree.ALIGN {
            0 => if check_exprs.is_number(ty) { 1u128 } else { 0u128 },
            1 => 0u128,
            2 => 1u128,
            _ => 2u128,
        }
        [self.int_node(&h, check_types.USIZE, format.width.to_u128(), at), self.int_node(&h, check_types.U8, align, at), self.add(Op.Char, format.fill, 0, check_types.CHAR, at)]
    }

    // The bits of an integer as the unsigned type of its width.
    fn unsigned(inout self, value: u32) -> u32 {
        let node = self.body.node(value)
        if !check_types.is_signed(node.ty) { return value }
        let to = match check_exprs.int_width(node.ty) {
            8 => check_types.U8,
            16 => check_types.U16,
            32 => check_types.U32,
            64 => check_types.U64,
            _ => check_types.U128,
        }
        self.add(Op.WrappingCast, value, 0, to, tree.Node(kind: NodeKind.Name, first: node.first, last: node.last, a: 0, b: 0))
    }

    fn cast_to(inout self, op: Op, value: u32, to: u32, at: tree.Node) -> u32 {
        if self.ty(value) == to { value } else { self.add(op, value, 0, to, at) }
    }

    // The same place, used at `at`.
    fn again(inout self, id: u32, at: tree.Node) -> u32 {
        let node = self.body.node(id)
        self.add(node.op, node.a, node.b, node.ty, at)
    }

    // The element itself for a part of a tuple that points at one that is lent.
    fn lent_value(inout self, h: Heads, value: u32) -> u32 {
        let node = self.body.node(value)
        let item = h.pool.item(node.ty)
        if !check_types.is_place(item.kind) { return value }
        self.add(Op.Deref, value, 0, item.a, tree.Node(kind: NodeKind.Name, first: node.first, last: node.last, a: 0, b: 0))
    }

    // Writes a value to `buf` as its type says it, and a tuple part by part. `id` is its node in the source.
    fn show(inout self, inout h: Heads, s: Sources, f: File, buf: u32, id: u32, written: u32, is_debug: bool, at: tree.Node) -> Result[(), Fail] {
        let value = self.lent_value(h, written)
        let ty = self.ty(value)
        let item = h.pool.item(ty)
        if item.kind == Kind.Tuple {
            let place = if self.is_place(value) { self.settled(value, false)? } else { self.kept_as(value, 0, at) }
            let count = h.pool.list(item).len()
            self.push_text_to(&h, buf, "(", at)?
            for i in 0..count {
                if i > 0 { self.push_text_to(&h, buf, ", ", at)? }
                let of = h.pool.list(item)[checked i]
                self.show(&h, s, f, buf, id, self.add(Op.Field, place, i.wrapping_to_u32(), of, at), is_debug, at)?
            }
            if count == 1 { self.push_text_to(&h, buf, ",", at)? }
            return self.push_text_to(&h, buf, ")", at)
        }
        if check_types.is_param(item.kind) { h.ask_later(Question.Shows, ty) }
        let of = if is_debug { names.DEBUG } else { names.SHOW }
        let args = [value, self.inout_of(buf)]
        let made = self.trait_call(&h, s, id, h.decls.std_item(of), if is_debug { names.DEBUG_METHOD } else { names.SHOW_METHOD }, ty, args[..], at)?
        if made == NONE { return Err(self.no_format(Wrong.NoFormat, ty, of, at)) }
        self.waiting.push(made)
        Ok(())
    }

    fn no_format(inout self, kind: Wrong, ty: u32, of: u32, at: tree.Node) -> Fail {
        var e = BodyError.new(kind, at.first, at.last)
        e.ty = ty
        e.name = of
        self.fail(e)
    }

    // Puts a value in a new local, whose place is `at`.
    fn kept_as(inout self, value: u32, flags: u32, at: tree.Node) -> u32 {
        let ty = self.ty(value)
        let local = self.add_local(names.NO_NAME, ty, flags)
        self.waiting.push(self.add(Op.Let, local, value, check_types.UNIT, at))
        self.add(Op.Local, local, 0, ty, at)
    }

    fn at_of(self, id: u32) -> tree.Node {
        let node = self.body.node(id)
        tree.Node(kind: NodeKind.Name, first: node.first, last: node.last, a: 0, b: 0)
    }

    // `io.println(f"..")` and the like: the text goes through a line on the stack, so nothing is allocated.
    fn print_parts(inout self, inout h: Heads, s: Sources, f: File, c: Written, made: u32, parts: tree.Node) -> Result[u32, Fail] {
        let node = self.node(f, c.id)
        let base = self.waiting.len()
        let io = if self.is_place(made) { self.settled(made, has_value(f, self.part, parts))? } else { self.kept_as(made, hir.IS_VAR, self.at_of(made)) }
        let row = h.decls.std_own(names.LINE_NEW)
        if row == NO_ROW || h.ask(s, row) != heads.State.Right { return Err(Fail.Open) }
        let of = h.of(row)[checked 0]
        h.pool.start()
        let callee = h.pool.end_row(Kind.FnItem, row)
        let args = self.waiting.len()
        self.waiting.push(self.bool(c.name == names.EPRINT || c.name == names.EPRINTLN, node))
        let start = self.end_list(args)
        let to = Line(io: io, line: self.kept_as(self.add(Op.Call, callee, start, of, node), hir.IS_VAR, node))
        for i in 0..parts.b {
            let id = f.tree.number(self.part, parts.a + i)
            let piece = self.node(f, id)
            if piece.kind == NodeKind.FStrText {
                let text = self.piece_text(f, piece)
                self.print_text(&h, to, text.as_str(), node)?
                continue
            }
            let value = self.expr(&h, s, f, piece.a, NONE)?
            let at = tree.Node(kind: NodeKind.FStrValue, first: tree.PIECE | id, last: tree.PIECE | id, a: 0, b: 0)
            self.print_value(&h, s, f, to, value, self.format_of(f, piece), at)?
        }
        let ends = self.bool(c.name == names.PRINTLN || c.name == names.EPRINTLN, node)
        self.line_call(&h, names.LINE_END, to, NONE, [ends][..], node)?
        Ok(self.end_block(base, NONE, check_types.UNIT, node))
    }

    // `name(io, &line, args..)`, with `ty` as a further type argument if there is one.
    fn line_call(inout self, inout h: Heads, name: u32, to: Line, ty: u32, args: Slice[u32], at: tree.Node) -> Result[(), Fail] {
        var all = List[u32].with_capacity(args.len() + 2)
        all.push(self.again(to.io, at))
        all.push(self.inout_of(to.line))
        all.extend_from_slice(args)
        let of = [self.ty(to.io), ty]
        self.push_own_call(&h, name, if ty == NONE { of[checked ..1] } else { of[..] }, all[..], at)
    }

    fn print_text(inout self, inout h: Heads, to: Line, text: Str, at: tree.Node) -> Result[(), Fail] {
        if text.is_empty() { return Ok(()) }
        let value = self.str_node(&h, text, at)
        self.line_call(&h, names.LINE_STR, to, NONE, [value][..], at)
    }

    fn print_value(inout self, inout h: Heads, s: Sources, f: File, to: Line, written: u32, format: Format, at: tree.Node) -> Result[(), Fail] {
        let value = self.lent_value(h, written)
        let ty = self.ty(value)
        let item = h.pool.item(ty)
        let pad = self.pad(&h, ty, format, at)
        if format.flags & (tree.LOWER_HEX | tree.UPPER_HEX | tree.BINARY) != 0 {
            self.check_integer(ty, format, at)?
            let bits = self.unsigned(value)
            let args = [self.cast_to(Op.WrappingCast, bits, check_types.U128, at), self.int_node(&h, check_types.U128, base_of(format), at), self.bool(format.flags & tree.UPPER_HEX != 0, at), pad[0], pad[1], pad[2]]
            return self.line_call(&h, names.LINE_BASE, to, NONE, args[..], at)
        }
        if format.flags & tree.HAS_PRECISION != 0 {
            self.check_float(ty, format, at)?
            let args = [self.cast_to(Op.Cast, value, check_types.F64, at), self.int_node(&h, check_types.I32, format.precision.to_u128(), at), pad[0], pad[1], pad[2]]
            return self.line_call(&h, names.LINE_FLOAT, to, NONE, args[..], at)
        }
        let is_debug = format.flags & tree.DEBUG != 0
        if item.kind == Kind.Tuple && format.flags & tree.HAS_WIDTH == 0 {
            let place = if self.is_place(value) { self.settled(value, false)? } else { self.kept_as(value, hir.IS_VAR, self.at_of(value)) }
            let count = h.pool.list(item).len()
            self.print_text(&h, to, "(", at)?
            for i in 0..count {
                if i > 0 { self.print_text(&h, to, ", ", at)? }
                let of = h.pool.list(item)[checked i]
                self.print_value(&h, s, f, to, self.add(Op.Field, place, i.wrapping_to_u32(), of, at), format, at)?
            }
            return self.print_text(&h, to, if count == 1 { ",)" } else { ")" }, at)
        }
        let is_string = item.kind == Kind.Declared && item.row() == self.std.string
        if check_types.is_param(item.kind) {
            // Each use of the function is checked with its own type.
            h.ask_later(Question.Prints, ty)
            let of = if is_debug { names.DEBUG } else { names.SHOW }
            let has = self.of_trait(&h, s, h.decls.std_item(of), ty, if is_debug { names.DEBUG_METHOD } else { names.SHOW_METHOD })?.is_some()
            return if has { Ok(()) } else { Err(self.no_format(Wrong.NoFormatTrait, ty, of, at)) }
        }
        let has_type = ty == check_types.BOOL || ty == check_types.CHAR || check_exprs.is_number(ty)
        if ty != check_types.STR && !is_string && !has_type { return Err(self.no_format(Wrong.Allocates, ty, names.NO_NAME, at)) }
        let name = if ty == check_types.STR {
            if is_debug { names.LINE_QUOTED } else { names.LINE_PADDED }
        } else if is_string {
            if is_debug { names.LINE_QUOTED_STRING } else { names.LINE_STRING }
        } else if is_debug { names.LINE_DEBUG } else { names.LINE_SHOW }
        self.line_call(&h, name, to, if has_type { ty } else { NONE }, [value, pad[0], pad[1], pad[2]][..], at)
    }

    // `t.show(&buf)` or `t.debug(&buf)`
    fn tuple_shown(inout self, inout h: Heads, s: Sources, f: File, c: Written, made: u32) -> Result[u32, Fail] {
        let node = self.node(f, c.id)
        if c.count != 1 { return Err(self.wrong_count(Wrong.FormatTuple, node, c.name, 1, c.count)) }
        let g = self.given(f, f.tree.number(self.part, c.from))
        let at = self.node(f, g.node)
        if g.mark != Mark.Inout {
            var e = BodyError.new(Wrong.FormatInout, at.first, at.last)
            e.name = c.name
            e.node = g.value
            return Err(self.fail(e))
        }
        let buf = self.place_of(&h, s, f, g.value)?
        self.check_may_change(h, s, f, buf, g.value, at)?
        if self.ty(buf) != self.string_type(&h) {
            var e = BodyError.new(Wrong.FormatTarget, at.first, at.last)
            e.name = c.name
            e.ty = self.ty(buf)
            return Err(self.fail(e))
        }
        let base = self.waiting.len()
        let value = if self.is_place(made) { self.settled(made, true)? } else { self.kept_as(made, hir.IS_VAR, self.at_of(made)) }
        let to = self.settled(buf, false)?
        self.show(&h, s, f, to, c.id, value, c.name == names.DEBUG_METHOD, node)?
        Ok(self.end_block(base, NONE, check_types.UNIT, node))
    }

    // The text of a plain string may not look like an f-string whose `f` was forgotten: with `{expr}` whose names all mean something.
    fn check_no_placeholder(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node) -> Result[(), Fail] {
        let text = files.text_at(f, self.part, node.last)
        if text.contains("\\") { return Ok(()) }
        var (from, bit, found) = (0usize, 1u32, 0u32)
        loop {
            let (first, last) = match next_braces(text, from) {
                Some(braces) => braces,
                None => break,
            }
            let is_one = self.is_placeholder(&h, s, f, text[checked first..last + 1])?
            // The report knows by the bits which of them were found.
            if is_one && bit == 0 { return Err(Fail.Open) }
            if is_one { found |= bit }
            bit = bit.wrapping_mul(2)
            from = if is_one { last + 1 } else { first + 1 }
        }
        if found == 0 { return Ok(()) }
        var e = BodyError.new(Wrong.Placeholder, node.first, node.last)
        e.number = found
        Err(self.fail(e))
    }

    fn is_placeholder(inout self, inout h: Heads, s: Sources, f: File, braces: Str) -> Result[bool, Fail] {
        var all = h.tables.names.copied()
        let inside = braces.replaced("\"", "\\\"").as_str().replaced("\n", "\\n")
        let small = files.parse_file(f"fn f() {{ f\"{inside}\" }}".to_string(), &all)
        if !small.errors.is_empty() || small.tree.parts.len() != 1 { return Ok(false) }
        let part = small.tree.parts[checked 0]
        // The last f-string is the outer one.
        var id = part.node_count
        while id > 0 && small.tree.node(part, id - 1).kind != NodeKind.FStr { id -= 1 }
        if id == 0 { return Err(Fail.Open) }
        let whole = small.tree.node(part, id - 1)
        if whole.b != 1 { return Ok(false) }
        let value = small.tree.node(part, small.tree.number(part, whole.a))
        if value.kind == NodeKind.FStrText { return Ok(false) }
        var used = List[u32].new()
        if !names_in(small, part, value.a, &used) { return Err(Fail.Open) }
        let is_name = small.tree.node(part, value.a).kind == NodeKind.Name
        var place = self.place()
        place.is_shown = false
        for name in used {
            if name.to_usize() >= h.tables.private.len() { return Ok(false) }
            if self.find_local(name).is_some() { continue }
            if self.param_value(&h, s, f, name)?.0 != NONE || h.find_constant(s, place, NONE, name, names.NO_NAME)? != NO_ROW { continue }
            if is_name || h.find_fn(s, place, NONE, name, names.NO_NAME)? == NO_ROW { return Ok(false) }
        }
        Ok(!used.is_empty())
    }
}

fn is_print(name: u32) -> bool {
    name == names.PRINT || name == names.PRINTLN || name == names.EPRINT || name == names.EPRINTLN
}

fn base_of(format: Format) -> u128 {
    if format.flags & tree.BINARY != 0 { 2 } else { 16 }
}

// Whether an f-string has more than text.
fn has_value(f: File, part: tree.Part, parts: tree.Node) -> bool {
    for i in 0..parts.b { if f.tree.node(part, f.tree.number(part, parts.a + i)).kind != NodeKind.FStrText { return true } }
    false
}

// The names of values and functions that an expression uses. Gives `false` for one that can have names of its own.
fn names_in(f: File, part: tree.Part, id: u32, inout used: List[u32]) -> bool {
    let node = f.tree.node(part, id)
    match node.kind {
        NodeKind.Int => true,
        NodeKind.Float => true,
        NodeKind.Bool => true,
        NodeKind.Char => true,
        NodeKind.Str => true,
        NodeKind.Unit => true,
        NodeKind.Name => {
            used.push(node.a)
            true
        }
        NodeKind.Neg => names_in(f, part, node.a, &used),
        NodeKind.Not => names_in(f, part, node.a, &used),
        NodeKind.Checked => names_in(f, part, node.a, &used),
        NodeKind.Move => names_in(f, part, node.a, &used),
        NodeKind.Try => names_in(f, part, node.a, &used),
        NodeKind.Field => names_in(f, part, node.a, &used),
        NodeKind.TupleField => names_in(f, part, node.a, &used),
        NodeKind.NamedArg => names_in(f, part, node.a, &used),
        NodeKind.InoutArg => names_in(f, part, node.a, &used),
        NodeKind.MoveArg => names_in(f, part, node.a, &used),
        NodeKind.FieldInit => names_in(f, part, node.b, &used),
        NodeKind.Index => names_in(f, part, node.a, &used) && names_in(f, part, node.b, &used),
        NodeKind.Array => list_names(f, part, node.a, node.b, &used),
        NodeKind.Tuple => list_names(f, part, node.a, node.b, &used),
        NodeKind.StructLit => list_names(f, part, node.b + 2 + f.tree.number(part, node.b), f.tree.number(part, node.b + 1), &used),
        NodeKind.Call => {
            used.push(node.a)
            f.tree.number(part, node.b) == 0 && list_names(f, part, node.b + 2, f.tree.number(part, node.b + 1), &used)
        }
        NodeKind.MethodCall => names_in(f, part, node.a, &used) && f.tree.number(part, node.b + 1) == 0 && list_names(f, part, node.b + 3, f.tree.number(part, node.b + 2), &used),
        _ => check_exprs.operator(node.kind) < 18 && names_in(f, part, node.a, &used) && names_in(f, part, node.b, &used),
    }
}

fn list_names(f: File, part: tree.Part, from: u32, count: u32, inout used: List[u32]) -> bool {
    for i in 0..count { if !names_in(f, part, f.tree.number(part, from + i), &used) { return false } }
    true
}
