use std::process::Command;

/// A buffer of 4096 bytes or more starts at a cache line, also after it grew or shrank across that
/// size (`elems_align` in `ks_codegen`), and keeps its elements.
#[test]
fn large_buffers_start_at_a_cache_line() {
    let src = r#"
fn aligned(at: usize, bytes: usize) -> bool {
    at % 16usize == 0usize && (bytes < 4096usize || at % 64usize == 0usize)
}

fn check(xs: List[u64]) {
    assert(aligned(xs.as_ptr().addr(), xs.capacity() * 8usize))
    for (i, x) in xs.iter().enumerate() {
        assert(x == i.to_u64() * 3u64)
    }
}

// Lists between them, so that blocks move and start at different places.
fn grow_and_shrink(most: usize, step: usize, inout others: List[List[u8]]) {
    var xs = List[u64].new()
    var cap = 0usize
    for i in 0usize..most {
        xs.push(i.to_u64() * 3u64)
        if xs.capacity() != cap {
            cap = xs.capacity()
            check(xs)
            others.push(List[u8].filled(i * step % 900usize + 1usize, 7u8))
        }
    }
    check(xs)
    while xs.len() > 1usize {
        xs.truncate(xs.len() * 5usize / 8usize)
        xs.shrink()
        check(xs)
    }
}

@test
fn test_grow_and_shrink() {
    var others = List[List[u8]].new()
    for step in 1usize..40 {
        grow_and_shrink(300usize + step * 137usize, step, &others)
    }
    grow_and_shrink(400000usize, 3usize, &others)
    for o in others.iter() {
        assert(o[checked 0] == 7u8 && o[checked o.len() - 1usize] == 7u8)
    }
}

@test
fn test_vector_elements() {
    var xs = List[Simd[f64, 4]].new()
    for i in 0usize..5000 {
        xs.push(Simd[f64, 4].splat(i.to_f64()))
        assert(xs.as_ptr().addr() % 32usize == 0usize)
        assert(xs.capacity() * 32usize < 4096usize || xs.as_ptr().addr() % 64usize == 0usize)
    }
    while xs.len() > 3usize {
        xs.truncate(xs.len() / 2usize)
        xs.shrink()
        assert(xs.as_ptr().addr() % 32usize == 0usize)
        for (i, x) in xs.iter().enumerate() {
            assert(x.get(0) == i.to_f64() && x.get(3) == i.to_f64())
        }
    }
}

@test
fn test_sizes() {
    for n in [1usize, 511, 512, 513, 4095, 4096, 4097, 100000][..] {
        let xs = List[u8].filled(n, 5u8)
        assert(aligned(xs.as_ptr().addr(), n))
        let ys = List[f64].with_capacity(n)
        assert(aligned(ys.as_ptr().addr(), n * 8usize))
    }
}
"#;
    let dir = std::env::temp_dir().join(format!("ks_buffer_alignment_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("main.ks");
    std::fs::write(&path, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ksc")).arg("test").arg(&path).output().expect("run ksc test");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// `List.filled` with a value of zero bits and the control bytes of a `Map` take memory that is
/// already zero (`__ks_alloc_zeroed`). Used blocks come back with other bytes in them.
#[test]
fn zeroed_buffers() {
    let src = r#"
@derive(Copy)
type P {
    a: u8,
    b: f64,
    c: (i32, bool),
}

fn check[T: Copyable + Eq](v: T, len: usize) {
    var xs = List[T].filled(len, v)
    assert(xs.len() == len && xs.capacity() == len)
    assert(len * 8usize < 4096usize || xs.as_ptr().addr() % 64usize == 0usize)
    for x in xs.iter() {
        assert(x == v)
    }
    // The block grows, shrinks and ends as every other one.
    for _ in 0..3 {
        xs.push(v.copy())
    }
    xs.truncate(len / 3usize)
    xs.shrink()
    for x in xs.iter() {
        assert(x == v)
    }
}

fn dirty(bytes: usize) {
    let xs = List[u8].filled(bytes, 255u8)
    assert(xs[checked bytes / 2usize] == 255u8)
}

fn work() {
    for len in [1usize, 7, 500, 8191, 8192, 8193, 20000, 65535, 65536, 65537, 140000, 700001][..] {
        dirty(len * 8usize)
        check[u64](0u64, len)
        dirty(len * 8usize)
        check[u64](1u64 << 63u64, len)
        check[f64](0.0, len)
        check[u8](0u8, len)
        check[(u8, u64)]((0u8, 0u64), len)
        check[(u8, u64)]((0u8, 1u64), len)
    }
    // -0.0 equals 0.0, but its bits are not zero.
    let neg = List[f64].filled(100000, -0.0)
    assert(1.0 / neg[checked 77777] < 0.0)
    let ps = List[P].filled(100000, P(a: 0u8, b: 0.0, c: (0i32, false)))
    let qs = List[P].filled(100000, P(a: 0u8, b: 0.0, c: (0i32, true)))
    assert(ps[checked 99999].b == 0.0 && !ps[checked 5].c.1 && qs[checked 99999].c.1)
    let no = List[Option[u64]].filled(100000, None)
    assert(no[checked 99999].is_none())
    let vs = List[Simd[f64, 4]].filled(100000, Simd[f64, 4].splat(0.0))
    assert(vs[checked 99999].sum() == 0.0 && vs.as_ptr().addr() % 64usize == 0usize)
    dirty(2097168)
    var m = Map[u64, u64].with_capacity(1500000)
    assert(m.is_empty() && m.get(5u64).is_none())
    for i in 0usize..300000 {
        let _ = m.insert(i.to_u64(), i.to_u64())
    }
    assert(m.len() == 300000usize && m.get(299999u64).is_some() && m.get(300000u64).is_none())
}

fn main() {
    work()
    assert(alloc_count() > 100usize && alloc_count() == dealloc_count())
}
"#;
    let dir = std::env::temp_dir().join("ks_zeroed_buffers");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("zeroed.ks");
    std::fs::write(&path, src).unwrap();
    let run = |extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_ksc")).arg("run").arg(&path).args(extra).output().unwrap()
    };
    let out = run(&["--count-allocs"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));

    // A size above the most an object can have stops, also if it wraps to a small one.
    for len in ["2305843009213693952usize", "1152921504606846976usize"] {
        std::fs::write(&path, format!("fn main() {{\n    let xs = List[u64].filled({len}, 0u64)\n    assert(xs.len() > 0usize)\n}}\n")).unwrap();
        let out = run(&[]);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && err.contains("elements with 8 bytes each is too large"), "{err}");
    }
}
