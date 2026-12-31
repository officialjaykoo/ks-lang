// Parallel sort / histogram in KS-Lang (Stage 2, parallel via `par for` + `split_at_offsets_mut`).
// Same algorithm as Rust-safe: 256-bucket top-byte radix histogram + scatter +
// in-place parallel per-bucket `SliceMut.sort_unstable()` with zero per-bucket copy.
// Single-threaded mode: run with KS_THREADS=1 (matches RAYON_NUM_THREADS=1).

fn splitmix64(inout state: u64) -> u64 {
    state = state.wrapping_add(0x9E3779B97F4A7C15u64)
    var z = state
    z = z.bit_xor(z.shr(30u64)).wrapping_mul(0xBF58476D1CE4E5B9u64)
    z = z.bit_xor(z.shr(27u64)).wrapping_mul(0x94D049BB133111EBu64)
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

    var offsets: Array[usize, 257] = Array.filled(0usize)
    var cursors: Array[usize, 256] = Array.filled(0usize)
    var acc: usize = 0usize
    for b in 0..256 {
        offsets[b] = acc
        cursors[b] = acc
        acc += counts[b]
    }
    offsets[256] = acc

    var flat = List[u64].filled(n, 0u64)
    var flat_m = flat.as_slice_mut()
    let keys_s = keys.as_slice()
    for i in 0..n {
        let k = keys_s[i]
        let b = k.shr(56u64).to_usize()
        let pos = cursors[b]
        flat_m[checked pos] = k
        cursors[b] = pos + 1usize
    }

    var non_empty: Array[bool, 256] = Array.filled(false)
    var first_vals: Array[u64, 256] = Array.filled(0u64)
    var last_vals: Array[u64, 256] = Array.filled(0u64)
    var hashes: Array[u64, 256] = Array.filled(0u64)

    par for(grain: 1) (b, bucket) in flat.split_at_offsets_mut(offsets) {
        let len = bucket.len()
        if len > 0usize {
            bucket.sort_unstable()
            let start = offsets[b]
            var h: u64 = 0u64
            var prev = bucket[0usize]
            for i in 0..len {
                let v = bucket[i]
                assert(prev <= v)
                prev = v
                let gidx = (start + i).to_u64()
                h = h.wrapping_add(v.wrapping_mul(gidx.wrapping_add(1u64)))
            }
            non_empty[b] = true
            first_vals[b] = bucket[0usize]
            last_vals[b] = bucket[len - 1usize]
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
            checksum = checksum.wrapping_add(hashes[b])
        }
    }

    io.println(f"{n} {min_v} {max_v} {checksum}".to_string().as_str())
}
