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
