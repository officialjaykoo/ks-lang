use std::process::Command;

fn run_ksc_test(name: &str, src: &str) {
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let dir = std::env::temp_dir().join(format!("ks_rev_rt_abi_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.ks");
    std::fs::write(&src_path, src).unwrap();

    let out = Command::new(ksc)
        .args(["test", src_path.to_str().unwrap()])
        .output()
        .expect("run ksc test");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{name}: ksc test failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
}

#[test]
fn enum_align_matches_abi_and_overaligned_closure_capture_works() {
    let src = r#"
@align(32)
type Aligned32 {
    a: i64,
    b: i64,
    c: i64,
    d: i64,
}

@test
fn test_enum_align_and_closure() {
    var pad0: u8 = 1u8
    var o1: Option[u8] = Some(42u8)
    var pad1: u8 = 2u8
    var o2: Option[i32] = Some(99i32)
    var pad2: u8 = 3u8
    var o3: Option[Simd[f64, 4]] = Some(Simd[f64, 4].splat(3.5))
    assert(ptr_of(&o1).addr() % 8usize == 0usize)
    assert(ptr_of(&o2).addr() % 8usize == 0usize)
    assert(ptr_of(&o3).addr() % 8usize == 0usize)
    assert(pad0 == 1u8 && pad1 == 2u8 && pad2 == 3u8)

    var pad3: u8 = 4u8
    let v = Aligned32(a: 10, b: 20, c: 30, d: 40)
    var f = fn[move v](x: i64) -> i64 {
        v.a + v.b + v.c + v.d + x
    }
    assert(ptr_of(&f).addr() % 32usize == 0usize)
    assert(pad3 == 4u8)
    assert(f(5) == 105)
}
"#;
    run_ksc_test("enum_align_and_closure", src);
}

#[test]
fn concurrent_os_threads_running_par_for_reduce_do_not_race_on_deque0() {
    let src = r#"
use std.sync.AtomicI64
use std.sync.Ordering
use std.thread.ThreadScope
use std.thread.thread_scope
@test
fn test_concurrent_external_par_for() {
    let total = AtomicI64.new(0)
    var round: i64 = 0
    while round < 4 {
        thread_scope(fn(s: ThreadScope) {
            var t: i64 = 0
            while t < 4 {
                s.spawn(fn() {
                    let sum = par for i in 0..2000 reduce(+: 0i64) {
                        i
                    }
                    let _ = total.fetch_add(sum, Ordering.Relaxed)
                })
                t += 1
            }
            let main_sum = par for i in 0..2000 reduce(+: 0i64) {
                i
            }
            let _ = total.fetch_add(main_sum, Ordering.Relaxed)
        })
        round += 1
    }
    // 4 rounds * 5 threads * (1999 * 2000 / 2) = 20 * 1999000 = 39980000
    assert(total.load(Ordering.SeqCst) == 39980000)
}
"#;
    run_ksc_test("concurrent_external_par_for", src);
}
