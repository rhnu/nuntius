//! The SDK owns each uploaded file and builds one contiguous multipart body.
use std::time::Duration;

use nuntius_application::delivery::{Images, MAX_UPLOAD_BYTES};
use nuntius_core::BotError;
use nuntius_media::{
    Media, MediaPool, MediaReservation,
    download::{Downloader, ImageSource, image_suffix},
};
use tokio::{sync::OwnedSemaphorePermit, time::timeout};
use twilight_model::http::attachment::Attachment;

/// All admission permits follow the outgoing request, including preview edits.
pub(crate) struct Upload {
    pub files: Vec<Attachment>,
    _reservations: Vec<MediaReservation>,
    _slot: OwnedSemaphorePermit,
}

impl Upload {
    pub fn png(
        pool: &MediaPool,
        slot: OwnedSemaphorePermit,
        name: &str,
        png: Media,
        limit: u64,
    ) -> Result<Self, BotError> {
        if png.len() as u64 > limit {
            return Err(BotError::ImageSize);
        }
        Self::build(pool, slot, vec![(name.into(), png)])
    }

    pub async fn images(
        pool: &MediaPool,
        downloader: &Downloader,
        images: Images<'_>,
        limit: u64,
    ) -> Result<Option<Self>, BotError> {
        if images.is_empty() {
            return Ok(None);
        }
        let sources = images
            .attachments
            .into_iter()
            .map(ImageSource::discord)
            .chain(images.links.into_iter().map(ImageSource::link))
            .collect::<Result<Vec<_>, _>>()?;
        let slot = pool.admit()?;
        let limit = usize::try_from(limit).unwrap_or(usize::MAX);
        let mut files = Vec::new();
        let mut remaining = MAX_UPLOAD_BYTES;
        // One download at a time per message bounds memory and preserves order.
        timeout(Duration::from_secs(45), async {
            for (index, source) in sources.into_iter().enumerate() {
                if remaining == 0 {
                    return Err(BotError::ImageSize);
                }
                let media = downloader.image(source, limit.min(remaining)).await?;
                let ext = image_suffix(&media).ok_or(BotError::ImageType)?;
                remaining -= media.len();
                files.push((format!("image-{}.{ext}", index + 1), media));
            }
            Ok(())
        })
        .await
        .map_err(|err| BotError::ImageDownload.context("prepare images within deadline", err))??;
        Self::build(pool, slot, files).map(Some)
    }

    fn build(
        pool: &MediaPool,
        slot: OwnedSemaphorePermit,
        items: Vec<(String, Media)>,
    ) -> Result<Self, BotError> {
        let bytes = items.iter().map(|(_, media)| media.len()).sum::<usize>();
        // The final boundary can resize a full multipart buffer. During growth
        // the previous allocation can coexist with a new one twice as large.
        let mut permits = vec![pool.budget.try_reserve((bytes + 32 * 1024) * 3)?];
        let mut files = Vec::with_capacity(items.len());
        for (id, (name, media)) in items.into_iter().enumerate() {
            let (data, permit) = media.into_upload(&pool.budget)?;
            permits.push(permit);
            files.push(Attachment::from_bytes(name, data, id as u64));
        }
        Ok(Self {
            files,
            _reservations: permits,
            _slot: slot,
        })
    }
}
