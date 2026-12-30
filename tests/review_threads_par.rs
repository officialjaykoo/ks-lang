//! Regression tests for Chunk 5 code review:
//! threads, locks (`Mutex`, `RwLock`, `ThreadScope`), `par for`, and `task_group`.

use std::path::PathBuf;
use std::process::Command;

fn expect_compile_err(tag: &str, src: &str, needle: &str) {
    let ast = ks_syntax::parse(src).unwrap_or_else(|e| panic!("parse {tag}: {e:?}"));
    let err = ks_sema::check_module(&ast)
        .expect_err(&format!("expected compile error for `{tag}`, but sema succeeded"));
    assert!(
        err.message.contains(needle) || err.code == needle,
        "{tag}: expected error containing `{needle}`, got [{}] {}",
        err.code,
        err.message
    );
}

fn run_ok(tag: &str, src: &str) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ks_rev_tp_{tag}"));
    std::fs::create_dir_all(&dir).unwrap();
    let ks_file = dir.join(format!("{tag}.ks"));
    let exe_file = dir.join(if cfg!(windows) {
        format!("{tag}.exe")
    } else {
        tag.to_string()
    });
    let _ = std::fs::remove_file(&exe_file);
    std::fs::write(&ks_file, src).unwrap();

    let build = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args([
            "build",
            ks_file.to_str().unwrap(),
            "-o",
            exe_file.to_str().unwrap(),
        ])
        .output()
        .expect("run ksc build");
    assert!(
        build.status.success(),
        "ksc build failed for {tag}:\nstderr:\n{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let out = Command::new(&exe_file).output().expect("run binary");
    assert!(
        out.status.success(),
        "{tag} failed with {:?}\nstdout:\n{}\nstderr:\n{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn task_group_and_thread_scope_reject_dangling_inner_borrows() {
    // Local declared inside `task_group g { ... }` is dropped BEFORE `g` waits -> UAF if borrowed.
    expect_compile_err(
        "tg_borrow_inner_local",
        r#"
fn main() {
    task_group g {
        let xs = List[i64].filled(16usize, 42)
        g.start(fn() {
            assert(xs[0usize] == 42)
        })
    }
}
"#,
        "data-race error",
    );

    // Local declared in an inner `if` block inside `task_group g` is dropped before `g` waits.
    expect_compile_err(
        "tg_borrow_inner_if_local",
        r#"
fn main() {
    task_group g {
        if true {
            let xs = List[i64].filled(16usize, 7)
            g.start(fn() {
                assert(xs[0usize] == 7)
            })
        }
    }
}
"#,
        "data-race error",
    );

    // Local declared inside `thread_scope` closure is dropped BEFORE `s` joins.
    expect_compile_err(
        "scope_borrow_inner_local",
        r#"
use std.thread.ThreadScope
use std.thread.thread_scope
fn main() {
    thread_scope(fn(s: ThreadScope) {
        let xs = List[i64].filled(16usize, 9)
        s.spawn(fn() {
            assert(xs[0usize] == 9)
        })
    })
}
"#,
        "data-race error",
    );
}

#[test]
fn guard_value_cannot_be_changed_while_a_closure_holds_the_guard() {
    expect_compile_err(
        "mutex_guard_moved_into_closure",
        r#"
use std.sync.Mutex
fn add(inout s: String, f: fn()) {
    f()
    s.push_str("!")
}
fn main() {
    let m = Mutex.new(String.from_str("hi"))
    var g = m.lock()
    add(&g.value_mut(), fn[move g]() { let _ = g.value().byte_len() })
}
"#,
        // The closure takes `g` after `value_mut` gave its place, so the place is what is wrong.
        "use of the place that `value_mut` returned after `g` was moved",
    );

    expect_compile_err(
        "rwlock_guard_captured_by_closure",
        r#"
use std.sync.RwLock
fn add(inout s: String, f: fn()) {
    f()
    s.push_str("!")
}
fn main() {
    let rw = RwLock.new(String.from_str("hi"))
    var g = rw.write()
    add(&g.value_mut(), fn[&g]() { g.value_mut() = String.from_str("bye") })
}
"#,
        "exclusivity violation",
    );
}

#[test]
fn map_and_set_into_iter_with_rc_rejected_across_threads() {
    expect_compile_err(
        "map_into_iter_rc_not_sendable",
        r#"
use std.rc.Rc
use std.thread.thread_spawn
fn main() {
    var m = Map[i64, Rc[i64]].new()
    let it = m.into_iter()
    let h = thread_spawn(fn[move it]() -> usize {
        var n: usize = 0usize
        for _ in it {
            n += 1usize
        }
        n
    })
    let _ = h.join()
}
"#,
        "Sendable",
    );

    expect_compile_err(
        "set_into_iter_rc_not_sendable",
        r#"
use std.rc.Rc
use std.thread.thread_spawn
type RcKey {
    r: Rc[i64],
}

impl Hash for RcKey {
    fn hash(self) -> u64 {
        self.r.get().wrapping_to_u64()
    }
}

impl Eq for RcKey {
    fn eq(self, rhs: RcKey) -> bool {
        self.r.get() == rhs.r.get()
    }
}

fn main() {
    var s = Set[RcKey].new()
    let it = s.into_iter()
    let h = thread_spawn(fn[move it]() -> usize {
        var n: usize = 0usize
        for _ in it {
            n += 1usize
        }
        n
    })
    let _ = h.join()
}
"#,
        "Sendable",
    );
}

#[test]
fn par_for_and_par_reduce_with_mixed_alignment_captures() {
    // Mixed u8 + i64 + List captures exercise struct field layout/index mapping in `__ParEnv`.
    let src = r#"
fn main() {
    par_set_threads(4usize)
    let flag: u8 = 3u8
    let xs = List[i64].filled(256usize, 2)
    let tag: u8 = 5u8
    let mult: i64 = 10
    var out = List[i64].filled(256usize, 0)

    par for i in 0usize..256usize {
        out[i] = xs[i] * mult + flag.to_i64() + tag.to_i64()
    }
    for i in 0usize..256usize {
        assert(out[i] == 28)
    }

    let total = par for i in 0usize..256usize reduce(+: 0) {
        xs[i] * mult + flag.to_i64() + tag.to_i64()
    }
    assert(total == 256 * 28)
}
"#;
    run_ok("par_mixed_caps", src);
}

#[test]
fn what_a_par_for_goes_over_is_made_once() {
    let src = r#"
@soa
@derive(Copy)
type Flat { x: i64, y: i64 }
fn part(inout n: i64, xs: Slice[i64]) -> Slice[i64] {
    n += 1
    xs[..]
}
fn main() {
    let xs = List[i64].filled(8, 1)
    var n = 0
    let s = par for x in part(&n, xs[..]) reduce(+: 0) { x }
    assert(s == 8 && n == 1)

    var flat = List[Flat].new()
    for i in 0..5 { flat.push(Flat(x: i, y: i * 10)) }
    let t = par for (i, v) in flat reduce(+: 0) { v.y * i.wrapping_to_i64() + v.x }
    assert(t == 310)

    let offsets = [0usize, 2, 4]
    var out = [0, 0, 0, 0]
    let run = fn[&out]() { par for (i, c) in out.split_at_offsets_mut(offsets) { c[checked 0] = i.wrapping_to_i64() + 7 } }
    run()
    assert(out[0] == 7 && out[2] == 8)
}
"#;
    run_ok("par_made_once", src);
}

#[test]
fn the_operator_of_a_reduction_is_checked_for_views() {
    let src = r#"
fn main() {
    let s = par for i in 0..4 reduce(fn(a: i64, b: i64) -> i64 {
        var t = "abc".to_string()
        let v = t.as_str()
        t = "longer than before".to_string()
        a + b + v.byte_len().wrapping_to_i64()
    }: 0) { i }
    assert(s > 0)
}
"#;
    expect_compile_err("reduce_view", src, "use of `v` after `t` changed");
}

#[test]
fn an_element_of_an_soa_list_cannot_be_captured() {
    for body in ["let f = fn() => q.x\nlet _ = f()", "let f = fn[move q]() => 1\nlet _ = f()", "let _ = par for i in 0..4 reduce(+: 0) { q.x + i }"] {
        let src = format!("@soa\ntype Q {{ x: i64, y: String }}\nfn main() {{\nlet qs = List[Q].new()\nfor q in qs {{ {body} }}\n}}\n");
        expect_compile_err("soa_element", &src, "cannot capture `q`: it is an element of an `@soa` list");
    }
}

#[test]
fn no_function_takes_both_functions_and_values() {
    for rest in ["", "let _ = f(fn(a) => a, 3)"] {
        let src = format!("fn f(g: fn(i64) -> i64, comptime n: i64) -> i64 {{ g(n) }}\nfn main() {{ {rest} }}\n");
        expect_compile_err("both", &src, "`f` cannot be called: no function takes both");
    }
}
