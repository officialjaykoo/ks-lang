# Habits from other languages

What Rust, C++, Python or Go write, and the Pado form.

## Syntax

| Habit | Pado |
|---|---|
| `let mut x`, `;`, `struct`, `const N` | `var x`, a new line, `type`, `comptime let N: usize = 4` |
| `P { x: 1 }`, `Vec::new()`, `Vec<i64>` | `P(x: 1)`, `List[i64].new()`, `List[i64]` |
| `vec![0; n]`, `[0; 8]`, `vec![1, 2]` | `List[i64].filled(n, 0)`, `Array.filled(0)`, an array: `[1, 2]` |
| `&str`, `&T`, `&mut T` parameters | `Str`, `x: T`, `inout x: T` |
| `x as u8`, `n + i` with different types | `x.wrapping_to_u8()`, `n + i.wrapping_to_usize()`; nothing converts by itself |
| `if let`, `while let` | `match`; a loop with `match` and `None => break` |
| `match` with `1 \| 2`, `3..5`, `n if n > 9` | `if` chains, or an arm for each value |
| `Some(n) => sum += n` | `Some(n) => { sum += n }` |
| `A(x) =>` for your own enum | `E.A(x) =>`; only `Some`, `None`, `Ok`, `Err` stand alone |
| `else` on a new line, `+` at the start of a line | `} else {`; end the line before with the operator |
| `c ? a : b`, `let v = loop { break x }` | `if c { a } else { b }`; a `var` set in the loop |
| `(0..n).rev()`, `step_by(k)`, `(0..n).map(f)` | `for k in 0..n` with `n - 1 - k`, or `i * k`; ranges have no methods |
| `b'a'`, `s[i]`, `s.len()` | `97u8` or `'a'.wrapping_to_u8()`, `s.as_bytes()[i]`, `s.byte_len()` |
| `"a" + s`, `println!("{}", x)` | `s.push_str("a")`, `io.println(f"{x}")` |
| `"{x}"` | `f"{x}"`; without the `f` it prints the braces, and that is no error |
| `{m["k"]}` in a format string | no quotes inside the braces: a `let` before it |

## Values and ownership

| Habit | Pado |
|---|---|
| `f(&mut x)`, `f(x)` to give `x` away | `f(&x)`, `f(move x)`; `f(x)` lends it |
| `xs.push(p)` for a `type` | `xs.push(move p)`; `xs.push(p)` if it has `@derive(Copy)`, or is made in the call |
| everything `Copy` that looks small | a `type` needs `@derive(Copy)` to be copied without `x.clone()` |
| `let s = xs[i]` for a `String` | use it in place, `xs[i].trim()`, or `xs[i].clone()` |
| `map[key]`, `*map.entry(k).or_insert(0) += 1` | `map.get(key)`, `map.get_or_insert(k, 0) += 1` |
| `xs.append(&mut ys)`, `xs.extend(it)` | `xs.extend(move ys)`, a loop with `push` |
| `xs.windows(2)`, `xs.chunks(n)` | `for i in 1..xs.len()` with `xs[i - 1]`; `xs[checked at..at + n]` in a loop |
| storing `&T` or `&[T]` in a `type` | store an index, a `Handle`, or the value |
| changing a captured variable | `fn[&n](x: i64) { n += x }` |
| `fs::create_dir_all`, `env::var`, `process::exit`, `process::Command` | `io.create_dirs(p)`, `io.env_var(n)`, `io.exit(c)`, `io.run(c)` ([`Io`](std/io.md)) |
| `rand::random()`, `SystemTime::now()` | `Random.new(io.random_seed())`, `io.utc_now()` |
| global I/O, `BlockingIo.new()` anywhere | pass `io: Io` on from `main` |
| ignoring a result | `map.insert(k, v)` and other calls that change something need nothing; `let _ = f(x)` for the rest: a `Result` or value that is not used is an error |

## Safety and speed

| Habit | Pado |
|---|---|
| `xs[i]`, and it will panic if wrong | a proof, or `xs[checked i]` ([proofs](proofs.md)) |
| `a / b` | proof of `b != 0`, or `a / checked b` |
| `i + 1 < n` as a guard | `n >= 1 && i < n - 1`: `+` wraps |
| `a - b` of `usize` below 0 is caught | it wraps to a large number; only `pado test` and `--check-overflow` stop at it. `a.try_sub(b)` gives `None` |
| `a.checked_add(b)`, `x.powi(2)`, `x.powf(y)`, `x.ln()`, `x.sqrt()` | `a.try_add(b)`, `x * x`, `x.pow(y)`, `x.log()`, `sqrt(x)` |
| `f64` sums are vectorized | they are not: [vectorization](vectorization.md) |
| a `BufWriter`, or one big output `String` | `io.print`: stdout has a buffer |
| `for line in stdin.lines()` | `read_line_into`, or `read_lines_into` for much input ([large-input](large-input.md)) |

```pado
@derive(Clone, Debug)
type Tag { name: String, uses: i64 }

@test
fn test_habits() {
    var tags = List[Tag].new()
    let first = Tag(name: "red".to_string(), uses: 1)
    tags.push(move first)
    tags.push(Tag(name: "blue".to_string(), uses: 2))
    let copy = tags[1usize].clone()
    assert(copy.name.byte_len() == 4)

    var counts = Map[String, i64].new()
    for t in tags {
        counts.update(t.name.clone(), 0, fn(n) => n + 1)
    }
    assert(counts.get("red").unwrap() == 1)

    // From the last to the first.
    let n = tags.len()
    var uses = 0
    for k in 0..n {
        uses = uses * 10 + tags[n - 1 - k].uses
    }
    assert(uses == 21)

    // `while let` in Pado.
    var left = 0
    while true {
        match tags.pop() {
            Some(t) => { left += t.uses }
            None => break
        }
    }
    assert(left == 3)

    var total = 0
    let add = fn[&total](x: i64) {
        total += x
    }
    add(3)
    assert(total == 3)
    assert("cab".as_bytes()[checked 1] == 97u8)
}
```

<!-- also: rust, syntax, cpp, python, go -->
