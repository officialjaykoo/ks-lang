// fasta + reverse-complement edge benchmark in safe KS-Lang: same input and output as
// `fasta-revcomp.ks`, with a line of 60 letters as the unit of work.
//
// - The generator `s = (s * IA + IC) % IM` jumps ahead: `BLOCK` steps later a seed is the same but for
//   a constant that is added (`IA` to the power of `BLOCK` is 1 modulo `IM`). So the seeds of one block
//   and one addition give those of any later block.
// - The lowest 2 bits of the seeds count up: 0, 1, 2, 3, 0, ... The others fit in 16 bits, so a vector
//   has 16 seeds, and the limits of a lane allow for its 2 bits. No float, no early exit.
// - A line of the reverse complement is the end of one line of the text and the start of the next one,
//   both reversed. Each is written as a whole block; what is too much is overwritten.
// - One sequence at a time is in memory, and the output leaves in parts of `OUT` bytes.

comptime let IM: u32 = 139968u32
comptime let IA: u32 = 3877u32
comptime let IC: u32 = 29573u32
comptime let LINE: usize = 60usize
// A line with its line feed.
comptime let ROW: usize = 61usize
// A line is written as 64 bytes.
comptime let PAD: usize = 64usize
comptime let BLOCK: usize = 11664usize
comptime let HALF: usize = 5832usize
// A line reads 32 seeds from below `HALF` on, or one later.
comptime let TABLE: usize = 5896usize
comptime let OUT: usize = 65536usize

// A seed is kept as `s / 4 - MID`, from -17496 to 17495.
comptime let MID: i32 = 17496
comptime let SEEDS: i32 = 34992

type Seeds {
    // The seeds of the even and of the odd steps, and the first ones of the next block.
    even: List[i16],
    odd: List[i16],
    // The lowest 2 bits of the first seed.
    low: u32,
    // What one block adds to `s / 4`.
    jump: i32,
}

fn next(s: u32) -> u32 {
    (s * IA + IC) % IM
}

fn seeds() -> Seeds {
    var t = Seeds(even: List[i16].with_capacity(TABLE), odd: List[i16].with_capacity(TABLE), low: 0u32, jump: 0)
    var s = next(42u32)
    let first = s
    t.low = s & 3u32
    for i in 0usize..TABLE {
        if i == HALF {
            t.jump = ((s + IM - first) % IM / 4u32).wrapping_to_i32()
        }
        t.even.push(((s / 4u32).wrapping_to_i32() - MID).wrapping_to_i16())
        s = next(s)
        t.odd.push(((s / 4u32).wrapping_to_i32() - MID).wrapping_to_i16())
        s = next(s)
    }
    t
}

type Letters[comptime N: usize] {
    first: u8,
    // At the seed `limit[j]` the letter changes by `step[j]`.
    limit: Array[u32, N],
    step: Array[Simd[i16, 16], N],
}

fn letters[comptime N: usize](chars: Array[u8, N], probs: Array[f64, N]) -> Letters[N] requires N > 0usize {
    var t = Letters[N](first: chars[0], limit: Array.filled(0u32), step: Array.filled(Simd[i16, 16].splat(0i16)))
    for j in 1usize..N {
        // The first seed with `s / IM >= probs[j - 1]`.
        var s = 0u32
        while s < IM && s.to_f64() / IM.to_f64() < probs[j - 1usize] {
            s += 1u32
        }
        t.limit[j] = s
        t.step[j] = Simd[i16, 16].splat(chars[j].to_i16() - chars[j - 1usize].to_i16())
    }
    t
}

// For seeds with the lowest bits `low` in lane 0, then `low + 2`, `low`, ...: a letter changes above it.
fn lane_limit(limit: u32, low: u32) -> Simd[i16, 16] {
    var v: Array[i16, 16] = Array.filled(0i16)
    for k in 0usize..16usize {
        let own = (low + 2u32 * k.wrapping_to_u32()) & 3u32
        // `4 * q + own >= limit` from this `q` on.
        let q = (limit + 3u32 - own) / 4u32
        v[k] = (q.wrapping_to_i32() - MID - 1).wrapping_to_i16()
    }
    Simd[i16, 16].load(v, 0)
}

// The letters of one lane out of two: 16 seeds from `seeds[m]` on, of the block that adds `plus`.
fn pick[comptime N: usize](
    seeds: Slice[i16], m: usize, plus: Simd[i16, 16], top: Simd[i16, 16],
    first: Simd[i16, 16], step: Array[Simd[i16, 16], N], limit: Array[Simd[i16, 16], N],
) -> Simd[i16, 16] requires m + 16usize <= seeds.len() {
    let all = Simd[i16, 16].splat(SEEDS.wrapping_to_i16())
    let none = Simd[i16, 16].splat(0i16)
    let own = Simd[i16, 16].load(seeds, m)
    let s = own + plus - (own > top).select(all, none)
    var x = first
    for j in 1usize..N {
        x = x + (s > limit[j]).select(step[j], none)
    }
    x
}

