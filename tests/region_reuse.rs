//! The memory of a `region` in a loop stays from round to round: how often it is allocated, that it
//! is freed on every way out of the loop, and that nothing sees the memory of an earlier round.

use std::process::{Command, Output};

fn pado(name: &str, args: &[&str], src: &str) -> Output {
    let dir = std::env::temp_dir().join(format!("pado_region_reuse_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("main.pa");
    std::fs::write(&file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).args(args).arg(&file).current_dir(&dir).output().expect("run pado");
    let _ = std::fs::remove_dir_all(&dir);
    out
}

/// Runs the program, whose asserts count allocations.
fn passes(name: &str, src: &str) {
    let out = pado(name, &["run", "--count-allocs"], src);
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    assert!(out.status.success(), "{name}:\n{}\n{}", text(&out.stdout), text(&out.stderr));
    assert_eq!(text(&out.stdout).trim(), "ok", "{name}");
}

fn escapes(name: &str, src: &str) {
    let out = pado(name, &["check"], src);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && stderr.contains("E0035"), "{name}: expected E0035, got:\n{stderr}");
}

/// `fill` puts `n` numbers that depend on `seed` into the region, one by one, and adds them up.
const FILL: &str = r#"
use std.mem.Region
use std.mem.RegionId
fn fill(inout r: Region, n: i64, seed: i64) -> i64 {
    var head = RegionId[Link].invalid()
    for i in 0..n {
        head = r.alloc_id(Link(next: head, val: seed + i))
    }
    var sum: i64 = 0
    while head.is_valid() {
        let l = r.get(head)
        sum += l.val
        head = l.next
    }
    sum
}

fn expected(n: i64, seed: i64) -> i64 {
    n * seed + n * (n - 1) / 2
}

@derive(Clone)
type Link {
    next: RegionId[Link],
    val: i64,
}

fn live() -> i64 {
    alloc_count().wrapping_to_i64() - dealloc_count().wrapping_to_i64()
}
"#;

fn with_fill(src: &str) -> String {
    format!("{FILL}{src}")
}

#[test]
fn a_loop_allocates_once_and_frees_at_its_end() {
    passes(
        "end",
        &with_fill(
            r#"
fn main() {
    let a = alloc_count()
    let l = live()
    for i in 0..1000 {
        let sum = region r {
            assert(r.chunk_count() == 0usize)
            assert(r.bytes_used() == 0usize)
            let s = fill(&r, 100, i)
            assert(r.bytes_used() >= 1600usize)
            s
        }
        assert(sum == expected(100, i))
    }
    // 512, 1024 and 2048 bytes and the list of chunks in the first round, 4096 in the second.
    assert(alloc_count() - a <= 5usize)
    assert(live() == l)

    // A `while`, and rounds that do not open the region.
    var n: i64 = 0
    let b = alloc_count()
    while n < 300 {
        n += 1
        if n % 3 == 0 {
            continue
        }
        region r {
            assert(fill(&r, 5, n) == expected(5, n))
        }
    }
    assert(alloc_count() - b == 1usize)
    assert(live() == l)

    // No round at all.
    let c = alloc_count()
    for i in 5..n - 298 {
        region r {
            assert(fill(&r, 5, i) == expected(5, i))
        }
    }
    assert(alloc_count() == c)
    BlockingIo.new().println("ok")
}
"#,
        ),
    );
}

#[test]
fn every_way_out_of_the_loop_frees() {
    passes(
        "exits",
        &with_fill(
            r#"
fn leaves(how: i64, at: i64) -> i64 {
    var total: i64 = 0
    for i in 0..100 {
        if how == 1 && i == at { break }
        if how == 2 && i == at { return total }
        region r {
            total += fill(&r, 50, i) - expected(50, i) + 1
            if how == 3 && i == at { break }
            if how == 4 && i == at { return total }
            if how == 5 && i % 2 == 0 { continue }
            total += 1
        }
        if how == 6 && i == at { break }
        if how == 7 && i == at { return total }
    }
    total
}

fn step(i: i64, at: i64) -> Result[i64, i64] {
    if i == at { return Err(i) }
    Ok(1)
}

fn tries(at: i64, inside: bool) -> Result[i64, i64] {
    var total: i64 = 0
    for i in 0..100 {
        if !inside { total += step(i, at)? }
        region r {
            total += fill(&r, 50, i) - expected(50, i)
            if inside { total += step(i, at)? }
        }
    }
    Ok(total)
}

fn endless(at: i64) -> i64 {
    var i: i64 = 0
    loop {
        i += 1
        let found = region r {
            let sum = fill(&r, 40, i)
            if i == at { return sum }
            sum
        }
        assert(found == expected(40, i))
    }
}

fn deferred() -> i64 {
    var total: i64 = 0
    for i in 0..50 {
        region r {
            defer { total += fill(&r, 30, i) - expected(30, i) + 1 }
            if i == 40 { break }
        }
    }
    total
}

fn main() {
    let l = live()
    let ends: Array[i64, 8] = [200, 20, 20, 21, 21, 150, 22, 22]
    for how in 0usize..8usize {
        let a = alloc_count()
        assert(leaves(how.wrapping_to_i64(), 10) == ends[how])
        assert(alloc_count() - a <= 4usize)
        assert(live() == l)
        let _ = leaves(how.wrapping_to_i64(), 0)
        assert(live() == l)
    }
    for i in 0..2 {
        for at in 0..3 {
            match tries(at * 60, i == 0) {
                Ok(n) => { assert(at == 2 && n == 100) },
                Err(n) => { assert(n == at * 60) },
            }
            assert(live() == l)
        }
    }
    assert(endless(33) == expected(40, 33))
    assert(live() == l)
    assert(deferred() == 41)
    assert(live() == l)
    BlockingIo.new().println("ok")
}
"#,
        ),
    );
}

#[test]
fn nested_loops_and_regions() {
    passes(
        "nested",
        &with_fill(
            r#"
fn main() {
    let l = live()
    let a = alloc_count()
    var rounds: i64 = 0
    for i in 0..40 {
        for j in 0..40 {
            region r {
                assert(fill(&r, 20, i * j) == expected(20, i * j))
                rounds += 1
            }
        }
    }
    // One region for both loops.
    assert(alloc_count() - a == 1usize)
    assert(live() == l)

    let b = alloc_count()
    for i in 0..50 {
        region outer {
            let first = outer.alloc_slice(10usize, i)
            for j in 0..50 {
                region inner {
                    let second = inner.alloc_slice(10usize, j)
                    assert(fill(&inner, 5, j) == expected(5, j))
                    assert(second[checked 9] == j && first[checked 9] == i)
                }
                let third = outer.alloc_slice(1usize, j)
                assert(third[checked 0] == j && first[checked 9] == i)
            }
        }
    }
    assert(alloc_count() - b <= 5usize)
    assert(live() == l)

    // Two loops, one after the other, with the same name.
    let c = alloc_count()
    for i in 0..9 { region r { rounds += fill(&r, 3, i) - expected(3, i) } }
    for i in 0..9 { region r { rounds += fill(&r, 3, i) - expected(3, i) } }
    assert(alloc_count() - c == 2usize)
    assert(live() == l && rounds == 1600)
    BlockingIo.new().println("ok")
}
"#,
        ),
    );
}

#[test]
fn one_big_round_does_not_hold_its_memory() {
    passes(
        "big",
        &with_fill(
            r#"
fn main() {
    let l = live()
    for i in 0..100 {
        let before = dealloc_count()
        region r {
            if i == 10 {
                let big = r.alloc_slice(4000000usize, i)
                assert(big[checked 3999999] == i)
            } else {
                assert(fill(&r, 10, i) == expected(10, i))
            }
        }
        // The first small round after it gives the big chunk back.
        if i == 11 { assert(dealloc_count() - before == 1usize) }
        if i > 12 { assert(dealloc_count() == before) }
        assert(live() - l <= 2)
    }
    assert(live() == l)

    // Rounds that all need much keep it.
    let a = alloc_count()
    for i in 0..100 {
        region r {
            let big = r.alloc_slice(100000usize, i)
            assert(big[checked 99999] == i)
        }
    }
    assert(alloc_count() - a == 1usize)
    assert(live() == l)
    BlockingIo.new().println("ok")
}
"#,
        ),
    );
}

#[test]
fn alignment_holds_in_kept_memory() {
    passes(
        "align",
        r#"
@align(64)
type Wide { lanes: Array[f64, 8] }

fn main() {
    let l = alloc_count() - dealloc_count()
    for i in 0..200 {
        region r {
            let small = r.alloc(i)
            var pad = r.alloc_slice((i % 7).wrapping_to_usize() + 1, 1u8)
            pad[checked 0] = 2u8
            if i % 3 == 0 {
                let w = r.alloc(Wide(lanes: [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]))
                assert(w.as_ptr().addr() % 64usize == 0usize)
                assert(w.with_ref(fn(v) { v.lanes[7] }) == 8.0)
            }
            let after = r.alloc(i)
            assert(after.as_ptr().addr() % 8usize == 0usize)
            assert(small.value() == i && after.value() == i)
        }
    }
    assert(alloc_count() - dealloc_count() == l)
    BlockingIo.new().println("ok")
}
"#,
    );
}

#[test]
fn recursion_does_not_hold_memory_at_each_level() {
    passes(
        "recursion",
        &with_fill(
            r#"
// Closed while it calls itself: every level would keep a chunk.
fn down(depth: i64, most: i64) -> i64 {
    var m = most
    for i in 0..2 {
        region r {
            assert(fill(&r, 10, i) == expected(10, i))
        }
        if live() > m { m = live() }
        if depth > 0 { m = around(depth, m) }
    }
    m
}

fn around(depth: i64, most: i64) -> i64 {
    down(depth - 1, most)
}

// Open while it calls itself, which held memory before too.
fn open(depth: i64) -> i64 {
    var sum: i64 = 0
    for i in 0..3 {
        region r {
            sum += fill(&r, 10, i) - expected(10, i) + 1
            if depth > 0 { sum += open(depth - 1) }
        }
    }
    sum
}

fn main() {
    let l = live()
    assert(down(6, 0) == l)
    assert(live() == l)
    let a = alloc_count()
    assert(open(3) == 3 + 9 + 27 + 81)
    // One for each call, not one for each round.
    assert(alloc_count() - a == 40usize)
    assert(live() == l)
    BlockingIo.new().println("ok")
}
"#,
        ),
    );
}

#[test]
fn par_for_and_closures() {
    passes(
        "par",
        &with_fill(
            r#"
fn main() {
    let l = live()
    let wrong = par for i in 0..20000 reduce(+: 0) {
        region r {
            fill(&r, 20, i) - expected(20, i)
        }
    }
    assert(wrong == 0 && live() == l)

    // A loop in each step.
    let more = par for i in 0..64 reduce(+: 0) {
        var bad: i64 = 0
        for j in 0..200 {
            region r {
                let xs = r.alloc_slice(16usize, i * j)
                bad += fill(&r, 20, j) - expected(20, j) + xs[checked 15] - i * j
            }
        }
        bad
    }
    assert(more == 0 && live() == l)

    // A closure that opens a region in a loop, and one that uses the region around it.
    let total = fn(n: i64) -> i64 {
        var sum: i64 = 0
        for i in 0..n {
            region r {
                sum += fill(&r, 10, i) - expected(10, i) + 1
            }
        }
        sum
    }
    let a = alloc_count()
    assert(total(500) == 500)
    assert(alloc_count() - a == 1usize)
    for i in 0..100 {
        region r {
            var xs = r.alloc_slice(8usize, i)
            let get = fn(k: usize) -> i64 { xs[checked k] }
            assert(get(7usize) == i)
        }
    }
    assert(live() == l)
    BlockingIo.new().println("ok")
}
"#,
        ),
    );
}

#[test]
fn an_index_that_a_copy_of_the_loop_proves() {
    passes(
        "nest",
        r#"
fn blur(xs: List[f64], n: usize) -> f64 {
    var sum = 0.0
    for y in 0usize..n {
        region r {
            var row = r.alloc_slice(n, 0.0)
            for x in 0usize..n {
                row[checked x] = xs[checked y * n + x]
            }
            for x in 0usize..n { sum += row[checked x] }
        }
    }
    sum
}

fn main() {
    let xs = List[f64].filled(400usize, 0.5)
    let l = alloc_count() - dealloc_count()
    let a = alloc_count()
    assert(blur(xs, 20usize) == 200.0)
    assert(alloc_count() - a == 1usize)
    assert(alloc_count() - dealloc_count() == l)
    BlockingIo.new().println("ok")
}
"#,
    );
}

#[test]
fn nothing_keeps_a_value_for_the_next_round() {
    for (name, body) in [
        ("id", "var last = RegionId[i64].invalid()\n    for i in 0..3 { region r { if last.is_valid() { let _ = r.get(last) }\n last = r.alloc_id(i) } }"),
        ("slice", "let base = [1i64, 2]\n    var last = base[0..2]\n    for i in 0..3 { region r { let s = r.alloc_slice(4usize, i)\n last = s.as_slice() } }"),
        ("ptr", "var x: i64 = 0\n    var p = ptr_of(&x)\n    for i in 0..3 { region r { let b = r.alloc(i)\n p = b.as_ptr() } }"),
        ("list", "var all = List[RegionId[i64]].new()\n    for i in 0..3 { region r { all.push(r.alloc_id(i)) } }"),
        (
            "closure",
            "var last = RegionId[i64].invalid()\n    for i in 0..3 { region r { let id = r.alloc_id(i)\n let keep = fn[&last]() { last = id }\n keep() } }",
        ),
        ("same_round", "for i in 0..3 { let id = region r { r.alloc_id(i) }\n assert(id.is_valid()) }"),
        ("break_out", "var last = RegionId[i64].invalid()\n    loop { region r { last = r.alloc_id(1)\n break } }\n    assert(last.is_valid())"),
    ] {
        escapes(name, &format!("use std.mem.RegionId\nfn main() {{\n    {body}\n}}\n"));
    }
}
