use std.io.EventedIo
use std.sync.AtomicI64
use std.sync.Ordering
use std.time.Duration

fn nap(io: Io, n: i64) -> i64 {
    match io.sleep(Duration.from_secs(1000u64)) {
        Err(IoError.Canceled) => -n,
        _ => n,
    }
}

fn soon(io: Io, n: i64) -> i64 {
    match io.sleep(Duration.from_millis(4u64)) {
        Ok(_) => n,
        Err(_) => -n,
    }
}

fn fail() -> Result[i64, IoError] { Err(IoError.NotFound) }

// `?` leaves the group, so the others stop.
fn by_try[I: Io + Sync](io: I, sum: AtomicI64) -> Result[i64, IoError] {
    task_group g {
        for i in 1..4 { g.start(fn[move i]() { let _ = sum.fetch_add(nap(io, i), Ordering.Relaxed) }) }
        let n = fail()?
        Ok(n)
    }
}

fn by_return[I: Io + Sync](io: I, sum: AtomicI64) -> Result[i64, IoError] {
    task_group g {
        g.start(fn() { let _ = sum.fetch_add(nap(io, 5), Ordering.Relaxed) })
        if sum.load(Ordering.Relaxed) > -100 { return Err(IoError.TimedOut) }
    }
    Ok(0)
}

// These are no errors, so the tasks go on to their end.
fn by_ok[I: Io + Sync](io: I, sum: AtomicI64) -> Result[i64, IoError] {
    task_group g {
        for i in 1..4 { g.start(fn[move i]() { let _ = sum.fetch_add(soon(io, i), Ordering.Relaxed) }) }
        if sum.load(Ordering.Relaxed) > -100 { return Ok(1) }
    }
    Ok(2)
}

fn by_break[I: Io + Sync](io: I, sum: AtomicI64) -> Result[i64, IoError] {
    for k in 0..2 {
        task_group g {
            g.start(fn() { let _ = sum.fetch_add(soon(io, 10), Ordering.Relaxed) })
            if k == 0 { continue }
            break
        }
    }
    Ok(3)
}

// The error of a task is a value: only what the body makes of it stops the others.
fn by_child[I: Io + Sync](io: I, sum: AtomicI64) -> Result[i64, IoError] {
    task_group g {
        g.start(fn() { let _ = sum.fetch_add(soon(io, 100), Ordering.Relaxed) })
        let t = g.start(fn() => fail())
        let _ = t.wait(io)
    }
    task_group g {
        g.start(fn() { let _ = sum.fetch_add(nap(io, 1000), Ordering.Relaxed) })
        let t = g.start(fn() => fail())
        let n = t.wait(io)?
        Ok(n)
    }
}

// Cleanup may wait, and a shield too, with what is started there.
fn cleans[I: Io + Sync](io: I, sum: AtomicI64) -> Result[i64, IoError] {
    defer { let _ = sum.fetch_add(soon(io, 1), Ordering.Relaxed) }
    errdefer {
        task_group g {
            for i in 0..3 { g.start(fn() { let _ = sum.fetch_add(soon(io, 10), Ordering.Relaxed) }) }
        }
    }
    let n = cancel_shield {
        task_group g {
            let a = g.start(fn() => soon(io, 100))
            let b = g.start(fn() => cancel_shield { soon(io, 1000) })
            a.wait(io) + b.wait(io)
        }
    }
    let _ = sum.fetch_add(n, Ordering.Relaxed)
    // The shield ends on every way out.
    for i in 0..3 {
        cancel_shield {
            if i == 0 { continue }
            if i == 1 { break }
        }
    }
    let r = cancel_shield { fail() }
    assert(r.is_err())
    io.sleep(Duration.from_secs(1000u64))?
    Ok(n)
}

fn early[I: Io + Sync](io: I) -> Result[i64, IoError] {
    cancel_shield {
        io.sleep(Duration.from_millis(1u64))?
        let _ = fail()?
    }
    Ok(1)
}

// A task that goes on until it is canceled, and one that the body waits for before that.
fn ticks[I: Io + Sync](io: I) -> i64 {
    var sum = 0
    for i in 0..20 {
        task_group g {
            let clock = g.start(fn() -> i64 {
                while io.sleep(Duration.from_micros(300u64)).is_ok() {}
                1
            })
            let work = g.start(fn() -> i64 {
                let _ = io.sleep(Duration.from_micros(500u64))
                2
            })
            sum += work.wait(io)
            clock.cancel()
            sum += clock.wait(io)
        }
    }
    sum
}

// A loop runs to its end, whatever thread a part of it is on.
fn loops[I: Io + Sync](io: I) -> i64 {
    var n = 0
    task_group g {
        let t = g.start(fn() -> i64 {
            // It can be done before the body cancels it.
            while io.sleep(Duration.from_micros(100u64)).is_ok() {}
            let ok = par for _ in 0..2000 reduce(+: 0) {
                if io.check_canceled().is_ok() { 1 } else { 0 }
            }
            if io.check_canceled().is_err() { ok } else { -1 }
        })
        t.cancel()
        n = t.wait(io)
    }
    n
}

fn test[I: Io + Sync](io: I) {
    let sum = AtomicI64.new(0)
    assert(by_try(io, sum).is_err())
    io.println(f"try {sum.swap(0, Ordering.Relaxed)}")
    assert(by_return(io, sum).is_err())
    io.println(f"return {sum.swap(0, Ordering.Relaxed)}")
    assert(by_ok(io, sum).is_ok())
    io.println(f"ok {sum.swap(0, Ordering.Relaxed)}")
    assert(by_break(io, sum).is_ok())
    io.println(f"break {sum.swap(0, Ordering.Relaxed)}")
    assert(by_child(io, sum).is_err())
    io.println(f"child {sum.swap(0, Ordering.Relaxed)}")
    task_group g {
        let t = g.start(fn() -> bool {
            let r = cleans(io, sum)
            // `early` left a shield with an error, and is canceled again behind it.
            let e = early(io)
            r.is_err() && e.is_err() && io.check_canceled().is_err()
        })
        t.cancel()
        // One task alone.
        let other = g.start(fn() => soon(io, 7))
        io.println(f"clean {t.wait(io)} {sum.swap(0, Ordering.Relaxed)} {other.wait(io)}")
    }
    io.println(f"ticks {ticks(io)} loops {loops(io)}")
    // The body of a group is not one of its tasks.
    task_group g {
        g.cancel_all()
        g.cancel_all()
        let late = g.start(fn() => nap(io, 3))
        io.println(f"body {soon(io, 1)} {late.wait(io)}")
    }
}

fn main() { test(EventedIo.new()) }
