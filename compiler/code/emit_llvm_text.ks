// The text of one module for LLVM: types, constants, functions, and in the end all of them behind each other.
//
//     let word = text.word(whole, ty)
//     text.out.write_format(f"  {result} = load {word}, ptr {place}\n")
//
// A `Word` is a type and a `Value` is an operand, and both know their text without the module. So nothing here is put together from strings
// that are made for it. What has no short text, as a constant with fields, gets memory of its own in the module, with a number.

use base.names
use check.ty.check_types
use check.ty.check_types.Kind
use code.layouts
use code.emit_links
use code.runtime
use code.target
use code.target.Platform
use code.threads.Later
use code.whole.Whole
use mir.known
use parse.tree.NodeKind
use parse.tree.NONE

// The types that need no definition.
comptime let WORDS: Array[Str, 13] = ["void", "i1", "i8", "i16", "i32", "i64", "i128", "float", "double", "ptr", "{ ptr, i64 }", "{ ptr, ptr, ptr }", "metadata"]
comptime let WORD_COUNT: u32 = 13

@derive(Copy, Eq)
pub type Word {
    number: u32,
}

pub comptime let VOID: Word = Word(number: 0)
pub comptime let I1: Word = Word(number: 1)
pub comptime let I8: Word = Word(number: 2)
pub comptime let I16: Word = Word(number: 3)
pub comptime let I32: Word = Word(number: 4)
pub comptime let I64: Word = Word(number: 5)
pub comptime let I128: Word = Word(number: 6)
pub comptime let FLOAT: Word = Word(number: 7)
pub comptime let DOUBLE: Word = Word(number: 8)
pub comptime let PTR: Word = Word(number: 9)
// A `Str` or a slice, and a closure in a box.
pub comptime let VIEW: Word = Word(number: 10)
pub comptime let BOXED: Word = Word(number: 11)

impl Show for Word {
    fn show(self, inout buf: String) {
        if self.number < WORD_COUNT { buf.push_str(WORDS[checked self.number.to_usize()]) } else { buf.write_format(f"%t{self.number - WORD_COUNT}") }
    }
}

// An integer of this many bytes.
pub fn int_word(size: u32) -> Word {
    if size == 1 { I8 } else if size == 2 { I16 } else if size == 4 { I32 } else if size == 8 { I64 } else { I128 }
}

@derive(Copy, Eq)
pub enum ValueKind {
    // What an instruction gives.
    Register,
    // A parameter, the memory of a local, memory for a moment, and the place of a local in that of another one.
    Param, Local, Temp, Inside,
    Int, // the 128 bits, the lower half first
    Float, // the bits of an `f64`
    Null, Zero, Poison,
    // A unit, a constant with memory of its own, and a text with its length.
    Function, Constant, Text,
    // The address of a text that ends with a 0.
    Str,
    // The same number in each lane, with the type of a lane.
    Each, EachFloat,
    // The variables of the runtime.
    HashSeed, ArgCount, Args,
    // A function of C, with its name. Only `values.ks` can write it.
    Extern,
    // The function that drops the value of a closure in a box.
    BoxDrop,
    // A C-ABI wrapper thunk for a KS callback (`@cw<unit>`).
    CWrap,
}

@derive(Copy)
pub type Value {
    pub kind: ValueKind,
    pub low: u64,
    pub high: u64,
}

pub comptime let NULL: Value = Value(kind: ValueKind.Null, low: 0, high: 0)
pub comptime let ZERO: Value = Value(kind: ValueKind.Zero, low: 0, high: 0)
pub comptime let POISON: Value = Value(kind: ValueKind.Poison, low: 0, high: 0)

pub fn value(kind: ValueKind, number: u32) -> Value {
    Value(kind: kind, low: number.to_u64(), high: 0)
}

// A function of this module in one of its versions.
pub fn version(number: u32, of: u32) -> Value {
    Value(kind: ValueKind.Function, low: number.to_u64(), high: emit_links.VERSION + of.to_u64())
}

pub fn int(number: i64) -> Value {
    Value(kind: ValueKind.Int, low: number.wrapping_to_u64(), high: if number < 0 { 0xFFFF_FFFF_FFFF_FFFF } else { 0 })
}

pub fn count(number: u32) -> Value {
    int(number.to_i64())
}

