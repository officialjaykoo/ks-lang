/// A Tokio runtime with `KS_THREADS` workers, or one for each logical CPU.
pub fn runtime() -> tokio::runtime::Runtime {
    let mut b = tokio::runtime::Builder::new_multi_thread();
    if let Some(n) = std::env::var("KS_THREADS").ok().and_then(|n| n.parse().ok()) {
        b.worker_threads(n);
    }
    b.enable_all().build().unwrap()
}
