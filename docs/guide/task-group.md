# Parallel tasks

`task_group`: different tasks at once, also recursive ones.

`g.start(...)` puts a task on the threads of `par for`; the block waits for all of them. Groups can be nested. What a task may capture is as in a `thread_scope` ([threads](threads.md)), and what it captured cannot be changed, moved or dropped before the block ends (E0033). Do not hold a lock around a group whose tasks take it.

```ks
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

## Tasks that wait

With `IocpIo` (Windows), a task that waits for the network, for `io.sleep` or for the end of a group gives its thread to other tasks, so thousands of them can wait at once. The code is the same as for `BlockingIo`: whatever takes `io: Io` may wait. To share `io` with tasks, ask for `Sync` too.

```ks
fn nap_all[I: Io + Sync](io: I) {
    task_group g {
        for _ in 0..1000 {
            g.start(fn() { io.sleep(Duration.from_millis(5u64)) })
        }
    }
}

fn main() {
    let io = IocpIo.new()
    let start = io.now()
    nap_all(io)
    assert(io.now().since(start) < Duration.from_secs(4u64))
}
```

A function that waits cannot call itself (E0058), and the body of a `par for` cannot wait (E0059). Files, the console and the locks still block the thread.

<!-- also: task, tasks, fork, async, await -->
