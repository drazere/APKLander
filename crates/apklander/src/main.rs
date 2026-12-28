// SPDX-License-Identifier: GPL-3.0-or-later
//! APKLander: Android apps as normal Linux windows.

mod bridge;
mod daemon;
mod dbus;
mod keys;
mod launcher;
mod protocol;
mod waydroid;
mod wayland;
mod window;

use std::{error::Error, process::ExitCode};

pub type Result<T> = std::result::Result<T, Box<dyn Error>>;

const USAGE: &str = "\
Android apps as normal Linux windows.

Usage:
  apklander run [--notify] PACKAGE
                          Open an Android app, for example org.videolan.vlc.
                          --notify shows errors as a desktop notification
  apklander daemon        Run the background service that shows the windows
  apklander --version";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["run", "--notify", package] => dbus::open(package).inspect_err(|error| dbus::notify(package, error)),
        ["run", package] => dbus::open(package),
        ["daemon"] => daemon::run(),
        ["--version"] => {
            println!("apklander {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        ["--help" | "-h" | "help"] => {
            println!("{USAGE}");
            Ok(())
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("apklander: {error}");
            ExitCode::FAILURE
        }
    }
}