pub fn flag(is_true: bool) -> Value {
    int(if is_true { 1 } else { 0 })
}

// In each lane. A number has at most 64 bits there.
pub fn each(one: Word, value: Value) -> Value {
    Value(kind: if value.kind == ValueKind.Float { ValueKind.EachFloat } else { ValueKind.Each }, low: value.low, high: one.number.to_u64())
}

// Parameters that no function in the source has: the memory for the result, and the place of the caller of one that waits.
pub comptime let RESULT_MEMORY: u32 = 0xFFFF_FFFE
pub comptime let CALLER: u32 = 0xFFFF_FFFF

// The number that has these bits in an integer of `bits`.
pub fn from_bits(all: u128, bits: u32) -> Value {
    let free = (128 - bits).to_u128()
    let whole = (all << free).wrapping_to_i128() >> free.wrapping_to_i128()
    Value(kind: ValueKind.Int, low: whole.wrapping_to_u64(), high: (whole >> 64).wrapping_to_u64())
}

impl Show for Value {
    fn show(self, inout buf: String) {
        match self.kind {
            ValueKind.Register => buf.write_format(f"%{self.low}"),
            ValueKind.Param => if self.low == RESULT_MEMORY.to_u64() { buf.push_str("%result") } else if self.low == CALLER.to_u64() { buf.push_str("%caller") } else { buf.write_format(f"%a{self.low}") },
            ValueKind.Local => buf.write_format(f"%l{self.low}"),
            ValueKind.Temp => buf.write_format(f"%m{self.low}"),
            ValueKind.Inside => buf.write_format(f"%h{self.low}"),
            ValueKind.Int => {
                let low = self.low.wrapping_to_i64()
                if (low < 0 && self.high == 0xFFFF_FFFF_FFFF_FFFF) || (low >= 0 && self.high == 0) { buf.write_format(f"{low}") } else { buf.write_format(f"{(self.high.to_u128() << 64 | self.low.to_u128()).wrapping_to_i128()}") }
            }
            ValueKind.Float => buf.write_format(f"0x{self.low:016X}"),
            ValueKind.Null => buf.push_str("null"),
            ValueKind.Zero => buf.push_str("zeroinitializer"),
            ValueKind.Poison => buf.push_str("poison"),
            ValueKind.Function => {
                if self.high >= emit_links.VERSION { buf.write_format(f"@f{self.low}{emit_links.mark_of((self.high - emit_links.VERSION).wrapping_to_u32())}") } else if self.high == emit_links.OWN { buf.write_format(f"@f{self.low}") } else if self.high == emit_links.SHARED { buf.write_format(f"@g{self.low:016x}") } else if self.high == emit_links.OWN_WAITING { buf.write_format(f"@p{self.low}") } else { buf.write_format(f"@w{self.low:016x}") }
            }
            ValueKind.Constant => buf.write_format(f"@c{self.low}"),
            ValueKind.Text => buf.write_format(f"{{ ptr @s{self.low}, i64 {self.high} }}"),
            ValueKind.Str => buf.write_format(f"@s{self.low}"),
            ValueKind.Each => buf.write_format(f"splat ({Word(number: self.high.wrapping_to_u32())} {self.low.wrapping_to_i64()})"),
            ValueKind.EachFloat => buf.write_format(f"splat ({Word(number: self.high.wrapping_to_u32())} 0x{self.low:016X})"),
            ValueKind.HashSeed => buf.push_str("@__ks_hash_seed"),
            ValueKind.ArgCount => buf.push_str("@__ks_argc"),
            ValueKind.Args => buf.push_str("@__ks_argv"),
            ValueKind.Extern => buf.write_format(f"@x{self.low}"),
            ValueKind.BoxDrop => buf.write_format(f"@d{self.low}"),
            ValueKind.CWrap => buf.write_format(f"@cw{self.low}"),
        }
    }
}

