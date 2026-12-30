//! Shared WebView2 environment and tab creation/event wiring.

pub mod tab;

use crate::adblock::{ShieldEngine, build_newtab_html};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, RwLock};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_COLOR, COREWEBVIEW2_DOWNLOAD_STATE, COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED,
    COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS, COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED,
    COREWEBVIEW2_PERMISSION_KIND, COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS,
    COREWEBVIEW2_PERMISSION_STATE_DENY, COREWEBVIEW2_WEB_RESOURCE_CONTEXT,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST,
    CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2Controller,
    ICoreWebView2Controller2, ICoreWebView2DownloadOperation,
    ICoreWebView2DownloadStartingEventArgs, ICoreWebView2Environment,
    ICoreWebView2EnvironmentOptions, ICoreWebView2NavigationCompletedEventArgs,
    ICoreWebView2NavigationStartingEventArgs, ICoreWebView2NewWindowRequestedEventArgs,
    ICoreWebView2PermissionRequestedEventArgs, ICoreWebView2WebResourceRequestedEventArgs,
    ICoreWebView2_22, ICoreWebView2_4,
};
use webview2_com::{
    ContainsFullScreenElementChangedEventHandler, CoreWebView2EnvironmentOptions,
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    DocumentTitleChangedEventHandler, BytesReceivedChangedEventHandler,
    StateChangedEventHandler, DownloadStartingEventHandler,
    HistoryChangedEventHandler, NavigationCompletedEventHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, PermissionRequestedEventHandler, SourceChangedEventHandler,
    WebMessageReceivedEventHandler, WebResourceRequestedEventHandler,
};
use windows::Win32::Foundation::{HWND, RECT};
use windows::core::{HSTRING, Interface, PWSTR};

/// Custom WM_APP messages posted from WebView2 callbacks back to the main window.
pub const WM_RHOMBUS_TAB_UPDATED: u32 = 0x8001;
pub const WM_RHOMBUS_AD_BLOCKED: u32 = 0x8002;
pub const WM_RHOMBUS_ENV_READY: u32 = 0x8003;
pub const WM_RHOMBUS_NEW_TAB_REQUEST: u32 = 0x8004;
pub const WM_RHOMBUS_INTERNAL_NAV: u32 = 0x8005;
pub const WM_RHOMBUS_FULLSCREEN: u32 = 0x8008;
pub const WM_RHOMBUS_DOWNLOAD_UPDATED: u32 = 0x8009;

/// Balanced, low-RAM & low-GPU Chromium launch flags for WebView2.
/// Keeps standard site isolation / browser characteristics intact so verification checks work cleanly.
pub const BROWSER_ARGS: &str = "\
--process-per-site \
--renderer-process-limit=3 \
--disk-cache-size=67108864 \
--media-cache-size=33554432 \
--js-flags=--optimize-for-size \
--disable-background-networking \
--disable-breakpad \
--disable-component-update \
--disable-default-apps \
--disable-domain-reliability \
--disable-extensions \
--disable-plugins-discovery \
--disable-sync \
--metrics-recording-only \
--disable-features=msEdgeSidebar,msEdgeShopping,msEdgeCollections,Translate,MediaRouter,OptimizationHints";

#[derive(Default)]
pub struct PendingEvents {
    pub env: Option<ICoreWebView2Environment>,
    pub new_tab_urls: Vec<String>,
    pub internal_navs: Vec<(u64, String)>,
    pub created_tabs: Vec<(u64, ICoreWebView2Controller, ICoreWebView2)>,
    pub download_updates: Vec<crate::storage::DownloadEntry>,
}

