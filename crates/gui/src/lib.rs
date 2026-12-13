//! AuraEQ modern pro-audio desktop GUI built with `eframe 0.38` and `egui 0.38`.

pub mod app;
pub mod fonts;
pub mod graph;
pub mod history;
pub mod i18n;
pub mod theme;
pub mod widgets;

pub use app::{AudioMonitorTap, AuraEqApp, NoopMonitorTap};

pub const APP_TITLE: &str = "AuraEQ — System-Wide Audio Equalizer";
pub const DEFAULT_WINDOW_WIDTH: f32 = 1100.0;
pub const DEFAULT_WINDOW_HEIGHT: f32 = 680.0;
pub const MIN_WINDOW_WIDTH: f32 = 860.0;
pub const MIN_WINDOW_HEIGHT: f32 = 560.0;

/// Decodes the embedded 128×128 PNG application icon for the OS window & taskbar.
#[must_use]
pub fn app_icon_data() -> Option<egui::IconData> {
    const ICON_PNG: &[u8] = include_bytes!("../../../assets/icons/hicolor/128x128/apps/auraeq.png");
    match eframe::icon_data::from_png_bytes(ICON_PNG) {
        Ok(icon) => Some(icon),
        Err(err) => {
            tracing::warn!("failed to decode embedded app icon PNG: {err}");
            None
        }
    }
}

/// Builds `eframe::NativeOptions` with responsive dimensions, dark-studio defaults,
/// embedded window icon, and Linux Wayland `app_id = "auraeq"`.
#[must_use]
pub fn default_native_options(width: f32, height: f32) -> eframe::NativeOptions {
    let safe_w = if width.is_finite() && width >= MIN_WINDOW_WIDTH {
        width
    } else {
        DEFAULT_WINDOW_WIDTH
    };
    let safe_h = if height.is_finite() && height >= MIN_WINDOW_HEIGHT {
        height
    } else {
        DEFAULT_WINDOW_HEIGHT
    };

    #[cfg(target_os = "linux")]
    let event_loop_builder: Option<eframe::EventLoopBuilderHook> = if should_prefer_x11_from_env() {
        tracing::info!(
            "using X11/XWayland backend for native OS titlebar decorations on GNOME/Mutter Wayland"
        );
        Some(Box::new(|builder| {
            use winit::platform::x11::EventLoopBuilderExtX11 as _;
            builder.with_x11();
        }))
    } else {
        None
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(APP_TITLE)
        .with_app_id("auraeq")
        .with_decorations(true)
        .with_minimize_button(true)
        .with_maximize_button(true)
        .with_close_button(true)
        .with_inner_size([safe_w, safe_h])
        .with_min_inner_size([MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT]);
    if let Some(icon) = app_icon_data() {
        viewport = viewport.with_icon(icon);
    }

    eframe::NativeOptions {
        viewport,
        #[cfg(target_os = "linux")]
        event_loop_builder,
        ..Default::default()
    }
}

#[cfg(any(target_os = "linux", test))]
fn is_non_empty(value: Option<&str>) -> bool {
    value.is_some_and(|v| !v.trim().is_empty())
}

#[cfg(any(target_os = "linux", test))]
fn desktop_lacks_wayland_ssd(desktop: Option<&str>) -> bool {
    const CSD_ONLY_DESKTOPS: &[&str] = &[
        "gnome", "zorin", "ubuntu", "pop", "pantheon", "budgie", "cinnamon", "unity",
    ];
    desktop.is_some_and(|raw| {
        raw.split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|token| !token.is_empty())
            .any(|token| {
                CSD_ONLY_DESKTOPS
                    .iter()
                    .any(|name| token.eq_ignore_ascii_case(name))
            })
    })
}

#[cfg(any(target_os = "linux", test))]
fn should_prefer_x11_for_native_decorations(
    override_backend: Option<&str>,
    display: Option<&str>,
    wayland_display: Option<&str>,
    current_desktop: Option<&str>,
    session_desktop: Option<&str>,
) -> bool {
    if !is_non_empty(display) {
        return false;
    }

    if let Some(mode) = override_backend.map(str::trim).filter(|s| !s.is_empty()) {
        if mode.eq_ignore_ascii_case("x11") {
            return true;
        }
        if mode.eq_ignore_ascii_case("wayland") {
            return false;
        }
    }

    if !is_non_empty(wayland_display) {
        return false;
    }

    desktop_lacks_wayland_ssd(current_desktop) || desktop_lacks_wayland_ssd(session_desktop)
}

