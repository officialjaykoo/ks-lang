// `Simd` and `Mask`, and the loads and stores of loops with lanes.
//
// A `Simd[bool, N]` has one bit for each lane, as a comparison gives it. In a `Mask` each lane has a byte, with all bits 1 where it is true.

use base.names
use check.ty.check_types
use check.ty.check_types.Kind
use code.emit_calls.without_comma
use code.emit_casts
use code.layouts
use code.target
use code.emit_llvm_text
use code.emit_llvm_text.DOUBLE
use code.emit_llvm_text.I1
use code.emit_llvm_text.I32
use code.emit_llvm_text.I64
use code.emit_llvm_text.I8
use code.emit_llvm_text.Value
use code.emit_llvm_text.ValueKind
use code.emit_llvm_text.VIEW
use code.emit_llvm_text.Word
use code.emit_values
use code.whole.Whole
use code.writer
use code.writer.Writer
use mir.mir_types
use mir.mir_types.Ins
use mir.mir_types.Op

impl Writer {
    // Whether an instruction with one result works on lanes.
    pub fn is_of_lanes(self, w: Whole, ins: Ins, ty: u32) -> bool {
        let kind = w.item(ty).kind
        ins.op == Op.Simd || ins.op == Op.Load || kind == Kind.Simd || kind == Kind.Mask
    }

    pub fn compute_lanes(inout self, w: Whole, ins: Ins, ty: u32) -> Value {
        let word = self.text.word(w, ty)
        match ins.op {
            Op.Simd => self.lane_method(w, ins, ty),
            Op.Load => {
                let at = self.lanes_at(w, ins.b, ins.c, ty, ins.flags & mir_types.IS_SURE != 0)
                if mir_types.kind_of(ins.b) != mir_types.CONST { self.mark_elements(w, mir_types.number_of(ins.b)) }
                self.load(word, at, w.layouts.size(w.item(ty).a))
            }
            Op.Select => {
                let is_true = self.value(w, ins.b)
                let its = self.type_of(w, ins.b)
                let condition = self.text.word(w, its)
                let a = self.value(w, self.number(w, ins.c))
                let b = self.value(w, self.number(w, ins.c + 1))
                self.choose_lanes(condition, is_true, word, a, b)
            }
            Op.Neg => {
                let value = self.value(w, ins.b)
                if !check_types.is_float(w.item(ty).a) { return self.two("sub", word, emit_llvm_text.ZERO, value) }
                let made = self.register()
                self.body.write_format(f"  {made} = fneg {writer.fast(self.is_relaxed)}{word} {value}\n")
                made
            }
            Op.Not => {
                let value = self.value(w, ins.b)
                self.two("xor", word, value, self.each(w, ty, -1))
            }
            Op.Cast => self.cast_lanes(w, ins, ty),
            Op.WrappingCast => self.cast_lanes(w, ins, ty),
            Op.TruncatedCast => self.cast_lanes(w, ins, ty),
            _ => self.operator_of_lanes(w, ins, ty),
        }
    }

    // The type of a lane. That of a `Mask` is a byte.
    fn lane(inout self, w: Whole, ty: u32) -> Word {
        if w.item(ty).kind == Kind.Mask { I8 } else { self.text.word(w, w.item(ty).a) }
    }

    // The same number in each lane.
    fn each(inout self, w: Whole, ty: u32, number: i64) -> Value {
        emit_llvm_text.each(self.lane(w, ty), emit_llvm_text.int(number))
    }

    fn splat(inout self, one: Word, value: Value, lanes: u32) -> Value {
        if value.kind == ValueKind.Int || value.kind == ValueKind.Float { return emit_llvm_text.each(one, value) }
        let word = self.text.vector_of(one, lanes)
        let first = self.register()
        self.body.write_format(f"  {first} = insertelement {word} poison, {one} {value}, i32 0\n")
        let made = self.register()
        self.body.write_format(f"  {made} = shufflevector {word} {first}, {word} poison, <{lanes} x i32> zeroinitializer\n")
        made
    }

