//! Interactive high-DPI 2D Parametric Frequency Response & Real-Time FFT Spectrum visualizer.

use aura_dsp::{
    BAND_COUNT, FilterKind, GraphicEqualizer, MAX_FREQ_HZ, MAX_GAIN_DB, MAX_Q, MAX_SPECTRUM_DB,
    MIN_FREQ_HZ, MIN_GAIN_DB, MIN_Q, MIN_SPECTRUM_DB, format_freq_label,
};
use aura_settings::SpectrumSource;
use egui::{
    Align2, Color32, CornerRadius, FontId, Mesh, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui,
    pos2, vec2,
};

use crate::i18n::Texts;
use crate::theme;
use crate::widgets::format_db_value;

const GRAPH_MIN_HZ: f32 = 20.0;
const GRAPH_MAX_HZ: f32 = 20_000.0;
const GRAPH_MIN_DB: f32 = -18.0;
const GRAPH_MAX_DB: f32 = 18.0;
const CURVE_SAMPLES: usize = 220;
const DB_GRIDLINES: [f32; 7] = [-15.0, -10.0, -5.0, 0.0, 5.0, 10.0, 15.0];
const FREQ_GRIDLINES: [(f32, &str); 10] = [
    (30.0, "30"),
    (60.0, "60"),
    (125.0, "125"),
    (250.0, "250"),
    (500.0, "500"),
    (1000.0, "1k"),
    (2000.0, "2k"),
    (4000.0, "4k"),
    (8000.0, "8k"),
    (16000.0, "16k"),
];

/// User interaction emitted by the interactive 2D frequency response graph.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GraphAction {
    SelectBand(usize),
    SetBandGain {
        band: usize,
        gain_db: f32,
    },
    SetBandFreqAndGain {
        band: usize,
        freq_hz: f32,
        gain_db: f32,
    },
    AdjustBandQ {
        band: usize,
        q: f32,
    },
    ToggleBandEnabled(usize),
}

