//! Lightweight local storage for Rhombus (settings, bookmarks, history, allowlist).
//! Always starts a fresh session on launch for minimal startup RAM and fast boot.

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_HISTORY_ENTRIES: usize = 1000;
const MAX_DOWNLOAD_ENTRIES: usize = 500;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DownloadEntry {
    pub id: u64,
    pub filename: String,
    pub url: String,
    pub path: String,
    pub total_bytes: u64,
    pub received_bytes: u64,
    /// One of `"in_progress"`, `"completed"`, `"interrupted"`, `"canceled"`.
    pub state: String,
    pub timestamp: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Bookmark {
    pub title: String,
    pub url: String,
    pub added_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HistoryEntry {
    pub title: String,
    pub url: String,
    pub visited_at: u64,
}

fn default_theme() -> String {
    "system".to_string()
}

pub const SEARCH_ENGINES: &[(&str, &str, &str)] = &[
    ("duckduckgo", "DuckDuckGo", "https://duckduckgo.com/?q={query}"),
    ("google", "Google", "https://www.google.com/search?q={query}"),
    ("bing", "Bing", "https://www.bing.com/search?q={query}"),
    ("brave", "Brave Search", "https://search.brave.com/search?q={query}"),
    ("startpage", "Startpage", "https://www.startpage.com/sp/search?query={query}"),
    ("ecosia", "Ecosia", "https://www.ecosia.org/search?q={query}"),
    ("kagi", "Kagi", "https://kagi.com/search?q={query}"),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub search_engine_url: String,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default)]
    pub warp_enabled: bool,
    pub adblock_enabled: bool,
    #[serde(default)]
    pub potato_mode: bool,
    pub low_memory_secs: u64,
    pub suspend_secs: u64,
    pub discard_secs: u64,
    pub allowlist: HashSet<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            search_engine_url: "https://duckduckgo.com/?q={query}".to_string(),
            theme: default_theme(),
            warp_enabled: false,
            adblock_enabled: true,
            potato_mode: false,
            // Aggressive RAM-saving defaults:
            low_memory_secs: 10,
            suspend_secs: 60,
            discard_secs: 300,
            allowlist: HashSet::new(),
        }
    }
}

pub fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub struct AppStorage {
    pub data_dir: PathBuf,
    pub webview_data_dir: PathBuf,
}

impl AppStorage {
    pub fn new() -> Self {
        let data_dir = ProjectDirs::from("", "", "Rhombus")
            .map(|p| p.data_local_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from(".rhombus_data"));
        let webview_data_dir = data_dir.join("webview2");
        let _ = fs::create_dir_all(&webview_data_dir);
        Self {
            data_dir,
            webview_data_dir,
        }
    }

    pub fn engine_cache_path(&self) -> PathBuf {
        self.data_dir.join("engine.dat")
    }

    fn settings_path(&self) -> PathBuf {
        self.data_dir.join("settings.json")
    }

    fn bookmarks_path(&self) -> PathBuf {
        self.data_dir.join("bookmarks.json")
    }

    fn history_path(&self) -> PathBuf {
        self.data_dir.join("history.json")
    }

    fn downloads_path(&self) -> PathBuf {
        self.data_dir.join("downloads.json")
    }