#[cfg(target_os = "linux")]
fn non_empty_env(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}

#[cfg(target_os = "linux")]
fn should_prefer_x11_from_env() -> bool {
    let override_backend = non_empty_env("AURAEQ_WINDOW_BACKEND");
    let display = non_empty_env("DISPLAY");
    let wayland_display =
        non_empty_env("WAYLAND_DISPLAY").or_else(|| non_empty_env("WAYLAND_SOCKET"));
    let current_desktop = non_empty_env("XDG_CURRENT_DESKTOP");
    let session_desktop =
        non_empty_env("XDG_SESSION_DESKTOP").or_else(|| non_empty_env("DESKTOP_SESSION"));

    should_prefer_x11_for_native_decorations(
        override_backend.as_deref(),
        display.as_deref(),
        wayland_display.as_deref(),
        current_desktop.as_deref(),
        session_desktop.as_deref(),
    )
}

#[cfg(test)]
mod tests {
    use aura_settings::{AppTheme, Language};
    use egui::Color32;

    use super::*;

    #[test]
    fn theme_palette_matches_exact_hex_specification() {
        assert_eq!(theme::BG_MAIN, Color32::from_rgb(0x10, 0x12, 0x18));
        assert_eq!(theme::BG_PANEL, Color32::from_rgb(0x19, 0x1D, 0x27));
        assert_eq!(theme::PRIMARY, Color32::from_rgb(0x00, 0xD4, 0xAA));
        assert_eq!(theme::SECONDARY, Color32::from_rgb(0x8B, 0x5C, 0xF6));
        assert_eq!(theme::TEXT_PRIMARY, Color32::from_rgb(0xF1, 0xF5, 0xF9));
    }

