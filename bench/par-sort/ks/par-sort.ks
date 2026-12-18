// Parallel sort / histogram in KS-Lang (Stage 2, parallel via `par for`).
// Same algorithm as Rust-safe: 256-bucket top-byte radix histogram + scatter +
// parallel per-bucket `List.sort()`.
// Single-threaded mode: run with KS_THREADS=1 (matches RAYON_NUM_THREADS=1).

fn splitmix64(inout state: u64) -> u64 {
    state = state + 0x9E3779B97F4A7C15u64
    var z = state
    z = z.bit_xor(z.shr(30u64)) * 0xBF58476D1CE4E5B9u64
    z = z.bit_xor(z.shr(27u64)) * 0x94D049BB133111EBu64
    z.bit_xor(z.shr(31u64))
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let n = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(100000usize) } else { 100000usize }
    assert(n > 0usize)

    var keys = List[u64].with_capacity(n)
    var counts: Array[usize, 256] = Array.filled(0usize)
    var rng: u64 = 0x123456789ABCDEF0u64
    for _ in 0..n {
        let k = splitmix64(&rng)
        let b = k.shr(56u64).to_usize()
        counts[b] += 1usize
        keys.push(k)
    }

    var starts: Array[usize, 256] = Array.filled(0usize)
    var cursors: Array[usize, 256] = Array.filled(0usize)
    var acc: usize = 0usize
    for b in 0..256 {
        starts[b] = acc
        cursors[b] = acc
        acc += counts[b]
    }

    var flat = List[u64].with_capacity(n)
    for _ in 0..n {
        flat.push(0u64)
    }
    var flat_m = flat.as_slice_mut()
    let keys_s = keys.as_slice()
    for i in 0..n {
        let k = keys_s[i]
        let b = k.shr(56u64).to_usize()
        let pos = cursors[b]
        flat_m[pos] = k
        cursors[b] = pos + 1usize
    }

    let flat_s = flat.as_slice()
    var non_empty: Array[bool, 256] = Array.filled(false)
    var first_vals: Array[u64, 256] = Array.filled(0u64)
    var last_vals: Array[u64, 256] = Array.filled(0u64)
    var hashes: Array[u64, 256] = Array.filled(0u64)

    par for(grain: 1) b in 0..256 {
        let start = starts[b]
        let len = counts[b]
        if len > 0usize {
            var bucket = List[u64].with_capacity(len)
            for i in 0..len {
                bucket.push(flat_s[start + i])
            }
            bucket.sort()
            let bs = bucket.as_slice()
            var h: u64 = 0u64
            var prev = bs[0usize]
            for i in 0..len {
                let v = bs[i]
                assert(prev <= v)
                prev = v
                let gidx = (start + i).to_u64()
                h = h + v * (gidx + 1u64)
            }
            non_empty[b] = true
            first_vals[b] = bs[0usize]
            last_vals[b] = bs[len - 1usize]
            hashes[b] = h
        }
    }

    var min_v: u64 = 0u64
    var max_v: u64 = 0u64
    var have_any = false
    var checksum: u64 = 0u64
    for b in 0..256 {
        if non_empty[b] {
            if !have_any {
                min_v = first_vals[b]
                have_any = true
            } else {
                assert(max_v <= first_vals[b])
            }
            max_v = last_vals[b]
            checksum = checksum + hashes[b]
        }
    }

    io.println(f"{n} {min_v} {max_v} {checksum}".to_string().as_str())
}
