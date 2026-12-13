//! Font configuration with graceful Thai Unicode fallback across Linux and Windows.

use std::path::Path;
use std::sync::Arc;

use egui::{FontData, FontDefinitions, FontFamily};
use tracing::{debug, info};

const THAI_FONT_KEY: &str = "aura_thai_fallback";

const THAI_FONT_CANDIDATES: &[&str] = &[
    // Linux Thai system font locations
    "/usr/share/fonts/truetype/noto/NotoSansThai-Regular.ttf",
    "/usr/share/fonts/truetype/tlwg/Waree.ttf",
    "/usr/share/fonts/truetype/noto/NotoSansThaiUI-Regular.ttf",
    "/usr/share/fonts/truetype/tlwg/Loma.ttf",
    // Windows Thai system font locations
    r"C:\Windows\Fonts\LeelawUI.ttf",
    r"C:\Windows\Fonts\tahoma.ttf",
    r"C:\Windows\Fonts\seguisb.ttf",
];

/// Configures egui fonts with the first available system Thai TTF fallback.
/// Never fails or panics if no Thai system font is installed.
pub fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    if let Some((path, bytes)) = load_first_available_thai_font() {
        info!(font_path = path, "loaded Thai fallback font");
        fonts.font_data.insert(
            THAI_FONT_KEY.to_owned(),
            Arc::new(FontData::from_owned(bytes)),
        );

        if let Some(proportional) = fonts.families.get_mut(&FontFamily::Proportional) {
            proportional.push(THAI_FONT_KEY.to_owned());
        }
        if let Some(monospace) = fonts.families.get_mut(&FontFamily::Monospace) {
            monospace.push(THAI_FONT_KEY.to_owned());
        }
    } else {
        debug!("no system Thai fallback font found; using egui default fonts");
    }

    ctx.set_fonts(fonts);
}

fn load_first_available_thai_font() -> Option<(&'static str, Vec<u8>)> {
    for &candidate in THAI_FONT_CANDIDATES {
        let path = Path::new(candidate);
        if path.is_file()
            && let Ok(bytes) = std::fs::read(path)
            && !bytes.is_empty()
        {
            return Some((candidate, bytes));
        }
    }
    None
}
