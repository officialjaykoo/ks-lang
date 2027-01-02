# Writing output

`print`, the buffer of stdout, and when to `flush`.

- `io.print(s)`, `io.println(s)` take a `Str` or a format string; `io.println(f"x = {x}")` does not allocate: [formatting](formatting.md). `io.write_bytes(bytes)` writes a `Slice[u8]`. The order of all three is kept.
- **stdout is buffered** if it is a file or a pipe. Print it piece by piece; only for millions of lines is one `String` for many of them faster: [large-output](large-output.md). It is written when the buffer is full and when the program ends, also when a failed `assert` or `checked` stops it.
- **`io.flush()`** is needed before you wait for an answer of whoever reads your output, and before writing to stderr if the order of the two matters. Never call it in a loop without such a reason: each call is a system call.

```pado
fn table(io: Io, n: i64) {
    for i in 1..n {
        io.print(f"{i} ")
        io.println(f"{i * i}")
    }
}

fn main() {
    let io = BlockingIo.new()
    table(io, 4)
    io.flush()
    io.eprintln("done")
}
```

<!-- also: stdout, stderr, print, println, buffer -->
