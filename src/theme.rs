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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemePreset {
    System,
    Dark,
    Light,
    Nord,
    Catppuccin,
    Synthwave,
    Forest,
    Solarized,
    Rose,
}

impl ThemePreset {
    pub const ALL: [ThemePreset; 9] = [
        ThemePreset::System,
        ThemePreset::Dark,
        ThemePreset::Light,
        ThemePreset::Nord,
        ThemePreset::Catppuccin,
        ThemePreset::Synthwave,
        ThemePreset::Forest,
        ThemePreset::Solarized,
        ThemePreset::Rose,
    ];

    pub fn from_id(id: &str) -> Self {
        match id.trim().to_ascii_lowercase().as_str() {
            "dark" => Self::Dark,
            "light" => Self::Light,
            "nord" => Self::Nord,
            "catppuccin" => Self::Catppuccin,
            "synthwave" => Self::Synthwave,
            "forest" => Self::Forest,
            "solarized" => Self::Solarized,
            "rose" => Self::Rose,
            _ => Self::System,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Dark => "dark",
            Self::Light => "light",
            Self::Nord => "nord",
            Self::Catppuccin => "catppuccin",
            Self::Synthwave => "synthwave",
            Self::Forest => "forest",
            Self::Solarized => "solarized",
            Self::Rose => "rose",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Dark => "Obsidian Dark",
            Self::Light => "Crisp Light",
            Self::Nord => "Nord Frost",
            Self::Catppuccin => "Catppuccin Mocha",
            Self::Synthwave => "Synthwave Neon",
            Self::Forest => "Evergreen",
            Self::Solarized => "Solarized Light",
            Self::Rose => "Rosé Pine",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::System => "Follow Windows",
            Self::Dark => "Classic slate dark",
            Self::Light => "Clean bright white",
            Self::Nord => "Arctic blue-gray",
            Self::Catppuccin => "Cozy pastel dark",
            Self::Synthwave => "Indigo & neon pink",
            Self::Forest => "Deep pine emerald",
            Self::Solarized => "Warm cream paper",
            Self::Rose => "Muted plum & rose",
        }
    }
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

