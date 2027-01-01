# Checking memory errors

`ksc run|test|build --check-memory`.

`--check-memory` enables runtime memory checking for KS `unsafe` code and C sources in `[c]`:

- On **Linux**, it instruments KS and C code with LLVM AddressSanitizer (`-fsanitize=address`).
- On **Windows** (where MSYS2 MinGW64 does not ship LLVM's ASan runtime), it routes KS and `[c]` allocations through a guard-page and quarantine allocator that catches out-of-bounds writes, double frees, invalid frees, and use-after-free accesses with a `file:line` call path.

```text
ksc run --check-memory main.ks
ksc test --check-memory
ksc build --check-memory src/main.ks -o app
```

Leave `--check-memory` off for normal builds so allocations keep full speed.

```ks
fn main() {
    var xs = List[i64].new()
    for i in 0..32 {
        xs.push(i * i)
    }
    assert(xs[checked 5] == 25)
}
```

<!-- also: --check-memory, asan, AddressSanitizer, use after free, double free, guard pages -->
