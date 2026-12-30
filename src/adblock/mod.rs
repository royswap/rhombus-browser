//! Native Rust ad & tracker blocking engine powered by Brave's `adblock` crate.
//! Uses a serialized binary cache (`engine.dat`) for ultra-fast startup.

pub mod updater;

use adblock::Engine;
use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;
use std::collections::HashSet;
use std::fs;
use std::path::Path;

pub const DEFAULT_FILTERS: &str = include_str!("../../assets/default_filters.txt");
pub const CACHE_VERSION: &str = "v4-hardened";

/// Essential verification/auth domains that our ad blocker & cosmetic injector
/// must never interfere with (prevents broken human-check loops).
pub fn is_verification_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    const EXEMPT: &[&str] = &[
        "challenges.cloudflare.com",
        "/cdn-cgi/challenge-platform/",
        "/cdn-cgi/rum",
        "hcaptcha.com",
        "recaptcha.net",
        "google.com/recaptcha",
        "gstatic.com/recaptcha",
        "arkoselabs.com",
        "funcaptcha.com",
    ];
    EXEMPT.iter().any(|p| lower.contains(p))
}

/// Detects disposable/rotating ad-network popup URLs that haven't hit EasyList yet
/// (e.g., `https://wb.metringclastic.click/cx/7h7N8tbPOTsIllhAwidSMz...`).
pub fn is_suspicious_popup_url(url: &str, source_url: &str) -> bool {
    if is_verification_url(url) || is_verification_url(source_url) {
        return false;
    }
    let Some(dst_host) = crate::storage::extract_host(url) else {
        return false;
    };
    if let Some(src_host) = crate::storage::extract_host(source_url) {
        if dst_host == src_host {
            return false;
        }
    }
    let lower_host = dst_host.to_ascii_lowercase();
    const AUTH_HOSTS: &[&str] = &[
        "accounts.google.com",
        "appleid.apple.com",
        "login.microsoftonline.com",
        "github.com",
        "discord.com",
    ];
    if AUTH_HOSTS.iter().any(|ah| lower_host == *ah || lower_host.ends_with(&format!(".{ah}"))) {
        return false;
    }

    // 1. High-abuse rotating ad/popunder TLDs
    const AD_TLDS: &[&str] = &[
        ".click", ".cfd", ".sbs", ".cyou", ".icu", ".quest", ".rest", ".monster",
        ".buzz", ".lol", ".mom", ".top", ".bond", ".autos", ".makeup", ".beauty",
        ".hair", ".skin", ".homes", ".boats", ".yachts", ".lat", ".pics", ".bid",
        ".loan", ".gq", ".ml", ".ga", ".cf", ".tk", ".xyz", ".vip", ".bar",
        ".cam", ".club", ".fun", ".guru", ".live", ".online", ".pw", ".site",
        ".space", ".store", ".stream", ".surf", ".uno", ".website", ".work",
        ".world", ".zip", ".mov",
    ];
    if AD_TLDS.iter().any(|tld| lower_host.ends_with(tld)) {
        return true;
    }

    // 2. Common ad-network click-tracker / popunder URL markers
    let lower_url = url.to_ascii_lowercase();
    const POPUP_MARKERS: &[&str] = &[
        "/popunder", "/pop.php", "/pop?", "/adclick", "/click.php",
        "/aff_c?", "/aff_ad?", "/smartlink", "/directlink", "/redirect.php",
        "zoneid=", "clickid=", "click_id=", "subid=", "campaign_id=",
        "adserver", "popads", "propellerads", "exoclick", "trafficjunky",
        "juicyads", "hilltopads", "adsterra", "monetag", "onclickads",
    ];
    if POPUP_MARKERS.iter().any(|m| lower_url.contains(m)) {
        return true;
    }

    // 3. Opaque long random tracker path segments (e.g. /cx/<48+ random chars>)
    //    OR paired short uppercase affiliate/CPA redirect tokens (e.g. /92LRW6H/2CTPL/)
    if let Some(after_scheme) = url.split_once("://").map(|(_, r)| r) {
        if let Some((_, path_and_q)) = after_scheme.split_once('/') {
            let path = path_and_q.split(['?', '#']).next().unwrap_or("");
            let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
            if segs.iter().any(|seg| {
                seg.len() >= 48
                    && seg.bytes().any(|b| b.is_ascii_uppercase())
                    && seg.bytes().any(|b| b.is_ascii_lowercase())
                    && seg.bytes().any(|b| b.is_ascii_digit())
            }) {
                return true;
            }
            let is_cpa_token = |seg: &str| {
                (4..=12).contains(&seg.len())
                    && seg.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                    && seg.bytes().any(|b| b.is_ascii_uppercase())
                    && seg.bytes().any(|b| b.is_ascii_digit())
            };
            if segs.len() == 2 && is_cpa_token(segs[0]) && is_cpa_token(segs[1]) {
                return true;
            }
        }
    }

    false
}

