# 1. Getting Started

KS-Lang compiles `.ks` source files directly to native executables via LLVM. There are no semicolons (newlines end statements), blocks use `{ ... }`, and the last expression in a block is its value.

## Hello, world

Save this as `hello.ks`:

```ks
fn main() {
    let io = BlockingIo.new()
    io.println("Hello, KS-Lang!")
}
```

## CLI commands

```text
ksc build hello.ks -o hello.exe   # compile to a native executable
ksc run hello.ks                  # compile to a temp binary and run it
ksc run prog.ks -- 42             # pass CLI arguments after `--`
ksc check hello.ks                # type-check without linking
ksc fix hello.ks                  # auto-rewrite common Rust-habit diagnostics (E0039)
ksc test hello.ks                 # compile and run all @test functions
ksc explain E0011                 # explain a compiler error code
ksc explain --list                # list all error codes
```

## Checking results with `@test`

Most examples in this guide use `@test` and `assert` so `ksc test` can verify them directly:

```ks
@test
fn test_arithmetic() {
    let x = 20 + 22
    assert(x == 42)
}
```
