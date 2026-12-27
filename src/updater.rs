//! Background GitHub Releases update checker and in-app installer downloader.
//! Uses Windows' built-in `curl.exe` with `CREATE_NO_WINDOW` (zero extra deps/binary size).

use serde_json::Value;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WM_RHOMBUS_UPDATE_STATUS: u32 = 0x8007;
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const REPO_API_LATEST: &str =
    "https://api.github.com/repos/royswap/rhombus-browser/releases/latest";

#[derive(Debug, Clone, Default)]
pub struct UpdateInfo {
    pub latest_version: String,
    pub release_notes: String,
    pub installer_url: Option<String>,
    pub installer_name: Option<String>,
}

#[derive(Debug, Clone)]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available(UpdateInfo),
    Downloading(String),
    ReadyToInstall {
        version: String,
        installer_path: PathBuf,
    },
    Error(String),
}

impl UpdateState {
    pub fn has_update(&self) -> bool {
        matches!(
            self,
            Self::Available(_) | Self::Downloading(_) | Self::ReadyToInstall { .. }
        )
    }
}

/// Compares two semantic version strings (with optional leading `v`).
pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    let parse = |s: &str| -> (u64, u64, u64) {
        let trimmed = s.trim().trim_start_matches(['v', 'V']);
        let mut parts = trimmed
            .split(['-', '+'])
            .next()
            .unwrap_or("")
            .split('.')
            .map(|p| p.parse::<u64>().unwrap_or(0));
        (
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
        )
    };
    parse(candidate) > parse(current)
}

fn post_status(hwnd_val: isize) {
    unsafe {
        let _ = PostMessageW(
            Some(HWND(hwnd_val as *mut _)),
            WM_RHOMBUS_UPDATE_STATUS,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

fn set_state(shared: &Arc<Mutex<UpdateState>>, state: UpdateState, hwnd_val: isize) {
    if let Ok(mut guard) = shared.lock() {
        *guard = state;
    }
    post_status(hwnd_val);
}

/// Checks GitHub Releases on a background thread and posts `WM_RHOMBUS_UPDATE_STATUS`.
pub fn spawn_update_check(hwnd: HWND, shared: Arc<Mutex<UpdateState>>) {
    let hwnd_val = hwnd.0 as isize;
    set_state(&shared, UpdateState::Checking, hwnd_val);

    std::thread::spawn(move || {
        let output = Command::new("curl.exe")
            .args([
                "-fsSL",
                "--max-time",
                "15",
                "-H",
                "Accept: application/vnd.github+json",
                "-H",
                "User-Agent: Rhombus-Browser",
                REPO_API_LATEST,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();

        let Ok(out) = output else {
            set_state(
                &shared,
                UpdateState::Error("Could not launch curl.exe to check for updates.".into()),
                hwnd_val,
            );
            return;
        };
        if !out.status.success() {
            set_state(
                &shared,
                UpdateState::Error("Could not reach GitHub Releases.".into()),
                hwnd_val,
            );
            return;
        }

        let Ok(json) = serde_json::from_slice::<Value>(&out.stdout) else {
            set_state(
                &shared,
                UpdateState::Error("Invalid release response from GitHub.".into()),
                hwnd_val,
            );
            return;
        };

        let tag = json
            .get("tag_name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if tag.is_empty() {
            set_state(&shared, UpdateState::UpToDate, hwnd_val);
            return;
        }

        if !is_newer_version(CURRENT_VERSION, &tag) {
            set_state(&shared, UpdateState::UpToDate, hwnd_val);
            return;
        }

        let notes = json
            .get("body")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .chars()
            .take(500)
            .collect::<String>();

        let mut installer_url = None;
        let mut installer_name = None;
        if let Some(assets) = json.get("assets").and_then(|v| v.as_array()) {
            for asset in assets {
                let name = asset.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let url = asset
                    .get("browser_download_url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if !url.is_empty() && name.to_ascii_lowercase().ends_with(".exe") {
                    installer_url = Some(url.to_string());
                    installer_name = Some(name.to_string());
                    if name.contains("Rhombus-Setup") {
                        break;
                    }
                }
            }
        }

        set_state(
            &shared,
            UpdateState::Available(UpdateInfo {
                latest_version: tag,
                release_notes: notes,
                installer_url,
                installer_name,
            }),
            hwnd_val,
        );
    });
}

/// Downloads the installer executable in the background and posts `WM_RHOMBUS_UPDATE_STATUS`.
pub fn spawn_update_download(
    hwnd: HWND,
    shared: Arc<Mutex<UpdateState>>,
    info: UpdateInfo,
    data_dir: PathBuf,
) {
    let hwnd_val = hwnd.0 as isize;
    let Some(url) = info.installer_url.clone() else {
        set_state(
            &shared,
            UpdateState::Error("No Windows installer found in the latest release.".into()),
            hwnd_val,
        );
        return;
    };
    let filename = info
        .installer_name
        .clone()
        .unwrap_or_else(|| "Rhombus-Setup-latest.exe".to_string());
    let version = info.latest_version.clone();

    set_state(&shared, UpdateState::Downloading(version.clone()), hwnd_val);

    std::thread::spawn(move || {
        let updates_dir = data_dir.join("updates");
        let _ = fs::create_dir_all(&updates_dir);
        let dest = updates_dir.join(&filename);
        let dest_str = dest.to_string_lossy().to_string();

        let status = Command::new("curl.exe")
            .args([
                "-fsSL",
                "--max-time",
                "180",
                "-H",
                "User-Agent: Rhombus-Browser",
                "-o",
                &dest_str,
                &url,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status();

        match status {
            Ok(s) if s.success() && dest.exists() => {
                set_state(
                    &shared,
                    UpdateState::ReadyToInstall {
                        version,
                        installer_path: dest,
                    },
                    hwnd_val,
                );
            }
            _ => {
                set_state(
                    &shared,
                    UpdateState::Error("Download failed. Please try again.".into()),
                    hwnd_val,
                );
            }
        }
    });
}

/// Launches the downloaded Inno Setup installer silently for a seamless upgrade.
pub fn launch_installer(installer_path: &Path) -> Result<(), String> {
    if !installer_path.exists() {
        return Err("Installer file no longer exists.".into());
    }
    Command::new(installer_path)
        .args(["/SP-", "/SILENT", "/CLOSEAPPLICATIONS"])
        .spawn()
        .map_err(|e| format!("Failed to start installer: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison() {
        assert!(is_newer_version("0.1.3", "v0.1.4"));
        assert!(is_newer_version("0.1.3", "0.2.0"));
        assert!(is_newer_version("0.1.3", "1.0.0"));
        assert!(!is_newer_version("0.1.3", "v0.1.3"));
        assert!(!is_newer_version("0.1.3", "0.1.2"));
        assert!(!is_newer_version("0.2.0", "v0.1.9"));
    }
}
