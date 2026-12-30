//! What std has for programs that need no package: each test is a small KS program that uses a part of it at its limits. The guide
//! shows the plain use of each function, and `doc_examples` runs that.

use std::path::PathBuf;
use std::process::Command;

/// The iterator methods and what the prover knows are only in the compiler in KS.
fn is_ks_compiler() -> bool {
    let out = Command::new(env!("CARGO_BIN_EXE_ksc")).arg("help").output().unwrap();
    String::from_utf8_lossy(&out.stdout).contains("ksc new")
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ks_std_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// `ksc test` for `source`, in a folder of its own.
fn passes(name: &str, source: &str) {
    let dir = folder(name);
    std::fs::write(dir.join("t.ks"), source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ksc")).current_dir(&dir).args(["test", "t.ks"]).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

/// How often `ksc check` cannot prove something in `source`.
fn unproven(name: &str, source: &str) -> usize {
    let dir = folder(name);
    std::fs::write(dir.join("t.ks"), source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ksc")).current_dir(&dir).args(["check", "--error-format=json", "t.ks"]).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    (String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr)).matches("cannot prove").count()
}

#[test]
fn numbers() {
    passes(
        "numbers",
        r#"
@test fn floats() {
 let nan = 0.0 / 0.0
 assert(nan.min(1.0) == 1.0 && 1.0.max(nan) == 1.0 && 1.0 / (-0.0).abs() > 0.0)
 assert((-2.5).round() == -3.0 && (-2.5).floor() == -3.0 && 2.1f32.ceil() == 3.0f32 && 2.5f32.round() == 3.0f32)
 assert(2.0f32.pow(3.0f32) == 8.0f32 && nan.pow(2.0) != 1.0 && (-1.0).log() != 0.0 && 0.0.log() < -1e300)
}
@test fn wholes() {
 let low = -9223372036854775807 - 1
 let high = 9223372036854775807
 assert(low.try_mul(-1).is_none() && low.try_sub(1).is_none() && high.try_add(1).is_none() && low.try_add(low).is_none())
 assert((-1).try_add(1).unwrap() == 0 && low.try_add(high).unwrap() == -1 && low.try_sub(low).unwrap() == 0 && 0.try_sub(low).is_none())
 assert(low.try_mul(1).unwrap() == low && 3037000500.try_mul(3037000500).is_none() && (-3).try_mul(5).unwrap() == -15)
 assert((-127i8 - 1i8).try_sub(1i8).is_none() && 255u8.try_mul(2u8).is_none() && 65536u32.try_mul(65536u32).is_none())
 assert(3u64.try_sub(4u64).is_none() && (!0u64).try_add(1u64).is_none() && (!0u64).try_mul(2u64).is_none() && 0u64.try_sub(0u64).is_some())
 assert(2.pow(62) == 4611686018427387904 && 7.pow(0) == 1 && (-3i32).pow(3) == -27i32 && 2u8.pow(8) == 0u8)
}
"#,
    );
}

#[test]
fn min_and_max_are_proofs() {
    if !is_ks_compiler() {
        return;
    }
    let right = "fn f(xs: List[i64], a: usize, b: i64) -> i64 {
 var at = a
 at = at.min(xs.len())
 for i in 0..a.min(xs.len()) { at = xs[i].wrapping_to_usize().min(xs.len()) }
 xs[at..].len().wrapping_to_i64() / b.max(1)
}
fn main() { let _ = f(List[i64].new(), 1, 2) }";
    assert_eq!(unproven("min_right", right), 0);
    let wrong = "fn f(xs: List[i64], a: usize) -> i64 { xs[a.max(xs.len())] + xs[a.min(3)] }
fn g(xs: List[i64], a: usize) -> i64 { var i = a
 if i >= xs.len() { return 0 }
 i = i.max(7)
 xs[i] }
fn main() { let _ = f(List[i64].new(), 1) + g(List[i64].new(), 1) }";
    assert_eq!(unproven("min_wrong", wrong), 3);
}

#[test]
fn options_lists_and_maps() {
    passes("containers", r##"
@derive(Clone, Eq, Debug) type W { s: String, n: i64 }
fn w(s: Str, n: i64) -> W { W(s: s.to_string(), n: n) }
@test fn options() {
  let xs = List[i64].filled(3, 4)
  assert(xs.get(1usize).map(fn(x) => x + 1).unwrap() == 5 && xs.get(9usize).map(fn(x) => x + 1).is_none())
  assert(Some("ab".to_string()).map(fn(s) => s.byte_len()).unwrap() == 2)
  var calls = 0
  let v = Some(3).unwrap_or_else(fn[&calls]() { calls += 1
    7 })
  assert(v == 3 && calls == 0 && Option[i64].None.unwrap_or_else(fn() => 9) == 9)
  let e: Result[i64, String] = Option[i64].None.ok_or("no".to_string())
  assert(e.map_err(fn(m) => m.byte_len()).err().unwrap() == 2)
  let r: Result[i64, i64] = Err(4)
  assert(r.unwrap_or_else(fn(e) => e * 2) == 8)
  let r2: Result[i64, i64] = Ok(4)
  assert(r2.map(fn(e) => e.to_f64()).unwrap() == 4.0)
}
@test fn lists() {
  var xs = List[W].new()
  xs.push(w("a", 1))
  xs.push(w("a", 1))
  xs.push(w("b", 1))
  xs.push(w("a", 1))
  var ys = xs.clone()
  xs.dedup()
  assert(xs.len() == 3 && xs.contains(w("b", 1)) && xs.index_of(w("c", 1)).is_none() && xs.index_of(w("a", 1)).unwrap() == 0)
  xs.extend(move ys)
  assert(xs.len() == 7)
  var zs = List[W].new()
  zs.extend([w("z", 2), w("y", 2)][..].iter().map(fn(x) => x.clone()).collect())
  xs.extend(move zs)
  assert(xs.len() == 9 && xs[checked 8].s.as_str() == "y")
  var n = List[i64].new()
  for i in 0..100 { n.push(i) }
  for i in 0..100 { assert(n.index_of(i).unwrap() == i.wrapping_to_usize()) }
  assert(!n.contains(100) && n[checked ..7].index_of(6).unwrap() == 6 && !n[checked ..7].contains(7))
  var e = List[i64].new()
  e.dedup()
  assert(!e.contains(1))
}
@test fn maps() {
  var m = Map[String, List[i64]].new()
  for i in 0..1000 { m.get_or_insert(f"k{i % 100}".to_string(), List[i64].new()).push(i) }
  assert(m.len() == 100 && m.get("k7").unwrap().len() == 10)
  m.retain(fn(k, v) => k.ends_with("7") && v.len() == 10)
  assert(m.len() == 10 && m.get("k17").unwrap()[checked 1] == 117 && m.get("k18").is_none())
  for i in 0..100 { m.get_or_insert(f"k{i}".to_string(), List[i64].new()).push(i) }
  assert(m.len() == 100 && m.get("k17").unwrap().len() == 11 && m.get("k18").unwrap().len() == 1)
  m.retain(fn(k, v) => false)
  assert(m.is_empty() && m.get("k1").is_none())
  var c = Map[i64, i64].new()
  for i in 0..50 { c.get_or_insert(i % 7, 0) += 1 }
  assert(c.get(0).unwrap() == 8)
  var s = Set[i64].new()
  for i in 0..50 { let _ = s.insert(i) }
  s.retain(fn(x) => x % 2 == 0)
  assert(s.len() == 25 && s.contains(4) && !s.contains(5))
}
@test fn words() {
  var out = String.new()
  for x in "  a bc\t\n d".split_whitespace() { out.push_str(x)
   out.push_str("|") }
  assert(out.as_str() == "a|bc|d|" && " ".split_whitespace().count() == 0 && "".to_string().split_whitespace().count() == 0)
}
@test fn steps() { let n = [1, 2, 3, 4, 5]
  assert(n[..].iter().step_by(2).sum() == 9 && n[..].iter().step_by(9).sum() == 1 && n[..0].iter().step_by(1).count() == 0) }
"##);
}

#[test]
fn iterators() {
    if !is_ks_compiler() {
        return;
    }
    passes("iterators", r##"
use std.collections.SortedMap
@test fn iters() {
  let n = [3, 1, 4, 1, 5, 9, 2, 6]
  assert(n[..].iter().min().unwrap() == 1 && n[..].iter().max().unwrap() == 9 && n[..0].iter().max().is_none())
  assert(n[..].iter().position(fn(x) => x == 5).unwrap() == 4 && n[..].iter().position(fn(x) => x == 7).is_none())
  assert(n[..].iter().map(fn(x) => x * 2).step_by(3).sum() == 6 + 2 + 4 && n[..].iter().take_while(fn(x) => x < 5).sum() == 9)
  let big: List[String] = n[..].iter().filter_map(fn(x) => if x > 3 { Some(f"{x}".to_string()) } else { None }).collect()
  assert(big.len() == 4 && big.iter().max().unwrap().as_str() == "9")
  let nums: List[i64] = "1 x 22".split_whitespace().filter_map(fn(w) => i64.try_parse(w.as_bytes())).collect()
  assert(nums[..] == [1, 22][..])
  let ws = ["b", "a", "c"]
  assert(ws[..].iter().min().unwrap() == "a")
  assert("hello".chars().max().unwrap() == 'o' && [2.5, 1.5][..].iter().min().unwrap() == 1.5)
}

@test
fn test_part_of_a_new_pair() {
    var m = SortedMap[String, i64].new()
    let _ = m.insert("a".to_string(), 1)
    // With text for a key, nobody has to make a `String`.
    assert(m.get("a").unwrap() == 1 && m.contains_key("a") && m.remove("b").is_none())
    assert(m.first().unwrap().0.as_str() == "a" && m.iter().next().unwrap().0.byte_len() == 1)
}
"##);
}

#[test]
fn sorted_collections() {
    passes("sorted", r##"
use std.collections.SortedMap
use std.rc.Rc
use std.collections.SortedSet
use std.collections.PriorityQueue

fn random(inout x: u64) -> u64 {
    x = x.wrapping_mul(6364136223846793005u64).wrapping_add(1442695040888963407u64)
    x.shr(33u64)
}

// The same steps on a map in order and on a list that is sorted, which is right for sure.
fn compare(keys: u64, steps: usize, seed: u64) requires keys != 0 {
    var m = SortedMap[u64, u64].new()
    var all = List[(u64, u64)].new()
    var x = seed
    for i in 0usize..steps {
        let (k, what) = (random(&x) % keys, random(&x) % 10u64)
        let at = all.iter().filter(fn(p) => p.0 < k).count()
        let is_there = at < all.len() && all[checked at].0 == k
        // More are added in the first half, and more are removed in the second.
        if what < (if i < steps / 2 { 7u64 } else { 3u64 }) {
            let was = m.insert(k, what)
            assert(was.is_some() == is_there)
            if is_there { all[checked at] = (k, what) } else { all.insert(checked at, (k, what)) }
        } else {
            let was = m.remove(k)
            assert(was.is_some() == is_there)
            if is_there {
                let old = all.remove(checked at)
                assert(was.unwrap() == old.1)
            }
        }
        assert(m.len() == all.len())
        if i % 16 == 0 { same(m, all[..], random(&x) % keys, random(&x) % keys) }
    }
    while m.len() > 0 {
        let is_first = random(&x) % 2u64 == 0u64
        let want = if is_first { all.remove(checked 0) } else { all.pop().unwrap() }
        let got = if is_first { m.pop_first() } else { m.pop_last() }
        assert(got.unwrap() == want)
    }
    assert(m.pop_first().is_none() && m.first().is_none() && m.last().is_none() && m.iter().next().is_none())
}

fn same(m: SortedMap[u64, u64], all: Slice[(u64, u64)], low: u64, high: u64) {
    var i = 0usize
    for (k, v) in m.iter() {
        assert(all[checked i].0 == k && all[checked i].1 == v)
        i += 1
    }
    assert(i == all.len())
    for (k, v) in m.iter().rev() {
        i -= 1
        assert(all[checked i].0 == k && all[checked i].1 == v)
    }
    assert(m.get(low).is_some() == all.iter().any(fn(p) => p.0 == low))
    let want = all.iter().filter(fn(p) => p.0 >= low && p.0 < high).count()
    assert(m.range(low, high).count() == want)
    for (k, _) in m.range(low, high) { assert(k >= low && k < high) }
    let from = all.iter().filter(fn(p) => p.0 >= low).count()
    assert(m.range_from(low).count() == from)
}

@test
fn test_sorted_map() {
    compare(20u64, 600, 1u64)
    compare(400u64, 6000, 2u64)
    compare(100000u64, 3000, 3u64)
}

@test
fn test_sorted_map_in_order() {
    var up = SortedMap[i64, i64].new()
    var down = SortedMap[i64, i64].new()
    for i in 0..5000 {
        up.get_or_insert(i, 0) += i
        let _ = down.insert(4999 - i, 1)
    }
    up.get_or_insert(7, 0) += 1
    assert(up.get(7).unwrap() == 8 && up.len() == 5000 && down.len() == 5000)
    var n = 0
    for (k, _) in down.iter() {
        assert(k == n)
        n += 1
    }
    for (k, v) in up.iter_mut() { v.set(k * 2) }
    assert(up.values().sum() == 4999 * 5000 && up.keys().sum() * 2 == 4999 * 5000)
    for i in 0..5000 { assert(up.remove(i).unwrap() == i * 2) }
    assert(up.is_empty())
}

@test
fn test_sorted_map_owns() {
    var m = SortedMap[String, List[i64]].new()
    for i in 0..300 {
        m.get_or_insert(f"k{i % 100}".to_string(), List[i64].new()).push(i)
    }
    assert(m.len() == 100 && m.get("k42".to_string()).unwrap().len() == 3)
    let (first, _) = m.first().unwrap()
    let (last, _) = m.last().unwrap()
    assert(first.as_str() == "k0" && last.as_str() == "k99")
    let copy = m.clone()
    assert(m.remove("k5".to_string()).unwrap()[..] == [5, 105, 205][..])
    m.clear()
    assert(m.is_empty() && copy.len() == 100)
    var n = 0
    for (k, v) in copy.into_iter() {
        assert(k.starts_with("k") && v.len() == 3)
        n += 1
        if n == 50 { break }
    }
    var small = SortedMap[i64, String].new()
    let _ = small.insert(2, "b".to_string())
    let _ = small.insert(1, "a".to_string())
    assert(f"{small}".to_string().as_str() == "{1: a, 2: b}")
}

@test
fn test_sorted_set() {
    var s = SortedSet[i64].new()
    for x in [5, 1, 9, 5, 3][..] { let _ = s.insert(x) }
    assert(s.len() == 4 && !s.insert(9) && s.contains(3) && s.remove(1) && !s.remove(1))
    let all: List[i64] = s.range(3, 9).collect()
    assert(all[..] == [3, 5][..] && s.last().unwrap() == 9 && s.pop_first().unwrap() == 3)
    let back: List[i64] = s.iter().rev().collect()
    assert(back[..] == [9, 5][..] && s.range_from(6).count() == 1 && s.into_iter().sum() == 14)
}

@test
fn test_priority_queue() {
    var x = 9u64
    for n in 0..40 {
        var q = PriorityQueue[u64].new()
        var all = List[u64].new()
        for _ in 0..n * 5 {
            let v = random(&x) % 50u64
            q.push(v)
            all.push(v)
        }
        all.sort()
        var from = PriorityQueue[u64].from_list(q.iter().collect())
        assert(q.first().is_some() == (n > 0))
        for v in all.iter() { assert(q.pop_first().unwrap() == v && from.pop_first().unwrap() == v) }
        assert(q.is_empty() && from.pop_first().is_none())
    }
    var words = PriorityQueue[String].from_list("pear fig apple".split(" ").map(fn(w) => w.to_string()).collect())
    words.push("banana".to_string())
    assert(words.pop_first().unwrap().as_str() == "apple" && words.len() == 3)
}

type Counted { of: Rc[i64], key: i64 }
impl Eq for Counted { fn eq(self, other: Counted) -> bool { self.key == other.key } }
impl Ord for Counted { fn lt(self, other: Counted) -> bool { self.key < other.key } }

@test
fn test_every_value_is_dropped_once() {
    let one = Rc[i64].new(1)
    for n in [0, 1, 11, 12, 200][..].iter() {
        var m = SortedMap[Counted, Rc[i64]].new()
        var q = PriorityQueue[Counted].new()
        for i in 0..n {
            let key = i * 7919 % 211
            let _ = m.insert(Counted(of: one.clone(), key: key), one.clone())
            let _ = m.insert(Counted(of: one.clone(), key: key), one.clone())
            q.push(Counted(of: one.clone(), key: key))
        }
        assert(one.strong_count() == 1 + 3 * n.wrapping_to_usize())
        for i in 0..n / 3 {
            let _ = m.remove(Counted(of: one.clone(), key: i))
            let _ = q.pop_first()
        }
        var left = 0
        for (k, _) in m.into_iter() {
            left += k.key
            if left > 500 { break }
        }
        assert(one.strong_count() == 1 + (n - n / 3).wrapping_to_usize())
    }
    assert(one.strong_count() == 1)
}
"##);
}

#[test]
fn dates_and_random_numbers() {
    passes("dates", r##"
use std.random.Random
use std.time.DateTime
use std.time.Duration

@test
fn test_dates() {
    let t = DateTime.try_new(2026, 12, 30, 8, 15, 7).unwrap()
    assert(t.unix_secs() == 1798618507 && t.weekday() == 3)
    assert(f"{t}".to_string().as_str() == "2026-12-30T08:15:07Z")
    assert(t.year() == 2026 && t.month() == 12 && t.day() == 30 && t.hour() == 8 && t.minute() == 15 && t.second() == 7)
    assert(DateTime.try_parse("2026-12-30T17:15:07+09:00").unwrap() == t && DateTime.try_parse("2026-12-30 08:15:07z").unwrap() == t)
    let exact = DateTime.try_parse("2026-12-30T08:15:07.25Z").unwrap()
    assert(exact.nanosecond() == 250000000 && exact.since(t) == Duration.from_millis(250u64) && t.since(exact) == Duration.from_nanos(0u64))
    assert(t.plus(Duration.from_millis(1750u64)).minus(Duration.from_millis(1500u64)) == exact && t < exact)
    for bad in ["", "2026-13-01", "2026-02-29", "2026-1-01", "2026-12-30T08:15Z", "2026-12-30T08:15:07", "2026-12-30T08:15:07.Z", "2026-12-30T24:00:00Z", "2026-12-30T08:15:07+9:00", "2026-12-30T08:15:07Zx", "2026-12-3é"][..].iter() {
        assert(DateTime.try_parse(bad).is_none())
    }
    assert(DateTime.try_new(2024, 2, 29, 0, 0, 0).is_some() && DateTime.try_new(1900, 2, 29, 0, 0, 0).is_none() && DateTime.try_new(2000, 2, 29, 0, 0, 0).is_some())
    let old = DateTime.from_unix_secs(-1)
    assert(f"{old}".to_string().as_str() == "1969-12-31T23:59:59Z" && old.weekday() == 3 && DateTime.from_unix_secs(0).weekday() == 4)
    // Each day of 400 years, and the one before it.
    var day = DateTime.try_parse("1800-01-01").unwrap()
    for i in 0..146097 {
        let same = DateTime.try_new(day.year(), day.month(), day.day(), 0, 0, 0).unwrap()
        assert(same == day)
        let next = day.plus(Duration.from_secs(86400u64))
        assert(next.day() == day.day() + 1 || (next.day() == 1 && next.month() == day.month() % 12 + 1))
        assert(next.weekday() == day.weekday() % 7 + 1)
        day = next
    }
    assert(day.year() == 2200 && day.day() == 1)
    let now = BlockingIo.new().utc_now()
    assert(now.year() >= 2026 && now.year() < 2100)
}

@test
fn test_random() {
    var r = Random.new(0u64)
    // The numbers of `Xoshiro256PlusPlus::seed_from_u64(0)` in Rust.
    assert(r.next_u64() == 5987356902031041503u64 && r.next_u64() == 7051070477665621255u64)
    var counts: Array[i64, 6] = Array.filled(0)
    for _ in 0..60000 { counts[checked r.next_index(6)] += 1 }
    for n in counts[..].iter() { assert(n > 9500 && n < 10500) }
    var sum = 0.0
    for _ in 0..10000 {
        let x = r.next_f64()
        assert(x >= 0.0 && x < 1.0)
        sum += x
        let k = r.next_between(-3, 4)
        assert(k >= -3 && k < 4)
    }
    assert(sum > 4800.0 && sum < 5200.0 && r.next_between(5, 5) == 5 && r.next_below(1u64) == 0u64)
    var all = List[String].new()
    for i in 0..50 { all.push(f"{i}".to_string()) }
    r.shuffle(all.as_slice_mut())
    assert(all[checked 0].as_str() != "0" || all[checked 1].as_str() != "1")
    var seen = Set[String].new()
    for x in all.iter() { assert(seen.insert(x.clone())) }
    assert(seen.len() == 50)
    let io = BlockingIo.new()
    assert(io.random_seed() != io.random_seed())
    var key = List[u8].filled(32, 0)
    io.fill_random(key.as_slice_mut())
    assert(key[..].iter().any(fn(b) => b != 0u8))
}
"##);
}

#[test]
fn files_and_folders() {
    passes("files", r##"
use std.io.Command
use std.io.DirEntry
use std.io.File
use std.time.Duration
use std.io.Path

@test
fn test_paths() {
    assert(Path.file_name("a/b.tar.gz") == "b.tar.gz" && Path.stem("a/b.tar.gz") == "b.tar" && Path.extension("a/b.tar.gz") == "gz")
    assert(Path.file_name("a/b/") == "b" && Path.parent("a/b/").unwrap() == "a" && Path.parent("b").is_none() && Path.parent("/").is_none())
    assert(Path.parent("/a").unwrap() == "/" && Path.file_name("/") == "" && Path.file_name("") == "")
    assert(Path.extension(".gitignore") == "" && Path.stem(".gitignore") == ".gitignore" && Path.extension("a.") == "" && Path.extension("..") == "")
    assert(Path.joined("", "a").as_str() == "a" && Path.joined("a/", "b").as_str() == "a/b" && Path.joined("a", "").as_str() == "a")
    assert(Path.joined("a", "/b").as_str() == "/b" && Path.file_name(Path.joined("a", "ü.txt").as_str()) == "ü.txt")
}

@test
fn test_files() {
    let io = BlockingIo.new()
    let dir = f"ks_files_{io.random_seed()}".to_string()
    assert(!io.exists(dir.as_str()))
    let deep = Path.joined(Path.joined(dir.as_str(), "one").as_str(), "zwei ü")
    match io.create_dir(deep.as_str()) { Err(IoError.NotFound) => {}, _ => assert(false) }
    io.create_dirs(deep.as_str()).unwrap()
    io.create_dirs(deep.as_str()).unwrap()
    match io.create_dir(deep.as_str()) { Err(IoError.AlreadyExists) => {}, _ => assert(false) }

    let path = Path.joined(deep.as_str(), "датa.txt")
    let start = io.utc_now()
    {
        var file = io.create_file(path.as_str()).unwrap()
        file.write_all("hello ".as_bytes()).unwrap()
        assert(file.write("world".as_bytes()).unwrap() == 5)
        assert(file.write_at("J".as_bytes(), 0u64).unwrap() == 1)
        var buf = List[u8].filled(4, 0)
        assert(file.read_at(buf.as_slice_mut(), 6u64).unwrap() == 4 && buf[..] == "worl".as_bytes())
        assert(file.read(buf.as_slice_mut()).unwrap() == 0)
    }
    assert(io.read_file(path.as_str()).unwrap().as_str() == "Jello world")
    {
        var more = io.append_file(path.as_str()).unwrap()
        more.write_all("!".as_bytes()).unwrap()
        more.write_all("?".as_bytes()).unwrap()
        let change = io.edit_file(path.as_str()).unwrap()
        assert(change.write_at("H".as_bytes(), 0u64).unwrap() == 1)
        let stat = change.stat().unwrap()
        assert(stat.size == 13u64 && !stat.is_dir)
    }
    var file = io.open_file(path.as_str()).unwrap()
    var all = Bytes.new()
    var part = List[u8].filled(5, 0)
    var pieces = 0
    loop {
        let n = file.read(part.as_slice_mut()).unwrap()
        if n == 0 { break }
        all.push_slice(part[checked ..n])
        pieces += 1
    }
    assert(all.as_slice() == "Hello world!?".as_bytes() && pieces == 3)
    let stat = io.stat(path.as_str()).unwrap()
    assert(stat.size == 13u64 && !stat.is_dir && io.stat(deep.as_str()).unwrap().is_dir)
    // The clock of the file system is a little behind.
    assert(stat.modified.plus(Duration.from_secs(5u64)) > start && stat.modified.minus(Duration.from_secs(60u64)) < start)

    io.write_file(Path.joined(deep.as_str(), "b").as_str(), "old").unwrap()
    let moved = Path.joined(deep.as_str(), "b")
    match io.remove_dir(deep.as_str()) { Err(_) => {}, Ok(_) => assert(false) }
    var names = List[String].new()
    for entry in io.read_dir(deep.as_str()).unwrap().iter() {
        assert(!entry.is_dir)
        names.push(entry.name.clone())
    }
    names.sort()
    assert(names.len() == 2 && names[checked 0].as_str() == "b" && names[checked 1].as_str() == "датa.txt")
    drop_file(move file)
    io.rename(path.as_str(), moved.as_str()).unwrap()
    assert(!io.exists(path.as_str()) && io.read_file(moved.as_str()).unwrap().as_str() == "Hello world!?")
    match io.open_file(path.as_str()) { Err(IoError.NotFound) => {}, _ => assert(false) }
    match io.remove_file("a\0b") { Err(IoError.Failed) => {}, _ => assert(false) }
    io.remove_file(moved.as_str()).unwrap()
    io.remove_dir(deep.as_str()).unwrap()
    let above = io.read_dir(dir.as_str()).unwrap()
    assert(above.len() == 1 && above[checked 0].is_dir && above[checked 0].name.as_str() == "one")
    io.remove_dir(Path.joined(dir.as_str(), "one").as_str()).unwrap()
    io.remove_dir(dir.as_str()).unwrap()
    assert(io.read_dir(dir.as_str()).is_err())
}

fn drop_file(move file: File) {}
"##);
}

#[test]
#[cfg(windows)]
fn other_programs() {
    passes("commands", r##"
use std.io.Command

fn text(b: Bytes) -> String { String.try_from_utf8(b.clone()).unwrap() }

@test
fn test_commands() {
    let io = BlockingIo.new()
    var c = Command.new("cmd")
    c.add_arg("/c")
    c.add_arg("echo %KS_ONE%-%KS_TWO%& echo oops 1>&2& exit 3")
    c.set_env("KS_ONE", "first")
    c.set_env("ks_one", "x y")
    c.set_env("KS_TWO", "2")
    let got = io.run_output(c).unwrap()

    assert(got.code == 3 && text(got.out).starts_with("x y-2") && text(got.err).starts_with("oops"))

    var same = Command.new("cmd.exe")
    same.add_arg("/c")
    same.add_arg("cd")
    same.set_dir("C:\\Windows")
    let there = io.run_output(same).unwrap()
    assert(text(there.out).trim() == "C:\\Windows")

    var quiet = Command.new("C:\\Windows\\System32\\cmd")
    quiet.add_arg("/c")
    quiet.add_arg("exit 260")
    assert(io.run(quiet).unwrap() == 260)
    assert(io.run(Command.new("there-is-no-such-program")).is_err() && io.run(Command.new("./cmd")).is_err())

    // As many bytes on both at once as no pipe holds.
    var much = Command.new("powershell")
    much.add_arg("-NoProfile")
    much.add_arg("-Command")
    much.add_arg("[Console]::Out.Write('a' * 300000); [Console]::Error.Write('b' * 300000); [Console]::Out.Write('\"q\" \\')")
    let both = io.run_output(much).unwrap()
    assert(both.out.len() == 300005 && both.err.len() == 300000 && text(both.out).ends_with("a\"q\" \\"))

    assert(io.env_var("PATH").unwrap().byte_len() > 0 && io.env_var("KS_NOT_THERE").is_none() && io.env_var("").is_none())
}
"##);
    let dir = folder("exit");
    std::fs::write(dir.join("t.ks"), r##"
fn fail(io: Io) -> i64 {
    io.print("the end")
    io.exit(7)
}

fn main() {
    let io = BlockingIo.new()
    defer { io.println("not here") }
    if io.args().len() == 1 { let _ = fail(io) }
}
"##).unwrap();
    let built = Command::new(env!("CARGO_BIN_EXE_ksc")).args(["build", "t.ks", "-o", "t.exe"]).current_dir(&dir).output().unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let out = Command::new(dir.join("t.exe")).output().unwrap();
    assert_eq!((out.status.code(), out.stdout.as_slice()), (Some(7), "the end".as_bytes()));
    // The arguments of a program, also those that the code page of the system lacks.
    std::fs::write(dir.join("a.ks"), "fn main() {\n    let io = BlockingIo.new()\n    for a in io.args().iter().skip(1) { io.print(f\"<{a}>\") }\n}\n").unwrap();
    let built = Command::new(env!("CARGO_BIN_EXE_ksc")).args(["build", "a.ks", "-o", "a.exe"]).current_dir(&dir).output().unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let args = ["", "a b", "\"", "a\\", "a b\\", "\\\"x", "한글 é 😀", "\\\\", "a\\\\\"b c\\\\", "*.ks", "x\"\"y"];
    let out = Command::new(dir.join("a.exe")).args(args).output().unwrap();
    assert_eq!(String::from_utf8(out.stdout).unwrap(), args.map(|a| format!("<{a}>")).concat());
    use std::os::windows::process::CommandExt;
    let out = Command::new(dir.join("a.exe")).raw_arg("  \"a\"\"b\" c\"d e\"f \t\"open end").output().unwrap();
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "<a\"b><cd ef><open end>");
}

#[test]
#[cfg(target_os = "linux")]
fn other_programs_on_linux() {
    passes("commands", r##"
use std.io.Command

fn text(b: Bytes) -> String { String.try_from_utf8(b.clone()).unwrap() }

fn shell(line: Str) -> Command {
    var c = Command.new("sh")
    c.add_arg("-c")
    c.add_arg(line)
    c
}

@test
fn test_commands() {
    let io = BlockingIo.new()
    var c = shell("echo \"$KS_ONE-$ks_one-${HOME-none}-$1\"; echo oops 1>&2; cat; exit 3")
    c.add_arg("")
    c.add_arg("a \"b\" $c \\")
    c.set_env("KS_ONE", "first")
    c.set_env("KS_ONE", "x y")
    c.set_env("ks_one", "2")
    c.remove_env("HOME")
    let got = io.run_output(c).unwrap()
    assert(got.code == 3 && text(got.out).as_str() == "x y-2-none-a \"b\" $c \\\n" && text(got.err).as_str() == "oops\n")

    var there = Command.new("pwd")
    there.set_dir("/usr")
    let up = io.run_output(there).unwrap()
    assert(text(up.out).as_str() == "/usr\n")
    there.set_dir("/not-there")
    assert(io.run_output(there).is_err())

    assert(io.run(shell("exit 200")).unwrap() == 200 && io.run(shell("kill -9 $$")).unwrap() == 137)
    match io.run(Command.new("there-is-no-such-program")) { Err(IoError.NotFound) => {}, _ => assert(false) }
    match io.run(Command.new("./sh")) { Err(IoError.NotFound) => {}, _ => assert(false) }
    match io.run(Command.new("/etc/passwd")) { Err(IoError.PermissionDenied) => {}, _ => assert(false) }
    match io.run(Command.new("")) { Err(IoError.NotFound) => {}, _ => assert(false) }

    // As many bytes on both at once as no pipe holds.
    let both = io.run_output(shell("head -c 300000 /dev/zero; head -c 300001 /dev/zero 1>&2")).unwrap()
    assert(both.out.len() == 300000 && both.err.len() == 300001)

    // An open file is not for other programs: 0, 1, 2 and the one that lists them.
    let file = io.open_file("/etc/passwd").unwrap()
    let open = io.run_output(shell("ls /proc/self/fd | wc -l")).unwrap()
    assert(text(open.out).trim() == "4")
    assert(file.stat().unwrap().size > 0u64)

    assert(io.env_var("PATH").unwrap().byte_len() > 0 && io.env_var("KS_NOT_THERE").is_none() && io.env_var("").is_none())
}

@test
fn test_links() {
    let io = BlockingIo.new()
    let dir = f"ks_links_{io.random_seed()}".to_string()
    io.create_dir(dir.as_str()).unwrap()
    let line = f"cd {dir}; ln -s . loop; ln -s /etc/passwd file; ln -s nowhere none; mkdir real".to_string()
    assert(io.run(shell(line.as_str())).unwrap() == 0)
    var found = 0
    for entry in io.read_dir(dir.as_str()).unwrap().iter() {
        found += 1
        assert(entry.is_dir == (entry.name.as_str() == "real"))
    }
    assert(found == 4 && io.stat(f"{dir}/loop".to_string().as_str()).unwrap().is_dir)
    match io.stat(f"{dir}/none".to_string().as_str()) { Err(IoError.NotFound) => {}, _ => assert(false) }
    assert(io.run(shell(f"rm -r {dir}".to_string().as_str())).unwrap() == 0)
}
"##);
}

#[test]
fn messages_and_host_names() {
    passes("udp", r##"
use std.io.EventedIo
use std.net.SocketAddr
use std.time.Duration

fn talk(io: Io) {
    let here = SocketAddr.v4(127, 0, 0, 1, 0)
    let a = io.udp_bind(here).unwrap()
    let b = io.udp_bind(here).unwrap()
    let (at_a, at_b) = (io.udp_local_addr(a).unwrap(), io.udp_local_addr(b).unwrap())
    var buf = List[u8].filled(8, 0)
    assert(io.udp_send(a, "hello".as_bytes(), at_b).unwrap() == 5)
    let (n, from) = io.udp_receive(b, buf.as_slice_mut()).unwrap()
    assert(n == 5 && from == at_a && buf[checked ..5] == "hello".as_bytes())
    // One without content, and one that is too long.
    assert(io.udp_send(b, "".as_bytes(), from).unwrap() == 0)
    assert(io.udp_receive(a, buf.as_slice_mut()).unwrap().0 == 0)
    assert(io.udp_send(b, "0123456789".as_bytes(), from).unwrap() == 10)
    assert(io.udp_receive(a, buf.as_slice_mut()).unwrap().0 == 8 && buf[..] == "01234567".as_bytes())
    // To nobody, which must not break the next wait.
    io.udp_set_receive_timeout(a, Some(Duration.from_millis(50u64))).unwrap()
    let _ = io.udp_send(a, "x".as_bytes(), SocketAddr.v4(127, 0, 0, 1, 9))
    match io.udp_receive(a, buf.as_slice_mut()) { Err(IoError.TimedOut) => {}, _ => assert(false) }
}

@test
fn test_udp() {
    talk(BlockingIo.new())
    talk(EventedIo.new())
}

@test
fn test_udp_tasks() {
    let io = EventedIo.new()
    let a = io.udp_bind(SocketAddr.v4(127, 0, 0, 1, 0)).unwrap()
    let b = io.udp_bind(SocketAddr.v4(127, 0, 0, 1, 0)).unwrap()
    let to = io.udp_local_addr(a).unwrap()
    task_group g {
        let t = g.start(fn() -> i64 {
            var buf = List[u8].filled(4, 0)
            var sum = 0
            for _ in 0..100 {
                let (n, from) = io.udp_receive(a, buf.as_slice_mut()).unwrap()
                assert(n == 1)
                sum += buf[checked 0].to_i64()
                let _ = io.udp_send(a, buf[checked ..1], from).unwrap()
            }
            // Longer than the buffer, after a wait.
            assert(io.udp_receive(a, buf.as_slice_mut()).unwrap().0 == 4)
            sum
        })
        var back = List[u8].filled(4, 0)
        for i in 0..100 {
            let _ = io.udp_send(b, [i.wrapping_to_u8()][..], to).unwrap()
            assert(io.udp_receive(b, back.as_slice_mut()).unwrap().0 == 1)
        }
        io.sleep(Duration.from_millis(20u64)).unwrap()
        let _ = io.udp_send(b, "123456".as_bytes(), to).unwrap()
        assert(t.wait(io) == 4950)
        let late = g.start(fn() -> bool {
            var buf = List[u8].filled(4, 0)
            match io.udp_receive(a, buf.as_slice_mut()) { Err(IoError.Canceled) => true, _ => false }
        })
        io.sleep(Duration.from_millis(20u64)).unwrap()
        late.cancel()
        assert(late.wait(io))
    }
}

@test
fn test_names() {
    let io = BlockingIo.new()
    let found = io.resolve_host("localhost", 80).unwrap()
    assert(found.len() == 1 && found[checked 0] == SocketAddr.v4(127, 0, 0, 1, 80))
    assert(io.resolve_host("no-such-name.invalid", 80).is_err())
}
"##);
}

/// The smallest number of each type is written with a sign in front of one that does not fit, and `ksc test` looks for overflow.
#[test]
fn the_smallest_numbers() {
    passes("smallest", r##"
comptime let LOW: i32 = -2147483648

fn f8(x: i8) -> bool { x == -128 }

@test
fn test_a() {
    let a = -128i8
    let b: i16 = -32768
    let c = -9223372036854775808
    let d: i64 = -(9223372036854775808)
    assert(a.to_i64() == 0 - 128 && b.to_i64() == 0 - 32768 && c < 0 && c == d && f8(a) && LOW < 0)
    assert(-128i8 < -127i8 && -2147483648i32 < 0)
}

@test
fn test_b() {
    let v = Simd[i8, 16].splat(-128i8)
    assert(v.reduce_min() == -128i8)
}
"##);
}
