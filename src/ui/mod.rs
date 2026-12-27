//! Chrome layout computation, hit-testing, and GPU-accelerated drawing.

pub mod renderer;

use crate::browser::tab::{Tab, TabMemoryState};
use crate::theme::{
    CAPTION_BUTTON_WIDTH, NEW_TAB_BUTTON_SIZE, Palette, TAB_GAP, TAB_MAX_WIDTH, TAB_MIN_WIDTH,
    TAB_STRIP_HEIGHT, TOOLBAR_HEIGHT,
};
use crate::ui::renderer::GpuRenderer;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitTarget {
    None,
    CaptionDrag,
    MinButton,
    MaxButton,
    CloseWindowButton,
    Tab(usize),
    TabClose(usize),
    NewTabButton,
    BackButton,
    ForwardButton,
    ReloadButton,
    Omnibox,
    PotatoButton,
    IncognitoButton,
    DownloadsButton,
    HistoryButton,
    BookmarkButton,
    ShieldButton,
    SettingsButton,
}

#[derive(Debug, Clone)]
pub struct ChromeLayout {
    pub width: f32,
    pub scale: f32,
    pub tab_strip_h: f32,
    pub toolbar_h: f32,
    pub total_chrome_h: f32,
    pub min_btn: D2D_RECT_F,
    pub max_btn: D2D_RECT_F,
    pub close_btn: D2D_RECT_F,
    pub tab_rects: Vec<D2D_RECT_F>,
    pub tab_close_rects: Vec<D2D_RECT_F>,
    pub new_tab_btn: D2D_RECT_F,
    pub back_btn: D2D_RECT_F,
    pub fwd_btn: D2D_RECT_F,
    pub reload_btn: D2D_RECT_F,
    pub omnibox_rect: D2D_RECT_F,
    pub omnibox_edit_rect: (i32, i32, i32, i32),
    pub potato_btn: D2D_RECT_F,
    pub incognito_btn: D2D_RECT_F,
    pub downloads_btn: D2D_RECT_F,
    pub history_btn: D2D_RECT_F,
    pub bookmark_btn: D2D_RECT_F,
    pub shield_btn: D2D_RECT_F,
    pub settings_btn: D2D_RECT_F,
}

