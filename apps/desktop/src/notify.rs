//! System notifications for a rule's "notify me" (the server's `notify`
//! event, which reaches the shell on its live event stream). Shown only
//! while the window is hidden or in the background (an open, focused page
//! shows its own toast), at most a few a minute so a busy rule can't flood
//! the screen. Clicking one opens the entry.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use serde::Deserialize;

/// The `notify` event (apps/server/crates/api/src/events.rs).
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct NotifyEvent {
    pub entry_id: i64,
    pub feed_id: i64,
    pub title: Option<String>,
    pub feed_title: String,
}

/// The event, if this live event is a `notify`.
pub fn parse(event: &serde_json::Value) -> Option<NotifyEvent> {
    if event.get("type")?.as_str()? != "notify" {
        return None;
    }
    serde_json::from_value(event.clone())
        .ok()
        .filter(|e: &NotifyEvent| e.entry_id > 0)
}

/// What the notification says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: String,
    pub entry_id: i64,
}

fn clean(s: &str, max: usize) -> String {
    let s: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(max)
        .collect();
    s.trim().to_owned()
}

/// The feed's name over the entry's title (`untitled` when it has none).
pub fn notice(e: &NotifyEvent, untitled: &str) -> Notice {
    let feed = clean(&e.feed_title, 100);
    let title = e
        .title
        .as_deref()
        .map(|t| clean(t, 300))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| untitled.to_owned());
    Notice {
        title: if feed.is_empty() {
            "Lumen".into()
        } else {
            feed
        },
        body: title,
        entry_id: e.entry_id,
    }
}

/// Show it? Only when turned on and the person isn't looking at the app.
pub fn wanted(enabled: bool, window_visible: bool, window_focused: bool) -> bool {
    enabled && !(window_visible && window_focused)
}

/// At most `max` notifications in any `window`.
#[derive(Debug)]
pub struct Throttle {
    max: usize,
    window: Duration,
    shown: VecDeque<Instant>,
}

impl Default for Throttle {
    fn default() -> Self {
        Self::new(4, Duration::from_secs(60))
    }
}

impl Throttle {
    pub fn new(max: usize, window: Duration) -> Self {
        Self {
            max,
            window,
            shown: VecDeque::new(),
        }
    }

    /// Records a notification at `now` if one may be shown.
    pub fn allow(&mut self, now: Instant) -> bool {
        while self
            .shown
            .front()
            .is_some_and(|t| now.duration_since(*t) >= self.window)
        {
            self.shown.pop_front();
        }
        if self.shown.len() >= self.max {
            return false;
        }
        self.shown.push_back(now);
        true
    }
}

/// The entry a clicked notification is about (stored in its `extra`).
pub const ENTRY_KEY: &str = "entry_id";

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_notify_events_only() {
        let e = json!({"type": "notify", "entry_id": 9, "feed_id": 2, "title": "Hello", "feed_title": "Blog"});
        assert_eq!(
            parse(&e),
            Some(NotifyEvent {
                entry_id: 9,
                feed_id: 2,
                title: Some("Hello".into()),
                feed_title: "Blog".into()
            })
        );
        assert_eq!(
            parse(&json!({"type": "entries_added", "feed_id": 1, "count": 2})),
            None
        );
        assert_eq!(parse(&json!({"type": "notify", "entry_id": 1})), None);
        assert_eq!(
            parse(
                &json!({"type": "notify", "entry_id": -1, "feed_id": 2, "title": null, "feed_title": "B"})
            ),
            None
        );
    }

    #[test]
    fn notices_are_tidy() {
        let e = NotifyEvent {
            entry_id: 3,
            feed_id: 1,
            title: Some("Line\none".into()),
            feed_title: "  Feed\u{7} ".into(),
        };
        let n = notice(&e, "New entry");
        assert_eq!(n.title, "Feed");
        assert_eq!(n.body, "Line one");
        assert_eq!(n.entry_id, 3);
        let untitled = NotifyEvent {
            title: None,
            feed_title: String::new(),
            ..e.clone()
        };
        let n = notice(&untitled, "Neuer Eintrag");
        assert_eq!(
            (n.title.as_str(), n.body.as_str()),
            ("Lumen", "Neuer Eintrag")
        );
        let long = NotifyEvent {
            title: Some("x".repeat(5000)),
            ..e
        };
        assert_eq!(notice(&long, "-").body.len(), 300);
    }

    #[test]
    fn only_when_the_app_is_out_of_sight() {
        assert!(wanted(true, false, false));
        assert!(wanted(true, true, false));
        assert!(!wanted(true, true, true));
        assert!(!wanted(false, false, false));
    }

    #[test]
    fn a_busy_rule_cant_flood_the_screen() {
        let mut t = Throttle::new(2, Duration::from_secs(60));
        let start = Instant::now();
        assert!(t.allow(start));
        assert!(t.allow(start + Duration::from_secs(1)));
        assert!(!t.allow(start + Duration::from_secs(2)));
        assert!(!t.allow(start + Duration::from_secs(59)));
        assert!(t.allow(start + Duration::from_secs(60)));
        assert!(!t.allow(start + Duration::from_secs(60)));
        assert!(t.allow(start + Duration::from_secs(61)));
    }
}
