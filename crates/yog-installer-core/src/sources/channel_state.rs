//! An immutable catalog and release generation shared by each operation.

use super::catalog::Catalog;
use super::latest::Latest;
use std::sync::{Arc, Mutex};
use substrate_lock::Locked;

pub struct ChannelSnapshot {
    pub catalog: Catalog,
    pub latest: Latest,
}

pub struct ChannelState {
    current: Mutex<Arc<ChannelSnapshot>>,
    refresh: Mutex<()>,
}

impl ChannelState {
    pub fn new(catalog: Catalog) -> Self {
        Self {
            current: Mutex::new(Arc::new(ChannelSnapshot {
                catalog,
                latest: Latest::default(),
            })),
            refresh: Mutex::new(()),
        }
    }

    /// Retain the same generation through detection, planning and execution.
    pub fn snapshot(&self) -> Arc<ChannelSnapshot> {
        Arc::clone(&self.current.locked())
    }

    /// Readers keep using the old generation during I/O. Serializing refreshes
    /// also prevents an older request overwriting a newer completed refresh.
    pub fn refresh(&self, load: impl FnOnce() -> ChannelSnapshot) {
        let _refresh = self.refresh.locked();
        let next = Arc::new(load());
        *self.current.locked() = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::releases::Release;
    use std::sync::mpsc;

    #[test]
    fn refresh_publishes_all_metadata_atomically_and_preserves_old_readers() {
        let state = ChannelState::new(Catalog::built_in());
        let initial = state.snapshot();
        let rev = initial.catalog.revision;
        let (entered_tx, entered_rx) = mpsc::channel();
        let (finish_tx, finish_rx) = mpsc::channel();
        std::thread::scope(|scope| {
            let published = &state;
            scope.spawn(move || {
                published.refresh(|| {
                    let mut catalog = Catalog::built_in();
                    catalog.revision = rev + 1;
                    let latest = Latest {
                        newest: [("entry".into(), Release::bare("2.0.0"))].into(),
                        parallel: [("entry".into(), vec![Release::bare("2.0.0")])].into(),
                        apt_releases: [("entry".into(), Release::bare("2.0.0"))].into(),
                        problems: vec!["generation two".into()],
                        ..Default::default()
                    };
                    entered_tx.send(()).unwrap();
                    finish_rx.recv().unwrap();
                    ChannelSnapshot { catalog, latest }
                });
            });
            entered_rx.recv().unwrap();
            let during = state.snapshot();
            assert!(Arc::ptr_eq(&initial, &during));
            assert!(during.latest.newest.is_empty());
            assert!(during.latest.parallel.is_empty());
            assert!(during.latest.apt_releases.is_empty());
            assert!(during.latest.problems.is_empty());
            assert!(state.refresh.try_lock().is_err());
            finish_tx.send(()).unwrap();
        });
        let after = state.snapshot();
        assert_eq!(after.catalog.revision, rev + 1);
        assert_eq!(after.latest.newest["entry"].version, "2.0.0");
        assert_eq!(after.latest.parallel["entry"][0].version, "2.0.0");
        assert_eq!(after.latest.apt_releases["entry"].version, "2.0.0");
        assert_eq!(after.latest.problems, ["generation two"]);
        assert_eq!(initial.catalog.revision, rev);
        assert!(initial.latest.newest.is_empty());
    }
}
