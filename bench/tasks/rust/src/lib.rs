/// A Tokio runtime with `PADO_THREADS` workers, or one for each logical CPU.
pub fn runtime() -> tokio::runtime::Runtime {
    let mut b = tokio::runtime::Builder::new_multi_thread();
    if let Some(n) = std::env::var("PADO_THREADS").ok().and_then(|n| n.parse().ok()) {
        b.worker_threads(n);
    }
    b.enable_all().build().unwrap()
}