/// Initializes the single shared `CoreWebView2Environment` asynchronously.
pub fn init_environment(
    hwnd: HWND,
    user_data_dir: &Path,
    potato_mode: bool,
    warp_shim_port: Option<u16>,
    pending: Rc<RefCell<PendingEvents>>,
) {
    let options: ICoreWebView2EnvironmentOptions = {
        let opts = CoreWebView2EnvironmentOptions::default();
        let mut args = BROWSER_ARGS.to_string();
        if potato_mode {
            args.push_str(" --disable-gpu-compositing");
        }
        if let Some(port) = warp_shim_port {
            args.push(' ');
            args.push_str(&crate::warp::browser_args_for_shim_port(port));
        }
        unsafe {
            let _ = opts.set_additional_browser_arguments(args);
        }
        opts.into()
    };

    let data_dir_h = HSTRING::from(user_data_dir.to_string_lossy().as_ref());
    let hwnd_val = hwnd.0 as isize;
    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |res, env_opt| {
            if res.is_ok() {
                if let Some(env) = env_opt {
                    pending.borrow_mut().env = Some(env);
                    unsafe {
                        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                            Some(HWND(hwnd_val as *mut _)),
                            WM_RHOMBUS_ENV_READY,
                            windows::Win32::Foundation::WPARAM(0),
                            windows::Win32::Foundation::LPARAM(0),
                        );
                    }
                }
            }
            Ok(())
        },
    ));

    unsafe {
        let _ = CreateCoreWebView2EnvironmentWithOptions(
            None,
            &data_dir_h,
            &options,
            &handler,
        );
    }
}

/// Sets the WebView2 controller's default background color so new tabs and
/// page transitions match the active theme instead of flashing white.
pub fn set_controller_bg_color(ctrl: &ICoreWebView2Controller, bg: crate::theme::Rgba) {
    if let Ok(ctrl2) = ctrl.cast::<ICoreWebView2Controller2>() {
        let color = COREWEBVIEW2_COLOR {
            A: 255,
            R: (bg.r.clamp(0.0, 1.0) * 255.0).round() as u8,
            G: (bg.g.clamp(0.0, 1.0) * 255.0).round() as u8,
            B: (bg.b.clamp(0.0, 1.0) * 255.0).round() as u8,
        };
        unsafe {
            let _ = ctrl2.SetDefaultBackgroundColor(color);
        }
    }
}

/// Requests creation of a WebView2 controller for a specific tab ID.
pub fn create_tab_controller(
    env: &ICoreWebView2Environment,
    hwnd: HWND,
    tab_id: u64,
    bg_color: crate::theme::Rgba,
    pending: Rc<RefCell<PendingEvents>>,
) {
    let hwnd_val = hwnd.0 as isize;
    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
        move |res, ctrl_opt| {
            if res.is_ok() {
                if let Some(ctrl) = ctrl_opt {
                    // Hide and paint with theme background immediately so WebView2
                    // never flashes a white surface before bounds & HTML are set.
                    unsafe {
                        let _ = ctrl.SetIsVisible(false);
                    }
                    set_controller_bg_color(&ctrl, bg_color);
                    if let Ok(wv) = unsafe { ctrl.CoreWebView2() } {
                        pending.borrow_mut().created_tabs.push((tab_id, ctrl, wv));
                        unsafe {
                            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                                Some(HWND(hwnd_val as *mut _)),
                                WM_RHOMBUS_TAB_UPDATED,
                                windows::Win32::Foundation::WPARAM(tab_id as usize),
                                windows::Win32::Foundation::LPARAM(0),
                            );
                        }
                    }
                }
            }
            Ok(())
        },
    ));

    unsafe {
        let _ = env.CreateCoreWebView2Controller(hwnd, &handler);
    }
}

/// Shared callback payload updated by WebView2 COM event handlers.
pub struct TabEventSink {
    pub hwnd: HWND,
    pub tab_id: u64,
    pub shield: Arc<RwLock<ShieldEngine>>,
    pub pending: Rc<RefCell<PendingEvents>>,
    pub env: ICoreWebView2Environment,
    pub title: Rc<RefCell<Option<String>>>,
    pub url: Rc<RefCell<Option<String>>>,
    pub loading: Rc<RefCell<Option<bool>>>,
    pub nav_state: Rc<RefCell<Option<(bool, bool)>>>,
    pub blocked_delta: Rc<RefCell<u64>>,
    pub last_video_click: Rc<RefCell<Option<std::time::Instant>>>,
}

