// What writes the functions of a module: its state, and the steps that all parts of it use, which are loads, stores, addresses, jumps and stops.
//
// A function is written as Rust writes it: each local has memory of its own, every use loads and every result is stored. LLVM makes registers of
// these. Its text has three parts: the start with the memory, the blocks in their order, and behind them the blocks in which the program stops.

use base.names
use check.ty.check_types
use check.ty.check_types.Kind
use code.debug.Debug
use code.in_place.InPlace
use code.layouts
use code.layouts.TagKind
use code.emit_scopes.Header
use code.emit_scopes.Scope
use code.target.Platform
use code.emit_llvm_text
use code.emit_llvm_text.Text
use code.emit_llvm_text.Value
use code.emit_llvm_text.ValueKind
use code.emit_llvm_text.Word
use code.emit_llvm_text.I1
use code.emit_llvm_text.I32
use code.emit_llvm_text.I64
use code.emit_llvm_text.I8
use code.emit_llvm_text.PTR
use code.whole.Whole
use mir.mir_types
use mir.mir_types.Path
use mir.mir_types.Place
use mir.mir_types.Step
use mir.mir_types.Unit
use mir.known
use parse.tree.NONE

// A value of more bytes is copied from memory to memory, and one of fewer if it has an array of more than the second number.
comptime let MOST_LOADED: u32 = 128
comptime let MOST_ARRAY: u32 = 32

comptime let NO_NUMBERS: Array[Value, 1] = [Value(kind: ValueKind.Poison, low: 0, high: 0)]

// Where a local is.
@derive(Copy)
pub type Home {
    pub at: Value,
    // There is the address of the place that it is a name for.
    pub is_lent: bool,
}

// A number in a value with fields.
@derive(Copy)
pub type Leaf {
    pub at: u32,
    pub word: Word,
}

// The numbers of the parameters that no program writes: the memory for the result, and the place of the caller.

pub type Writer {
    pub text: Text,
    pub debug: Debug,
    // The number of its module.
    pub module: u32,
    // The version of the function that it writes, or 0: see `versions.ks`.
    pub version: u32,
    // What it writes now.
    pub unit: u32,
    pub u: Unit,
    pub node: u32,
    pub block: u32,
    pub homes: List[Home],
    pub in_place: InPlace,
    pub is_relaxed: bool,
    // Whether the unit stops if a number is too large for its type.
    pub stops_overflow: bool,
    // The lists that stay apart, and what the next load or store says of them.
    pub scopes: List[Scope],
    pub headers: List[Header],
    pub mark: String,
    // In a function that waits: where it does, by the number of the instruction, and the frame of the callee.
    pub waits: bool,
    pub points: List[(u32, u32)],
    pub callee: Value,
    registers: u32,
    labels: u32,
    temps: u32,
    // What is in front of the first block, the blocks, and those in which the program stops.
    pub entry: String,
    pub body: String,
    pub tail: String,
    pub steps: List[Path],
    // What nothing writes yet, with its unit.
    pub open: List[(u32, String)],
}

impl Writer {
    pub fn new(platform: Platform) -> Writer {
        let range = mir_types.Range(first: 0, count: 0)
        let none = Unit(item: 0, body: NONE, inner: NONE, params: 0, ins: range, blocks: range, locals: range, places: range, paths: range, consts: range, extra: range, preds: range, types: range, functions: range)
        Writer(
            text: Text.new(platform), debug: Debug.new(), module: 0, version: 0, unit: 0, u: none, node: NONE, block: 0, homes: List.new(), in_place: InPlace.new(), is_relaxed: false, stops_overflow: false, scopes: List.new(), headers: List.new(), mark: String.new(), waits: false, points: List.new(), callee: emit_llvm_text.POISON, registers: 0, labels: 0, temps: 0, entry: String.new(), body: String.new(),
            tail: String.new(), steps: List.new(), open: List.new(),
        )
    }

