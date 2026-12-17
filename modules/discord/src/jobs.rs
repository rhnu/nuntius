//! One scheduler owns all outstanding IDs. Each worker keeps its slot until
//! the result is durable, including while retrying a busy database.

mod deletion;
mod notification;

use std::{
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use nuntius_application::Access;
use nuntius_core::{BotError, Destination, now};
use nuntius_storage::{Job, JobKind, Outcome, Store, Task, is_transient};
use tokio::{
    task::{JoinError, JoinSet},
    time::{Instant, sleep, sleep_until},
};
use tokio_util::sync::CancellationToken;

use crate::http::Discord;

const RETENTION: i64 = 7 * 24 * 60 * 60;
const MAINTENANCE_INTERVAL: Duration = Duration::from_secs(60);
const STORAGE_RETRY: Duration = Duration::from_secs(2);

struct Queue {
    kind: JobKind,
    capacity: usize,
    active: Vec<String>,
}

impl Queue {
    fn new(kind: JobKind, capacity: usize) -> Self {
        Self {
            kind,
            capacity,
            active: Vec::with_capacity(capacity),
        }
    }
}

struct Scheduler {
    store: Store,
    http: Discord,
    access: Arc<Access>,
    queues: [Queue; 3],
    workers: JoinSet<Result<String, BotError>>,
    prune_at: Instant,
}

pub(crate) async fn run(
    store: Store,
    http: Discord,
    access: Arc<Access>,
    stop: CancellationToken,
) -> Result<(), BotError> {
    let mut scheduler = Scheduler {
        store,
        http,
        access,
        queues: [
            Queue::new(JobKind::Delete, 4),
            Queue::new(JobKind::Private, 2),
            Queue::new(JobKind::Notify, 2),
        ],
        workers: JoinSet::new(),
        prune_at: Instant::now(),
    };
    while !stop.is_cancelled() {
        let deadline = match scheduler.schedule(&stop).await {
            Ok(at) => at,
            Err(error) if is_transient(&error) => {
                tracing::warn!(error = %error.report(), "scheduled work temporarily unavailable");
                Instant::now() + STORAGE_RETRY
            },
            Err(error) => return Err(error),
        };
        // A single listener consumes the store's notify_one permit. Enqueues
        // during schedule() therefore also cause a new pass.
        tokio::select! {
            biased;
            () = stop.cancelled() => break,
            Some(result) = scheduler.workers.join_next() => {
                let id = completed(result)?;
                for queue in &mut scheduler.queues {
                    queue.active.retain(|active| active != &id);
                }
            }
            () = scheduler.store.wakeup().notified() => {}
            () = sleep_until(deadline) => {}
        }
    }
    // The host owns the shutdown deadline. Do not cancel an admitted POST or
    // discard a known result just because new work is no longer accepted.
    while let Some(result) = scheduler.workers.join_next().await {
        completed(result)?;
    }
    Ok(())
}

impl Scheduler {
    async fn schedule(&mut self, stop: &CancellationToken) -> Result<Instant, BotError> {
        let mut next = Instant::now() + MAINTENANCE_INTERVAL;
        for queue in &mut self.queues {
            let slots = queue.capacity - queue.active.len();
            if slots == 0 || stop.is_cancelled() {
                continue;
            }
            let Some(due) = self.store.next_due(queue.kind, &queue.active).await? else {
                continue;
            };
            let at = now();
            if due > at {
                next = next.min(Instant::now() + until(due).min(MAINTENANCE_INTERVAL));
                continue;
            }
            if stop.is_cancelled() {
                break;
            }
            let jobs = self
                .store
                .due(
                    queue.kind,
                    at,
                    u32::try_from(slots).expect("each queue holds at most four jobs"),
                    &queue.active,
                )
                .await?;
            // A cancellation may have raced with a committed notice claim.
            // Every returned job must run, even when shutdown has started.
            for job in jobs {
                queue.active.push(job.id.clone());
                self.workers.spawn(execute(
                    self.store.clone(),
                    self.http.clone(),
                    Arc::clone(&self.access),
                    job,
                ));
            }
            // Check the next deadline with the new exclusion set.
            next = Instant::now();
        }
        if !stop.is_cancelled() && Instant::now() >= self.prune_at {
            let removed = self.store.prune(now().saturating_sub(RETENTION)).await?;
            if removed > 0 {
                tracing::debug!(removed, "pruned terminal records");
            }
            self.prune_at = if removed >= 100 {
                // Recheck deadlines and cancellation between bounded batches.
                tokio::task::yield_now().await;
                Instant::now()
            } else {
                Instant::now() + MAINTENANCE_INTERVAL
            };
        }
        Ok(next.min(self.prune_at))
    }
}

/// Translate a persisted whole-second deadline to a monotonic sleep without
/// adding the fractional second that has already elapsed.
fn until(epoch: i64) -> Duration {
    Duration::from_secs(u64::try_from(epoch).unwrap_or_default())
        .saturating_sub(UNIX_EPOCH.elapsed().unwrap_or_default())
}

fn completed(result: Result<Result<String, BotError>, JoinError>) -> Result<String, BotError> {
    result.map_err(|error| {
        BotError::Busy.context("background task stopped", std::io::Error::from(error))
    })?
}

fn failed(reason: &'static str) -> Outcome {
    Outcome::Failed {
        reason,
        notice: None,
    }
}

async fn execute(
    store: Store,
    http: Discord,
    access: Arc<Access>,
    job: Job,
) -> Result<String, BotError> {
    tracing::debug!(job_id = %job.id, attempts = job.attempts, "running scheduled task");
    let outcome = match &job.task {
        Task::Notify(notice) => notification::send(&http, &access, notice, job.attempts).await,
        Task::Private(token) => deletion::interaction(&http, &job, token, None).await,
        Task::Delete {
            user_id,
            guild_id,
            channel_id,
            message_id,
            token,
            locale,
        } => {
            let mut outcome = match token {
                Some(token) => deletion::interaction(&http, &job, token, Some(*message_id)).await,
                None => deletion::channel(&http, &job, *channel_id, *message_id).await,
            };
            if let Outcome::Failed { reason, notice } = &mut outcome
                && access.allowed(*user_id)
            {
                let destination = Destination {
                    guild_id: *guild_id,
                    channel_id: *channel_id,
                };
                *notice = Some(deletion::notice(
                    *user_id,
                    locale,
                    destination,
                    *message_id,
                    reason,
                ));
            }
            outcome
        },
    };
    loop {
        match store.finish(&job, &outcome).await {
            Ok(()) => return Ok(job.id),
            Err(error) if is_transient(&error) => {
                tracing::warn!(
                    job_id = %job.id,
                    error = %error.report(),
                    "retrying result storage without repeating the Discord operation"
                );
                sleep(STORAGE_RETRY).await;
            },
            Err(error) => return Err(error),
        }
    }
}
