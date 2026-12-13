//! AuraEQ cross-platform desktop application entry point and CLI diagnostic tool.

use std::env;
use std::process::ExitCode;

use aura_audio_core::AudioBackend;
use aura_dsp::{BAND_FREQUENCIES, EqParameters, GraphicEqualizer, SpectrumAnalyzer};
use aura_gui::{AudioMonitorTap, AuraEqApp, default_native_options, i18n, theme};
use aura_presets::PresetManager;
use aura_settings::{Language, SettingsStore};
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(target_os = "linux")]
struct LinuxMonitorTap {
    inner: aura_backend_linux::LiveAudioMonitor,
}

#[cfg(target_os = "linux")]
impl LinuxMonitorTap {
    fn new() -> Self {
        Self {
            inner: aura_backend_linux::LiveAudioMonitor::new(),
        }
    }
}

#[cfg(target_os = "linux")]
impl AudioMonitorTap for LinuxMonitorTap {
    fn start(&mut self, device_id: Option<&str>) -> Result<(), String> {
        self.inner.start(device_id).map_err(|err| err.to_string())
    }

    fn stop(&mut self) {
        self.inner.stop();
    }

    fn drain_samples(&mut self, out: &mut Vec<f32>) {
        self.inner.drain_samples(out);
    }

    fn is_running(&self) -> bool {
        self.inner.is_running()
    }