    pub fn start(inout self) {
        self.entry.clear()
        self.body.clear()
        self.tail.clear()
        self.homes.clear()
        self.registers = 0
        self.labels = 0
        self.temps = 0
        self.node = NONE
        self.mark.clear()
        self.debug.clear()
    }

    pub fn leave_open(inout self, what: Str) {
        self.open.push((self.unit, what.to_string()))
    }

    // Values.

    pub fn register(inout self) -> Value {
        self.registers += 1
        emit_llvm_text.value(ValueKind.Register, self.registers - 1)
    }

    pub fn new_label(inout self) -> u32 {
        self.labels += 1
        self.labels - 1
    }

    // The next instructions are in a block of its own.
    pub fn begin(inout self, label: u32) {
        self.body.write_format(f"n{label}:\n")
    }

    pub fn go(inout self, label: u32) {
        self.body.write_format(f"  br label %n{label}\n")
    }

    pub fn branch(inout self, is_true: Value, yes: u32, no: u32) {
        self.body.write_format(f"  br i1 {is_true}, label %n{yes}, label %n{no}\n")
    }

    pub fn load(inout self, word: Word, at: Value, align: u32) -> Value {
        let made = self.register()
        self.body.write_format(f"  {made} = load {word}, ptr {at}, align {align}{self.mark}\n")
        self.mark.clear()
        made
    }

    pub fn store(inout self, word: Word, value: Value, at: Value, align: u32) {
        self.body.write_format(f"  store {word} {value}, ptr {at}, align {align}{self.mark}\n")
        self.mark.clear()
    }

    pub fn load_type(inout self, w: Whole, ty: u32, at: Value) -> Value {
        let word = self.text.word(w, ty)
        self.load(word, at, w.layouts.align(ty))
    }

    pub fn store_type(inout self, w: Whole, ty: u32, value: Value, at: Value) {
        let word = self.text.word(w, ty)
        self.store(word, value, at, w.layouts.align(ty))
    }

    // An instruction with two operands of the same type.
    pub fn two(inout self, name: Str, word: Word, a: Value, b: Value) -> Value {
        let made = self.register()
        self.body.write_format(f"  {made} = {name} {word} {a}, {b}\n")
        made
    }

    pub fn convert(inout self, name: Str, word: Word, a: Value, to: Word) -> Value {
        let made = self.register()
        self.body.write_format(f"  {made} = {name} {word} {a} to {to}\n")
        made
    }

    pub fn choose_value(inout self, is_true: Value, word: Word, a: Value, b: Value) -> Value {
        let made = self.register()
        self.body.write_format(f"  {made} = select i1 {is_true}, {word} {a}, {word} {b}\n")
        made
    }

    pub fn extract(inout self, word: Word, a: Value, number: u32) -> Value {
        let made = self.register()
        self.body.write_format(f"  {made} = extractvalue {word} {a}, {number}\n")
        made
    }

    pub fn insert(inout self, word: Word, a: Value, of: Word, b: Value, number: u32) -> Value {
        let made = self.register()
        self.body.write_format(f"  {made} = insertvalue {word} {a}, {of} {b}, {number}\n")
        made
    }

    // The place some bytes further on.
    pub fn behind(inout self, at: Value, bytes: u32) -> Value {
        if bytes == 0 { return at }
        let made = self.register()
        self.body.write_format(f"  {made} = getelementptr inbounds nuw i8, ptr {at}, i64 {bytes}\n")
        made
    }

    pub fn element(inout self, word: Word, at: Value, number: Value) -> Value {
        let made = self.register()
        self.body.write_format(f"  {made} = getelementptr inbounds {word}, ptr {at}, i64 {number}\n")
        made
    }

    // A pointer and a length.
    pub fn view(inout self, at: Value, len: Value) -> Value {
        let first = self.insert(emit_llvm_text.VIEW, emit_llvm_text.POISON, PTR, at, 0)
        self.insert(emit_llvm_text.VIEW, first, I64, len, 1)
    }

