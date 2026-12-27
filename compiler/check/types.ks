// Types and compile-time values, each once, as a number. Two are the same if their ids are.
//
//     pool.start()
//     pool.push(types.I64)
//     let id = pool.end(Kind.Declared, list) // `List[i64]`; `list` is the number of the declaration
//
// An item is a kind and two numbers, in lists of their own. What needs more has it in `extra`: a count and that many
// numbers. The caller puts these there itself, between `start` and the function that ends the list. If the type is
// there already, they are cut off again. So nothing is copied, and a type that is known allocates nothing, unless
// its list is the first that does not fit in the memory of `extra`.
//
// Lists cannot be in each other: get the ids of all arguments first. In the tree children come before their parent, so
// a pass over type nodes has them.
//
// Free for later: ids with the bit `LOCAL`, for a small pool of each thread. What is known about each type, like `Copy` and the answers for
// the loan check, goes into lists beside `kinds`, one entry for each id, by whoever finds it out. The answers need the
// fields, which are part of the shape of a declaration.

use base.names

// The bit of ids that are not in the shared pool.
pub comptime let LOCAL: u32 = 0x8000_0000

// The ids that are the same in every pool. That of `bool` to `f64` is `BOOL` + its name - `names.BOOL`.
// `ERROR` is also an empty slot, as nobody looks it up.
pub comptime let ERROR: u32 = 0
pub comptime let UNIT: u32 = 1
pub comptime let NEVER: u32 = 2
pub comptime let BOOL: u32 = 3
pub comptime let CHAR: u32 = 4
pub comptime let I8: u32 = 5
pub comptime let I16: u32 = 6
pub comptime let I32: u32 = 7
pub comptime let I64: u32 = 8
pub comptime let I128: u32 = 9
pub comptime let ISIZE: u32 = 10
pub comptime let U8: u32 = 11
pub comptime let U16: u32 = 12
pub comptime let U32: u32 = 13
pub comptime let U64: u32 = 14
pub comptime let U128: u32 = 15
pub comptime let USIZE: u32 = 16
pub comptime let F32: u32 = 17
pub comptime let F64: u32 = 18
pub comptime let STR: u32 = 19
// And values.
pub comptime let UNIT_VALUE: u32 = 20
pub comptime let FALSE: u32 = 21
pub comptime let TRUE: u32 = 22
pub comptime let FIXED_COUNT: u32 = 23

// Behind each kind is what `a` and `b` are. `[x, ys]` is the place in `extra` of the count and then `x` and the `ys`.
@derive(Copy, Eq, Show)
pub enum Kind {
    Fixed, // the id
    // Types.
    Slice, SliceMut, Ptr, // type
    LetPlace, InoutPlace, // type, of what `-> let T` and `-> inout T` give
    // `__Lent[T]` of std for a type parameter: `T` if that is `Copy`, or else a `LetPlace` of it.
    Lent,
    Array, Simd, Mask, // type, length: a value
    // A type parameter, or a value if it is `comptime`: the row that declares it, its number there. That of a trait with
    // the number `SELF` is its `Self`.
    Param,
    Member, // type, name: `T.Item`
    // Values.
    CharValue, // the character
    SmallInt, // type, value: from 0 to 2^32 - 1
    StrValue, // number of bytes, start in `text`
    // With a list. These are types.
    Declared, // declaration, [arguments]: a `type` or `enum`
    FnItem, // the same for a function that is a value
    Closure, // the same, where the declaration stands for the place of the closure
    Tuple, // 0, [types]
    FnType, // 0, [result, parameters]
    CFnType, // the same
    BoxedFn, // marks, as in `tree.ks`, [result, parameters]
    // And these values.
    BigInt, // type, [4 parts, the lowest first]: all others, negative ones as the 128 bits of an `i128`
    Float, // type, [low and high half of the bits]
    TupleValue, ArrayValue, // 0, [values]
    TypeValue, // type, [values of the fields]
    EnumValue, // type, [number of the variant, values of the fields]
}

