// Methods of std that no program of the compiler or the benchmarks uses in all their cases.

@test
fn small_ones() {
    assert(0u64.leading_zeros() == 64 && 1u64.leading_zeros() == 63 && (!0u64).leading_zeros() == 0)
    assert(0x0102030405060708u64.swap_bytes() == 0x0807060504030201u64)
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
                // Any room between these two.
                var some = String.with_capacity(24 + d.to_usize())
                some.write_format(f"{y}{x}")
                if some.as_str() != f"{m}{x}".to_string().as_str() { bad += 1 }
                if n.as_str() != m.as_str() || (y >= 0 && n.as_str() != by_hand.as_str()) || (y < 0 && n.as_str().try_parse_i64().unwrap() != y) { bad += 1 }
            }
        }
        ten = ten.wrapping_mul(10)
    }
    assert(bad == 0)
}

// All lengths, with and without a sign, in the middle of a text and at its end, where nothing can be loaded behind them.
@test
fn numbers_from_text() {
    for digits in 1usize..26 {
        for first in ["1", "9", "0", "18446744073709551615", "9223372036854775807", "9223372036854775808"][..] {
            for sign in ["", "-", "+"][..] {
                for behind in ["", " ", "\n 7", "x", "/1", ":                                          ", " 12345678 12345678 12345678 12345678 12345678"][..] {
                    var text = "  ".to_string()
                    text.push_str(sign)
                    text.push_str(first)
                    for k in first.byte_len()..digits { text.push((48 + (k * 7 + digits) % 10).wrapping_to_u8().to_char()) }
                    let end = text.byte_len()
                    // Digit by digit, with room for all of them.
                    var value = 0i128
                    for b in text.as_bytes() { if b >= 48 { value = value * 10 + (b - 48).to_i128() } }
                    if sign == "-" { value = -value }
                    text.push_str(behind)
                    var at = 0usize
                    let signed = i64.try_next(text.as_bytes(), &at)
                    if value >= -9223372036854775808 && value <= 9223372036854775807 {
                        assert(signed.unwrap().to_i128() == value && at == end)
                    } else {
                        assert(signed.is_none() && at == 2)
                    }
                    at = 0
                    let plain = usize.try_next(text.as_bytes(), &at)
                    if sign != "-" && value <= 18446744073709551615 {
                        assert(plain.unwrap().to_i128() == value && at == end)
                    } else {
                        assert(plain.is_none() && at == 2)
                    }
                }
            }
        }
    }
}

@test
fn words_and_parts_of_a_buffer() {
    var b = Bytes.filled(24, 0)
    0x0807060504030201u64.to_le_bytes(b.as_slice_mut(), 3)
    for i in 0..8 { assert(b[i + 3] == (i + 1).wrapping_to_u8()) }
    assert(b[2] == 0 && b[11] == 0)
    assert(u64.from_le_bytes(b.as_slice(), 3) == 0x0807060504030201)
    // Both directions, with an overlap and without.
    for from in 0usize..12 {
        for to in 0usize..12 {
            for count in 0usize..12 {
                var xs = List[i32].new()
                for i in 0i32..24 { xs.push(i) }
                xs.as_slice_mut().copy_within(checked from, checked to, count)
                for i in 0..xs.len() {
                    let want = if i >= to && i - to < count { from + (i - to) } else { i }
                    assert(xs[i].wrapping_to_usize() == want)
                }
            }
        }
    }
}
