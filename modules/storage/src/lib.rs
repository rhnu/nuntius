//! Per-user settings, delivery receipts and durable work for a single bot instance.

pub mod backup;
mod credentials;
mod delivery;
mod jobs;
mod users;

use std::{path::Path, sync::Arc, time::Duration};

use chacha20poly1305::{KeyInit, XChaCha20Poly1305};
pub use credentials::{Credential, SavedToken};
pub use delivery::{DeliveryIntent, DeliveryState};
pub use jobs::{Job, JobKind, Notice, Outcome, Task};
use nuntius_core::BotError;
use sqlx::{
    ConnectOptions, Sqlite, SqlitePool, Transaction,
    sqlite::{SqliteConnectOptions, SqlitePoolOptions, SqliteSynchronous},
};
use tokio::sync::Notify;
pub use users::{QuickReply, ReplyPage, Settings};

/// All clones share one small `SQLite` pool, one token key and one scheduler.
#[derive(Clone)]
pub struct Store {
    db: SqlitePool,
    cipher: Arc<XChaCha20Poly1305>,
    wakeup: Arc<Notify>,
}

impl Store {
    /// Initialize a new database or recover work interrupted by a previous process.
    ///
    /// # Errors
    /// Refuses transient databases, unsupported schemas and failed startup transactions.
    pub async fn open(url: &str, key: [u8; 32]) -> Result<Self, BotError> {
        let path = database_path(url)?;
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|error| BotError::Storage.context("create database directory", error))?;
        }

        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .synchronous(SqliteSynchronous::Full)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(2))
            .disable_statement_logging();

        let db = SqlitePoolOptions::new()
            .max_connections(2)
            .acquire_timeout(Duration::from_secs(3))
            .connect_with(options)
            .await
            .map_err(db_error("open SQLite database"))?;

        initialize(&db).await?;
        Ok(Self {
            db,
            cipher: Arc::new(XChaCha20Poly1305::new((&key).into())),
            wakeup: Arc::new(Notify::new()),
        })
    }

    /// Drain outstanding database operations and close all connections.
    pub async fn close(&self) { self.db.close().await; }

    /// Reserve the writer at the start of a multi-statement change to avoid read upgrades.
    async fn write(&self) -> Result<Transaction<'static, Sqlite>, BotError> {
        self.db
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(db_error("begin write transaction"))
    }

    /// Remove up to 100 old terminal rows per table, preserving unknown sends and active jobs.
    ///
    /// # Errors
    /// Fails if `SQLite` cannot commit both cleanup operations.
    pub async fn prune(&self, before: i64) -> Result<u64, BotError> {
        let mut tx = self.write().await?;
        let jobs = sqlx::query(
            "DELETE FROM jobs WHERE id IN (
                SELECT id FROM jobs WHERE finished_at <= ?
                ORDER BY finished_at LIMIT 100
            )",
        )
        .bind(before)
        .execute(&mut *tx)
        .await
        .map_err(db_error("prune completed jobs"))?;
        let deliveries = sqlx::query(
            "DELETE FROM deliveries WHERE id IN (
                SELECT id FROM deliveries
                WHERE state IN ('sent', 'rejected', 'compensated') AND finished_at <= ?
                    AND NOT EXISTS (SELECT 1 FROM jobs WHERE delivery_id = deliveries.id)
                ORDER BY finished_at LIMIT 100
            )",
        )
        .bind(before)
        .execute(&mut *tx)
        .await
        .map_err(db_error("prune resolved deliveries"))?;
        tx.commit().await.map_err(db_error("commit cleanup"))?;
        Ok(jobs.rows_affected() + deliveries.rows_affected())
    }
}

/// Use file paths only. URI parameters and `SQLite`'s special in-memory filenames
/// can turn durable deletion work into data that vanishes at process exit.
fn database_path(url: &str) -> Result<&Path, BotError> {
    url.strip_prefix("sqlite://")
        .filter(|path| {
            !path.trim().is_empty()
                && *path != ":memory:"
                && !path.starts_with("file:")
                && !path.contains('?')
        })
        .map(Path::new)
        .ok_or_else(|| {
            BotError::Storage.context(
                "invalid database location",
                anyhow::anyhow!("expected sqlite:// followed by a persistent file path"),
            )
        })
}

