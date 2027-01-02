// Operands, constants and the instructions that compute one value.

use base.ids.RowId
use base.names
use check.ty.check_types
use check.ty.check_types.Kind
use code.c_abi
use code.emit_casts
use code.layouts
use code.layouts.TagKind
use code.stops
use code.emit_llvm_text
use code.emit_llvm_text.I1
use code.emit_llvm_text.I128
use code.emit_llvm_text.I32
use code.emit_llvm_text.I64
use code.emit_llvm_text.I8
use code.emit_llvm_text.PTR
use code.emit_llvm_text.Value
use code.emit_llvm_text.ValueKind
use code.emit_llvm_text.Word
use code.whole.Whole
use code.writer
use code.writer.Writer
use mir.mir_types
use mir.mir_types.Const
use mir.mir_types.ConstKind
use mir.mir_types.Ins
use mir.mir_types.Op
use mir.known
use parse.files
use parse.tree.NONE

// A number somewhere in a constant with fields.
@derive(Copy)
type Part {
    at: u32,
    word: Word,
    value: Value,
}

impl Writer {
    // The id of the type of an operand.
    pub fn type_of(self, w: Whole, operand: u32) -> u32 {
        stops.type_of(w.lists(self.unit), self.u, operand)
    }

    pub fn value(inout self, w: Whole, operand: u32) -> Value {
        let number = mir_types.number_of(operand)
        let ty = self.type_of(w, operand)
        if mir_types.kind_of(operand) == mir_types.CONST { return self.constant(w, number) }
        if ty == check_types.UNIT {
            // An index in it can stop the program.
            if self.place(w, number).path != 0 { let _ = self.address(w, number) }
            return emit_llvm_text.POISON
        }
        let at = self.address(w, number)
        self.mark_place(w, number)
        self.load_type(w, ty, at)
    }

    pub fn constant(inout self, w: Whole, number: u32) -> Value {
        let of = w.lists(self.unit).constant(self.u, number)
        let ty = w.lists(self.unit).ty(self.u, of.ty)
        match self.short(w, of, ty) {
            Some(value) => value,
            None => {
                let at = self.constant_memory(w, number)
                self.load_type(w, ty, at)
            }
        }
    }

    // A constant that is written where it is used, if it has no fields.
    pub fn short(inout self, w: Whole, of: Const, ty: u32) -> Option[Value] {
        match of.kind {
            ConstKind.Unit => Some(emit_llvm_text.POISON),
            ConstKind.Int => Some(emit_llvm_text.from_bits(of.high.to_u128() << 64 | of.low.to_u128(), w.layouts.size(ty) * 8)),
            ConstKind.Float => Some(a_float(ty, of.low)),
            ConstKind.Bool => Some(emit_llvm_text.flag(of.low != 0)),
            ConstKind.Char => Some(emit_llvm_text.count(of.low.wrapping_to_u32())),
            ConstKind.Text => {
                let made = self.source_text(w, of.low.wrapping_to_u32())
                Some(self.a_text(made.as_str()))
            }
            ConstKind.Reason => Some(self.a_text(mir_types.REASONS[checked of.low.to_usize()])),
            ConstKind.Value => self.short_item(w, of.low.wrapping_to_u32(), ty),
            ConstKind.Function => {
                if w.item(ty).kind != Kind.CFnType { return Some(emit_llvm_text.POISON) }
                let unit = w.middle.summaries.unit_of(w.lists(self.unit).function(self.u, of.low.wrapping_to_u32()))
                if unit == NONE { return None }
                let sig = w.p.checked_program.heads.pool.list(w.item(ty))
                if c_abi.needs_wrapper(w, sig) {
                    let sym = f"@cw{unit}".to_string()
                    self.write_c_wrapper(w, unit, sym.as_str(), "private")
                    return Some(emit_llvm_text.value(ValueKind.CWrap, unit))
                }
                Some(self.named(w, unit))
            }
            ConstKind.Make => None,
        }
    }

