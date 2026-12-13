//! Custom pro-audio egui widgets: vertical fader, rotary knob, power toggle pill,
//! and stereo peak-hold meter.

use egui::{
    Align2, Color32, CornerRadius, FontId, Id, Pos2, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};

use crate::theme;

const FADER_TICKS_DB: [f32; 7] = [15.0, 10.0, 5.0, 0.0, -5.0, -10.0, -15.0];

/// Formats a dB readout cleanly without ever showing `-0.0`.
#[must_use]
pub fn format_db_value(db: f32) -> String {
    let rounded = (db * 10.0).round() / 10.0;
    let clean = if rounded.abs() < 0.05 { 0.0 } else { rounded };
    if clean > 0.0 {
        format!("+{clean:.1}")
    } else {
        format!("{clean:.1}")
    }
}

/// Professional vertical audio fader with center-origin active fill, tick marks,
/// glowing thumb knob, drag + scroll-wheel fine adjustment, and double-click to reset `0.0 dB`.
#[allow(clippy::too_many_arguments)]
pub fn vertical_fader(
    ui: &mut Ui,
    id: Id,
    value: &mut f32,
    min: f32,
    max: f32,
    label: &str,
    accent_color: Color32,
    enabled: bool,
) -> Response {
    let col_width = ui.available_width().clamp(40.0, 88.0);
    let total_height = ui.available_height().clamp(76.0, 320.0);

    let (outer_rect, _) = ui.allocate_exact_size(vec2(col_width, total_height), Sense::hover());

    let readout_h = 18.0;
    let label_h = 18.0;
    let track_top = outer_rect.top() + readout_h + 4.0;
    let track_bottom = (outer_rect.bottom() - label_h - 4.0).max(track_top + 32.0);
    let track_rect = Rect::from_min_max(
        pos2(outer_rect.left() + 2.0, track_top),
        pos2(outer_rect.right() - 2.0, track_bottom),
    );

    let mut response = ui.interact(track_rect, id, Sense::click_and_drag());

    let range = (max - min).max(f32::EPSILON);
    let thumb_half_h = 7.0;
    let travel_top = track_rect.top() + thumb_half_h + 2.0;
    let travel_bottom = (track_rect.bottom() - thumb_half_h - 2.0).max(travel_top + 1.0);
    let travel_span = travel_bottom - travel_top;

    // Handle user interaction: double-click resets to 0.0 dB, drag maps Y -> value, scroll wheel adjusts ±0.5 dB.
    if response.double_clicked() {
        let reset_val = 0.0_f32.clamp(min, max);
        if (*value - reset_val).abs() > 1e-4 {
            *value = reset_val;
            response.mark_changed();
        }
    } else if response.dragged()
        && let Some(pointer_pos) = response.interact_pointer_pos()
    {
        let t = ((pointer_pos.y - travel_top) / travel_span).clamp(0.0, 1.0);
        let raw = max - t * range;
        let snapped = ((raw * 10.0).round() / 10.0).clamp(min, max);
        let clean = if snapped.abs() < 0.05 { 0.0 } else { snapped };
        if (*value - clean).abs() > 1e-4 {
            *value = clean;
            response.mark_changed();
        }
    } else if response.hovered() {
        let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll_y.abs() > 0.5 {
            let step = if scroll_y > 0.0 { 0.5 } else { -0.5 };
            let next = ((*value + step) * 10.0).round() / 10.0;
            let clamped = next.clamp(min, max);
            let clean = if clamped.abs() < 0.05 { 0.0 } else { clamped };
            if (*value - clean).abs() > 1e-4 {
                *value = clean;
                response.mark_changed();
            }
        }
    }

    if ui.is_rect_visible(outer_rect) {
        let painter = ui.painter();
        let center_x = outer_rect.center().x;

        let active_accent = if enabled {
            accent_color
        } else {
            Color32::from_rgb(0x64, 0x74, 0x8B)
        };

        // Top numeric readout
        let readout_text = format_db_value(*value);
        let readout_color = if !enabled || value.abs() < 0.05 {
            theme::TEXT_MUTED
        } else {
            theme::TEXT_PRIMARY
        };
        painter.text(
            pos2(center_x, outer_rect.top() + readout_h * 0.5),
            Align2::CENTER_CENTER,
            readout_text,
            FontId::monospace(11.5),
            readout_color,
        );

        let val_to_y = |v: f32| -> f32 {
            let norm = ((max - v) / range).clamp(0.0, 1.0);
            travel_top + norm * travel_span
        };

        // Tick marks on both sides of the fader slot
        let groove_w = 8.0;
        for &tick in &FADER_TICKS_DB {
            if tick < min || tick > max {
                continue;
            }
            let y = val_to_y(tick);
            let is_zero = tick.abs() < 0.01;
            let tick_len = if is_zero { 8.0 } else { 4.5 };
            let tick_color = if is_zero {
                Color32::from_rgb(0x47, 0x55, 0x69)
            } else {
                theme::BORDER_SUBTLE
            };
            let stroke = Stroke::new(if is_zero { 1.4 } else { 1.0 }, tick_color);
            painter.line_segment(
                [
                    pos2(center_x - groove_w * 0.5 - 3.0 - tick_len, y),
                    pos2(center_x - groove_w * 0.5 - 3.0, y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(center_x + groove_w * 0.5 + 3.0, y),
                    pos2(center_x + groove_w * 0.5 + 3.0 + tick_len, y),
                ],
                stroke,
            );
        }

        // Recessed vertical track slot
        let slot_rect = Rect::from_min_max(
            pos2(center_x - groove_w * 0.5, travel_top - 4.0),
            pos2(center_x + groove_w * 0.5, travel_bottom + 4.0),
        );
        painter.rect(
            slot_rect,
            CornerRadius::same(4),
            theme::BG_MAIN,
            Stroke::new(1.0, theme::BORDER_SUBTLE),
            StrokeKind::Inside,
        );

        // 0 dB center hairline inside slot
        let zero_y = val_to_y(0.0_f32.clamp(min, max));
        painter.line_segment(
            [
                pos2(slot_rect.left() + 1.0, zero_y),
                pos2(slot_rect.right() - 1.0, zero_y),
            ],
            Stroke::new(1.2, Color32::from_rgb(0x52, 0x5E, 0x76)),
        );

        // Active colored fill bar growing from 0 dB toward thumb
        let thumb_y = val_to_y(*value);
        let fill_top = thumb_y.min(zero_y);
        let fill_bottom = thumb_y.max(zero_y);
        if (fill_bottom - fill_top) > 1.0 {
            let active_rect = Rect::from_min_max(
                pos2(slot_rect.left() + 1.5, fill_top),
                pos2(slot_rect.right() - 1.5, fill_bottom),
            );
            painter.rect_filled(active_rect, CornerRadius::same(3), active_accent);
        }

        // Thumb knob with soft hover/drag glow
        let thumb_w = 24.0;
        let thumb_h = thumb_half_h * 2.0;
        let thumb_rect = Rect::from_center_size(pos2(center_x, thumb_y), vec2(thumb_w, thumb_h));

        if response.hovered() || response.dragged() {
            let glow_color = Color32::from_rgba_unmultiplied(
                active_accent.r(),
                active_accent.g(),
                active_accent.b(),
                if response.dragged() { 75 } else { 42 },
            );
            painter.rect_filled(thumb_rect.expand(3.0), CornerRadius::same(7), glow_color);
        }

        let thumb_fill = if response.dragged() {
            Color32::from_rgb(0x2B, 0x33, 0x47)
        } else if response.hovered() {
            Color32::from_rgb(0x26, 0x2D, 0x3F)
        } else {
            theme::BG_ELEVATED
        };

        let thumb_stroke = Stroke::new(
            if response.hovered() || response.dragged() {
                1.6
            } else {
                1.2
            },
            if response.hovered() || response.dragged() || value.abs() >= 0.05 {
                active_accent
            } else {
                Color32::from_rgb(0x47, 0x55, 0x69)
            },
        );

        painter.rect(
            thumb_rect,
            CornerRadius::same(5),
            thumb_fill,
            thumb_stroke,
            StrokeKind::Inside,
        );

        // Center tactile groove on thumb knob
        painter.line_segment(
            [
                pos2(thumb_rect.left() + 5.0, thumb_y),
                pos2(thumb_rect.right() - 5.0, thumb_y),
            ],
            Stroke::new(1.4, active_accent),
        );

        // Bottom frequency/channel label
        painter.text(
            pos2(center_x, outer_rect.bottom() - label_h * 0.5),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(12.0),
            if enabled {
                theme::TEXT_PRIMARY
            } else {
                theme::TEXT_MUTED
            },
        );
    }

    response
}

/// Pro-audio 270° rotary knob with logarithmic or linear scaling, bipolar/unipolar active arc,
/// Shift fine-drag, scroll-wheel steps, and double-click reset to `default_val`.
#[allow(clippy::too_many_arguments)]
pub fn rotary_knob(
    ui: &mut Ui,
    id: Id,
    value: &mut f32,
    min: f32,
    max: f32,
    default_val: f32,
    logarithmic: bool,
    label: &str,
    readout: &str,
    accent_color: Color32,
    enabled: bool,
    diameter: f32,
) -> Response {
    let dial_d = diameter.max(36.0);
    let total_w = dial_d.max(58.0);
    let total_h = dial_d + 34.0;

    let (outer_rect, _) = ui.allocate_exact_size(vec2(total_w, total_h), Sense::hover());
    let sense = if enabled {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let mut response = ui.interact(outer_rect, id, sense);

    let is_log = logarithmic && min > 0.0 && max > min;
    let val_to_norm = |v: f32| -> f32 {
        let clamped = if v.is_finite() {
            v.clamp(min, max)
        } else {
            default_val.clamp(min, max)
        };
        if is_log {
            ((clamped.ln() - min.ln()) / (max.ln() - min.ln())).clamp(0.0, 1.0)
        } else {
            let span = (max - min).max(f32::EPSILON);
            ((clamped - min) / span).clamp(0.0, 1.0)
        }
    };
    let norm_to_val = |n: f32| -> f32 {
        let c = n.clamp(0.0, 1.0);
        if is_log {
            (min.ln() + c * (max.ln() - min.ln())).exp().clamp(min, max)
        } else {
            (min + c * (max - min)).clamp(min, max)
        }
    };

    if enabled {
        if response.double_clicked() {
            let reset_val = default_val.clamp(min, max);
            if (*value - reset_val).abs() > 1e-4 {
                *value = reset_val;
                response.mark_changed();
            }
        } else if response.dragged() {
            let drag_y = response.drag_delta().y;
            if drag_y.abs() > 1e-4 {
                let sensitivity = if ui.input(|i| i.modifiers.shift) {
                    420.0
                } else {
                    150.0
                };
                let norm = (val_to_norm(*value) - drag_y / sensitivity).clamp(0.0, 1.0);
                let next = norm_to_val(norm);
                if (*value - next).abs() > 1e-4 {
                    *value = next;
                    response.mark_changed();
                }
            }
        } else if response.hovered() {
            let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll_y.abs() > 0.5 {
                let step = if scroll_y > 0.0 { 0.025 } else { -0.025 };
                let norm = (val_to_norm(*value) + step).clamp(0.0, 1.0);
                let next = norm_to_val(norm);
                if (*value - next).abs() > 1e-4 {
                    *value = next;
                    response.mark_changed();
                }
            }
        }
    }

    if ui.is_rect_visible(outer_rect) {
        let painter = ui.painter();
        let center_x = outer_rect.center().x;
        let dial_center = pos2(center_x, outer_rect.top() + 16.0 + dial_d * 0.5);

        let is_hot = enabled && (response.hovered() || response.dragged());
        let active_accent = if enabled {
            accent_color
        } else {
            Color32::from_rgb(0x64, 0x74, 0x8B)
        };

        // Top parameter label (15 px band)
        painter.text(
            pos2(center_x, outer_rect.top() + 7.5),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(11.0),
            if enabled {
                theme::TEXT_MUTED
            } else {
                Color32::from_rgb(0x64, 0x74, 0x8B)
            },
        );

        // 270° arc spanning 7:30 o'clock (135°) clockwise through 12 o'clock (270°) to 4:30 o'clock (405°).
        let start_angle = 135.0_f32.to_radians();
        let end_angle = 405.0_f32.to_radians();
        let angle_span = end_angle - start_angle;

        let arc_radius = dial_d * 0.5 - 2.0;
        let dial_radius = (dial_d * 0.5 - 5.5).max(8.0);

        // Background track arc (28 segments)
        let track_pts = build_arc_points(dial_center, arc_radius, start_angle, end_angle, 28);
        painter.add(Shape::line(
            track_pts,
            Stroke::new(3.0, theme::BORDER_SUBTLE),
        ));

        // Active value arc (bipolar around 0.0 when min < 0 < max, else from start_angle)
        let norm = val_to_norm(*value);
        let val_angle = start_angle + norm * angle_span;
        let (arc_lo, arc_hi) = if min < 0.0 && max > 0.0 {
            let zero_angle = start_angle + val_to_norm(0.0) * angle_span;
            (zero_angle.min(val_angle), zero_angle.max(val_angle))
        } else {
            (start_angle, val_angle)
        };

        if (arc_hi - arc_lo).abs() > 0.015 {
            let segs = (((arc_hi - arc_lo) / angle_span) * 28.0)
                .ceil()
                .clamp(2.0, 28.0) as usize;
            let active_pts = build_arc_points(dial_center, arc_radius, arc_lo, arc_hi, segs);
            painter.add(Shape::line(active_pts, Stroke::new(3.2, active_accent)));
        }

        // Hover / drag halo around dial body
        if is_hot {
            painter.circle_filled(
                dial_center,
                dial_radius + 2.5,
                Color32::from_rgba_unmultiplied(
                    active_accent.r(),
                    active_accent.g(),
                    active_accent.b(),
                    if response.dragged() { 55 } else { 32 },
                ),
            );
        }

        // Recessed dark dial circle
        let dial_fill = if !enabled {
            theme::BG_MAIN
        } else if response.dragged() {
            Color32::from_rgb(0x28, 0x30, 0x42)
        } else if response.hovered() {
            Color32::from_rgb(0x25, 0x2C, 0x3D)
        } else {
            theme::BG_ELEVATED
        };
        let dial_border = if is_hot {
            Stroke::new(1.5, active_accent)
        } else {
            Stroke::new(1.0, theme::BORDER_SUBTLE)
        };
        painter.circle(dial_center, dial_radius, dial_fill, dial_border);

        // Crisp radial pointer indicator from 35% to 88% of dial radius
        let dir = vec2(val_angle.cos(), val_angle.sin());
        let p0 = dial_center + dir * (dial_radius * 0.35);
        let p1 = dial_center + dir * (dial_radius * 0.88);
        painter.line_segment([p0, p1], Stroke::new(2.0, active_accent));
        painter.circle_filled(dial_center, 1.8, theme::BORDER_SUBTLE);

        // Bottom monospace readout (16 px band)
        painter.text(
            pos2(center_x, outer_rect.bottom() - 8.0),
            Align2::CENTER_CENTER,
            readout,
            FontId::monospace(11.0),
            if enabled {
                theme::TEXT_PRIMARY
            } else {
                theme::TEXT_MUTED
            },
        );
    }

    response
}

fn build_arc_points(
    center: Pos2,
    radius: f32,
    start_angle: f32,
    end_angle: f32,
    segments: usize,
) -> Vec<Pos2> {
    let steps = segments.max(1);
    let mut pts = Vec::with_capacity(steps + 1);
    let span = end_angle - start_angle;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let angle = start_angle + t * span;
        pts.push(pos2(
            center.x + radius * angle.cos(),
            center.y + radius * angle.sin(),
        ));
    }
    pts
}

/// Custom pill-shaped Power / Bypass toggle with an illuminated status LED.
/// Returns `true` if the user clicked the toggle.
pub fn power_toggle(ui: &mut Ui, enabled: &mut bool, label_on: &str, label_off: &str) -> bool {
    let label = if *enabled { label_on } else { label_off };
    let desired_size = vec2(114.0, 28.0);
    let (rect, response) = ui.allocate_exact_size(desired_size, Sense::click());

    let mut toggled = false;
    if response.clicked() {
        *enabled = !*enabled;
        toggled = true;
    }

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let (bg, border, led_color, text_color) = if *enabled {
            (
                Color32::from_rgba_unmultiplied(0x00, 0xD4, 0xAA, 36),
                theme::PRIMARY,
                theme::PRIMARY,
                theme::TEXT_PRIMARY,
            )
        } else {
            (
                theme::BG_ELEVATED,
                theme::BORDER_SUBTLE,
                theme::WARNING,
                theme::TEXT_MUTED,
            )
        };

        let fill = if response.hovered() {
            bg.linear_multiply(1.2)
        } else {
            bg
        };

        painter.rect(
            rect,
            CornerRadius::same(14),
            fill,
            Stroke::new(1.2, border),
            StrokeKind::Inside,
        );

        let led_center = pos2(rect.left() + 14.0, rect.center().y);
        if *enabled {
            painter.circle_filled(
                led_center,
                6.5,
                Color32::from_rgba_unmultiplied(0x00, 0xD4, 0xAA, 65),
            );
        }
        painter.circle_filled(led_center, 4.0, led_color);

        painter.text(
            pos2(rect.center().x + 6.0, rect.center().y),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(12.0),
            text_color,
        );
    }

    toggled
}

