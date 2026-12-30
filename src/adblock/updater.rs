//! Background filter-list updater using Windows' built-in `curl.exe` (zero extra deps/binary size).
//! Downloads EasyList + EasyPrivacy + Peter Lowe's list, writes the compiled `engine.dat` cache,
//! and posts `WM_RHOMBUS_FILTERS_READY` to the main window to reload atomically on the UI thread.

use crate::adblock::ShieldEngine;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, SystemTime};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

pub const WM_RHOMBUS_FILTERS_READY: u32 = 0x8006;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const REFRESH_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

const FILTER_URLS: &[(&str, &str)] = &[
    ("easylist.txt", "https://easylist.to/easylist/easylist.txt"),
    ("easyprivacy.txt", "https://easylist.to/easylist/easyprivacy.txt"),
    (
        "peterlowe.txt",
        "https://pgl.yoyo.org/adservers/serverlist.php?hostformat=adblockplus&showintro=0",
    ),
    (
        "ublock-filters.txt",
        "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters.txt",
    ),
    (
        "ublock-quick-fixes.txt",
        "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/quick-fixes.txt",
    ),
    (
        "ublock-badware.txt",
        "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/badware.txt",
    ),
    (
        "ublock-privacy.txt",
        "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/privacy.txt",
    ),
];

/// Spawns a non-blocking background thread to refresh full EasyList/EasyPrivacy rules
/// if the cached full list is missing or older than 24 hours.
pub fn spawn_filter_updater(hwnd: HWND, data_dir: PathBuf, cache_path: PathBuf) {
    let hwnd_val = hwnd.0 as isize;
    std::thread::spawn(move || {
        let lists_dir = data_dir.join("filters");
        let _ = fs::create_dir_all(&lists_dir);
        let stamp_path = lists_dir.join("last_update.stamp");

        let missing_any = FILTER_URLS
            .iter()
            .any(|(filename, _)| !lists_dir.join(filename).exists());
        let needs_update = missing_any
            || fs::metadata(&stamp_path)
                .and_then(|m| m.modified())
                .and_then(|t| SystemTime::now().duration_since(t).map_err(std::io::Error::other))
                .map(|age| age >= REFRESH_AFTER)
                .unwrap_or(true);

        if needs_update {
            let mut any_downloaded = false;
            for (filename, url) in FILTER_URLS {
                let dest = lists_dir.join(filename);
                if download_to_file(url, &dest) {
                    any_downloaded = true;
                }
            }
            if any_downloaded {
                let _ = fs::write(&stamp_path, b"ok");
            }
        }

        // Load and merge all downloaded lists with bundled starter rules.
        let mut combined = String::from(crate::adblock::DEFAULT_FILTERS);
        combined.push('\n');
        let mut extra_count = 0usize;
        for (filename, _) in FILTER_URLS {
            let path = lists_dir.join(filename);
            if let Ok(text) = fs::read_to_string(&path) {
                if text.len() > 1000 {
                    combined.push_str(&text);
                    combined.push('\n');
                    extra_count += 1;
                }
            }
        }

        if extra_count == 0 {
            return;
        }

        let new_engine = ShieldEngine::compile_engine(&combined);
        let bytes = new_engine.serialize();
        if fs::write(&cache_path, bytes).is_ok() {
            let _ = fs::write(cache_path.with_extension("ver"), crate::adblock::CACHE_VERSION);
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(hwnd_val as *mut _)),
                    WM_RHOMBUS_FILTERS_READY,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    });
}

fn download_to_file(url: &str, dest: &PathBuf) -> bool {
    let dest_str = dest.to_string_lossy().to_string();
    let mut cmd = Command::new("curl.exe");
    cmd.args(["-fsSL", "--max-time", "25", "-o", &dest_str, url]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.status().map(|s| s.success()).unwrap_or(false)
}