    pub fn to_css_hex(self) -> String {
        let r = (self.r.clamp(0.0, 1.0) * 255.0).round() as u8;
        let g = (self.g.clamp(0.0, 1.0) * 255.0).round() as u8;
        let b = (self.b.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!("#{r:02X}{g:02X}{b:02X}")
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
    pub fn for_preset(preset: ThemePreset) -> Self {
        match preset {
            ThemePreset::System => Self::for_mode(detect_system_theme()),
            ThemePreset::Dark => Self::for_mode(ThemeMode::Dark),
            ThemePreset::Light => Self::for_mode(ThemeMode::Light),
            ThemePreset::Nord => Self {
                mode: ThemeMode::Dark,
                tab_strip_bg: Rgba::hex(0x2E3440, 1.0),
                toolbar_bg: Rgba::hex(0x3B4252, 1.0),
                tab_active_bg: Rgba::hex(0x3B4252, 1.0),
                tab_hover_bg: Rgba::hex(0x434C5E, 1.0),
                tab_inactive_text: Rgba::hex(0xB8C2D4, 1.0),
                tab_active_text: Rgba::hex(0xECEFF4, 1.0),
                icon_color: Rgba::hex(0xD8DEE9, 1.0),
                icon_disabled: Rgba::hex(0x616E88, 1.0),
                icon_hover_bg: Rgba::hex(0x4C566A, 1.0),
                omnibox_bg: Rgba::hex(0x2A303B, 1.0),
                omnibox_focus_bg: Rgba::hex(0x242933, 1.0),
                omnibox_border: Rgba::hex(0x4C566A, 1.0),
                text_primary: Rgba::hex(0xECEFF4, 1.0),
                text_muted: Rgba::hex(0x9BA6BA, 1.0),
                separator: Rgba::hex(0x434C5E, 1.0),
                accent: Rgba::hex(0x88C0D0, 1.0),
                shield_active: Rgba::hex(0xA3BE8C, 1.0),
                shield_paused: Rgba::hex(0x9BA6BA, 1.0),
                shield_bg: Rgba::hex(0x434C5E, 1.0),
                close_hover_bg: Rgba::hex(0xBF616A, 1.0),
                close_hover_fg: Rgba::hex(0xFFFFFF, 1.0),
            },
            ThemePreset::Catppuccin => Self {
                mode: ThemeMode::Dark,
                tab_strip_bg: Rgba::hex(0x181825, 1.0),
                toolbar_bg: Rgba::hex(0x1E1E2E, 1.0),
                tab_active_bg: Rgba::hex(0x1E1E2E, 1.0),
                tab_hover_bg: Rgba::hex(0x29293D, 1.0),
                tab_inactive_text: Rgba::hex(0xA6ADC8, 1.0),
                tab_active_text: Rgba::hex(0xCDD6F4, 1.0),
                icon_color: Rgba::hex(0xBAC2DE, 1.0),
                icon_disabled: Rgba::hex(0x585B70, 1.0),
                icon_hover_bg: Rgba::hex(0x313244, 1.0),
                omnibox_bg: Rgba::hex(0x14141F, 1.0),
                omnibox_focus_bg: Rgba::hex(0x11111B, 1.0),
                omnibox_border: Rgba::hex(0x45475A, 1.0),
                text_primary: Rgba::hex(0xCDD6F4, 1.0),
                text_muted: Rgba::hex(0x9399B2, 1.0),
                separator: Rgba::hex(0x313244, 1.0),
                accent: Rgba::hex(0xCBA6F7, 1.0),
                shield_active: Rgba::hex(0xA6E3A1, 1.0),
                shield_paused: Rgba::hex(0x9399B2, 1.0),
                shield_bg: Rgba::hex(0x313244, 1.0),
                close_hover_bg: Rgba::hex(0xF38BA8, 1.0),
                close_hover_fg: Rgba::hex(0x11111B, 1.0),
            },
            ThemePreset::Synthwave => Self {
                mode: ThemeMode::Dark,
                tab_strip_bg: Rgba::hex(0x17122B, 1.0),
                toolbar_bg: Rgba::hex(0x211A3D, 1.0),
                tab_active_bg: Rgba::hex(0x211A3D, 1.0),
                tab_hover_bg: Rgba::hex(0x2D2352, 1.0),
                tab_inactive_text: Rgba::hex(0xB3A4D6, 1.0),
                tab_active_text: Rgba::hex(0xF8F1FF, 1.0),
                icon_color: Rgba::hex(0xE0D4FF, 1.0),
                icon_disabled: Rgba::hex(0x5E5180, 1.0),
                icon_hover_bg: Rgba::hex(0x382B66, 1.0),
                omnibox_bg: Rgba::hex(0x140E26, 1.0),
                omnibox_focus_bg: Rgba::hex(0x100A1F, 1.0),
                omnibox_border: Rgba::hex(0x4E3A85, 1.0),
                text_primary: Rgba::hex(0xF8F1FF, 1.0),
                text_muted: Rgba::hex(0xA896D4, 1.0),
                separator: Rgba::hex(0x3E2F6E, 1.0),
                accent: Rgba::hex(0xFF4ECD, 1.0),
                shield_active: Rgba::hex(0x36F9F6, 1.0),
                shield_paused: Rgba::hex(0x9D8BC2, 1.0),
                shield_bg: Rgba::hex(0x302459, 1.0),
                close_hover_bg: Rgba::hex(0xFF2A6D, 1.0),
                close_hover_fg: Rgba::hex(0xFFFFFF, 1.0),
            },
            ThemePreset::Forest => Self {
                mode: ThemeMode::Dark,
                tab_strip_bg: Rgba::hex(0x131F1A, 1.0),
                toolbar_bg: Rgba::hex(0x1B2B24, 1.0),
                tab_active_bg: Rgba::hex(0x1B2B24, 1.0),
                tab_hover_bg: Rgba::hex(0x23382F, 1.0),
                tab_inactive_text: Rgba::hex(0x9EB8AC, 1.0),
                tab_active_text: Rgba::hex(0xE8F3EE, 1.0),
                icon_color: Rgba::hex(0xCBE0D6, 1.0),
                icon_disabled: Rgba::hex(0x4E695D, 1.0),
                icon_hover_bg: Rgba::hex(0x2A4237, 1.0),
                omnibox_bg: Rgba::hex(0x101A16, 1.0),
                omnibox_focus_bg: Rgba::hex(0x0D1512, 1.0),
                omnibox_border: Rgba::hex(0x334F43, 1.0),
                text_primary: Rgba::hex(0xE8F3EE, 1.0),
                text_muted: Rgba::hex(0x88A698, 1.0),
                separator: Rgba::hex(0x2A4036, 1.0),
                accent: Rgba::hex(0x34D399, 1.0),
                shield_active: Rgba::hex(0x6EE7B7, 1.0),
                shield_paused: Rgba::hex(0x88A698, 1.0),
                shield_bg: Rgba::hex(0x263B32, 1.0),
                close_hover_bg: Rgba::hex(0xE05252, 1.0),
                close_hover_fg: Rgba::hex(0xFFFFFF, 1.0),
            },
            ThemePreset::Solarized => Self {
                mode: ThemeMode::Light,
                tab_strip_bg: Rgba::hex(0xEEE8D5, 1.0),
                toolbar_bg: Rgba::hex(0xFDF6E3, 1.0),
                tab_active_bg: Rgba::hex(0xFDF6E3, 1.0),
                tab_hover_bg: Rgba::hex(0xE5DEC9, 1.0),
                tab_inactive_text: Rgba::hex(0x657B83, 1.0),
                tab_active_text: Rgba::hex(0x073642, 1.0),
                icon_color: Rgba::hex(0x586E75, 1.0),
                icon_disabled: Rgba::hex(0xB9B5A3, 1.0),
                icon_hover_bg: Rgba::hex(0xE6DFC8, 1.0),
                omnibox_bg: Rgba::hex(0xF3EDDA, 1.0),
                omnibox_focus_bg: Rgba::hex(0xFFFDF5, 1.0),
                omnibox_border: Rgba::hex(0xD5CEB8, 1.0),
                text_primary: Rgba::hex(0x073642, 1.0),
                text_muted: Rgba::hex(0x839496, 1.0),
                separator: Rgba::hex(0xDCD5BE, 1.0),
                accent: Rgba::hex(0x268BD2, 1.0),
                shield_active: Rgba::hex(0x2AA198, 1.0),
                shield_paused: Rgba::hex(0x93A1A1, 1.0),
                shield_bg: Rgba::hex(0xEAE3CE, 1.0),
                close_hover_bg: Rgba::hex(0xDC322F, 1.0),
                close_hover_fg: Rgba::hex(0xFFFFFF, 1.0),
            },
            ThemePreset::Rose => Self {
                mode: ThemeMode::Dark,
                tab_strip_bg: Rgba::hex(0x191724, 1.0),
                toolbar_bg: Rgba::hex(0x232033, 1.0),
                tab_active_bg: Rgba::hex(0x232033, 1.0),
                tab_hover_bg: Rgba::hex(0x2C2840, 1.0),
                tab_inactive_text: Rgba::hex(0x908CAA, 1.0),
                tab_active_text: Rgba::hex(0xE0DEF4, 1.0),
                icon_color: Rgba::hex(0xC9C5E0, 1.0),
                icon_disabled: Rgba::hex(0x555169, 1.0),
                icon_hover_bg: Rgba::hex(0x36314D, 1.0),
                omnibox_bg: Rgba::hex(0x15131F, 1.0),
                omnibox_focus_bg: Rgba::hex(0x12101A, 1.0),
                omnibox_border: Rgba::hex(0x403D52, 1.0),
                text_primary: Rgba::hex(0xE0DEF4, 1.0),
                text_muted: Rgba::hex(0x908CAA, 1.0),
                separator: Rgba::hex(0x36324A, 1.0),
                accent: Rgba::hex(0xEBBCBA, 1.0),
                shield_active: Rgba::hex(0x9CCFD8, 1.0),
                shield_paused: Rgba::hex(0x908CAA, 1.0),
                shield_bg: Rgba::hex(0x2E2A42, 1.0),
                close_hover_bg: Rgba::hex(0xEB6F92, 1.0),
                close_hover_fg: Rgba::hex(0x191724, 1.0),
            },
        }
    }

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