async fn initialize(db: &SqlitePool) -> Result<(), BotError> {
    // WAL is a persistent change. Refuse an unrelated database before setting it.
    let (app_id, version, populated, engine): (i64, i64, bool, String) = sqlx::query_as(
        "SELECT application_id, user_version, EXISTS(
                 SELECT 1 FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*'
             ), sqlite_version()
             FROM pragma_application_id, pragma_user_version",
    )
    .fetch_one(db)
    .await
    .map_err(db_error("identify SQLite database"))?;
    let create = match (app_id, version, populated) {
        (0, 0, false) => true,
        (0x4E55_4E54, 1, true) => false,
        _ => {
            return Err(BotError::Storage.context(
                "open database",
                anyhow::anyhow!(
                    "unrecognized database identity {app_id} or schema version {version}"
                ),
            ));
        },
    };
    let journal: String = sqlx::query_scalar("PRAGMA journal_mode = WAL")
        .fetch_one(db)
        .await
        .map_err(db_error("enable SQLite WAL"))?;
    if journal != "wal" {
        return Err(BotError::Storage.context("open database", anyhow::anyhow!("WAL unavailable")));
    }
    let mut tx = db
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(db_error("begin recovery"))?;
    if create {
        sqlx::raw_sql(include_str!("schema.sql"))
            .execute(&mut *tx)
            .await
            .map_err(db_error("initialize SQLite schema"))?;
    }

    // Delivery POSTs are never replayed. Private views lose their owners on restart.
    let interrupted = sqlx::query(
        "UPDATE deliveries SET state = 'unknown', finished_at = unixepoch()
         WHERE state = 'in_flight'",
    )
    .execute(&mut *tx)
    .await
    .map_err(db_error("recover interrupted deliveries"))?;
    let notices = sqlx::query(
        "UPDATE jobs SET finished_at = unixepoch(), failure = 'unknown',
             attempts = attempts + 1, content = NULL
         WHERE kind = 'notify' AND finished_at IS NULL AND due_at IS NULL",
    )
    .execute(&mut *tx)
    .await
    .map_err(db_error("recover interrupted notifications"))?;
    let released = sqlx::query(
        "UPDATE jobs SET due_at = unixepoch()
         WHERE kind = 'private' AND finished_at IS NULL AND due_at > unixepoch()",
    )
    .execute(&mut *tx)
    .await
    .map_err(db_error("release interrupted private responses"))?;
    tx.commit().await.map_err(db_error("commit recovery"))?;
    tracing::info!(sqlite = %engine, released = released.rows_affected(), "storage ready");
    if interrupted.rows_affected() != 0 || notices.rows_affected() != 0 {
        tracing::warn!(
            deliveries = interrupted.rows_affected(),
            notifications = notices.rows_affected(),
            "interrupted sends require manual review"
        );
    }
    Ok(())
}

fn db_error(operation: &'static str) -> impl FnOnce(sqlx::Error) -> BotError {
    move |source| BotError::Storage.context(operation, source)
}

/// Restrict retries to contention and temporary failures. `SQLite`'s low byte is the primary code.
pub fn is_transient(error: &BotError) -> bool {
    match error
        .cause()
        .and_then(anyhow::Error::downcast_ref::<sqlx::Error>)
    {
        Some(sqlx::Error::PoolTimedOut) => true,
        Some(sqlx::Error::Io(io)) => matches!(
            io.kind(),
            std::io::ErrorKind::Interrupted
                | std::io::ErrorKind::WouldBlock
                | std::io::ErrorKind::TimedOut
        ),
        Some(sqlx::Error::Database(db)) => db
            .code()
            .and_then(|code| code.parse::<u32>().ok())
            .is_some_and(|code| matches!(code & 0xFF, 5 | 6)),
        _ => false,
    }
}

#[cfg(test)]
mod tests;
