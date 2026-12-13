//! Interactive high-DPI 2D Parametric Frequency Response & Real-Time FFT Spectrum visualizer.

use aura_dsp::{
    BAND_COUNT, FilterKind, GraphicEqualizer, MAX_FREQ_HZ, MAX_GAIN_DB, MAX_Q, MAX_SPECTRUM_DB,
    MIN_FREQ_HZ, MIN_GAIN_DB, MIN_Q, MIN_SPECTRUM_DB, format_freq_label, format_musical_note,
};
use aura_settings::{GraphDbRange, SpectrumSource, SpectrumStyle, SpectrumTilt};
use egui::{
    Align2, Color32, CornerRadius, FontId, Mesh, Painter, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, Ui, pos2, vec2,
};

use crate::i18n::Texts;
use crate::theme::{self, ThemePalette};
use crate::widgets::format_db_value;

const GRAPH_MIN_HZ: f32 = 20.0;
const GRAPH_MAX_HZ: f32 = 20_000.0;
const CURVE_SAMPLES: usize = 220;
const DB_GRIDLINES_15: [f32; 7] = [-15.0, -10.0, -5.0, 0.0, 5.0, 10.0, 15.0];
const DB_GRIDLINES_6: [f32; 7] = [-6.0, -4.0, -2.0, 0.0, 2.0, 4.0, 6.0];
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
const FREQ_ZONES: [(&str, f32, f32); 7] = [
    ("SUB", 20.0, 60.0),
    ("BASS", 60.0, 250.0),
    ("LOW MID", 250.0, 500.0),
    ("MID", 500.0, 2000.0),
    ("HIGH MID", 2000.0, 4000.0),
    ("PRESENCE", 4000.0, 8000.0),
    ("AIR", 8000.0, 20000.0),
];

/// Display and interaction configuration for [`frequency_response_graph`].
#[derive(Debug, Clone, Copy)]
pub struct GraphViewOptions<'a> {
    pub spectrum_bands: &'a [f32],
    pub spectrum_peak_hold: &'a [f32],
    pub spectrum_freqs: &'a [f32],
    pub spectrum_source: SpectrumSource,
    pub spectrum_style: SpectrumStyle,
    pub spectrum_tilt: SpectrumTilt,
    pub show_peak_hold: bool,
    pub show_freq_zones: bool,
    pub db_range: GraphDbRange,
    pub selected_band: usize,
    pub parametric_mode: bool,
    pub enabled: bool,
}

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

/// Applies visual studio RTA slope calibration pivoting at `1 kHz` without mutating raw DSP math.
#[must_use]
pub fn apply_spectrum_tilt(db: f32, freq_hz: f32, tilt: SpectrumTilt) -> f32 {
    if !db.is_finite() {
        return MIN_SPECTRUM_DB;
    }
    let safe_hz = if freq_hz.is_finite() {
        freq_hz.max(1.0)
    } else {
        1000.0
    };
    let tilted = db + tilt.db_per_octave() * (safe_hz / 1000.0).log2();
    tilted.clamp(MIN_SPECTRUM_DB, MAX_SPECTRUM_DB)
}