    // A call with the text of its arguments.
    pub fn call(inout self, word: Word, name: Str, args: Str) -> Value {
        if word == emit_llvm_text.VOID {
            self.body.write_format(f"  call void {name}({args})\n")
            return emit_llvm_text.POISON
        }
        let made = self.register()
        self.body.write_format(f"  {made} = call {word} {name}({args})\n")
        made
    }

    // Memory until the function returns.
    pub fn memory(inout self, w: Whole, ty: u32) -> Value {
        let word = self.text.word(w, ty)
        self.memory_of(word, w.layouts.align(ty))
    }

    pub fn memory_of(inout self, word: Word, align: u32) -> Value {
        let made = self.new_temp()
        self.entry.write_format(f"  {made} = alloca {word}, align {align}\n")
        made
    }

    // A name for a value that the start of the function makes.
    pub fn new_temp(inout self) -> Value {
        self.temps += 1
        emit_llvm_text.value(ValueKind.Temp, self.temps - 1)
    }

    // An integer of up to 64 bits as one of 64.
    pub fn wide(inout self, w: Whole, ty: u32, value: Value) -> Value {
        let size = w.layouts.size(ty)
        if size == 8 { return value }
        if value.kind == ValueKind.Int { return if is_signed(ty) { value } else { emit_llvm_text.from_bits(value.low.to_u128() & ((1u128 << (size * 8).to_u128()) - 1), 64) } }
        let word = self.text.word(w, ty)
        self.convert(if is_signed(ty) { "sext" } else { "zext" }, word, value, I64)
    }

    // Copies.

    // Whether values of the type go from place to place with one copy of memory, and are never loaded as a whole.
    pub fn moves_in_memory(self, w: Whole, ty: u32) -> bool {
        if !w.p.has(ty, known.IS_AGGREGATE) { return false }
        let size = w.layouts.size(ty)
        size > MOST_LOADED || (size > MOST_ARRAY && has_large_array(w, ty))
    }

    pub fn copy_bytes(inout self, w: Whole, ty: u32, to: Value, from: Value, can_overlap: bool) {
        let of = w.layouts.all[checked ty.to_usize()]
        let name = if can_overlap { "memmove" } else { "memcpy" }
        self.text.declare(f"declare void @llvm.{name}.p0.p0.i64(ptr, ptr, i64, i1)".to_string().as_str())
        self.body.write_format(f"  call void @llvm.{name}.p0.p0.i64(ptr align {of.align} {to}, ptr align {of.align} {from}, i64 {of.size}, i1 false)\n")
    }

    // From one place to another one, which is apart from it or the same.
    pub fn copy_value(inout self, w: Whole, ty: u32, to: Value, from: Value) {
        if self.moves_in_memory(w, ty) { return self.copy_bytes(w, ty, to, from, false) }
        let value = self.load_type(w, ty, from)
        self.store_type(w, ty, value, to)
    }

    // What a function gives.

    // The type of the result for LLVM. A value with fields is returned as the numbers in it.
    pub fn result_word(inout self, w: Whole, ty: u32) -> Word {
        if ty == check_types.UNIT { return emit_llvm_text.VOID }
        if !w.p.has(ty, known.IS_AGGREGATE) { return self.text.word(w, ty) }
        let parts = self.leaves(w, ty)
        if parts.is_empty() { return emit_llvm_text.VOID }
        if parts.len() == 1 { return parts[checked 0].word }
        var body = String.new()
        for part in parts { body.write_format(f", {part.word}") }
        self.text.same(f"{{ {body.as_str()[checked 2..]} }}".to_string().as_str())
    }

    // The numbers in a value that is returned.
    pub fn leaves(inout self, w: Whole, ty: u32) -> List[Leaf] {
        var all = List[Leaf].new()
        self.find_leaves(w, ty, 0, &all)
        all
    }

