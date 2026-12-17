//! Download directly from the checked address. No proxy, redirect or second DNS lookup.
use std::{error::Error, io, net::IpAddr, time::Duration};

use image::ImageFormat;
use nuntius_core::{BotError, DomainError};
use reqwest::{
    Client, StatusCode,
    dns::{Addrs, Name, Resolve, Resolving},
};
use tokio::time::{Instant, sleep, timeout_at};
use url::{Host, Url};

use crate::{Media, MediaPool};

const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_ATTEMPTS: u8 = 3;

/// Validated before starting any download. DNS answers are checked separately
/// by the resolver that supplies the actual connection.
pub struct ImageSource(Url);

impl ImageSource {
    /// # Errors
    /// Rejects malformed user links, credentials and non-public literal addresses.
    pub fn link(value: &str) -> Result<Self, BotError> {
        let url = Url::parse(value).map_err(|source| {
            BotError::Input(DomainError::InvalidImageUrl).context("parse image link", source)
        })?;
        // HTTP clients bypass DNS for literal addresses.
        let public = match url.host() {
            Some(Host::Domain(_)) => true,
            Some(Host::Ipv4(ip)) => public_ip(ip.into()),
            Some(Host::Ipv6(ip)) => public_ip(ip.into()),
            None => false,
        };
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
            || !public
        {
            return Err(DomainError::InvalidImageUrl.into());
        }
        Ok(Self(url))
    }

    /// # Errors
    /// Rejects an unexpected Discord CDN host, port or scheme.
    pub fn discord(value: &str) -> Result<Self, BotError> {
        let url = Url::parse(value).map_err(|source| {
            BotError::ImageDownload.context("parse Discord asset address", source)
        })?;
        if url.scheme() != "https"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
            || !matches!(
                url.host_str(),
                Some("cdn.discordapp.com" | "media.discordapp.net")
            )
        {
            return Err(BotError::ImageDownload);
        }
        Ok(Self(url))
    }
}

struct PublicDns;

impl Resolve for PublicDns {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let addresses = tokio::net::lookup_host((name.as_str(), 0)).await?;
            let mut checked = Vec::new();
            for address in addresses {
                if !public_ip(address.ip()) {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "image host has a non-public address",
                    )
                    .into());
                }
                checked.push(address);
            }
            if checked.is_empty() {
                return Err(
                    io::Error::new(io::ErrorKind::NotFound, "image host has no addresses").into(),
                );
            }
            Ok(Box::new(checked.into_iter()) as Addrs)
        })
    }
}

/// Admit ordinary global unicast, excluding documentation, shared, reserved and transition ranges.
fn public_ip(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            !ip.is_private()
                && !ip.is_documentation()
                && !ip.is_link_local()
                && !ip.is_loopback()
                && !matches!(
                    ip.octets(),
                    [0 | 224.., ..]
                        | [100, 64..=127, ..]
                        | [192, 0, 0, _]
                        | [192, 88, 99, _]
                        | [198, 18 | 19, ..]
                )
        },
        IpAddr::V6(ip) => {
            let [prefix, next, ..] = ip.segments();
            (0x2000..=0x3FFF).contains(&prefix)
                && !matches!(
                    (prefix, next),
                    (0x2001, 0..=0x01FF | 0x0DB8) | (0x2002, _) | (0x3FFF, 0..=0x0FFF)
                )
        },
    }
}

#[derive(Clone)]
pub struct Downloader {
    client: Client,
    pool: MediaPool,
}

impl Downloader {
    /// # Errors
    /// Reports an unavailable HTTP or TLS implementation.
    pub fn new(pool: MediaPool) -> anyhow::Result<Self> {
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .no_proxy()
            .dns_resolver(PublicDns)
            .pool_idle_timeout(Duration::from_secs(30))
            .pool_max_idle_per_host(2)
            .build()?;
        Ok(Self { client, pool })
    }

    /// The caller holds one media slot for the entire operation, including uploads.
    ///
    /// # Errors
    /// Rejects forbidden addresses, non-image data, failed requests, and oversized responses.
    #[tracing::instrument(skip_all)]
    pub async fn image(&self, source: ImageSource, limit: usize) -> Result<Media, BotError> {
        if limit == 0 {
            return Err(BotError::ImageSize);
        }
        let url = source.0;
        let deadline = Instant::now() + TIMEOUT;
        tokio::select! {
            biased;
            () = self.pool.stop.cancelled() => Err(BotError::Busy),
            result = timeout_at(deadline, self.fetch(&url, limit, deadline)) => {
                result.map_err(|source| BotError::ImageDownload.context("image download deadline", source))?
            }
        }
    }

