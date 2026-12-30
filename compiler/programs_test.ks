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
    let whole = pairs[checked 1].clone()
    for (k, text) in whole { sum += k + text.byte_len().wrapping_to_i64() }
    assert(sum == 19 && whole.len() == 1)
}

type V { a: u8 }

fn u(n: i64) -> usize { n.wrapping_to_usize() }

@test
fn numbers_in_front_take_the_type_of_a_call() {
    let (n, r) = (5, 1.5)
    let xs = List[i64].filled(5, 1)
    let a = 12 + u(3)
    assert(a == 15usize)
    let b = 12 + 3 * u(2)
    assert(b == 18usize)
    let c = -1 + n.wrapping_to_i32()
    assert(c == 4i32)
    assert(0 < xs.len() && 5 == xs.len() && !(9 < xs.len()))
    let d = 2.0 * r.to_f32()
    assert(d == 3.0f32)
    let e = -0.5 - r.to_f32()
    assert(e == -2.0f32)
    let f = (1 << 3) + u(1)
    assert(f == 9usize)
    let g = 200 - V(a: 100).a
    assert(g == 100u8)
    let h = 100 / checked u(7)
    assert(h == 14usize)
    let i = 7 % checked u(4) + 2 * (3 + u(1))
    assert(i == 11usize)
    let j = 0xFF00 ^ (n - 5 + 0x0FF0).wrapping_to_u16()
    assert(j == 0xF0F0u16)
    // The type of what is shifted is not that of the amount.
    let k = 1 << (n * 8).wrapping_to_u32()
    assert(k == 1099511627776i64)
    let l = !0 & (n + 2).wrapping_to_u64()
    assert(l == 7u64)
    let m = 2 + (n - 2).clone()
    assert(m == 5i64)
}

@test
fn bytes_are_written_by_index() {
    var b = Bytes.filled(10, 1)
    b[3] = 4
    for i in 0..b.len() { b[i] += i.wrapping_to_u8() }
    assert(b[3] == 7 && b[9] == 10)
    let k = b[0].to_usize() + 1
    b[checked k] = 9
    assert(b.as_slice() == [1u8, 2, 9, 7, 5, 6, 7, 8, 9, 10][..])
    if k < b.len() { b[k] ^= 1 }
    assert(b[2] == 8)
    var both = (Bytes.filled(2, 0), 5)
    both.0[1] = 3
    assert(both.0[1] == 3)
}

type Cells { all: List[i64] }

impl At for Cells { fn at(self, i: usize) -> i64 requires i < self.all.len() { self.all[i] } }

trait At { fn at(self, i: usize) -> i64 }

fn first_of[T: At](x: T) -> i64 { x.at(checked 0) }

fn call(f: Box[fn(i64) -> i64], x: i64) -> i64 { f(x) }

@test
fn programs_the_bootstrap_compiler_takes() {
    let words = ["a".to_string(), "bc".to_string()]
    var of_list = List[String].new()
    for w in words[..] { of_list.push(w.clone()) }
    par for (i, w) in words { assert(w.byte_len() == i + 1) }
    // Parts of a tuple that an iterator lends.
    assert(words[..].iter().enumerate().filter(fn(p) => p.0 == 1 && p.1.byte_len() == 2).count() == 1)
    var m = Map[String, String].new()
    let _ = m.insert("k".to_string(), "v".to_string())
    assert(m.iter().filter(fn(p) => p.0.as_str() == "k" && p.1 == p.1).count() == 1)
    // A function that promises more than it has to.
    let more: Box[fn(i64) -> i64 + Sendable + Sync] = Box.new(fn(x: i64) -> i64 => x + 1)
    assert(call(more, 1) == 2)
    var all = List[i64].new()
    all.push(5)
    assert(first_of(Cells(all: all)) == 5)
    assert(f"{of_list.get(1)} {of_list.get(2)}".to_string().as_str() == "Some(bc) None")
}
