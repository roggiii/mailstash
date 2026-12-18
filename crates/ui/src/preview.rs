//! The original mail and its PDF.

use crate::*;

/// How high the strip with the attachment names gets before it scrolls.
pub(crate) const ATTACHMENT_NAMES_HEIGHT: f32 = 52.0;

impl MailstashApp {
    /// The mail as it arrived: header, text and the PDF page, so it can be compared with what the
    /// program read out of it.
    pub(crate) fn show_original(&mut self, ui: &mut egui::Ui, mail: &Mail, height: f32) {
        ui.label(egui::RichText::new(&mail.subject).size(18.0).strong());
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(38.0, 38.0), egui::Sense::hover());
            ui.painter()
                .circle_filled(rect.center(), 19.0, avatar_color(&mail.from));
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                initials(&mail.from),
                egui::FontId::proportional(15.0),
                egui::Color32::WHITE,
            );
            ui.vertical(|ui| {
                ui.label(egui::RichText::new(sender_name(&mail.from)).strong());
                ui.weak(format!("{}  ·  {}", mail.from, long_date(&mail.date)));
            });
        });
        ui.separator();
        // The mail text and the attachment share what is left, with a divider the person can drag.
        // Only the mail text and the PDF page scroll: the attachment names and the page buttons stay.
        const DIVIDER: f32 = 10.0;
        const MIN_PART: f32 = 70.0;
        let avail = ui.available_height().min(height).max(160.0);
        let has_attachments = !mail.attachments.is_empty();
        let top = if has_attachments {
            ((avail - DIVIDER) * self.split).clamp(MIN_PART, (avail - DIVIDER - MIN_PART).max(MIN_PART))
        } else {
            avail
        };
        egui::ScrollArea::vertical()
            .id_salt("original")
            .max_height(top)
            .auto_shrink([false, false])
            .show(ui, |ui| self.show_mail_text(ui, mail));
        if !has_attachments {
            return;
        }
        let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), DIVIDER), egui::Sense::drag());
        let response = response.on_hover_cursor(egui::CursorIcon::ResizeVertical);
        if response.dragged() {
            self.split = ((top + response.drag_delta().y) / (avail - DIVIDER)).clamp(0.15, 0.85);
        }
        if response.drag_stopped() {
            self.save_layout();
        }
        let line = if response.dragged() || response.hovered() {
            OUTLOOK_BLUE
        } else {
            ui.visuals().widgets.noninteractive.bg_stroke.color
        };
        ui.painter()
            .hline(rect.x_range(), rect.center().y, egui::Stroke::new(1.0, line));
        // Three little dots in the middle show that it can be dragged.
        for dx in [-8.0, 0.0, 8.0] {
            ui.painter()
                .circle_filled(rect.center() + egui::vec2(dx, 0.0), 1.5, line);
        }
        let bottom = (avail - top - DIVIDER).max(MIN_PART);
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), bottom),
            egui::Layout::top_down(egui::Align::Min),
            |ui| self.show_attachment(ui, mail),
        );
    }

    /// The attachment half: its names, notes and page buttons stand still, only the page scrolls.
    /// The text of the mail: its HTML, drawn as a mail program does, or the plain text.
    fn show_mail_text(&mut self, ui: &mut egui::Ui, mail: &Mail) {
        let has_html = !mail.html.trim().is_empty();
        if has_html {
            let label = if self.html_as_text {
                "Als HTML anzeigen"
            } else {
                "Nur Text anzeigen"
            };
            if ui.small_button(label).clicked() {
                self.html_as_text = !self.html_as_text;
            }
        }
        if has_html && !self.html_as_text {
            let current = self.html_cache.as_ref().is_some_and(|(id, _)| *id == mail.id);
            if !current {
                self.html_cache = Some((mail.id.clone(), html_view::parse(&mail.html)));
            }
            if let Some((_, blocks)) = &self.html_cache
                && !blocks.is_empty()
            {
                html_view::show(ui, blocks);
                return;
            }
        }
        if mail.body.trim().is_empty() {
            ui.weak("(Mail ohne Text)");
        } else {
            ui.label(&mail.body);
        }
    }

    pub(crate) fn show_attachment(&mut self, ui: &mut egui::Ui, mail: &Mail) {
        // Many attachments scroll in a strip of their own (about two lines high), so that they cannot
        // push the page out of the half.
        egui::ScrollArea::vertical()
            .id_salt("attachment_names")
            .max_height(ATTACHMENT_NAMES_HEIGHT)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (i, a) in mail.attachments.iter().enumerate() {
                        if ui.selectable_label(self.pdf_attachment == i, &a.name).clicked() {
                            self.pdf_attachment = i;
                            self.pdf_page = 0;
                        }
                    }
                });
            });
        let Some(att) = mail.attachments.get(self.pdf_attachment) else {
            return;
        };
        if let Some(note) = &att.note {
            ui.colored_label(ui.visuals().warn_fg_color, note);
        }
        let Some(bytes) = &att.data else {
            if att.text.is_none() {
                ui.weak("Keine Vorschau für diesen Anhang.");
            }
            return;
        };
        let pages = pdf::page_count(bytes).max(1);
        self.pdf_page = self.pdf_page.min(pages - 1);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.pdf_page > 0, egui::Button::new("Seite zurück"))
                .clicked()
            {
                self.pdf_page -= 1;
            }
            ui.label(format!("Seite {} von {pages}", self.pdf_page + 1));
            if ui
                .add_enabled(self.pdf_page + 1 < pages, egui::Button::new("Seite weiter"))
                .clicked()
            {
                self.pdf_page += 1;
            }
            ui.separator();
            if ui.button("−").on_hover_text("Verkleinern (Strg + Mausrad)").clicked() {
                self.pdf_zoom /= 1.25;
            }
            ui.label(format!("{:.0} %", self.pdf_zoom * 100.0));
            if ui.button("+").on_hover_text("Vergrößern (Strg + Mausrad)").clicked() {
                self.pdf_zoom *= 1.25;
            }
            if ui.button("Anpassen").on_hover_text("Ganze Seitenbreite").clicked() {
                self.pdf_zoom = 1.0;
            }
            ui.separator();
            let hint = "Dieses PDF im PDF-Programm des Rechners öffnen";
            if pdf_button(ui, "Extern öffnen", hint).clicked()
                && let Err(problem) = self.open_pdf(mail, self.pdf_attachment)
            {
                self.fail(Level::Error, problem);
            }
        });
        self.pdf_zoom = self.pdf_zoom.clamp(0.5, 4.0);
        let page = self.pdf_page;
        let key = format!("{}|{}|{page}", mail.id, self.pdf_attachment);
        if self.pdf_text.as_ref().is_none_or(|(k, _)| *k != key) {
            self.pdf_text = Some((key.clone(), Arc::new(pdf::page_text(bytes, page))));
            self.pdf_selection = None;
        }
        let Some((_, text)) = self.pdf_text.clone() else {
            return;
        };
        if self.textures.len() > 24 {
            self.textures.clear();
        }
        // Drawn finer when zoomed in, so the letters stay sharp.
        let column = ui.available_width();
        let fine = column * self.pdf_zoom * ui.ctx().pixels_per_point() > 1100.0;
        let pixels = if fine { 2200.0 } else { 1100.0 };
        let ctx = ui.ctx().clone();
        let texture_key = format!("{key}|{pixels}");
        let texture = self
            .textures
            .entry(texture_key.clone())
            .or_insert_with(|| {
                pdf::render_page(bytes, page, pixels).map(|img| {
                    let image = egui::ColorImage::from_rgba_premultiplied([img.width, img.height], &img.rgba);
                    ctx.load_texture(texture_key, image, egui::TextureOptions::LINEAR)
                })
            })
            .clone();
        // Ctrl+C copies the selection, unless a text field is being typed in.
        let copy = !ui.ctx().egui_wants_keyboard_input()
            && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy)));
        if copy {
            self.copy_pdf_selection(ui.ctx());
        }
        // Only the page itself scrolls, in what is left below the buttons.
        egui::ScrollArea::both()
            .id_salt("attachment")
            .max_height(ui.available_height())
            .auto_shrink([false, false])
            .show(ui, |ui| match texture {
                Some(tex) => self.show_page(ui, &tex, &text, column),
                None => {
                    ui.weak("Die PDF konnte nicht dargestellt werden.");
                }
            });
    }

    /// The drawn page, on which text can be selected with the mouse.
    pub(crate) fn show_page(
        &mut self,
        ui: &mut egui::Ui,
        texture: &egui::TextureHandle,
        text: &pdf::PageText,
        column: f32,
    ) {
        let natural = texture.size_vec2();
        // A little less than the column, so fitting the width needs no sideways scroll bar.
        let width = (column - 12.0).min(natural.x) * self.pdf_zoom;
        let size = egui::vec2(width, width * natural.y / natural.x);
        let response = ui.add(
            egui::Image::from_texture((texture.id(), natural))
                .fit_to_exact_size(size)
                .sense(egui::Sense::click_and_drag())
                .alt_text("PDF-Seite"),
        );
        let rect = response.rect;
        if response.hovered() {
            let zoom = ui.input(|i| i.zoom_delta());
            self.pdf_zoom = (self.pdf_zoom * zoom).clamp(0.5, 4.0);
        }
        if text.glyphs.is_empty() {
            response.on_hover_text("Auf dieser Seite lässt sich kein Text markieren (z.B. ein Scan).");
            return;
        }
        let response = response.on_hover_cursor(egui::CursorIcon::Text);
        let under = |pos: egui::Pos2| {
            let part = (pos - rect.min) / rect.size();
            text.nearest(part.x, part.y)
        };
        if response.drag_started()
            && let Some(pos) = ui.input(|i| i.pointer.press_origin())
        {
            self.pdf_selection = under(pos).map(|i| (i, i));
        }
        if response.dragged()
            && let Some(end) = response.interact_pointer_pos().and_then(under)
            && let Some(selection) = &mut self.pdf_selection
        {
            selection.1 = end;
        }
        if response.double_clicked() {
            self.pdf_selection = response.interact_pointer_pos().and_then(under).map(|i| text.word_at(i));
        } else if response.clicked() {
            self.pdf_selection = None;
        }
        if let Some((a, b)) = self.pdf_selection {
            // One bar per line, over everything selected in it.
            let mut bars: Vec<(usize, egui::Rect)> = Vec::new();
            for g in text.glyphs.iter().take(a.max(b) + 1).skip(a.min(b)) {
                let at = |x: f32, y: f32| rect.min + egui::vec2(x, y) * rect.size();
                let part = egui::Rect::from_min_max(at(g.x0, g.y0), at(g.x1, g.y1));
                match bars.last_mut() {
                    Some((line, bar)) if *line == g.line => *bar = bar.union(part),
                    _ => bars.push((g.line, part)),
                }
            }
            for (_, bar) in bars {
                ui.painter().rect_filled(bar, 0.0, OUTLOOK_BLUE.gamma_multiply(0.3));
            }
        }
        response.context_menu(|ui| {
            if ui
                .add_enabled(self.pdf_selection.is_some(), egui::Button::new("Kopieren (Strg+C)"))
                .clicked()
            {
                self.copy_pdf_selection(ui.ctx());
                ui.close();
            }
        });
    }

    /// Puts the selected text of the page on the clipboard.
    pub(crate) fn copy_pdf_selection(&mut self, ctx: &egui::Context) {
        let (Some((a, b)), Some((_, text))) = (self.pdf_selection, &self.pdf_text) else {
            return;
        };
        let copied = text.text(a, b);
        if !copied.is_empty() {
            self.message = format!("Kopiert: {}", clip_chars(&copied.replace('\n', " "), 80));
            ctx.copy_text(copied);
        }
    }
}