// For the hash. Those from `Declared` on have a list.
fn number(kind: Kind) -> u32 {
    match kind {
        Kind.Fixed => 0,
        Kind.Slice => 1,
        Kind.SliceMut => 2,
        Kind.Ptr => 3,
        Kind.LetPlace => 4,
        Kind.InoutPlace => 5,
        Kind.Lent => 14,
        Kind.Array => 6,
        Kind.Simd => 7,
        Kind.Mask => 8,
        Kind.Param => 9,
        Kind.Member => 10,
        Kind.CharValue => 11,
        Kind.SmallInt => 12,
        Kind.StrValue => 13,
        Kind.Declared => FIRST_WITH_LIST,
        Kind.FnItem => 16,
        Kind.Closure => 17,
        Kind.Tuple => 18,
        Kind.FnType => 19,
        Kind.CFnType => 20,
        Kind.BoxedFn => 21,
        Kind.BigInt => 22,
        Kind.Float => 23,
        Kind.TupleValue => 24,
        Kind.ArrayValue => 25,
        Kind.TypeValue => 26,
        Kind.EnumValue => 27,
    }
}

comptime let FIRST_WITH_LIST: u32 = 15

@soa
@derive(Copy)
pub type Item {
    pub kind: Kind,
    pub a: u32,
    pub b: u32,
}

pub type Pool {
    items: List[Item],
    hashes: List[u32], // of each id, so that growing reads nothing else and most wrong items are seen at once
    slots: List[u32], // ids; a power of two, at most half of them full
    shift: u32, // of a hash, to get a slot
    extra: List[u32], // starts with the count of all empty lists
    text: String, // of all `StrValue`s
    open: usize, // where the list that is not ended starts, or `NO_LIST`
}

comptime let NO_LIST: usize = 0

// The number of the type parameter `Self` of a trait.
pub comptime let SELF: u32 = 0xFFFF_FFFF

impl Pool {
    pub fn new() -> Pool {
        var pool = Pool(
            items: List[Item].with_capacity(1024),
            hashes: List[u32].with_capacity(1024),
            slots: List[u32].filled(2048, ERROR),
            shift: 21,
            extra: List[u32].with_capacity(2048),
            text: String.new(),
            open: NO_LIST,
        )
        for id in 0..FIXED_COUNT {
            pool.items.push(Item(kind: Kind.Fixed, a: id, b: 0))
            pool.hashes.push(0)
        }
        pool.extra.push(0)
        pool
    }

    // The number of ids.
    pub fn len(self) -> usize {
        self.hashes.len()
    }

    pub fn item(self, id: u32) -> Item {
        self.items[checked id.to_usize()]
    }

    // The list of an item whose kind has one.
    pub fn list(self, item: Item) -> Slice[u32] {
        let at = item.b.to_usize()
        let count = self.extra[checked at].to_usize()
        self.extra[checked at + 1..at + 1 + count]
    }

    pub fn str_text(self, item: Item) -> Str {
        let start = item.b.to_usize()
        self.text.as_str()[checked start..start + item.a.to_usize()]
    }

    // The value of an integer, as its 128 bits.
    pub fn int_bits(self, item: Item) -> u128 {
        if item.kind == Kind.SmallInt { return item.b.to_u128() }
        var bits = 0u128
        for part in self.list(item).iter().rev() { bits = bits << 32u128 | part.to_u128() }
        bits
    }

    pub fn float_bits(self, item: Item) -> u64 {
        let parts = self.list(item)
        parts[checked 0].to_u64() | parts[checked 1].to_u64() << 32u64
    }

    // The kinds with one type and nothing else: from `Slice` to `Lent`.
    pub fn of_type(inout self, kind: Kind, of: u32) -> u32 {
        self.find_or_add(Item(kind: kind, a: of, b: 0), hash_of(kind, of, 0))
    }

    // `Array`, `Simd` and `Mask`. The length is a value: later it can be a parameter.
    pub fn sized(inout self, kind: Kind, of: u32, len: u32) -> u32 {
        self.find_or_add(Item(kind: kind, a: of, b: len), hash_of(kind, of, len))
    }

    // The kinds with two numbers, `Param` and `Member`.
    pub fn pair(inout self, kind: Kind, a: u32, b: u32) -> u32 {
        self.find_or_add(Item(kind: kind, a: a, b: b), hash_of(kind, a, b))
    }

