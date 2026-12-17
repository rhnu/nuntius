//! Bound concurrent work independently of how long its output remains available.
pub mod budget;
pub mod download;
pub mod latex;
pub mod tarot;

use std::sync::Arc;

pub use budget::{ByteBudget, Media, MediaReservation};
use nuntius_core::BotError;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

const MAX_PNG_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone)]
pub struct MediaPool {
    pub budget: ByteBudget,
    slots: Arc<Semaphore>,
    stop: CancellationToken,
    tasks: TaskTracker,
}

impl MediaPool {
    #[must_use]
    pub fn new(
        max_concurrent: usize,
        byte_limit: usize,
        stop: CancellationToken,
        tasks: TaskTracker,
    ) -> Self {
        Self {
            slots: Arc::new(Semaphore::new(max_concurrent)),
            budget: ByteBudget::new(byte_limit),
            stop,
            tasks,
        }
    }

    /// Hold one slot from preparation through the final upload.
    ///
    /// # Errors
    /// Reports overload or shutdown immediately, without queuing the request.
    pub fn admit(&self) -> Result<OwnedSemaphorePermit, BotError> {
        if self.stop.is_cancelled() {
            return Err(BotError::Busy);
        }
        Arc::clone(&self.slots)
            .try_acquire_owned()
            .map_err(|_closed_or_busy| BotError::Busy)
    }
}
