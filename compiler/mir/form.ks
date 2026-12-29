// MIR: what the typed code of `check.hir` becomes, for the prover and for code generation. Blocks of instructions over locals and
// places, in flat lists. All units of a thread are in the same lists, one behind the other, and the numbers in a unit count from
// where it starts: see `Unit`.
//
// An instruction is a number of its operation and up to three operands. An operand has 4 bytes: a place to copy or to move, a place that
// a call may change, or a constant. The type of a value is that of the place it goes to.

use parse.tree.NONE

// Behind each kind is what `a`, `b` and `c` are. The first one of all that make a value is the place it goes to. `[x, n, ys]` is
// the place in `extra` of `x`, the number of `ys`, and the `ys`.
@derive(Copy, Eq, Show)
pub enum Op {
    Use, // place, value
    Neg, Not, // place, value
    Add, Sub, Mul, Div, Rem, BitAnd, BitOr, BitXor, Shl, Shr, EqualTo, NotEqual, Less, LessEq, Greater, GreaterEq, // place, left, right
    // To the type of the place.
    Cast, WrappingCast, TruncatedCast, TryCast, // place, value
    Make, Array, Tuple, // place, [n, values]
    Variant, // place, [n, values], number of the variant
    Filled, // place, value
    Slice, // place, value, [start or NONE, end or NONE]. Of an array it is the place of that
    Len, // place, place of a list, slice or array
    AtMost, // place, [n, values], [the `i128` in 4 parts, n factors in 4 parts each]: whether the sum of `factor * value` is at most that
    Address, // place, place: a pointer to the second one
    Lend, // local, place: until it is lent again, the local is another name for it
    // The value in a place ends: its own `drop` runs, if its type has one, and then all its parts end.
    Drop, // place
    DropIf, // place, place of a `bool`: only if that is true
    // The parts of the value went somewhere else, or it has none that a drop would do something for. Only until `drops` has looked at it.
    Gone, // place

    // The last one of a block, and only that, is one of these.
    Goto, // block
    Switch, // `bool`, block if it is true, block if it is not
    // By what is in a place: a number, a character or the variant of an `enum`.
    Choose, // place, NONE, [n, blocks, 1 for each one that is taken rarely, two halves of an `i64` for each but the last]. The last is for all other values
    // What a call `requires` is checked in front of it: the program stops if the value is false.
    Check, // `bool`, block, [function, number of the fact, 1 if the program says `checked`]
    Call, // place or NONE, function, [block behind it, n, arguments]
    // One that only the compiler knows, by its name.
    CallBuiltin, // place or NONE, name, [block behind it, `Tuple` of its types, n, arguments]
    Return,
    Stop, // constant or NONE: the reason. The program ends
    Unreachable,
}

@soa
@derive(Copy)
pub type Ins {
    pub op: Op,
    pub flags: u8,
    pub a: u32,
    pub b: u32,
    pub c: u32,
    // The one of the typed code that it comes from, for errors, stops and debug info.
    pub node: u32,
}

// In `@fast_math`.
pub comptime let RELAXED: u8 = 1
// The program says `checked` in front of the range or divisor.
pub comptime let CHECKED: u8 = 2
// This way of a `Switch` is taken rarely.
pub comptime let COLD_TRUE: u8 = 4
pub comptime let COLD_FALSE: u8 = 8

// The two highest bits of an operand.
pub comptime let KIND: u32 = 0xC000_0000
pub comptime let COPY: u32 = 0
pub comptime let MOVE: u32 = 0x4000_0000
pub comptime let CONST: u32 = 0x8000_0000
pub comptime let INOUT: u32 = 0xC000_0000

pub fn kind_of(operand: u32) -> u32 {
    operand & KIND
}

// The number of its place or constant.
pub fn number_of(operand: u32) -> u32 {
    operand & !KIND
}

// Each one is there once in a unit, so two are the same if their numbers are.
@derive(Copy)
pub type Place {
    pub local: u32,
    pub path: u32,
    pub ty: u32,
}

@derive(Copy, Eq, Show)
pub enum Step {
    // Path 0, which has no step.
    Start,
    Field, // number
    Index, // local
    // The program says `checked` in front of it.
    CheckedIndex, // local
    // To the parts of a variant of an `enum`, which only a `Field` behind it names.
    Variant, // number
    // From a pointer to what it points at.
    Deref,
}

