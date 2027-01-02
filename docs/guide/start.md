# Start

Read this first: the tools, what exists, the syntax, and what fails most often.

Pado compiles to native code and has one goal: speed. It has no garbage collector and no lifetimes. What could go wrong at run time is proven when you compile, or you write `checked`.

This page is all you need to begin. Look up the rest when you need it.

## Tools

| Command | Use it |
|---|---|
| `pado doc stdin List Map.update` | to look up topics, types and methods, several in one call; a method name alone lists the types that have it |
| `pado check a.pa` | after each change: finds all errors, and says where a faster way is certain (`hint:`) |
| `pado explain E0046` | when an error message is not enough |
| `pado fix a.pa` | when an error offers a fix: writes it into the file |
| `pado test a.pa` | to run the `@test` functions; overflow stops a test |
| `pado run a.pa -- args` | to compile and run |
| `pado build a.pa -o a.exe` | for the program itself; always optimized |
| `pado build a.pa --why-slow` | to list checks and loops that cost time |

## What exists

Each name works with `pado doc`.

- Fast input and output: `stdin`, `parsing`, `output`, `files`, `args`, `formatting`
- Containers: `List`, `Map`, `Set`, `Deque`, `Table`, `String`, `Str`, `Bytes`, `Array`, `Slice`, `tuples`, `sorting`
- Functions as values, chains of `map` and `filter`: `closures`, `iterators`
- Types: `structs`, `enums`, `match`, `methods`, `generics`, `traits`, `operators`, `derive`
- Errors and cleaning up: `errors`, `Option`, `Result`, `drop`
- Vector instructions: `vectorization`, `vector-for`, `simd`, `Simd`, `Mask`
- All cores: `par-for`, `par-chunks`, `par-reduce`, `task-group`
- Threads: `threads`, `locks`, `atomics`, `channels`, `condvar`, `own-lock`
- Memory: `Box`, `rc`, `regions`, `pools`, `allocations`
- Constants and tables made by the compiler: `comptime`, `comptime-parameters`
- C: `unsafe`, `c-calls`, `c-callbacks`, `c-export`
- Several files: `modules`

Some names of std need a line at the top of the file: `use std.sync.Mutex` gives `Mutex`, `use std.sync` gives `sync.Mutex`. `pado doc NAME` shows the line, the error of a missing one names it, and `pado fix` adds it.

There are no type aliases: `type` always makes a new type with fields.

Not in std: regular expressions, time zones and more (`pado doc missing`). JSON is a package: `json`.

## Choose first

The method and the layout of the data decide more than all else: each of these was 2x or more faster than the plain way where it fits. `pado doc NAME` has the code.

| The program | Use | Topic |
|---|---|---|
| loops over many structs, few fields | `@soa` | `soa` |
| sums or products of floats | `@fast_math`, or four `Simd` sums | `fast-sums` |
| looks for the first match | 32 at once, then `any()` | `first-match` |
| replaces, counts or finds bytes | `map_bytes`, small tables | `byte-classes` |
| counts or groups by key | a `List` by index, `Map[Str, V]` | `counting` |
| asks "is it in there?" often | `Set`, `Map`, not a loop | `maps` |
| looks up in tables of 30 MB and more | `prefetch` some keys ahead | `large-tables` |
| takes from the front | `Deque`, not `remove(0)` | `Deque` |
| finds data by its number in a list | `Table[RowId, Row]`: a wrong kind of number is an error, same speed | `ids` |
| sorts | `sort`; for long lists `sort_by_key` | `sorting` |
| makes trees, many small nodes | a region | `trees` |
| searches through a graph | levels, one bit for each node | `graph-search` |
| multiplies matrices | `matmul_add` | `matrices` |
| divides by roots, distances | `approx_recip_sqrt` | `inverse-roots` |
| reads 1 MB or more | `read_lines_into`, all cores | `large-input` |
| writes many lines | one `String` | `large-output` |
| has 100 µs of work or more in a loop | `par for`, `reduce` | `par-for`, `par-reduce` |

In every loop: make a `List` or `String` once in front of it and `clear()` it, and use `with_capacity(n)` if the length is known.

## The syntax in one program

