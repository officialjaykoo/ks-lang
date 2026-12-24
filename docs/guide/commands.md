# Commands

Hello world, and what `ksc` can do.

There are no semicolons: a new line ends a statement. Blocks are `{ ... }`, and the last expression in a block is its value.

```ks
fn main() {
    let io = BlockingIo.new()
    io.println("Hello, KS-Lang!")
}
```

```text
ksc build hello.ks -o hello.exe   # compile to a native executable
ksc build hello.ks --why-slow     # also list checks and loops that cost time
ksc run hello.ks                  # compile and run
ksc run prog.ks -- 42             # arguments for the program go after `--`
ksc check hello.ks                # only look for errors
ksc fix hello.ks                  # rewrite Rust habits (E0039)
ksc test hello.ks                 # run all @test functions
ksc doc List.push stdin           # look up types, methods and topics
ksc explain E0011                 # explain an error code; `--list` lists them
```

`ksc` compiles for the machine it runs on; for others, use `--target-cpu=x86-64-v3` (AVX2) or lower.

<!-- also: hello, main, build, run, start -->
