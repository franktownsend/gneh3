// Copyright (c) 2026 PHRANK INDUSTRIES. Noncommercial use only: see LICENSE.md.
//! gneh3: a color e-paper dashboard for the Raspberry Pi. Terminal looks, no subscriptions.
//!
//!   update              draw the next screen on the e-paper (what the timer runs)
//!   show SCREEN         draw one screen now
//!   preview OUT.png     save a picture of a screen instead of drawing it
//!   serve               run the web dashboard
//!   plugins             list the plugins that were found
//!   init                create the settings file (reads the first version's settings if present)
//!   password            set the dashboard password
//!   self-update         install the newest signed release (root; the dashboard asks for this)

mod auth;
mod config;
mod engine;
mod epd;
mod font;
mod panels;
mod plugins;
mod quirks;
mod render;
mod update;
mod web;

use std::fmt;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// The licenses of everything built into the program, which they ask to travel with it.
/// release.sh rewrites the file; `gneh3 licenses` prints it.
const NOTICES: &str = include_str!("../THIRD-PARTY-NOTICES.txt");

/// Something that went wrong, with a kind ("LookupError", "ValueError", ...) that decides
/// how the dashboard answers, and a message meant for people.
#[derive(Clone, Debug)]
pub struct Error {
    pub kind: &'static str,
    pub message: String,
}

impl Error {
    pub fn new(kind: &'static str, message: impl Into<String>) -> Error {
        Error { kind, message: message.into() }
    }

    pub fn lookup(message: impl Into<String>) -> Error {
        Error::new("LookupError", message)
    }

