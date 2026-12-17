// Idiomatic safe Rust version of fannkuch-redux (no unsafe, no intrinsics).

use rayon::prelude::*;
use std::cmp::max;

#[inline]
fn advance_array(perm: &mut [u8; 16], count: &mut [u8; 16]) {
    for layer in 1..16 {
        perm[..=layer].rotate_left(1);
        count[layer] += 1;
        if count[layer] <= layer as u8 {
            break;
        }
        count[layer] = 0;
    }
}

fn fannkuchredux(n: usize) -> (i32, i32) {
    assert!(n <= 16);
    if n <= 1 {
        return (0, 0);
    }
    if n == 2 {
        return (-1, 1);
    }

    let mut base = [0u8; 16];
    for i in 0..16 {
        base[i] = i as u8;
    }

    let mut top_perms = Vec::with_capacity(n);
    let mut current = base;
    top_perms.push(current);
    for _ in 1..n {
        current[..n].rotate_left(1);
        top_perms.push(current);
    }

    (0..n)
        .into_par_iter()
        .map(|outer_rot| {
            let mut outer_perm = top_perms[outer_rot];
            let mut outer_count = [0u8; 16];
            outer_count[n - 1] = outer_rot as u8;

            let mut sub_perms = Vec::with_capacity(n - 1);
            sub_perms.push(outer_perm);
            for _ in 1..(n - 1) {
                outer_perm[..(n - 1)].rotate_left(1);
                sub_perms.push(outer_perm);
            }

            (0..(n - 1))
                .into_par_iter()
                .map(|inner_rot| {
                    let mut perm = sub_perms[inner_rot];
                    let mut count = outer_count;
                    count[n - 2] = inner_rot as u8;

                    let mut checksum = 0;
                    let mut max_flips = 0;
                    while count[n - 2] == inner_rot as u8 {
                        if perm[0] > 0 {
                            let mut tmp = perm;
                            let mut flips = 0;
                            while tmp[0] > 0 {
                                let k = tmp[0] as usize;
                                tmp[..=k].reverse();
                                flips += 1;
                            }
                            if count[1] & 1 == 0 {
                                checksum += flips;
                            } else {
                                checksum -= flips;
                            }
                            max_flips = max(max_flips, flips);
                        }
                        advance_array(&mut perm, &mut count);
                    }
                    (checksum, max_flips)
                })
                .reduce(|| (0, 0), |(c1, m1), (c2, m2)| (c1 + c2, max(m1, m2)))
        })
        .reduce(|| (0, 0), |(c1, m1), (c2, m2)| (c1 + c2, max(m1, m2)))
}

fn main() {
    let n: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(7);
    let (checksum, max_flips) = fannkuchredux(n);
    println!("{}\nPfannkuchen({}) = {}", checksum, n, max_flips);
}
