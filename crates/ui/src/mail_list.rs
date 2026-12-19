//! The list of mails with the actions on each row.

use crate::*;

/// One chip as drawn in a row.
pub(crate) struct Chip<'a> {
    pub(crate) action: &'a ActionDef,
    pub(crate) galley: Arc<egui::Galley>,
    pub(crate) rect: egui::Rect,
}

/// What a click in a list row hit.
pub(crate) enum RowClick {
    None,
    Row,
    Tag(String),
    /// The "×" behind the chosen folder.
    Unassign,
}

/// What `mail_row` needs to know besides the mail.
pub(crate) struct RowContext {
    pub(crate) selected: bool,
    /// The height of the row's slot in the list.
    pub(crate) height: f32,
    pub(crate) pointer: Option<egui::Pos2>,
    /// This row was the one under the pointer in the last frame, so its enlarged part is live.
    pub(crate) was_hot: bool,
    /// The row above is enlarged over this one and has the pointer: this row stays quiet.
    pub(crate) blocked: bool,
    /// Tint the row red to point it out.
    pub(crate) flash: bool,
}

pub(crate) struct RowOut {
    /// The chips as drawn: the action's name and where it is. Only tests look at them.
    #[cfg_attr(not(test), expect(dead_code))]
    pub(crate) chips: Vec<(String, egui::Rect)>,
    pub(crate) click: RowClick,
    pub(crate) hot: bool,
    /// The pointer is in the part of this row that reaches over the next one.
    pub(crate) pointer_in_extension: bool,
}

/// The slot of a row when the chips fit one line; more lines make it higher.
const ROW_HEIGHT: f32 = 88.0;
/// Where the chips start below the top of a row, and the room left of and right of them.
const CHIP_TOP: f32 = 66.0;
const ROW_LEFT: f32 = 12.0;
const ROW_RIGHT: f32 = 8.0;

/// Lays the chips out from `left`, in lines that break at `right`. Returns them and the bottom of
/// the last one.
fn place_chips<'a>(
    painter: &egui::Painter,
    items: &mut dyn Iterator<Item = &'a ActionDef>,
    (left, right, chip_top): (f32, f32, f32),
    color: egui::Color32,
) -> (Vec<Chip<'a>>, f32) {
    let (mut x, mut y) = (left, chip_top);
    let mut bottom = chip_top;
    let mut placed: Vec<Chip> = Vec::new();
    for action in items {
        let galley = painter.layout_no_wrap(action.name.clone(), egui::FontId::proportional(11.5), color);
        let size = galley.size() + egui::vec2(14.0, 6.0);
        if x > left && x + size.x > right {
            x = left;
            y += size.y + 5.0;
        }
        let chip = egui::Rect::from_min_size(egui::pos2(x, y), size);
        bottom = bottom.max(chip.bottom());
        placed.push(Chip {
            action,
            galley,
            rect: chip,
        });
        x += size.x + 6.0;
    }
    (placed, bottom)
}

/// How high every row is for rows `width` wide: all chips have their place inside it, so none
/// has to move or reach over the next row.
pub(crate) fn row_height(ui: &egui::Ui, actions: &[ActionDef], width: f32) -> f32 {
    let (_, bottom) = place_chips(
        ui.painter(),
        &mut actions.iter(),
        (ROW_LEFT, width - ROW_RIGHT, CHIP_TOP),
        egui::Color32::BLACK,
    );
    ROW_HEIGHT.max(bottom + 6.0)
}

