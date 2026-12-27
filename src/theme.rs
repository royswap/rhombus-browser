//! Theme detection (Windows System Dark/Light) and color palette tokens.

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW,
};
use windows::core::w;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const fn hex(hex: u32, alpha: f32) -> Self {
        let r = ((hex >> 16) & 0xFF) as f32 / 255.0;
        let g = ((hex >> 8) & 0xFF) as f32 / 255.0;
        let b = (hex & 0xFF) as f32 / 255.0;
        Self { r, g, b, a: alpha }
    }

    pub const fn to_d2d(self) -> D2D1_COLOR_F {
        D2D1_COLOR_F {
            r: self.r,
            g: self.g,
            b: self.b,
            a: self.a,
        }
    }

    pub fn to_colorref(self) -> u32 {
        let r = (self.r.clamp(0.0, 1.0) * 255.0).round() as u32;
        let g = (self.g.clamp(0.0, 1.0) * 255.0).round() as u32;
        let b = (self.b.clamp(0.0, 1.0) * 255.0).round() as u32;
        r | (g << 8) | (b << 16)
    }

    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self {
            r: self.r + (other.r - self.r) * t,
            g: self.g + (other.g - self.g) * t,
            b: self.b + (other.b - self.b) * t,
            a: self.a + (other.a - self.a) * t,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub mode: ThemeMode,
    pub tab_strip_bg: Rgba,
    pub toolbar_bg: Rgba,
    pub tab_active_bg: Rgba,
    pub tab_hover_bg: Rgba,
    pub tab_inactive_text: Rgba,
    pub tab_active_text: Rgba,
    pub icon_color: Rgba,
    pub icon_disabled: Rgba,
    pub icon_hover_bg: Rgba,
    pub omnibox_bg: Rgba,
    pub omnibox_focus_bg: Rgba,
    pub omnibox_border: Rgba,
    pub text_primary: Rgba,
    pub text_muted: Rgba,
    pub separator: Rgba,
    pub accent: Rgba,
    pub shield_active: Rgba,
    pub shield_paused: Rgba,
    pub shield_bg: Rgba,
    pub close_hover_bg: Rgba,
    pub close_hover_fg: Rgba,
}

impl Palette {
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self {
                mode,
                tab_strip_bg: Rgba::hex(0x181A1F, 1.0),
                toolbar_bg: Rgba::hex(0x23262E, 1.0),
                tab_active_bg: Rgba::hex(0x23262E, 1.0),
                tab_hover_bg: Rgba::hex(0x282C35, 1.0),
                tab_inactive_text: Rgba::hex(0xA4AABB, 1.0),
                tab_active_text: Rgba::hex(0xF1F3F7, 1.0),
                icon_color: Rgba::hex(0xCFD5E2, 1.0),
                icon_disabled: Rgba::hex(0x5B6272, 1.0),
                icon_hover_bg: Rgba::hex(0x323744, 1.0),
                omnibox_bg: Rgba::hex(0x17191E, 1.0),
                omnibox_focus_bg: Rgba::hex(0x14161A, 1.0),
                omnibox_border: Rgba::hex(0x343946, 1.0),
                text_primary: Rgba::hex(0xECEFF4, 1.0),
                text_muted: Rgba::hex(0x8891A5, 1.0),
                separator: Rgba::hex(0x303440, 1.0),
                accent: Rgba::hex(0x5B9BFF, 1.0),
                shield_active: Rgba::hex(0x3ED598, 1.0),
                shield_paused: Rgba::hex(0x9BA3B4, 1.0),
                shield_bg: Rgba::hex(0x2D323E, 1.0),
                close_hover_bg: Rgba::hex(0xE81123, 1.0),
                close_hover_fg: Rgba::hex(0xFFFFFF, 1.0),
            },
            ThemeMode::Light => Self {
                mode,
                tab_strip_bg: Rgba::hex(0xDDE3EC, 1.0),
                toolbar_bg: Rgba::hex(0xF7F9FC, 1.0),
                tab_active_bg: Rgba::hex(0xF7F9FC, 1.0),
                tab_hover_bg: Rgba::hex(0xE7ECF4, 1.0),
                tab_inactive_text: Rgba::hex(0x525B6B, 1.0),
                tab_active_text: Rgba::hex(0x191D24, 1.0),
                icon_color: Rgba::hex(0x313846, 1.0),
                icon_disabled: Rgba::hex(0xB4BDCB, 1.0),
                icon_hover_bg: Rgba::hex(0xE3E8F0, 1.0),
                omnibox_bg: Rgba::hex(0xE9EEF6, 1.0),
                omnibox_focus_bg: Rgba::hex(0xFFFFFF, 1.0),
                omnibox_border: Rgba::hex(0xCFD7E5, 1.0),
                text_primary: Rgba::hex(0x181B22, 1.0),
                text_muted: Rgba::hex(0x667085, 1.0),
                separator: Rgba::hex(0xD3DAE6, 1.0),
                accent: Rgba::hex(0x2563EB, 1.0),
                shield_active: Rgba::hex(0x0D9F6E, 1.0),
                shield_paused: Rgba::hex(0x6B7280, 1.0),
                shield_bg: Rgba::hex(0xE4EAF3, 1.0),
                close_hover_bg: Rgba::hex(0xE81123, 1.0),
                close_hover_fg: Rgba::hex(0xFFFFFF, 1.0),
            },
        }
    }
}

/// Reads the Windows user theme preference from the registry.
/// Falls back to Dark mode if the key cannot be read.
pub fn detect_system_theme() -> ThemeMode {
    let mut value: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    if status.is_ok() && value != 0 {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    }
}

/// Chrome layout constants in logical pixels (96 DPI).
pub const TAB_STRIP_HEIGHT: f32 = 38.0;
pub const TOOLBAR_HEIGHT: f32 = 44.0;
pub const CHROME_HEIGHT: f32 = TAB_STRIP_HEIGHT + TOOLBAR_HEIGHT;
pub const CAPTION_BUTTON_WIDTH: f32 = 46.0;
pub const TAB_MIN_WIDTH: f32 = 64.0;
pub const TAB_MAX_WIDTH: f32 = 228.0;
pub const TAB_GAP: f32 = 4.0;
pub const NEW_TAB_BUTTON_SIZE: f32 = 28.0;
