//! Regression tests for Chunk 3 code review:
//! containers (`List`, `Map`, `Set`, `String`, `Str`, iterators) and `sort`.

use std::path::PathBuf;
use std::process::Command;

fn compile_binary(tag: &str, src: &str, extra_args: &[&str]) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("pado_rev_cs_{tag}"));
    std::fs::create_dir_all(&dir).unwrap();
    let pado_file = dir.join(format!("{tag}.pa"));
    let exe_file = dir.join(if cfg!(windows) {
        format!("{tag}.exe")
    } else {
        tag.to_string()
    });
    let _ = std::fs::remove_file(&exe_file);
    std::fs::write(&pado_file, src).unwrap();

    let mut args = vec![
        "build",
        pado_file.to_str().unwrap(),
        "-o",
        exe_file.to_str().unwrap(),
    ];
    args.extend_from_slice(extra_args);

    let out = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(&args)
        .output()
        .expect("run pado build");
    assert!(
        out.status.success(),
        "pado build failed for {tag}:\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    exe_file
}

fn run_ok(tag: &str, src: &str, extra_args: &[&str]) {
    let exe = compile_binary(tag, src, extra_args);
    let out = Command::new(&exe).output().expect("run binary");
    assert!(
        out.status.success(),
        "{tag} failed with {:?}\nstdout:\n{}\nstderr:\n{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn run_expect_abort(tag: &str, src: &str) {
    let exe = compile_binary(tag, src, &[]);
    let out = Command::new(&exe).output().expect("run binary");
    assert!(
        !out.status.success(),
        "expected `{tag}` to abort, but it exited with {:?}\nstdout:\n{}",
        out.status,
        String::from_utf8_lossy(&out.stdout)
    );
}

#[test]
fn set_union_intersection_difference_with_tombstones() {
    // Deterministically place a key in a tombstone slot AFTER an empty slot in the same
    // 16-byte SIMD group:
    //   1. insert (id: 1, h: 5) -> slot 5
    //   2. remove (id: 1, h: 5) -> slot 5 becomes tombstone (0x7F), slots 0..4 stay EMPTY (0x00)
    //   3. insert (id: 2, h: 0) -> SIMD group probe reuses tombstone at slot 5 while slot 0..4 are EMPTY
    // Previously `__raw_table_contains` used scalar linear probing and stopped at slot 0 (EMPTY),
    // breaking `Set.union`, `Set.intersection`, and `Set.difference`.
    let src = r#"
type HashKey {
    id: i64,
    h: u64,
}

impl Hash for HashKey {
    fn hash(self) -> u64 {
        self.h
    }
}

impl Eq for HashKey {
    fn eq(self, rhs: HashKey) -> bool {
        self.id == rhs.id
    }
}

impl Clone for HashKey {
    fn clone(self) -> HashKey {
        HashKey(id: self.id, h: self.h)
    }
}

fn main() {
    var a = Set[HashKey].with_capacity(8usize)
    let k1 = HashKey(id: 1, h: 5u64)
    let k2 = HashKey(id: 2, h: 0u64)
    assert(a.insert(k1.clone()))
    assert(a.remove(k1))
    assert(a.insert(k2.clone()))
    assert(a.contains(k2))

    var b = Set[HashKey].with_capacity(8usize)
    assert(b.insert(k2.clone()))

    // union(a, b) must NOT duplicate k2
    var u_cnt: usize = 0usize
    for _ in a.union(b) {
        u_cnt += 1usize
    }
    assert(u_cnt == 1usize)

    // intersection(b, a) probes `a` via `__raw_table_contains` and must find k2
    var i_cnt: usize = 0usize
    for x in b.intersection(a) {
        assert(x.id == 2)
        i_cnt += 1usize
    }
    assert(i_cnt == 1usize)

    // difference(b, a) probes `a` via `__raw_table_contains` and must exclude k2
    var d_cnt: usize = 0usize
    for _ in b.difference(a) {
        d_cnt += 1usize
    }
    assert(d_cnt == 0usize)
}
"#;
    run_ok("set_tombstone_ops", src, &[]);
}

#[test]
fn map_into_iter_drop_balanced_with_count_allocs() {
    let src = r#"
fn run_maps() {
    var m1 = Map[String, String].new()
    for i in 0..20 {
        let _ = m1.insert(f"key_{i}".to_string(), f"val_{i}".to_string())
    }
    var seen: usize = 0usize
    for (k, v) in m1.into_iter() {
        assert(!k.is_empty())
        assert(!v.is_empty())
        seen += 1usize
        if seen == 5usize {
            break
        }
    }
    assert(seen == 5usize)

    var m2 = Map[String, String].new()
    for i in 0..10 {
        let _ = m2.insert(f"k_{i}".to_string(), f"v_{i}".to_string())
    }
    var all: usize = 0usize
    for (k, _) in m2.into_iter() {
        assert(!k.is_empty())
        all += 1usize
    }
    assert(all == 10usize)
}

fn main() {
    let a0 = alloc_count()
    let d0 = dealloc_count()
    run_maps()
    assert(alloc_count() - a0 > 0usize)
    assert(alloc_count() - a0 == dealloc_count() - d0)
}
"#;
    run_ok("map_into_iter_drop", src, &["--count-allocs"]);
}

#[test]
fn list_and_map_capacity_overflow_aborts() {
    let list_reserve_src = r#"
fn main() {
    var xs = List[i64].new()
    xs.push(1)
    let args = BlockingIo.new().args()
    let z = args.len() - args.len()
    xs.reserve(z - 1usize)
}
"#;
    run_expect_abort("list_reserve_overflow", list_reserve_src);

    let map_with_cap_src = r#"
fn main() {
    let args = BlockingIo.new().args()
    let z = args.len() - args.len()
    let m = Map[i64, i64].with_capacity(z - 1usize)
    assert(m.len() == 0usize)
}
"#;
    run_expect_abort("map_with_cap_overflow", map_with_cap_src);

    let map_reserve_src = r#"
fn main() {
    var m = Map[i64, i64].new()
    let _ = m.insert(1, 2)
    let args = BlockingIo.new().args()
    let z = args.len() - args.len()
    m.reserve(z - 1usize)
}
"#;
    run_expect_abort("map_reserve_overflow", map_reserve_src);
}

#[test]
fn str_try_parse_usize_overflow_returns_none() {
    let src = r#"
fn main() {
    let max_ok = "18446744073709551615".try_parse_usize()
    assert(max_ok.is_some())
    assert(max_ok.unwrap() == 18446744073709551615usize)

    assert("18446744073709551616".try_parse_usize().is_none())
    assert("99999999999999999999999999".try_parse_usize().is_none())
    assert("18446744073709551620".try_parse_usize().is_none())
    assert("+0".try_parse_usize().unwrap() == 0usize)
    assert("42".try_parse_usize().unwrap() == 42usize)
}
"#;
    run_ok("try_parse_usize_overflow", src, &[]);
}

#[test]
fn sort_and_sort_unstable_handle_zero_sized_types() {
    let src = r#"
fn main() {
    var xs = List[Array[u8, 0]].new()
    for _ in 0..40 {
        let e: Array[u8, 0] = Array.filled(0u8)
        xs.push(move e)
    }
    xs.sort_by(fn(a: Array[u8, 0], b: Array[u8, 0]) => false)
    xs.sort_unstable_by(fn(a: Array[u8, 0], b: Array[u8, 0]) => false)
    assert(xs.len() == 40usize)
}
"#;
    run_ok("sort_zst", src, &[]);
}

/// The iterators take 16 slots at a time: every size from 0 to 69, with and without tombstones.
#[test]
fn map_and_set_iterators_visit_each_full_slot_once() {
    let src = r#"
fn check(n: usize, gone: usize) {
    var m = Map[u64, u32].new()
    var s = Set[String].new()
    for i in 0usize..n {
        let _ = m.insert(i.to_u64().shl(3u64), i.wrapping_to_u32())
        let _ = s.insert(f"{i}".to_string())
    }
    for i in 0usize..gone {
        let _ = m.remove(i.to_u64().shl(3u64))
        let _ = s.remove(f"{i}".to_string())
    }
    var sum = 0u64
    var count = 0usize
    for (k, v) in m.iter() {
        assert(k == v.to_u64() * 8u64)
        sum += v.to_u64()
        count += 1usize
    }
    var want = 0u64
    for i in gone..n { want += i.to_u64() }
    assert(sum == want && count == m.len() && m.keys().count() == count && m.values().count() == count)
    var it = m.iter()
    while it.next().is_some() {}
    assert(it.next().is_none() && it.next().is_none())
    var named = 0usize
    for k in s.iter() {
        assert(s.contains(k))
        named += 1usize
    }
    assert(named == s.len())

    var a = Set[u64].new()
    var b = Set[u64].new()
    for i in 0usize..n {
        let _ = a.insert(i.to_u64())
        let _ = b.insert(i.to_u64() * 2u64)
    }
    let both = (n + 1usize) / 2usize
    assert(a.intersection(b).count() == both && a.difference(b).count() == n - both)
    assert(a.union(b).count() == 2usize * n - both)
    // Ends in the middle: the rest has to be dropped.
    var left = s.into_iter()
    for _ in 0usize..(n - gone) / 2usize { assert(left.next().is_some()) }
}
fn main() {
    let a0 = alloc_count()
    let d0 = dealloc_count()
    for n in 0usize..70usize {
        check(n, 0usize)
        check(n, n / 3usize)
        check(n, n)
    }
    check(5000usize, 4990usize)
    assert(alloc_count() - a0 == dealloc_count() - d0)
}
"#;
    run_ok("map_scan", src, &["--count-allocs"]);
}

/// The elements need not be `Copy`: the iterators lend them.
#[test]
fn set_operations_lend_strings() {
    let src = r#"
fn names(from: usize, to: usize) -> Set[String] {
    var out = Set[String].new()
    for i in from..to {
        let _ = out.insert(f"name {i}".to_string())
    }
    out
}

fn check(a: Set[String], b: Set[String], both: usize) {
    var n = 0usize
    for s in a.intersection(b) {
        assert(a.contains(s) && b.contains(s))
        n += 1usize
    }
    assert(n == both)
    n = 0usize
    for s in a.difference(b) {
        assert(a.contains(s) && !b.contains(s))
        n += 1usize
    }
    assert(n == a.len() - both)
    var seen = Set[String].new()
    for s in a.union(b) {
        assert(a.contains(s) || b.contains(s))
        assert(seen.insert(s.clone()))
    }
    assert(seen.len() == a.len() + b.len() - both)
}

fn run() {
    let a = names(0usize, 100usize)
    let b = names(60usize, 200usize)
    let none = Set[String].new()
    check(a, b, 40usize)
    check(b, a, 40usize)
    check(a, a, 100usize)
    check(a, none, 0usize)
    check(none, a, 0usize)
}

fn main() {
    let a0 = alloc_count()
    let d0 = dealloc_count()
    run()
    assert(alloc_count() - a0 == dealloc_count() - d0)
}
"#;
    run_ok("set_strings", src, &["--count-allocs"]);
}

#[test]
fn trusted_keys_of_each_integer_type_and_pattern() {
    let types = ["i8", "i16", "i32", "i64", "isize", "u8", "u16", "u32", "u64", "usize"];
    let small: String = types
        .iter()
        .map(|t| {
            format!(
                "    var s_{t} = Set[TrustedKey[{t}]].new()\n    for i in 0{t}..100{t} {{ assert(s_{t}.insert(TrustedKey.new(i))) }}\n    \
                 assert(!s_{t}.insert(TrustedKey.new(99{t})) && !s_{t}.contains(TrustedKey.new(100{t})) && s_{t}.len() == 100usize)\n"
            )
        })
        .collect();
    let src = r#"
fn key(pattern: usize, i: u64) -> u64 {
    match pattern {
        0usize => i,
        1usize => i.shl(12u64),
        2usize => i.shl(44u64),
        _ => 0x7FF612340000u64 + i.shl(4u64),
    }
}

fn main() {
SMALL
    for p in 0usize..4usize {
        var m = Map[TrustedKey[u64], u64].new()
        for i in 0u64..3000u64 {
            m.update(TrustedKey.new(key(p, i)), i, fn(v: u64) -> u64 => v)
        }
        for i in 0u64..1000u64 {
            assert(m.remove(TrustedKey.new(key(p, i))).unwrap_or(1u64) == i)
        }
        assert(m.len() == 2000usize && m.clone().len() == 2000usize)
        for i in 0u64..4000u64 {
            assert(m.contains_key(TrustedKey.new(key(p, i))) == (i >= 1000u64 && i < 3000u64))
        }
        for (k, v) in m.iter() {
            assert(k.get() == key(p, v))
        }
    }
    let k = TrustedKey.new(-5i64)
    assert(f"{k} {k:?}".to_string().as_str() == "-5 -5")
}
"#
    .replace("SMALL", &small);
    run_ok("trusted_keys", &src, &[]);
}

#[test]
fn trusted_key_is_for_integers_only() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let file = dir.join("trusted_string.pa");
    std::fs::write(&file, "fn main() {\n    let m = Map[TrustedKey[String], u32].new()\n    assert(m.is_empty())\n}\n").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).arg("check").arg(&file).output().expect("run pado check");
    let err = String::from_utf8_lossy(&out.stderr).into_owned() + &String::from_utf8_lossy(&out.stdout);
    assert!(!out.status.success() && err.contains("E0015") && err.contains("`Hash`"), "{err}");
}
