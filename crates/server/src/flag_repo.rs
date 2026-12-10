use crate::{
    app_error::AppError,
    db::Json,
    domain::{Flag, FlagStatus},
};
use evaluator::{Rule, Value};
use rusqlite::{
    Connection,
    Error::SqliteFailure,
    OptionalExtension, Result, Row, ToSql, Transaction, params,
    types::{FromSql, FromSqlError, FromSqlResult, ToSqlOutput, ValueRef},
};

impl ToSql for FlagStatus {
    fn to_sql(&self) -> Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::from(self.as_str()))
    }
}

impl FromSql for FlagStatus {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        let s = value.as_str()?;
        FlagStatus::try_from(s).map_err(|err| FromSqlError::Other(err.into()))
    }
}

#[derive(Default)]
pub enum FlagFilter {
    #[default]
    Active,
    Archived,
    All,
}

fn row_to_flag(row: &Row) -> Result<Flag> {
    let Json(rules): Json<Vec<Rule>> = row.get(3)?;
    let Json(default): Json<Value> = row.get(4)?;

    Ok(Flag::restore(
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        rules,
        default,
    ))
}

pub fn insert(tx: &Transaction, flag: &Flag) -> Result<(), AppError> {
    tx.execute(
        "INSERT INTO flags (key, status, updated_at, rules, default_value)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            flag.key(),
            flag.status(),
            flag.updated_at(),
            Json(flag.rules()),
            Json(flag.default())
        ],
    )
    .map_err(|err| {
        if let SqliteFailure(inner, _) = err
            && inner.code == rusqlite::ErrorCode::ConstraintViolation
        {
            return AppError::DuplicateKey(flag.key().to_owned());
        }

        AppError::Database(err)
    })?;

    Ok(())
}

pub fn update(tx: &Transaction, flag: &Flag) -> Result<()> {
    tx.execute(
        "UPDATE flags SET status = ?2, updated_at = ?3, rules = ?4, default_value = ?5 WHERE key = ?1",
        params![
            flag.key(),
            flag.status(),
            flag.updated_at(),
            Json(flag.rules()),
            Json(flag.default())
        ],
    )?;

    Ok(())
}

pub fn find(conn: &Connection, key: &str) -> Result<Option<Flag>> {
    conn.prepare_cached(
        "SELECT key, status, updated_at, rules, default_value FROM flags WHERE key = ?1",
    )?
    .query_row(params![key], row_to_flag)
    .optional()
}

pub fn find_all(conn: &Connection, filter: FlagFilter) -> Result<Vec<Flag>> {
    let where_closure = match filter {
        FlagFilter::Active => " WHERE status <> 'archived'",
        FlagFilter::Archived => " WHERE status = 'archived'",
        FlagFilter::All => "",
    };
    let sql = format!(
        "SELECT key, status, updated_at, rules, default_value FROM flags{} ORDER BY key",
        where_closure
    );
    conn.prepare_cached(&sql)?
        .query_map([], row_to_flag)?
        .collect()
}
