//! User-owned data. Every query requires the current actor, including modal submits.
use nuntius_core::{BotError, Ttl, validate_body};
use nuntius_storage::{ReplyPage, Store};

pub const LIST_SIZE: u64 = 5;
pub const SELECT_SIZE: u64 = 25;

/// Resolve an explicit override without reading the preference. A blank modal
/// field is converted to None by the adapter before calling this function.
///
/// # Errors
/// Reports invalid input or a failed preferences read.
pub async fn lifetime(store: &Store, user: u64, value: Option<&str>) -> Result<Ttl, BotError> {
    if value.is_some() {
        return Ok(Ttl::parse(value)?);
    }
    Ok(store.settings(user).await?.ttl)
}

/// # Errors
/// Names must contain 1–80 UTF-16 units after normalization and no controls.
pub fn normalize_name(name: &str) -> Result<String, BotError> {
    let name = name.trim().to_lowercase();
    if name.is_empty() || name.chars().any(char::is_control) || name.encode_utf16().count() > 80 {
        return Err(BotError::ReplyName);
    }
    Ok(name)
}

/// # Errors
/// Propagates database errors. Invalid prefixes deliberately return no matches.
pub async fn suggest(store: &Store, user: u64, input: &str) -> Result<Vec<String>, BotError> {
    let prefix = if input.trim().is_empty() {
        String::new()
    } else if let Ok(name) = normalize_name(input) {
        name
    } else {
        return Ok(Vec::new());
    };
    store.reply_names(user, &prefix).await
}

#[derive(Clone, Copy, Debug)]
pub enum Edit<'a> {
    Add(&'a str),
    Replace(&'a str),
    Remove,
}

/// # Errors
/// Reports invalid input, duplicate or missing entries, and persistence errors.
pub async fn change(store: &Store, user: u64, name: &str, edit: Edit<'_>) -> Result<(), BotError> {
    let name = normalize_name(name)?;
    match edit {
        Edit::Add(body) => {
            validate_body(body)?;
            store.add_reply(user, &name, body).await
        },
        Edit::Replace(body) => {
            validate_body(body)?;
            store.edit_reply(user, &name, body).await
        },
        Edit::Remove => store.remove_reply(user, &name).await,
    }
}

/// A concurrent removal can shrink the list while the user navigates.
/// Refresh a vanished page once at the new end of the list.
///
/// # Errors
/// Reports invalid pagination and database errors.
pub async fn page(
    store: &Store,
    user: u64,
    page: u64,
    size: u64,
) -> Result<(u64, ReplyPage), BotError> {
    let offset = page.checked_mul(size).ok_or(BotError::ExpiredSession)?;
    let entries = store.replies_page(user, offset, size).await?;
    if page > 0 && entries.items.is_empty() {
        let last = entries.total.saturating_sub(1) / size;
        return Ok((last, store.replies_page(user, last * size, size).await?));
    }
    Ok((page, entries))
}