    #[test]
    fn i18n_texts_are_complete_and_non_empty_for_en_and_th() {
        for lang in [Language::En, Language::Th] {
            let t = i18n::texts(lang);
            let fields = [
                t.app_title,
                t.app_subtitle,
                t.power_active,
                t.power_bypassed,
                t.device_label,
                t.device_default_system,
                t.device_default_badge,
                t.refresh_devices,
                t.refresh_tooltip,
                t.preset_label,
                t.preset_custom,
                t.save_preset,
                t.save_preset_tooltip,
                t.delete_preset,
                t.delete_preset_tooltip,
                t.reset_all,
                t.reset_all_tooltip,
                t.preamp_section,
                t.preamp_label,
                t.limiter_label,
                t.limiter_tooltip,
                t.auto_headroom,
                t.auto_headroom_tooltip,
                t.peak_meter_label,
                t.headroom_label,
                t.clip_badge,
                t.meter_left,
                t.meter_right,
                t.graph_title,
                t.eq_section_title,
                t.slider_hint,
                t.spectrum_label,
                t.spectrum_off,
                t.spectrum_live,
                t.spectrum_test_signal,
                t.badge_live_monitor,
                t.badge_test_signal,
                t.banner_not_connected,
                t.banner_connect_btn,
                t.apply_to_system,
                t.apply_tooltip,
                t.restore_backup,
                t.restore_tooltip,
                t.preview_config,
                t.preview_tooltip,
                t.backend_available,
                t.backend_unavailable,
                t.backup_ready,
                t.backup_none,
                t.lang_switch,
                t.save_modal_title,
                t.save_modal_prompt,
                t.save_modal_confirm,
                t.cancel,
                t.preview_modal_title,
                t.copy_config,
                t.copied_config,
                t.close,
                t.status_ready,
                t.status_applied,
                t.status_applied_live,
                t.status_restored,
                t.status_bypassed,
                t.status_active,
                t.status_preset_saved,
                t.status_preset_deleted,
                t.status_devices_refreshed,
                t.status_headroom_applied,
                t.status_reset_flat,
                t.status_no_backup,
                t.status_feedback_warning,
                t.status_monitor_unavailable,
                t.mode_mixer,
                t.mode_graphic,
                t.ab_copy_a_to_b,
                t.ab_copy_b_to_a,
                t.ab_tooltip,
                t.ab_copy_tooltip,
                t.hpf_label,
                t.hpf_tooltip,
                t.lpf_label,
                t.lpf_tooltip,
                t.band_prefix,
                t.band_on,
                t.band_off,
                t.filter_type_label,
                t.filter_low_shelf,
                t.filter_peaking,
                t.filter_high_shelf,
                t.filter_high_pass,
                t.filter_low_pass,
                t.filter_notch,
                t.knob_freq,
                t.knob_gain,
                t.knob_q,
                t.reset_band,
                t.mixer_hint,
                t.status_ab_switched,
                t.status_ab_copied,
                t.status_band_reset,
                t.theme_label,
                t.theme_tooltip,
                t.theme_dark_studio,
                t.theme_studio_light,
                t.theme_midnight_console,
                t.theme_analog_warm,
                t.theme_system,
                t.undo_tooltip,
                t.redo_tooltip,
                t.status_undone,
                t.status_redone,
                t.import_export_btn,
                t.import_export_modal_title,
                t.tab_import,
                t.tab_export,
                t.import_name_label,
                t.import_name_placeholder,
                t.import_paste_prompt,
                t.import_paste_btn,
                t.import_apply_btn,
                t.import_detected_format,
                t.export_format_label,
                t.format_autoeq,
                t.format_json,
                t.format_toml,
                t.status_preset_imported,
                t.preset_search_hint,
                t.category_all,
                t.category_reference,
                t.category_music,
                t.category_voice,
                t.category_gaming,
                t.category_custom,
                t.no_presets_match,
                t.device_auto_switch,
                t.device_pin_preset,
                t.device_unpin_preset,
                t.device_pinned_tag,
                t.status_device_pinned,
                t.status_device_unpinned,
                t.status_profile_auto_switched,
                t.backup_manager_title,
                t.backup_manager_tooltip,
                t.backup_empty,
                t.backup_restore_btn,
                t.backup_refresh_btn,
                t.backup_files_count,
                t.graph_range_15,
                t.graph_range_6,
                t.graph_range_tooltip,
                t.peak_hold_label,
                t.peak_hold_tooltip,
                t.signal_pink,
                t.signal_white,
                t.signal_multi,
                t.signal_sweep,
                t.balance_label,
                t.balance_tooltip,
                t.balance_center,
                t.tone_label,
                t.tone_bass,
                t.tone_treble,
                t.tone_tilt,
                t.tone_lock,
                t.tone_lock_tooltip,
                t.tone_reset,
                t.tone_reset_tooltip,
                t.tone_bass_tooltip,
                t.tone_treble_tooltip,
                t.tone_tilt_tooltip,
                t.status_tone_reset,
                t.spectrum_live_short,
                t.spectrum_test_short,
                t.spectrum_off_tooltip,
                t.spectrum_live_tooltip,
                t.spectrum_test_tooltip,
                t.limiter_short,
                t.graph_options_btn,
                t.graph_options_tooltip,
                t.style_label,
                t.style_smooth,
                t.style_bars,
                t.style_led,
                t.style_line,
                t.tilt_label,
                t.tilt_flat,
                t.tilt_pink3,
                t.tilt_studio45,
                t.smoothing_label,
                t.smoothing_fast,
                t.smoothing_normal,
                t.smoothing_smooth,
                t.freq_zones_label,
                t.test_signal_label,
            ];
            for value in fields {
                assert!(
                    !value.trim().is_empty(),
                    "empty localization string detected for {lang:?}"
                );
            }
        }
        assert_ne!(
            i18n::texts(Language::En).apply_to_system,
            i18n::texts(Language::Th).apply_to_system
        );
    }

    #[test]
    fn all_app_themes_have_valid_contrast_and_dark_flags() {
        for app_theme in AppTheme::ALL {
            let p = theme::palette_for(app_theme);
            match app_theme {
                AppTheme::DarkStudio
                | AppTheme::MidnightConsole
                | AppTheme::AnalogWarm
                | AppTheme::System => assert!(p.is_dark, "{app_theme:?} must be dark"),
                AppTheme::StudioLight => assert!(!p.is_dark, "StudioLight must be light"),
            }
            assert_ne!(
                p.text_primary, p.bg_main,
                "text_primary must contrast with bg_main for {app_theme:?}"
            );
            assert_ne!(
                p.text_primary, p.bg_panel,
                "text_primary must contrast with bg_panel for {app_theme:?}"
            );
            assert_ne!(
                p.primary_text, p.primary,
                "primary_text must contrast with primary for {app_theme:?}"
            );
        }

        assert_eq!(
            theme::resolve_theme(AppTheme::System, Some(egui::Theme::Light)),
            AppTheme::StudioLight
        );
        assert_eq!(
            theme::resolve_theme(AppTheme::System, Some(egui::Theme::Dark)),
            AppTheme::DarkStudio
        );
    }