pub type Text {
    // The functions.
    pub out: String,
    pub globals: String,
    definitions: String,
    // By type: its word plus 1, or 0.
    words: List[u32],
    word_count: u32,
    // The vectors that are no type of the program, by element and number.
    vectors: Map[(u32, u32), u32],
    // Those that `same` made.
    others: Map[String, u32],
    texts: Map[String, u32],
    constants: Map[String, u32],
    // What the functions of the runtime and of C need, one line for each.
    declared: Set[String],
    declarations: String,
    // The lists of weights for ways of a `switch`.
    metadata: String,
    metadata_count: u32,
    known_metadata: Map[String, u32],
    // The closures for which there has to be a function that drops their box.
    pub box_drops: List[u32],
    // The functions that the system and the scheduler call.
    pub later: List[Later],
    // The units that this module writes, and their numbers in it: see `links.ks`.
    pub units: List[u32],
    pub needed: Set[u32],
    // The closures and kernels in functions with versions, and their versions.
    pub versions: List[(u32, u32)],
    pub numbers: Map[u32, u32],
    // Whether the variables of the runtime are in another module, and whether this one has them for others.
    pub is_part: bool,
    pub has_all: bool,
    // Whether a function asks which CPU it runs on.
    pub asks_cpu: bool,
}

// The variables of the runtime.
pub comptime let STDIN: Str = "[65664 x i8]"
pub comptime let SCHEDULER: Str = "[1024 x i64]"

// The metadata that each module has.
pub comptime let LIKELY: u32 = 0
pub comptime let UNLIKELY: u32 = 1

impl Text {
    pub fn new(platform: Platform) -> Text {
        var made = Text(
            out: String.new(), globals: String.new(), definitions: String.new(), words: List.new(), word_count: WORD_COUNT, vectors: Map.new(), others: Map.new(), texts: Map.new(), constants: Map.new(),
            declared: Set.new(), declarations: String.new(), metadata: String.new(), metadata_count: 0, known_metadata: Map.new(), box_drops: List.new(), later: List.new(), units: List.new(), needed: Set.new(), versions: List.new(), numbers: Map.new(), is_part: false, has_all: false, asks_cpu: false,
        )
        for lines in [runtime.DECLARED, platform.declared, platform.cpu.pause_declared][..] { for line in lines.split("\n") { if !line.is_empty() { made.declare(line) } } }
        let _ = made.node("!\"branch_weights\", i32 2000, i32 1")
        let _ = made.node("!\"branch_weights\", i32 1, i32 2000")
        made
    }

    // All of the module.
    pub fn whole(self, platform: Platform, runtime: Str) -> String {
        var all = String.with_capacity(self.out.byte_len() + self.globals.byte_len() + self.definitions.byte_len() + runtime.byte_len() + 65536)
        all.write_format(f"target datalayout = \"{platform.data_layout}\"\ntarget triple = \"{platform.triple}\"\n\n")
        for part in [self.definitions.as_str(), self.globals.as_str(), runtime, self.declarations.as_str(), self.out.as_str(), self.metadata.as_str()][..] {
            all.push_str(part)
            all.push('\n')
        }
        all
    }

    // The number of a node with this inside.
    pub fn node(inout self, inside: Str) -> u32 {
        match self.known_metadata.get(inside) {
            Some(number) => return number,
            None => {}
        }
        let number = self.metadata_count
        self.metadata_count += 1
        self.metadata.write_format(f"!{number} = !{{{inside}}}\n")
        let _ = self.known_metadata.insert(inside.to_string(), number)
        number
    }

    // One that is no other, for a scope of lists.
    pub fn own_node(inout self, behind: Str) -> u32 {
        let number = self.metadata_count
        self.metadata_count += 1
        self.metadata.write_format(f"!{number} = distinct !{{!{number}{behind}}}\n")
        number
    }

    pub fn mark_declared(inout self, name: Str) -> bool {
        if self.declared.contains(name) { return false }
        let _ = self.declared.insert(name.to_string())
        true
    }

    // Puts a declaration outside of the functions, once for its name.
    pub fn declare(inout self, line: Str) {
        let start = line.find("@").unwrap()
        let name = line[checked start..start + line[checked start..].find("(").unwrap()]
        if self.declared.contains(name) { return }
        let _ = self.declared.insert(name.to_string())
        self.declarations.push_str(line)
        self.declarations.push('\n')
    }

    // The same for a variable, by its whole line.
    pub fn declare_global(inout self, line: Str) {
        if self.declared.contains(line) { return }
        let _ = self.declared.insert(line.to_string())
        self.globals.write_format(f"{line}\n")
    }

