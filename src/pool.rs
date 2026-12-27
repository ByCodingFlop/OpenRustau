//! The worker threads.

use rayon::{ThreadPool, ThreadPoolBuilder};
use std::sync::OnceLock;

/// One worker per logical CPU, or OPENRUSTAU_THREADS of them. They keep normal
/// priority: callers block on them, so with a lower one any other program that
/// loads the CPU stalls the render.
pub fn pool() -> &'static ThreadPool {
    static P: OnceLock<ThreadPool> = OnceLock::new();
    P.get_or_init(|| {
        let n = std::env::var("OPENRUSTAU_THREADS")
            .ok()
            .and_then(|s| s.parse().ok())
            .filter(|n| (1..=256).contains(n))
            .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()));
        ThreadPoolBuilder::new()
            .num_threads(n)
            .thread_name(|i| format!("openrustau-{i}"))
            .build()
            .expect("thread pool")
    })
}
