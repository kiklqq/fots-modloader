//! Lock-free MPSC queue for marshaling work onto the Unity main thread (`GameManager::Update`).

use crate::safety::guard_ffi;
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::sync::OnceLock;

type MainThreadTask = Box<dyn FnOnce() + Send + 'static>;

/// FIFO task queue drained once per frame on the Unity main thread.
pub struct MainThreadQueue {
    tx: Sender<MainThreadTask>,
    rx: Receiver<MainThreadTask>,
}

impl MainThreadQueue {
    pub fn new() -> Self {
        let (tx, rx) = unbounded();
        Self { tx, rx }
    }

    /// Enqueue a closure to run on the next main-thread frame.
    pub fn enqueue<F>(&self, f: F)
    where
        F: FnOnce() + Send + 'static,
    {
        let _ = self.tx.send(Box::new(f));
    }

    /// Execute all currently queued tasks in FIFO order, isolating panics per task.
    ///
    /// Returns the number of tasks drained.
    pub fn drain(&self) -> usize {
        let mut count = 0;
        while let Ok(task) = self.rx.try_recv() {
            guard_ffi("MainThreadQueue::task", (), task);
            count += 1;
        }
        count
    }

    pub fn len(&self) -> usize {
        self.rx.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rx.is_empty()
    }
}

impl Default for MainThreadQueue {
    fn default() -> Self {
        Self::new()
    }
}

static GLOBAL_QUEUE: OnceLock<MainThreadQueue> = OnceLock::new();

/// Access the process-wide `MainThreadQueue`.
pub fn global() -> &'static MainThreadQueue {
    GLOBAL_QUEUE.get_or_init(MainThreadQueue::new)
}

/// Enqueue a closure onto the global Unity main-thread queue.
pub fn enqueue_main_thread<F>(f: F)
where
    F: FnOnce() + Send + 'static,
{
    global().enqueue(f);
}

/// Drain the global Unity main-thread queue (called from `Proto.GameManager$$Update`).
pub fn drain_main_thread() -> usize {
    global().drain()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn preserves_fifo_order_and_isolates_panics() {
        let q = MainThreadQueue::new();
        let log = Arc::new(Mutex::new(Vec::<usize>::new()));

        for i in 0..10 {
            let log_clone = Arc::clone(&log);
            q.enqueue(move || {
                log_clone.lock().unwrap().push(i);
            });
            if i == 4 {
                q.enqueue(|| panic!("isolated task panic"));
            }
        }

        assert_eq!(q.len(), 11);
        let drained = q.drain();
        assert_eq!(drained, 11);
        assert!(q.is_empty());
        assert_eq!(*log.lock().unwrap(), (0..10).collect::<Vec<_>>());
    }
}
