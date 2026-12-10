use std::sync::Arc;
use std::time::Duration;
use tracing::{debug, error, info};

use crate::bot::state::BotStateStore;

pub fn spawn_bot_ttl_cleanup(
    store: Arc<BotStateStore>,
    swaps_ttl_days: u32,
    events_ttl_hours: u32,
    interval_secs: u64,
) {
    tokio::spawn(async move {
        run_bot_ttl_cleanup(&store, swaps_ttl_days, events_ttl_hours).await;

        let mut interval = tokio::time::interval(Duration::from_secs(interval_secs));
        loop {
            interval.tick().await;
            run_bot_ttl_cleanup(&store, swaps_ttl_days, events_ttl_hours).await;
        }
    });
}

async fn run_bot_ttl_cleanup(
    store: &BotStateStore,
    swaps_ttl_days: u32,
    events_ttl_hours: u32,
) {
    run_processed_swaps_cleanup(store, swaps_ttl_days).await;
    run_processed_events_cleanup(store, events_ttl_hours).await;
}

async fn run_processed_swaps_cleanup(store: &BotStateStore, ttl_days: u32) {
    match store.delete_processed_swaps_older_than(ttl_days).await {
        Ok(0) => {
            debug!(ttl_days, "bot_processed_swaps ttl cleanup: nothing to delete");
        }
        Ok(deleted) => {
            info!(deleted, ttl_days, "bot_processed_swaps ttl cleanup");
        }
        Err(err) => {
            error!(?err, ttl_days, "bot_processed_swaps ttl cleanup failed");
        }
    }
}

async fn run_processed_events_cleanup(store: &BotStateStore, ttl_hours: u32) {
    match store.delete_processed_events_older_than(ttl_hours).await {
        Ok(0) => {
            debug!(ttl_hours, "bot_processed_events ttl cleanup: nothing to delete");
        }
        Ok(deleted) => {
            info!(deleted, ttl_hours, "bot_processed_events ttl cleanup");
        }
        Err(err) => {
            error!(?err, ttl_hours, "bot_processed_events ttl cleanup failed");
        }
    }
}
