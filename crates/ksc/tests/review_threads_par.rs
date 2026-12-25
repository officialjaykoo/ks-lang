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
        "use of moved value `g`",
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