impl ChromeLayout {
    pub fn compute(width_px: f32, scale: f32, tab_count: usize) -> Self {
        let s = scale.max(1.0);
        let tab_strip_h = TAB_STRIP_HEIGHT * s;
        let toolbar_h = TOOLBAR_HEIGHT * s;
        let total_chrome_h = tab_strip_h + toolbar_h;
        let cap_w = CAPTION_BUTTON_WIDTH * s;

        let close_btn = rect(width_px - cap_w, 0.0, width_px, tab_strip_h);
        let max_btn = rect(width_px - cap_w * 2.0, 0.0, width_px - cap_w, tab_strip_h);
        let min_btn = rect(
            width_px - cap_w * 3.0,
            0.0,
            width_px - cap_w * 2.0,
            tab_strip_h,
        );

        let left_brand_pad = 36.0 * s;
        let new_tab_size = NEW_TAB_BUTTON_SIZE * s;
        let avail_for_tabs =
            (min_btn.left - left_brand_pad - new_tab_size - 24.0 * s).max(TAB_MIN_WIDTH * s);
        let gap = TAB_GAP * s;
        let count = tab_count.max(1) as f32;
        let raw_tab_w = (avail_for_tabs - gap * (count - 1.0)) / count;
        let tab_w = raw_tab_w.clamp(TAB_MIN_WIDTH * s, TAB_MAX_WIDTH * s);

        let mut tab_rects = Vec::with_capacity(tab_count);
        let mut tab_close_rects = Vec::with_capacity(tab_count);
        let mut x = left_brand_pad;
        let tab_top = 6.0 * s;
        let tab_bottom = tab_strip_h;
        for _ in 0..tab_count {
            let tr = rect(x, tab_top, x + tab_w, tab_bottom);
            let c_size = 18.0 * s;
            let cx = tr.right - 8.0 * s - c_size;
            let cy = (tab_top + tab_bottom - c_size) * 0.5;
            tab_rects.push(tr);
            tab_close_rects.push(rect(cx, cy, cx + c_size, cy + c_size));
            x += tab_w + gap;
        }

        let new_tab_y = (tab_top + tab_bottom - new_tab_size) * 0.5;
        let new_tab_btn = rect(x + 2.0 * s, new_tab_y, x + 2.0 * s + new_tab_size, new_tab_y + new_tab_size);

        // Toolbar row
        let tb_top = tab_strip_h;
        let btn_s = 30.0 * s;
        let btn_y = tb_top + (toolbar_h - btn_s) * 0.5;
        let pad_x = 10.0 * s;

        let back_btn = rect(pad_x, btn_y, pad_x + btn_s, btn_y + btn_s);
        let fwd_btn = rect(back_btn.right + 4.0 * s, btn_y, back_btn.right + 4.0 * s + btn_s, btn_y + btn_s);
        let reload_btn = rect(fwd_btn.right + 4.0 * s, btn_y, fwd_btn.right + 4.0 * s + btn_s, btn_y + btn_s);

        let settings_btn = rect(width_px - pad_x - btn_s, btn_y, width_px - pad_x, btn_y + btn_s);
        let shield_w = 68.0 * s;
        let shield_btn = rect(
            settings_btn.left - 6.0 * s - shield_w,
            btn_y,
            settings_btn.left - 6.0 * s,
            btn_y + btn_s,
        );
        let bookmark_btn = rect(
            shield_btn.left - 6.0 * s - btn_s,
            btn_y,
            shield_btn.left - 6.0 * s,
            btn_y + btn_s,
        );
        let history_btn = rect(
            bookmark_btn.left - 4.0 * s - btn_s,
            btn_y,
            bookmark_btn.left - 4.0 * s,
            btn_y + btn_s,
        );
        let downloads_btn = rect(
            history_btn.left - 4.0 * s - btn_s,
            btn_y,
            history_btn.left - 4.0 * s,
            btn_y + btn_s,
        );
        let incognito_btn = rect(
            downloads_btn.left - 4.0 * s - btn_s,
            btn_y,
            downloads_btn.left - 4.0 * s,
            btn_y + btn_s,
        );
        let potato_btn = rect(
            incognito_btn.left - 4.0 * s - btn_s,
            btn_y,
            incognito_btn.left - 4.0 * s,
            btn_y + btn_s,
        );

        let omni_left = reload_btn.right + 10.0 * s;
        let omni_right = (potato_btn.left - 8.0 * s).max(omni_left + 80.0 * s);
        let omnibox_rect = rect(omni_left, btn_y, omni_right, btn_y + btn_s);

        let edit_pad_x = 14.0 * s;
        let edit_h = (20.0 * s).round() as i32;
        let edit_y = ((omnibox_rect.top + omnibox_rect.bottom) * 0.5) as i32 - edit_h / 2;
        let omnibox_edit_rect = (
            (omnibox_rect.left + edit_pad_x) as i32,
            edit_y,
            (omnibox_rect.right - omnibox_rect.left - edit_pad_x * 2.0).max(20.0) as i32,
            edit_h,
        );

        Self {
            width: width_px,
            scale: s,
            tab_strip_h,
            toolbar_h,
            total_chrome_h,
            min_btn,
            max_btn,
            close_btn,
            tab_rects,
            tab_close_rects,
            new_tab_btn,
            back_btn,
            fwd_btn,
            reload_btn,
            omnibox_rect,
            omnibox_edit_rect,
            potato_btn,
            incognito_btn,
            downloads_btn,
            history_btn,
            bookmark_btn,
            shield_btn,
            settings_btn,
        }
    }

