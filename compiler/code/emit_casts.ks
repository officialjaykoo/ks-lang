// Numbers of one type to another one.

use check.ty.check_types
use code.emit_llvm_text
use code.emit_llvm_text.DOUBLE
use code.emit_llvm_text.FLOAT
use code.emit_llvm_text.I1
use code.emit_llvm_text.I128
use code.emit_llvm_text.Value
use code.emit_llvm_text.ValueKind
use code.emit_llvm_text.Word
use code.whole.Whole
use code.writer
use code.writer.Writer
use mir.mir_types.Ins
use mir.mir_types.Op

// The bits of the least number that is too large for an `f32`: what is at least this is rounded to infinity.
comptime let F32_END: u64 = 0x47EF_FFFF_F000_0000

impl Writer {
    pub fn cast(inout self, w: Whole, ins: Ins, ty: u32) -> Value {
        let from = self.type_of(w, ins.b)
        let value = self.value(w, ins.b)
        // One that may lose something takes the nearest number, and 0 for no number.
        self.converted(w, from, ty, value, ins.op != Op.Cast)
    }

    pub fn converted(inout self, w: Whole, from: u32, to: u32, value: Value, is_any: bool) -> Value {
        let (a, b) = (self.text.word(w, from), self.text.word(w, to))
        if a == b { return value }
        let name = instruction(w, from, to)
        if is_any && check_types.is_float(from) && !check_types.is_float(to) {
            let function = f"@llvm.{name}.sat.{b}.{short(a)}".to_string()
            self.text.declare(f"declare {b} {function}({a})".to_string().as_str())
            return self.call(b, function.as_str(), f"{a} {value}".to_string().as_str())
        }
        self.convert(name, a, value, b)
    }

    // An `Option` of the number, if the type can have it.
    pub fn try_cast(inout self, w: Whole, ins: Ins, ty: u32) -> Value {
        let from = self.type_of(w, ins.b)
        let to = writer.field_of(w, ty, 0, 0)
        let value = self.value(w, ins.b)
        let fits = self.fits(w, from, to, value)
        let made = self.memory(w, ty)
        let (yes, no, behind) = (self.new_label(), self.new_label(), self.new_label())
        self.branch(fits, yes, no)
        self.begin(yes)
        self.store_variant(w, ty, 0, made)
        let number = self.converted(w, from, to, value, false)
        let place = self.behind(made, w.layouts.offset_in(w.p, ty, 0, 0))
        self.store_type(w, to, number, place)
        self.go(behind)
        self.begin(no)
        self.store_variant(w, ty, 1, made)
        self.go(behind)
        self.begin(behind)
        self.load_type(w, ty, made)
    }