    pub fn char_value(inout self, c: char) -> u32 {
        let n = c.to_u32()
        self.find_or_add(Item(kind: Kind.CharValue, a: n, b: 0), hash_of(Kind.CharValue, n, 0))
    }

    // An integer of type `of`; a negative one as the bits of the `i128`.
    pub fn int(inout self, of: u32, bits: u128) -> u32 {
        if bits <= 0xFFFF_FFFFu128 {
            let low = bits.wrapping_to_u32()
            return self.find_or_add(Item(kind: Kind.SmallInt, a: of, b: low), hash_of(Kind.SmallInt, of, low))
        }
        self.start()
        self.push(bits.wrapping_to_u32())
        self.push((bits >> 32u128).wrapping_to_u32())
        self.push((bits >> 64u128).wrapping_to_u32())
        self.push((bits >> 96u128).wrapping_to_u32())
        self.end(Kind.BigInt, of)
    }

    // An `f32` has the bits of the `f64` with its value, as in Rust. `0.0` and `-0.0` are two values.
    pub fn float(inout self, of: u32, bits: u64) -> u32 {
        self.start()
        self.push(bits.wrapping_to_u32())
        self.push((bits >> 32u64).wrapping_to_u32())
        self.end(Kind.Float, of)
    }

    pub fn str_value(inout self, s: Str) -> u32 {
        let start = self.text.byte_len()
        self.text.push_str(s)
        assert(self.text.byte_len() < LOCAL.to_usize())
        let bytes = s.as_bytes()
        var h = first_hash(Kind.StrValue, bytes.len().wrapping_to_u32(), 0)
        var at = 0usize
        while at < bytes.len() {
            h = names.mix_all(names.word(bytes, at), h)
            at += 8
        }
        let item = Item(kind: Kind.StrValue, a: bytes.len().wrapping_to_u32(), b: start.wrapping_to_u32())
        let count = self.len()
        let id = self.find_or_add(item, upper(h))
        if self.len() == count { self.text.truncate(start) }
        id
    }

    // Begins the list of the next item, whose parts `push` adds.
    pub fn start(inout self) {
        assert(self.open == NO_LIST)
        self.open = self.extra.len()
        self.extra.push(0)
    }

    pub fn push(inout self, part: u32) {
        self.extra.push(part)
    }

    // Ends the list, and gives the item of this kind with it. `a` is 0 where the kind has none.
    pub fn end(inout self, kind: Kind, a: u32) -> u32 {
        let start = self.open
        assert(start != NO_LIST && number(kind) >= FIRST_WITH_LIST)
        self.open = NO_LIST
        let parts = self.extra[checked start + 1..]
        let len = parts.len()
        var h = first_hash(kind, a, len.wrapping_to_u32())
        for part in parts { h = names.mix_all(part.to_u64(), h) }
        assert(self.extra.len() < LOCAL.to_usize())
        self.extra[checked start] = len.wrapping_to_u32()
        // All empty lists are the one at 0.
        let place = if len == 0 { 0usize } else { start }
        let count = self.len()
        let id = self.find_or_add(Item(kind: kind, a: a, b: place.wrapping_to_u32()), upper(h))
        if len == 0 || self.len() == count { self.extra.truncate(start) }
        id
    }

    fn find_or_add(inout self, item: Item, hash: u32) -> u32 {
        var i = (hash >> self.shift).to_usize()
        loop {
            let id = self.slots[checked i]
            if id == ERROR { return self.add(item, hash) }
            if self.hashes[checked id.to_usize()] == hash && self.is_same(self.item(id), item) { return id }
            i = (i + 1) & (self.slots.len() - 1)
        }
    }

    fn is_same(self, x: Item, y: Item) -> bool {
        if x.kind != y.kind || x.a != y.a { return false }
        if x.b == y.b { return true }
        if x.kind == Kind.StrValue { return self.str_text(x) == self.str_text(y) }
        number(x.kind) >= FIRST_WITH_LIST && self.list(x) == self.list(y)
    }

