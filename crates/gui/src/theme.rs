//! AuraEQ theme system and studio-grade color palettes.

use aura_settings::AppTheme;
use egui::{Color32, CornerRadius, Frame, Margin, Stroke, Visuals};

/// Deep dark main canvas background (`#101218`).
pub const BG_MAIN: Color32 = Color32::from_rgb(0x10, 0x12, 0x18);
/// Elevated card and panel surface (`#191D27`).
pub const BG_PANEL: Color32 = Color32::from_rgb(0x19, 0x1D, 0x27);
/// Interactive control and widget background (`#212634`).
pub const BG_ELEVATED: Color32 = Color32::from_rgb(0x21, 0x26, 0x34);
/// Subtle divider and panel border (`#2C3345`).
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(0x2C, 0x33, 0x45);

/// Primary audio accent — neon teal (`#00D4AA`).
pub const PRIMARY: Color32 = Color32::from_rgb(0x00, 0xD4, 0xAA);
/// Translucent primary fill for EQ curve shading and active highlights.
pub const PRIMARY_DIM: Color32 = Color32::from_rgba_unmultiplied_const(0x00, 0xD4, 0xAA, 45);

/// Secondary audio accent — studio violet (`#8B5CF6`).
pub const SECONDARY: Color32 = Color32::from_rgb(0x8B, 0x5C, 0xF6);
/// Translucent secondary fill for FFT spectrum shading.
pub const SECONDARY_DIM: Color32 = Color32::from_rgba_unmultiplied_const(0x8B, 0x5C, 0xF6, 60);

/// Crisp primary foreground text (`#F1F5F9`).
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xF1, 0xF5, 0xF9);
/// Muted secondary labels and annotations (`#94A3B8`).
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x94, 0xA3, 0xB8);

/// Headroom / caution indicator (`#F59E0B`).
pub const WARNING: Color32 = Color32::from_rgb(0xF5, 0x9E, 0x0B);
/// Clipping / error indicator (`#EF4444`).
pub const DANGER: Color32 = Color32::from_rgb(0xEF, 0x44, 0x44);

/// Returns `color` with its alpha channel replaced by `alpha`.
#[must_use]
pub const fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied_const(color.r(), color.g(), color.b(), alpha)
}

/// Complete semantic color palette for an AuraEQ application theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemePalette {
    pub is_dark: bool,
    pub bg_main: Color32,
    pub bg_panel: Color32,
    pub bg_elevated: Color32,
    pub bg_hover: Color32,
    pub bg_active: Color32,
    pub border_subtle: Color32,
    pub border_strong: Color32,
    pub primary: Color32,
    pub primary_dim: Color32,
    pub primary_text: Color32,
    pub secondary: Color32,
    pub secondary_dim: Color32,
    pub text_primary: Color32,
    pub text_muted: Color32,
    pub disabled: Color32,
    pub warning: Color32,
    pub warning_banner_bg: Color32,
    pub warning_banner_text: Color32,
    pub danger: Color32,
    pub grid_zero: Color32,
    pub grid_line: Color32,
    pub badge_bg: Color32,
    pub node_selected_fill: Color32,
}

/// Resolves `AppTheme::System` using the detected OS theme; explicit themes return unchanged.
#[must_use]
pub fn resolve_theme(theme: AppTheme, system_theme: Option<egui::Theme>) -> AppTheme {
    match theme {
        AppTheme::System => {
            if system_theme == Some(egui::Theme::Light) {
                AppTheme::StudioLight
            } else {
                AppTheme::DarkStudio
            }
        }
        explicit => explicit,
    }
}

