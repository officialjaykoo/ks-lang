# Large input

Parse blocks of whole lines while reading: 2x `read_all_bytes`, or all cores.

`io.read_lines_into(&block)` puts the next whole lines in a `Bytes`, about 512 KB of them. The start of a line behind them is kept for the next call. The memory of `block` is used again, so it stays in the cache; `read_all_bytes` needs new memory for all of the input, and that takes longer than the reading.

| 184 MB, 5 million lines | One thread | 8 threads |
|---|---|---|
| only reading | **2.1x** `read_all_bytes` | |
| the program below | **1.5x** | **1.7x** |
| the same with more work for each byte | **1.2x** | **3.3x** |

Under about 1 MB it makes no difference: take what is simpler.

```ks
@derive(Copy, Copyable)
type Found { lines: usize, longest: usize }

fn join(a: Found, b: Found) -> Found {
    Found(lines: a.lines + b.lines, longest: if a.longest > b.longest { a.longest } else { b.longest })
}

// The work on whole lines. Only the last line of the input can be without its end.
fn look(text: Slice[u8]) -> Found {
    var found = Found(lines: 0, longest: 0)
    var at = 0usize
    while at < text.len() {
        let rest = text[at..]
        let len = rest.find_byte(10).unwrap_or(rest.len())
        found = join(found, Found(lines: 1, longest: len))
        at += len + 1
    }
    found
}

fn look_at_all(io: Io) -> Result[Found, IoError] {
    var found = Found(lines: 0, longest: 0)
    var block = Bytes.new()
    while io.read_lines_into(&block)? {
        found = join(found, look(block.as_slice()))
    }
    Ok(found)
}

// The same on all cores: the workers take blocks in turns. While one reads, the others work on what they have.
fn look_on_all_cores[I: Io + Sync](io: I) -> Result[Found, IoError] {
    let none = Found(lines: 0, longest: 0)
    var parts = List[Result[Found, IoError]].with_capacity(par_num_threads())
    for _ in 0..par_num_threads() { parts.push(Ok(none)) }
    par for(grain: 1) i in 0..parts.len() { parts[i] = look_at_all(io) }
    var found = none
    for part in parts.into_iter() { found = join(found, part?) }
    Ok(found)
}

fn main() {
    let io = BlockingIo.new()
    match look_on_all_cores(io) {
        Ok(f) => io.println(f"{f.lines} lines, the longest has {f.longest} bytes")
        Err(_) => io.eprintln("cannot read stdin")
    }
}
```

- `io: I` with `I: Io + Sync` is what a `par for` can share. No lock of your own is needed, and none may be held during a read (E0043).
- Each worker has its own results, put together at the end. Which worker gets which block is not known, so this is for sums, counts, largest values and the like. For results in the order of the input use one thread, or `read_all_bytes` and [par-chunks](par-chunks.md).
- Numbers are read from each block with `i64.try_next` or `usize.try_next`, the fastest way: [parsing](parsing.md) has a program for one thread. A number never goes over the end of a block.
- To load 8 or 32 bytes at once near the end, put up to 64 bytes behind the block: `block.push_slice(zeros[..])` with `let zeros: Array[u8, 64] = Array.filled(0)`. There is room for them, so the block does not grow, and the next call removes them.
- A line longer than the block makes it grow. If all of the input is one line, this is `read_all_bytes`.
- For bytes without lines: `io.read(buf)` gives the next bytes and returns how many, 0 at the end. What belongs together can be cut in two there.

<!-- also: read-blocks, stream, streaming, bufreader, chunked, buffered -->
