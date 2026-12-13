use aura_dsp::{
    BAND_COUNT, BAND_FREQUENCIES, DEFAULT_BAND_ENABLED, DEFAULT_BAND_FILTER_KINDS,
    DEFAULT_BAND_Q_FACTORS, DEFAULT_Q, FilterKind, SHELF_DEFAULT_Q, TONE_BASS_FREQ_HZ,
    TONE_TILT_FREQ_HZ, TONE_TILT_Q, TONE_TREBLE_FREQ_HZ,
};

use crate::{Preset, PresetCategory, PresetError};

#[derive(Debug, Clone, Copy)]
struct ParsedFilter {
    enabled: bool,
    kind: FilterKind,
    freq_hz: f32,
    gain_db: f32,
    q: f32,
}

#[inline]
fn normalize_zero(value: f32) -> f32 {
    if value == 0.0 { 0.0 } else { value }
}

fn format_freq_value(freq_hz: f32) -> String {
    if (freq_hz - freq_hz.round()).abs() < 0.05 {
        format!("{:.0}", freq_hz.round())
    } else {
        format!("{freq_hz:.1}")
    }
}

const fn autoeq_filter_code(kind: FilterKind) -> &'static str {
    match kind {
        FilterKind::LowShelf => "LS",
        FilterKind::Peaking => "PK",
        FilterKind::HighShelf => "HS",
        FilterKind::HighPass => "HPQ",
        FilterKind::LowPass => "LPQ",
        FilterKind::Notch => "NO",
    }
}

fn strip_inline_comment(line: &str) -> &str {
    let before_hash = line.split_once('#').map_or(line, |(head, _)| head);
    before_hash
        .split_once("//")
        .map_or(before_hash, |(head, _)| head)
        .trim()
}

fn parse_number_with_optional_suffix(token: &str) -> Option<(f32, &str)> {
    let trimmed = token.trim().trim_end_matches([',', ';']);
    if trimmed.is_empty() {
        return None;
    }

    let mut split_idx = trimmed.len();
    for (idx, ch) in trimmed.char_indices() {
        if !(ch.is_ascii_digit() || matches!(ch, '+' | '-' | '.' | 'e' | 'E')) {
            split_idx = idx;
            break;
        }
    }

    let (num_part, suffix) = trimmed.split_at(split_idx);
    let value = num_part.parse::<f32>().ok()?;
    if !value.is_finite() {
        return None;
    }
    Some((value, suffix))
}

fn parse_freq_tokens(tokens: &[&str], idx: &mut usize) -> Option<f32> {
    let raw = *tokens.get(*idx)?;
    let (mut val, suffix) = parse_number_with_optional_suffix(raw)?;
    *idx += 1;

    if suffix.eq_ignore_ascii_case("khz") {
        val *= 1000.0;
    } else if suffix.is_empty()
        && let Some(unit) = tokens.get(*idx)
    {
        if unit.eq_ignore_ascii_case("hz") {
            *idx += 1;
        } else if unit.eq_ignore_ascii_case("khz") {
            val *= 1000.0;
            *idx += 1;
        }
    }
    Some(val)
}

fn parse_gain_tokens(tokens: &[&str], idx: &mut usize) -> Option<f32> {
    let raw = *tokens.get(*idx)?;
    let (val, suffix) = parse_number_with_optional_suffix(raw)?;
    *idx += 1;

    if suffix.is_empty()
        && let Some(unit) = tokens.get(*idx)
        && unit.eq_ignore_ascii_case("db")
    {
        *idx += 1;
    }
    Some(val)
}

fn parse_filter_kind(token: &str) -> Option<FilterKind> {
    match token.to_ascii_uppercase().as_str() {
        "PK" | "PEQ" => Some(FilterKind::Peaking),
        "LS" | "LSC" | "LSQ" => Some(FilterKind::LowShelf),
        "HS" | "HSC" | "HSQ" => Some(FilterKind::HighShelf),
        "HP" | "HPQ" => Some(FilterKind::HighPass),
        "LP" | "LPQ" => Some(FilterKind::LowPass),
        "NO" => Some(FilterKind::Notch),
        _ => None,
    }
}

fn default_q_for_kind(kind: FilterKind) -> f32 {
    match kind {
        FilterKind::LowShelf
        | FilterKind::HighShelf
        | FilterKind::HighPass
        | FilterKind::LowPass => SHELF_DEFAULT_Q,
        FilterKind::Peaking | FilterKind::Notch => DEFAULT_Q,
    }
}

