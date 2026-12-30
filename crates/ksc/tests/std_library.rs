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
"##);
}
