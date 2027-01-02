// SPDX-License-Identifier: GPL-3.0-or-later
//! APKLander: Android apps as normal Linux windows.

mod android;
mod bridge;
mod config;
mod daemon;
mod dbus;
mod desktop;
mod doctor;
mod files;
mod hibernation;
mod keyboard;
mod keys;
mod launcher;
mod media;
mod notifications;
mod packages;
mod protocol;
mod shrink;
mod waydroid;
mod wayland;
mod window;

use std::{error::Error, process::ExitCode};

use config::{APP_SETTINGS, Config, FIXED, SETTINGS, VIDEO, VIDEO_ON_CHIP};
use dbus::Rest;
use waydroid::Version;

pub type Result<T> = std::result::Result<T, Box<dyn Error>>;

const USAGE: &str = "\
Android apps as normal Linux windows.

Usage:
  apklander run [--notify] PACKAGE
                          Open an Android app, for example org.videolan.vlc.
                          --notify shows errors as a desktop notification
  apklander download [--google-play] [--original]
                          Download Android, which is needed once. --google-play chooses the version
                          with Google's own Play Store and services. --original leaves out APKLander's
                          fixes for sound, videos and apps that crash
  apklander waydroid      Say which Waydroid Android comes from
  apklander waydroid apklander|original
                          Change to APKLander's version of Waydroid, which has those fixes, or to the
                          original. Apps and their data stay
  apklander install FILE...
                          Install or update apps from .apk, .xapk, .apks or .apkm files
  apklander add NAME      Download and install one of these, or update it:
                          aurora-store  App store with the apps from Google Play
                          microg        Free replacement for Google's services
                          google-play   Android with Google's own Play Store and services
  apklander remove NAME   Remove it again, with everything it has saved
  apklander google-id     Print the number to register at https://www.google.com/android/uncertified,
                          so that Google Play lets you sign in
  apklander config        List all settings
  apklander config KEY [VALUE]
                          Show or change a setting, for example:
                          apklander config devices.camera off
                          apklander config apps.org.videolan.vlc.internet off
                          apklander config apps.com.google.android.projection.gearhead.enabled off
  apklander memory        List the running apps and what each of them uses
  apklander kill PACKAGE  End an app, with anything it does in the background
  apklander kill --unused End all apps that have no window and play nothing, except Android's own
  apklander status        Say whether Android is running
  apklander doctor        Look for what keeps apps from working on this computer
  apklander sleep         Let Android sleep now, until an app opens
  apklander hibernate     Let it sleep now, and move its memory to swap
  apklander stop          Stop Android, and with it all open apps
  apklander daemon        Run the background service that shows the windows. It starts Android
  apklander --version";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["run", "--notify", package] => {
            dbus::open(package).inspect_err(|error| dbus::notify_error(package, error))
        }
        ["run", package] => dbus::open(package),
        ["download", options @ ..]
            if options.iter().all(|option| ["--google-play", "--original"].contains(option)) =>
        {
            let is_original = options.contains(&"--original");
            let version = if is_original { Version::Original } else { Version::Apklander };
            dbus::download(options.contains(&"--google-play"), version)
        }
        ["waydroid"] => match waydroid::downloaded() {
            Some(downloaded) => {
                println!("Android comes from {}", dbus::describe_version(downloaded.version));
                Ok(())
            }
            None => Err(android::NOT_DOWNLOADED.into()),
        },
        ["waydroid", "apklander"] => dbus::change_version(Version::Apklander),
        ["waydroid", "original"] => dbus::change_version(Version::Original),
        ["install", files @ ..] if !files.is_empty() => files.iter().try_for_each(|file| install(file)),
        ["add", name] => dbus::change_extra(name, true),
        ["remove", name] => dbus::change_extra(name, false),
        ["google-id"] => dbus::google_id(),
        ["config"] => list_settings(),
        ["config", key] => Config::load().and_then(|config| {
            println!("{}", config.get(key)?);
            Ok(())
        }),
        ["config", key, value] => {
            Config::load().and_then(|mut config| config.set(key, &config::parse(key, value)?)).inspect(|()| {
                if *key == VIDEO || *key == VIDEO_ON_CHIP {
                    println!("Apps notice this the next time Android starts. To stop it now: apklander stop");
                }
            })
        }
        ["memory"] => dbus::list_memory(),
        ["kill", "--unused"] => dbus::kill(None),
        ["kill", package] => dbus::kill(Some(package)),
        ["status"] => dbus::status().map(|(android, problem)| {
            println!("Android is {}", if android == "missing" { "not downloaded" } else { &android });
            if !problem.is_empty() {
                println!("{problem}");
            }
        }),
        ["doctor"] => doctor::run(),
        ["sleep"] => dbus::rest(Rest::Sleep),
        ["hibernate"] => dbus::rest(Rest::Hibernate),
        ["stop"] => dbus::rest(Rest::Stop),
        ["daemon"] => daemon::run(),
        // Only for our service that runs as root.
        ["shrink", what] => shrink::run(what),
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

fn install(file: &str) -> Result<()> {
    // The daemon runs in another folder.
    let path = std::fs::canonicalize(file).map_err(|error| format!("{file}: {error}"))?;
    let path = path.to_str().ok_or_else(|| format!("{file}: the path isn't valid text"))?;
    let (name, version) = dbus::install(path).map_err(|error| format!("{file}: {error}"))?;
    println!("Installed {name} {version}");
    Ok(())
}

fn list_settings() -> Result<()> {
    let config = Config::load()?;
    for setting in SETTINGS {
        let value = config.get(setting.key)?.to_string();
        let mark = if config.is_fixed(setting.key) { "*" } else { "" };
        println!("{:<29} {value:<10} {} ({})", setting.key.to_owned() + mark, setting.help, setting.kind);
    }
    for app in config.apps() {
        for setting in APP_SETTINGS {
            let key = format!("apps.{app}.{}", setting.key);
            println!("{key}{} {}", if config.is_fixed(&key) { "*" } else { "" }, config.get(&key)?);
        }
    }
    if !config.fixed().is_empty() {
        println!("\n* fixed in {FIXED}");
    }
    for problem in config.problems() {
        eprintln!("apklander: {problem}");
    }
    Ok(())
}