@derive(Copy)
pub type Path {
    // The path without its last step.
    pub before: u32,
    pub step: Step,
    pub number: u32,
}

@derive(Copy, Eq, Show)
pub enum ConstKind {
    Unit,
    Int, // the bits: two halves of an `i128` or `u128`
    Float, // the bits of an `f64`
    Bool,
    Char,
    Text, // node of the literal
    Value, // id of a value in the pool
    Function, // number of the function
    Make, // [n, constants], number of the variant
}

@derive(Copy)
pub type Const {
    pub kind: ConstKind,
    pub ty: u32,
    pub low: u64,
    pub high: u64,
}

// The locals stand in the order in which Rust has them, also those without a name. The prover goes through its terms in this order, and
// whether it finds a proof can depend on it. One that Rust does not have has to stand behind all others.
@derive(Copy)
pub type Local {
    pub ty: u32,
    pub flags: u32,
    // The number of the local of the typed code, or `NONE`.
    pub from: u32,
}

// The flags of a local. A parameter without `IS_INOUT` or `IS_MOVE` is lent.
pub comptime let IS_PARAM: u32 = 1
pub comptime let IS_INOUT: u32 = 2
pub comptime let IS_MOVE: u32 = 4
// The program may change it.
pub comptime let IS_VAR: u32 = 8
// A name for a place somewhere else: see `Lend`.
pub comptime let IS_LENT: u32 = 16

// The result of the function.
pub comptime let RESULT: u32 = 0

@derive(Copy)
pub type Block {
    // Its instructions, up to but not `end`.
    pub first: u32,
    pub end: u32,
    // In `preds`.
    pub preds: u32,
    pub pred_count: u32,
    // The first block of the innermost loop that it is in, or `NONE`. For such a first block also that of the loop around.
    pub in_loop: u32,
    pub around: u32,
}

@derive(Copy)
pub type Range {
    pub first: u32,
    pub count: u32,
}

// The lists of all units of a thread.
pub type Lists {
    pub ins: List[Ins],
    pub blocks: List[Block],
    pub locals: List[Local],
    pub places: List[Place],
    pub paths: List[Path],
    pub consts: List[Const],
    pub extra: List[u32],
    pub preds: List[u32],
    // Ids of the pool: a type in a unit is a number in its part of this.
    pub types: List[u32],
    // The same for the `FnItem`s of functions.
    pub functions: List[u32],
}

// One function. Block 0 is its start, and the blocks are in reverse postorder.
@derive(Copy)
pub type Unit {
    // The `FnItem`, or the type that a unit without a body drops.
    pub item: u32,
    // In `Bodies.bodies`, or `NONE`.
    pub body: u32,
    pub params: u32,
    pub ins: Range,
    pub blocks: Range,
    pub locals: Range,
    pub places: Range,
    pub paths: Range,
    pub consts: Range,
    pub extra: Range,
    pub preds: Range,
    pub types: Range,
    pub functions: Range,
}

pub fn range_of(first: usize, end: usize) -> Range {
    Range(first: first.wrapping_to_u32(), count: (end - first).wrapping_to_u32())
}

impl Range {
    fn at(self, number: u32) -> usize {
        assert(number < self.count)
        self.first.to_usize() + number.to_usize()
    }
}

impl Lists {
    pub fn new() -> Lists {
        Lists(ins: List.new(), blocks: List.new(), locals: List.new(), places: List.new(), paths: List.new(), consts: List.new(), extra: List.new(), preds: List.new(), types: List.new(), functions: List.new())
    }

    // The memory stays.
    pub fn clear(inout self) {
        self.ins.clear()
        self.blocks.clear()
        self.locals.clear()
        self.places.clear()
        self.paths.clear()
        self.consts.clear()
        self.extra.clear()
        self.preds.clear()
        self.types.clear()
        self.functions.clear()
    }

    pub fn instruction(self, u: Unit, number: u32) -> Ins {
        self.ins[checked u.ins.at(number)]
    }

    pub fn block(self, u: Unit, number: u32) -> Block {
        self.blocks[checked u.blocks.at(number)]
    }

    pub fn local(self, u: Unit, number: u32) -> Local {
        self.locals[checked u.locals.at(number)]
    }