    fn choose_lanes(inout self, condition: Word, is_true: Value, word: Word, a: Value, b: Value) -> Value {
        let made = self.register()
        self.body.write_format(f"  {made} = select {condition} {is_true}, {word} {a}, {word} {b}\n")
        made
    }

    // Where the lanes from an index on are, in a list, a slice or an array.
    fn lanes_at(inout self, w: Whole, list: u32, index: u32, ty: u32, is_sure: bool) -> Value {
        let of = self.type_of(w, list)
        let (first, len) = if mir_types.kind_of(list) == mir_types.CONST {
            let whole = self.value(w, list)
            (self.extract(VIEW, whole, 0), self.extract(VIEW, whole, 1))
        } else {
            let at = self.address(w, mir_types.number_of(list))
            self.elements(w, of, at)
        }
        let at = self.value(w, index)
        let count = layouts.length_of(w.p, w.item(ty).b)
        if !is_sure {
            let is_inside = self.two("icmp ule", I64, at, len)
            let rest = self.two("sub", I64, len, at)
            let is_enough = self.two("icmp uge", I64, rest, emit_llvm_text.count(count))
            let is_right = self.two("and", I1, is_inside, is_enough)
            if self.is_hot(w) { self.check_plain(w, is_right, f"an index is out of bounds for {count} elements".to_string().as_str()) } else {
                self.check(w, is_right, f"index %llu is out of bounds for {count} elements: the length is %llu".to_string().as_str(), [at, len][..])
            }
        } else if w.options.check_proofs {
            let is_inside = self.two("icmp ule", I64, at, len)
            let rest = self.two("sub", I64, len, at)
            let is_enough = self.two("icmp uge", I64, rest, emit_llvm_text.count(count))
            let is_right = self.two("and", I1, is_inside, is_enough)
            self.check(w, is_right, f"proof is wrong: index %llu is out of bounds for {count} elements: the length is %llu".to_string().as_str(), [at, len][..])
        }
        let one = self.lane(w, ty)
        self.element(one, first, at)
    }

    pub fn store_lanes(inout self, w: Whole, ins: Ins) {
        let ty = self.type_of(w, ins.b)
        let value = self.value(w, ins.b)
        let at = self.lanes_at(w, ins.a, ins.c, ty, ins.flags & (mir_types.IS_SURE | mir_types.SAME_INDEX) != 0)
        let word = self.text.word(w, ty)
        self.mark_elements(w, ins.a)
        self.store(word, value, at, w.layouts.size(w.item(ty).a))
    }

    fn cast_lanes(inout self, w: Whole, ins: Ins, ty: u32) -> Value {
        let its = self.type_of(w, ins.b)
        let (from, to) = (w.item(its).a, w.item(ty).a)
        let value = self.value(w, ins.b)
        let (a, b) = (self.text.word(w, its), self.text.word(w, ty))
        if a == b { return value }
        if check_types.is_float(from) && !check_types.is_float(to) && ins.op != Op.Cast {
            let count = layouts.length_of(w.p, w.item(ty).b)
            let name = if check_types.is_signed(to) { "fptosi" } else { "fptoui" }
            let function = f"@llvm.{name}.sat.v{count}i{w.layouts.size(to) * 8}.v{count}{short(from)}".to_string()
            return self.call_lanes(function.as_str(), b, a, [value][..])
        }
        self.convert(emit_casts.instruction(w, from, to), a, value, b)
    }

    // Calls a function of LLVM whose parameters all have the same type.
    fn call_lanes(inout self, name: Str, result: Word, word: Word, values: Slice[Value]) -> Value {
        var (types_text, args) = (String.new(), String.new())
        for value in values {
            types_text.write_format(f"{word}, ")
            args.write_format(f"{word} {value}, ")
        }
        self.text.declare(f"declare {result} {name}({without_comma(types_text)})".to_string().as_str())
        let fast = if self.is_relaxed && !target.is_own(name) && !name.starts_with("@llvm.s") && !name.starts_with("@llvm.u") && !name.starts_with("@llvm.fpto") { "reassoc contract " } else { "" }
        let made = self.register()
        self.body.write_format(f"  {made} = call {fast}{result} {name}({without_comma(args)})\n")
        made
    }

