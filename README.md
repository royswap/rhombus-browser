# Rhombus Browser

A fast, lightweight, GPU-accelerated Windows browser written in **Rust** with a built-in ad & tracker blocker powered by Brave's `adblock-rust`.

## Highlights

- **Tiny & Fast** — ~3 MB native release executable with instant cold startup and binary-cached adblock rules (`engine.dat`).
- **Built-in Ad & Tracker Shield** — Blocks ads and trackers at the network request layer before they download or execute, plus cosmetic CSS hiding and a one-click per-site pause toggle (`◆ N`).
- **Low RAM Usage** — Single shared WebView2 runtime, capped renderer processes (`--renderer-process-limit=2`), disabled site-isolation bloat, immediate `LowMemory` target on tab switch, automatic `TrySuspend` and tab discarding (audio-playing tabs are exempted).
- **🥔 Potato PC Mode** — One-click toggle for low-end / 4 GB RAM machines: disables chrome animations, immediately discards inactive background tabs, trims working set, and uses ultra-aggressive sleep timers (`5s / 20s / 90s`).
- **Fresh Session Every Launch** — Always boots with a single clean New Tab while preserving your settings, bookmarks, history, and cookies.
- **Native Windows 11 Aesthetic** — Frameless Direct2D/DirectWrite chrome, subtle Windows 11 rounded corners, automatic System Dark/Light theme switching, and hover tooltips.

## Download

Download the latest Windows installer (`Rhombus-Setup-x.y.z.exe`) or portable zip from the **[Releases](../../releases)** page.

> **Requirement:** Windows 10/11 (64-bit) with the Microsoft Edge WebView2 Runtime (pre-installed on modern Windows 10/11).

## Built-in Pages & Shortcuts

| Shortcut / URL | Action |
| --- | --- |
| `Ctrl+T` | New tab |
| `Ctrl+W` / Middle-click | Close tab |
| `Ctrl+L` | Focus address bar |
| `Ctrl+R` / `F5` | Reload page |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / previous tab |
| `Ctrl+1` .. `Ctrl+9` | Switch to tab |
| `Alt+Left` / `Alt+Right` | Back / Forward |
| `Ctrl+D` | Toggle bookmark |
| `Ctrl+Shift+B` / `rhombus://bookmarks` | View bookmarks |
| `Ctrl+H` / `rhombus://history` | View & search history |
| `rhombus://cookies` | Manage / clear cookies |

## Build From Source

```powershell
cargo test
cargo build --release
.\target\release\rhombus.exe
```

`build.rs` automatically copies `WebView2Loader.dll` next to `rhombus.exe`.

## Publishing a Release

Tagging a commit triggers the GitHub Actions workflow in `.github/workflows/release.yml`, which tests, builds, packages the Inno Setup installer and portable zip, and publishes them to GitHub Releases:

```powershell
git tag v0.1.0
git push origin v0.1.0
```
