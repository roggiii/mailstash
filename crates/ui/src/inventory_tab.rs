//! The inventory: the positions beside a mail and the list of all of them.

use crate::*;

/// Whether the open mail is on the inventory list yet, and which action puts it there.
#[derive(Clone, Copy)]
pub(crate) struct ListState<'a> {
    pub(crate) listed: bool,
    pub(crate) action: Option<&'a str>,
}

/// The rows the inventory list has for the open mail, with the five fields that are kept. Only
/// rows that are on the list can be struck through.
pub(crate) fn show_inventory_rows(ui: &mut egui::Ui, items: &[InventoryItem], listed: bool) -> Option<usize> {
    let mut clicked = None;
    // The dealer stands once above the positions; a position only names its dealer if it differs.
    let dealer = items.first().map(|i| i.supplier.clone()).unwrap_or_default();
    ui.label(
        egui::RichText::new(format!("Händler: {}", show_or_dash(&dealer)))
            .size(16.0)
            .strong(),
    );
    let struck = items.iter().filter(|i| i.skipped).count();
    ui.label(if struck == 0 {
        format!("{} Position(en)", items.len())
    } else {
        format!("{} Position(en), davon {struck} gestrichen", items.len())
    });
    for (n, item) in items.iter().enumerate() {
        let frame = egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            // A struck-through position is shown greyed out; the red cross is painted over it below.
            ui.add_enabled_ui(!item.skipped, |ui| {
                // Text fields sit under their heading and wrap at the width of the card. In a grid
                // the second column would grow with the text and a long description would be cut off.
                let other_dealer = item.supplier != dealer;
                for (heading, value) in [
                    ("Händler", &item.supplier),
                    ("Händlernummer", &item.article),
                    ("Beschreibung", &item.description),
                ] {
                    if heading == "Händler" && !other_dealer {
                        continue;
                    }
                    ui.weak(heading);
                    ui.add(egui::Label::new(show_or_dash(value)).wrap().selectable(false));
                }
                egui::Grid::new(("inventory_row", n)).num_columns(2).show(ui, |ui| {
                    ui.weak("Anzahl");
                    ui.label(item.quantity.to_string());
                    ui.end_row();
                    ui.weak("Netto Einzel");
                    ui.label(format!("{} €", format_cents(item.net_unit_cents)));
                    ui.end_row();
                });
                if item.net_total_cents == 0 && !item.skipped {
                    ui.colored_label(
                        ORANGE,
                        "Netto 0,00: nichts gelesen, bitte im Inventar von Hand ausfüllen",
                    );
                }
            });
            if item.skipped {
                ui.colored_label(
                    egui::Color32::from_rgb(200, 40, 40),
                    "Gestrichen: kommt nicht ins Inventar",
                );
            }
        });
        let rect = frame.response.rect;
        if !listed {
            // A preview: nothing to strike yet.
            continue;
        }
        let response = ui
            .interact(rect, egui::Id::unique(("inventory_card", n)), egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(if item.skipped {
                "Gestrichen: Diese Position kommt nicht ins Inventar.\nEin Klick nimmt die Streichung zurück."
            } else {
                "So kommt die Position ins Inventar.\nEin Klick streicht sie, ein zweiter nimmt die Streichung zurück."
            });
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                true,
                if item.skipped {
                    format!("Streichung aufheben: {}", item.description)
                } else {
                    format!("Position streichen: {}", item.description)
                },
            )
        });
        if item.skipped {
            // The red cross over the whole card.
            let red = egui::Stroke::new(2.5, egui::Color32::from_rgb(200, 40, 40));
            let cross = rect.shrink(4.0);
            ui.painter().line_segment([cross.left_top(), cross.right_bottom()], red);
            ui.painter().line_segment([cross.right_top(), cross.left_bottom()], red);
        } else if response.hovered() {
            ui.painter().rect_stroke(
                rect,
                4.0,
                egui::Stroke::new(1.5, egui::Color32::from_rgb(200, 40, 40).gamma_multiply(0.6)),
                egui::StrokeKind::Inside,
            );
        }
        if response.clicked() {
            clicked = Some(n);
        }
    }
    clicked
}

/// The fields of the form for a position the person adds by hand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ItemForm {
    open: bool,
    article: String,
    description: String,
    quantity: String,
    price: String,
}

impl Default for ItemForm {
    fn default() -> Self {
        Self {
            open: false,
            article: String::new(),
            description: String::new(),
            quantity: "1".into(),
            price: String::new(),
        }
    }
}