/// Checks if a URL is likely a legitimate login/OAuth or verification popup.
pub fn is_auth_or_verification_popup(url: &str) -> bool {
    if is_verification_url(url) {
        return true;
    }
    let lower = url.to_ascii_lowercase();
    const AUTH_HOSTS: &[&str] = &[
        "accounts.google.com",
        "appleid.apple.com",
        "login.microsoftonline.com",
        "github.com",
        "discord.com",
    ];
    if let Some(host) = crate::storage::extract_host(url) {
        let h = host.to_ascii_lowercase();
        if AUTH_HOSTS.iter().any(|ah| h == *ah || h.ends_with(&format!(".{ah}"))) {
            return true;
        }
    }
    lower.contains("/oauth") || lower.contains("/login") || lower.contains("/signin")
}

/// Self-contained script injected via `AddScriptToExecuteOnDocumentCreated` so it
/// runs before page/iframe scripts. Neutralizes streaming-site clickjack overlays,
/// synthetic hidden `<a target="_blank">` clicks, and `window.open` popunders when
/// clicking a video player to pause/play.
pub const POPUNDER_GUARD_JS: &str = r#"(function(){
  try {
    if (window.__rhombusPopGuard) return;
    window.__rhombusPopGuard = true;

    const loc = (location.href || '').toLowerCase();
    const host = (location.hostname || '').toLowerCase();
    if (!loc.startsWith('http://') && !loc.startsWith('https://')) return;
    if (
      host.includes('challenges.cloudflare.com') ||
      host.includes('hcaptcha.com') ||
      host.includes('recaptcha.net') ||
      host.includes('arkoselabs.com') ||
      host.includes('funcaptcha.com') ||
      loc.includes('/cdn-cgi/challenge-platform/') ||
      loc.includes('/recaptcha')
    ) return;

    const notifyVideoClick = () => {
      try {
        if (window.chrome && window.chrome.webview && window.chrome.webview.postMessage) {
          window.chrome.webview.postMessage('rhombus:video_click');
        }
      } catch (_) {}
    };

    const AUTH_RE = /\/(oauth|login|signin|sign-in|auth|sso)(\/|\?|$)/i;
    const AUTH_HOSTS = ['accounts.google.com', 'appleid.apple.com', 'login.microsoftonline.com', 'github.com', 'discord.com'];

    const isCrossOrigin = (rawUrl) => {
      try {
        const u = new URL(rawUrl, location.href);
        if (u.protocol !== 'http:' && u.protocol !== 'https:') return false;
        return u.hostname.toLowerCase() !== host;
      } catch (_) {
        return false;
      }
    };

    const isAllowedPopupUrl = (rawUrl) => {
      try {
        const u = new URL(rawUrl, location.href);
        const h = u.hostname.toLowerCase();
        if (h === host) return true;
        if (AUTH_HOSTS.some((ah) => h === ah || h.endsWith('.' + ah))) return true;
        if (AUTH_RE.test(u.pathname)) return true;
        if (h.includes('challenges.cloudflare.com') || h.includes('hcaptcha.com') || h.includes('recaptcha.net')) return true;
        return false;
      } catch (_) {
        return false;
      }
    };

    const isTransparentOverlay = (el, overVideo) => {
      if (!el || el.nodeType !== 1) return false;
      const tag = el.tagName;
      if (tag === 'VIDEO' || tag === 'AUDIO' || tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || tag === 'BUTTON') return false;
      if (el.closest && el.closest('button, [role="button"], input, select, textarea, .ytp-chrome-bottom, .vjs-control-bar, .plyr__controls')) return false;
      let st;
      try { st = getComputedStyle(el); } catch (_) { return false; }
      if (st.position !== 'fixed' && st.position !== 'absolute') return false;
      const opacity = parseFloat(st.opacity);
      const bg = st.backgroundColor || '';
      const transparentBg = !bg || bg === 'transparent' || bg === 'rgba(0, 0, 0, 0)' || /rgba\([^)]*,\s*0?\.0[0-9]*\)/.test(bg);
      const invisible = (opacity < 0.08) || (transparentBg && (!el.innerText || el.innerText.trim().length === 0));
      if (!invisible) return false;
      // If directly covering a <video>, neutralize regardless of overlay size!
      if (overVideo) return true;
      const z = parseInt(st.zIndex, 10) || 0;
      const rect = el.getBoundingClientRect();
      const vw = window.innerWidth || document.documentElement.clientWidth || 1;
      const vh = window.innerHeight || document.documentElement.clientHeight || 1;
      const coversLarge = rect.width >= vw * 0.45 && rect.height >= vh * 0.45;
      return coversLarge && (z >= 10 || tag === 'A' || tag === 'DIV' || tag === 'IFRAME');
    };

    const hasVideoUnderPoint = (x, y) => {
      try {
        const stack = document.elementsFromPoint ? document.elementsFromPoint(x, y) : [];
        return stack.some((e) => e && (e.tagName === 'VIDEO' || e.tagName === 'IFRAME'));
      } catch (_) {
        return false;
      }
    };

    let lastClickTime = 0;
    let lastClickWasVideoOrOverlay = false;
    let lastClickOnRealAnchor = false;

    const recordClick = (e) => {
      const t = e.target;
      lastClickTime = performance.now();
      const overVideo = hasVideoUnderPoint(e.clientX, e.clientY);
      const isVideo = t && (t.tagName === 'VIDEO' || (t.closest && t.closest('video, .jwplayer, .video-js, .plyr, [data-player]')));
      const overlay = isTransparentOverlay(t, overVideo);
      const anchor = t && t.closest ? t.closest('a[href]') : null;
      lastClickOnRealAnchor = !!(anchor && !overlay && !overVideo && anchor.getBoundingClientRect().width > 0 && anchor.getBoundingClientRect().height > 0);
      lastClickWasVideoOrOverlay = !!(isVideo || overlay || overVideo);

      if (lastClickWasVideoOrOverlay) {
        notifyVideoClick();
      }

      if (overlay && (overVideo || t.tagName === 'A' || t.tagName === 'DIV')) {
        e.preventDefault();
        e.stopImmediatePropagation();
        try { t.style.setProperty('pointer-events', 'none', 'important'); } catch (_) {}
      }
    };

    document.addEventListener('pointerdown', recordClick, true);
    document.addEventListener('mousedown', recordClick, true);
    document.addEventListener('click', recordClick, true);

    // Block synthetic offscreen/hidden <a target="_blank"> clicks used by popunders.
    const origAnchorClick = HTMLAnchorElement.prototype.click;
    HTMLAnchorElement.prototype.click = function () {
      try {
        const href = this.href || '';
        const target = (this.target || '').toLowerCase();
        if (href && isCrossOrigin(href) && !isAllowedPopupUrl(href)) {
          const st = getComputedStyle(this);
          const rect = this.getBoundingClientRect();
          const hidden = !this.isConnected ||
            st.display === 'none' ||
            st.visibility === 'hidden' ||
            parseFloat(st.opacity) < 0.08 ||
            rect.width === 0 ||
            rect.height === 0;
          if (hidden || (target === '_blank' && lastClickWasVideoOrOverlay)) {
            return undefined;
          }
        }
      } catch (_) {}
      return origAnchorClick.apply(this, arguments);
    };

    // Inject lightweight baseline cosmetic CSS to hide stubborn in-page ad slots
    // immediately before layout (even before EasyList finishes loading).
    try {
      const styleId = '__rhombus_base_adhide';
      if (!document.getElementById(styleId)) {
        const st = document.createElement('style');
        st.id = styleId;
        st.textContent = [
          'ins.adsbygoogle',
          '[id^="google_ads_iframe_"]',
          '[id^="div-gpt-ad"]',
          '[data-ad-slot]',
          '[data-ad-client]',
          'iframe[src*="doubleclick.net"]',
          'iframe[src*="googlesyndication.com"]',
          'iframe[src*="adnxs.com"]',
          'iframe[src*="exoclick.com"]',
          'iframe[src*="popads.net"]',
          'iframe[src*="propellerads.com"]',
          'iframe[src*="trafficjunky"]',
          'iframe[src*="juicyads"]',
          'iframe[src*="adsterra"]',
          'iframe[src*="monetag"]',
          '.ad-container-fixed',
          '.floating-ad',
          '.sticky-ad',
          '.popunder-overlay'
        ].join(',') + '{display:none!important;visibility:hidden!important;pointer-events:none!important;}';
        (document.head || document.documentElement).appendChild(st);
      }
    } catch (_) {}

    // Guard window.open against cross-origin popunders AND blank-tab redirects
    // (window.open('', '_blank') followed by win.location = 'https://ad...').
    const origOpen = window.open;
    const dummyWin = { closed: true, focus() {}, blur() {}, close() {}, postMessage() {}, location: { href: '', replace() {}, assign() {} } };
    window.open = function (url, target, features) {
      try {
        const u = url ? String(url).trim() : '';
        const sinceClick = performance.now() - lastClickTime;
        const isBlank = !u || u === 'about:blank';
        if (isBlank && (lastClickWasVideoOrOverlay || !lastClickOnRealAnchor || sinceClick > 1500)) {
          return dummyWin;
        }
        if (u && isCrossOrigin(u) && !isAllowedPopupUrl(u)) {
          if (lastClickWasVideoOrOverlay || !lastClickOnRealAnchor || sinceClick > 1500) {
            return dummyWin;
          }
        }
      } catch (_) {}
      return origOpen.apply(this, arguments);
    };
  } catch (_) {}
})();"#;

