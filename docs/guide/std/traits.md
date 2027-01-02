# Traits and pointers

See [traits](../traits.md), [derive](../derive.md), [unsafe](../unsafe.md).

```text
trait Clone: clone(self) -> Self  // has `x.clone()`: every `Copy` type, and a `type` or `enum` with `@derive(Clone)`
trait Copy  // `let b = a` copies, and `a` stays usable. A `type` or `enum` is `Copy` with `@derive(Copy)`, if all its fields are; there is no `impl` for it. A `move` parameter gets a copy too: `f(a)`, without `move`
trait Id: index(self) -> usize  // the index of a `Table`: a `type` with one unsigned number and `@derive(Id)`; there is no `impl` for it. `use std.collections.Id` to name it in a bound
trait Eq: eq(self, rhs: Self) -> bool  // == !=
trait Ord: lt(self, rhs: Self) -> bool  // < <= > >=
trait Hash: hash(self) -> u64  // can be a key
trait Show: show(self, inout buf: String)  // {x}
trait Debug: debug(self, inout buf: String)  // {x:?}
trait Drop: drop(inout self)  // runs at the end of a value
trait Iter: type Item; next(inout self) -> Option[Item]  // works in a `for`
trait Index: type Idx; type Output; index(self, idx: Idx) -> Output  // x[i]
trait Add: add(self, rhs: Self) -> Self  // +
trait Sub: sub(self, rhs: Self) -> Self  // -
trait Mul: mul(self, rhs: Self) -> Self  // *
trait Div: div(self, rhs: Self) -> Self  // /
trait Rem: rem(self, rhs: Self) -> Self  // %
trait Neg: neg(self) -> Self  // -x
trait Not: not(self) -> Self  // !x
trait BitAnd: bitand(self, rhs: Self) -> Self  // &
trait BitOr: bitor(self, rhs: Self) -> Self  // |
trait BitXor: bitxor(self, rhs: Self) -> Self  // ^
trait Shl: shl(self, rhs: Self) -> Self  // <<
trait Shr: shr(self, rhs: Self) -> Self  // >>
trait Encode: encode[S: Sink](self, inout to: S)  // can be written in any format: `@derive(Encode)`. Of std: numbers, `bool`, `char`, texts, `Option`, `List`, `Map`, `Box`, arrays and tuples
trait Decode: decode[S: Source](inout from: S) -> Result[Self, S.Error]  // can be read from any format: `@derive(Decode)`. Of std the same, but for `Str`
trait Sendable  // may move to another thread
trait Sync  // may be read by several threads
trait SimdElem  // may be in a `Simd`
UnsafeCell[T]  // may change behind a shared reference
    new(move value: T) -> UnsafeCell[T]  // may change behind a shared reference
    get(self) -> *T  // the address of the value
    into_inner(move self) -> T  // takes the value out
built in: *T  // a raw pointer
    null() -> *T  // `Ptr[T].null()`
    from_addr(addr: usize) -> *T  // `Ptr[T].from_addr(a)`
    is_null(self) -> bool  // no address
    addr(self) -> usize  // the address as a number
    cast[U](self) -> *U  // the same address
    read(self) -> T  // `unsafe`
    write(self, move val: T)  // `unsafe`
    offset(self, count: isize) -> *T  // `unsafe`; in elements
    clone(self) -> *T  // the same address
built in: pointer functions
    ptr_of(inout x: T) -> *T  // the address of a variable
```

```pado
@test
fn test_pointers() {
    var n = 6
    let p = ptr_of(&n)
    unsafe {
        p.offset(0isize).write(p.read() + 1)
    }
    assert(n == 7 && !p.is_null() && Ptr[i64].null().is_null())
    assert(Ptr[i64].from_addr(p.addr()).cast[u8]().addr() == p.addr())
}
```
