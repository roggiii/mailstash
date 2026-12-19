//! The folder column and the folder list.

use crate::*;

/// How far each level of the folder tree is set in.
pub(crate) const TREE_STEP: f32 = 16.0;

/// For each level above `folder`, whether one of the `later` folders continues that branch.
pub(crate) fn branches(folder: &str, later: &[String]) -> Vec<bool> {
    let ends: Vec<usize> = folder
        .match_indices('/')
        .map(|(i, _)| i)
        .chain([folder.len()])
        .collect();
    ends.windows(2)
        .map(|level| {
            let (parent, own) = (&folder[..=level[0]], &folder[..level[1]]);
            later.iter().any(|f| {
                let below_own = f.strip_prefix(own).is_some_and(|r| r.is_empty() || r.starts_with('/'));
                f.starts_with(parent) && !below_own
            })
        })
        .collect()
}

/// What a folder is called on screen: the test sources name the inbox in English.
pub(crate) fn folder_label(folder: &str) -> &str {
    if folder == "Inbox" { "Posteingang" } else { folder }
}

/// A small triangle pointing down: what follows is inside this folder.
pub(crate) fn open_triangle(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 14.0), egui::Sense::hover());
    let c = rect.center();
    let points = vec![
        c + egui::vec2(-4.0, -2.0),
        c + egui::vec2(4.0, -2.0),
        c + egui::vec2(0.0, 3.5),
    ];
    let color = ui.visuals().text_color();
    ui.painter()
        .add(egui::Shape::convex_polygon(points, color, egui::Stroke::NONE));
}

/// The lines of a tree in front of a row: which folder holds which.
pub(crate) fn tree_lines(ui: &egui::Ui, row: egui::Rect, lines: &[bool]) {
    let stroke = egui::Stroke::new(1.0, ui.visuals().weak_text_color());
    let (top, middle, bottom) = (row.top() - 1.0, row.center().y, row.bottom());
    for (level, goes_on) in lines.iter().enumerate() {
        let x = row.left() + level as f32 * TREE_STEP + 7.0;
        let own = level + 1 == lines.len();
        if *goes_on || own {
            let end = if *goes_on { bottom } else { middle };
            ui.painter().vline(x, top..=end, stroke);
        }
        if own {
            ui.painter().hline(x..=x + 8.0, middle, stroke);
        }
    }
}

pub(crate) const FOLDERS_FILE: &str = "ordner.txt";

/// What a debug build puts into that file when there is none: an invented, general structure.
pub(crate) const DEBUG_FOLDERS: &[&str] = &[
    "Betriebsausgaben/Büro",
    "Betriebsausgaben/Software",
    "Betriebsausgaben/Werkzeug",
    "Einkauf/Shops/Shop A",
    "Einkauf/Shops/Shop B",
    "Einkauf/Material",
    "Einkauf/Elektronik",
    "Flyer",
];

/// Every folder of these paths, the ones containing others before them.
pub(crate) fn with_parents(paths: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for path in paths {
        let ends = path.match_indices('/').map(|(i, _)| i).chain([path.len()]);
        for end in ends {
            if !out.iter().any(|f| f == &path[..end]) {
                out.push(path[..end].to_string());
            }
        }
    }
    out
}

impl MailstashApp {
    /// Offers these folders in the folder column and makes sure the source has them.
    pub fn use_folders(&mut self, paths: &[&str]) {
        self.folder_list = with_parents(paths);
        self.add_listed_folders();
    }

    /// Takes the folder list from this file, one path per line (`#` starts a comment). With
    /// `create`, a missing file is written first with the starting structure, ready to edit.
    pub fn load_folders(&mut self, path: &std::path::Path, create: bool) {
        self.folders_path = Some(path.to_path_buf());
        if create && !path.exists() {
            let text = format!(
                "# Ordner für die Spalte \"Verschieben nach\": eine Zeile je Ordner, Unterordner mit /.\n\
                 # Nach dem Ändern auf \"Synchronisieren\" klicken.\n{}\n",
                DEBUG_FOLDERS.join("\n")
            );
            if let Err(err) = std::fs::write(path, text) {
                self.fail(Level::Error, format!("{} nicht angelegt: {err}", path.display()));
            }
        }
        self.read_folders_file();
    }

