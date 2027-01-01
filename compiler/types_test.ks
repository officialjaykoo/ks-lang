// Tests of `check/ty/check_types.ks`. `ksc test` takes only a file of the folder in which the `use` lines start.

use base.names
use check.ty.check_types.BOOL
use check.ty.check_types.CHAR
use check.ty.check_types.F32
use check.ty.check_types.F64
use check.ty.check_types.FIXED_COUNT
use check.ty.check_types.I128
use check.ty.check_types.I16
use check.ty.check_types.I32
use check.ty.check_types.I64
use check.ty.check_types.I8
use check.ty.check_types.ISIZE
use check.ty.check_types.Kind
use check.ty.check_types.Pool
use check.ty.check_types.U128
use check.ty.check_types.U16
use check.ty.check_types.U32
use check.ty.check_types.U64
use check.ty.check_types.U8
use check.ty.check_types.USIZE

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