/// Wires adblock interception, cosmetic hiding, navigation tracking, and popup handling.
pub fn attach_tab_handlers(wv: &ICoreWebView2, sink: Rc<TabEventSink>) {
    // 1. Optimize WebView2 settings: keep modern UX fast, remove unused clutter
    if let Ok(settings) = unsafe { wv.Settings() } {
        unsafe {
            let _ = settings.SetAreDefaultContextMenusEnabled(true);
            let _ = settings.SetAreDevToolsEnabled(true);
            let _ = settings.SetIsStatusBarEnabled(false);
            let _ = settings.SetIsZoomControlEnabled(true);
            let _ = settings.SetIsBuiltInErrorPageEnabled(true);
        }
    }

    // 1b. Inject anti-popunder & video-clickjacking guard into documents and iframes
    unsafe {
        let _ = wv.AddScriptToExecuteOnDocumentCreated(
            &HSTRING::from(crate::adblock::POPUNDER_GUARD_JS),
            None,
        );
    }

    // 1c. Receive lightweight video-click signal so NewWindowRequested blocks
    //     cross-origin popups opened natively by clicking a video player.
    {
        let sink = Rc::clone(&sink);
        let handler = WebMessageReceivedEventHandler::create(Box::new(move |_, args_opt| {
            if let Some(args) = args_opt {
                let mut pw = PWSTR::null();
                if unsafe { args.TryGetWebMessageAsString(&mut pw) }.is_ok() && !pw.is_null() {
                    let msg = unsafe { pw.to_string() }.unwrap_or_default();
                    unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(pw.0.cast())) };
                    if msg == "rhombus:video_click" {
                        *sink.last_video_click.borrow_mut() = Some(std::time::Instant::now());
                    }
                }
            }
            Ok(())
        }));
        let mut token = 0i64;
        unsafe {
            let _ = wv.add_WebMessageReceived(&handler, &mut token);
        }
    }

    // 2. Register WebResourceRequested filter for all resource types
    unsafe {
        let all_ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
        if let Ok(wv22) = wv.cast::<ICoreWebView2_22>() {
            let _ = wv22.AddWebResourceRequestedFilterWithRequestSourceKinds(
                &HSTRING::from("*"),
                all_ctx,
                webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            );
        } else {
            let _ = wv.AddWebResourceRequestedFilter(&HSTRING::from("*"), all_ctx);
        }
    }

    // 3. Ad & tracker blocking handler
    {
        let sink = Rc::clone(&sink);
        let handler = WebResourceRequestedEventHandler::create(Box::new(
            move |sender_opt, args_opt| {
                let (Some(sender), Some(args)) = (sender_opt, args_opt) else {
                    return Ok(());
                };
                handle_web_resource_requested(&sender, &args, &sink);
                Ok(())
            },
        ));
        let mut token = 0i64;
        unsafe {
            let _ = wv.add_WebResourceRequested(&handler, &mut token);
        }
    }

    // 4. DocumentTitleChanged
    {
        let sink = Rc::clone(&sink);
        let handler = DocumentTitleChangedEventHandler::create(Box::new(move |wv_opt, _| {
            if let Some(w) = wv_opt {
                let mut pw = PWSTR::null();
                if unsafe { w.DocumentTitle(&mut pw) }.is_ok() && !pw.is_null() {
                    let title = unsafe { pw.to_string() }.unwrap_or_default();
                    unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(pw.0.cast())) };
                    *sink.title.borrow_mut() = Some(title);
                    post_tab_update(sink.hwnd, sink.tab_id);
                }
            }
            Ok(())
        }));
        let mut token = 0i64;
        unsafe {
            let _ = wv.add_DocumentTitleChanged(&handler, &mut token);
        }
    }

    // 5. SourceChanged
    {
        let sink = Rc::clone(&sink);
        let handler = SourceChangedEventHandler::create(Box::new(move |wv_opt, _| {
            if let Some(w) = wv_opt {
                let mut pw = PWSTR::null();
                if unsafe { w.Source(&mut pw) }.is_ok() && !pw.is_null() {
                    let url = unsafe { pw.to_string() }.unwrap_or_default();
                    unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(pw.0.cast())) };
                    if !url.starts_with("data:text/html") {
                        *sink.url.borrow_mut() = Some(url);
                    }
                    post_tab_update(sink.hwnd, sink.tab_id);
                }
            }
            Ok(())
        }));
        let mut token = 0i64;
        unsafe {
            let _ = wv.add_SourceChanged(&handler, &mut token);
        }
    }

    // 6. HistoryChanged (back/forward buttons)
    {
        let sink = Rc::clone(&sink);
        let handler = HistoryChangedEventHandler::create(Box::new(move |wv_opt, _| {
            if let Some(w) = wv_opt {
                let mut back = windows::core::BOOL::default();
                let mut fwd = windows::core::BOOL::default();
                unsafe {
                    let _ = w.CanGoBack(&mut back);
                    let _ = w.CanGoForward(&mut fwd);
                }
                *sink.nav_state.borrow_mut() = Some((back.as_bool(), fwd.as_bool()));
                post_tab_update(sink.hwnd, sink.tab_id);
            }
            Ok(())
        }));
        let mut token = 0i64;
        unsafe {
            let _ = wv.add_HistoryChanged(&handler, &mut token);
        }
    }

    // 7. NavigationStarting (loading bar + internal rhombus:// links + cosmetic CSS injection)
    {
        let sink = Rc::clone(&sink);
        let handler = NavigationStartingEventHandler::create(Box::new(
            move |wv_opt, args_opt: Option<ICoreWebView2NavigationStartingEventArgs>| {
                if let Some(args) = args_opt {
                    let mut pw = PWSTR::null();
                    if unsafe { args.Uri(&mut pw) }.is_ok() && !pw.is_null() {
                        let uri = unsafe { pw.to_string() }.unwrap_or_default();
                        unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(pw.0.cast())) };

                        // Route internal rhombus:// pages/actions to native Rust handler.
                        if uri.starts_with("rhombus://") {
                            unsafe {
                                let _ = args.SetCancel(true);
                            }
                            sink.pending.borrow_mut().internal_navs.push((sink.tab_id, uri));
                            unsafe {
                                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                                    Some(sink.hwnd),
                                    WM_RHOMBUS_INTERNAL_NAV,
                                    windows::Win32::Foundation::WPARAM(sink.tab_id as usize),
                                    windows::Win32::Foundation::LPARAM(0),
                                );
                            }
                            return Ok(());
                        }

                        // Block malicious/ad top-level redirects before navigation commits.
                        if uri.starts_with("http://") || uri.starts_with("https://") {
                            let mut is_redirect = windows::core::BOOL::default();
                            let _ = unsafe { args.IsRedirected(&mut is_redirect) };
                            if is_redirect.as_bool() && !crate::adblock::is_verification_url(&uri) {
                                let source_url = wv_opt
                                    .as_ref()
                                    .and_then(|w| {
                                        let mut spw = PWSTR::null();
                                        if unsafe { w.Source(&mut spw) }.is_ok() && !spw.is_null() {
                                            let s = unsafe { spw.to_string() }.unwrap_or_default();
                                            unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(spw.0.cast())) };
                                            Some(s)
                                        } else {
                                            None
                                        }
                                    })
                                    .unwrap_or_else(|| uri.clone());

                                let blocked = if crate::adblock::is_suspicious_popup_url(&uri, &source_url) {
                                    true
                                } else {
                                    sink.shield
                                        .write()
                                        .map(|mut s| s.should_block(&uri, &source_url, "main_frame"))
                                        .unwrap_or(false)
                                };
                                if blocked {
                                    unsafe {
                                        let _ = args.SetCancel(true);
                                    }
                                    *sink.blocked_delta.borrow_mut() += 1;
                                    unsafe {
                                        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                                            Some(sink.hwnd),
                                            WM_RHOMBUS_AD_BLOCKED,
                                            windows::Win32::Foundation::WPARAM(sink.tab_id as usize),
                                            windows::Win32::Foundation::LPARAM(0),
                                        );
                                    }
                                    return Ok(());
                                }
                            }
                        }

                        *sink.loading.borrow_mut() = Some(true);
                        if let Some(w) = wv_opt {
                            if (uri.starts_with("http://") || uri.starts_with("https://"))
                                && !crate::adblock::is_verification_url(&uri)
                            {
                                let css_opt = sink
                                    .shield
                                    .read()
                                    .ok()
                                    .and_then(|s| s.cosmetic_hide_css(&uri));
                                if let Some(css) = css_opt {
                                    let escaped = serde_json::to_string(&css).unwrap_or_default();
                                    let script = format!(
                                        "(function(){{const s=document.createElement('style');s.textContent={escaped};(document.head||document.documentElement).appendChild(s);}})();"
                                    );
                                    unsafe {
                                        let _ = w.ExecuteScript(&HSTRING::from(script), None);
                                    }
                                }
                            }
                        }
                    }
                }
                post_tab_update(sink.hwnd, sink.tab_id);
                Ok(())
            },
        ));
        let mut token = 0i64;
        unsafe {
            let _ = wv.add_NavigationStarting(&handler, &mut token);
        }
    }

    // 8. NavigationCompleted — also re-apply cosmetic CSS in case head wasn't ready during NavigationStarting
    {
        let sink = Rc::clone(&sink);
        let handler = NavigationCompletedEventHandler::create(Box::new(
            move |wv_opt, _: Option<ICoreWebView2NavigationCompletedEventArgs>| {
                if let Some(w) = wv_opt {
                    let mut pw = PWSTR::null();
                    if unsafe { w.Source(&mut pw) }.is_ok() && !pw.is_null() {
                        let uri = unsafe { pw.to_string() }.unwrap_or_default();
                        unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(pw.0.cast())) };
                        if (uri.starts_with("http://") || uri.starts_with("https://"))
                            && !crate::adblock::is_verification_url(&uri)
                        {
                            if let Some(css) = sink.shield.read().ok().and_then(|s| s.cosmetic_hide_css(&uri)) {
                                let escaped = serde_json::to_string(&css).unwrap_or_default();
                                let script = format!(
                                    "(function(){{if(document.getElementById('__rhombus_cosmetic'))return;const s=document.createElement('style');s.id='__rhombus_cosmetic';s.textContent={escaped};(document.head||document.documentElement).appendChild(s);}})();"
                                );
                                unsafe {
                                    let _ = w.ExecuteScript(&HSTRING::from(script), None);
                                }
                            }
                        }
                    }
                }
                *sink.loading.borrow_mut() = Some(false);
                post_tab_update(sink.hwnd, sink.tab_id);
                Ok(())
            },
        ));
        let mut token = 0i64;
        unsafe {
            let _ = wv.add_NavigationCompleted(&handler, &mut token);
        }
    }

    // 9. NewWindowRequested -> block ad popups/redirects; open legitimate links as a new tab
    {
        let sink = Rc::clone(&sink);
        let handler = NewWindowRequestedEventHandler::create(Box::new(
            move |wv_opt, args_opt: Option<ICoreWebView2NewWindowRequestedEventArgs>| {
                if let Some(args) = args_opt {
                    let mut pw = PWSTR::null();
                    if unsafe { args.Uri(&mut pw) }.is_ok() && !pw.is_null() {
                        let uri = unsafe { pw.to_string() }.unwrap_or_default();
                        unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(pw.0.cast())) };
                        if !uri.is_empty() {
                            unsafe {
                                let _ = args.SetHandled(true);
                            }
                            let source_url = wv_opt
                                .as_ref()
                                .and_then(|w| {
                                    let mut spw = PWSTR::null();
                                    if unsafe { w.Source(&mut spw) }.is_ok() && !spw.is_null() {
                                        let s = unsafe { spw.to_string() }.unwrap_or_default();
                                        unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(spw.0.cast())) };
                                        Some(s)
                                    } else {
                                        None
                                    }
                                })
                                .unwrap_or_else(|| uri.clone());

                            let mut user_init = windows::core::BOOL::default();
                            let _ = unsafe { args.IsUserInitiated(&mut user_init) };
                            let cross_origin_popup = match (
                                crate::storage::extract_host(&uri),
                                crate::storage::extract_host(&source_url),
                            ) {
                                (Some(dst), Some(src)) => dst != src,
                                _ => false,
                            };
                            let site_paused = crate::storage::extract_host(&source_url)
                                .and_then(|h| sink.shield.read().ok().map(|s| s.is_site_paused(&h)))
                                .unwrap_or(false);
                            let auth_or_verification =
                                crate::adblock::is_auth_or_verification_popup(&uri)
                                    || crate::adblock::is_verification_url(&source_url);
                            let recent_video_click = sink
                                .last_video_click
                                .borrow()
                                .map(|t| t.elapsed() < std::time::Duration::from_millis(2000))
                                .unwrap_or(false);
                            let suspicious = crate::adblock::is_suspicious_popup_url(&uri, &source_url);

                            let is_sized_popup = unsafe {
                                args.WindowFeatures()
                                    .ok()
                                    .map(|f| {
                                        let mut has_size = windows::core::BOOL::default();
                                        let mut has_pos = windows::core::BOOL::default();
                                        let _ = f.HasSize(&mut has_size);
                                        let _ = f.HasPosition(&mut has_pos);
                                        has_size.as_bool() || has_pos.as_bool()
                                    })
                                    .unwrap_or(false)
                            };
                            let is_ad_popup = if site_paused || auth_or_verification {
                                false
                            } else if cross_origin_popup
                                && (!user_init.as_bool()
                                    || recent_video_click
                                    || suspicious
                                    || is_sized_popup)
                            {
                                true
                            } else {
                                sink.shield
                                    .write()
                                    .map(|mut s| {
                                        // Check `"popup"` first so EasyList/uBlock `$popup` rules fire!
                                        s.should_block(&uri, &source_url, "popup")
                                            || s.should_block(&uri, &source_url, "main_frame")
                                    })
                                    .unwrap_or(false)
                            };

                            if is_ad_popup {
                                *sink.blocked_delta.borrow_mut() += 1;
                                unsafe {
                                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                                        Some(sink.hwnd),
                                        WM_RHOMBUS_AD_BLOCKED,
                                        windows::Win32::Foundation::WPARAM(sink.tab_id as usize),
                                        windows::Win32::Foundation::LPARAM(0),
                                    );
                                }
                                return Ok(());
                            }

                            sink.pending.borrow_mut().new_tab_urls.push(uri);
                            unsafe {
                                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                                    Some(sink.hwnd),
                                    WM_RHOMBUS_NEW_TAB_REQUEST,
                                    windows::Win32::Foundation::WPARAM(0),
                                    windows::Win32::Foundation::LPARAM(0),
                                );
                            }
                        }
                    }
                }
                Ok(())
            },
        ));
        let mut token = 0i64;
        unsafe {
            let _ = wv.add_NewWindowRequested(&handler, &mut token);
        }
    }
    // 10. Auto-deny push notification permission spam (keeps fake VPN/alert popups away)
    {
        let handler = PermissionRequestedEventHandler::create(Box::new(
            move |_, args_opt: Option<ICoreWebView2PermissionRequestedEventArgs>| {
                if let Some(args) = args_opt {
                    let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
                    if unsafe { args.PermissionKind(&mut kind) }.is_ok()
                        && kind == COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS
                    {
                        unsafe {
                            let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                        }
                    }
                }
                Ok(())
            },
        ));
        let mut token = 0i64;
        unsafe {
            let _ = wv.add_PermissionRequested(&handler, &mut token);
        }
    }
    // 11. HTML5 video fullscreen (YouTube, etc.) -> tell main window to go true fullscreen
    {
        let sink = Rc::clone(&sink);
        let handler = ContainsFullScreenElementChangedEventHandler::create(Box::new(
            move |wv_opt, _| {
                if let Some(w) = wv_opt {
                    let mut is_fs = windows::core::BOOL::default();
                    if unsafe { w.ContainsFullScreenElement(&mut is_fs) }.is_ok() {
                        unsafe {
                            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                                Some(sink.hwnd),
                                WM_RHOMBUS_FULLSCREEN,
                                windows::Win32::Foundation::WPARAM(if is_fs.as_bool() { 1 } else { 0 }),
                                windows::Win32::Foundation::LPARAM(sink.tab_id as isize),
                            );
                        }
                    }
                }
                Ok(())
            },
        ));
        let mut token = 0i64;
        unsafe {
            let _ = wv.add_ContainsFullScreenElementChanged(&handler, &mut token);
        }
    }

    // 12. Download tracking (ICoreWebView2_4::add_DownloadStarting)
    if let Ok(wv4) = wv.cast::<ICoreWebView2_4>() {
        let sink = Rc::clone(&sink);
        let handler = DownloadStartingEventHandler::create(Box::new(
            move |_, args_opt: Option<ICoreWebView2DownloadStartingEventArgs>| {
                let Some(args) = args_opt else {
                    return Ok(());
                };
                let Ok(op) = (unsafe { args.DownloadOperation() }) else {
                    return Ok(());
                };
                let id = crate::storage::unix_now_secs()
                    .saturating_mul(1000)
                    .wrapping_add(
                        NEXT_DOWNLOAD_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 1000,
                    );
                let mut result_path = String::new();
                let mut pw = PWSTR::null();
                if unsafe { args.ResultFilePath(&mut pw) }.is_ok() && !pw.is_null() {
                    result_path = unsafe { pw.to_string() }.unwrap_or_default();
                    unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(pw.0.cast())) };
                }
                let entry = snapshot_download(id, &op, &result_path);
                sink.pending.borrow_mut().download_updates.push(entry);
                post_download_update(sink.hwnd);

                // Track live progress changes
                {
                    let sink = Rc::clone(&sink);
                    let path_clone = result_path.clone();
                    let handler = BytesReceivedChangedEventHandler::create(
                        Box::new(move |op_opt, _| {
                            if let Some(op) = op_opt {
                                let entry = snapshot_download(id, &op, &path_clone);
                                sink.pending.borrow_mut().download_updates.push(entry);
                                post_download_update(sink.hwnd);
                            }
                            Ok(())
                        }),
                    );
                    let mut token = 0i64;
                    unsafe {
                        let _ = op.add_BytesReceivedChanged(&handler, &mut token);
                    }
                }

                // Track completion / interruption / cancellation
                {
                    let sink = Rc::clone(&sink);
                    let path_clone = result_path.clone();
                    let handler =
                        StateChangedEventHandler::create(Box::new(move |op_opt, _| {
                            if let Some(op) = op_opt {
                                let entry = snapshot_download(id, &op, &path_clone);
                                sink.pending.borrow_mut().download_updates.push(entry);
                                post_download_update(sink.hwnd);
                            }
                            Ok(())
                        }));
                    let mut token = 0i64;
                    unsafe {
                        let _ = op.add_StateChanged(&handler, &mut token);
                    }
                }

                Ok(())
            },
        ));
        let mut token = 0i64;
        unsafe {
            let _ = wv4.add_DownloadStarting(&handler, &mut token);
        }
    }
}

