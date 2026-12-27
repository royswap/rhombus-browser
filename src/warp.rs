//! Browser-only Cloudflare 1.1.1.1 / WARP integration.
//!
//! Uses Cloudflare WARP's local SOCKS5 proxy mode (`127.0.0.1:40000`) together
//! with a tiny local-DNS SOCKS5 shim so only Rhombus browser traffic is routed
//! through Cloudflare — never other apps or Windows system settings.
//!
//! Why the shim? On some Windows `warp-cli` builds (e.g. 2024.9.0.0), remote
//! hostname resolution over SOCKS5 (`socks5h`) times out, while connecting with
//! pre-resolved IP addresses over SOCKS5 succeeds immediately with `warp=on`.

use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Mutex, OnceLock};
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

/// Starts a tiny loopback-only SOCKS5 shim that resolves domain names locally
/// before forwarding the CONNECT request as an IP address to WARP's port 40000.
/// Returns the ephemeral localhost port WebView2 should connect to.
pub fn start_local_dns_shim() -> Result<u16, String> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .map_err(|e| format!("Failed to bind local WARP shim: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("Failed to read shim port: {e}"))?
        .port();

    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let _ = handle_socks5_client(stream);
            });
        }
    });

    Ok(port)
}

fn handle_socks5_client(mut client: TcpStream) -> std::io::Result<()> {
    let _ = client.set_nodelay(true);
    let _ = client.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = client.set_write_timeout(Some(Duration::from_secs(10)));

    // 1. Client greeting: [VER, NMETHODS, METHODS...]
    let mut head = [0u8; 2];
    client.read_exact(&mut head)?;
    if head[0] != 0x05 {
        return Ok(());
    }
    let mut methods = vec![0u8; head[1] as usize];
    client.read_exact(&mut methods)?;
    // Reply: no authentication required
    client.write_all(&[0x05, 0x00])?;

    // 2. Client request: [VER, CMD, RSV, ATYP, ...]
    let mut req_head = [0u8; 4];
    client.read_exact(&mut req_head)?;
    if req_head[0] != 0x05 || req_head[1] != 0x01 {
        // Only support CONNECT (0x01)
        let _ = client.write_all(&[0x05, 0x07, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
        return Ok(());
    }

    // Build upstream CONNECT request with a resolved IP address.
    let mut upstream_req = vec![0x05, 0x01, 0x00];
    match req_head[3] {
        0x01 => {
            // IPv4 + port
            let mut rest = [0u8; 6];
            client.read_exact(&mut rest)?;
            upstream_req.push(0x01);
            upstream_req.extend_from_slice(&rest);
        }
        0x04 => {
            // IPv6 + port
            let mut rest = [0u8; 18];
            client.read_exact(&mut rest)?;
            upstream_req.push(0x04);
            upstream_req.extend_from_slice(&rest);
        }
        0x03 => {
            // Domain name: resolve locally so WARP never hangs on socks5h DNS!
            let mut len_buf = [0u8; 1];
            client.read_exact(&mut len_buf)?;
            let mut domain = vec![0u8; len_buf[0] as usize];
            client.read_exact(&mut domain)?;
            let mut port_buf = [0u8; 2];
            client.read_exact(&mut port_buf)?;
            let port = u16::from_be_bytes(port_buf);
            let host = String::from_utf8_lossy(&domain);

            let resolved = resolve_preferred_ip(&host, port);
            let Some(ip) = resolved else {
                // Host unreachable
                let _ = client.write_all(&[0x05, 0x04, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
                return Ok(());
            };
            match ip {
                IpAddr::V4(v4) => {
                    upstream_req.push(0x01);
                    upstream_req.extend_from_slice(&v4.octets());
                }
                IpAddr::V6(v6) => {
                    upstream_req.push(0x04);
                    upstream_req.extend_from_slice(&v6.octets());
                }
            }
            upstream_req.extend_from_slice(&port_buf);
        }
        _ => {
            let _ = client.write_all(&[0x05, 0x08, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
            return Ok(());
        }
    }

    // 3. Connect to WARP local proxy at 127.0.0.1:40000
    let warp_addr: SocketAddr = ([127, 0, 0, 1], WARP_PROXY_PORT).into();
    let Ok(mut upstream) = TcpStream::connect_timeout(&warp_addr, Duration::from_secs(5)) else {
        let _ = client.write_all(&[0x05, 0x05, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
        return Ok(());
    };
    let _ = upstream.set_nodelay(true);
    let _ = upstream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = upstream.set_write_timeout(Some(Duration::from_secs(10)));

    // Handshake with WARP
    upstream.write_all(&[0x05, 0x01, 0x00])?;
    let mut up_greet = [0u8; 2];
    upstream.read_exact(&mut up_greet)?;
    if up_greet[0] != 0x05 || up_greet[1] != 0x00 {
        let _ = client.write_all(&[0x05, 0x01, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
        return Ok(());
    }

    // Forward rewritten CONNECT request
    upstream.write_all(&upstream_req)?;

    // Read WARP CONNECT reply and forward back to WebView2
    let mut reply_head = [0u8; 4];
    upstream.read_exact(&mut reply_head)?;
    let mut reply = Vec::from(reply_head);
    match reply_head[3] {
        0x01 => {
            let mut rest = [0u8; 6];
            upstream.read_exact(&mut rest)?;
            reply.extend_from_slice(&rest);
        }
        0x04 => {
            let mut rest = [0u8; 18];
            upstream.read_exact(&mut rest)?;
            reply.extend_from_slice(&rest);
        }
        0x03 => {
            let mut len_buf = [0u8; 1];
            upstream.read_exact(&mut len_buf)?;
            reply.push(len_buf[0]);
            let mut rest = vec![0u8; len_buf[0] as usize + 2];
            upstream.read_exact(&mut rest)?;
            reply.extend_from_slice(&rest);
        }
        _ => {}
    }
    client.write_all(&reply)?;

    if reply_head[1] != 0x00 {
        return Ok(());
    }

    // 4. Bidirectional relay
    let _ = client.set_read_timeout(None);
    let _ = client.set_write_timeout(None);
    let _ = upstream.set_read_timeout(None);
    let _ = upstream.set_write_timeout(None);

    let mut c_read = client.try_clone()?;
    let mut u_write = upstream.try_clone()?;
    let t = std::thread::spawn(move || {
        let _ = std::io::copy(&mut c_read, &mut u_write);
        let _ = u_write.shutdown(Shutdown::Write);
    });
    let _ = std::io::copy(&mut upstream, &mut client);
    let _ = client.shutdown(Shutdown::Write);
    let _ = t.join();
    Ok(())
}

/// Resolves a hostname via Cloudflare 1.1.1.1 DNS-over-HTTPS (with an in-memory cache)
/// so ISP DNS poisoning/blocking cannot break sites routed through WARP.
/// Falls back to OS resolution only if DoH is unreachable.
fn resolve_preferred_ip(host: &str, port: u16) -> Option<IpAddr> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Some(ip);
    }
    let key = host.to_ascii_lowercase();
    if let Some(ip) = cache_get(&key) {
        return Some(ip);
    }

    // 1. Resolve via Cloudflare 1.1.1.1 DoH inside the WARP tunnel (zero ISP DNS leak).
    if let Some(ip) = resolve_via_cloudflare_doh(&key, true)
        .or_else(|| resolve_via_cloudflare_doh(&key, false))
    {
        cache_put(key, ip, Duration::from_secs(120));
        return Some(ip);
    }

    // 2. Last-resort fallback to OS resolver (e.g. for local/LAN hostnames).
    let addrs: Vec<SocketAddr> = (host, port).to_socket_addrs().ok()?.collect();
    let ip = addrs
        .iter()
        .find(|a| a.is_ipv4())
        .or_else(|| addrs.first())
        .map(SocketAddr::ip)?;
    cache_put(key, ip, Duration::from_secs(30));
    Some(ip)
}

fn dns_cache() -> &'static Mutex<HashMap<String, (IpAddr, Instant)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (IpAddr, Instant)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cache_get(host: &str) -> Option<IpAddr> {
    let mut map = dns_cache().lock().ok()?;
    if let Some((ip, expires_at)) = map.get(host).copied() {
        if Instant::now() < expires_at {
            return Some(ip);
        }
        map.remove(host);
    }
    None
}

fn cache_put(host: String, ip: IpAddr, ttl: Duration) {
    if let Ok(mut map) = dns_cache().lock() {
        if map.len() > 512 {
            let now = Instant::now();
            map.retain(|_, (_, exp)| *exp > now);
        }
        map.insert(host, (ip, Instant::now() + ttl));
    }
}

fn resolve_via_cloudflare_doh(host: &str, through_warp: bool) -> Option<IpAddr> {
    let url = format!("https://1.1.1.1/dns-query?name={host}&type=A");
    let mut cmd = Command::new("curl.exe");
    cmd.args(["-fsSL", "--max-time", "5", "-H", "accept: application/dns-json"]);
    if through_warp {
        let proxy = format!("127.0.0.1:{WARP_PROXY_PORT}");
        cmd.args(["--socks5", &proxy]);
    }
    cmd.arg(&url);
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let json = serde_json::from_slice::<Value>(&out.stdout).ok()?;
    let answers = json.get("Answer")?.as_array()?;
    for ans in answers {
        let rtype = ans.get("type").and_then(|v| v.as_u64()).unwrap_or(0);
        if rtype == 1 {
            if let Some(ip_str) = ans.get("data").and_then(|v| v.as_str()) {
                if let Ok(ip) = ip_str.parse::<IpAddr>() {
                    return Some(ip);
                }
            }
        }
    }
    None
}

/// Returns Chromium/WebView2 launch flags scoping the WARP local-DNS SOCKS5 shim
/// strictly to Rhombus browser pages.
pub fn browser_args_for_shim_port(shim_port: u16) -> String {
    format!("--proxy-server=socks5://127.0.0.1:{shim_port} --proxy-bypass-list=<-loopback>")
}