/// Labels needed to localize the stereo peak / headroom meter widget.
#[derive(Debug, Clone, Copy)]
pub struct PeakMeterLabels<'a> {
    pub title: &'a str,
    pub left: &'a str,
    pub right: &'a str,
    pub clip: &'a str,
    pub headroom: &'a str,
}

/// Stereo Peak & Headroom meter displaying Left/Right dBFS levels (`-60..0 dB`) with peak-hold bars,
/// clip warning badge, and recommended auto-headroom offset.
#[allow(clippy::too_many_arguments)]
pub fn peak_meter(
    ui: &mut Ui,
    peak_l_db: f32,
    peak_r_db: f32,
    peak_hold_l_db: f32,
    peak_hold_r_db: f32,
    clipped: bool,
    headroom_db: f32,
    labels: PeakMeterLabels<'_>,
) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.spacing_mut().interact_size.y = 15.0;

        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(labels.title)
                    .size(11.0)
                    .color(theme::TEXT_MUTED),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if clipped {
                    let (badge_rect, _) = ui.allocate_exact_size(vec2(38.0, 15.0), Sense::hover());
                    ui.painter()
                        .rect_filled(badge_rect, CornerRadius::same(4), theme::DANGER);
                    ui.painter().text(
                        badge_rect.center(),
                        Align2::CENTER_CENTER,
                        labels.clip,
                        FontId::proportional(10.0),
                        Color32::WHITE,
                    );
                }
            });
        });

        draw_meter_bar(ui, labels.left, peak_l_db, peak_hold_l_db);
        draw_meter_bar(ui, labels.right, peak_r_db, peak_hold_r_db);
        ui.add_space(1.0);

        let headroom_color = if headroom_db < -0.05 {
            theme::WARNING
        } else {
            theme::TEXT_MUTED
        };
        ui.label(
            egui::RichText::new(format!("{}: {:.1} dB", labels.headroom, headroom_db))
                .size(10.5)
                .monospace()
                .color(headroom_color),
        );
    });
}

