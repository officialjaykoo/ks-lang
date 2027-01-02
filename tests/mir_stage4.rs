use std::process::Command;

#[test]
fn pado_test_with_mir_executes_closures_boxed_fn_iterators_region_pool_rc_arc_and_threads() {
    let pado = env!("CARGO_BIN_EXE_pado");
    let dir = std::env::temp_dir().join(format!("pado_mir_s4_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.pa");
    std::fs::write(
        &src_path,
        r#"
use std.mem.Pool
use std.rc.Rc
use std.sync.Arc
use std.sync.AtomicI64
use std.sync.Mutex
use std.sync.Ordering
use std.thread.ThreadScope
use std.thread.thread_scope
use std.thread.thread_spawn
fn apply_twice(x: i64, f: fn(i64) -> i64) -> i64 {
    f(f(x))
}

fn make_adder(k: i64) -> Box[fn(i64) -> i64] {
    let owned = Box.new(k)
    Box.new(fn[move owned](x: i64) -> i64 {
        x + owned.value()
    })
}

@test
fn test_mir4_closures_and_boxed_fn() {
    let a0 = alloc_count()
    let d0 = dealloc_count()

    // Non-escaping by-ref and by-mut-ref captures.
    let base: i64 = 10
    assert(apply_twice(5, fn(x: i64) -> i64 => x + base) == 25)

    var acc: i64 = 0
    let add_acc = fn[&acc](x: i64) -> i64 {
        acc += x
        x
    }
    for i in 1..6 {
        let _ = apply_twice(i, add_acc)
    }
    assert(acc == 30)

    // Escaping move closure boxed into `Box[fn(..)]` + drop of captured `Box[i64]`.
    let add7 = make_adder(7)
    assert(add7(10) == 17)
    assert(add7(35) == 42)

    // Boxed closure with temporary aggregate argument (must drop without leak).
    let slen: Box[fn(String) -> usize] = Box.new(fn(s: String) -> usize => s.byte_len())
    var total_len: usize = 0usize
    for _i in 0..4 {
        total_len += slen(String.from_str("hello"))
    }
    assert(total_len == 20usize)

    // Ensure boxed closures & temps are dropped cleanly inside inner scope.
    let a1 = alloc_count()
    let d1 = dealloc_count()
    if true {
        let f = make_adder(99)
        assert(f(1) == 100)
    }
    assert(alloc_count() - a1 > 0usize)
    assert(alloc_count() - a1 == dealloc_count() - d1)
    assert(alloc_count() - a0 > 0usize)
}

@test
fn test_mir4_iterators_and_list_index() {
    let a0 = alloc_count()
    let d0 = dealloc_count()

    if true {
        var xs = List[i64].new()
        for i in 1..7 {
            xs.push(i)
        }
        // Direct List[T] indexing in MIR.
        assert(xs[checked 0usize] == 1)
        assert(xs[checked 5usize] == 6)

        // Iterator adapter chain: evens (2, 4, 6) * 10 => 20 + 40 + 60 = 120.
        var sum: i64 = 0
        for v in xs.iter().filter(fn(x: i64) -> bool => x % 2 == 0).map(fn(x: i64) -> i64 => x * 10) {
            sum += v
        }
        assert(sum == 120)
    }

    assert(alloc_count() - a0 > 0usize)
    assert(alloc_count() - a0 == dealloc_count() - d0)
}

@test
fn test_mir4_region_and_pool() {
    let a0 = alloc_count()
    let d0 = dealloc_count()

    let reg_sum = region r {
        var sum: i64 = 0
        for i in 0..16 {
            var b = r.alloc(i * 2)
            b.with_mut(fn(inout x) { x = x + 1 })
            sum += b.with_ref(fn(x) { x })
        }
        sum
    }
    // sum(2*i + 1, i=0..15) = 16^2 = 256
    assert(reg_sum == 256)
    assert(alloc_count() - a0 == dealloc_count() - d0)

    let a1 = alloc_count()
    let d1 = dealloc_count()
    if true {
        var p = Pool[i64].with_capacity(8usize)
        let h1 = p.insert(10)
        let h2 = p.insert(20)
        let _ = p.with_mut(h1, fn(inout x) { x += 5 })
        let v1 = match p.with_ref(h1, fn(x) { x }) {
            Some(v) => v
            None => -1
        }
        assert(v1 == 15)
        let removed = p.remove(h2)
        let r2 = match removed {
            Some(v) => v
            None => -1
        }
        assert(r2 == 20)
        // Stale handle must yield None.
        let stale = match p.with_ref(h2, fn(x) { x }) {
            Some(v) => v
            None => -99
        }
        assert(stale == -99)
    }
    assert(alloc_count() - a1 == dealloc_count() - d1)
}

@test
fn test_mir4_rc_and_arc() {
    let a0 = alloc_count()
    let d0 = dealloc_count()

    if true {
        var r1 = Rc.new(40i64)
        let r2 = r1.clone()
        assert(r1.with_ref(fn(x) { x }) == 40)
        assert(r2.with_ref(fn(x) { x }) == 40)

        // Shared: get_mut returns None.
        let gm_shared = match r1.get_mut(fn(inout x) {
            x += 1
            x
        }) {
            Some(v) => v
            None => -1
        }
        assert(gm_shared == -1)

        // Copy-on-write via make_mut detaches r1 from r2.
        r1.make_mut(fn(inout x) { x += 2 })
        assert(r1.with_ref(fn(x) { x }) == 42)
        assert(r2.with_ref(fn(x) { x }) == 40)

        // Now r1 is unique: get_mut succeeds.
        let gm_uniq = match r1.get_mut(fn(inout x) {
            x += 8
            x
        }) {
            Some(v) => v
            None => -1
        }
        assert(gm_uniq == 50)
        assert(r1.with_ref(fn(x) { x }) == 50)

        let a1 = Arc.new(123i64)
        let a2 = a1.clone()
        assert(a1.with_ref(fn(x) { x }) + a2.with_ref(fn(x) { x }) == 246)
    }

    assert(alloc_count() - a0 > 0usize)
    assert(alloc_count() - a0 == dealloc_count() - d0)
}

@test
fn test_mir4_threads_locks_and_task_group() {
    // 1. OS thread_spawn + join returning aggregate & scalar.
    let base: i64 = 100
    let h = thread_spawn(fn[move base]() -> i64 {
        base + 23
    })
    assert(h.join() == 123)

    // 2. Scoped threads + MutexGuard.value_mut + AtomicI64.
    let counter = AtomicI64.new(0)
    let mu = Mutex.new(List[i64].new())
    thread_scope(fn(s: ThreadScope) {
        for t in 0..4 {
            let tid = t
            s.spawn(fn[move tid]() {
                let _ = counter.fetch_add(10, Ordering.SeqCst)
                var g = mu.lock()
                g.value_mut().push(tid)
            })
        }
    })
    assert(counter.load(Ordering.SeqCst) == 40)
    let list_out = mu.into_inner()
    assert(list_out.len() == 4usize)

    // 3. task_group on shared work-stealing pool.
    let tg_sum = AtomicI64.new(0)
    task_group g {
        for k in 1..5 {
            let kv = k
            g.start(fn[move kv]() {
                let _ = tg_sum.fetch_add(kv, Ordering.SeqCst)
            })
        }
    }
    assert(tg_sum.load(Ordering.SeqCst) == 10)
}
"#,
    )
    .unwrap();

    // Verify all user functions lower to MIR.
    let chk = Command::new(pado)
        .args(["check", src_path.to_str().unwrap(), "--emit-mir"])
        .output()
        .expect("run pado check --emit-mir");
    let chk_out = String::from_utf8_lossy(&chk.stdout);
    let chk_err = String::from_utf8_lossy(&chk.stderr);
    assert!(
        chk.status.success(),
        "pado check --emit-mir failed\nstdout:\n{chk_out}\nstderr:\n{chk_err}"
    );
    assert!(
        chk_out.contains("fn apply_twice__"),
        "expected monomorphized `apply_twice__*` to lower to MIR:\n{chk_out}"
    );
    for fname in [
        "make_adder",
        "test_mir4_closures_and_boxed_fn",
        "test_mir4_iterators_and_list_index",
        "test_mir4_region_and_pool",
        "test_mir4_rc_and_arc",
        "test_mir4_threads_locks_and_task_group",
    ] {
        assert!(
            chk_out.contains(&format!("fn {fname}(")),
            "expected `{fname}` to lower to MIR:\n{chk_out}"
        );
    }

    // Compile and run via `--mir`.
    let out = Command::new(pado)
        .args(["test", "--mir", src_path.to_str().unwrap()])
        .output()
        .expect("run pado test --mir");
    let _ = std::fs::remove_dir_all(&dir);

    assert!(
        out.status.success(),
        "pado test --mir failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
}
