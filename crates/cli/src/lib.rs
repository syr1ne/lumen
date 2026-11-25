//! `lumen`: a command-line client for the Lumen RSS reader.
//!
//! The binary is a thin wrapper around [`run`]; every command is also a
//! library function in [`commands`] so it can be driven from tests.

pub mod cli;
pub mod client;
pub mod commands;
pub mod config;
pub mod output;

use std::{
    io::{self, BufRead, IsTerminal, Write},
    path::Path,
};

use anyhow::{Result, bail};

pub use cli::Cli;
use cli::{Command, OpmlCommand};
use client::Client;
use commands::App;
use config::Settings;

/// Parse the environment and config file, then run the command.
pub async fn run(cli: Cli, out: &mut dyn Write) -> Result<()> {
    let path = config::config_path();
    let stored = match &path {
        Some(p) => match config::load(p) {
            Ok(s) => s,
            // A broken file must not stop `lumen login` from replacing it.
            Err(e) if matches!(cli.command, Command::Login { .. } | Command::Logout) => {
                eprintln!("warning: {e:#}");
                None
            }
            Err(e) => return Err(e),
        },
        None => None,
    };
    let settings = config::resolve(cli.server.as_deref(), &config::process_env, stored.as_ref());
    run_with(cli, settings, path.as_deref(), out).await
}

/// Run a command with explicit settings (no environment lookups except the
/// login prompts).
pub async fn run_with(
    cli: Cli,
    settings: Settings,
    config_path: Option<&Path>,
    out: &mut dyn Write,
) -> Result<()> {
    match cli.command {
        Command::Login { email } => {
            let email = match email {
                Some(e) => e,
                None => prompt("Email: ")?,
            };
            if email.trim().is_empty() {
                bail!("an email is required");
            }
            let password = match config::process_env("LUMEN_PASSWORD") {
                Some(p) if !p.is_empty() => p,
                _ => read_password("Password: ")?,
            };
            commands::login(
                &settings.server,
                email.trim(),
                &password,
                config_path,
                cli.json,
                out,
            )
            .await?;
            return Ok(());
        }
        Command::Logout => return commands::logout(config_path, out).await,
        _ => {}
    }

    let app = App {
        client: Client::new(&settings.server, settings.token)?,
        json: cli.json,
    };
    match cli.command {
        Command::Login { .. } | Command::Logout => unreachable!("handled above"),
        Command::Status => app.status(out).await,
        Command::Feeds => app.feeds(out).await,
        Command::Subscribe {
            url,
            folder,
            view,
            title,
        } => app
            .subscribe(&url, folder, view, title.as_deref(), out)
            .await
            .map(drop),
        Command::Unsubscribe { feed_id } => app.unsubscribe(feed_id, out).await,
        Command::Refresh { feed, folder } => app.refresh(feed, folder, out).await,
        Command::Entries {
            feed,
            folder,
            list,
            view,
            unread,
            starred,
            limit,
            cursor,
        } => {
            let q = commands::entry_query(feed, folder, list, view, unread, starred, limit, cursor);
            app.entries(&q, out).await.map(drop)
        }
        Command::Read { entry_id, full } => app.read(entry_id, full, out).await,
        Command::Mark { action, ids } => app.mark(action, &ids, out).await.map(drop),
        Command::Search { query, limit } => app.search(&query.join(" "), limit, out).await,
        Command::Lists => app.lists(out).await,
        Command::Opml { command } => match command {
            OpmlCommand::Export { file } => app.opml_export(file.as_deref(), out).await,
            OpmlCommand::Import { file, folder } => {
                app.opml_import(&file, folder, out).await.map(drop)
            }
        },
    }
}

fn prompt(label: &str) -> Result<String> {
    if io::stdin().is_terminal() {
        eprint!("{label}");
        io::stderr().flush()?;
    }
    read_line()
}

fn read_line() -> Result<String> {
    let mut s = String::new();
    if io::stdin().lock().read_line(&mut s)? == 0 {
        bail!("no input (set LUMEN_PASSWORD or pass --email)");
    }
    Ok(s.trim_end_matches(['\r', '\n']).to_string())
}

/// Read a password without echoing it when stdin is a terminal; piped input
/// (`echo pw | lumen login`) is read as a plain line.
fn read_password(label: &str) -> Result<String> {
    if !io::stdin().is_terminal() {
        return read_line();
    }
    eprint!("{label}");
    io::stderr().flush()?;
    let echo_off = set_echo(false);
    let line = read_line();
    if echo_off {
        set_echo(true);
        eprintln!();
    }
    line
}

/// Toggle terminal echo with `stty`. Returns whether it worked.
#[cfg(unix)]
fn set_echo(on: bool) -> bool {
    std::process::Command::new("stty")
        .arg(if on { "echo" } else { "-echo" })
        .stdin(std::process::Stdio::inherit())
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(not(unix))]
fn set_echo(_on: bool) -> bool {
    false
}