pub struct ShieldEngine {
    engine: Engine,
    pub enabled: bool,
    pub allowlist: HashSet<String>,
    pub total_blocked: u64,
}

impl ShieldEngine {
    /// Loads the compiled filter engine from `cache_path` if version matches,
    /// otherwise compiles the bundled rules and writes the binary cache.
    pub fn load_or_init(cache_path: &Path, enabled: bool, allowlist: HashSet<String>) -> Self {
        let ver_path = cache_path.with_extension("ver");
        let version_ok = fs::read_to_string(&ver_path)
            .map(|v| v.trim() == CACHE_VERSION)
            .unwrap_or(false);

        let engine = if version_ok {
            if let Ok(bytes) = fs::read(cache_path) {
                let mut eng = Engine::default();
                if eng.deserialize(&bytes).is_ok() {
                    eng
                } else {
                    Self::compile_and_cache(DEFAULT_FILTERS, cache_path, &ver_path)
                }
            } else {
                Self::compile_and_cache(DEFAULT_FILTERS, cache_path, &ver_path)
            }
        } else {
            Self::compile_and_cache(DEFAULT_FILTERS, cache_path, &ver_path)
        };

        Self {
            engine,
            enabled,
            allowlist,
            total_blocked: 0,
        }
    }

    pub fn from_filter_text(rules: &str) -> Self {
        let mut set = FilterSet::new(false);
        set.add_filter_list(rules.to_string(), ParseOptions::default());
        Self {
            engine: Engine::new_with_filter_set(set),
            enabled: true,
            allowlist: HashSet::new(),
            total_blocked: 0,
        }
    }