fn parse_filter_rhs(rhs: &str) -> Result<Option<ParsedFilter>, PresetError> {
    let tokens: Vec<&str> = rhs.split_whitespace().collect();
    if tokens.len() < 2 {
        return Err(PresetError::AutoEqParse(format!(
            "incomplete filter directive: '{rhs}'"
        )));
    }

    let enabled = if tokens[0].eq_ignore_ascii_case("on") {
        true
    } else if tokens[0].eq_ignore_ascii_case("off") {
        false
    } else {
        return Err(PresetError::AutoEqParse(format!(
            "expected ON or OFF in filter directive: '{rhs}'"
        )));
    };

    if tokens[1].eq_ignore_ascii_case("none") {
        return Ok(None);
    }

    let Some(kind) = parse_filter_kind(tokens[1]) else {
        return Err(PresetError::AutoEqParse(format!(
            "unsupported filter type '{}' in '{rhs}'",
            tokens[1]
        )));
    };

    let mut freq_hz: Option<f32> = None;
    let mut gain_db: f32 = 0.0;
    let mut q: f32 = default_q_for_kind(kind);

    let mut idx = 2;
    while idx < tokens.len() {
        let key = tokens[idx];
        idx += 1;
        if key.eq_ignore_ascii_case("fc") {
            freq_hz = parse_freq_tokens(&tokens, &mut idx);
        } else if key.eq_ignore_ascii_case("gain") {
            if let Some(g) = parse_gain_tokens(&tokens, &mut idx) {
                gain_db = g;
            }
        } else if key.eq_ignore_ascii_case("q")
            && let Some(raw_q) = tokens.get(idx)
            && let Some((parsed_q, _)) = parse_number_with_optional_suffix(raw_q)
        {
            q = parsed_q;
            idx += 1;
        }
    }

    let Some(freq_hz) = freq_hz else {
        return Err(PresetError::AutoEqParse(format!(
            "missing Fc frequency in filter directive: '{rhs}'"
        )));
    };

    Ok(Some(ParsedFilter {
        enabled,
        kind,
        freq_hz,
        gain_db,
        q,
    }))
}

fn interpolate_log_freq(points: &[(f32, f32)], target_hz: f32) -> f32 {
    if points.is_empty() {
        return 0.0;
    }
    if target_hz <= points[0].0 {
        return points[0].1;
    }
    let last = points[points.len() - 1];
    if target_hz >= last.0 {
        return last.1;
    }

    for pair in points.windows(2) {
        let (f0, g0) = pair[0];
        let (f1, g1) = pair[1];
        if target_hz >= f0 && target_hz <= f1 {
            let log_span = f1.ln() - f0.ln();
            if !log_span.is_finite() || log_span.abs() <= 1e-6 {
                return g0;
            }
            let t = ((target_hz.ln() - f0.ln()) / log_span).clamp(0.0, 1.0);
            return g0 + t * (g1 - g0);
        }
    }

    last.1
}

