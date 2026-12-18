//! Small drawn things: ribbon buttons, icons and signs.

use crate::*;

/// A small drawn keyboard (the font has no such sign).
pub(crate) fn keyboard_sign(ui: &mut egui::Ui) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(20.0, 13.0), egui::Sense::hover());
    let color = ui.visuals().weak_text_color();
    let stroke = egui::Stroke::new(1.0, color);
    ui.painter().rect_stroke(rect, 2.0, stroke, egui::StrokeKind::Inside);
    for x in [4.0, 8.0, 12.0, 16.0] {
        let key = rect.min + egui::vec2(x, 4.0);
        ui.painter().circle_filled(key, 1.0, color);
    }
    let space = rect.min.y + 9.0;
    ui.painter().hline(rect.min.x + 6.0..=rect.min.x + 14.0, space, stroke);
    response
}

/// A small button that looks like a PDF file: a sheet with a folded corner and a red band.
pub(crate) fn pdf_button(ui: &mut egui::Ui, label: &str, hint: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(24.0, 22.0), egui::Sense::click());
    let visuals = ui.style().interact(&response);
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, 3.0, visuals.weak_bg_fill);
    }
    let sheet = egui::Rect::from_center_size(rect.center(), egui::vec2(15.0, 19.0));
    let stroke = egui::Stroke::new(1.2, visuals.text_color());
    let fold = 5.0;
    let outline = vec![
        sheet.left_top(),
        sheet.right_top() - egui::vec2(fold, 0.0),
        sheet.right_top() + egui::vec2(0.0, fold),
        sheet.right_bottom(),
        sheet.left_bottom(),
    ];
    ui.painter().add(egui::Shape::closed_line(outline, stroke));
    let band = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 1.0, sheet.center().y - 0.5),
        egui::pos2(sheet.right() - 2.0, sheet.bottom() - 2.0),
    );
    ui.painter()
        .rect_filled(band, 1.0, egui::Color32::from_rgb(200, 40, 40));
    ui.painter().text(
        band.center(),
        egui::Align2::CENTER_CENTER,
        "PDF",
        egui::FontId::proportional(7.5),
        egui::Color32::WHITE,
    );
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    response.on_hover_text(hint)
}

/// A large ribbon button: a drawn icon above its name.
pub(crate) fn ribbon_button(
    ui: &mut egui::Ui,
    label: &str,
    hint: &str,
    icon: fn(&egui::Painter, egui::Rect),
) -> egui::Response {
    let width = text_width(ui, std::iter::once(label), 64.0, 200.0);
    ribbon_button_wide(ui, width, label, hint, icon)
}

/// A ribbon button of a given width; a label that does not fit is cut off with "…".
pub(crate) fn ribbon_button_wide(
    ui: &mut egui::Ui,
    width: f32,
    label: &str,
    hint: &str,
    icon: fn(&egui::Painter, egui::Rect),
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 54.0), egui::Sense::click());
    let visuals = ui.style().interact(&response);
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, 4.0, visuals.weak_bg_fill);
    }
    let middle = egui::pos2(rect.center().x, rect.top() + 18.0);
    icon(
        ui.painter(),
        egui::Rect::from_center_size(middle, egui::vec2(28.0, 22.0)),
    );
    let color = visuals.text_color();
    let font = egui::FontId::proportional(13.0);
    let mut text = egui::text::LayoutJob::simple_singleline(label.to_string(), font, color);
    text.wrap = egui::text::TextWrapping::truncate_at_width(width - 8.0);
    let text = ui.painter().layout_job(text);
    let at = egui::pos2(rect.center().x, rect.bottom() - 11.0) - text.size() / 2.0;
    ui.painter().galley(at, text, color);
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    response.on_hover_text(hint).on_disabled_hover_text(hint)
}

/// The narrow button beside a ribbon button that drops its menu.
pub(crate) fn drop_button(ui: &mut egui::Ui, name: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(16.0, 54.0), egui::Sense::click());
    let visuals = ui.style().interact(&response);
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, 4.0, visuals.weak_bg_fill);
    }
    let middle = egui::pos2(rect.center().x, rect.top() + 18.0);
    let points = [(-4.0, -2.0), (4.0, -2.0), (0.0, 3.0)].map(|(x, y)| middle + egui::vec2(x, y));
    let arrow = egui::Shape::convex_polygon(points.to_vec(), visuals.text_color(), egui::Stroke::NONE);
    ui.painter().add(arrow);
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name));
    response.on_hover_text(name)
}

