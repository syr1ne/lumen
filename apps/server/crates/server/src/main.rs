//! The `lumen-server` binary.
//!
//! ```text
//! lumen-server            serve (the default)
//! lumen-server serve      serve the API (and the web client, if LUMEN_WEB_DIR is set)
//! lumen-server migrate    apply database migrations and exit
//! lumen-server openapi    print the OpenAPI document (apps/server/openapi.json)
//! lumen-server healthcheck  exit 0 when the local server answers /api/v1/health
//! lumen-server --version
//! ```

use std::{process::ExitCode, sync::Arc};

use lumen_server::{config::Config, serve};

fn usage() -> &'static str {
    "usage: lumen-server [serve | migrate | openapi | healthcheck | --version]\n\
     Configuration comes from environment variables (DATABASE_URL is required)\n\
     and an optional TOML file named by LUMEN_CONFIG; see the README."
}

fn main() -> ExitCode {
    let command = std::env::args().nth(1);
    match command.as_deref() {
        None | Some("serve") => run(false),
        Some("migrate") => run(true),
        Some("healthcheck") => healthcheck(),
        Some("openapi") => {
            print!("{}", lumen_api::openapi_json());
            ExitCode::SUCCESS
        }
        Some("--version" | "-V" | "version") => {
            println!(
                "lumen-server {} (API v{})",
                env!("CARGO_PKG_VERSION"),
                lumen_api::API_VERSION
            );
            ExitCode::SUCCESS
        }
        Some("--help" | "-h" | "help") => {
            println!("{}", usage());
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("unknown command {other:?}\n{}", usage());
            ExitCode::from(2)
        }
    }
}

fn run(migrate_only: bool) -> ExitCode {
    tracing_subscriber::fmt()
        // Plain text in containers and log files; colour on a terminal.
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stdout()))
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,sqlx=warn".into()),
        )
        .init();
    let config = match Config::load() {
        Ok(c) => c,
        Err(e) => {
            tracing::error!("configuration: {e}");
            return ExitCode::from(2);
        }
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("the async runtime starts");
    let result = runtime.block_on(async {
        if migrate_only {
            serve::migrate(&config).await
        } else {
            serve::serve(Arc::new(config), shutdown_signal()).await
        }
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// For container health checks (the image has no curl): asks the server on
/// this machine for `/api/v1/health`.
fn healthcheck() -> ExitCode {
    use std::{
        io::{Read, Write},
        net::{Ipv4Addr, SocketAddr, TcpStream},
        time::Duration,
    };
    let port = std::env::var("LUMEN_LISTEN")
        .ok()
        .and_then(|l| l.parse::<SocketAddr>().ok())
        .map_or(8080, |a| a.port());
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let check = || -> std::io::Result<bool> {
        let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        stream.write_all(
            b"GET /api/v1/health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )?;
        let mut head = [0u8; 12];
        stream.read_exact(&mut head)?;
        Ok(head.ends_with(b"200"))
    };
    match check() {
        Ok(true) => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}

/// Resolves on Ctrl-C or SIGTERM (Docker's stop signal).
async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {}
        () = term => {}
    }
    tracing::info!("shutting down");
}