impl ItemForm {
    /// The position as an action, or why it cannot be made yet.
    fn action(&self) -> Result<Action, &'static str> {
        if self.description.trim().is_empty() {
            return Err("Beschreibung fehlt");
        }
        let quantity = self.quantity.trim().parse::<i64>().ok().filter(|q| *q >= 1);
        let quantity = quantity.ok_or("Anzahl muss eine ganze Zahl ab 1 sein")?;
        let price = parse_amount_cents(&self.price.replace(' ', "")).filter(|c| *c >= 0);
        let net_unit_cents = price.ok_or("Netto Einzel fehlt oder ist keine Zahl (z. B. 12,50)")?;
        Ok(Action::AddItem {
            article: self.article.clone(),
            description: self.description.clone(),
            quantity,
            net_unit_cents,
        })
    }
}

/// What the person did in the inventory column of the mailbox view.
#[derive(Default)]
pub(crate) struct AnalysisClick {
    /// The position whose card was clicked: struck through, or taken back.
    pub(crate) strike: Option<usize>,
    /// A position to add, from the form.
    pub(crate) add: Option<Action>,
}

/// The form below the cards: a button opens it, "Hinzufügen" hands the position back.
fn show_item_form(ui: &mut egui::Ui, form: &mut ItemForm) -> Option<Action> {
    let mut added = None;
    if !form.open {
        if ui.button("+ Position hinzufügen").clicked() {
            form.open = true;
        }
        return None;
    }
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(egui::RichText::new("Position hinzufügen").strong());
        // Each field is named by the label above or beside it, for screen readers too.
        let name = ui.weak("Beschreibung");
        ui.add(
            egui::TextEdit::singleline(&mut form.description)
                .desired_width(f32::INFINITY)
                .hint_text("z. B. Versandkosten"),
        )
        .labelled_by(name.id);
        let name = ui.weak("Händlernummer (optional)");
        ui.add(egui::TextEdit::singleline(&mut form.article).desired_width(f32::INFINITY))
            .labelled_by(name.id);
        egui::Grid::new("item_form").num_columns(2).show(ui, |ui| {
            let name = ui.weak("Anzahl");
            ui.add(egui::TextEdit::singleline(&mut form.quantity).desired_width(70.0))
                .labelled_by(name.id);
            ui.end_row();
            let name = ui.weak("Netto Einzel (€)");
            ui.add(egui::TextEdit::singleline(&mut form.price).desired_width(70.0))
                .labelled_by(name.id);
            ui.end_row();
        });
        let action = form.action();
        ui.horizontal(|ui| {
            let ready = action.is_ok();
            let add = ui.add_enabled(ready, egui::Button::new("Hinzufügen"));
            let add = match &action {
                Err(why) => add.on_disabled_hover_text(*why),
                Ok(_) => add,
            };
            if add.clicked() {
                added = action.ok();
            }
            if ui.button("Abbrechen").clicked() {
                *form = ItemForm::default();
            }
        });
    });
    if added.is_some() {
        *form = ItemForm::default();
    }
    added
}

impl MailstashApp {
    /// What the program read from the mail and what went onto the inventory list for it.
    pub(crate) fn show_analysis(
        ui: &mut egui::Ui,
        mail: &Mail,
        rows: &[InventoryItem],
        list: ListState<'_>,
        form: &mut ItemForm,
        height: f32,
    ) -> AnalysisClick {
        let mut click = AnalysisClick::default();
        ui.label(egui::RichText::new("Positionen fürs Inventar").size(18.0).strong());
        if !list.listed {
            ui.weak(match list.action {
                Some(name) => format!(
                    "Noch nicht im Inventar: so würde die Mail übernommen. Mit der Aktion \"{name}\" \
                     (oder der Taste I) in der Mail-Liste wird dieser Bereich aktiv und die Positionen \
                     kommen ins Inventar."
                ),
                None => "Keine Aktion nimmt Mails ins Inventar auf (Reiter Aktionen).".into(),
            });
        }
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("analysis")
            .max_height(height)
            .show(ui, |ui| {
                // Before the mail is on the list the positions are only shown, greyed out: nothing
                // in here can be used yet.
                ui.add_enabled_ui(list.listed, |ui| {
                    click.strike = show_inventory_rows(ui, rows, list.listed);
                    click.add = show_item_form(ui, form);
                });
                ui.separator();
                // What was read from the attachments is shown once the mail is on the list.
                for a in mail.attachments.iter().filter(|_| list.listed) {
                    if let Some(text) = &a.text {
                        // A heading does not wrap, so the long file name stands in a line of its own.
                        ui.add(egui::Label::new(egui::RichText::new(&a.name).weak()).truncate());
                        egui::CollapsingHeader::new("Gelesener Text")
                            .id_salt(("text", &a.name))
                            .show(ui, |ui| {
                                ui.label(egui::RichText::new(text).monospace());
                            });
                    }
                }
            });
        click
    }

