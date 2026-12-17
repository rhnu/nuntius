//! A single scheduler excludes its running deletions from reads. Notifications are
//! claimed before dispatch so a crash cannot replay a potentially successful POST.

use nuntius_core::BotError;
use sqlx::{Row, SqliteConnection, sqlite::SqliteRow};
use tokio::sync::Notify;

use crate::{Credential, SavedToken, Store, credentials, db_error};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobKind {
    Delete,
    Private,
    Notify,
}

impl JobKind {
    fn name(self) -> &'static str {
        match self {
            Self::Delete => "delete",
            Self::Private => "private",
            Self::Notify => "notify",
        }
    }
}

/// The nonce is also the outbox deduplication key. Content is already localized.
pub struct Notice {
    pub id: String,
    pub user_id: u64,
    pub content: String,
}

/// Only bot-native messages are deleted without an interaction credential.
pub enum Task {
    Delete {
        user_id: u64,
        guild_id: Option<u64>,
        channel_id: u64,
        message_id: u64,
        locale: String,
        token: Option<SavedToken>,
    },
    Private(SavedToken),
    Notify(Notice),
}

pub struct Job {
    pub id: String,
    pub attempts: u32,
    pub task: Task,
    revision: i64,
}

pub enum Outcome {
    Done,
    RetryAt(i64),
    Failed {
        reason: &'static str,
        notice: Option<Notice>,
    },
}

impl Store {
    /// Wake the scheduler only after a new deadline is visible to readers.
    pub fn wakeup(&self) -> &Notify { &self.wakeup }

