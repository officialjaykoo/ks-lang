# 8. Traits and Operator Traits

Traits define shared behavior without inheritance or default vtables. Generic bounds (`fn f[T: Ord]`) dispatch statically through monomorphization.

## Traits, default methods, and associated types

```ks
trait Metric {
    fn value(self) -> i64
    fn doubled(self) -> i64 {
        self.value() * 2
    }
}

trait Iter {
    type Item
    fn next(inout self) -> Option[Item]
}

type Counter {
    cur: i64,
    limit: i64,
}

impl Metric for Counter {
    fn value(self) -> i64 {
        self.cur
    }
}

impl Iter for Counter {
    type Item = i64
    fn next(inout self) -> Option[i64] {
        if self.cur < self.limit {
            let v = self.cur
            self.cur += 1
            Some(v)
        } else {
            None
        }
    }
}

fn first_item[I: Iter](inout it: I) -> Option[I.Item] {
    it.next()
}

@test
fn test_traits_and_assoc_types() {
    var c = Counter(cur: 5, limit: 7)
    assert(c.doubled() == 10)
    assert(first_item(&c).unwrap() == 5)
    assert(first_item(&c).unwrap() == 6)
    assert(first_item(&c).is_none())
}
```

## Operator traits

User types can overload operators by implementing the prelude operator traits: `Add` (`+`), `Sub` (`-`), `Mul` (`*`), `Div` (`/`), `Rem` (`%`), `Neg` (unary `-`), `Eq` (`==`, derives `!=`), `Ord` (`lt`, derives `<`, `<=`, `>`, `>=`), and `Index` (`x[i]`). Primitives keep direct LLVM lowering.

```ks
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

fn max_val[T: Ord](a: T, b: T) -> T {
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

## Coherence and the orphan rule

- **Coherence (`E0017`):** at most one `impl Trait for Type` may exist per `(Trait, Type)` pair globally.
- **Orphan rule (`E0018`):** either the trait or the type must be defined in the current package (e.g. `impl Add for i64` is rejected; wrap `i64` in a local `type` instead).
