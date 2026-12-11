use arc_swap::ArcSwap;
use std::sync::Arc;

use crate::outbox_repo::OutboxEvent;
use crate::snapshot::Snapshot;

pub struct FlagCache {
    current: ArcSwap<Snapshot>,
}

impl FlagCache {
    pub fn new() -> Self {
        Self { current: ArcSwap::from_pointee(Snapshot::empty()) }
    }

    // pub fn load(&self) -> Arc<Snapshot> {
    //     self.current.load_full()
    // }

    pub fn store(&self, snapshot: Snapshot) {
        self.current.store(Arc::new(snapshot));
    }

    /// Called only from the worker, so the "load -> modify -> swap" sequence
    /// never races with another writer.
    pub fn apply(&self, events: &[OutboxEvent]) {
        if events.is_empty() {
            return;
        }

        let mut next = Snapshot::clone(&self.current.load());
        for event in events {
            next.apply(event);
        }

        self.store(next);
    }
}