    pub fn compile_engine(rules: &str) -> Engine {
        let mut set = FilterSet::new(false);
        set.add_filter_list(rules.to_string(), ParseOptions::default());
        Engine::new_with_filter_set(set)
    }

    pub fn swap_engine(&mut self, new_engine: Engine) {
        self.engine = new_engine;
    }

    pub fn reload_from_cache(&mut self, cache_path: &Path) {
        if let Ok(bytes) = fs::read(cache_path) {
            let mut eng = Engine::default();
            if eng.deserialize(&bytes).is_ok() {
                self.engine = eng;
            }
        }
    }

    fn compile_and_cache(rules: &str, cache_path: &Path, ver_path: &Path) -> Engine {
        let engine = Self::compile_engine(rules);
        let bytes = engine.serialize();
        if let Some(parent) = cache_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(cache_path, bytes);
        let _ = fs::write(ver_path, CACHE_VERSION);
        engine
    }

    /// Returns true if the given top-level host is currently paused/allowlisted.
    pub fn is_site_paused(&self, host: &str) -> bool {
        let lower = host.to_ascii_lowercase();
        self.allowlist.contains(&lower)
    }

    /// Toggles ad blocking for a specific host. Returns the new paused state.
    pub fn toggle_site(&mut self, host: &str) -> bool {
        let lower = host.to_ascii_lowercase();
        if self.allowlist.remove(&lower) {
            false
        } else {
            self.allowlist.insert(lower);
            true
        }
    }

