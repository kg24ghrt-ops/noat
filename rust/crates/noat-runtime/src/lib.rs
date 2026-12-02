//! NOAT background task coordination, worker lifecycle, channels,
//! Tokio orchestration where genuinely necessary.
//!
//! Tokio is used for sustained CPU-heavy work (shaping, layout, SDF
//! generation) via dedicated workers or blocking-task strategy — NOT
//! for GPU resource manipulation or per-operation spawning.
//!
//! Maintains one appropriately managed runtime, not one runtime per
//! JNI invocation.

use thiserror::Error;
use tokio::sync::{mpsc, oneshot};

/// Errors from runtime operations.
#[derive(Debug, Clone, Error)]
pub enum RuntimeError {
    #[error("runtime not started")]
    NotStarted,
    #[error("worker {0} already running")]
    WorkerAlreadyRunning(String),
    #[error("worker {0} not found")]
    WorkerNotFound(String),
    #[error("channel closed")]
    ChannelClosed,
    #[error("task cancelled")]
    TaskCancelled,
    #[error("timeout waiting for worker response")]
    Timeout,
    #[error("operation not implemented: {0}")]
    NotImplemented(String),
}

/// A message that can be sent to a background worker.
#[derive(Debug)]
pub enum WorkerMessage {
    ShapeText {
        text: String,
        reply: oneshot::Sender<Result<Vec<u8>, RuntimeError>>,
    },
    Layout {
        lines: Vec<u8>,
        reply: oneshot::Sender<Result<Vec<u8>, RuntimeError>>,
    },
    Shutdown,
}

/// A named background worker.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WorkerId(pub String);

/// Worker lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerState {
    Idle,
    Busy,
    Stopped,
}

/// Runtime: coordinates background workers and Tokio tasks.
///
/// Created with [`Runtime::new`]. Workers are started explicitly via
/// [`Runtime::start_worker`]. One runtime instance is shared across
/// the native layer, not created per JNI invocation.
pub struct Runtime {
    #[allow(dead_code)]
    rt: tokio::runtime::Runtime,
    workers: std::collections::HashMap<WorkerId, WorkerState>,
    tx: Option<mpsc::UnboundedSender<WorkerMessage>>,
}

impl Runtime {
    /// Create a new runtime with a single multi-threaded Tokio context.
    pub fn new() -> Result<Self, RuntimeError> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("noat-worker")
            .enable_all()
            .build()
            .map_err(|_e| RuntimeError::NotStarted)?;

        let (tx, mut rx) = mpsc::unbounded_channel::<WorkerMessage>();

        // Spawn the coordinator task that dispatches messages to workers.
        rt.spawn(async move {
            while let Some(msg) = rx.recv().await {
                match msg {
                    WorkerMessage::Shutdown => break,
                    WorkerMessage::ShapeText { text: _, reply } => {
                        let _ =
                            reply.send(Err(RuntimeError::NotImplemented("shape_text".to_string())));
                    }
                    WorkerMessage::Layout { lines: _, reply } => {
                        let _ = reply.send(Err(RuntimeError::NotImplemented("layout".to_string())));
                    }
                }
            }
        });