    // One that sema knows.
    fn short_item(inout self, w: Whole, id: u32, ty: u32) -> Option[Value] {
        let item = w.item(id)
        match item.kind {
            Kind.SmallInt => Some(emit_llvm_text.from_bits(w.p.checked_program.heads.pool.int_bits(item), w.layouts.size(ty) * 8)),
            Kind.BigInt => Some(emit_llvm_text.from_bits(w.p.checked_program.heads.pool.int_bits(item), w.layouts.size(ty) * 8)),
            Kind.Float => Some(a_float(ty, w.p.checked_program.heads.pool.float_bits(item))),
            Kind.StrValue => Some(self.a_text(w.p.checked_program.heads.pool.str_text(item))),
            Kind.Fixed => Some(if id == check_types.UNIT_VALUE { emit_llvm_text.POISON } else { emit_llvm_text.flag(id == check_types.TRUE) }),
            Kind.CharValue => Some(emit_llvm_text.count(item.a)),
            _ => None,
        }
    }

    fn a_text(inout self, of: Str) -> Value {
        Value(kind: ValueKind.Text, low: self.text.text(of).to_u64(), high: of.byte_len().to_u64())
    }

    // The text of a literal in the code of the unit.
    pub fn source_text(self, w: Whole, node: u32) -> String {
        let at = w.p.checked_program.heads.spot(w.s, w.head(self.unit).row)
        files.text_at(w.s.file(at.which), at.part, w.p.nodes_of(self.u.body, self.u.inner).node(node).last).to_string()
    }

    // The text that a constant is.
    pub fn text_of(self, w: Whole, operand: u32) -> String {
        if mir_types.kind_of(operand) != mir_types.CONST { return "aborted".to_string() }
        let of = w.lists(self.unit).constant(self.u, mir_types.number_of(operand))
        if of.kind == ConstKind.Reason { return mir_types.REASONS[checked of.low.to_usize()].to_string() }
        if of.kind == ConstKind.Text { return self.source_text(w, of.low.wrapping_to_u32()) }
        if of.kind == ConstKind.Value && w.item(of.low.wrapping_to_u32()).kind == Kind.StrValue {
            return w.p.checked_program.heads.pool.str_text(w.item(of.low.wrapping_to_u32())).to_string()
        }
        "aborted".to_string()
    }

    // The place of a constant with fields, which nothing may write to.
    pub fn constant_memory(inout self, w: Whole, number: u32) -> Value {
        var parts = List[Part].new()
        self.find_parts(w, number, 0, &parts)
        let ty = w.lists(self.unit).ty(self.u, w.lists(self.unit).constant(self.u, number).ty)
        self.memory_of_parts(w, ty, parts)
    }

    fn memory_of_parts(inout self, w: Whole, ty: u32, parts: List[Part]) -> Value {
        let of = w.layouts.all[checked ty.to_usize()]
        var sorted = parts.clone()
        sorted.sort_by_key(fn(part) => part.at)
        var (words, values, end) = (String.new(), String.new(), 0u32)
        for part in sorted {
            if part.at > end {
                words.write_format(f", [{part.at - end} x i8]")
                values.write_format(f", [{part.at - end} x i8] zeroinitializer")
            }
            words.write_format(f", {part.word}")
            if part.value.kind == ValueKind.Extern {
                let row = RowId(n: part.value.low.wrapping_to_u32())
                let sym = if w.p.checked_program.heads.has_attribute(w.s, row, names.NAME) {
                    w.name_in(row, names.NAME)
                } else {
                    w.all.name(w.p.checked_program.heads.decls.rows[checked row].name).to_string()
                }
                values.write_format(f", ptr @{sym}")
            } else { values.write_format(f", {part.word} {part.value}") }
            end = part.at + size_of(part)
        }
        if of.size > end { values.write_format(f", [{of.size - end} x i8] zeroinitializer") }
        let inside = if values.is_empty() { "" } else { values.as_str()[checked 2..] }
        let body = f"<{{ {inside} }}>, align {of.align}".to_string()
        emit_llvm_text.value(ValueKind.Constant, self.text.constant(typed(body.as_str(), words, of.size, end).as_str()))
    }

