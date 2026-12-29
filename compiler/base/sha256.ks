// SHA-256. Its result is the name of an object that is kept, so two texts must never have the same.
//
//     sha256.hex(data)

comptime let ROUNDS: Array[u32, 64] = [
    0x428A2F98, 0x71374491, 0xB5C0FBCF, 0xE9B5DBA5, 0x3956C25B, 0x59F111F1, 0x923F82A4, 0xAB1C5ED5, 0xD807AA98, 0x12835B01, 0x243185BE, 0x550C7DC3, 0x72BE5D74, 0x80DEB1FE, 0x9BDC06A7, 0xC19BF174,
    0xE49B69C1, 0xEFBE4786, 0x0FC19DC6, 0x240CA1CC, 0x2DE92C6F, 0x4A7484AA, 0x5CB0A9DC, 0x76F988DA, 0x983E5152, 0xA831C66D, 0xB00327C8, 0xBF597FC7, 0xC6E00BF3, 0xD5A79147, 0x06CA6351, 0x14292967,
    0x27B70A85, 0x2E1B2138, 0x4D2C6DFC, 0x53380D13, 0x650A7354, 0x766A0ABB, 0x81C2C92E, 0x92722C85, 0xA2BFE8A1, 0xA81A664B, 0xC24B8B70, 0xC76C51A3, 0xD192E819, 0xD6990624, 0xF40E3585, 0x106AA070,
    0x19A4C116, 0x1E376C08, 0x2748774C, 0x34B0BCB5, 0x391C0CB3, 0x4ED8AA4A, 0x5B9CCA4F, 0x682E6FF3, 0x748F82EE, 0x78A5636F, 0x84C87814, 0x8CC70208, 0x90BEFFFA, 0xA4506CEB, 0xBEF9A3F7, 0xC67178F2,
]

fn turned(of: u32, by: u32) -> u32 {
    of >> by | of << (32u32.wrapping_sub(by))
}

// 64 bytes.
fn add_block(inout state: Array[u32, 8], data: Slice[u8]) {
    // The last 16 words.
    var words: Array[u32, 16] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    for i in 0..16 {
        let at = i * 4
        words[i] = data[checked at].to_u32() << 24 | data[checked at + 1].to_u32() << 16 | data[checked at + 2].to_u32() << 8 | data[checked at + 3].to_u32()
    }
    var (a, b, c, d) = (state[0], state[1], state[2], state[3])
    var (e, f, g, h) = (state[4], state[5], state[6], state[7])
    for i in 0..64 {
        if i >= 16 {
            let (x, y) = (words[(i + 1) % 16], words[(i + 14) % 16])
            let first = turned(x, 7) ^ turned(x, 18) ^ (x >> 3)
            let second = turned(y, 17) ^ turned(y, 19) ^ (y >> 10)
            words[i % 16] = words[i % 16].wrapping_add(first).wrapping_add(words[(i + 9) % 16]).wrapping_add(second)
        }
        let one = h.wrapping_add(turned(e, 6) ^ turned(e, 11) ^ turned(e, 25)).wrapping_add((e & f) ^ (!e & g)).wrapping_add(ROUNDS[i]).wrapping_add(words[i % 16])
        let two = (turned(a, 2) ^ turned(a, 13) ^ turned(a, 22)).wrapping_add((a & b) ^ (a & c) ^ (b & c))
        h = g
        g = f
        f = e
        e = d.wrapping_add(one)
        d = c
        c = b
        b = a
        a = one.wrapping_add(two)
    }
    for (i, more) in [a, b, c, d, e, f, g, h][..].iter().enumerate() { state[checked i] = state[checked i].wrapping_add(more) }
}

pub fn hex(data: Slice[u8]) -> String {
    var state: Array[u32, 8] = [0x6A09E667, 0xBB67AE85, 0x3C6EF372, 0xA54FF53A, 0x510E527F, 0x9B05688C, 0x1F83D9AB, 0x5BE0CD19]
    let whole = data.len() / 64
    for i in 0..whole { add_block(&state, data[checked i * 64..i * 64 + 64]) }
    // The rest, a 1 and the number of bits.
    var end = Bytes.new()
    end.push_slice(data[checked whole * 64..])
    end.push(0x80)
    while end.len() % 64 != 56 { end.push(0) }
    let bits = data.len().to_u64() * 8
    for i in 0..8u64 { end.push((bits >> (56 - 8 * i)).wrapping_to_u8()) }
    for i in 0..end.len() / 64 { add_block(&state, end.as_slice()[checked i * 64..i * 64 + 64]) }
    var made = String.new()
    for word in state[..] { made.write_format(f"{word:08x}") }
    made
}
