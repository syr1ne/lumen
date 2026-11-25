//! Command-line arguments.

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};
use lumen_types::ViewType;

#[derive(Debug, Parser)]
#[command(
    name = "lumen",
    version,
    about = "Command-line client for the Lumen RSS reader",
    after_help = "Environment: LUMEN_SERVER and LUMEN_TOKEN override the stored sign-in; \
                  LUMEN_PASSWORD is used by `lumen login` instead of prompting; \
                  LUMEN_CONFIG sets the config file path."
)]
pub struct Cli {
    /// Print the API's JSON instead of tables.
    #[arg(long, global = true)]
    pub json: bool,
    /// Lumen server, e.g. https://rss.example.com (default http://127.0.0.1:8420).
    #[arg(long, global = true, value_name = "URL")]
    pub server: Option<String>,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Sign in and store an API token.
    Login {
        #[arg(long)]
        email: Option<String>,
    },
    /// Revoke the stored token and forget it.
    Logout,
    /// Server version, signed-in user and unread count.
    Status,
    /// List subscriptions with unread counts.
    Feeds,
    /// Follow a feed (feed URL, site URL, domain or rsshub:// route).
    Subscribe {
        url: String,
        /// Put it in this folder.
        #[arg(long, value_name = "ID")]
        folder: Option<i64>,
        #[arg(long, value_parser = parse_view)]
        view: Option<ViewType>,
        /// Custom title.
        #[arg(long)]
        title: Option<String>,
    },
    /// Stop following a feed.
    Unsubscribe { feed_id: i64 },
    /// Fetch new entries (one feed waits for the result; otherwise queued).
    Refresh {
        #[arg(long, value_name = "ID")]
        feed: Option<i64>,
        #[arg(long, value_name = "ID", conflicts_with = "feed")]
        folder: Option<i64>,
    },
    /// List entries, newest first.
    Entries {
        #[arg(long, value_name = "ID", conflicts_with_all = ["folder", "list", "view"])]
        feed: Option<i64>,
        /// A folder and its sub-folders.
        #[arg(long, value_name = "ID", conflicts_with_all = ["list", "view"])]
        folder: Option<i64>,
        #[arg(long, value_name = "ID", conflicts_with = "view")]
        list: Option<i64>,
        #[arg(long, value_parser = parse_view)]
        view: Option<ViewType>,
        /// Only unread entries.
        #[arg(long, conflicts_with = "starred")]
        unread: bool,
        /// Only starred entries.
        #[arg(long)]
        starred: bool,
        #[arg(long, default_value_t = 30)]
        limit: i64,
        /// Continue from a previous page.
        #[arg(long)]
        cursor: Option<String>,
    },
    /// Show an entry as text.
    Read {
        entry_id: i64,
        /// Fetch the full article from the original page first.
        #[arg(long)]
        full: bool,
    },
    /// Change the state of entries.
    Mark {
        action: MarkAction,
        #[arg(required = true, num_args = 1..)]
        ids: Vec<i64>,
    },
    /// Full-text search.
    Search {
        #[arg(required = true, num_args = 1..)]
        query: Vec<String>,
        #[arg(long)]
        limit: Option<i64>,
    },
    /// List your lists.
    Lists,
    /// Import or export subscriptions as OPML.
    Opml {
        #[command(subcommand)]
        command: OpmlCommand,
    },
}

#[derive(Debug, Subcommand)]
pub enum OpmlCommand {
    /// Write all subscriptions as OPML (to stdout without a file).
    Export { file: Option<PathBuf> },
    /// Import an OPML file; feeds you already follow are skipped.
    Import {
        file: PathBuf,
        /// Import under this folder instead of the top level.
        #[arg(long, value_name = "ID")]
        folder: Option<i64>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum MarkAction {
    Read,
    Unread,
    Star,
    Unstar,
    /// Add to read later.
    Later,
    /// Remove from read later.
    Unlater,
}

impl MarkAction {
    /// The `/api/entries/state` field and value.
    pub fn field(self) -> (&'static str, bool) {
        match self {
            Self::Read => ("read", true),
            Self::Unread => ("read", false),
            Self::Star => ("starred", true),
            Self::Unstar => ("starred", false),
            Self::Later => ("read_later", true),
            Self::Unlater => ("read_later", false),
        }
    }

    pub fn past_tense(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Unread => "unread",
            Self::Star => "starred",
            Self::Unstar => "unstarred",
            Self::Later => "saved for later",
            Self::Unlater => "removed from read later",
        }
    }
}

pub fn parse_view(s: &str) -> Result<ViewType, String> {
    let s = s.trim().to_ascii_lowercase();
    ViewType::ALL
        .into_iter()
        .find(|v| v.as_str() == s)
        .ok_or_else(|| {
            let names: Vec<_> = ViewType::ALL.iter().map(|v| v.as_str()).collect();
            format!("expected one of: {}", names.join(", "))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn clap_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn global_flags_go_anywhere() {
        let cli = Cli::parse_from(["lumen", "entries", "--json", "--unread", "--feed", "3"]);
        assert!(cli.json);
        match cli.command {
            Command::Entries {
                feed,
                unread,
                limit,
                ..
            } => {
                assert_eq!(feed, Some(3));
                assert!(unread);
                assert_eq!(limit, 30);
            }
            other => panic!("{other:?}"),
        }
        let cli = Cli::parse_from(["lumen", "login", "--server", "https://x", "--email", "a@b"]);
        assert_eq!(cli.server.as_deref(), Some("https://x"));
    }

    #[test]
    fn conflicting_filters_are_rejected() {
        assert!(Cli::try_parse_from(["lumen", "entries", "--unread", "--starred"]).is_err());
        assert!(Cli::try_parse_from(["lumen", "entries", "--feed", "1", "--folder", "2"]).is_err());
        assert!(Cli::try_parse_from(["lumen", "mark", "read"]).is_err());
    }

    #[test]
    fn views_parse() {
        assert_eq!(parse_view("Videos"), Ok(ViewType::Videos));
        assert!(parse_view("nope").unwrap_err().contains("articles"));
        let cli = Cli::parse_from(["lumen", "subscribe", "x.test", "--view", "audio"]);
        assert!(matches!(
            cli.command,
            Command::Subscribe {
                view: Some(ViewType::Audio),
                ..
            }
        ));
    }

    #[test]
    fn mark_actions_map_to_fields() {
        let cli = Cli::parse_from(["lumen", "mark", "unstar", "1", "2"]);
        match cli.command {
            Command::Mark { action, ids } => {
                assert_eq!(action.field(), ("starred", false));
                assert_eq!(ids, vec![1, 2]);
            }
            other => panic!("{other:?}"),
        }
    }
}