    fn operator_of_lanes(inout self, w: Whole, ins: Ins, ty: u32) -> Value {
        let its = self.type_of(w, ins.b)
        let word = self.text.word(w, its)
        let count = layouts.length_of(w.p, w.item(its).b)
        let a = self.value(w, ins.b)
        var b = self.value(w, ins.c)
        let one = if w.item(its).kind == Kind.Mask { check_types.U8 } else { w.item(its).a }
        if ins.op == Op.Shl || ins.op == Op.Shr {
            let right = self.type_of(w, ins.c)
            let bits = w.layouts.size(one) * 8
            let lane = self.lane(w, its)
            if w.item(right).kind != Kind.Simd {
                let number = if b.kind == ValueKind.Int || w.layouts.size(right) * 8 == bits { b } else {
                    let from = self.text.word(w, right)
                    self.convert(if w.layouts.size(right) * 8 > bits { "trunc" } else { "zext" }, from, b, lane)
                }
                b = self.splat(lane, if number.kind == ValueKind.Int { emit_llvm_text.from_bits((number.low & (bits - 1).to_u64()).to_u128(), bits) } else { number }, count)
            }
            b = self.two("and", word, b, emit_llvm_text.each(lane, emit_llvm_text.count(bits - 1)))
        }
        let name = emit_values.instruction(ins.op, one)
        if (ins.op == Op.Div || ins.op == Op.Rem) && !check_types.is_float(one) { return self.divide_lanes(w, ins, its, a, b) }
        if check_types.is_float(one) && self.is_relaxed && !name.starts_with("fcmp") {
            let made = self.register()
            self.body.write_format(f"  {made} = {name} reassoc contract {word} {a}, {b}\n")
            return made
        }
        let made = self.two(name, word, a, b)
        // A comparison has a bit for each lane.
        if w.item(ty).kind != Kind.Mask || !name.contains("cmp") { return made }
        let bits = self.text.vector_of(I1, count)
        let to = self.text.word(w, ty)
        self.convert("sext", bits, made, to)
    }

    fn divide_lanes(inout self, w: Whole, ins: Ins, ty: u32, a: Value, b: Value) -> Value {
        let word = self.text.word(w, ty)
        let count = layouts.length_of(w.p, w.item(ty).b)
        let name = emit_values.instruction(ins.op, w.item(ty).a)
        let is_const = b.kind == ValueKind.Each
        if !is_const || b.low == 0 {
            let flags = self.text.vector_of(I1, count)
            let is_zero = self.two("icmp eq", word, b, emit_llvm_text.ZERO)
            let any = self.any(flags, is_zero, count)
            let is_right = self.two("xor", I1, any, emit_llvm_text.int(1))
            self.check_plain(w, is_right, "division by zero")
        }
        if !check_types.is_signed(w.item(ty).a) { return self.two(name, word, a, b) }
        // By -1 the CPU would stop at the lowest number.
        let bits = self.text.vector_of(I1, count)
        let is_special = self.two("icmp eq", word, b, self.each(w, ty, -1))
        let by = self.choose_lanes(bits, is_special, word, self.each(w, ty, 1), b)
        let made = self.two(name, word, a, by)
        if ins.op == Op.Rem { return made }
        let other = self.two("sub", word, emit_llvm_text.ZERO, a)
        self.choose_lanes(bits, is_special, word, other, made)
    }

    // Whether one of the bits is 1.
    fn any(inout self, flags: Word, value: Value, count: u32) -> Value {
        let all = self.text.bits(count)
        let made = self.convert("bitcast", flags, value, all)
        self.two("icmp ne", all, made, emit_llvm_text.int(0))
    }