    fn find_leaves(inout self, w: Whole, ty: u32, at: u32, inout to: List[Leaf]) {
        let of = w.item(ty)
        // Nobody reads it.
        if ty == check_types.UNIT || of.kind == Kind.FnItem || of.kind == Kind.FnType { return }
        if of.kind == Kind.Array {
            for i in 0..layouts.length_of(w.p, of.b) { self.find_leaves(w, of.a, at + i * w.layouts.size(of.a), &to) }
        } else if ty == check_types.STR || of.kind == Kind.Slice || of.kind == Kind.SliceMut || of.kind == Kind.BoxedFn {
            for i in 0..w.layouts.size(ty) / 8 { to.push(Leaf(at: at + i * 8, word: if i == 0 || of.kind == Kind.BoxedFn { PTR } else { I64 })) }
        } else if w.is_enum(ty) {
            let its = w.layouts.all[checked ty.to_usize()]
            for piece in w.layouts.pieces[checked its.first_piece.to_usize()..(its.first_piece + its.piece_count).to_usize()] {
                to.push(Leaf(at: at + piece.at, word: if piece.is_ptr { PTR } else { emit_llvm_text.int_word(piece.size) }))
            }
        } else if of.kind == Kind.Declared && w.p.checked_program.heads.has_attribute(w.s, of.row(), names.UNION) {
            // Unions have overlapping fields of possibly different types: copy raw byte chunks to preserve bits.
            var pos = 0u32
            let total = w.layouts.size(ty)
            while pos < total {
                let left = total - pos
                let chunk = if left >= 8 { 8u32 } else if left >= 4 { 4 } else if left >= 2 { 2 } else { 1 }
                to.push(Leaf(at: at + pos, word: emit_llvm_text.int_word(chunk)))
                pos += chunk
            }
        } else if w.p.has(ty, known.IS_AGGREGATE) {
            for (i, field) in w.p.known.fields(ty).iter().enumerate() { self.find_leaves(w, field, at + w.layouts.offset(w.p, ty, i.wrapping_to_u32()), &to) }
        } else { to.push(Leaf(at: at, word: self.text.word(w, ty))) }
    }

    // Reads a value that a function returns.
    pub fn load_result(inout self, w: Whole, ty: u32, at: Value) -> Value {
        if !w.p.has(ty, known.IS_AGGREGATE) { return self.load_type(w, ty, at) }
        let word = self.result_word(w, ty)
        let parts = self.leaves(w, ty)
        var all = emit_llvm_text.POISON
        for (i, part) in parts.iter().enumerate() {
            let place = self.behind(at, part.at)
            let one = self.load(part.word, place, align_at(w.layouts.align(ty), part.at))
            if parts.len() == 1 { return one }
            all = self.insert(word, all, part.word, one, i.wrapping_to_u32())
        }
        all
    }

    pub fn store_result(inout self, w: Whole, ty: u32, value: Value, at: Value) {
        if !w.p.has(ty, known.IS_AGGREGATE) { return self.store_type(w, ty, value, at) }
        let word = self.result_word(w, ty)
        let parts = self.leaves(w, ty)
        for (i, part) in parts.iter().enumerate() {
            let one = if parts.len() == 1 { value } else { self.extract(word, value, i.wrapping_to_u32()) }
            let place = self.behind(at, part.at)
            self.store(part.word, one, place, align_at(w.layouts.align(ty), part.at))
        }
    }

    // Variants.

    // Makes the `enum` in a place one of a variant, whose fields are written before or after.
    pub fn store_variant(inout self, w: Whole, ty: u32, variant: u32, at: Value) {
        let tag = w.layouts.tag(ty)
        if tag.kind == TagKind.None || (tag.kind == TagKind.Niche && tag.main == variant) { return }
        let place = self.behind(at, tag.at)
        if tag.is_ptr { return self.store(PTR, emit_llvm_text.NULL, place, 8) }
        let number = if tag.kind == TagKind.Number { variant.to_u64() } else { tag.first + (variant - tag.low).to_u64() }
        self.store(emit_llvm_text.int_word(tag.size), emit_llvm_text.from_bits(number.to_u128(), tag.size * 8), place, tag.size)
    }