    fn find_parts(inout self, w: Whole, number: u32, at: u32, inout to: List[Part]) {
        let of = w.lists(self.unit).constant(self.u, number)
        let ty = w.lists(self.unit).ty(self.u, of.ty)
        if ty == check_types.UNIT { return }
        if of.kind == ConstKind.Make {
            let list = of.low.wrapping_to_u32()
            let count = self.number(w, list)
            let variant = of.high.wrapping_to_u32()
            let is_enum = w.is_enum(ty)
            if is_enum { self.variant_part(w, ty, variant, at, &to) }
            for i in 0..count { self.find_parts(w, mir_types.number_of(self.number(w, list + 1 + i)), at + part_offset(w, ty, if is_enum { variant } else { NONE }, i), &to) }
            return
        }
        if of.kind == ConstKind.Value { return self.find_item_parts(w, of.low.wrapping_to_u32(), ty, at, &to) }
        if of.kind == ConstKind.Function && w.item(ty).kind != Kind.CFnType { return }
        let word = self.text.word(w, ty)
        match self.short(w, of, ty) {
            Some(value) => to.push(Part(at: at, word: word, value: value)),
            None => {
                // A function of C.
                let fn_item = w.lists(self.unit).function(self.u, of.low.wrapping_to_u32())
                let _ = self.declare_extern(w, fn_item)
                to.push(Part(at: at, word: PTR, value: emit_llvm_text.value(ValueKind.Extern, w.item(fn_item).row().n)))
            }
        }
    }

    fn find_item_parts(inout self, w: Whole, id: u32, ty: u32, at: u32, inout to: List[Part]) {
        if ty == check_types.UNIT { return }
        match self.short_item(w, id, ty) {
            Some(value) => {
                let word = self.text.word(w, ty)
                to.push(Part(at: at, word: word, value: value))
                return
            }
            None => {}
        }
        let item = w.item(id)
        let is_variant = item.kind == Kind.EnumValue
        let count = w.p.checked_program.heads.pool.list(item).len().wrapping_to_u32()
        let variant = if is_variant { w.p.checked_program.heads.pool.list(item)[checked 0] } else { NONE }
        if is_variant { self.variant_part(w, ty, variant, at, &to) }
        let first = if is_variant { 1u32 } else { 0 }
        for i in first..count {
            let part = w.p.checked_program.heads.pool.list(item)[checked i.to_usize()]
            let its = if w.item(ty).kind == Kind.Array { w.item(ty).a } else { writer.field_of(w, ty, variant, i - first) }
            self.find_item_parts(w, part, its, at + part_offset(w, ty, variant, i - first), &to)
        }
    }

    fn variant_part(self, w: Whole, ty: u32, variant: u32, at: u32, inout to: List[Part]) {
        let tag = w.layouts.tag(ty)
        if tag.kind == TagKind.None || (tag.kind == TagKind.Niche && tag.main == variant) { return }
        if tag.is_ptr { return to.push(Part(at: at + tag.at, word: PTR, value: emit_llvm_text.NULL)) }
        let number = if tag.kind == TagKind.Number { variant.to_u64() } else { tag.first + (variant - tag.low).to_u64() }
        to.push(Part(at: at + tag.at, word: emit_llvm_text.int_word(tag.size), value: emit_llvm_text.from_bits(number.to_u128(), tag.size * 8)))
    }