/// One row of the message list, painted by hand so it can have several lines of different weight.
///
/// At rest it shows only the actions the person set, in full colour, in the usual row height. With the
/// pointer over it the row grows downwards over the next row and shows all tags, the unset ones
/// greyed out; a click on one sets it.
pub(crate) fn mail_row<'a>(
    ui: &mut egui::Ui,
    mail: &Mail,
    active: &[String],
    actions: &'a [ActionDef],
    ctx: RowContext,
    assigned: Option<&str>,
) -> RowOut {
    let RowContext {
        selected,
        height,
        pointer,
        was_hot,
        blocked,
        flash,
    } = ctx;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::click());
    response.widget_info(|| {
        let names = if active.is_empty() {
            "keine Tags".to_string()
        } else {
            active.join(", ")
        };
        egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{} ({names})", mail.subject))
    });
    let visible = ui.clip_rect();
    let weak = ui.visuals().weak_text_color();
    let text_color = ui.visuals().text_color();
    let left = rect.left() + ROW_LEFT;
    let right = rect.right() - ROW_RIGHT;
    let chip_top = rect.top() + CHIP_TOP;

    // Lay out every chip once: their height tells how far the row has to grow when all are shown.
    let probe = ui.painter().with_clip_rect(rect);
    let place = |items: &mut dyn Iterator<Item = &'a ActionDef>| {
        place_chips(&probe, items, (left, right, chip_top), text_color)
    };
    let (all_chips, all_bottom) = place(&mut actions.iter());
    let extra = (all_bottom + 6.0 - rect.bottom()).max(0.0);
    let extension = egui::Rect::from_min_max(rect.left_bottom(), egui::pos2(rect.right(), rect.bottom() + extra));

    let inside = |r: egui::Rect| pointer.is_some_and(|p| visible.contains(p) && r.contains(p));
    let in_extension = was_hot && inside(extension);
    let hot = !blocked && (inside(rect) || in_extension);
    let grown = hot && extra > 0.0;

    let chips = if hot {
        all_chips
    } else {
        // At rest only the set ones show, each where it stands when all are shown: a chip must not
        // move when the pointer comes. Only when one would stand below the row (a narrow list that
        // wraps the chips) the set ones are packed together instead.
        let set = |chip: &Chip| active.contains(&chip.action.name);
        if all_chips
            .iter()
            .filter(|c| set(c))
            .all(|c| c.rect.bottom() <= rect.bottom())
        {
            all_chips.into_iter().filter(|c| set(c)).collect()
        } else {
            place(&mut actions.iter().filter(|a| active.contains(&a.name))).0
        }
    };

    // A grown row is drawn on top of everything, so it can cover the next row.
    let overlay;
    let painter = if grown {
        overlay = ui
            .ctx()
            .layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("tag_overlay"),
            ))
            .with_clip_rect(visible);
        &overlay
    } else {
        &probe
    };
    let full = if grown {
        egui::Rect::from_min_max(rect.min, egui::pos2(rect.right(), rect.bottom() + extra))
    } else {
        rect
    };

    let dark = ui.visuals().dark_mode;
    if grown {
        painter.rect_filled(full, 0.0, ui.visuals().panel_fill);
    }
    let fill = if selected {
        if dark {
            egui::Color32::from_rgb(35, 60, 90)
        } else {
            egui::Color32::from_rgb(222, 236, 249)
        }
    } else if hot {
        ui.visuals().widgets.hovered.weak_bg_fill
    } else {
        egui::Color32::TRANSPARENT
    };
    painter.rect_filled(full, 0.0, fill);
    if flash {
        painter.rect_filled(full, 0.0, egui::Color32::from_rgba_unmultiplied(235, 40, 40, 85));
    }
    painter.line_segment(
        [full.left_bottom(), full.right_bottom()],
        ui.visuals().widgets.noninteractive.bg_stroke,
    );
    if selected {
        painter.rect_filled(
            egui::Rect::from_min_size(full.min, egui::vec2(3.0, full.height())),
            0.0,
            OUTLOOK_BLUE,
        );
    }
    let chars = ((rect.width() - 20.0) / 7.0).max(10.0) as usize;
    painter.text(
        egui::pos2(left, rect.top() + 6.0),
        egui::Align2::LEFT_TOP,
        clip_chars(&sender_name(&mail.from), chars.saturating_sub(12)),
        egui::FontId::proportional(14.5),
        text_color,
    );
    painter.text(
        egui::pos2(right, rect.top() + 7.0),
        egui::Align2::RIGHT_TOP,
        short_date(&mail.date),
        egui::FontId::proportional(12.0),
        weak,
    );
    painter.text(
        egui::pos2(left, rect.top() + 24.0),
        egui::Align2::LEFT_TOP,
        clip_chars(&mail.subject, chars),
        egui::FontId::proportional(13.5),
        if selected { OUTLOOK_BLUE } else { text_color },
    );
    // A mail that was sent somewhere says so in place of the start of its text.
    let (third, color) = match assigned {
        Some(folder) => (format!("» {folder}"), OUTLOOK_BLUE),
        None => (preview(&mail.body), weak),
    };
    let shown = painter.text(
        egui::pos2(left, rect.top() + 43.0),
        egui::Align2::LEFT_TOP,
        clip_chars(&third, chars.saturating_sub(14)),
        egui::FontId::proportional(12.0),
        color,
    );
    // Behind the chosen folder, the way to take the choice back.
    let after = egui::pos2(shown.right() + 13.0, shown.center().y);
    let unassign = assigned.is_some() && unassign_cross(ui, painter, mail, after) && !blocked;

    // The chips: set ones in full colour; the rest only while the row is under the pointer.
    for Chip {
        action,
        galley,
        rect: chip,
    } in &chips
    {
        let is_set = active.contains(&action.name);
        let color = egui::Color32::from_rgb(action.color[0], action.color[1], action.color[2]);
        let under_pointer = pointer.is_some_and(|p| chip.contains(p));
        // What the action is for, as the person described it.
        if hot && under_pointer && visible.contains(chip.center()) && !action.description.is_empty() {
            egui::Tooltip::always_open(
                ui.ctx().clone(),
                ui.layer_id(),
                egui::Id::unique("action_description"),
                egui::PopupAnchor::Pointer,
            )
            .show(|ui| {
                ui.label(&action.description);
            });
        }
        let (chip_fill, chip_line, label_color) = if is_set {
            // White on dark colours, black on light ones.
            let [r, g, b] = action.color.map(u32::from);
            let light = 299 * r + 587 * g + 114 * b > 160_000;
            (
                color,
                color,
                if light {
                    egui::Color32::BLACK
                } else {
                    egui::Color32::WHITE
                },
            )
        } else if under_pointer {
            // A hint of what the click will do.
            (color.gamma_multiply(0.14), color.gamma_multiply(0.7), color)
        } else {
            (
                egui::Color32::from_gray(128).gamma_multiply(0.10),
                egui::Color32::from_gray(128).gamma_multiply(0.35),
                weak,
            )
        };
        painter.rect_filled(*chip, 9.0, chip_fill);
        painter.rect_stroke(*chip, 9.0, egui::Stroke::new(1.0, chip_line), egui::StrokeKind::Inside);
        painter.galley_with_override_text_color(chip.min + egui::vec2(7.0, 3.0), galley.clone(), label_color);
    }

    // Clicks: the egui response only covers the slot. A click on the part that reaches over the next
    // row never arrives there, so a row that has grown also reads the click from the input itself.
    let clicked_at = if blocked {
        None
    } else if response.clicked() {
        response.interact_pointer_pos()
    } else if hot && ui.input(|i| i.pointer.primary_clicked()) {
        pointer.filter(|_| inside(full))
    } else {
        None
    };
    let click = match clicked_at {
        _ if unassign => RowClick::Unassign,
        None => RowClick::None,
        Some(pos) => match chips.iter().find(|c| c.rect.contains(pos)) {
            Some(c) => RowClick::Tag(c.action.name.clone()),
            None => RowClick::Row,
        },
    };
    RowOut {
        chips: chips.iter().map(|c| (c.action.name.clone(), c.rect)).collect(),
        click,
        hot,
        pointer_in_extension: in_extension || (hot && inside(extension)),
    }
}

