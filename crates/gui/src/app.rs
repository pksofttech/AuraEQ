//! Main AuraEQ desktop application state and `eframe::App` layout.

use std::time::{Duration, Instant};

use aura_audio_core::{
    AURA_SINK_NODE_NAME, AudioBackend, AudioDevice, AudioError, ConfigBackup, SafetyGuard,
};
use aura_dsp::{
    BAND_COUNT, BAND_FREQUENCIES, DEFAULT_BAND_Q_FACTORS, DEFAULT_Q, EqParameters, FilterKind,
    GraphicEqualizer, HPF_MAX_HZ, HPF_MIN_HZ, LPF_MAX_HZ, LPF_MIN_HZ, MAX_BALANCE, MAX_FREQ_HZ,
    MAX_GAIN_DB, MAX_PREAMP_DB, MAX_TILT_DB, MAX_TONE_DB, MIN_BALANCE, MIN_FREQ_HZ, MIN_GAIN_DB,
    MIN_PREAMP_DB, MIN_TILT_DB, MIN_TONE_DB, SHELF_DEFAULT_Q, SpectrumAnalyzer,
    TestSignalGenerator, TestSignalKind, format_freq_label, linear_to_db,
};
use aura_presets::{Preset, PresetCategory, PresetManager, export_autoeq_txt};
use aura_settings::{
    AppSettings, AppTheme, EqViewMode, GraphDbRange, Language, MAX_SPECTRUM_SMOOTHING,
    MIN_SPECTRUM_SMOOTHING, SettingsStore, SpectrumSource, SpectrumStyle, SpectrumTilt,
};
use egui::{
    Align, Color32, ComboBox, CornerRadius, Frame, Layout, Margin, RichText, ScrollArea, Sense,
    Sides, Stroke, StrokeKind, pos2, vec2,
};
use tracing::{debug, info, warn};

use crate::fonts;
use crate::graph::{self, GraphAction, GraphViewOptions};
use crate::history::EqHistory;
use crate::i18n::{self, Texts};
use crate::theme::{self, ThemePalette};
use crate::widgets::{self, PeakMeterLabels, StereoMeterLevels};