    // An array of constants is copied from a table.
    pub fn write_table(inout self, w: Whole, ins: Ins, ty: u32, to: Value) -> bool {
        let count = self.number(w, ins.b)
        if count < 5 { return false }
        for i in 0..count { if mir_types.kind_of(self.number(w, ins.b + 1 + i)) != mir_types.CONST { return false } }
        var parts = List[Part].new()
        let one = w.layouts.size(writer.element_of(w, ty))
        for i in 0..count { self.find_parts(w, mir_types.number_of(self.number(w, ins.b + 1 + i)), i * one, &parts) }
        let from = self.memory_of_parts(w, ty, parts)
        self.copy_bytes(w, ty, to, from, false)
        true
    }

    // What an instruction with one result gives.
    pub fn compute(inout self, w: Whole, ins: Ins) -> Value {
        let ty = self.type_at(w, ins.a)
        if self.is_of_lanes(w, ins, ty) { return self.compute_lanes(w, ins, ty) }
        match ins.op {
            Op.Neg => {
                let value = self.value(w, ins.b)
                let word = self.text.word(w, ty)
                if !check_types.is_float(ty) && self.stops_overflow && ins.flags & mir_types.WRAPS == 0 { return self.checked_operator(w, Op.Sub, word, ty, emit_llvm_text.int(0), value) }
                if !check_types.is_float(ty) { return self.two("sub", word, emit_llvm_text.int(0), value) }
                let made = self.register()
                self.body.write_format(f"  {made} = fneg {writer.fast(self.is_relaxed)}{word} {value}\n")
                made
            }
            Op.Not => {
                let value = self.value(w, ins.b)
                let word = self.text.word(w, ty)
                self.two("xor", word, value, if ty == check_types.BOOL { emit_llvm_text.int(1) } else { emit_llvm_text.int(-1) })
            }
            Op.Cast => self.cast(w, ins, ty),
            Op.WrappingCast => self.cast(w, ins, ty),
            Op.TruncatedCast => self.cast(w, ins, ty),
            Op.TryCast => self.try_cast(w, ins, ty),
            Op.Slice => self.slice(w, ins),
            Op.Len => {
                let of = self.type_at(w, ins.b)
                let at = self.address(w, ins.b)
                self.length(w, of, at)
            }
            Op.Tag => {
                let of = self.type_at(w, ins.b)
                let at = self.address(w, ins.b)
                self.load_variant(w, of, at)
            }
            Op.AtMost => self.at_most(w, ins),
            Op.Select => {
                let is_true = self.value(w, ins.b)
                let a = self.value(w, self.number(w, ins.c))
                let b = self.value(w, self.number(w, ins.c + 1))
                let word = self.text.word(w, ty)
                self.choose_value(is_true, word, a, b)
            }
            Op.Lanes => {
                let (start, end) = (self.value(w, ins.b), self.value(w, self.number(w, ins.c)))
                let its = self.type_of(w, ins.b)
                let word = self.text.word(w, its)
                let runs = self.two(if check_types.is_signed(its) { "icmp slt" } else { "icmp ult" }, word, start, end)
                let len = self.two("sub", word, end, start)
                let all = self.choose_value(runs, word, len, emit_llvm_text.int(0))
                let whole = self.two("and", word, all, emit_llvm_text.int(-self.number(w, ins.c + 1).to_i64()))
                self.two("add", word, start, whole)
            }
            Op.Address => self.address(w, ins.b),
            Op.Box => self.box_closure(w, ins),
            _ => {
                let its = self.type_of(w, ins.b)
                let a = self.value(w, ins.b)
                let b = self.value(w, ins.c)
                let right = self.type_of(w, ins.c)
                self.operator(w, ins, its, a, b, right)
            }
        }
    }