/// The "×" behind the chosen folder of a row; whether it was clicked.
fn unassign_cross(ui: &mut egui::Ui, painter: &egui::Painter, mail: &Mail, center: egui::Pos2) -> bool {
    let spot = egui::Rect::from_center_size(center, egui::Vec2::splat(18.0));
    let id = egui::Id::unique(("unassign", &mail.id));
    let cross = ui.interact(spot, id, egui::Sense::click());
    cross.widget_info(|| {
        let name = format!("Ordnerwahl entfernen: {}", mail.subject);
        egui::WidgetInfo::labeled(egui::Role::Button, true, name)
    });
    // Red, as it takes something away; framed under the pointer.
    let color = ui.visuals().error_fg_color;
    if cross.hovered() {
        painter.rect_filled(spot, 3.0, color.gamma_multiply(0.12));
        painter.rect_stroke(spot, 3.0, egui::Stroke::new(1.0, color), egui::StrokeKind::Inside);
    }
    // Drawn, not written: a font's "×" stays small and thin.
    let arm = 3.5;
    for side in [1.0, -1.0] {
        let step = egui::vec2(arm, arm * side);
        painter.line_segment([center - step, center + step], egui::Stroke::new(1.8, color));
    }
    cross.on_hover_text("Ordnerwahl entfernen").clicked()
}

