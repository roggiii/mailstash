// No console window next to the GUI in Windows release builds.
#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

/// The same PNG the installers use (`Packager.toml`), so the window matches the installed app.
const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/icon.png");

fn main() -> eframe::Result {
    if std::env::args().any(|arg| arg == "--version") {
        println!("mailstash {}", mailstash_core::version());
        return Ok(());
    }

    // A previous update leaves the replaced program behind (Windows cannot delete it while running).
    if let Ok(exe) = std::env::current_exe() {
        mailstash_update::apply::clean_up_after_update(&exe);
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Mailstash")
        .with_inner_size([1400.0, 860.0])
        // Small enough to fill half a screen, also with Windows scaling.
        .with_min_inner_size([640.0, 500.0]);
    // The window and taskbar icon; without it Windows shows the generic placeholder.
    match eframe::icon_data::from_png_bytes(APP_ICON_PNG) {
        Ok(icon) => viewport = viewport.with_icon(icon),
        Err(err) => eprintln!("mailstash: the window icon could not be read: {err}"),
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "Mailstash",
        options,
        Box::new(|cc| Ok(Box::new(mailstash_ui::MailstashApp::new(cc)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_icon_decodes_as_a_window_icon() {
        let icon = eframe::icon_data::from_png_bytes(APP_ICON_PNG).expect("the bundled PNG decodes");
        assert!(icon.width > 0 && icon.height > 0);
        assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);
    }
}
