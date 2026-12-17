//! Business decisions shared by commands, menus and their continuations.
pub mod delivery;
pub mod personal;
pub mod profile;

use std::collections::HashSet;

use nuntius_core::{BotError, Module};

/// A process uses one access policy, including for old command registrations
/// still cached by clients and continuations of a menu interaction.
pub struct Access {
    allowed: HashSet<u64>,
    disabled: HashSet<Module>,
    owner: Option<u64>,
}

impl Access {
    pub fn new(allowed: HashSet<u64>, disabled: HashSet<Module>, owner: Option<u64>) -> Self {
        Self {
            allowed,
            disabled,
            owner,
        }
    }

    pub fn allowed(&self, user: u64) -> bool { self.allowed.contains(&user) }

    pub fn enabled(&self, module: Module) -> bool { !self.disabled.contains(&module) }

    /// Authorize a user and, for private channels, verify their own installation.
    ///
    /// # Errors
    /// Rejects unauthorized, disabled, or guild-only operations in a private channel.
    pub fn authorize(
        &self,
        user: u64,
        module: Module,
        private: bool,
        installation: Option<u64>,
    ) -> Result<(), BotError> {
        if !self.allowed(user) || (module == Module::Profile && self.owner != Some(user)) {
            return Err(BotError::NoPermission);
        }
        if !self.enabled(module) {
            return Err(BotError::ModuleDisabled);
        }
        if private && (module != Module::Replies || installation != Some(user)) {
            return Err(BotError::UnsupportedContext);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
