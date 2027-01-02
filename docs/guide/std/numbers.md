# Numbers

Use operators for `+ - * / % & | ^ << >>`. See [numbers](../numbers.md), [parsing](../parsing.md).

```text
i64, u64, usize
    try_parse(s: Slice[u8]) -> Option[Self]  // all of `s` is one number, with spaces around it or not
    try_next(s: Slice[u8], inout at: usize) -> Option[Self]  // skips spaces and line ends, reads a number, moves `at` behind it; the fastest way for many numbers
f64
    from_decimal(mantissa: u64, exponent: i64) -> Self  // the nearest `f64` to `mantissa * 10^exponent` (round half to even); `0.0` or infinite outside the range
    try_parse(s: Slice[u8]) -> Option[Self]  // all of `s` is one number, with spaces around it or not: `-12`, `.5`, `1.25e-3`, `inf`, `nan`; the nearest `f64`, infinite if it is too large
i8, i16, i32, i64, isize, u8, u16, u32, u64, usize
    wrapping_add(self, rhs: Self) -> Self  // wraps, also where overflow is checked (`pado test`)
    wrapping_sub(self, rhs: Self) -> Self  // the same for `-`
    wrapping_mul(self, rhs: Self) -> Self  // the same for `*`
    min(self, other: Self) -> Self  // the smaller one; the compiler knows that it is at most both, so `xs[..a.min(xs.len())]` needs no `checked`
    max(self, other: Self) -> Self  // the larger one; it is at least both
    pow(self, exp: u32) -> Self  // `self` times itself, `exp` times in all; it wraps, also in `pado test`
    try_add(self, rhs: Self) -> Option[Self]  // `None` where `+` would wrap
    try_sub(self, rhs: Self) -> Option[Self]  // the same for `-`; for `usize`, `None` below 0
    try_mul(self, rhs: Self) -> Option[Self]  // the same for `*`
i8, i16, i32, i64, isize
    abs(self) -> Self  // without its sign; the smallest number has no positive one and stays as it is
    wrapping_neg(self) -> Self  // the same for unary `-`
u64
    trailing_zeros(self) -> u32  // zero bits below the lowest one; 64 for 0
    leading_zeros(self) -> u32  // zero bits above the highest one; 64 for 0
    from_le_bytes(s: Slice[u8], at: usize) -> Self requires at + 8 <= s.len()  // `s[at..at + 8]` as one number, the first byte lowest
    swap_bytes(self) -> Self  // the bytes in the other order, as for numbers with the highest byte first; one instruction (`bswap`)
    to_le_bytes(self, out: SliceMut[u8], at: usize) requires at + 8 <= out.len()  // writes the 8 bytes to `out[at..at + 8]`, the lowest first; one store. Unlike in Rust it returns nothing
    leading_digits(self) -> (Self, usize)  // for 8 bytes of text: the number its first digits make, and how many there are
    count_ones(self) -> u32  // the number of one bits; one instruction (`popcnt`)
    bit_xor(self, rhs: Self) -> Self  // `^`
u64, u8
    shl(self, bits: Self) -> Self  // `<<`
    shr(self, bits: Self) -> Self  // `>>`
u64, u8, bool
    bit_and(self, rhs: Self) -> Self  // `&`
    bit_or(self, rhs: Self) -> Self  // `|`
i8, i16, i32, i64, isize, u8, u16, u32, u64, usize, bool, char
    is Hash, Show, Debug, Encode, Decode
f32, f64
    min(self, other: Self) -> Self  // the smaller one; a number wins over a NaN
    max(self, other: Self) -> Self  // the larger one; the same
    abs(self) -> Self  // without its sign
    floor(self) -> Self  // down to a whole number
    ceil(self) -> Self  // up to a whole number
    round(self) -> Self  // to the nearest whole number; halves away from zero
    pow(self, exp: Self) -> Self  // `x.pow(0.5)`; `x.pow(2.0)` is as fast as `x * x`
    exp(self) -> Self  // e to the power of it
    log(self) -> Self  // the natural logarithm
    sin(self) -> Self  // of an angle in radians
    cos(self) -> Self  // of an angle in radians
i128, u128, f32, f64
    is Show, Debug, Encode, Decode
u8, char
    is_ascii_digit(self) -> bool  // `0` to `9`
    is_ascii_hexdigit(self) -> bool  // `0` to `9`, `a` to `f`, `A` to `F`
    is_ascii_alphabetic(self) -> bool  // `a` to `z`, `A` to `Z`; false for all that is not ASCII, such as `é`
    is_ascii_alphanumeric(self) -> bool  // a letter or a digit of ASCII, so not `_`
    is_ascii_uppercase(self) -> bool  // `A` to `Z`
    is_ascii_lowercase(self) -> bool  // `a` to `z`
Random  // random numbers, the same for the same seed. Not for keys: those are from `io.fill_random`
    new(seed: u64) -> Random  // `Random.new(io.random_seed())` for others in each run
    next_u64(inout self) -> u64  // any number
    next_f64(inout self) -> f64  // from 0 on, below 1
    next_bool(inout self) -> bool  // true or false
    next_below(inout self, n: u64) -> u64 requires n != 0  // from 0 on, below `n`
    next_between(inout self, low: i64, high: i64) -> i64  // from `low` on, below `high`
    next_index(inout self, len: usize) -> usize requires len != 0  // an index in a list of this length: `xs[checked r.next_index(xs.len())]`
    shuffle[T](inout self, all: SliceMut[T])  // puts the elements in a random order
    is Clone
bool  // true or false
    to_u8(self) -> u8  // 0 or 1
built in: bool
    clone(self) -> bool  // the same value; `let b = a` copies too
built in: char  // one Unicode character
    to_u32(self) -> u32  // its number; also to the other types with room for 21 bits, such as `to_i64` and `to_usize`
    wrapping_to_u8(self) -> u8  // keeps the low bits of its number, which is all of it for an ASCII character
    try_to_u8(self) -> Option[u8]  // `None` if its number does not fit
    clone(self) -> char  // the same value; `let b = a` copies too
built in: numbers  // the number types
    to_i64(self) -> i64  // to a type that has every value of this one, or from integer to float; also for the other types
    try_to_u8(self) -> Option[u8]  // `None` if it does not fit. A fraction is cut off and still fits: `255.9.try_to_u8()` is `Some(255)`
    wrapping_to_u32(self) -> u32  // keeps the low bits; between integers
    truncated_to_i32(self) -> i32  // from a float: toward zero, stops at the limits
    to_char(self) -> char  // from a `u8`
    try_to_char(self) -> Option[char]  // from any integer; `None` if there is no such character
    clone(self) -> Self  // the same value; `let b = a` copies too
built in: functions
    sqrt(x: f64) -> f64  // the square root
    assert(ok: bool)  // stops the program if false; it is a proof for what follows
    cold_path()  // this branch is rare
    compile_error(message: Str)  // a compile error where a `comptime` condition leads to it
functions
    matmul_add(m: usize, k: usize, n: usize, a: Slice[f64], a_stride: usize, b: Slice[f64], b_stride: usize, c: SliceMut[f64], c_stride: usize, inout work: List[f64])  // [G] adds A * B to C, for A of `m` rows and `k` columns, B `k` x `n`, C `m` x `n`; `c[i * c_stride + j]` is row `i`, column `j`; stops the program if a slice is too short; one thread, a fused multiply-add where the CPU has it, so the last digits may differ from a plain loop. `work` is room to work in, at most 8.6 MB: start with an empty list and pass the same one again, then nothing allocates
    swap[T](inout a: T, inout b: T)  // swaps two variables
    hash_unseeded_u64(x: u64) -> u64  // the same hash in every run
    alloc_count() -> usize  // allocations so far, in `pado test` or with `--count-allocs`; else 0
    dealloc_count() -> usize  // the same for frees
```

