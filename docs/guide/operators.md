# Operators

Operators for your own types; bitwise operators and precedence.

Implement the trait of the operator: `Add`, `Sub`, `Mul`, `Div`, `Rem`, `Neg`, `Not`, `BitAnd`, `BitOr`, `BitXor`, `Shl`, `Shr`, `Index`. `Eq` also gives `!=`, and `Ord` with its `lt` gives all four comparisons. `a += b` is `a = a + b`, for every such operator.

```pado
@derive(Copy)
type Meter { v: i64 }

impl Add for Meter {
    fn add(self, rhs: Self) -> Self { Meter(v: self.v + rhs.v) }
}

impl Eq for Meter {
    fn eq(self, rhs: Self) -> bool { self.v == rhs.v }
}

impl Ord for Meter {
    fn lt(self, rhs: Self) -> bool { self.v < rhs.v }
}

fn max_val[T: Ord + Copy](a: T, b: T) -> T {
    if a < b { b } else { a }
}

type Vec2 { x: i64, y: i64 }

impl Index for Vec2 {
    type Idx = i64
    type Output = i64
    fn index(self, idx: i64) -> i64 {
        if idx == 0 { self.x } else { self.y }
    }
}

@test
fn test_operator_traits() {
    let a = Meter(v: 10)
    let b = Meter(v: 4)
    assert((a + b) == Meter(v: 14))
    assert(max_val(a, b) == a)
    assert(max_val(3, 9) == 9)

    let v = Vec2(x: 7, y: 8)
    assert(v[0] == 7)
    assert(v[1] == 8)
}
```

Precedence, from the strongest on: `* / %`, `+ -`, `<< >>`, `&`, `^`, `|`, comparisons, `&&`, `||`.

`& | ^ !` work on integers and `bool`. The amount of a shift can be any integer type and counts modulo the number of bits. `>>` keeps the sign of a signed number.

```pado
type BitSet { bits: u32 }

impl BitXor for BitSet {
    fn bitxor(self, rhs: Self) -> Self { BitSet(bits: self.bits ^ rhs.bits) }
}

impl Not for BitSet {
    fn not(self) -> Self { BitSet(bits: !self.bits) }
}

@test
fn test_bitwise_operators() {
    let a = 6
    let b = 3
    assert(a & b == 2)
    assert((1 | 6 ^ 3 << 2) == 11)
    assert(!0u8 == 255u8)
    assert((-8i32) >> 1u8 == -4i32)
    let width = 32u8
    assert(1u32 << width == 1u32) // Only the amount modulo 32 counts; `1u32 << 32u8` is an error.

    var flags: u32 = 0x0Fu32
    flags |= 0xA0u32
    flags ^= 0xFFu32
    flags <<= 1u8
    flags %= 100u32
    assert(flags == 60u32)

    var m = BitSet(bits: 0b1100u32)
    m ^= BitSet(bits: 0b1010u32)
    assert(m.bits == 0b0110u32)
    let inv = !BitSet(bits: 0u32)
    assert(inv.bits == 4294967295u32)
}
```

<!-- also: overload, bitwise, shift, precedence, xor -->