/// Parses an AutoEQ / Equalizer APO `.txt` preset (Parametric `Filter N:` or `GraphicEQ:`)
/// into a sanitized AuraEQ [`Preset`].
pub fn parse_autoeq_txt(name: &str, input: &str) -> Result<Preset, PresetError> {
    let trimmed_name = name.trim();
    if trimmed_name.is_empty() {
        return Err(PresetError::EmptyName);
    }

    let body = input.trim_start_matches('\u{feff}');
    if body.trim().is_empty() {
        return Err(PresetError::AutoEqParse(
            "AutoEQ preset text is empty".to_string(),
        ));
    }

    let mut preamp_db = 0.0_f32;
    let mut has_preamp = false;
    let mut parsed_filters: Vec<ParsedFilter> = Vec::new();
    let mut graphic_eq_points: Vec<(f32, f32)> = Vec::new();

    for raw_line in body.lines() {
        let line = strip_inline_comment(raw_line);
        if line.is_empty() {
            continue;
        }
        let Some((lhs, rhs)) = line.split_once(':') else {
            continue;
        };
        let directive = lhs.trim();
        let value = rhs.trim();

        if directive.eq_ignore_ascii_case("preamp") {
            let tokens: Vec<&str> = value.split_whitespace().collect();
            let mut idx = 0;
            if let Some(val) = parse_gain_tokens(&tokens, &mut idx) {
                preamp_db = val;
                has_preamp = true;
            } else {
                return Err(PresetError::AutoEqParse(format!(
                    "invalid Preamp value: '{value}'"
                )));
            }
        } else if directive
            .split_whitespace()
            .next()
            .is_some_and(|head| head.eq_ignore_ascii_case("filter"))
        {
            if let Some(filter) = parse_filter_rhs(value)? {
                parsed_filters.push(filter);
            }
        } else if directive.eq_ignore_ascii_case("graphiceq") {
            for segment in value.split(';') {
                let mut parts = segment.split_whitespace();
                let Some(f_tok) = parts.next() else {
                    continue;
                };
                let Some(g_tok) = parts.next() else {
                    continue;
                };
                if let (Some((freq, _)), Some((gain, _))) = (
                    parse_number_with_optional_suffix(f_tok),
                    parse_number_with_optional_suffix(g_tok),
                ) && freq > 0.0
                {
                    graphic_eq_points.push((freq, gain));
                }
            }
        }
    }

    if !parsed_filters.is_empty() {
        let mut gains_db = [0.0_f32; BAND_COUNT];
        let mut freqs_hz = BAND_FREQUENCIES;
        let mut q_factors = DEFAULT_BAND_Q_FACTORS;
        let mut filter_kinds = DEFAULT_BAND_FILTER_KINDS;
        let mut band_enabled = [false; BAND_COUNT];
        let mut hpf_enabled = false;
        let mut hpf_freq_hz: Option<f32> = None;
        let mut lpf_enabled = false;
        let mut lpf_freq_hz: Option<f32> = None;

        for (idx, filter) in parsed_filters.iter().enumerate() {
            if idx < BAND_COUNT {
                band_enabled[idx] = filter.enabled;
                filter_kinds[idx] = filter.kind;
                freqs_hz[idx] = filter.freq_hz;
                gains_db[idx] = if filter.kind.uses_gain() {
                    filter.gain_db
                } else {
                    0.0
                };
                q_factors[idx] = filter.q;
            } else if filter.kind == FilterKind::HighPass && hpf_freq_hz.is_none() {
                hpf_enabled = filter.enabled;
                hpf_freq_hz = Some(filter.freq_hz);
            } else if filter.kind == FilterKind::LowPass && lpf_freq_hz.is_none() {
                lpf_enabled = filter.enabled;
                lpf_freq_hz = Some(filter.freq_hz);
            }
        }

        let preset = Preset {
            name: trimmed_name.to_string(),
            category: PresetCategory::Custom,
            description: "Imported from AutoEQ / Equalizer APO parametric text".to_string(),
            preamp_db,
            gains_db,
            freqs_hz: Some(freqs_hz),
            q_factors: Some(q_factors),
            filter_kinds: Some(filter_kinds),
            band_enabled: Some(band_enabled),
            hpf_enabled,
            hpf_freq_hz,
            lpf_enabled,
            lpf_freq_hz,
            balance: 0.0,
            tone_bass_db: None,
            tone_treble_db: None,
            tone_tilt_db: None,
            builtin: false,
        };
        return Ok(preset.sanitized());
    }

    if !graphic_eq_points.is_empty() {
        graphic_eq_points.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut gains_db = [0.0_f32; BAND_COUNT];
        for (idx, &band_freq) in BAND_FREQUENCIES.iter().enumerate() {
            gains_db[idx] = interpolate_log_freq(&graphic_eq_points, band_freq);
        }

        let preset = Preset {
            name: trimmed_name.to_string(),
            category: PresetCategory::Custom,
            description: "Imported from AutoEQ / Equalizer APO GraphicEQ text".to_string(),
            preamp_db,
            gains_db,
            freqs_hz: Some(BAND_FREQUENCIES),
            q_factors: Some(DEFAULT_BAND_Q_FACTORS),
            filter_kinds: Some(DEFAULT_BAND_FILTER_KINDS),
            band_enabled: Some(DEFAULT_BAND_ENABLED),
            hpf_enabled: false,
            hpf_freq_hz: None,
            lpf_enabled: false,
            lpf_freq_hz: None,
            balance: 0.0,
            tone_bass_db: None,
            tone_treble_db: None,
            tone_tilt_db: None,
            builtin: false,
        };
        return Ok(preset.sanitized());
    }

    if has_preamp {
        let preset = Preset {
            name: trimmed_name.to_string(),
            category: PresetCategory::Custom,
            description: "Imported from AutoEQ / Equalizer APO text".to_string(),
            preamp_db,
            gains_db: [0.0; BAND_COUNT],
            freqs_hz: Some(BAND_FREQUENCIES),
            q_factors: Some(DEFAULT_BAND_Q_FACTORS),
            filter_kinds: Some(DEFAULT_BAND_FILTER_KINDS),
            band_enabled: Some(DEFAULT_BAND_ENABLED),
            hpf_enabled: false,
            hpf_freq_hz: None,
            lpf_enabled: false,
            lpf_freq_hz: None,
            balance: 0.0,
            tone_bass_db: None,
            tone_treble_db: None,
            tone_tilt_db: None,
            builtin: false,
        };
        return Ok(preset.sanitized());
    }

    Err(PresetError::AutoEqParse(
        "no valid AutoEQ / Equalizer APO directives found".to_string(),
    ))
}

