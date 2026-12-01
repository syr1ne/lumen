//! Background upkeep for the admin's settings: putting changes made by
//! other server processes into effect, and the retention job (deleting old
//! read entries, `lumen_store::retention`).

use std::time::Duration;

use chrono::Utc;
use lumen_api::AppState;
use tokio::sync::watch;

/// How often saved settings are reloaded (changes made through this
/// process apply at once; this catches the others').
const RELOAD_EVERY: Duration = Duration::from_secs(60);
/// How often retention runs.
const RETENTION_EVERY: Duration = Duration::from_secs(60 * 60);
/// Most entries one retention run deletes; the rest wait for the next run,
/// so a first run on a large database doesn't hold the database for long.
pub const RETENTION_MAX_PER_RUN: u64 = 50_000;

/// Deletes old read entries when retention is on. Returns how many went.
pub async fn run_retention(state: &AppState) -> Result<u64, lumen_store::StoreError> {
    let days = state.live.get().retention.days;
    if days == 0 {
        return Ok(0);
    }
    let cutoff = Utc::now() - chrono::Duration::days(i64::from(days));
    state
        .store
        .purge_read_entries(cutoff, RETENTION_MAX_PER_RUN)
        .await
}

/// Runs the reload and retention loops until `shutdown` turns true.
pub async fn run(state: AppState, mut shutdown: watch::Receiver<bool>) {
    let mut reload = tokio::time::interval(RELOAD_EVERY);
    let mut retention = tokio::time::interval(RETENTION_EVERY);
    // The first retention run waits a few minutes after startup.
    retention.reset_after(Duration::from_secs(5 * 60));
    reload.reset();
    loop {
        tokio::select! {
            _ = reload.tick() => {
                if let Err(e) = state.load_settings().await {
                    tracing::warn!(error = ?e, "reloading server settings failed");
                }
                // Accounts made through another process (several replicas)
                // close private networks here too within a minute.
                if let Err(e) = state.refresh_network_policy().await {
                    tracing::warn!(error = ?e, "recounting accounts failed");
                }
            }
            _ = retention.tick() => {
                match run_retention(&state).await {
                    Ok(0) => {}
                    Ok(n) => tracing::info!(entries = n, "retention deleted old read entries"),
                    Err(e) => tracing::warn!(error = %e, "retention failed"),
                }
            }
            _ = shutdown.changed() => {}
        }
        if *shutdown.borrow() {
            return;
        }
    }
}
