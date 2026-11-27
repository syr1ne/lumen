//! Fetching and reading feeds: HTTP through the SSRF guard, feed parsing, HTML
//! sanitising, `rsshub://` routes and popular-site mapping. Nothing here
//! touches the database; `lumen-store` takes the plain types defined here.
//!
//! Every outbound request goes through a [`fetch::Fetcher`], which is bound to
//! a [`net::Guard`] (the SSRF policy).

pub mod fetch;
pub mod net;

pub use fetch::{FetchError, FetchOutcome, FetchSettings, Fetched, Fetcher, Validators};
pub use net::{Guard, PrivateNetworks};
