// Programs that this compiler gets right, and the one of Rust does not: it rejects them, or makes slow code.

// Masks with more lanes than a vector has bytes, which go from block to block: `ks-wide-masks` in `crates/ks_codegen/cpp/base_cases.cpp`.

fn mix(x: i64) -> i64 { (x * 2654435761) >> 7 }

fn go_u8_64(xs: Slice[u8], ys: Slice[u8], inout out: List[u64], inout picked: List[u8], flips: usize) {
    var i = 0usize
    var before = Simd[u8, 64].splat(1) == Simd[u8, 64].splat(2)
    while i + 64 <= xs.len() && i + 64 <= ys.len() {
        let a = Simd[u8, 64].load(xs, checked i)
        let b = Simd[u8, 64].load(ys, checked i)
        let m = ((a < b) | (a == b)) & !(b == Simd[u8, 64].splat(3))
        if (i / 64) % 3 == flips { out.push(7) }
        out.push(m.to_bitmask())
        if m.any() && !m.all() { out.push(before.to_bitmask()) }
        if i % 5 == 0 { before = m | before } else { before = !m }
        m.select(a, b).store(&picked, checked i)
        i += 64
    }
    out.push(before.to_bitmask())
}

fn slow_u8_64(xs: Slice[u8], ys: Slice[u8], inout out: List[u64], inout picked: List[u8], flips: usize) {
    var i = 0usize
    var before = 0u64
    let all = 0xffffffffffffffffu64 >> 0
    while i + 64 <= xs.len() && i + 64 <= ys.len() {
        var m = 0u64
        for k in 0usize..64 {
            let (a, b) = (xs[checked i + k], ys[checked i + k])
            if a <= b && b != 3 { m = m | (1u64 << k.to_u64()) }
            picked[checked i + k] = if a <= b && b != 3 { a } else { b }
        }
        if (i / 64) % 3 == flips { out.push(7) }
        out.push(m)
        if m != 0 && m != all { out.push(before) }
        if i % 5 == 0 { before = m | before } else { before = !m & all }
        i += 64
    }
    out.push(before)
}

fn go_i16_32(xs: Slice[i16], ys: Slice[i16], inout out: List[u64], inout picked: List[i16], flips: usize) {
    var i = 0usize
    var before = Simd[i16, 32].splat(1) == Simd[i16, 32].splat(2)
    while i + 32 <= xs.len() && i + 32 <= ys.len() {
        let a = Simd[i16, 32].load(xs, checked i)
        let b = Simd[i16, 32].load(ys, checked i)
        let m = ((a < b) | (a == b)) & !(b == Simd[i16, 32].splat(3))
        if (i / 32) % 3 == flips { out.push(7) }
        out.push(m.to_bitmask())
        if m.any() && !m.all() { out.push(before.to_bitmask()) }
        if i % 5 == 0 { before = m | before } else { before = !m }
        m.select(a, b).store(&picked, checked i)
        i += 32
    }
    out.push(before.to_bitmask())
}

fn slow_i16_32(xs: Slice[i16], ys: Slice[i16], inout out: List[u64], inout picked: List[i16], flips: usize) {
    var i = 0usize
    var before = 0u64
    let all = 0xffffffffffffffffu64 >> 32
    while i + 32 <= xs.len() && i + 32 <= ys.len() {
        var m = 0u64
        for k in 0usize..32 {
            let (a, b) = (xs[checked i + k], ys[checked i + k])
            if a <= b && b != 3 { m = m | (1u64 << k.to_u64()) }
            picked[checked i + k] = if a <= b && b != 3 { a } else { b }
        }
        if (i / 32) % 3 == flips { out.push(7) }
        out.push(m)
        if m != 0 && m != all { out.push(before) }
        if i % 5 == 0 { before = m | before } else { before = !m & all }
        i += 32
    }
    out.push(before)
}

@test
fn wide_masks_go_from_block_to_block() {
    let flips = 1usize
    {
        var xs = List[u8].new()
        var ys = List[u8].new()
        for i in 0..6400 {
            xs.push((mix(i) & 7).wrapping_to_u8())
            ys.push((mix(i + 99) & (if i < 3000 { 7 } else { 127 })).wrapping_to_u8())
        }
        var (a, b) = (List[u64].new(), List[u64].new())
        var (p, q) = (List[u8].filled(6400, 0), List[u8].filled(6400, 0))
        go_u8_64(xs[..], ys[..], &a, &p, flips)
        slow_u8_64(xs[..], ys[..], &b, &q, flips)
        assert(a[..] == b[..] && p[..] == q[..])
    }
    {
        var xs = List[i16].new()
        var ys = List[i16].new()
        for i in 0..6400 {
            xs.push((mix(i) & 7).wrapping_to_i16())
            ys.push((mix(i + 99) & (if i < 3000 { 7 } else { 127 })).wrapping_to_i16())
        }
        var (a, b) = (List[u64].new(), List[u64].new())
        var (p, q) = (List[i16].filled(6400, 0), List[i16].filled(6400, 0))
        go_i16_32(xs[..], ys[..], &a, &p, flips)
        slow_i16_32(xs[..], ys[..], &b, &q, flips)
        assert(a[..] == b[..] && p[..] == q[..])
    }
}

fn next(inout n: usize) -> usize {
    n += 1
    n - 1
}

@test
fn loops_go_through_a_list_behind_a_checked_index() {
    var rows = List[List[i64]].new()
    var pairs = List[List[(i64, String)]].new()
    for i in 0..3 {
        rows.push(List.filled(4, i))
        var one = List[(i64, String)].new()
        one.push((i, "ab".to_string()))
        pairs.push(move one)
    }
    var (n, sum) = (1usize, 0)
    // The index is read once.
    for r in rows[checked next(&n)] { sum += r }
    assert(sum == 4 && n == 2)
    for r in rows[checked n % 3] { sum += r }
    for (k, text) in pairs[checked n] { sum += k * text.byte_len().wrapping_to_i64() }
    assert(sum == 16)
}