    // The lanes of a `Mask` as bits.
    fn flags_of(inout self, w: Whole, ty: u32, value: Value) -> (Word, Value) {
        let word = self.text.word(w, ty)
        let flags = self.text.vector_of(I1, layouts.length_of(w.p, w.item(ty).b))
        if w.item(ty).kind == Kind.Simd { return (flags, value) }
        (flags, self.convert("trunc", word, value, flags))
    }

    fn lane_method(inout self, w: Whole, ins: Ins, ty: u32) -> Value {
        let count = self.number(w, ins.c)
        // Where the numbers of lanes are.
        let which = ins.c + 1 + count + 1
        var args = List[Value].with_capacity(count.to_usize())
        for i in 0..count { args.push(self.value(w, self.number(w, ins.c + 1 + i))) }
        let its = self.type_of(w, self.number(w, ins.c + 1))
        let word = self.text.word(w, its)
        let to = self.text.word(w, ty)
        let name = w.all.name(ins.b)
        let a = args[checked 0]
        if name == "splat" { return self.splat(word, a, layouts.length_of(w.p, w.item(ty).b)) }
        if name == "from" {
            var made = emit_llvm_text.POISON
            for (i, arg) in args.iter().enumerate() { made = self.put(to, made, word, arg, i.wrapping_to_u32()) }
            return made
        }
        let lanes = layouts.length_of(w.p, w.item(its).b)
        if name == "get" { return self.lane_of(word, a, self.number(w, which)) }
        if name == "set" {
            let one = self.lane(w, its)
            return self.put(word, a, one, args[checked 1], self.number(w, which))
        }
        if name == "shuffle" {
            var order = List[u32].with_capacity(self.number(w, which - 1).to_usize())
            for i in 0..self.number(w, which - 1) { order.push(self.number(w, which + i)) }
            return self.shuffle(word, a, emit_llvm_text.POISON, order)
        }
        if name == "any" || name == "all" || name == "to_bitmask" || name == "select" {
            let (flags, bits) = self.flags_of(w, its, a)
            if name == "select" { return self.choose_lanes(flags, bits, to, args[checked 1], args[checked 2]) }
            if name == "any" && w.item(its).kind == Kind.Simd { return self.any(flags, bits, lanes) }
            let joined = if name == "any" { "or" } else { "and" }
            if name != "to_bitmask" { return self.call_lanes(f"@llvm.vector.reduce.{joined}.v{lanes}i1".to_string().as_str(), I1, flags, [bits][..]) }
            let all = self.text.bits(lanes)
            let made = self.convert("bitcast", flags, bits, all)
            return if lanes == 64 { made } else { self.convert("zext", all, made, I64) }
        }
        let one = w.item(its).a
        let is_float = check_types.is_float(one)
        let suffix = if is_float { f"v{lanes}{short(one)}".to_string() } else { f"v{lanes}i{w.layouts.size(one) * 8}".to_string() }
        let sign = if check_types.is_signed(one) { "s" } else { "u" }
        if name == "min_fast" || name == "max_fast" { return self.pick_fast(name == "min_fast", word, a, args[checked 1]) }
        if name == "min" || name == "max" {
            if is_float { return self.pick(name == "min", word, suffix.as_str(), a, args[checked 1]) }
            return self.call_lanes(f"@llvm.{sign}{name}.{suffix}".to_string().as_str(), word, word, args[..])
        }
        if name == "abs" {
            if is_float { return self.call_lanes(f"@llvm.fabs.{suffix}".to_string().as_str(), word, word, args[..]) }
            if sign == "u" { return a }
            self.text.declare(f"declare {word} @llvm.abs.{suffix}({word}, i1)".to_string().as_str())
            return self.call(word, f"@llvm.abs.{suffix}".to_string().as_str(), f"{word} {a}, i1 false".to_string().as_str())
        }
        if name == "sqrt" || name == "floor" || name == "ceil" || name == "round" { return self.call_lanes(f"@llvm.{name}.{suffix}".to_string().as_str(), word, word, args[..]) }
        if name == "mul_add" { return self.call_lanes(f"@llvm.fma.{suffix}".to_string().as_str(), word, word, args[..]) }
        if name == "approx_recip_sqrt" { return self.approx_recip_sqrt(w, word, a, lanes) }
        if name == "approx_recip" { return self.approx_recip(w, word, a, lanes) }
        if name == "reduce_min" || name == "reduce_max" {
            if is_float { return self.reduce_pick(w, name == "reduce_min", its, a) }
            return self.call_lanes(f"@llvm.vector.reduce.{sign}{name[checked 7..]}.{suffix}".to_string().as_str(), to, word, args[..])
        }
        if name == "sum" || name == "product" {
            let joined = if name == "sum" { "add" } else { "mul" }
            if !is_float { return self.call_lanes(f"@llvm.vector.reduce.{joined}.{suffix}".to_string().as_str(), to, word, args[..]) }
            let function = f"@llvm.vector.reduce.f{joined}.{suffix}".to_string()
            self.text.declare(f"declare {to} {function}({to}, {word})".to_string().as_str())
            let start = emit_casts.float(if name == "sum" { -0.0 } else { 1.0 })
            let made = self.register()
            self.body.write_format(f"  {made} = call {writer.fast(self.is_relaxed)}{to} {function}({to} {start}, {word} {a})\n")
            return made
        }
        if name == "table_lookup_16" || name == "table_lookup_16_fast" { return self.look_up(w, word, a, args[checked 1], lanes, name == "table_lookup_16_fast") }
        self.leave_open(name)
        emit_llvm_text.POISON
    }