    @cold
    fn add(inout self, item: Item, hash: u32) -> u32 {
        let id = self.len().wrapping_to_u32()
        assert(id < LOCAL)
        self.items.push(move item)
        self.hashes.push(hash)
        if self.len() * 2 > self.slots.len() {
            self.slots = List[u32].filled(self.slots.len() * 2, ERROR)
            self.shift -= 1
            for old in FIXED_COUNT..id { self.put(old) }
        }
        self.put(id)
        id
    }

    fn put(inout self, id: u32) {
        var i = (self.hashes[checked id.to_usize()] >> self.shift).to_usize()
        while self.slots[checked i] != ERROR { i = (i + 1) & (self.slots.len() - 1) }
        self.slots[checked i] = id
    }
}

fn first_hash(kind: Kind, a: u32, b: u32) -> u64 {
    names.mix_all(a.to_u64() | b.to_u64() << 32u64, number(kind).to_u64() + 1)
}

fn upper(h: u64) -> u32 {
    (h >> 32u64).wrapping_to_u32()
}

fn hash_of(kind: Kind, a: u32, b: u32) -> u32 {
    upper(first_hash(kind, a, b))
}

fn listed(inout pool: Pool, kind: Kind, a: u32, parts: Slice[u32]) -> u32 {
    pool.start()
    for part in parts { pool.push(part) }
    pool.end(kind, a)
}

@test
fn test_fixed_types() {
    var pool = Pool.new()
    assert(pool.len() == FIXED_COUNT.to_usize() && F64 - BOOL == names.F64 - names.BOOL)
    let all = names.Names.new()
    let ids = [BOOL, CHAR, I8, I16, I32, I64, I128, ISIZE, U8, U16, U32, U64, U128, USIZE, F32, F64]
    let texts = ["bool", "char", "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64"]
    for i in 0..16usize {
        assert(all.name(ids[i] - BOOL + names.BOOL) == texts[i])
        assert(pool.item(ids[i]).kind == Kind.Fixed && pool.item(ids[i]).a == ids[i])
    }
    assert(pool.of_type(Kind.Slice, I64) == FIXED_COUNT)
}