    fn operator(inout self, w: Whole, ins: Ins, ty: u32, a: Value, b: Value, right: u32) -> Value {
        let word = self.text.word(w, ty)
        let is_float = check_types.is_float(ty)
        let is_signed = check_types.is_signed(ty)
        let name = instruction(ins.op, ty)
        if is_float && self.is_relaxed && !name.starts_with("fcmp") {
            let made = self.register()
            self.body.write_format(f"  {made} = {name} reassoc contract {word} {a}, {b}\n")
            return made
        }
        let is_sum = ins.op == Op.Add || ins.op == Op.Sub || ins.op == Op.Mul
        if is_sum && !is_float && self.stops_overflow && ins.flags & mir_types.WRAPS == 0 { return self.checked_operator(w, ins.op, word, ty, a, b) }
        if (ins.op == Op.Div || ins.op == Op.Rem) && !is_float { return self.divide(w, ins, name, word, is_signed, a, b) }
        if ins.op == Op.Shl || ins.op == Op.Shr {
            let by = self.shift_by(w, ty, right, b)
            return self.two(name, word, a, by)
        }
        self.two(name, word, a, b)
    }

    // Stops the program if the result does not fit in the type.
    fn checked_operator(inout self, w: Whole, op: Op, word: Word, ty: u32, a: Value, b: Value) -> Value {
        let (name, sign) = if op == Op.Add { ("add", "+") } else if op == Op.Sub { ("sub", "-") } else { ("mul", "*") }
        let is_signed = check_types.is_signed(ty)
        let kind = if is_signed { "s" } else { "u" }
        let function = f"@llvm.{kind}{name}.with.overflow.{word}".to_string()
        self.text.declare(f"declare {{ {word}, i1 }} {function}({word}, {word})".to_string().as_str())
        let both = self.register()
        self.body.write_format(f"  {both} = call {{ {word}, i1 }} {function}({word} {a}, {word} {b})\n")
        let value = self.register()
        self.body.write_format(f"  {value} = extractvalue {{ {word}, i1 }} {both}, 0\n")
        let wraps = self.register()
        self.body.write_format(f"  {wraps} = extractvalue {{ {word}, i1 }} {both}, 1\n")
        let fits = self.two("xor", I1, wraps, emit_llvm_text.int(1))
        if w.layouts.size(ty) > 8 {
            self.check_plain(w, fits, f"integer overflow in `{sign}`".to_string().as_str())
            return value
        }
        let (left, right) = (self.wide(w, ty, a), self.wide(w, ty, b))
        let number = if is_signed { "%lld" } else { "%llu" }
        self.check(w, fits, f"integer overflow in {number} {sign} {number}".to_string().as_str(), [left, right][..])
        value
    }

    // How far to shift: less than the number of bits.
    fn shift_by(inout self, w: Whole, ty: u32, right: u32, by: Value) -> Value {
        let (bits, its) = (w.layouts.size(ty) * 8, w.layouts.size(right) * 8)
        let word = self.text.word(w, ty)
        if by.kind == ValueKind.Int { return emit_llvm_text.from_bits((by.low & (bits - 1).to_u64()).to_u128(), bits) }
        var made = by
        if its != bits {
            let from = self.text.word(w, right)
            made = self.convert(if its > bits { "trunc" } else { "zext" }, from, by, word)
        }
        self.two("and", word, made, emit_llvm_text.count(bits - 1))
    }

