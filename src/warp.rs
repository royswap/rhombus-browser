//! Browser-only Cloudflare 1.1.1.1 / WARP integration.
//! Uses Cloudflare WARP's local SOCKS5 proxy mode (`127.0.0.1:40000`) so only
//! Rhombus browser traffic is routed through Cloudflare — never other apps or
//! Windows system settings.

use std::net::{SocketAddr, TcpStream};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const WARP_PROXY_PORT: u16 = 40000;

#[derive(Debug, Clone)]
pub struct WarpStatus {
    pub installed: bool,
    pub connected: bool,
    pub proxy_mode: bool,
    pub proxy_listening: bool,
    pub status_text: String,
}

impl WarpStatus {
    pub fn not_installed() -> Self {
        Self {
            installed: false,
            connected: false,
            proxy_mode: false,
            proxy_listening: false,
            status_text: "Cloudflare WARP CLI not installed".to_string(),
        }
    }
}

/// Returns true if the local WARP SOCKS5 proxy port is actively accepting connections.
pub fn is_proxy_listening() -> bool {
    let addr: SocketAddr = ([127, 0, 0, 1], WARP_PROXY_PORT).into();
    TcpStream::connect_timeout(&addr, Duration::from_millis(250)).is_ok()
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

/// Queries the current local Cloudflare WARP status and proxy readiness.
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

    let settings_out = run_warp(&["settings"]).unwrap_or_default().to_ascii_lowercase();
    let proxy_mode = settings_out.contains("warpproxy") || settings_out.contains("mode: proxy");
    let proxy_listening = is_proxy_listening();

    WarpStatus {
        installed: true,
        connected,
        proxy_mode,
        proxy_listening,
        status_text: first_line,
    }
}

/// Ensures Cloudflare WARP is in local SOCKS5 proxy mode and connected,
/// waiting briefly until `127.0.0.1:40000` is actually accepting connections.
/// Proxy mode never reroutes other apps or system-wide Windows traffic.
pub fn enable_browser_only() -> Result<(), String> {
    let current = query_status();
    if !current.installed {
        return Err("Cloudflare WARP CLI is not installed.".into());
    }

    // Only change mode/port if needed so we don't trigger a spurious
    // "Disconnected (Reason: Settings Changed)" cycle in the WARP daemon.
    if !current.proxy_mode {
        run_warp(&["mode", "proxy"])?;
        std::thread::sleep(Duration::from_millis(300));
    }
    let settings_out = run_warp(&["settings"]).unwrap_or_default();
    if !settings_out.contains(&format!("port {WARP_PROXY_PORT}")) {
        let _ = run_warp(&["proxy", "port", &WARP_PROXY_PORT.to_string()]);
        std::thread::sleep(Duration::from_millis(300));
    }

    if !current.connected || !current.proxy_listening {
        run_warp(&["connect"])?;
    }

    // Wait up to 8 seconds for the SOCKS5 proxy port to come online.
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if is_proxy_listening() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(250));
    }

    let final_status = query_status();
    if final_status.proxy_listening {
        Ok(())
    } else {
        Err(format!(
            "WARP status is '{}', but local proxy 127.0.0.1:{WARP_PROXY_PORT} is not listening yet.",
            final_status.status_text
        ))
    }
}

/// Disconnects the Cloudflare WARP local tunnel.
pub fn disable() -> Result<(), String> {
    if find_warp_cli().is_none() {
        return Ok(());
    }
    let _ = run_warp(&["disconnect"])?;
    Ok(())
}

/// Returns Chromium/WebView2 launch flags scoping the WARP local SOCKS5 proxy
/// strictly to Rhombus browser pages.
/// DNS resolution is handled remotely through the SOCKS5 proxy automatically.
pub fn browser_args_for_warp(enabled: bool) -> String {
    if enabled {
        format!(
            "--proxy-server=socks5://127.0.0.1:{WARP_PROXY_PORT} \
--proxy-bypass-list=<-loopback>"
        )
    } else {
        String::new()
    }
}