    #[test]
    fn app_icon_data_decodes_embedded_128x128_rgba_png() {
        let icon = app_icon_data().expect("embedded 128x128 PNG icon should decode");
        assert_eq!(icon.width, 128);
        assert_eq!(icon.height, 128);
        assert_eq!(icon.rgba.len(), 128 * 128 * 4);
    }

    #[test]
    fn default_native_options_enforces_size_and_app_id() {
        let opts = default_native_options(1100.0, 680.0);
        assert_eq!(opts.viewport.title.as_deref(), Some(APP_TITLE));
        assert_eq!(opts.viewport.app_id.as_deref(), Some("auraeq"));
        assert_eq!(opts.viewport.decorations, Some(true));
        assert_eq!(opts.viewport.minimize_button, Some(true));
        assert_eq!(opts.viewport.maximize_button, Some(true));
        assert_eq!(opts.viewport.close_button, Some(true));
        assert_eq!(opts.viewport.inner_size, Some(egui::vec2(1100.0, 680.0)));
        assert_eq!(opts.viewport.min_inner_size, Some(egui::vec2(860.0, 560.0)));
        assert!(opts.viewport.icon.is_some());

        // Out-of-bounds or NaN dimensions safely fall back to 1100x680
        let fallback = default_native_options(f32::NAN, 100.0);
        assert_eq!(
            fallback.viewport.inner_size,
            Some(egui::vec2(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT))
        );
    }

    #[test]
    fn prefers_x11_on_zorin_gnome_wayland_with_xwayland() {
        assert!(should_prefer_x11_for_native_decorations(
            None,
            Some(":1"),
            Some("wayland-0"),
            Some("zorin:GNOME"),
            Some("zorin"),
        ));
    }

    #[test]
    fn prefers_x11_on_csd_only_wayland_desktops_with_xwayland() {
        for desktop in [
            "ubuntu:GNOME",
            "pop:GNOME",
            "Pantheon",
            "Budgie:GNOME",
            "GNOME",
        ] {
            assert!(
                should_prefer_x11_for_native_decorations(
                    None,
                    Some(":0"),
                    Some("wayland-0"),
                    Some(desktop),
                    None,
                ),
                "expected X11 preference for desktop {desktop}"
            );
        }
    }

    #[test]
    fn does_not_prefer_x11_without_display() {
        assert!(!should_prefer_x11_for_native_decorations(
            None,
            None,
            Some("wayland-0"),
            Some("GNOME"),
            Some("gnome"),
        ));
        assert!(!should_prefer_x11_for_native_decorations(
            None,
            Some(""),
            Some("wayland-0"),
            Some("GNOME"),
            Some("gnome"),
        ));
    }

    #[test]
    fn keeps_wayland_on_ssd_capable_compositors() {
        for desktop in ["KDE", "sway", "Hyprland"] {
            assert!(
                !should_prefer_x11_for_native_decorations(
                    None,
                    Some(":0"),
                    Some("wayland-0"),
                    Some(desktop),
                    None,
                ),
                "expected Wayland to be kept for desktop {desktop}"
            );
        }
    }

    #[test]
    fn honors_explicit_wayland_override_on_zorin_gnome() {
        assert!(!should_prefer_x11_for_native_decorations(
            Some("wayland"),
            Some(":1"),
            Some("wayland-0"),
            Some("zorin:GNOME"),
            Some("zorin"),
        ));
    }

    #[test]
    fn honors_explicit_x11_override_on_kde_wayland_when_display_exists() {
        assert!(should_prefer_x11_for_native_decorations(
            Some("x11"),
            Some(":0"),
            Some("wayland-0"),
            Some("KDE"),
            Some("plasma"),
        ));
    }

    #[test]
    fn ignores_x11_override_without_display() {
        assert!(!should_prefer_x11_for_native_decorations(
            Some("x11"),
            None,
            Some("wayland-0"),
            Some("KDE"),
            Some("plasma"),
        ));
    }

    #[test]
    fn returns_false_on_pure_x11_session() {
        assert!(!should_prefer_x11_for_native_decorations(
            None,
            Some(":0"),
            None,
            Some("zorin:GNOME"),
            Some("zorin"),
        ));
    }
}