    /// Save the original response's deletion deadline, refreshing the credential on edits.
    ///
    /// # Errors
    /// Returns an error if the credential cannot be encrypted or the task cannot be saved.
    pub async fn save_private(
        &self,
        id: u64,
        credential: Credential<'_>,
        cleanup_at: i64,
    ) -> Result<(), BotError> {
        if id == 0 {
            return Err(BotError::InvalidResponse);
        }
        let id = format!("p:{id}");
        let token = credential.encrypt(&self.cipher, &id)?;
        let due = cleanup_at.min(credential.expires_at.saturating_sub(1));
        let result = sqlx::query(
            "INSERT INTO jobs (id, kind, due_at, token, expires_at)
             VALUES (?, 'private', ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
                 due_at = excluded.due_at, token = excluded.token,
                 expires_at = excluded.expires_at, revision = jobs.revision + 1
             WHERE jobs.finished_at IS NULL AND jobs.expires_at <= excluded.expires_at",
        )
        .bind(id)
        .bind(due)
        .bind(token)
        .bind(credential.expires_at)
        .execute(&self.db)
        .await
        .map_err(db_error("schedule private response cleanup"))?;
        if result.rows_affected() > 0 {
            self.wakeup.notify_one();
        }
        Ok(())
    }

    /// Retire the original menu even if pagination has refreshed its token.
    ///
    /// # Errors
    /// Reports failure to move an outstanding cleanup deadline.
    pub async fn close_private(&self, id: u64) -> Result<(), BotError> {
        let result = sqlx::query(
            "UPDATE jobs SET due_at = unixepoch(), revision = revision + 1
             WHERE id = ? AND kind = 'private' AND finished_at IS NULL",
        )
        .bind(format!("p:{id}"))
        .execute(&self.db)
        .await
        .map_err(db_error("close private menu"))?;
        if result.rows_affected() > 0 {
            self.wakeup.notify_one();
        }
        Ok(())
    }

    /// Queue a failure notice once, including when a previous insert's result was lost.
    ///
    /// # Errors
    /// Fails if the notification cannot be stored.
    pub async fn enqueue(&self, notice: &Notice) -> Result<(), BotError> {
        let mut conn = self
            .db
            .acquire()
            .await
            .map_err(db_error("acquire notification writer"))?;
        if insert_notice(&mut conn, notice).await? {
            self.wakeup.notify_one();
        }
        Ok(())
    }

    /// Find the earliest pending deadline without taking the writer.
    ///
    /// # Errors
    /// Fails if the schedule cannot be read.
    pub async fn next_due(
        &self,
        kind: JobKind,
        excluded: &[String],
    ) -> Result<Option<i64>, BotError> {
        sqlx::query_scalar(
            "SELECT due_at FROM jobs
             WHERE kind = ? AND finished_at IS NULL AND due_at IS NOT NULL
               AND id NOT IN (SELECT value FROM json_each(?))
             ORDER BY due_at, id LIMIT 1",
        )
        .bind(kind.name())
        .bind(exclusion_list(excluded)?)
        .fetch_optional(&self.db)
        .await
        .map_err(db_error("read next task deadline"))
    }

    /// Fetch work that fits in the scheduler's free slots.
    /// The scheduler must reserve each job ID until the external result is saved.
    ///
    /// # Errors
    /// Propagates read and decoding errors. Token errors remain local to their task.
    pub async fn due(
        &self,
        kind: JobKind,
        at: i64,
        limit: u32,
        excluded: &[String],
    ) -> Result<Vec<Job>, BotError> {
        let query = "SELECT j.id, j.attempts, j.revision, j.token, j.expires_at,
                            j.recipient, j.content, d.user_id, d.guild_id, d.channel_id,
                            d.message_id, d.locale
                     FROM jobs AS j LEFT JOIN deliveries AS d ON d.id = j.delivery_id
                     WHERE j.kind = ? AND j.finished_at IS NULL AND j.due_at <= ?
                       AND j.id NOT IN (SELECT value FROM json_each(?))
                     ORDER BY j.due_at, j.id LIMIT ?";
        sqlx::query(query)
            .bind(kind.name())
            .bind(at)
            .bind(exclusion_list(excluded)?)
            .bind(limit)
            .try_map(|row| self.decode_job(kind, &row))
            .fetch_all(&self.db)
            .await
            .map_err(db_error("read scheduled tasks"))
    }

    /// Mark only the actual message POST as non-replayable. Opening a private
    /// channel is idempotent and does not consume a notification on interruption.
    ///
    /// # Errors
    /// Reports an unavailable database or a superseded claim.
    pub async fn begin_notice(&self, job: &Job) -> Result<(), BotError> {
        let result = sqlx::query(
            "UPDATE jobs SET due_at = NULL
             WHERE id = ? AND revision = ? AND kind = 'notify'
               AND finished_at IS NULL AND due_at IS NOT NULL",
        )
        .bind(&job.id)
        .bind(job.revision)
        .execute(&self.db)
        .await
        .map_err(db_error("claim notification dispatch"))?;
        if result.rows_affected() != 1 {
            return Err(BotError::DuplicateDelivery);
        }
        Ok(())
    }

    fn decode_job(&self, kind: JobKind, row: &SqliteRow) -> sqlx::Result<Job> {
        let id: String = row.try_get("id")?;
        let credential = |expires_at| -> sqlx::Result<SavedToken> {
            let envelope: &[u8] = row.try_get("token")?;
            Ok(SavedToken {
                expires_at,
                token: credentials::decrypt(&self.cipher, &id, expires_at, envelope),
            })
        };
        let task = match kind {
            JobKind::Delete => Task::Delete {
                user_id: u64::from_be_bytes(row.try_get("user_id")?),
                guild_id: row
                    .try_get::<Option<_>, _>("guild_id")?
                    .map(u64::from_be_bytes),
                channel_id: u64::from_be_bytes(row.try_get("channel_id")?),
                message_id: u64::from_be_bytes(row.try_get("message_id")?),
                locale: row.try_get("locale")?,
                token: row
                    .try_get::<Option<i64>, _>("expires_at")?
                    .map(credential)
                    .transpose()?,
            },
            JobKind::Private => Task::Private(credential(row.try_get("expires_at")?)?),
            JobKind::Notify => Task::Notify(Notice {
                id: id
                    .strip_prefix("n:")
                    .ok_or_else(|| sqlx::Error::Protocol("invalid notification ID".into()))?
                    .to_owned(),
                user_id: u64::from_be_bytes(row.try_get("recipient")?),
                content: row.try_get("content")?,
            }),
        };
        Ok(Job {
            id,
            task,
            attempts: row.try_get("attempts")?,
            revision: row.try_get("revision")?,
        })
    }

    /// Save an outcome once. A newer revision means the old result was superseded or saved already.
    ///
    /// # Errors
    /// Fails if the outcome and any associated notification cannot be committed together.
    pub async fn finish(&self, job: &Job, outcome: &Outcome) -> Result<(), BotError> {
        let (failure, notice) = match outcome {
            Outcome::RetryAt(due) => {
                sqlx::query(
                    "UPDATE jobs SET attempts = attempts + 1, revision = revision + 1, due_at = ?
                     WHERE id = ? AND revision = ? AND finished_at IS NULL",
                )
                .bind(*due)
                .bind(&job.id)
                .bind(job.revision)
                .execute(&self.db)
                .await
                .map_err(db_error("reschedule task"))?;
                self.wakeup.notify_one();
                return Ok(());
            },
            Outcome::Done => (None, None),
            Outcome::Failed { reason, notice } => (Some(*reason), notice.as_ref()),
        };

        let update = sqlx::query(
            "UPDATE jobs SET attempts = attempts + 1, revision = revision + 1, finished_at = unixepoch(),
                 token = NULL, content = NULL, failure = ?
             WHERE id = ? AND revision = ? AND finished_at IS NULL",
        )
        .bind(failure)
        .bind(&job.id)
        .bind(job.revision);
        let Some(notice) = notice else {
            update
                .execute(&self.db)
                .await
                .map_err(db_error("finish scheduled task"))?;
            return Ok(());
        };
        let mut tx = self.write().await?;
        let updated = update
            .execute(&mut *tx)
            .await
            .map_err(db_error("finish failed deletion"))?;
        // A late failure must not enqueue a notice after successful rollback or credential refresh.
        let queued = updated.rows_affected() == 1 && insert_notice(&mut tx, notice).await?;
        tx.commit().await.map_err(db_error("commit task result"))?;
        if queued {
            self.wakeup.notify_one();
        }
        Ok(())
    }
}

async fn insert_notice(conn: &mut SqliteConnection, notice: &Notice) -> Result<bool, BotError> {
    let result = sqlx::query(
        "INSERT INTO jobs (id, kind, recipient, content, due_at)
         VALUES (?, 'notify', ?, ?, unixepoch()) ON CONFLICT(id) DO NOTHING",
    )
    .bind(format!("n:{}", notice.id))
    .bind(notice.user_id.to_be_bytes())
    .bind(&notice.content)
    .execute(conn)
    .await
    .map_err(db_error("queue failure notice"))?;
    Ok(result.rows_affected() == 1)
}

fn exclusion_list(ids: &[String]) -> Result<String, BotError> {
    serde_json::to_string(ids)
        .map_err(|error| BotError::Storage.context("encode active job IDs", error))
}
