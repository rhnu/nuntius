//! Registration, access control and decoding share these nine entry points.
pub(crate) mod model;

use nuntius_application::{Access, profile::ProfileScope};
use nuntius_core::{BotError, Module, Spread, TweetTranslation};
use nuntius_i18n::{Locale, Messages};
use twilight_interactions::command::{CommandModel, CreateCommand};
use twilight_model::{
    application::{
        command::{
            Command, CommandOption, CommandOptionChoice, CommandOptionChoiceValue, CommandType,
        },
        interaction::{
            InteractionContextType,
            application_command::{CommandData, CommandOptionValue},
        },
    },
    oauth::ApplicationIntegrationType,
};
use twilight_util::builder::command::CommandBuilder;

use self::model::{Hype, Latex, Mimic, Replies, Settings, Speak, Tarot};
use crate::http::Discord;

pub(crate) enum Action {
    Speak(Box<Speak>),
    Latex(Latex),
    Hype(Hype),
    Tarot(Tarot),
    Settings(Settings),
    Replies(Replies),
    Mimic(Mimic),
    Menu { target: u64, quick: bool },
}

pub(crate) struct Route {
    pub module: Module,
    definition: Command,
    pub decode: fn(CommandData) -> Result<Action, BotError>,
}

impl Route {
    /// Autocomplete payloads are partial. Read only the focused name under
    /// the two subcommands that modify an existing entry.
    pub fn prefix<'a>(&self, data: &'a CommandData) -> Option<&'a str> {
        if self.module != Module::Replies || data.kind != CommandType::ChatInput {
            return None;
        }
        let sub = data.options.first()?;
        if !matches!(sub.name.as_str(), "edit" | "remove") {
            return None;
        }
        let CommandOptionValue::SubCommand(fields) = &sub.value else {
            return None;
        };
        fields.iter().find_map(|field| match &field.value {
            CommandOptionValue::Focused(value, _) if field.name == "name" => Some(value.as_str()),
            _ => None,
        })
    }

    pub fn name(&self) -> &str { &self.definition.name }
}

pub(crate) struct Catalog(Vec<Route>);

impl Catalog {
    pub fn new() -> Self {
        Self(vec![
            slash::<Speak>(Module::Speak, |data| parse(data).map(Action::Speak)),
            slash::<Latex>(Module::Latex, |data| parse(data).map(Action::Latex)),
            slash::<Hype>(Module::Hype, |data| parse(data).map(Action::Hype)),
            slash::<Tarot>(Module::Tarot, |data| parse(data).map(Action::Tarot)),
            slash::<Settings>(Module::Settings, |data| parse(data).map(Action::Settings)),
            slash::<Replies>(Module::Replies, |data| parse(data).map(Action::Replies)),
            slash::<Mimic>(Module::Profile, |data| parse(data).map(Action::Mimic)),
            menu(false),
            menu(true),
        ])
    }

    pub fn find(&self, data: &CommandData, private: bool) -> Result<&Route, BotError> {
        if private && data.kind != CommandType::Message {
            return Err(BotError::UnsupportedContext);
        }
        self.0
            .iter()
            .find(|r| r.definition.kind == data.kind && r.name() == data.name)
            .ok_or(BotError::ModuleDisabled)
    }

    fn enabled(&self, access: &Access) -> Vec<Command> {
        self.0
            .iter()
            .filter(|r| access.enabled(r.module))
            .map(|r| r.definition.clone())
            .collect()
    }

    pub async fn register(&self, http: &Discord, access: &Access) -> Result<(), BotError> {
        let commands = self.enabled(access);
        for command in &commands {
            twilight_validate::command::command(command).map_err(|error| {
                BotError::InvalidResponse
                    .context(format!("validate command {}", command.name), error)
            })?;
        }
        // An empty PUT is intentional when every module is disabled.
        let registered = http
            .list(
                "register global commands",
                http.client()
                    .interaction(http.app_id)
                    .set_global_commands(&commands),
            )
            .await?;
        tracing::info!(count = registered.len(), "global commands registered");
        Ok(())
    }
}

