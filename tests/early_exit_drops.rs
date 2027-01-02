//! Operands that were already moved into an unfinished call or literal are dropped when a later
//! operand leaves the expression.

use std::process::Command;

fn pado(tag: &str, cmd: &str, src: &str) -> (bool, String) {
    let dir = std::env::temp_dir().join(format!("pado_exit_drops_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pado_file = dir.join("t.pa");
    std::fs::write(&pado_file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args([cmd, "--error-format=json"])
        .arg(&pado_file)
        .output()
        .expect("run pado");
    let _ = std::fs::remove_dir_all(&dir);
    let text = if out.status.success() { &out.stdout } else { &out.stderr };
    let text = format!("{}{}", String::from_utf8_lossy(text), if out.status.success() { "".into() } else { String::from_utf8_lossy(&out.stdout) });
    (out.status.success(), text.replace("\r\n", "\n"))
}

/// Every value is dropped exactly once, on success and on each kind of exit.
#[test]
fn moved_operands_are_dropped_on_exit() {
    let src = r#"extern "C" fn putchar(c: i32) -> i32
fn show(s: Str) { for i in 0usize..s.byte_len() { unsafe { let _ = putchar(s.as_bytes()[checked i].to_i32()) } } }
type D { n: i64 }
impl Drop for D { fn drop(inout self) { show(f"drop {self.n}\n".to_string().as_str()) } }
type S { d: D, k: i64 }
type R { a: i64, d: D }
enum E { Full(d: D, k: i64), Empty }
impl D { fn with(move self, k: i64) -> i64 { self.n + k } }
fn may(ok: bool) -> Result[i64, i64] { if ok { Ok(1) } else { Err(3) } }
fn made(n: i64, ok: bool) -> Result[D, i64] { if ok { Ok(D(n: n)) } else { Err(3) } }
fn pair(move d: D, n: i64) -> i64 { d.n + n }
fn both(move a: D, move b: D, n: i64) -> i64 { a.n + b.n + n }
fn local(n: i64, ok: bool) -> Result[i64, i64] {
    let d = D(n: n)
    Ok(pair(move d, may(ok)?))
}
fn temp(n: i64, ok: bool) -> Result[i64, i64] { Ok(pair(D(n: n), may(ok)?)) }
fn tried(n: i64, ok: bool) -> Result[i64, i64] { Ok(both(made(n, true)?, made(n + 1, ok)?, may(ok)?)) }
fn method(n: i64, ok: bool) -> Result[i64, i64] { Ok(D(n: n).with(may(ok)?)) }
fn tuple(n: i64, ok: bool) -> Result[i64, i64] {
    let t = (D(n: n), may(ok)?)
    Ok(t.1)
}
fn array(n: i64, ok: bool) -> Result[i64, i64] {
    let t = [D(n: n), made(n + 1, ok)?]
    Ok(t[0usize].n)
}
fn literal(n: i64, ok: bool) -> Result[i64, i64] {
    let r = R(d: D(n: n), a: may(ok)?)
    Ok(r.a)
}
fn variant(n: i64, ok: bool) -> Result[i64, i64] {
    let e = E.Full(d: D(n: n), k: may(ok)?)
    Ok(1)
}
fn field(n: i64, ok: bool) -> Result[i64, i64] {
    var s = S(d: D(n: n), k: 0)
    Ok(pair(move s.d, may(ok)?))
}
fn assign(n: i64, ok: bool) -> Result[i64, i64] {
    var a = [D(n: n), D(n: n + 1)]
    let d = D(n: n + 2)
    a[{ let i = may(ok)?
        1usize }] = move d
    Ok(1)
}
fn returns(n: i64, ok: bool) -> i64 {
    let d = D(n: n)
    pair(move d, { if !ok { return 0 }
        1 })
}
fn loops(n: i64) {
    var i = 0
    while i < 3 {
        let d = D(n: n + i)
        i += 1
        let k = pair(move d, { if i == 2 { continue }
            if i == 3 { break }
            1 })
    }
}
fn main() {
    let io = BlockingIo.new()
    for round in 0..2 {
        let ok = round == 0
        io.println(f"-- {ok}".to_string().as_str())
        let a = local(1, ok)
        let b = temp(2, ok)
        let c = tried(3, ok)
        let d = method(5, ok)
        let e = tuple(6, ok)
        let f = array(7, ok)
        let g = literal(9, ok)
        let h = variant(10, ok)
        let i = field(11, ok)
        let j = assign(12, ok)
        let k = returns(15, ok)
    }
    io.println("-- loop")
    loops(20)
}
"#;
    let (ok, out) = pado("all", "run", src);
    assert!(ok, "{out}");
    let part = |from: &str| -> Vec<i32> {
        let rest = &out[out.find(from).unwrap() + from.len()..];
        let mut ns: Vec<i32> = rest
            .lines()
            .skip(1)
            .take_while(|l| !l.starts_with("--"))
            .map(|l| l.strip_prefix("drop ").unwrap().parse().unwrap())
            .collect();
        ns.sort();
        ns
    };
    assert_eq!(part("-- true"), [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15], "{out}");
    // `made(4)` and `made(8)` fail, so those two values never exist.
    assert_eq!(part("-- false"), [1, 2, 3, 5, 6, 7, 9, 10, 11, 12, 13, 14, 15], "{out}");
    assert_eq!(part("-- loop"), [20, 21, 22], "{out}");
}

#[test]
fn moved_lock_guard_unlocks_on_exit() {
    let src = r#"use std.sync.Mutex
use std.sync.MutexGuard
fn may(ok: bool) -> Result[i64, i64] { if ok { Ok(1) } else { Err(3) } }
fn put(move g: MutexGuard[i64], n: i64) -> i64 { g.value() + n }
fn add(m: Mutex[i64], ok: bool) -> Result[i64, i64] {
    let g = m.lock()
    Ok(put(move g, may(ok)?))
}
fn main() {
    let m = Mutex.new(5)
    let a = add(m, false)
    let free = match m.try_lock() { Some(g) => true, None => false }
    let b = match add(m, true) { Ok(v) => v, Err(e) => 0 }
    BlockingIo.new().println(f"{free} {b}".to_string().as_str())
}
"#;
    assert_eq!(pado("guard", "run", src), (true, "true 6\n".to_string()));
}

/// The dropped operand may not look at something that changed before the exit.
#[test]
fn dropped_operand_may_not_use_an_ended_view() {
    let src = r#"extern "C" fn putchar(c: i32) -> i32
fn show(s: Str) { for i in 0usize..s.byte_len() { unsafe { let _ = putchar(s.as_bytes()[checked i].to_i32()) } } }
type H { s: Str }
impl Drop for H { fn drop(inout self) { show(f"{self.s}\n".to_string().as_str()) } }
fn pair(move h: H, n: i64) -> i64 { n }
fn f() -> i64 {
    var s = "a".to_string()
    pair(H(s: s.as_str()), { s = "b".to_string()
        return 1 })
}
fn main() { let k = f() }
"#;
    let (ok, out) = pado("view", "check", src);
    assert!(!ok && out.contains("E0041"), "{out}");
    let fine = src.replace("s = \"b\".to_string()\n", "let n = s.byte_len()\n");
    let (ok, out) = pado("view_ok", "run", &fine);
    assert_eq!((ok, out.as_str()), (true, "a\n"));
}

/// What is left of a value after a part of it moved is dropped once.
#[test]
fn rest_of_a_value_is_dropped_once() {
    let src = r#"extern "C" fn putchar(c: i32) -> i32
fn show(n: i64) { unsafe { let _ = putchar((48 + n).wrapping_to_i32()) } }
fn line() { unsafe { let _ = putchar(10) } }
type D { n: i64 }
impl Drop for D { fn drop(inout self) { show(self.n) } }
type Two { a: D, b: D }
fn two() -> (D, D) { (D(n: 1), D(n: 2)) }
fn eat(move d: D) {}
fn of_let() { let d = two().1
    show(9) }
fn of_arg() { eat(two().1)
    show(9) }
fn of_result() -> D { two().0 }
fn of_defer(flag: bool) {
    let d = D(n: 3)
    if flag { defer { eat(move d) }
        show(d.n + 1) } else { eat(move d) }
    show(9)
}
fn of_errdefer(end: i64) -> Result[(), Str] {
    for i in 0..3 {
        let d = D(n: i)
        errdefer { eat(move d) }
        if i == end { return Err("end") }
    }
    Ok(())
}
type Pairs { n: i64 }
impl Iter for Pairs {
    type Item = (D, D)
    fn next(inout self) -> Option[(D, D)] {
        if self.n == 6 { return None }
        self.n += 2
        Some((D(n: self.n), D(n: self.n + 1)))
    }
}
fn of_loop(skip: i64, end: i64) {
    for (a, _) in Pairs(n: 0) {
        if a.n == skip { continue }
        if a.n == end { break }
        show(0)
    }
}
fn main() {
    of_let()
    line()
    of_arg()
    line()
    eat(of_result())
    line()
    of_defer(true)
    of_defer(false)
    line()
    let _ = of_errdefer(1)
    line()
    let _ = of_errdefer(5)
    line()
    of_loop(2, 6)
    line()
    of_loop(0, 4)
    line()
}
"#;
    let drops = "192\n129\n21\n43939\n01\n012\n3205476\n03254\n";
    assert_eq!(pado("rest", "run", src), (true, drops.to_string()));
}
