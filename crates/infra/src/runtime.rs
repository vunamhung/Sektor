use std::future::Future;
use std::sync::Arc;

use tokio::runtime::Runtime;

/// Shared multi-threaded Tokio runtime for background I/O and database work.
#[derive(Debug, Clone)]
pub struct AsyncRuntime {
    runtime: Arc<Runtime>,
}

impl AsyncRuntime {
    /// Builds a new multi-threaded Tokio runtime.
    pub fn new() -> Result<Self, anyhow::Error> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("sektor-worker")
            .build()?;
        Ok(Self {
            runtime: Arc::new(runtime),
        })
    }

    /// Spawns a future onto the background Tokio runtime.
    pub fn spawn<F>(&self, fut: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.runtime.spawn(fut);
    }

    /// Runs a blocking closure on Tokio's dedicated blocking thread pool.
    pub fn spawn_blocking<F>(&self, work: F)
    where
        F: FnOnce() + Send + 'static,
    {
        self.runtime.spawn_blocking(work);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_runtime_handles_closed_channel_gracefully() {
        let rt = AsyncRuntime::new().expect("build runtime");
        let (tx, rx) = async_channel::bounded::<i32>(1);
        drop(rx);

        let (done_tx, done_rx) = std::sync::mpsc::channel();
        rt.spawn(async move {
            let send_result = tx.send(42).await;
            assert!(send_result.is_err());
            let _ = done_tx.send(());
        });

        done_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("background task should finish cleanly");
    }
}