/// Renders the logarithmic Frequency Response curve, selected band highlight, optional
/// live/test-signal FFT spectrum, and 10 interactive 2D band control nodes.
#[allow(clippy::too_many_arguments)]
pub fn frequency_response_graph(
    ui: &mut Ui,
    eq: &GraphicEqualizer,
    spectrum_bands: &[f32],
    spectrum_freqs: &[f32],
    spectrum_source: SpectrumSource,
    selected_band: usize,
    parametric_mode: bool,
    enabled: bool,
    texts: &Texts,
) -> Option<GraphAction> {
    let available = ui.available_size();
    let desired = vec2(available.x.max(240.0), available.y.clamp(108.0, 320.0));
    let (outer_rect, _) = ui.allocate_exact_size(desired, Sense::hover());

    if !ui.is_rect_visible(outer_rect) {
        return None;
    }

    let painter = ui.painter();
    painter.rect(
        outer_rect,
        CornerRadius::same(8),
        theme::BG_MAIN,
        Stroke::new(1.0, theme::BORDER_SUBTLE),
        StrokeKind::Inside,
    );

    // Inner plot area reserving space for dB Y-axis labels and frequency X-axis labels.
    let plot_rect = Rect::from_min_max(
        pos2(outer_rect.left() + 40.0, outer_rect.top() + 12.0),
        pos2(outer_rect.right() - 14.0, outer_rect.bottom() - 22.0),
    );
    if plot_rect.width() < 40.0 || plot_rect.height() < 40.0 {
        return None;
    }

    let log_min = GRAPH_MIN_HZ.ln();
    let log_max = GRAPH_MAX_HZ.ln();
    let log_span = log_max - log_min;
    let db_span = GRAPH_MAX_DB - GRAPH_MIN_DB;

    let freq_to_x = |hz: f32| -> f32 {
        let clamped = hz.clamp(GRAPH_MIN_HZ, GRAPH_MAX_HZ);
        let t = (clamped.ln() - log_min) / log_span;
        plot_rect.left() + t * plot_rect.width()
    };

    let x_to_freq = |x: f32| -> f32 {
        let t = ((x - plot_rect.left()) / plot_rect.width()).clamp(0.0, 1.0);
        (log_min + t * log_span).exp()
    };

    let db_to_y = |db: f32| -> f32 {
        let clamped = db.clamp(GRAPH_MIN_DB, GRAPH_MAX_DB);
        let t = (GRAPH_MAX_DB - clamped) / db_span;
        plot_rect.top() + t * plot_rect.height()
    };

    let y_to_db = |y: f32| -> f32 {
        let t = ((y - plot_rect.top()) / plot_rect.height()).clamp(0.0, 1.0);
        GRAPH_MAX_DB - t * db_span
    };

    let zero_y = db_to_y(0.0);

    // 1. Horizontal dB gridlines & labels
    for &db in &DB_GRIDLINES {
        let y = db_to_y(db);
        let is_zero = db.abs() < 0.01;
        let line_color = if is_zero {
            Color32::from_rgb(0x47, 0x55, 0x69)
        } else {
            Color32::from_rgba_unmultiplied(0x2C, 0x33, 0x45, 160)
        };
        painter.line_segment(
            [pos2(plot_rect.left(), y), pos2(plot_rect.right(), y)],
            Stroke::new(if is_zero { 1.3 } else { 0.8 }, line_color),
        );

        let label = if db > 0.0 {
            format!("+{db:.0}")
        } else {
            format!("{db:.0}")
        };
        painter.text(
            pos2(plot_rect.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            label,
            FontId::monospace(10.0),
            if is_zero {
                theme::TEXT_PRIMARY
            } else {
                theme::TEXT_MUTED
            },
        );
    }

    // 2. Vertical logarithmic reference frequency gridlines
    for &(freq, label) in &FREQ_GRIDLINES {
        let x = freq_to_x(freq);
        painter.line_segment(
            [pos2(x, plot_rect.top()), pos2(x, plot_rect.bottom())],
            Stroke::new(0.8, Color32::from_rgba_unmultiplied(0x2C, 0x33, 0x45, 145)),
        );
        painter.text(
            pos2(x, plot_rect.bottom() + 10.0),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(10.5),
            theme::TEXT_MUTED,
        );
    }

    let clipped_painter = painter.with_clip_rect(plot_rect);

    // 3. Optional real-time FFT spectrum overlay (#8B5CF6)
    if spectrum_source != SpectrumSource::Off
        && !spectrum_bands.is_empty()
        && spectrum_bands.len() == spectrum_freqs.len()
    {
        let spec_span = (MAX_SPECTRUM_DB - MIN_SPECTRUM_DB).max(1.0);
        let mut spec_points: Vec<Pos2> = Vec::with_capacity(spectrum_bands.len());
        for (&freq, &db) in spectrum_freqs.iter().zip(spectrum_bands.iter()) {
            let x = freq_to_x(freq);
            let norm = ((db - MIN_SPECTRUM_DB) / spec_span).clamp(0.0, 1.0);
            let y = plot_rect.bottom() - norm * (plot_rect.height() - 6.0);
            spec_points.push(pos2(x, y));
        }

        if spec_points.len() >= 2 {
            let fill_mesh =
                build_baseline_strip_mesh(&spec_points, plot_rect.bottom(), theme::SECONDARY_DIM);
            clipped_painter.add(Shape::mesh(fill_mesh));
            clipped_painter.add(Shape::line(spec_points, Stroke::new(1.4, theme::SECONDARY)));
        }

        // Explicit translucent source badge (LIVE MONITOR vs DSP TEST SIGNAL (SYNTHETIC))
        let (badge_text, badge_border) = match spectrum_source {
            SpectrumSource::LiveMonitor => (texts.badge_live_monitor, theme::PRIMARY),
            SpectrumSource::DspTestSignal => (texts.badge_test_signal, theme::SECONDARY),
            SpectrumSource::Off => ("", theme::BORDER_SUBTLE),
        };
        if !badge_text.is_empty() {
            let galley = painter.layout_no_wrap(
                badge_text.to_string(),
                FontId::monospace(10.0),
                theme::TEXT_PRIMARY,
            );
            let pad = vec2(8.0, 3.5);
            let badge_size = galley.size() + pad * 2.0;
            let badge_rect = Rect::from_min_size(
                pos2(
                    plot_rect.right() - badge_size.x - 6.0,
                    plot_rect.top() + 6.0,
                ),
                badge_size,
            );
            painter.rect(
                badge_rect,
                CornerRadius::same(5),
                Color32::from_rgba_unmultiplied(0x10, 0x12, 0x18, 215),
                Stroke::new(1.0, badge_border),
                StrokeKind::Inside,
            );
            painter.galley(
                pos2(badge_rect.left() + pad.x, badge_rect.top() + pad.y),
                galley,
                theme::TEXT_PRIMARY,
            );
        }
    }

    let params = eq.params();

    // 4. Individual filter shape highlight for the currently selected band
    if enabled && selected_band < BAND_COUNT && params.band_enabled[selected_band] {
        let preamp_db = params.preamp_db;
        let baseline_y = db_to_y(preamp_db);
        let band_samples =
            eq.sample_band_curve(selected_band, CURVE_SAMPLES, GRAPH_MIN_HZ, GRAPH_MAX_HZ);
        let band_points: Vec<Pos2> = band_samples
            .iter()
            .map(|&(freq, db)| pos2(freq_to_x(freq), db_to_y(db + preamp_db)))
            .collect();

        if band_points.len() >= 2 {
            let band_fill = Color32::from_rgba_unmultiplied(0x8B, 0x5C, 0xF6, 36);
            let band_mesh = build_baseline_strip_mesh(&band_points, baseline_y, band_fill);
            clipped_painter.add(Shape::mesh(band_mesh));
            clipped_painter.add(Shape::line(band_points, Stroke::new(1.2, theme::SECONDARY)));
        }
    }

    // 5. Composite frequency response curve sampled directly from GraphicEqualizer
    let curve_samples = eq.sample_frequency_curve(CURVE_SAMPLES, GRAPH_MIN_HZ, GRAPH_MAX_HZ);
    let curve_points: Vec<Pos2> = curve_samples
        .iter()
        .map(|&(freq, db)| pos2(freq_to_x(freq), db_to_y(db)))
        .collect();

    if curve_points.len() >= 2 {
        let (fill_color, glow_color, stroke_color) = if enabled {
            (
                theme::PRIMARY_DIM,
                Color32::from_rgba_unmultiplied(0x00, 0xD4, 0xAA, 55),
                theme::PRIMARY,
            )
        } else {
            (
                Color32::from_rgba_unmultiplied(0x94, 0xA3, 0xB8, 28),
                Color32::from_rgba_unmultiplied(0x94, 0xA3, 0xB8, 25),
                Color32::from_rgb(0x64, 0x74, 0x8B),
            )
        };

        let curve_mesh = build_baseline_strip_mesh(&curve_points, zero_y, fill_color);
        clipped_painter.add(Shape::mesh(curve_mesh));
        clipped_painter.add(Shape::line(
            curve_points.clone(),
            Stroke::new(5.0, glow_color),
        ));
        clipped_painter.add(Shape::line(curve_points, Stroke::new(2.2, stroke_color)));
    }

    // 6. Interactive 10-band circular control nodes (render selected node last so it stays on top)
    let mut action: Option<GraphAction> = None;
    let mut draw_order = Vec::with_capacity(BAND_COUNT);
    for idx in 0..BAND_COUNT {
        if idx != selected_band {
            draw_order.push(idx);
        }
    }
    if selected_band < BAND_COUNT {
        draw_order.push(selected_band);
    }

    for idx in draw_order {
        let freq = params.freqs_hz[idx];
        let band_on = params.band_enabled[idx];
        let kind = params.filter_kinds[idx];
        let x = freq_to_x(freq);
        let display_db = if !enabled {
            0.0
        } else if !band_on {
            params.preamp_db
        } else if kind.uses_gain() {
            params.gains_db[idx] + params.preamp_db
        } else {
            eq.frequency_response_db(freq)
        }
        .clamp(GRAPH_MIN_DB, GRAPH_MAX_DB);
        let y = db_to_y(display_db);
        let node_center = pos2(x, y);

        let hit_rect = Rect::from_center_size(node_center, vec2(22.0, 22.0));
        let node_id = ui.make_persistent_id(("aura_graph_band_node", idx));
        let node_resp = ui.interact(hit_rect, node_id, Sense::click_and_drag());

        if node_resp.secondary_clicked() {
            action = Some(GraphAction::ToggleBandEnabled(idx));
        } else if node_resp.double_clicked() {
            action = Some(GraphAction::SetBandGain {
                band: idx,
                gain_db: 0.0,
            });
        } else if node_resp.dragged()
            && let Some(pointer_pos) = node_resp.interact_pointer_pos()
        {
            let target_total_db = y_to_db(pointer_pos.y);
            let raw_gain = target_total_db - params.preamp_db;
            let snapped = ((raw_gain * 10.0).round() / 10.0).clamp(MIN_GAIN_DB, MAX_GAIN_DB);
            let clean_gain = if snapped.abs() < 0.05 { 0.0 } else { snapped };

            if parametric_mode {
                let raw_freq = x_to_freq(pointer_pos.x).clamp(MIN_FREQ_HZ, MAX_FREQ_HZ);
                let new_freq = if raw_freq < 1000.0 {
                    raw_freq.round()
                } else {
                    (raw_freq / 10.0).round() * 10.0
                }
                .clamp(MIN_FREQ_HZ, MAX_FREQ_HZ);
                action = Some(GraphAction::SetBandFreqAndGain {
                    band: idx,
                    freq_hz: new_freq,
                    gain_db: clean_gain,
                });
            } else {
                action = Some(GraphAction::SetBandGain {
                    band: idx,
                    gain_db: clean_gain,
                });
            }
        } else if node_resp.clicked() {
            action = Some(GraphAction::SelectBand(idx));
        } else if node_resp.hovered() {
            let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll_y.abs() > 0.5 {
                let factor = if scroll_y > 0.0 { 1.1 } else { 1.0 / 1.1 };
                let next_q = (params.q_factors[idx] * factor).clamp(MIN_Q, MAX_Q);
                action = Some(GraphAction::AdjustBandQ {
                    band: idx,
                    q: next_q,
                });
            }
        }

        let is_selected = idx == selected_band;
        let is_hot = node_resp.hovered() || node_resp.dragged();
        let active_node = enabled && band_on;
        let node_accent = if active_node {
            theme::PRIMARY
        } else {
            Color32::from_rgb(0x64, 0x74, 0x8B)
        };

        if is_selected || is_hot {
            painter.circle_filled(
                node_center,
                if is_selected { 11.5 } else { 9.5 },
                Color32::from_rgba_unmultiplied(
                    node_accent.r(),
                    node_accent.g(),
                    node_accent.b(),
                    if is_selected { 55 } else { 42 },
                ),
            );
        }

        let radius = if is_selected {
            7.8
        } else if is_hot {
            6.6
        } else {
            6.0
        };
        let fill = if is_selected && active_node {
            Color32::from_rgb(0x16, 0x2B, 0x2D)
        } else {
            theme::BG_MAIN
        };
        painter.circle(
            node_center,
            radius,
            fill,
            Stroke::new(if is_selected { 2.2 } else { 1.8 }, node_accent),
        );

        painter.text(
            node_center,
            Align2::CENTER_CENTER,
            format!("{}", idx + 1),
            FontId::monospace(9.5),
            if active_node {
                theme::TEXT_PRIMARY
            } else {
                theme::TEXT_MUTED
            },
        );

        let kind_label = filter_kind_label(kind, texts);
        let tooltip = format!(
            "{} {} ({}) • {} • {} dB • Q {:.2}",
            texts.band_prefix,
            idx + 1,
            kind_label,
            format_freq_label(freq),
            format_db_value(params.gains_db[idx]),
            params.q_factors[idx],
        );
        node_resp.on_hover_text(tooltip);
    }

    action
}

const fn filter_kind_label(kind: FilterKind, texts: &Texts) -> &'static str {
    match kind {
        FilterKind::LowShelf => texts.filter_low_shelf,
        FilterKind::Peaking => texts.filter_peaking,
        FilterKind::HighShelf => texts.filter_high_shelf,
        FilterKind::HighPass => texts.filter_high_pass,
        FilterKind::LowPass => texts.filter_low_pass,
        FilterKind::Notch => texts.filter_notch,
    }
}

/// Builds an artifact-free triangle-strip `Mesh` filling the vertical region between
/// a polyline and a horizontal baseline (`baseline_y`), supporting arbitrary concave
/// curves crossing above and below `baseline_y`.
fn build_baseline_strip_mesh(points: &[Pos2], baseline_y: f32, color: Color32) -> Mesh {
    let mut mesh = Mesh::default();
    if points.len() < 2 {
        return mesh;
    }

    mesh.vertices.reserve(points.len() * 2);
    mesh.indices.reserve((points.len() - 1) * 6);

    for &pt in points {
        mesh.colored_vertex(pt, color);
        mesh.colored_vertex(pos2(pt.x, baseline_y), color);
    }

    for i in 0..(points.len() - 1) {
        let base = (i * 2) as u32;
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base + 1, base + 3, base + 2);
    }

    mesh
}
