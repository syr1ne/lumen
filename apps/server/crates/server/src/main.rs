//! The `lumen-server` binary. Phase 0 scaffold: it only reports its version;
//! configuration, Postgres and the HTTP server arrive in Phase 1.

fn main() {
    println!(
        "lumen-server {} (API v{}): not functional yet; see docs/ADR/0014-rebuild-architecture.md",
        env!("CARGO_PKG_VERSION"),
        lumen_api::API_VERSION
    );
}
