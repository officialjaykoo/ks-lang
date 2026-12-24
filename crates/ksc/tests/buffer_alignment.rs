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