    pub fn load_settings(&self) -> Settings {
        fs::read_to_string(self.settings_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save_settings(&self, settings: &Settings) {
        if let Ok(json) = serde_json::to_string_pretty(settings) {
            let _ = fs::write(self.settings_path(), json);
        }
    }

    pub fn load_bookmarks(&self) -> Vec<Bookmark> {
        fs::read_to_string(self.bookmarks_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save_bookmarks(&self, bookmarks: &[Bookmark]) {
        if let Ok(json) = serde_json::to_string_pretty(bookmarks) {
            let _ = fs::write(self.bookmarks_path(), json);
        }
    }

    pub fn load_history(&self) -> Vec<HistoryEntry> {
        fs::read_to_string(self.history_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save_history(&self, history: &[HistoryEntry]) {
        if let Ok(json) = serde_json::to_string_pretty(history) {
            let _ = fs::write(self.history_path(), json);
        }
    }

    pub fn load_downloads(&self) -> Vec<DownloadEntry> {
        fs::read_to_string(self.downloads_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save_downloads(&self, downloads: &[DownloadEntry]) {
        if let Ok(json) = serde_json::to_string_pretty(downloads) {
            let _ = fs::write(self.downloads_path(), json);
        }
    }
}

/// Inserts or updates a download entry (newest first).
pub fn upsert_download(downloads: &mut Vec<DownloadEntry>, entry: DownloadEntry) {
    if let Some(existing) = downloads.iter_mut().find(|d| d.id == entry.id) {
        if !entry.filename.is_empty() {
            existing.filename = entry.filename;
        }
        if !entry.path.is_empty() {
            existing.path = entry.path;
        }
        if !entry.url.is_empty() {
            existing.url = entry.url;
        }
        if entry.total_bytes > 0 {
            existing.total_bytes = entry.total_bytes;
        }
        existing.received_bytes = entry.received_bytes;
        existing.state = entry.state;
        return;
    }
    downloads.insert(0, entry);
    if downloads.len() > MAX_DOWNLOAD_ENTRIES {
        downloads.truncate(MAX_DOWNLOAD_ENTRIES);
    }
}

/// Formats a byte count into a human-readable string (`B`, `KB`, `MB`, `GB`).
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Inserts a history entry at the front, deduplicating consecutive visits to the same URL.
pub fn push_history(history: &mut Vec<HistoryEntry>, url: &str, title: &str) {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return;
    }
    let clean_title = if title.trim().is_empty() {
        url.to_string()
    } else {
        title.trim().to_string()
    };
    if let Some(first) = history.first_mut() {
        if first.url == url {
            first.title = clean_title;
            first.visited_at = unix_now_secs();
            return;
        }
    }
    history.insert(
        0,
        HistoryEntry {
            title: clean_title,
            url: url.to_string(),
            visited_at: unix_now_secs(),
        },
    );
    if history.len() > MAX_HISTORY_ENTRIES {
        history.truncate(MAX_HISTORY_ENTRIES);
    }
}

/// Removes history entries within the requested duration string (`1h`, `1d`, `7d`, `30d`, `all`).
pub fn clear_history_range(history: &mut Vec<HistoryEntry>, range: &str, now_secs: u64) {
    let cutoff_secs = match range {
        "1h" => Some(3_600),
        "1d" => Some(86_400),
        "7d" => Some(604_800),
        "30d" => Some(2_592_000),
        "all" => None,
        _ => return,
    };
    match cutoff_secs {
        None => history.clear(),
        Some(window) => {
            let threshold = now_secs.saturating_sub(window);
            history.retain(|entry| entry.visited_at < threshold);
        }
    }
}

/// Toggles a bookmark for the given URL. Returns `true` if now bookmarked, `false` if removed.
pub fn toggle_bookmark(bookmarks: &mut Vec<Bookmark>, url: &str, title: &str) -> bool {
    if let Some(pos) = bookmarks.iter().position(|b| b.url == url) {
        bookmarks.remove(pos);
        false
    } else {
        let clean_title = if title.trim().is_empty() {
            url.to_string()
        } else {
            title.trim().to_string()
        };
        bookmarks.insert(
            0,
            Bookmark {
                title: clean_title,
                url: url.to_string(),
                added_at: unix_now_secs(),
            },
        );
        true
    }
}

/// Predicts a website URL/host completion from bookmarks (first) and recent history.
/// Preserves the user's exact typed prefix so inline autocomplete highlights only the suffix.
pub fn predict_url_from_history(
    prefix: &str,
    history: &[HistoryEntry],
    bookmarks: &[Bookmark],
) -> Option<String> {
    let raw = prefix.trim_start();
    if raw.is_empty() || raw.contains(char::is_whitespace) {
        return None;
    }
    let lower = raw.to_ascii_lowercase();
    if lower.starts_with("rhombus://") || lower.starts_with("file://") || lower.starts_with("data:") {
        return None;
    }

    let strip_url = |url: &str| -> Option<String> {
        let rest = url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("http://"))?;
        let rest = rest.strip_prefix("www.").unwrap_or(rest);
        let rest = rest.trim_end_matches('/');
        if rest.is_empty() {
            None
        } else {
            Some(rest.to_string())
        }
    };

    let host_from = |url: &str| -> Option<String> {
        let host = extract_host(url)?;
        let h = host.strip_prefix("www.").unwrap_or(&host);
        if h.is_empty() { None } else { Some(h.to_string()) }
    };

    let match_candidate = |candidate: &str| -> Option<String> {
        let cand_lower = candidate.to_ascii_lowercase();
        if cand_lower.starts_with(&lower) && cand_lower.len() > lower.len() {
            Some(format!("{}{}", raw, &candidate[raw.len()..]))
        } else {
            None
        }
    };

    // 1. Host prefix match in bookmarks (highest priority)
    for b in bookmarks {
        if let Some(h) = host_from(&b.url) {
            if let Some(m) = match_candidate(&h) {
                return Some(m);
            }
        }
    }
    // 2. Host prefix match in history (most recent first)
    for h_entry in history {
        if let Some(h) = host_from(&h_entry.url) {
            if let Some(m) = match_candidate(&h) {
                return Some(m);
            }
        }
    }
    // 3. Full host/path prefix match in bookmarks, then history
    if raw.contains('/') || raw.contains('.') {
        for b in bookmarks {
            if let Some(u) = strip_url(&b.url) {
                if let Some(m) = match_candidate(&u) {
                    return Some(m);
                }
            }
        }
        for h_entry in history {
            if let Some(u) = strip_url(&h_entry.url) {
                if let Some(m) = match_candidate(&u) {
                    return Some(m);
                }
            }
        }
    }
    None
}

/// Converts omnibox user input into a navigable URL, internal `rhombus://` page, or search query.
pub fn resolve_omnibox_input(raw: &str, search_template: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "rhombus://newtab".to_string();
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower == "rhombus://newtab" || lower == "about:blank" {
        return "rhombus://newtab".to_string();
    }
    if matches!(
        lower.as_str(),
        "rhombus://history"
            | "rhombus://bookmarks"
            | "rhombus://cookies"
            | "rhombus://settings"
            | "rhombus://downloads"
    ) {
        return lower;
    }
    if let Some(rest) = trimmed.strip_prefix("http://").or_else(|| trimmed.strip_prefix("https://")) {
        if !rest.is_empty() {
            return trimmed.to_string();
        }
    }
    if trimmed.starts_with("file://") || trimmed.starts_with("data:") {
        return trimmed.to_string();
    }

    let has_space = trimmed.contains(char::is_whitespace);
    let looks_like_localhost = trimmed == "localhost"
        || trimmed.starts_with("localhost:")
        || trimmed.starts_with("localhost/");
    let looks_like_ip_or_domain = !has_space
        && trimmed.contains('.')
        && !trimmed.starts_with('.')
        && !trimmed.ends_with('.');

    if looks_like_localhost {
        format!("http://{trimmed}")
    } else if looks_like_ip_or_domain {
        format!("https://{trimmed}")
    } else {
        let encoded = url_encode_query(trimmed);
        search_template.replace("{query}", &encoded)
    }
}

pub fn url_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            _ => {
                out.push('%');
                const HEX: &[u8; 16] = b"0123456789ABCDEF";
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 0x0F) as usize] as char);
            }
        }
    }
    out
}