/// Renders the logarithmic Frequency Response curve, selected band highlight, optional
/// live/test-signal FFT spectrum + peak-hold trace, hover crosshair with musical note readout,
/// frequency zone strip, floating drag callout pill, and 10 interactive 2D band control nodes.
pub fn frequency_response_graph(
    ui: &mut Ui,
    eq: &GraphicEqualizer,
    view: GraphViewOptions<'_>,
    texts: &Texts,
    palette: &ThemePalette,
) -> Option<GraphAction> {
    let GraphViewOptions {
        spectrum_bands,
        spectrum_peak_hold,
        spectrum_freqs,
        spectrum_source,
        spectrum_style,
        spectrum_tilt,
        show_peak_hold,
        show_freq_zones,
        db_range,
        selected_band,
        parametric_mode,
        enabled,
    } = view;

    let (graph_min_db, graph_max_db, db_gridlines): (f32, f32, &[f32]) = match db_range {
        GraphDbRange::Standard15 => (-18.0, 18.0, &DB_GRIDLINES_15),
        GraphDbRange::Precision6 => (-9.0, 9.0, &DB_GRIDLINES_6),
    };

    let available = ui.available_size();
    let desired = vec2(available.x.max(240.0), available.y.clamp(108.0, 340.0));
    let (outer_rect, _) = ui.allocate_exact_size(desired, Sense::hover());

    if !ui.is_rect_visible(outer_rect) {
        return None;
    }

    let painter = ui.painter();
    painter.rect(
        outer_rect,
        CornerRadius::same(8),
        palette.bg_main,
        Stroke::new(1.0, palette.border_subtle),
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
    let db_span = graph_max_db - graph_min_db;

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
        let clamped = db.clamp(graph_min_db, graph_max_db);
        let t = (graph_max_db - clamped) / db_span;
        plot_rect.top() + t * plot_rect.height()
    };

    let y_to_db = |y: f32| -> f32 {
        let t = ((y - plot_rect.top()) / plot_rect.height()).clamp(0.0, 1.0);
        graph_max_db - t * db_span
    };

    let zero_y = db_to_y(0.0);
    let clipped_painter = painter.with_clip_rect(plot_rect);

    // 0. Subtle alternating frequency zone strips & header labels (SUB..AIR)
    if show_freq_zones {
        let zone_tint =
            theme::with_alpha(palette.text_primary, if palette.is_dark { 8 } else { 10 });
        let zone_label_color = theme::with_alpha(palette.text_muted, 165);
        for (idx, &(label, f_lo, f_hi)) in FREQ_ZONES.iter().enumerate() {
            let x0 = freq_to_x(f_lo);
            let x1 = freq_to_x(f_hi);
            if idx % 2 == 1 {
                clipped_painter.rect_filled(
                    Rect::from_min_max(pos2(x0, plot_rect.top()), pos2(x1, plot_rect.bottom())),
                    CornerRadius::ZERO,
                    zone_tint,
                );
            }
            if x1 - x0 >= 34.0 {
                clipped_painter.text(
                    pos2(0.5 * (x0 + x1), plot_rect.top() + 8.0),
                    Align2::CENTER_CENTER,
                    label,
                    FontId::proportional(8.5),
                    zone_label_color,
                );
            }
        }
    }

    // 1. Horizontal dB gridlines & labels
    let subtle_grid = theme::with_alpha(palette.grid_line, if palette.is_dark { 130 } else { 150 });
    for &db in db_gridlines {
        let y = db_to_y(db);
        let is_zero = db.abs() < 0.01;
        let line_color = if is_zero {
            palette.grid_zero
        } else {
            subtle_grid
        };
        painter.line_segment(
            [pos2(plot_rect.left(), y), pos2(plot_rect.right(), y)],
            Stroke::new(if is_zero { 1.3 } else { 0.75 }, line_color),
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
                palette.text_primary
            } else {
                palette.text_muted
            },
        );
    }

    // 2. Vertical logarithmic reference frequency gridlines
    for &(freq, label) in &FREQ_GRIDLINES {
        let x = freq_to_x(freq);
        painter.line_segment(
            [pos2(x, plot_rect.top()), pos2(x, plot_rect.bottom())],
            Stroke::new(0.75, subtle_grid),
        );
        painter.text(
            pos2(x, plot_rect.bottom() + 10.0),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(10.5),
            palette.text_muted,
        );
    }

    let overlay_top_y = if show_freq_zones {
        plot_rect.top() + 16.0
    } else {
        plot_rect.top() + 6.0
    };

    // 3. Optional real-time FFT spectrum overlay (4 styles + visual RTA tilt calibration)
    if spectrum_source != SpectrumSource::Off
        && !spectrum_bands.is_empty()
        && spectrum_bands.len() == spectrum_freqs.len()
    {
        render_spectrum(
            &clipped_painter,
            plot_rect,
            &freq_to_x,
            SpectrumRenderArgs {
                bands_db: spectrum_bands,
                peak_hold_db: spectrum_peak_hold,
                freqs_hz: spectrum_freqs,
                style: spectrum_style,
                tilt: spectrum_tilt,
                show_peak_hold,
                show_freq_zones,
            },
            palette,
        );

        // Explicit translucent source badge (LIVE MONITOR vs DSP TEST SIGNAL (SYNTHETIC))
        let (badge_text, badge_border) = match spectrum_source {
            SpectrumSource::LiveMonitor => (texts.badge_live_monitor, palette.primary),
            SpectrumSource::DspTestSignal => (texts.badge_test_signal, palette.secondary),
            SpectrumSource::Off => ("", palette.border_subtle),
        };
        if !badge_text.is_empty() {
            let galley = painter.layout_no_wrap(
                badge_text.to_string(),
                FontId::monospace(10.0),
                palette.text_primary,
            );
            let pad = vec2(8.0, 3.5);
            let badge_size = galley.size() + pad * 2.0;
            let badge_rect = Rect::from_min_size(
                pos2(plot_rect.right() - badge_size.x - 6.0, overlay_top_y),
                badge_size,
            );
            painter.rect(
                badge_rect,
                CornerRadius::same(5),
                palette.badge_bg,
                Stroke::new(1.0, badge_border),
                StrokeKind::Inside,
            );
            painter.galley(
                pos2(badge_rect.left() + pad.x, badge_rect.top() + pad.y),
                galley,
                palette.text_primary,
            );
        }
    }

    let params = eq.params();

    // 4. Individual filter shape highlight for the currently selected band (vertical gradient fade)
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
            let band_top = theme::with_alpha(palette.secondary, 64);
            let band_bottom = theme::with_alpha(palette.secondary, 0);
            let band_mesh =
                build_gradient_strip_mesh(&band_points, baseline_y, band_top, band_bottom);
            clipped_painter.add(Shape::mesh(band_mesh));
            clipped_painter.add(Shape::line(
                band_points,
                Stroke::new(1.2, palette.secondary),
            ));
        }
    }

    // 4b. Master Tone contour overlay (Bass / Treble / Tilt) layered behind the composite curve
    if enabled && params.has_active_tone() {
        let tone_samples = eq.sample_tone_curve(CURVE_SAMPLES, GRAPH_MIN_HZ, GRAPH_MAX_HZ);
        let tone_points: Vec<Pos2> = tone_samples
            .iter()
            .map(|&(freq, db)| pos2(freq_to_x(freq), db_to_y(db)))
            .collect();
        if tone_points.len() >= 2 {
            clipped_painter.add(Shape::line(
                tone_points,
                Stroke::new(1.3, theme::with_alpha(palette.warning, 165)),
            ));
        }
    }

    // 5. Composite frequency response curve sampled directly from GraphicEqualizer
    let curve_samples = eq.sample_frequency_curve(CURVE_SAMPLES, GRAPH_MIN_HZ, GRAPH_MAX_HZ);
    let curve_points: Vec<Pos2> = curve_samples
        .iter()
        .map(|&(freq, db)| pos2(freq_to_x(freq), db_to_y(db)))
        .collect();

    if curve_points.len() >= 2 {
        let (fill_top, fill_bottom, glow_color, stroke_color) = if enabled {
            (
                theme::with_alpha(palette.primary, if palette.is_dark { 72 } else { 58 }),
                theme::with_alpha(palette.primary, 0),
                theme::with_alpha(palette.primary, 55),
                palette.primary,
            )
        } else {
            (
                theme::with_alpha(palette.text_muted, 34),
                theme::with_alpha(palette.text_muted, 0),
                theme::with_alpha(palette.text_muted, 25),
                palette.disabled,
            )
        };

        let curve_mesh = build_gradient_strip_mesh(&curve_points, zero_y, fill_top, fill_bottom);
        clipped_painter.add(Shape::mesh(curve_mesh));
        clipped_painter.add(Shape::line(
            curve_points.clone(),
            Stroke::new(5.0, glow_color),
        ));
        clipped_painter.add(Shape::line(curve_points, Stroke::new(2.2, stroke_color)));
    }

    // 6. Interactive 10-band circular control nodes (render selected node last so it stays on top)
    let mut action: Option<GraphAction> = None;
    let mut dragged_callout: Option<(usize, Pos2)> = None;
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
        .clamp(graph_min_db, graph_max_db);
        let y = db_to_y(display_db);
        let node_center = pos2(x, y);

        let hit_rect = Rect::from_center_size(node_center, vec2(22.0, 22.0));
        let node_id = ui.make_persistent_id(("aura_graph_band_node", idx));
        let node_resp = ui.interact(hit_rect, node_id, Sense::click_and_drag());

        if node_resp.dragged() {
            dragged_callout = Some((idx, node_center));
        }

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
            palette.primary
        } else {
            palette.disabled
        };

        if is_selected || is_hot {
            painter.circle_filled(
                node_center,
                if is_selected { 11.5 } else { 9.5 },
                theme::with_alpha(node_accent, if is_selected { 65 } else { 42 }),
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
            palette.node_selected_fill
        } else {
            palette.bg_main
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
                palette.text_primary
            } else {
                palette.text_muted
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

    // 6b. Live floating callout pill anchored beside the actively dragged band node
    if let Some((idx, node_center)) = dragged_callout {
        let freq = params.freqs_hz[idx];
        let kind = params.filter_kinds[idx];
        let note = format_musical_note(freq);
        let freq_text = if note.is_empty() {
            format_freq_label(freq)
        } else {
            format!("{} ({note})", format_freq_label(freq))
        };
        let callout = if kind.uses_gain() {
            format!(
                "B{} • {} • {} dB • Q {:.2}",
                idx + 1,
                freq_text,
                format_db_value(params.gains_db[idx]),
                params.q_factors[idx],
            )
        } else {
            format!(
                "B{} • {} • Q {:.2}",
                idx + 1,
                freq_text,
                params.q_factors[idx],
            )
        };

        let galley = painter.layout_no_wrap(callout, FontId::monospace(10.0), palette.text_primary);
        let pad = vec2(7.0, 3.5);
        let pill_size = galley.size() + pad * 2.0;

        let min_x = plot_rect.left() + 4.0;
        let max_x = (plot_rect.right() - pill_size.x - 4.0).max(min_x);
        let pill_x = (node_center.x - pill_size.x * 0.5).clamp(min_x, max_x);

        let preferred_y = node_center.y - 16.0 - pill_size.y;
        let min_y = overlay_top_y;
        let max_y = (plot_rect.bottom() - pill_size.y - 4.0).max(min_y);
        let pill_y = if preferred_y >= min_y {
            preferred_y.clamp(min_y, max_y)
        } else {
            (node_center.y + 16.0).clamp(min_y, max_y)
        };

        let pill_rect = Rect::from_min_size(pos2(pill_x, pill_y), pill_size);
        painter.rect(
            pill_rect,
            CornerRadius::same(6),
            palette.badge_bg,
            Stroke::new(1.2, palette.primary),
            StrokeKind::Inside,
        );
        painter.galley(
            pos2(pill_rect.left() + pad.x, pill_rect.top() + pad.y),
            galley,
            palette.text_primary,
        );
    }

    // 7. Interactive hover crosshair + frequency / musical note / EQ readout pill
    if dragged_callout.is_none()
        && let Some(hover_pos) = ui.input(|i| i.pointer.hover_pos())
        && plot_rect.contains(hover_pos)
    {
        let crosshair_stroke = Stroke::new(0.8, theme::with_alpha(palette.text_muted, 90));
        clipped_painter.line_segment(
            [
                pos2(hover_pos.x, plot_rect.top()),
                pos2(hover_pos.x, plot_rect.bottom()),
            ],
            crosshair_stroke,
        );
        clipped_painter.line_segment(
            [
                pos2(plot_rect.left(), hover_pos.y),
                pos2(plot_rect.right(), hover_pos.y),
            ],
            crosshair_stroke,
        );

        let hover_freq = x_to_freq(hover_pos.x);
        let note = format_musical_note(hover_freq);
        let eq_db = eq.frequency_response_db(hover_freq);
        let readout = if note.is_empty() {
            format!(
                "{} • EQ {} dB",
                format_freq_label(hover_freq),
                format_db_value(eq_db)
            )
        } else {
            format!(
                "{} ({note}) • EQ {} dB",
                format_freq_label(hover_freq),
                format_db_value(eq_db)
            )
        };

        let galley = painter.layout_no_wrap(readout, FontId::monospace(10.0), palette.text_primary);
        let pad = vec2(7.0, 3.0);
        let pill_size = galley.size() + pad * 2.0;
        let pill_rect = Rect::from_min_size(pos2(plot_rect.left() + 6.0, overlay_top_y), pill_size);
        painter.rect(
            pill_rect,
            CornerRadius::same(5),
            palette.badge_bg,
            Stroke::new(1.0, palette.border_subtle),
            StrokeKind::Inside,
        );
        painter.galley(
            pos2(pill_rect.left() + pad.x, pill_rect.top() + pad.y),
            galley,
            palette.text_primary,
        );
    }

    action
}

struct SpectrumRenderArgs<'a> {
    bands_db: &'a [f32],
    peak_hold_db: &'a [f32],
    freqs_hz: &'a [f32],
    style: SpectrumStyle,
    tilt: SpectrumTilt,
    show_peak_hold: bool,
    show_freq_zones: bool,
}

