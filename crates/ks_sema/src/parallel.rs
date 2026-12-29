//! Work that is independent for each function or file, on all cores.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// The stack of each thread. Expressions of the program nest, and so do the calls that read them.
const STACK: usize = 64 << 20;

/// The most threads that `map` uses, for `bench/mir`. 0 for all cores.
pub static MOST: AtomicUsize = AtomicUsize::new(0);

/// `f(0)`, `f(1)`.. up to `f(n - 1)`, in this order. A thread takes `grain` of them at a time, and
/// fewer than two of these run without another thread.
pub fn map<T: Send>(n: usize, grain: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let pieces = n.div_ceil(grain);
    let threads = match MOST.load(Ordering::Relaxed) {
        0 => std::thread::available_parallelism().map_or(1, usize::from),
        most => most,
    }
    .min(pieces);
    if threads < 2 {
        return (0..n).map(f).collect();
    }
    let next = AtomicUsize::new(0);
    let done: Mutex<Vec<(usize, Vec<T>)>> = Mutex::new(Vec::with_capacity(pieces));
    let work = || loop {
        let piece = next.fetch_add(1, Ordering::Relaxed);
        if piece >= pieces {
            break;
        }
        let out = (piece * grain..n.min((piece + 1) * grain)).map(&f).collect();
        done.lock().expect("no panic").push((piece, out));
    };
    std::thread::scope(|s| {
        // This thread does all of it if no other starts.
        for _ in 1..threads {
            let _ = std::thread::Builder::new().stack_size(STACK).spawn_scoped(s, work);
        }
        work();
    });
    let mut done = done.into_inner().expect("no panic");
    done.sort_unstable_by_key(|(piece, _)| *piece);
    done.into_iter().flat_map(|(_, out)| out).collect()
}

/// `f` for each of `items`, in their order, which it may change.
pub fn map_mut<I: Send, T: Send>(items: &mut [I], grain: usize, f: impl Fn(&mut I) -> T + Sync) -> Vec<T> {
    let items: Vec<Mutex<&mut I>> = items.iter_mut().map(Mutex::new).collect();
    map(items.len(), grain, |i| f(&mut items[i].lock().expect("each is used once")))
}
