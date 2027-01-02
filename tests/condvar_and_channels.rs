use std::process::Command;

fn pado_bin() -> &'static str {
    env!("CARGO_BIN_EXE_pado")
}

#[test]
fn condvar_and_channels_work_across_threads() {
    let tmp = std::env::temp_dir().join("pado_test_condvar_and_channels");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let src = r#"
use std.sync.AtomicI64
use std.sync.AtomicUsize
use std.sync.Condvar
use std.sync.Mutex
use std.sync.Ordering
use std.sync.TryRecvError
use std.sync.channel
use std.thread.thread_scope
@test
fn condvar_notify_one_handoff() {
    let mu = Mutex[bool].new(false)
    let cv = Condvar.new()

    thread_scope(fn(s) {
        s.spawn(fn() {
            var g = mu.lock()
            while !g.value() {
                cv.wait[bool](&g)
            }
            assert(g.value())
        })
        s.spawn(fn() {
            var g = mu.lock()
            g.value_mut() = true
            cv.notify_one()
        })
    })
}

@test
fn unbounded_channel_spsc_and_close() {
    let (tx, rx) = channel[i64](0usize)

    // Empty try_recv returns Empty
    match rx.try_recv() {
        Err(e) => match e {
            TryRecvError.Empty => {}
            _ => assert(false),
        }
        _ => assert(false),
    }

    let sum = AtomicI64.new(0)
    thread_scope(fn(s) {
        s.spawn(fn() {
            var i: i64 = 1
            while i <= 100 {
                match tx.send(i) {
                    Ok(_) => {}
                    Err(_) => assert(false),
                }
                i += 1
            }
            var tx_mut = tx.clone()
            tx_mut.close()
        })
        s.spawn(fn() {
            loop {
                match rx.recv() {
                    Ok(v) => {
                        let _ = sum.fetch_add(v, Ordering.Relaxed)
                    }
                    Err(_) => break,
                }
            }
        })
    })
    assert(sum.load(Ordering.Acquire) == 5050)
}

@test
fn bounded_channel_backpressure_and_try_recv() {
    let (tx, rx) = channel[i64](4usize)
    let total = AtomicI64.new(0)

    thread_scope(fn(s) {
        s.spawn(fn() {
            var i: i64 = 1
            while i <= 200 {
                match tx.send(i) {
                    Ok(_) => {}
                    Err(_) => assert(false),
                }
                i += 1
            }
            var tx_mut = tx.clone()
            tx_mut.close()
        })
        s.spawn(fn() {
            loop {
                match rx.recv() {
                    Ok(v) => {
                        let _ = total.fetch_add(v, Ordering.Relaxed)
                    }
                    Err(_) => break,
                }
            }
        })
    })
    assert(total.load(Ordering.Acquire) == 20100)

    // After close + drain, try_recv returns Disconnected
    match rx.try_recv() {
        Err(e) => match e {
            TryRecvError.Disconnected => {}
            _ => assert(false),
        }
        _ => assert(false),
    }
}

@test
fn channel_owned_string_mpmc() {
    let (tx, rx) = channel[String](4usize)
    let total_len = AtomicUsize.new(0usize)
    let count = AtomicI64.new(0)

    thread_scope(fn(s) {
        let tx1 = tx.clone()
        let tx2 = tx.clone()
        s.spawn(fn[move tx1]() {
            var i: i64 = 0
            while i < 20 {
                let msg = String.from_str("hello")
                match tx1.send(move msg) {
                    Ok(_) => {}
                    Err(_) => assert(false),
                }
                i += 1
            }
        })
        s.spawn(fn[move tx2]() {
            var i: i64 = 0
            while i < 20 {
                let msg = String.from_str("world!")
                match tx2.send(move msg) {
                    Ok(_) => {}
                    Err(_) => assert(false),
                }
                i += 1
            }
        })
        s.spawn(fn() {
            var received: i64 = 0
            while received < 40 {
                match rx.recv() {
                    Ok(v) => {
                        let _ = total_len.fetch_add(v.byte_len(), Ordering.Relaxed)
                        let _ = count.fetch_add(1, Ordering.Relaxed)
                        received += 1
                    }
                    Err(_) => break,
                }
            }
        })
    })
    assert(count.load(Ordering.Acquire) == 40)
    assert(total_len.load(Ordering.Acquire) == 220usize)
}
"#;

    let pado_path = tmp.join("cv_chan.pa");
    std::fs::write(&pado_path, src).unwrap();

    let out = Command::new(pado_bin())
        .args(["test", pado_path.to_str().unwrap()])
        .output()
        .expect("run pado test cv_chan.pa");
    assert!(
        out.status.success(),
        "condvar_and_channels tests failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let _ = std::fs::remove_dir_all(&tmp);
}
