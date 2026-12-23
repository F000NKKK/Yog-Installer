//! An exclusive reservation held from planning through journal completion.

use super::progress::Cancel;
use std::sync::{Arc, Mutex};
use substrate_lock::Locked;

#[derive(Default)]
pub struct OperationGate {
    current: Arc<Mutex<Option<Cancel>>>,
}

/// The reservation moves into the worker and automatically releases on all exits.
pub struct Operation {
    current: Arc<Mutex<Option<Cancel>>>,
    cancel: Cancel,
}

impl OperationGate {
    /// Acquire before reading installed state so a stale plan cannot race a write.
    pub fn start(&self) -> Result<Operation, String> {
        let mut current = self.current.locked();
        if current.is_some() {
            return Err("Another operation is running.".into());
        }
        let cancel = Cancel::default();
        *current = Some(cancel.clone());
        Ok(Operation {
            current: Arc::clone(&self.current),
            cancel,
        })
    }

    pub fn running(&self) -> bool {
        self.current.locked().is_some()
    }

    /// The current operation's controls, not an ownership reservation.
    pub fn control(&self) -> Option<Cancel> {
        self.current.locked().clone()
    }
}

impl Operation {
    pub fn cancel(&self) -> &Cancel {
        &self.cancel
    }
}

impl Drop for Operation {
    fn drop(&mut self) {
        *self.current.locked() = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn exclusive_through_preflight_worker_and_cleanup() {
        let gate = OperationGate::default();
        let operation = gate.start().unwrap();
        assert!(gate.running());
        assert!(gate.start().is_err());
        let (entered_tx, entered_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            entered_tx.send(()).unwrap();
            done_rx.recv().unwrap();
            assert!(operation.cancel().is_cancelled());
            drop(operation);
        });
        entered_rx.recv().unwrap();
        assert!(gate.start().is_err());
        let old = gate.control().unwrap();
        old.cancel();
        done_tx.send(()).unwrap();
        worker.join().unwrap();
        assert!(!gate.running());
        let next = gate.start().unwrap();
        assert!(!next.cancel().is_cancelled());
        old.cancel();
        assert!(!next.cancel().is_cancelled());
        drop(next);
        assert!(!gate.running());
    }

    #[test]
    fn failed_preflight_releases_without_manual_finish() {
        fn preflight(gate: &OperationGate) -> Result<(), String> {
            let _reservation = gate.start()?;
            Err("invalid selection".into())
        }
        let gate = OperationGate::default();
        assert!(preflight(&gate).is_err());
        assert!(!gate.running());
        assert!(gate.start().is_ok());
    }
}
