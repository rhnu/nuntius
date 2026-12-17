//! Derive the registration schema and parser from the same option types.
use nuntius_i18n::Locale;
use twilight_interactions::command::{
    CommandModel, CreateCommand, DescLocalizations, NameLocalizations,
};
use twilight_model::{
    channel::Attachment,
    id::{Id, marker::UserMarker},
};

use super::translations;

// Twilight needs parameterless functions for its derive attributes. Each
// function delegates to a typed Fluent method with the same name.
macro_rules! names {
    ($($key:ident),* $(,)?) => {$(
        fn $key() -> NameLocalizations {
            NameLocalizations::new(translations(|locale| locale.messages().$key().to_string()))
        }
    )*};
}

macro_rules! descriptions {
    ($($key:ident),* $(,)?) => {$(
        fn $key() -> DescLocalizations {
            DescLocalizations::new(
                Locale::En.messages().$key().to_string(),
                translations(|locale| locale.messages().$key().to_string()),
            )
        }
    )*};
}

names!(
    commands_speak,
    options_body,
    options_image_1,
    options_image_2,
    options_image_3,
    options_image_4,
    options_image_links,
    options_reply,
    options_ttl,
    commands_latex,
    options_formula,
    commands_hype,
    options_link,
    options_comment,
    options_spoiler,
    commands_draw,
    options_deck,
    options_spread,
    commands_translation,
    options_suffix,
    commands_ttl,
    options_duration,
    commands_add,
    options_name,
    commands_edit,
    commands_remove,
    commands_list,
    commands_copy,
    options_target,
    options_scope,
    commands_restore,
    commands_tarot,
    commands_settings,
    commands_replies,
    commands_mimic,
);

descriptions!(
    descriptions_speak,
    descriptions_body,
    descriptions_image,
    descriptions_image_links,
    descriptions_reply,
    descriptions_ttl,
    descriptions_latex,
    descriptions_formula,
    descriptions_hype,
    descriptions_tweet_link,
    descriptions_comment,
    descriptions_spoiler,
    descriptions_draw,
    descriptions_tarot_deck,
    descriptions_tarot_spread,
    descriptions_translation,
    descriptions_translation_suffix,
    descriptions_default_ttl,
    descriptions_default_ttl_duration,
    descriptions_add,
    descriptions_name,
    descriptions_edit,
    descriptions_remove,
    descriptions_list,
    descriptions_copy,
    descriptions_target,
    descriptions_scope,
    descriptions_restore,
    descriptions_tarot,
    descriptions_settings,
    descriptions_replies,
    descriptions_mimic,
);

#[derive(CommandModel, CreateCommand)]
#[command(
    name = "speak",
    name_localizations = "commands_speak",
    desc_localizations = "descriptions_speak"
)]
pub(crate) struct Speak {
    #[command(
        max_length = 2000,
        name_localizations = "options_body",
        desc_localizations = "descriptions_body"
    )]
    pub body: Option<String>,
    #[command(
        name_localizations = "options_image_1",
        desc_localizations = "descriptions_image"
    )]
    pub image1: Option<Attachment>,
    #[command(
        name_localizations = "options_image_2",
        desc_localizations = "descriptions_image"
    )]
    pub image2: Option<Attachment>,
    #[command(
        name_localizations = "options_image_3",
        desc_localizations = "descriptions_image"
    )]
    pub image3: Option<Attachment>,
    #[command(
        name_localizations = "options_image_4",
        desc_localizations = "descriptions_image"
    )]
    pub image4: Option<Attachment>,
    #[command(
        name_localizations = "options_image_links",
        desc_localizations = "descriptions_image_links"
    )]
    pub image_links: Option<String>,
    #[command(
        name_localizations = "options_reply",
        desc_localizations = "descriptions_reply"
    )]
    pub reply: Option<String>,
    #[command(
        max_length = 64,
        name_localizations = "options_ttl",
        desc_localizations = "descriptions_ttl"
    )]
    pub ttl: Option<String>,
}

#[derive(CommandModel, CreateCommand)]
#[command(
    name = "latex",
    name_localizations = "commands_latex",
    desc_localizations = "descriptions_latex"
)]
pub(crate) struct Latex {
    #[command(
        max_length = 2000,
        name_localizations = "options_formula",
        desc_localizations = "descriptions_formula"
    )]
    pub formula: String,
    #[command(
        max_length = 64,
        name_localizations = "options_ttl",
        desc_localizations = "descriptions_ttl"
    )]
    pub ttl: Option<String>,
}

#[derive(CommandModel, CreateCommand)]
#[command(
    name = "hype",
    name_localizations = "commands_hype",
    desc_localizations = "descriptions_hype"
)]
pub(crate) struct Hype {
    #[command(
        max_length = 2000,
        name_localizations = "options_link",
        desc_localizations = "descriptions_tweet_link"
    )]
    pub link: String,
    #[command(
        max_length = 2000,
        name_localizations = "options_comment",
        desc_localizations = "descriptions_comment"
    )]
    pub comment: Option<String>,
    #[command(
        max_length = 64,
        name_localizations = "options_ttl",
        desc_localizations = "descriptions_ttl"
    )]
    pub ttl: Option<String>,
    #[command(
        name_localizations = "options_spoiler",
        desc_localizations = "descriptions_spoiler"
    )]
    pub spoiler: Option<bool>,
}