    fn last_error(&self) -> Option<String> {
        self.inner.last_error()
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
struct UnsupportedPlatformBackend;

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
impl AudioBackend for UnsupportedPlatformBackend {
    fn name(&self) -> &str {
        "Unsupported Platform"
    }

    fn is_available(&self) -> bool {
        false
    }

    fn list_devices(
        &self,
    ) -> Result<Vec<aura_audio_core::AudioDevice>, aura_audio_core::AudioError> {
        Ok(Vec::new())
    }

    fn default_device(
        &self,
    ) -> Result<Option<aura_audio_core::AudioDevice>, aura_audio_core::AudioError> {
        Ok(None)
    }

    fn status(&self) -> aura_audio_core::BackendStatus {
        aura_audio_core::BackendStatus::unavailable(
            self.name(),
            "No native system-wide audio backend is available on this OS",
        )
    }

    fn preview_config(
        &self,
        _params: &EqParameters,
        _target_device_id: Option<&str>,
    ) -> Result<String, aura_audio_core::AudioError> {
        Ok("# No native audio backend available on this operating system.\n".to_string())
    }

    fn backup_system_config(
        &mut self,
    ) -> Result<aura_audio_core::ConfigBackup, aura_audio_core::AudioError> {
        Err(aura_audio_core::AudioError::BackendUnavailable(
            "unsupported operating system".to_string(),
        ))
    }

    fn apply_eq(
        &mut self,
        _params: &EqParameters,
        _target_device_id: Option<&str>,
    ) -> Result<aura_audio_core::ConfigBackup, aura_audio_core::AudioError> {
        Err(aura_audio_core::AudioError::BackendUnavailable(
            "unsupported operating system".to_string(),
        ))
    }

    fn restore_system_config(
        &mut self,
        _backup: &aura_audio_core::ConfigBackup,
    ) -> Result<(), aura_audio_core::AudioError> {
        Err(aura_audio_core::AudioError::BackendUnavailable(
            "unsupported operating system".to_string(),
        ))
    }

    fn bypass(&mut self, _bypassed: bool) -> Result<(), aura_audio_core::AudioError> {
        Err(aura_audio_core::AudioError::BackendUnavailable(
            "unsupported operating system".to_string(),
        ))
    }
}

fn create_platform_backend() -> Box<dyn AudioBackend> {
    #[cfg(target_os = "linux")]
    {
        Box::new(aura_backend_linux::PipeWireBackend::new())
    }
    #[cfg(target_os = "windows")]
    {
        Box::new(aura_backend_windows::EqualizerApoBackend::new())
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        Box::new(UnsupportedPlatformBackend)
    }
}

fn create_platform_monitor() -> Box<dyn AudioMonitorTap> {
    #[cfg(target_os = "linux")]
    {
        Box::new(LinuxMonitorTap::new())
    }
    #[cfg(not(target_os = "linux"))]
    {
        Box::new(aura_gui::NoopMonitorTap::default())
    }
}

fn init_logging() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}

fn print_help() {
    println!(
        "AuraEQ v{VERSION} — System-Wide 10-Band Audio Equalizer\n\n\
         USAGE:\n\
         \x20 auraeq [FLAG]\n\n\
         FLAGS:\n\
         \x20 -h, --help             Print help information\n\
         \x20 -V, --version          Print version information\n\
         \x20 --live                 Launch GUI and immediately connect live system audio EQ\n\
         \x20 --check-backend        Inspect native audio backend status & dry-run config preview\n\
         \x20 --list-devices         List discovered audio output devices (read-only)\n\
         \x20 --smoke-test           Run headless startup verification without opening a window"
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CliAction {
    LaunchGui { live: bool },
    Help,
    Version,
    CheckBackend,
    ListDevices,
    SmokeTest,
}

fn parse_cli_args(args: &[String]) -> Result<CliAction, String> {
    match args {
        [] => Ok(CliAction::LaunchGui { live: false }),
        [flag] => match flag.as_str() {
            "-h" | "--help" => Ok(CliAction::Help),
            "-V" | "--version" => Ok(CliAction::Version),
            "--live" => Ok(CliAction::LaunchGui { live: true }),
            "--check-backend" => Ok(CliAction::CheckBackend),
            "--list-devices" => Ok(CliAction::ListDevices),
            "--smoke-test" => Ok(CliAction::SmokeTest),
            unknown => Err(format!(
                "Unknown argument: {unknown}\nRun `auraeq --help` for usage."
            )),
        },
        [_, extra, ..] => Err(format!(
            "Unexpected argument: {extra}\nRun `auraeq --help` for usage."
        )),
    }
}

fn run_check_backend() -> ExitCode {
    let backend = create_platform_backend();
    let status = backend.status();
    println!("Backend:   {}", status.backend_name);
    println!("Available: {}", status.available);
    println!("Applied:   {}", status.applied);
    println!("Bypassed:  {}", status.bypassed);
    println!("Detail:    {}", status.detail);
    println!();

    match backend.preview_config(&EqParameters::flat(), None) {
        Ok(preview) => {
            println!("--- Dry-Run Flat EQ Config Preview ---");
            println!("{preview}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("Failed to generate config preview: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_list_devices() -> ExitCode {
    let backend = create_platform_backend();
    match backend.list_devices() {
        Ok(devices) => {
            println!("Audio Output Devices ({}):", backend.name());
            if devices.is_empty() {
                println!("  (no audio output devices discovered)");
            } else {
                for dev in devices {
                    let default_tag = if dev.is_default { " [Default]" } else { "" };
                    let virtual_tag = if dev.is_aura_virtual_sink {
                        " [AuraEQ Virtual — Excluded from Target]"
                    } else {
                        ""
                    };
                    println!(
                        "  - {}{}{} ({}, {} ch, {} Hz)",
                        dev.name, default_tag, virtual_tag, dev.id, dev.channels, dev.sample_rate
                    );
                }
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("Failed to list audio devices: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_smoke_test() -> ExitCode {
    let backend = create_platform_backend();
    let status = backend.status();

    let presets = PresetManager::new(PresetManager::default_dir());
    let all_presets = presets.all_presets();
    if all_presets.len() < 10 {
        eprintln!(
            "Smoke test failed: expected at least 10 built-in presets, found {}",
            all_presets.len()
        );
        return ExitCode::FAILURE;
    }

    let settings_store = SettingsStore::new(SettingsStore::default_path());
    let settings = settings_store.load();

    let mut eq = GraphicEqualizer::with_params(48_000.0, settings.eq.clone());
    let curve = eq.sample_frequency_curve(64, 20.0, 20_000.0);
    if curve.len() != 64 || !curve.iter().all(|(_, db)| db.is_finite()) {
        eprintln!("Smoke test failed: invalid frequency response curve");
        return ExitCode::FAILURE;
    }

    let mut stereo = [0.1_f32; 128];
    eq.process_interleaved_stereo(&mut stereo);
    if !stereo.iter().all(|s| s.is_finite()) {
        eprintln!("Smoke test failed: non-finite DSP output");
        return ExitCode::FAILURE;
    }

    let mut analyzer = SpectrumAnalyzer::new();
    analyzer.push_samples(&stereo[..64]);
    let bands = analyzer.compute_bands(48_000.0);
    if bands.is_empty() || !bands.iter().all(|db| db.is_finite()) {
        eprintln!("Smoke test failed: invalid FFT spectrum output");
        return ExitCode::FAILURE;
    }

    let en = i18n::texts(Language::En);
    let th = i18n::texts(Language::Th);
    if en.app_title.is_empty() || th.apply_to_system.is_empty() {
        eprintln!("Smoke test failed: missing localization strings");
        return ExitCode::FAILURE;
    }

    let _ = (theme::BG_MAIN, theme::PRIMARY, BAND_FREQUENCIES.len());

    if let Err(err) = backend.preview_config(&EqParameters::flat(), None) {
        eprintln!("Smoke test failed: backend preview_config error: {err}");
        return ExitCode::FAILURE;
    }

    println!(
        "AuraEQ v{VERSION} smoke test passed (backend='{}', available={}, presets={}).",
        status.backend_name,
        status.available,
        all_presets.len()
    );
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    init_logging();

    let args: Vec<String> = env::args().skip(1).collect();
    let connect_live_on_start = match parse_cli_args(&args) {
        Ok(CliAction::Help) => {
            print_help();
            return ExitCode::SUCCESS;
        }
        Ok(CliAction::Version) => {
            println!("auraeq {VERSION}");
            return ExitCode::SUCCESS;
        }
        Ok(CliAction::CheckBackend) => return run_check_backend(),
        Ok(CliAction::ListDevices) => return run_list_devices(),
        Ok(CliAction::SmokeTest) => return run_smoke_test(),
        Ok(CliAction::LaunchGui { live }) => live,
        Err(msg) => {
            eprintln!("{msg}");
            return ExitCode::FAILURE;
        }
    };

    let settings_store = SettingsStore::new(SettingsStore::default_path());
    let loaded_settings = settings_store.load();
    let preset_manager = PresetManager::new(PresetManager::default_dir());
    let backend = create_platform_backend();
    let monitor = create_platform_monitor();

    let native_options =
        default_native_options(loaded_settings.window_width, loaded_settings.window_height);

    info!(
        version = VERSION,
        backend = backend.name(),
        width = loaded_settings.window_width,
        height = loaded_settings.window_height,
        live = connect_live_on_start,
        "launching AuraEQ desktop interface"
    );

    let result = eframe::run_native(
        aura_gui::APP_TITLE,
        native_options,
        Box::new(move |cc| {
            let mut app = AuraEqApp::new(cc, backend, monitor, settings_store, preset_manager);
            if connect_live_on_start {
                info!("--live flag set; connecting AuraEQ to system audio backend on startup");
                app.trigger_apply_to_system();
            }
            Ok(Box::new(app))
        }),
    );

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            error!(error = %err, "AuraEQ GUI exited with error");
            eprintln!("Failed to launch AuraEQ GUI: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_args_default_never_enables_live_mode_and_parses_live_flag() {
        assert_eq!(
            parse_cli_args(&[]),
            Ok(CliAction::LaunchGui { live: false })
        );
        assert_eq!(
            parse_cli_args(&["--live".to_string()]),
            Ok(CliAction::LaunchGui { live: true })
        );
        assert_eq!(parse_cli_args(&["--help".to_string()]), Ok(CliAction::Help));
        assert!(parse_cli_args(&["--unknown".to_string()]).is_err());
        assert!(parse_cli_args(&["--live".to_string(), "--extra".to_string()]).is_err());
    }
}