```pado

use std.matmul.matmul_add
@test
fn test_numbers() {
    assert(7u8.to_i64() == 7 && 300.try_to_u8().is_none() && 300.wrapping_to_u32() == 300u32)
    assert(7u64.count_ones() == 3u32)
    let (n, digits) = u64.from_le_bytes("x=2024;y".as_bytes(), 0).leading_digits()
    assert(n == 0u64 && digits == 0)
    let (year, len) = u64.from_le_bytes("x=2024;y=1".as_bytes(), 2).leading_digits()
    assert(year == 2024u64 && len == 4)
    assert(sqrt(2.25).truncated_to_i32() == 1i32 && 255.9.try_to_u8().unwrap() == 255u8)
    if alloc_count() == 0 {
        cold_path()
    }
}

@test
fn test_math() {
    assert((-3).abs() == 3 && 3.min(2) == 2 && 3.max(2) == 3 && 2.pow(10) == 1024)
    assert((-2.5).round() == -3.0 && 2.5.floor() == 2.0 && 2.1.ceil() == 3.0 && 9.0.pow(0.5) == 3.0)
    assert((0.0).cos() == 1.0 && (0.0).exp() == 1.0 && (1.0).log() == 0.0 && (3.0.sin() - 0.14112).abs() < 1e-5)
}

@test
fn test_overflow() {
    assert(200u8.try_add(100u8).is_none() && 200u8.try_add(50u8).unwrap() == 250u8)
    assert(2usize.try_sub(3).is_none() && 9223372036854775807.try_mul(2).is_none())
}

@test
fn test_char() {
    let c = 'é'
    assert(c.to_u32() == 233u32 && c.to_u32().try_to_char().unwrap() == c.clone())
    assert('a'.wrapping_to_u8() == 97u8 && 97u8.to_char() == 'a')
    assert('A'.try_to_u8().unwrap() == 65u8 && '€'.try_to_u8().is_none())
}

@test
fn test_ascii() {
    let c = 'F'
    assert(c.is_ascii_hexdigit() && c.is_ascii_uppercase() && !c.is_ascii_lowercase() && !c.is_ascii_digit())
    let b: u8 = "é7".as_bytes()[checked 0]
    assert(!b.is_ascii_alphabetic() && !b.is_ascii_alphanumeric())
}

@test
fn test_matmul() {
    let a = [1.0, 2.0, 3.0, 4.0]
    let b = [5.0, 6.0, 7.0, 8.0]
    var c = List[f64].filled(4, 0.0)
    var work = List[f64].new()
    matmul_add(2, 2, 2, a[..], 2, b[..], 2, c.as_slice_mut(), 2, &work)
    assert(c[..] == [19.0, 22.0, 43.0, 50.0][..])
}

fn half(comptime n: i64) -> i64 {
    if n % 2 != 0 {
        compile_error("an odd number")
    }
    n / 2
}

@test
fn test_comptime() {
    assert(half(8) == 4)
}
```

```pado
use std.random.Random

@test
fn test_dice() {
    var r = Random.new(42)
    for _ in 0..100 {
        let n = r.next_between(1, 7)
        assert(n >= 1 && n <= 6)
    }
    var cards = List[i64].new()
    for i in 0..52 { cards.push(i) }
    r.shuffle[i64](cards.as_slice_mut())
    assert(cards.iter().sum() == 1326 && cards[checked r.next_index(52)] < 52)
}
```