const DSP_SAMPLE_RATE: f32 = 48_000.0;
const TEST_SIGNAL_FRAMES: usize = 512;
const SAVE_DEBOUNCE_MS: u64 = 400;
const LIVE_SYNC_DEBOUNCE_MS: u64 = 35;
const SPECTRUM_REPAINT_INTERVAL: Duration = Duration::from_millis(33);
const PEAK_HOLD_DURATION: Duration = Duration::from_millis(1200);
const PEAK_HOLD_DECAY_DB: f32 = 1.2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AbSlot {
    A,
    B,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ImportExportTab {
    Import,
    Export,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExportFormat {
    AutoEqTxt,
    Json,
    Toml,
}

/// OS-agnostic live audio monitor tap trait keeping `aura-gui` decoupled from OS backends.
pub trait AudioMonitorTap: Send {
    fn start(&mut self, device_id: Option<&str>) -> Result<(), String>;
    fn stop(&mut self);
    /// Drains currently queued interleaved stereo PCM samples (`[L0, R0, L1, R1, ...]`) into `out`.
    fn drain_samples(&mut self, out: &mut Vec<f32>);
    fn is_running(&self) -> bool;
    fn last_error(&self) -> Option<String>;
}

/// No-op monitor tap used on platforms or tests without live PipeWire monitoring.
#[derive(Debug, Default)]
pub struct NoopMonitorTap {
    last_error: Option<String>,
}

impl AudioMonitorTap for NoopMonitorTap {
    fn start(&mut self, _device_id: Option<&str>) -> Result<(), String> {
        let msg = "Live audio monitor is unavailable on this platform".to_string();
        self.last_error = Some(msg.clone());
        Err(msg)
    }

    fn stop(&mut self) {}

    fn drain_samples(&mut self, _out: &mut Vec<f32>) {}

    fn is_running(&self) -> bool {
        false
    }

    fn last_error(&self) -> Option<String> {
        self.last_error.clone()
    }
}

/// Main AuraEQ GUI application implementing `eframe::App`.
pub struct AuraEqApp {
    backend: Box<dyn AudioBackend>,
    monitor: Box<dyn AudioMonitorTap>,
    settings_store: SettingsStore,
    settings: AppSettings,
    applied_theme: AppTheme,
    palette: ThemePalette,
    preset_manager: PresetManager,
    equalizer: GraphicEqualizer,
    analyzer: SpectrumAnalyzer,
    test_signal: TestSignalGenerator,
    devices: Vec<AudioDevice>,
    persisted_backups: Vec<ConfigBackup>,
    last_backup: Option<ConfigBackup>,
    status_message: String,
    status_is_error: bool,
    save_preset_modal_open: bool,
    new_preset_name: String,
    import_export_modal_open: bool,
    import_export_tab: ImportExportTab,
    import_preset_name: String,
    import_text: String,
    export_format: ExportFormat,
    backup_manager_modal_open: bool,
    preset_search_query: String,
    preset_category_filter: Option<PresetCategory>,
    config_preview_text: String,
    settings_dirty: bool,
    live_sync_dirty: bool,
    sample_scratch: Vec<f32>,
    mono_scratch: Vec<f32>,
    last_save_instant: Instant,
    last_live_sync_instant: Instant,
    meter_left_db: f32,
    meter_right_db: f32,
    meter_rms_left_db: f32,
    meter_rms_right_db: f32,
    meter_hold_left_db: f32,
    meter_hold_right_db: f32,
    meter_hold_left_at: Instant,
    meter_hold_right_at: Instant,
    meter_clipped: bool,
    selected_band: usize,
    active_slot: AbSlot,
    slot_a: EqParameters,
    slot_b: EqParameters,
    history: EqHistory,
}

impl AuraEqApp {
    /// Creates and initializes `AuraEqApp` without modifying any real system audio config files.
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        backend: Box<dyn AudioBackend>,
        mut monitor: Box<dyn AudioMonitorTap>,
        settings_store: SettingsStore,
        mut preset_manager: PresetManager,
    ) -> Self {
        let settings = settings_store.load();
        let applied_theme = theme::resolve_theme(settings.theme, cc.egui_ctx.system_theme());
        let palette = theme::apply_theme(&cc.egui_ctx, applied_theme);
        fonts::configure_fonts(&cc.egui_ctx);

        if let Err(err) = preset_manager.load_user_presets() {
            warn!(error = %err, "failed to load custom presets; continuing with built-in presets");
        }

        let equalizer = GraphicEqualizer::with_params(DSP_SAMPLE_RATE, settings.eq.clone());
        let mut analyzer = SpectrumAnalyzer::new();
        analyzer.set_smoothing(settings.spectrum_smoothing);
        let test_signal = TestSignalGenerator::new(DSP_SAMPLE_RATE, settings.test_signal_kind);

        // Read-only device & persisted backup discovery on startup.
        let devices = match backend.list_devices() {
            Ok(list) => list,
            Err(err) => {
                debug!(error = %err, "device discovery returned an error on startup");
                Vec::new()
            }
        };
        let persisted_backups = backend.list_backups().unwrap_or_default();
        let last_backup = persisted_backups.first().cloned();

        let texts = i18n::texts(settings.language);
        let mut status_message = texts.status_ready.to_string();
        let mut status_is_error = false;

        if settings.spectrum_source == SpectrumSource::LiveMonitor
            && let Err(err) = monitor.start(settings.selected_device_id.as_deref())
        {
            status_message = format!("{}: {err}", texts.status_monitor_unavailable);
            status_is_error = true;
        }

        let config_preview_text = backend
            .preview_config(&settings.eq, settings.selected_device_id.as_deref())
            .unwrap_or_default();
        let initial_eq = settings.eq.clone();
        let now = Instant::now();

        Self {
            backend,
            monitor,
            settings_store,
            settings,
            applied_theme,
            palette,
            preset_manager,
            equalizer,
            analyzer,
            test_signal,
            devices,
            persisted_backups,
            last_backup,
            status_message,
            status_is_error,
            save_preset_modal_open: false,
            new_preset_name: String::new(),
            import_export_modal_open: false,
            import_export_tab: ImportExportTab::Import,
            import_preset_name: String::new(),
            import_text: String::new(),
            export_format: ExportFormat::AutoEqTxt,
            backup_manager_modal_open: false,
            preset_search_query: String::new(),
            preset_category_filter: None,
            config_preview_text,
            settings_dirty: false,
            live_sync_dirty: false,
            sample_scratch: Vec::with_capacity(TEST_SIGNAL_FRAMES * 2),
            mono_scratch: Vec::with_capacity(TEST_SIGNAL_FRAMES),
            last_save_instant: now,
            last_live_sync_instant: now,
            meter_left_db: -120.0,
            meter_right_db: -120.0,
            meter_rms_left_db: -120.0,
            meter_rms_right_db: -120.0,
            meter_hold_left_db: -120.0,
            meter_hold_right_db: -120.0,
            meter_hold_left_at: now,
            meter_hold_right_at: now,
            meter_clipped: false,
            selected_band: 0,
            active_slot: AbSlot::A,
            slot_a: initial_eq.clone(),
            slot_b: initial_eq,
            history: EqHistory::new(),
        }
    }

    fn texts(&self) -> Texts {
        i18n::texts(self.settings.language)
    }

    fn sync_theme(&mut self, ctx: &egui::Context) {
        let resolved = theme::resolve_theme(self.settings.theme, ctx.system_theme());
        if resolved != self.applied_theme {
            self.palette = theme::apply_theme(ctx, resolved);
            self.applied_theme = resolved;
        }
    }

    fn set_status(&mut self, msg: impl Into<String>, is_error: bool) {
        self.status_message = msg.into();
        self.status_is_error = is_error;
    }

    fn sync_equalizer_from_settings(&mut self) {
        self.settings.eq = self.settings.eq.sanitized();
        self.equalizer.set_params(self.settings.eq.clone());
        self.settings_dirty = true;
        self.live_sync_dirty = true;
    }

    fn refresh_config_preview(&mut self) {
        match self.backend.preview_config(
            &self.settings.eq,
            self.settings.selected_device_id.as_deref(),
        ) {
            Ok(preview) => self.config_preview_text = preview,
            Err(AudioError::FeedbackLoopDetected(_)) => {
                let msg = self.texts().status_feedback_warning.to_string();
                self.config_preview_text = msg.clone();
                self.set_status(msg, true);
            }
            Err(err) => {
                self.config_preview_text = format!("Error generating config preview: {err}");
            }
        }
    }

    fn refresh_devices(&mut self) {
        match self.backend.list_devices() {
            Ok(list) => {
                self.devices = list;
                let msg = self.texts().status_devices_refreshed;
                self.set_status(msg, false);
            }
            Err(err) => {
                self.set_status(format!("Device scan failed: {err}"), true);
            }
        }
    }

    fn select_preset(&mut self, name: &str) {
        if let Some(preset) = self.preset_manager.find(name).cloned() {
            let before = self.settings.eq.clone();
            let enabled = self.settings.eq.enabled;
            let limiter = self.settings.eq.limiter_enabled;
            let mut next_eq = preset.to_eq_parameters(enabled, limiter);
            if self.settings.lock_master_tone {
                next_eq.set_tone_bass(before.tone_bass_db);
                next_eq.set_tone_treble(before.tone_treble_db);
                next_eq.set_tone_tilt(before.tone_tilt_db);
            }
            self.settings.eq = next_eq;
            self.history.record_change(before, &self.settings.eq);
            self.settings.active_preset = preset.name;
            self.sync_equalizer_from_settings();
            if self.settings.show_config_preview {
                self.refresh_config_preview();
            }
        }
    }

    fn set_master_tone(&mut self, bass_db: f32, treble_db: f32, tilt_db: f32) {
        let before = self.settings.eq.clone();
        self.settings.eq.set_tone_bass(bass_db);
        self.settings.eq.set_tone_treble(treble_db);
        self.settings.eq.set_tone_tilt(tilt_db);
        self.history
            .record_coalesced(before, &self.settings.eq, Instant::now());
        self.sync_equalizer_from_settings();
        if self.settings.show_config_preview {
            self.refresh_config_preview();
        }
    }

    fn reset_master_tone(&mut self) {
        let before = self.settings.eq.clone();
        self.settings.eq.reset_tone();
        self.history.record_change(before, &self.settings.eq);
        self.sync_equalizer_from_settings();
        if self.settings.show_config_preview {
            self.refresh_config_preview();
        }
        let msg = self.texts().status_tone_reset;
        self.set_status(msg, false);
    }

    fn apply_auto_headroom(&mut self) {
        let before = self.settings.eq.clone();
        let recommended = self.settings.eq.recommended_headroom_preamp_db();
        self.settings.eq.set_preamp(recommended);
        self.history.record_change(before, &self.settings.eq);
        self.settings.active_preset = self.texts().preset_custom.to_string();
        self.sync_equalizer_from_settings();
        if self.settings.show_config_preview {
            self.refresh_config_preview();
        }
        let msg = self.texts().status_headroom_applied;
        self.set_status(msg, false);
    }

    fn reset_all_flat(&mut self) {
        let before = self.settings.eq.clone();
        self.settings.eq.reset_flat();
        self.history.record_change(before, &self.settings.eq);
        self.settings.active_preset = "Flat".to_string();
        self.sync_equalizer_from_settings();
        self.equalizer.reset_all();
        if self.settings.show_config_preview {
            self.refresh_config_preview();
        }
        let msg = self.texts().status_reset_flat;
        self.set_status(msg, false);
    }

    fn reset_selected_band(&mut self) {
        let before = self.settings.eq.clone();
        let idx = self.selected_band.min(BAND_COUNT - 1);
        self.settings.eq.reset_band(idx);
        self.history.record_change(before, &self.settings.eq);
        self.settings.active_preset = self.texts().preset_custom.to_string();
        self.sync_equalizer_from_settings();
        if self.settings.show_config_preview {
            self.refresh_config_preview();
        }
        let msg = self.texts().status_band_reset;
        self.set_status(msg, false);
    }

    fn undo_eq(&mut self) {
        let current = self.settings.eq.clone();
        if let Some(prev) = self.history.undo(current) {
            self.settings.eq = prev;
            self.settings.active_preset = self.texts().preset_custom.to_string();
            self.sync_equalizer_from_settings();
            if self.settings.show_config_preview {
                self.refresh_config_preview();
            }
            let msg = self.texts().status_undone;
            self.set_status(msg, false);
        }
    }

    fn redo_eq(&mut self) {
        let current = self.settings.eq.clone();
        if let Some(next) = self.history.redo(current) {
            self.settings.eq = next;
            self.settings.active_preset = self.texts().preset_custom.to_string();
            self.sync_equalizer_from_settings();
            if self.settings.show_config_preview {
                self.refresh_config_preview();
            }
            let msg = self.texts().status_redone;
            self.set_status(msg, false);
        }
    }

    fn toggle_eq_power(&mut self) {
        let texts = self.texts();
        let before = self.settings.eq.clone();
        let next_enabled = !self.settings.eq.enabled;
        self.settings.eq.enabled = next_enabled;
        self.history.record_change(before, &self.settings.eq);
        self.sync_equalizer_from_settings();
        if self.backend.status().applied {
            if let Err(err) = self.backend.bypass(!next_enabled) {
                self.set_status(format!("Bypass update failed: {err}"), true);
            } else {
                self.live_sync_dirty = false;
                self.last_live_sync_instant = Instant::now();
                self.set_status(
                    if next_enabled {
                        texts.status_active
                    } else {
                        texts.status_bypassed
                    },
                    false,
                );
            }
        } else {
            self.set_status(
                if next_enabled {
                    texts.status_active
                } else {
                    texts.status_bypassed
                },
                false,
            );
        }
        if self.settings.show_config_preview {
            self.refresh_config_preview();
        }
    }

    fn select_device(&mut self, next_device: Option<String>) {
        let texts = self.texts();
        self.settings.selected_device_id = next_device;
        self.settings_dirty = true;

        if self.settings.auto_switch_device_profile
            && let Some(dev_id) = self.settings.selected_device_id.clone()
            && let Some(pinned) = self
                .settings
                .profile_for_device(&dev_id)
                .map(str::to_string)
            && self.preset_manager.find(&pinned).is_some()
        {
            self.select_preset(&pinned);
            self.set_status(
                format!("{}: {pinned}", texts.status_profile_auto_switched),
                false,
            );
        }

        if self.settings.spectrum_source == SpectrumSource::LiveMonitor {
            let target = self.settings.selected_device_id.as_deref();
            if let Err(err) = self.monitor.start(target) {
                self.set_status(format!("{}: {err}", texts.status_monitor_unavailable), true);
            }
        }
        if self.settings.show_config_preview {
            self.refresh_config_preview();
        }
    }

    fn pin_current_preset_to_device(&mut self, device_id: &str) {
        let preset_name = self.settings.active_preset.clone();
        if self.preset_manager.find(&preset_name).is_some() {
            self.settings.bind_device_profile(device_id, &preset_name);
            self.settings_dirty = true;
            let msg = format!("{} ({preset_name})", self.texts().status_device_pinned);
            self.set_status(msg, false);
        }
    }

    fn unpin_device_profile(&mut self, device_id: &str) {
        if self.settings.unbind_device_profile(device_id) {
            self.settings_dirty = true;
            let msg = self.texts().status_device_unpinned;
            self.set_status(msg, false);
        }
    }

    fn refresh_persisted_backups(&mut self) {
        match self.backend.list_backups() {
            Ok(list) => {
                self.persisted_backups = list;
                if self.last_backup.is_none() {
                    self.last_backup = self.persisted_backups.first().cloned();
                }
            }
            Err(err) => {
                debug!(error = %err, "failed to refresh persisted backup list");
            }
        }
    }

    fn open_import_export_modal(&mut self, tab: ImportExportTab) {
        self.import_export_tab = tab;
        self.import_export_modal_open = true;
    }

    fn import_preset_from_text(&mut self) -> bool {
        let texts = self.texts();
        let fallback_name = if self.import_preset_name.trim().is_empty() {
            "Imported AutoEQ".to_string()
        } else {
            self.import_preset_name.trim().to_string()
        };

        match self
            .preset_manager
            .import_auto_format(&fallback_name, &self.import_text)
        {
            Ok(imported) => {
                let before = self.settings.eq.clone();
                let enabled = self.settings.eq.enabled;
                let limiter = self.settings.eq.limiter_enabled;
                let mut next_eq = imported.to_eq_parameters(enabled, limiter);
                if self.settings.lock_master_tone {
                    next_eq.set_tone_bass(before.tone_bass_db);
                    next_eq.set_tone_treble(before.tone_treble_db);
                    next_eq.set_tone_tilt(before.tone_tilt_db);
                }
                self.settings.eq = next_eq;
                self.history.record_change(before, &self.settings.eq);
                self.settings.active_preset = imported.name.clone();
                self.sync_equalizer_from_settings();
                if self.settings.show_config_preview {
                    self.refresh_config_preview();
                }
                self.set_status(
                    format!("{} ({})", texts.status_preset_imported, imported.name),
                    false,
                );
                true
            }
            Err(err) => {
                self.set_status(format!("Import failed: {err}"), true);
                false
            }
        }
    }

    fn build_export_text(&self) -> String {
        let preset = Preset::from_eq_parameters(
            &self.settings.active_preset,
            PresetCategory::Custom,
            "Exported from AuraEQ",
            &self.settings.eq,
        );
        match self.export_format {
            ExportFormat::AutoEqTxt => export_autoeq_txt(&preset),
            ExportFormat::Json => preset.to_json_pretty().unwrap_or_default(),
            ExportFormat::Toml => preset.to_toml_pretty().unwrap_or_default(),
        }
    }

    fn any_modal_open(&self) -> bool {
        self.save_preset_modal_open
            || self.import_export_modal_open
            || self.backup_manager_modal_open
            || self.settings.show_config_preview
    }

    fn handle_keyboard_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() || self.any_modal_open() {
            return;
        }

        #[derive(Debug, Clone, Copy)]
        enum Shortcut {
            Undo,
            Redo,
            OpenSave,
            OpenImport,
            TogglePower,
            SwitchSlot(AbSlot),
            SelectBand(usize),
            NudgeGain(f32),
        }

        let triggered = ctx.input(|input| {
            let cmd = input.modifiers.command || input.modifiers.ctrl;
            let shift = input.modifiers.shift;
            let alt = input.modifiers.alt;

            if cmd && !alt && input.key_pressed(egui::Key::Z) {
                return Some(if shift {
                    Shortcut::Redo
                } else {
                    Shortcut::Undo
                });
            }
            if cmd && !alt && input.key_pressed(egui::Key::Y) {
                return Some(Shortcut::Redo);
            }
            if cmd && !alt && input.key_pressed(egui::Key::S) {
                return Some(Shortcut::OpenSave);
            }
            if cmd && !alt && input.key_pressed(egui::Key::I) {
                return Some(Shortcut::OpenImport);
            }

            if cmd || alt {
                return None;
            }

            if input.key_pressed(egui::Key::Space) {
                return Some(Shortcut::TogglePower);
            }
            if !shift && input.key_pressed(egui::Key::A) {
                return Some(Shortcut::SwitchSlot(AbSlot::A));
            }
            if !shift && input.key_pressed(egui::Key::B) {
                return Some(Shortcut::SwitchSlot(AbSlot::B));
            }

            let num_keys = [
                (egui::Key::Num1, 0),
                (egui::Key::Num2, 1),
                (egui::Key::Num3, 2),
                (egui::Key::Num4, 3),
                (egui::Key::Num5, 4),
                (egui::Key::Num6, 5),
                (egui::Key::Num7, 6),
                (egui::Key::Num8, 7),
                (egui::Key::Num9, 8),
                (egui::Key::Num0, 9),
            ];
            for (key, band) in num_keys {
                if !shift && input.key_pressed(key) {
                    return Some(Shortcut::SelectBand(band));
                }
            }

            if input.key_pressed(egui::Key::ArrowUp) {
                return Some(Shortcut::NudgeGain(if shift { 0.1 } else { 0.5 }));
            }
            if input.key_pressed(egui::Key::ArrowDown) {
                return Some(Shortcut::NudgeGain(if shift { -0.1 } else { -0.5 }));
            }

            None
        });

        let Some(shortcut) = triggered else {
            return;
        };

        match shortcut {
            Shortcut::Undo => self.undo_eq(),
            Shortcut::Redo => self.redo_eq(),
            Shortcut::OpenSave => {
                self.new_preset_name.clear();
                self.save_preset_modal_open = true;
            }
            Shortcut::OpenImport => self.open_import_export_modal(ImportExportTab::Import),
            Shortcut::TogglePower => self.toggle_eq_power(),
            Shortcut::SwitchSlot(slot) => self.switch_ab_slot(slot),
            Shortcut::SelectBand(band) => self.selected_band = band.min(BAND_COUNT - 1),
            Shortcut::NudgeGain(delta) => {
                let idx = self.selected_band.min(BAND_COUNT - 1);
                if self.settings.eq.filter_kinds[idx].uses_gain() {
                    let before = self.settings.eq.clone();
                    let next = ((self.settings.eq.gains_db[idx] + delta) * 10.0).round() / 10.0;
                    self.settings.eq.set_band_gain(idx, next);
                    self.history
                        .record_coalesced(before, &self.settings.eq, Instant::now());
                    self.settings.active_preset = self.texts().preset_custom.to_string();
                    self.sync_equalizer_from_settings();
                    if self.settings.show_config_preview {
                        self.refresh_config_preview();
                    }
                }
            }
        }
    }

    fn switch_ab_slot(&mut self, next: AbSlot) {
        if self.active_slot == next {
            return;
        }
        let before = self.settings.eq.clone();
        match self.active_slot {
            AbSlot::A => self.slot_a = self.settings.eq.clone(),
            AbSlot::B => self.slot_b = self.settings.eq.clone(),
        }
        self.active_slot = next;
        self.settings.eq = match next {
            AbSlot::A => self.slot_a.clone(),
            AbSlot::B => self.slot_b.clone(),
        };
        self.history.record_change(before, &self.settings.eq);
        self.sync_equalizer_from_settings();
        if self.settings.show_config_preview {
            self.refresh_config_preview();
        }
        let msg = self.texts().status_ab_switched;
        self.set_status(msg, false);
    }

    fn copy_active_slot_to_other(&mut self) {
        let current = self.settings.eq.sanitized();
        match self.active_slot {
            AbSlot::A => {
                self.slot_a = current.clone();
                self.slot_b = current;
            }
            AbSlot::B => {
                self.slot_b = current.clone();
                self.slot_a = current;
            }
        }
        let msg = self.texts().status_ab_copied;
        self.set_status(msg, false);
    }

    fn set_spectrum_source(&mut self, source: SpectrumSource) {
        if self.settings.spectrum_source == source {
            return;
        }

        self.monitor.stop();
        self.analyzer.reset();
        self.meter_left_db = -120.0;
        self.meter_right_db = -120.0;
        self.meter_rms_left_db = -120.0;
        self.meter_rms_right_db = -120.0;
        self.meter_hold_left_db = -120.0;
        self.meter_hold_right_db = -120.0;
        self.meter_clipped = false;
        self.settings.spectrum_source = source;
        self.settings_dirty = true;

        if source == SpectrumSource::LiveMonitor {
            let started_on_live_sink = self.backend.status().applied
                && self.monitor.start(Some(AURA_SINK_NODE_NAME)).is_ok();
            if !started_on_live_sink {
                let target = self.settings.selected_device_id.as_deref();
                if let Err(err) = self.monitor.start(target) {
                    let prefix = self.texts().status_monitor_unavailable;
                    self.set_status(format!("{prefix}: {err}"), true);
                }
            }
        }
    }

    /// Public opt-in entry point allowing the binary CLI (`--live`) to connect live system audio.
    pub fn trigger_apply_to_system(&mut self) {
        self.apply_to_system();
    }

    fn apply_to_system(&mut self) {
        if let Some(ref dev_id) = self.settings.selected_device_id
            && SafetyGuard::is_aura_virtual_node(dev_id)
        {
            let msg = self.texts().status_feedback_warning;
            self.set_status(msg, true);
            return;
        }

        let target = self.settings.selected_device_id.as_deref();
        match self.backend.apply_eq(&self.settings.eq, target) {
            Ok(backup) => {
                info!(backup_id = %backup.id, "applied AuraEQ settings to system backend");
                self.last_backup = Some(backup);
                self.refresh_persisted_backups();
                self.live_sync_dirty = false;
                self.last_live_sync_instant = Instant::now();

                let detail = self.backend.status().detail;
                let is_live_pipewire = detail.contains("Live PipeWire filter-chain active");

                if self.settings.spectrum_source == SpectrumSource::LiveMonitor {
                    let monitor_started =
                        is_live_pipewire && self.monitor.start(Some(AURA_SINK_NODE_NAME)).is_ok();
                    if !monitor_started {
                        let fallback = self.settings.selected_device_id.as_deref();
                        if let Err(err) = self.monitor.start(fallback) {
                            warn!(error = %err, "failed to restart live monitor after apply");
                        }
                    }
                }

                if is_live_pipewire {
                    let msg = format!("{} ({detail})", self.texts().status_applied_live);
                    self.set_status(msg, false);
                } else if detail.is_empty() {
                    let msg = self.texts().status_applied;
                    self.set_status(msg, false);
                } else {
                    self.set_status(detail, false);
                }
            }
            Err(AudioError::FeedbackLoopDetected(_)) => {
                let msg = self.texts().status_feedback_warning;
                self.set_status(msg, true);
            }
            Err(err) => {
                warn!(error = %err, "failed to apply AuraEQ to system backend");
                self.set_status(format!("Apply failed: {err}"), true);
            }
        }
    }

    fn restore_specific_backup(&mut self, backup: &ConfigBackup) -> bool {
        match self.backend.restore_system_config(backup) {
            Ok(()) => {
                info!(backup_id = %backup.id, "restored system audio config from backup");
                self.live_sync_dirty = false;
                if self.settings.spectrum_source == SpectrumSource::LiveMonitor {
                    let fallback = self.settings.selected_device_id.as_deref();
                    if let Err(err) = self.monitor.start(fallback) {
                        warn!(error = %err, "failed to restart live monitor after restore");
                    }
                }
                let msg = self.texts().status_restored;
                self.set_status(msg, false);
                true
            }
            Err(err) => {
                self.set_status(format!("Restore failed: {err}"), true);
                false
            }
        }
    }

    fn restore_system_backup(&mut self) {
        let Some(backup) = self.last_backup.clone() else {
            let msg = self.texts().status_no_backup;
            self.set_status(msg, true);
            return;
        };
        let _ = self.restore_specific_backup(&backup);
    }

    fn update_meter_peak_hold(&mut self) {
        let now = Instant::now();
        if self.meter_left_db >= self.meter_hold_left_db {
            self.meter_hold_left_db = self.meter_left_db;
            self.meter_hold_left_at = now;
        } else if now.saturating_duration_since(self.meter_hold_left_at) >= PEAK_HOLD_DURATION {
            self.meter_hold_left_db =
                (self.meter_hold_left_db - PEAK_HOLD_DECAY_DB).max(self.meter_left_db);
        }

        if self.meter_right_db >= self.meter_hold_right_db {
            self.meter_hold_right_db = self.meter_right_db;
            self.meter_hold_right_at = now;
        } else if now.saturating_duration_since(self.meter_hold_right_at) >= PEAK_HOLD_DURATION {
            self.meter_hold_right_db =
                (self.meter_hold_right_db - PEAK_HOLD_DECAY_DB).max(self.meter_right_db);
        }
    }

    fn step_dsp_and_spectrum(&mut self, ctx: &egui::Context) {
        match self.settings.spectrum_source {
            SpectrumSource::Off => {
                // Idle cleanly without continuous repaints; let peak meters decay to silence.
                self.meter_left_db = -120.0;
                self.meter_right_db = -120.0;
                self.meter_rms_left_db = -120.0;
                self.meter_rms_right_db = -120.0;
                self.meter_hold_left_db = -120.0;
                self.meter_hold_right_db = -120.0;
                self.meter_clipped = false;
            }
            SpectrumSource::LiveMonitor => {
                self.sample_scratch.clear();
                self.monitor.drain_samples(&mut self.sample_scratch);

                if !self.sample_scratch.is_empty() {
                    let (frames, _) = self.sample_scratch.as_chunks::<2>();
                    if !frames.is_empty() {
                        let mut peak_l = 0.0_f32;
                        let mut peak_r = 0.0_f32;
                        let mut sum_sq_l = 0.0_f64;
                        let mut sum_sq_r = 0.0_f64;
                        self.mono_scratch.clear();
                        for frame in frames {
                            let l = if frame[0].is_finite() { frame[0] } else { 0.0 };
                            let r = if frame[1].is_finite() { frame[1] } else { 0.0 };
                            peak_l = peak_l.max(l.abs());
                            peak_r = peak_r.max(r.abs());
                            sum_sq_l += f64::from(l) * f64::from(l);
                            sum_sq_r += f64::from(r) * f64::from(r);
                            self.mono_scratch.push(0.5 * (l + r));
                        }
                        let frame_count = frames.len() as f64;
                        let rms_l = (sum_sq_l / frame_count).sqrt() as f32;
                        let rms_r = (sum_sq_r / frame_count).sqrt() as f32;
                        self.meter_left_db = linear_to_db(peak_l);
                        self.meter_right_db = linear_to_db(peak_r);
                        self.meter_rms_left_db = linear_to_db(rms_l);
                        self.meter_rms_right_db = linear_to_db(rms_r);
                        self.meter_clipped = peak_l >= 0.995 || peak_r >= 0.995;

                        self.analyzer.push_samples(&self.mono_scratch);
                    } else {
                        self.meter_left_db = (self.meter_left_db - 2.5).max(-120.0);
                        self.meter_right_db = (self.meter_right_db - 2.5).max(-120.0);
                        self.meter_rms_left_db = (self.meter_rms_left_db - 2.5).max(-120.0);
                        self.meter_rms_right_db = (self.meter_rms_right_db - 2.5).max(-120.0);
                        self.meter_clipped = false;
                    }
                } else {
                    self.meter_left_db = (self.meter_left_db - 2.5).max(-120.0);
                    self.meter_right_db = (self.meter_right_db - 2.5).max(-120.0);
                    self.meter_rms_left_db = (self.meter_rms_left_db - 2.5).max(-120.0);
                    self.meter_rms_right_db = (self.meter_rms_right_db - 2.5).max(-120.0);
                    self.meter_clipped = false;
                }

                self.update_meter_peak_hold();
                self.analyzer.compute_bands(DSP_SAMPLE_RATE);

                if let Some(err) = self.monitor.last_error()
                    && !self.monitor.is_running()
                {
                    let prefix = self.texts().status_monitor_unavailable;
                    self.set_status(format!("{prefix}: {err}"), true);
                }

                ctx.request_repaint_after(SPECTRUM_REPAINT_INTERVAL);
            }
            SpectrumSource::DspTestSignal => {
                self.sample_scratch.resize(TEST_SIGNAL_FRAMES * 2, 0.0);
                self.test_signal
                    .fill_interleaved_stereo(&mut self.sample_scratch);

                self.equalizer.reset_meters();
                self.equalizer
                    .process_interleaved_stereo(&mut self.sample_scratch);
                let snapshot = self.equalizer.meter_snapshot();
                self.meter_left_db = snapshot.peak_left_db;
                self.meter_right_db = snapshot.peak_right_db;
                self.meter_rms_left_db = snapshot.rms_left_db;
                self.meter_rms_right_db = snapshot.rms_right_db;
                self.meter_clipped = snapshot.clipped;
                self.update_meter_peak_hold();

                self.mono_scratch.clear();
                for frame in self.sample_scratch.as_chunks::<2>().0 {
                    self.mono_scratch.push(0.5 * (frame[0] + frame[1]));
                }
                self.analyzer.push_samples(&self.mono_scratch);
                self.analyzer.compute_bands(DSP_SAMPLE_RATE);

                ctx.request_repaint_after(SPECTRUM_REPAINT_INTERVAL);
            }
        }
    }

    fn flush_debounced_live_sync(&mut self, ctx: &egui::Context) {
        if !self.live_sync_dirty || !self.backend.status().applied {
            return;
        }
        let elapsed = self.last_live_sync_instant.elapsed();
        let debounce = Duration::from_millis(LIVE_SYNC_DEBOUNCE_MS);
        if elapsed >= debounce {
            self.live_sync_dirty = false;
            self.last_live_sync_instant = Instant::now();
            match self.backend.update_live_params(&self.settings.eq) {
                Ok(updated) => {
                    debug!(updated, "synced live EQ parameters to active backend");
                }
                Err(err) => {
                    warn!(error = %err, "failed to push live EQ parameters to backend");
                }
            }
        } else {
            ctx.request_repaint_after(debounce.saturating_sub(elapsed));
        }
    }

    fn flush_debounced_settings(&mut self, force: bool) {
        if !self.settings_dirty {
            return;
        }
        if force || self.last_save_instant.elapsed() >= Duration::from_millis(SAVE_DEBOUNCE_MS) {
            if let Err(err) = self.settings_store.save(&self.settings) {
                warn!(error = %err, "failed to persist AuraEQ settings");
            }
            self.settings_dirty = false;
            self.last_save_instant = Instant::now();
        }
    }

    fn render_top_header(&mut self, ui: &mut egui::Ui) {
        let texts = self.texts();
        let palette = self.palette;

        let selected_device_label = match &self.settings.selected_device_id {
            None => texts.device_default_system.to_string(),
            Some(sel_id) => self
                .devices
                .iter()
                .find(|d| &d.id == sel_id)
                .map(|d| {
                    if d.is_default {
                        format!("{} {}", d.name, texts.device_default_badge)
                    } else {
                        d.name.clone()
                    }
                })
                .unwrap_or_else(|| sel_id.clone()),
        };

        let can_delete_active = self
            .preset_manager
            .find(&self.settings.active_preset)
            .is_some_and(|p| !p.builtin);
        let active_preset_exists = self
            .preset_manager
            .find(&self.settings.active_preset)
            .is_some();

        let mut eq_enabled = self.settings.eq.enabled;
        let mut power_toggled = false;
        let mut next_device = self.settings.selected_device_id.clone();
        let mut device_changed = false;
        let mut next_auto_switch = self.settings.auto_switch_device_profile;
        let mut pin_device_id: Option<String> = None;
        let mut unpin_device_id: Option<String> = None;
        let mut refresh_clicked = false;
        let mut chosen_preset: Option<String> = None;
        let mut open_import_export = false;
        let mut save_clicked = false;
        let mut delete_clicked = false;
        let mut next_theme = self.settings.theme;
        let mut lang_toggled = false;

        Sides::new()
            .shrink_left()
            .truncate()
            .height(28.0)
            .spacing(8.0)
            .show(
                ui,
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;

                    // Brand badge
                    let (brand_rect, _) = ui.allocate_exact_size(vec2(82.0, 28.0), Sense::hover());
                    ui.painter().rect_filled(
                        brand_rect,
                        CornerRadius::same(7),
                        theme::with_alpha(palette.primary, 32),
                    );
                    ui.painter().text(
                        brand_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        texts.app_title,
                        egui::FontId::proportional(15.0),
                        palette.primary,
                    );

                    // Global Enable / Bypass toggle
                    if widgets::power_toggle(
                        ui,
                        &mut eq_enabled,
                        texts.power_active,
                        texts.power_bypassed,
                        &palette,
                    ) {
                        power_toggled = true;
                    }

                    ui.separator();

                    // Output device selector (strictly filtering out AuraEQ virtual sinks)
                    ui.label(
                        RichText::new(texts.device_label)
                            .size(12.0)
                            .color(palette.text_muted),
                    );

                    ComboBox::from_id_salt("aura_device_selector")
                        .width(150.0)
                        .selected_text(selected_device_label)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(
                                    next_device.is_none(),
                                    texts.device_default_system,
                                )
                                .clicked()
                            {
                                next_device = None;
                                device_changed = true;
                            }
                            for dev in &self.devices {
                                if dev.is_aura_virtual_sink
                                    || SafetyGuard::is_aura_virtual_node(&dev.id)
                                {
                                    continue;
                                }
                                let mut label = if dev.is_default {
                                    format!("{} {}", dev.name, texts.device_default_badge)
                                } else {
                                    dev.name.clone()
                                };
                                if let Some(pinned) = self.settings.profile_for_device(&dev.id) {
                                    label.push_str(&format!("  [{pinned}]"));
                                }
                                let is_selected = next_device.as_deref() == Some(dev.id.as_str());
                                if ui.selectable_label(is_selected, label).clicked() {
                                    next_device = Some(dev.id.clone());
                                    device_changed = true;
                                }
                            }

                            ui.separator();
                            ui.checkbox(&mut next_auto_switch, texts.device_auto_switch);

                            if let Some(ref current_dev_id) = self.settings.selected_device_id {
                                let existing_pin = self.settings.profile_for_device(current_dev_id);
                                ui.horizontal(|ui| {
                                    let pin_label = format!(
                                        "{}: \"{}\"",
                                        texts.device_pin_preset, self.settings.active_preset
                                    );
                                    if ui
                                        .add_enabled(
                                            active_preset_exists,
                                            egui::Button::new(pin_label),
                                        )
                                        .clicked()
                                    {
                                        pin_device_id = Some(current_dev_id.clone());
                                    }
                                    if existing_pin.is_some()
                                        && ui.button(texts.device_unpin_preset).clicked()
                                    {
                                        unpin_device_id = Some(current_dev_id.clone());
                                    }
                                });
                            }
                        });

                    if ui
                        .button(texts.refresh_devices)
                        .on_hover_text(texts.refresh_tooltip)
                        .clicked()
                    {
                        refresh_clicked = true;
                    }

                    ui.separator();

                    // Preset selector + Save + Delete
                    ui.label(
                        RichText::new(texts.preset_label)
                            .size(12.0)
                            .color(palette.text_muted),
                    );

                    ComboBox::from_id_salt("aura_preset_selector")
                        .width(120.0)
                        .selected_text(&self.settings.active_preset)
                        .show_ui(ui, |ui| {
                            ui.set_min_width(250.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut self.preset_search_query)
                                    .hint_text(texts.preset_search_hint)
                                    .desired_width(240.0),
                            );
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                if ui
                                    .selectable_label(
                                        self.preset_category_filter.is_none(),
                                        texts.category_all,
                                    )
                                    .clicked()
                                {
                                    self.preset_category_filter = None;
                                }
                                for cat in PresetCategory::ALL {
                                    if ui
                                        .selectable_label(
                                            self.preset_category_filter == Some(cat),
                                            category_label(cat, &texts),
                                        )
                                        .clicked()
                                    {
                                        self.preset_category_filter = Some(cat);
                                    }
                                }
                            });
                            ui.separator();

                            let filtered = self.preset_manager.search_presets(
                                &self.preset_search_query,
                                self.preset_category_filter,
                            );
                            if filtered.is_empty() {
                                ui.label(
                                    RichText::new(texts.no_presets_match)
                                        .size(11.0)
                                        .color(palette.text_muted),
                                );
                            } else {
                                ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                                    for preset in &filtered {
                                        let is_selected = self
                                            .settings
                                            .active_preset
                                            .eq_ignore_ascii_case(&preset.name);
                                        if ui
                                            .selectable_label(is_selected, &preset.name)
                                            .on_hover_text(&preset.description)
                                            .clicked()
                                        {
                                            chosen_preset = Some(preset.name.clone());
                                        }
                                    }
                                });
                            }

                            ui.separator();
                            if ui.button(texts.import_export_btn).clicked() {
                                open_import_export = true;
                            }
                        });

                    if ui
                        .button(texts.save_preset)
                        .on_hover_text(texts.save_preset_tooltip)
                        .clicked()
                    {
                        save_clicked = true;
                    }

                    if ui
                        .add_enabled(can_delete_active, egui::Button::new(texts.delete_preset))
                        .on_hover_text(texts.delete_preset_tooltip)
                        .clicked()
                    {
                        delete_clicked = true;
                    }
                },
                |ui| {
                    // Sides right-side lays out right-to-left: adding Language first and Theme
                    // second renders visually left-to-right as: [Theme Dropdown] [EN / ไทย]
                    ui.spacing_mut().item_spacing.x = 6.0;

                    let lang_btn = egui::Button::new(
                        RichText::new(texts.lang_switch)
                            .size(12.0)
                            .strong()
                            .color(palette.primary),
                    )
                    .min_size(vec2(52.0, 26.0));
                    if ui.add(lang_btn).clicked() {
                        lang_toggled = true;
                    }

                    ComboBox::from_id_salt("aura_theme_selector")
                        .width(104.0)
                        .selected_text(theme_display_name(next_theme, &texts))
                        .show_ui(ui, |ui| {
                            for variant in AppTheme::ALL {
                                if ui
                                    .selectable_label(
                                        next_theme == variant,
                                        theme_display_name(variant, &texts),
                                    )
                                    .clicked()
                                {
                                    next_theme = variant;
                                }
                            }
                        })
                        .response
                        .on_hover_text(texts.theme_tooltip);
                },
            );

        if power_toggled {
            self.toggle_eq_power();
        }

        if next_auto_switch != self.settings.auto_switch_device_profile {
            self.settings.auto_switch_device_profile = next_auto_switch;
            self.settings_dirty = true;
        }

        if let Some(dev_id) = pin_device_id {
            self.pin_current_preset_to_device(&dev_id);
        }

        if let Some(dev_id) = unpin_device_id {
            self.unpin_device_profile(&dev_id);
        }

        if device_changed {
            self.select_device(next_device);
        }

        if refresh_clicked {
            self.refresh_devices();
        }

        if let Some(name) = chosen_preset {
            self.select_preset(&name);
        }

        if open_import_export {
            self.open_import_export_modal(ImportExportTab::Import);
        }

        if save_clicked {
            self.new_preset_name.clear();
            self.save_preset_modal_open = true;
        }

        if delete_clicked {
            let to_delete = self.settings.active_preset.clone();
            match self.preset_manager.delete_user_preset(&to_delete) {
                Ok(()) => {
                    self.settings.active_preset = texts.preset_custom.to_string();
                    self.settings_dirty = true;
                    self.set_status(texts.status_preset_deleted, false);
                }
                Err(err) => {
                    self.set_status(format!("Delete failed: {err}"), true);
                }
            }
        }

        if next_theme != self.settings.theme {
            self.settings.theme = next_theme;
            self.settings_dirty = true;
            self.sync_theme(ui.ctx());
        }

        if lang_toggled {
            self.settings.language = match self.settings.language {
                Language::En => Language::Th,
                Language::Th => Language::En,
            };
            self.settings_dirty = true;
        }
    }

    fn connect_banner_frame(palette: &ThemePalette) -> Frame {
        Frame::new()
            .fill(palette.warning_banner_bg)
            .stroke(Stroke::new(1.0, theme::with_alpha(palette.warning, 110)))
            .inner_margin(Margin::symmetric(8, 5))
    }

    fn render_connect_banner(&mut self, ui: &mut egui::Ui) {
        let texts = self.texts();
        let palette = self.palette;
        let mut connect_clicked = false;

        Sides::new()
            .shrink_left()
            .truncate()
            .height(26.0)
            .spacing(10.0)
            .show(
                ui,
                |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;

                    let (dot_rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    ui.painter().circle_filled(
                        dot_rect.center(),
                        6.0,
                        theme::with_alpha(palette.warning, 65),
                    );
                    ui.painter()
                        .circle_filled(dot_rect.center(), 3.8, palette.warning);

                    ui.add(
                        egui::Label::new(
                            RichText::new(texts.banner_not_connected)
                                .size(12.0)
                                .color(palette.warning_banner_text),
                        )
                        .truncate(),
                    );
                },
                |ui| {
                    let connect_btn = egui::Button::new(
                        RichText::new(texts.banner_connect_btn)
                            .size(12.0)
                            .strong()
                            .color(palette.primary_text),
                    )
                    .fill(palette.primary)
                    .corner_radius(CornerRadius::same(7))
                    .min_size(vec2(148.0, 24.0));

                    if ui
                        .add(connect_btn)
                        .on_hover_text(texts.apply_tooltip)
                        .clicked()
                    {
                        connect_clicked = true;
                    }
                },
            );

        if connect_clicked {
            self.apply_to_system();
        }
    }

    fn render_bottom_footer(&mut self, ui: &mut egui::Ui) {
        let texts = self.texts();
        let palette = self.palette;
        let backend_status = self.backend.status();
        let has_backup = self.last_backup.is_some();
        let backup_count = self.persisted_backups.len();
        let can_restore = has_backup || backend_status.applied;

        let mut apply_clicked = false;
        let mut restore_clicked = false;
        let mut preview_clicked = false;
        let mut backup_badge_clicked = false;

        Sides::new()
            .shrink_left()
            .truncate()
            .height(28.0)
            .spacing(10.0)
            .show(
                ui,
                |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;

                    // Availability LED dot (glowing PRIMARY when live/available, WARNING if unavailable)
                    let (dot_rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    let is_active_or_ready = backend_status.applied || backend_status.available;
                    let dot_color = if is_active_or_ready {
                        palette.primary
                    } else {
                        palette.warning
                    };
                    if is_active_or_ready {
                        let glow_alpha = if backend_status.applied { 85 } else { 45 };
                        ui.painter().circle_filled(
                            dot_rect.center(),
                            6.5,
                            theme::with_alpha(palette.primary, glow_alpha),
                        );
                    }
                    ui.painter()
                        .circle_filled(dot_rect.center(), 4.2, dot_color);

                    // Crisp glowing "LIVE" pill badge when system-wide EQ is actively applied
                    if backend_status.applied {
                        let (pill_rect, _) =
                            ui.allocate_exact_size(vec2(38.0, 18.0), Sense::hover());
                        ui.painter().rect_filled(
                            pill_rect,
                            CornerRadius::same(9),
                            theme::with_alpha(palette.primary, 44),
                        );
                        ui.painter().rect_stroke(
                            pill_rect,
                            CornerRadius::same(9),
                            Stroke::new(1.0, theme::with_alpha(palette.primary, 150)),
                            StrokeKind::Inside,
                        );
                        ui.painter().text(
                            pill_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "LIVE",
                            egui::FontId::proportional(10.5),
                            palette.primary,
                        );
                    }

                    // Backend name
                    ui.label(
                        RichText::new(&backend_status.backend_name)
                            .size(11.5)
                            .strong()
                            .color(palette.text_primary),
                    );

                    ui.separator();

                    // Clickable Backup badge -> opens Backup Manager modal
                    let (backup_label, backup_color) = if backup_count > 0 {
                        (
                            format!("{} ({backup_count})", texts.backup_ready),
                            palette.primary,
                        )
                    } else if has_backup {
                        (texts.backup_ready.to_string(), palette.primary)
                    } else {
                        (texts.backup_none.to_string(), palette.text_muted)
                    };
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(backup_label).size(11.0).color(backup_color),
                            )
                            .frame(false),
                        )
                        .on_hover_text(texts.backup_manager_tooltip)
                        .clicked()
                    {
                        backup_badge_clicked = true;
                    }

                    ui.separator();

                    // Status message (shrinks and truncates cleanly without pushing right buttons)
                    let status_color = if self.status_is_error {
                        palette.danger
                    } else {
                        palette.text_muted
                    };
                    ui.add(
                        egui::Label::new(
                            RichText::new(&self.status_message)
                                .size(11.0)
                                .color(status_color),
                        )
                        .truncate(),
                    );
                },
                |ui| {
                    // Sides::add_right lays out right-to-left, so adding Apply, Restore, Preview
                    // renders visually left-to-right as:
                    // [Preview Config]  [Restore Backup]  [Apply to System]
                    ui.spacing_mut().item_spacing.x = 8.0;

                    let apply_btn = egui::Button::new(
                        RichText::new(texts.apply_to_system)
                            .size(12.0)
                            .strong()
                            .color(palette.primary_text),
                    )
                    .fill(palette.primary)
                    .corner_radius(CornerRadius::same(8))
                    .min_size(vec2(128.0, 26.0));

                    if ui
                        .add(apply_btn)
                        .on_hover_text(texts.apply_tooltip)
                        .clicked()
                    {
                        apply_clicked = true;
                    }

                    if ui
                        .add_enabled(
                            can_restore,
                            egui::Button::new(texts.restore_backup).min_size(vec2(0.0, 26.0)),
                        )
                        .on_hover_text(texts.restore_tooltip)
                        .clicked()
                    {
                        restore_clicked = true;
                    }

                    if ui
                        .add(egui::Button::new(texts.preview_config).min_size(vec2(0.0, 26.0)))
                        .on_hover_text(texts.preview_tooltip)
                        .clicked()
                    {
                        preview_clicked = true;
                    }
                },
            );

        if apply_clicked {
            self.apply_to_system();
        }
        if restore_clicked {
            self.restore_system_backup();
        }
        if preview_clicked {
            self.refresh_config_preview();
            self.settings.show_config_preview = true;
        }
        if backup_badge_clicked {
            self.refresh_persisted_backups();
            self.backup_manager_modal_open = true;
        }
    }

    fn render_central_content(&mut self, ui: &mut egui::Ui) {
        let texts = self.texts();
        let palette = self.palette;
        let total_height = ui.available_height().max(360.0);
        let graph_card_height = (total_height * 0.39).clamp(160.0, 305.0);

        // 1. Top Card: Frequency Response & Real-Time FFT Spectrum
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), graph_card_height),
            Layout::top_down(Align::LEFT),
            |ui| {
                theme::panel_frame_with(&palette).show(ui, |ui| {
                    ui.set_min_size(vec2(ui.available_width(), graph_card_height - 22.0));

                    let mut auto_headroom_clicked = false;
                    let mut limiter_on = self.settings.eq.limiter_enabled;
                    let mut range_toggled = false;
                    let mut next_source = self.settings.spectrum_source;
                    let mut next_style = self.settings.spectrum_style;
                    let mut next_tilt = self.settings.spectrum_tilt;
                    let mut next_smoothing = self.settings.spectrum_smoothing;
                    let mut next_peak_hold = self.settings.spectrum_peak_hold;
                    let mut next_freq_zones = self.settings.show_freq_zones;
                    let mut next_test_signal = self.settings.test_signal_kind;
                    let current_range = self.settings.graph_db_range;

                    Sides::new()
                        .shrink_left()
                        .truncate()
                        .height(24.0)
                        .spacing(8.0)
                        .show(
                            ui,
                            |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(texts.graph_title)
                                            .size(13.0)
                                            .strong()
                                            .color(palette.text_primary),
                                    )
                                    .truncate(),
                                );
                            },
                            |ui| {
                                // Sides right closure lays out right-to-left, rendering visually
                                // left-to-right as:
                                // [Off][Live][Test] | [±15 dB] [Style] | [Limiter] [Auto Headroom]
                                ui.spacing_mut().item_spacing.x = 4.0;

                                // 1. Auto Headroom button
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(texts.auto_headroom).size(11.0),
                                        )
                                        .min_size(vec2(0.0, 21.0)),
                                    )
                                    .on_hover_text(texts.auto_headroom_tooltip)
                                    .clicked()
                                {
                                    auto_headroom_clicked = true;
                                }

                                // 2. Compact Limiter pill toggle
                                if pill_toggle_button(
                                    ui,
                                    texts.limiter_short,
                                    limiter_on,
                                    palette.primary,
                                    vec2(0.0, 21.0),
                                    &palette,
                                )
                                .on_hover_text(texts.limiter_tooltip)
                                .clicked()
                                {
                                    limiter_on = !limiter_on;
                                }

                                ui.separator();

                                // 3. Graph Style & RTA Options popover
                                let popup_id = ui.make_persistent_id("aura_graph_options_popup");
                                let popup_open = egui::Popup::is_id_open(ui.ctx(), popup_id);
                                let options_resp = pill_toggle_button(
                                    ui,
                                    texts.graph_options_btn,
                                    popup_open,
                                    palette.secondary,
                                    vec2(0.0, 21.0),
                                    &palette,
                                )
                                .on_hover_text(texts.graph_options_tooltip);

                                egui::Popup::menu(&options_resp)
                                    .id(popup_id)
                                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                                    .gap(4.0)
                                    .show(|ui| {
                                        ui.set_min_width(248.0);
                                        ui.spacing_mut().item_spacing = vec2(5.0, 6.0);

                                        ui.label(
                                            RichText::new(texts.style_label)
                                                .size(11.0)
                                                .strong()
                                                .color(palette.text_muted),
                                        );
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            for style in SpectrumStyle::ALL {
                                                if pill_toggle_button(
                                                    ui,
                                                    spectrum_style_label(style, &texts),
                                                    next_style == style,
                                                    palette.secondary,
                                                    vec2(0.0, 22.0),
                                                    &palette,
                                                )
                                                .clicked()
                                                {
                                                    next_style = style;
                                                }
                                            }
                                        });

                                        ui.separator();

                                        ui.label(
                                            RichText::new(texts.tilt_label)
                                                .size(11.0)
                                                .strong()
                                                .color(palette.text_muted),
                                        );
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            for tilt in SpectrumTilt::ALL {
                                                if pill_toggle_button(
                                                    ui,
                                                    spectrum_tilt_label(tilt, &texts),
                                                    next_tilt == tilt,
                                                    palette.primary,
                                                    vec2(0.0, 22.0),
                                                    &palette,
                                                )
                                                .clicked()
                                                {
                                                    next_tilt = tilt;
                                                }
                                            }
                                        });

                                        ui.separator();

                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(texts.smoothing_label)
                                                    .size(11.0)
                                                    .strong()
                                                    .color(palette.text_muted),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{next_smoothing:.2}"
                                                        ))
                                                        .size(10.5)
                                                        .monospace()
                                                        .color(palette.primary),
                                                    );
                                                },
                                            );
                                        });
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            for (label, preset_val) in [
                                                (texts.smoothing_fast, 0.35_f32),
                                                (texts.smoothing_normal, 0.65_f32),
                                                (texts.smoothing_smooth, 0.85_f32),
                                            ] {
                                                let active =
                                                    (next_smoothing - preset_val).abs() < 0.03;
                                                if pill_toggle_button(
                                                    ui,
                                                    label,
                                                    active,
                                                    palette.primary,
                                                    vec2(0.0, 21.0),
                                                    &palette,
                                                )
                                                .clicked()
                                                {
                                                    next_smoothing = preset_val;
                                                }
                                            }
                                        });
                                        ui.spacing_mut().slider_width = 232.0;
                                        ui.add(
                                            egui::Slider::new(
                                                &mut next_smoothing,
                                                MIN_SPECTRUM_SMOOTHING..=MAX_SPECTRUM_SMOOTHING,
                                            )
                                            .show_value(false)
                                            .step_by(0.01),
                                        );

                                        ui.separator();

                                        ui.checkbox(&mut next_peak_hold, texts.peak_hold_label)
                                            .on_hover_text(texts.peak_hold_tooltip);
                                        ui.checkbox(&mut next_freq_zones, texts.freq_zones_label);

                                        ui.separator();

                                        ui.label(
                                            RichText::new(texts.test_signal_label)
                                                .size(11.0)
                                                .strong()
                                                .color(palette.text_muted),
                                        );
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            for kind in TestSignalKind::ALL {
                                                if pill_toggle_button(
                                                    ui,
                                                    signal_kind_label(kind, &texts),
                                                    next_test_signal == kind,
                                                    palette.secondary,
                                                    vec2(0.0, 21.0),
                                                    &palette,
                                                )
                                                .clicked()
                                                {
                                                    next_test_signal = kind;
                                                }
                                            }
                                        });
                                    });

                                // 4. Graph dB scale toggle (±15 dB standard / ±6 dB precision)
                                let range_label = match current_range {
                                    GraphDbRange::Standard15 => texts.graph_range_15,
                                    GraphDbRange::Precision6 => texts.graph_range_6,
                                };
                                if pill_toggle_button(
                                    ui,
                                    range_label,
                                    current_range == GraphDbRange::Precision6,
                                    palette.primary,
                                    vec2(46.0, 21.0),
                                    &palette,
                                )
                                .on_hover_text(texts.graph_range_tooltip)
                                .clicked()
                                {
                                    range_toggled = true;
                                }

                                ui.separator();

                                // 5. Compact segmented Spectrum Source pills: [Off] [Live] [Test]
                                let modes = [
                                    (
                                        SpectrumSource::DspTestSignal,
                                        texts.spectrum_test_short,
                                        texts.spectrum_test_tooltip,
                                        palette.secondary,
                                    ),
                                    (
                                        SpectrumSource::LiveMonitor,
                                        texts.spectrum_live_short,
                                        texts.spectrum_live_tooltip,
                                        palette.primary,
                                    ),
                                    (
                                        SpectrumSource::Off,
                                        texts.spectrum_off,
                                        texts.spectrum_off_tooltip,
                                        palette.text_muted,
                                    ),
                                ];
                                for (mode, label, tooltip, accent) in modes {
                                    let active = next_source == mode;
                                    if pill_toggle_button(
                                        ui,
                                        label,
                                        active,
                                        accent,
                                        vec2(0.0, 21.0),
                                        &palette,
                                    )
                                    .on_hover_text(tooltip)
                                    .clicked()
                                    {
                                        next_source = mode;
                                    }
                                }
                            },
                        );

                    if auto_headroom_clicked {
                        self.apply_auto_headroom();
                    }
                    if limiter_on != self.settings.eq.limiter_enabled {
                        let before = self.settings.eq.clone();
                        self.settings.eq.limiter_enabled = limiter_on;
                        self.history.record_change(before, &self.settings.eq);
                        self.sync_equalizer_from_settings();
                    }
                    if range_toggled {
                        self.settings.graph_db_range = match self.settings.graph_db_range {
                            GraphDbRange::Standard15 => GraphDbRange::Precision6,
                            GraphDbRange::Precision6 => GraphDbRange::Standard15,
                        };
                        self.settings_dirty = true;
                    }
                    if next_source != self.settings.spectrum_source {
                        self.set_spectrum_source(next_source);
                    }
                    if next_style != self.settings.spectrum_style {
                        self.settings.spectrum_style = next_style;
                        self.settings_dirty = true;
                    }
                    if next_tilt != self.settings.spectrum_tilt {
                        self.settings.spectrum_tilt = next_tilt;
                        self.settings_dirty = true;
                    }
                    let clamped_smoothing =
                        next_smoothing.clamp(MIN_SPECTRUM_SMOOTHING, MAX_SPECTRUM_SMOOTHING);
                    if (clamped_smoothing - self.settings.spectrum_smoothing).abs() > 1e-4 {
                        self.settings.spectrum_smoothing = clamped_smoothing;
                        self.analyzer.set_smoothing(clamped_smoothing);
                        self.settings_dirty = true;
                    }
                    if next_peak_hold != self.settings.spectrum_peak_hold {
                        self.settings.spectrum_peak_hold = next_peak_hold;
                        if !next_peak_hold {
                            self.analyzer.reset_peak_hold();
                        }
                        self.settings_dirty = true;
                    }
                    if next_freq_zones != self.settings.show_freq_zones {
                        self.settings.show_freq_zones = next_freq_zones;
                        self.settings_dirty = true;
                    }
                    if next_test_signal != self.settings.test_signal_kind {
                        self.settings.test_signal_kind = next_test_signal;
                        self.test_signal.set_kind(next_test_signal);
                        self.analyzer.reset_peak_hold();
                        self.settings_dirty = true;
                    }

                    ui.add_space(5.0);

                    let parametric_mode = self.settings.eq_view_mode == EqViewMode::Parametric;
                    let graph_action = graph::frequency_response_graph(
                        ui,
                        &self.equalizer,
                        GraphViewOptions {
                            spectrum_bands: self.analyzer.bands_db(),
                            spectrum_peak_hold: self.analyzer.peak_hold_db(),
                            spectrum_freqs: self.analyzer.band_frequencies(),
                            spectrum_source: self.settings.spectrum_source,
                            spectrum_style: self.settings.spectrum_style,
                            spectrum_tilt: self.settings.spectrum_tilt,
                            show_peak_hold: self.settings.spectrum_peak_hold,
                            show_freq_zones: self.settings.show_freq_zones,
                            db_range: self.settings.graph_db_range,
                            selected_band: self.selected_band,
                            parametric_mode,
                            enabled: self.settings.eq.enabled,
                        },
                        &texts,
                        &palette,
                    );

                    if let Some(action) = graph_action {
                        self.handle_graph_action(action, &texts);
                    }
                });
            },
        );

        ui.add_space(8.0);

        // 2. Bottom Split: Left Channel Strip Master + Right Modern Digital Mixer / 10-Band EQ
        let bottom_height = ui.available_height().max(210.0);
        let left_width = 196.0;
        let right_width = (ui.available_width() - left_width - 10.0).max(400.0);

        ui.horizontal_top(|ui| {
            // Left Card: Channel Strip Master — HPF/LPF + Preamp + Peak-Hold Meter + Reset
            ui.allocate_ui_with_layout(
                vec2(left_width, bottom_height),
                Layout::top_down(Align::LEFT),
                |ui| {
                    theme::panel_frame_with(&palette).show(ui, |ui| {
                        ui.set_min_size(vec2(left_width - 26.0, bottom_height - 22.0));
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.spacing_mut().interact_size.y = 19.0;

                        ui.label(
                            RichText::new(texts.preamp_section)
                                .size(13.0)
                                .strong()
                                .color(palette.text_primary),
                        );

                        // Dedicated HPF / LPF Strip
                        let mut hpf_enabled = self.settings.eq.hpf_enabled;
                        let mut hpf_freq = self.settings.eq.hpf_freq_hz;
                        let mut lpf_enabled = self.settings.eq.lpf_enabled;
                        let mut lpf_freq = self.settings.eq.lpf_freq_hz;
                        let mut filter_toggle_changed = false;
                        let mut filter_freq_changed = false;

                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if pill_toggle_button(
                                ui,
                                texts.hpf_label,
                                hpf_enabled,
                                palette.primary,
                                vec2(44.0, 20.0),
                                &palette,
                            )
                            .on_hover_text(texts.hpf_tooltip)
                            .clicked()
                            {
                                hpf_enabled = !hpf_enabled;
                                filter_toggle_changed = true;
                            }
                            let drag_w = ui.available_width().max(64.0);
                            if ui
                                .add_sized(
                                    vec2(drag_w, 20.0),
                                    egui::DragValue::new(&mut hpf_freq)
                                        .range(HPF_MIN_HZ..=HPF_MAX_HZ)
                                        .speed(1.0)
                                        .suffix(" Hz")
                                        .fixed_decimals(0),
                                )
                                .on_hover_text(texts.hpf_tooltip)
                                .changed()
                            {
                                filter_freq_changed = true;
                            }
                        });

                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if pill_toggle_button(
                                ui,
                                texts.lpf_label,
                                lpf_enabled,
                                palette.primary,
                                vec2(44.0, 20.0),
                                &palette,
                            )
                            .on_hover_text(texts.lpf_tooltip)
                            .clicked()
                            {
                                lpf_enabled = !lpf_enabled;
                                filter_toggle_changed = true;
                            }
                            let drag_w = ui.available_width().max(64.0);
                            if ui
                                .add_sized(
                                    vec2(drag_w, 20.0),
                                    egui::DragValue::new(&mut lpf_freq)
                                        .range(LPF_MIN_HZ..=LPF_MAX_HZ)
                                        .speed(25.0)
                                        .suffix(" Hz")
                                        .fixed_decimals(0),
                                )
                                .on_hover_text(texts.lpf_tooltip)
                                .changed()
                            {
                                filter_freq_changed = true;
                            }
                        });

                        if filter_toggle_changed || filter_freq_changed {
                            let before = self.settings.eq.clone();
                            self.settings.eq.set_hpf(hpf_enabled, hpf_freq);
                            self.settings.eq.set_lpf(lpf_enabled, lpf_freq);
                            if filter_toggle_changed {
                                self.history.record_change(before, &self.settings.eq);
                            } else {
                                self.history.record_coalesced(
                                    before,
                                    &self.settings.eq,
                                    Instant::now(),
                                );
                            }
                            self.settings.active_preset = texts.preset_custom.to_string();
                            self.sync_equalizer_from_settings();
                            if self.settings.show_config_preview {
                                self.refresh_config_preview();
                            }
                        }

                        const BOTTOM_RESERVE: f32 = 124.0;
                        let preamp_budget = (ui.available_height() - BOTTOM_RESERVE).max(0.0);
                        let mut preamp = self.settings.eq.preamp_db;
                        let mut preamp_changed = false;

                        if preamp_budget >= 78.0 {
                            ui.allocate_ui_with_layout(
                                vec2(ui.available_width(), preamp_budget.min(185.0)),
                                Layout::centered_and_justified(egui::Direction::TopDown),
                                |ui| {
                                    let resp = widgets::vertical_fader(
                                        ui,
                                        ui.make_persistent_id("aura_preamp_fader"),
                                        &mut preamp,
                                        MIN_PREAMP_DB,
                                        MAX_PREAMP_DB,
                                        texts.preamp_label,
                                        palette.secondary,
                                        self.settings.eq.enabled,
                                        &palette,
                                    );
                                    if resp.changed() {
                                        preamp_changed = true;
                                    }
                                },
                            );
                        } else {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui.spacing_mut().interact_size.y = 16.0;
                                ui.label(RichText::new(texts.preamp_label).size(10.5).color(
                                    if self.settings.eq.enabled {
                                        palette.text_primary
                                    } else {
                                        palette.text_muted
                                    },
                                ));
                                let slider_w = (ui.available_width() - 38.0).max(48.0);
                                ui.spacing_mut().slider_width = slider_w;
                                let resp = ui.add(
                                    egui::Slider::new(&mut preamp, MIN_PREAMP_DB..=MAX_PREAMP_DB)
                                        .show_value(false)
                                        .step_by(0.1),
                                );
                                if resp.double_clicked() {
                                    preamp = 0.0;
                                    preamp_changed = true;
                                } else if resp.changed() {
                                    preamp_changed = true;
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let readout = widgets::format_db_value(preamp);
                                    let readout_color =
                                        if !self.settings.eq.enabled || preamp.abs() < 0.05 {
                                            palette.text_muted
                                        } else {
                                            palette.text_primary
                                        };
                                    ui.label(
                                        RichText::new(readout)
                                            .size(10.0)
                                            .monospace()
                                            .color(readout_color),
                                    );
                                });
                            });
                        }

                        if preamp_changed {
                            let before = self.settings.eq.clone();
                            self.settings.eq.set_preamp(preamp);
                            self.history.record_coalesced(
                                before,
                                &self.settings.eq,
                                Instant::now(),
                            );
                            self.settings.active_preset = texts.preset_custom.to_string();
                            self.sync_equalizer_from_settings();
                            if self.settings.show_config_preview {
                                self.refresh_config_preview();
                            }
                        }

                        // Compact stereo balance strip (attenuation-only pan law)
                        let mut balance = self.settings.eq.balance;
                        let mut balance_changed = false;
                        let bal_readout = format_balance_readout(balance, texts.balance_center);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui.spacing_mut().interact_size.y = 16.0;
                            ui.label(
                                RichText::new(texts.balance_label)
                                    .size(10.5)
                                    .color(palette.text_muted),
                            )
                            .on_hover_text(texts.balance_tooltip);

                            let slider_w = (ui.available_width() - 36.0).max(52.0);
                            ui.spacing_mut().slider_width = slider_w;
                            let resp = ui
                                .add(
                                    egui::Slider::new(&mut balance, MIN_BALANCE..=MAX_BALANCE)
                                        .show_value(false)
                                        .step_by(0.01),
                                )
                                .on_hover_text(texts.balance_tooltip);
                            if resp.double_clicked() {
                                balance = 0.0;
                                balance_changed = true;
                            } else if resp.changed() {
                                if balance.abs() < 0.02 {
                                    balance = 0.0;
                                }
                                balance_changed = true;
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new(bal_readout).size(10.0).monospace().color(
                                    if balance.abs() >= 0.005 {
                                        palette.primary
                                    } else {
                                        palette.text_muted
                                    },
                                ));
                            });
                        });

                        if balance_changed {
                            let before = self.settings.eq.clone();
                            self.settings.eq.set_balance(balance);
                            self.history.record_coalesced(
                                before,
                                &self.settings.eq,
                                Instant::now(),
                            );
                            self.settings.active_preset = texts.preset_custom.to_string();
                            self.sync_equalizer_from_settings();
                            if self.settings.show_config_preview {
                                self.refresh_config_preview();
                            }
                        }

                        ui.separator();

                        let headroom_db = self.settings.eq.recommended_headroom_preamp_db();
                        widgets::peak_meter(
                            ui,
                            StereoMeterLevels {
                                peak_left_db: self.meter_left_db,
                                peak_right_db: self.meter_right_db,
                                rms_left_db: self.meter_rms_left_db,
                                rms_right_db: self.meter_rms_right_db,
                                hold_left_db: self.meter_hold_left_db,
                                hold_right_db: self.meter_hold_right_db,
                                clipped: self.meter_clipped,
                                headroom_db,
                            },
                            PeakMeterLabels {
                                title: texts.peak_meter_label,
                                left: texts.meter_left,
                                right: texts.meter_right,
                                clip: texts.clip_badge,
                                headroom: texts.headroom_label,
                            },
                            &palette,
                        );

                        if ui
                            .add_sized(
                                vec2(ui.available_width(), 24.0),
                                egui::Button::new(texts.reset_all),
                            )
                            .on_hover_text(texts.reset_all_tooltip)
                            .clicked()
                        {
                            self.reset_all_flat();
                        }
                    });
                },
            );

            ui.add_space(2.0);

            // Right Card: Modern Digital Mixer / 10-Band Graphic Equalizer
            ui.allocate_ui_with_layout(
                vec2(right_width, bottom_height),
                Layout::top_down(Align::LEFT),
                |ui| {
                    theme::panel_frame_with(&palette).show(ui, |ui| {
                        ui.set_min_size(vec2(right_width - 26.0, bottom_height - 22.0));

                        let mut next_mode = self.settings.eq_view_mode;
                        let mut switch_to_slot: Option<AbSlot> = None;
                        let mut copy_slot_clicked = false;
                        let mut undo_clicked = false;
                        let mut redo_clicked = false;
                        let can_undo = self.history.can_undo();
                        let can_redo = self.history.can_redo();
                        let active_slot = self.active_slot;
                        let hint_text = match self.settings.eq_view_mode {
                            EqViewMode::Parametric => texts.mixer_hint,
                            EqViewMode::Graphic => texts.slider_hint,
                        };

                        Sides::new()
                            .shrink_right()
                            .truncate()
                            .height(26.0)
                            .spacing(8.0)
                            .show(
                                ui,
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;

                                    if pill_toggle_button(
                                        ui,
                                        texts.mode_mixer,
                                        next_mode == EqViewMode::Parametric,
                                        palette.primary,
                                        vec2(58.0, 24.0),
                                        &palette,
                                    )
                                    .clicked()
                                    {
                                        next_mode = EqViewMode::Parametric;
                                    }

                                    if pill_toggle_button(
                                        ui,
                                        texts.mode_graphic,
                                        next_mode == EqViewMode::Graphic,
                                        palette.primary,
                                        vec2(60.0, 24.0),
                                        &palette,
                                    )
                                    .clicked()
                                    {
                                        next_mode = EqViewMode::Graphic;
                                    }

                                    ui.separator();

                                    if pill_toggle_button(
                                        ui,
                                        "A",
                                        active_slot == AbSlot::A,
                                        palette.secondary,
                                        vec2(26.0, 24.0),
                                        &palette,
                                    )
                                    .on_hover_text(texts.ab_tooltip)
                                    .clicked()
                                    {
                                        switch_to_slot = Some(AbSlot::A);
                                    }

                                    if pill_toggle_button(
                                        ui,
                                        "B",
                                        active_slot == AbSlot::B,
                                        palette.secondary,
                                        vec2(26.0, 24.0),
                                        &palette,
                                    )
                                    .on_hover_text(texts.ab_tooltip)
                                    .clicked()
                                    {
                                        switch_to_slot = Some(AbSlot::B);
                                    }

                                    let copy_label = match active_slot {
                                        AbSlot::A => texts.ab_copy_a_to_b,
                                        AbSlot::B => texts.ab_copy_b_to_a,
                                    };
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(copy_label)
                                                    .size(11.0)
                                                    .monospace()
                                                    .color(palette.text_primary),
                                            )
                                            .min_size(vec2(42.0, 24.0)),
                                        )
                                        .on_hover_text(texts.ab_copy_tooltip)
                                        .clicked()
                                    {
                                        copy_slot_clicked = true;
                                    }

                                    ui.separator();

                                    if ui
                                        .add_enabled(
                                            can_undo,
                                            egui::Button::new(RichText::new("↶").size(12.0).color(
                                                if can_undo {
                                                    palette.text_primary
                                                } else {
                                                    palette.disabled
                                                },
                                            ))
                                            .min_size(vec2(26.0, 24.0)),
                                        )
                                        .on_hover_text(texts.undo_tooltip)
                                        .clicked()
                                    {
                                        undo_clicked = true;
                                    }

                                    if ui
                                        .add_enabled(
                                            can_redo,
                                            egui::Button::new(RichText::new("↷").size(12.0).color(
                                                if can_redo {
                                                    palette.text_primary
                                                } else {
                                                    palette.disabled
                                                },
                                            ))
                                            .min_size(vec2(26.0, 24.0)),
                                        )
                                        .on_hover_text(texts.redo_tooltip)
                                        .clicked()
                                    {
                                        redo_clicked = true;
                                    }
                                },
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(hint_text)
                                                .size(11.0)
                                                .color(palette.text_muted),
                                        )
                                        .truncate(),
                                    );
                                },
                            );

                        if next_mode != self.settings.eq_view_mode {
                            self.settings.eq_view_mode = next_mode;
                            self.settings_dirty = true;
                        }
                        if let Some(slot) = switch_to_slot {
                            self.switch_ab_slot(slot);
                        }
                        if copy_slot_clicked {
                            self.copy_active_slot_to_other();
                        }
                        if undo_clicked {
                            self.undo_eq();
                        }
                        if redo_clicked {
                            self.redo_eq();
                        }

                        ui.add_space(4.0);
                        self.render_master_tone_strip(ui, &texts);
                        ui.add_space(4.0);

                        match self.settings.eq_view_mode {
                            EqViewMode::Graphic => self.render_graphic_mode(ui, &texts),
                            EqViewMode::Parametric => self.render_mixer_mode(ui, &texts),
                        }
                    });
                },
            );
        });
    }

    fn render_master_tone_strip(&mut self, ui: &mut egui::Ui, texts: &Texts) {
        let palette = self.palette;
        let eq_enabled = self.settings.eq.enabled;
        let tone_active = self.settings.eq.has_active_tone();
        let mut bass = self.settings.eq.tone_bass_db;
        let mut treble = self.settings.eq.tone_treble_db;
        let mut tilt = self.settings.eq.tone_tilt_db;
        let mut tone_changed = false;
        let mut reset_clicked = false;
        let mut lock_toggled = false;
        let lock_enabled = self.settings.lock_master_tone;

        Frame::new()
            .fill(palette.bg_elevated)
            .stroke(Stroke::new(
                1.0,
                if tone_active && eq_enabled {
                    theme::with_alpha(palette.warning, 120)
                } else {
                    palette.border_subtle
                },
            ))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(6, 2))
            .show(ui, |ui| {
                ui.set_min_height(20.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.spacing_mut().interact_size.y = 18.0;

                    let avail_w = ui.available_width();
                    let slider_w = ((avail_w - 392.0) / 3.0).clamp(44.0, 138.0);

                    // Compact [Tone] badge
                    let (badge_rect, _) = ui.allocate_exact_size(vec2(36.0, 18.0), Sense::hover());
                    let badge_accent = if tone_active && eq_enabled {
                        palette.warning
                    } else {
                        palette.text_muted
                    };
                    ui.painter().rect(
                        badge_rect,
                        CornerRadius::same(5),
                        theme::with_alpha(badge_accent, if tone_active { 34 } else { 18 }),
                        Stroke::new(1.0, theme::with_alpha(badge_accent, 140)),
                        StrokeKind::Inside,
                    );
                    ui.painter().text(
                        badge_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        texts.tone_label,
                        egui::FontId::proportional(10.5),
                        badge_accent,
                    );

                    // Helper closure for each Master Tone slider + readout
                    let mut draw_tone_slider =
                        |ui: &mut egui::Ui,
                         label: &str,
                         tooltip: &str,
                         value: &mut f32,
                         min_db: f32,
                         max_db: f32| {
                            ui.label(RichText::new(label).size(10.5).color(if eq_enabled {
                                palette.text_muted
                            } else {
                                palette.disabled
                            }))
                            .on_hover_text(tooltip);

                            ui.spacing_mut().slider_width = slider_w;
                            let resp = ui
                                .add(
                                    egui::Slider::new(value, min_db..=max_db)
                                        .show_value(false)
                                        .step_by(0.1),
                                )
                                .on_hover_text(tooltip);
                            if resp.double_clicked() {
                                *value = 0.0;
                                tone_changed = true;
                            } else if resp.changed() {
                                if value.abs() < 0.05 {
                                    *value = 0.0;
                                }
                                tone_changed = true;
                            }

                            let readout_text = widgets::format_db_value(*value);
                            let readout_color = if !eq_enabled || value.abs() < 0.05 {
                                palette.text_muted
                            } else {
                                palette.warning
                            };
                            ui.add_sized(
                                vec2(32.0, 18.0),
                                egui::Label::new(
                                    RichText::new(readout_text)
                                        .size(10.0)
                                        .monospace()
                                        .color(readout_color),
                                ),
                            );
                        };

                    draw_tone_slider(
                        ui,
                        texts.tone_bass,
                        texts.tone_bass_tooltip,
                        &mut bass,
                        MIN_TONE_DB,
                        MAX_TONE_DB,
                    );
                    draw_tone_slider(
                        ui,
                        texts.tone_treble,
                        texts.tone_treble_tooltip,
                        &mut treble,
                        MIN_TONE_DB,
                        MAX_TONE_DB,
                    );
                    draw_tone_slider(
                        ui,
                        texts.tone_tilt,
                        texts.tone_tilt_tooltip,
                        &mut tilt,
                        MIN_TILT_DB,
                        MAX_TILT_DB,
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;

                        if ui
                            .add_enabled(
                                tone_active,
                                egui::Button::new(
                                    RichText::new(texts.tone_reset)
                                        .size(10.5)
                                        .monospace()
                                        .color(if tone_active {
                                            palette.text_primary
                                        } else {
                                            palette.disabled
                                        }),
                                )
                                .min_size(vec2(36.0, 18.0)),
                            )
                            .on_hover_text(texts.tone_reset_tooltip)
                            .clicked()
                        {
                            reset_clicked = true;
                        }

                        if pill_toggle_button(
                            ui,
                            texts.tone_lock,
                            lock_enabled,
                            palette.warning,
                            vec2(38.0, 18.0),
                            &palette,
                        )
                        .on_hover_text(texts.tone_lock_tooltip)
                        .clicked()
                        {
                            lock_toggled = true;
                        }
                    });
                });
            });

        if lock_toggled {
            self.settings.lock_master_tone = !self.settings.lock_master_tone;
            self.settings_dirty = true;
        }
        if reset_clicked {
            self.reset_master_tone();
        } else if tone_changed {
            self.set_master_tone(bass, treble, tilt);
        }
    }

    fn handle_graph_action(&mut self, action: GraphAction, texts: &Texts) {
        let before = self.settings.eq.clone();
        let mut modified = false;
        let mut discrete = false;
        match action {
            GraphAction::SelectBand(idx) => {
                self.selected_band = idx.min(BAND_COUNT - 1);
            }
            GraphAction::SetBandGain { band, gain_db } => {
                let idx = band.min(BAND_COUNT - 1);
                self.selected_band = idx;
                self.settings.eq.set_band_gain(idx, gain_db);
                modified = true;
            }
            GraphAction::SetBandFreqAndGain {
                band,
                freq_hz,
                gain_db,
            } => {
                let idx = band.min(BAND_COUNT - 1);
                self.selected_band = idx;
                self.settings.eq.set_band_freq(idx, freq_hz);
                self.settings.eq.set_band_gain(idx, gain_db);
                modified = true;
            }
            GraphAction::AdjustBandQ { band, q } => {
                let idx = band.min(BAND_COUNT - 1);
                self.selected_band = idx;
                self.settings.eq.set_band_q(idx, q);
                modified = true;
            }
            GraphAction::ToggleBandEnabled(band) => {
                let idx = band.min(BAND_COUNT - 1);
                self.selected_band = idx;
                let next_enabled = !self.settings.eq.band_enabled[idx];
                self.settings.eq.set_band_enabled(idx, next_enabled);
                modified = true;
                discrete = true;
            }
        }

        if modified {
            if discrete {
                self.history.record_change(before, &self.settings.eq);
            } else {
                self.history
                    .record_coalesced(before, &self.settings.eq, Instant::now());
            }
            self.settings.active_preset = texts.preset_custom.to_string();
            self.sync_equalizer_from_settings();
            if self.settings.show_config_preview {
                self.refresh_config_preview();
            }
        }
    }

    fn render_graphic_mode(&mut self, ui: &mut egui::Ui, texts: &Texts) {
        let palette = self.palette;
        let mut changed_band: Option<(usize, f32)> = None;
        let mut clicked_band: Option<usize> = None;
        let gains = self.settings.eq.gains_db;
        let freqs = self.settings.eq.freqs_hz;
        let band_enabled = self.settings.eq.band_enabled;
        let eq_enabled = self.settings.eq.enabled;

        ui.columns(BAND_COUNT, |columns| {
            for (idx, col_ui) in columns.iter_mut().enumerate() {
                let mut band_gain = gains[idx];
                let freq_label = format_compact_freq(freqs[idx]);
                let resp = widgets::vertical_fader(
                    col_ui,
                    col_ui.make_persistent_id(("aura_eq_band_fader", idx)),
                    &mut band_gain,
                    MIN_GAIN_DB,
                    MAX_GAIN_DB,
                    &freq_label,
                    palette.primary,
                    eq_enabled && band_enabled[idx],
                    &palette,
                );
                if resp.clicked() || resp.dragged() || resp.changed() {
                    clicked_band = Some(idx);
                }
                if resp.changed() {
                    changed_band = Some((idx, band_gain));
                }
            }
        });

        if let Some(idx) = clicked_band {
            self.selected_band = idx;
        }
        if let Some((idx, gain)) = changed_band {
            let before = self.settings.eq.clone();
            self.settings.eq.set_band_gain(idx, gain);
            self.history
                .record_coalesced(before, &self.settings.eq, Instant::now());
            self.settings.active_preset = texts.preset_custom.to_string();
            self.sync_equalizer_from_settings();
            if self.settings.show_config_preview {
                self.refresh_config_preview();
            }
        }
    }

    fn render_mixer_mode(&mut self, ui: &mut egui::Ui, texts: &Texts) {
        let palette = self.palette;
        let eq_enabled = self.settings.eq.enabled;
        let selected = self.selected_band.min(BAND_COUNT - 1);
        let mut next_selected = selected;
        let mut toggled_band: Option<usize> = None;

        let compact = ui.available_height() < 195.0;
        let card_h = if compact { 46.0 } else { 54.0 };

        // 1. Top 10-Band Channel Selector Strip
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.columns(BAND_COUNT, |columns| {
                for (idx, col_ui) in columns.iter_mut().enumerate() {
                    let is_selected = idx == selected;
                    let is_on = self.settings.eq.band_enabled[idx];
                    let kind = self.settings.eq.filter_kinds[idx];
                    let freq = self.settings.eq.freqs_hz[idx];
                    let gain = self.settings.eq.gains_db[idx];

                    let card_w = col_ui.available_width().max(42.0);
                    let (rect, resp) =
                        col_ui.allocate_exact_size(vec2(card_w, card_h), Sense::click());

                    if resp.clicked() {
                        next_selected = idx;
                    }
                    if resp.secondary_clicked() {
                        next_selected = idx;
                        toggled_band = Some(idx);
                    }

                    if col_ui.is_rect_visible(rect) {
                        let painter = col_ui.painter();
                        let active = eq_enabled && is_on;
                        let fill = if is_selected {
                            theme::with_alpha(palette.primary, 28)
                        } else if !is_on {
                            palette.bg_main
                        } else if resp.hovered() {
                            palette.bg_hover
                        } else {
                            palette.bg_elevated
                        };
                        let border = if is_selected {
                            Stroke::new(1.5, palette.primary)
                        } else if resp.hovered() {
                            Stroke::new(1.1, palette.border_strong)
                        } else {
                            Stroke::new(1.0, palette.border_subtle)
                        };

                        painter.rect(
                            rect,
                            CornerRadius::same(7),
                            fill,
                            border,
                            StrokeKind::Inside,
                        );

                        // Top row: band number + status LED dot
                        let top_y = rect.top() + if compact { 9.0 } else { 10.5 };
                        painter.text(
                            pos2(rect.left() + 7.0, top_y),
                            egui::Align2::LEFT_CENTER,
                            format!("{}", idx + 1),
                            egui::FontId::monospace(10.0),
                            if is_selected {
                                palette.primary
                            } else {
                                palette.text_muted
                            },
                        );

                        let led_center = pos2(rect.right() - 8.5, top_y);
                        if active {
                            painter.circle_filled(
                                led_center,
                                5.0,
                                theme::with_alpha(palette.primary, 55),
                            );
                        }
                        painter.circle_filled(
                            led_center,
                            2.8,
                            if active {
                                palette.primary
                            } else {
                                palette.border_strong
                            },
                        );

                        // Middle row: compact frequency label
                        painter.text(
                            pos2(rect.center().x, rect.center().y),
                            egui::Align2::CENTER_CENTER,
                            format_compact_freq(freq),
                            egui::FontId::proportional(if compact { 11.0 } else { 11.5 }),
                            if active {
                                palette.text_primary
                            } else {
                                palette.text_muted
                            },
                        );

                        // Bottom row: filter short badge + gain or OFF
                        let sub_text = if !is_on {
                            texts.band_off.to_string()
                        } else if kind.uses_gain() {
                            format!(
                                "{} {}",
                                filter_short_badge(kind),
                                widgets::format_db_value(gain)
                            )
                        } else {
                            filter_short_badge(kind).to_string()
                        };
                        let sub_color = if !is_on {
                            palette.disabled
                        } else if kind.uses_gain() && gain.abs() >= 0.05 && eq_enabled {
                            palette.primary
                        } else {
                            palette.text_muted
                        };
                        painter.text(
                            pos2(
                                rect.center().x,
                                rect.bottom() - if compact { 8.5 } else { 10.5 },
                            ),
                            egui::Align2::CENTER_CENTER,
                            sub_text,
                            egui::FontId::monospace(9.5),
                            sub_color,
                        );
                    }
                }
            });
        });

        self.selected_band = next_selected;
        if let Some(idx) = toggled_band {
            let before = self.settings.eq.clone();
            let next_on = !self.settings.eq.band_enabled[idx];
            self.settings.eq.set_band_enabled(idx, next_on);
            self.history.record_change(before, &self.settings.eq);
            self.settings.active_preset = texts.preset_custom.to_string();
            self.sync_equalizer_from_settings();
            if self.settings.show_config_preview {
                self.refresh_config_preview();
            }
        }

        ui.add_space(if compact { 3.0 } else { 5.0 });
        ui.separator();
        ui.add_space(if compact { 3.0 } else { 5.0 });

        // 2. Selected Band Inspector Panel
        let idx = self.selected_band.min(BAND_COUNT - 1);
        let avail_w = ui.available_width();
        let inspector_h = ui.available_height().max(96.0);
        let left_col_w = (avail_w * 0.46).clamp(245.0, 315.0);
        let right_col_w = (avail_w - left_col_w - 10.0).max(200.0);

        let mut band_on = self.settings.eq.band_enabled[idx];
        let mut kind = self.settings.eq.filter_kinds[idx];
        let mut freq = self.settings.eq.freqs_hz[idx];
        let mut gain = self.settings.eq.gains_db[idx];
        let mut q = self.settings.eq.q_factors[idx];

        let mut band_on_changed = false;
        let mut kind_changed = false;
        let mut freq_changed = false;
        let mut gain_changed = false;
        let mut q_changed = false;
        let mut reset_band_clicked = false;

        ui.horizontal_top(|ui| {
            // Left Inspector Column: Band Header + ON/OFF + Reset Band + 2x3 Filter Type Pills
            ui.allocate_ui_with_layout(
                vec2(left_col_w, inspector_h),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;

                        // Band N badge
                        let badge_label = format!("{} {}", texts.band_prefix, idx + 1);
                        let (badge_rect, _) =
                            ui.allocate_exact_size(vec2(70.0, 24.0), Sense::hover());
                        ui.painter().rect(
                            badge_rect,
                            CornerRadius::same(6),
                            theme::with_alpha(palette.primary, 30),
                            Stroke::new(1.0, palette.primary),
                            StrokeKind::Inside,
                        );
                        ui.painter().text(
                            badge_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            badge_label,
                            egui::FontId::proportional(11.5),
                            palette.primary,
                        );

                        // ON / OFF toggle pill
                        let on_off_label = if band_on {
                            texts.band_on
                        } else {
                            texts.band_off
                        };
                        if pill_toggle_button(
                            ui,
                            on_off_label,
                            band_on,
                            palette.primary,
                            vec2(52.0, 24.0),
                            &palette,
                        )
                        .clicked()
                        {
                            band_on = !band_on;
                            band_on_changed = true;
                        }

                        // Reset Band button
                        if ui
                            .add(
                                egui::Button::new(RichText::new(texts.reset_band).size(11.0))
                                    .min_size(vec2(76.0, 24.0)),
                            )
                            .clicked()
                        {
                            reset_band_clicked = true;
                        }
                    });

                    ui.add_space(if compact { 3.0 } else { 6.0 });
                    ui.label(
                        RichText::new(texts.filter_type_label)
                            .size(11.0)
                            .color(palette.text_muted),
                    );
                    ui.add_space(if compact { 2.0 } else { 4.0 });

                    let filter_rows: [[FilterKind; 3]; 2] = [
                        [
                            FilterKind::LowShelf,
                            FilterKind::Peaking,
                            FilterKind::HighShelf,
                        ],
                        [FilterKind::HighPass, FilterKind::LowPass, FilterKind::Notch],
                    ];

                    let pill_w = ((left_col_w - 10.0) / 3.0).max(70.0);
                    let pill_h = if compact { 21.0 } else { 24.0 };
                    for row in filter_rows {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            for fkind in row {
                                let selected_kind = kind == fkind;
                                if pill_toggle_button(
                                    ui,
                                    filter_kind_text(fkind, texts),
                                    selected_kind,
                                    palette.secondary,
                                    vec2(pill_w, pill_h),
                                    &palette,
                                )
                                .clicked()
                                    && kind != fkind
                                {
                                    kind = fkind;
                                    kind_changed = true;
                                }
                            }
                        });
                        ui.add_space(if compact { 3.0 } else { 4.0 });
                    }
                },
            );

            ui.add_space(6.0);

            // Right Inspector Column: Centered Row of 3 Rotary Knobs (Freq / Gain / Q)
            ui.allocate_ui_with_layout(
                vec2(right_col_w, inspector_h),
                Layout::top_down(Align::Center),
                |ui| {
                    let knob_diameter = (inspector_h - 42.0).clamp(44.0, 68.0);
                    let knob_w = knob_diameter.max(58.0);
                    let knob_gap = ((right_col_w - knob_w * 3.0) / 4.0).clamp(10.0, 32.0);
                    let row_w = knob_w * 3.0 + knob_gap * 2.0;
                    let pad_x = ((right_col_w - row_w) * 0.5).max(0.0);
                    let pad_y = ((inspector_h - (knob_diameter + 34.0)) * 0.5).max(0.0);

                    ui.add_space(pad_y);
                    ui.horizontal(|ui| {
                        if pad_x > 0.5 {
                            ui.add_space(pad_x);
                        }
                        ui.spacing_mut().item_spacing.x = knob_gap;

                        let band_active = eq_enabled && band_on;

                        // 1. Freq knob (logarithmic, 20 Hz .. 20 kHz)
                        let freq_readout = format_freq_label(freq);
                        if widgets::rotary_knob(
                            ui,
                            ui.make_persistent_id(("aura_knob_freq", idx)),
                            &mut freq,
                            MIN_FREQ_HZ,
                            MAX_FREQ_HZ,
                            BAND_FREQUENCIES[idx],
                            true,
                            texts.knob_freq,
                            &freq_readout,
                            palette.primary,
                            band_active,
                            knob_diameter,
                            &palette,
                        )
                        .changed()
                        {
                            freq_changed = true;
                        }

                        // 2. Gain knob (linear bipolar, -15 .. +15 dB, enabled only when filter uses gain)
                        let gain_readout = format!("{} dB", widgets::format_db_value(gain));
                        if widgets::rotary_knob(
                            ui,
                            ui.make_persistent_id(("aura_knob_gain", idx)),
                            &mut gain,
                            MIN_GAIN_DB,
                            MAX_GAIN_DB,
                            0.0,
                            false,
                            texts.knob_gain,
                            &gain_readout,
                            palette.primary,
                            band_active && kind.uses_gain(),
                            knob_diameter,
                            &palette,
                        )
                        .changed()
                        {
                            if gain.abs() < 0.05 {
                                gain = 0.0;
                            }
                            gain_changed = true;
                        }

                        // 3. Q knob (logarithmic, 0.3 .. 18.0)
                        let q_readout = format!("{q:.2}");
                        if widgets::rotary_knob(
                            ui,
                            ui.make_persistent_id(("aura_knob_q", idx)),
                            &mut q,
                            0.3,
                            18.0,
                            DEFAULT_BAND_Q_FACTORS[idx],
                            true,
                            texts.knob_q,
                            &q_readout,
                            palette.secondary,
                            band_active,
                            knob_diameter,
                            &palette,
                        )
                        .changed()
                        {
                            q_changed = true;
                        }
                    });
                },
            );
        });

        if reset_band_clicked {
            self.reset_selected_band();
            return;
        }

        let before = self.settings.eq.clone();
        let mut modified = false;
        let mut discrete = false;
        if band_on_changed {
            self.settings.eq.set_band_enabled(idx, band_on);
            modified = true;
            discrete = true;
        }
        if kind_changed {
            let prev_q = self.settings.eq.q_factors[idx];
            self.settings.eq.set_band_filter_kind(idx, kind);
            if is_default_q_value(prev_q) {
                self.settings.eq.set_band_q(idx, preferred_q_for_kind(kind));
            }
            modified = true;
            discrete = true;
        }
        if freq_changed {
            self.settings.eq.set_band_freq(idx, freq);
            modified = true;
        }
        if gain_changed {
            self.settings.eq.set_band_gain(idx, gain);
            modified = true;
        }
        if q_changed {
            self.settings.eq.set_band_q(idx, q);
            modified = true;
        }

        if modified {
            if discrete {
                self.history.record_change(before, &self.settings.eq);
            } else {
                self.history
                    .record_coalesced(before, &self.settings.eq, Instant::now());
            }
            self.settings.active_preset = texts.preset_custom.to_string();
            self.sync_equalizer_from_settings();
            if self.settings.show_config_preview {
                self.refresh_config_preview();
            }
        }
    }

    fn render_modals(&mut self, ctx: &egui::Context) {
        let texts = self.texts();

        // Save Custom Preset modal
        if self.save_preset_modal_open {
            let mut open = self.save_preset_modal_open;
            let mut submit = false;
            let mut cancel = false;

            egui::Window::new(texts.save_modal_title)
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.set_min_width(300.0);
                    ui.label(texts.save_modal_prompt);
                    let edit = ui.text_edit_singleline(&mut self.new_preset_name);
                    if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        submit = true;
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button(texts.save_modal_confirm).clicked() {
                            submit = true;
                        }
                        if ui.button(texts.cancel).clicked() {
                            cancel = true;
                        }
                    });
                });

            self.save_preset_modal_open = open;

            if submit {
                let preset = Preset::from_eq_parameters(
                    self.new_preset_name.trim(),
                    PresetCategory::Custom,
                    "User custom AuraEQ preset",
                    &self.settings.eq,
                );
                let saved_name = preset.name.clone();
                match self.preset_manager.save_user_preset(preset) {
                    Ok(_) => {
                        self.settings.active_preset = saved_name;
                        self.settings_dirty = true;
                        self.save_preset_modal_open = false;
                        self.set_status(texts.status_preset_saved, false);
                    }
                    Err(err) => {
                        self.set_status(format!("Save failed: {err}"), true);
                    }
                }
            } else if cancel {
                self.save_preset_modal_open = false;
            }
        }

        // System Config Preview modal
        if self.settings.show_config_preview {
            let mut open = self.settings.show_config_preview;
            let mut copied = false;
            let mut close_clicked = false;

            egui::Window::new(texts.preview_modal_title)
                .open(&mut open)
                .collapsible(false)
                .resizable(true)
                .default_size(vec2(640.0, 420.0))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if ui.button(texts.copy_config).clicked() {
                            ui.ctx().copy_text(self.config_preview_text.clone());
                            copied = true;
                        }
                        if ui.button(texts.close).clicked() {
                            close_clicked = true;
                        }
                    });
                    ui.add_space(6.0);
                    ScrollArea::both()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut self.config_preview_text.as_str())
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY),
                            );
                        });
                });

            if copied {
                self.set_status(texts.copied_config, false);
            }
            self.settings.show_config_preview = open && !close_clicked;
        }

        // Import / Export Preset modal (AutoEQ .txt / JSON / TOML)
        if self.import_export_modal_open {
            let palette = self.palette;
            let mut open = self.import_export_modal_open;
            let mut do_import = false;
            let mut close_clicked = false;
            let mut copied_export = false;
            let mut active_tab = self.import_export_tab;
            let mut active_format = self.export_format;
            let export_preview = if active_tab == ImportExportTab::Export {
                self.build_export_text()
            } else {
                String::new()
            };

            egui::Window::new(texts.import_export_modal_title)
                .open(&mut open)
                .collapsible(false)
                .resizable(true)
                .default_size(vec2(540.0, 390.0))
                .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if pill_toggle_button(
                            ui,
                            texts.tab_import,
                            active_tab == ImportExportTab::Import,
                            palette.primary,
                            vec2(90.0, 24.0),
                            &palette,
                        )
                        .clicked()
                        {
                            active_tab = ImportExportTab::Import;
                        }
                        if pill_toggle_button(
                            ui,
                            texts.tab_export,
                            active_tab == ImportExportTab::Export,
                            palette.primary,
                            vec2(90.0, 24.0),
                            &palette,
                        )
                        .clicked()
                        {
                            active_tab = ImportExportTab::Export;
                        }
                    });

                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(6.0);

                    match active_tab {
                        ImportExportTab::Import => {
                            ui.horizontal(|ui| {
                                ui.label(texts.import_name_label);
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.import_preset_name)
                                        .hint_text(texts.import_name_placeholder)
                                        .desired_width(260.0),
                                );
                            });
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(texts.import_paste_prompt)
                                    .size(11.5)
                                    .color(palette.text_muted),
                            );
                            ui.add_space(4.0);
                            ScrollArea::vertical().max_height(210.0).show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(&mut self.import_text)
                                        .font(egui::TextStyle::Monospace)
                                        .desired_rows(10)
                                        .desired_width(f32::INFINITY),
                                );
                            });
                            ui.add_space(6.0);

                            let detected = detect_import_format(&self.import_text, &texts);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{}: {detected}",
                                        texts.import_detected_format
                                    ))
                                    .size(11.0)
                                    .color(palette.text_muted),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.button(texts.cancel).clicked() {
                                        close_clicked = true;
                                    }
                                    if ui.button(texts.import_paste_btn).clicked() {
                                        self.import_text.clear();
                                    }
                                    if ui
                                        .add_enabled(
                                            !self.import_text.trim().is_empty(),
                                            egui::Button::new(
                                                RichText::new(texts.import_apply_btn)
                                                    .strong()
                                                    .color(palette.primary_text),
                                            )
                                            .fill(palette.primary),
                                        )
                                        .clicked()
                                    {
                                        do_import = true;
                                    }
                                });
                            });
                        }
                        ImportExportTab::Export => {
                            ui.horizontal(|ui| {
                                ui.label(texts.export_format_label);
                                for (fmt, label) in [
                                    (ExportFormat::AutoEqTxt, texts.format_autoeq),
                                    (ExportFormat::Json, texts.format_json),
                                    (ExportFormat::Toml, texts.format_toml),
                                ] {
                                    if pill_toggle_button(
                                        ui,
                                        label,
                                        active_format == fmt,
                                        palette.secondary,
                                        vec2(82.0, 22.0),
                                        &palette,
                                    )
                                    .clicked()
                                    {
                                        active_format = fmt;
                                    }
                                }
                            });
                            ui.add_space(6.0);
                            ScrollArea::both().max_height(240.0).show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(&mut export_preview.as_str())
                                        .font(egui::TextStyle::Monospace)
                                        .desired_width(f32::INFINITY),
                                );
                            });
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if ui.button(texts.copy_config).clicked() {
                                    ui.ctx().copy_text(export_preview.clone());
                                    copied_export = true;
                                }
                                if ui.button(texts.close).clicked() {
                                    close_clicked = true;
                                }
                            });
                        }
                    }
                });

            self.import_export_tab = active_tab;
            self.export_format = active_format;
            if copied_export {
                self.set_status(texts.copied_config, false);
            }
            if do_import && self.import_preset_from_text() {
                close_clicked = true;
            }
            self.import_export_modal_open = open && !close_clicked;
        }

        // System Audio Backup Manager modal
        if self.backup_manager_modal_open {
            let palette = self.palette;
            let mut open = self.backup_manager_modal_open;
            let mut refresh_clicked = false;
            let mut close_clicked = false;
            let mut restore_target: Option<ConfigBackup> = None;

            egui::Window::new(texts.backup_manager_title)
                .open(&mut open)
                .collapsible(false)
                .resizable(true)
                .default_size(vec2(520.0, 340.0))
                .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if ui.button(texts.backup_refresh_btn).clicked() {
                            refresh_clicked = true;
                        }
                        if ui.button(texts.close).clicked() {
                            close_clicked = true;
                        }
                    });
                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(6.0);

                    if self.persisted_backups.is_empty() {
                        ui.label(
                            RichText::new(texts.backup_empty)
                                .size(12.0)
                                .color(palette.text_muted),
                        );
                    } else {
                        ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                            for backup in &self.persisted_backups {
                                Frame::new()
                                    .fill(palette.bg_elevated)
                                    .stroke(Stroke::new(1.0, palette.border_subtle))
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(Margin::symmetric(8, 6))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.vertical(|ui| {
                                                ui.label(
                                                    RichText::new(&backup.created_at)
                                                        .size(11.5)
                                                        .strong()
                                                        .monospace()
                                                        .color(palette.text_primary),
                                                );
                                                ui.label(
                                                    RichText::new(format!(
                                                        "{} • {} {}",
                                                        backup.id,
                                                        backup.files.len(),
                                                        texts.backup_files_count
                                                    ))
                                                    .size(10.5)
                                                    .monospace()
                                                    .color(palette.text_muted),
                                                );
                                                if !backup.notes.is_empty() {
                                                    ui.label(
                                                        RichText::new(&backup.notes)
                                                            .size(11.0)
                                                            .color(palette.text_muted),
                                                    );
                                                }
                                            });
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if ui.button(texts.backup_restore_btn).clicked()
                                                    {
                                                        restore_target = Some(backup.clone());
                                                    }
                                                },
                                            );
                                        });
                                    });
                                ui.add_space(4.0);
                            }
                        });
                    }
                });

            if refresh_clicked {
                self.refresh_persisted_backups();
            }
            if let Some(backup) = restore_target
                && self.restore_specific_backup(&backup)
            {
                close_clicked = true;
            }
            self.backup_manager_modal_open = open && !close_clicked;
        }
    }
}

