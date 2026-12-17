//! Short, owner-bound interaction state. Nothing here is resumed after restart.
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use nuntius_application::{
    Access,
    personal::{LIST_SIZE, SELECT_SIZE},
};
use nuntius_core::{BotError, Module, Ttl, now};
use nuntius_media::{ByteBudget, Media, MediaReservation};
use strum::{AsRefStr, EnumString};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

use crate::interaction::{Invocation, SESSION_SECONDS};

const MAX_SESSIONS: usize = 256;

#[derive(Clone, Copy, Debug, EnumString, AsRefStr, PartialEq, Eq)]
#[strum(serialize_all = "snake_case")]
pub(crate) enum Verb {
    Write,
    Select,
    Next,
    Previous,
    Submit,
    Send,
    Cancel,
}

/// Buttons reference a version of a view. Opening another modal invalidates
/// only the previous form, leaving the original menu usable if dismissed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Control {
    key: u128,
    version: u64,
    pub verb: Verb,
}

impl Control {
    pub fn parse(value: &str) -> Result<Self, BotError> {
        let parse = || {
            let (key, rest) = value.split_once(':')?;
            let (version, verb) = rest.split_once(':')?;
            Some(Self {
                key: u128::from_str_radix(key, 16).ok()?,
                version: u64::from_str_radix(version, 16).ok()?,
                verb: verb.parse().ok()?,
            })
        };
        parse().ok_or(BotError::ExpiredSession)
    }
}

pub(crate) enum Panel {
    Write {
        target: u64,
    },
    Picker {
        target: u64,
        ids: Vec<i64>,
    },
    List,
    Preview {
        png: Media,
        ttl: Ttl,
        _charge: MediaReservation,
    },
}

impl Panel {
    pub fn size(&self) -> Result<u64, BotError> {
        match self {
            Self::List => Ok(LIST_SIZE),
            Self::Picker { .. } => Ok(SELECT_SIZE),
            _ => Err(BotError::ExpiredSession),
        }
    }

    pub fn target(&self) -> Result<u64, BotError> {
        match self {
            Self::Write { target } | Self::Picker { target, .. } => Ok(*target),
            _ => Err(BotError::ExpiredSession),
        }
    }
}

#[derive(Default, Clone)]
pub(crate) struct Draft {
    pub body: Option<String>,
    pub duration: Option<String>,
}

pub(crate) struct Form {
    pub nonce: u64,
    pub item: Option<i64>,
    pub draft: Draft,
}

pub(crate) struct Session {
    key: u128,
    version: u64,
    pub origin: Invocation,
    pub panel: Panel,
    pub page: u64,
    pub form: Option<Form>,
}

impl Session {
    pub fn expires(&self) -> i64 { self.origin.created_at() + SESSION_SECONDS }

    pub fn control(&self, verb: Verb) -> String {
        format!("{:x}:{:x}:{}", self.key, self.version, verb.as_ref())
    }

    pub fn modal_id(&self, nonce: u64) -> String {
        format!("{:x}:{nonce:x}:{}", self.key, Verb::Submit.as_ref())
    }

    pub fn set_page(&mut self, page: u64, ids: Vec<i64>) {
        if let Panel::Picker { ids: shown, .. } = &mut self.panel {
            *shown = ids;
        }
        self.form = None;
        self.version = rand::random();
        self.page = page;
    }

    fn authorize(
        &self,
        action: Control,
        current: &Invocation,
        access: &Access,
    ) -> Result<(), BotError> {
        let module = if matches!(self.panel, Panel::Preview { .. }) {
            Module::Latex
        } else {
            Module::Replies
        };
        current.authorize(access, module)?;
        if self.origin.user != current.user {
            return Err(BotError::NoPermission);
        }
        if self.origin.destination != current.destination {
            return Err(BotError::WrongChannel);
        }
        let expected = if action.verb == Verb::Submit {
            self.form.as_ref().map(|form| form.nonce)
        } else {
            Some(self.version)
        };
        if expected != Some(action.version) {
            return Err(BotError::ExpiredSession);
        }
        Ok(())
    }
}

struct Slot {
    expires: i64,
    session: Arc<AsyncMutex<Session>>,
}

pub(crate) struct Sessions {
    active: Mutex<HashMap<u128, Slot>>,
    previews: ByteBudget,
}

impl Sessions {
    pub fn new(preview_bytes: usize) -> Self {
        Self {
            active: Mutex::new(HashMap::new()),
            previews: ByteBudget::new(preview_bytes),
        }
    }

    pub fn preview(&self, png: Media, ttl: Ttl) -> Result<Panel, BotError> {
        let charge = self
            .previews
            .try_reserve(png.allocated_bytes())
            .map_err(|error| BotError::LatexBusy.context("reserve preview", error))?;
        Ok(Panel::Preview {
            png,
            ttl,
            _charge: charge,
        })
    }

    pub fn start(
        &self,
        origin: &Invocation,
        panel: Panel,
    ) -> Result<OwnedMutexGuard<Session>, BotError> {
        let key = rand::random();
        let session = Session {
            key,
            version: rand::random(),
            origin: origin.clone(),
            panel,
            page: 0,
            form: None,
        };
        let expires = session.expires();
        let mut active = self.active.lock().expect("session index poisoned");
        if active.len() >= MAX_SESSIONS || active.contains_key(&key) {
            return Err(BotError::Busy);
        }
        let state = Arc::new(AsyncMutex::new(session));
        let guard = Arc::clone(&state)
            .try_lock_owned()
            .expect("new session is private");
        active.insert(
            key,
            Slot {
                expires,
                session: state,
            },
        );
        Ok(guard)
    }

    /// Acquire the per-session lock while still holding the index. A concurrent
    /// click cannot queue behind an operation that has consumed its session.
    pub fn open(
        &self,
        action: Control,
        current: &Invocation,
        access: &Access,
    ) -> Result<OwnedMutexGuard<Session>, BotError> {
        let active = self.active.lock().expect("session index poisoned");
        let slot = active
            .get(&action.key)
            .filter(|slot| slot.expires > now())
            .ok_or(BotError::ExpiredSession)?;
        let session = Arc::clone(&slot.session)
            .try_lock_owned()
            .map_err(|_busy| BotError::Busy)?;
        session.authorize(action, current, access)?;
        Ok(session)
    }

    pub fn end(&self, session: &Session) {
        self.active
            .lock()
            .expect("session index poisoned")
            .remove(&session.key);
    }

    pub fn expire(&self) {
        let at = now();
        self.active
            .lock()
            .expect("session index poisoned")
            .retain(|_, slot| slot.expires > at);
    }
}

#[cfg(test)]
mod tests;
