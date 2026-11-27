//! Fetching and reading feeds: HTTP through the SSRF guard, feed parsing, HTML
//! sanitising, `rsshub://` routes and popular-site mapping, page-to-feed
//! scraping. Nothing here touches the database; `lumen-store` takes the
//! plain types defined here.
//!
//! Every outbound request goes through a [`fetch::Fetcher`], which is bound to
//! a [`net::Guard`] (the SSRF policy). [`source`] ties the pieces together:
//! user input → site mapping / `rsshub://` → fetch → parse.

#![warn(missing_docs)]

pub mod discover;
pub mod fetch;
pub mod fulltext;
pub mod net;
pub mod opml;
pub mod parse;
pub mod rsshub;
pub mod rules;
pub mod sanitize;
pub mod scrape;
pub mod sites;
pub mod source;
pub mod syndication;
pub mod transcript;
pub mod view;
pub mod webpush;

pub use discover::Candidate;
pub use fetch::{FetchError, FetchOutcome, FetchSettings, Fetched, Fetcher, Validators};
pub use net::{Guard, PrivateNetworks};
pub use parse::{
    Attachment, ExtraLink, Media, MediaKind, ParseError, ParsedEntry, ParsedFeed, parse_feed,
    suggest_view,
};
pub use rsshub::{RsshubInstance, RsshubSettings};
pub use source::{
    FetchedFeed, ResolvedInput, SourceError, discover_input, fetch_feed, resolve_input,
};
pub use view::ViewType;
