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
pub const CACHE_VERSION: &str = "v3-full";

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
pub fn build_newtab_html(palette: &crate::theme::Palette) -> String {
    let bg = palette.tab_strip_bg.to_css_hex();
    let fg = palette.text_primary.to_css_hex();
    let muted = palette.text_muted.to_css_hex();
    let card = palette.toolbar_bg.to_css_hex();
    let border = palette.omnibox_border.to_css_hex();
    let accent = palette.accent.to_css_hex();
    let shield = palette.shield_active.to_css_hex();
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
      <h1>Rhombus</h1>
    </div>
    <form action="rhombus://search" method="get">
      <input type="search" name="q" placeholder="Search the web privately..." autofocus />
    </form>
    <div class="links">
      <a href="https://github.com">GitHub</a>
      <a href="https://news.ycombinator.com">Hacker News</a>
      <a href="https://www.wikipedia.org">Wikipedia</a>
      <a href="https://www.youtube.com">YouTube</a>
    </div>
    <div class="hint">
      <a href="rhombus://bookmarks" style="color:inherit;text-decoration:none;">Bookmarks</a> &bull;
      <a href="rhombus://history" style="color:inherit;text-decoration:none;">History</a> &bull;
      <a href="rhombus://cookies" style="color:inherit;text-decoration:none;">Cookies</a> &bull;
      <a href="rhombus://settings" style="color:inherit;text-decoration:none;">Settings</a> &bull;
      Ad Shield active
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
