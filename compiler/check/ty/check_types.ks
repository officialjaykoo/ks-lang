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

use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.decl.decls.Decls
use parse.tree.NONE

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
    // Values that are not known yet: see `later.ks`.
    Later, // declaration, [node, type or `UNIT`, arguments]
    Sum, // operation, [left, right]
}

// Whether an item of the kind has a list.
pub fn has_list(kind: Kind) -> bool {
    number(kind) >= FIRST_WITH_LIST
}

// Whether its first number is that of a type, and it has no list.
pub fn has_type(kind: Kind) -> bool {
    match kind {
        Kind.Slice => true,
        Kind.SliceMut => true,
        Kind.Ptr => true,
        Kind.LetPlace => true,
        Kind.InoutPlace => true,
        Kind.Lent => true,
        Kind.Array => true,
        Kind.Simd => true,
        Kind.Mask => true,
        Kind.Member => true,
        _ => false,
    }
}

// Whether it stands for a type: `T`, or `T.Item`.
pub fn is_param(kind: Kind) -> bool {
    kind == Kind.Param || kind == Kind.Member
}

// Whether it is a place, of what a function returns or an iterator lends.
pub fn is_place(kind: Kind) -> bool {
    kind == Kind.LetPlace || kind == Kind.InoutPlace || kind == Kind.Lent
}

// For the hash. Those from `Declared` on have a list.
pub fn number(kind: Kind) -> u32 {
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
        Kind.Later => 28,
        Kind.Sum => 29,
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

impl Item {
    // The declaration of a `Declared` or `FnItem`.
    pub fn row(self) -> RowId {
        RowId(n: self.a)
    }
}

@derive(Clone)
pub type Pool {
    items: List[Item],
    params: List[bool], // of each id: whether a type parameter is in the type
    hashes: List[u32], // of each id, so that growing reads nothing else and most wrong items are seen at once
    slots: List[u32], // ids; a power of two, at most half of them full
    shift: u32, // of a hash, to get a slot
    pub extra: List[u32], // starts with the count of all empty lists
    pub text: String, // of all `StrValue`s
    open: usize, // where the list that is not ended starts, or `NO_LIST`
}

comptime let NO_LIST: usize = 0

// The number of the type parameter `Self` of a trait.
pub comptime let SELF: u32 = 0xFFFF_FFFF

impl Pool {
    pub fn new() -> Pool {
        var pool = Pool(
            items: List[Item].with_capacity(1024),
            params: List[bool].with_capacity(1024),
            hashes: List[u32].with_capacity(1024),
            slots: List[u32].filled(2048, ERROR),
            shift: 21,
            extra: List[u32].with_capacity(2048),
            text: String.new(),
            open: NO_LIST,
        )
        for id in 0..FIXED_COUNT {
            pool.items.push(Item(kind: Kind.Fixed, a: id, b: 0))
            pool.params.push(false)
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

    // The type parameter with this number of a declaration.
    pub fn param(inout self, row: RowId, number: u32) -> u32 {
        self.pair(Kind.Param, row.n, number)
    }

    // The same as `end` for an item of a declaration.
    pub fn end_row(inout self, kind: Kind, row: RowId) -> u32 {
        self.end(kind, row.n)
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
        let has_param = self.finds_param(item)
        self.params.push(has_param)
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

    // Whether a type parameter is in the type. A value has none.
    pub fn has_param(self, id: u32) -> bool {
        self.params[checked id.to_usize()]
    }

    fn finds_param(self, item: Item) -> bool {
        if is_param(item.kind) { return true }
        if item.kind == Kind.Array || item.kind == Kind.Simd || item.kind == Kind.Mask { return self.has_param(item.a) || self.has_param(item.b) }
        if has_type(item.kind) { return self.has_param(item.a) }
        if number(item.kind) < FIRST_WITH_LIST || (number(item.kind) > number(Kind.BoxedFn) && number(item.kind) < number(Kind.Later)) { return false }
        for part in self.list(item) { if self.has_param(part) { return true } }
        false
    }

    // Gives all rows in it new numbers: `rows` has them by the old ones. What is of a row that is gone is no type any more, and its id stays free.
    pub fn renumber(inout self, rows: List[u32]) {
        for i in 0..self.slots.len() { self.slots[i] = ERROR }
        for id in FIXED_COUNT..self.len().wrapping_to_u32() {
            var item = self.item(id)
            if item.kind == Kind.Declared || item.kind == Kind.FnItem || item.kind == Kind.Param || item.kind == Kind.Later {
                let row = rows[checked item.a.to_usize()]
                item = if row == NONE { Item(kind: Kind.Fixed, a: id, b: 0) } else { Item(kind: item.kind, a: row, b: item.b) }
                self.items[checked id.to_usize()] = item
                self.hashes[checked id.to_usize()] = self.hash(item)
            }
            if item.kind != Kind.Fixed { self.put(id) }
        }
    }

    // The hash of an item with a row.
    fn hash(self, item: Item) -> u32 {
        if !has_list(item.kind) { return hash_of(item.kind, item.a, item.b) }
        var h = first_hash(item.kind, item.a, self.list(item).len().wrapping_to_u32())
        for part in self.list(item) { h = names.mix_all(part.to_u64(), h) }
        upper(h)
    }

    // By id the marks of what is in a type or value: those of its rows, and of the rows that these are members of.
    pub fn marks(self, of_rows: List[u8], of: Decls, closures: List[(RowId, u32)]) -> List[u8] {
        var all = List[u8].with_capacity(self.len())
        for id in 0..self.len() {
            let item = self.items[checked id]
            var found = 0u8
            match item.kind {
                Kind.Fixed => {}
                Kind.CharValue => {}
                Kind.StrValue => {}
                Kind.Tuple => {}
                Kind.FnType => {}
                Kind.CFnType => {}
                Kind.BoxedFn => {}
                Kind.TupleValue => {}
                Kind.ArrayValue => {}
                Kind.Sum => {}
                Kind.Closure => {
                    let row = closures[checked item.a.to_usize()].0
                    found = if row == NO_ROW { 255 } else { of_rows[checked row.index()] }
                }
                _ => {
                    if item.kind == Kind.Declared || item.kind == Kind.FnItem || item.kind == Kind.Param || item.kind == Kind.Later {
                        found = of_rows[checked item.a.to_usize()]
                        let owner = of.rows[checked item.row()].owner
                        if owner != NO_ROW && item.kind != Kind.Declared { found |= of_rows[checked owner.index()] }
                    } else {
                        found = all[checked item.a.to_usize()]
                        if item.kind == Kind.Array || item.kind == Kind.Simd || item.kind == Kind.Mask { found |= all[checked item.b.to_usize()] }
                    }
                }
            }
            // The first number of an `EnumValue` is that of the variant.
            if has_list(item.kind) && item.kind != Kind.BigInt && item.kind != Kind.Float {
                for part in self.list(item)[checked (if item.kind == Kind.EnumValue { 1 } else { 0 })..] { found |= all[checked part.to_usize()] }
            }
            all.push(found)
        }
        // A type that is gone.
        for id in FIXED_COUNT.to_usize()..self.len() { if self.items[checked id].kind == Kind.Fixed { all[checked id] = 255 } }
        all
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

pub fn is_signed(ty: u32) -> bool {
    ty >= I8 && ty <= ISIZE
}

pub fn is_float(ty: u32) -> bool {
    ty == F32 || ty == F64
}
