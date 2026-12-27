//! Automatically copies `WebView2Loader.dll` from `webview2-com-sys`'s build output
//! next to the compiled `rhombus.exe` so the binary launches cleanly.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let arch_dir = match target_arch.as_str() {
        "x86_64" => "x64",
        "x86" => "x86",
        "aarch64" => "arm64",
        _ => return,
    };

    let Ok(out_dir) = env::var("OUT_DIR") else {
        return;
    };
    let out_path = PathBuf::from(out_dir);
    // OUT_DIR is target/<profile>/build/rhombus/<hash>/out
    let Some(profile_dir) = out_path.ancestors().nth(3) else {
        return;
    };
    let build_dir = profile_dir.join("build");
    if let Some(dll_src) = find_webview2_loader(&build_dir, arch_dir) {
        let dll_dst = profile_dir.join("WebView2Loader.dll");
        if !dll_dst.exists() {
            let _ = fs::copy(dll_src, dll_dst);
        }
    }
}

fn find_webview2_loader(build_dir: &Path, arch_dir: &str) -> Option<PathBuf> {
    // Support both Cargo layouts: build/webview2-com-sys/<hash>/out/<arch> and build/webview2-com-sys-<hash>/out/<arch>
    let entries = fs::read_dir(build_dir).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with("webview2-com-sys") {
            continue;
        }
        let direct = entry.path().join("out").join(arch_dir).join("WebView2Loader.dll");
        if direct.is_file() {
            return Some(direct);
        }
        if let Ok(sub_entries) = fs::read_dir(entry.path()) {
            for sub in sub_entries.flatten() {
                let nested = sub.path().join("out").join(arch_dir).join("WebView2Loader.dll");
                if nested.is_file() {
                    return Some(nested);
                }
            }
        }
    }
    None
}