impl eframe::App for AuraEqApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.sync_theme(&ctx);
        self.handle_keyboard_shortcuts(&ctx);

        // Track window dimensions for persistence
        let content_rect = ui.max_rect();
        if content_rect.width() >= 800.0
            && content_rect.height() >= 520.0
            && ((content_rect.width() - self.settings.window_width).abs() > 2.0
                || (content_rect.height() - self.settings.window_height).abs() > 2.0)
        {
            self.settings.window_width = content_rect.width();
            self.settings.window_height = content_rect.height();
            self.settings_dirty = true;
        }

        // 1. Real-time DSP & FFT step (non-blocking)
        self.step_dsp_and_spectrum(&ctx);

        // 2. Top Header Bar
        egui::Panel::top("aura_header")
            .frame(theme::bar_frame_with(&self.palette))
            .show(ui, |ui| {
                self.render_top_header(ui);
            });

        // 2b. System Audio Connection Banner (shown only while in preview / not yet applied)
        if !self.backend.status().applied {
            egui::Panel::top("aura_connect_banner")
                .frame(Self::connect_banner_frame(&self.palette))
                .show(ui, |ui| {
                    self.render_connect_banner(ui);
                });
        }

        // 3. Bottom Status Bar
        egui::Panel::bottom("aura_footer")
            .frame(theme::bar_frame_with(&self.palette))
            .show(ui, |ui| {
                self.render_bottom_footer(ui);
            });

        // 4. Central Content Area
        egui::CentralPanel::default()
            .frame(theme::canvas_frame_with(&self.palette))
            .show(ui, |ui| {
                self.render_central_content(ui);
            });

        // 5. Optional Floating Modals
        self.render_modals(&ctx);

        // 6. Debounced Live EQ Parameter Sync (non-blocking)
        self.flush_debounced_live_sync(&ctx);

        // 7. Debounced Settings Auto-Save
        self.flush_debounced_settings(false);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.monitor.stop();
        self.flush_debounced_settings(true);
    }
}