    fn put(inout self, word: Word, all: Value, one: Word, value: Value, number: u32) -> Value {
        let made = self.register()
        self.body.write_format(f"  {made} = insertelement {word} {all}, {one} {value}, i32 {number}\n")
        made
    }

    fn lane_of(inout self, word: Word, all: Value, number: u32) -> Value {
        let made = self.register()
        self.body.write_format(f"  {made} = extractelement {word} {all}, i32 {number}\n")
        made
    }

    // The lanes with these numbers, of two vectors behind each other. `NONE` is for any.
    fn shuffle(inout self, word: Word, a: Value, b: Value, order: List[u32]) -> Value {
        var text_of = String.new()
        for (i, number) in order.iter().enumerate() {
            if i > 0 { text_of.push_str(", ") }
            if number == ANY { text_of.push_str("i32 poison") } else { text_of.write_format(f"i32 {number}") }
        }
        let made = self.register()
        self.body.write_format(f"  {made} = shufflevector {word} {a}, {word} {b}, <{order.len()} x i32> <{text_of}>\n")
        made
    }

    // `b < a ? b : a`, or with `>` for the larger one: one instruction. No number in `b` is not taken, and one in `a` stays.
    fn pick_fast(inout self, is_less: bool, word: Word, a: Value, b: Value) -> Value {
        let is_better = self.two(if is_less { "fcmp olt" } else { "fcmp ogt" }, word, b, a)
        let flags = if self.text.lanes_of(word) == 0 { I1 } else { self.text.vector_of(I1, self.text.lanes_of(word)) }
        self.choose_lanes(flags, is_better, word, b, a)
    }

    // A number before none, and `a` if they are equal, which 0.0 and -0.0 are. LLVM's `minnum` leaves open which zero it is.
    fn pick(inout self, is_less: bool, word: Word, suffix: Str, a: Value, b: Value) -> Value {
        let best = self.pick_fast(is_less, word, a, b)
        // Without the fence LLVM would join the two conditions, which takes more instructions.
        let apart = self.call_lanes(f"@llvm.arithmetic.fence.{suffix}".to_string().as_str(), word, word, [best][..])
        let is_none = self.two("fcmp uno", word, a, a)
        let flags = self.text.vector_of(I1, self.text.lanes_of(word))
        self.choose_lanes(flags, is_none, word, b, apart)
    }

