//! One shard for a personal deployment. Admission never blocks heartbeats.
use std::{sync::Arc, time::Duration};

use anyhow::{Result, anyhow};
use nuntius_storage::Store;
use secrecy::{ExposeSecret as _, SecretString};
use tokio::{
    task::{JoinError, JoinSet},
    time::{Instant, MissedTickBehavior, interval, timeout},
};
use tokio_util::{sync::CancellationToken, task::TaskTracker};
use twilight_gateway::{
    CloseFrame, Event, EventTypeFlags, Intents, Shard, ShardId, ShardState, StreamExt as _,
    error::{ReceiveMessageError, ReceiveMessageErrorType},
};

use crate::{
    Bot, Options,
    http::{Discord, safe_cause},
    jobs,
};

const MAX_IN_FLIGHT: usize = 64;
const FEEDBACK_SLOTS: usize = 8;

/// Register only enabled global commands and serve both interactions and durable work.
/// Cancelling stop drains admitted requests. The process owns the shutdown deadline.
///
/// # Errors
/// Fails on initialization, a fatal gateway error, or an unexpected scheduler exit.
pub async fn run(
    options: Options,
    token: SecretString,
    store: Store,
    stop: CancellationToken,
    tasks: TaskTracker,
) -> Result<()> {
    let http = tokio::select! {
        () = stop.cancelled() => return Ok(()),
        result = Discord::connect(&token) => result?,
    };
    let bot = Arc::new(Bot::new(
        options,
        http.clone(),
        store.clone(),
        stop.clone(),
        tasks,
    )?);
    tokio::select! {
        () = stop.cancelled() => return Ok(()),
        result = bot.catalog.register(&http, &bot.access) => result?,
    }
    let shard = Shard::new(
        ShardId::ONE,
        token.expose_secret().to_owned(),
        Intents::empty(),
    );
    let access = Arc::clone(&bot.access);
    let (gateway, maintenance) = tokio::join!(serve(bot, shard, stop.clone()), async {
        let _shutdown = stop.clone().drop_guard();
        jobs::run(store, http, access, stop).await
    },);
    gateway?;
    maintenance?;
    Ok(())
}

async fn serve(bot: Arc<Bot>, mut shard: Shard, stop: CancellationToken) -> Result<()> {
    let events =
        EventTypeFlags::INTERACTION_CREATE | EventTypeFlags::READY | EventTypeFlags::RESUMED;
    let mut active = JoinSet::new();
    let mut expire = interval(Duration::from_secs(15));
    expire.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let result = loop {
        let event = tokio::select! {
            biased;
            () = stop.cancelled() => break Ok(()),
            Some(done) = active.join_next() => {
                completed(done);
                continue;
            }
            _tick = expire.tick() => {
                bot.sessions.expire();
                continue;
            }
            item = shard.next_event(events) => item,
        };
        match event {
            Some(Ok(Event::InteractionCreate(interaction))) => {
                let received = Instant::now();
                if active.len() >= MAX_IN_FLIGHT + FEEDBACK_SLOTS {
                    tracing::warn!(
                        interaction = %interaction.0.id,
                        "interaction and overload response slots exhausted"
                    );
                    continue;
                }
                let overloaded = active.len() >= MAX_IN_FLIGHT;
                let bot = Arc::clone(&bot);
                active.spawn(async move {
                    bot.handle(interaction, received, overloaded).await;
                });
            },
            Some(Ok(Event::Ready(ready))) => {
                tracing::info!(bot = %ready.user.id, "gateway ready");
            },
            Some(Ok(Event::Resumed)) => tracing::info!("gateway session resumed"),
            Some(Ok(Event::GatewayClose(frame))) => {
                let code = frame.map(|frame| frame.code);
                if matches!(shard.state(), ShardState::FatallyClosed) {
                    break Err(anyhow!("gateway closed permanently with code {code:?}"));
                }
                tracing::warn!(code, "gateway disconnected, waiting for reconnect");
            },
            Some(Err(error)) => receive_error(&error),
            Some(Ok(_)) => {},
            None => break Err(anyhow!("gateway stream ended unexpectedly")),
        }
    };
    stop.cancel();
    tracing::info!(in_flight = active.len(), "stopped admitting interactions");
    if result.is_ok() && shard.state().is_identified() {
        shard.close(CloseFrame::NORMAL);
        // The shard flushes close frames only while it is being polled.
        if timeout(
            Duration::from_secs(2),
            shard.next_event(EventTypeFlags::empty()),
        )
        .await
        .is_err()
        {
            tracing::warn!("gateway close deadline reached");
        }
    }
    while let Some(done) = active.join_next().await {
        completed(done);
    }
    result
}

fn completed(result: Result<(), JoinError>) {
    if let Err(error) = result {
        tracing::error!(
            task = %error.id(),
            panicked = error.is_panic(),
            "interaction task exited unexpectedly"
        );
    }
}

/// The SDK's error Display may contain the complete raw gateway event.
fn receive_error(error: &ReceiveMessageError) {
    let operation = match error.kind() {
        ReceiveMessageErrorType::Deserializing { .. } => "deserialize event",
        ReceiveMessageErrorType::Compression => "decompress frame",
        ReceiveMessageErrorType::Reconnect => "reconnect",
        _ => "receive frame",
    };
    let cause = safe_cause(error).map(|reason| reason.to_string());
    tracing::warn!(operation, cause, "recoverable gateway failure");
}