    pub fn hit_test(&self, x: f32, y: f32) -> HitTarget {
        if hit(self.close_btn, x, y) {
            return HitTarget::CloseWindowButton;
        }
        if hit(self.max_btn, x, y) {
            return HitTarget::MaxButton;
        }
        if hit(self.min_btn, x, y) {
            return HitTarget::MinButton;
        }
        if hit(self.new_tab_btn, x, y) {
            return HitTarget::NewTabButton;
        }
        for (i, cr) in self.tab_close_rects.iter().enumerate() {
            if hit(*cr, x, y) {
                return HitTarget::TabClose(i);
            }
        }
        for (i, tr) in self.tab_rects.iter().enumerate() {
            if hit(*tr, x, y) {
                return HitTarget::Tab(i);
            }
        }
        if y < self.tab_strip_h {
            return HitTarget::CaptionDrag;
        }
        if hit(self.back_btn, x, y) {
            return HitTarget::BackButton;
        }
        if hit(self.fwd_btn, x, y) {
            return HitTarget::ForwardButton;
        }
        if hit(self.reload_btn, x, y) {
            return HitTarget::ReloadButton;
        }
        if hit(self.settings_btn, x, y) {
            return HitTarget::SettingsButton;
        }
        if hit(self.shield_btn, x, y) {
            return HitTarget::ShieldButton;
        }
        if hit(self.bookmark_btn, x, y) {
            return HitTarget::BookmarkButton;
        }
        if hit(self.history_btn, x, y) {
            return HitTarget::HistoryButton;
        }
        if hit(self.downloads_btn, x, y) {
            return HitTarget::DownloadsButton;
        }
        if hit(self.incognito_btn, x, y) {
            return HitTarget::IncognitoButton;
        }
        if hit(self.potato_btn, x, y) {
            return HitTarget::PotatoButton;
        }
        if hit(self.omnibox_rect, x, y) {
            return HitTarget::Omnibox;
        }
        HitTarget::None
    }
}

pub struct ChromeDrawState<'a> {
    pub palette: Palette,
    pub tabs: &'a [Tab],
    pub active_index: usize,
    pub hover: HitTarget,
    pub is_maximized: bool,
    pub window_height: f32,
    pub omnibox_focused: f32,
    pub load_progress: f32,
    pub load_bar_alpha: f32,
    pub shield_paused_site: bool,
    pub shield_pulse: f32,
    pub active_blocked_count: u64,
    pub active_is_bookmarked: bool,
    pub potato_mode: bool,
    pub warp_active: bool,
    pub update_available: bool,
    pub incognito: bool,
    pub dragging_tab: Option<usize>,
    pub drag_offset_x: f32,
}