#[derive(CommandModel, CreateCommand)]
#[command(
    name = "draw",
    name_localizations = "commands_draw",
    desc_localizations = "descriptions_draw"
)]
pub(crate) struct Draw {
    #[command(
        name_localizations = "options_deck",
        desc_localizations = "descriptions_tarot_deck"
    )]
    pub deck: Option<String>,
    #[command(
        name_localizations = "options_spread",
        desc_localizations = "descriptions_tarot_spread"
    )]
    pub spread: Option<String>,
    #[command(
        max_length = 64,
        name_localizations = "options_ttl",
        desc_localizations = "descriptions_ttl"
    )]
    pub ttl: Option<String>,
}

#[derive(CommandModel, CreateCommand)]
#[command(
    name = "translation",
    name_localizations = "commands_translation",
    desc_localizations = "descriptions_translation"
)]
pub(crate) struct Translation {
    #[command(
        name_localizations = "options_suffix",
        desc_localizations = "descriptions_translation_suffix"
    )]
    pub suffix: Option<String>,
}

#[derive(CommandModel, CreateCommand)]
#[command(
    name = "ttl",
    name_localizations = "commands_ttl",
    desc_localizations = "descriptions_default_ttl"
)]
pub(crate) struct DefaultTtl {
    #[command(
        max_length = 64,
        name_localizations = "options_duration",
        desc_localizations = "descriptions_default_ttl_duration"
    )]
    pub duration: Option<String>,
}

#[derive(CommandModel, CreateCommand)]
#[command(
    name = "add",
    name_localizations = "commands_add",
    desc_localizations = "descriptions_add"
)]
pub(crate) struct Add {
    #[command(
        max_length = 80,
        name_localizations = "options_name",
        desc_localizations = "descriptions_name"
    )]
    pub name: String,
    #[command(
        max_length = 2000,
        name_localizations = "options_body",
        desc_localizations = "descriptions_body"
    )]
    pub body: String,
}

#[derive(CommandModel, CreateCommand)]
#[command(
    name = "edit",
    name_localizations = "commands_edit",
    desc_localizations = "descriptions_edit"
)]
pub(crate) struct Edit {
    #[command(
        max_length = 80,
        autocomplete = true,
        name_localizations = "options_name",
        desc_localizations = "descriptions_name"
    )]
    pub name: String,
    #[command(
        max_length = 2000,
        name_localizations = "options_body",
        desc_localizations = "descriptions_body"
    )]
    pub body: String,
}

#[derive(CommandModel, CreateCommand)]
#[command(
    name = "remove",
    name_localizations = "commands_remove",
    desc_localizations = "descriptions_remove"
)]
pub(crate) struct Remove {
    #[command(
        max_length = 80,
        autocomplete = true,
        name_localizations = "options_name",
        desc_localizations = "descriptions_name"
    )]
    pub name: String,
}

#[derive(CommandModel, CreateCommand)]
#[command(
    name = "list",
    name_localizations = "commands_list",
    desc_localizations = "descriptions_list"
)]
pub(crate) struct List;

#[derive(CommandModel, CreateCommand)]
#[command(
    name = "copy",
    name_localizations = "commands_copy",
    desc_localizations = "descriptions_copy"
)]
pub(crate) struct CopyProfile {
    #[command(
        name_localizations = "options_target",
        desc_localizations = "descriptions_target"
    )]
    pub target: Id<UserMarker>,
    #[command(
        name_localizations = "options_scope",
        desc_localizations = "descriptions_scope"
    )]
    pub scope: Option<String>,
}

#[derive(CommandModel, CreateCommand)]
#[command(
    name = "restore",
    name_localizations = "commands_restore",
    desc_localizations = "descriptions_restore"
)]
pub(crate) struct Restore {
    #[command(
        name_localizations = "options_scope",
        desc_localizations = "descriptions_scope"
    )]
    pub scope: Option<String>,
}

#[derive(CommandModel, CreateCommand)]
#[command(
    name = "tarot",
    name_localizations = "commands_tarot",
    desc_localizations = "descriptions_tarot"
)]
pub(crate) enum Tarot {
    #[command(name = "draw")]
    Draw(Draw),
}

#[derive(CommandModel, CreateCommand)]
#[command(
    name = "settings",
    name_localizations = "commands_settings",
    desc_localizations = "descriptions_settings"
)]
pub(crate) enum Settings {
    #[command(name = "translation")]
    Translation(Translation),
    #[command(name = "ttl")]
    DefaultTtl(DefaultTtl),
}

#[derive(CommandModel, CreateCommand)]
#[command(
    name = "replies",
    name_localizations = "commands_replies",
    desc_localizations = "descriptions_replies"
)]
pub(crate) enum Replies {
    #[command(name = "add")]
    Add(Add),
    #[command(name = "edit")]
    Edit(Edit),
    #[command(name = "remove")]
    Remove(Remove),
    #[command(name = "list")]
    List(List),
}

#[derive(CommandModel, CreateCommand)]
#[command(
    name = "mimic",
    name_localizations = "commands_mimic",
    desc_localizations = "descriptions_mimic"
)]
pub(crate) enum Mimic {
    #[command(name = "copy")]
    CopyProfile(CopyProfile),
    #[command(name = "restore")]
    Restore(Restore),
}