static NEXT_DOWNLOAD_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn snapshot_download(
    id: u64,
    op: &ICoreWebView2DownloadOperation,
    fallback_path: &str,
) -> crate::storage::DownloadEntry {
    let mut url = String::new();
    let mut pw = PWSTR::null();
    if unsafe { op.Uri(&mut pw) }.is_ok() && !pw.is_null() {
        url = unsafe { pw.to_string() }.unwrap_or_default();
        unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(pw.0.cast())) };
    }

    let mut path = String::new();
    let mut pw = PWSTR::null();
    if unsafe { op.ResultFilePath(&mut pw) }.is_ok() && !pw.is_null() {
        path = unsafe { pw.to_string() }.unwrap_or_default();
        unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(pw.0.cast())) };
    }
    if path.is_empty() {
        path = fallback_path.to_string();
    }

    let filename = std::path::Path::new(&path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            url.split(['?', '#'])
                .next()
                .and_then(|u| u.rsplit('/').next())
                .filter(|s| !s.is_empty())
                .unwrap_or("download")
                .to_string()
        });

    let mut total_bytes = 0i64;
    let _ = unsafe { op.TotalBytesToReceive(&mut total_bytes) };
    let mut received_bytes = 0i64;
    let _ = unsafe { op.BytesReceived(&mut received_bytes) };

    let mut st = COREWEBVIEW2_DOWNLOAD_STATE::default();
    let _ = unsafe { op.State(&mut st) };
    let state = match st {
        COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED => "completed",
        COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS => "in_progress",
        COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED => "interrupted",
        _ => "canceled",
    }
    .to_string();

    crate::storage::DownloadEntry {
        id,
        filename,
        url,
        path,
        total_bytes: total_bytes.max(0) as u64,
        received_bytes: received_bytes.max(0) as u64,
        state,
        timestamp: crate::storage::unix_now_secs(),
    }
}

