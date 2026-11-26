//! Fetching and reading feeds: HTTP through the SSRF guard, feed parsing, HTML
//! sanitising, `rsshub://` routes, popular-site mapping and full-text
//! extraction. Nothing here touches the database.
//!
//! Phase 0 scaffold; the legacy code (tag `legacy-v0`, `crates/core`) is ported
//! here in Phase 1.
