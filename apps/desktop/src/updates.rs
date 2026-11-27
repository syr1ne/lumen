//! When the shell looks for an update by itself: 20 seconds after it
//! starts if the last check was a day or more ago, then daily; an hour
//! after a failed check (offline, say). Only builds with the updater
//! compiled in check at all. Finding an update only tells the page, which
//! offers "Restart to update": nothing installs without a click.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;

/// Between successful checks.
pub const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
/// After start, so the check doesn't compete with loading the app.
pub const FIRST_DELAY: Duration = Duration::from_secs(20);
/// After a failed check.
pub const RETRY: Duration = Duration::from_secs(60 * 60);

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// How long to wait before the first background check, given when the
/// last one happened (Unix seconds).
pub fn first_delay(last_check: Option<u64>, now: u64) -> Duration {
    match last_check {
        // A clock that went backwards: check soon rather than in years.
        Some(last) if last <= now => {
            let due = last.saturating_add(INTERVAL.as_secs());
            Duration::from_secs(due.saturating_sub(now)).max(FIRST_DELAY)
        }
        _ => FIRST_DELAY,
    }
}

/// The wait after a check.
pub fn next_delay(succeeded: bool) -> Duration {
    if succeeded { INTERVAL } else { RETRY }
}

/// `lumen://update`'s payload.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum UpdateNotice {
    Available {
        version: String,
        notes: Option<String>,
    },
    /// Only after a check someone asked for (the menu item).
    None,
    Error {
        message: String,
    },
}

/// Remembers which version the page was told about, so the daily check
/// doesn't repeat itself while the app keeps running.
#[derive(Debug, Default)]
pub struct Announced(Option<String>);

impl Announced {
    pub fn first_time(&mut self, version: &str) -> bool {
        if self.0.as_deref() == Some(version) {
            return false;
        }
        self.0 = Some(version.to_owned());
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedules_the_background_check() {
        let now = 1_800_000_000;
        let day = INTERVAL.as_secs();
        assert_eq!(first_delay(None, now), FIRST_DELAY);
        // Checked long ago, or a day ago exactly: soon after start.
        assert_eq!(first_delay(Some(now - 3 * day), now), FIRST_DELAY);
        assert_eq!(first_delay(Some(now - day), now), FIRST_DELAY);
        // Checked an hour ago: the rest of the day.
        assert_eq!(
            first_delay(Some(now - 3600), now),
            Duration::from_secs(day - 3600)
        );
        // Almost due: not before the start delay.
        assert_eq!(first_delay(Some(now - day + 5), now), FIRST_DELAY);
        // A last check "in the future" (clock changed).
        assert_eq!(first_delay(Some(now + 10 * day), now), FIRST_DELAY);
        assert_eq!(next_delay(true), INTERVAL);
        assert_eq!(next_delay(false), RETRY);
    }

    #[test]
    fn tells_the_page_once_per_version() {
        let mut a = Announced::default();
        assert!(a.first_time("0.2.0"));
        assert!(!a.first_time("0.2.0"));
        assert!(a.first_time("0.3.0"));
    }

    #[test]
    fn notices_are_tagged() {
        let v = serde_json::to_value(UpdateNotice::Available {
            version: "0.2.0".into(),
            notes: None,
        })
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({"status": "available", "version": "0.2.0", "notes": null})
        );
        assert_eq!(
            serde_json::to_value(UpdateNotice::None).unwrap(),
            serde_json::json!({"status": "none"})
        );
    }
}
