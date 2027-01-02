# Hints

What the lines with `hint:` of `pado check` mean, and how to turn them off.

A hint is not an error. It says that a faster way is certain, and where: take it, unless the code runs only once and is clearer as it is. `pado check a.pa --hints=off` shows none. With `--error-format=json` a hint is a line like that of an error, with `"severity":"hint"`, the rule as `"code"` and the faster way as `"hint"`. The exit code counts only errors.

| Rule | The slow way | The faster way |
|---|---|---|
| `front-of-list` | `xs.remove(0)` or `xs.insert(0, x)` in a loop | `Deque` |
| `remove-in-loop` | `while i < xs.len()` with `xs.remove(i)` | `xs.retain(fn(x) => ..)` |
| `known-length` | `List.new()`, and then a `for` that pushes each time | `List.with_capacity(n)` |
| `new-in-loop` | a new `String` or `List` in each round, never given away | one in front of the loop, and `clear()` |
| `key-copy` | `map.get(word.to_string())` | `map.get(word)` |
| `map-twice` | `map.insert(k, map.get(k).unwrap_or(0) + 1)` | `map.update(k, 0, fn(n) => n + 1)` |
| `text-copy` | `out.push_str(f"{x}".to_string().as_str())` | `out.write_format(f"{x}")` |
| `read-line` | `io.read_line()` in a loop that keeps no line | `io.read_line_into(&line)` |
| `sort-by-number` | `xs.sort_by(fn(a, b) => a < b)` of integers | `xs.sort()` |

`known-length` is right more often than it matters, so those lines come last, and only the first five are shown (all of them in JSON).

No hint does not mean that the program is fast. The method and the layout of the data count most, and no rule sees those: the table "Choose first" in [start](start.md). What is left in the loops after all optimizations: `pado build --why-slow`.

```pado
// None of these has a hint.
fn lengths(words: List[String]) -> Map[i64, i64] {
    var seen = Map[i64, i64].new()
    var line = String.new()
    for word in words {
        line.clear()
        line.write_format(f"<{word}>")
        seen.update(line.byte_len().wrapping_to_i64(), 0, fn(n) => n + 1)
    }
    seen
}

@test
fn test_lengths() {
    var words = List[String].with_capacity(3)
    for i in 8..11 { words.push(f"{i}".to_string()) }
    let seen = lengths(words)
    assert(seen.get(3).unwrap() == 2 && seen.get(4).unwrap() == 1)
}
```

<!-- also: hint, lint, clippy, warning, slow -->