// The lines of `n` random letters, from the generator's step `start` on, to `out[at..]`. Gives their end.
fn random_lines[comptime N: usize](inout buf: SliceMut[u8], at: usize, seeds: Seeds, t: Letters[N], start: usize, n: usize) -> usize {
    let low = seeds.low + (start % 4usize).wrapping_to_u32()
    var even: Array[Simd[i16, 16], N] = Array.filled(Simd[i16, 16].splat(0i16))
    var odd = even
    for j in 1usize..N {
        even[j] = lane_limit(t.limit[j], low)
        odd[j] = lane_limit(t.limit[j], low + 1u32)
    }
    let first = Simd[i16, 16].splat(t.first.to_i16())
    // The steps that lanes 0, 2, ... of a line take, and the others.
    let swap = start % 2usize == 1usize
    let evens = if swap { seeds.odd.as_slice() } else { seeds.even.as_slice() }
    let odds = if swap { seeds.even.as_slice()[checked 1usize..] } else { seeds.odd.as_slice() }
    var i = start % BLOCK
    var add = ((start / BLOCK) % 12usize).wrapping_to_i32() * seeds.jump % SEEDS
    var o = at
    var left = n
    while left > 0usize {
        // Above this, `seed + add` is too large by `SEEDS`.
        let top = Simd[i16, 16].splat((SEEDS - add - MID - 1).wrapping_to_i16())
        let plus = Simd[i16, 16].splat(add.wrapping_to_i16())
        let m = i / 2usize
        assert(m + 32usize <= evens.len() && m + 32usize <= odds.len() && o < buf.len() && buf.len() - o >= PAD)
        for half in 0usize..2usize {
            let x = pick(evens, m + half * 16usize, plus, top, first, t.step, even)
            let y = pick(odds, m + half * 16usize, plus, top, first, t.step, odd)
            store_pairs(x | y << 8, &buf, o + half * 32usize)
        }
        let line = if left < LINE { left } else { LINE }
        buf[o + line] = 10u8
        o += line + 1usize
        left -= line
        i += LINE
        if i >= BLOCK {
            i -= BLOCK
            add = (add + seeds.jump) % SEEDS
        }
    }
    o
}

// Each lane as two bytes, the low one first.
fn store_pairs(v: Simd[i16, 16], inout to: SliceMut[u8], at: usize) requires at + 32usize <= to.len() {
    var lanes: Array[i16, 16] = Array.filled(0i16)
    v.store(&lanes, 0)
    for k in 0usize..16usize {
        to[at + 2usize * k] = lanes[k].wrapping_to_u8()
        to[at + 2usize * k + 1usize] = (lanes[k] >> 8).wrapping_to_u8()
    }
}

comptime let ALU: Str = "GGCCGGGCGCGGTGGCTCACGCCTGTAATCCCAGCACTTTGGGAGGCCGAGGCGGGCGGATCACCTGAGGTCAGGAGTTCGAGACCAGCCTGGCCAACATGGTGAAACCCCGTCTCTACTAAAAATACAAAAATTAGCCGGGCGTGGTGGCGCGCGCCTGTAATCCCAGCTACTCGGGAGGCTGAGGCAGGAGAATCGCTTGAACCCGGGAGGCGGAGGTTGCAGTGAGCCGAGATCGCGCCACTGCACTCCAGCCTGGGCGACAGAGCGAGACTCCGTCTCAAAAA"

// The lines of `n` letters of `ALU`, again and again, to `out[at..]`. Gives their end.
fn repeat_lines(inout out: SliceMut[u8], at: usize, n: usize) -> usize {
    // Long enough for a block from any letter of the first one.
    var text = Bytes.new()
    for _ in 0usize..3usize {
        text.push_slice(ALU.as_bytes())
    }
    let alu = text.as_slice()
    let period = ALU.byte_len()
    var pos = 0usize
    var o = at
    var left = n
    while left > 0usize {
        assert(pos + PAD <= alu.len() && o < out.len() && out.len() - o >= PAD)
        Simd[u8, 32].load(alu, pos).store(&out, o)
        Simd[u8, 32].load(alu, pos + 32usize).store(&out, o + 32usize)
        let line = if left < LINE { left } else { LINE }
        out[o + line] = 10u8
        o += line + 1usize
        left -= line
        pos += LINE
        if pos >= period {
            pos -= period
        }
    }
    o
}

// `[k]` is the complement of the letters with `k` in their lowest 4 bits: `@` to `O` and `P` to `_`,
// in upper or lower case.
type Complement {
    low: Simd[u8, 32],
    high: Simd[u8, 32],
}