    fn divide(inout self, w: Whole, ins: Ins, name: Str, word: Word, is_signed: bool, a: Value, b: Value) -> Value {
        if ins.flags & mir_types.IS_SURE == 0 {
            let is_right = self.two("icmp ne", word, b, emit_llvm_text.int(0))
            self.check_plain(w, is_right, "division by zero")
        } else if w.options.check_proofs {
            let is_right = self.two("icmp ne", word, b, emit_llvm_text.int(0))
            self.check_plain(w, is_right, "proof is wrong: division by zero")
            if is_signed && ins.flags & mir_types.IS_POSITIVE != 0 {
                let is_pos = self.two("icmp sgt", word, b, emit_llvm_text.int(0))
                self.check_plain(w, is_pos, "proof is wrong: divisor is not positive")
            }
        }
        let is_minus_one = b.kind == ValueKind.Int && b.low == 0xFFFF_FFFF_FFFF_FFFF && b.high == b.low
        if !is_signed || ins.flags & mir_types.IS_POSITIVE != 0 || (b.kind == ValueKind.Int && !is_minus_one) { return self.two(name, word, a, b) }
        // By -1 the CPU would stop at the lowest number.
        let is_special = self.two("icmp eq", word, b, emit_llvm_text.int(-1))
        let by = self.choose_value(is_special, word, emit_llvm_text.int(1), b)
        let made = self.two(name, word, a, by)
        if ins.op == Op.Rem { return made }
        let other = self.two("sub", word, emit_llvm_text.int(0), made)
        self.choose_value(is_special, word, other, made)
    }

    fn slice(inout self, w: Whole, ins: Ins) -> Value {
        let ty = self.type_of(w, ins.b)
        let (first, len) = if mir_types.kind_of(ins.b) == mir_types.CONST {
            let whole = self.value(w, ins.b)
            (self.extract(emit_llvm_text.VIEW, whole, 0), self.extract(emit_llvm_text.VIEW, whole, 1))
        } else {
            let at = self.address(w, mir_types.number_of(ins.b))
            self.elements(w, ty, at)
        }
        let (from, to) = (self.number(w, ins.c), self.number(w, ins.c + 1))
        if from == NONE && to == NONE { return self.view(first, len) }
        let start = if from == NONE { emit_llvm_text.int(0) } else { self.value(w, from) }
        let end = if to == NONE { len } else { self.value(w, to) }
        let is_hot = self.is_hot(w)
        if ins.flags & mir_types.IS_SURE == 0 {
            let is_up = self.two("icmp ule", I64, start, end)
            let is_inside = self.two("icmp ule", I64, end, len)
            let is_right = self.two("and", I1, is_up, is_inside)
            if is_hot { self.check_plain(w, is_right, "a range is out of bounds") } else { self.check(w, is_right, "range %llu..%llu is out of bounds: the length is %llu", [start, end, len][..]) }
        } else if w.options.check_proofs {
            let is_up = self.two("icmp ule", I64, start, end)
            let is_inside = self.two("icmp ule", I64, end, len)
            let is_right = self.two("and", I1, is_up, is_inside)
            self.check(w, is_right, "proof is wrong: range %llu..%llu is out of bounds: the length is %llu", [start, end, len][..])
        }
        if ty == check_types.STR {
            if from != NONE { self.check_character(w, first, len, start, is_hot) }
            if to != NONE { self.check_character(w, first, len, end, is_hot) }
        }
        let word = if ty == check_types.STR { I8 } else {
            let one = writer.element_of(w, ty)
            self.text.word(w, one)
        }
        let place = self.element(word, first, start)
        let count = self.two("sub", I64, end, start)
        self.view(place, count)
    }

    // A `Str` ends and starts between characters.
    fn check_character(inout self, w: Whole, first: Value, len: Value, at: Value, is_hot: bool) {
        let (look, fine) = (self.new_label(), self.new_label())
        let is_inside = self.two("icmp ult", I64, at, len)
        self.branch(is_inside, look, fine)
        self.begin(look)
        let place = self.element(I8, first, at)
        let byte = self.load(I8, place, 1)
        let high = self.two("and", I8, byte, emit_llvm_text.int(-64))
        let is_right = self.two("icmp ne", I8, high, emit_llvm_text.int(-128))
        if is_hot { self.check_plain(w, is_right, "a `Str` cannot start or end inside a character") } else {
            self.check(w, is_right, "byte %llu is inside a character, and a `Str` cannot start or end there", [at][..])
        }
        self.go(fine)
        self.begin(fine)
    }