/// Helper to sanitize arbitrary EQ parameters cleanly before handing them to GUI widgets.
#[must_use]
pub fn sanitize_eq_for_ui(params: &EqParameters) -> EqParameters {
    params.sanitized()
}

fn format_compact_freq(freq_hz: f32) -> String {
    let safe = if freq_hz.is_finite() {
        freq_hz.clamp(MIN_FREQ_HZ, MAX_FREQ_HZ)
    } else {
        1000.0
    };
    if safe >= 1000.0 {
        let khz = safe / 1000.0;
        if (khz - khz.round()).abs() < 0.05 {
            format!("{:.0}k", khz.round())
        } else {
            format!("{khz:.1}k")
        }
    } else {
        format!("{:.0}", safe.round())
    }
}

const fn filter_short_badge(kind: FilterKind) -> &'static str {
    match kind {
        FilterKind::LowShelf => "LS",
        FilterKind::Peaking => "PK",
        FilterKind::HighShelf => "HS",
        FilterKind::HighPass => "HPF",
        FilterKind::LowPass => "LPF",
        FilterKind::Notch => "NO",
    }
}

const fn filter_kind_text(kind: FilterKind, texts: &Texts) -> &'static str {
    match kind {
        FilterKind::LowShelf => texts.filter_low_shelf,
        FilterKind::Peaking => texts.filter_peaking,
        FilterKind::HighShelf => texts.filter_high_shelf,
        FilterKind::HighPass => texts.filter_high_pass,
        FilterKind::LowPass => texts.filter_low_pass,
        FilterKind::Notch => texts.filter_notch,
    }
}

