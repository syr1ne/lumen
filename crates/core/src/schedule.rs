//! Refresh interval policy (pure functions, unit tested).

use lumen_db::settings::FetchSettings;

pub struct IntervalInputs<'a> {
    pub settings: &'a FetchSettings,
    /// User override in seconds.
    pub override_secs: Option<i64>,
    /// `<ttl>` in minutes.
    pub ttl_minutes: Option<i64>,
    /// `Cache-Control: max-age` in seconds.
    pub max_age_secs: Option<i64>,
    /// Newest-first publish timestamps (ms) of recent entries.
    pub recent_ms: &'a [i64],
    /// Consecutive failures *including* the current one (0 on success).
    pub error_count: i64,
}

/// Seconds until the next check.
///
/// * errors: exponential backoff from the minimum interval, capped at the maximum;
/// * user override wins otherwise;
/// * adaptive: a quarter of the average gap between recent posts, so a feed that
///   posts hourly is checked every ~15 min and a weekly blog a few times a day;
/// * publisher hints (`ttl`, `max-age`) are honoured as a lower bound;
/// * everything is clamped to `[min, max]`.
pub fn next_interval_secs(i: &IntervalInputs<'_>) -> i64 {
    let s = i.settings;
    let (min, max) = (
        s.min_interval_secs.max(60),
        s.max_interval_secs.max(s.min_interval_secs.max(60)),
    );
    if i.error_count > 0 {
        let exp = (i.error_count - 1).min(16) as u32;
        return min
            .saturating_mul(2_i64.saturating_pow(exp))
            .clamp(min, max);
    }
    if let Some(o) = i.override_secs {
        return o.max(60);
    }
    let mut secs = s.default_interval_secs;
    if i.recent_ms.len() >= 3 {
        let newest = i.recent_ms[0];
        let oldest = i.recent_ms[i.recent_ms.len() - 1];
        let avg_gap_secs = (newest - oldest) / 1000 / (i.recent_ms.len() as i64 - 1);
        if avg_gap_secs > 0 {
            secs = avg_gap_secs / 4;
        }
        // Dormant feeds (nothing for a long time) slow down further.
        let idle_secs = (chrono::Utc::now().timestamp_millis() - newest) / 1000;
        if idle_secs > 30 * 86_400 {
            secs = secs.max(max);
        }
    }
    if let Some(ttl) = i.ttl_minutes {
        secs = secs.max(ttl.saturating_mul(60));
    }
    if let Some(ma) = i.max_age_secs {
        secs = secs.max(ma);
    }
    secs.clamp(min, max)
}

/// Add ±10% deterministic jitter (based on the feed id) so feeds added together
/// don't all refresh in the same instant.
pub fn jitter(secs: i64, feed_id: i64) -> i64 {
    let spread = secs / 10;
    if spread == 0 {
        return secs;
    }
    let h = (feed_id.wrapping_mul(2_654_435_761) as u64 % (2 * spread as u64 + 1)) as i64;
    secs - spread + h
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs<'a>(s: &'a FetchSettings, recent: &'a [i64]) -> IntervalInputs<'a> {
        IntervalInputs {
            settings: s,
            override_secs: None,
            ttl_minutes: None,
            max_age_secs: None,
            recent_ms: recent,
            error_count: 0,
        }
    }

    #[test]
    fn default_without_history() {
        let s = FetchSettings::default();
        assert_eq!(
            next_interval_secs(&inputs(&s, &[])),
            s.default_interval_secs
        );
    }

    #[test]
    fn adaptive_from_post_frequency() {
        let s = FetchSettings::default();
        let now = chrono::Utc::now().timestamp_millis();
        let hourly: Vec<i64> = (0..10).map(|i| now - i * 3_600_000).collect();
        assert_eq!(next_interval_secs(&inputs(&s, &hourly)), 900);
        let every_minute: Vec<i64> = (0..10).map(|i| now - i * 60_000).collect();
        assert_eq!(
            next_interval_secs(&inputs(&s, &every_minute)),
            s.min_interval_secs
        );
        let dormant: Vec<i64> = (0..5)
            .map(|i| now - 90 * 86_400_000 - i * 3_600_000)
            .collect();
        assert_eq!(
            next_interval_secs(&inputs(&s, &dormant)),
            s.max_interval_secs
        );
    }

    #[test]
    fn honours_hints_override_and_backoff() {
        let s = FetchSettings::default();
        let mut i = inputs(&s, &[]);
        i.ttl_minutes = Some(120);
        assert_eq!(next_interval_secs(&i), 7200);
        i.override_secs = Some(600);
        assert_eq!(next_interval_secs(&i), 600);
        i.error_count = 1;
        assert_eq!(next_interval_secs(&i), s.min_interval_secs);
        i.error_count = 3;
        assert_eq!(next_interval_secs(&i), s.min_interval_secs * 4);
        i.error_count = 40;
        assert_eq!(next_interval_secs(&i), s.max_interval_secs);
    }

    #[test]
    fn jitter_stays_within_ten_percent() {
        for id in 0..500 {
            let j = jitter(1000, id);
            assert!((900..=1100).contains(&j));
        }
    }
}