/// Returns the semantic [`ThemePalette`] for the given [`AppTheme`].
///
/// `AppTheme::System` falls back to [`AppTheme::DarkStudio`] when queried directly;
/// call [`resolve_theme`] first to honor the OS preference.
#[must_use]
pub const fn palette_for(theme: AppTheme) -> ThemePalette {
    match theme {
        AppTheme::DarkStudio | AppTheme::System => ThemePalette {
            is_dark: true,
            bg_main: BG_MAIN,
            bg_panel: BG_PANEL,
            bg_elevated: BG_ELEVATED,
            bg_hover: Color32::from_rgb(0x28, 0x2F, 0x40),
            bg_active: Color32::from_rgb(0x1E, 0x35, 0x38),
            border_subtle: BORDER_SUBTLE,
            border_strong: Color32::from_rgb(0x47, 0x55, 0x69),
            primary: PRIMARY,
            primary_dim: PRIMARY_DIM,
            primary_text: Color32::from_rgb(0x09, 0x14, 0x12),
            secondary: SECONDARY,
            secondary_dim: SECONDARY_DIM,
            text_primary: TEXT_PRIMARY,
            text_muted: TEXT_MUTED,
            disabled: Color32::from_rgb(0x64, 0x74, 0x8B),
            warning: WARNING,
            warning_banner_bg: Color32::from_rgb(0x23, 0x1F, 0x18),
            warning_banner_text: Color32::from_rgb(0xFD, 0xE6, 0x8A),
            danger: DANGER,
            grid_zero: Color32::from_rgb(0x47, 0x55, 0x69),
            grid_line: Color32::from_rgba_unmultiplied_const(0x2C, 0x33, 0x45, 160),
            badge_bg: Color32::from_rgba_unmultiplied_const(0x10, 0x12, 0x18, 215),
            node_selected_fill: Color32::from_rgb(0x16, 0x2B, 0x2D),
        },
        AppTheme::StudioLight => ThemePalette {
            is_dark: false,
            bg_main: Color32::from_rgb(0xF1, 0xF5, 0xF9),
            bg_panel: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            bg_elevated: Color32::from_rgb(0xE8, 0xEE, 0xF5),
            bg_hover: Color32::from_rgb(0xDC, 0xE5, 0xF0),
            bg_active: Color32::from_rgb(0xCC, 0xFB, 0xF1),
            border_subtle: Color32::from_rgb(0xCB, 0xD5, 0xE1),
            border_strong: Color32::from_rgb(0x94, 0xA3, 0xB8),
            primary: Color32::from_rgb(0x0D, 0x94, 0x88),
            primary_dim: Color32::from_rgba_unmultiplied_const(0x0D, 0x94, 0x88, 42),
            primary_text: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            secondary: Color32::from_rgb(0x7C, 0x3A, 0xED),
            secondary_dim: Color32::from_rgba_unmultiplied_const(0x7C, 0x3A, 0xED, 42),
            text_primary: Color32::from_rgb(0x0F, 0x17, 0x2A),
            text_muted: Color32::from_rgb(0x47, 0x55, 0x69),
            disabled: Color32::from_rgb(0x94, 0xA3, 0xB8),
            warning: Color32::from_rgb(0xD9, 0x77, 0x06),
            warning_banner_bg: Color32::from_rgb(0xFE, 0xF3, 0xC7),
            warning_banner_text: Color32::from_rgb(0x92, 0x40, 0x0E),
            danger: Color32::from_rgb(0xDC, 0x26, 0x26),
            grid_zero: Color32::from_rgb(0x94, 0xA3, 0xB8),
            grid_line: Color32::from_rgba_unmultiplied_const(0xCB, 0xD5, 0xE1, 190),
            badge_bg: Color32::from_rgba_unmultiplied_const(0xFF, 0xFF, 0xFF, 230),
            node_selected_fill: Color32::from_rgb(0xCC, 0xFB, 0xF1),
        },
        AppTheme::MidnightConsole => ThemePalette {
            is_dark: true,
            bg_main: Color32::from_rgb(0x09, 0x0B, 0x10),
            bg_panel: Color32::from_rgb(0x11, 0x16, 0x22),
            bg_elevated: Color32::from_rgb(0x18, 0x20, 0x32),
            bg_hover: Color32::from_rgb(0x21, 0x2C, 0x44),
            bg_active: Color32::from_rgb(0x14, 0x30, 0x47),
            border_subtle: Color32::from_rgb(0x24, 0x30, 0x49),
            border_strong: Color32::from_rgb(0x3B, 0x4F, 0x73),
            primary: Color32::from_rgb(0x38, 0xBD, 0xF8),
            primary_dim: Color32::from_rgba_unmultiplied_const(0x38, 0xBD, 0xF8, 45),
            primary_text: Color32::from_rgb(0x06, 0x18, 0x24),
            secondary: Color32::from_rgb(0x63, 0x66, 0xF1),
            secondary_dim: Color32::from_rgba_unmultiplied_const(0x63, 0x66, 0xF1, 55),
            text_primary: Color32::from_rgb(0xF8, 0xFA, 0xFC),
            text_muted: Color32::from_rgb(0x94, 0xA3, 0xB8),
            disabled: Color32::from_rgb(0x64, 0x74, 0x8B),
            warning: Color32::from_rgb(0xF5, 0x9E, 0x0B),
            warning_banner_bg: Color32::from_rgb(0x22, 0x1B, 0x10),
            warning_banner_text: Color32::from_rgb(0xFD, 0xE6, 0x8A),
            danger: Color32::from_rgb(0xF4, 0x3F, 0x5E),
            grid_zero: Color32::from_rgb(0x3B, 0x4F, 0x73),
            grid_line: Color32::from_rgba_unmultiplied_const(0x24, 0x30, 0x49, 170),
            badge_bg: Color32::from_rgba_unmultiplied_const(0x09, 0x0B, 0x10, 220),
            node_selected_fill: Color32::from_rgb(0x0E, 0x29, 0x3B),
        },
        AppTheme::AnalogWarm => ThemePalette {
            is_dark: true,
            bg_main: Color32::from_rgb(0x17, 0x13, 0x10),
            bg_panel: Color32::from_rgb(0x22, 0x1C, 0x17),
            bg_elevated: Color32::from_rgb(0x2D, 0x25, 0x1F),
            bg_hover: Color32::from_rgb(0x3A, 0x30, 0x28),
            bg_active: Color32::from_rgb(0x3F, 0x2E, 0x1A),
            border_subtle: Color32::from_rgb(0x44, 0x38, 0x2F),
            border_strong: Color32::from_rgb(0x6B, 0x58, 0x4A),
            primary: Color32::from_rgb(0xF5, 0x9E, 0x0B),
            primary_dim: Color32::from_rgba_unmultiplied_const(0xF5, 0x9E, 0x0B, 45),
            primary_text: Color32::from_rgb(0x1B, 0x12, 0x06),
            secondary: Color32::from_rgb(0xFB, 0x71, 0x85),
            secondary_dim: Color32::from_rgba_unmultiplied_const(0xFB, 0x71, 0x85, 52),
            text_primary: Color32::from_rgb(0xFA, 0xF5, 0xEE),
            text_muted: Color32::from_rgb(0xB8, 0xA9, 0x9A),
            disabled: Color32::from_rgb(0x7D, 0x6F, 0x63),
            warning: Color32::from_rgb(0xFB, 0xBF, 0x24),
            warning_banner_bg: Color32::from_rgb(0x2E, 0x23, 0x12),
            warning_banner_text: Color32::from_rgb(0xFD, 0xE6, 0x8A),
            danger: Color32::from_rgb(0xEF, 0x44, 0x44),
            grid_zero: Color32::from_rgb(0x6B, 0x58, 0x4A),
            grid_line: Color32::from_rgba_unmultiplied_const(0x44, 0x38, 0x2F, 175),
            badge_bg: Color32::from_rgba_unmultiplied_const(0x17, 0x13, 0x10, 220),
            node_selected_fill: Color32::from_rgb(0x3B, 0x2A, 0x14),
        },
    }
}