fn post_download_update(hwnd: HWND) {
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
            Some(hwnd),
            WM_RHOMBUS_DOWNLOAD_UPDATED,
            windows::Win32::Foundation::WPARAM(0),
            windows::Win32::Foundation::LPARAM(0),
        );
    }
}

fn handle_web_resource_requested(
    sender: &ICoreWebView2,
    args: &ICoreWebView2WebResourceRequestedEventArgs,
    sink: &TabEventSink,
) {
    let Ok(request) = (unsafe { args.Request() }) else {
        return;
    };
    let mut req_pw = PWSTR::null();
    if unsafe { request.Uri(&mut req_pw) }.is_err() || req_pw.is_null() {
        return;
    }
    let req_url = unsafe { req_pw.to_string() }.unwrap_or_default();
    unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(req_pw.0.cast())) };

    if !req_url.starts_with("http://") && !req_url.starts_with("https://") {
        return;
    }

    let mut src_pw = PWSTR::null();
    let source_url = if unsafe { sender.Source(&mut src_pw) }.is_ok() && !src_pw.is_null() {
        let s = unsafe { src_pw.to_string() }.unwrap_or_default();
        unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(src_pw.0.cast())) };
        if s.is_empty() { req_url.clone() } else { s }
    } else {
        req_url.clone()
    };

    let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
    let _ = unsafe { args.ResourceContext(&mut ctx) };
    let req_type = match ctx {
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => "script",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => "image",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => "stylesheet",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST
        | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH => "xmlhttprequest",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => {
            // Distinguish iframe documents (`sub_frame`) from top-level navigations
            // so EasyList/uBlock `$subdocument` rules actually fire on in-page ad iframes.
            if req_url != source_url {
                "sub_frame"
            } else {
                "main_frame"
            }
        }
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA => "media",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => "font",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING => "ping",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET => "websocket",
        _ => "other",
    };

    let blocked = sink
        .shield
        .write()
        .map(|mut s| s.should_block(&req_url, &source_url, req_type))
        .unwrap_or(false);

    if blocked {
        let (status, reason, headers) = match req_type {
            "script" => (200, "OK", "Content-Type: application/javascript\r\nCache-Control: no-store"),
            "stylesheet" => (200, "OK", "Content-Type: text/css\r\nCache-Control: no-store"),
            _ => (204, "No Content", "Cache-Control: no-store"),
        };
        if let Ok(resp) = unsafe {
            sink.env.CreateWebResourceResponse(
                None,
                status,
                &HSTRING::from(reason),
                &HSTRING::from(headers),
            )
        } {
            unsafe {
                let _ = args.SetResponse(&resp);
            }
        }
        *sink.blocked_delta.borrow_mut() += 1;
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(sink.hwnd),
                WM_RHOMBUS_AD_BLOCKED,
                windows::Win32::Foundation::WPARAM(sink.tab_id as usize),
                windows::Win32::Foundation::LPARAM(0),
            );
        }
    }
}