    /// Checks whether a network request should be blocked.
    pub fn should_block(
        &mut self,
        request_url: &str,
        source_url: &str,
        request_type: &str,
    ) -> bool {
        if !self.enabled {
            return false;
        }
        // Never block legitimate verification/challenge widgets so checks don't loop.
        if is_verification_url(request_url) || is_verification_url(source_url) {
            return false;
        }
        if let Some(host) = crate::storage::extract_host(source_url) {
            if self.is_site_paused(&host) {
                return false;
            }
        }
        let Ok(req) = Request::new(request_url, source_url, request_type, "GET") else {
            return false;
        };
        let result = self.engine.check_network_request(&req);
        if result.filter.is_some() && result.exception.is_none() {
            self.total_blocked += 1;
            true
        } else {
            false
        }
    }

    /// Returns cosmetic CSS hiding rules to inject cleanly before page layout.
    pub fn cosmetic_hide_css(&self, page_url: &str) -> Option<String> {
        if !self.enabled || is_verification_url(page_url) {
            return None;
        }
        if let Some(host) = crate::storage::extract_host(page_url) {
            if self.is_site_paused(&host) {
                return None;
            }
        }
        let res = self.engine.url_cosmetic_resources(page_url);
        if res.hide_selectors.is_empty() {
            return None;
        }
        let selectors: Vec<&str> = res.hide_selectors.iter().map(|s| s.as_str()).collect();
        Some(format!("{} {{ display: none !important; }}", selectors.join(", ")))
    }
}

/// Returns the lightweight inline HTML start page (zero network, instant load).
pub fn build_newtab_html(palette: &crate::theme::Palette, incognito: bool) -> String {
    let bg = palette.tab_strip_bg.to_css_hex();
    let fg = palette.text_primary.to_css_hex();
    let muted = palette.text_muted.to_css_hex();
    let card = palette.toolbar_bg.to_css_hex();
    let border = palette.omnibox_border.to_css_hex();
    let accent = if incognito {
        "#a855f7".to_string()
    } else {
        palette.accent.to_css_hex()
    };
    let shield = palette.shield_active.to_css_hex();
    let title_text = if incognito { "Rhombus Incognito" } else { "Rhombus" };
    let hint_html = if incognito {
        r#"Incognito mode &bull; History, cookies &amp; site data are not saved &bull; Ad Shield active"#
    } else {
        r#"<a href="rhombus://bookmarks" style="color:inherit;text-decoration:none;">Bookmarks</a> &bull;
      <a href="rhombus://history" style="color:inherit;text-decoration:none;">History</a> &bull;
      <a href="rhombus://downloads" style="color:inherit;text-decoration:none;">Downloads</a> &bull;
      <a href="rhombus://cookies" style="color:inherit;text-decoration:none;">Cookies</a> &bull;
      <a href="rhombus://settings" style="color:inherit;text-decoration:none;">Settings</a> &bull;
      <a href="rhombus://incognito" style="color:inherit;text-decoration:none;">Incognito</a> &bull;
      Ad Shield active"#
    };
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width,initial-scale=1" />
<title>New Tab</title>
<style>
  * {{ box-sizing: border-box; margin: 0; padding: 0; }}
  html, body {{
    height: 100%;
    background: {bg};
    color: {fg};
    font-family: "Segoe UI Variable", "Segoe UI", system-ui, sans-serif;
    display: flex;
    align-items: center;
    justify-content: center;
    overflow: hidden;
  }}
  .wrap {{
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 24px;
    width: min(560px, 90vw);
    animation: fadeIn 0.25s cubic-bezier(0.22, 1, 0.36, 1);
  }}
  @keyframes fadeIn {{
    from {{ opacity: 0; transform: translateY(8px); }}
    to {{ opacity: 1; transform: translateY(0); }}
  }}
  .brand {{
    display: flex;
    align-items: center;
    gap: 14px;
  }}
  .logo {{
    width: 34px;
    height: 34px;
    background: linear-gradient(135deg, {accent}, {shield});
    transform: rotate(45deg);
    border-radius: 7px;
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.18);
  }}
  h1 {{
    font-size: 30px;
    font-weight: 600;
    letter-spacing: -0.02em;
  }}
  form {{
    width: 100%;
  }}
  input {{
    width: 100%;
    padding: 14px 20px;
    border-radius: 999px;
    border: 1px solid {border};
    background: {card};
    color: {fg};
    font-size: 15px;
    outline: none;
    transition: border-color 0.18s ease, box-shadow 0.18s ease;
  }}
  input:focus {{
    border-color: {accent};
    box-shadow: 0 0 0 3px color-mix(in srgb, {accent} 22%, transparent);
  }}
  .hint {{
    font-size: 12px;
    color: {muted};
    letter-spacing: 0.01em;
  }}
  .links {{
    display: flex;
    gap: 10px;
    flex-wrap: wrap;
    justify-content: center;
  }}
  .links a {{
    text-decoration: none;
    color: {fg};
    background: {card};
    border: 1px solid {border};
    padding: 8px 16px;
    border-radius: 999px;
    font-size: 13px;
    transition: transform 0.16s ease, border-color 0.16s ease;
  }}
  .links a:hover {{
    transform: translateY(-1px);
    border-color: {accent};
  }}