    /// The inventory list: dealer, dealer's article number, quantity, description and net price.
    /// Every cell can be corrected, and rows that do not belong (shipping) can be removed.
    pub(crate) fn show_inventory(&mut self, ui: &mut egui::Ui) {
        // The rows of one invoice (one mail) belong together: they are shown as a group, in the order
        // the invoices were put on the list.
        let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
        for (i, item) in self.session.inventory.items.iter().enumerate() {
            // A struck-through position is not on the list.
            if item.skipped {
                continue;
            }
            match groups.iter_mut().find(|g| g.0 == item.mail_id) {
                Some(group) => group.1.push(i),
                None => groups.push((item.mail_id.clone(), vec![i])),
            }
        }
        // Above the list, so that a long list does not push the buttons out of the window.
        ui.horizontal(|ui| {
            ui.label(format!(
                "{} Position(en) aus {} Rechnung(en)",
                self.session.inventory.listed().count(),
                groups.len()
            ));
            ui.add_space(12.0);
            self.show_save_button(ui);
        });
        let mut remove = None;
        let before = self.session.inventory.items.clone();
        // A column is as wide as its longest entry: a grid cell gets at most the width its column
        // had before, so a text field would stay as narrow as the heading above it.
        let items = &self.session.inventory.items;
        let supplier_w = text_width(
            ui,
            items.iter().map(|i| i.supplier.as_str()).chain(["Händler"]),
            90.0,
            360.0,
        );
        let article_w = text_width(
            ui,
            items.iter().map(|i| i.article.as_str()).chain(["Händlernummer"]),
            110.0,
            220.0,
        );
        let description_w = text_width(
            ui,
            items.iter().map(|i| i.description.as_str()).chain(["Beschreibung"]),
            200.0,
            DESCRIPTION_MAX_WIDTH,
        );
        let row_h = ui.spacing().interact_size.y;
        egui::ScrollArea::both().show(ui, |ui| {
            for (_, indices) in &groups {
                let first = &self.session.inventory.items[indices[0]];
                let number = if first.invoice_number.is_empty() {
                    "ohne Rechnungsnummer"
                } else {
                    first.invoice_number.as_str()
                };
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.strong(format!("{} · Rechnung {number}", show_or_dash(&first.supplier)));
                    if !first.date.is_empty() {
                        ui.weak(long_date(&first.date));
                    }
                    ui.weak(format!("{} Position(en)", indices.len()));
                });
                // No grid here: a grid fixes the height of a row from the frame before, so a
                // description that wraps onto more lines reached into the next row. Every row is a
                // line of its own, as high as its tallest field.
                let widths = [supplier_w, article_w, 64.0, description_w, 80.0];
                let heads: Vec<egui::Id> = ui
                    .horizontal(|ui| {
                        ["Händler", "Händlernummer", "Anzahl", "Beschreibung", "Netto Einzel"]
                            .iter()
                            .zip(widths)
                            .map(|(h, w)| {
                                ui.add_sized([w, row_h], egui::Label::new(egui::RichText::new(*h).strong()))
                                    .id
                            })
                            .collect()
                    })
                    .inner;
                for (n, &row) in indices.iter().enumerate() {
                    let item = &mut self.session.inventory.items[row];
                    let stripe = if n % 2 == 0 {
                        ui.visuals().faint_bg_color
                    } else {
                        egui::Color32::TRANSPARENT
                    };
                    egui::Frame::NONE
                        .fill(stripe)
                        .inner_margin(egui::Margin::symmetric(0, 3))
                        .show(ui, |ui| {
                            ui.horizontal_top(|ui| {
                                ui.add_sized(
                                    [supplier_w, row_h],
                                    egui::TextEdit::singleline(&mut item.supplier).desired_width(supplier_w),
                                )
                                .labelled_by(heads[0]);
                                ui.add_sized(
                                    [article_w, row_h],
                                    egui::TextEdit::singleline(&mut item.article).desired_width(article_w),
                                )
                                .labelled_by(heads[1]);
                                // Typed only: a number that follows the mouse is changed too easily.
                                let mut changed = false;
                                let mut quantity = self
                                    .quantity_buffers
                                    .get(&row)
                                    .cloned()
                                    .unwrap_or_else(|| item.quantity.to_string());
                                let response = ui
                                    .add_sized(
                                        [widths[2], row_h],
                                        egui::TextEdit::singleline(&mut quantity)
                                            .desired_width(widths[2])
                                            .char_limit(5)
                                            .align(egui::Align2::RIGHT_CENTER),
                                    )
                                    .labelled_by(heads[2]);
                                if response.changed() {
                                    quantity.retain(|c| c.is_ascii_digit());
                                    // While the field is empty or zero the old number stays.
                                    if let Ok(number @ 1..) = quantity.parse() {
                                        item.quantity = number;
                                        changed = true;
                                    }
                                    self.quantity_buffers.insert(row, quantity);
                                }
                                if response.lost_focus() {
                                    self.quantity_buffers.remove(&row);
                                }
                                // A long description wraps and the field grows with its lines. Enter
                                // does not add a line break: a description is one text.
                                ui.allocate_ui_with_layout(
                                    egui::vec2(description_w, row_h),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        ui.set_width(description_w);
                                        ui.add(
                                            egui::TextEdit::multiline(&mut item.description)
                                                .desired_width(description_w)
                                                .desired_rows(1)
                                                .return_key(None),
                                        )
                                        .labelled_by(heads[3]);
                                    },
                                );
                                let mut price = self
                                    .price_buffers
                                    .get(&row)
                                    .cloned()
                                    .unwrap_or_else(|| format_cents(item.net_unit_cents));
                                let response = ui
                                    .add_sized(
                                        [widths[4], row_h],
                                        egui::TextEdit::singleline(&mut price)
                                            .desired_width(80.0)
                                            .align(egui::Align2::RIGHT_CENTER),
                                    )
                                    .labelled_by(heads[4]);
                                if response.changed() {
                                    if let Some(cents) = parse_amount_cents(&price.replace(' ', "")) {
                                        item.net_unit_cents = cents;
                                        changed = true;
                                    }
                                    self.price_buffers.insert(row, price);
                                }
                                if response.lost_focus() {
                                    self.price_buffers.remove(&row);
                                }
                                if changed {
                                    // Kept up to date for the export and the checks; it is not shown.
                                    item.net_total_cents = item.net_unit_cents.saturating_mul(item.quantity);
                                }
                                if ui
                                    .button("Entfernen")
                                    .on_hover_text(
                                        "Nimmt die Position aus der Liste. Aus der Rechnung gelesene Positionen \
                                         stehen in der Mail-Ansicht rot durchgestrichen und lassen sich dort \
                                         zurücknehmen; selbst angelegte sind danach ganz weg.",
                                    )
                                    .clicked()
                                {
                                    remove = Some(row);
                                }
                            });
                        });
                }
            }
        });
        if let Some(row) = remove {
            self.strike_row(row);
            self.price_buffers.clear();
            self.quantity_buffers.clear();
        }
        // Every correction in the list is kept, so the next start shows the list as it was left.
        // Striking a position is logged and remembered by the session itself.
        if remove.is_none() && self.session.inventory.items != before && self.edit_before.is_none() {
            self.edit_before = Some(before.clone());
        }
        if self.session.inventory.items != before && !self.session.save_inventory() {
            let text = "Inventar konnte nicht gespeichert werden";
            // Once, not for every key typed.
            if self.message != text {
                self.fail(Level::Error, text);
            }
        }
    }

    /// Once a correction in the inventory is finished (nothing focused, button up), says in the
    /// log what changed: once per field, not once per key.
    pub(crate) fn log_finished_edits(&mut self, ui: &egui::Ui) {
        let busy = ui.memory(|m| m.focused().is_some()) || ui.input(|i| i.pointer.any_down());
        if busy {
            return;
        }
        let Some(before) = self.edit_before.take() else {
            return;
        };
        self.record_inventory_changes(before);
    }

    /// Logs what differs between the list as it was (`before`) and as it is, as one step for undo.
    pub(crate) fn record_inventory_changes(&mut self, before: Vec<InventoryItem>) {
        let mut changes = Vec::new();
        for (old, new) in before.iter().zip(&self.session.inventory.items) {
            if old.mail_id != new.mail_id {
                continue;
            }
            let fields = [
                ("Händler", old.supplier.clone(), new.supplier.clone()),
                ("Händlernummer", old.article.clone(), new.article.clone()),
                ("Anzahl", old.quantity.to_string(), new.quantity.to_string()),
                ("Beschreibung", old.description.clone(), new.description.clone()),
                (
                    "Netto Einzel",
                    format_cents(old.net_unit_cents),
                    format_cents(new.net_unit_cents),
                ),
                (
                    "Rechnungsnummer",
                    old.invoice_number.clone(),
                    new.invoice_number.clone(),
                ),
                ("Datum", old.date.clone(), new.date.clone()),
            ];
            for (field, old, value) in fields {
                if old != value {
                    let note = format!("Inventar geändert, {field}: \"{old}\" → \"{value}\"");
                    changes.push((note, new.mail_id.clone(), new.description.clone()));
                }
            }
        }
        // One finished correction is one step for undo.
        if let Some((_, mail_id, description)) = changes.first() {
            self.session
                .remember_inventory(before, mail_id, description, "Inventar geändert");
        }
        for (note, mail_id, description) in changes {
            self.session.event(note, Some((&mail_id, &description)));
        }
    }
}
