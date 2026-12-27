//! Browser-only Cloudflare 1.1.1.1 / WARP integration.
//! Uses Cloudflare WARP's local SOCKS5 proxy mode (`127.0.0.1:40000`) and
//! WebView2's built-in DNS-over-HTTPS flag so only Rhombus browser traffic is
//! routed through Cloudflare — never other apps or Windows system settings.

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const WARP_PROXY_PORT: u16 = 40000;

#[derive(Debug, Clone)]
pub struct WarpStatus {
    pub installed: bool,
    pub connected: bool,
    pub proxy_mode: bool,
    pub status_text: String,
}

impl WarpStatus {
    pub fn not_installed() -> Self {
        Self {
            installed: false,
            connected: false,
            proxy_mode: false,
            status_text: "Cloudflare WARP CLI not installed".to_string(),
        }
    }
}

/// Locates `warp-cli.exe` on Windows.
pub fn find_warp_cli() -> Option<PathBuf> {
    let default = PathBuf::from(r"C:\Program Files\Cloudflare\Cloudflare WARP\warp-cli.exe");
    if default.exists() {
        return Some(default);
    }
    let out = Command::new("where.exe")
        .arg("warp-cli.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if out.status.success() {
        let first = String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        if !first.is_empty() {
            return Some(PathBuf::from(first));
        }
    }
    None
}

fn run_warp(args: &[&str]) -> Result<String, String> {
    let cli = find_warp_cli().ok_or_else(|| "warp-cli.exe not found".to_string())?;
    let output = Command::new(cli)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Failed to run warp-cli: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if output.status.success() {
        Ok(stdout)
    } else if !stderr.is_empty() {
        Err(stderr)
    } else {
        Err(stdout)
    }
}

/// Queries the current local Cloudflare WARP status.
pub fn query_status() -> WarpStatus {
    let Some(_) = find_warp_cli() else {
        return WarpStatus::not_installed();
    };
    let status_out = run_warp(&["status"]).unwrap_or_default();
    let connected = status_out.contains("Status update: Connected")
        || status_out.to_ascii_lowercase().contains("\nconnected");
    let first_line = status_out
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("Unknown")
        .replace("Status update: ", "")
        .trim()
        .to_string();

    let settings_out = run_warp(&["settings"]).unwrap_or_default();
    let proxy_mode = settings_out.to_ascii_lowercase().contains("warpwithdns") == false
        && (settings_out.to_ascii_lowercase().contains("mode: proxy")
            || settings_out.to_ascii_lowercase().contains("proxy"));

    WarpStatus {
        installed: true,
        connected,
        proxy_mode,
        status_text: first_line,
    }
}

/// Switches Cloudflare WARP to local SOCKS5 proxy mode and connects.
/// Proxy mode never reroutes other apps or system-wide Windows traffic.
pub fn enable_browser_only() -> Result<(), String> {
    let _ = run_warp(&["mode", "proxy"])?;
    let _ = run_warp(&["proxy", "port", &WARP_PROXY_PORT.to_string()]);
    let _ = run_warp(&["connect"])?;
    Ok(())
}

/// Disconnects the Cloudflare WARP local tunnel.
pub fn disable() -> Result<(), String> {
    if find_warp_cli().is_none() {
        return Ok(());
    }
    let _ = run_warp(&["disconnect"])?;
    Ok(())
}

/// Returns Chromium/WebView2 launch flags scoping Cloudflare 1.1.1.1 DoH and
/// the WARP local SOCKS5 proxy strictly to Rhombus browser pages.
pub fn browser_args_for_warp(enabled: bool) -> String {
    if enabled {
        format!(
            "--proxy-server=socks5://127.0.0.1:{WARP_PROXY_PORT} \
--dns-over-https-mode=secure \
--dns-over-https-templates=https://cloudflare-dns.com/dns-query"
        )
    } else {
        String::new()
    }
}
