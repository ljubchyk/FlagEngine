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