    // The number of the variant that the `enum` in a place has, as an `i32`.
    pub fn load_variant(inout self, w: Whole, ty: u32, at: Value) -> Value {
        let tag = w.layouts.tag(ty)
        if tag.kind == TagKind.None { return emit_llvm_text.int(0) }
        let place = self.behind(at, tag.at)
        let word = emit_llvm_text.int_word(tag.size)
        if tag.kind == TagKind.Number {
            let count = w.p.known.variants_of(ty).len().to_u64()
            let made = self.register()
            self.body.write_format(f"  {made} = load {word}, ptr {place}, align {tag.size}")
            if count > 0 && count < 1u64 << (tag.size * 8).to_u64() {
                let range = self.text.node(f"{word} 0, {word} {emit_llvm_text.from_bits(count.to_u128(), tag.size * 8)}".to_string().as_str())
                self.body.write_format(f", !range !{range}")
            }
            self.body.push('\n')
            return if tag.size == 4 { made } else { self.convert("zext", word, made, I32) }
        }
        let found = self.load(if tag.is_ptr { PTR } else { word }, place, tag.size)
        if tag.is_ptr || tag.low == tag.high {
            let first = if tag.is_ptr { emit_llvm_text.NULL } else { emit_llvm_text.from_bits(tag.first.to_u128(), tag.size * 8) }
            let is_other = self.two("icmp eq", if tag.is_ptr { PTR } else { word }, found, first)
            return self.choose_value(is_other, I32, emit_llvm_text.count(tag.low), emit_llvm_text.count(tag.main))
        }
        var nth = self.two("sub", word, found, emit_llvm_text.from_bits(tag.first.to_u128(), tag.size * 8))
        let is_other = self.two("icmp ult", word, nth, emit_llvm_text.from_bits((tag.high - tag.low + 1).to_u128(), tag.size * 8))
        if tag.size != 4 { nth = self.convert(if tag.size > 4 { "trunc" } else { "zext" }, word, nth, I32) }
        let other = self.two("add", I32, nth, emit_llvm_text.count(tag.low))
        self.choose_value(is_other, I32, other, emit_llvm_text.count(tag.main))
    }

    // Stops.

    // The place in the program that code is written for: in std that of the caller, if it is known.
    pub fn stop_place(inout self, w: Whole) -> Value {
        if w.head(self.unit).has_caller { return emit_llvm_text.value(ValueKind.Param, emit_llvm_text.CALLER) }
        let place = w.stops.place(w, self.unit, self.node)
        emit_llvm_text.value(ValueKind.Str, self.text.text(place.as_str()))
    }

    // Ends the block, and the program.
    pub fn stop(inout self, w: Whole, reason: Str) { self.stop_with(w, reason, NO_NUMBERS[checked ..0]) }

    pub fn stop_with(inout self, w: Whole, reason: Str, numbers: Slice[Value]) {
        let place = self.stop_place(w)
        let why = self.text.text(reason)
        push_stop(&self.body, why, place, numbers)
    }

    pub fn check_plain(inout self, w: Whole, is_true: Value, reason: Str) {
        self.check(w, is_true, reason, NO_NUMBERS[checked ..0])
    }

    // Goes on only if it is true. The reason is a format for the numbers, of which there are at most three with 64 bits each.
    pub fn check(inout self, w: Whole, is_true: Value, reason: Str, numbers: Slice[Value]) {
        let (fine, wrong) = (self.new_label(), self.new_label())
        self.body.write_format(f"  br i1 {is_true}, label %n{fine}, label %n{wrong}, !prof !{emit_llvm_text.LIKELY}\n")
        let place = self.stop_place(w)
        let why = self.text.text(reason)
        self.tail.write_format(f"n{wrong}:\n")
        self.mark_stop()
        push_stop(&self.tail, why, place, numbers)
        self.begin(fine)
    }

