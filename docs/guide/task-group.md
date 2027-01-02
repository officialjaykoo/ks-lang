# Parallel tasks

`task_group`: different tasks at once, also recursive ones.

`g.start(...)` puts a task on the threads of `par for`; the block waits for all of them. Groups can be nested. What a task may capture is as in a `thread_scope` ([threads](threads.md)), and what it captured cannot be changed, moved or dropped before the block ends (E0033). Do not hold a lock around a group whose tasks take it.

```pado
use std.sync.AtomicI64
use std.sync.Ordering
fn main() {
    let total = AtomicI64.new(0)

    task_group g {
        for i in 1..9 {
            let v = i
            g.start(fn[move v]() {
                let _ = total.fetch_add(v * v, Ordering.Relaxed)
            })
        }
    }

    assert(total.load(Ordering.SeqCst) == 204)
}
```

## Results

If the closure returns a value, `g.start` returns a `Task[T]`. `t.wait(io)` waits and takes the result; without it the result is dropped. A result may not borrow, and a `Task` stays in the function that started it.

```pado
fn count(io: Io, words: List[String]) -> usize {
    let half = words.len() / 2
    task_group g {
        let a = g.start(fn() {
            words[checked ..half].iter().map(fn(w) => w.byte_len()).sum()
        })
        let b = words[checked half..].iter().map(fn(w) => w.byte_len()).sum()
        a.wait(io) + b
    }
}

fn main() {
    var words = List[String].new()
    for i in 0..10 { words.push(f"w{i}".to_string()) }
    assert(count(BlockingIo.new(), words) == 20)
}
```

## Tasks that wait

With `EventedIo`, a task that waits for the network, for `io.sleep`, for another task or for the end of a group gives its thread to other tasks, so thousands of them can wait at once. The code is the same as for `BlockingIo`: whatever takes `io: Io` may wait. To share `io` with tasks, ask for `Sync` too.

```pado

use std.io.EventedIo
use std.time.Duration
fn nap_all[I: Io + Sync](io: I) {
    task_group g {
        for _ in 0..1000 {
            g.start(fn() { let _ = io.sleep(Duration.from_millis(5u64)) })
        }
    }
}

fn main() {
    let io = EventedIo.new()
    let start = io.now()
    nap_all(io)
    assert(io.now().since(start) < Duration.from_secs(4u64))
}
```

The other waits have a method that takes the `io`: `recv_on(io)` and `send_on(io, v)` of [channels](channels.md), `wait_on(io, &guard)` of a [condvar](condvar.md) and `join_on(io)` of [threads](threads.md). Those without it block the thread, so a function that waits may not call them (E0060).

## Canceling

`t.cancel()` asks a task to stop, `g.cancel_all()` all tasks of a group. Then their waits with an `Io` return the error `Canceled`, also every later one, and `?` carries it out. The group still waits until they have ended. If an error leaves the block of a group (`?` or `return Err(..)`), that cancels its other tasks.

```pado
use std.time.Duration

// Works until it is canceled.
fn count(io: Io) -> i64 {
    var n = 0
    while io.sleep(Duration.from_millis(1u64)).is_ok() { n += 1 }
    let saved = cancel_shield { io.sleep(Duration.from_millis(1u64)) }
    assert(saved.is_ok())
    n
}

fn main() {
    let io = BlockingIo.new()
    task_group g {
        let counter = g.start(fn() => count(io))
        let work = g.start(fn() => io.sleep(Duration.from_millis(10u64)).is_ok())
        assert(work.wait(io))
        counter.cancel()
        assert(counter.wait(io) >= 0)
    }
}
```

- A task can call `g.cancel_all()` for its own group, or one around it: the first one with a result stops the others. It is canceled too. Nothing else can be done there with a group (E0033).
- Waits inside `cancel_shield { ... }` go on as if nothing were canceled. A `defer` or `errdefer` that uses an `Io` is shielded by itself.
- Long work without a wait calls `io.check_canceled()?` now and then.
- What takes no `io` is not canceled: `recv()`, `send(v)`, `join()`, locks. `t.wait(io)` waits to the end, but cancels the task it waits for if its own is canceled.
- Only a task whose closure returns a value has a `Task`, so return one to cancel or wait for a single task.
- After a canceled read or write, close the stream. `BlockingIo` cannot interrupt a network call that has begun.

A function that waits cannot call itself (E0058), and the body of a `par for` cannot wait (E0059). Files, the console and the locks still block the thread, so no lock may be held during a wait (E0043).

<!-- also: task, tasks, fork, async, await, cancel, canceled, cancel_shield -->
