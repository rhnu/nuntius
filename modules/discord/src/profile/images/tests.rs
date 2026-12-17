use super::*;

#[test]
fn animated_member_assets_use_the_source_guild_and_keep_gif() {
    let value = "a_b0e09d6697b11e9c79a89e5e3756ddee";
    let hash = ImageHash::parse(value.as_bytes()).expect("valid animated hash");
    let banner = Asset::Banner.url(17, Some(42), hash);
    assert!(banner.contains(&format!("/guilds/42/users/17/banners/{value}.gif")));
    let avatar = Asset::Avatar.url(17, None, hash);
    assert!(avatar.contains(&format!("/avatars/17/{value}.gif")));
    assert!(default_avatar(5 << 22, 0).ends_with("/avatars/5.png"));
    assert!(default_avatar(5 << 22, 1234).ends_with("/avatars/4.png"));
}

#[test]
fn data_uri_keeps_only_its_own_allocation_until_the_last_upload() {
    let budget = ByteBudget::new(40);
    let image = budget
        .try_reserve(6)
        .expect("reserve the image")
        .finish(b"GIF89a".to_vec())
        .expect("store a six-byte image header");
    let encoded = DataUri::encode(&image, &budget).expect("image and data URI fit");
    assert_eq!(&*encoded, "data:image/gif;base64,R0lGODlh");
    drop(image);
    assert!(budget.try_reserve(40 - encoded.len()).is_ok());
    assert!(budget.try_reserve(40 - encoded.len() + 1).is_err());
    drop(encoded);
    assert!(budget.try_reserve(40).is_ok());
}