fn is_default_q_value(q: f32) -> bool {
    (q - SHELF_DEFAULT_Q).abs() < 0.02 || (q - DEFAULT_Q).abs() < 0.02 || (q - 4.0).abs() < 0.02
}

const fn preferred_q_for_kind(kind: FilterKind) -> f32 {
    match kind {
        FilterKind::LowShelf
        | FilterKind::HighShelf
        | FilterKind::HighPass
        | FilterKind::LowPass => SHELF_DEFAULT_Q,
        FilterKind::Peaking => DEFAULT_Q,
        FilterKind::Notch => 4.0,
    }
}

const fn theme_display_name(theme: AppTheme, texts: &Texts) -> &'static str {
    match theme {
        AppTheme::DarkStudio => texts.theme_dark_studio,
        AppTheme::StudioLight => texts.theme_studio_light,
        AppTheme::MidnightConsole => texts.theme_midnight_console,
        AppTheme::AnalogWarm => texts.theme_analog_warm,
        AppTheme::System => texts.theme_system,
    }
}

const fn category_label(category: PresetCategory, texts: &Texts) -> &'static str {
    match category {
        PresetCategory::Reference => texts.category_reference,
        PresetCategory::Music => texts.category_music,
        PresetCategory::Voice => texts.category_voice,
        PresetCategory::Gaming => texts.category_gaming,
        PresetCategory::Custom => texts.category_custom,
    }
}

