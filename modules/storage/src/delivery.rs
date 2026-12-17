//! A public send is claimed once. Only the local receipt transaction may be retried.

use nuntius_core::{BotError, Ttl};

use crate::{Credential, Store, db_error};

/// Immutable destination and user preferences at the time of dispatch.
pub struct DeliveryIntent {
    pub id: String,
    pub user_id: u64,
    pub guild_id: Option<u64>,
    pub channel_id: u64,
    pub locale: String,
    pub ttl: Ttl,
}

/// Success goes through [`Store::record_delivery`], which couples the receipt and deletion.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DeliveryState {
    Rejected,
    Unknown,
    Compensated,
}

impl Store {
    /// Commit a unique intent before calling Discord, including for TTL zero.
    ///
    /// # Errors
    /// Reports duplicate operations separately from write failures.
    pub async fn begin_delivery(&self, intent: &DeliveryIntent) -> Result<(), BotError> {
        let inserted = sqlx::query(
            "INSERT INTO deliveries (id, user_id, guild_id, channel_id, locale, ttl)
             VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT(id) DO NOTHING",
        )
        .bind(&intent.id)
        .bind(intent.user_id.to_be_bytes())
        .bind(intent.guild_id.map(u64::to_be_bytes))
        .bind(intent.channel_id.to_be_bytes())
        .bind(&intent.locale)
        .bind(intent.ttl.seconds())
        .execute(&self.db)
        .await
        .map_err(db_error("claim public delivery"))?;
        if inserted.rows_affected() == 0 {
            return Err(BotError::DuplicateDelivery);
        }
        Ok(())
    }

    /// Save Discord's send time rounded up to the next whole second and schedule cleanup.
    /// An identical receipt after a lost commit acknowledgement leaves the original job intact.
    ///
    /// # Errors
    /// Rejects conflicting receipts, mismatched deadlines, expired tokens or write failures.
    pub async fn record_delivery(
        &self,
        id: &str,
        message_id: u64,
        sent_at: i64,
        delete_at: Option<i64>,
        credential: Option<Credential<'_>>,
    ) -> Result<(), BotError> {
        if let (Some(due), Some(token)) = (delete_at, credential)
            && token.expires_at <= due
        {
            return Err(BotError::ExpiredSession);
        }

        let mut tx = self.write().await?;
        let receipt = sqlx::query(
            "UPDATE deliveries
             SET state = 'sent', message_id = ?1, sent_at = ?2, finished_at = unixepoch()
             WHERE id = ?3 AND state = 'in_flight'
                 AND (CASE WHEN ttl > 0 THEN ?2 + ttl END) IS ?4",
        )
        .bind(message_id.to_be_bytes())
        .bind(sent_at)
        .bind(id)
        .bind(delete_at)
        .execute(&mut *tx)
        .await
        .map_err(db_error("record public message receipt"))?;
        if receipt.rows_affected() == 0 {
            let matches: bool = sqlx::query_scalar(
                "SELECT EXISTS(
                    SELECT 1 FROM deliveries
                    WHERE id = ? AND state = 'sent' AND message_id = ? AND sent_at = ?
                    AND (CASE WHEN ttl > 0 THEN sent_at + ttl END) IS ?
                )",
            )
            .bind(id)
            .bind(message_id.to_be_bytes())
            .bind(sent_at)
            .bind(delete_at)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_error("reconcile delivery commit"))?;
            if !matches {
                return Err(BotError::Storage.context(
                    "record receipt",
                    anyhow::anyhow!("delivery state or receipt mismatch"),
                ));
            }
        } else if let Some(due) = delete_at {
            let job_id = format!("d:{id}");
            let token = credential
                .map(|value| value.encrypt(&self.cipher, &job_id))
                .transpose()?;
            sqlx::query(
                "INSERT INTO jobs (id, kind, delivery_id, due_at, token, expires_at)
                 VALUES (?, 'delete', ?, ?, ?, ?)",
            )
            .bind(job_id)
            .bind(id)
            .bind(due)
            .bind(token)
            .bind(credential.map(|token| token.expires_at))
            .execute(&mut *tx)
            .await
            .map_err(db_error("schedule public message deletion"))?;
        }
        tx.commit().await.map_err(db_error("commit delivery"))?;
        if delete_at.is_some() {
            self.wakeup.notify_one();
        }
        Ok(())
    }

    /// Save the failure or successful rollback without overwriting an acknowledged receipt.
    ///
    /// # Errors
    /// Fails on illegal transitions or storage errors.
    pub async fn set_delivery_state(&self, id: &str, state: DeliveryState) -> Result<(), BotError> {
        let target = match state {
            DeliveryState::Rejected => "rejected",
            DeliveryState::Unknown => "unknown",
            DeliveryState::Compensated => "compensated",
        };
        let mut tx = self.write().await?;
        let result = sqlx::query(
            "UPDATE deliveries SET state = ?1, finished_at = unixepoch()
             WHERE id = ?2 AND (
                 state IN ('in_flight', ?1) OR
                 (?1 = 'compensated' AND state IN ('sent', 'unknown'))
             )",
        )
        .bind(target)
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(db_error("update delivery state"))?;
        if result.rows_affected() != 1 {
            return Err(BotError::Storage.context(
                "update delivery state",
                anyhow::anyhow!("delivery cannot transition to {target}"),
            ));
        }
        if state == DeliveryState::Compensated {
            // The receipt may already have been committed before we lost its acknowledgement.
            sqlx::query(
                "UPDATE jobs SET token = NULL, finished_at = unixepoch(), revision = revision + 1
                 WHERE delivery_id = ? AND finished_at IS NULL",
            )
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(db_error("cancel deletion after rollback"))?;
        }
        tx.commit().await.map_err(db_error("commit delivery state"))
    }
}
