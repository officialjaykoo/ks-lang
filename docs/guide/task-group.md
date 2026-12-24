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

<!-- also: task, tasks, fork, async, await -->