// Types and values that differ in one thing. All are made twice, and the second time nothing new comes and nothing is
// allocated.
@test
fn test_near_equal_items() {
    var pool = Pool.new()
    var first = List[u32].with_capacity(200)
    let none = List[u32].new()
    var allocations = 0usize
    var memory = (0usize, 0usize)
    for round in 0..2 {
        if round == 1 {
            allocations = alloc_count()
            memory = (pool.extra.len(), pool.text.byte_len())
        }
        var i = 0usize
        var see = 0u32
        let slice = pool.of_type(Kind.Slice, U8)
        let four = pool.int(USIZE, 4)
        let kinds = [Kind.Declared, Kind.FnItem, Kind.Closure, Kind.Tuple, Kind.FnType, Kind.CFnType, Kind.BoxedFn, Kind.TupleValue, Kind.ArrayValue, Kind.TypeValue, Kind.EnumValue]
        for step in 0..100usize {
            if step < 11 {
                see = listed(&pool, kinds[checked step], 0, none[..])
            } else if step < 22 {
                see = listed(&pool, kinds[checked step - 11], 0, [I64][..])
            } else if step < 33 {
                see = listed(&pool, kinds[checked step - 22], 0, [I64, U8][..])
            } else if step < 44 {
                see = listed(&pool, kinds[checked step - 33], 1, [I64, U8][..])
            } else {
                see = match step {
                    44 => slice,
                    45 => four,
                    46 => pool.of_type(Kind.SliceMut, U8),
                    47 => pool.of_type(Kind.Ptr, U8),
                    48 => pool.of_type(Kind.LetPlace, U8),
                    49 => pool.of_type(Kind.InoutPlace, U8),
                    50 => pool.of_type(Kind.Slice, slice),
                    51 => pool.sized(Kind.Array, U8, four),
                    52 => pool.sized(Kind.Simd, U8, four),
                    53 => pool.sized(Kind.Mask, U8, four),
                    54 => pool.sized(Kind.Array, I8, four),
                    55 => pool.int(I64, 4),
                    56 => pool.sized(Kind.Array, U8, pool_len(&pool, 5)),
                    // An order, and where one list ends.
                    57 => listed(&pool, Kind.Tuple, 0, [U8, I64][..]),
                    58 => listed(&pool, Kind.Tuple, 0, [slice, I64][..]),
                    59 => listed(&pool, Kind.Tuple, 0, [I64, U8, U8][..]),
                    // Integers around the borders of the parts.
                    60 => pool.int(I64, 0),
                    61 => pool.int(I64, 0xFFFF_FFFF),
                    62 => pool.int(I64, 0x1_0000_0000),
                    63 => pool.int(I64, (-1i128).wrapping_to_u128()),
                    64 => pool.int(I8, (-1i128).wrapping_to_u128()),
                    65 => pool.int(U128, !0u128),
                    66 => pool.int(U128, 1u128 << 127u128),
                    67 => pool.int(I64, 1u128 << 64u128),
                    // 0.0, -0.0, two kinds of NaN, and an `f32`.
                    68 => pool.float(F64, 0),
                    69 => pool.float(F64, 1u64 << 63u64),
                    70 => pool.float(F64, 0x7FF8_0000_0000_0000),
                    71 => pool.float(F64, 0x7FF8_0000_0000_0001),
                    72 => pool.float(F32, 0),
                    73 => pool.str_value(""),
                    74 => pool.str_value("\0"),
                    75 => pool.str_value("\0\0"),
                    76 => pool.str_value("abcdefgh"),
                    77 => pool.str_value("abcdefghi"),
                    78 => pool.str_value("é"),
                    79 => pool.char_value('\0'),
                    80 => pool.char_value('4'),
                    81 => pool.int(U8, 52),
                    82 => pool.of_type(Kind.Lent, U8),
                    _ => continue,
                }
            }
            if round == 0 {
                for old in first[..] { assert(old != see) }
                first.push(see)
            } else {
                assert(first[checked i] == see)
            }
            i += 1
        }
        assert(i == 83)
    }
    assert(alloc_count() == allocations && pool.extra.len() == memory.0 && pool.text.byte_len() == memory.1)
    // One more than those in the list: the length 5.
    assert(pool.len() == FIXED_COUNT.to_usize() + 84)
}

fn pool_len(inout pool: Pool, n: u128) -> u32 {
    pool.int(USIZE, n)
}

@test
fn test_values_come_back() {
    var pool = Pool.new()
    let ints = [0u128, 7, 0xFFFF_FFFF, 0x1_0000_0000, 1u128 << 127u128, !0u128, 0x0123_4567_89AB_CDEF_0011_2233_4455_6677]
    for bits in ints[..] {
        let id = pool.int(I64, bits)
        assert(pool.int_bits(pool.item(id)) == bits && pool.item(id).a == I64)
    }
    let floats = [0u64, 1u64 << 63u64, 0x7FF8_0000_0000_0001, 0x3FF8_0000_0000_0000]
    for bits in floats[..] {
        let id = pool.float(F32, bits)
        assert(pool.float_bits(pool.item(id)) == bits)
    }
    let texts = ["", "a", "é\0\"", "longer than eight bytes"]
    for s in texts[..] {
        let id = pool.str_value(s)
        assert(pool.str_text(pool.item(id)) == s)
    }
}

// The slots double several times, and all ids stay.
@test
fn test_growth() {
    var pool = Pool.new()
    var ids = List[u32].new()
    for round in 0..2 {
        var inner = I64
        for i in 0..5000u32 {
            inner = listed(&pool, Kind.Declared, i % 7, [inner, i][..])
            let wide = pool.int(I64, i.to_u128() << 40u128)
            if round == 0 {
                ids.push(inner)
                ids.push(wide)
            }
            let at = i.to_usize() * 2
            assert(ids[checked at] == inner && ids[checked at + 1] == wide)
        }
    }
    // The wide 0 is a small one, and all are different.
    assert(pool.len() == FIXED_COUNT.to_usize() + 10000 && ids.len() == 10000)
    let last = pool.item(ids[checked 9998])
    assert(pool.list(last) == [ids[checked 9996], 4999][..] && last.a == 4999 % 7)
}