    fn fits(inout self, w: Whole, from: u32, to: u32, value: Value) -> Value {
        if from == to { return emit_llvm_text.flag(true) }
        let word = self.text.word(w, from)
        if check_types.is_float(to) {
            if to == check_types.F64 && from != check_types.U128 { return emit_llvm_text.flag(true) }
            if from == check_types.U128 {
                if to == check_types.F64 { return emit_llvm_text.flag(true) }
                // From the middle between the largest `f32` and the next power of two it rounds up. An `f64` has too few digits for that.
                return self.two("icmp ult", word, value, emit_llvm_text.from_bits(0xFFFF_FF80_0000_0000_0000_0000_0000_0000, 128))
            }
            if from != check_types.F64 { return emit_llvm_text.flag(true) }
            // Not above the largest one, or infinite.
            let below = self.two("fcmp ult", DOUBLE, value, end_of_f32(false))
            let above = self.two("fcmp ugt", DOUBLE, value, end_of_f32(true))
            let is_inside = self.two("and", I1, below, above)
            let is_up = self.two("fcmp oeq", DOUBLE, value, infinite(false))
            let is_down = self.two("fcmp oeq", DOUBLE, value, infinite(true))
            let is_infinite = self.two("or", I1, is_up, is_down)
            return self.two("or", I1, is_inside, is_infinite)
        }
        if check_types.is_float(from) {
            let wide = if from == check_types.F64 { value } else { self.convert("fpext", FLOAT, value, DOUBLE) }
            let bits = w.layouts.size(to) * 8
            let (low, high) = if to == check_types.CHAR { (0.0, 1114112.0) } else if check_types.is_signed(to) { (-power(bits - 1), power(bits - 1)) } else { (0.0, power(bits)) }
            let is_from = self.two("fcmp oge", DOUBLE, wide, float(low))
            let is_to = self.two("fcmp olt", DOUBLE, wide, float(high))
            let is_inside = self.two("and", I1, is_from, is_to)
            if to != check_types.CHAR { return is_inside }
            let is_below = self.two("fcmp olt", DOUBLE, wide, float(55296.0))
            let is_above = self.two("fcmp oge", DOUBLE, wide, float(57344.0))
            let is_apart = self.two("or", I1, is_below, is_above)
            return self.two("and", I1, is_inside, is_apart)
        }
        let is_signed = check_types.is_signed(from)
        let wide = if word == I128 { value } else { self.convert(if is_signed { "sext" } else { "zext" }, word, value, I128) }
        if to == check_types.U128 { return if is_signed { self.two("icmp sge", I128, wide, emit_llvm_text.int(0)) } else { emit_llvm_text.flag(true) } }
        let bits = w.layouts.size(to) * 8
        // The largest number of 128 bits has all bits but the first.
        let largest = 0xFFFF_FFFF_FFFF_FFFF_FFFF_FFFF_FFFF_FFFFu128
        let high = if to == check_types.CHAR { 0x10_FFFFu128 } else if to == check_types.BOOL { 1u128 } else { largest >> (if check_types.is_signed(to) { 129 - bits } else { 128 - bits }).to_u128() }
        if from == check_types.U128 {
            let is_inside = self.two("icmp ule", I128, wide, emit_llvm_text.from_bits(high, 128))
            return if to == check_types.CHAR { self.no_surrogate(wide, is_inside) } else { is_inside }
        }
        let low = if check_types.is_signed(to) { emit_llvm_text.from_bits(largest << (bits - 1).to_u128(), 128) } else { emit_llvm_text.int(0) }
        let is_from = self.two("icmp sge", I128, wide, low)
        let is_to = self.two("icmp sle", I128, wide, emit_llvm_text.from_bits(high, 128))
        let is_inside = self.two("and", I1, is_from, is_to)
        if to == check_types.CHAR { self.no_surrogate(wide, is_inside) } else { is_inside }
    }

    fn no_surrogate(inout self, wide: Value, is_inside: Value) -> Value {
        let from = self.two("sub", I128, wide, emit_llvm_text.int(0xD800))
        let is_apart = self.two("icmp uge", I128, from, emit_llvm_text.int(0x800))
        self.two("and", I1, is_inside, is_apart)
    }
}

// The instruction of LLVM from one type to another one. The words of the types are not the same.
pub fn instruction(w: Whole, from: u32, to: u32) -> Str {
    if check_types.is_float(from) && check_types.is_float(to) { return if to == check_types.F64 { "fpext" } else { "fptrunc" } }
    if check_types.is_float(to) { return if check_types.is_signed(from) { "sitofp" } else { "uitofp" } }
    if check_types.is_float(from) { return if check_types.is_signed(to) { "fptosi" } else { "fptoui" } }
    if to == check_types.BOOL || (from != check_types.BOOL && w.layouts.size(from) > w.layouts.size(to)) { return "trunc" }
    if check_types.is_signed(from) { "sext" } else { "zext" }
}

fn short(word: Word) -> Str {
    if word == FLOAT { "f32" } else { "f64" }
}

fn end_of_f32(is_negative: bool) -> Value {
    Value(kind: ValueKind.Float, low: if is_negative { F32_END | 0x8000_0000_0000_0000 } else { F32_END }, high: 0)
}

pub fn infinite(is_negative: bool) -> Value {
    Value(kind: ValueKind.Float, low: if is_negative { 0xFFF0_0000_0000_0000 } else { 0x7FF0_0000_0000_0000 }, high: 0)
}

pub fn float(value: f64) -> Value {
    Value(kind: ValueKind.Float, low: unsafe { ptr_of(&value).cast[u64]().read() }, high: 0)
}

fn power(bits: u32) -> f64 {
    var made = 1.0
    for _ in 0..bits { made *= 2.0 }
    made
}
