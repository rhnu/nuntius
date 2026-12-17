use super::*;

#[test]
fn current_scope_does_not_expand_when_the_bot_is_absent() {
    let joined = [12, 15];
    assert_eq!(ProfileScope::Here.destinations(88, &joined), &[] as &[u64]);
    assert_eq!(ProfileScope::Here.destinations(15, &joined), &[15]);
    assert_eq!(ProfileScope::All.destinations(88, &joined), &joined);
    assert_eq!(
        ProfileScope::Global.destinations(15, &joined),
        &[] as &[u64]
    );
}

#[test]
fn omitted_user_selects_a_reset_or_recovery_with_distinct_empty_results() {
    for (scope, action, empty) in [
        (
            ProfileScope::Here,
            ProfileAction::Reset,
            ProfileOutcome::NoCurrentGuild,
        ),
        (
            ProfileScope::All,
            ProfileAction::Reset,
            ProfileOutcome::NoGuilds,
        ),
        (
            ProfileScope::Global,
            ProfileAction::Restore,
            ProfileOutcome::NoBackup,
        ),
    ] {
        assert_eq!(scope.action(Some(42)), ProfileAction::Change);
        assert_eq!(scope.action(None), action);
        let report = ProfileReport::new(scope, action, 0);
        assert_eq!(report.outcome(), empty);
        assert!(!report.can_remove_backup());
    }
}

#[test]
fn restoration_requires_every_update_and_confirmed_backup_cleanup() {
    let mut report = ProfileReport::new(ProfileScope::Global, ProfileAction::Restore, 2);
    report.applied = 1;
    assert!(!report.can_remove_backup());
    report.unknown = 1;
    assert_eq!(report.failed(), 0);
    assert_eq!(report.outcome(), ProfileOutcome::Unknown);
    assert!(!report.can_remove_backup());
    report.unknown = 0;
    report.applied += 1;
    report.name_pending = false;
    assert!(report.can_remove_backup());
    assert_eq!(report.outcome(), ProfileOutcome::Partial);
    report.backup_retained = false;
    assert_eq!(report.outcome(), ProfileOutcome::Complete);
}

#[test]
fn copying_a_profile_keeps_the_original_even_on_full_success() {
    let mut report = ProfileReport::new(ProfileScope::Global, ProfileAction::Change, 1);
    report.applied = 1;
    assert_eq!(report.outcome(), ProfileOutcome::Complete);
    assert!(!report.can_remove_backup());
    report.banner_preserved = true;
    assert_eq!(report.outcome(), ProfileOutcome::Partial);
}

#[test]
fn interrupted_guild_batch_counts_unsubmitted_targets_as_incomplete() {
    let mut report = ProfileReport::new(ProfileScope::All, ProfileAction::Reset, 3);
    report.applied = 1;
    assert_eq!(report.failed(), 2);
    assert_eq!(report.outcome(), ProfileOutcome::Partial);
}

#[test]
fn bounded_names_keep_complete_characters() {
    let prefix = "猫".repeat(31);
    assert_eq!(bounded_name(&format!("{prefix}🐈")), prefix);
    assert_eq!(bounded_name("🐈𝄞"), "🐈𝄞");
}
