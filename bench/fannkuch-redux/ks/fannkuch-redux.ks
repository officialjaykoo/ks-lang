// fannkuch-redux benchmark in KS-Lang (Stage 1, single-threaded; par for arrives in stage 2)

fn main() {
    let n_i64 = arg_i64(1, 7)
    let n = n_i64.to_usize()

    var perm1: Array[usize, 16] = Array.filled(0)
    var perm: Array[usize, 16] = Array.filled(0)
    var count: Array[usize, 16] = Array.filled(0)

    for i in 0..n {
        perm1[i] = i
    }

    var max_flips = 0
    var checksum = 0
    var r = n
    var sign = 1

    loop {
        while r != 1 {
            count[r - 1] = r
            r -= 1
        }

        if perm1[0] != 0 {
            for i in 0..n {
                perm[i] = perm1[i]
            }
            var flips = 0
            while perm[0] != 0 {
                let k = perm[0]
                let half = (k + 1) / 2
                for i in 0..half {
                    let t = perm[i]
                    perm[i] = perm[k - i]
                    perm[k - i] = t
                }
                flips += 1
            }
            if flips > max_flips {
                max_flips = flips
            }
            if sign == 1 {
                checksum += flips
            } else {
                checksum -= flips
            }
        }

        var done = false
        loop {
            if r == n {
                done = true
                break
            }
            let perm0 = perm1[0]
            for i in 0..r {
                perm1[i] = perm1[i + 1]
            }
            perm1[r] = perm0
            count[r] -= 1
            if count[r] > 0 {
                break
            }
            r += 1
        }
        if done {
            break
        }
        sign = -sign
    }

    print_i64(checksum)
    print_str("Pfannkuchen(")
    print_i64_inline(n_i64)
    print_str(") = ")
    print_i64(max_flips)
}
