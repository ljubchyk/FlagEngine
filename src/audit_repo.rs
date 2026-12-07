use crate::domain::{DomainEvent, EventPayload};
use rusqlite::{
    Connection, Error, Result, ToSql, Transaction, params,
    types::{FromSql, FromSqlError, FromSqlResult, ToSqlOutput, ValueRef},
};

impl ToSql for EventPayload {
    fn to_sql(&self) -> Result<ToSqlOutput<'_>> {
        let json =
            serde_json::to_string(self).map_err(|e| Error::ToSqlConversionFailure(Box::new(e)))?;
        Ok(ToSqlOutput::from(json))
    }
}

impl FromSql for EventPayload {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        let text = value.as_str()?;
        serde_json::from_str(text).map_err(|e| FromSqlError::Other(Box::new(e)))
    }
}

pub fn append(tx: &Transaction, event: &DomainEvent) -> Result<()> {
    tx.execute(
        "INSERT INTO audit (key, actor, payload, created_at)
         VALUES (?1, ?2, ?3, ?4)",
        params![
            event.key,
            event.actor,
            event.payload,
            event.occurred_at
        ],
    )?;
    Ok(())
}

pub fn find_by_key(
    conn: &Connection,
    key: &str,
    before: Option<i64>,
    limit: u32,
) -> Result<Vec<(i64, DomainEvent)>> {
    conn.prepare_cached(
        "SELECT id, key, actor, payload, created_at
        FROM audit
        WHERE key = ?1 AND id < ?2
        ORDER BY id DESC
        LIMIT ?3",
    )?
    .query_map(params![key, before.unwrap_or(i64::MAX), limit], |row| {
        Ok((
            row.get(0)?,
            DomainEvent {
                key: row.get(1)?,
                actor: row.get(2)?,
                payload: row.get(3)?,
                occurred_at: row.get(4)?,
            },
        ))
    })?
    .collect()
}