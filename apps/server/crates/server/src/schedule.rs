//! When to check a feed next (ported from legacy `core/src/schedule.rs`).
//!
//! Healthy feeds are checked about four times per average gap between their
//! recent posts, never sooner than the feed's own TTL or `Cache-Control`
//! hint, within the configured bounds; feeds idle for a month drop to the
//! slowest rate. Failing feeds back off exponentially from the minimum.

use std::time::Duration;

use chrono::{DateTime, Utc};

/// Interval bounds from the configuration.
#[derive(Debug, Clone, Copy)]
pub struct Bounds {
    pub min: Duration,
    pub default: Duration,
    pub max: Duration,
}

/// What the schedule is based on.
#[derive(Debug, Clone, Default)]
pub struct Inputs<'a> {
    pub ttl_minutes: Option<i64>,
    pub max_age_secs: Option<i64>,
    /// Recent entries' times, newest first.
    pub recent: &'a [DateTime<Utc>],
    /// Consecutive failures including this one (0 when it succeeded).
    pub error_count: i64,
}

pub fn next_interval(b: Bounds, i: &Inputs<'_>, now: DateTime<Utc>) -> Duration {
    let min = b.min.as_secs().max(60) as i64;
    let max = (b.max.as_secs() as i64).max(min);
    if i.error_count > 0 {
        let exp = u32::try_from((i.error_count - 1).min(16)).unwrap_or(16);
        let secs = min
            .saturating_mul(2_i64.saturating_pow(exp))
            .clamp(min, max);
        return Duration::from_secs(secs.unsigned_abs());
    }
    let mut secs = b.default.as_secs() as i64;
    if i.recent.len() >= 3 {
        let newest = i.recent[0];
        let oldest = i.recent[i.recent.len() - 1];
        let gaps = i64::try_from(i.recent.len() - 1).unwrap_or(1);
        let avg_gap = (newest - oldest).num_seconds() / gaps;
        if avg_gap > 0 {
            secs = avg_gap / 4;
        }
        if (now - newest).num_seconds() > 30 * 86_400 {
            secs = secs.max(max);
        }
    }
    if let Some(ttl) = i.ttl_minutes {
        secs = secs.max(ttl.saturating_mul(60));
    }
    if let Some(max_age) = i.max_age_secs {
        secs = secs.max(max_age);
    }
    Duration::from_secs(secs.clamp(min, max).unsigned_abs())
}

/// Applies what subscribers asked for (`lumen_store::RefreshOverride`):
/// when every active subscription names an interval, the shortest one
/// replaces the automatic schedule; when only some do, the feed is checked
/// at the sooner of the two. Never more often than the configured minimum.
pub fn with_override(
    b: Bounds,
    automatic: Duration,
    shortest_secs: Option<i64>,
    all_set: bool,
) -> Duration {
    let Some(asked) = shortest_secs else {
        return automatic;
    };
    let min = b.min.as_secs().max(60);
    let asked = Duration::from_secs(asked.unsigned_abs().max(min));
    if all_set { asked } else { automatic.min(asked) }
}

/// Spreads checks by ±10%, stable per feed, so feeds added together don't
/// stay in lockstep.
pub fn jitter(d: Duration, feed_id: i64) -> Duration {
    let secs = d.as_secs() as i64;
    let spread = secs / 10;
    if spread == 0 {
        return d;
    }
    let offset = (feed_id.wrapping_mul(2_654_435_761) as u64 % (2 * spread as u64 + 1)) as i64;
    Duration::from_secs((secs - spread + offset).unsigned_abs())
}

#[cfg(test)]
mod tests {
    use chrono::Duration as Span;

    use super::*;

    const B: Bounds = Bounds {
        min: Duration::from_secs(600),
        default: Duration::from_secs(1800),
        max: Duration::from_secs(86_400),
    };

    fn secs(i: &Inputs<'_>) -> u64 {
        next_interval(B, i, Utc::now()).as_secs()
    }

    #[test]
    fn default_without_history() {
        assert_eq!(secs(&Inputs::default()), 1800);
    }

    #[test]
    fn adaptive_from_post_frequency() {
        let now = Utc::now();
        let every_4h: Vec<_> = (0..10).map(|n| now - Span::hours(4 * n)).collect();
        assert_eq!(
            secs(&Inputs {
                recent: &every_4h,
                ..Default::default()
            }),
            3600
        );
        let every_minute: Vec<_> = (0..10).map(|n| now - Span::minutes(n)).collect();
        assert_eq!(
            secs(&Inputs {
                recent: &every_minute,
                ..Default::default()
            }),
            600
        );
        let dormant: Vec<_> = (0..5)
            .map(|n| now - Span::days(90) - Span::hours(n))
            .collect();
        assert_eq!(
            secs(&Inputs {
                recent: &dormant,
                ..Default::default()
            }),
            86_400
        );
    }

    #[test]
    fn hints_and_backoff() {
        let mut i = Inputs {
            ttl_minutes: Some(120),
            ..Default::default()
        };
        assert_eq!(secs(&i), 7200);
        i.max_age_secs = Some(10_000);
        assert_eq!(secs(&i), 10_000);
        i.error_count = 1;
        assert_eq!(secs(&i), 600);
        i.error_count = 3;
        assert_eq!(secs(&i), 2400);
        i.error_count = 40;
        assert_eq!(secs(&i), 86_400);
    }

    #[test]
    fn subscriber_intervals() {
        let auto = Duration::from_secs(1800);
        assert_eq!(with_override(B, auto, None, false), auto);
        // Everyone asked for a day: a day, even though automatic is sooner.
        assert_eq!(with_override(B, auto, Some(86_400), true).as_secs(), 86_400);
        // Some are automatic: the sooner wins.
        assert_eq!(with_override(B, auto, Some(86_400), false), auto);
        assert_eq!(with_override(B, auto, Some(900), false).as_secs(), 900);
        // Never below the server's minimum (600 s here).
        assert_eq!(with_override(B, auto, Some(60), true).as_secs(), 600);
    }

    #[test]
    fn jitter_stays_within_ten_percent() {
        for id in 0..500 {
            let j = jitter(Duration::from_secs(1000), id).as_secs();
            assert!((900..=1100).contains(&j));
        }
    }
}
