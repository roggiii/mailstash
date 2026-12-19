//! "Einstellungen → Agenten-Einstellungen": everything that connects an AI to the program.

use crate::connection::{BOX_HEIGHT, SIDE_ROOM, button};
use crate::*;

const WIDTH: f32 = 560.0;

impl MailstashApp {
    pub(crate) fn show_agent_settings(&mut self, ctx: &egui::Context, commands: &mut Vec<Command>) {
        if !self.agent_settings_open {
            return;
        }
        let mut close = false;
        // Laid out like the mailbox manager: title with "×", framed parts, the buttons at the bottom.
        let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(SIDE_ROOM);
        let window = egui::Modal::new(egui::Id::unique("agent_settings")).frame(frame);
        let modal = window.show(ctx, |ui| {
            let room = ui.ctx().content_rect().width() - 4.0 * f32::from(SIDE_ROOM);
            ui.set_width(WIDTH.min(room).max(0.0));
            ui.horizontal(|ui| {
                ui.heading("Agenten-Einstellungen");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = ui.button("×").clicked();
                });
            });
            ui.separator();
            ui.label("Eine KI auf diesem Rechner darf Mails lesen, zeigen und vorbereiten, aber keine Jobs ausführen.");
            ui.add_space(8.0);

            part(ui, "MCP-Server", |ui| {
                let mut on = self.state.mcp;
                if ui.checkbox(&mut on, "MCP-Server (KI-Zugriff)").changed() {
                    commands.push(Command::SetMcp(on));
                }
                match &self.mcp_server {
                    Some(server) => ui.weak(format!("Läuft auf Port {}.", server.port())),
                    None => ui.weak("Aus."),
                };
            });
            part(ui, "Claude-App", |ui| {
                ui.label("Claude startet Mailstash dann selbst. Die Claude-App danach ganz beenden und neu öffnen.");
                ui.horizontal(|ui| {
                    if button(ui, true, "Mit Claude-App verbinden").clicked() {
                        self.connect_claude_app();
                    }
                    if button(ui, true, "Verbindung entfernen").clicked() {
                        self.disconnect_claude_app();
                    }
                });
            });
            part(ui, "Claude Code", |ui| {
                ui.label("Befehl für das Terminal. Er enthält den Zugangsschlüssel.");
                let command = self.mcp_server.as_ref().map(McpServer::connect_command);
                if button(ui, command.is_some(), "Befehl kopieren")
                    .on_disabled_hover_text("Erst den MCP-Server einschalten")
                    .clicked()
                    && let Some(command) = command
                {
                    ui.ctx().copy_text(command);
                }
            });

            ui.separator();
            let right = egui::Layout::right_to_left(egui::Align::Center);
            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), BOX_HEIGHT), right, |ui| {
                close |= button(ui, true, "Schließen").clicked();
            });
        });
        // As in the mailbox manager, Esc closes and a click beside the window does not.
        let escaped = modal.should_close() && !modal.backdrop_response.clicked();
        if close || escaped {
            self.agent_settings_open = false;
        }
    }
}

/// One framed part of the window, over its whole width, with its name on top.
fn part(ui: &mut egui::Ui, name: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::group(ui.style()).inner_margin(12).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.strong(name);
        add(ui);
    });
    ui.add_space(8.0);
}
