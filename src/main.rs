// src/main.rs

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod diff;
mod session;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Copilot Session Monitor")
            .with_inner_size([1300.0, 840.0])
            .with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Copilot Session Monitor",
        options,
        Box::new(|cc| {
            // ── Korean / CJK font ──────────────────────────────────────────
            let mut fonts = egui::FontDefinitions::default();
            if let Some(data) = load_system_font() {
                fonts.font_data.insert("system_cjk".to_owned(), egui::FontData::from_owned(data));
                for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                    fonts.families.entry(family).or_default().push("system_cjk".to_owned());
                }
            }
            cc.egui_ctx.set_fonts(fonts);

            // ── Light / warm-white theme ───────────────────────────────────
            let mut vis = egui::Visuals::light();
            vis.panel_fill          = egui::Color32::from_rgb(246, 248, 250);
            vis.window_fill         = egui::Color32::WHITE;
            vis.faint_bg_color      = egui::Color32::from_rgb(241, 243, 245);
            vis.extreme_bg_color    = egui::Color32::WHITE;
            vis.window_stroke       = egui::Stroke::new(1.0, egui::Color32::from_rgb(208, 215, 222));
            cc.egui_ctx.set_visuals(vis);

            Ok(Box::new(app::App::new(cc)))
        }),
    )
}

fn load_system_font() -> Option<Vec<u8>> {
    #[cfg(target_os = "windows")]
    {
        for path in [
            r"C:\Windows\Fonts\malgun.ttf",
            r"C:\Windows\Fonts\gulim.ttc",
        ] {
            if let Ok(data) = std::fs::read(path) {
                return Some(data);
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        for path in [
            "/System/Library/Fonts/AppleSDGothicNeo.ttc",
            "/System/Library/Fonts/Supplemental/AppleGothic.ttf",
        ] {
            if let Ok(data) = std::fs::read(path) {
                return Some(data);
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        for path in [
            "/usr/share/fonts/truetype/nanum/NanumGothic.ttf",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        ] {
            if let Ok(data) = std::fs::read(path) {
                return Some(data);
            }
        }
    }
    None
}