    pub fn is_hot(self, w: Whole) -> bool {
        w.stops.is_hot(self.unit, self.block)
    }

    pub fn check_index(inout self, w: Whole, index: Value, len: Value) {
        let is_inside = self.two("icmp ult", I64, index, len)
        if self.is_hot(w) { self.check_plain(w, is_inside, "an index is out of bounds") } else { self.check(w, is_inside, "index %llu is out of bounds: the length is %llu", [index, len][..]) }
    }

    // Places.

    pub fn place(self, w: Whole, number: u32) -> Place {
        w.lists(self.unit).place(self.u, number)
    }

    // The id of the type of a place.
    pub fn type_at(self, w: Whole, number: u32) -> u32 {
        w.lists(self.unit).ty(self.u, self.place(w, number).ty)
    }

    pub fn type_of_local(self, w: Whole, local: u32) -> u32 {
        w.lists(self.unit).ty(self.u, w.lists(self.unit).local(self.u, local).ty)
    }

    pub fn address(inout self, w: Whole, number: u32) -> Value {
        let of = self.place(w, number)
        self.address_of(w, of.local, of.path)
    }

    // The place of a value inside of a local.
    pub fn address_of(inout self, w: Whole, local: u32, path: u32) -> Value {
        self.steps.clear()
        var next = path
        while next != 0 {
            let step = w.lists(self.unit).path(self.u, next)
            next = step.before
            self.steps.push(move step)
        }
        let home = self.homes[checked local.to_usize()]
        var at = if home.is_lent { self.load(PTR, home.at, 8) } else { home.at }
        var ty = self.type_of_local(w, local)
        // The bytes that are not in `at` yet, the variant that the next field is of, and the index of a list with columns.
        var (bytes, variant) = (0u32, NONE)
        var row: Option[Value] = None
        var list = ty
        var i = self.steps.len()
        while i > 0 {
            i -= 1
            let step = self.steps[checked i]
            match step.step {
                Step.Start => {}
                Step.Variant => { variant = step.number }
                Step.Field => {
                    match row {
                        Some(index) => {
                            // `ty` is that of the element, and `at` is the list.
                            at = self.column(w, list, at, ty, step.number, index)
                            row = None
                        }
                        None => { bytes += if variant == NONE { w.layouts.offset(w.p, ty, step.number) } else { w.layouts.offset_in(w.p, ty, variant, step.number) } }
                    }
                    ty = field_of(w, ty, variant, step.number)
                    variant = NONE
                }
                Step.Deref => {
                    let place = self.behind(at, bytes)
                    at = self.load(PTR, place, 8)
                    bytes = 0
                    ty = w.item(ty).a
                }
                _ => {
                    at = self.behind(at, bytes)
                    bytes = 0
                    let index = self.index(w, step.number)
                    let (first, len) = self.elements(w, ty, at)
                    if step.step != Step.SureIndex {
                        self.check_index(w, index, len)
                    } else if w.options.check_proofs {
                        let is_inside = self.two("icmp ult", I64, index, len)
                        self.check(w, is_inside, "proof is wrong: index %llu is out of bounds: the length is %llu", [index, len][..])
                    }
                    let is_columns = w.p.has(ty, known.HAS_COLUMNS)
                    list = ty
                    ty = element_of(w, ty)
                    if is_columns { row = Some(index) } else {
                        let word = self.text.word(w, ty)
                        at = self.element(word, first, index)
                    }
                }
            }
        }
        self.behind(at, bytes)
    }

    // The local with the number of an element, with 64 bits.
    fn index(inout self, w: Whole, local: u32) -> Value {
        let ty = self.type_of_local(w, local)
        let home = self.homes[checked local.to_usize()]
        let at = if home.is_lent { self.load(PTR, home.at, 8) } else { home.at }
        let value = self.load_type(w, ty, at)
        self.wide(w, ty, value)
    }

