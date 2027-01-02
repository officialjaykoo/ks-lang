# Call paths on stops and crashes

`-g` and `-g1` print the chain of callers.

Without `-g`, a stop prints only the innermost `file:line:col` and the binary carries no unwind or symbolizer overhead. Building or running with `-g1` (line tables) or `-g` (full debug info) prints the call path—including inlined functions—for both Pado stops (`assert`, `checked` bounds) and native crashes (access violation on Windows, `SIGSEGV`/`SIGBUS`/`SIGILL`/`SIGFPE` on Linux).

```text
pado run -g1 app.pa
pado test -g1
pado build -g app.pa -o app
```

If no symbolizer is available or symbolization exceeds its 3-second limit, the program still stops cleanly with the innermost line.

```pado
fn leaf(x: i64) -> i64 {
    if x < 0 { 0 } else { x * 2 }
}

fn middle(x: i64) -> i64 {
    leaf(x) + 1
}

fn main() {
    assert(middle(20) == 41)
}
```

<!-- also: -g, -g1, backtrace, stack trace, crash, SIGSEGV, access violation -->
