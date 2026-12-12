use evaluator::FlagConfig;
use std::{collections::HashMap, sync::Arc};

use crate::{domain::EventPayload, outbox_repo::OutboxEvent};

#[derive(Clone)]
pub struct Snapshot {
    pub version: i64, // seq of the last applied outbox event
    pub flags: HashMap<String, Arc<FlagConfig>>,
}

impl Snapshot {
    pub fn empty() -> Self {
        Self { version: 0, flags: HashMap::new() }
    }

    pub fn apply(&mut self, e: &OutboxEvent) {
        // Already accounted for: the snapshot was built from a DB state that
        // includes this event, or the worker got it again after a crash
        // before mark_processed.
        if e.seq <= self.version {
            return;
        }

        let key = &e.event.key;

        match &e.event.payload {
            EventPayload::FlagCreated { enabled, rules, default } => {
                let config = FlagConfig {
                    key: key.clone(),
                    enabled: *enabled,
                    rules: rules.clone(),
                    default: default.clone(),
                };
                self.flags.insert(key.clone(), Arc::new(config));
            }
            EventPayload::FlagEnabled => self.update(key, |c| c.enabled = true),
            EventPayload::FlagDisabled => self.update(key, |c| c.enabled = false),
            EventPayload::FlagRulesUpdated { rules, default } => self.update(key, |c| {
                c.rules = rules.clone();
                c.default = default.clone();
            }),
            EventPayload::FlagArchived => {
                self.flags.remove(key);
            }
        }

        self.version = e.seq;
    }

    fn update(&mut self, key: &str, change: impl FnOnce(&mut FlagConfig)) {
        if let Some(config) = self.flags.get_mut(key) {
            // Copy-on-write: clones only if a reader still holds this Arc
            change(Arc::make_mut(config));
        }
    }
}

// Arc::make_mut дає copy-on-write: якщо конфіг ще тримає старий знімок (його щойно віддали читачеві через cache.load()), make_mut клонує FlagConfig і змінює копію, а читач і далі бачить незмінений оригінал. Якщо Arc ніхто більше не тримає, змінює на місці без копіювання. Для цього FlagConfig має виводити Clone.
// update для невідомого ключа нічого не робить. Така ситуація можлива, лише якщо подію про створення відсічено версією, а подія зміни ні, але через монотонність seq це неможливо. Мовчазний if let тут безпечніший за паніку, бо воркер не повинен падати на розбіжності знімка.
// FlagArchived видаляє ключ, бо архівні флаги в знімок не потрапляють (так само, як у to_config). remove повертає Option, його значення ми відкидаємо.
// Версія просувається в кінці й лише для застосованих подій, тож пропущена подія знімок не змінює взагалі.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::DomainEvent;
    use evaluator::Value;

    fn event(seq: i64, key: &str, payload: EventPayload) -> OutboxEvent {
        OutboxEvent {
            seq,
            event: DomainEvent {
                key: key.to_owned(),
                actor: "test".to_owned(),
                payload,
                occurred_at: 0,
            },
        }
    }

    fn created(seq: i64, key: &str) -> OutboxEvent {
        event(
            seq,
            key,
            EventPayload::FlagCreated { enabled: false, rules: vec![], default: Value::Bool(false) },
        )
    }

    #[test]
    fn skips_events_at_or_below_version() {
        let mut snapshot = Snapshot { version: 10, flags: HashMap::new() };

        snapshot.apply(&created(10, "f"));
        assert!(snapshot.flags.is_empty());
        assert_eq!(snapshot.version, 10);

        snapshot.apply(&created(11, "f"));
        assert!(snapshot.flags.contains_key("f"));
        assert_eq!(snapshot.version, 11);
    }

    #[test]
    fn enable_then_archive() {
        let mut snapshot = Snapshot::empty();
        snapshot.apply(&created(1, "f"));
        snapshot.apply(&event(2, "f", EventPayload::FlagEnabled));
        assert!(snapshot.flags["f"].enabled);

        snapshot.apply(&event(3, "f", EventPayload::FlagArchived));
        assert!(!snapshot.flags.contains_key("f"));
        assert_eq!(snapshot.version, 3);
    }

    #[test]
    fn reader_keeps_old_config_after_update() {
        let mut snapshot = Snapshot::empty();
        snapshot.apply(&created(1, "f"));

        let held = snapshot.flags["f"].clone(); // a reader holding the Arc
        snapshot.apply(&event(2, "f", EventPayload::FlagEnabled));

        assert!(!held.enabled);
        assert!(snapshot.flags["f"].enabled);
    }
}