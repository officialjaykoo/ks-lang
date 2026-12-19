// Scratch @soa List sort benchmark: KS `@soa List[Wide].sort_by_key` vs Rust `Vec<Wide>::sort_by_key`.
// Struct: one `u64` key plus 8 `f64` fields (72 bytes). Default n = 2,000,000, random keys.
// Prints: `<checksum> <sort_ms>` where `<sort_ms>` times ONLY the sort call (not generation).

extern "C" fn QueryPerformanceCounter(out: *i64) -> i32
extern "C" fn QueryPerformanceFrequency(out: *i64) -> i32

fn qpc_now() -> i64 {
    var t: i64 = 0
    unsafe {
        let _ = QueryPerformanceCounter(ptr_of(&t))
    }
    t
}

fn qpc_freq() -> i64 {
    var f: i64 = 1
    unsafe {
        let _ = QueryPerformanceFrequency(ptr_of(&f))
    }
    f
}

fn splitmix64(inout state: u64) -> u64 {
    state = state + 0x9E3779B97F4A7C15u64
    var z = state
    z = (z ^ (z >> 30u64)) * 0xBF58476D1CE4E5B9u64
    z = (z ^ (z >> 27u64)) * 0x94D049BB133111EBu64
    z ^ (z >> 31u64)
}

@soa
type Wide {
    key: u64,
    f0: f64,
    f1: f64,
    f2: f64,
    f3: f64,
    f4: f64,
    f5: f64,
    f6: f64,
    f7: f64,
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let n = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(2000000usize) } else { 2000000usize }
    assert(n > 0usize)

    var xs = List[Wide].with_capacity(n)
    var rng: u64 = 0x123456789ABCDEF0u64
    for i in 0usize..n {
        let k = splitmix64(&rng)
        let b = (i % 1024usize).to_f64()
        xs.push(Wide(
            key: k,
            f0: b,
            f1: b + 1.0,
            f2: b + 2.0,
            f3: b + 3.0,
            f4: b + 4.0,
            f5: b + 5.0,
            f6: b + 6.0,
            f7: b + 7.0,
        ))
    }

    let freq = qpc_freq()
    let t0 = qpc_now()
    xs.sort_by_key(fn(w) => w.key)
    let t1 = qpc_now()
    let ms = (t1 - t0).to_f64() * 1000.0 / freq.to_f64()

    var h: u64 = 0u64
    var prev_k: u64 = 0u64
    for i in 0usize..n {
        let k = xs[i].key
        if i > 0usize {
            assert(prev_k <= k)
        }
        prev_k = k
        let fsum = (xs[i].f0 + xs[i].f7).truncated_to_u64()
        h = h + (k ^ fsum) * (i.to_u64() + 1u64)
    }

    io.println(f"{h} {ms:.3}".to_string().as_str())
}
