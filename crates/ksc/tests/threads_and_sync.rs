use std::process::Command;

fn run_ks(name: &str, src: &str) -> String {
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let dir = std::env::temp_dir().join(format!("ks_s2_sync_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.ks");
    std::fs::write(&src_path, src).unwrap();

    let out = Command::new(ksc)
        .args(["run", src_path.to_str().unwrap()])
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{name} failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn expect_err(name: &str, src: &str, code: &str) {
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let dir = std::env::temp_dir().join(format!("ks_s2_sync_err_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.ks");
    let exe_path = dir.join(if cfg!(windows) { "out.exe" } else { "out" });
    std::fs::write(&src_path, src).unwrap();

    let out = Command::new(ksc)
        .args(["build", src_path.to_str().unwrap(), "-o", exe_path.to_str().unwrap()])
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!out.status.success(), "{name} unexpectedly succeeded");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(code),
        "{name}: expected error code `{code}`, got:\n{stderr}"
    );
}

#[test]
fn thread_spawn_and_join_values() {
    let out = run_ks(
        "spawn_join",
        r#"
use std.thread.thread_spawn
fn main() {
    let base: i64 = 100
    var xs = List[i64].new()
    xs.push(1)
    xs.push(2)
    xs.push(3)
    xs.push(4)

    let h1 = thread_spawn(fn[move base, move xs]() -> i64 {
        var s = base
        for x in xs.iter() {
            s += x
        }
        s
    })

    let h2 = thread_spawn(fn() -> String {
        String.from_str("hello from worker")
    })

    let sum = h1.join()
    let msg = h2.join()
    let io = BlockingIo.new()
    io.println(f"{sum}".to_string().as_str())
    io.print(msg.as_str())
}
"#,
    );
    assert_eq!(out.trim(), "110\nhello from worker");
}

#[test]
fn scoped_threads_atomics_and_mutex_contention() {
    let out = run_ks(
        "scoped_mutex_atomic",
        r#"
use std.sync.AtomicI64
use std.sync.Mutex
use std.sync.Ordering
use std.thread.ThreadScope
use std.thread.thread_scope
fn main() {
    let counter = AtomicI64.new(0)
    let mu = Mutex.new(0i64)
    let list_mu = Mutex.new(List[i64].new())
    let shared_data = String.from_str("shared-readonly")

    thread_scope(fn(s: ThreadScope) {
        var t: i64 = 0
        while t < 4 {
            let tid = t
            s.spawn(fn[move tid]() {
                assert(shared_data.byte_len() == 15usize)
                var i: i64 = 0
                while i < 5000 {
                    let _ = counter.fetch_add(1, Ordering.Relaxed)
                    i += 1
                }
                var j: i64 = 0
                while j < 500 {
                    var g = mu.lock()
                    g.value_mut() += 1
                    j += 1
                }
                var lg = list_mu.lock()
                lg.value_mut().push(tid)
            })
            t += 1
        }
    })

    assert(counter.load(Ordering.SeqCst) == 20000)
    let mu_val = mu.into_inner()
    assert(mu_val == 2000)
    let final_list = list_mu.into_inner()
    assert(final_list.len() == 4usize)
    let io = BlockingIo.new()
    io.println(f"{counter.load(Ordering.SeqCst)}".to_string().as_str())
    io.println(f"{mu_val}".to_string().as_str())
    io.println(f"{final_list.len()}".to_string().as_str())
}
"#,
    );
    assert_eq!(out.trim(), "20000\n2000\n4");
}

#[test]
fn rwlock_and_all_atomic_types() {
    let out = run_ks(
        "rwlock_atomics",
        r#"
use std.sync.AtomicBool
use std.sync.AtomicPtr
use std.sync.AtomicU64
use std.sync.AtomicUsize
use std.sync.Ordering
use std.sync.RwLock
use std.thread.ThreadScope
use std.thread.thread_scope
fn main() {
    let rw = RwLock.new(10i64)
    let readers_done = AtomicUsize.new(0usize)
    let flag = AtomicBool.new(false)
    let u64_a = AtomicU64.new(5u64)

    var target_a: i64 = 42
    var target_b: i64 = 99
    let ap = AtomicPtr[i64].new(ptr_of(&target_a))
    let prev_p = ap.swap(ptr_of(&target_b), Ordering.AcqRel)
    assert(prev_p.addr() == ptr_of(&target_a).addr())
    let cur_p = ap.load(Ordering.Acquire)
    assert(unsafe { cur_p.read() } == 99)

    match ap.compare_exchange(ptr_of(&target_b), ptr_of(&target_a), Ordering.SeqCst, Ordering.Relaxed) {
        Ok(old) => assert(old.addr() == ptr_of(&target_b).addr()),
        Err(_) => assert(false),
    }
    assert(unsafe { ap.load(Ordering.SeqCst).read() } == 42)

    assert(u64_a.fetch_add(7u64, Ordering.SeqCst) == 5u64)
    assert(u64_a.fetch_sub(2u64, Ordering.SeqCst) == 12u64)
    assert(u64_a.load(Ordering.SeqCst) == 10u64)

    match flag.compare_exchange(false, true, Ordering.SeqCst, Ordering.Relaxed) {
        Ok(prev) => assert(!prev),
        Err(_) => assert(false),
    }
    assert(flag.load(Ordering.Acquire))

    thread_scope(fn(s: ThreadScope) {
        s.spawn(fn() {
            let rg = rw.read()
            assert(rg.value() == 10)
            let _ = readers_done.fetch_add(1usize, Ordering.Release)
        })
        s.spawn(fn() {
            let rg = rw.read()
            let v = rg.value() * 2
            assert(v == 20)
            let _ = readers_done.fetch_add(1usize, Ordering.Release)
        })
    })
    assert(readers_done.load(Ordering.Acquire) == 2usize)

    {
        var wg = rw.write()
        wg.value_mut() = 77
    }
    let out_v = rw.into_inner()
    assert(out_v == 77)
    BlockingIo.new().println(f"{out_v}".to_string().as_str())
}
"#,
    );
    assert_eq!(out.trim(), "77");
}

#[test]
fn rejection_data_race_safety_e0033() {
    // 1. Moving raw pointer `*T` to thread_spawn -> E0033
    expect_err(
        "send_raw_ptr",
        r#"
use std.thread.thread_spawn
fn main() {
    var x: i64 = 1
    let p = ptr_of(&x)
    let h = thread_spawn(fn[move p]() -> i64 { 0 })
    let _ = h.join()
}
"#,
        "E0033",
    );

    // 2. Unscoped thread_spawn borrowing outer local -> E0033
    expect_err(
        "spawn_borrow_outer",
        r#"
use std.thread.thread_spawn
fn main() {
    let x: i64 = 42
    let h = thread_spawn(fn() -> i64 { x })
    let _ = h.join()
}
"#,
        "E0033",
    );

    // 3. Scoped thread attempting mutable `&` capture -> E0033
    expect_err(
        "scope_mut_capture",
        r#"
use std.thread.ThreadScope
use std.thread.thread_scope
fn main() {
    var x: i64 = 0
    thread_scope(fn(s: ThreadScope) {
        s.spawn(fn[&x]() { x += 1 })
    })
}
"#,
        "E0033",
    );

    // 4. Scoped thread sharing non-Sync `*T` -> E0033
    expect_err(
        "scope_share_raw_ptr",
        r#"
use std.thread.ThreadScope
use std.thread.thread_scope
fn main() {
    var x: i64 = 1
    let p = ptr_of(&x)
    thread_scope(fn(s: ThreadScope) {
        s.spawn(fn() { let _ = p.is_null() })
    })
}
"#,
        "E0033",
    );

    // 5. Wrapping non-Sendable `*u8` in Mutex[*u8] -> E0033
    expect_err(
        "mutex_of_raw_ptr",
        r#"
use std.sync.Mutex
fn main() {
    let m = Mutex.new(Ptr[u8].null())
    let _ = m
}
"#,
        "E0033",
    );

    // 6. Returning MutexGuard from function (second-class escape) -> E0024
    expect_err(
        "mutex_guard_escape",
        r#"
use std.sync.Mutex
use std.sync.MutexGuard
fn bad(m: Mutex[i64]) -> MutexGuard[i64] {
    m.lock()
}
fn main() {}
"#,
        "E0024",
    );
}

#[test]
fn futex_mutex_high_contention_and_inline_fast_path() {
    let src = r#"
use std.sync.Mutex
use std.thread.ThreadScope
use std.thread.thread_scope
fn main() {
    let mu = Mutex.new(0i64)
    let mu2 = Mutex.new(0i64)
    let dropped_list_mu = Mutex.new(List[i64].new())

    {
        let g = mu.lock()
        match mu.try_lock() {
            Some(_) => assert(false),
            None => {}
        }
        let _ = g
    }
    match mu.try_lock() {
        Some(g) => {
            let _ = g
        }
        None => assert(false),
    }

    thread_scope(fn(s: ThreadScope) {
        var t: i64 = 0
        while t < 8 {
            let tid = t
            s.spawn(fn[move tid]() {
                var i: i64 = 0
                while i < 20000 {
                    var g = mu.lock()
                    g.value_mut() += 1
                    i += 1
                }
                var j: i64 = 0
                while j < 5000 {
                    var g2 = mu2.lock()
                    g2.value_mut() += 1
                    j += 1
                }
                var lg = dropped_list_mu.lock()
                lg.value_mut().push(tid)
            })
            t += 1
        }
    })

    let total1 = mu.into_inner()
    let total2 = mu2.into_inner()
    assert(total1 == 160000)
    assert(total2 == 40000)
    {
        let lg = dropped_list_mu.lock()
        let n = lg.value().len()
        assert(n == 8usize)
    }
    BlockingIo.new().println(f"{total1} {total2}".to_string().as_str())
}
"#;

    // Verify inline futex fast path + out-of-line slow-path helpers in unoptimized IR.
    let ast = ks_syntax::parse(src).expect("parse futex mutex test");
    let hir = ks_sema::check_module(&ast).expect("sema futex mutex test");
    let unopt_ir =
        ks_codegen::emit_unoptimized_ir(&ks_mir::lower_and_verify(&hir).expect("MIR"), "futex_mutex_test").expect("emit unopt IR");
    assert!(
        unopt_ir.contains("cmpxchg ptr ") && unopt_ir.contains("i32 0, i32 1 acquire monotonic"),
        "expected inline cmpxchg 0->1 fast path in IR"
    );
    assert!(
        unopt_ir.contains("atomicrmw xchg ptr ") && unopt_ir.contains("i32 0 release"),
        "expected inline atomicrmw xchg 0 release fast path in IR"
    );
    assert!(
        unopt_ir.contains("@__ks_mutex_lock_contended("),
        "expected out-of-line @__ks_mutex_lock_contended helper in IR"
    );
    assert!(
        unopt_ir.contains("@__ks_mutex_wake("),
        "expected out-of-line @__ks_mutex_wake helper in IR"
    );
    assert!(
        !unopt_ir.contains("@__ks_mutex_new("),
        "inline Mutex must not emit @__ks_mutex_new heap allocation"
    );

    let out = run_ks("futex_mutex_contention", src);
    assert_eq!(out.trim(), "160000 40000");
}

#[test]
fn mutex_64_byte_alignment_stack_struct_and_heap() {
    let src = r#"
use std.sync.Arc
use std.sync.Mutex
type Holder {
    tag: u8,
    mu: Mutex[i64],
}

fn main() {
    // 1. Stack locals separated by 1-byte locals.
    var pad0: u8 = 1u8
    var m1 = Mutex.new(1i64)
    var pad1: u8 = 2u8
    var m2 = Mutex.new(2i64)
    assert(ptr_of(&m1).addr() % 64usize == 0usize)
    assert(ptr_of(&m2).addr() % 64usize == 0usize)
    assert(pad0 == 1u8 && pad1 == 2u8)

    // 2. Struct field after a 1-byte field must sit at offset 64.
    var h = Holder(tag: 7u8, mu: Mutex.new(3i64))
    assert(ptr_of(&h).addr() % 64usize == 0usize)
    assert(ptr_of(&h.mu).addr() % 64usize == 0usize)
    assert(ptr_of(&h.mu).addr() - ptr_of(&h).addr() == 64usize)
    assert(h.tag == 7u8)

    // 3. Heap via Arc[Mutex[i64]].
    var a = Arc.new(Mutex.new(10i64))
    let a_addr = a.get_mut(fn(inout m) -> usize {
        ptr_of(&m).addr()
    })
    assert(a_addr.unwrap() % 64usize == 0usize)

    // 4. Heap via List[Mutex[i64]] across realloc growth.
    var xs = List[Mutex[i64]].new()
    var i: i64 = 0
    while i < 8 {
        xs.push(Mutex.new(i))
        i += 1
    }
    var prev_addr: usize = 0usize
    for elem in xs.iter_mut() {
        let addr = elem.with_mut(fn(inout m) -> usize {
            ptr_of(&m).addr()
        })
        assert(addr % 64usize == 0usize)
        if prev_addr != 0usize {
            assert(addr - prev_addr == 64usize)
        }
        prev_addr = addr
    }

    // 5. Heap via Box[Mutex[i64]] (alloc + dealloc with align 64).
    let b = Box.new(Mutex.new(42i64))
    let inner = b.into_inner().into_inner()
    assert(inner == 42)

    BlockingIo.new().println("mutex-align64-ok")
}
"#;

    let ast = ks_syntax::parse(src).expect("parse mutex align64 test");
    let hir = ks_sema::check_module(&ast).expect("sema mutex align64 test");
    let unopt_ir =
        ks_codegen::emit_unoptimized_ir(&ks_mir::lower_and_verify(&hir).expect("MIR"), "mutex_align64_test").expect("emit unopt IR");
    assert!(
        unopt_ir.contains("%Mutex__i64 = type { %UnsafeCell__u32, %UnsafeCell__i64, [48 x i8] }"),
        "expected Mutex[i64] to keep state and data together with tail padding to 64 B"
    );
    assert!(
        unopt_ir.contains("%Holder = type { i8, [63 x i8], %Mutex__i64 }"),
        "expected Holder to pad mu to offset 64"
    );
    assert!(
        unopt_ir.contains("alloca %Mutex__i64, align 64"),
        "expected stack Mutex[i64] alloca with align 64"
    );

    let out = run_ks("mutex_align64", src);
    assert_eq!(out.trim(), "mutex-align64-ok");
}
