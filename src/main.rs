#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod adblock;
mod animation;
mod browser;
mod pages;
mod storage;
mod theme;
mod ui;
mod updater;
mod warp;

use crate::adblock::ShieldEngine;
use crate::animation::SmoothValue;
use crate::browser::tab::{Tab, TabMemoryState};
use crate::browser::{
    PendingEvents, TabEventSink, WM_RHOMBUS_AD_BLOCKED, WM_RHOMBUS_DOWNLOAD_UPDATED,
    WM_RHOMBUS_ENV_READY, WM_RHOMBUS_FULLSCREEN, WM_RHOMBUS_INTERNAL_NAV,
    WM_RHOMBUS_NEW_TAB_REQUEST, WM_RHOMBUS_TAB_UPDATED, attach_tab_handlers, clear_all_cookies,
    create_tab_controller, init_environment, load_html, navigate_webview, set_controller_bg_color,
    update_controller_bounds,
};
use crate::pages::{
    build_bookmarks_html, build_cookies_html, build_downloads_html, build_history_html,
    build_settings_html,
};
use crate::storage::{
    AppStorage, Bookmark, DownloadEntry, HistoryEntry, Settings, clear_history_range, extract_host,
    percent_decode, predict_url_from_history, push_history, resolve_omnibox_input, toggle_bookmark,
    unix_now_secs, upsert_download,
};
use crate::theme::{Palette, ThemeMode, ThemePreset};
use crate::ui::renderer::GpuRenderer;
use crate::ui::{ChromeDrawState, ChromeLayout, HitTarget, render_chrome};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
    DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW,
    EndPaint, GetDC, GetMonitorInfoW, GetTextExtentPoint32W, HBRUSH, HDC, HFONT, InvalidateRect,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, PAINTSTRUCT, PS_SOLID, ReleaseDC,
    RoundRect, SelectObject, SetBkColor, SetBkMode, SetTextColor, TRANSPARENT,
    DT_CENTER, DT_SINGLELINE, DT_VCENTER,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
    SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, TRACKMOUSEEVENT, TME_LEAVE,
    TrackMouseEvent, VK_CONTROL, VK_MENU, VK_RETURN, VK_SHIFT,
};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::Controls::{EM_GETSEL, EM_SETSEL};
const WM_MOUSELEAVE: u32 = 0x02A3;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

const TIMER_ANIM: usize = 1;
const TIMER_MEMORY: usize = 2;
const TIMER_TOOLTIP: usize = 3;
const OMNIBOX_ID: isize = 101;
const SUBCLASS_OMNIBOX_ID: usize = 1;

thread_local! {
    static APP: RefCell<Option<RhombusApp>> = const { RefCell::new(None) };
}

struct RhombusApp {
    hwnd: HWND,
    omnibox: HWND,
    tooltip: HWND,
    tooltip_text: String,
    edit_brush: HBRUSH,
    edit_font: HFONT,
    dpi_scale: f32,
    theme_preset: ThemePreset,
    launch_warp_enabled: bool,
    palette: Palette,
    renderer: GpuRenderer,
    layout: ChromeLayout,
    storage: AppStorage,
    incognito: bool,
    incognito_dir: Option<std::path::PathBuf>,
    settings: Settings,
    bookmarks: Vec<Bookmark>,
    history: Vec<HistoryEntry>,
    downloads: Vec<DownloadEntry>,
    shield: Arc<RwLock<ShieldEngine>>,
    update_state: Arc<Mutex<updater::UpdateState>>,
    pending: Rc<RefCell<PendingEvents>>,
    env: Option<ICoreWebView2Environment>,
    tabs: Vec<Tab>,
    sinks: HashMap<u64, Rc<TabEventSink>>,
    next_tab_id: u64,
    active_index: usize,
    hover: HitTarget,
    tracking_mouse: bool,
    dragging_tab: Option<usize>,
    drag_start_x: f32,
    drag_offset_x: f32,
    drag_active: bool,
    is_fullscreen: bool,
    fs_saved_rect: RECT,
    fs_was_maximized: bool,

    // Smooth animation state
    omnibox_focus: SmoothValue,
    load_progress: SmoothValue,
    load_bar_alpha: SmoothValue,
    shield_pulse: SmoothValue,
    last_frame: Instant,
    anim_running: bool,
}

impl RhombusApp {
    fn new(hwnd: HWND, omnibox: HWND, dpi_scale: f32, incognito: bool) -> Self {
        let storage = AppStorage::new();
        let settings = storage.load_settings();
        let bookmarks = storage.load_bookmarks();
        let history = if incognito {
            Vec::new()
        } else {
            storage.load_history()
        };
        let downloads = if incognito {
            Vec::new()
        } else {
            storage.load_downloads()
        };
        let incognito_dir = if incognito {
            let dir = std::env::temp_dir().join(format!(
                "rhombus_incognito_{}_{}",
                std::process::id(),
                unix_now_secs()
            ));
            let _ = std::fs::create_dir_all(&dir);
            Some(dir)
        } else {
            None
        };
        let shield = Arc::new(RwLock::new(ShieldEngine::load_or_init(
            &storage.engine_cache_path(),
            settings.adblock_enabled,
            settings.allowlist.clone(),
        )));
        // Download/refresh full EasyList + EasyPrivacy + Peter Lowe's lists in the background.
        crate::adblock::updater::spawn_filter_updater(
            hwnd,
            storage.data_dir.clone(),
            storage.engine_cache_path(),
        );
        // Silently check GitHub Releases for app updates in the background.
        let update_state = Arc::new(Mutex::new(updater::UpdateState::Idle));
        updater::spawn_update_check(hwnd, Arc::clone(&update_state));

        let theme_preset = ThemePreset::from_id(&settings.theme);
        let launch_warp_enabled = settings.warp_enabled;
        let palette = Palette::for_preset(theme_preset);
        let edit_brush = unsafe { CreateSolidBrush(COLORREF(palette.omnibox_bg.to_colorref())) };
        let edit_font = create_edit_font(dpi_scale);
        let renderer = GpuRenderer::new(dpi_scale).expect("Direct2D initialization failed");

        let tooltip = create_tooltip(hwnd);

        let mut app = Self {
            hwnd,
            omnibox,
            tooltip,
            tooltip_text: String::new(),
            edit_brush,
            edit_font,
            dpi_scale,
            theme_preset,
            launch_warp_enabled,
            palette,
            renderer,
            layout: ChromeLayout::compute(1200.0, dpi_scale, 1),
            storage,
            incognito,
            incognito_dir,
            settings,
            bookmarks,
            history,
            downloads,
            shield,
            update_state,
            pending: Rc::new(RefCell::new(PendingEvents::default())),
            env: None,
            tabs: Vec::new(),
            sinks: HashMap::new(),
            next_tab_id: 1,
            active_index: 0,
            hover: HitTarget::None,
            tracking_mouse: false,
            dragging_tab: None,
            drag_start_x: 0.0,
            drag_offset_x: 0.0,
            drag_active: false,
            is_fullscreen: false,
            fs_saved_rect: RECT::default(),
            fs_was_maximized: false,
            omnibox_focus: SmoothValue::new(0.0, 16.0),
            load_progress: SmoothValue::new(0.0, 6.0),
            load_bar_alpha: SmoothValue::new(0.0, 10.0),
            shield_pulse: SmoothValue::new(0.0, 7.0),
            last_frame: Instant::now(),
            anim_running: false,
        };

        // Fresh session every launch for minimal startup RAM & fastest boot.
        let id = app.alloc_tab_id();
        app.tabs.push(Tab::new(id, "rhombus://newtab".into(), "New Tab".into()));
        app.active_index = 0;

        let potato_mode = app.settings.potato_mode;
        let warp_enabled = app.settings.warp_enabled;
        app.apply_dwm_attributes();
        app.apply_edit_font();
        app.relayout();
        app.sync_omnibox_text();
        let warp_shim_port = if warp_enabled {
            let port = crate::warp::start_local_dns_shim().ok();
            // Ensure WARP daemon is connected in the background without blocking startup.
            std::thread::spawn(|| {
                let _ = crate::warp::enable_browser_only();
            });
            port
        } else {
            None
        };
        let wv_dir = app
            .incognito_dir
            .as_deref()
            .unwrap_or(&app.storage.webview_data_dir);
        init_environment(
            hwnd,
            wv_dir,
            potato_mode,
            warp_shim_port,
            Rc::clone(&app.pending),
        );
        app
    }

    fn alloc_tab_id(&mut self) -> u64 {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        id
    }

    fn is_dark(&self) -> bool {
        self.palette.mode == ThemeMode::Dark
    }