    // `pick` of all lanes, from the first to the last. The rule gives the same for any grouping that keeps the order, so this joins neighbours.
    fn reduce_pick(inout self, w: Whole, is_less: bool, ty: u32, all: Value) -> Value {
        let word = self.text.word(w, ty)
        let one = self.lane(w, ty)
        let lanes = layouts.length_of(w.p, w.item(ty).b)
        // Infinity, which no number is worse than, takes the place of each lane without a number.
        let worst = emit_casts.infinite(!is_less)
        var value = self.pick_fast(is_less, word, emit_llvm_text.each(one, worst), all)
        // Swaps inside of 16 bytes are cheap.
        let wide = 16u32 / checked w.layouts.size(w.item(ty).a)
        let near = wide.min(lanes)
        var step = 1u32
        var order = List[u32].with_capacity(lanes.to_usize())
        while step < near {
            order.clear()
            for i in 0..lanes { order.push(i ^ step) }
            let other = self.shuffle(word, value, emit_llvm_text.POISON, order)
            value = self.pick_fast(is_less, word, value, other)
            step *= 2
        }
        var parts = List[Value].new()
        var at = 0u32
        while at < lanes {
            parts.push(self.lane_of(word, value, at))
            at += near
        }
        while parts.len() > 1 {
            var next = List[Value].with_capacity(parts.len() / 2)
            for i in 0..parts.len() / 2 { next.push(self.pick_fast(is_less, one, parts[checked 2 * i], parts[checked 2 * i + 1])) }
            parts = next
        }
        let best = parts[checked 0]
        // Infinity is the result if a lane had it, but if all of them have no number, it is none.
        let (start, rare, behind) = (self.new_label(), self.new_label(), self.new_label())
        self.go(start)
        self.begin(start)
        let is_worst = self.two("fcmp oeq", one, best, worst)
        self.body.write_format(f"  br i1 {is_worst}, label %n{rare}, label %n{behind}, !prof !{emit_llvm_text.UNLIKELY}\n")
        self.begin(rare)
        let same = self.two("fcmp oeq", word, all, emit_llvm_text.each(one, worst))
        let flags = self.text.vector_of(I1, lanes)
        let has_worst = self.any(flags, same, lanes)
        let other = self.choose_value(has_worst, one, worst, emit_values.a_float(check_types.F64, 0x7FF8_0000_0000_0000))
        self.go(behind)
        self.begin(behind)
        let made = self.register()
        self.body.write_format(f"  {made} = phi {one} [ {best}, %n{start} ], [ {other}, %n{rare} ]\n")
        made
    }

    // An estimate of `1 / sqrt(v)` or `1 / v` with at least 12 bits, made of four `f32` at a time.
    fn estimate(inout self, w: Whole, word: Word, value: Value, lanes: u32, is_root: bool) -> Value {
        let cpu = w.options.system.platform().cpu
        let (name, step) = if is_root { (cpu.recip_sqrt, cpu.recip_sqrt_step) } else { (cpu.recip, cpu.recip_step) }
        let small = self.text.vector_of(emit_llvm_text.FLOAT, lanes)
        let four = self.text.vector_of(emit_llvm_text.FLOAT, 4)
        let narrow = self.convert("fptrunc", word, value, small)
        var parts = List[Value].new()
        var from = 0u32
        var order = List[u32].with_capacity(4)
        while from < lanes {
            order.clear()
            for i in from..from + 4 { order.push(if i < lanes { i } else { ANY }) }
            let part = self.shuffle(small, narrow, emit_llvm_text.POISON, order)
            var made = self.plain_call(name, four, part)
            if !step.is_empty() {
                let from = if is_root { self.two("fmul contract", four, part, made) } else { part }
                let better = self.call_lanes(step, four, four, [from, made][..])
                made = self.two("fmul contract", four, made, better)
            }
            parts.push(move made)
            from += 4
        }
        var size = 4u32
        while parts.len() > 1 {
            let its = self.text.vector_of(emit_llvm_text.FLOAT, size)
            var next = List[Value].with_capacity(parts.len() / 2)
            for i in 0..parts.len() / 2 {
                order.clear()
                for k in 0..size * 2 { order.push(k) }
                next.push(self.shuffle(its, parts[checked 2 * i], parts[checked 2 * i + 1], order))
            }
            parts = next
            size *= 2
        }
        var made = parts[checked 0]
        if lanes < 4 {
            var order = List[u32].with_capacity(lanes.to_usize())
            for i in 0..lanes { order.push(i) }
            made = self.shuffle(four, made, emit_llvm_text.POISON, order)
        }
        self.convert("fpext", small, made, word)
    }

