//! Hardware-accelerated Direct2D + DirectWrite renderer for Rhombus's native chrome.

use crate::theme::Rgba;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D_SIZE_U};
use windows_numerics::Vector2;
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE, ID2D1Factory,
    ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::core::{Result, w};

pub struct GpuRenderer {
    d2d_factory: ID2D1Factory,
    dwrite_factory: IDWriteFactory,
    target: Option<ID2D1HwndRenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    last_size: (u32, u32),
    pub font_ui: IDWriteTextFormat,
    pub font_ui_semibold: IDWriteTextFormat,
    pub font_badge: IDWriteTextFormat,
    pub font_icon: IDWriteTextFormat,
    pub font_emoji: IDWriteTextFormat,
}

impl GpuRenderer {
    pub fn new(dpi_scale: f32) -> Result<Self> {
        let d2d_factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let dwrite_factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };

        let font_ui = create_text_format(
            &dwrite_factory,
            w!("Segoe UI"),
            12.5 * dpi_scale,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        )?;
        let font_ui_semibold = create_text_format(
            &dwrite_factory,
            w!("Segoe UI"),
            12.5 * dpi_scale,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        )?;
        let font_badge = create_text_format(
            &dwrite_factory,
            w!("Segoe UI"),
            11.0 * dpi_scale,
            DWRITE_FONT_WEIGHT_MEDIUM,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        )?;
        let font_icon = create_text_format(
            &dwrite_factory,
            w!("Segoe MDL2 Assets"),
            12.0 * dpi_scale,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        )?;
        let font_emoji = create_text_format(
            &dwrite_factory,
            w!("Segoe UI Emoji"),
            13.5 * dpi_scale,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        )?;

