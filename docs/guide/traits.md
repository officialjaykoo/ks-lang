# Traits

`trait`: methods that several types have; associated types.

- A type has at most one `impl` of a trait (E0017).
- The trait or the type must be your own (E0018): for `impl Add for i64`, wrap the `i64` in a `type`.
- An `impl` is for every type argument: `impl[T] Metric for List[T]`, not `List[i64]` (E0016).
- A trait has no type parameters: use an associated type.

```pado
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

<!-- also: trait, interface, coherence, orphan -->
