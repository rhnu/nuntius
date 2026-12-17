use twilight_model::channel::permission_overwrite::PermissionOverwriteType;

use super::*;

fn calculator(base: Permissions) -> PermissionCalculator<'static> {
    PermissionCalculator::new(Id::new(10), Id::new(20), base, &[])
}

#[test]
fn a_private_interaction_has_no_native_reply_key() {
    let destination = Destination {
        guild_id: None,
        channel_id: 11,
    };
    assert!(key(destination).is_none());
}

#[test]
fn a_text_only_grant_is_rechecked_for_each_attachment() {
    let text =
        Permissions::VIEW_CHANNEL | Permissions::READ_MESSAGE_HISTORY | Permissions::SEND_MESSAGES;
    let grant = access(calculator(text), ChannelType::GuildText, &mut []);
    assert!(grant.allows(false));
    assert!(!grant.allows(true));
    assert!(grant.ttl() <= Duration::from_secs(10));
    for missing in [
        Permissions::VIEW_CHANNEL,
        Permissions::READ_MESSAGE_HISTORY,
        Permissions::SEND_MESSAGES,
    ] {
        let partial = access(calculator(text - missing), ChannelType::GuildText, &mut []);
        assert!(!partial.allows(false));
    }
    let images = access(
        calculator(text | Permissions::ATTACH_FILES),
        ChannelType::GuildText,
        &mut [],
    );
    assert!(images.allows(true));
    assert!(images.allows(false));
    assert!(images.ttl() <= Duration::from_secs(30));
}

#[test]
fn voice_chat_requires_connect_and_messaging_permissions() {
    let text =
        Permissions::VIEW_CHANNEL | Permissions::READ_MESSAGE_HISTORY | Permissions::SEND_MESSAGES;
    for kind in [ChannelType::GuildVoice, ChannelType::GuildStageVoice] {
        assert!(!access(calculator(text), kind, &mut []).allows(false));
        let connected = calculator(text | Permissions::CONNECT);
        assert!(access(connected, kind, &mut []).allows(false));
    }
}

#[test]
fn a_parent_send_deny_does_not_cancel_a_thread_attachment_grant() {
    let permissions = Permissions::VIEW_CHANNEL
        | Permissions::READ_MESSAGE_HISTORY
        | Permissions::SEND_MESSAGES_IN_THREADS
        | Permissions::ATTACH_FILES;
    let parent = PermissionOverwrite {
        id: Id::new(20),
        kind: PermissionOverwriteType::Member,
        allow: Permissions::empty(),
        deny: Permissions::SEND_MESSAGES,
    };
    for kind in [
        ChannelType::AnnouncementThread,
        ChannelType::PublicThread,
        ChannelType::PrivateThread,
    ] {
        assert!(access(calculator(permissions), kind, &mut [parent]).allows(true));
        let blocked = PermissionOverwrite {
            deny: Permissions::ATTACH_FILES,
            ..parent
        };
        assert!(!access(calculator(permissions), kind, &mut [blocked]).allows(true));
        let only_parent =
            (permissions - Permissions::SEND_MESSAGES_IN_THREADS) | Permissions::SEND_MESSAGES;
        assert!(!access(calculator(only_parent), kind, &mut []).allows(false));
    }
}

#[test]
fn administrators_bypass_member_permission_overwrites() {
    let roles = [(
        Id::new(30),
        Permissions::VIEW_CHANNEL | Permissions::SEND_MESSAGES | Permissions::READ_MESSAGE_HISTORY,
    )];
    let role = PermissionCalculator::new(Id::new(10), Id::new(20), Permissions::empty(), &roles);
    let denied = PermissionOverwrite {
        id: Id::new(20),
        kind: PermissionOverwriteType::Member,
        allow: Permissions::empty(),
        deny: Permissions::READ_MESSAGE_HISTORY,
    };
    assert!(!access(role, ChannelType::GuildText, &mut [denied]).allows(false));
    assert!(
        access(
            calculator(Permissions::ADMINISTRATOR),
            ChannelType::GuildText,
            &mut [denied]
        )
        .allows(true)
    );
}