</style>
</head>
<body>
  <div class="wrap">
    <div class="brand">
      <div class="logo"></div>
      <h1>{title_text}</h1>
    </div>
    <form action="rhombus://search" method="get">
      <input type="search" name="q" placeholder="Search the web privately..." />
    </form>
    <div class="links">
      <a href="https://github.com">GitHub</a>
      <a href="https://news.ycombinator.com">Hacker News</a>
      <a href="https://www.wikipedia.org">Wikipedia</a>
      <a href="https://www.youtube.com">YouTube</a>
    </div>
    <div class="hint">
      {hint_html}
    </div>
  </div>
</body>
</html>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_known_ads_and_allows_normal_sites() {
        let mut shield = ShieldEngine::from_filter_text(DEFAULT_FILTERS);
        assert!(shield.should_block(
            "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
            "https://example.com/",
            "script"
        ));
        assert!(!shield.should_block(
            "https://www.rust-lang.org/static/images/rust-logo-blk.svg",
            "https://www.rust-lang.org/",
            "image"
        ));
        assert_eq!(shield.total_blocked, 1);
    }

    #[test]
    fn allowlist_pauses_site() {
        let mut shield = ShieldEngine::from_filter_text(DEFAULT_FILTERS);
        assert!(shield.toggle_site("Example.com"));
        assert!(!shield.should_block(
            "https://doubleclick.net/ad.js",
            "https://example.com/article",
            "script"
        ));
        assert!(!shield.toggle_site("example.com"));
        assert!(shield.should_block(
            "https://doubleclick.net/ad.js",
            "https://example.com/article",
            "script"
        ));
    }

    #[test]
    fn never_blocks_verification_widgets() {
        let mut shield = ShieldEngine::from_filter_text(DEFAULT_FILTERS);
        assert!(!shield.should_block(
            "https://challenges.cloudflare.com/turnstile/v0/api.js",
            "https://example.com/",
            "script"
        ));
        assert!(!shield.should_block(
            "https://example.com/cdn-cgi/challenge-platform/scripts/jsd/main.js",
            "https://example.com/",
            "script"
        ));
        assert!(shield.cosmetic_hide_css("https://challenges.cloudflare.com/").is_none());
    }

    #[test]
    fn detects_suspicious_popup_urls() {
        assert!(is_suspicious_popup_url(
            "https://wb.metringclastic.click/cx/7h7N8tbPOTsIllhAwidSMzRH0YgzTXf7eYDijDpR5WdOQZGO4r3t0Erd4CKrHWj5",
            "https://ramoflix.example/watch"
        ));
        assert!(is_suspicious_popup_url(
            "https://www.ourdreamersai13.com/92LRW6H/2CTPL/",
            "https://example.org/"
        ));
        assert!(!is_suspicious_popup_url(
            "https://accounts.google.com/o/oauth2/auth",
            "https://ramoflix.example/watch"
        ));
        assert!(!is_suspicious_popup_url(
            "https://github.com/royswap/rhombus-browser",
            "https://ramoflix.example/watch"
        ));
    }

    #[test]
    fn binary_cache_roundtrip() {
        let tmp = std::env::temp_dir().join("rhombus_test_engine.dat");
        let _ = fs::remove_file(&tmp);
        {
            let mut s = ShieldEngine::load_or_init(&tmp, true, HashSet::new());
            assert!(s.should_block("https://doubleclick.net/ad.js", "https://example.com/", "script"));
        }
        assert!(tmp.exists());
        {
            let mut s2 = ShieldEngine::load_or_init(&tmp, true, HashSet::new());
            assert!(s2.should_block("https://doubleclick.net/ad.js", "https://example.com/", "script"));
        }
        let _ = fs::remove_file(&tmp);
    }
}