/// Exports an AuraEQ [`Preset`] into standard AutoEQ / Equalizer APO `.txt` format.
#[must_use]
pub fn export_autoeq_txt(preset: &Preset) -> String {
    let clean = preset.sanitized();
    let freqs = clean.freqs_hz.unwrap_or(BAND_FREQUENCIES);
    let qs = clean.q_factors.unwrap_or(DEFAULT_BAND_Q_FACTORS);
    let kinds = clean.filter_kinds.unwrap_or(DEFAULT_BAND_FILTER_KINDS);
    let enabled = clean.band_enabled.unwrap_or(DEFAULT_BAND_ENABLED);

    let mut out = String::with_capacity(640);
    out.push_str(&format!("# AuraEQ Preset: {}\n", clean.name));
    out.push_str(&format!(
        "Preamp: {:.2} dB\n",
        normalize_zero(clean.preamp_db)
    ));

    for i in 0..BAND_COUNT {
        let num = i + 1;
        let on_off = if enabled[i] { "ON" } else { "OFF" };
        let kind = kinds[i];
        let code = autoeq_filter_code(kind);
        let freq_str = format_freq_value(freqs[i]);
        let q = qs[i];

        if kind.uses_gain() {
            let gain = normalize_zero(clean.gains_db[i]);
            out.push_str(&format!(
                "Filter {num}: {on_off} {code} Fc {freq_str} Hz Gain {gain:.2} dB Q {q:.3}\n"
            ));
        } else {
            out.push_str(&format!(
                "Filter {num}: {on_off} {code} Fc {freq_str} Hz Q {q:.3}\n"
            ));
        }
    }

    let mut next_num = BAND_COUNT + 1;
    if clean.hpf_enabled {
        let hpf_hz = clean.hpf_freq_hz.unwrap_or(aura_dsp::DEFAULT_HPF_FREQ_HZ);
        let freq_str = format_freq_value(hpf_hz);
        out.push_str(&format!(
            "Filter {next_num}: ON HPQ Fc {freq_str} Hz Q {SHELF_DEFAULT_Q:.3}\n"
        ));
        next_num += 1;
    }
    if clean.lpf_enabled {
        let lpf_hz = clean.lpf_freq_hz.unwrap_or(aura_dsp::DEFAULT_LPF_FREQ_HZ);
        let freq_str = format_freq_value(lpf_hz);
        out.push_str(&format!(
            "Filter {next_num}: ON LPQ Fc {freq_str} Hz Q {SHELF_DEFAULT_Q:.3}\n"
        ));
        next_num += 1;
    }

    let bass_db = clean.tone_bass_db.unwrap_or(0.0);
    if bass_db.abs() >= 0.05 {
        let freq_str = format_freq_value(TONE_BASS_FREQ_HZ);
        out.push_str(&format!(
            "Filter {next_num}: ON LS Fc {freq_str} Hz Gain {:.2} dB Q {SHELF_DEFAULT_Q:.3}\n",
            normalize_zero(bass_db)
        ));
        next_num += 1;
    }
    let treble_db = clean.tone_treble_db.unwrap_or(0.0);
    if treble_db.abs() >= 0.05 {
        let freq_str = format_freq_value(TONE_TREBLE_FREQ_HZ);
        out.push_str(&format!(
            "Filter {next_num}: ON HS Fc {freq_str} Hz Gain {:.2} dB Q {SHELF_DEFAULT_Q:.3}\n",
            normalize_zero(treble_db)
        ));
        next_num += 1;
    }
    let tilt_db = clean.tone_tilt_db.unwrap_or(0.0);
    if tilt_db.abs() >= 0.05 {
        let freq_str = format_freq_value(TONE_TILT_FREQ_HZ);
        out.push_str(&format!(
            "Filter {next_num}: ON LS Fc {freq_str} Hz Gain {:.2} dB Q {TONE_TILT_Q:.3}\n",
            normalize_zero(-tilt_db)
        ));
        next_num += 1;
        out.push_str(&format!(
            "Filter {next_num}: ON HS Fc {freq_str} Hz Gain {:.2} dB Q {TONE_TILT_Q:.3}\n",
            normalize_zero(tilt_db)
        ));
    }

    out
}