    pub fn place(self, u: Unit, number: u32) -> Place {
        self.places[checked u.places.at(number)]
    }

    pub fn path(self, u: Unit, number: u32) -> Path {
        self.paths[checked u.paths.at(number)]
    }

    pub fn constant(self, u: Unit, number: u32) -> Const {
        self.consts[checked u.consts.at(number)]
    }

    pub fn number(self, u: Unit, at: u32) -> u32 {
        self.extra[checked u.extra.at(at)]
    }

    // The id in the pool.
    pub fn ty(self, u: Unit, number: u32) -> u32 {
        self.types[checked u.types.at(number)]
    }

    pub fn function(self, u: Unit, number: u32) -> u32 {
        self.functions[checked u.functions.at(number)]
    }

    // The numbers of a list `[n, numbers]`.
    pub fn list(self, u: Unit, at: u32) -> Slice[u32] {
        let first = u.extra.at(at)
        let count = self.extra[checked first].to_usize()
        self.extra[checked first + 1..first + 1 + count]
    }
}

pub fn is_end(op: Op) -> bool {
    match op {
        Op.Goto => true,
        Op.Switch => true,
        Op.Choose => true,
        Op.Check => true,
        Op.Call => true,
        Op.CallBuiltin => true,
        Op.Return => true,
        Op.Stop => true,
        Op.Unreachable => true,
        _ => false,
    }
}

// How many blocks the end of a block can go on to, and which one the `number`th is. `extra` starts where the unit does.
pub fn target_count(extra: Slice[u32], ins: Ins) -> u32 {
    match ins.op {
        Op.Choose => extra[checked ins.c.to_usize()],
        Op.Goto => 1,
        Op.Check => 1,
        Op.Call => 1,
        Op.CallBuiltin => 1,
        Op.Switch => 2,
        _ => 0,
    }
}

pub fn target(extra: Slice[u32], ins: Ins, number: u32) -> u32 {
    match ins.op {
        Op.Goto => ins.a,
        Op.Check => ins.b,
        Op.Switch => if number == 0 { ins.b } else { ins.c },
        Op.Choose => extra[checked (ins.c + 1 + number).to_usize()],
        _ => extra[checked ins.c.to_usize()],
    }
}

// Numbers in the order in which their keys came first. Empty again in the time that its keys need, with its memory.
pub type Numbers {
    // The number of a key, plus 1; a power of two, at most half of them full.
    slots: List[u32],
    keys: List[u64],
    shift: u64,
}

impl Numbers {
    pub fn new() -> Numbers {
        Numbers(slots: List[u32].filled(64, 0), keys: List.new(), shift: 58)
    }

    pub fn clear(inout self) {
        for i in 0..self.keys.len() {
            // All up to the next free slot, so none is left behind one that is gone.
            var at = self.first(self.keys[i])
            while self.slots[checked at] != 0 {
                self.slots[checked at] = 0
                at = self.next(at)
            }
        }
        self.keys.clear()
    }

    pub fn len(self) -> u32 {
        self.keys.len().wrapping_to_u32()
    }

    pub fn key(self, number: u32) -> u64 {
        self.keys[checked number.to_usize()]
    }

    // The number of the key, and whether it is new.
    pub fn number(inout self, key: u64) -> (u32, bool) {
        var at = self.first(key)
        while self.slots[checked at] != 0 {
            let known = self.slots[checked at] - 1
            if self.keys[checked known.to_usize()] == key { return (known, false) }
            at = self.next(at)
        }
        self.keys.push(key)
        self.slots[checked at] = self.keys.len().wrapping_to_u32()
        if self.keys.len() * 2 > self.slots.len() { self.grow() }
        (self.keys.len().wrapping_to_u32() - 1, true)
    }

    @cold
    fn grow(inout self) {
        self.slots = List[u32].filled(self.slots.len() * 2, 0)
        self.shift -= 1
        for i in 0..self.keys.len() {
            var at = self.first(self.keys[i])
            while self.slots[checked at] != 0 { at = self.next(at) }
            self.slots[checked at] = i.wrapping_to_u32() + 1
        }
    }

    fn first(self, key: u64) -> usize {
        (key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> self.shift).to_usize()
    }

    fn next(self, at: usize) -> usize {
        if at + 1 < self.slots.len() { at + 1 } else { 0 }
    }
}