    // A sum of up to some numbers, in 128 bits so that it cannot overflow.
    fn at_most(inout self, w: Whole, ins: Ins) -> Value {
        var sum = emit_llvm_text.int(0)
        for i in 0..self.number(w, ins.b) {
            let operand = self.number(w, ins.b + 1 + i)
            let ty = self.type_of(w, operand)
            let value = self.value(w, operand)
            let word = self.text.word(w, ty)
            let wide = self.convert("zext", word, value, I128)
            let part = self.two("mul nsw", I128, wide, self.long_number(w, ins.c + 4 + 4 * i))
            sum = self.two("add nsw", I128, sum, part)
        }
        self.two("icmp sle", I128, sum, self.long_number(w, ins.c))
    }

    fn long_number(self, w: Whole, at: u32) -> Value {
        var bits = 0u128
        for i in 0..4u32 { bits |= self.number(w, at + i).to_u128() << (32 * i).to_u128() }
        emit_llvm_text.from_bits(bits, 128)
    }
}

// The instruction of LLVM for an operator with numbers of a type.
pub fn instruction(op: Op, ty: u32) -> Str {
    let is_float = check_types.is_float(ty)
    let is_signed = check_types.is_signed(ty)
    match op {
        Op.Add => if is_float { "fadd" } else { "add" },
        Op.Sub => if is_float { "fsub" } else { "sub" },
        Op.Mul => if is_float { "fmul" } else { "mul" },
        Op.Div => if is_float { "fdiv" } else if is_signed { "sdiv" } else { "udiv" },
        Op.Rem => if is_float { "frem" } else if is_signed { "srem" } else { "urem" },
        Op.BitAnd => "and",
        Op.BitOr => "or",
        Op.BitXor => "xor",
        Op.Shl => "shl",
        Op.Shr => if is_signed { "ashr" } else { "lshr" },
        Op.EqualTo => if is_float { "fcmp oeq" } else { "icmp eq" },
        Op.NotEqual => if is_float { "fcmp une" } else { "icmp ne" },
        Op.Less => if is_float { "fcmp olt" } else if is_signed { "icmp slt" } else { "icmp ult" },
        Op.LessEq => if is_float { "fcmp ole" } else if is_signed { "icmp sle" } else { "icmp ule" },
        Op.Greater => if is_float { "fcmp ogt" } else if is_signed { "icmp sgt" } else { "icmp ugt" },
        _ => if is_float { "fcmp oge" } else if is_signed { "icmp sge" } else { "icmp uge" },
    }
}

pub fn a_float(ty: u32, bits: u64) -> Value {
    if ty != check_types.F32 { return Value(kind: ValueKind.Float, low: bits, high: 0) }
    let value = unsafe { ptr_of(&bits).cast[f64]().read() }.to_f32().to_f64()
    Value(kind: ValueKind.Float, low: unsafe { ptr_of(&value).cast[u64]().read() }, high: 0)
}

fn size_of(part: Part) -> u32 {
    if part.word == I1 { return 1 }
    if part.word == I8 { return 1 }
    if part.word == emit_llvm_text.I16 { return 2 }
    if part.word == I32 || part.word == emit_llvm_text.FLOAT { return 4 }
    if part.word == I128 || part.word == emit_llvm_text.VIEW { return 16 }
    8
}

// The type and the value of a constant, as a global has them.
fn typed(body: Str, words: String, size: u32, end: u32) -> String {
    var all = words.clone()
    if size > end { all.write_format(f", [{size - end} x i8]") }
    let inside = if all.is_empty() { "" } else { all.as_str()[checked 2..] }
    f"<{{ {inside} }}> {body}".to_string()
}

fn part_offset(w: Whole, ty: u32, variant: u32, number: u32) -> u32 {
    if w.item(ty).kind == Kind.Array { return number * w.layouts.size(w.item(ty).a) }
    if variant == NONE { w.layouts.offset(w.p, ty, number) } else { w.layouts.offset_in(w.p, ty, variant, number) }
}
