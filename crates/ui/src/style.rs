//! Look and theme.

use crate::*;

/// Outlook-like look: blue selection, small corners, roomy buttons, light grey surfaces.
pub(crate) fn apply_style(ctx: &egui::Context) {
    ctx.all_styles_mut(|style| {
        style.interaction.tooltip_delay = 0.1;
        style.visuals.selection.bg_fill = OUTLOOK_BLUE;
        style.visuals.selection.stroke.color = egui::Color32::WHITE;
        style.visuals.hyperlink_color = OUTLOOK_BLUE;
        style.spacing.button_padding = egui::vec2(10.0, 4.0);
        style.spacing.item_spacing = egui::vec2(8.0, 5.0);
        let corner = egui::CornerRadius::same(4);
        style.visuals.widgets.noninteractive.corner_radius = corner;
        style.visuals.widgets.inactive.corner_radius = corner;
        style.visuals.widgets.hovered.corner_radius = corner;
        style.visuals.widgets.active.corner_radius = corner;
    });
    ctx.style_mut_of(egui::Theme::Light, |style| {
        style.visuals.panel_fill = egui::Color32::from_rgb(250, 249, 248);
        style.visuals.faint_bg_color = egui::Color32::from_rgb(243, 242, 241);
    });
}

pub(crate) fn apply_theme(ctx: &egui::Context, theme: Theme) {
    apply_style(ctx);
    ctx.set_theme(match theme {
        Theme::System => egui::ThemePreference::System,
        Theme::Light => egui::ThemePreference::Light,
        Theme::Dark => egui::ThemePreference::Dark,
    });
}