/// Applies the selected [`AppTheme`] visuals and spacing to an `egui::Context`,
/// returning the resolved [`ThemePalette`].
pub fn apply_theme(ctx: &egui::Context, theme: AppTheme) -> ThemePalette {
    let effective = resolve_theme(theme, ctx.system_theme());
    let p = palette_for(effective);

    let mut visuals = if p.is_dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.override_text_color = Some(p.text_primary);
    visuals.window_fill = p.bg_main;
    visuals.panel_fill = p.bg_panel;
    visuals.extreme_bg_color = p.bg_main;
    visuals.faint_bg_color = p.bg_elevated;

    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.window_stroke = Stroke::new(1.0, p.border_subtle);

    visuals.selection.bg_fill = p.primary_dim;
    visuals.selection.stroke = Stroke::new(1.25, p.primary);

    visuals.hyperlink_color = p.primary;
    visuals.warn_fg_color = p.warning;
    visuals.error_fg_color = p.danger;

    // Widget states
    let radius = CornerRadius::same(8);

    visuals.widgets.noninteractive.bg_fill = p.bg_panel;
    visuals.widgets.noninteractive.weak_bg_fill = p.bg_panel;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border_subtle);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.noninteractive.corner_radius = radius;

    visuals.widgets.inactive.bg_fill = p.bg_elevated;
    visuals.widgets.inactive.weak_bg_fill = p.bg_elevated;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border_subtle);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.inactive.corner_radius = radius;

    visuals.widgets.hovered.bg_fill = p.bg_hover;
    visuals.widgets.hovered.weak_bg_fill = p.bg_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.2, p.primary);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.2, p.text_primary);
    visuals.widgets.hovered.corner_radius = radius;

    visuals.widgets.active.bg_fill = p.bg_active;
    visuals.widgets.active.weak_bg_fill = p.bg_active;
    visuals.widgets.active.bg_stroke = Stroke::new(1.5, p.primary);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5, p.text_primary);
    visuals.widgets.active.corner_radius = radius;

    visuals.widgets.open.bg_fill = p.bg_elevated;
    visuals.widgets.open.weak_bg_fill = p.bg_elevated;
    visuals.widgets.open.bg_stroke = Stroke::new(1.2, p.primary);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.open.corner_radius = radius;

    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.window_margin = Margin::same(12);
        style.spacing.interact_size = egui::vec2(36.0, 26.0);
        style.interaction.tooltip_delay = 0.25;
    });

    ctx.set_visuals(visuals);

    p
}

