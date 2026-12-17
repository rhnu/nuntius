use nuntius_core::{BotError, Ttl, TweetTranslation};

use crate::{Store, db_error};

/// Unset preferences have the same defaults as a new account.
#[derive(Clone, Copy, Default)]
pub struct Settings {
    pub translation: TweetTranslation,
    pub ttl: Ttl,
}

#[derive(Clone, sqlx::FromRow)]
pub struct QuickReply {
    pub id: i64,
    pub name: String,
    pub body: String,
}

pub struct ReplyPage {
    pub items: Vec<QuickReply>,
    pub total: u64,
}

impl Store {
    /// Read both preferences in one query for posts that use the saved TTL.
    ///
    /// # Errors
    /// Fails on database errors or invalid persisted preferences.
    pub async fn settings(&self, user: u64) -> Result<Settings, BotError> {
        let stored: Option<(String, u64)> =
            sqlx::query_as("SELECT translation, ttl FROM user_settings WHERE user_id = ?")
                .bind(user.to_be_bytes())
                .fetch_optional(&self.db)
                .await
                .map_err(db_error("read personal settings"))?;
        let Some((translation, seconds)) = stored else {
            return Ok(Settings::default());
        };
        Ok(Settings {
            translation: TweetTranslation::parse(&translation)
                .map_err(|error| BotError::Storage.context("decode stored translation", error))?,
            ttl: Ttl::from_seconds(seconds)
                .map_err(|error| BotError::Storage.context("decode stored TTL", error))?,
        })
    }

    /// Change the translation without overwriting a concurrent TTL update.
    ///
    /// # Errors
    /// Returns an error if the preference cannot be persisted.
    pub async fn set_translation(
        &self,
        user: u64,
        value: TweetTranslation,
    ) -> Result<(), BotError> {
        sqlx::query(
            "INSERT INTO user_settings (user_id, translation) VALUES (?, ?)
             ON CONFLICT(user_id) DO UPDATE SET translation = excluded.translation",
        )
        .bind(user.to_be_bytes())
        .bind(value.value())
        .execute(&self.db)
        .await
        .map_err(db_error("save post translation"))?;
        Ok(())
    }

    /// Change the default TTL while preserving the translation preference.
    ///
    /// # Errors
    /// Returns an error if the preference cannot be persisted.
    pub async fn set_default_ttl(&self, user: u64, value: Ttl) -> Result<(), BotError> {
        sqlx::query(
            "INSERT INTO user_settings (user_id, ttl) VALUES (?, ?)
             ON CONFLICT(user_id) DO UPDATE SET ttl = excluded.ttl",
        )
        .bind(user.to_be_bytes())
        .bind(value.seconds())
        .execute(&self.db)
        .await
        .map_err(db_error("save default TTL"))?;
        Ok(())
    }

    /// Read a page and count in a single consistent snapshot.
    ///
    /// # Errors
    /// Rejects invalid page bounds and propagates database errors.
    pub async fn replies_page(
        &self,
        user: u64,
        offset: u64,
        limit: u64,
    ) -> Result<ReplyPage, BotError> {
        if !(1..=25).contains(&limit) {
            return Err(BotError::ExpiredSession);
        }
        let limit = i64::try_from(limit).map_err(|_error| BotError::ExpiredSession)?;
        let offset = i64::try_from(offset).map_err(|_error| BotError::ExpiredSession)?;
        let mut tx = self
            .db
            .begin()
            .await
            .map_err(db_error("begin reply list snapshot"))?;
        let total = sqlx::query_scalar("SELECT COUNT(*) FROM quick_replies WHERE user_id = ?")
            .bind(user.to_be_bytes())
            .fetch_one(&mut *tx)
            .await
            .map_err(db_error("count saved replies"))?;
        let items = sqlx::query_as(
            "SELECT id, name, body FROM quick_replies
             WHERE user_id = ? ORDER BY id LIMIT ? OFFSET ?",
        )
        .bind(user.to_be_bytes())
        .bind(limit)
        .bind(offset)
        .fetch_all(&mut *tx)
        .await
        .map_err(db_error("read saved reply page"))?;
        tx.commit()
            .await
            .map_err(db_error("finish reply list snapshot"))?;
        Ok(ReplyPage { items, total })
    }

    /// Match normalized names literally, including percent and underscore.
    ///
    /// # Errors
    /// Fails if the name query could not be executed.
    pub async fn reply_names(&self, user: u64, partial: &str) -> Result<Vec<String>, BotError> {
        sqlx::query_scalar(
            "SELECT name FROM quick_replies
             WHERE user_id = ? AND instr(name, ?) > 0 ORDER BY name LIMIT 25",
        )
        .bind(user.to_be_bytes())
        .bind(partial)
        .fetch_all(&self.db)
        .await
        .map_err(db_error("suggest reply names"))
    }

    /// Resolve a selection at submit time, including any intervening edit.
    ///
    /// # Errors
    /// Missing or foreign replies return the same error.
    pub async fn reply(&self, user: u64, id: i64) -> Result<QuickReply, BotError> {
        sqlx::query_as("SELECT id, name, body FROM quick_replies WHERE user_id = ? AND id = ?")
            .bind(user.to_be_bytes())
            .bind(id)
            .fetch_optional(&self.db)
            .await
            .map_err(db_error("resolve saved reply"))?
            .ok_or(BotError::ReplyMissing)
    }

    /// Save one validated reply under a user-specific normalized name.
    ///
    /// # Errors
    /// Reports duplicate names separately from storage failures.
    pub async fn add_reply(&self, user: u64, name: &str, body: &str) -> Result<(), BotError> {
        let result = sqlx::query(
            "INSERT INTO quick_replies (user_id, name, body) VALUES (?, ?, ?)
             ON CONFLICT(user_id, name) DO NOTHING",
        )
        .bind(user.to_be_bytes())
        .bind(name)
        .bind(body)
        .execute(&self.db)
        .await
        .map_err(db_error("add saved reply"))?;
        if result.rows_affected() == 0 {
            return Err(BotError::DuplicateReply);
        }
        Ok(())
    }

    /// Replace the body of one owned reply.
    ///
    /// # Errors
    /// Reports an absent reply or a storage failure.
    pub async fn edit_reply(&self, user: u64, name: &str, body: &str) -> Result<(), BotError> {
        let result =
            sqlx::query("UPDATE quick_replies SET body = ? WHERE user_id = ? AND name = ?")
                .bind(body)
                .bind(user.to_be_bytes())
                .bind(name)
                .execute(&self.db)
                .await
                .map_err(db_error("edit saved reply"))?;
        if result.rows_affected() == 0 {
            return Err(BotError::ReplyMissing);
        }
        Ok(())
    }

    /// Delete one owned reply.
    ///
    /// # Errors
    /// Reports an absent reply or a storage failure.
    pub async fn remove_reply(&self, user: u64, name: &str) -> Result<(), BotError> {
        let result = sqlx::query("DELETE FROM quick_replies WHERE user_id = ? AND name = ?")
            .bind(user.to_be_bytes())
            .bind(name)
            .execute(&self.db)
            .await
            .map_err(db_error("remove saved reply"))?;
        if result.rows_affected() == 0 {
            return Err(BotError::ReplyMissing);
        }
        Ok(())
    }
}