        Ok(Self {
            rt,
            workers: std::collections::HashMap::new(),
            tx: Some(tx),
        })
    }

    /// Start a named worker.
    pub fn start_worker(&mut self, id: WorkerId) -> Result<(), RuntimeError> {
        if self.workers.contains_key(&id) {
            return Err(RuntimeError::WorkerAlreadyRunning(id.0));
        }
        self.workers.insert(id, WorkerState::Idle);
        Ok(())
    }

    /// Stop a named worker.
    pub fn stop_worker(&mut self, id: &WorkerId) -> Result<(), RuntimeError> {
        if !self.workers.contains_key(id) {
            return Err(RuntimeError::WorkerNotFound(id.0.clone()));
        }
        self.workers.remove(id);
        Ok(())
    }

    /// Get the state of a worker.
    pub fn worker_state(&self, id: &WorkerId) -> Option<WorkerState> {
        self.workers.get(id).copied()
    }

    /// Submit a shaping task to a worker.
    pub fn submit_shape(
        &mut self,
        worker: &WorkerId,
        text: String,
    ) -> Result<oneshot::Receiver<Result<Vec<u8>, RuntimeError>>, RuntimeError> {
        if !self.workers.contains_key(worker) {
            return Err(RuntimeError::WorkerNotFound(worker.0.clone()));
        }

        let (reply_tx, reply_rx) = oneshot::channel();
        let msg = WorkerMessage::ShapeText {
            text,
            reply: reply_tx,
        };
        self.tx
            .as_ref()
            .ok_or(RuntimeError::NotStarted)?
            .send(msg)
            .map_err(|_| RuntimeError::ChannelClosed)?;

        Ok(reply_rx)
    }

    /// Submit a layout task to a worker.
    pub fn submit_layout(
        &mut self,
        worker: &WorkerId,
        lines: Vec<u8>,
    ) -> Result<oneshot::Receiver<Result<Vec<u8>, RuntimeError>>, RuntimeError> {
        if !self.workers.contains_key(worker) {
            return Err(RuntimeError::WorkerNotFound(worker.0.clone()));
        }

        let (reply_tx, reply_rx) = oneshot::channel();
        let msg = WorkerMessage::Layout {
            lines,
            reply: reply_tx,
        };
        self.tx
            .as_ref()
            .ok_or(RuntimeError::NotStarted)?
            .send(msg)
            .map_err(|_| RuntimeError::ChannelClosed)?;

        Ok(reply_rx)
    }

    /// Shutdown all workers and the runtime.
    pub fn shutdown(&mut self) -> Result<(), RuntimeError> {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(WorkerMessage::Shutdown);
        }
        self.workers.clear();
        Ok(())
    }

    pub fn worker_count(&self) -> usize {
        self.workers.len()
    }
}

impl Default for Runtime {
    fn default() -> Self {
        Self::new().expect("Tokio runtime creation should succeed on host")
    }
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_new_and_worker_lifecycle() {
        let mut rt = Runtime::new().unwrap();
        assert_eq!(rt.worker_count(), 0);

        let id = WorkerId("shaper".to_string());
        rt.start_worker(id.clone()).unwrap();
        assert_eq!(rt.worker_count(), 1);
        assert_eq!(rt.worker_state(&id), Some(WorkerState::Idle));

        rt.stop_worker(&id).unwrap();
        assert_eq!(rt.worker_count(), 0);
    }

    #[test]
    fn start_duplicate_worker_errors() {
        let mut rt = Runtime::new().unwrap();
        let id = WorkerId("dup".to_string());
        rt.start_worker(id.clone()).unwrap();
        let result = rt.start_worker(id);
        assert!(result.is_err());
        matches!(
            result.unwrap_err(),
            RuntimeError::WorkerAlreadyRunning { .. }
        );
    }

    #[test]
    fn stop_nonexistent_worker_errors() {
        let mut rt = Runtime::new().unwrap();
        let id = WorkerId("missing".to_string());
        let result = rt.stop_worker(&id);
        assert!(result.is_err());
        matches!(result.unwrap_err(), RuntimeError::WorkerNotFound { .. });
    }

    #[test]
    fn submit_shape_to_unknown_worker_errors() {
        let mut rt = Runtime::new().unwrap();
        let id = WorkerId("none".to_string());
        let result = rt.submit_shape(&id, "hello".to_string());
        assert!(result.is_err());
        matches!(result.unwrap_err(), RuntimeError::WorkerNotFound { .. });
    }

    #[test]
    fn submit_shape_and_receive() {
        let mut rt = Runtime::new().unwrap();
        let id = WorkerId("shaper".to_string());
        rt.start_worker(id.clone()).unwrap();

        let rx = rt.submit_shape(&id, "test text".to_string()).unwrap();
        let result = rt.rt.block_on(rx).unwrap();
        assert!(result.is_err());
        assert!(matches!(
            result.unwrap_err(),
            RuntimeError::NotImplemented(op) if op == "shape_text"
        ));
    }

    #[test]
    fn shutdown_clears_workers() {
        let mut rt = Runtime::new().unwrap();
        rt.start_worker(WorkerId("w1".to_string())).unwrap();
        rt.start_worker(WorkerId("w2".to_string())).unwrap();
        assert_eq!(rt.worker_count(), 2);
        rt.shutdown().unwrap();
        assert_eq!(rt.worker_count(), 0);
    }
}