    pub fn value(message: impl Into<String>) -> Error {
        Error::new("ValueError", message)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::new("OSError", e.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Error {
        Error::new("JSONDecodeError", e.to_string())
    }
}

impl From<ureq::Error> for Error {
    fn from(e: ureq::Error) -> Error {
        match e {
            ureq::Error::StatusCode(code) => Error::new("HTTPError", format!("HTTP Error {code}")),
            other => Error::new("URLError", other.to_string()),
        }
    }
}

/// Seconds since 1970, with the fraction.
pub fn now_seconds() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

#[derive(Parser)]
#[command(name = "gneh3", version, about = "A color e-paper dashboard for the Raspberry Pi. Written in Rust, because why not.")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Draw the next screen on the e-paper (what the timer runs)
    Update {
        /// Ignore the 3-minute rest between refreshes
        #[arg(long)]
        force: bool,
    },
    /// Draw one screen now
    Show {
        screen: String,
        #[arg(long)]
        force: bool,
    },
    /// Save a picture of a screen instead of drawing it
    Preview {
        out: PathBuf,
        /// Screen id (default: the first one)
        #[arg(long)]
        screen: Option<String>,
        /// Made-up data, no internet needed
        #[arg(long)]
        demo: bool,
        /// Pretend it's this time, like 2026-12-05T15:00 (for comparing pictures)
        #[arg(long, hide = true)]
        now: Option<String>,
    },
    /// Run the web dashboard
    Serve {
        #[arg(long, default_value = "0.0.0.0")]
        host: String,
        #[arg(long, default_value_t = 8080)]
        port: u16,
    },
    /// List the plugins that were found
    Plugins,
    /// Create the settings file
    Init,
    /// Set the dashboard password
    Password,
    /// Install the newest signed release (needs root; the dashboard asks a root service to run this)
    SelfUpdate {
        /// Only say whether there's a newer one
        #[arg(long)]
        check: bool,
        /// Go back to the version from before the last update
        #[arg(long, conflicts_with = "check")]
        rollback: bool,
        /// Act on the note the dashboard left here, then delete it (what the root service runs)
        #[arg(long, hide = true, conflicts_with_all = ["check", "rollback"])]
        request: Option<PathBuf>,
    },
    /// Show the licenses of the fonts and libraries built into gneh3
    Licenses,
}

/// Ask for a password without showing it, like getpass.
fn ask_password(prompt: &str) -> std::io::Result<String> {
    #[cfg(unix)]
    {
        use std::io::BufRead;
        use std::os::fd::AsRawFd;
        if let Ok(tty) = std::fs::OpenOptions::new().read(true).write(true).open("/dev/tty") {
            let fd = tty.as_raw_fd();
            let mut old: libc::termios = unsafe { std::mem::zeroed() };
            let saved = unsafe { libc::tcgetattr(fd, &mut old) } == 0;
            if saved {
                let mut quiet = old;
                quiet.c_lflag &= !libc::ECHO;
                quiet.c_lflag |= libc::ECHONL;
                unsafe { libc::tcsetattr(fd, libc::TCSANOW, &quiet) };
            }
            (&tty).write_all(prompt.as_bytes())?;
            let mut line = String::new();
            let read = std::io::BufReader::new(&tty).read_line(&mut line);
            if saved {
                unsafe { libc::tcsetattr(fd, libc::TCSANOW, &old) };
            }
            read?;
            return Ok(line.trim_end_matches(['\r', '\n']).to_string());
        }
    }
    print!("{prompt}");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

fn run(cli: Cli) -> Result<u8, Error> {
    match cli.command {
        Command::Update { force } => Ok(engine::update(None, force)? as u8),
        Command::Show { screen, force } => Ok(engine::update(Some(&screen), force)? as u8),
        Command::Preview { out, screen, demo, now } => {
            let now = match now {
                Some(text) => Some(
                    chrono::NaiveDateTime::parse_from_str(&text, "%Y-%m-%dT%H:%M")
                        .or_else(|_| chrono::NaiveDateTime::parse_from_str(&text, "%Y-%m-%dT%H:%M:%S"))
                        .map_err(|_| Error::value(format!("not a time: {text}")))?,
                ),
                None => None,
            };
            let config = config::load_config();
            let screen = match &screen {
                Some(id) => engine::find_screen(&config, id)?,
                None => &config["screens"][0],
            };
            let (image, problems) = engine::preview(&config, screen, demo, now);
            image.save(&out).map_err(|e| Error::new("OSError", e.to_string()))?;
            for problem in &problems {
                eprintln!(
                    "widget {} ({}): {}",
                    quirks::str_of(&problem["widget"]),
                    quirks::str_of(&problem["plugin"]),
                    quirks::str_of(&problem["error"])
                );
            }
            println!("saved {}", out.display());
            Ok(if problems.is_empty() { 0 } else { 1 })
        }
        Command::Serve { host, port } => web::serve(&host, port).map(|_| 0),
        Command::Plugins => {
            let (found, problems) = plugins::load_plugins(Some(&config::data_dir().join("plugins")));
            for plugin in &found {
                println!("{:12} {:9} {}", plugin.id, plugin.source, plugin.description);
            }
            for problem in &problems {
                println!("{:12} BROKEN    {}", quirks::str_of(&problem["plugin"]), quirks::str_of(&problem["error"]));
            }
            Ok(if problems.is_empty() { 0 } else { 1 })
        }
        Command::Init => {
            let existed = config::config_path().exists();
            let config = config::load_config();
            println!("{} {}", if existed { "kept" } else { "created" }, config::config_path().display());
            let screens = config["screens"].as_array().map_or(0, Vec::len);
            println!("{screens} screen(s), panel {}", config["panel"].as_str().unwrap_or(""));
            Ok(0)
        }
        Command::Password => {
            let first = ask_password("New dashboard password: ")?;
            if first.chars().count() < 8 {
                // "password" technically qualifies. Please don't.
                eprintln!("Use at least 8 characters.");
                return Ok(1);
            }
            if ask_password("Again: ")? != first {
                eprintln!("Those didn't match.");
                return Ok(1);
            }
            auth::set_password(&first)?;
            println!("Password saved.");
            Ok(0)
        }
        Command::SelfUpdate { check, rollback, request } => update::run(request.as_deref(), rollback, check),
        Command::Licenses => {
            // Piped into `head`, the rest just isn't wanted, which is no reason to crash.
            let _ = std::io::stdout().write_all(NOTICES.as_bytes());
            Ok(0)
        }
    }
}

fn main() -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
        .format(|buf, record| writeln!(buf, "{} {}", record.level(), record.args()))
        .init();
    match run(Cli::parse()) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            log::error!("{}: {}", error.kind, error.message);
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_notices_come_built_in() {
        assert!(super::NOTICES.contains("SIL Open Font License"));
        assert!(super::NOTICES.contains("rhai") && super::NOTICES.contains("rustls"));
    }
}