    pub(crate) fn read_folders_file(&mut self) {
        let Some(path) = &self.folders_path else {
            return;
        };
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let lines: Vec<&str> = text
                    .trim_start_matches('\u{feff}')
                    .lines()
                    .map(|l| l.trim().trim_matches('/'))
                    .filter(|l| !l.is_empty() && !l.starts_with('#'))
                    .collect();
                self.use_folders(&lines);
            }
            // Without the file the column shows the folders of the source.
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => self.folder_list.clear(),
            Err(err) => {
                let text = format!("{} nicht lesbar: {err}", path.display());
                self.fail(Level::Error, text);
            }
        }
    }

    pub(crate) fn add_listed_folders(&mut self) {
        if let Err(err) = self.session.add_folders(&self.folder_list) {
            self.fail(Level::Error, format!("Ordner nicht angelegt: {err}"));
        }
    }

    /// Where this mail is to go when the jobs are run.
    pub(crate) fn assigned_folder(&self, mail: &Mail) -> Option<String> {
        self.session.planned_folder(&mail.id).filter(|t| *t != mail.folder)
    }

    /// Notes `folder` as the place for the selected mail. Choosing the folder it is in takes back
    /// an earlier choice; without one there is nothing to do. The mail stays selected.
    pub(crate) fn move_selected(&mut self, folder: String) {
        let Some(mail) = self.mails.get(self.selected) else {
            return;
        };
        if mail.folder == folder && self.assigned_folder(mail).is_none() {
            return;
        }
        let index = self.selected;
        self.run_action(Action::MoveTo(folder));
        self.selected = index;
    }

    /// Takes the folder chosen for this mail back: it stays where it is.
    pub(crate) fn unassign_folder(&mut self, index: usize) {
        // While the jobs run nothing is changed about them.
        let Some(mail) = self.mails.get(index).filter(|_| !self.jobs_running()) else {
            return;
        };
        self.message = format!("{} – wird nicht verschoben", mail.subject);
        self.session.drop_move(&mail.id);
    }

    /// The folder column: one click sends the selected mail there, a click on the folder chosen
    /// before takes that back.
    pub(crate) fn show_folders(&mut self, ui: &mut egui::Ui, height: f32) {
        let mut folders = self.session.folders().unwrap_or_default();
        // Where each folder stands in the tree (`shown`) can differ from its name in the source.
        let mut shown = folders.clone();
        if !self.folder_list.is_empty() {
            // The own structure hangs below the inbox of the source.
            let inbox = folders.into_iter().find(|f| f == "Inbox" || f == "Posteingang");
            let below = |f: &String| match &inbox {
                Some(inbox) => format!("{inbox}/{f}"),
                None => f.clone(),
            };
            shown = inbox
                .iter()
                .cloned()
                .chain(self.folder_list.iter().map(below))
                .collect();
            folders = inbox.into_iter().chain(self.folder_list.iter().cloned()).collect();
        }
        let mail = self.mails.get(self.selected);
        let assigned = mail.and_then(|m| self.assigned_folder(m));
        let mut target = None;
        ui.weak("Verschieben nach");
        egui::ScrollArea::vertical()
            .id_salt("folders")
            .max_height(height - 20.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                // One line of the column; `lines` says, level by level, whether the branch goes on below.
                for (n, (folder, place)) in folders.iter().zip(&shown).enumerate() {
                    let lines = branches(place, &shown[n + 1..]);
                    let leaf = folder_label(place.rsplit('/').next().unwrap_or(place));
                    let holds_others = shown
                        .iter()
                        .any(|f| f.strip_prefix(place.as_str()).is_some_and(|r| r.starts_with('/')));
                    // Each group at the top has air above it.
                    if lines.len() <= 1 && n > 0 {
                        ui.add_space(6.0);
                    }
                    // Painted once the row's height is known, but below what is in the row.
                    let band = ui.painter().add(egui::Shape::Noop);
                    let row = ui.horizontal(|ui| {
                        ui.add_space(lines.len() as f32 * TREE_STEP);
                        if holds_others {
                            open_triangle(ui);
                        }
                        let chosen = assigned.as_deref() == Some(folder.as_str());
                        let mut button = egui::Button::selectable(chosen, leaf).truncate();
                        // A heading can be chosen anywhere in its row, not only on its name.
                        if holds_others {
                            button = button.min_size(egui::vec2(ui.available_width(), 0.0));
                        }
                        let response = ui.add(button);
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::Role::Button,
                                true,
                                format!("Verschieben nach {}", folder_label(folder)),
                            )
                        });
                        if response.on_hover_text(folder).clicked() {
                            target = Some(folder.clone());
                        }
                    });
                    let row = row.response.rect;
                    // A folder that holds others is a heading: a grey band behind it.
                    if holds_others {
                        let left = row.left() + lines.len() as f32 * TREE_STEP;
                        let area = egui::Rect::from_min_max(
                            egui::pos2(left, row.top()),
                            egui::pos2(ui.max_rect().right(), row.bottom()),
                        );
                        // Chosen, the whole band takes the colour of a selection.
                        let fill = if assigned.as_deref() == Some(folder.as_str()) {
                            ui.visuals().selection.bg_fill
                        } else {
                            ui.visuals().widgets.noninteractive.bg_stroke.color.gamma_multiply(0.7)
                        };
                        ui.painter().set(band, egui::Shape::rect_filled(area, 3.0, fill));
                    }
                    tree_lines(ui, row, &lines);
                }
            });
        if let Some(folder) = target {
            if assigned.as_deref() == Some(folder.as_str()) {
                self.unassign_folder(self.selected);
            } else {
                self.move_selected(folder);
            }
        }
    }
}
