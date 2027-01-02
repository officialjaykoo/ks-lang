# Values and formats

`@derive(Encode, Decode)`: a value to a format such as JSON, and back.

A package brings a format, and std the four traits in `std.data`: `Encode` and `Decode` for values, `Sink` and `Source` for formats. Numbers, `bool`, `char`, `String`, `Option`, `List`, `Map`, `Set`, `SortedMap`, `SortedSet`, `Deque`, `PriorityQueue`, `Table`, `Box`, arrays and tuples have the first two, and a `type` or `enum` derives them. The compiler makes code for each type and format that you use together; nothing is looked up while the program runs.

```text
@derive(Encode, Decode)
type User {
    id: u32,
    @name("userName")
    name: String,
    mail: Option[String],
}
```

| In the text | `Decode` |
|---|---|
| the fields in another order | right; in the order of the type is faster |
| a field is missing | an error, or `None` if its type is `Option` |
| a field that the type does not have | passes over it |
| a field twice, a key of a `Map` twice | an error |
| a number that does not fit its type | an error |

An error is the one of the format, which knows the place. `@name("userName")` gives a field or an `enum` variant its name outside of the program. A `Str` can be written and not read, as it only looks at a text: use `String`.

What a variant of an `enum` is, with JSON as the example:

| Variant | Written |
|---|---|
| `Empty` | `"Empty"` |
| `Circle(f64)` | `{"Circle": 1.5}` |
| `Line(i32, i32)` | `{"Line": [1, 2]}` |
| `Rect(w: i32, h: i32)` | `{"Rect": {"w": 1, "h": 2}}` |

A type whose form outside is another one gets its `impl` by hand:

```pado
use std.data.Decode
use std.data.decode
use std.data.Encode
use std.data.Fault
use std.data.Sink
use std.data.Source

// `true` and `false` as 1 and 0.
type Bit { is_on: bool }

impl Encode for Bit {
    fn encode[S: Sink](self, inout to: S) { to.put_u64(if self.is_on { 1 } else { 0 }) }
}

impl Decode for Bit {
    fn decode[S: Source](inout from: S) -> Result[Bit, S.Error] {
        let n = decode[u8, S](&from)?
        if n > 1 { return Err(from.fail(Fault.Other("0 or 1"))) }
        Ok(Bit(is_on: n == 1))
    }
}

@derive(Encode, Decode)
type Lamp { bit: Bit, watts: Option[u16] }

fn main() {}
```

**A new format** implements `Sink` for a type that writes, and `Source` for one that reads. `value.encode(&sink)` and `decode[User, MySource](&source)` then do the rest. `encode` returns nothing: a `Sink` remembers what it cannot write, and the function of the package that ends it returns the error. `pado doc Sink` and `pado doc Source` list the methods.

<!-- also: @derive(Encode), @derive(Decode), Encode, Decode, @name, serialize, deserialize, rename -->
