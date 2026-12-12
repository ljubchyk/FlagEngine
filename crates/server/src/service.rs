use evaluator::{Rule, Value};
use rusqlite::TransactionBehavior;
use std::sync::Arc;
use std::sync::mpsc::SyncSender;

use crate::app_error::AppError;
use crate::domain::DomainEvent;
use crate::flag_repo::FlagFilter;
use crate::handlers::notify_sync_subscribers;
use crate::snapshot::Snapshot;
use crate::{audit_repo, flag_repo, outbox_repo};
use crate::{db::DbPool, domain::Flag};

#[derive(Debug)]
pub struct AuditPage {
    pub events: Vec<DomainEvent>,
    pub next_before: Option<i64>,
}

pub struct FlagService {
    pool: DbPool,
    waker: SyncSender<()>,
}

impl FlagService {
    pub fn new(pool: DbPool, waker: SyncSender<()>) -> Self {
        Self { pool, waker }
    }

    fn wake_worker(&self) {
        // Повний канал означає, що сповіщення вже чекає, тож помилку ігноруємо.
        let _ = self.waker.try_send(());
    }

    pub fn create_flag(&self, key: String, actor: String) -> Result<(), AppError> {
        let (flag, event) = Flag::create(key, actor)?;

        let mut conn = self.pool.get()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        flag_repo::insert(&tx, &flag)?;
        notify_sync_subscribers(&tx, &event)?;

        tx.commit()?;
        self.wake_worker();
        Ok(())
    }

    pub fn enable_flag(&self, key: String, actor: String) -> Result<(), AppError> {
        let mut conn = self.pool.get()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let mut flag = flag_repo::find(&tx, &key)?.ok_or(AppError::FlagNotFound(key))?;

        if let Some(event) = flag.enable(actor)? {
            flag_repo::update(&tx, &flag)?;
            notify_sync_subscribers(&tx, &event)?;

            tx.commit()?;
            self.wake_worker();
        }

        Ok(())
    }

    pub fn disable_flag(&self, key: String, actor: String) -> Result<(), AppError> {
        let mut conn = self.pool.get()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let mut flag = flag_repo::find(&tx, &key)?.ok_or(AppError::FlagNotFound(key))?;

        if let Some(event) = flag.disable(actor)? {
            flag_repo::update(&tx, &flag)?;
            notify_sync_subscribers(&tx, &event)?;

            tx.commit()?;
            self.wake_worker();
        }

        Ok(())
    }

    pub fn archive_flag(&self, key: String, actor: String) -> Result<(), AppError> {
        let mut conn = self.pool.get()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let mut flag = flag_repo::find(&tx, &key)?.ok_or(AppError::FlagNotFound(key))?;

        if let Some(event) = flag.archive(actor) {
            flag_repo::update(&tx, &flag)?;
            notify_sync_subscribers(&tx, &event)?;

            tx.commit()?;
            self.wake_worker();
        }

        Ok(())
    }

    #[expect(dead_code, reason = "called by the rule editor (step 6)")]
    pub fn set_flag_rules(
        &self,
        key: String,
        actor: String,
        rules: Vec<Rule>,
        default: Value,
    ) -> Result<(), AppError> {
        let mut conn = self.pool.get()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let mut flag = flag_repo::find(&tx, &key)?.ok_or(AppError::FlagNotFound(key))?;

        if let Some(event) = flag.set_rules(rules, default, actor)? {
            flag_repo::update(&tx, &flag)?;
            notify_sync_subscribers(&tx, &event)?;

            tx.commit()?;
            self.wake_worker();
        }

        Ok(())
    }

    pub fn find_flag(&self, key: &str) -> Result<Option<Flag>, AppError> {
        let conn = self.pool.get()?;
        Ok(flag_repo::find(&conn, key)?)
    }

    pub fn find_flags(&self, filter: FlagFilter) -> Result<Vec<Flag>, AppError> {
        let conn = self.pool.get()?;
        Ok(flag_repo::find_all(&conn, filter)?)
    }

    pub fn find_audit(
        &self,
        key: &str,
        before: Option<i64>,
        limit: u32,
    ) -> Result<AuditPage, AppError> {
        let conn = self.pool.get()?;
        let limit = limit.clamp(1, 100);

        let mut audit = audit_repo::find_by_key(&conn, key, before, limit + 1)?;
        let next_before = if audit.len() > limit as usize {
            audit.truncate(limit as usize);
            audit.last().map(|(id, _)| *id)
        } else {
            None
        };

        Ok(AuditPage {
            events: audit.into_iter().map(|(_, event)| event).collect(),
            next_before,
        })
    }

    pub fn load_snapshot(&self) -> Result<Snapshot, AppError> {
        let mut conn = self.pool.get()?;
        let tx = conn.transaction()?;

        let version = outbox_repo::last_seq(&tx)?;
        let flags = flag_repo::find_all(&tx, FlagFilter::default())?
            .iter()
            .filter_map(Flag::to_config)
            .map(|c| (c.key.clone(), Arc::new(c)))
            .collect();

        Ok(Snapshot { version, flags })
    }
}
