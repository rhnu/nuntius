//! A single process reads its settings once before opening SQLite or connecting to Discord.
use std::{collections::HashSet, env};

use anyhow::{Context, Result, anyhow, bail};
use nuntius_core::Module;
use nuntius_discord::Options;
use nuntius_i18n::Locale;
use secrecy::{ExposeSecret as _, SecretString};

const MIB: usize = 1024 * 1024;

pub(crate) struct Config {
    pub token: SecretString,
    pub key: [u8; 32],
    pub database: String,
    pub options: Options,
}

/// Keep environment values out of configuration errors, especially dotenv parse errors.
pub(crate) fn load_dotenv() -> Result<()> {
    if let Err(error) = dotenvy::from_path(".env")
        && !error.not_found()
    {
        bail!("unable to read .env, check its syntax and permissions");
    }
    Ok(())
}

pub(crate) fn setting(name: &str, default: &str) -> Result<String> {
    match env::var(name) {
        Ok(value) => Ok(value),
        Err(env::VarError::NotPresent) => Ok(default.to_owned()),
        Err(env::VarError::NotUnicode(_)) => bail!("{name} must be UTF-8"),
    }
}

impl Config {
    pub fn read() -> Result<Self> {
        let token = setting("DISCORD_TOKEN", "")?;
        if token.is_empty() || token.chars().any(char::is_whitespace) {
            bail!("DISCORD_TOKEN must contain the bot token without spaces");
        }
        let encoded = SecretString::from(setting("TOKEN_ENCRYPTION_KEY", "")?);
        let key = decode_key(encoded.expose_secret())?;
        let language = setting("DEFAULT_LOCALE", "zh-CN")?;
        let locale = Locale::ALL
            .into_iter()
            .find(|l| l.tag() == language)
            .context("DEFAULT_LOCALE must be en, zh-CN or zh-TW")?;
        let directory = setting("PROFILE_BACKUP_DIR", "data/profiles")?;
        if directory.trim().is_empty() {
            bail!("PROFILE_BACKUP_DIR must contain a directory path");
        }
        Ok(Self {
            token: SecretString::from(token),
            key,
            database: setting("DATABASE_URL", "sqlite://data/nuntius.db")?,
            options: Options {
                allowed: allowlist(&setting("ALLOWED_USER_IDS", "")?)?,
                disabled: disabled(&setting("DISABLED_COMMAND_MODULES", "")?)?,
                locale,
                profile_directory: directory.into(),
                media_bytes: limit("MEDIA_BUDGET_MIB", 128)? * MIB,
                preview_bytes: limit("PREVIEW_BUDGET_MIB", 32)? * MIB,
                media_concurrency: limit("MEDIA_CONCURRENCY", 2)?,
                latex_concurrency: limit("LATEX_CONCURRENCY", 2)?,
                tarot_concurrency: limit("TAROT_CONCURRENCY", 2)?,
            },
        })
    }
}

fn allowlist(value: &str) -> Result<HashSet<u64>> {
    value
        .split(',')
        .map(|id| {
            id.trim()
                .parse::<u64>()
                .ok()
                .filter(|&user| user != 0)
                .context("ALLOWED_USER_IDS requires comma-separated nonzero user IDs")
        })
        .collect()
}

fn disabled(value: &str) -> Result<HashSet<Module>> {
    if value.trim().is_empty() {
        return Ok(HashSet::new());
    }
    value
        .split(',')
        .map(|name| {
            name.trim()
                .parse()
                .context("unknown module in DISABLED_COMMAND_MODULES")
        })
        .collect()
}

fn limit(name: &str, max: usize) -> Result<usize> {
    setting(name, &max.to_string())?
        .parse()
        .ok()
        .filter(|n| (1..=max).contains(n))
        .with_context(|| format!("{name} must be between 1 and {max}"))
}

fn decode_key(encoded: &str) -> Result<[u8; 32]> {
    let mut key = [0_u8; 32];
    hex::decode_to_slice(encoded, &mut key)
        .map_err(|_sensitive| anyhow!("TOKEN_ENCRYPTION_KEY must contain 64 hexadecimal digits"))?;
    Ok(key)
}

#[cfg(test)]
mod tests;
