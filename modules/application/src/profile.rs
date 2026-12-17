//! Decisions and user-visible results for changes to the bot's own profile.

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ProfileScope {
    #[default]
    Here,
    All,
    Global,
}

impl ProfileScope {
    /// "Here" cannot expand to any other guild if the bot has not joined this one.
    pub fn destinations(self, current: u64, joined: &[u64]) -> &[u64] {
        match self {
            Self::Here => joined
                .iter()
                .find(|&&guild| guild == current)
                .map_or(&[], std::slice::from_ref),
            Self::All => joined,
            Self::Global => &[],
        }
    }

    pub fn action(self, target: Option<u64>) -> ProfileAction {
        match (self, target) {
            (_, Some(_)) => ProfileAction::Change,
            (Self::Global, None) => ProfileAction::Restore,
            (_, None) => ProfileAction::Reset,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileAction {
    Change,
    Reset,
    Restore,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileOutcome {
    Complete,
    Partial,
    Unknown,
    NoCurrentGuild,
    NoGuilds,
    NoBackup,
}

/// An update counts as applied only after confirmation. An interrupted request
/// is distinct from a rejection or a change that was never submitted.
#[derive(Debug)]
pub struct ProfileReport {
    pub scope: ProfileScope,
    pub action: ProfileAction,
    pub total: usize,
    pub applied: usize,
    pub unknown: usize,
    pub banner_preserved: bool,
    pub name_pending: bool,
    pub backup_retained: bool,
}

impl ProfileReport {
    /// Count guilds, or the image update and optional rename for a global change.
    pub fn new(scope: ProfileScope, action: ProfileAction, total: usize) -> Self {
        Self {
            scope,
            action,
            total,
            applied: 0,
            unknown: 0,
            banner_preserved: false,
            name_pending: scope == ProfileScope::Global && total > 1,
            backup_retained: scope == ProfileScope::Global && total != 0,
        }
    }

    pub fn failed(&self) -> usize { self.total - self.applied - self.unknown }

    pub fn outcome(&self) -> ProfileOutcome {
        if self.total == 0 {
            return match self.scope {
                ProfileScope::Here => ProfileOutcome::NoCurrentGuild,
                ProfileScope::All => ProfileOutcome::NoGuilds,
                ProfileScope::Global => ProfileOutcome::NoBackup,
            };
        }
        if self.unknown != 0 {
            ProfileOutcome::Unknown
        } else if !self.changes_complete()
            || (self.action == ProfileAction::Restore && self.backup_retained)
        {
            ProfileOutcome::Partial
        } else {
            ProfileOutcome::Complete
        }
    }

    /// A partial or ambiguous restore must leave the original available.
    pub fn can_remove_backup(&self) -> bool {
        self.action == ProfileAction::Restore && self.backup_retained && self.changes_complete()
    }

    fn changes_complete(&self) -> bool {
        self.applied == self.total && !self.banner_preserved && !self.name_pending
    }
}

/// Preserve the longest prefix Discord accepts, including full surrogate pairs.
pub fn bounded_name(name: &str) -> &str {
    let mut remaining = 32usize;
    for (index, character) in name.char_indices() {
        let Some(left) = remaining.checked_sub(character.len_utf16()) else {
            return &name[..index];
        };
        remaining = left;
    }
    name
}

#[cfg(test)]
mod tests;
