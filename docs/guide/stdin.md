# Reading stdin

Which function reads the input fastest.

A function that does I/O takes an `io: Io`. `BlockingIo.new()` makes one, and only `main` and `@test` functions may call it ([E0042](../errors/E0042.md)). `io: Io` is short for `[I: Io](io: I)`.

Fastest first:

| Function | Use it for | Allocates |
|---|---|---|
| `io.read_all_bytes()` | whole input; numbers | once |
| `io.read_all()` | whole input as text | once |
| `io.read_line_bytes_into(&line)`, `io.read_line_into(&line)` | line by line, input of any size | only when a line is longer than all before |
| `io.read_line()` | a few lines | **a new `String` for each line** |

- The two `_into` functions replace the contents of a `Bytes` or `String` that you make once.
- A line comes without its end, `\n` or `\r\n`.
- Text that is not UTF-8 is `Err(IoError.InvalidUtf8)`. The functions with `bytes` in their name do not check, so they are faster.
- All of them can be mixed: each goes on where the last one stopped.

For numbers see [parsing](parsing.md).

```ks
fn count_comments(io: Io) -> Result[usize, IoError] {
    var line = String.new()
    var count = 0usize
    while io.read_line_into(&line)? {
        if line.trim_start().starts_with("#") {
            count += 1
        }
    }
    Ok(count)
}

fn main() {
    let io = BlockingIo.new()
    match count_comments(io) {
        Ok(n) => io.println(f"{n} comments")
        Err(_) => io.eprintln("cannot read stdin")
    }
}
```

<!-- also: input, io, read, lines -->