/// Applies the AuraEQ Dark Studio visual theme and spacing to an `egui::Context`.
pub fn apply_aura_theme(ctx: &egui::Context) {
    let _ = apply_theme(ctx, AppTheme::DarkStudio);
}

/// Returns a rounded card frame styled with the given [`ThemePalette`].
pub fn panel_frame_with(p: &ThemePalette) -> Frame {
    Frame::new()
        .fill(p.bg_panel)
        .stroke(Stroke::new(1.0, p.border_subtle))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 10))
}

/// Returns a top/bottom bar frame styled with the given [`ThemePalette`].
pub fn bar_frame_with(p: &ThemePalette) -> Frame {
    Frame::new()
        .fill(p.bg_panel)
        .stroke(Stroke::new(1.0, p.border_subtle))
        .inner_margin(Margin::symmetric(14, 8))
}

/// Returns a central canvas frame styled with the given [`ThemePalette`].
pub fn canvas_frame_with(p: &ThemePalette) -> Frame {
    Frame::new()
        .fill(p.bg_main)
        .inner_margin(Margin::symmetric(12, 10))
}

/// Returns the standard rounded dark card frame (`#191D27`) with subtle `1.0` border.
pub fn panel_frame() -> Frame {
    panel_frame_with(&palette_for(AppTheme::DarkStudio))
}

/// Returns the top/bottom bar frame (`#191D27`) with a clean border.
pub fn bar_frame() -> Frame {
    bar_frame_with(&palette_for(AppTheme::DarkStudio))
}

/// Returns the deep dark canvas frame (`#101218`) used behind cards in the central area.
pub fn canvas_frame() -> Frame {
    canvas_frame_with(&palette_for(AppTheme::DarkStudio))
}
