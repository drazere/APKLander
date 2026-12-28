// SPDX-License-Identifier: GPL-3.0-or-later
//! APKLander: Android apps as normal Linux windows.

mod bridge;
mod config;
mod daemon;
mod dbus;
mod desktop;
mod files;
mod keys;
mod launcher;
mod protocol;
mod waydroid;
mod wayland;
mod window;

use std::{error::Error, process::ExitCode};

use config::{APP_SETTINGS, Config, SETTINGS};

pub type Result<T> = std::result::Result<T, Box<dyn Error>>;

const USAGE: &str = "\
Android apps as normal Linux windows.

Usage:
  apklander run [--notify] PACKAGE
                          Open an Android app, for example org.videolan.vlc.
                          --notify shows errors as a desktop notification
  apklander config        List all settings
  apklander config KEY [VALUE]
                          Show or change a setting, for example:
                          apklander config devices.camera off
                          apklander config apps.org.videolan.vlc.internet off
  apklander daemon        Run the background service that shows the windows
  apklander --version";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["run", "--notify", package] => dbus::open(package).inspect_err(|error| dbus::notify(package, error)),
        ["run", package] => dbus::open(package),
        ["config"] => list_settings(),
        ["config", key] => load_config().and_then(|config| {
            println!("{}", config.get(key)?);
            Ok(())
        }),
        ["config", key, value] => {
            load_config().and_then(|mut config| config.set(key, &config::parse(key, value)?))
        }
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

fn load_config() -> Result<Config> {
    Config::load(config::path()?)
}

fn list_settings() -> Result<()> {
    let config = load_config()?;
    for setting in SETTINGS {
        let value = config.get(setting.key)?.to_string();
        println!("{:<23} {value:<10} {} ({})", setting.key, setting.help, setting.kind);
    }
    for app in config.apps() {
        for setting in APP_SETTINGS {
            let key = format!("apps.{app}.{}", setting.key);
            println!("{key} {}", config.get(&key)?);
        }
    }
    for problem in config.problems() {
        eprintln!("apklander: {}: {problem}", config::path()?.display());
    }
    Ok(())
}
