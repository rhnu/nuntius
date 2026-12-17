//! A bot keeps its first global profile until a complete restoration.

use std::{
    borrow::Cow,
    fs::{self, File},
    io::{self, BufWriter, Read, Write},
    path::PathBuf,
    sync::Arc,
};

use base64::{display::Base64Display, prelude::*};
use nuntius_core::BotError;
use nuntius_media::{ByteBudget, Media, download::image_suffix};
use serde::{Deserialize, Serialize, Serializer};
use tokio::sync::Mutex;
use tokio_util::task::TaskTracker;

pub const MAX_PROFILE_IMAGE_BYTES: usize = 8 * 1024 * 1024;
// Two 8 MiB images in base64 plus the username and JSON syntax.
const MAX_BACKUP_BYTES: usize = 24 * 1024 * 1024;

/// Raw images retain their shared media allocation until written or uploaded.
pub struct ProfileBackup {
    pub username: String,
    pub avatar: Option<Media>,
    pub banner: Option<Media>,
}

pub struct Backups {
    directory: Arc<Mutex<Directory>>,
    tasks: TaskTracker,
    budget: ByteBudget,
}

struct Directory {
    path: PathBuf,
    pending_sync: Vec<PathBuf>,
}

impl Backups {
    #[must_use]
    pub fn new(path: PathBuf, budget: ByteBudget, tasks: TaskTracker) -> Self {
        Self {
            tasks,
            directory: Arc::new(Mutex::new(Directory {
                path,
                pending_sync: Vec::new(),
            })),
            budget,
        }
    }

    /// # Errors
    /// An unreadable or damaged original blocks all further global changes.
    pub async fn load(&self, bot: u64) -> Result<Option<ProfileBackup>, BotError> {
        let budget = self.budget.clone();
        self.run(move |directory| {
            let path = directory.file(bot);
            let mut file = match File::open(path) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(BotError::Storage.context("open profile backup", error)),
            };
            let metadata = file
                .metadata()
                .map_err(io_error("inspect profile backup"))?;
            if !metadata.is_file() || metadata.len() > MAX_BACKUP_BYTES as u64 {
                return Err(invalid("expected a bounded regular file"));
            }
            let length = usize::try_from(metadata.len())
                .map_err(|error| BotError::Storage.context("profile backup length", error))?;
            let _lease = budget.try_reserve(length)?;
            let mut bytes = vec![0; length];
            file.read_exact(&mut bytes)
                .map_err(io_error("read profile backup"))?;
            if file
                .read(&mut [0])
                .map_err(io_error("check profile backup length"))?
                != 0
            {
                return Err(invalid("file grew while reading"));
            }
            let original = parse(&bytes, &budget)?;
            // A previous atomic publication may have succeeded just before a failed sync.
            sync_directory(&directory.path)?;
            Ok(Some(original))
        })
        .await
    }

    /// Publish in the same directory so an interrupted write cannot expose a partial file.
    ///
    /// # Errors
    /// Refuses to replace an existing original. A failed sync blocks the mutation.
    pub async fn save_original(&self, bot: u64, backup: ProfileBackup) -> Result<(), BotError> {
        self.run(move |directory| {
            directory.ensure()?;
            let mut temporary = tempfile::NamedTempFile::new_in(&directory.path)
                .map_err(io_error("create temporary profile backup"))?;
            let mut writer = BufWriter::new(&mut temporary);
            backup.write(&mut writer)?;
            writer.flush().map_err(io_error("flush profile backup"))?;
            drop(writer);
            temporary
                .as_file()
                .sync_all()
                .map_err(io_error("sync profile backup"))?;
            temporary
                .persist_noclobber(directory.file(bot))
                .map_err(|error| {
                    BotError::Storage.context("publish original profile", error.error)
                })?;
            sync_directory(&directory.path)
        })
        .await
    }

    /// # Errors
    /// Reports a failed removal or directory sync after confirmed restoration.
    pub async fn remove(&self, bot: u64) -> Result<(), BotError> {
        self.run(move |directory| {
            fs::remove_file(directory.file(bot))
                .map_err(io_error("remove restored profile backup"))?;
            sync_directory(&directory.path)
        })
        .await
    }

    async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Directory) -> Result<T, BotError> + Send + 'static,
    ) -> Result<T, BotError> {
        // The actual blocking operation owns this guard even if its caller times out.
        let mut guard = Arc::clone(&self.directory)
            .try_lock_owned()
            .map_err(|_busy| BotError::Busy)?;
        self.tasks
            .spawn_blocking(move || work(&mut guard))
            .await
            .map_err(|error| {
                BotError::Storage
                    .context("join profile backup operation", std::io::Error::from(error))
            })?
    }
}