        Ok(Self {
            d2d_factory,
            dwrite_factory,
            target: None,
            brush: None,
            last_size: (0, 0),
            font_ui,
            font_ui_semibold,
            font_badge,
            font_icon,
            font_emoji,
        })
    }

    pub fn update_dpi(&mut self, dpi_scale: f32) {
        if let Ok(f) = create_text_format(
            &self.dwrite_factory,
            w!("Segoe UI"),
            12.5 * dpi_scale,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        ) {
            self.font_ui = f;
        }
        if let Ok(f) = create_text_format(
            &self.dwrite_factory,
            w!("Segoe UI"),
            12.5 * dpi_scale,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        ) {
            self.font_ui_semibold = f;
        }
        if let Ok(f) = create_text_format(
            &self.dwrite_factory,
            w!("Segoe UI"),
            11.0 * dpi_scale,
            DWRITE_FONT_WEIGHT_MEDIUM,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        ) {
            self.font_badge = f;
        }
        if let Ok(f) = create_text_format(
            &self.dwrite_factory,
            w!("Segoe MDL2 Assets"),
            12.0 * dpi_scale,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        ) {
            self.font_icon = f;
        }
        if let Ok(f) = create_text_format(
            &self.dwrite_factory,
            w!("Segoe UI Emoji"),
            13.5 * dpi_scale,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        ) {
            self.font_emoji = f;
        }
    }

    pub fn ensure_target(&mut self, hwnd: HWND, width: u32, height: u32) -> Result<()> {
        if width == 0 || height == 0 {
            return Ok(());
        }
        if let Some(target) = &self.target {
            if self.last_size != (width, height) {
                let size = D2D_SIZE_U { width, height };
                unsafe {
                    let _ = target.Resize(&size);
                }
                self.last_size = (width, height);
            }
            return Ok(());
        }

        let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT, // Uses GPU hardware when available
            dpiX: 96.0,
            dpiY: 96.0,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            ..Default::default()
        };
        let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd,
            pixelSize: D2D_SIZE_U { width, height },
            presentOptions: D2D1_PRESENT_OPTIONS_NONE, // VSync synchronized
        };

        let target = unsafe {
            self.d2d_factory
                .CreateHwndRenderTarget(&rt_props, &hwnd_props)?
        };
        unsafe {
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
        }
        let brush = unsafe {
            target.CreateSolidColorBrush(&Rgba::hex(0xFFFFFF, 1.0).to_d2d(), None)?
        };
        self.target = Some(target);
        self.brush = Some(brush);
        self.last_size = (width, height);
        Ok(())
    }

    pub fn begin_draw(&self) -> Option<(&ID2D1HwndRenderTarget, &ID2D1SolidColorBrush)> {
        let target = self.target.as_ref()?;
        let brush = self.brush.as_ref()?;
        unsafe {
            target.BeginDraw();
        }
        Some((target, brush))
    }

    pub fn end_draw(&mut self) {
        if let Some(target) = &self.target {
            if unsafe { target.EndDraw(None, None) }.is_err() {
                // Device lost (e.g. minimize/restore/display change) — recreate on next frame.
                self.target = None;
                self.brush = None;
                self.last_size = (0, 0);
            }
        }
    }

    pub fn invalidate_target(&mut self) {
        self.target = None;
        self.brush = None;
        self.last_size = (0, 0);
    }

    pub fn fill_rect(
        target: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        rect: D2D_RECT_F,
        color: Rgba,
    ) {
        unsafe {
            brush.SetColor(&color.to_d2d());
            target.FillRectangle(&rect, brush);
        }
    }

    pub fn fill_rounded_rect(
        target: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        rect: D2D_RECT_F,
        radius: f32,
        color: Rgba,
    ) {
        let rr = D2D1_ROUNDED_RECT {
            rect,
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            brush.SetColor(&color.to_d2d());
            target.FillRoundedRectangle(&rr, brush);
        }
    }

    pub fn stroke_rounded_rect(
        target: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        rect: D2D_RECT_F,
        radius: f32,
        color: Rgba,
        width: f32,
    ) {
        let rr = D2D1_ROUNDED_RECT {
            rect,
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            brush.SetColor(&color.to_d2d());
            target.DrawRoundedRectangle(&rr, brush, width, None);
        }
    }

    pub fn draw_line(
        target: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        color: Rgba,
        width: f32,
    ) {
        unsafe {
            brush.SetColor(&color.to_d2d());
            target.DrawLine(
                Vector2 { X: x0, Y: y0 },
                Vector2 { X: x1, Y: y1 },
                brush,
                width,
                None,
            );
        }
    }

    pub fn draw_text(
        target: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        format: &IDWriteTextFormat,
        text: &str,
        rect: D2D_RECT_F,
        color: Rgba,
    ) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            brush.SetColor(&color.to_d2d());
            target.DrawText(
                &wide,
                format,
                &rect,
                brush,
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    pub fn draw_color_emoji(
        target: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        format: &IDWriteTextFormat,
        text: &str,
        rect: D2D_RECT_F,
        color: Rgba,
    ) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            brush.SetColor(&color.to_d2d());
            target.DrawText(
                &wide,
                format,
                &rect,
                brush,
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP
                    | windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    /// Draws the signature geometric Rhombus diamond icon.
    pub fn draw_rhombus_mark(
        target: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        cx: f32,
        cy: f32,
        half: f32,
        color: Rgba,
    ) {
        Self::draw_line(target, brush, cx, cy - half, cx + half, cy, color, 1.8);
        Self::draw_line(target, brush, cx + half, cy, cx, cy + half, color, 1.8);
        Self::draw_line(target, brush, cx, cy + half, cx - half, cy, color, 1.8);
        Self::draw_line(target, brush, cx - half, cy, cx, cy - half, color, 1.8);
    }
}

fn create_text_format(
    factory: &IDWriteFactory,
    family: windows::core::PCWSTR,
    size: f32,
    weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
    align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
) -> Result<IDWriteTextFormat> {
    let format = unsafe {
        factory.CreateTextFormat(
            family,
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("en-US"),
        )?
    };
    unsafe {
        let _ = format.SetTextAlignment(align);
        let _ = format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        let _ = format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        let trimming = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            ..Default::default()
        };
        let _ = format.SetTrimming(&trimming, None);
    }
    Ok(format)
}
