//! Built-in inline HTML pages for Rhombus (`bookmarks`, `history`, `cookies`).
//! Zero network, zero background processes, instant render, matches system Dark/Light theme.

use crate::storage::{Bookmark, HistoryEntry};

fn theme_vars(is_dark: bool) -> (&'static str, &'static str, &'static str, &'static str, &'static str, &'static str) {
    if is_dark {
        ("#181A1F", "#ECEFF4", "#8D96AA", "#23262E", "#313644", "#5B9BFF")
    } else {
        ("#F3F6FA", "#181B22", "#5F6B80", "#FFFFFF", "#D8E0EC", "#2563EB")
    }
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn page_shell(title: &str, subtitle: &str, action_html: &str, body_html: &str, is_dark: bool) -> String {
    let (bg, fg, muted, card, border, accent) = theme_vars(is_dark);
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
  .container {{ max-width: 780px; margin: 0 auto; }}
  header {{
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    margin-bottom: 24px;
  }}
  h1 {{ font-size: 24px; font-weight: 600; letter-spacing: -0.02em; }}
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
    transition: border-color 0.16s ease;
  }}
  .btn:hover {{ border-color: {accent}; }}
  .btn-danger:hover {{ border-color: #ef4444; color: #ef4444; }}
  .nav {{ display: flex; gap: 8px; margin-bottom: 18px; flex-wrap: wrap; }}
  .list {{
    background: {card};
    border: 1px solid {border};
    border-radius: 14px;
    overflow: hidden;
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
  input.filter {{
    width: 100%;
    padding: 10px 16px;
    border-radius: 999px;
    border: 1px solid {border};
    background: {card};
    color: {fg};
    font-size: 14px;
    margin-bottom: 16px;
    outline: none;
  }}
  input.filter:focus {{ border-color: {accent}; }}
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
    <div class="nav">
      <a class="btn" href="rhombus://newtab">New Tab</a>
      <a class="btn" href="rhombus://bookmarks">Bookmarks</a>
      <a class="btn" href="rhombus://history">History</a>
      <a class="btn" href="rhombus://cookies">Cookies</a>
    </div>
    {body_html}
  </div>
</body>
</html>"#
    )
}

pub fn build_bookmarks_html(bookmarks: &[Bookmark], is_dark: bool) -> String {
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
        is_dark,
    )
}

pub fn build_history_html(history: &[HistoryEntry], is_dark: bool) -> String {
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
    let (bg, fg, _muted, card, border, _accent) = theme_vars(is_dark);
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
</div>"#
    );
    let body = format!(
        r#"<input class="filter" type="search" placeholder="Filter history..." oninput="const q=this.value.toLowerCase();document.querySelectorAll('.list .item').forEach(el=>el.style.display=el.dataset.search.includes(q)?'flex':'none');" />
<div class="list">{items}</div>"#
    );
    page_shell(
        "History",
        &format!("{} recent visit(s) • Fresh tab session on every launch", history.len()),
        &action_html,
        &body,
        is_dark,
    )
}

pub fn build_cookies_html(is_dark: bool) -> String {
    let body = r#"<div class="list"><div class="empty">Cookies persist across restarts in your local Rhombus profile so you stay signed in to sites like YouTube and GitHub. Click <b>Clear All Cookies</b> above to sign out everywhere and wipe stored cookies.</div></div>"#;
    page_shell(
        "Cookies & Site Data",
        "Managed natively via WebView2 Cookie Manager",
        r#"<a class="btn btn-danger" href="rhombus://clear-cookies">Clear All Cookies</a>"#,
        body,
        is_dark,
    )
}