    // Where the elements of a list, a slice or an array in a place start, and how many there are. For a list with columns it is the place itself.
    pub fn elements(inout self, w: Whole, ty: u32, at: Value) -> (Value, Value) {
        let of = w.item(ty)
        if of.kind == Kind.Array { return (at, emit_llvm_text.count(layouts.length_of(w.p, of.b))) }
        if of.kind == Kind.Slice || of.kind == Kind.SliceMut {
            let first = self.load(PTR, at, 8)
            let place = self.behind(at, 8)
            return (first, self.load(I64, place, 8))
        }
        if w.p.has(ty, known.HAS_COLUMNS) { return (at, self.length(w, ty, at)) }
        self.mark_header(w, ty)
        let first = self.load(PTR, at, 8)
        (first, self.length(w, ty, at))
    }

    pub fn length(inout self, w: Whole, ty: u32, at: Value) -> Value {
        let of = w.item(ty)
        if of.kind == Kind.Array { return emit_llvm_text.count(layouts.length_of(w.p, of.b)) }
        // The length of a view, and of a list in front of its capacity.
        let place = self.behind(at, if of.kind == Kind.Slice || of.kind == Kind.SliceMut || ty == check_types.STR { 8 } else { w.layouts.size(ty) - 16 })
        if of.kind == Kind.Declared { self.mark_header(w, ty) }
        self.load(I64, place, 8)
    }

    fn column(inout self, w: Whole, list_type: u32, list: Value, element: u32, field: u32, index: Value) -> Value {
        let place = self.behind(list, field * 8)
        self.mark_header(w, list_type)
        let first = self.load(PTR, place, 8)
        let word = self.text.word(w, field_of(w, element, NONE, field))
        self.element(word, first, index)
    }
}

fn push_stop(inout to: String, why: u32, place: Value, numbers: Slice[Value]) {
    to.write_format(f"  call void @__ks_stop(ptr @s{why}, ptr {place}")
    for i in 0..3usize { to.write_format(f", i64 {if i < numbers.len() { numbers[i] } else { emit_llvm_text.int(0) }}") }
    to.push_str(")\n  call void @llvm.trap()\n  unreachable\n")
}

pub fn field_of(w: Whole, ty: u32, variant: u32, number: u32) -> u32 {
    let first = if variant == NONE { 0u32 } else { w.p.known.variants_of(ty)[checked variant.to_usize()].0 }
    w.p.known.fields(ty)[checked (first + number).to_usize()]
}

// The type of the elements of a list, a slice or an array.
pub fn element_of(w: Whole, ty: u32) -> u32 {
    let of = w.item(ty)
    if of.kind == Kind.Declared { w.p.checked_program.heads.pool.list(of)[checked 0] } else { of.a }
}

pub fn is_signed(ty: u32) -> bool {
    ty >= check_types.I8 && ty <= check_types.ISIZE
}

pub fn is_float(ty: u32) -> bool {
    ty == check_types.F32 || ty == check_types.F64
}

fn has_large_array(w: Whole, ty: u32) -> bool {
    let of = w.item(ty)
    if of.kind == Kind.Array { return w.layouts.size(ty) > MOST_ARRAY }
    if w.is_enum(ty) || (of.kind != Kind.Declared && of.kind != Kind.Tuple) { return false }
    w.p.known.fields(ty).iter().any(fn(field) => has_large_array(w, field))
}

// What a fast instruction may do.
pub fn fast(is_relaxed: bool) -> Str {
    if is_relaxed { "reassoc contract " } else { "" }
}

// How aligned the place some bytes behind one with this alignment is.
pub fn align_at(align: u32, bytes: u32) -> u32 {
    var found = align
    while bytes % checked found != 0 { found /= 2 }
    found
}