    async fn fetch(&self, url: &Url, limit: usize, deadline: Instant) -> Result<Media, BotError> {
        let mut attempt = 1;
        loop {
            // Each failed attempt drops its partial buffer before the retry delay.
            let (error, retry_after) = match self.attempt(url, limit).await {
                Ok(media) => {
                    tracing::debug!(attempt, bytes = media.len(), "image downloaded");
                    return Ok(media);
                },
                Err(Attempt::Stop(error)) => return Err(error),
                Err(Attempt::Retry(error, after)) => (error, after),
            };
            let remaining = deadline.saturating_duration_since(Instant::now());
            let Some(delay) = retry_delay(attempt, retry_after, remaining) else {
                return Err(error);
            };
            tracing::debug!(attempt, ?delay, "retrying image download");
            sleep(delay).await;
            attempt += 1;
        }
    }

    async fn attempt(&self, url: &Url, limit: usize) -> Result<Media, Attempt> {
        let mut response = self
            .client
            .get(url.clone())
            .send()
            .await
            .map_err(request_error)?;
        let status = response.status();
        if !status.is_success() {
            let error =
                BotError::ImageDownload.context("image response", anyhow::anyhow!("HTTP {status}"));
            if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
                let after = response
                    .headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|value| value.to_str().ok())
                    .and_then(delta_seconds);
                return Err(Attempt::Retry(error, after));
            }
            return Err(Attempt::Stop(error));
        }
        // Cap the last growth at the declared size without allocating it up front.
        let declared = response.content_length().unwrap_or(limit as u64);
        let capacity = usize::try_from(declared)
            .ok()
            .filter(|&size| size <= limit)
            .ok_or(Attempt::Stop(BotError::ImageSize))?;
        let mut buffer = self.pool.budget.buffer(capacity).map_err(Attempt::Stop)?;
        while let Some(chunk) = response.chunk().await.map_err(request_error)? {
            buffer.extend_from_slice(&chunk).map_err(Attempt::Stop)?;
        }
        if image_suffix(buffer.as_ref()).is_none() {
            return Err(Attempt::Stop(BotError::ImageType));
        }
        buffer.finish().map_err(Attempt::Stop)
    }
}

enum Attempt {
    Stop(BotError),
    Retry(BotError, Option<Duration>),
}

fn request_error(source: reqwest::Error) -> Attempt {
    let retry = (source.is_timeout()
        || source.is_connect()
        || source.is_request()
        || source.is_body()
        || source.is_decode())
        && !permanent_cause(&source);
    let error = BotError::ImageDownload.context("downloading image", source.without_url());
    if retry {
        Attempt::Retry(error, None)
    } else {
        Attempt::Stop(error)
    }
}

/// DNS policy errors are wrapped as connect errors by the HTTP stack.
fn permanent_cause(error: &(dyn Error + 'static)) -> bool {
    let mut current = Some(error);
    while let Some(cause) = current {
        if let Some(io) = cause.downcast_ref::<io::Error>() {
            if matches!(
                io.kind(),
                io::ErrorKind::PermissionDenied
                    | io::ErrorKind::NotFound
                    | io::ErrorKind::Unsupported
                    | io::ErrorKind::InvalidInput
                    | io::ErrorKind::InvalidData
            ) {
                return true;
            }
            // An io::Error may skip its own wrapped cause when delegating source().
            if let Some(inner) = io.get_ref() {
                current = Some(inner);
                continue;
            }
        }
        current = cause.source();
    }
    false
}

fn delta_seconds(value: &str) -> Option<Duration> {
    let digits = value.trim();
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().map(Duration::from_secs)
}

fn retry_delay(attempt: u8, after: Option<Duration>, remaining: Duration) -> Option<Duration> {
    if !(1..MAX_ATTEMPTS).contains(&attempt) {
        return None;
    }
    let delay = after.unwrap_or_else(|| {
        let base = 500u64 << (attempt - 1);
        Duration::from_millis(rand::random_range(base / 2..=base + base / 2))
    });
    (delay < remaining).then_some(delay)
}

/// Check signatures without decoding untrusted image pixels.
#[must_use]
pub fn image_suffix(bytes: &[u8]) -> Option<&'static str> {
    match image::guess_format(bytes) {
        Ok(ImageFormat::Png) => Some("png"),
        Ok(ImageFormat::Jpeg) => Some("jpg"),
        Ok(ImageFormat::Gif) => Some("gif"),
        Ok(ImageFormat::WebP) => Some("webp"),
        Ok(ImageFormat::Avif) => Some("avif"),
        // image recognizes only major brand "avif". Also accept AVIF sequences and compatible brands.
        _ if bytes.get(4..8) == Some(b"ftyp")
            && bytes[8..]
                .as_chunks::<4>()
                .0
                .iter()
                .take(6)
                .enumerate()
                .any(|(index, brand)| index != 1 && matches!(brand, b"avis" | b"avif")) =>
        {
            Some("avif")
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests;
