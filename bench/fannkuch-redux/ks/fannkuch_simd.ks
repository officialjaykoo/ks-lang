// fannkuch-redux edge benchmark in safe KS-Lang: a permutation is 16 bytes of a vector, and a flip is
// a table lookup. Same tasks as `fannkuch_redux.ks`, and all permutations in the same order.
//
// - As in the C program gcc #6 of the Benchmarks Game, the first element stays in a vector (`first`,
//   in all lanes): it looks up the next one and gives the lanes of the flip, without a table in memory.
// - A `Simd[u8, 32]` holds two permutations, and 8 are flipped together until all have a 0 in front.
//   A flip leaves those as they are, so none needs care when it is done.
// - The first 24 permutations of a block are fixed shuffles of its first one (`ahead`).

type Turns {
    // `by[k]` moves lane 0 behind lane `k`.
    by: Array[Simd[u8, 16], 16],
}

fn turns() -> Turns {
    let lane = Simd[u8, 16].from(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15)
    var t = Turns(by: Array.filled(lane))
    for k in 0usize..16usize {
        let last = Simd[u8, 16].splat(k.wrapping_to_u8())
        let up = (lane == last).select(Simd[u8, 16].splat(0u8), lane)
        t.by[k] = (lane < last).select(lane + Simd[u8, 16].splat(1u8), up)
    }
    t
}

fn pair(a: Simd[u8, 16], b: Simd[u8, 16]) -> Simd[u8, 32] {
    var both: Array[u8, 32] = Array.filled(0u8)
    a.store(&both, 0)
    b.store(&both, 16)
    Simd[u8, 32].load(both, 0)
}

fn combine_res(a: (i64, i64), b: (i64, i64)) -> (i64, i64) {
    (a.0 + b.0, if a.1 > b.1 { a.1 } else { b.1 })
}

// One permutation at a time, for `n` from 3 to 5, where a task has less than 24.
fn fannkuch_small(n: usize) -> (i64, i64) requires n > 0usize && n < 16usize {
    let turn = turns()
    let lane = Simd[u8, 16].from(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15)
    let zero = Simd[u8, 16].splat(0u8)
    var perm = lane
    var count: Array[u8, 16] = Array.filled(0u8)
    var checksum: i64 = 0
    var max_flips: i64 = 0
    while count[n] == 0u8 {
        var p = perm
        var flips: i64 = 0
        while p.get(0) > 0u8 {
            let first = p.table_lookup_16(zero)
            p = p.table_lookup_16((lane <= first).select(first - lane, lane))
            flips += 1
        }
        checksum += if count[1usize] == 0u8 { flips } else { 0 - flips }
        max_flips = if flips > max_flips { flips } else { max_flips }
        for layer in 1usize..16usize {
            perm = perm.table_lookup_16(turn.by[layer])
            count[layer] += 1u8
            if count[layer] <= layer.wrapping_to_u8() {
                break
            }
            count[layer] = 0u8
        }
    }
    (checksum, max_flips)
}

fn fannkuchredux(n: usize) -> (i64, i64) {
    assert(n <= 16usize)
    if n <= 1usize {
        return (0, 0)
    }
    if n == 2usize {
        return (-1, 1)
    }
    if n < 6usize {
        return fannkuch_small(n)
    }

    let turn = turns()
    let start = turn.by[0usize]
    let inner_n = n - 1usize
    var starts = List[Simd[u8, 16]].with_capacity(n * inner_n)
    var outer = start
    for _ in 0usize..n {
        var inner = outer
        for _ in 0usize..inner_n {
            starts.push(inner)
            inner = inner.table_lookup_16(turn.by[n - 2usize])
        }
        outer = outer.table_lookup_16(turn.by[n - 1usize])
    }

    // `ahead[g][i]` has the lanes of the permutations `8 * g + 2 * i` and the next one.
    var ahead: Array[Array[Simd[u8, 32], 4], 3] = Array.filled(Array.filled(pair(start, start)))
    var at = start
    for g in 0usize..3usize {
        for i in 0usize..4usize {
            let next = at.table_lookup_16(turn.by[1usize])
            ahead[g][i] = pair(at, next)
            at = next.table_lookup_16(turn.by[1usize]).table_lookup_16(turn.by[2usize])
            if (g * 4usize + i) % 3usize == 2usize {
                at = at.table_lookup_16(turn.by[3usize])
            }
        }
    }

    par for (grain: 1) task in 0usize..starts.len() reduce(combine_res: (0, 0)) {
        let zero = Simd[u8, 32].splat(0u8)
        let minus_one = Simd[u8, 32].splat(255u8)
        let lane = Simd[u8, 32].from(
            0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
        )
        let inner_rot = (task % inner_n).wrapping_to_u8()
        var base = starts[task]
        var count: Array[u8, 16] = Array.filled(0u8)
        count[n - 2usize] = inner_rot
        var checksum: i64 = 0
        var most = zero
        while count[n - 2usize] == inner_rot {
            let bases = pair(base, base)
            for g in 0usize..3usize {
                var perm: Array[Simd[u8, 32], 4] = Array.filled(zero)
                var first: Array[Simd[u8, 32], 4] = Array.filled(zero)
                // The rounds in which a permutation was done already, negative.
                var idle: Array[Simd[u8, 32], 4] = Array.filled(zero)
                for i in 0usize..4usize {
                    perm[i] = bases.table_lookup_16(ahead[g][i])
                    first[i] = perm[i].table_lookup_16(zero)
                }
                var rounds = zero
                while ((first[0usize] | first[1usize] | first[2usize] | first[3usize]) != zero).any() {
                    // Two flips for one test of the end.
                    for _ in 0usize..2usize {
                        rounds = rounds - minus_one
                        for i in 0usize..4usize {
                            idle[i] = idle[i] + (first[i] == zero).select(minus_one, zero)
                            // Lanes behind `first` stay. For them `first - lane` is above 240, which looks up 0.
                            let stay = (lane <= first[i]).select(zero, perm[i])
                            let flipped = perm[i].table_lookup_16_fast(first[i] - lane)
                            first[i] = perm[i].table_lookup_16_fast(first[i])
                            perm[i] = flipped | stay
                        }
                    }
                }
                for i in 0usize..4usize {
                    let flips = rounds + idle[i]
                    checksum += flips.get(0).to_i64() - flips.get(16).to_i64()
                    most = most.max(flips)
                }
            }
            for layer in 4usize..16usize {
                base = base.table_lookup_16(turn.by[layer])
                count[layer] += 1u8
                if count[layer] <= layer.wrapping_to_u8() {
                    break
                }
                count[layer] = 0u8
            }
        }
        (checksum, most.reduce_max().to_i64())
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