impl Directory {
    fn file(&self, bot: u64) -> PathBuf { self.path.join(format!("{bot}.json")) }

    /// Remember the parent entries that still need syncing after a failed mkdir or fsync.
    fn ensure(&mut self) -> Result<(), BotError> {
        if self.pending_sync.is_empty() {
            let mut parent = self.path.clone();
            let mut parents = Vec::new();
            while !parent
                .try_exists()
                .map_err(io_error("inspect profile directory"))?
            {
                if !parent.pop() || parent.as_os_str().is_empty() {
                    parent = PathBuf::from(".");
                }
                parents.push(parent.clone());
            }
            self.pending_sync = parents;
        }
        fs::create_dir_all(&self.path).map_err(io_error("create profile directory"))?;
        while let Some(parent) = self.pending_sync.last() {
            sync_directory(parent)?;
            self.pending_sync.pop();
        }
        Ok(())
    }
}

#[cfg(unix)]
fn sync_directory(path: &std::path::Path) -> Result<(), BotError> {
    File::open(path)
        .and_then(|dir| dir.sync_all())
        .map_err(io_error("sync profile directory"))
}

#[cfg(not(unix))]
#[expect(
    clippy::unnecessary_wraps,
    reason = "directory fsync is available on Unix"
)]
fn sync_directory(_path: &std::path::Path) -> Result<(), BotError> { Ok(()) }

fn io_error(action: &'static str) -> impl FnOnce(io::Error) -> BotError {
    move |error| BotError::Storage.context(action, error)
}

fn invalid(reason: &'static str) -> BotError {
    BotError::Storage.context("validate profile backup", anyhow::anyhow!(reason))
}

#[derive(Serialize)]
struct Saved<'a> {
    username: &'a str,
    avatar: Option<Encoded<'a>>,
    banner: Option<Encoded<'a>>,
}

struct Encoded<'a>(&'a [u8]);

impl Serialize for Encoded<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // serde_json streams collect_str straight to the writer without duplicating the image.
        serializer.collect_str(&Base64Display::new(self.0, &BASE64_STANDARD))
    }
}

impl ProfileBackup {
    fn write(&self, writer: impl Write) -> Result<(), BotError> {
        validate_name(&self.username)?;
        for image in self.avatar.iter().chain(self.banner.iter()) {
            validate_image(image)?;
        }
        let saved = Saved {
            username: &self.username,
            avatar: self.avatar.as_deref().map(Encoded),
            banner: self.banner.as_deref().map(Encoded),
        };
        serde_json::to_writer(writer, &saved)
            .map_err(|error| BotError::Storage.context("write original profile", error))
    }
}

#[derive(Deserialize)]
struct Stored<'a> {
    #[serde(borrow)]
    username: Cow<'a, str>,
    // A missing field is a damaged backup. An explicit null clears the original override.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    avatar: Option<&'a str>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    banner: Option<&'a str>,
}

fn parse(bytes: &[u8], budget: &ByteBudget) -> Result<ProfileBackup, BotError> {
    // Only escaped strings can require owned scratch space while borrowing the JSON input.
    let _scratch = if bytes.contains(&b'\\') {
        Some(budget.try_reserve(bytes.len() * 3)?)
    } else {
        None
    };
    let stored: Stored<'_> = serde_json::from_slice(bytes).map_err(|error| {
        // A malformed value can appear verbatim in serde's error message.
        BotError::Storage.context(
            "parse original profile",
            anyhow::anyhow!(
                "{:?} at line {}, column {}",
                error.classify(),
                error.line(),
                error.column()
            ),
        )
    })?;
    validate_name(&stored.username)?;
    let decode = |value: &str| {
        if value.len() > MAX_PROFILE_IMAGE_BYTES.div_ceil(3) * 4 {
            return Err(invalid("image exceeds size limit"));
        }
        let lease = budget.try_reserve(base64::decoded_len_estimate(value.len()))?;
        let image = BASE64_STANDARD
            .decode(value)
            .map_err(|error| BotError::Storage.context("decode profile image", error))?;
        validate_image(&image)?;
        lease.finish(image)
    };
    Ok(ProfileBackup {
        username: stored.username.into_owned(),
        avatar: stored.avatar.map(decode).transpose()?,
        banner: stored.banner.map(decode).transpose()?,
    })
}

fn validate_name(value: &str) -> Result<(), BotError> {
    if value.trim().is_empty() || value.encode_utf16().count() > 32 {
        return Err(invalid("invalid username"));
    }
    Ok(())
}

fn validate_image(value: &[u8]) -> Result<(), BotError> {
    if value.len() > MAX_PROFILE_IMAGE_BYTES || !matches!(image_suffix(value), Some("gif" | "png"))
    {
        return Err(invalid("unsupported or oversized image"));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
