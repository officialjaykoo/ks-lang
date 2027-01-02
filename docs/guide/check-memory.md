# Checking memory errors

`pado run|test|build --check-memory`.

`--check-memory` enables runtime memory checking for Pado `unsafe` code and C sources in `[c]`:

- On **Linux**, it instruments Pado and C code with LLVM AddressSanitizer (`-fsanitize=address`).
- On **Windows** (where MSYS2 MinGW64 does not ship LLVM's ASan runtime), it routes Pado and `[c]` allocations through a guard-page and quarantine allocator that catches out-of-bounds writes, double frees, invalid frees, and use-after-free accesses with a `file:line` call path.

```text
pado run --check-memory main.pa
pado test --check-memory
pado build --check-memory src/main.pa -o app
```

Leave `--check-memory` off for normal builds so allocations keep full speed.

```pado
fn main() {
    var xs = List[i64].new()
    for i in 0..32 {
        xs.push(i * i)
    }
    assert(xs[checked 5] == 25)
}
```

<!-- also: --check-memory, asan, AddressSanitizer, use after free, double free, guard pages -->
