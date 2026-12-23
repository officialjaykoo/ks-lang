// Scratch stable-sort benchmark (KS `List.sort` / `List.sort_by` / `List.sort_by_key` vs Rust `slice::sort`).
// Usage: stable-sort <u64|f64|pair|pair_key> <random|sorted|reversed|few> [n]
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

fn f64_to_bits(x: f64) -> u64 {
    var v = x
    unsafe {
        ptr_of(&v).cast[u64]().read()
    }
}

fn f64_total_key(x: f64) -> u64 {
    let bits = f64_to_bits(x)
    bits ^ ((0u64 - (bits >> 63u64)) | 0x8000000000000000u64)
}

fn splitmix64(inout state: u64) -> u64 {
    state = state + 0x9E3779B97F4A7C15u64
    var z = state
    z = (z ^ (z >> 30u64)) * 0xBF58476D1CE4E5B9u64
    z = (z ^ (z >> 27u64)) * 0x94D049BB133111EBu64
    z ^ (z >> 31u64)
}

fn gen_key(pattern: i32, i: usize, n: usize, inout rng: u64) -> u64 {
    if pattern == 0i32 {
        splitmix64(&rng)
    } else if pattern == 1i32 || pattern == 4i32 {
        i.to_u64()
    } else if pattern == 2i32 {
        (n - 1usize - i).to_u64()
    } else if pattern == 5i32 {
        let block_len = (n + 15usize) / 16usize
        let blk = i / block_len
        let pos = i % block_len
        (pos * 16usize + (15usize - blk)).to_u64()
    } else {
        splitmix64(&rng) & 15u64
    }
}

fn run_u64(pattern: i32, n: usize) -> (u64, f64) {
    var xs = List[u64].with_capacity(n)
    var rng: u64 = 0x123456789ABCDEF0u64
    for i in 0usize..n {
        xs.push(gen_key(pattern, i, n, &rng))
    }
    if pattern == 4i32 {
        let swaps = n / 100usize
        let nu = n.to_u64()
        for _ in 0usize..swaps {
            let a = (splitmix64(&rng) % nu).to_usize()
            let b = (splitmix64(&rng) % nu).to_usize()
            let tmp = xs[checked a]
            xs[a] = xs[checked b]
            xs[b] = tmp
        }
    }

    let freq = qpc_freq()
    let t0 = qpc_now()
    xs.sort()
    let t1 = qpc_now()
    let ms = (t1 - t0).to_f64() * 1000.0 / freq.to_f64()

    var h: u64 = 0u64
    var prev: u64 = 0u64
    for i in 0usize..n {
        let v = xs[i]
        if i > 0usize {
            assert(prev <= v)
        }
        prev = v
        h = h + v * (i.to_u64() + 1u64)
    }
    (h, ms)
}

fn run_f64(pattern: i32, n: usize) -> (u64, f64) {
    var xs = List[f64].with_capacity(n)
    var rng: u64 = 0x123456789ABCDEF0u64
    for i in 0usize..n {
        let raw = gen_key(pattern, i, n, &rng)
        let mag = (raw & 0x000FFFFFFFFFFFFFu64).to_f64() / 4503599627370496.0
        let v = if (raw >> 63u64) == 1u64 { -mag } else { mag }
        xs.push(v)
    }

    let freq = qpc_freq()
    let t0 = qpc_now()
    xs.sort()
    let t1 = qpc_now()
    let ms = (t1 - t0).to_f64() * 1000.0 / freq.to_f64()

    var h: u64 = 0u64
    var prev_k: u64 = 0u64
    for i in 0usize..n {
        let v = xs[i]
        let tk = f64_total_key(v)
        if i > 0usize {
            assert(prev_k <= tk)
        }
        prev_k = tk
        h = h + f64_to_bits(v) * (i.to_u64() + 1u64)
    }
    (h, ms)
}

fn run_pair(pattern: i32, n: usize, use_by_key: bool) -> (u64, f64) {
    var xs = List[(u64, u32)].with_capacity(n)
    var rng: u64 = 0x123456789ABCDEF0u64
    for i in 0usize..n {
        let k = gen_key(pattern, i, n, &rng)
        xs.push((k, i.wrapping_to_u32()))
    }

    let freq = qpc_freq()
    let t0 = qpc_now()
    if use_by_key {
        xs.sort_by_key(fn(x: (u64, u32)) => x.0)
    } else {
        xs.sort_by(fn(a: (u64, u32), b: (u64, u32)) => a.0 < b.0)
    }
    let t1 = qpc_now()
    let ms = (t1 - t0).to_f64() * 1000.0 / freq.to_f64()

    var h: u64 = 0u64
    var prev_k: u64 = 0u64
    var prev_v: u32 = 0u32
    for i in 0usize..n {
        let item = xs[i]
        if i > 0usize {
            assert(prev_k < item.0 || (prev_k == item.0 && prev_v < item.1))
        }
        prev_k = item.0
        prev_v = item.1
        h = h + (item.0 ^ item.1.to_u64()) * (i.to_u64() + 1u64)
    }
    (h, ms)
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let kind = if args.len() > 1usize { args[1usize].as_str() } else { "u64" }
    let pat_str = if args.len() > 2usize { args[2usize].as_str() } else { "random" }
    let n = if args.len() > 3usize { args[3usize].try_parse_usize().unwrap_or(10000000usize) } else { 10000000usize }
    assert(n > 0usize)

    let pattern = if pat_str == "random" {
        0i32
    } else if pat_str == "sorted" {
        1i32
    } else if pat_str == "reversed" {
        2i32
    } else if pat_str == "few" {
        3i32
    } else if pat_str == "swaps1pct" {
        4i32
    } else if pat_str == "blocks16" {
        5i32
    } else {
        assert(false)
        0i32
    }

    let (checksum, ms) = if kind == "pair" {
        run_pair(pattern, n, false)
    } else if kind == "pair_key" {
        run_pair(pattern, n, true)
    } else if kind == "f64" {
        run_f64(pattern, n)
    } else {
        assert(kind == "u64")
        run_u64(pattern, n)
    }

    io.println(f"{checksum} {ms:.3}".to_string().as_str())
}