    fn plain_call(inout self, name: Str, word: Word, value: Value) -> Value {
        self.text.declare(f"declare {word} {name}({word})".to_string().as_str())
        self.call(word, name, f"{word} {value}".to_string().as_str())
    }

    // `1 / sqrt(v)`: the estimate with 12 bits, then one step of third order, which leaves a relative error of about 1.2e-10.
    fn approx_recip_sqrt(inout self, w: Whole, word: Word, value: Value, lanes: u32) -> Value {
        let x = self.estimate(w, word, value, lanes, true)
        // `y` is close to 1. The result is `x * (3/8 y^2 - 5/4 y + 15/8)`.
        let vx = self.two("fmul contract", word, value, x)
        let y = self.two("fmul contract", word, vx, x)
        let part = self.two("fmul contract", word, y, emit_llvm_text.each(DOUBLE, emit_casts.float(0.375)))
        let a = self.two("fmul contract", word, part, y)
        let other = self.two("fmul contract", word, y, emit_llvm_text.each(DOUBLE, emit_casts.float(1.25)))
        let b = self.two("fsub contract", word, other, emit_llvm_text.each(DOUBLE, emit_casts.float(1.875)))
        let sum = self.two("fsub contract", word, a, b)
        self.two("fmul contract", word, x, sum)
    }

    // `1 / v`: the estimate with an error `e`, then `x * (1 + e + e^2)`, which leaves a relative error of about 5e-11.
    fn approx_recip(inout self, w: Whole, word: Word, value: Value, lanes: u32) -> Value {
        let x = self.estimate(w, word, value, lanes, false)
        let vx = self.two("fmul contract", word, value, x)
        let e = self.two("fsub contract", word, emit_llvm_text.each(DOUBLE, emit_casts.float(1.0)), vx)
        let square = self.two("fmul contract", word, e, e)
        let both = self.two("fadd contract", word, square, e)
        let part = self.two("fmul contract", word, x, both)
        self.two("fadd contract", word, part, x)
    }

    // For each lane the byte of the table with that index, in its own 16 bytes, and 0 for an index above 15. The fast one is what x86 does: it
    // looks at the lowest four bits, and gives 0 from 128 on.
    fn look_up(inout self, w: Whole, word: Word, table: Value, index: Value, lanes: u32, is_fast: bool) -> Value {
        let cpu = w.options.system.platform().cpu
        // With 0x70 added, but at most 0xFF, 0 to 15 keep their lowest bits, and all above have the highest one.
        let at = if cpu.finds_none_from_16 { if is_fast { self.two("and", word, index, emit_llvm_text.each(I8, emit_llvm_text.int(0x8F))) } else { index } } else if is_fast { index } else { self.call_lanes(f"@llvm.uadd.sat.v{lanes}i8".to_string().as_str(), word, word, [index, emit_llvm_text.each(I8, emit_llvm_text.int(0x70))][..]) }
        if !self.can(w).has_look_up { return self.look_up_each(word, table, at, lanes) }
        if lanes == 32 && self.can(w).has_avx2 { return self.call_lanes(target.LOOK_UP_TWICE, word, word, [table, at][..]) }
        let half = self.text.vector_of(I8, 16)
        var parts = List[Value].with_capacity((lanes / 16).to_usize())
        var order = List[u32].with_capacity(16)
        for i in 0..lanes / 16 {
            order.clear()
            for k in i * 16..i * 16 + 16 { order.push(k) }
            let a = if lanes == 16 { table } else { self.shuffle(word, table, emit_llvm_text.POISON, order) }
            let b = if lanes == 16 { at } else { self.shuffle(word, at, emit_llvm_text.POISON, order) }
            parts.push(self.call_lanes(cpu.look_up, half, half, [a, b][..]))
        }
        if lanes == 16 { return parts[checked 0] }
        var order = List[u32].with_capacity(32)
        for i in 0..32u32 { order.push(i) }
        self.shuffle(half, parts[checked 0], parts[checked 1], order)
    }

