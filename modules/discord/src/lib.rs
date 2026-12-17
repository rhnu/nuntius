//! One Gateway connection and a shared interaction and message delivery runtime.
mod catalog;
mod commands;
mod continuations;
mod dispatch;
mod gateway;
pub use gateway::run;
mod http;
mod interaction;
mod jobs;
mod permissions;
mod profile;
mod publish;
mod sessions;
mod upload;
mod views;

use std::{collections::HashSet, path::PathBuf, sync::Arc};

use nuntius_application::Access;
use nuntius_core::Module;
use nuntius_i18n::Locale;
use nuntius_media::{MediaPool, download::Downloader, latex::LatexService, tarot::TarotService};
use nuntius_storage::{Store, backup::Backups};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

use crate::{
    catalog::Catalog, http::Discord, profile::ProfileService, publish::Publisher,
    sessions::Sessions,
};

/// Process configuration for one bot. All consumers share the same media limit.
pub struct Options {
    pub allowed: HashSet<u64>,
    pub disabled: HashSet<Module>,
    pub locale: Locale,
    pub profile_directory: PathBuf,
    pub media_concurrency: usize,
    pub media_bytes: usize,
    pub preview_bytes: usize,
    pub latex_concurrency: usize,
    pub tarot_concurrency: usize,
}

struct Bot {
    http: Discord,
    store: Store,
    access: Arc<Access>,
    catalog: Catalog,
    locale: Locale,
    publisher: Publisher,
    pool: MediaPool,
    download: Downloader,
    sessions: Sessions,
    latex: Option<LatexService>,
    tarot: Option<TarotService>,
    profile: ProfileService,
}

impl Bot {
    fn new(
        options: Options,
        http: Discord,
        store: Store,
        stop: CancellationToken,
        tasks: TaskTracker,
    ) -> anyhow::Result<Self> {
        let access = Arc::new(Access::new(options.allowed, options.disabled, http.owner));
        let pool = MediaPool::new(
            options.media_concurrency,
            options.media_bytes,
            stop.clone(),
            tasks.clone(),
        );
        let download = Downloader::new(pool.clone())?;
        let latex = access
            .enabled(Module::Latex)
            .then(|| LatexService::new(pool.clone(), options.latex_concurrency))
            .transpose()?;
        let tarot = access
            .enabled(Module::Tarot)
            .then(|| TarotService::new(pool.clone(), options.tarot_concurrency))
            .transpose()?;
        let profile = ProfileService::new(
            http.clone(),
            pool.clone(),
            download.clone(),
            Backups::new(options.profile_directory, pool.budget.clone(), tasks),
            stop.clone(),
        );
        let publisher = Publisher::new(http.clone(), store.clone(), stop);
        Ok(Self {
            http,
            store,
            access,
            catalog: Catalog::new(),
            locale: options.locale,
            publisher,
            pool,
            download,
            sessions: Sessions::new(options.preview_bytes),
            latex,
            tarot,
            profile,
        })
    }
}