    // A variable of the runtime. A program has it once, in the module with its start.
    pub fn variable(inout self, name: Str, body: Str) {
        if self.has_all { return }
        let line = if self.is_part { f"@{name} = external hidden global {body}".to_string() } else { f"@{name} = private global {body} zeroinitializer, align 64".to_string() }
        self.declare_global(line.as_str())
    }

    // The same for the other modules.
    pub fn define_variable(inout self, name: Str, body: Str) {
        self.globals.write_format(f"@{name} = hidden global {body} zeroinitializer, align 64\n")
    }

    // The number of the text that ends with a 0, for C.
    pub fn text(inout self, of: Str) -> u32 {
        match self.texts.get(of) {
            Some(number) => return number,
            None => {}
        }
        let number = self.texts.len().wrapping_to_u32()
        let _ = self.texts.insert(of.to_string(), number)
        self.globals.write_format(f"@s{number} = private unnamed_addr constant [{of.byte_len() + 1} x i8] c\"")
        for byte in of.as_bytes() {
            if byte >= 32 && byte < 127 && byte != 34 && byte != 92 { self.globals.push(byte.to_char()) } else { self.globals.write_format(f"\\{byte:02X}") }
        }
        self.globals.push_str("\\00\", align 1\n")
        number
    }

    // The number of the constant with this type and value.
    pub fn constant(inout self, body: Str) -> u32 {
        match self.constants.get(body) {
            Some(number) => return number,
            None => {}
        }
        let number = self.constants.len().wrapping_to_u32()
        let _ = self.constants.insert(body.to_string(), number)
        self.globals.write_format(f"@c{number} = private unnamed_addr constant {body}\n")
        number
    }

    pub fn vector_of(inout self, of: Word, lanes: u32) -> Word {
        match self.vectors.get((of.number, lanes)) {
            Some(number) => return Word(number: number),
            None => {}
        }
        let made = self.define(f"<{lanes} x {of}>".to_string().as_str())
        let _ = self.vectors.insert((of.number, lanes), made.number)
        made
    }

    // How many lanes a type has, and 0 for one without.
    pub fn lanes_of(self, word: Word) -> u32 {
        for (key, number) in self.vectors.iter() { if number == word.number { return key.1 } }
        0
    }

    // An integer with this many bits.
    pub fn bits(inout self, count: u32) -> Word {
        if count == 1 { I1 } else if count == 8 { I8 } else if count == 16 { I16 } else if count == 32 { I32 } else if count == 64 { I64 } else { self.same(f"i{count}".to_string().as_str()) }
    }

    // The type with this text.
    pub fn same(inout self, body: Str) -> Word {
        match self.others.get(body) {
            Some(number) => return Word(number: number),
            None => {}
        }
        let made = self.define(body)
        let _ = self.others.insert(body.to_string(), made.number)
        made
    }

    pub fn define(inout self, body: Str) -> Word {
        let made = Word(number: self.word_count)
        self.word_count += 1
        self.definitions.write_format(f"{made} = type {body}\n")
        made
    }

    pub fn word(inout self, w: Whole, ty: u32) -> Word {
        let at = ty.to_usize()
        while self.words.len() <= at { self.words.push(0) }
        if self.words[checked at] != 0 { return Word(number: self.words[checked at] - 1) }
        let made = self.new_word(w, ty)
        self.words[checked at] = made.number + 1
        made
    }

