// Methods of std that no program of the compiler or the benchmarks uses in all their cases.

@test
fn small_ones() {
    assert(0u64.leading_zeros() == 64 && 1u64.leading_zeros() == 63 && (!0u64).leading_zeros() == 0)
    var b = Bytes.filled(100000, 0)
    assert(b.len() == 100000 && b.as_slice()[checked 99999] == 0)
    b.as_slice_mut()[checked 5..10].fill(7)
    var sum = 0
    for x in b.as_slice() { sum += x.to_i64() }
    assert(sum == 35)
    var xs = List[f64].filled(5, 0.0)
    xs.as_slice_mut().fill(1.5)
    assert(xs[checked 4] == 1.5)
}

@test
fn numbers_as_text() {
    var ten = 1u64
    var bad = 0
    for _ in 0..20 {
        for d in 0u64..3 {
            for x in [ten - 1 + d, ten.wrapping_mul(5) + d, ten / 3 + d][..] {
                var a = String.with_capacity(64)
                a.write_format(f"{x}")
                var tight = String.new()
                tight.write_format(f"{x}")
                var by_hand = String.new()
                var parts = List[u8].new()
                var v = x
                while v > 9 {
                    parts.push((48 + v % 10).wrapping_to_u8())
                    v = v / 10
                }
                parts.push((48 + v).wrapping_to_u8())
                while true { match parts.pop() {
                    Some(c) => by_hand.push(c.to_char())
                    None => break
                } }
                if a.as_str() != by_hand.as_str() || tight.as_str() != by_hand.as_str() { bad += 1 }
                let y = x.wrapping_to_i64()
                var n = String.with_capacity(64)
                n.write_format(f"{y}")
                var m = String.new()
                m.write_format(f"{y}")
                if n.as_str() != m.as_str() || (y >= 0 && n.as_str() != by_hand.as_str()) || (y < 0 && n.as_str().try_parse_i64().unwrap() != y) { bad += 1 }
            }
        }
        ten = ten.wrapping_mul(10)
    }
    assert(bad == 0)
}
