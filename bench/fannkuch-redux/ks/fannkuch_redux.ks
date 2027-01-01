// fannkuch-redux benchmark in KS-Lang (Stage 2, parallel via `par for` + `reduce`).
// Same algorithm as Rust-safe: 2-level rotation partition across n*(n-1) tasks, Array[u8, 16].
// Single-threaded mode: run with KS_THREADS=1 (matches RAYON_NUM_THREADS=1).

fn rotate_left(inout a: Array[u8, 16], len: usize) requires len > 0usize && len <= 16usize {
    let first = a[0usize]
    var i: usize = 0usize
    while i + 1usize < len {
        a[i] = a[i + 1usize]
        i += 1usize
    }
    a[len - 1usize] = first
}

fn reverse_prefix(inout a: Array[u8, 16], k: usize) requires k < 16usize {
    var lo: usize = 0usize
    var hi: usize = k
    while lo < hi {
        let t = a[lo]
        a[lo] = a[hi]
        a[hi] = t
        lo += 1usize
        hi -= 1usize
    }
}

fn advance_array(inout perm: Array[u8, 16], inout count: Array[u8, 16]) {
    for layer in 1..16 {
        rotate_left(&perm, layer + 1usize)
        count[layer] += 1u8
        if count[layer] <= layer.wrapping_to_u8() {
            break
        }
        count[layer] = 0u8
    }
}

fn combine_res(a: (i64, i64), b: (i64, i64)) -> (i64, i64) {
    let m = if a.1 > b.1 { a.1 } else { b.1 }
    (a.0 + b.0, m)
}

fn fannkuchredux(n: usize) -> (i64, i64) {
    assert(n <= 16usize)
    if n <= 1usize {
        return (0, 0)
    }
    if n == 2usize {
        return (-1, 1)
    }

    var base: Array[u8, 16] = Array.filled(0u8)
    for i in 0..16 {
        base[i] = i.wrapping_to_u8()
    }

    var top_perms = List[Array[u8, 16]].with_capacity(n)
    var current = base
    top_perms.push(current.clone())
    for _ in 1..n {
        rotate_left(&current, n)
        top_perms.push(current.clone())
    }

    let inner_n = n - 1usize
    let total_tasks = n * inner_n
    var sub_perms = List[Array[u8, 16]].with_capacity(total_tasks)
    for outer_rot in 0..n {
        var outer_perm = top_perms[outer_rot]
        sub_perms.push(outer_perm.clone())
        for _ in 0..inner_n - 1usize {
            rotate_left(&outer_perm, inner_n)
            sub_perms.push(outer_perm.clone())
        }
    }

    par for (grain: 1) task_idx in 0..total_tasks reduce(combine_res: (0, 0)) {
        let outer_rot = task_idx / inner_n
        let inner_rot = task_idx % inner_n
        // Without this check the loop below is 6% slower, cause unknown. Counting from 0 above keeps the
        // length unproven, so the check stays. Revisit in the fastest-impl stage.
        var perm = sub_perms[checked task_idx]
        var count: Array[u8, 16] = Array.filled(0u8)
        count[n - 1usize] = outer_rot.wrapping_to_u8()
        count[n - 2usize] = inner_rot.wrapping_to_u8()
        let target_inner = inner_rot.wrapping_to_u8()

        var checksum: i64 = 0
        var max_flips: i64 = 0
        while count[n - 2usize] == target_inner {
            if perm[0usize] > 0u8 {
                var tmp = perm
                var flips: i64 = 0
                while tmp[0usize] > 0u8 {
                    let k = tmp[0usize].to_usize()
                    reverse_prefix(&tmp, checked k)
                    flips += 1
                }
                if count[1usize].bit_and(1u8) == 0u8 {
                    checksum += flips
                } else {
                    checksum -= flips
                }
                if flips > max_flips {
                    max_flips = flips
                }
            }
            advance_array(&perm, &count)
        }
        (checksum, max_flips)
    }
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let n = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(7usize) } else { 7usize }
    let (checksum, max_flips) = fannkuchredux(n)
    io.println(f"{checksum}".to_string().as_str())
    io.println(f"Pfannkuchen({n}) = {max_flips}".to_string().as_str())
}