fn complement() -> Complement {
    let from = "ACGTUMRWSYKVHDBN".as_bytes()
    let to = "TGCAAKYWSRMBDHVN".as_bytes()
    assert(from.len() == to.len())
    var t: Array[u8, 64] = Array.filled(0u8)
    for i in 0usize..from.len() {
        let k = (from[i] & 31u8).to_usize()
        // Both halves of a vector have the same table.
        let at = if k < 16usize { k } else { k + 16usize }
        t[at] = to[i]
        t[at + 16usize] = to[i]
    }
    Complement(low: Simd[u8, 32].load(t, 0), high: Simd[u8, 32].load(t, 32))
}

// 32 letters, reversed, and their complements.
fn revcomp_32(v: Simd[u8, 32], t: Complement) -> Simd[u8, 32] {
    let r = v.shuffle(
        31, 30, 29, 28, 27, 26, 25, 24, 23, 22, 21, 20, 19, 18, 17, 16,
        15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0,
    )
    let k = r & Simd[u8, 32].splat(31u8)
    // An index of 128 or more gives 0: in `low` for `k >= 16`, in `high` for the others.
    t.low.table_lookup_16_fast(k + Simd[u8, 32].splat(112u8)) | t.high.table_lookup_16_fast(k - Simd[u8, 32].splat(16u8))
}

// The 64 letters before `text[end]`, reversed and complemented, to `out[at..]`.
fn revcomp_64(text: Slice[u8], end: usize, inout out: SliceMut[u8], at: usize, t: Complement)
    requires end >= 64usize && end <= text.len() && at + 64usize <= out.len()
{
    revcomp_32(Simd[u8, 32].load(text, end - 32usize), t).store(&out, at)
    revcomp_32(Simd[u8, 32].load(text, end - 64usize), t).store(&out, at + 32usize)
}

// Writes the reverse complement of the sequence `text[start..end]`, whose lines have 60 letters.
fn write_revcomp(io: BlockingIo, text: Slice[u8], start: usize, end: usize, t: Complement) {
    if start >= end {
        return
    }
    // The letters in the last line: that many start each line of the output.
    let last = (end - start - 1usize) % ROW
    var part = List[u8].filled(OUT + 2usize * PAD, 0u8)
    var out = part.as_slice_mut()
    var o = 0usize
    // Behind the letters of the text that are left.
    var e = end - 1usize
    loop {
        assert(e >= PAD && e <= text.len() && o + 2usize * PAD <= out.len() && last <= LINE)
        revcomp_64(text, e, &out, o, t)
        let more = e - start >= ROW
        if more && last < LINE {
            assert(e - last - 1usize >= PAD)
            revcomp_64(text, e - last - 1usize, &out, o + last, t)
        }
        let line = if more { LINE } else { last }
        out[o + line] = 10u8
        o += line + 1usize
        if !more {
            break
        }
        e -= ROW
        if o >= OUT {
            io.write_bytes(out.as_slice()[checked ..o])
            o = 0usize
        }
    }
    io.write_bytes(out.as_slice()[checked ..o])
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let n = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(1000usize) } else { 1000usize }
    let fasta_only = args.len() >= 3usize && args[2usize].as_str() == "fasta"

    let t = seeds()
    let iub = letters(
        [97u8, 99u8, 103u8, 116u8, 66u8, 68u8, 72u8, 75u8, 77u8, 78u8, 82u8, 83u8, 86u8, 87u8, 89u8],
        [0.27, 0.39, 0.51, 0.78, 0.80, 0.82, 0.84, 0.86, 0.88, 0.90, 0.92, 0.94, 0.96, 0.98, 1.00],
    )
    let hs = letters([97u8, 99u8, 103u8, 116u8], [0.3029549426680, 0.5009432431601, 0.6984905497467, 1.0000000000000])
    let table = complement()

    // The longest sequence, with room for a block before and behind it.
    let len = n * 5usize
    var text = List[u8].filled(len + len / LINE + 1usize + 2usize * PAD, 0u8)
    var buf = text.as_slice_mut()
    for k in 0usize..3usize {
        let end = match k {
            0usize => repeat_lines(&buf, PAD, n * 2usize),
            1usize => random_lines(&buf, PAD, t, iub, 0usize, n * 3usize),
            _ => random_lines(&buf, PAD, t, hs, n * 3usize, len),
        }
        io.print(match k {
            0usize => ">ONE Homo sapiens alu\n",
            1usize => ">TWO IUB ambiguity codes\n",
            _ => ">THREE Homo sapiens frequency\n",
        })
        if fasta_only {
            io.write_bytes(buf.as_slice()[checked PAD..end])
        } else {
            write_revcomp(io, buf.as_slice(), PAD, end, table)
        }
    }
}
