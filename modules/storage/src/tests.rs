use std::io::ErrorKind;

use super::*;

#[test]
fn persistent_paths_exclude_temporary_files_and_uri_modes() {
    assert_eq!(
        database_path("sqlite://data/bot.db").expect("relative path"),
        Path::new("data/bot.db")
    );
    assert_eq!(
        database_path("sqlite:///data/bot.db").expect("absolute path"),
        Path::new("/data/bot.db")
    );
    for path in [
        "sqlite://",
        "sqlite://:memory:",
        "sqlite://file::memory:",
        "sqlite://data/bot.db?mode=memory",
        "https://data/bot.db",
    ] {
        assert!(database_path(path).is_err());
    }
}

#[test]
fn only_transient_storage_errors_are_retried() {
    for failure in [
        sqlx::Error::PoolTimedOut,
        sqlx::Error::Io(ErrorKind::Interrupted.into()),
    ] {
        assert!(is_transient(&db_error("write receipt")(failure)));
    }
    for failure in [
        sqlx::Error::PoolClosed,
        sqlx::Error::RowNotFound,
        sqlx::Error::Io(ErrorKind::PermissionDenied.into()),
    ] {
        assert!(!is_transient(&db_error("write receipt")(failure)));
    }
    assert!(!is_transient(&BotError::Encryption));
}
