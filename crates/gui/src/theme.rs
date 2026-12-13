//! AuraEQ Dark Studio theme and color palette.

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

/// Applies the AuraEQ Dark Studio visual theme and spacing to an `egui::Context`.
pub fn apply_aura_theme(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();

    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.window_fill = BG_MAIN;
    visuals.panel_fill = BG_PANEL;
    visuals.extreme_bg_color = BG_MAIN;
    visuals.faint_bg_color = BG_ELEVATED;

    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.window_stroke = Stroke::new(1.0, BORDER_SUBTLE);

    visuals.selection.bg_fill = PRIMARY_DIM;
    visuals.selection.stroke = Stroke::new(1.25, PRIMARY);

    visuals.hyperlink_color = PRIMARY;
    visuals.warn_fg_color = WARNING;
    visuals.error_fg_color = DANGER;

    // Widget states
    let radius = CornerRadius::same(8);

    visuals.widgets.noninteractive.bg_fill = BG_PANEL;
    visuals.widgets.noninteractive.weak_bg_fill = BG_PANEL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = radius;

    visuals.widgets.inactive.bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.weak_bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = radius;

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(0x28, 0x2F, 0x40);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x28, 0x2F, 0x40);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.2, PRIMARY);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.2, TEXT_PRIMARY);
    visuals.widgets.hovered.corner_radius = radius;

    visuals.widgets.active.bg_fill = Color32::from_rgb(0x1E, 0x35, 0x38);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(0x1E, 0x35, 0x38);
    visuals.widgets.active.bg_stroke = Stroke::new(1.5, PRIMARY);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5, TEXT_PRIMARY);
    visuals.widgets.active.corner_radius = radius;

    visuals.widgets.open.bg_fill = BG_ELEVATED;
    visuals.widgets.open.weak_bg_fill = BG_ELEVATED;
    visuals.widgets.open.bg_stroke = Stroke::new(1.2, PRIMARY);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.open.corner_radius = radius;

    ctx.set_visuals(visuals);

    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.window_margin = Margin::same(12);
        style.spacing.interact_size = egui::vec2(36.0, 26.0);
        style.interaction.tooltip_delay = 0.25;
    });
}

/// Returns the standard rounded dark card frame (`#191D27`) with subtle `1.0` border.
pub fn panel_frame() -> Frame {
    Frame::new()
        .fill(BG_PANEL)
        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 10))
}

/// Returns the top/bottom bar frame (`#191D27`) with a clean border.
pub fn bar_frame() -> Frame {
    Frame::new()
        .fill(BG_PANEL)
        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
        .inner_margin(Margin::symmetric(14, 8))
}

/// Returns the deep dark canvas frame (`#101218`) used behind cards in the central area.
pub fn canvas_frame() -> Frame {
    Frame::new()
        .fill(BG_MAIN)
        .inner_margin(Margin::symmetric(12, 10))
}