pub fn render_chrome(renderer: &mut GpuRenderer, layout: &ChromeLayout, state: &ChromeDrawState<'_>) {
    let Some((target, brush)) = renderer.begin_draw() else {
        return;
    };
    let s = layout.scale;
    let p = state.palette;

    // Fill content area with theme background so switching to an initializing
    // tab never exposes uninitialized black pixels (WS_CLIPCHILDREN keeps
    // visible WebView2 controllers excluded from this paint).
    if state.window_height > layout.total_chrome_h {
        GpuRenderer::fill_rect(
            target,
            brush,
            rect(0.0, layout.total_chrome_h, layout.width, state.window_height),
            p.tab_strip_bg,
        );
    }

    // Backgrounds
    GpuRenderer::fill_rect(
        target,
        brush,
        rect(0.0, 0.0, layout.width, layout.tab_strip_h),
        p.tab_strip_bg,
    );
    GpuRenderer::fill_rect(
        target,
        brush,
        rect(0.0, layout.tab_strip_h, layout.width, layout.total_chrome_h),
        p.toolbar_bg,
    );

    // Subtle Rhombus brand emblem in top-left of tab strip (violet in Incognito mode)
    let emblem_color = if state.incognito {
        crate::theme::Rgba::hex(0xA855F7, 1.0)
    } else {
        p.accent
    };
    GpuRenderer::draw_rhombus_mark(
        target,
        brush,
        18.0 * s,
        layout.tab_strip_h * 0.5 + 1.0 * s,
        6.5 * s,
        emblem_color,
    );

    // Tabs — draw non-dragged tabs first, then the dragged tab on top so it
    // slides smoothly across neighbors.
    let draw_tab = |i: usize,
                    tab: &Tab,
                    target: &windows::Win32::Graphics::Direct2D::ID2D1HwndRenderTarget,
                    brush: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush| {
        let Some(&base_tr) = layout.tab_rects.get(i) else {
            return;
        };
        let ox = if state.dragging_tab == Some(i) {
            state.drag_offset_x
        } else {
            tab.x_offset.value
        };
        let tr = rect(base_tr.left + ox, base_tr.top, base_tr.right + ox, base_tr.bottom);
        let is_active = i == state.active_index;
        let bg = if is_active {
            p.tab_active_bg
        } else {
            p.tab_strip_bg.lerp(p.tab_hover_bg, tab.hover_anim.value)
        };

        if is_active || tab.hover_anim.value > 0.01 || state.dragging_tab == Some(i) {
            GpuRenderer::fill_rounded_rect(target, brush, tr, 8.0 * s, bg);
            if is_active {
                // Square off bottom corners so active tab blends seamlessly into toolbar
                GpuRenderer::fill_rect(
                    target,
                    brush,
                    rect(tr.left, tr.bottom - 8.0 * s, tr.right, tr.bottom),
                    p.tab_active_bg,
                );
            }
        }

        // Subtle sleeping-tab dot indicator when suspended/discarded
        let text_left = if matches!(tab.memory_state, TabMemoryState::Suspended | TabMemoryState::Discarded) {
            let dot = rect(tr.left + 10.0 * s, (tr.top + tr.bottom) * 0.5 - 3.0 * s, tr.left + 16.0 * s, (tr.top + tr.bottom) * 0.5 + 3.0 * s);
            GpuRenderer::fill_rounded_rect(target, brush, dot, 3.0 * s, p.text_muted);
            tr.left + 22.0 * s
        } else {
            tr.left + 12.0 * s
        };

        let base_cr = layout.tab_close_rects[i];
        let cr = rect(base_cr.left + ox, base_cr.top, base_cr.right + ox, base_cr.bottom);
        let text_rect = rect(text_left, tr.top, cr.left - 4.0 * s, tr.bottom);
        let text_color = if is_active {
            p.tab_active_text
        } else {
            p.tab_inactive_text
        };
        let format = if is_active {
            &renderer.font_ui_semibold
        } else {
            &renderer.font_ui
        };
        GpuRenderer::draw_text(target, brush, format, tab.display_title(), text_rect, text_color);

        // Close button
        if tab.close_hover_anim.value > 0.01 {
            let cbg = p.toolbar_bg.lerp(p.icon_hover_bg, tab.close_hover_anim.value);
            GpuRenderer::fill_rounded_rect(target, brush, cr, 4.0 * s, cbg);
        }
        GpuRenderer::draw_text(target, brush, &renderer.font_badge, "×", cr, text_color);
    };
    for (i, tab) in state.tabs.iter().enumerate() {
        if state.dragging_tab != Some(i) {
            draw_tab(i, tab, target, brush);
        }
    }
    if let Some(di) = state.dragging_tab {
        if let Some(tab) = state.tabs.get(di) {
            draw_tab(di, tab, target, brush);
        }
    }

    // New Tab (+) button
    if state.hover == HitTarget::NewTabButton {
        GpuRenderer::fill_rounded_rect(target, brush, layout.new_tab_btn, 6.0 * s, p.icon_hover_bg);
    }
    GpuRenderer::draw_text(
        target,
        brush,
        &renderer.font_badge,
        "+",
        layout.new_tab_btn,
        p.icon_color,
    );

    // Caption buttons (Min / Max / Close)
    if state.hover == HitTarget::MinButton {
        GpuRenderer::fill_rect(target, brush, layout.min_btn, p.icon_hover_bg);
    }
    if state.hover == HitTarget::MaxButton {
        GpuRenderer::fill_rect(target, brush, layout.max_btn, p.icon_hover_bg);
    }
    if state.hover == HitTarget::CloseWindowButton {
        GpuRenderer::fill_rect(target, brush, layout.close_btn, p.close_hover_bg);
    }
    let close_fg = if state.hover == HitTarget::CloseWindowButton {
        p.close_hover_fg
    } else {
        p.icon_color
    };
    GpuRenderer::draw_text(target, brush, &renderer.font_icon, "\u{E921}", layout.min_btn, p.icon_color);
    let max_glyph = if state.is_maximized { "\u{E923}" } else { "\u{E922}" };
    GpuRenderer::draw_text(target, brush, &renderer.font_icon, max_glyph, layout.max_btn, p.icon_color);
    GpuRenderer::draw_text(target, brush, &renderer.font_icon, "\u{E8BB}", layout.close_btn, close_fg);

    // Toolbar nav buttons
    let active_tab = state.tabs.get(state.active_index);
    let can_back = active_tab.map(|t| t.can_go_back).unwrap_or(false);
    let can_fwd = active_tab.map(|t| t.can_go_forward).unwrap_or(false);
    let is_loading = active_tab.map(|t| t.is_loading).unwrap_or(false);

    if state.hover == HitTarget::BackButton && can_back {
        GpuRenderer::fill_rounded_rect(target, brush, layout.back_btn, 15.0 * s, p.icon_hover_bg);
    }
    if state.hover == HitTarget::ForwardButton && can_fwd {
        GpuRenderer::fill_rounded_rect(target, brush, layout.fwd_btn, 15.0 * s, p.icon_hover_bg);
    }
    if state.hover == HitTarget::ReloadButton {
        GpuRenderer::fill_rounded_rect(target, brush, layout.reload_btn, 15.0 * s, p.icon_hover_bg);
    }

    GpuRenderer::draw_text(
        target,
        brush,
        &renderer.font_icon,
        "\u{E72B}",
        layout.back_btn,
        if can_back { p.icon_color } else { p.icon_disabled },
    );
    GpuRenderer::draw_text(
        target,
        brush,
        &renderer.font_icon,
        "\u{E72A}",
        layout.fwd_btn,
        if can_fwd { p.icon_color } else { p.icon_disabled },
    );
    GpuRenderer::draw_text(
        target,
        brush,
        &renderer.font_icon,
        if is_loading { "\u{E711}" } else { "\u{E72C}" },
        layout.reload_btn,
        p.icon_color,
    );

    // Omnibox rounded pill with smooth animated focus ring
    let omni_bg = p.omnibox_bg.lerp(p.omnibox_focus_bg, state.omnibox_focused);
    let omni_border = p.omnibox_border.lerp(p.accent, state.omnibox_focused);
    GpuRenderer::fill_rounded_rect(target, brush, layout.omnibox_rect, 15.0 * s, omni_bg);
    GpuRenderer::stroke_rounded_rect(
        target,
        brush,
        layout.omnibox_rect,
        15.0 * s,
        omni_border,
        if state.omnibox_focused > 0.1 { 1.5 * s } else { 1.0 * s },
    );

    // Potato PC mode toggle button (actual color emoji)
    if state.potato_mode {
        GpuRenderer::fill_rounded_rect(
            target,
            brush,
            layout.potato_btn,
            15.0 * s,
            crate::theme::Rgba::hex(0xD97706, 0.28),
        );
        GpuRenderer::stroke_rounded_rect(
            target,
            brush,
            layout.potato_btn,
            15.0 * s,
            crate::theme::Rgba::hex(0xF59E0B, 0.75),
            1.2 * s,
        );
    } else if state.hover == HitTarget::PotatoButton {
        GpuRenderer::fill_rounded_rect(target, brush, layout.potato_btn, 15.0 * s, p.icon_hover_bg);
    }
    GpuRenderer::draw_color_emoji(
        target,
        brush,
        &renderer.font_emoji,
        "🥔",
        layout.potato_btn,
        p.icon_color,
    );

    // Incognito button (lock/privacy glyph)
    let inc_color = crate::theme::Rgba::hex(0xA855F7, 1.0);
    if state.incognito {
        GpuRenderer::fill_rounded_rect(
            target,
            brush,
            layout.incognito_btn,
            15.0 * s,
            crate::theme::Rgba::hex(0xA855F7, 0.22),
        );
        GpuRenderer::stroke_rounded_rect(
            target,
            brush,
            layout.incognito_btn,
            15.0 * s,
            crate::theme::Rgba::hex(0xA855F7, 0.72),
            1.2 * s,
        );
    } else if state.hover == HitTarget::IncognitoButton {
        GpuRenderer::fill_rounded_rect(target, brush, layout.incognito_btn, 15.0 * s, p.icon_hover_bg);
    }
    GpuRenderer::draw_text(
        target,
        brush,
        &renderer.font_icon,
        "\u{E72E}",
        layout.incognito_btn,
        if state.incognito { inc_color } else { p.icon_color },
    );

    // Downloads button (down-arrow tray glyph)
    if state.hover == HitTarget::DownloadsButton {
        GpuRenderer::fill_rounded_rect(target, brush, layout.downloads_btn, 15.0 * s, p.icon_hover_bg);
    }
    GpuRenderer::draw_text(
        target,
        brush,
        &renderer.font_icon,
        "\u{E896}",
        layout.downloads_btn,
        p.icon_color,
    );

    // History button (clock glyph)
    if state.hover == HitTarget::HistoryButton {
        GpuRenderer::fill_rounded_rect(target, brush, layout.history_btn, 15.0 * s, p.icon_hover_bg);
    }
    GpuRenderer::draw_text(
        target,
        brush,
        &renderer.font_icon,
        "\u{E81C}",
        layout.history_btn,
        p.icon_color,
    );

    // Bookmark star button
    if state.hover == HitTarget::BookmarkButton {
        GpuRenderer::fill_rounded_rect(target, brush, layout.bookmark_btn, 15.0 * s, p.icon_hover_bg);
    }
    GpuRenderer::draw_text(
        target,
        brush,
        &renderer.font_icon,
        if state.active_is_bookmarked { "\u{E735}" } else { "\u{E734}" },
        layout.bookmark_btn,
        if state.active_is_bookmarked { p.accent } else { p.icon_color },
    );

    // Adblock Shield pill with live blocked counter & pulse
    let shield_bg = if state.hover == HitTarget::ShieldButton {
        p.icon_hover_bg
    } else {
        p.shield_bg
    };
    let shield_color = if state.shield_paused_site {
        p.shield_paused
    } else {
        p.shield_active
    };
    GpuRenderer::fill_rounded_rect(target, brush, layout.shield_btn, 15.0 * s, shield_bg);
    if state.shield_pulse > 0.01 && !state.shield_paused_site {
        let mut ring_color = p.shield_active;
        ring_color.a = state.shield_pulse * 0.7;
        GpuRenderer::stroke_rounded_rect(
            target,
            brush,
            layout.shield_btn,
            15.0 * s,
            ring_color,
            1.5 * s,
        );
    }
    let shield_label = if state.shield_paused_site {
        "OFF".to_string()
    } else {
        format!("◆ {}", state.active_blocked_count)
    };
    GpuRenderer::draw_text(
        target,
        brush,
        &renderer.font_badge,
        &shield_label,
        layout.shield_btn,
        shield_color,
    );

    // Settings gear button
    if state.hover == HitTarget::SettingsButton {
        GpuRenderer::fill_rounded_rect(target, brush, layout.settings_btn, 15.0 * s, p.icon_hover_bg);
    }
    GpuRenderer::draw_text(
        target,
        brush,
        &renderer.font_icon,
        "\u{E713}",
        layout.settings_btn,
        p.icon_color,
    );
    if state.update_available || state.warp_active {
        let dot_r = 3.4 * s;
        let cx = layout.settings_btn.right - 5.0 * s;
        let cy = layout.settings_btn.top + 5.0 * s;
        let dot_color = if state.update_available {
            p.accent
        } else {
            p.shield_active
        };
        GpuRenderer::fill_rounded_rect(
            target,
            brush,
            rect(cx - dot_r, cy - dot_r, cx + dot_r, cy + dot_r),
            dot_r,
            dot_color,
        );
    }

    // Bottom hairline separator
    GpuRenderer::draw_line(
        target,
        brush,
        0.0,
        layout.total_chrome_h - 0.5,
        layout.width,
        layout.total_chrome_h - 0.5,
        p.separator,
        1.0,
    );

    // Smooth animated loading progress bar
    if state.load_bar_alpha > 0.01 {
        let mut bar_color = p.accent;
        bar_color.a = state.load_bar_alpha;
        let bar_w = layout.width * state.load_progress.clamp(0.0, 1.0);
        GpuRenderer::fill_rect(
            target,
            brush,
            rect(0.0, layout.total_chrome_h - 2.0 * s, bar_w, layout.total_chrome_h),
            bar_color,
        );
    }

    renderer.end_draw();
}

#[inline]
fn rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

#[inline]
fn hit(r: D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}