/// Decodes a `application/x-www-form-urlencoded` query parameter value.
pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hi = (bytes[i + 1] as char).to_digit(16);
                let lo = (bytes[i + 2] as char).to_digit(16);
                if let (Some(h), Some(l)) = (hi, lo) {
                    out.push(((h << 4) | l) as u8);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Extracts the host/origin key from a URL for the per-site shield allowlist.
pub fn extract_host(url: &str) -> Option<String> {
    let after_scheme = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let host_port = after_scheme.split('/').next()?;
    let host = host_port.split('?').next()?;
    let host = host.split(':').next()?;
    if host.is_empty() {
        None
    } else {
        Some(host.to_ascii_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn omnibox_url_vs_search_and_internal_pages() {
        let tpl = "https://duckduckgo.com/?q={query}";
        assert_eq!(resolve_omnibox_input("example.com", tpl), "https://example.com");
        assert_eq!(resolve_omnibox_input("https://rust-lang.org", tpl), "https://rust-lang.org");
        assert_eq!(resolve_omnibox_input("localhost:3000/app", tpl), "http://localhost:3000/app");
        assert_eq!(
            resolve_omnibox_input("rust webview2 browser", tpl),
            "https://duckduckgo.com/?q=rust+webview2+browser"
        );
        assert_eq!(resolve_omnibox_input("", tpl), "rhombus://newtab");
        assert_eq!(resolve_omnibox_input("rhombus://history", tpl), "rhombus://history");
        assert_eq!(resolve_omnibox_input("rhombus://bookmarks", tpl), "rhombus://bookmarks");
        assert_eq!(resolve_omnibox_input("rhombus://cookies", tpl), "rhombus://cookies");
    }

    #[test]
    fn host_extraction() {
        assert_eq!(extract_host("https://Example.COM:8443/path?a=1"), Some("example.com".into()));
        assert_eq!(extract_host("http://news.ycombinator.com/"), Some("news.ycombinator.com".into()));
        assert_eq!(extract_host("rhombus://newtab"), None);
    }

    #[test]
    fn bookmark_toggle_works() {
        let mut bms = Vec::new();
        assert!(toggle_bookmark(&mut bms, "https://rust-lang.org", "Rust"));
        assert_eq!(bms.len(), 1);
        assert!(!toggle_bookmark(&mut bms, "https://rust-lang.org", "Rust"));
        assert!(bms.is_empty());
    }

    #[test]
    fn history_dedupes_consecutive_and_ignores_internal() {
        let mut hist = Vec::new();
        push_history(&mut hist, "rhombus://newtab", "New Tab");
        assert!(hist.is_empty());
        push_history(&mut hist, "https://example.com", "Loading...");
        push_history(&mut hist, "https://example.com", "Example Domain");
        assert_eq!(hist.len(), 1);
        assert_eq!(hist[0].title, "Example Domain");
    }

    #[test]
    fn clear_history_by_duration() {
        let now = 10_000_000u64;
        let mut hist = vec![
            HistoryEntry { title: "Recent".into(), url: "https://a.com".into(), visited_at: now - 1_800 },
            HistoryEntry { title: "Today".into(), url: "https://b.com".into(), visited_at: now - 50_000 },
            HistoryEntry { title: "Week".into(), url: "https://c.com".into(), visited_at: now - 400_000 },
            HistoryEntry { title: "Month".into(), url: "https://d.com".into(), visited_at: now - 2_000_000 },
            HistoryEntry { title: "Old".into(), url: "https://e.com".into(), visited_at: now - 5_000_000 },
        ];
        clear_history_range(&mut hist, "1h", now);
        assert_eq!(hist.len(), 4);
        clear_history_range(&mut hist, "1d", now);
        assert_eq!(hist.len(), 3);
        clear_history_range(&mut hist, "7d", now);
        assert_eq!(hist.len(), 2);
        clear_history_range(&mut hist, "30d", now);
        assert_eq!(hist.len(), 1);
        assert_eq!(hist[0].title, "Old");
        clear_history_range(&mut hist, "all", now);
        assert!(hist.is_empty());
    }

    #[test]
    fn predicts_url_from_history_and_bookmarks() {
        let hist = vec![
            HistoryEntry { title: "YouTube".into(), url: "https://www.youtube.com/".into(), visited_at: 2 },
            HistoryEntry { title: "Rust".into(), url: "https://www.rust-lang.org/learn".into(), visited_at: 1 },
        ];
        let bms = vec![
            Bookmark { title: "GitHub".into(), url: "https://github.com/royswap/rhombus-browser".into(), added_at: 1 },
        ];
        assert_eq!(predict_url_from_history("you", &hist, &bms), Some("youtube.com".into()));
        assert_eq!(predict_url_from_history("git", &hist, &bms), Some("github.com".into()));
        assert_eq!(
            predict_url_from_history("github.com/roy", &hist, &bms),
            Some("github.com/royswap/rhombus-browser".into())
        );
        assert_eq!(predict_url_from_history("rust lang", &hist, &bms), None);
        assert_eq!(predict_url_from_history("", &hist, &bms), None);
        assert_eq!(predict_url_from_history("zzz", &hist, &bms), None);
    }
}
