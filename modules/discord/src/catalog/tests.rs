use std::collections::HashSet;

use nuntius_application::Access;
use nuntius_core::Module;
use twilight_model::application::{command::CommandType, interaction::InteractionContextType};

use super::Catalog;

#[test]
fn only_menus_admit_private_interactions() {
    let commands = Catalog::new().enabled(&Access::new([1].into(), HashSet::new(), None));
    let mut private = 0;
    for command in commands {
        twilight_validate::command::command(&command).unwrap();
        if command
            .contexts
            .unwrap()
            .contains(&InteractionContextType::PrivateChannel)
        {
            assert_eq!(command.kind, CommandType::Message);
            private += 1;
        }
    }
    assert_eq!(private, 2);
}

#[test]
fn disabling_replies_removes_both_message_menus() {
    let access = Access::new([1].into(), [Module::Replies].into(), None);
    let commands = Catalog::new().enabled(&access);
    assert!(
        commands
            .iter()
            .all(|c| c.kind != CommandType::Message && c.name != "replies")
    );
    assert!(commands.iter().any(|c| c.name == "speak"));
}
