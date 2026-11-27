//! The content views a feed can be shown in.

use serde::{Deserialize, Serialize};

/// The six content views. Stored as an integer ([`ViewType::as_i64`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewType {
    /// Long-form posts.
    #[default]
    Articles = 0,
    /// Short posts, mostly untitled.
    Social = 1,
    /// Image-first feeds.
    Pictures = 2,
    /// Video channels.
    Videos = 3,
    /// Podcasts.
    Audio = 4,
    /// Alerts and release notes.
    Notifications = 5,
}

impl ViewType {
    /// Every view, in display order.
    pub const ALL: [ViewType; 6] = [
        ViewType::Articles,
        ViewType::Social,
        ViewType::Pictures,
        ViewType::Videos,
        ViewType::Audio,
        ViewType::Notifications,
    ];

    /// From the stored integer; unknown values are [`ViewType::Articles`].
    pub fn from_i64(v: i64) -> Self {
        match v {
            1 => Self::Social,
            2 => Self::Pictures,
            3 => Self::Videos,
            4 => Self::Audio,
            5 => Self::Notifications,
            _ => Self::Articles,
        }
    }

    /// The stored integer.
    pub fn as_i64(self) -> i64 {
        self as i64
    }

    /// The query-string / JSON spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Articles => "articles",
            Self::Social => "social",
            Self::Pictures => "pictures",
            Self::Videos => "videos",
            Self::Audio => "audio",
            Self::Notifications => "notifications",
        }
    }

    /// The English name (OPML folder names; the UI translates its own).
    pub fn label(self) -> &'static str {
        match self {
            Self::Articles => "Articles",
            Self::Social => "Social",
            Self::Pictures => "Pictures",
            Self::Videos => "Videos",
            Self::Audio => "Audio",
            Self::Notifications => "Notifications",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ViewType;

    #[test]
    fn integers_and_names_round_trip() {
        for v in ViewType::ALL {
            assert_eq!(ViewType::from_i64(v.as_i64()), v);
            assert_eq!(
                serde_json::to_string(&v).unwrap(),
                format!("\"{}\"", v.as_str())
            );
        }
        assert_eq!(ViewType::from_i64(99), ViewType::Articles);
    }
}