const fn signal_kind_label(kind: TestSignalKind, texts: &Texts) -> &'static str {
    match kind {
        TestSignalKind::PinkNoise => texts.signal_pink,
        TestSignalKind::WhiteNoise => texts.signal_white,
        TestSignalKind::MultiTone => texts.signal_multi,
        TestSignalKind::SineSweep => texts.signal_sweep,
    }
}

const fn spectrum_style_label(style: SpectrumStyle, texts: &Texts) -> &'static str {
    match style {
        SpectrumStyle::SmoothGradient => texts.style_smooth,
        SpectrumStyle::RtaBars => texts.style_bars,
        SpectrumStyle::LedMatrix => texts.style_led,
        SpectrumStyle::MinimalLine => texts.style_line,
    }
}

const fn spectrum_tilt_label(tilt: SpectrumTilt, texts: &Texts) -> &'static str {
    match tilt {
        SpectrumTilt::Flat0 => texts.tilt_flat,
        SpectrumTilt::Pink3 => texts.tilt_pink3,
        SpectrumTilt::Studio45 => texts.tilt_studio45,
    }
}

fn format_balance_readout(balance: f32, center_label: &str) -> String {
    if !balance.is_finite() || balance.abs() < 0.005 {
        center_label.to_string()
    } else if balance < 0.0 {
        format!("L{:.0}", (-balance * 100.0).round().clamp(1.0, 100.0))
    } else {
        format!("R{:.0}", (balance * 100.0).round().clamp(1.0, 100.0))
    }
}

fn detect_import_format(text: &str, texts: &Texts) -> &'static str {
    let trimmed = text.trim_start_matches('\u{feff}').trim();
    if trimmed.starts_with('{') {
        texts.format_json
    } else if trimmed.lines().any(|line| {
        let t = line.trim_start();
        t.starts_with("gains_db") && t.contains('=')
    }) {
        texts.format_toml
    } else {
        texts.format_autoeq
    }
}

fn pill_toggle_button(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    accent: Color32,
    min_size: egui::Vec2,
    palette: &ThemePalette,
) -> egui::Response {
    let (fill, stroke, text_color) = if active {
        (
            theme::with_alpha(accent, 44),
            Stroke::new(1.2, accent),
            palette.text_primary,
        )
    } else {
        (
            palette.bg_elevated,
            Stroke::new(1.0, palette.border_subtle),
            palette.text_muted,
        )
    };
    ui.add(
        egui::Button::new(RichText::new(label).size(11.0).color(text_color))
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(6))
            .min_size(min_size),
    )
}

#[cfg(test)]
mod tests {
    use aura_audio_core::BackendStatus;
    use egui::{Rect, Shape, pos2};
    use tempfile::TempDir;

    use super::*;

    struct MockBackend {
        applied: bool,
        available: bool,
        backups: Vec<ConfigBackup>,
    }

    impl AudioBackend for MockBackend {
        fn name(&self) -> &str {
            "PipeWire Filter-Chain"
        }

        fn is_available(&self) -> bool {
            self.available
        }

        fn list_devices(&self) -> Result<Vec<AudioDevice>, AudioError> {
            let mut dev = AudioDevice::new(
                "alsa_output.pci-0000_00_1f.3.analog-stereo",
                "Built-in Audio Analog Stereo",
                "Built-in Audio Analog Stereo",
            );
            dev.is_default = true;
            let usb = AudioDevice::new(
                "alsa_output.usb-dac.analog-stereo",
                "USB Studio DAC",
                "USB Studio DAC",
            );
            Ok(vec![dev, usb])
        }

        fn default_device(&self) -> Result<Option<AudioDevice>, AudioError> {
            Ok(self.list_devices()?.into_iter().next())
        }

        fn status(&self) -> BackendStatus {
            BackendStatus {
                backend_name: self.name().to_string(),
                available: self.available,
                applied: self.applied,
                bypassed: false,
                active_device_id: None,
                last_backup_id: self.backups.first().map(|b| b.id.clone()),
                detail: if self.applied {
                    "Live PipeWire filter-chain active".to_string()
                } else {
                    String::new()
                },
            }
        }

        fn preview_config(
            &self,
            _params: &EqParameters,
            _target_device_id: Option<&str>,
        ) -> Result<String, AudioError> {
            Ok("# mock config".to_string())
        }

        fn backup_system_config(&mut self) -> Result<ConfigBackup, AudioError> {
            let backup = ConfigBackup::new(self.name(), Vec::new(), "mock backup");
            self.backups.insert(0, backup.clone());
            Ok(backup)
        }

        fn apply_eq(
            &mut self,
            _params: &EqParameters,
            _target_device_id: Option<&str>,
        ) -> Result<ConfigBackup, AudioError> {
            self.applied = true;
            self.backup_system_config()
        }

        fn restore_system_config(&mut self, _backup: &ConfigBackup) -> Result<(), AudioError> {
            self.applied = false;
            Ok(())
        }

        fn bypass(&mut self, _bypassed: bool) -> Result<(), AudioError> {
            Ok(())
        }

        fn list_backups(&self) -> Result<Vec<ConfigBackup>, AudioError> {
            Ok(self.backups.clone())
        }
    }

    fn make_test_app(
        temp_dir: &TempDir,
        lang: Language,
        applied: bool,
        long_status: &str,
    ) -> AuraEqApp {
        make_test_app_with_backups(temp_dir, lang, applied, long_status, Vec::new())
    }

    fn make_test_app_with_backups(
        temp_dir: &TempDir,
        lang: Language,
        applied: bool,
        long_status: &str,
        persisted_backups: Vec<ConfigBackup>,
    ) -> AuraEqApp {
        let settings_store = SettingsStore::new(temp_dir.path().join("settings.toml"));
        let preset_manager = PresetManager::new(temp_dir.path().join("presets"));
        let mut settings = AppSettings {
            language: lang,
            ..AppSettings::default()
        };
        settings.eq = EqParameters::flat();

        let mut dev = AudioDevice::new(
            "alsa_output.pci-0000_00_1f.3.analog-stereo",
            "Built-in Audio Analog Stereo",
            "Built-in Audio Analog Stereo",
        );
        dev.is_default = true;
        let usb = AudioDevice::new(
            "alsa_output.usb-dac.analog-stereo",
            "USB Studio DAC",
            "USB Studio DAC",
        );

        let initial_eq = settings.eq.clone();
        let applied_theme = theme::resolve_theme(settings.theme, None);
        let palette = theme::palette_for(applied_theme);
        let now = Instant::now();
        let last_backup = persisted_backups.first().cloned();
        let mut analyzer = SpectrumAnalyzer::new();
        analyzer.set_smoothing(settings.spectrum_smoothing);

        AuraEqApp {
            backend: Box::new(MockBackend {
                applied,
                available: true,
                backups: persisted_backups.clone(),
            }),
            monitor: Box::new(NoopMonitorTap::default()),
            settings_store,
            settings: settings.clone(),
            applied_theme,
            palette,
            preset_manager,
            equalizer: GraphicEqualizer::with_params(DSP_SAMPLE_RATE, settings.eq),
            analyzer,
            test_signal: TestSignalGenerator::new(DSP_SAMPLE_RATE, settings.test_signal_kind),
            devices: vec![dev, usb],
            persisted_backups,
            last_backup,
            status_message: long_status.to_string(),
            status_is_error: false,
            save_preset_modal_open: false,
            new_preset_name: String::new(),
            import_export_modal_open: false,
            import_export_tab: ImportExportTab::Import,
            import_preset_name: String::new(),
            import_text: String::new(),
            export_format: ExportFormat::AutoEqTxt,
            backup_manager_modal_open: false,
            preset_search_query: String::new(),
            preset_category_filter: None,
            config_preview_text: String::new(),
            settings_dirty: false,
            live_sync_dirty: false,
            sample_scratch: Vec::new(),
            mono_scratch: Vec::new(),
            last_save_instant: now,
            last_live_sync_instant: now,
            meter_left_db: -120.0,
            meter_right_db: -120.0,
            meter_rms_left_db: -120.0,
            meter_rms_right_db: -120.0,
            meter_hold_left_db: -120.0,
            meter_hold_right_db: -120.0,
            meter_hold_left_at: now,
            meter_hold_right_at: now,
            meter_clipped: false,
            selected_band: 0,
            active_slot: AbSlot::A,
            slot_a: initial_eq.clone(),
            slot_b: initial_eq,
            history: EqHistory::new(),
        }
    }

    fn find_text_rect_in_shapes(
        shapes: &[egui::epaint::ClippedShape],
        needle: &str,
    ) -> Option<(Rect, Rect)> {
        fn visit(shape: &Shape, clip: Rect, needle: &str) -> Option<(Rect, Rect)> {
            match shape {
                Shape::Text(text_shape) => {
                    if text_shape.galley.text() == needle {
                        let text_rect = text_shape.visual_bounding_rect();
                        return Some((text_rect, clip));
                    }
                    None
                }
                Shape::Vec(children) => {
                    for child in children {
                        if let Some(found) = visit(child, clip, needle) {
                            return Some(found);
                        }
                    }
                    None
                }
                _ => None,
            }
        }

        for clipped in shapes {
            if let Some(found) = visit(&clipped.shape, clipped.clip_rect, needle) {
                return Some(found);
            }
        }
        None
    }