fn parse<T: CommandModel>(data: CommandData) -> Result<T, BotError> {
    T::from_interaction(data.into()).map_err(|error| {
        // Twilight's Display can include option values. Retain only the structural failure.
        use twilight_interactions::error::ParseError;
        let description = match error {
            ParseError::EmptyOptions => "empty subcommand",
            ParseError::Option(_) => "unexpected or invalid command option",
        };
        BotError::InvalidResponse.context("decode command", anyhow::anyhow!(description))
    })
}

fn slash<T: CreateCommand>(
    module: Module,
    decode: fn(CommandData) -> Result<Action, BotError>,
) -> Route {
    use ApplicationIntegrationType::{GuildInstall, UserInstall};
    let mut definition: Command = T::create_command().into();
    definition.contexts = Some(vec![InteractionContextType::Guild]);
    definition.integration_types = Some(if module == Module::Profile {
        vec![GuildInstall, UserInstall]
    } else {
        vec![UserInstall]
    });
    choices(&mut definition.options);
    Route {
        module,
        definition,
        decode,
    }
}

fn menu(quick: bool) -> Route {
    use InteractionContextType::{BotDm, Guild, PrivateChannel};
    let label = |locale: Locale| {
        let m = locale.messages();
        if quick {
            m.commands_quick_reply().to_string()
        } else {
            m.commands_reply().to_string()
        }
    };
    let definition = CommandBuilder::new(label(Locale::En), "", CommandType::Message)
        .name_localizations(translations(label))
        .contexts([Guild, BotDm, PrivateChannel])
        .integration_types([ApplicationIntegrationType::UserInstall])
        .build();
    let decode = if quick {
        |data| target(&data, true)
    } else {
        |data| target(&data, false)
    };
    Route {
        module: Module::Replies,
        definition,
        decode,
    }
}

fn target(data: &CommandData, quick: bool) -> Result<Action, BotError> {
    let id = data.target_id.ok_or(BotError::InvalidResponse)?;
    Ok(Action::Menu {
        target: id.get(),
        quick,
    })
}

fn translations(label: impl Fn(Locale) -> String) -> [(&'static str, String); 2] {
    [Locale::ZhCn, Locale::ZhTw].map(|locale| (locale.tag(), label(locale)))
}

fn choice(value: &str, label: impl Fn(Locale) -> String) -> CommandOptionChoice {
    CommandOptionChoice {
        name: label(Locale::En),
        name_localizations: Some(
            translations(label)
                .into_iter()
                .map(|(tag, text)| (tag.into(), text))
                .collect(),
        ),
        value: CommandOptionChoiceValue::String(value.into()),
    }
}

fn choices(options: &mut [CommandOption]) {
    for option in options {
        if let Some(subcommands) = &mut option.options {
            choices(subcommands);
        }
        option.choices = match option.name.as_str() {
            "deck" => Some(vec![choice("waite", |locale| {
                locale.messages().tarot_decks_waite().to_string()
            })]),
            "spread" => Some(
                Spread::ALL
                    .iter()
                    .map(|&spread| choice(spread.as_ref(), |l| l.spread(spread)))
                    .collect(),
            ),
            "suffix" => Some(
                [
                    TweetTranslation::Off,
                    TweetTranslation::Zh,
                    TweetTranslation::ZhHk,
                ]
                .map(|value| choice(value.value(), |l| l.translation(value)))
                .into(),
            ),
            "scope" => Some(
                SCOPES
                    .iter()
                    .map(|&(value, scope)| choice(value, |l| scope_label(&l.messages(), scope)))
                    .collect(),
            ),
            _ => None,
        }
    }
}

const SCOPES: [(&str, ProfileScope); 3] = [
    ("here", ProfileScope::Here),
    ("all", ProfileScope::All),
    ("global", ProfileScope::Global),
];

pub(crate) fn scope(value: Option<&str>) -> Result<ProfileScope, BotError> {
    let name = value.unwrap_or("here");
    SCOPES
        .iter()
        .find_map(|&(key, s)| (name == key).then_some(s))
        .ok_or(BotError::InvalidResponse)
}

fn scope_label(m: &Messages, scope: ProfileScope) -> String {
    match scope {
        ProfileScope::Here => m.profile_scope_here(),
        ProfileScope::All => m.profile_scope_all(),
        ProfileScope::Global => m.profile_scope_global(),
    }
    .to_string()
}

#[cfg(test)]
mod tests;
