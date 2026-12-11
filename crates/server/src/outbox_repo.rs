use crate::domain::DomainEvent;
use rusqlite::{
    Connection, Error, Result, ToSql, Transaction, params,
    types::ToSqlOutput,
    types::{FromSql, FromSqlError, FromSqlResult, ValueRef},
};

pub struct OutboxEvent {
    pub seq: i64,
    pub event: DomainEvent,
}

#[derive(Debug, thiserror::Error)]
#[error("outbox event #{seq} is unreadable: {source}")]
pub struct UnreadableEvent {
    pub seq: i64,
    #[source]
    pub source: rusqlite::Error,
}

pub type PendingItem = std::result::Result<OutboxEvent, UnreadableEvent>;

impl ToSql for DomainEvent {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        let json =
            serde_json::to_string(self).map_err(|e| Error::ToSqlConversionFailure(Box::new(e)))?;
        Ok(ToSqlOutput::from(json))
    }
}

impl FromSql for DomainEvent {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        let text = value.as_str()?;
        serde_json::from_str(text).map_err(|e| FromSqlError::Other(Box::new(e)))
    }
}

pub fn enqueue(tx: &Transaction, event: &DomainEvent) -> Result<i64> {
    tx.execute(
        "INSERT INTO outbox (payload) VALUES (?1)",
        params![event],
    )?;

    Ok(tx.last_insert_rowid())
}

pub fn fetch_pending(conn: &Connection, limit: u32) -> Result<Vec<PendingItem>> {
    let mut stmt = conn.prepare_cached(
        "SELECT seq, payload FROM outbox WHERE processed_at IS NULL ORDER BY seq LIMIT ?1",
    )?;

    let rows = stmt.query_map(params![limit], |row| {
        let seq: i64 = row.get(0)?;

        let item = match row.get::<_, DomainEvent>(1) {
            Ok(event) => Ok(OutboxEvent { seq, event }),
            Err(source) => Err(UnreadableEvent { seq, source }),
        };

        Ok(item)
    })?;

    rows.collect()
}

pub fn mark_processed(tx: &Transaction, seqs: &[i64], at: i64) -> Result<()> {
    if seqs.is_empty() {
        return Ok(());
    }

    let mut stmt = tx.prepare_cached("UPDATE outbox SET processed_at = ?2 WHERE seq = ?1")?;
    for seq in seqs {
        stmt.execute(params![seq, at])?;
    }

    Ok(())
}

pub fn last_seq(conn: &Connection) -> Result<i64> {
    conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM outbox", [], |r| r.get(0))
}