    fn apply_dwm_attributes(&self) {
        let dark_val: i32 = if self.is_dark() { 1 } else { 0 };
        let corner_val: u32 = DWMWCP_ROUND.0 as u32;
        unsafe {
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&dark_val as *const i32).cast(),
                std::mem::size_of::<i32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&corner_val as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
        }
    }

    fn apply_edit_font(&self) {
        unsafe {
            SendMessageW(
                self.omnibox,
                WM_SETFONT,
                Some(WPARAM(self.edit_font.0 as usize)),
                Some(LPARAM(1)),
            );
        }
    }

    fn apply_theme_preset(&mut self, preset: ThemePreset) {
        self.theme_preset = preset;
        self.settings.theme = preset.id().to_string();
        self.palette = Palette::for_preset(preset);
        unsafe {
            let _ = DeleteObject(self.edit_brush.into());
        }
        self.edit_brush = unsafe { CreateSolidBrush(COLORREF(self.palette.omnibox_bg.to_colorref())) };
        self.apply_dwm_attributes();
        let bg = self.palette.tab_strip_bg;
        for tab in &self.tabs {
            if let Some(ctrl) = &tab.controller {
                set_controller_bg_color(ctrl, bg);
            }
        }
        unsafe {
            let _ = InvalidateRect(Some(self.omnibox), None, true);
        }
        self.storage.save_settings(&self.settings);
        self.request_full_paint();
    }

    fn refresh_theme(&mut self) {
        if self.theme_preset != ThemePreset::System {
            return;
        }
        let next = Palette::for_preset(ThemePreset::System);
        if next.mode == self.palette.mode {
            return;
        }
        self.palette = next;
        unsafe {
            let _ = DeleteObject(self.edit_brush.into());
        }
        self.edit_brush = unsafe { CreateSolidBrush(COLORREF(self.palette.omnibox_bg.to_colorref())) };
        self.apply_dwm_attributes();
        unsafe {
            let _ = InvalidateRect(Some(self.omnibox), None, true);
        }
        self.request_paint();
    }

    fn client_size(&self) -> (i32, i32) {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        (rc.right - rc.left, rc.bottom - rc.top)
    }

    fn content_rect(&self) -> RECT {
        let (w, h) = self.client_size();
        if self.is_fullscreen {
            return RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            };
        }
        RECT {
            left: 0,
            top: self.layout.total_chrome_h.round() as i32,
            right: w,
            bottom: h.max(self.layout.total_chrome_h.round() as i32),
        }
    }

    fn set_fullscreen(&mut self, enter: bool) {
        if enter == self.is_fullscreen {
            return;
        }
        if enter {
            self.hide_tooltip();
            self.hover = HitTarget::None;
            self.tracking_mouse = false;
            self.fs_was_maximized = unsafe { IsZoomed(self.hwnd) }.as_bool();
            let mut wr = RECT::default();
            unsafe {
                let _ = GetWindowRect(self.hwnd, &mut wr);
                self.fs_saved_rect = wr;
                let _ = ShowWindow(self.omnibox, SW_HIDE);
            }
            self.is_fullscreen = true;
            if self.fs_was_maximized {
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_RESTORE);
                }
            }
            // Remove rounded corners for crisp edge-to-edge video fullscreen.
            let corner_val: u32 = DWMWCP_DONOTROUND.0 as u32;
            unsafe {
                let _ = DwmSetWindowAttribute(
                    self.hwnd,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    (&corner_val as *const u32).cast(),
                    std::mem::size_of::<u32>() as u32,
                );
            }
            let monitor = unsafe { MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST) };
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if unsafe { GetMonitorInfoW(monitor, &mut mi) }.as_bool() {
                let r = mi.rcMonitor;
                unsafe {
                    let _ = SetWindowPos(
                        self.hwnd,
                        Some(HWND_TOP),
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                    );
                }
            }
            self.relayout();
        } else {
            self.is_fullscreen = false;
            self.apply_dwm_attributes();
            unsafe {
                let _ = ShowWindow(self.omnibox, SW_SHOW);
                if self.fs_was_maximized {
                    let _ = ShowWindow(self.hwnd, SW_MAXIMIZE);
                } else {
                    let r = self.fs_saved_rect;
                    let _ = SetWindowPos(
                        self.hwnd,
                        None,
                        r.left,
                        r.top,
                        (r.right - r.left).max(400),
                        (r.bottom - r.top).max(300),
                        SWP_NOZORDER | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                    );
                }
            }
            self.relayout();
            self.request_full_paint();
        }
    }

    fn relayout(&mut self) {
        if unsafe { IsIconic(self.hwnd) }.as_bool() {
            return;
        }
        let (w, h) = self.client_size();
        if w <= 0 || h <= 0 {
            return;
        }
        self.layout = ChromeLayout::compute(w as f32, self.dpi_scale, self.tabs.len());
        // IMPORTANT: ID2D1HwndRenderTarget must match the FULL client area (w x h)
        // so Direct2D never stretches chrome coordinates across the window.
        let _ = self.renderer.ensure_target(self.hwnd, w as u32, h as u32);

        let (ex, ey, ew, eh) = self.layout.omnibox_edit_rect;
        if !self.is_fullscreen {
            unsafe {
                let _ = MoveWindow(self.omnibox, ex, ey, ew, eh, false);
                let _ = InvalidateRect(Some(self.omnibox), None, true);
            }
        }

        let content = self.content_rect();
        for (i, tab) in self.tabs.iter().enumerate() {
            if let Some(ctrl) = &tab.controller {
                if i == self.active_index {
                    update_controller_bounds(ctrl, content);
                    unsafe {
                        let _ = ctrl.SetIsVisible(true);
                        let _ = ctrl.NotifyParentWindowPositionChanged();
                    }
                } else {
                    unsafe {
                        let _ = ctrl.SetIsVisible(false);
                    }
                }
            }
        }
        self.request_paint();
    }

    fn request_paint(&mut self) {
        // Invalidate only the top chrome strip so DWM never re-composites the whole video surface.
        let (w, _) = self.client_size();
        let rc = RECT {
            left: 0,
            top: 0,
            right: w.max(1),
            bottom: self.layout.total_chrome_h.ceil() as i32,
        };
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), Some(&rc), false);
        }
    }

    fn request_full_paint(&mut self) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn start_animation(&mut self) {
        // In Potato PC mode, skip chrome animation ticks to minimize CPU/GPU usage.
        if self.settings.potato_mode {
            self.omnibox_focus.value = self.omnibox_focus.target;
            self.load_progress.value = self.load_progress.target;
            self.load_bar_alpha.value = self.load_bar_alpha.target;
            self.shield_pulse.value = 0.0;
            for (i, tab) in self.tabs.iter_mut().enumerate() {
                let hovered = matches!(self.hover, HitTarget::Tab(idx) | HitTarget::TabClose(idx) if idx == i);
                tab.hover_anim.value = if hovered { 1.0 } else { 0.0 };
                tab.close_hover_anim.value = if hovered || i == self.active_index { 0.35 } else { 0.0 };
                tab.x_offset.value = 0.0;
                tab.x_offset.target = 0.0;
            }
            if self.anim_running {
                self.anim_running = false;
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_ANIM);
                }
            }
            self.request_paint();
            return;
        }
        if !self.anim_running {
            self.anim_running = true;
            self.last_frame = Instant::now();
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_ANIM, 16, None);
            }
        }
        self.request_paint();
    }

    fn step_animations(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().clamp(0.001, 0.05);
        self.last_frame = now;

        let mut animating = false;
        animating |= self.omnibox_focus.step(dt);
        animating |= self.load_progress.step(dt);
        animating |= self.load_bar_alpha.step(dt);
        animating |= self.shield_pulse.step(dt);

        for (i, tab) in self.tabs.iter_mut().enumerate() {
            let tab_hovered = matches!(self.hover, HitTarget::Tab(idx) | HitTarget::TabClose(idx) if idx == i);
            let close_hovered = matches!(self.hover, HitTarget::TabClose(idx) if idx == i);
            tab.hover_anim.set_target(if tab_hovered { 1.0 } else { 0.0 });
            tab.close_hover_anim.set_target(if close_hovered { 1.0 } else if tab_hovered || i == self.active_index { 0.35 } else { 0.0 });
            animating |= tab.hover_anim.step(dt);
            animating |= tab.close_hover_anim.step(dt);
            animating |= tab.x_offset.step(dt);
        }

        if !animating && self.anim_running {
            self.anim_running = false;
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_ANIM);
            }
        }
        self.request_paint();
    }

    fn paint(&mut self) {
        if self.is_fullscreen || unsafe { IsIconic(self.hwnd) }.as_bool() {
            return;
        }
        let (w, h) = self.client_size();
        if w <= 0 || h <= 0 {
            return;
        }
        let _ = self.renderer.ensure_target(self.hwnd, w as u32, h as u32);

        let is_max = unsafe { IsZoomed(self.hwnd) }.as_bool();
        let active_tab = self.tabs.get(self.active_index);
        let active_blocked = active_tab.map(|t| t.blocked_count).unwrap_or(0);
        let paused_site = active_tab
            .and_then(|t| extract_host(&t.url))
            .and_then(|host| self.shield.read().ok().map(|s| s.is_site_paused(&host)))
            .unwrap_or(false);

        let active_is_bookmarked = active_tab
            .map(|t| self.bookmarks.iter().any(|b| b.url == t.url))
            .unwrap_or(false);

        let state = ChromeDrawState {
            palette: self.palette,
            tabs: &self.tabs,
            active_index: self.active_index,
            hover: self.hover,
            is_maximized: is_max,
            window_height: h as f32,
            omnibox_focused: self.omnibox_focus.value,
            load_progress: self.load_progress.value,
            load_bar_alpha: self.load_bar_alpha.value,
            shield_paused_site: paused_site,
            shield_pulse: self.shield_pulse.value,
            active_blocked_count: active_blocked,
            active_is_bookmarked,
            potato_mode: self.settings.potato_mode,
            warp_active: self.launch_warp_enabled,
            update_available: self
                .update_state
                .lock()
                .map(|u| u.has_update())
                .unwrap_or(false),
            incognito: self.incognito,
            dragging_tab: if self.drag_active { self.dragging_tab } else { None },
            drag_offset_x: self.drag_offset_x,
        };
        render_chrome(&mut self.renderer, &self.layout, &state);
    }

    fn ensure_active_tab_controller(&mut self) {
        let Some(env) = self.env.clone() else {
            return;
        };
        let Some(tab) = self.tabs.get(self.active_index) else {
            return;
        };
        if tab.controller.is_none() {
            let tab_id = tab.id;
            create_tab_controller(
                &env,
                self.hwnd,
                tab_id,
                self.palette.tab_strip_bg,
                Rc::clone(&self.pending),
            );
        }
    }

    fn on_minimize(&mut self) {
        // Hide floating tooltip and reset hover state so no topmost popup lingers.
        self.hide_tooltip();
        self.hover = HitTarget::None;
        self.tracking_mouse = false;
        // Pause active animation timer and hide WebView2 cleanly while minimized.
        if self.anim_running {
            self.anim_running = false;
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_ANIM);
            }
        }
        if let Some(ctrl) = self.tabs.get(self.active_index).and_then(|t| t.controller.as_ref()) {
            unsafe {
                let _ = ctrl.SetIsVisible(false);
            }
        }
    }

    fn on_restore(&mut self) {
        self.hide_tooltip();
        self.tracking_mouse = false;
        self.relayout();
    }

    fn on_window_moved(&self) {
        if unsafe { IsIconic(self.hwnd) }.as_bool() {
            return;
        }
        if let Some(ctrl) = self.tabs.get(self.active_index).and_then(|t| t.controller.as_ref()) {
            unsafe {
                let _ = ctrl.NotifyParentWindowPositionChanged();
            }
        }
    }

    fn on_env_ready(&mut self) {
        let env = self.pending.borrow_mut().env.take();
        if let Some(env) = env {
            self.env = Some(env);
            self.ensure_active_tab_controller();
        }
    }

    fn on_tab_updated(&mut self) {
        // Attach any newly created controllers.
        let created: Vec<_> = self.pending.borrow_mut().created_tabs.drain(..).collect();
        for (tab_id, ctrl, wv) in created {
            let Some(env) = self.env.clone() else {
                continue;
            };
            let sink = Rc::new(TabEventSink {
                hwnd: self.hwnd,
                tab_id,
                shield: Arc::clone(&self.shield),
                pending: Rc::clone(&self.pending),
                env,
                title: Rc::new(RefCell::new(None)),
                url: Rc::new(RefCell::new(None)),
                loading: Rc::new(RefCell::new(None)),
                nav_state: Rc::new(RefCell::new(None)),
                blocked_delta: Rc::new(RefCell::new(0)),
                last_video_click: Rc::new(RefCell::new(None)),
            });
            attach_tab_handlers(&wv, Rc::clone(&sink));
            self.sinks.insert(tab_id, sink);

            if let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) {
                let is_active = idx == self.active_index;
                let url = self.tabs[idx].url.clone();
                let palette = self.palette;
                self.tabs[idx].controller = Some(ctrl);
                self.tabs[idx].webview = Some(wv);
                self.tabs[idx].memory_state = TabMemoryState::Active;
                self.tabs[idx].last_active = Instant::now();
                if url.starts_with("rhombus://") && url != "rhombus://newtab" {
                    self.navigate_tab_to(idx, &url);
                } else if let Some(w) = &self.tabs[idx].webview {
                    navigate_webview(w, &url, &palette, self.incognito);
                }
                if is_active {
                    let content = self.content_rect();
                    if let Some(c) = &self.tabs[idx].controller {
                        update_controller_bounds(c, content);
                        unsafe {
                            let _ = c.SetIsVisible(true);
                        }
                    }
                }
            }
        }

        // Drain state updates from event sinks.
        for i in 0..self.tabs.len() {
            let id = self.tabs[i].id;
            let Some(sink) = self.sinks.get(&id).cloned() else {
                continue;
            };
            if let Some(title) = sink.title.borrow_mut().take() {
                self.tabs[i].title = title;
                let url_now = self.tabs[i].url.clone();
                if !self.incognito && (url_now.starts_with("http://") || url_now.starts_with("https://")) {
                    push_history(&mut self.history, &url_now, &self.tabs[i].title);
                    self.storage.save_history(&self.history);
                }
            }
            if let Some(url) = sink.url.borrow_mut().take() {
                self.tabs[i].url = url.clone();
                if !self.incognito && (url.starts_with("http://") || url.starts_with("https://")) {
                    push_history(&mut self.history, &url, &self.tabs[i].title);
                    self.storage.save_history(&self.history);
                }
                if i == self.active_index {
                    self.sync_omnibox_text();
                }
            }
            if let Some((back, fwd)) = sink.nav_state.borrow_mut().take() {
                self.tabs[i].can_go_back = back;
                self.tabs[i].can_go_forward = fwd;
            }
            if let Some(loading) = sink.loading.borrow_mut().take() {
                self.tabs[i].is_loading = loading;
                if i == self.active_index {
                    if loading {
                        self.load_progress.value = 0.08;
                        self.load_progress.set_target(0.82);
                        self.load_bar_alpha.set_target(1.0);
                    } else {
                        self.load_progress.set_target(1.0);
                        self.load_bar_alpha.set_target(0.0);
                    }
                    self.start_animation();
                }
            }
        }
        self.request_paint();
    }

    fn on_ad_blocked(&mut self) {
        let mut pulsed = false;
        for i in 0..self.tabs.len() {
            let id = self.tabs[i].id;
            if let Some(sink) = self.sinks.get(&id) {
                let delta = std::mem::take(&mut *sink.blocked_delta.borrow_mut());
                if delta > 0 {
                    self.tabs[i].blocked_count += delta;
                    if i == self.active_index {
                        pulsed = true;
                    }
                }
            }
        }
        if pulsed {
            self.shield_pulse.value = 1.0;
            self.shield_pulse.set_target(0.0);
            self.start_animation();
        }
    }

    fn on_new_tab_requests(&mut self) {
        let urls: Vec<String> = self.pending.borrow_mut().new_tab_urls.drain(..).collect();
        for url in urls {
            self.new_background_tab(url);
        }
    }

    fn on_internal_nav(&mut self) {
        let items: Vec<(u64, String)> = self.pending.borrow_mut().internal_navs.drain(..).collect();
        for (tab_id, uri) in items {
            let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
                continue;
            };
            self.navigate_tab_to(idx, &uri);
        }
    }

    fn on_downloads_updated(&mut self) {
        let updates: Vec<DownloadEntry> =
            self.pending.borrow_mut().download_updates.drain(..).collect();
        if updates.is_empty() {
            return;
        }
        let mut should_save = false;
        for u in updates {
            let is_terminal = u.state != "in_progress";
            let is_new = !self.downloads.iter().any(|d| d.id == u.id);
            upsert_download(&mut self.downloads, u);
            if is_new || is_terminal {
                should_save = true;
            }
        }
        if should_save && !self.incognito {
            self.storage.save_downloads(&self.downloads);
        }
        let active = self.active_index;
        if self
            .tabs
            .get(active)
            .map(|t| t.url == "rhombus://downloads")
            .unwrap_or(false)
        {
            self.render_downloads_page(active);
        }
    }

    fn render_downloads_page(&mut self, index: usize) {
        let html = build_downloads_html(&self.downloads, &self.palette);
        if let Some(tab) = self.tabs.get_mut(index) {
            tab.url = "rhombus://downloads".into();
            tab.title = "Downloads".into();
            tab.blocked_count = 0;
            if let Some(wv) = &tab.webview {
                load_html(wv, &html);
            }
        }
        if index == self.active_index {
            self.sync_omnibox_text();
        }
        self.request_paint();
    }

    fn render_settings_page(&mut self, index: usize, warp_message: Option<&str>) {
        let warp_status = crate::warp::query_status();
        let upd = self
            .update_state
            .lock()
            .map(|u| u.clone())
            .unwrap_or(updater::UpdateState::Idle);
        let html = build_settings_html(
            &self.settings,
            &self.palette,
            &warp_status,
            self.launch_warp_enabled,
            warp_message,
            &upd,
        );
        if let Some(tab) = self.tabs.get_mut(index) {
            tab.url = "rhombus://settings".into();
            tab.title = "Settings".into();
            tab.blocked_count = 0;
            if let Some(wv) = &tab.webview {
                load_html(wv, &html);
            }
        }
        if index == self.active_index {
            self.sync_omnibox_text();
        }
        self.request_paint();
    }

    fn navigate_tab_to(&mut self, index: usize, target: &str) {
        let palette = self.palette;
        if let Some(rest) = target.strip_prefix("rhombus://search?q=") {
            let query = percent_decode(rest);
            let resolved = resolve_omnibox_input(&query, &self.settings.search_engine_url);
            self.navigate_tab_to(index, &resolved);
            return;
        }
        if let Some(rest) = target.strip_prefix("rhombus://set-theme?name=") {
            let preset = ThemePreset::from_id(&percent_decode(rest));
            self.apply_theme_preset(preset);
            self.render_settings_page(index, None);
            return;
        }
        if let Some(rest) = target.strip_prefix("rhombus://set-search?url=") {
            let raw = percent_decode(rest);
            let clean = raw.trim();
            if clean.starts_with("http://") || clean.starts_with("https://") {
                let tpl = if clean.contains("{query}") {
                    clean.to_string()
                } else if clean.contains('?') {
                    format!("{clean}&q={{query}}")
                } else {
                    format!("{clean}?q={{query}}")
                };
                self.settings.search_engine_url = tpl;
                self.storage.save_settings(&self.settings);
            }
            self.render_settings_page(index, None);
            return;
        }
        if target == "rhombus://toggle-warp" {
            if !self.settings.warp_enabled {
                match crate::warp::enable_browser_only() {
                    Ok(()) => {
                        self.settings.warp_enabled = true;
                        self.storage.save_settings(&self.settings);
                        self.render_settings_page(
                            index,
                            Some("Cloudflare WARP connected in browser-only local proxy mode."),
                        );
                    }
                    Err(err) => {
                        self.render_settings_page(
                            index,
                            Some(&format!("Could not enable WARP: {err}")),
                        );
                    }
                }
            } else {
                let _ = crate::warp::disable();
                self.settings.warp_enabled = false;
                self.storage.save_settings(&self.settings);
                self.render_settings_page(index, Some("Cloudflare WARP disconnected."));
            }
            return;
        }
        if target == "rhombus://check-update" {
            updater::spawn_update_check(self.hwnd, Arc::clone(&self.update_state));
            self.render_settings_page(index, None);
            return;
        }
        if target == "rhombus://download-update" {
            let info_opt = self.update_state.lock().ok().and_then(|u| match &*u {
                updater::UpdateState::Available(info) => Some(info.clone()),
                _ => None,
            });
            if let Some(info) = info_opt {
                updater::spawn_update_download(
                    self.hwnd,
                    Arc::clone(&self.update_state),
                    info,
                    self.storage.data_dir.clone(),
                );
            }
            self.render_settings_page(index, None);
            return;
        }
        if target == "rhombus://install-update" {
            let path_opt = self.update_state.lock().ok().and_then(|u| match &*u {
                updater::UpdateState::ReadyToInstall { installer_path, .. } => {
                    Some(installer_path.clone())
                }
                _ => None,
            });
            if let Some(path) = path_opt {
                match updater::launch_installer(&path) {
                    Ok(()) => {
                        self.save_on_close();
                        unsafe {
                            let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                    Err(err) => {
                        self.render_settings_page(index, Some(&err));
                    }
                }
            }
            return;
        }
        if target == "rhombus://restart" {
            self.save_on_close();
            if let Ok(exe) = std::env::current_exe() {
                // Delay relaunch so this process and its WebView2 tree exit completely.
                let exe_escaped = exe.to_string_lossy().replace('\'', "''");
                let ps_cmd = format!("Start-Sleep -Seconds 2; Start-Process -FilePath '{exe_escaped}'");
                use std::os::windows::process::CommandExt;
                let _ = std::process::Command::new("powershell.exe")
                    .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps_cmd])
                    .creation_flags(0x0800_0000)
                    .spawn();
            }
            unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            return;
        }
        if let Some(rest) = target.strip_prefix("rhombus://clear-history") {
            let range = rest
                .strip_prefix("?range=")
                .unwrap_or("all");
            clear_history_range(&mut self.history, range, unix_now_secs());
            self.storage.save_history(&self.history);
            self.navigate_tab_to(index, "rhombus://history");
            return;
        }
        if target == "rhombus://clear-downloads" {
            self.downloads.clear();
            self.storage.save_downloads(&self.downloads);
            self.render_downloads_page(index);
            return;
        }
        if let Some(rest) = target.strip_prefix("rhombus://remove-download?id=") {
            if let Ok(id) = rest.parse::<u64>() {
                self.downloads.retain(|d| d.id != id);
                self.storage.save_downloads(&self.downloads);
            }
            self.render_downloads_page(index);
            return;
        }
        if let Some(rest) = target.strip_prefix("rhombus://open-download?id=") {
            if let Ok(id) = rest.parse::<u64>() {
                if let Some(path) = self
                    .downloads
                    .iter()
                    .find(|d| d.id == id)
                    .map(|d| d.path.clone())
                {
                    if !path.is_empty() && std::path::Path::new(&path).exists() {
                        use std::os::windows::process::CommandExt;
                        let escaped = path.replace('\'', "''");
                        let _ = std::process::Command::new("powershell.exe")
                            .args([
                                "-NoProfile",
                                "-WindowStyle",
                                "Hidden",
                                "-Command",
                                &format!("Start-Process -FilePath '{escaped}'"),
                            ])
                            .creation_flags(0x0800_0000)
                            .spawn();
                    }
                }
            }
            return;
        }
        if let Some(rest) = target.strip_prefix("rhombus://show-download?id=") {
            if let Ok(id) = rest.parse::<u64>() {
                if let Some(path) = self
                    .downloads
                    .iter()
                    .find(|d| d.id == id)
                    .map(|d| d.path.clone())
                {
                    if !path.is_empty() {
                        let _ = std::process::Command::new("explorer.exe")
                            .arg(format!("/select,{path}"))
                            .spawn();
                    }
                }
            }
            return;
        }
        match target {
            "rhombus://incognito" => {
                spawn_incognito_window();
                return;
            }
            "rhombus://downloads" => {
                self.render_downloads_page(index);
                return;
            }
            "rhombus://clear-cookies" => {
                if let Some(wv) = self.tabs.get(index).and_then(|t| t.webview.as_ref()) {
                    clear_all_cookies(wv);
                }
                self.navigate_tab_to(index, "rhombus://cookies");
                return;
            }
            "rhombus://settings" => {
                self.render_settings_page(index, None);
                return;
            }
            "rhombus://bookmarks" => {
                let html = build_bookmarks_html(&self.bookmarks, &palette);
                if let Some(tab) = self.tabs.get_mut(index) {
                    tab.url = "rhombus://bookmarks".into();
                    tab.title = "Bookmarks".into();
                    tab.blocked_count = 0;
                    if let Some(wv) = &tab.webview {
                        load_html(wv, &html);
                    }
                }
            }
            "rhombus://history" => {
                let html = build_history_html(&self.history, &palette);
                if let Some(tab) = self.tabs.get_mut(index) {
                    tab.url = "rhombus://history".into();
                    tab.title = "History".into();
                    tab.blocked_count = 0;
                    if let Some(wv) = &tab.webview {
                        load_html(wv, &html);
                    }
                }
            }
            "rhombus://cookies" => {
                let html = build_cookies_html(&palette);
                if let Some(tab) = self.tabs.get_mut(index) {
                    tab.url = "rhombus://cookies".into();
                    tab.title = "Cookies".into();
                    tab.blocked_count = 0;
                    if let Some(wv) = &tab.webview {
                        load_html(wv, &html);
                    }
                }
            }
            _ => {
                if let Some(tab) = self.tabs.get_mut(index) {
                    tab.url = target.to_string();
                    tab.blocked_count = 0;
                    if let Some(wv) = &tab.webview {
                        navigate_webview(wv, target, &palette, self.incognito);
                    } else {
                        self.ensure_active_tab_controller();
                    }
                }
            }
        }
        if index == self.active_index {
            self.sync_omnibox_text();
        }
        self.request_paint();
    }

    fn hide_tooltip(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_TOOLTIP);
            let _ = ShowWindow(self.tooltip, SW_HIDE);
        }
        self.tooltip_text.clear();
    }

    fn schedule_tooltip(&mut self, target: HitTarget) {
        let has_tip = matches!(
            target,
            HitTarget::BackButton
                | HitTarget::ForwardButton
                | HitTarget::ReloadButton
                | HitTarget::PotatoButton
                | HitTarget::IncognitoButton
                | HitTarget::DownloadsButton
                | HitTarget::HistoryButton
                | HitTarget::BookmarkButton
                | HitTarget::ShieldButton
                | HitTarget::SettingsButton
                | HitTarget::NewTabButton
                | HitTarget::TabClose(_)
                | HitTarget::MinButton
                | HitTarget::MaxButton
                | HitTarget::CloseWindowButton
        );
        self.hide_tooltip();
        if has_tip {
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_TOOLTIP, 250, None);
            }
        }
    }

    fn show_tooltip_now(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_TOOLTIP);
        }
        if unsafe { IsIconic(self.hwnd) }.as_bool() {
            return;
        }
        let target = self.hover;
        let is_loading = self.tabs.get(self.active_index).map(|t| t.is_loading).unwrap_or(false);
        let is_max = unsafe { IsZoomed(self.hwnd) }.as_bool();
        let is_bookmarked = self
            .tabs
            .get(self.active_index)
            .map(|t| self.bookmarks.iter().any(|b| b.url == t.url))
            .unwrap_or(false);
        let shield_paused = self
            .tabs
            .get(self.active_index)
            .and_then(|t| extract_host(&t.url))
            .and_then(|host| self.shield.read().ok().map(|s| s.is_site_paused(&host)))
            .unwrap_or(false);

        let (text, anchor): (&'static str, Option<(f32, f32)>) = match target {
            HitTarget::BackButton => ("Back (Alt+Left)", Some((self.layout.back_btn.left, self.layout.back_btn.bottom + 6.0))),
            HitTarget::ForwardButton => ("Forward (Alt+Right)", Some((self.layout.fwd_btn.left, self.layout.fwd_btn.bottom + 6.0))),
            HitTarget::ReloadButton => (
                if is_loading { "Stop loading" } else { "Reload (Ctrl+R)" },
                Some((self.layout.reload_btn.left, self.layout.reload_btn.bottom + 6.0)),
            ),
            HitTarget::PotatoButton => (
                if self.settings.potato_mode {
                    "Potato PC Mode: ON (click for normal)"
                } else {
                    "Potato PC Mode: OFF (click to save RAM)"
                },
                Some((self.layout.potato_btn.left - 80.0, self.layout.potato_btn.bottom + 6.0)),
            ),
            HitTarget::IncognitoButton => ("New Incognito window (Ctrl+Shift+N)", Some((self.layout.incognito_btn.left - 80.0, self.layout.incognito_btn.bottom + 6.0))),
            HitTarget::DownloadsButton => ("Downloads (Ctrl+J)", Some((self.layout.downloads_btn.left - 34.0, self.layout.downloads_btn.bottom + 6.0))),
            HitTarget::HistoryButton => ("History (Ctrl+H)", Some((self.layout.history_btn.left - 24.0, self.layout.history_btn.bottom + 6.0))),
            HitTarget::BookmarkButton => (
                if is_bookmarked { "Remove bookmark (Ctrl+D)" } else { "Bookmark (Ctrl+D)" },
                Some((self.layout.bookmark_btn.left - 44.0, self.layout.bookmark_btn.bottom + 6.0)),
            ),
            HitTarget::ShieldButton => (
                if shield_paused {
                    "Ad Shield paused — click to enable"
                } else {
                    "Ad Shield active — click to pause site"
                },
                Some((self.layout.shield_btn.left - 140.0, self.layout.shield_btn.bottom + 6.0)),
            ),
            HitTarget::SettingsButton => {
                let has_upd = self
                    .update_state
                    .lock()
                    .map(|u| u.has_update())
                    .unwrap_or(false);
                (
                    if has_upd {
                        "Settings (Ctrl+,) — Update available"
                    } else {
                        "Settings (Ctrl+,)"
                    },
                    Some((self.layout.settings_btn.left - 130.0, self.layout.settings_btn.bottom + 6.0)),
                )
            }
            HitTarget::NewTabButton => ("New tab (Ctrl+T)", Some((self.layout.new_tab_btn.left, self.layout.new_tab_btn.bottom + 6.0))),
            HitTarget::TabClose(i) => (
                "Close tab (Ctrl+W)",
                self.layout.tab_close_rects.get(i).map(|r| (r.left - 24.0, r.bottom + 8.0)),
            ),
            HitTarget::MinButton => ("Minimize", Some((self.layout.min_btn.left - 10.0, self.layout.min_btn.bottom + 6.0))),
            HitTarget::MaxButton => (
                if is_max { "Restore" } else { "Maximize" },
                Some((self.layout.max_btn.left - 10.0, self.layout.max_btn.bottom + 6.0)),
            ),
            HitTarget::CloseWindowButton => ("Close Rhombus Browser", Some((self.layout.close_btn.left - 80.0, self.layout.close_btn.bottom + 6.0))),
            _ => ("", None),
        };

        let Some((ax, ay)) = anchor else {
            return;
        };
        self.tooltip_text = text.to_string();

        // Measure exact text dimensions so the pill fits snugly.
        let wide: Vec<u16> = text.encode_utf16().collect();
        let (tw, th) = unsafe {
            let hdc = GetDC(Some(self.tooltip));
            let old = SelectObject(hdc, self.edit_font.into());
            let mut sz = windows::Win32::Foundation::SIZE::default();
            let _ = GetTextExtentPoint32W(hdc, &wide, &mut sz);
            SelectObject(hdc, old);
            ReleaseDC(Some(self.tooltip), hdc);
            (sz.cx, sz.cy)
        };
        let pad_x = (10.0 * self.dpi_scale).round() as i32;
        let pad_y = (5.0 * self.dpi_scale).round() as i32;
        let w = tw + pad_x * 2;
        let h = th + pad_y * 2;

        let mut pt = POINT {
            x: ax.max(4.0) as i32,
            y: ay.max(4.0) as i32,
        };
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut pt);
            let _ = SetWindowPos(
                self.tooltip,
                Some(HWND_TOPMOST),
                pt.x,
                pt.y,
                w,
                h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = InvalidateRect(Some(self.tooltip), None, true);
        }
    }

    fn toggle_potato_mode(&mut self) {
        self.settings.potato_mode = !self.settings.potato_mode;
        if self.settings.potato_mode {
            // Ultra-aggressive sleep policy + immediately discard all inactive background tabs.
            self.settings.low_memory_secs = 5;
            self.settings.suspend_secs = 20;
            self.settings.discard_secs = 90;
            for i in 0..self.tabs.len() {
                if i != self.active_index && !self.tabs[i].is_playing_audio {
                    let id = self.tabs[i].id;
                    self.sinks.remove(&id);
                    self.tabs[i].discard();
                }
            }
            // Trim Rhombus's own working set immediately.
            unsafe {
                let _ = windows::Win32::System::Memory::SetProcessWorkingSetSizeEx(
                    GetCurrentProcess(),
                    usize::MAX,
                    usize::MAX,
                    windows::Win32::System::Memory::SETPROCESSWORKINGSETSIZEEX_FLAGS(0),
                );
            }
        } else {
            self.settings.low_memory_secs = 10;
            self.settings.suspend_secs = 60;
            self.settings.discard_secs = 300;
        }
        self.storage.save_settings(&self.settings);
        self.start_animation();
    }

    fn toggle_active_bookmark(&mut self) {
        let Some(tab) = self.tabs.get(self.active_index) else {
            return;
        };
        if !tab.url.starts_with("http://") && !tab.url.starts_with("https://") {
            return;
        }
        toggle_bookmark(&mut self.bookmarks, &tab.url, &tab.title);
        self.storage.save_bookmarks(&self.bookmarks);
        self.request_paint();
    }

    fn new_tab(&mut self, url: String) {
        let id = self.alloc_tab_id();
        let title = match url.as_str() {
            "rhombus://newtab" => "New Tab".to_string(),
            "rhombus://settings" => "Settings".to_string(),
            "rhombus://history" => "History".to_string(),
            "rhombus://bookmarks" => "Bookmarks".to_string(),
            "rhombus://cookies" => "Cookies".to_string(),
            "rhombus://downloads" => "Downloads".to_string(),
            _ => url.clone(),
        };
        self.tabs.push(Tab::new(id, url, title));
        self.select_tab(self.tabs.len() - 1);
        // Never leave focus stranded in the URL bar when opening a new tab.
        self.omnibox_focus.set_target(0.0);
        self.start_animation();
        unsafe {
            let _ = SetFocus(Some(self.hwnd));
        }
    }

    fn new_background_tab(&mut self, url: String) {
        let id = self.alloc_tab_id();
        let title = crate::storage::extract_host(&url).unwrap_or_else(|| url.clone());
        let insert_at = (self.active_index + 1).min(self.tabs.len());
        self.tabs.insert(insert_at, Tab::new(id, url, title));
        self.relayout();
    }

    fn open_or_focus_tab(&mut self, url: &str) {
        if let Some(idx) = self.tabs.iter().position(|t| t.url == url) {
            self.select_tab(idx);
        } else {
            self.new_tab(url.to_string());
        }
    }

    fn close_tab(&mut self, index: usize) {
        if self.tabs.len() <= 1 {
            unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            return;
        }
        let mut removed = self.tabs.remove(index);
        self.sinks.remove(&removed.id);
        removed.discard();
        if self.active_index >= self.tabs.len() {
            self.active_index = self.tabs.len() - 1;
        } else if index < self.active_index {
            self.active_index -= 1;
        }
        self.select_tab(self.active_index);
    }

    fn select_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        let prev = self.active_index;
        if prev != index && prev < self.tabs.len() {
            if self.is_fullscreen {
                self.set_fullscreen(false);
            }
            self.tabs[prev].last_active = Instant::now();
            self.tabs[prev].refresh_audio_state();
            if !self.tabs[prev].is_playing_audio {
                // Immediately lower memory target when switching away from a tab.
                self.tabs[prev].set_memory_target_low(true);
                self.tabs[prev].memory_state = TabMemoryState::LowMemory;
            }
            if let Some(c) = &self.tabs[prev].controller {
                unsafe {
                    let _ = c.SetIsVisible(false);
                }
            }
        }
        self.active_index = index;
        let needs_controller = self.tabs[index].controller.is_none();
        self.tabs[index].resume_from_background();
        self.ensure_active_tab_controller();
        self.sync_omnibox_text();
        self.relayout();
        if needs_controller {
            // Invalidate the full window so the next WM_PAINT fills the content
            // area with the active theme background AFTER releasing the APP borrow
            // (calling UpdateWindow synchronously here breaks WM_CTLCOLOREDIT).
            self.request_full_paint();
        }
        self.start_animation();
    }

    fn sync_omnibox_text(&self) {
        let text = self
            .tabs
            .get(self.active_index)
            .map(|t| {
                if t.url == "rhombus://newtab" {
                    ""
                } else {
                    t.url.as_str()
                }
            })
            .unwrap_or("");
        let h = HSTRING::from(text);
        unsafe {
            let _ = SetWindowTextW(self.omnibox, &h);
        }
    }

    fn navigate_from_omnibox(&mut self) {
        let len = unsafe { GetWindowTextLengthW(self.omnibox) };
        let mut buf = vec![0u16; (len + 1) as usize];
        unsafe {
            GetWindowTextW(self.omnibox, &mut buf);
        }
        let raw = String::from_utf16_lossy(&buf[..len.max(0) as usize]);
        let target = resolve_omnibox_input(&raw, &self.settings.search_engine_url);
        self.navigate_tab_to(self.active_index, &target);
    }

    fn toggle_shield_for_active_tab(&mut self) {
        let Some(host) = self.tabs.get(self.active_index).and_then(|t| extract_host(&t.url)) else {
            return;
        };
        let paused = if let Ok(mut shield) = self.shield.write() {
            let p = shield.toggle_site(&host);
            self.settings.allowlist = shield.allowlist.clone();
            p
        } else {
            return;
        };
        let _ = paused;
        self.storage.save_settings(&self.settings);
        if let Some(wv) = self.tabs.get(self.active_index).and_then(|t| t.webview.as_ref()) {
            unsafe {
                let _ = wv.Reload();
            }
        }
        self.request_paint();
    }

    fn run_memory_sweep(&mut self) {
        let now = Instant::now();
        let low = Duration::from_secs(self.settings.low_memory_secs);
        let suspend = Duration::from_secs(self.settings.suspend_secs);
        let discard = Duration::from_secs(self.settings.discard_secs);
        let mut changed = false;

        for i in 0..self.tabs.len() {
            let is_active = i == self.active_index;
            if !is_active {
                self.tabs[i].refresh_audio_state();
            }
            let next = self.tabs[i].evaluate_memory_policy(is_active, now, low, suspend, discard);
            if next != self.tabs[i].memory_state {
                match next {
                    TabMemoryState::LowMemory => {
                        self.tabs[i].set_memory_target_low(true);
                        self.tabs[i].memory_state = TabMemoryState::LowMemory;
                        changed = true;
                    }
                    TabMemoryState::Suspended => {
                        self.tabs[i].try_suspend();
                        changed = true;
                    }
                    TabMemoryState::Discarded => {
                        let id = self.tabs[i].id;
                        self.sinks.remove(&id);
                        self.tabs[i].discard();
                        changed = true;
                    }
                    _ => {}
                }
            }
        }
        if changed {
            self.request_paint();
        }
    }

    fn save_on_close(&self) {
        // Fresh session on every launch — only persist settings, bookmarks, and (non-incognito) history/downloads.
        self.storage.save_settings(&self.settings);
        self.storage.save_bookmarks(&self.bookmarks);
        if !self.incognito {
            self.storage.save_history(&self.history);
            self.storage.save_downloads(&self.downloads);
        }
    }

    fn handle_click(&mut self, target: HitTarget) {
        match target {
            HitTarget::MinButton => {
                self.hide_tooltip();
                self.hover = HitTarget::None;
                unsafe {
                    let _ = PostMessageW(
                        Some(self.hwnd),
                        WM_SYSCOMMAND,
                        WPARAM(SC_MINIMIZE as usize),
                        LPARAM(0),
                    );
                }
            }
            HitTarget::MaxButton => {
                self.hide_tooltip();
                self.hover = HitTarget::None;
                unsafe {
                    let cmd = if IsZoomed(self.hwnd).as_bool() {
                        SC_RESTORE
                    } else {
                        SC_MAXIMIZE
                    };
                    let _ = PostMessageW(
                        Some(self.hwnd),
                        WM_SYSCOMMAND,
                        WPARAM(cmd as usize),
                        LPARAM(0),
                    );
                }
            }
            HitTarget::CloseWindowButton => {
                self.hide_tooltip();
                unsafe {
                    let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            HitTarget::NewTabButton => self.new_tab("rhombus://newtab".into()),
            HitTarget::Tab(i) => self.select_tab(i),
            HitTarget::TabClose(i) => self.close_tab(i),
            HitTarget::BackButton => {
                if let Some(wv) = self.tabs.get(self.active_index).and_then(|t| t.webview.as_ref()) {
                    unsafe {
                        let _ = wv.GoBack();
                    }
                }
            }
            HitTarget::ForwardButton => {
                if let Some(wv) = self.tabs.get(self.active_index).and_then(|t| t.webview.as_ref()) {
                    unsafe {
                        let _ = wv.GoForward();
                    }
                }
            }
            HitTarget::ReloadButton => {
                if let Some(tab) = self.tabs.get(self.active_index) {
                    if let Some(wv) = &tab.webview {
                        unsafe {
                            if tab.is_loading {
                                let _ = wv.Stop();
                            } else {
                                let _ = wv.Reload();
                            }
                        }
                    }
                }
            }
            HitTarget::Omnibox => unsafe {
                let _ = SetFocus(Some(self.omnibox));
            },
            HitTarget::PotatoButton => self.toggle_potato_mode(),
            HitTarget::IncognitoButton => spawn_incognito_window(),
            HitTarget::DownloadsButton => self.open_or_focus_tab("rhombus://downloads"),
            HitTarget::HistoryButton => self.open_or_focus_tab("rhombus://history"),
            HitTarget::BookmarkButton => self.toggle_active_bookmark(),
            HitTarget::ShieldButton => self.toggle_shield_for_active_tab(),
            HitTarget::SettingsButton => self.open_or_focus_tab("rhombus://settings"),
            HitTarget::CaptionDrag => {
                // Handled outside `with_app` in WM_LBUTTONDOWN so Windows' modal
                // snap/drag loop never holds a mutable borrow on APP.
            }
            HitTarget::None => {}
        }
    }

    fn handle_shortcut(&mut self, vk: u32) -> bool {
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        let alt = unsafe { GetKeyState(VK_MENU.0 as i32) } < 0;

        if ctrl && !alt {
            match vk {
                0x4E if shift => {
                    // Ctrl+Shift+N: open new Incognito window
                    spawn_incognito_window();
                    return true;
                }
                0x54 => {
                    // Ctrl+T
                    self.new_tab("rhombus://newtab".into());
                    return true;
                }
                0x57 => {
                    // Ctrl+W
                    self.close_tab(self.active_index);
                    return true;
                }
                0x4C => {
                    // Ctrl+L
                    unsafe {
                        let _ = SetFocus(Some(self.omnibox));
                        SendMessageW(self.omnibox, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                    }
                    return true;
                }
                0x44 => {
                    // Ctrl+D: toggle bookmark
                    self.toggle_active_bookmark();
                    return true;
                }
                0x48 => {
                    // Ctrl+H: open or focus history tab
                    self.open_or_focus_tab("rhombus://history");
                    return true;
                }
                0x4A => {
                    // Ctrl+J: open or focus downloads tab
                    self.open_or_focus_tab("rhombus://downloads");
                    return true;
                }
                0xBC => {
                    // Ctrl+,: open or focus settings tab
                    self.open_or_focus_tab("rhombus://settings");
                    return true;
                }
                0x42 if shift => {
                    // Ctrl+Shift+B: open or focus bookmarks tab
                    self.open_or_focus_tab("rhombus://bookmarks");
                    return true;
                }
                0x52 => {
                    // Ctrl+R
                    self.handle_click(HitTarget::ReloadButton);
                    return true;
                }
                0x09 => {
                    // Ctrl+Tab / Ctrl+Shift+Tab
                    if !self.tabs.is_empty() {
                        let next = if shift {
                            (self.active_index + self.tabs.len() - 1) % self.tabs.len()
                        } else {
                            (self.active_index + 1) % self.tabs.len()
                        };
                        self.select_tab(next);
                    }
                    return true;
                }
                0x31..=0x39 => {
                    let idx = (vk - 0x31) as usize;
                    if idx < self.tabs.len() {
                        self.select_tab(idx);
                    }
                    return true;
                }
                _ => {}
            }
        }
        if alt && !ctrl {
            if vk == 0x25 {
                self.handle_click(HitTarget::BackButton);
                return true;
            }
            if vk == 0x27 {
                self.handle_click(HitTarget::ForwardButton);
                return true;
            }
        }
        if vk == 0x74 {
            // F5
            self.handle_click(HitTarget::ReloadButton);
            return true;
        }
        false
    }
}

extern "system" fn tooltip_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_PAINT {
        let mut ps = PAINTSTRUCT::default();
        let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(hwnd, &mut rc);
        }
        APP.with(|cell| {
            if let Ok(guard) = cell.try_borrow() {
                if let Some(app) = guard.as_ref() {
                    let bg_col = COLORREF(app.palette.tab_strip_bg.to_colorref());
                    let border_col = COLORREF(app.palette.omnibox_border.to_colorref());
                    let fg_col = COLORREF(app.palette.text_primary.to_colorref());
                    unsafe {
                        let bg = CreateSolidBrush(bg_col);
                        let pen = CreatePen(PS_SOLID, 1, border_col);
                        let old_b = SelectObject(hdc, bg.into());
                        let old_p = SelectObject(hdc, pen.into());
                        let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, 10, 10);
                        SelectObject(hdc, old_b);
                        SelectObject(hdc, old_p);
                        let _ = DeleteObject(bg.into());
                        let _ = DeleteObject(pen.into());

                        SetBkMode(hdc, TRANSPARENT);
                        SetTextColor(hdc, fg_col);
                        let old_f = SelectObject(hdc, app.edit_font.into());
                        let mut wide: Vec<u16> = app.tooltip_text.encode_utf16().collect();
                        let _ = DrawTextW(
                            hdc,
                            &mut wide,
                            &mut rc,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                        );
                        SelectObject(hdc, old_f);
                    }
                }
            }
        });
        unsafe {
            let _ = EndPaint(hwnd, &ps);
        }
        return LRESULT(0);
    }
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn create_tooltip(owner: HWND) -> HWND {
    let hinstance = unsafe { GetModuleHandleW(None).unwrap_or_default() };
    let class_name = w!("RhombusTooltipPopup");
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(tooltip_wnd_proc),
        hInstance: hinstance.into(),
        lpszClassName: class_name,
        ..Default::default()
    };
    unsafe {
        RegisterClassExW(&wc);
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class_name,
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            10,
            10,
            Some(owner),
            None,
            Some(hinstance.into()),
            None,
        )
        .unwrap_or_default()
    }
}

