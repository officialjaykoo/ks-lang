# Numbers from text

`try_next` and `try_parse`: integers from bytes.

`i64` and `usize` have both. They read a `Slice[u8]` and do not allocate.

- `i64.try_next(bytes, &at)` reads the next number of many. At `None`, `at` is `bytes.len()` if there was no more, otherwise it is where a number was expected.
- `i64.try_parse(bytes)` takes all of `bytes` as one number. For a `Str` or `String`: `s.try_parse_i64()`.

Both are `None` for a number that does not fit, and `usize` for one with a `-`. For floats there is `f64.try_parse(bytes)`, or `s.try_parse_f64()`: the nearest `f64`. `try_next` is the fastest way for many numbers: it reads 8 digits at once, 4 to 6 ns for each number of up to 12 digits. It is faster than `split` and `try_parse`, and than a loop over the digits.

- For another integer type: `usize.try_next(bytes, &at)`, then `.wrapping_to_u32()` if you know that it fits, or `.try_to_u32()`.
- Between a comma or another sign: `at += 1` behind each number, then the next `try_next`.
- `u64.from_le_bytes(bytes, at).leading_digits()` gives the number at `at` and how many digits it has, 0 to 8. It is what `try_next` is made of: use it for up to 8 digits if there are no spaces to skip and nothing to check, or if the 8 bytes are loaded anyway.
- A loop over the digits is faster only if all numbers are equally long and have up to 4 digits.

For more than about 1 MB of input, read it in blocks, as in the second program: here 10 million numbers with 9 digits take 82 ms, and 100 ms with `read_all_bytes`.

```pado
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

In blocks, without all of the input in memory:

```pado
// The numbers of stdin, one after the other. A block ends behind a whole line, so no number is cut in two.
type Numbers { block: Bytes, at: usize }

impl Numbers {
    fn new() -> Numbers { Numbers(block: Bytes.new(), at: 0) }

    fn next(inout self, io: Io) -> Result[Option[usize], IoError] {
        loop {
            match usize.try_next(self.block.as_slice(), &self.at) {
                Some(n) => return Ok(Some(n))
                None => {}
            }
            // At the end of the block, or at something that is no number.
            if self.at < self.block.len() || !io.read_lines_into(&self.block)? { return Ok(None) }
            self.at = 0
        }
    }
}

fn longest_rise(io: Io) -> Result[usize, IoError] {
    var numbers = Numbers.new()
    var (last, run, best) = (0usize, 0usize, 0usize)
    loop {
        match numbers.next(io)? {
            Some(n) => {
                run = if n > last { run + 1 } else { 1 }
                if run > best { best = run }
                last = n
            }
            None => break
        }
    }
    Ok(best)
}

fn main() {
    let io = BlockingIo.new()
    match longest_rise(io) {
        Ok(n) => io.println(f"{n} numbers in a row go up")
        Err(_) => io.eprintln("cannot read stdin")
    }
}
```

On all cores: [large-input](large-input.md).

<!-- also: parse, atoi, scanf, digits, read-numbers -->