/// The row at the end of the list that asks for the next batch of mails, as Outlook has it.
/// Returns whether it was clicked.
fn show_load_more(ui: &mut egui::Ui, height: f32, fetching: bool) -> bool {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::hover());
    let label = if fetching {
        "Lade weitere Mails …".to_string()
    } else {
        format!("Weitere {} Mails laden", mailstash_connect::BATCH)
    };
    let button = egui::Button::new(label).min_size(egui::vec2(200.0, 30.0));
    let spot = egui::Rect::from_center_size(rect.center_top() + egui::vec2(0.0, 40.0), egui::vec2(200.0, 30.0));
    ui.put(spot, |ui: &mut egui::Ui| ui.add_enabled(!fetching, button))
        .clicked()
}

impl MailstashApp {
    /// Whether the marked rows are lit right now. When the warning opens they light up twice; a mail
    /// opened from it blinks three times. Then the mark is over.
    fn blink(&mut self, ctx: &egui::Context) -> bool {
        const PHASE: f64 = 0.4;
        let Some((_, since)) = &mut self.flash else {
            return false;
        };
        let now = ctx.input(|i| i.time);
        let passed = now - *since.get_or_insert(now);
        // Lit and dark in turn; the last lit phase is the end.
        let phases = match self.flash_seconds {
            Some(seconds) => (seconds / PHASE).ceil(),
            None if self.unfiled_warning.is_some() => 3.0,
            None => 5.0,
        };
        if passed >= phases * PHASE {
            self.flash = None;
            self.flash_seconds = None;
            // One more frame, so the last lit one does not stay on screen.
            ctx.request_repaint();
            return false;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        ((passed / PHASE) as u32).is_multiple_of(2)
    }

    /// The message list: sender, subject, preview, date and the tags, like Outlook.
    /// Which folder is worked on: the list shows its mails.
    fn show_folder_choice(&mut self, ui: &mut egui::Ui) {
        let name = |folder: &str| match folder.split_once('/') {
            Some((first, rest)) => format!("{}/{rest}", folder_label(first)),
            None => folder_label(folder).to_string(),
        };
        let folders = self.session.folders().unwrap_or_default();
        let mut chosen = self.folder.clone();
        ui.scope(|ui| {
            ui.horizontal(|ui| {
                let label = ui.label("Ordner");
                egui::ComboBox::from_id_salt("work_folder")
                    .width(ui.available_width() - 8.0)
                    .selected_text(name(&self.folder))
                    .show_ui(ui, |ui| {
                        for folder in &folders {
                            ui.selectable_value(&mut chosen, folder.clone(), name(folder));
                        }
                    })
                    .response
                    .labelled_by(label.id);
            });
        });
        if chosen != self.folder {
            self.work_in(chosen, ui.ctx());
        }
    }

    pub(crate) fn show_mail_list(&mut self, ui: &mut egui::Ui, height: f32) {
        let top = ui.cursor().top();
        self.show_folder_choice(ui);
        let height = height - (ui.cursor().top() - top);
        if self.mails.is_empty() {
            ui.weak("Keine Mails in diesem Ordner.");
        }
        // Rows keep this height; it has room for every chip, so that none moves when the pointer comes.
        let row_height = row_height(ui, &self.session.actions, self.row_width);
        let count = self.mails.len();
        // The button for the next batch is the row after the last mail.
        let more = self.more_to_load();
        let fetching = self.is_fetching();
        let mut load_more = false;
        let mut clicked: Option<(usize, Option<String>)> = None;
        let mut unassign = None;
        let prev_hot = self.hot_row;
        let mut hot_now = None;
        let pointer = ui.input(|i| i.pointer.hover_pos());
        // The rows read the pointer themselves: it does not count while a window or menu is over them.
        let pointer = pointer.filter(|p| ui.ctx().layer_id_at(*p) == Some(ui.layer_id()));
        let mut blocked = false;
        let lit = self.blink(ui.ctx());
        // A solid scroll bar takes its own strip at the edge. A floating one lies over the rows, and
        // the selection and the hover highlight, which are painted later, would cover it.
        ui.scope(|ui| {
            ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
            let mut list = egui::ScrollArea::vertical().id_salt("mails").max_height(height);
            if let Some(index) = self.scroll_to.take() {
                list = list.vertical_scroll_offset(index as f32 * (row_height + ui.spacing().item_spacing.y));
            }
            let shown = list.show_rows(ui, row_height, count + usize::from(more), |ui, range| {
                for i in range {
                    if i == count {
                        load_more = show_load_more(ui, row_height, fetching);
                        continue;
                    }
                    let mail = &self.mails[i];
                    let active: &[String] = self.session.tags.get(&mail.id).map_or(&[], Vec::as_slice);
                    let assigned = self.assigned_folder(mail);
                    let out = mail_row(
                        ui,
                        mail,
                        active,
                        &self.session.actions,
                        RowContext {
                            selected: i == self.selected,
                            height: row_height,
                            pointer,
                            was_hot: prev_hot == Some(i),
                            blocked,
                            // Steadily lit under the pointer in the warning, else as the blinking says.
                            flash: self.hovered_unfiled.as_ref() == Some(&mail.id)
                                || lit && self.flash.as_ref().is_some_and(|(ids, _)| ids.contains(&mail.id)),
                        },
                        assigned.as_deref(),
                    );
                    // The enlarged part of this row lies over the next one: that one must not react.
                    blocked = out.pointer_in_extension;
                    if out.hot {
                        hot_now = Some(i);
                    }
                    match out.click {
                        RowClick::None => {}
                        RowClick::Unassign => unassign = Some(i),
                        RowClick::Row => clicked = Some((i, None)),
                        RowClick::Tag(tag) => clicked = Some((i, Some(tag))),
                    }
                }
            });
            // The next frame lays the chips out for the width the rows really had.
            if (self.row_width - shown.inner_rect.width()).abs() > 0.5 {
                self.row_width = shown.inner_rect.width();
                ui.ctx().request_repaint();
            }
            let step = row_height + ui.spacing().item_spacing.y;
            let (top, height) = (shown.state.clamped_offset().y, shown.inner_rect.height());
            let first = (top / step).ceil() as usize;
            let end = ((top + height - row_height) / step).floor() as usize + 1;
            self.rows_in_view = first..end;
        });
        if load_more {
            self.load_more(ui.ctx());
        }
        if let Some(i) = unassign {
            self.unassign_folder(i);
        }
        self.hot_row = hot_now;
        if let Some((i, tag)) = clicked {
            self.selected = i;
            if let Some(tag) = tag {
                self.toggle_tag(i, &tag);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use egui_kittest::Harness;

    use super::*;

    /// The chips of one frame: the action's name and where it is.
    type Frame = Vec<(String, egui::Rect)>;

    /// The chips of the last action at rest and under the pointer, and the row's height, in a window
    /// `width` wide.
    fn rest_and_hover(width: f32) -> (Frame, Frame, f32) {
        let actions = Session::new(Box::new(MockBackend::new(&["Inbox"], Vec::new()))).actions;
        assert!(actions.len() >= 3, "the starting actions");
        let set = vec![actions.last().unwrap().name.clone()];
        let seen: Rc<RefCell<Vec<Frame>>> = Rc::default();
        let heights: Rc<RefCell<f32>> = Rc::default();
        let (record, high, frame) = (seen.clone(), heights.clone(), Rc::new(RefCell::new(0u32)));
        let mut h = Harness::builder()
            .with_size(egui::vec2(width, 400.0))
            .build_ui(move |ui| {
                let mail = Mail {
                    from: "Shop <a@b.example>".into(),
                    subject: "Rechnung".into(),
                    ..Mail::default()
                };
                let mut n = frame.borrow_mut();
                // First at rest, then with the pointer in the row's upper left corner.
                let top = record.borrow().first().and_then(|c| c.first()).map(|(_, r)| r.top());
                let row_top = ui.cursor().top();
                let pointer = top.filter(|_| *n > 0).map(|_| egui::pos2(30.0, row_top + 10.0));
                *n += 1;
                let height = row_height(ui, &actions, ui.available_width());
                *high.borrow_mut() = height;
                let context = RowContext {
                    selected: false,
                    height,
                    pointer,
                    was_hot: false,
                    blocked: false,
                    flash: false,
                };
                let out = mail_row(ui, &mail, &set, &actions, context, None);
                record.borrow_mut().push(out.chips);
            });
        h.step();
        h.step();
        h.step();
        let seen = seen.borrow();
        let height = *heights.borrow();
        (seen[0].clone(), seen.last().unwrap().clone(), height)
    }

    /// A set chip stands where it stands when the pointer comes to the row.
    #[test]
    fn a_set_chip_does_not_move_when_the_pointer_comes_to_the_row() {
        let (at_rest, under_pointer, _) = rest_and_hover(400.0);
        assert_eq!(at_rest.len(), 1, "only the set one shows at rest");
        assert!(under_pointer.len() > 1, "all show under the pointer");
        let moved = under_pointer.iter().find(|(name, _)| *name == at_rest[0].0).unwrap().1;
        assert_eq!(at_rest[0].1, moved, "the chip stays where it is");
    }

    /// The same when the window is so narrow that the chips wrap into a second line: the row is
    /// then higher, and the chip is still where it is.
    #[test]
    fn a_chip_in_a_second_line_does_not_move_either_and_the_row_has_room_for_it() {
        let (wide_rest, _, wide_height) = rest_and_hover(400.0);
        let (at_rest, under_pointer, height) = rest_and_hover(210.0);
        assert!(
            height > wide_height,
            "the narrow row is higher: {height} against {wide_height}"
        );
        assert!(at_rest[0].1.top() > wide_rest[0].1.top(), "it is in a later line");
        let moved = under_pointer.iter().find(|(name, _)| *name == at_rest[0].0).unwrap().1;
        assert_eq!(at_rest[0].1, moved, "the chip stays where it is");
        // The room: the chip ends inside the row, whose top is CHIP_TOP above the first line.
        let row_top = wide_rest[0].1.top() - CHIP_TOP;
        assert!(at_rest[0].1.bottom() <= row_top + height, "the chip is inside the row");
    }
}
