use std::path::PathBuf;
use std::process::Command;

fn run_pado(name: &str, src: &str) -> String {
    let pado = env!("CARGO_BIN_EXE_pado");
    let dir = std::env::temp_dir().join(format!("pado_s2_rc_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.pa");
    std::fs::write(&src_path, src).unwrap();

    let out = Command::new(pado)
        .args(["run", src_path.to_str().unwrap()])
        .output()
        .expect("run pado run");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{name} failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn expect_err(name: &str, src: &str, expected_code: &str) {
    let pado = env!("CARGO_BIN_EXE_pado");
    let dir = std::env::temp_dir().join(format!("pado_s2_rc_err_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.pa");
    let exe_path = dir.join(if cfg!(windows) { "main.exe" } else { "main" });
    std::fs::write(&src_path, src).unwrap();

    let out = Command::new(pado)
        .args([
            "build",
            src_path.to_str().unwrap(),
            "-o",
            exe_path.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build");
    let _ = std::fs::remove_dir_all(&dir);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "{name}: expected compile error `{expected_code}`, but build succeeded"
    );
    assert!(
        stderr.contains(expected_code),
        "{name}: expected error code `{expected_code}`, got:\n{stderr}"
    );
}

#[test]
fn rc_drop_counts_weak_upgrade_and_cow_make_mut() {
    let out = run_pado(
        "rc_lifecycle_cow",
        r#"
use std.rc.Rc
use std.rc.RcWeak
use std.sync.AtomicI64
use std.sync.Ordering
type Tracked {
    val: i64,
    drops: *AtomicI64,
    copies: *AtomicI64,
}

impl Clone for Tracked {
    fn clone(self) -> Tracked {
        unsafe {
            let _ = self.copies.read()
        }
        // Increment copy counter through raw pointer to AtomicI64 via fetch_add
        let _ = unsafe {
            let p = self.copies
            // Note: AtomicI64 is inline i64 at p; read+write in single-thread test
            let old = p.cast[i64]().read()
            p.cast[i64]().write(old + 1)
            old
        }
        Tracked(val: self.val, drops: self.drops, copies: self.copies)
    }
}

impl Drop for Tracked {
    fn drop(inout self) {
        unsafe {
            let p = self.drops.cast[i64]()
            p.write(p.read() + 1)
        }
    }
}

fn main() {
    var drop_cnt = AtomicI64.new(0)
    var copy_cnt = AtomicI64.new(0)
    let dp = ptr_of(&drop_cnt)
    let cp = ptr_of(&copy_cnt)

    // 1. Exact drop count (once) + Weak upgrade before & after last strong drop
    var w_after = RcWeak[Tracked].new()
    assert(w_after.upgrade().is_none())
    {
        let r1 = Rc.new(Tracked(val: 10, drops: dp, copies: cp))
        assert(r1.strong_count() == 1usize)
        assert(r1.weak_count() == 0usize)

        let r2 = r1.clone()
        assert(r1.ptr_eq(r2))
        assert(r1.strong_count() == 2usize)

        let w1 = r1.downgrade()
        assert(r1.weak_count() == 1usize)
        assert(w1.strong_count() == 2usize)
        assert(w1.weak_count() == 1usize)

        match w1.upgrade() {
            Some(r3) => {
                assert(r3.strong_count() == 3usize)
                let v = r3.with_ref(fn(t) => t.val)
                assert(v == 10)
            }
            None => assert(false),
        }
        assert(r1.strong_count() == 2usize)
        w_after = w1.clone()
        assert(drop_cnt.load(Ordering.SeqCst) == 0)
    }
    // All strong handles dropped -> T dropped EXACTLY once even though w_after is still alive!
    assert(drop_cnt.load(Ordering.SeqCst) == 1)
    assert(w_after.strong_count() == 0usize)
    assert(w_after.upgrade().is_none())

    // 2. Copy-on-write: get_mut and make_mut
    var a = Rc.new(Tracked(val: 100, drops: dp, copies: cp))
    assert(copy_cnt.load(Ordering.SeqCst) == 0)

    // Unique: get_mut succeeds, make_mut mutates in place with ZERO copies!
    let gm1 = a.get_mut(fn(inout t) -> i64 {
        t.val += 5
        t.val
    })
    assert(gm1.unwrap() == 105)
    let mm1 = a.make_mut(fn(inout t) -> i64 {
        t.val += 10
        t.val
    })
    assert(mm1 == 115)
    assert(copy_cnt.load(Ordering.SeqCst) == 0)

    // Shared: get_mut returns None, make_mut copies ONCE and detaches!
    var b = a.clone()
    assert(a.ptr_eq(b))
    let gm2 = b.get_mut(fn(inout t) -> i64 {
        t.val += 1
        t.val
    })
    assert(gm2.is_none())
    let mm2 = b.make_mut(fn(inout t) -> i64 {
        t.val += 1000
        t.val
    })
    assert(mm2 == 1115)
    assert(copy_cnt.load(Ordering.SeqCst) == 1)
    assert(!a.ptr_eq(b))
    assert(a.with_ref(fn(t) => t.val) == 115)
    assert(b.with_ref(fn(t) => t.val) == 1115)

    // Now b is unique again: make_mut mutates in place with ZERO extra copies!
    let _ = b.make_mut(fn(inout t) { t.val += 1 })
    assert(copy_cnt.load(Ordering.SeqCst) == 1)
    assert(b.with_ref(fn(t) => t.val) == 1116)

    BlockingIo.new().println("rc-ok")
}
"#,
    );
    assert_eq!(out.trim(), "rc-ok");
}

#[test]
fn arc_multithread_mutex_weak_and_cow() {
    let out = run_pado(
        "arc_threads",
        r#"
use std.sync.Arc
use std.sync.ArcWeak
use std.sync.AtomicI64
use std.sync.Mutex
use std.sync.Ordering
use std.thread.JoinHandle
use std.thread.thread_spawn
fn main() {
    // 1. Arc[Mutex[i64]] shared across unscoped `thread_spawn` workers
    let shared_mu = Arc.new(Mutex.new(0i64))
    let shared_atomic = Arc.new(AtomicI64.new(0))
    let w_mu = shared_mu.downgrade()
    assert(shared_mu.strong_count() == 1usize)
    assert(shared_mu.weak_count() == 1usize)

    var handles = List[JoinHandle[i64]].new()
    for t in 0..4 {
        let a_mu = shared_mu.clone()
        let a_at = shared_atomic.clone()
        let w_local = w_mu.clone()
        let tid = t
        let h = thread_spawn(fn[move a_mu, move a_at, move w_local, move tid]() -> i64 {
            for _ in 0..1000 {
                a_mu.with_ref(fn(mu) {
                    var g = mu.lock()
                    g.value_mut() += 1
                })
                let _ = a_at.with_ref(fn(at) => at.fetch_add(1, Ordering.Relaxed))
            }
            // Weak upgrade works across threads too
            match w_local.upgrade() {
                Some(up) => assert(up.ptr_eq(a_mu)),
                None => assert(false),
            }
            tid
        })
        handles.push(move h)
    }

    var tid_sum: i64 = 0
    while !handles.is_empty() {
        let h = handles.pop().unwrap()
        tid_sum += h.join()
    }
    assert(tid_sum == 6)
    assert(shared_mu.strong_count() == 1usize)
    let mu_total = shared_mu.with_ref(fn(mu) => mu.lock().value())
    assert(mu_total == 4000)
    assert(shared_atomic.with_ref(fn(at) => at.load(Ordering.SeqCst)) == 4000)

    // 2. Arc copy-on-write (`get_mut` / `make_mut`) on List[i64]
    var a1 = Arc.new(List[i64].new())
    let ok = a1.get_mut(fn(inout xs) { xs.push(10) })
    assert(ok.is_some())
    var a2 = a1.clone()
    assert(a1.ptr_eq(a2))
    assert(a2.get_mut(fn(inout xs) { xs.push(99) }).is_none())
    a2.make_mut(fn(inout xs) { xs.push(20) })
    assert(!a1.ptr_eq(a2))
    assert(a1.with_ref(fn(xs) => xs.len()) == 1usize)
    assert(a2.with_ref(fn(xs) => xs.len()) == 2usize)

    // 3. ArcWeak upgrade returns None after last strong Arc drops
    var dangling = ArcWeak[i64].new()
    {
        let tmp = Arc.new(77)
        dangling = tmp.downgrade()
        assert(dangling.upgrade().unwrap().get() == 77)
    }
    assert(dangling.strong_count() == 0usize)
    assert(dangling.upgrade().is_none())

    BlockingIo.new().println("arc-ok")
}
"#,
    );
    assert_eq!(out.trim(), "arc-ok");
}

#[test]
fn e0033_and_e0034_reject_rc_across_threads_and_par_for() {
    // 1. Sending Rc[i64] into `thread_spawn` -> E0033
    expect_err(
        "rc_thread_spawn",
        r#"
use std.rc.Rc
use std.thread.thread_spawn
fn main() {
    let r = Rc.new(42)
    let h = thread_spawn(fn[move r]() -> i64 { r.get() })
    let _ = h.join()
}
"#,
        "E0033",
    );

    // 2. Sharing Rc[i64] into `thread_scope` -> E0033
    expect_err(
        "rc_thread_scope",
        r#"
use std.rc.Rc
use std.thread.ThreadScope
use std.thread.thread_scope
fn main() {
    let r = Rc.new(42)
    thread_scope(fn(s: ThreadScope) {
        s.spawn(fn() { let _ = r.get() })
    })
}
"#,
        "E0033",
    );

    // 3. Sharing Rc[i64] inside `par for` -> E0034
    expect_err(
        "rc_par_for",
        r#"
use std.rc.Rc
fn main() {
    let r = Rc.new(42)
    let _ = par for i in 0..10 reduce(+: 0) {
        i + r.get()
    }
}
"#,
        "E0034",
    );

    // 4. Sending RcWeak[i64] into `thread_spawn` -> E0033
    expect_err(
        "rcweak_thread_spawn",
        r#"
use std.rc.Rc
use std.thread.thread_spawn
fn main() {
    let r = Rc.new(42)
    let w = r.downgrade()
    let h = thread_spawn(fn[move w]() -> bool { w.upgrade().is_some() })
    let _ = h.join()
}
"#,
        "E0033",
    );

    // 5. Sending Arc[Rc[i64]] into `thread_spawn` -> E0033 (T is not Sendable+Sync)
    expect_err(
        "arc_of_rc_thread_spawn",
        r#"
use std.rc.Rc
use std.sync.Arc
use std.thread.thread_spawn
fn main() {
    let a = Arc.new(Rc.new(42))
    let h = thread_spawn(fn[move a]() -> usize { a.strong_count() })
    let _ = h.join()
}
"#,
        "E0033",
    );
}

#[test]
fn rc_arc_ir_aliasing_noalias_and_overflow_abort() {
    let pado = env!("CARGO_BIN_EXE_pado");
    let dir = std::env::temp_dir().join(format!("pado_s2_rc_ir_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("ir.pa");
    let exe_path = dir.join(if cfg!(windows) { "ir.exe" } else { "ir" });
    let ll_path: PathBuf = exe_path.with_extension("ll");

    let src = r#"
use std.rc.Rc
use std.sync.Arc
fn read_rc_param(r: Rc[List[i64]]) -> i64 {
    r.with_ref(fn(xs) => xs.len().wrapping_to_i64())
}

fn read_arc_param(a: Arc[List[i64]]) -> i64 {
    a.with_ref(fn(xs) => xs.len().wrapping_to_i64())
}

fn main() {
    var r = Rc.new(List[i64].new())
    r.make_mut(fn(inout xs) { xs.push(1) })
    let r2 = r.clone()
    let n1 = read_rc_param(r2)

    var a = Arc.new(List[i64].new())
    a.make_mut(fn(inout xs) { xs.push(2) })
    let a2 = a.clone()
    let n2 = read_arc_param(a2)

    BlockingIo.new().println(f"{n1 + n2}".to_string().as_str())
}
"#;
    std::fs::write(&src_path, src).unwrap();

    let out = Command::new(pado)
        .args([
            "build",
            src_path.to_str().unwrap(),
            "-o",
            exe_path.to_str().unwrap(),
            "--emit-llvm",
        ])
        .output()
        .expect("run pado build --emit-llvm");
    assert!(
        out.status.success(),
        "pado build --emit-llvm failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let ir = std::fs::read_to_string(&ll_path).expect("read ir.ll");
    let _ = std::fs::remove_dir_all(&dir);

    // 1. Overflow check in Rc/Arc clone compiles to `llvm.trap` and `fence acquire` is present in Arc drop.
    assert!(
        ir.contains("llvm.trap"),
        "expected overflow abort path (`llvm.trap`) in Rc/Arc IR"
    );
    assert!(
        ir.contains("fence acquire"),
        "expected `fence acquire` in Arc drop IR"
    );

    // 2. Any non-inlined function taking Rc/Arc parameter must NOT have `noalias` or `readonly` on it.
    for line in ir.lines() {
        if line.starts_with("define ")
            && (line.contains("@read_rc_param(") || line.contains("@read_arc_param("))
        {
            assert!(
                !line.contains("noalias") && !line.contains("readonly"),
                "Rc/Arc parameter must not have noalias/readonly: {line}"
            );
        }
    }
}

#[test]
fn rc_and_arc_over_aligned_type_has_aligned_value_offset() {
    let out = run_pado(
        "rc_arc_align32",
        r#"
use std.rc.Rc
use std.sync.Arc
@derive(Copy)
@align(32)
type Simd8 {
    lanes: Array[f64, 4],
}

fn main() {
    var r = Rc.new(Simd8(lanes: [1.0, 2.0, 3.0, 4.0]))
    r.with_ref(fn(s) {
        assert(s.lanes[0] == 1.0 && s.lanes[3] == 4.0)
    })
    r.make_mut(fn(inout s) {
        let addr = ptr_of(&s).addr()
        assert(addr % 32usize == 0usize)
        s.lanes[0] = 99.0
    })
    let rg = r.get()
    assert(rg.lanes[0] == 99.0)

    var a = Arc.new(Simd8(lanes: [5.0, 6.0, 7.0, 8.0]))
    a.with_ref(fn(s) {
        assert(s.lanes[1] == 6.0)
    })
    let ok = a.get_mut(fn(inout s) -> f64 {
        let addr = ptr_of(&s).addr()
        assert(addr % 32usize == 0usize)
        s.lanes[2] = 42.0
        s.lanes[2]
    })
    assert(ok.unwrap() == 42.0)

    BlockingIo.new().println("align32-ok")
}
"#,
    );
    assert_eq!(out.trim(), "align32-ok");
}

/// `get_mut`, `make_mut` and `with_mut` change a value, so what holds it has to be one that can change.
#[test]
fn in_place_methods_need_a_place_that_can_change() {
    let head = "use std.mem.Handle\nuse std.mem.Pool\nuse std.rc.Rc\n";
    for (tag, body) in [
        ("rc", "fn f(p: Slice[Rc[i64]]) { var s = p\n let _ = s[checked 0].make_mut(fn(inout x) { x = 9 }) }"),
        ("pool", "fn f(p: Slice[Pool[i64]], h: Handle[i64]) { var s = p\n let _ = s[checked 0].with_mut(h, fn(inout x) { x = 9 }) }"),
        ("captured", "fn f(inout p: Rc[i64]) { let c = fn() { p.make_mut(fn(inout x) { x = 9 }) }\n c() }"),
    ] {
        let code = if tag == "captured" { "E0026" } else { "E0006" };
        expect_err(&format!("in_place_{tag}"), &format!("{head}{body}\nfn main() {{}}\n"), code);
    }
    let out = run_pado(
        "in_place_captured",
        "use std.rc.Rc
fn main() {
    var xs = List[Rc[i64]].new()
    xs.push(Rc.new(1))
    for m in xs.iter_mut() { m.with_mut(fn(inout r) { let _ = r.get_mut(fn(inout v) { v += 4 }) }) }
    let c = fn[&xs]() { let _ = xs[checked 0].get_mut(fn(inout v) { v += 5 }) }
    c()
    BlockingIo.new().println(f\"{xs[checked 0].with_ref(fn(x) => x)}\".to_string().as_str())
}
",
    );
    assert_eq!(out.trim(), "10");
}
