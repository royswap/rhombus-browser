//! Built-in inline HTML pages for Rhombus (`bookmarks`, `history`, `cookies`, `settings`).
//! Zero network, zero background processes, instant render, matches active theme palette.

use crate::storage::{
    Bookmark, DownloadEntry, HistoryEntry, SEARCH_ENGINES, Settings, format_bytes,
    url_encode_query,
};
use crate::theme::{Palette, ThemePreset};
use crate::updater::{CURRENT_VERSION, UpdateState};
use crate::warp::{WARP_PROXY_PORT, WarpStatus};

struct ThemeColors {
    bg: String,
    fg: String,
    muted: String,
    card: String,
    border: String,
    accent: String,
    success: String,
}

impl ThemeColors {
    fn from_palette(p: &Palette) -> Self {
        Self {
            bg: p.tab_strip_bg.to_css_hex(),
            fg: p.text_primary.to_css_hex(),
            muted: p.text_muted.to_css_hex(),
            card: p.toolbar_bg.to_css_hex(),
            border: p.omnibox_border.to_css_hex(),
            accent: p.accent.to_css_hex(),
            success: p.shield_active.to_css_hex(),
        }
    }
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn page_shell(
    title: &str,
    subtitle: &str,
    action_html: &str,
    body_html: &str,
    palette: &Palette,
    show_nav: bool,
) -> String {
    let c = ThemeColors::from_palette(palette);
    let nav_html = if show_nav {
        r#"<div class="nav">
      <a class="btn" href="rhombus://bookmarks">Bookmarks</a>
      <a class="btn" href="rhombus://history">History</a>
      <a class="btn" href="rhombus://downloads">Downloads</a>
      <a class="btn" href="rhombus://cookies">Cookies</a>
      <a class="btn" href="rhombus://settings">Settings</a>
    </div>"#
    } else {
        ""
    };
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width,initial-scale=1" />
<title>{title}</title>
<style>
  * {{ box-sizing: border-box; margin: 0; padding: 0; }}
  body {{
    background: {bg};
    color: {fg};
    font-family: "Segoe UI Variable", "Segoe UI", system-ui, sans-serif;
    padding: 36px 24px 64px;
  }}
  .container {{ max-width: 820px; margin: 0 auto; }}
  header {{
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    margin-bottom: 24px;
  }}
  h1 {{ font-size: 24px; font-weight: 600; letter-spacing: -0.02em; }}
  h2 {{ font-size: 16px; font-weight: 600; margin-bottom: 4px; }}
  .sub {{ font-size: 13px; color: {muted}; margin-top: 4px; }}
  .btn {{
    text-decoration: none;
    color: {fg};
    background: {card};
    border: 1px solid {border};
    padding: 8px 14px;
    border-radius: 999px;
    font-size: 13px;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    transition: border-color 0.16s ease, background 0.16s ease;
  }}
  .btn:hover {{ border-color: {accent}; }}
  .btn-accent {{
    background: {accent};
    color: {bg};
    border-color: {accent};
    font-weight: 600;
  }}
  .btn-danger:hover {{ border-color: #ef4444; color: #ef4444; }}
  .nav {{ display: flex; gap: 8px; margin-bottom: 22px; flex-wrap: wrap; }}
  .list {{
    background: {card};
    border: 1px solid {border};
    border-radius: 14px;
    overflow: hidden;
  }}
  .section {{
    background: {card};
    border: 1px solid {border};
    border-radius: 14px;
    padding: 20px;
    margin-bottom: 18px;
  }}
  .section-head {{
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 16px;
    margin-bottom: 14px;
  }}
  .item {{
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 12px 16px;
    border-bottom: 1px solid {border};
    text-decoration: none;
    color: {fg};
    transition: background 0.12s ease;
  }}
  .item:last-child {{ border-bottom: none; }}
  .item:hover {{ background: color-mix(in srgb, {accent} 10%, transparent); }}
  .item-title {{ font-size: 14px; font-weight: 500; }}
  .item-url {{ font-size: 12px; color: {muted}; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }}
  .empty {{ padding: 36px 20px; text-align: center; color: {muted}; font-size: 14px; }}
  input.filter, input.field {{
    width: 100%;
    padding: 10px 16px;
    border-radius: 999px;
    border: 1px solid {border};
    background: {bg};
    color: {fg};
    font-size: 14px;
    outline: none;
  }}
  input.filter {{ margin-bottom: 16px; background: {card}; }}
  input.filter:focus, input.field:focus {{ border-color: {accent}; }}
  .engine-grid {{
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
    gap: 10px;
    margin-bottom: 14px;
  }}
  .engine-card {{
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 10px 14px;
    border-radius: 10px;
    border: 1px solid {border};
    background: {bg};
    color: {fg};
    text-decoration: none;
    font-size: 13px;
    font-weight: 500;
    transition: border-color 0.14s ease, transform 0.14s ease;
  }}
  .engine-card:hover {{ border-color: {accent}; transform: translateY(-1px); }}
  .engine-card.active {{
    border-color: {accent};
    box-shadow: 0 0 0 1px {accent};
  }}
  .theme-grid {{
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(170px, 1fr));
    gap: 10px;
  }}
  .theme-card {{
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 12px;
    border-radius: 12px;
    border: 1px solid {border};
    background: {bg};
    color: {fg};
    text-decoration: none;
    transition: border-color 0.14s ease, transform 0.14s ease;
  }}
  .theme-card:hover {{ border-color: {accent}; transform: translateY(-1px); }}
  .theme-card.active {{
    border-color: {accent};
    box-shadow: 0 0 0 2px color-mix(in srgb, {accent} 35%, transparent);
  }}
  .swatches {{ display: flex; gap: 5px; align-items: center; }}
  .dot {{
    width: 16px;
    height: 16px;
    border-radius: 50%;
    border: 1px solid rgba(128,128,128,0.35);
  }}
  .badge {{
    font-size: 12px;
    font-weight: 600;
    padding: 4px 10px;
    border-radius: 999px;
    border: 1px solid {border};
    background: {bg};
    color: {muted};
    white-space: nowrap;
  }}
  .badge.on {{
    color: {success};
    border-color: color-mix(in srgb, {success} 55%, transparent);
  }}
  .row {{ display: flex; gap: 10px; align-items: center; flex-wrap: wrap; }}
  .notice {{
    margin-top: 12px;
    padding: 10px 14px;
    border-radius: 10px;
    border: 1px solid {accent};
    background: color-mix(in srgb, {accent} 10%, transparent);
    font-size: 13px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }}
  .custom-form {{ display: flex; gap: 8px; align-items: center; }}
</style>
</head>
<body>
  <div class="container">
    <header>
      <div>
        <h1>{title}</h1>
        <div class="sub">{subtitle}</div>
      </div>
      {action_html}
    </header>
    {nav_html}
    {body_html}
  </div>
</body>
</html>"#,
        bg = c.bg,
        fg = c.fg,
        muted = c.muted,
        card = c.card,
        border = c.border,
        accent = c.accent,
        success = c.success,
    )
}

pub fn build_downloads_html(downloads: &[DownloadEntry], palette: &Palette) -> String {
    let c = ThemeColors::from_palette(palette);
    let action = if downloads.is_empty() {
        String::new()
    } else {
        r#"<a class="btn btn-danger" href="rhombus://clear-downloads">Clear list</a>"#.to_string()
    };

    let body = if downloads.is_empty() {
        r#"<div class="list"><div class="empty">No downloads yet. Files you download in Rhombus will appear here.</div></div>"#.to_string()
    } else {
        let mut rows = String::with_capacity(downloads.len() * 360);
        for d in downloads {
            let name = escape_html(if d.filename.is_empty() {
                "download"
            } else {
                &d.filename
            });
            let url = escape_html(&d.url);
            let (badge_label, badge_class) = match d.state.as_str() {
                "completed" => ("Completed", "badge on"),
                "in_progress" => ("Downloading…", "badge"),
                "canceled" => ("Canceled", "badge"),
                _ => ("Interrupted", "badge"),
            };
            let size_text = if d.total_bytes > 0 {
                if d.state == "in_progress" {
                    format!("{} / {}", format_bytes(d.received_bytes), format_bytes(d.total_bytes))
                } else {
                    format_bytes(d.total_bytes)
                }
            } else if d.received_bytes > 0 {
                format_bytes(d.received_bytes)
            } else {
                String::new()
            };
            let progress_html = if d.state == "in_progress" {
                let pct = if d.total_bytes > 0 {
                    ((d.received_bytes as f64 / d.total_bytes as f64) * 100.0).clamp(2.0, 100.0)
                } else {
                    35.0
                };
                format!(
                    r#"<div style="height:4px;border-radius:999px;background:{border};margin-top:8px;overflow:hidden;"><div style="height:100%;width:{pct:.1}%;background:{accent};transition:width 0.2s ease;"></div></div>"#,
                    border = c.border,
                    accent = c.accent
                )
            } else {
                String::new()
            };
            let actions_html = if d.state == "completed" {
                format!(
                    r#"<div class="row" style="margin-top:10px;">
                        <a class="btn btn-accent" href="rhombus://open-download?id={id}">Open</a>
                        <a class="btn" href="rhombus://show-download?id={id}">Show in folder</a>
                        <a class="btn btn-danger" href="rhombus://remove-download?id={id}">Remove</a>
                    </div>"#,
                    id = d.id
                )
            } else {
                format!(
                    r#"<div class="row" style="margin-top:10px;">
                        <a class="btn btn-danger" href="rhombus://remove-download?id={id}">Remove</a>
                    </div>"#,
                    id = d.id
                )
            };
            rows.push_str(&format!(
                r#"<div class="item" style="cursor:default;">
                    <div style="display:flex;align-items:center;justify-content:space-between;gap:12px;">
                        <div class="item-title" style="word-break:break-all;">{name}</div>
                        <span class="{badge_class}">{badge_label}</span>
                    </div>
                    <div class="item-url">{url}</div>
                    {size_line}
                    {progress_html}
                    {actions_html}
                </div>"#,
                size_line = if size_text.is_empty() {
                    String::new()
                } else {
                    format!(r#"<div class="sub" style="margin-top:4px;">{}</div>"#, escape_html(&size_text))
                }
            ));
        }
        format!(r#"<div class="list">{rows}</div>"#)
    };

    let count_label = format!(
        "{} file{} tracked by Rhombus Browser",
        downloads.len(),
        if downloads.len() == 1 { "" } else { "s" }
    );
    page_shell("Downloads", &count_label, &action, &body, palette, false)
}

pub fn build_bookmarks_html(bookmarks: &[Bookmark], palette: &Palette) -> String {
    let items = if bookmarks.is_empty() {
        r#"<div class="empty">No bookmarks yet. Press <b>Ctrl+D</b> or click the star icon on any page to save it here.</div>"#.to_string()
    } else {
        bookmarks
            .iter()
            .map(|b| {
                format!(
                    r#"<a class="item" href="{}"><span class="item-title">{}</span><span class="item-url">{}</span></a>"#,
                    escape_html(&b.url),
                    escape_html(&b.title),
                    escape_html(&b.url)
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let body = format!(r#"<div class="list">{items}</div>"#);
    page_shell(
        "Bookmarks",
        &format!("{} saved site(s)", bookmarks.len()),
        "",
        &body,
        palette,
        true,
    )
}

pub fn build_history_html(history: &[HistoryEntry], palette: &Palette) -> String {
    let items = if history.is_empty() {
        r#"<div class="empty">Your browsing history is empty.</div>"#.to_string()
    } else {
        history
            .iter()
            .map(|h| {
                format!(
                    r#"<a class="item" data-search="{} {}" href="{}"><span class="item-title">{}</span><span class="item-url">{}</span></a>"#,
                    escape_html(&h.title).to_ascii_lowercase(),
                    escape_html(&h.url).to_ascii_lowercase(),
                    escape_html(&h.url),
                    escape_html(&h.title),
                    escape_html(&h.url)
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let c = ThemeColors::from_palette(palette);
    let action_html = format!(
        r#"<div style="position:relative;display:inline-block;">
  <button class="btn btn-danger" onclick="const m=document.getElementById('clear-menu');m.style.display=m.style.display==='flex'?'none':'flex';">Clear History ▾</button>
  <div id="clear-menu" style="display:none;flex-direction:column;position:absolute;right:0;top:42px;min-width:170px;background:{card};border:1px solid {border};border-radius:12px;overflow:hidden;box-shadow:0 12px 32px rgba(0,0,0,0.28);z-index:10;">
    <a class="item" href="rhombus://clear-history?range=1h" style="padding:10px 14px;font-size:13px;color:{fg};">Last hour</a>
    <a class="item" href="rhombus://clear-history?range=1d" style="padding:10px 14px;font-size:13px;color:{fg};">Last 24 hours</a>
    <a class="item" href="rhombus://clear-history?range=7d" style="padding:10px 14px;font-size:13px;color:{fg};">Last 7 days</a>
    <a class="item" href="rhombus://clear-history?range=30d" style="padding:10px 14px;font-size:13px;color:{fg};">Last 30 days</a>
    <a class="item" href="rhombus://clear-history?range=all" style="padding:10px 14px;font-size:13px;color:#ef4444;background:{bg};">All time</a>
  </div>
</div>"#,
        card = c.card,
        border = c.border,
        fg = c.fg,
        bg = c.bg,
    );
    let body = format!(
        r#"<input class="filter" type="search" placeholder="Filter history..." oninput="const q=this.value.toLowerCase();document.querySelectorAll('.list .item').forEach(el=>el.style.display=el.dataset.search.includes(q)?'flex':'none');" />
<div class="list">{items}</div>"#
    );
    page_shell(
        "History",
        &format!(
            "{} recent visit(s) • Fresh tab session on every launch",
            history.len()
        ),
        &action_html,
        &body,
        palette,
        false,
    )
}

pub fn build_cookies_html(palette: &Palette) -> String {
    let body = r#"<div class="list"><div class="empty">Cookies persist across restarts in your local Rhombus profile so you stay signed in to sites like YouTube and GitHub. Click <b>Clear All Cookies</b> above to sign out everywhere and wipe stored cookies.</div></div>"#;
    page_shell(
        "Cookies & Site Data",
        "Managed natively via WebView2 Cookie Manager",
        r#"<a class="btn btn-danger" href="rhombus://clear-cookies">Clear All Cookies</a>"#,
        body,
        palette,
        true,
    )
}

pub fn build_settings_html(
    settings: &Settings,
    palette: &Palette,
    warp_status: &WarpStatus,
    launch_warp_enabled: bool,
    warp_message: Option<&str>,
    update_state: &UpdateState,
) -> String {
    // 1. Search engine cards
    let engine_cards = SEARCH_ENGINES
        .iter()
        .map(|(_id, name, tpl)| {
            let is_active = settings.search_engine_url == *tpl;
            let cls = if is_active { "engine-card active" } else { "engine-card" };
            let mark = if is_active { "●" } else { "" };
            let encoded = url_encode_query(tpl);
            format!(
                r#"<a class="{cls}" href="rhombus://set-search?url={encoded}"><span>{name}</span><span>{mark}</span></a>"#,
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    let custom_val = escape_html(&settings.search_engine_url);

    // 2. Theme preset swatch grid
    let active_preset = ThemePreset::from_id(&settings.theme);
    let theme_cards = ThemePreset::ALL
        .iter()
        .map(|preset| {
            let p = Palette::for_preset(*preset);
            let is_active = *preset == active_preset;
            let cls = if is_active { "theme-card active" } else { "theme-card" };
            let bg = p.tab_strip_bg.to_css_hex();
            let card = p.toolbar_bg.to_css_hex();
            let accent = p.accent.to_css_hex();
            let shield = p.shield_active.to_css_hex();
            format!(
                r#"<a class="{cls}" href="rhombus://set-theme?name={id}">
  <div class="swatches">
    <span class="dot" style="background:{bg};"></span>
    <span class="dot" style="background:{card};"></span>
    <span class="dot" style="background:{accent};"></span>
    <span class="dot" style="background:{shield};"></span>
  </div>
  <div>
    <div style="font-size:13px;font-weight:600;">{name}</div>
    <div class="sub" style="font-size:11px;margin-top:2px;">{desc}</div>
  </div>
</a>"#,
                id = preset.id(),
                name = preset.display_name(),
                desc = preset.description(),
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    // 3. Cloudflare 1.1.1.1 / WARP browser-only section
    let badge_cls = if settings.warp_enabled && warp_status.connected && warp_status.proxy_listening {
        "badge on"
    } else {
        "badge"
    };
    let badge_text = if !warp_status.installed {
        "WARP CLI not found"
    } else if settings.warp_enabled && warp_status.connected && warp_status.proxy_listening {
        "Connected (Browser Only)"
    } else if settings.warp_enabled && warp_status.connected {
        "Proxy Port Offline"
    } else if settings.warp_enabled {
        "Enabled (Needs Connect)"
    } else {
        "Off"
    };

    let warp_controls = if warp_status.installed {
        let btn_label = if settings.warp_enabled {
            "Turn Off WARP"
        } else {
            "Turn On WARP (Browser Only)"
        };
        let btn_cls = if settings.warp_enabled {
            "btn btn-danger"
        } else {
            "btn btn-accent"
        };
        format!(
            r#"<div class="row">
  <a class="{btn_cls}" href="rhombus://toggle-warp">{btn_label}</a>
  <span class="sub" style="margin-top:0;">CLI status: <b>{}</b> • Local SOCKS5: <code>127.0.0.1:{WARP_PROXY_PORT}</code> • DoH: <code>1.1.1.1</code></span>
</div>"#,
            escape_html(&warp_status.status_text),
        )
    } else {
        r#"<div class="row">
  <a class="btn btn-accent" href="https://1.1.1.1/">Download Cloudflare WARP</a>
  <span class="sub" style="margin-top:0;">Install Cloudflare WARP to route Rhombus pages through 1.1.1.1 WARP proxy mode.</span>
</div>"#
            .to_string()
    };

    let restart_notice = if settings.warp_enabled != launch_warp_enabled {
        r#"<div class="notice">
  <span>Restart Rhombus so WebView2 applies the updated browser-only WARP routing.</span>
  <a class="btn btn-accent" href="rhombus://restart">Restart Rhombus</a>
</div>"#
            .to_string()
    } else {
        String::new()
    };

    let msg_notice = warp_message
        .map(|m| {
            format!(
                r#"<div class="notice"><span>{}</span></div>"#,
                escape_html(m)
            )
        })
        .unwrap_or_default();

    // 4. In-app updates section
    let (upd_badge_cls, upd_badge_text, upd_actions, upd_notes) = match update_state {
        UpdateState::Idle => (
            "badge",
            format!("v{CURRENT_VERSION}"),
            r#"<a class="btn" href="rhombus://check-update">Check for Updates</a>"#.to_string(),
            String::new(),
        ),
        UpdateState::Checking => (
            "badge",
            "Checking...".to_string(),
            r#"<span class="sub" style="margin-top:0;">Contacting GitHub Releases...</span>"#
                .to_string(),
            String::new(),
        ),
        UpdateState::UpToDate => (
            "badge on",
            "Up to date".to_string(),
            r#"<a class="btn" href="rhombus://check-update">Check Again</a>"#.to_string(),
            String::new(),
        ),
        UpdateState::Available(info) => {
            let notes = if info.release_notes.is_empty() {
                String::new()
            } else {
                format!(
                    r#"<div class="sub" style="margin-top:10px;white-space:pre-line;">{}</div>"#,
                    escape_html(&info.release_notes)
                )
            };
            let btn = if info.installer_url.is_some() {
                format!(
                    r#"<a class="btn btn-accent" href="rhombus://download-update">Download &amp; Update to {}</a>"#,
                    escape_html(&info.latest_version)
                )
            } else {
                r#"<span class="sub" style="margin-top:0;">Installer asset not yet published for this release.</span>"#
                    .to_string()
            };
            (
                "badge on",
                format!("Update available: {}", escape_html(&info.latest_version)),
                format!(
                    r#"{btn} <a class="btn" href="rhombus://check-update">Refresh</a>"#
                ),
                notes,
            )
        }
        UpdateState::Downloading(ver) => (
            "badge",
            format!("Downloading {ver}..."),
            r#"<span class="sub" style="margin-top:0;">Downloading Windows installer in background...</span>"#
                .to_string(),
            String::new(),
        ),
        UpdateState::ReadyToInstall { version, .. } => (
            "badge on",
            format!("Ready: {}", escape_html(version)),
            format!(
                r#"<a class="btn btn-accent" href="rhombus://install-update">Install {} &amp; Restart</a>"#,
                escape_html(version)
            ),
            String::new(),
        ),
        UpdateState::Error(err) => (
            "badge",
            "Error".to_string(),
            format!(
                r#"<a class="btn" href="rhombus://check-update">Retry</a> <span class="sub" style="margin-top:0;">{}</span>"#,
                escape_html(err)
            ),
            String::new(),
        ),
    };

    let body = format!(
        r#"<div class="section">
  <div class="section-head">
    <div>
      <h2>Search Engine</h2>
      <div class="sub">Used for omnibox searches and the New Tab search box.</div>
    </div>
  </div>
  <div class="engine-grid">{engine_cards}</div>
  <form class="custom-form" action="rhombus://set-search" method="get">
    <input class="field" type="text" name="url" value="{custom_val}" placeholder="Custom search URL with {{query}}" />
    <button class="btn" type="submit">Save</button>
  </form>
</div>

<div class="section">
  <div class="section-head">
    <div>
      <h2>Theme</h2>
      <div class="sub">Applies immediately to the tab bar, toolbar, and built-in pages.</div>
    </div>
  </div>
  <div class="theme-grid">{theme_cards}</div>
</div>

<div class="section">
  <div class="section-head">
    <div>
      <h2>Cloudflare 1.1.1.1 WARP (Browser Only)</h2>
      <div class="sub">Uses WARP's local SOCKS5 proxy mode with a built-in local-DNS shim strictly inside Rhombus. Other apps and Windows network settings are never modified.</div>
    </div>
    <span class="{badge_cls}">{badge_text}</span>
  </div>
  {warp_controls}
  {restart_notice}
  {msg_notice}
</div>

<div class="section">
  <div class="section-head">
    <div>
      <h2>Updates</h2>
      <div class="sub">Current version: <b>v{CURRENT_VERSION}</b> • Downloads and installs updates directly inside Rhombus.</div>
    </div>
    <span class="{upd_badge_cls}">{upd_badge_text}</span>
  </div>
  <div class="row">{upd_actions}</div>
  {upd_notes}
</div>"#,
    );

    page_shell(
        "Settings",
        "Customize search, appearance, and browser-only privacy",
        "",
        &body,
        palette,
        true,
    )
}