    fn run_header_and_footer_frame(
        app: &mut AuraEqApp,
        width: f32,
        height: f32,
    ) -> Vec<egui::epaint::ClippedShape> {
        let ctx = egui::Context::default();
        app.applied_theme = theme::resolve_theme(app.settings.theme, ctx.system_theme());
        app.palette = theme::apply_theme(&ctx, app.applied_theme);
        let raw_input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, height))),
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw_input, |ui| {
            egui::Panel::top("aura_header")
                .frame(theme::bar_frame_with(&app.palette))
                .show(ui, |ui| {
                    app.render_top_header(ui);
                });
            if !app.backend.status().applied {
                egui::Panel::top("aura_connect_banner")
                    .frame(AuraEqApp::connect_banner_frame(&app.palette))
                    .show(ui, |ui| {
                        app.render_connect_banner(ui);
                    });
            }
            egui::Panel::bottom("aura_footer")
                .frame(theme::bar_frame_with(&app.palette))
                .show(ui, |ui| {
                    app.render_bottom_footer(ui);
                });
            egui::CentralPanel::default()
                .frame(theme::canvas_frame_with(&app.palette))
                .show(ui, |_ui| {});
        });
        output.textures_delta.clear();
        output.shapes
    }

    #[test]
    fn footer_buttons_and_live_badge_never_clip_at_default_or_min_width() {
        let temp_dir = TempDir::new().expect("tempdir");
        let long_status = "Live EQ active — drag any slider to hear changes on YouTube & system audio in real time (with extra long diagnostic details that must cleanly truncate without ever pushing action buttons off screen).";

        for (lang, width) in [
            (Language::En, 1100.0),
            (Language::Th, 1100.0),
            (Language::En, 860.0),
            (Language::Th, 860.0),
        ] {
            let mut app = make_test_app(&temp_dir, lang, true, long_status);
            let texts = app.texts();
            let shapes = run_header_and_footer_frame(&mut app, width, 680.0);

            let (preview_rect, preview_clip) =
                find_text_rect_in_shapes(&shapes, texts.preview_config)
                    .expect("Preview Config button text should be rendered");
            let (restore_rect, restore_clip) =
                find_text_rect_in_shapes(&shapes, texts.restore_backup)
                    .expect("Restore Backup button text should be rendered");
            let (apply_rect, apply_clip) = find_text_rect_in_shapes(&shapes, texts.apply_to_system)
                .expect("Apply to System button text should be rendered");
            let (live_rect, live_clip) = find_text_rect_in_shapes(&shapes, "LIVE")
                .expect("LIVE pill badge should be rendered when backend is applied");

            // All three action buttons must stay strictly inside the viewport and their clip rects
            for (name, rect, clip) in [
                ("Preview Config", preview_rect, preview_clip),
                ("Restore Backup", restore_rect, restore_clip),
                ("Apply to System", apply_rect, apply_clip),
                ("LIVE badge", live_rect, live_clip),
            ] {
                assert!(
                    rect.min.x >= 0.0 && rect.max.x <= width,
                    "{name} out of viewport at width {width} ({lang:?}): rect={rect:?}"
                );
                assert!(
                    rect.min.x >= clip.min.x - 1.0 && rect.max.x <= clip.max.x + 1.0,
                    "{name} clipped at width {width} ({lang:?}): rect={rect:?}, clip={clip:?}"
                );
            }

            // Visual left-to-right order: Preview Config < Restore Backup < Apply to System
            assert!(
                preview_rect.max.x < restore_rect.min.x,
                "Preview Config must be left of Restore Backup ({lang:?}, w={width}): preview={preview_rect:?}, restore={restore_rect:?}"
            );
            assert!(
                restore_rect.max.x < apply_rect.min.x,
                "Restore Backup must be left of Apply to System ({lang:?}, w={width}): restore={restore_rect:?}, apply={apply_rect:?}"
            );
        }
    }

    #[test]
    fn top_header_language_button_is_always_visible_at_1100x680_and_860x560() {
        let temp_dir = TempDir::new().expect("tempdir");

        for (lang, width, height) in [
            (Language::En, 1100.0, 680.0),
            (Language::Th, 1100.0, 680.0),
            (Language::En, 860.0, 560.0),
            (Language::Th, 860.0, 560.0),
        ] {
            let mut app = make_test_app(&temp_dir, lang, false, "Ready");
            let texts = app.texts();
            let shapes = run_header_and_footer_frame(&mut app, width, height);

            let (lang_rect, lang_clip) = find_text_rect_in_shapes(&shapes, texts.lang_switch)
                .expect("Language switch button should be rendered");

            assert!(
                lang_rect.min.x >= 0.0 && lang_rect.max.x <= width,
                "Language button out of viewport at {width}x{height} ({lang:?}): rect={lang_rect:?}"
            );
            assert!(
                lang_rect.min.x >= lang_clip.min.x - 1.0
                    && lang_rect.max.x <= lang_clip.max.x + 1.0,
                "Language button clipped at {width}x{height} ({lang:?}): rect={lang_rect:?}, clip={lang_clip:?}"
            );

            if width >= 1100.0 {
                let (delete_rect, delete_clip) =
                    find_text_rect_in_shapes(&shapes, texts.delete_preset)
                        .expect("Delete preset button should be rendered at 1100x680");
                assert!(
                    delete_rect.max.x < lang_rect.min.x,
                    "Left header controls must not collide with language switch at 1100x680 ({lang:?}): delete={delete_rect:?}, lang={lang_rect:?}"
                );
                assert!(
                    delete_rect.max.x <= delete_clip.max.x + 1.0,
                    "Delete preset button clipped at 1100x680 ({lang:?}): rect={delete_rect:?}, clip={delete_clip:?}"
                );
            }
        }
    }

    #[test]
    fn connect_banner_shows_when_not_applied_and_hides_after_trigger_apply() {
        let temp_dir = TempDir::new().expect("tempdir");

        for (lang, width, height) in [
            (Language::En, 1100.0, 680.0),
            (Language::Th, 1100.0, 680.0),
            (Language::En, 860.0, 560.0),
            (Language::Th, 860.0, 560.0),
        ] {
            let mut app = make_test_app(&temp_dir, lang, false, "Ready");
            let texts = app.texts();
            let shapes = run_header_and_footer_frame(&mut app, width, height);

            let (btn_rect, btn_clip) = find_text_rect_in_shapes(&shapes, texts.banner_connect_btn)
                .expect("Connect Live Audio banner button should be rendered when not applied");

            assert!(
                btn_rect.min.x >= 0.0 && btn_rect.max.x <= width,
                "Connect banner button out of viewport at {width}x{height} ({lang:?}): rect={btn_rect:?}"
            );
            assert!(
                btn_rect.min.x >= btn_clip.min.x - 1.0 && btn_rect.max.x <= btn_clip.max.x + 1.0,
                "Connect banner button clipped at {width}x{height} ({lang:?}): rect={btn_rect:?}, clip={btn_clip:?}"
            );

            // Trigger opt-in live connection: banner must disappear and LIVE pill must appear
            app.trigger_apply_to_system();
            assert!(app.backend.status().applied);

            let applied_shapes = run_header_and_footer_frame(&mut app, width, height);
            assert!(
                find_text_rect_in_shapes(&applied_shapes, texts.banner_connect_btn).is_none(),
                "Connect banner should hide once backend is applied ({lang:?})"
            );
            assert!(
                find_text_rect_in_shapes(&applied_shapes, "LIVE").is_some(),
                "LIVE pill badge should appear after trigger_apply_to_system ({lang:?})"
            );
        }
    }

    fn run_full_app_frame(
        app: &mut AuraEqApp,
        width: f32,
        height: f32,
    ) -> Vec<egui::epaint::ClippedShape> {
        let ctx = egui::Context::default();
        app.applied_theme = theme::resolve_theme(app.settings.theme, ctx.system_theme());
        app.palette = theme::apply_theme(&ctx, app.applied_theme);
        let raw_input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, height))),
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw_input, |ui| {
            egui::Panel::top("aura_header")
                .frame(theme::bar_frame_with(&app.palette))
                .show(ui, |ui| {
                    app.render_top_header(ui);
                });
            if !app.backend.status().applied {
                egui::Panel::top("aura_connect_banner")
                    .frame(AuraEqApp::connect_banner_frame(&app.palette))
                    .show(ui, |ui| {
                        app.render_connect_banner(ui);
                    });
            }
            egui::Panel::bottom("aura_footer")
                .frame(theme::bar_frame_with(&app.palette))
                .show(ui, |ui| {
                    app.render_bottom_footer(ui);
                });
            egui::CentralPanel::default()
                .frame(theme::canvas_frame_with(&app.palette))
                .show(ui, |ui| {
                    app.render_central_content(ui);
                });
        });
        output.textures_delta.clear();
        output.shapes
    }

    #[test]
    fn ab_slot_switching_and_copying_preserves_independent_curves() {
        let temp_dir = TempDir::new().expect("tempdir");
        let mut app = make_test_app(&temp_dir, Language::En, false, "Ready");

        // Configure distinct EQ curve on Slot A
        assert_eq!(app.active_slot, AbSlot::A);
        app.settings.eq.set_band_gain(0, 6.0);
        app.settings.eq.set_band_freq(0, 55.0);
        app.settings.eq.set_hpf(true, 90.0);
        app.sync_equalizer_from_settings();

        // Switch to Slot B -> should still hold flat defaults
        app.switch_ab_slot(AbSlot::B);
        assert_eq!(app.active_slot, AbSlot::B);
        assert!((app.settings.eq.gains_db[0] - 0.0).abs() < 1e-5);
        assert!(!app.settings.eq.hpf_enabled);
        assert!((app.equalizer.params().gains_db[0] - 0.0).abs() < 1e-5);

        // Configure distinct curve on Slot B
        app.settings.eq.set_band_gain(5, -4.5);
        app.settings.eq.set_lpf(true, 14_000.0);
        app.sync_equalizer_from_settings();

        // Switch back to Slot A -> Slot A's exact curve is restored
        app.switch_ab_slot(AbSlot::A);
        assert_eq!(app.active_slot, AbSlot::A);
        assert!((app.settings.eq.gains_db[0] - 6.0).abs() < 1e-5);
        assert!((app.settings.eq.freqs_hz[0] - 55.0).abs() < 1e-5);
        assert!(app.settings.eq.hpf_enabled);
        assert!((app.settings.eq.gains_db[5] - 0.0).abs() < 1e-5);
        assert!(!app.settings.eq.lpf_enabled);

        // Copy Slot A -> Slot B and switch to B to verify copy
        app.copy_active_slot_to_other();
        app.switch_ab_slot(AbSlot::B);
        assert!((app.settings.eq.gains_db[0] - 6.0).abs() < 1e-5);
        assert!((app.settings.eq.freqs_hz[0] - 55.0).abs() < 1e-5);
        assert!(app.settings.eq.hpf_enabled);
        assert!((app.settings.eq.gains_db[5] - 0.0).abs() < 1e-5);
        assert!(!app.settings.eq.lpf_enabled);
    }

    #[test]
    fn mixer_and_graphic_modes_render_without_clipping_at_default_and_min_sizes() {
        let temp_dir = TempDir::new().expect("tempdir");

        for applied in [false, true] {
            for mode in [EqViewMode::Parametric, EqViewMode::Graphic] {
                for lang in [Language::En, Language::Th] {
                    for (width, height) in [(1100.0, 680.0), (860.0, 560.0)] {
                        let mut app = make_test_app(&temp_dir, lang, applied, "Ready");
                        app.settings.eq_view_mode = mode;
                        let texts = app.texts();
                        let shapes = run_full_app_frame(&mut app, width, height);

                        let (preview_rect, _) =
                            find_text_rect_in_shapes(&shapes, texts.preview_config).unwrap_or_else(
                                || {
                                    panic!(
                                        "missing footer Preview Config in applied={applied} {mode:?} {lang:?} at {width}x{height}"
                                    )
                                },
                            );
                        let footer_top_y = preview_rect.min.y;

                        let mut required: Vec<(&str, &str)> = vec![
                            ("Mode Mixer", texts.mode_mixer),
                            ("Mode Graphic", texts.mode_graphic),
                            ("Slot A", "A"),
                            ("Slot B", "B"),
                            ("Copy A->B", texts.ab_copy_a_to_b),
                            ("Tone Badge", texts.tone_label),
                            ("Tone Bass", texts.tone_bass),
                            ("Tone Treble", texts.tone_treble),
                            ("Tone Tilt", texts.tone_tilt),
                            ("Tone Lock", texts.tone_lock),
                            ("Tone Reset", texts.tone_reset),
                            ("HPF", texts.hpf_label),
                            ("LPF", texts.lpf_label),
                            ("Peak Meter", texts.peak_meter_label),
                            ("Meter Left", texts.meter_left),
                            ("Meter Right", texts.meter_right),
                            ("Reset All", texts.reset_all),
                            ("Preview Config", texts.preview_config),
                            ("Restore Backup", texts.restore_backup),
                            ("Apply to System", texts.apply_to_system),
                        ];

                        if mode == EqViewMode::Parametric {
                            required.push(("Knob Freq", texts.knob_freq));
                            required.push(("Knob Gain", texts.knob_gain));
                            required.push(("Knob Q", texts.knob_q));
                            required.push(("Reset Band", texts.reset_band));
                        }

                        for (label, needle) in required {
                            let (rect, clip) =
                                find_text_rect_in_shapes(&shapes, needle).unwrap_or_else(|| {
                                    panic!(
                                        "missing '{label}' ({needle}) in applied={applied} {mode:?} {lang:?} at {width}x{height}"
                                    )
                                });

                            assert!(
                                rect.min.x >= 0.0
                                    && rect.max.x <= width
                                    && rect.min.y >= 0.0
                                    && rect.max.y <= height,
                                "{label} out of viewport in applied={applied} {mode:?} {lang:?} at {width}x{height}: rect={rect:?}"
                            );
                            assert!(
                                rect.min.x >= clip.min.x - 1.0
                                    && rect.max.x <= clip.max.x + 1.0
                                    && rect.min.y >= clip.min.y - 1.0
                                    && rect.max.y <= clip.max.y + 1.0,
                                "{label} clipped in applied={applied} {mode:?} {lang:?} at {width}x{height}: rect={rect:?}, clip={clip:?}"
                            );

                            if matches!(
                                label,
                                "Peak Meter" | "Meter Left" | "Meter Right" | "Reset All"
                            ) {
                                assert!(
                                    rect.max.y <= footer_top_y,
                                    "{label} overlaps footer in applied={applied} {mode:?} {lang:?} at {width}x{height}: rect={rect:?}, footer_top_y={footer_top_y}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn all_themes_render_without_clipping_in_header_and_central_panels() {
        let temp_dir = TempDir::new().expect("tempdir");

        for app_theme in AppTheme::ALL {
            for lang in [Language::En, Language::Th] {
                for (width, height) in [(1100.0, 680.0), (860.0, 560.0)] {
                    let mut app = make_test_app(&temp_dir, lang, false, "Ready");
                    app.settings.theme = app_theme;
                    let texts = app.texts();
                    let shapes = run_full_app_frame(&mut app, width, height);

                    assert_eq!(
                        app.palette.is_dark,
                        app_theme != AppTheme::StudioLight,
                        "unexpected dark flag for {app_theme:?}"
                    );

                    let (preview_rect, _) = find_text_rect_in_shapes(&shapes, texts.preview_config)
                        .expect("footer Preview Config should render");
                    let footer_top_y = preview_rect.min.y;

                    let theme_label = theme_display_name(app_theme, &texts);
                    let (theme_rect, theme_clip) = find_text_rect_in_shapes(&shapes, theme_label)
                        .unwrap_or_else(|| {
                            panic!(
                                "Theme selector '{theme_label}' missing for {app_theme:?} {lang:?} at {width}x{height}"
                            )
                        });
                    let (lang_rect, lang_clip) = find_text_rect_in_shapes(
                        &shapes,
                        texts.lang_switch,
                    )
                    .unwrap_or_else(|| {
                        panic!(
                            "Language button missing for {app_theme:?} {lang:?} at {width}x{height}"
                        )
                    });
                    let (meter_rect, meter_clip) = find_text_rect_in_shapes(
                        &shapes,
                        texts.peak_meter_label,
                    )
                    .unwrap_or_else(|| {
                        panic!("Peak Meter missing for {app_theme:?} {lang:?} at {width}x{height}")
                    });
                    let (reset_rect, reset_clip) =
                        find_text_rect_in_shapes(&shapes, texts.reset_all).unwrap_or_else(|| {
                            panic!(
                                "Reset All missing for {app_theme:?} {lang:?} at {width}x{height}"
                            )
                        });

                    for (name, rect, clip) in [
                        ("Theme Selector", theme_rect, theme_clip),
                        ("Language Button", lang_rect, lang_clip),
                        ("Peak Meter", meter_rect, meter_clip),
                        ("Reset All", reset_rect, reset_clip),
                    ] {
                        assert!(
                            rect.min.x >= 0.0
                                && rect.max.x <= width
                                && rect.min.y >= 0.0
                                && rect.max.y <= height,
                            "{name} out of viewport for {app_theme:?} {lang:?} at {width}x{height}: rect={rect:?}"
                        );
                        assert!(
                            rect.min.x >= clip.min.x - 1.0
                                && rect.max.x <= clip.max.x + 1.0
                                && rect.min.y >= clip.min.y - 1.0
                                && rect.max.y <= clip.max.y + 1.0,
                            "{name} clipped for {app_theme:?} {lang:?} at {width}x{height}: rect={rect:?}, clip={clip:?}"
                        );
                    }

                    // Theme selector must sit cleanly to the left of Language toggle
                    assert!(
                        theme_rect.max.x < lang_rect.min.x,
                        "Theme selector overlaps language button for {app_theme:?} {lang:?} at {width}x{height}: theme={theme_rect:?}, lang={lang_rect:?}"
                    );

                    // Peak Meter and Reset All must stay strictly above the footer
                    assert!(
                        meter_rect.max.y <= footer_top_y && reset_rect.max.y <= footer_top_y,
                        "Central controls overlap footer for {app_theme:?} {lang:?} at {width}x{height}: meter={meter_rect:?}, reset={reset_rect:?}, footer_top_y={footer_top_y}"
                    );

                    if width >= 1100.0 {
                        let (delete_rect, delete_clip) =
                            find_text_rect_in_shapes(&shapes, texts.delete_preset).unwrap_or_else(
                                || {
                                    panic!(
                                        "Delete preset button missing for {app_theme:?} {lang:?} at {width}x{height}"
                                    )
                                },
                            );
                        assert!(
                            delete_rect.max.x < theme_rect.min.x,
                            "Delete preset collides with Theme selector for {app_theme:?} {lang:?} at {width}x{height}: delete={delete_rect:?}, theme={theme_rect:?}"
                        );
                        assert!(
                            delete_rect.max.x <= delete_clip.max.x + 1.0,
                            "Delete preset clipped for {app_theme:?} {lang:?} at {width}x{height}: rect={delete_rect:?}, clip={delete_clip:?}"
                        );
                    }
                }
            }
        }
    }

    struct MockMonitorTap {
        buffer: std::sync::Arc<std::sync::Mutex<Vec<f32>>>,
        running: bool,
    }

    impl AudioMonitorTap for MockMonitorTap {
        fn start(&mut self, _device_id: Option<&str>) -> Result<(), String> {
            self.running = true;
            Ok(())
        }

        fn stop(&mut self) {
            self.running = false;
        }

        fn drain_samples(&mut self, out: &mut Vec<f32>) {
            if let Ok(mut guard) = self.buffer.lock() {
                out.extend_from_slice(&guard);
                guard.clear();
            }
        }

        fn is_running(&self) -> bool {
            self.running
        }

        fn last_error(&self) -> Option<String> {
            None
        }
    }

    #[test]
    fn live_monitor_meters_left_and_right_channels_independently() {
        let temp_dir = TempDir::new().expect("tempdir");
        let shared_buf = std::sync::Arc::new(std::sync::Mutex::new(Vec::<f32>::new()));

        let mut app = make_test_app(&temp_dir, Language::En, true, "Ready");
        app.monitor = Box::new(MockMonitorTap {
            buffer: std::sync::Arc::clone(&shared_buf),
            running: true,
        });
        app.settings.spectrum_source = SpectrumSource::LiveMonitor;
        app.sample_scratch = Vec::with_capacity(TEST_SIGNAL_FRAMES * 2);
        app.mono_scratch = Vec::with_capacity(TEST_SIGNAL_FRAMES);

        let ctx = egui::Context::default();

        // 1. Left-only signal: [0.5, 0.0] (~ -6.02 dB on L, silence on R)
        {
            let mut guard = shared_buf.lock().expect("lock mock buffer");
            for _ in 0..64 {
                guard.extend_from_slice(&[0.5_f32, 0.0_f32]);
            }
        }
        app.step_dsp_and_spectrum(&ctx);
        assert!(
            app.meter_left_db > -10.0,
            "expected left meter > -10.0 dB (~ -6 dB), got {}",
            app.meter_left_db
        );
        assert!(
            (app.meter_left_db - linear_to_db(0.5)).abs() < 1e-4,
            "expected left meter ~ -6.02 dB, got {}",
            app.meter_left_db
        );
        assert!(
            app.meter_right_db <= -100.0,
            "expected right meter <= -100.0 dB, got {}",
            app.meter_right_db
        );

        // 2. Right-only signal: [0.0, 0.25] (silence on L, ~ -12.04 dB on R)
        {
            let mut guard = shared_buf.lock().expect("lock mock buffer");
            for _ in 0..64 {
                guard.extend_from_slice(&[0.0_f32, 0.25_f32]);
            }
        }
        app.step_dsp_and_spectrum(&ctx);
        assert!(
            app.meter_left_db <= -100.0,
            "expected left meter <= -100.0 dB, got {}",
            app.meter_left_db
        );
        assert!(
            app.meter_right_db > -15.0,
            "expected right meter > -15.0 dB (~ -12 dB), got {}",
            app.meter_right_db
        );
        assert!(
            (app.meter_right_db - linear_to_db(0.25)).abs() < 1e-4,
            "expected right meter ~ -12.04 dB, got {}",
            app.meter_right_db
        );

        // 3. Stereo silence: [0.0, 0.0] -> both meters drop to <= -100.0 dB
        {
            let mut guard = shared_buf.lock().expect("lock mock buffer");
            for _ in 0..64 {
                guard.extend_from_slice(&[0.0_f32, 0.0_f32]);
            }
        }
        app.step_dsp_and_spectrum(&ctx);
        assert!(
            app.meter_left_db <= -100.0,
            "expected left meter <= -100.0 dB on silence, got {}",
            app.meter_left_db
        );
        assert!(
            app.meter_right_db <= -100.0,
            "expected right meter <= -100.0 dB on silence, got {}",
            app.meter_right_db
        );
    }

    #[test]
    fn undo_and_redo_restore_prior_eq_curves() {
        let temp_dir = TempDir::new().expect("tempdir");
        let mut app = make_test_app(&temp_dir, Language::En, false, "Ready");
        assert!(!app.history.can_undo());
        assert!(!app.history.can_redo());

        // Select Rock preset (records Flat on undo stack)
        app.select_preset("Rock");
        assert!(app.history.can_undo());
        let rock_gains = app.settings.eq.gains_db;
        assert!((rock_gains[0] - 4.0).abs() < 1e-4);

        // Apply Auto Headroom (records Rock on undo stack)
        app.apply_auto_headroom();
        let after_headroom_preamp = app.settings.eq.preamp_db;
        assert!((after_headroom_preamp - (-4.0)).abs() < 1e-4);

        // Undo -> back to Rock preamp (-3.5)
        app.undo_eq();
        assert!((app.settings.eq.preamp_db - (-3.5)).abs() < 1e-4);
        assert_eq!(app.equalizer.params().preamp_db, app.settings.eq.preamp_db);
        assert!(app.history.can_redo());

        // Undo again -> back to Flat (0.0)
        app.undo_eq();
        assert_eq!(app.settings.eq.gains_db, [0.0; BAND_COUNT]);
        assert!(!app.history.can_undo());

        // Redo -> back to Rock
        app.redo_eq();
        assert_eq!(app.settings.eq.gains_db, rock_gains);
        assert_eq!(app.equalizer.params().gains_db, rock_gains);
    }

    #[test]
    fn per_device_profile_pinning_auto_switches_preset_on_device_change() {
        let temp_dir = TempDir::new().expect("tempdir");
        let mut app = make_test_app(&temp_dir, Language::En, false, "Ready");

        let usb_id = "alsa_output.usb-dac.analog-stereo";
        app.select_preset("Jazz");
        app.pin_current_preset_to_device(usb_id);
        assert_eq!(app.settings.profile_for_device(usb_id), Some("Jazz"));

        // Switch preset manually to Rock on default device
        app.select_preset("Rock");
        assert_eq!(app.settings.active_preset, "Rock");

        // Switch output device to USB DAC -> should auto-switch to pinned "Jazz"
        app.select_device(Some(usb_id.to_string()));
        assert_eq!(app.settings.active_preset, "Jazz");
        assert!((app.settings.eq.gains_db[0] - 2.0).abs() < 1e-4);
        assert!(app.history.can_undo());

        // Unpin removes binding cleanly
        app.unpin_device_profile(usb_id);
        assert!(app.settings.profile_for_device(usb_id).is_none());
    }

    #[test]
    fn startup_persisted_backup_discovery_enables_restore_across_restarts() {
        let temp_dir = TempDir::new().expect("tempdir");
        let persisted = ConfigBackup::new(
            "PipeWire Filter-Chain",
            Vec::new(),
            "Previous session backup",
        );
        let mut app = make_test_app_with_backups(
            &temp_dir,
            Language::En,
            true,
            "Ready",
            vec![persisted.clone()],
        );

        assert_eq!(app.persisted_backups.len(), 1);
        assert_eq!(app.last_backup.as_ref().map(|b| &b.id), Some(&persisted.id));

        // Restoring from discovered backup works even before applying in this session
        app.restore_system_backup();
        assert!(!app.backend.status().applied);
        assert!(!app.status_is_error);

        // Refreshing backups after apply updates persisted_backups list
        app.trigger_apply_to_system();
        assert!(app.persisted_backups.len() >= 2);
    }

    #[test]
    fn autoeq_import_flow_updates_eq_parameters_and_equalizer() {
        let temp_dir = TempDir::new().expect("tempdir");
        let mut app = make_test_app(&temp_dir, Language::En, false, "Ready");

        app.import_preset_name = "HD 650 AutoEQ".to_string();
        app.import_text = "\
Preamp: -5.5 dB
Filter 1: ON LSC Fc 105 Hz Gain 5.5 dB Q 0.71
Filter 2: ON PK Fc 250 Hz Gain -2.0 dB Q 1.41
"
        .to_string();

        assert!(app.import_preset_from_text());
        assert_eq!(app.settings.active_preset, "HD 650 AutoEQ");
        assert!((app.settings.eq.preamp_db - (-5.5)).abs() < 1e-4);
        assert!((app.settings.eq.freqs_hz[0] - 105.0).abs() < 1e-3);
        assert!((app.settings.eq.gains_db[0] - 5.5).abs() < 1e-3);
        assert!((app.equalizer.params().gains_db[1] - (-2.0)).abs() < 1e-3);
        assert!(!app.settings.eq.band_enabled[2]);
        assert!(app.history.can_undo());
        assert!(app.preset_manager.find("HD 650 AutoEQ").is_some());

        // Export formats generate non-empty expected outputs
        app.export_format = ExportFormat::AutoEqTxt;
        assert!(app.build_export_text().contains("Preamp: -5.50 dB"));
        app.export_format = ExportFormat::Json;
        assert!(app.build_export_text().contains("\"HD 650 AutoEQ\""));
        app.export_format = ExportFormat::Toml;
        assert!(app.build_export_text().contains("gains_db ="));
    }

    #[test]
    fn stereo_balance_and_rms_metering_update_in_test_signal_and_live_monitor() {
        let temp_dir = TempDir::new().expect("tempdir");
        let ctx = egui::Context::default();

        // 1. DSP Test Signal with hard-left balance (-0.75) -> R is attenuated (~ -12 dB vs L), RMS < Peak
        let mut app = make_test_app(&temp_dir, Language::En, false, "Ready");
        app.settings.eq.set_balance(-0.75);
        app.sync_equalizer_from_settings();
        app.set_spectrum_source(SpectrumSource::DspTestSignal);
        app.settings.test_signal_kind = TestSignalKind::MultiTone;
        app.test_signal.set_kind(TestSignalKind::MultiTone);

        app.step_dsp_and_spectrum(&ctx);
        assert!(app.meter_left_db > -30.0);
        assert!(app.meter_rms_left_db > -40.0);
        assert!(app.meter_rms_left_db <= app.meter_left_db + 0.05);
        assert!(
            app.meter_left_db - app.meter_right_db > 10.0,
            "expected right channel attenuated by ~12 dB at balance -0.75, L={}, R={}",
            app.meter_left_db,
            app.meter_right_db
        );

        // 2. Live Monitor computes independent RMS alongside Peak
        let shared_buf = std::sync::Arc::new(std::sync::Mutex::new(Vec::<f32>::new()));
        app.monitor = Box::new(MockMonitorTap {
            buffer: std::sync::Arc::clone(&shared_buf),
            running: true,
        });
        app.settings.spectrum_source = SpectrumSource::LiveMonitor;
        {
            let mut guard = shared_buf.lock().expect("lock mock buffer");
            for n in 0..480 {
                let s = 0.5 * (std::f32::consts::TAU * 1000.0 * n as f32 / DSP_SAMPLE_RATE).sin();
                guard.extend_from_slice(&[s, s * 0.5]);
            }
        }
        app.step_dsp_and_spectrum(&ctx);
        let crest_l = app.meter_left_db - app.meter_rms_left_db;
        assert!(
            (crest_l - 3.01).abs() < 0.15,
            "expected ~3.01 dB sine crest factor in LiveMonitor, got {crest_l}"
        );
        assert!(
            (app.meter_rms_left_db - app.meter_rms_right_db - 6.02).abs() < 0.15,
            "expected ~6.02 dB L/R RMS separation in LiveMonitor"
        );
    }

    #[test]
    fn master_tone_strip_renders_without_clipping_across_all_themes_and_languages() {
        let temp_dir = TempDir::new().expect("tempdir");

        for app_theme in AppTheme::ALL {
            for mode in [EqViewMode::Parametric, EqViewMode::Graphic] {
                for lang in [Language::En, Language::Th] {
                    for (width, height) in [(1100.0, 680.0), (860.0, 560.0)] {
                        let mut app = make_test_app(&temp_dir, lang, false, "Ready");
                        app.settings.theme = app_theme;
                        app.settings.eq_view_mode = mode;
                        app.settings.eq.set_tone_bass(4.0);
                        app.settings.eq.set_tone_treble(-2.0);
                        app.settings.eq.set_tone_tilt(1.5);
                        app.sync_equalizer_from_settings();

                        let texts = app.texts();
                        let shapes = run_full_app_frame(&mut app, width, height);

                        let (tone_rect, tone_clip) =
                            find_text_rect_in_shapes(&shapes, texts.tone_label).unwrap_or_else(
                                || panic!("missing Tone badge for {app_theme:?} {mode:?} {lang:?} at {width}x{height}"),
                            );
                        let (bass_rect, bass_clip) =
                            find_text_rect_in_shapes(&shapes, texts.tone_bass).unwrap_or_else(
                                || panic!("missing Tone Bass for {app_theme:?} {mode:?} {lang:?} at {width}x{height}"),
                            );
                        let (treble_rect, treble_clip) =
                            find_text_rect_in_shapes(&shapes, texts.tone_treble).unwrap_or_else(
                                || panic!("missing Tone Treble for {app_theme:?} {mode:?} {lang:?} at {width}x{height}"),
                            );
                        let (tilt_rect, tilt_clip) =
                            find_text_rect_in_shapes(&shapes, texts.tone_tilt).unwrap_or_else(
                                || panic!("missing Tone Tilt for {app_theme:?} {mode:?} {lang:?} at {width}x{height}"),
                            );
                        let (lock_rect, lock_clip) =
                            find_text_rect_in_shapes(&shapes, texts.tone_lock).unwrap_or_else(
                                || panic!("missing Tone Lock for {app_theme:?} {mode:?} {lang:?} at {width}x{height}"),
                            );
                        let (reset_rect, reset_clip) =
                            find_text_rect_in_shapes(&shapes, texts.tone_reset).unwrap_or_else(
                                || panic!("missing Tone Reset for {app_theme:?} {mode:?} {lang:?} at {width}x{height}"),
                            );

                        for (name, rect, clip) in [
                            ("Tone", tone_rect, tone_clip),
                            ("Bass", bass_rect, bass_clip),
                            ("Treble", treble_rect, treble_clip),
                            ("Tilt", tilt_rect, tilt_clip),
                            ("Lock", lock_rect, lock_clip),
                            ("0 dB", reset_rect, reset_clip),
                        ] {
                            assert!(
                                rect.min.x >= 0.0
                                    && rect.max.x <= width
                                    && rect.min.y >= 0.0
                                    && rect.max.y <= height,
                                "{name} out of viewport for {app_theme:?} {mode:?} {lang:?} at {width}x{height}: rect={rect:?}"
                            );
                            assert!(
                                rect.min.x >= clip.min.x - 1.0
                                    && rect.max.x <= clip.max.x + 1.0
                                    && rect.min.y >= clip.min.y - 1.0
                                    && rect.max.y <= clip.max.y + 1.0,
                                "{name} clipped for {app_theme:?} {mode:?} {lang:?} at {width}x{height}: rect={rect:?}, clip={clip:?}"
                            );
                        }

                        // Strict left-to-right non-overlapping order across the single-row strip
                        assert!(
                            tone_rect.max.x < bass_rect.min.x
                                && bass_rect.max.x < treble_rect.min.x
                                && treble_rect.max.x < tilt_rect.min.x
                                && tilt_rect.max.x < lock_rect.min.x
                                && lock_rect.max.x < reset_rect.min.x,
                            "Master Tone strip controls overlapped for {app_theme:?} {mode:?} {lang:?} at {width}x{height}: tone={tone_rect:?}, bass={bass_rect:?}, treble={treble_rect:?}, tilt={tilt_rect:?}, lock={lock_rect:?}, reset={reset_rect:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn master_tone_preserves_10_bands_supports_undo_redo_and_lock_across_presets() {
        let temp_dir = TempDir::new().expect("tempdir");
        let mut app = make_test_app(&temp_dir, Language::En, false, "Ready");

        // Load Rock preset and capture its exact 10-band gains
        app.select_preset("Rock");
        let rock_gains = app.settings.eq.gains_db;
        assert_eq!(app.settings.active_preset, "Rock");

        // Adjust Master Tone -> 10 EQ bands & active_preset stay intact, equalizer updates
        app.set_master_tone(4.5, -1.5, 2.0);
        assert_eq!(app.settings.eq.gains_db, rock_gains);
        assert_eq!(app.settings.active_preset, "Rock");
        assert!((app.settings.eq.tone_bass_db - 4.5).abs() < 1e-5);
        assert!((app.settings.eq.tone_treble_db - (-1.5)).abs() < 1e-5);
        assert!((app.settings.eq.tone_tilt_db - 2.0).abs() < 1e-5);
        assert!((app.equalizer.params().tone_bass_db - 4.5).abs() < 1e-5);
        assert!((app.equalizer.params().tone_tilt_db - 2.0).abs() < 1e-5);

        // Undo restores tone back to 0.0 while keeping Rock's 10 bands; Redo restores tone
        app.undo_eq();
        assert_eq!(app.settings.eq.gains_db, rock_gains);
        assert!(!app.settings.eq.has_active_tone());
        app.redo_eq();
        assert_eq!(app.settings.eq.gains_db, rock_gains);
        assert!((app.settings.eq.tone_bass_db - 4.5).abs() < 1e-5);

        // With lock_master_tone = true, switching presets preserves Bass/Treble/Tilt
        app.settings.lock_master_tone = true;
        app.select_preset("Jazz");
        assert_eq!(app.settings.active_preset, "Jazz");
        assert!((app.settings.eq.gains_db[0] - 2.0).abs() < 1e-4);
        assert!((app.settings.eq.tone_bass_db - 4.5).abs() < 1e-5);
        assert!((app.settings.eq.tone_treble_db - (-1.5)).abs() < 1e-5);
        assert!((app.settings.eq.tone_tilt_db - 2.0).abs() < 1e-5);

        // Importing an AutoEQ preset also preserves Master Tone when locked
        app.import_preset_name = "Locked Tone Import".to_string();
        app.import_text = "Preamp: -3.0 dB\nFilter 1: ON PK Fc 250 Hz Gain 2.0 dB Q 1.4\n".into();
        assert!(app.import_preset_from_text());
        assert!((app.settings.eq.tone_bass_db - 4.5).abs() < 1e-5);
        assert!((app.settings.eq.tone_treble_db - (-1.5)).abs() < 1e-5);
        assert!((app.settings.eq.tone_tilt_db - 2.0).abs() < 1e-5);

        // Reset Master Tone zeroes only tone while leaving 10 EQ bands untouched
        let imported_gains = app.settings.eq.gains_db;
        app.reset_master_tone();
        assert!(!app.settings.eq.has_active_tone());
        assert_eq!(app.settings.eq.gains_db, imported_gains);
        assert_eq!(app.settings.active_preset, "Locked Tone Import");

        // With lock_master_tone = false, switching presets resets tone to preset's tone (0.0)
        app.set_master_tone(3.0, 2.0, -1.0);
        app.settings.lock_master_tone = false;
        app.select_preset("Classical");
        assert!(!app.settings.eq.has_active_tone());
    }

    #[test]
    fn all_spectrum_styles_and_tilts_render_cleanly_in_all_themes() {
        let temp_dir = TempDir::new().expect("tempdir");
        let step_ctx = egui::Context::default();

        for app_theme in AppTheme::ALL {
            for style in SpectrumStyle::ALL {
                for tilt in SpectrumTilt::ALL {
                    let mut app = make_test_app(&temp_dir, Language::En, false, "Ready");
                    app.settings.theme = app_theme;
                    app.settings.spectrum_source = SpectrumSource::DspTestSignal;
                    app.settings.spectrum_style = style;
                    app.settings.spectrum_tilt = tilt;
                    app.settings.spectrum_peak_hold = true;
                    app.settings.show_freq_zones = true;
                    app.settings.eq.set_band_gain(2, 4.5);
                    app.settings.eq.set_band_gain(7, -3.0);
                    app.sync_equalizer_from_settings();

                    // Pump test signal frames into the spectrum analyzer so all bands have live data
                    for _ in 0..4 {
                        app.step_dsp_and_spectrum(&step_ctx);
                    }

                    let shapes = run_full_app_frame(&mut app, 1100.0, 680.0);
                    assert!(
                        !shapes.is_empty(),
                        "expected rendered shapes for {app_theme:?} {style:?} {tilt:?}"
                    );
                    let texts = app.texts();
                    assert!(
                        find_text_rect_in_shapes(&shapes, texts.badge_test_signal).is_some(),
                        "expected test signal badge for {app_theme:?} {style:?} {tilt:?}"
                    );
                    assert!(
                        find_text_rect_in_shapes(&shapes, "MID").is_some(),
                        "expected frequency zone label MID for {app_theme:?} {style:?} {tilt:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn graph_header_stays_single_row_without_clipping_at_1100_and_860() {
        let temp_dir = TempDir::new().expect("tempdir");

        for applied in [false, true] {
            for lang in [Language::En, Language::Th] {
                for (width, height) in [(1100.0, 680.0), (860.0, 560.0)] {
                    let mut app = make_test_app(&temp_dir, lang, applied, "Ready");
                    app.settings.spectrum_source = SpectrumSource::DspTestSignal;
                    let texts = app.texts();
                    let shapes = run_full_app_frame(&mut app, width, height);

                    let items = [
                        ("Off", texts.spectrum_off),
                        ("Live", texts.spectrum_live_short),
                        ("Test", texts.spectrum_test_short),
                        ("Range", texts.graph_range_15),
                        ("Options", texts.graph_options_btn),
                        ("Limiter", texts.limiter_short),
                        ("Auto Headroom", texts.auto_headroom),
                    ];

                    let mut rects: Vec<(&str, Rect)> = Vec::with_capacity(items.len());
                    for (name, needle) in items {
                        let (rect, clip) =
                            find_text_rect_in_shapes(&shapes, needle).unwrap_or_else(|| {
                                panic!(
                                    "missing graph header '{name}' ({needle}) in applied={applied} {lang:?} at {width}x{height}"
                                )
                            });
                        assert!(
                            rect.min.x >= 0.0
                                && rect.max.x <= width
                                && rect.min.y >= 0.0
                                && rect.max.y <= height,
                            "graph header '{name}' out of viewport in applied={applied} {lang:?} at {width}x{height}: rect={rect:?}"
                        );
                        assert!(
                            rect.min.x >= clip.min.x - 1.0
                                && rect.max.x <= clip.max.x + 1.0
                                && rect.min.y >= clip.min.y - 1.0
                                && rect.max.y <= clip.max.y + 1.0,
                            "graph header '{name}' clipped in applied={applied} {lang:?} at {width}x{height}: rect={rect:?}, clip={clip:?}"
                        );
                        rects.push((name, rect));
                    }

                    // All controls must sit on the same single horizontal row (within 4px Y center)
                    let base_y = rects[0].1.center().y;
                    for (name, rect) in &rects {
                        assert!(
                            (rect.center().y - base_y).abs() <= 4.0,
                            "graph header wrapped vertically for '{name}' in applied={applied} {lang:?} at {width}x{height}: y={}, base_y={base_y}",
                            rect.center().y
                        );
                    }

                    // Strict left-to-right non-overlapping order across the single row
                    for pair in rects.windows(2) {
                        let (left_name, left_rect) = pair[0];
                        let (right_name, right_rect) = pair[1];
                        assert!(
                            left_rect.max.x < right_rect.min.x,
                            "graph header controls overlapped ({left_name} vs {right_name}) in applied={applied} {lang:?} at {width}x{height}: left={left_rect:?}, right={right_rect:?}"
                        );
                    }
                }
            }
        }
    }
}
