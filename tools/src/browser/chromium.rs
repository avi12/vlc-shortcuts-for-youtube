//! The installed Chrome or Opera on its dev profile, loaded with the extension over the browser's
//! debugging pipe and driven over its debugging port.

mod pipe;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use dev_hot::driver::cdp::CdpClient;
use dev_hot::refresh::{PageRefresh, MANIFEST_FILE};
use serde::Deserialize;
use tokio::process::Child;

use crate::browser::startup::claim_port;
use crate::browser::{language_argument, Browser, Launch, START_URL};
use crate::error::{Error, Result};
use crate::launcher::log_event;
use crate::profile::{self, Environment, CHROMIUM_PROFILE_NAME};

/// 9222 is often taken by the user's own debuggable browser.
const CHROME_DEBUG_PORT: u16 = 9333;
const OPERA_DEBUG_PORT: u16 = 9340;
const OPERA_BINARY: &str = "opera.exe";
const CHROME_WINDOWS_BINARY: &str = "Google/Chrome/Application/chrome.exe";
const CHROME_WINDOWS_ROOTS: [&str; 3] = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"];
const CHROME_MAC_BINARY: &str = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const OPERA_MAC_BINARY: &str = "/Applications/Opera.app/Contents/MacOS/Opera";
const CHROME_LINUX_BINARY: &str = "google-chrome";
const OPERA_LINUX_BINARY: &str = "opera";

#[derive(Deserialize)]
struct ManifestName {
    name: String,
}

fn version_numbers(name: &str) -> Option<Vec<u64>> {
    name.split('.').map(|part| part.parse().ok()).collect()
}

/// The newest versioned folder: the `opera.exe` at the install root is a launcher that hands off to
/// it and exits, which would read as the browser closing.
fn newest_version_directory(install: &Path) -> Option<PathBuf> {
    std::fs::read_dir(install)
        .ok()?
        .filter_map(std::result::Result::ok)
        .filter_map(|entry| {
            let numbers = version_numbers(entry.file_name().to_str()?)?;
            Some((numbers, entry.path()))
        })
        .max()
        .map(|(_numbers, path)| path)
}

pub(crate) fn find_binary(browser: Browser, environment: &Environment) -> Result<PathBuf> {
    let is_opera = browser == Browser::Opera;
    let found = if cfg!(windows) {
        if is_opera {
            let install = environment.directory("LOCALAPPDATA").join("Programs/Opera");
            newest_version_directory(&install).map(|directory| directory.join(OPERA_BINARY))
        } else {
            CHROME_WINDOWS_ROOTS
                .iter()
                .map(|root| environment.directory(root).join(CHROME_WINDOWS_BINARY))
                .find(|candidate| candidate.is_file())
        }
    } else if cfg!(target_os = "macos") {
        Some(PathBuf::from(if is_opera {
            OPERA_MAC_BINARY
        } else {
            CHROME_MAC_BINARY
        }))
    } else {
        Some(PathBuf::from(if is_opera {
            OPERA_LINUX_BINARY
        } else {
            CHROME_LINUX_BINARY
        }))
    };
    found.ok_or_else(|| Error::Browser(format!("could not find {}", browser.name())))
}

pub(crate) async fn launch(launch: Launch<'_>) -> Result<(Child, CdpClient)> {
    let Launch {
        browser,
        profile_directory,
        extension_directory,
        environment,
    } = launch;
    profile::chromium::setup(profile_directory, browser, environment)?;
    let manifest = std::fs::read_to_string(extension_directory.join(MANIFEST_FILE))?;
    let ManifestName { name } = serde_json::from_str(&manifest)?;
    let is_opera = browser == Browser::Opera;
    let preferred = if is_opera {
        OPERA_DEBUG_PORT
    } else {
        CHROME_DEBUG_PORT
    };
    let port = claim_port(preferred, "debug")?;
    let mut command = Command::new(find_binary(browser, environment)?);
    command
        .arg(format!("--user-data-dir={}", profile_directory.display()))
        .arg(format!("--profile-directory={CHROMIUM_PROFILE_NAME}"))
        .arg("--remote-debugging-address=127.0.0.1")
        .arg(format!("--remote-debugging-port={}", port.get()))
        .arg("--no-first-run")
        // The dev browser is always muted
        .arg("--mute-audio")
        .arg("--no-default-browser-check")
        .arg("--disable-blink-features=AutomationControlled")
        .args(language_argument(environment));
    if is_opera {
        // An Opera without the pipe's load command still sideloads from the command line
        command.arg(format!(
            "--load-extension={}",
            extension_directory.display()
        ));
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let pipe::Launched {
        process,
        outcome,
        loader,
    } = pipe::launch(command, extension_directory, START_URL).await?;
    log_event(&format!("{} debug port {}", browser.name(), port.get()));
    let client = CdpClient::new(port, name, loader);
    match outcome {
        Ok(extension_id) => Ok((
            process,
            client
                .supervising_loads(&extension_id, PageRefresh::read(extension_directory)?)
                .await?,
        )),
        Err(error) if is_opera => {
            log_event(&format!(
                "Opera refused the pipe load ({error}) - pages and the background that start after a swap run the loaded build"
            ));
            Ok((process, client))
        }
        Err(error) => Err(Error::Browser(format!("loading the extension: {error}"))),
    }
}

#[cfg(test)]
mod tests {
    use crate::browser::chromium::*;

    #[test]
    fn versions_compare_by_number_and_other_folders_are_ignored() {
        assert!(version_numbers("100.0.1") > version_numbers("99.9.9"));
        assert_eq!(version_numbers("autoupdate"), None);
    }
}
