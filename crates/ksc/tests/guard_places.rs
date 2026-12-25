//! `value` / `value_mut` on lock guards, `Box` and `RegionBox`, and the channels built on them.

use std::process::Command;

fn ksc(tag: &str, cmd: &str, src: &str) -> (bool, String) {
    let dir = std::env::temp_dir().join(format!("ks_guard_places_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ks_file = dir.join("t.ks");
    std::fs::write(&ks_file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args([cmd, "--error-format=json"])
        .arg(&ks_file)
        .output()
        .expect("run ksc");
    let _ = std::fs::remove_dir_all(&dir);
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text.replace("\r\n", "\n"))
}

const DROPPER: &str = r#"use std.sync.Arc
use std.sync.AtomicI64
use std.sync.Ordering
type D { n: i64, hits: Arc[AtomicI64] }
impl Drop for D { fn drop(inout self) { let _ = self.hits.with_ref(fn(h) => h.fetch_add(self.n, Ordering.SeqCst)) } }
"#;

#[test]
fn guards_and_boxes_give_places() {
    let src = r#"use std.sync.RwLock
type P { x: i64, xs: List[i64] }
fn bump(inout x: i64) { x += 100 }
fn size(p: P) -> usize { p.xs.len() }
fn main() {
    let io = BlockingIo.new()
    let rw = RwLock.new(P(x: 1, xs: List.new()))
    let written = {
        var w = rw.write()
        w.value_mut().x += 1
        w.value_mut().xs.push(7)
        bump(&w.value_mut().x)
        let line = f"{w.value().x} {size(w.value())}".to_string()
        w.value_mut() = P(x: 5, xs: List.new())
        w.value_mut().xs.push(8)
        line
    }
    io.println(written.as_str())
    let read = {
        let a = rw.read()
        let b = rw.read()
        f"{a.value().x + b.value().x} {a.value().xs[checked 0usize]} {b.value().x}".to_string()
    }
    io.println(read.as_str())
    var b = Box.new(P(x: 1, xs: List.new()))
    b.value_mut().xs.push(3)
    b.value_mut().x = b.value().x + 41
    var n = Box.new(Box.new(1))
    n.value_mut().value_mut() += 1
    io.println(f"{b.value().x} {b.value().xs.len()} {n.value().value()} {n.copy().get().get()}".to_string().as_str())
    region r {
        var p = r.alloc((1, 2))
        p.value_mut().0 += 10
        p.value_mut().1 = p.value().0 * 2
        io.println(f"{p.value().0} {p.value().1} {p.get().1}".to_string().as_str())
        p.set((7, 8))
        io.println(f"{p.value().0}".to_string().as_str())
    }
}
"#;
    assert_eq!(ksc("api", "run", src), (true, "102 1\n10 8 5\n42 1 2 2\n11 22 22\n7\n".to_string()));
}

/// `set`, an overwriting assignment, `swap` and the box itself each drop a value once.
#[test]
fn replaced_values_are_dropped_once() {
    let src = format!("{DROPPER}{}", r#"use std.sync.Arc
use std.sync.AtomicI64
use std.sync.Ordering
use std.sync.RwLock
fn main() {
    let hits = Arc.new(AtomicI64.new(0))
    {
        let mk = fn(n: i64) => D(n: n, hits: hits.clone())
        var b = Box.new(mk(1))
        b.set(mk(10))
        b.value_mut() = mk(100)
        let rw = RwLock.new(mk(1000))
        var g = rw.write()
        g.value_mut() = mk(10000)
        g.value_mut() = mk(100000)
        let old = g.swap(mk(1000000))
    }
    let total = hits.with_ref(fn(h) => h.load(Ordering.SeqCst))
    BlockingIo.new().println(f"{total}".to_string().as_str())
}
"#);
    assert_eq!(ksc("drops", "run", &src), (true, "1111111\n".to_string()));
}

#[test]
fn misuse_is_rejected() {
    let head = "use std.sync.RwLock\ntype P { x: i64, s: String }\nfn main() {\n    let rw = RwLock.new(P(x: 1, s: \"a\".to_string()))\n";
    for (tag, code, body) in [
        ("read_guard_write", "E0008", "let g = rw.read()\n    g.value().x = 2"),
        ("read_guard_mut", "E0004", "var g = rw.read()\n    g.value_mut().x = 2"),
        ("let_guard_mut", "E0008", "let g = rw.write()\n    g.value_mut().x = 2"),
        ("move_out", "E0011", "let g = rw.write()\n    let p = g.value()"),
        ("view_after_unlock", "E0041", "var v = \"\"\n    {\n        let g = rw.read()\n        v = g.value().s.as_str()\n    }\n    let n = v.byte_len()"),
        ("view_after_set", "E0041", "var b = Box.new(\"a\".to_string())\n    let v = b.value().as_str()\n    b.set(\"b\".to_string())\n    let n = v.byte_len()"),
        ("removed_guard_method", "place: read `g.value()`", "var g = rw.write()\n    g.with_mut(fn(inout p) { p.x = 2 })"),
        ("removed_read_guard_method", "place `g.value()`", "let g = rw.read()\n    let n = g.read_with(fn(p: P) -> i64 { p.x })"),
    ] {
        let (ok, out) = ksc(tag, "check", &format!("{head}    {body}\n}}\n"));
        assert!(!ok && out.contains(code), "`{tag}` wants {code}:\n{out}");
    }
}

/// Many senders and receivers on a small buffer: every value arrives or is dropped, once.
#[test]
fn channels_deliver_each_value_once() {
    let src = format!("{DROPPER}{}", r#"use std.sync.Arc
use std.sync.AtomicI64
use std.sync.Ordering
use std.sync.channel
use std.thread.thread_scope
fn main() {
    let io = BlockingIo.new()
    let hits = Arc.new(AtomicI64.new(0))
    let caps = [0usize, 1usize, 3usize]
    for c in 0usize..3usize {
        let cap = caps[c]
        let (tx, rx) = channel[D](cap)
        let got = AtomicI64.new(0)
        thread_scope(fn(s) {
            for t in 0..3 {
                let tx1 = tx.clone()
                let rx1 = rx.clone()
                let h = hits.clone()
                s.spawn(fn[move tx1, move h]() {
                    for i in 0..2000 {
                        match tx1.send(D(n: 1, hits: h.clone())) {
                            Ok(_) => {}
                            Err(_) => assert(false),
                        }
                    }
                })
                s.spawn(fn[move rx1]() {
                    for i in 0..1900 {
                        match rx1.recv() {
                            Ok(d) => { let _ = got.fetch_add(d.n, Ordering.SeqCst) }
                            Err(_) => assert(false),
                        }
                    }
                })
            }
            s.spawn(fn() {
                for i in 0..300 {
                    match rx.recv() { Ok(d) => {}, Err(_) => assert(false) }
                }
            })
        })
        io.println(f"{got.load(Ordering.SeqCst)}".to_string().as_str())
    }
    {
        let (tx, rx) = channel[D](0usize)
        let _ = tx.send(D(n: 100000, hits: hits.clone()))
        let _ = tx.send(D(n: 100000, hits: hits.clone()))
        let gone = { let r2 = rx.clone()
            r2.try_recv().is_ok() }
        var t2 = tx.clone()
        t2.close()
        match tx.send(D(n: 1000000, hits: hits.clone())) {
            Ok(_) => assert(false),
            Err(e) => io.println("closed"),
        }
        io.println(f"{gone}".to_string().as_str())
    }
    let total = hits.with_ref(fn(h) => h.load(Ordering.SeqCst))
    io.println(f"{total}".to_string().as_str())
}
"#);
    let want = "5700\n5700\n5700\nclosed\ntrue\n1218000\n";
    assert_eq!(ksc("channels", "run", &src), (true, want.to_string()));
}

/// Threads that sleep on a full or empty channel wake up for a value, a free slot and a close.
/// Values that are never received are dropped once.
#[test]
fn blocked_channel_threads_wake_up() {
    let src = format!("{DROPPER}{}", r#"use std.sync.Arc
use std.sync.AtomicI64
use std.sync.Ordering
use std.sync.channel
use std.thread.thread_scope
fn pause() {
    var x = AtomicI64.new(0)
    for i in 0..3000000 { let _ = x.fetch_add(1, Ordering.SeqCst) }
}
fn main() {
    let io = BlockingIo.new()
    // Ping-pong: each side sleeps until the other answers.
    {
        let (atx, arx) = channel[i64](1usize)
        let (btx, brx) = channel[i64](1usize)
        let last = AtomicI64.new(0)
        thread_scope(fn(s) {
            s.spawn(fn() {
                for i in 0..20000 {
                    let _ = atx.send(i)
                    last.store(brx.recv().unwrap(), Ordering.SeqCst)
                }
            })
            s.spawn(fn() {
                for i in 0..20000 {
                    let v = arx.recv().unwrap()
                    let _ = btx.send(v * 2)
                }
            })
        })
        io.println(f"{last.load(Ordering.SeqCst)}".to_string().as_str())
    }
    let hits = Arc.new(AtomicI64.new(0))
    let ends = AtomicI64.new(0)
    // Receivers sleep on an empty channel until the last sender is dropped.
    {
        let (tx, rx) = channel[D](5usize)
        thread_scope(fn(s) {
            for i in 0..3 {
                let r = rx.clone()
                s.spawn(fn[move r]() {
                    match r.recv() { Ok(_) => {}, Err(_) => { let _ = ends.fetch_add(1, Ordering.SeqCst) } }
                })
            }
            let t = tx.clone()
            s.spawn(fn[move t]() {
                pause()
                var t2 = t.clone()
                t2.close()
            })
        })
    }
    // Senders sleep on a full channel until it is closed; their values and the queued ones drop.
    {
        let (tx, rx) = channel[D](5usize)
        for i in 0..5 { let _ = tx.send(D(n: 1, hits: hits.clone())) }
        thread_scope(fn(s) {
            for i in 0..3 {
                let h = hits.clone()
                let t = tx.clone()
                s.spawn(fn[move t, move h]() {
                    match t.send(D(n: 100, hits: h.clone())) {
                        Ok(_) => {}
                        Err(_) => { let _ = ends.fetch_add(10, Ordering.SeqCst) }
                    }
                })
            }
            let t = tx.clone()
            s.spawn(fn[move t]() {
                pause()
                var t2 = t.clone()
                t2.close()
            })
        })
        // Closed, but what was queued can still be received.
        assert(rx.recv().is_ok())
        assert(rx.try_recv().is_ok())
    }
    // Several laps of a ring whose size is no power of two, then a drop in the middle of a lap.
    {
        let (tx, rx) = channel[D](6usize)
        for i in 0..10 {
            for k in 0..4 { let _ = tx.send(D(n: 10000, hits: hits.clone())) }
            for k in 0..4 { let _ = rx.recv() }
        }
        for k in 0..6 { let _ = tx.send(D(n: 10000, hits: hits.clone())) }
    }
    let total = hits.with_ref(fn(h) => h.load(Ordering.SeqCst))
    io.println(f"{ends.load(Ordering.SeqCst)} {total}".to_string().as_str())
}
"#);
    for _ in 0..5 {
        assert_eq!(ksc("wake", "run", &src), (true, "39998\n33 460305\n".to_string()));
    }
}

/// Unbounded channels link blocks of 31 values: every fill level drops its rest once, sleeping
/// receivers wake up, and a close that races with senders loses no value.
#[test]
fn unbounded_channel_blocks() {
    let src = format!("{DROPPER}{}", r#"use std.sync.Arc
use std.sync.AtomicI64
use std.sync.Ordering
use std.sync.channel
use std.thread.thread_scope
fn main() {
    let io = BlockingIo.new()
    let hits = Arc.new(AtomicI64.new(0))
    var put: i64 = 0
    let some = [0, 1, 30, 31, 32, 61, 62, 63, 99]
    for sent in 0..100 {
        for k in 0usize..9usize {
            let taken = some[k]
            if taken <= sent {
                let (tx, rx) = channel[D](0usize)
                for i in 0..sent { assert(tx.send(D(n: 1, hits: hits.clone())).is_ok()) }
                for i in 0..taken { assert(rx.try_recv().is_ok()) }
                if taken == sent { assert(rx.try_recv().is_err()) }
                put += sent
            }
        }
    }
    assert(hits.with_ref(fn(h) => h.load(Ordering.SeqCst)) == put)
    // Ping-pong: each side sleeps until the other answers.
    {
        let (atx, arx) = channel[i64](0usize)
        let (btx, brx) = channel[i64](0usize)
        let sum = AtomicI64.new(0)
        thread_scope(fn(s) {
            s.spawn(fn() {
                for i in 0..20000 {
                    let _ = atx.send(i)
                    let _ = sum.fetch_add(brx.recv().unwrap(), Ordering.SeqCst)
                }
            })
            s.spawn(fn() {
                for i in 0..20000 {
                    let v = arx.recv().unwrap()
                    let _ = btx.send(v * 2)
                }
            })
        })
        io.println(f"{sum.load(Ordering.SeqCst)}".to_string().as_str())
    }
    // One thread closes while others send and receive.
    let before = hits.with_ref(fn(h) => h.load(Ordering.SeqCst))
    let sends = AtomicI64.new(0)
    let good = AtomicI64.new(0)
    let got = AtomicI64.new(0)
    for round in 0..200 {
        let (tx, rx) = channel[D](0usize)
        thread_scope(fn(s) {
            for t in 0..3 {
                let h = hits.clone()
                s.spawn(fn[move h]() {
                    for i in 0..200 {
                        let _ = sends.fetch_add(1, Ordering.SeqCst)
                        if tx.send(D(n: 1, hits: h.clone())).is_ok() {
                            let _ = good.fetch_add(1, Ordering.SeqCst)
                        }
                    }
                })
                s.spawn(fn() {
                    while rx.recv().is_ok() {
                        let _ = got.fetch_add(1, Ordering.SeqCst)
                    }
                })
            }
            let t1 = tx.clone()
            s.spawn(fn[move t1, move round]() {
                var x = AtomicI64.new(0)
                for i in 0..round * 100 { let _ = x.fetch_add(1, Ordering.SeqCst) }
                var t2 = t1.clone()
                t2.close()
            })
        })
    }
    assert(good.load(Ordering.SeqCst) == got.load(Ordering.SeqCst))
    assert(hits.with_ref(fn(h) => h.load(Ordering.SeqCst)) - before == sends.load(Ordering.SeqCst))
    io.println("ok")
}
"#);
    for _ in 0..5 {
        assert_eq!(ksc("blocks", "run", &src), (true, "399980000\nok\n".to_string()));
    }
}