fn create_edit_font(scale: f32) -> HFONT {
    let height = -(13.5 * scale).round() as i32;
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            windows::Win32::Graphics::Gdi::FONT_CHARSET(1),
            windows::Win32::Graphics::Gdi::FONT_OUTPUT_PRECISION(0),
            windows::Win32::Graphics::Gdi::FONT_CLIP_PRECISION(0),
            windows::Win32::Graphics::Gdi::FONT_QUALITY(5), // CLEARTYPE_QUALITY
            0,
            w!("Segoe UI"),
        )
    }
}

extern "system" fn omnibox_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _uid: usize,
    _ref_data: usize,
) -> LRESULT {
    match msg {
        WM_KEYDOWN => {
            if wparam.0 == VK_RETURN.0 as usize {
                with_app(|app| app.navigate_from_omnibox());
                return LRESULT(0);
            }
            if wparam.0 == 0x41 && unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0 {
                unsafe {
                    SendMessageW(hwnd, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                }
                return LRESULT(0);
            }
        }
        WM_CHAR => {
            // Suppress beep on Enter
            if wparam.0 == 13 {
                return LRESULT(0);
            }
            let ch = wparam.0 as u32;
            let res = unsafe { windows::Win32::UI::Shell::DefSubclassProc(hwnd, msg, wparam, lparam) };
            // Inline URL autocomplete from bookmarks & history for normal printable typing.
            // Skips Backspace (8), control chars, and Ctrl/Alt shortcuts.
            let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
            let alt = unsafe { GetKeyState(VK_MENU.0 as i32) } < 0;
            if ch >= 32 && ch != 127 && !ctrl && !alt {
                let len = unsafe { GetWindowTextLengthW(hwnd) };
                if len > 0 {
                    let mut start: u32 = 0;
                    let mut end: u32 = 0;
                    unsafe {
                        SendMessageW(
                            hwnd,
                            EM_GETSEL,
                            Some(WPARAM(&mut start as *mut u32 as usize)),
                            Some(LPARAM(&mut end as *mut u32 as isize)),
                        );
                    }
                    // Only autocomplete when caret is at the end of the text.
                    if start == end && end == len as u32 {
                        let mut buf = vec![0u16; (len + 1) as usize];
                        unsafe {
                            GetWindowTextW(hwnd, &mut buf);
                        }
                        let typed = String::from_utf16_lossy(&buf[..len as usize]);
                        let prediction = APP.with(|cell| {
                            cell.try_borrow().ok().and_then(|g| {
                                g.as_ref().and_then(|app| {
                                    predict_url_from_history(&typed, &app.history, &app.bookmarks)
                                })
                            })
                        });
                        if let Some(full) = prediction {
                            let h = HSTRING::from(full.as_str());
                            let prefix_utf16 = typed.encode_utf16().count();
                            unsafe {
                                let _ = SetWindowTextW(hwnd, &h);
                                SendMessageW(
                                    hwnd,
                                    EM_SETSEL,
                                    Some(WPARAM(prefix_utf16)),
                                    Some(LPARAM(-1)),
                                );
                            }
                        }
                    }
                }
            }
            return res;
        }
        WM_SETFOCUS => {
            with_app(|app| {
                app.omnibox_focus.set_target(1.0);
                app.start_animation();
            });
        }
        WM_KILLFOCUS => {
            with_app(|app| {
                app.omnibox_focus.set_target(0.0);
                app.start_animation();
            });
        }
        _ => {}
    }
    unsafe { windows::Win32::UI::Shell::DefSubclassProc(hwnd, msg, wparam, lparam) }
}

fn with_app<F: FnOnce(&mut RhombusApp)>(f: F) {
    APP.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            if let Some(app) = guard.as_mut() {
                f(app);
            }
        }
    });
}

extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_NCCALCSIZE => {
            if wparam.0 != 0 {
                let is_fs = APP.with(|cell| {
                    cell.try_borrow()
                        .ok()
                        .and_then(|g| g.as_ref().map(|a| a.is_fullscreen))
                        .unwrap_or(false)
                });
                // Keep frameless client area while respecting the Windows taskbar when maximized
                // (except in true HTML5 video fullscreen where we cover the entire monitor).
                if !is_fs && unsafe { IsZoomed(hwnd) }.as_bool() {
                    let params = unsafe { &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS) };
                    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
                    let mut mi = MONITORINFO {
                        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    if unsafe { GetMonitorInfoW(monitor, &mut mi) }.as_bool() {
                        params.rgrc[0] = mi.rcWork;
                    }
                }
                return LRESULT(0);
            }
        }
        WM_NCHITTEST => {
            let is_fs = APP.with(|cell| {
                cell.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|a| a.is_fullscreen))
                    .unwrap_or(false)
            });
            // Enable native 6px frameless resize edges when not maximized/fullscreen.
            if !is_fs && !unsafe { IsZoomed(hwnd) }.as_bool() {
                let mut wr = RECT::default();
                if unsafe { GetWindowRect(hwnd, &mut wr) }.is_ok() {
                    let x = (lparam.0 & 0xFFFF) as i16 as i32;
                    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                    let b = 6;
                    let left = x < wr.left + b;
                    let right = x >= wr.right - b;
                    let top = y < wr.top + b;
                    let bottom = y >= wr.bottom - b;
                    if top && left {
                        return LRESULT(HTTOPLEFT as isize);
                    }
                    if top && right {
                        return LRESULT(HTTOPRIGHT as isize);
                    }
                    if bottom && left {
                        return LRESULT(HTBOTTOMLEFT as isize);
                    }
                    if bottom && right {
                        return LRESULT(HTBOTTOMRIGHT as isize);
                    }
                    if left {
                        return LRESULT(HTLEFT as isize);
                    }
                    if right {
                        return LRESULT(HTRIGHT as isize);
                    }
                    if top {
                        return LRESULT(HTTOP as isize);
                    }
                    if bottom {
                        return LRESULT(HTBOTTOM as isize);
                    }
                }
            }
            return LRESULT(HTCLIENT as isize);
        }
        WM_MOVE => {
            with_app(|app| app.on_window_moved());
            return LRESULT(0);
        }
        WM_SIZE => {
            let kind = wparam.0 as u32;
            if kind == SIZE_MINIMIZED {
                with_app(|app| app.on_minimize());
            } else if kind == SIZE_RESTORED || kind == SIZE_MAXIMIZED {
                with_app(|app| app.on_restore());
            } else {
                with_app(|app| app.relayout());
            }
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as f32;
            let scale = new_dpi / 96.0;
            let suggested = unsafe { &*(lparam.0 as *const RECT) };
            with_app(|app| {
                app.dpi_scale = scale;
                app.renderer.update_dpi(scale);
                app.renderer.invalidate_target();
                unsafe {
                    let _ = DeleteObject(app.edit_font.into());
                }
                app.edit_font = create_edit_font(scale);
                app.apply_edit_font();
                unsafe {
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        suggested.left,
                        suggested.top,
                        suggested.right - suggested.left,
                        suggested.bottom - suggested.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                app.relayout();
            });
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                let _ = BeginPaint(hwnd, &mut ps);
            }
            with_app(|app| app.paint());
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_CTLCOLOREDIT => {
            let res = APP.with(|cell| {
                if let Ok(guard) = cell.try_borrow() {
                    if let Some(app) = guard.as_ref() {
                        let hdc = HDC(wparam.0 as *mut _);
                        unsafe {
                            SetTextColor(hdc, COLORREF(app.palette.text_primary.to_colorref()));
                            SetBkColor(hdc, COLORREF(app.palette.omnibox_bg.to_colorref()));
                        }
                        return Some(LRESULT(app.edit_brush.0 as isize));
                    }
                }
                None
            });
            if let Some(r) = res {
                return r;
            }
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            with_app(|app| {
                if !app.tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        let _ = TrackMouseEvent(&mut tme);
                    }
                    app.tracking_mouse = true;
                }
                if let Some(mut idx) = app.dragging_tab {
                    if !app.drag_active && (x - app.drag_start_x).abs() > 6.0 * app.dpi_scale {
                        app.drag_active = true;
                        app.hide_tooltip();
                    }
                    if app.drag_active && app.tabs.len() > 1 {
                        let mut reordered = false;
                        // Keep the dragged tab glued smoothly under the pointer.
                        app.drag_offset_x = x - app.drag_start_x;
                        while idx > 0 {
                            let prev_mid = (app.layout.tab_rects[idx - 1].left
                                + app.layout.tab_rects[idx - 1].right)
                                * 0.5;
                            let step = app.layout.tab_rects[idx].left
                                - app.layout.tab_rects[idx - 1].left;
                            if x < prev_mid {
                                app.tabs.swap(idx, idx - 1);
                                // Displaced neighbor slides smoothly from its old slot to its new slot.
                                app.tabs[idx].x_offset.value -= step;
                                app.tabs[idx].x_offset.set_target(0.0);
                                app.drag_start_x -= step;
                                app.drag_offset_x = x - app.drag_start_x;
                                idx -= 1;
                                app.active_index = idx;
                                app.dragging_tab = Some(idx);
                                reordered = true;
                            } else {
                                break;
                            }
                        }
                        while idx + 1 < app.tabs.len() {
                            let next_mid = (app.layout.tab_rects[idx + 1].left
                                + app.layout.tab_rects[idx + 1].right)
                                * 0.5;
                            let step = app.layout.tab_rects[idx + 1].left
                                - app.layout.tab_rects[idx].left;
                            if x > next_mid {
                                app.tabs.swap(idx, idx + 1);
                                app.tabs[idx].x_offset.value += step;
                                app.tabs[idx].x_offset.set_target(0.0);
                                app.drag_start_x += step;
                                app.drag_offset_x = x - app.drag_start_x;
                                idx += 1;
                                app.active_index = idx;
                                app.dragging_tab = Some(idx);
                                reordered = true;
                            } else {
                                break;
                            }
                        }
                        if reordered {
                            app.relayout();
                            app.start_animation();
                        } else {
                            app.request_paint();
                        }
                    }
                    return;
                }
                let next = app.layout.hit_test(x, y);
                if next != app.hover {
                    app.hover = next;
                    app.schedule_tooltip(next);
                    app.start_animation();
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with_app(|app| {
                app.tracking_mouse = false;
                app.hover = HitTarget::None;
                app.hide_tooltip();
                app.start_animation();
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            let mut start_drag = false;
            let mut start_tab_drag = false;
            with_app(|app| {
                let target = app.layout.hit_test(x, y);
                if target == HitTarget::CaptionDrag {
                    app.hide_tooltip();
                    start_drag = true;
                } else if let HitTarget::Tab(i) = target {
                    app.select_tab(i);
                    app.dragging_tab = Some(i);
                    app.drag_start_x = x;
                    app.drag_offset_x = 0.0;
                    app.drag_active = false;
                    start_tab_drag = true;
                } else {
                    app.handle_click(target);
                }
            });
            // Run the modal HTCAPTION drag/snap loop or SetCapture OUTSIDE the APP borrow.
            if start_drag {
                unsafe {
                    let _ = ReleaseCapture();
                    let _ = SendMessageW(
                        hwnd,
                        WM_NCLBUTTONDOWN,
                        Some(WPARAM(HTCAPTION as usize)),
                        Some(LPARAM(0)),
                    );
                }
            } else if start_tab_drag {
                unsafe {
                    let _ = SetCapture(hwnd);
                }
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            let mut was_dragging = false;
            with_app(|app| {
                if let Some(di) = app.dragging_tab.take() {
                    if app.drag_active {
                        if let Some(tab) = app.tabs.get_mut(di) {
                            tab.x_offset.value = app.drag_offset_x;
                            tab.x_offset.set_target(0.0);
                        }
                        app.start_animation();
                    }
                    app.drag_offset_x = 0.0;
                    app.drag_active = false;
                    was_dragging = true;
                }
            });
            if was_dragging && msg == WM_LBUTTONUP {
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
            if msg == WM_LBUTTONUP {
                return LRESULT(0);
            }
        }
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) == 0 {
                with_app(|app| {
                    app.hide_tooltip();
                    app.tracking_mouse = false;
                });
            }
        }
        WM_MBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            with_app(|app| {
                if let HitTarget::Tab(i) = app.layout.hit_test(x, y) {
                    app.close_tab(i);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDBLCLK => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            with_app(|app| {
                if app.layout.hit_test(x, y) == HitTarget::CaptionDrag {
                    app.handle_click(HitTarget::MaxButton);
                }
            });
            return LRESULT(0);
        }
        WM_TIMER => {
            with_app(|app| {
                if wparam.0 == TIMER_ANIM {
                    app.step_animations();
                } else if wparam.0 == TIMER_MEMORY {
                    app.run_memory_sweep();
                } else if wparam.0 == TIMER_TOOLTIP {
                    app.show_tooltip_now();
                }
            });
            return LRESULT(0);
        }
        WM_SETTINGCHANGE => {
            with_app(|app| app.refresh_theme());
        }
        WM_RHOMBUS_ENV_READY => {
            with_app(|app| app.on_env_ready());
            return LRESULT(0);
        }
        WM_RHOMBUS_TAB_UPDATED => {
            with_app(|app| app.on_tab_updated());
            return LRESULT(0);
        }
        WM_RHOMBUS_AD_BLOCKED => {
            with_app(|app| app.on_ad_blocked());
            return LRESULT(0);
        }
        WM_RHOMBUS_NEW_TAB_REQUEST => {
            with_app(|app| app.on_new_tab_requests());
            return LRESULT(0);
        }
        WM_RHOMBUS_INTERNAL_NAV => {
            with_app(|app| app.on_internal_nav());
            return LRESULT(0);
        }
        WM_RHOMBUS_DOWNLOAD_UPDATED => {
            with_app(|app| app.on_downloads_updated());
            return LRESULT(0);
        }
        WM_RHOMBUS_FULLSCREEN => {
            let enter = wparam.0 != 0;
            let tab_id = lparam.0 as u64;
            with_app(|app| {
                let is_active = app
                    .tabs
                    .get(app.active_index)
                    .map(|t| t.id == tab_id)
                    .unwrap_or(false);
                if is_active || !enter {
                    app.set_fullscreen(enter);
                }
            });
            return LRESULT(0);
        }
        crate::adblock::updater::WM_RHOMBUS_FILTERS_READY => {
            with_app(|app| {
                let cache = app.storage.engine_cache_path();
                if let Ok(mut guard) = app.shield.write() {
                    guard.reload_from_cache(&cache);
                }
            });
            return LRESULT(0);
        }
        crate::updater::WM_RHOMBUS_UPDATE_STATUS => {
            with_app(|app| {
                // Live-refresh any open Settings tab when update status changes.
                let active = app.active_index;
                if app
                    .tabs
                    .get(active)
                    .map(|t| t.url == "rhombus://settings")
                    .unwrap_or(false)
                {
                    app.render_settings_page(active, None);
                } else {
                    app.request_paint();
                }
            });
            return LRESULT(0);
        }
        WM_CLOSE => {
            with_app(|app| app.save_on_close());
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return LRESULT(0);
        }
        WM_DESTROY => {
            let cleanup_dir = APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    let dir = guard.as_ref().and_then(|a| a.incognito_dir.clone());
                    *guard = None;
                    dir
                } else {
                    None
                }
            });
            if let Some(dir) = cleanup_dir {
                // Best-effort cleanup after WebView2 exits.
                let _ = std::fs::remove_dir_all(&dir);
            }
            unsafe {
                PostQuitMessage(0);
            }
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

const APP_ICON_ICO: &[u8] = include_bytes!("../assets/rhombus.ico");

/// Extracts an icon image from the embedded ICO and creates an `HICON`.
fn load_embedded_icon(preferred_size: u32) -> Option<HICON> {
    if APP_ICON_ICO.len() < 6 {
        return None;
    }
    let count = u16::from_le_bytes([APP_ICON_ICO[4], APP_ICON_ICO[5]]) as usize;
    let mut best: Option<&[u8]> = None;
    let mut best_diff = i32::MAX;
    for i in 0..count {
        let base = 6 + i * 16;
        if base + 16 > APP_ICON_ICO.len() {
            break;
        }
        let w = match APP_ICON_ICO[base] {
            0 => 256u32,
            v => v as u32,
        };
        let len = u32::from_le_bytes([
            APP_ICON_ICO[base + 8],
            APP_ICON_ICO[base + 9],
            APP_ICON_ICO[base + 10],
            APP_ICON_ICO[base + 11],
        ]) as usize;
        let offset = u32::from_le_bytes([
            APP_ICON_ICO[base + 12],
            APP_ICON_ICO[base + 13],
            APP_ICON_ICO[base + 14],
            APP_ICON_ICO[base + 15],
        ]) as usize;
        if offset + len <= APP_ICON_ICO.len() {
            let diff = (w as i32 - preferred_size as i32).abs();
            if diff < best_diff {
                best_diff = diff;
                best = Some(&APP_ICON_ICO[offset..offset + len]);
            }
        }
    }
    let png_bytes = best?;
    unsafe {
        CreateIconFromResourceEx(
            png_bytes,
            true,
            0x0003_0000,
            preferred_size as i32,
            preferred_size as i32,
            LR_DEFAULTCOLOR,
        )
        .ok()
    }
}

fn spawn_incognito_window() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg("--incognito").spawn();
    }
}

fn main() -> windows::core::Result<()> {
    let incognito = std::env::args().any(|a| a == "--incognito");
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    let hinstance = unsafe { GetModuleHandleW(None)? };
    let class_name = w!("RhombusBrowserWindow");

    let icon_big = load_embedded_icon(256);
    let icon_small = load_embedded_icon(32);

    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance.into(),
        hIcon: icon_big.unwrap_or_default(),
        hIconSm: icon_small.unwrap_or_default(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
        lpszClassName: class_name,
        ..Default::default()
    };
    unsafe {
        RegisterClassExW(&wc);
    }

    let win_title = if incognito {
        w!("Rhombus Browser — Incognito")
    } else {
        w!("Rhombus Browser")
    };
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            win_title,
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1280,
            820,
            None,
            None,
            Some(hinstance.into()),
            None,
        )?
    };

    let omnibox = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(w!("EDIT").as_ptr()),
            w!(""),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            0,
            0,
            100,
            24,
            Some(hwnd),
            Some(HMENU(OMNIBOX_ID as *mut _)),
            Some(hinstance.into()),
            None,
        )?
    };
    unsafe {
        let _ = windows::Win32::UI::Shell::SetWindowSubclass(
            omnibox,
            Some(omnibox_subclass_proc),
            SUBCLASS_OMNIBOX_ID,
            0,
        );
    }

    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32;
    let app = RhombusApp::new(hwnd, omnibox, dpi / 96.0, incognito);
    APP.with(|cell| {
        *cell.borrow_mut() = Some(app);
    });

    // Force Windows to evaluate WM_NCCALCSIZE immediately so there is no duplicate native title bar.
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }

    // Periodic memory-saver check every 15 seconds.
    unsafe {
        let _ = SetTimer(Some(hwnd), TIMER_MEMORY, 15_000, None);
        let _ = ShowWindow(hwnd, SW_SHOW);
    }

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_KEYDOWN {
                let handled = APP.with(|cell| {
                    cell.borrow_mut()
                        .as_mut()
                        .map(|a| a.handle_shortcut(msg.wParam.0 as u32))
                        .unwrap_or(false)
                });
                if handled {
                    continue;
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    Ok(())
}