    // The same for a CPU without `pshufb`.
    fn look_up_each(inout self, word: Word, table: Value, at: Value, lanes: u32) -> Value {
        var made = emit_llvm_text.POISON
        for i in 0..lanes {
            let index = self.register()
            self.body.write_format(f"  {index} = extractelement {word} {at}, i32 {i}\n")
            let low = self.two("and", I8, index, emit_llvm_text.int(15))
            let place = self.two("or", I8, low, emit_llvm_text.count(i / 16 * 16))
            let byte = self.register()
            self.body.write_format(f"  {byte} = extractelement {word} {table}, i8 {place}\n")
            let next = self.register()
            self.body.write_format(f"  {next} = insertelement {word} {made}, i8 {byte}, i32 {i}\n")
            made = next
        }
        let is_high = self.two("icmp slt", word, at, emit_llvm_text.ZERO)
        let made_word = self.text.vector_of(I1, lanes)
        let all = self.register()
        self.body.write_format(f"  {all} = select {made_word} {is_high}, {word} zeroinitializer, {word} {made}\n")
        all
    }

    // `__simd_load_u32x8` and its like, for the sorts.
    pub fn eight(inout self, w: Whole, ins: Ins, name: Str, first: u32) -> Value {
        if !self.can(w).has_avx2 {
            self.check_plain(w, emit_llvm_text.flag(false), "this CPU has no AVX2")
            return emit_llvm_text.POISON
        }
        let word = self.text.vector_of(I32, 8)
        if name == "__simd_permute_u32x8" {
            let (from, at) = (self.memory_with(w, self.number(w, first)), self.memory_with(w, self.number(w, first + 1)))
            let (a, b) = (self.load(word, from, 4), self.load(word, at, 4))
            let made = self.call_lanes(target.PERMUTE, word, word, [a, b][..])
            return self.give_eight(w, ins, made)
        }
        let number = self.value(w, self.number(w, first))
        let at = self.convert("inttoptr", I64, number, emit_llvm_text.PTR)
        if name == "__simd_load_u32x8" {
            let made = self.load(word, at, 1)
            return self.give_eight(w, ins, made)
        }
        let from = self.memory_with(w, self.number(w, first + 1))
        let made = self.load(word, from, 4)
        self.store(word, made, at, 1)
        emit_llvm_text.POISON
    }

    // Eight lanes as an array, the result of `ins`.
    fn give_eight(inout self, w: Whole, ins: Ins, value: Value) -> Value {
        let word = self.text.vector_of(I32, 8)
        let to = self.address(w, ins.a)
        self.store(word, value, to, 4)
        let ty = self.type_at(w, ins.a)
        if self.moves_in_memory(w, ty) { return emit_llvm_text.POISON }
        let its = self.text.word(w, ty)
        self.load(its, to, 4)
    }
}

// A lane that nobody reads.
comptime let ANY: u32 = 0xFFFF_FFFF

fn short(ty: u32) -> Str {
    if ty == check_types.F32 { "f32" } else { "f64" }
}
