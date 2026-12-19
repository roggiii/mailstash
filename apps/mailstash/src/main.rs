// No console window next to the GUI in Windows release builds.
#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

use std::path::PathBuf;

mod mcp_bridge;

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

    // Log, tags, inventory and settings are files in the working directory. An installed program
    // keeps them in the user's data folder: its own folder may be read-only. A debug build stays
    // where it was started, so that a test run has its own files.
    if !cfg!(debug_assertions)
        && let Err(err) = enter_data_dir()
    {
        eprintln!("mailstash: the data folder cannot be used: {err}");
    }

    // `--mcp`: no window, a stdio door to the MCP server for clients that start servers as programs.
    if std::env::args().any(|arg| arg == "--mcp") {
        // A client starts the door in any folder. A debug build then uses the folder of
        // `scripts/start.ps1`, so that both see the same key and the same test files.
        if cfg!(debug_assertions)
            && let Err(err) = enter_test_dir()
        {
            eprintln!("mailstash: the test folder cannot be used: {err}");
        }
        mcp_bridge::run();
        return Ok(());
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Mailstash")
        .with_inner_size([1400.0, 860.0])
        // The program draws its own title bar (with the link to GitHub): `show_title_bar`.
        .with_decorations(false)
        // Small enough to fill half a screen, also with Windows scaling.
        .with_min_inner_size([640.0, 500.0]);
    // The window and taskbar icon; without it Windows shows the generic placeholder.
    match eframe::icon_data::from_png_bytes(APP_ICON_PNG) {
        Ok(icon) => viewport = viewport.with_icon(icon),
        Err(err) => eprintln!("mailstash: the window icon could not be read: {err}"),
    }
    // Invented mails instead of the mailbox, also in an installed program.
    let simulate = std::env::args().any(|arg| arg == "--simulate_mails");
    // Started by `--mcp`: the MCP server is on, whatever the setting said.
    let mcp_on = std::env::args().any(|arg| arg == "--mcp-on");

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "Mailstash",
        options,
        Box::new(move |cc| {
            let mut app = mailstash_ui::MailstashApp::new(cc);
            if mcp_on {
                app.state.mcp = true;
            }
            if simulate {
                app.simulate_mails();
            }
            Ok(Box::new(app))
        }),
    )
}

/// `%APPDATA%\Mailstash` on Windows, the matching place elsewhere.
fn data_dir() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let base = if cfg!(target_os = "windows") {
        var("APPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|home| home.join(".local/share")))
    };
    base.map(|base| base.join("Mailstash"))
}

fn enter_data_dir() -> std::io::Result<()> {
    let dir = data_dir().ok_or(std::io::ErrorKind::NotFound)?;
    std::fs::create_dir_all(&dir)?;
    std::env::set_current_dir(dir)
}

/// `target/testlauf`, next to the folder of a debug build's program.
fn enter_test_dir() -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let target = exe
        .parent()
        .and_then(|dir| dir.parent())
        .ok_or(std::io::ErrorKind::NotFound)?;
    let dir = target.join("testlauf");
    std::fs::create_dir_all(&dir)?;
    std::env::set_current_dir(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_data_folder_is_the_programs_own() {
        let dir = data_dir().expect("a user has a data folder");
        assert!(dir.is_absolute() && dir.ends_with("Mailstash"));
    }

    #[test]
    fn the_bundled_icon_decodes_as_a_window_icon() {
        let icon = eframe::icon_data::from_png_bytes(APP_ICON_PNG).expect("the bundled PNG decodes");
        assert!(icon.width > 0 && icon.height > 0);
        assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);
    }
}