fn draw_meter_bar(ui: &mut Ui, channel_label: &str, peak_db: f32, hold_db: f32) {
    let width = ui.available_width().max(80.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 12.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }

    let painter = ui.painter();
    let label_w = 18.0;
    painter.text(
        Pos2::new(rect.left() + 2.0, rect.center().y),
        Align2::LEFT_CENTER,
        channel_label,
        FontId::monospace(10.0),
        theme::TEXT_MUTED,
    );

    let bar_rect = Rect::from_min_max(
        pos2(rect.left() + label_w, rect.top() + 2.0),
        pos2(rect.right(), rect.bottom() - 2.0),
    );
    painter.rect(
        bar_rect,
        CornerRadius::same(3),
        theme::BG_MAIN,
        Stroke::new(1.0, theme::BORDER_SUBTLE),
        StrokeKind::Inside,
    );

    let inner = bar_rect.shrink(1.0);
    // Three-zone pro audio meter: Green/Teal (<= -12 dB), Amber (-12..-3 dB), Red (> -3 dB)
    let warn_start = 48.0 / 60.0; // -12 dB
    let danger_start = 57.0 / 60.0; // -3 dB

    // Map [-60 dB .. 0 dB] -> [0.0 .. 1.0]
    let norm = ((peak_db + 60.0) / 60.0).clamp(0.0, 1.0);
    if norm > 0.005 {
        let fill_w = inner.width() * norm;

        let draw_segment = |seg_lo: f32, seg_hi: f32, color: Color32| {
            let start = seg_lo.min(norm);
            let end = seg_hi.min(norm);
            if end > start {
                let seg_rect = Rect::from_min_max(
                    pos2(inner.left() + inner.width() * start, inner.top()),
                    pos2(inner.left() + inner.width() * end, inner.bottom()),
                );
                painter.rect_filled(seg_rect, CornerRadius::same(2), color);
            }
        };

        if fill_w > 0.5 {
            draw_segment(0.0, warn_start, theme::PRIMARY);
            draw_segment(warn_start, danger_start, theme::WARNING);
            draw_segment(danger_start, 1.0, theme::DANGER);
        }
    }

    // Crisp 2.0 px vertical peak-hold indicator bar colored by zone
    let hold_norm = ((hold_db + 60.0) / 60.0).clamp(0.0, 1.0);
    if hold_norm > 0.01 {
        let hold_color = if hold_norm >= danger_start {
            theme::DANGER
        } else if hold_norm >= warn_start {
            theme::WARNING
        } else {
            theme::PRIMARY
        };
        let hold_x = (inner.left() + inner.width() * hold_norm).clamp(
            inner.left() + 1.0,
            (inner.right() - 1.0).max(inner.left() + 1.0),
        );
        let hold_rect = Rect::from_min_max(
            pos2(hold_x - 1.0, inner.top()),
            pos2(hold_x + 1.0, inner.bottom()),
        );
        painter.rect_filled(hold_rect, CornerRadius::same(1), hold_color);
    }
}