```pado
comptime let LIMIT: usize = 1000

// Without `@derive` a type has no copy, no `==` and no printing.
@derive(Clone, Eq, Debug)
type Item { name: String, price: i64 }

enum Shape {
    Circle(r: f64),
    Rect(w: f64, h: f64),
    Empty,
}

impl Item {
    fn new(name: Str, price: i64) -> Item {
        Item(name: name.to_string(), price: price)
    }

    fn raise(inout self, by: i64) {
        self.price += by
    }
}

// The last expression is the result. `if` and `match` are expressions too.
fn area(s: Shape) -> f64 {
    match s {
        Shape.Circle(r) => 3.14 * r * r,
        Shape.Rect(w, h) => w * h,
        Shape.Empty => 0.0,
    }
}

fn largest[T: Ord + Copy](xs: Slice[T]) -> Option[T] {
    if xs.is_empty() {
        return None
    }
    var best = xs[0]
    for x in xs {
        if best < x { best = x }
    }
    Some(best)
}

fn raise_all(inout items: List[Item], by: i64) {
    for i in 0..items.len() {
        items[i].raise(by)
    }
}

// Reads numbers from stdin. `?` returns the error.
fn read_numbers(io: Io) -> Result[List[i64], IoError] {
    let input = io.read_all_bytes()?
    var xs = List[i64].new()
    var at = 0usize
    while xs.len() < LIMIT {
        match i64.try_next(input.as_slice(), &at) {
            Some(x) => xs.push(x)
            None => break
        }
    }
    Ok(xs)
}

fn main() {
    let io = BlockingIo.new()
    match read_numbers(io) {
        Ok(xs) => {
            let sum = xs.iter().map(fn(x) => x * 2).sum()
            io.println(f"{xs.len()} numbers, twice the sum is {sum}")
        }
        Err(_) => io.eprintln("cannot read stdin")
    }
}

@test
fn test_all() {
    var items: List[Item] = List.new()
    let pen = Item.new("pen", 3)
    items.push(move pen)
    items.push(Item.new("ink", 5))
    raise_all(&items, 1)
    assert(items[checked 1].price == 6)

    var count = Map[String, i64].new()
    for it in items {
        count.update(it.name.clone(), 0, fn(n) => n + 1)
    }
    assert(count.get("pen").unwrap() == 1)

    let grid: Array[i64, 4] = [4, 9, 2, 7]
    assert(largest(grid[..]).unwrap() == 9)
    assert(area(Shape.Rect(w: 2.0, h: 1.5)) == 3.0)
    assert(f"{7:03}|{2.5:.2}".to_string().as_str() == "007|2.50")
}
```

- A new line ends a statement; there is no `;`. An operator at the end of a line continues it, one at the start of the next does not. `{` and `else` stay on the line before.
- Integer literals are `i64` unless the context says otherwise. Indices and lengths are `usize`. Nothing converts by itself: `x.to_f64()`, `n.wrapping_to_usize()` (`pado doc numbers`).
- Words you cannot use as names: `fn let var type enum trait impl for in while loop break continue return if else match use pub move inout comptime defer errdefer unsafe extern par task_group cancel_shield self Self true false`, and for later `ensures async await as const static where yield try mod dyn macro`.

## How values are passed

| Parameter | Call | Meaning |
|---|---|---|
| `x: T` | `f(x)` | read only; the caller keeps it, nothing is copied |
| `inout x: T` | `f(&x)` | changed in place; `x` is a `var` |
| `move x: T` | `f(move x)` | given away |

`xs.push(move item)` for a variable; `xs.push(item.clone())` to keep it. `let b = a` moves too. A `Copy` value, such as a number, a `Str` or a `type` with `@derive(Copy)`, is copied instead: `xs.push(item)`. A `type` of plain numbers without it moves. See `pado doc Copy`. `Str` and `Slice` are views of a `String` and a `List`, made with `s.as_str()` and `xs[..]`: use them for parameters, but do not store them in a `type`. See `pado doc parameters`.

Only `main` and tests make a `BlockingIo`; other functions that read or print take `io: Io`.

## Proofs and `checked`

`xs[i]`, `xs[a..b]`, `a / b` and `a % b` for integers need a proof, or it is an error (E0046, E0048). These are proofs:

- `for i in 0..xs.len()`, or no index: `for x in xs`, `for (i, x) in xs.iter().enumerate()`
- `if i < xs.len() { ... }`, `if b != 0 { ... }`; a literal such as `x / 10`
- `assert(ys.len() == xs.len())` once before a loop over both

If the index is data, such as one read from input: `xs[checked i]`, `a / checked b`. It stops the program if it is wrong. `xs.get(i)` returns an `Option` instead. `i + 1 < n` proves nothing about `i`, as `+` can wrap: write `n >= 1 && i < n - 1`. More: `pado doc proofs not-proven checked`.

## What fails most often

| From other languages | Pado |
|---|---|
| `let mut x`, `struct`, `const` | `var x`, `type`, `comptime let` |
| `Vec<i64>`, `Vec::new()`, `P { x: 1 }` | `List[i64]`, `List[i64].new()`, `P(x: 1)` |
| `vec![0; n]`, `[0; 8]` | `List[i64].filled(n, 0)`, `Array.filled(0)` with a type |
| `&T`, `&mut T`, `f(&mut x)` | `x: T`, `inout x: T`, `f(&x)` |
| `x as u8`, `b'a'` | `x.wrapping_to_u8()`, `97u8` |
| `if let`, `while let`, `1 \| 2 =>`, `n if n > 9 =>` | `match` with one pattern for each arm, `if` |
| `Some(n) => sum += n` | `Some(n) => { sum += n }` |
| `(0..n).rev()`, `step_by` | `n - 1 - k` in a `for k in 0..n`, or a `while` |
| `x.abs()`, `a.min(b)`, `x.pow(2)` for one number | `if`, `x * x` |
| `s.len()`, `s[i]` of a string | `s.byte_len()`, `s.as_bytes()[i]` |
| `text == "abc"`, `f(text)` for a `String` and a `Str` | `text.as_str() == "abc"`, `f(text.as_str())` |
| `println!("{}", x)`, `"{x}"` | `io.println(f"{x}")` |
| `map[key]`, `entry` | `map.get(key)`, `map.update(key, 0, fn(v) => v + 1)` |
| a closure that changes `n` | `fn[&n](x: i64) { n += x }` |
| a result that is ignored | `map.insert(k, v)`, but `let _ = f(x)` if the call changes nothing or returns a `Result` |

The whole list: `pado doc habits`.

<!-- also: hello, main, build, run, tools, commands, keywords, reserved, begin -->
