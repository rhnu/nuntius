//! A shared byte limit covers active downloads, generated PNGs, previews and upload copies.
use std::{fmt, ops::Deref, sync::Arc};

use nuntius_core::BotError;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// The last owner releases the bytes before their permits become available.
#[derive(Clone)]
pub struct Media(Arc<Allocation>);

struct Allocation {
    bytes: Vec<u8>,
    reservation: MediaReservation,
}

impl Media {
    #[must_use]
    pub fn allocated_bytes(&self) -> usize { self.0.bytes.capacity() }

    /// Move a single-owner allocation into the SDK, copying only shared previews.
    /// The caller keeps the returned permit for as long as it holds the bytes.
    ///
    /// # Errors
    /// Reports insufficient space for a copy.
    pub fn into_upload(self, budget: &ByteBudget) -> Result<(Vec<u8>, MediaReservation), BotError> {
        match Arc::try_unwrap(self.0) {
            Ok(owned) => Ok((owned.bytes, owned.reservation)),
            Err(shared) => {
                let charge = budget.try_reserve(shared.bytes.len())?;
                Ok((shared.bytes.clone(), charge))
            },
        }
    }
}

impl Deref for Media {
    type Target = [u8];

    fn deref(&self) -> &[u8] { self.0.bytes.as_slice() }
}

impl AsRef<[u8]> for Media {
    fn as_ref(&self) -> &[u8] { self }
}

impl fmt::Debug for Media {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Media")
            .field("len", &self.len())
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
pub struct ByteBudget(Arc<Semaphore>);

impl ByteBudget {
    #[must_use]
    pub fn new(bytes: usize) -> Self { Self(Arc::new(Semaphore::new(bytes))) }

    /// Reserve the peak allocation before constructing a request or media buffer.
    ///
    /// # Errors
    /// Reports an oversized allocation or insufficient free space.
    pub fn try_reserve(&self, bytes: usize) -> Result<MediaReservation, BotError> {
        let count = u32::try_from(bytes).map_err(|_overflow| BotError::ImageSize)?;
        Arc::clone(&self.0)
            .try_acquire_many_owned(count)
            .map(MediaReservation)
            .map_err(|_closed_or_busy| BotError::Busy)
    }

    /// Start empty and only charge for allocated bytes.
    ///
    /// # Errors
    /// Reports a closed budget.
    pub fn buffer(&self, limit: usize) -> Result<MediaBuffer, BotError> {
        Ok(MediaBuffer {
            bytes: Vec::new(),
            reservation: self.try_reserve(0)?,
            budget: self.clone(),
            limit,
        })
    }
}

/// Owns a permit for every byte of a single allocation or temporary peak.
pub struct MediaReservation(OwnedSemaphorePermit);

impl MediaReservation {
    /// Transfer only the live allocation into the resulting shared handle.
    ///
    /// # Errors
    /// Rejects a vector that would exceed the reserved memory.
    pub fn finish(mut self, bytes: Vec<u8>) -> Result<Media, BotError> {
        let excess = self
            .0
            .num_permits()
            .checked_sub(bytes.capacity())
            .ok_or(BotError::ImageSize)?;
        drop(self.0.split(excess));
        Ok(Media(Arc::new(Allocation {
            bytes,
            reservation: self,
        })))
    }
}

pub struct MediaBuffer {
    bytes: Vec<u8>,
    reservation: MediaReservation,
    budget: ByteBudget,
    limit: usize,
}

impl MediaBuffer {
    /// Append a complete chunk. Growth temporarily needs room for both allocations.
    ///
    /// # Errors
    /// Rejects an oversized chunk or a growth peak beyond the shared budget.
    pub fn extend_from_slice(&mut self, chunk: &[u8]) -> Result<(), BotError> {
        if chunk.len() > self.limit - self.bytes.len() {
            return Err(BotError::ImageSize);
        }
        let needed = self.bytes.len() + chunk.len();
        if needed > self.bytes.capacity() {
            let target = self
                .bytes
                .capacity()
                .saturating_mul(2)
                .max(needed)
                .min(self.limit);
            let lease = self.budget.try_reserve(target)?;
            self.bytes
                .try_reserve_exact(target - self.bytes.len())
                .map_err(|source| BotError::Busy.context("growing media buffer", source))?;
            self.reservation = lease;
        }
        self.bytes.extend_from_slice(chunk);
        Ok(())
    }

    /// Freeze the allocation and its permit without copying bytes.
    ///
    /// # Errors
    /// Rejects any allocation exceeding its reservation.
    pub fn finish(self) -> Result<Media, BotError> { self.reservation.finish(self.bytes) }
}

impl AsRef<[u8]> for MediaBuffer {
    fn as_ref(&self) -> &[u8] { &self.bytes }
}

#[cfg(test)]
mod tests;
