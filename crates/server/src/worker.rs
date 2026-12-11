use rusqlite::{Connection, Result, TransactionBehavior};
use std::sync::{
    Arc,
    mpsc::{Receiver, RecvTimeoutError},
};
use std::thread::JoinHandle;
use std::{thread, time::Duration};

use crate::db::apply_parameters;
use crate::handlers::notify_async_subscribers;
use crate::outbox_repo;
use crate::{cache::FlagCache, domain::now_ms};

const BATCH_SIZE: u32 = 50;

pub fn spawn_outbox_worker(
    db_path: &str,
    poll_interval: Duration,
    cache: Arc<FlagCache>,
    wake_rx: Receiver<()>,
) -> Result<JoinHandle<()>> {
    let mut conn = Connection::open(&db_path)?;
    apply_parameters(&conn)?;

    let handle = thread::spawn(move || {
        loop {
            match process_pending_messages(&mut conn, &cache) {
                Ok(true) => continue,
                Ok(false) => {}
                Err(e) => {
                    eprintln!("[OutboxWorker] Error processing batch: {}", e);
                    thread::sleep(poll_interval);
                }
            }

            match wake_rx.recv_timeout(poll_interval) {
                Ok(()) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break, // сервіс зник: зупиняємось
            }
        }
    });

    Ok(handle)
}

fn process_pending_messages(conn: &mut Connection, cache: &FlagCache) -> Result<bool> {
    let rows = outbox_repo::fetch_pending(conn, BATCH_SIZE)?;
    let fetched = rows.len();

    let mut events = Vec::with_capacity(fetched);
    let mut blocked = false;

    for item in rows {
        match item {
            Ok(event) => events.push(event),
            Err(bad) => {
                eprintln!("[OutboxWorker] queue is blocked: {bad}");
                blocked = true;
                break;
            }
        }
    }

    if events.is_empty() {
        return Ok(false);
    }

    cache.apply(&events);
    notify_async_subscribers(&events);

    let seqs: Vec<i64> = events.iter().map(|e| e.seq).collect();

    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    outbox_repo::mark_processed(&tx, &seqs, now_ms())?;
    tx.commit()?;

    Ok(!blocked && fetched >= BATCH_SIZE as usize)
}
