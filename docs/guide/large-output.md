# Millions of lines

Collect lines in one `String` and print it in large parts: 4x `println`.

`io.println(f"...")` is right for most programs. But each call locks the output, so that lines of several threads do not mix. That takes about 30 ns, which counts from a million lines on.

- **Use it** for output of 10 MB and more.
- **Not** for messages, or if somebody waits for each line.
- **Measured**, 5,000,000 lines with two numbers to a file: **4x** `println`. All of the output in one `String` and one `print` at the end is slower again, **1.6x**, and needs the memory.
- **Numbers:** `write_format(f"{n}\n")` is the fast way, also for millions of short ones. An integer takes 3 to 4 ns up to 8 digits and 6 to 9 ns above, whatever the lengths are. No table of digits of your own is needed.
- **Capacity:** `with_capacity(70000)` for a limit of 65536, so that there is always room. With less than 25 free bytes a number takes a slower way.

```pado
type Lines { text: String }

impl Lines {
    fn new() -> Lines { Lines(text: String.with_capacity(70000)) }

    // Call it after each line.
    fn send_if_full(inout self, io: Io) {
        if self.text.byte_len() >= 65536 { self.send(io) }
    }

    fn send(inout self, io: Io) {
        io.print(self.text.as_str())
        self.text.clear()
    }
}

fn table(io: Io, n: i64) {
    var out = Lines.new()
    for i in 0..n {
        out.text.write_format(f"{i} {i * i}\n")
        out.send_if_full(io)
    }
    out.send(io)
}

fn main() {
    table(BlockingIo.new(), 5)
}
```

Reading much: [large-input](large-input.md).

<!-- also: bufwriter, bulk, csv, slow-output -->