pub fn clear_all_cookies(wv: &ICoreWebView2) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_2;
    if let Ok(wv2) = wv.cast::<ICoreWebView2_2>() {
        if let Ok(mgr) = unsafe { wv2.CookieManager() } {
            unsafe {
                let _ = mgr.DeleteAllCookies();
            }
        }
    }
}

pub fn navigate_webview(
    wv: &ICoreWebView2,
    url: &str,
    palette: &crate::theme::Palette,
    incognito: bool,
) {
    if url == "rhombus://newtab" || url.is_empty() {
        let html = build_newtab_html(palette, incognito);
        unsafe {
            let _ = wv.NavigateToString(&HSTRING::from(html));
        }
    } else {
        unsafe {
            let _ = wv.Navigate(&HSTRING::from(url));
        }
    }
}

pub fn load_html(wv: &ICoreWebView2, html: &str) {
    unsafe {
        let _ = wv.NavigateToString(&HSTRING::from(html));
    }
}

pub fn update_controller_bounds(ctrl: &ICoreWebView2Controller, rect: RECT) {
    unsafe {
        let _ = ctrl.SetBounds(rect);
    }
}

fn post_tab_update(hwnd: HWND, tab_id: u64) {
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
            Some(hwnd),
            WM_RHOMBUS_TAB_UPDATED,
            windows::Win32::Foundation::WPARAM(tab_id as usize),
            windows::Win32::Foundation::LPARAM(0),
        );
    }
}