    fn new_word(inout self, w: Whole, ty: u32) -> Word {
        if ty < check_types.FIXED_COUNT { return fixed(ty) }
        let of = w.item(ty)
        if of.kind == Kind.Slice || of.kind == Kind.SliceMut { return VIEW }
        if of.kind == Kind.Ptr || of.kind == Kind.LetPlace || of.kind == Kind.InoutPlace || of.kind == Kind.CFnType { return PTR }
        if of.kind == Kind.BoxedFn { return BOXED }
        if of.kind == Kind.FnItem || of.kind == Kind.FnType { return I8 }
        if of.kind == Kind.Mask { return self.vector_of(I8, layouts.length_of(w.p, of.b)) }
        if of.kind == Kind.Simd {
            let one = self.word(w, of.a)
            return self.vector_of(one, layouts.length_of(w.p, of.b))
        }
        if of.kind == Kind.Array {
            let one = self.word(w, of.a)
            return self.define(f"[{layouts.length_of(w.p, of.b)} x {one}]".to_string().as_str())
        }
        if w.is_enum(ty) { return self.enum_word(w, ty) }
        if of.kind == Kind.Declared && w.p.checked_program.heads.has_attribute(w.s, of.row(), names.UNION) {
            let whole = w.layouts.all[checked ty.to_usize()]
            let al = if whole.align <= 8 { f"[0 x {int_word(whole.align)}]".to_string() } else { f"[0 x <{whole.align / 8} x i64>]".to_string() }
            return self.define(f"{{ {al}, [{whole.size} x i8] }}".to_string().as_str())
        }
        // A type, a tuple or a closure. Where LLVM would put a field somewhere else, it gets bytes in front of it.
        var body = String.new()
        var at = 0u32
        let whole = w.layouts.all[checked ty.to_usize()]
        for (i, field) in w.p.known.fields(ty).iter().enumerate() {
            let one = self.word(w, field)
            let its = w.layouts.all[checked field.to_usize()]
            let offset = w.layouts.offset(w.p, ty, i.wrapping_to_u32())
            if offset > layouts.align_up(at, its.natural) { body.write_format(f", [{offset - at} x i8]") }
            body.write_format(f", {one}")
            at = offset + its.size
        }
        if whole.size > layouts.align_up(at, whole.natural) { body.write_format(f", [{whole.size - at} x i8]") }
        let inside = if body.is_empty() { "" } else { body.as_str()[checked 2..] }
        self.define(f"{{ {inside} }}".to_string().as_str())
    }

    // Its pieces, so that its own alignment and size are the ones of the `enum`.
    fn enum_word(inout self, w: Whole, ty: u32) -> Word {
        let of = w.layouts.all[checked ty.to_usize()]
        let pieces = w.layouts.pieces[checked of.first_piece.to_usize()..(of.first_piece + of.piece_count).to_usize()]
        var body = String.new()
        // Only for its alignment.
        if pieces.iter().all(fn(piece) => piece.size < of.align) {
            if of.align <= 8 { body.write_format(f", [0 x {int_word(of.align)}]") } else { body.write_format(f", [0 x <{of.align / 8} x i64>]") }
        }
        var end = 0u32
        var i = 0usize
        while i < pieces.len() {
            let piece = pieces[i]
            if layouts.align_up(end, piece.size) != piece.at { fill(end, piece.at, &body) }
            var run = 0u32
            while i + run.to_usize() < pieces.len() {
                let next = pieces[checked i + run.to_usize()]
                if next.at != piece.at + run * piece.size || next.size != piece.size || next.is_ptr != piece.is_ptr { break }
                run += 1
            }
            if run > 3 {
                body.write_format(f", [{run} x ")
                push_piece(piece, &body)
                body.push(']')
            } else {
                for _ in 0..run {
                    body.push_str(", ")
                    push_piece(piece, &body)
                }
            }
            end = piece.at + run * piece.size
            i += run.to_usize()
        }
        if layouts.align_up(end, of.align) != of.size { fill(end, of.size, &body) }
        let inside = if body.is_empty() { "" } else { body.as_str()[checked 2..] }
        self.define(f"{{ {inside} }}".to_string().as_str())
    }
}

fn push_piece(piece: layouts.Piece, inout body: String) {
    if piece.size > 8 { body.write_format(f"<{piece.size / 8} x i64>") } else { body.write_format(f"{if piece.is_ptr { PTR } else { int_word(piece.size) }}") }
}

fn fill(start: u32, end: u32, inout body: String) {
    var at = start
    while at < end {
        var size = 8u32
        while size > 1 && (at % checked size != 0 || at + size > end) { size /= 2 }
        body.write_format(f", {int_word(size)}")
        at += size
    }
}

fn fixed(ty: u32) -> Word {
    if ty == check_types.BOOL { return I1 }
    if ty == check_types.CHAR || ty == check_types.I32 || ty == check_types.U32 { return I32 }
    if ty == check_types.I16 || ty == check_types.U16 { return I16 }
    if ty == check_types.I64 || ty == check_types.U64 || ty == check_types.ISIZE || ty == check_types.USIZE { return I64 }
    if ty == check_types.I128 || ty == check_types.U128 { return I128 }
    if ty == check_types.F32 { return FLOAT }
    if ty == check_types.F64 { return DOUBLE }
    if ty == check_types.STR { VIEW } else { I8 }
}
