# Numbers from text

`try_next` and `try_parse`: integers from bytes.

`i64` and `usize` have both. They read a `Slice[u8]` and do not allocate.

- `i64.try_next(bytes, &at)` reads the next number of many. At `None`, `at` is `bytes.len()` if there was no more, otherwise it is where a number was expected.
- `i64.try_parse(bytes)` takes all of `bytes` as one number. For a `Str` or `String`: `s.try_parse_i64()`.

Both are `None` for a number that does not fit, and `usize` for one with a `-`. For floats there is `f64.try_parse(bytes)`, or `s.try_parse_f64()`: the nearest `f64`. For many short numbers, `try_next` is faster than `split` and `try_parse`: 1.4x with one or two digits, and the same with seven.

```ks
type Stats { count: usize, sum: i64 }

// Any number of numbers, with any white space between them.
fn read_stats(bytes: Slice[u8]) -> Result[Stats, usize] {
    var stats = Stats(count: 0, sum: 0)
    var at = 0usize
    while true {
        match i64.try_next(bytes, &at) {
            Some(n) => {
                stats.count += 1
                stats.sum += n
            }
            None => break
        }
    }
    if at < bytes.len() {
        return Err(at)
    }
    Ok(stats)
}

fn run(io: Io) -> Result[(), IoError] {
    let input = io.read_all_bytes()?
    match read_stats(input.as_slice()) {
        Ok(s) => io.println(f"{s.count} numbers, sum {s.sum}")
        Err(at) => io.eprintln(f"no number at byte {at}")
    }
    Ok(())
}

fn main() {
    assert(run(BlockingIo.new()).is_ok())
    assert(read_stats("3 -4\r\n10\n".as_bytes()).unwrap().sum == 9)
    assert(read_stats("3 x".as_bytes()).is_err())
}
```

<!-- also: parse, atoi, scanf -->