/// Two mail servers one above the other, each with its light.
pub(crate) fn mailboxes_icon(painter: &egui::Painter, area: egui::Rect) {
    let line = egui::Stroke::new(1.8, OUTLOOK_BLUE);
    for y in [-5.5, 5.5] {
        let middle = area.center() + egui::vec2(0.0, y);
        let body = egui::Rect::from_center_size(middle, egui::vec2(22.0, 8.0));
        painter.rect_stroke(body, 2.0, line, egui::StrokeKind::Middle);
        painter.circle_filled(middle + egui::vec2(6.0, 0.0), 1.6, OUTLOOK_BLUE);
    }
}

/// An arrow bending back to the left.
pub(crate) fn undo_icon(painter: &egui::Painter, area: egui::Rect) {
    bent_arrow(painter, area, false);
}

/// The same arrow, mirrored.
pub(crate) fn redo_icon(painter: &egui::Painter, area: egui::Rect) {
    bent_arrow(painter, area, true);
}

pub(crate) fn bent_arrow(painter: &egui::Painter, area: egui::Rect, mirrored: bool) {
    let line = egui::Stroke::new(1.8, OUTLOOK_BLUE);
    let side = if mirrored { -1.0 } else { 1.0 };
    let at = |x: f32, y: f32| area.center() + egui::vec2(side * x, y);
    let mut path = vec![at(-9.0, -3.0), at(2.0, -3.0)];
    // A half circle down to the tail.
    path.extend((1..=8).map(|i| {
        let turn = i as f32 / 8.0 * std::f32::consts::PI;
        at(2.0 + 6.0 * turn.sin(), 3.0 - 6.0 * turn.cos())
    }));
    path.push(at(-3.0, 9.0));
    painter.add(egui::Shape::line(path, line));
    for y in [-8.0, 2.0] {
        painter.line_segment([at(-9.0, -3.0), at(-4.0, y)], line);
    }
}

/// A "play" triangle.
pub(crate) fn run_icon(painter: &egui::Painter, area: egui::Rect) {
    let (middle, size) = (area.center(), area.height() / 2.0);
    let points = vec![
        middle + egui::vec2(-size * 0.7, -size),
        middle + egui::vec2(size, 0.0),
        middle + egui::vec2(-size * 0.7, size),
    ];
    painter.add(egui::Shape::convex_polygon(points, OUTLOOK_BLUE, egui::Stroke::NONE));
}

/// Two arrows going round in a circle.
pub(crate) fn sync_icon(painter: &egui::Painter, area: egui::Rect) {
    let line = egui::Stroke::new(1.8, OUTLOOK_BLUE);
    let (middle, radius) = (area.center(), area.height() / 2.0 - 1.0);
    for start in [0.0, std::f32::consts::PI] {
        let at = |turn: f32| middle + radius * egui::vec2((start + turn).cos(), (start + turn).sin());
        let arc: Vec<egui::Pos2> = (0..=12).map(|i| at(0.3 + i as f32 * 0.2)).collect();
        painter.add(egui::Shape::line(arc, line));
        // The arrow head at the end of the arc, pointing the way it turns.
        let turn = start + 2.7;
        let tip = at(2.7);
        let along = egui::vec2(-turn.sin(), turn.cos());
        let out = egui::vec2(turn.cos(), turn.sin());
        for side in [out, -out] {
            painter.line_segment([tip + along * 1.5, tip - along * 3.0 + side * 3.5], line);
        }
    }
}

/// A branch of three dots: the sign of a repository.
pub(crate) fn repository_icon(painter: &egui::Painter, area: egui::Rect, color: egui::Color32) {
    let line = egui::Stroke::new(1.4, color);
    let at = |x: f32, y: f32| egui::pos2(area.left() + area.width() * x, area.top() + area.height() * y);
    let (top, bottom, side) = (at(0.25, 0.14), at(0.25, 0.86), at(0.75, 0.3));
    let fork = at(0.25, 0.62);
    painter.line_segment([top, bottom], line);
    painter.line_segment([side, at(0.75, 0.42)], line);
    painter.line_segment([at(0.75, 0.42), fork], line);
    for dot in [top, bottom, side] {
        painter.circle_filled(dot, 2.2, color);
    }
}

/// The width a text field needs for the longest of `texts`, between `min` and `max`.
pub(crate) fn text_width<'a>(ui: &egui::Ui, texts: impl Iterator<Item = &'a str>, min: f32, max: f32) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let widest = texts
        .map(|t| {
            ui.painter()
                .layout_no_wrap(t.to_string(), font.clone(), egui::Color32::WHITE)
                .size()
                .x
        })
        .fold(0.0, f32::max);
    (widest + 24.0).clamp(min, max)
}

pub(crate) fn show_or_dash(text: &str) -> String {
    if text.trim().is_empty() {
        "-".into()
    } else {
        text.to_string()
    }
}