fn render_spectrum(
    painter: &Painter,
    plot_rect: Rect,
    freq_to_x: &impl Fn(f32) -> f32,
    args: SpectrumRenderArgs<'_>,
    palette: &ThemePalette,
) {
    let SpectrumRenderArgs {
        bands_db,
        peak_hold_db,
        freqs_hz,
        style,
        tilt,
        show_peak_hold,
        show_freq_zones,
    } = args;

    let count = bands_db.len().min(freqs_hz.len());
    if count == 0 {
        return;
    }

    let spec_span = (MAX_SPECTRUM_DB - MIN_SPECTRUM_DB).max(1.0);
    let top_pad = if show_freq_zones { 15.0 } else { 6.0 };
    let spec_height = (plot_rect.height() - top_pad).max(12.0);
    let has_peak = show_peak_hold && peak_hold_db.len() == count;

    let map_level = |raw_db: f32, freq_hz: f32| -> (f32, f32) {
        if !raw_db.is_finite() || raw_db <= MIN_SPECTRUM_DB + 0.05 {
            return (plot_rect.bottom(), 0.0);
        }
        let tilted = apply_spectrum_tilt(raw_db, freq_hz, tilt);
        let norm = ((tilted - MIN_SPECTRUM_DB) / spec_span).clamp(0.0, 1.0);
        let y = plot_rect.bottom() - norm * spec_height;
        (y, norm)
    };

    let bar_x_span = |i: usize| -> (f32, f32) {
        let cx = freq_to_x(freqs_hz[i]);
        let left_edge = if i == 0 {
            plot_rect.left()
        } else {
            0.5 * (freq_to_x(freqs_hz[i - 1]) + cx)
        };
        let right_edge = if i + 1 == count {
            plot_rect.right()
        } else {
            0.5 * (cx + freq_to_x(freqs_hz[i + 1]))
        };
        let mut x0 = (left_edge + 0.5).max(plot_rect.left());
        let mut x1 = (right_edge - 0.5).min(plot_rect.right());
        if x1 <= x0 + 1.0 {
            let mid = 0.5 * (left_edge + right_edge);
            x0 = (mid - 0.75).max(plot_rect.left());
            x1 = (mid + 0.75).min(plot_rect.right());
        }
        (x0, x1)
    };

    match style {
        SpectrumStyle::SmoothGradient => {
            if count < 2 {
                return;
            }
            let mut spec_points: Vec<Pos2> = Vec::with_capacity(count);
            for i in 0..count {
                let x = freq_to_x(freqs_hz[i]);
                let (y, _) = map_level(bands_db[i], freqs_hz[i]);
                spec_points.push(pos2(x, y));
            }
            let top_color =
                theme::with_alpha(palette.secondary, if palette.is_dark { 105 } else { 78 });
            let bottom_color = theme::with_alpha(palette.secondary, 0);
            let fill_mesh = build_gradient_strip_mesh(
                &spec_points,
                plot_rect.bottom(),
                top_color,
                bottom_color,
            );
            painter.add(Shape::mesh(fill_mesh));
            painter.add(Shape::line(
                spec_points,
                Stroke::new(1.6, palette.secondary),
            ));

            if has_peak {
                let mut peak_points: Vec<Pos2> = Vec::with_capacity(count);
                for i in 0..count {
                    let x = freq_to_x(freqs_hz[i]);
                    let (y, _) = map_level(peak_hold_db[i], freqs_hz[i]);
                    peak_points.push(pos2(x, y));
                }
                painter.add(Shape::line(
                    peak_points,
                    Stroke::new(1.0, theme::with_alpha(palette.secondary, 185)),
                ));
            }
        }
        SpectrumStyle::RtaBars => {
            let bar_bottom_color = theme::with_alpha(palette.secondary, 22);
            let peak_cap_color = theme::with_alpha(palette.primary, 230);
            let top_alpha = if palette.is_dark { 165 } else { 135 };

            for i in 0..count {
                let (x0, x1) = bar_x_span(i);
                let (bar_top, norm) = map_level(bands_db[i], freqs_hz[i]);
                if plot_rect.bottom() - bar_top >= 1.0 {
                    let top_accent = lerp_color(
                        palette.secondary,
                        palette.primary,
                        (norm * 1.1).clamp(0.0, 1.0),
                    );
                    let bar_rect =
                        Rect::from_min_max(pos2(x0, bar_top), pos2(x1, plot_rect.bottom()));
                    let bar_mesh = build_vertical_gradient_rect_mesh(
                        bar_rect,
                        theme::with_alpha(top_accent, top_alpha),
                        bar_bottom_color,
                    );
                    painter.add(Shape::mesh(bar_mesh));
                    painter.line_segment(
                        [pos2(x0, bar_top + 0.75), pos2(x1, bar_top + 0.75)],
                        Stroke::new(1.5, theme::with_alpha(top_accent, 235)),
                    );
                }

                if has_peak {
                    let (peak_y, peak_norm) = map_level(peak_hold_db[i], freqs_hz[i]);
                    if peak_norm > 0.01 {
                        let cap_rect = Rect::from_min_max(
                            pos2(x0, (peak_y - 1.0).max(plot_rect.top())),
                            pos2(x1, (peak_y + 1.0).min(plot_rect.bottom())),
                        );
                        painter.rect_filled(cap_rect, CornerRadius::same(1), peak_cap_color);
                    }
                }
            }
        }
        SpectrumStyle::LedMatrix => {
            const BLOCK_H: f32 = 3.0;
            const GAP_Y: f32 = 1.5;
            const STEP_Y: f32 = BLOCK_H + GAP_Y;
            let max_steps = (spec_height / STEP_Y).floor().max(1.0) as usize;
            let primary_alpha = if palette.is_dark { 170 } else { 150 };
            let warn_alpha = if palette.is_dark { 190 } else { 170 };
            let danger_alpha = if palette.is_dark { 205 } else { 190 };

            let led_color = |seg_norm: f32, bright: bool| -> Color32 {
                if seg_norm < 0.72 {
                    if bright {
                        palette.primary
                    } else {
                        theme::with_alpha(palette.primary, primary_alpha)
                    }
                } else if seg_norm < 0.90 {
                    if bright {
                        palette.warning
                    } else {
                        theme::with_alpha(palette.warning, warn_alpha)
                    }
                } else if bright {
                    palette.danger
                } else {
                    theme::with_alpha(palette.danger, danger_alpha)
                }
            };

            for i in 0..count {
                let (x0, x1) = bar_x_span(i);
                let (bar_top, _) = map_level(bands_db[i], freqs_hz[i]);
                let lit_blocks = (((plot_rect.bottom() - bar_top) / STEP_Y).floor().max(0.0)
                    as usize)
                    .min(max_steps);

                for step in 0..lit_blocks {
                    let seg_bottom = plot_rect.bottom() - step as f32 * STEP_Y;
                    let seg_top = seg_bottom - BLOCK_H;
                    let seg_norm = (step as f32 + 0.5) / max_steps as f32;
                    painter.rect_filled(
                        Rect::from_min_max(pos2(x0, seg_top), pos2(x1, seg_bottom)),
                        CornerRadius::same(1),
                        led_color(seg_norm, false),
                    );
                }

                if has_peak {
                    let (peak_y, peak_norm) = map_level(peak_hold_db[i], freqs_hz[i]);
                    if peak_norm > 0.01 {
                        let peak_step = (((plot_rect.bottom() - peak_y) / STEP_Y).floor().max(0.0)
                            as usize)
                            .min(max_steps.saturating_sub(1));
                        let seg_bottom = plot_rect.bottom() - peak_step as f32 * STEP_Y;
                        let seg_top = seg_bottom - BLOCK_H;
                        let seg_norm = (peak_step as f32 + 0.5) / max_steps as f32;
                        painter.rect_filled(
                            Rect::from_min_max(pos2(x0, seg_top), pos2(x1, seg_bottom)),
                            CornerRadius::same(1),
                            led_color(seg_norm, true),
                        );
                    }
                }
            }
        }
        SpectrumStyle::MinimalLine => {
            if count < 2 {
                return;
            }
            let mut spec_points: Vec<Pos2> = Vec::with_capacity(count);
            for i in 0..count {
                let x = freq_to_x(freqs_hz[i]);
                let (y, _) = map_level(bands_db[i], freqs_hz[i]);
                spec_points.push(pos2(x, y));
            }
            painter.add(Shape::line(
                spec_points.clone(),
                Stroke::new(4.0, theme::with_alpha(palette.secondary, 36)),
            ));
            painter.add(Shape::line(
                spec_points,
                Stroke::new(1.8, palette.secondary),
            ));

            if has_peak {
                let mut peak_points: Vec<Pos2> = Vec::with_capacity(count);
                for i in 0..count {
                    let x = freq_to_x(freqs_hz[i]);
                    let (y, _) = map_level(peak_hold_db[i], freqs_hz[i]);
                    peak_points.push(pos2(x, y));
                }
                painter.add(Shape::line(
                    peak_points,
                    Stroke::new(1.0, theme::with_alpha(palette.secondary, 160)),
                ));
            }
        }
    }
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

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let k = t.clamp(0.0, 1.0);
    let mix = |u: u8, v: u8| -> u8 {
        (f32::from(u) + (f32::from(v) - f32::from(u)) * k)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

/// Builds an artifact-free triangle-strip `Mesh` filling the vertical region between
/// a polyline and a horizontal baseline (`baseline_y`) with a smooth per-vertex vertical gradient.
fn build_gradient_strip_mesh(
    points: &[Pos2],
    baseline_y: f32,
    top_color: Color32,
    bottom_color: Color32,
) -> Mesh {
    let mut mesh = Mesh::default();
    if points.len() < 2 {
        return mesh;
    }

    mesh.vertices.reserve(points.len() * 2);
    mesh.indices.reserve((points.len() - 1) * 6);

    for &pt in points {
        mesh.colored_vertex(pt, top_color);
        mesh.colored_vertex(pos2(pt.x, baseline_y), bottom_color);
    }

    for i in 0..(points.len() - 1) {
        let base = (i * 2) as u32;
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base + 1, base + 3, base + 2);
    }

    mesh
}

/// Builds a 4-vertex vertical gradient rectangle `Mesh` from `top_color` at `rect.top()`
/// down to `bottom_color` at `rect.bottom()`.
fn build_vertical_gradient_rect_mesh(
    rect: Rect,
    top_color: Color32,
    bottom_color: Color32,
) -> Mesh {
    let mut mesh = Mesh::default();
    mesh.vertices.reserve(4);
    mesh.indices.reserve(6);

    mesh.colored_vertex(rect.left_top(), top_color);
    mesh.colored_vertex(rect.right_top(), top_color);
    mesh.colored_vertex(rect.left_bottom(), bottom_color);
    mesh.colored_vertex(rect.right_bottom(), bottom_color);

    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);

    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spectrum_tilt_pivots_at_1khz_and_clamps_safely() {
        // 1 kHz pivot must be unchanged for every tilt mode
        for tilt in SpectrumTilt::ALL {
            let at_pivot = apply_spectrum_tilt(-40.0, 1000.0, tilt);
            assert!(
                (at_pivot - (-40.0)).abs() < 1e-5,
                "expected -40.0 at 1 kHz pivot for {tilt:?}, got {at_pivot}"
            );
        }

        // One octave above 1 kHz (2 kHz) adds exact slope; one octave below (500 Hz) subtracts it
        assert!((apply_spectrum_tilt(-40.0, 2000.0, SpectrumTilt::Flat0) - (-40.0)).abs() < 1e-5);
        assert!((apply_spectrum_tilt(-40.0, 2000.0, SpectrumTilt::Pink3) - (-37.0)).abs() < 1e-5);
        assert!((apply_spectrum_tilt(-40.0, 500.0, SpectrumTilt::Pink3) - (-43.0)).abs() < 1e-5);
        assert!(
            (apply_spectrum_tilt(-40.0, 2000.0, SpectrumTilt::Studio45) - (-35.5)).abs() < 1e-5
        );
        assert!((apply_spectrum_tilt(-40.0, 500.0, SpectrumTilt::Studio45) - (-44.5)).abs() < 1e-5);

        // Extreme values clamp cleanly to [MIN_SPECTRUM_DB, MAX_SPECTRUM_DB] and sanitize NaN
        assert_eq!(
            apply_spectrum_tilt(0.0, 16_000.0, SpectrumTilt::Studio45),
            MAX_SPECTRUM_DB
        );
        assert_eq!(
            apply_spectrum_tilt(-90.0, 20.0, SpectrumTilt::Studio45),
            MIN_SPECTRUM_DB
        );
        assert_eq!(
            apply_spectrum_tilt(f32::NAN, 1000.0, SpectrumTilt::Pink3),
            MIN_SPECTRUM_DB
        );
    }

    #[test]
    fn gradient_mesh_builders_generate_expected_vertices_and_indices() {
        let top = Color32::from_rgba_unmultiplied(0, 212, 170, 90);
        let bottom = Color32::from_rgba_unmultiplied(0, 212, 170, 0);
        let pts = [pos2(10.0, 20.0), pos2(20.0, 15.0), pos2(30.0, 25.0)];
        let strip = build_gradient_strip_mesh(&pts, 100.0, top, bottom);
        assert_eq!(strip.vertices.len(), 6);
        assert_eq!(strip.indices.len(), 12);
        assert_eq!(strip.vertices[0].color, top);
        assert_eq!(strip.vertices[1].color, bottom);

        let bar = build_vertical_gradient_rect_mesh(
            Rect::from_min_max(pos2(0.0, 10.0), pos2(8.0, 100.0)),
            top,
            bottom,
        );
        assert_eq!(bar.vertices.len(), 4);
        assert_eq!(bar.indices.len(), 6);
        assert_eq!(bar.vertices[0].color, top);
        assert_eq!(bar.vertices[2].color, bottom);
    }
}
