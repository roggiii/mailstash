//! The egui interface. All state changes go through [`mailstash_core::Command`].

use std::collections::HashMap;
use std::sync::Arc;

use mailstash_core::actions::{ActionDef, Effect};
use mailstash_core::inventory::InventoryItem;
use mailstash_core::invoice::{Invoice, PaidStatus, format_cents, parse_amount_cents};
use mailstash_core::mail::{EmlFolderBackend, Mail, MailBackend, demo_backend};
use mailstash_core::pdf;
use mailstash_core::pst::PstBackend;
use mailstash_core::rules::{Condition, Field, Op, Rule, RuleSet, Verdict};
use mailstash_core::session::{Action, Job, Level, LogEntry, Session, Task};
use mailstash_core::{Command, State, Theme};
use mailstash_update::{Config, Status, Updater, UreqHttp};
use std::collections::BTreeMap;

pub mod mascot;

/// Key under which eframe stores the persisted [`State`].
const STORAGE_KEY: &str = "mailstash.state";

/// Where the decision log of an opened `.eml` folder is written (next to the program's working dir).
const LOG_FILE: &str = "mailstash-log.jsonl";
/// The tags the person has put on mails.
const TAGS_FILE: &str = "tags.json";
/// Where the dividers are kept: the split between mail and attachment, and between preview and inventory.
const LAYOUT_FILE: &str = "ansicht.json";
/// The inventory list, kept between runs.
const INVENTORY_FILE: &str = "inventar.json";
/// The person's actions (names, colours, what they do).
const ACTIONS_FILE: &str = "aktionen.json";
/// Where drafts of forwarded mails are put.
const OUTBOX: &str = "ausgang";

/// Names tags and actions had before; what was saved under them is renamed when a source is opened.
const RENAMED_TAGS: [(&str, &str); 5] = [
    ("Inventarisieren nötig", "Inventarisieren"),
    ("Rechnung gezahlt", "gezahlt"),
    ("Rechnung nicht gezahlt", "nicht gezahlt"),
    ("Buchhaltung gezahlt", "gezahlt"),
    ("Buchhaltung nicht gezahlt", "nicht gezahlt"),
];

/// Outlook's blue, used for the title bar, the selection and the main button.
const OUTLOOK_BLUE: egui::Color32 = egui::Color32::from_rgb(15, 108, 189);

const ORANGE: egui::Color32 = egui::Color32::from_rgb(205, 120, 10);

/// Room kept below the page body for the status line, the settings and the version.
const FOOTER_HEIGHT: f32 = 76.0;

/// The description field in the inventory tab gets at most this width; longer text wraps.
const DESCRIPTION_MAX_WIDTH: f32 = 420.0;

/// How wide the mail list is, always: the chips of the three starting actions fit side by side in
/// one line. With more or longer actions they wrap, and the row under the pointer grows.
const MAIL_LIST_WIDTH: f32 = 370.0;

/// The width of the draggable grip between the mail preview and the inventory column.
const COLUMN_GRIP: f32 = 8.0;

/// The least width of the preview and of the inventory column.
const MIN_COLUMN: f32 = 160.0;

/// The width of the folder column; in a narrow window it and the other columns take less.
const FOLDER_WIDTH: f32 = 190.0;
const NARROW_FOLDER_WIDTH: f32 = 130.0;

/// How far each level of the folder tree is set in.
const TREE_STEP: f32 = 16.0;

/// For each level above `folder`, whether one of the `later` folders continues that branch.
fn branches(folder: &str, later: &[String]) -> Vec<bool> {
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
fn folder_label(folder: &str) -> &str {
    if folder == "Inbox" { "Posteingang" } else { folder }
}

/// A small triangle pointing down: what follows is inside this folder.
fn open_triangle(ui: &mut egui::Ui) {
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
fn tree_lines(ui: &egui::Ui, row: egui::Rect, lines: &[bool]) {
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

/// The person's folders for the folder column, one path per line.
/// Where a debug build "forwards" to when an action names no address. `.invalid` is reserved: a
/// draft to it can never arrive anywhere.
const TEST_ADDRESS: &str = "test@example.invalid";
const FOLDERS_FILE: &str = "ordner.txt";

/// What a debug build puts into that file when there is none: an invented, general structure.
const DEBUG_FOLDERS: &[&str] = &[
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
fn with_parents(paths: &[&str]) -> Vec<String> {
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

/// How high the strip with the attachment names gets before it scrolls.
const ATTACHMENT_NAMES_HEIGHT: f32 = 52.0;

/// Where the program looks for mail to open at start when nothing was opened before.
const DEFAULT_SOURCE_DIR: &str = "samples/echt";

/// What the program opens at start: `(path, opened automatically from the data set folder)`.
/// A debug build always takes the data set in `samples/echt` and needs no source field; a normal
/// build takes the source used last and falls back to the data set.
fn startup_source(debug: bool, last: Option<String>, dataset: Option<String>) -> Option<(String, bool)> {
    if debug && let Some(dataset) = dataset {
        return Some((dataset, true));
    }
    last.map(|p| (p, false)).or(dataset.map(|p| (p, false)))
}

/// The first `.pst` file in `dir`, else `dir` itself if it holds `.eml` files, else nothing.
pub fn find_default_source(dir: &std::path::Path) -> Option<String> {
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    files.sort();
    let has_ext = |p: &std::path::PathBuf, ext: &str| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext));
    if let Some(pst) = files.iter().find(|p| has_ext(p, "pst")) {
        return Some(pst.to_string_lossy().into_owned());
    }
    // Mails that were all sorted into subfolders still make the folder a source.
    holds_mail(dir).then(|| dir.to_string_lossy().into_owned())
}

/// Whether there is an `.eml` file in `dir` or in a folder below it (links are not followed).
fn holds_mail(dir: &std::path::Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| match entry.file_type() {
        Ok(kind) if kind.is_dir() => holds_mail(&entry.path()),
        _ => entry.path().extension().is_some_and(|e| e.eq_ignore_ascii_case("eml")),
    })
}

/// The reading of one mail with the rules it was made with.
struct AnalysisCache {
    mail_id: String,
    rules_json: String,
    result: (Invoice, Verdict),
}

/// The user's rules, stored next to the program's working directory.
const RULES_FILE: &str = "rules.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Mailbox,
    Jobs,
    Actions,
    Rules,
    Inventory,
    Log,
}

/// The application: settings, the mail session and the code that draws them.
pub struct MailstashApp {
    pub state: State,
    pub updater: Updater,
    pub session: Session,
    pub folder: String,
    pub mails: Vec<Mail>,
    pub selected: usize,
    pub tab: Tab,
    pub message: String,
    pub path_input: String,
    /// The folders offered in the folder column; empty means those of the source.
    folder_list: Vec<String>,
    /// The file the folder list is read from, when there is one.
    folders_path: Option<std::path::PathBuf>,
    /// The attachment and page shown next to the mail (reset when another mail is selected).
    pub pdf_attachment: usize,
    pub pdf_page: usize,
    /// Size of the drawn page: 1 fits the width of the column.
    pub pdf_zoom: f32,
    /// The characters of the page shown, and which page they belong to.
    pdf_text: Option<(String, Arc<pdf::PageText>)>,
    /// First and last selected character of that page.
    pdf_selection: Option<(usize, usize)>,
    shown_mail: String,
    /// The list row the pointer was over in the last frame; it is drawn larger, with all tags.
    hot_row: Option<usize>,
    /// Text being typed into an inventory price cell, per row, so `12,` is not reformatted mid-typing.
    price_buffers: HashMap<usize, String>,
    /// What was read from the open mail, kept so that a redraw does not read it again.
    analysis_cache: Option<AnalysisCache>,
    /// How much of the middle column the mail text takes (the rest is the attachment).
    pub split: f32,
    /// How much of the width right of the list the mail preview takes (the rest is the inventory).
    pub column_split: f32,
    /// Where the position of the two dividers is kept between runs (none in tests).
    layout_path: Option<std::path::PathBuf>,
    /// The data set was opened automatically (debug build): the source field is not shown.
    pub auto_dataset: bool,
    /// The question before jobs are run on a production mailbox is open.
    confirm_run: bool,
    /// Forwarding actions without an address get [`TEST_ADDRESS`], so that their jobs can be run.
    test_addresses: bool,
    /// The actions as they are being edited, each with its saved name (`None`: new). `None` when
    /// nothing is being edited.
    action_draft: Option<Vec<(Option<String>, ActionDef)>>,
    /// The inventory rows as they were before the correction that is being typed; logged when done.
    edit_before: Option<Vec<InventoryItem>>,
    textures: HashMap<String, Option<egui::TextureHandle>>,
}

impl Default for MailstashApp {
    /// Demo mailbox, no updates and no network: what tests and headless drawing use.
    fn default() -> Self {
        let mut app = Self {
            state: State::default(),
            updater: Updater::disabled(),
            session: Session::new(Box::new(demo_backend())),
            folder: "Inbox".into(),
            mails: Vec::new(),
            selected: 0,
            tab: Tab::Mailbox,
            message: String::new(),
            path_input: String::new(),
            folder_list: Vec::new(),
            folders_path: None,
            pdf_attachment: 0,
            pdf_page: 0,
            pdf_zoom: 1.0,
            pdf_text: None,
            pdf_selection: None,
            shown_mail: String::new(),
            hot_row: None,
            price_buffers: HashMap::new(),
            analysis_cache: None,
            split: 0.5,
            column_split: 0.5,
            auto_dataset: false,
            confirm_run: false,
            test_addresses: false,
            action_draft: None,
            edit_before: None,
            layout_path: None,
            textures: HashMap::new(),
        };
        app.reload();
        app
    }
}

impl MailstashApp {
    /// Restores the saved state, if any, applies its theme and, if allowed, looks for an update.
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let state = cc
            .storage
            .and_then(|storage| storage.get_string(STORAGE_KEY))
            .map(|text| State::from_json(&text))
            .unwrap_or_default();
        apply_theme(&cc.egui_ctx, state.theme);

        let config = Config {
            repo: mailstash_core::UPDATE_REPO,
            app_id: "mailstash",
            public_key: mailstash_core::UPDATE_PUBLIC_KEY,
            current: mailstash_update::release::parse_current(mailstash_core::version()),
        };
        let ctx = cc.egui_ctx.clone();
        let mut updater = Updater::new(config, Arc::new(UreqHttp::new(mailstash_core::UPDATE_REPO)))
            .with_wake(move || ctx.request_repaint());
        if state.check_updates_at_start {
            updater.check();
        }
        let mut app = Self {
            path_input: state.eml_folder.clone(),
            state,
            updater,
            ..Self::default()
        };
        if cfg!(debug_assertions) {
            app.use_test_address();
        }
        let rules_problem = app.load_rules();
        app.load_folders(std::path::Path::new(FOLDERS_FILE), cfg!(debug_assertions));
        app.layout_path = Some(LAYOUT_FILE.into());
        app.load_layout();
        // Start with the real mail, not the demo: the last source used, else the one in samples/echt.
        let last = Some(app.state.eml_folder.clone()).filter(|p| !p.is_empty() && std::path::Path::new(p).exists());
        let dataset = find_default_source(std::path::Path::new(DEFAULT_SOURCE_DIR));
        if let Some((path, automatic)) = startup_source(cfg!(debug_assertions), last, dataset) {
            app.path_input.clone_from(&path);
            app.open_source_quietly(&path);
            app.auto_dataset = automatic;
        }
        if let Some(problem) = rules_problem {
            app.fail(Level::Error, problem);
        }
        app.reload();
        app
    }

    /// Loads `rules.json` if it exists; a damaged file keeps the starter rules and says so.
    fn load_rules(&mut self) -> Option<String> {
        if let Ok(text) = std::fs::read_to_string(RULES_FILE) {
            match RuleSet::from_json(&text) {
                Ok(rules) => self.session.rules = rules,
                Err(err) => return Some(format!("{RULES_FILE} ist beschädigt ({err}); Startvorlage geladen")),
            }
        }
        None
    }

    /// Re-reads the current folder from the mailbox.
    pub fn reload(&mut self) {
        self.mails = self.session.list(&self.folder).unwrap_or_default();
        self.selected = self.selected.min(self.mails.len().saturating_sub(1));
    }

    /// Opens a folder of `.eml` test mails or an Outlook `.pst` archive. A `.pst` is only read;
    /// moves in the program stay in memory. Moves in an `.eml` folder rename files, so use a copy.
    pub fn open_source(&mut self, path: &str) {
        self.open_source_inner(path, true);
    }

    /// Like [`Self::open_source`], without the "opened" message in the status line.
    fn open_source_quietly(&mut self, path: &str) {
        self.open_source_inner(path, false);
    }

    fn open_source_inner(&mut self, path: &str, announce: bool) {
        let backend: Result<Box<dyn MailBackend>, String> = if path.to_lowercase().ends_with(".pst") {
            PstBackend::open(path)
                .map(|b| Box::new(b) as Box<dyn MailBackend>)
                .map_err(|e| e.to_string())
        } else {
            let b = EmlFolderBackend::new(path);
            b.folders()
                .map(|_| Box::new(b) as Box<dyn MailBackend>)
                .map_err(|e| e.to_string())
        };
        match backend {
            Ok(backend) => {
                let rules = self.session.rules.clone();
                self.session = Session::new(backend)
                    .with_log_file(LOG_FILE)
                    .with_tags_file(TAGS_FILE)
                    .with_inventory_file(INVENTORY_FILE)
                    .with_actions_file(ACTIONS_FILE)
                    .with_outbox(OUTBOX)
                    .with_rules(rules);
                self.session.rename_tags(&RENAMED_TAGS);
                self.add_listed_folders();
                self.fill_test_addresses();
                // Start in the first folder that has mail in it.
                let folders = self.session.folders().unwrap_or_default();
                self.folder = folders
                    .iter()
                    .find(|f| self.session.list(f).is_ok_and(|m| !m.is_empty()))
                    .or(folders.first())
                    .cloned()
                    .unwrap_or_else(|| "Inbox".into());
                self.selected = 0;
                self.action_draft = None;
                self.edit_before = None;
                self.session.event(format!("Quelle geöffnet: {path}"), None);
                self.message = if announce {
                    format!("Geöffnet: {path}")
                } else {
                    String::new()
                };
                let problems: Vec<String> = [
                    &self.session.tags_file_error,
                    &self.session.inventory_file_error,
                    &self.session.actions_file_error,
                ]
                .into_iter()
                .flatten()
                .cloned()
                .collect();
                for problem in problems {
                    self.session.report(Level::Error, problem.clone(), None);
                    self.message = if self.message.is_empty() {
                        format!("Achtung: {problem}")
                    } else {
                        format!("{} – Achtung: {problem}", self.message)
                    };
                }
                self.reload();
            }
            Err(err) => self.fail(Level::Error, format!("Nicht lesbar: {err}")),
        }
    }

    /// The demo mailbox; rules and actions stay.
    fn load_demo(&mut self, rules: RuleSet) {
        let actions = self.session.actions.clone();
        self.session = Session::new(Box::new(demo_backend())).with_rules(rules);
        self.session.actions = actions;
        self.add_listed_folders();
    }

    /// For debugging: every forwarding action without an address gets an invented one.
    pub fn use_test_address(&mut self) {
        self.test_addresses = true;
        self.fill_test_addresses();
    }

    fn fill_test_addresses(&mut self) {
        if !self.test_addresses {
            return;
        }
        for action in &mut self.session.actions {
            if let Effect::Forward { to } = &mut action.effect
                && to.trim().is_empty()
            {
                *to = TEST_ADDRESS.into();
            }
        }
    }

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

    fn read_folders_file(&mut self) {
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

    fn add_listed_folders(&mut self) {
        if let Err(err) = self.session.add_folders(&self.folder_list) {
            self.fail(Level::Error, format!("Ordner nicht angelegt: {err}"));
        }
    }

    /// Where this mail is to go when the jobs are run.
    fn assigned_folder(&self, mail: &Mail) -> Option<String> {
        self.session.planned_folder(&mail.id).filter(|t| *t != mail.folder)
    }

    /// Notes `folder` as the place for the selected mail. Choosing the folder it is in takes back
    /// an earlier choice; without one there is nothing to do. The mail stays selected.
    fn move_selected(&mut self, folder: String) {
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

    /// The folder column: one click sends the selected mail there.
    fn show_folders(&mut self, ui: &mut egui::Ui, height: f32) {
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
            self.move_selected(folder);
        }
    }

    /// Says that something is wrong, in the status line and in the log.
    fn fail(&mut self, level: Level, text: impl Into<String>) {
        self.message = text.into();
        self.session.report(level, self.message.clone(), None);
    }

    fn run_action(&mut self, action: Action) {
        let Some(mail) = self.mails.get(self.selected).cloned() else {
            return;
        };
        match self.session.act(&mail, action) {
            Ok(entry) => {
                self.message = if entry.applied {
                    format!("OK: {} – {}", mail.subject, entry.note)
                } else {
                    format!("{} – {}", mail.subject, entry.note)
                };
                self.reload();
                if self.selected + 1 < self.mails.len() {
                    self.selected += 1;
                }
            }
            Err(err) => self.fail(Level::Error, err.to_string()),
        }
    }

    /// Draws the whole window content into `ui` and runs the commands the user triggered.
    ///
    /// Kept apart from `eframe::App` so tests can draw it with `egui_kittest` without a window.
    pub fn show(&mut self, ui: &mut egui::Ui) {
        let mut commands = Vec::new();
        self.log_finished_edits(ui);
        self.handle_undo_keys(ui);
        self.show_menu_bar(ui, &mut commands);
        self.show_header(ui);
        self.show_run_question(ui.ctx());
        if ui.input(|i| i.key_pressed(egui::Key::F9)) {
            self.receive();
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.tab, Tab::Mailbox, "Postfach");
            ui.selectable_value(&mut self.tab, Tab::Inventory, "Inventar");
            let jobs = self.session.jobs().len();
            let label = if jobs == 0 {
                "Jobliste".to_string()
            } else {
                format!("Jobliste ({jobs})")
            };
            ui.selectable_value(&mut self.tab, Tab::Jobs, label);
            ui.selectable_value(&mut self.tab, Tab::Actions, "Aktionen");
            ui.selectable_value(&mut self.tab, Tab::Rules, "Regeln");
            ui.selectable_value(&mut self.tab, Tab::Log, "Log");
        });
        ui.separator();
        // No scroll area around the page: every column scrolls on its own, and when one reaches its
        // end the others must stay where they are. The body gets a fixed height and the footer
        // (status line, settings) sits below it.
        let body_height = (ui.available_height() - FOOTER_HEIGHT).max(200.0);
        ui.scope(|ui| {
            ui.set_max_height(body_height);
            match self.tab {
                Tab::Mailbox => self.show_mailbox(ui),
                Tab::Jobs => self.show_jobs(ui),
                Tab::Actions => self.show_actions(ui),
                Tab::Rules => self.show_rules(ui),
                Tab::Inventory => self.show_inventory(ui),
                Tab::Log => self.show_log(ui),
            }
        });
        ui.separator();
        if !self.message.is_empty() {
            // One line, however long the message: the full text is in the tooltip. A long position
            // text must not push the version line down.
            ui.add(egui::Label::new(&self.message).truncate())
                .on_hover_text(&self.message);
        }
        ui.weak(format!(
            "Version {}   ·   Tasten: Enter verschieben, I Inventar, S überspringen, U rückgängig, J/K wählen",
            mailstash_core::version()
        ));

        for command in commands {
            self.state.apply(command.clone());
            if let Command::SetTheme(theme) = command {
                apply_theme(ui.ctx(), theme);
            }
        }
    }

    /// The menu bar at the very top. "Datei" holds what is done to the whole program: opening a
    /// source, the demo mailbox, the export and quitting; "Einstellungen" is a menu of its own.
    fn show_menu_bar(&mut self, ui: &mut egui::Ui, commands: &mut Vec<Command>) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("Datei", |ui| {
                ui.menu_button("Quelle öffnen...", |ui| {
                    ui.label("Pfad einer .pst-Datei oder eines Ordners mit .eml-Dateien:");
                    let label = ui.label("Pfad");
                    ui.add(egui::TextEdit::singleline(&mut self.path_input).desired_width(360.0))
                        .labelled_by(label.id);
                    if ui.button("Öffnen").clicked() {
                        let path = self.path_input.trim().to_string();
                        if !path.is_empty() {
                            self.state.apply(Command::SetEmlFolder(path.clone()));
                            self.auto_dataset = false;
                            self.open_source(&path);
                            ui.close();
                        }
                    }
                });
                if ui.button("Demo-Postfach laden").clicked() {
                    let rules = self.session.rules.clone();
                    self.load_demo(rules);
                    self.folder = "Inbox".into();
                    self.message = "Demo-Postfach geladen".into();
                    self.reload();
                    ui.close();
                }
                if ui.button("Inventar als CSV speichern").clicked() {
                    self.message = match std::fs::write("inventar.csv", self.session.inventory.to_csv()) {
                        Ok(()) => {
                            self.session.event("Inventar als inventar.csv gespeichert", None);
                            "inventar.csv gespeichert".into()
                        }
                        Err(err) => {
                            let text = format!("Speichern fehlgeschlagen: {err}");
                            self.session.report(Level::Error, text.clone(), None);
                            text
                        }
                    };
                    ui.close();
                }
                ui.separator();
                if ui.button("Beenden").clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            // The settings are a menu of their own, next to "Datei".
            ui.menu_button("Einstellungen", |ui| {
                ui.horizontal(|ui| {
                    ui.label("Theme");
                    for (theme, name) in [
                        (Theme::System, "System"),
                        (Theme::Light, "Hell"),
                        (Theme::Dark, "Dunkel"),
                    ] {
                        if ui.selectable_label(self.state.theme == theme, name).clicked() {
                            commands.push(Command::SetTheme(theme));
                        }
                    }
                });
                ui.separator();
                self.show_updates(ui, commands);
            });
            // What protects the mailbox stays in sight: test or production, and the live switch.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.show_mode(ui);
            });
        });
    }

    /// Test or production. Laid out from the right.
    fn show_mode(&mut self, ui: &mut egui::Ui) {
        let (text, color) = if self.session.backend().is_production() {
            (" PRODUKTIV ", egui::Color32::RED)
        } else {
            (" Test ", egui::Color32::from_rgb(30, 120, 60))
        };
        ui.label(
            egui::RichText::new(text)
                .color(egui::Color32::WHITE)
                .background_color(color),
        )
        .on_hover_text(self.session.backend().label());
    }

    /// The button "Jobs ausführen": the way from the plan to the mailbox. On a production mailbox
    /// it asks first.
    fn start_jobs(&mut self) {
        if self.session.backend().is_production() {
            self.confirm_run = true;
        } else {
            self.run_jobs();
        }
    }

    fn run_jobs(&mut self) {
        let selected = self.mails.get(self.selected).map(|m| m.id.clone());
        match self.session.run_jobs() {
            Ok(run) => {
                let mut note = format!(
                    "Jobs ausgeführt: {} verschoben, {} Entwurf/Entwürfe in \"{OUTBOX}\" (nicht gesendet)",
                    run.moved, run.drafts
                );
                if run.moved > 0 && !self.session.backend().keeps_moves() {
                    note.push_str(" – die PST-Datei bleibt unverändert");
                }
                self.session.event(note.clone(), None);
                if run.problems.is_empty() {
                    self.message = note;
                } else {
                    let problems = run.problems.join("; ");
                    self.fail(Level::Error, format!("{note} – nicht erledigt: {problems}"));
                }
                self.analysis_cache = None;
                self.reload();
                if let Some(index) = self.mails.iter().position(|m| Some(&m.id) == selected.as_ref()) {
                    self.selected = index;
                }
            }
            Err(err) => self.fail(Level::Error, err.to_string()),
        }
    }

    fn show_run_question(&mut self, ctx: &egui::Context) {
        if !self.confirm_run {
            return;
        }
        let (moves, forwards) = self.session.runnable_jobs();
        let modal = egui::Modal::new(egui::Id::unique("run_jobs")).show(ctx, |ui| {
            ui.strong("Produktivpostfach");
            ui.label(format!(
                "{moves} Mail(s) wirklich verschieben und {forwards} Weiterleitung(en) vorbereiten?"
            ));
            ui.horizontal(|ui| {
                if ui.button("Ja, ausführen").clicked() {
                    self.confirm_run = false;
                    self.session.confirm_production();
                    self.run_jobs();
                }
                if ui.button("Abbrechen").clicked() {
                    self.confirm_run = false;
                }
            });
        });
        if modal.should_close() {
            self.confirm_run = false;
        }
    }

    /// Fetches new mail into the open folder; the selected mail stays selected.
    pub fn receive(&mut self) {
        let before: std::collections::HashSet<String> = self.mails.iter().map(|m| m.id.clone()).collect();
        let selected = self.mails.get(self.selected).map(|m| m.id.clone());
        if let Err(err) = self.session.refresh() {
            self.fail(Level::Error, format!("Synchronisieren fehlgeschlagen: {err}"));
            return;
        }
        self.analysis_cache = None;
        self.read_folders_file();
        self.reload();
        if let Some(index) = self.mails.iter().position(|m| Some(&m.id) == selected.as_ref()) {
            self.selected = index;
        }
        let new = self.mails.iter().filter(|m| !before.contains(&m.id)).count();
        let note = match new {
            0 => format!("Synchronisiert: nichts Neues in {}", self.folder),
            1 => format!("Synchronisiert: 1 neue Mail in {}", self.folder),
            n => format!("Synchronisiert: {n} neue Mails in {}", self.folder),
        };
        self.session.event(note.clone(), None);
        self.message = note;
    }

    /// The ribbon with the large buttons, and below it the source picker.
    fn show_header(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.horizontal(|ui| {
            if ribbon_button(ui, "Synchronisieren", "Neue Mails holen (F9)", sync_icon).clicked() {
                self.receive();
            }
            let (moves, forwards) = self.session.runnable_jobs();
            let hint = format!("{moves} verschieben, {forwards} weiterleiten (Entwurf)");
            let clicked = ui
                .add_enabled_ui(moves + forwards > 0, |ui| {
                    ribbon_button(ui, "Jobs ausführen", &hint, run_icon).clicked()
                })
                .inner;
            if clicked {
                self.start_jobs();
            }
            ui.separator();
            for redo in [false, true] {
                let (label, keys, step) = if redo {
                    ("Wiederherstellen", "Strg+Y", self.session.redo_label())
                } else {
                    ("Rückgängig", "Strg+Z", self.session.undo_label())
                };
                let hint = step
                    .as_ref()
                    .map_or_else(|| keys.to_string(), |s| format!("{s} ({keys})"));
                let icon = if redo { redo_icon } else { undo_icon };
                let clicked = ui
                    .add_enabled_ui(step.is_some(), |ui| ribbon_button(ui, label, &hint, icon).clicked())
                    .inner;
                if clicked {
                    self.step_history(redo);
                }
            }
        });
        // A debug build opens the data set in samples/echt by itself: no source field then.
        if self.auto_dataset {
            return;
        }
        ui.horizontal(|ui| {
            let label = ui.label("Quelle (.eml-Ordner oder .pst):");
            ui.text_edit_singleline(&mut self.path_input).labelled_by(label.id);
            if ui.button("Öffnen").clicked() {
                let path = self.path_input.trim().to_string();
                if !path.is_empty() {
                    self.state.apply(Command::SetEmlFolder(path.clone()));
                    self.open_source(&path);
                }
            }
            if ui.button("Demo").clicked() {
                let rules = self.session.rules.clone();
                self.load_demo(rules);
                self.folder = "Inbox".into();
                self.message = "Demo-Postfach geladen".into();
                self.reload();
            }
        });
    }

    fn handle_shortcuts(&mut self, ui: &egui::Ui, suggestion: Option<String>) {
        if ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        let pressed = |key| ui.input(|i| i.key_pressed(key));
        if pressed(egui::Key::ArrowDown) || pressed(egui::Key::J) {
            self.selected = (self.selected + 1).min(self.mails.len().saturating_sub(1));
        }
        if pressed(egui::Key::ArrowUp) || pressed(egui::Key::K) {
            self.selected = self.selected.saturating_sub(1);
        }
        if pressed(egui::Key::Enter)
            && let Some(folder) = suggestion
        {
            self.run_action(Action::MoveTo(folder));
        }
        // "I" is the keyboard way to the first action that reads the mail onto the inventory list.
        if pressed(egui::Key::I)
            && let Some(name) = self.inventory_action()
        {
            self.toggle_tag(self.selected, &name);
        }
        if pressed(egui::Key::S) {
            self.run_action(Action::Skip);
        }
        if pressed(egui::Key::U) {
            self.step_history(false);
        }
    }

    /// Strg+Z and Strg+Y. While text is being typed they belong to the text field.
    fn handle_undo_keys(&mut self, ui: &egui::Ui) {
        if ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        for (key, redo) in [(egui::Key::Z, false), (egui::Key::Y, true)] {
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, key)) {
                self.step_history(redo);
            }
        }
    }

    /// Takes the newest change back (or does it again) and selects the mail it was about.
    fn step_history(&mut self, redo: bool) {
        let selected = self.mails.get(self.selected).map(|m| m.id.clone());
        let result = if redo { self.session.redo() } else { self.session.undo() };
        match result {
            Ok((mail_id, note)) => {
                self.message = note;
                self.price_buffers.clear();
                self.edit_before = None;
                self.reload();
                let find = |id: &str| self.mails.iter().position(|m| m.id == id);
                if let Some(index) = find(&mail_id).or_else(|| selected.as_deref().and_then(find)) {
                    self.selected = index;
                }
            }
            Err(err) => self.fail(Level::Warning, err.to_string()),
        }
    }

    fn show_mailbox(&mut self, ui: &mut egui::Ui) {
        let selected = self.mails.get(self.selected).cloned();
        if let Some(m) = &selected
            && self.shown_mail != m.id
        {
            self.shown_mail.clone_from(&m.id);
            // Show the PDF first: the first attachment is often a logo or signature picture.
            self.pdf_attachment = m.attachments.iter().position(|a| a.data.is_some()).unwrap_or(0);
            self.pdf_page = 0;
        }
        // The rules are only run for the move suggestion when Enter is pressed ...
        let suggestion = if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            selected.as_ref().and_then(|m| self.cached_assess(m).1.folder)
        } else {
            None
        };
        self.handle_shortcuts(ui, suggestion);
        // ... and the mail is only read for the inventory when it carries the tag for that.
        let selected = self.mails.get(self.selected).cloned();
        let wants_inventory = selected.as_ref().is_some_and(|m| self.session.wants_inventory(&m.id));
        let inventory_action = self.inventory_action();
        let analysis = selected
            .as_ref()
            .filter(|_| wants_inventory)
            .map(|m| self.cached_assess(m));

        let height = (ui.available_height() - 8.0).max(160.0);
        // The list keeps a fixed width (all tags in one line), so the tags never wrap; the other two
        // columns share what is left. Only when those would get too narrow (half a screen) does the
        // list give up some of its width, so that nothing sticks out of the window.
        let gap = ui.spacing().item_spacing.x;
        let total = ui.available_width();
        let narrow = total < MAIL_LIST_WIDTH + FOLDER_WIDTH + 2.0 * MIN_COLUMN + 40.0;
        let (folder_width, min_column) = if narrow {
            (NARROW_FOLDER_WIDTH, 132.0)
        } else {
            (FOLDER_WIDTH, MIN_COLUMN)
        };
        let fixed = folder_width + 4.0 * gap + COLUMN_GRIP;
        let list_width = MAIL_LIST_WIDTH.min(total - 2.0 * min_column - fixed);
        // Between the preview and the inventory column sits a grip the width of a few pixels.
        let rest = (total - list_width - fixed).max(2.0 * min_column);
        let preview_width = (rest * self.column_split).clamp(min_column, rest - min_column);
        let inventory_width = rest - preview_width;
        // A row of columns is only as high as a line unless the columns are given their height.
        let column_height = ui.available_height();
        // A position the person clicked in the inventory column: (index among the mail's rows, description, strike?).
        let mut strike: Option<(usize, String, bool)> = None;
        ui.horizontal_top(|ui| {
            let column = |ui: &mut egui::Ui, width: f32, add: &mut dyn FnMut(&mut egui::Ui)| {
                ui.allocate_ui_with_layout(
                    egui::vec2(width, column_height),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(width);
                        ui.set_max_width(width);
                        add(ui);
                    },
                );
            };
            column(ui, list_width, &mut |ui| self.show_mail_list(ui, height));
            column(ui, folder_width, &mut |ui| self.show_folders(ui, height));
            let Some(mail) = selected else {
                return;
            };
            column(ui, preview_width, &mut |ui| self.show_original(ui, &mail, height));
            let (grip, response) = ui.allocate_exact_size(egui::vec2(COLUMN_GRIP, column_height), egui::Sense::drag());
            let response = response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            if response.dragged() {
                self.column_split = ((preview_width + response.drag_delta().x) / rest).clamp(0.2, 0.8);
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
                .vline(grip.center().x, grip.y_range(), egui::Stroke::new(1.0, line));
            // Three little dots in the middle show that it can be dragged.
            let middle = grip.center().y.min(grip.top() + height / 2.0);
            for dy in [-8.0, 0.0, 8.0] {
                ui.painter()
                    .circle_filled(egui::pos2(grip.center().x, middle + dy), 1.5, line);
            }
            column(ui, inventory_width, &mut |ui| match &analysis {
                Some(_) => {
                    let rows: Vec<InventoryItem> = self
                        .session
                        .inventory
                        .items
                        .iter()
                        .filter(|i| i.mail_id == mail.id)
                        .cloned()
                        .collect();
                    if let Some(index) = Self::show_analysis(ui, &mail, &rows, height) {
                        strike = Some((index, rows[index].description.clone(), !rows[index].skipped));
                    }
                }
                None => Self::show_not_marked(ui, inventory_action.as_deref()),
            });
        });
        if let Some((index, description, skipped)) = strike
            && let Some(mail) = self.mails.get(self.selected).cloned()
        {
            let action = Action::SetItemSkipped {
                index,
                description,
                skipped,
            };
            self.message = match self.session.act(&mail, action) {
                Ok(entry) => format!("{} - {}", mail.subject, entry.note),
                Err(err) => {
                    self.session.report(Level::Error, err.to_string(), None);
                    err.to_string()
                }
            };
        }
    }

    /// Keeps the dividers in this file (the app chooses it at start; tests choose their own).
    pub fn set_layout_file(&mut self, path: &std::path::Path) {
        self.layout_path = Some(path.to_path_buf());
    }

    /// Reads the saved position of the dividers; a missing or damaged file leaves the defaults.
    pub fn load_layout(&mut self) {
        let Some(path) = &self.layout_path else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        if let Ok(layout) = serde_json::from_str::<serde_json::Value>(&text) {
            let get = |key: &str| layout.get(key).and_then(serde_json::Value::as_f64).map(|v| v as f32);
            if let Some(v) = get("split").filter(|v| (0.15..=0.85).contains(v)) {
                self.split = v;
            }
            if let Some(v) = get("column_split").filter(|v| (0.2..=0.8).contains(v)) {
                self.column_split = v;
            }
        }
    }

    /// Keeps the position of the dividers; called when a drag ends.
    pub fn save_layout(&self) {
        if let Some(path) = &self.layout_path {
            let json = serde_json::json!({ "split": self.split, "column_split": self.column_split });
            let _ = std::fs::write(path, json.to_string());
        }
    }

    /// `Session::assess`, remembered for the open mail: reading a large invoice takes a moment, and
    /// the window is redrawn many times a second. The reading is repeated when the mail or the
    /// rules change.
    fn cached_assess(&mut self, mail: &Mail) -> (Invoice, Verdict) {
        let rules_json = self.session.rules.to_json();
        if let Some(c) = &self.analysis_cache
            && c.mail_id == mail.id
            && c.rules_json == rules_json
        {
            return c.result.clone();
        }
        let result = self.session.assess(mail);
        self.analysis_cache = Some(AnalysisCache {
            mail_id: mail.id.clone(),
            rules_json,
            result: result.clone(),
        });
        result
    }

    /// Takes a row off the inventory list by striking it through: it stays with its mail, where the
    /// inventory column shows it with the red cross and a click takes it back. Goes through the
    /// session, so the decision is in the log.
    fn strike_row(&mut self, row: usize) {
        let Some(item) = self.session.inventory.items.get(row).cloned() else {
            return;
        };
        let index = self.session.inventory.items[..row]
            .iter()
            .filter(|i| i.mail_id == item.mail_id)
            .count();
        let action = Action::SetItemSkipped {
            index,
            description: item.description.clone(),
            skipped: true,
        };
        match self.mails.iter().find(|m| m.id == item.mail_id).cloned() {
            Some(mail) => {
                self.message = match self.session.act(&mail, action) {
                    Ok(entry) => format!("{} - {}", mail.subject, entry.note),
                    Err(err) => {
                        self.session.report(Level::Error, err.to_string(), None);
                        err.to_string()
                    }
                };
            }
            // The mail is not in this folder's list: the flag is set directly.
            None => {
                let before = self.session.inventory.items.clone();
                self.session.inventory.items[row].skipped = true;
                self.session.save_inventory();
                self.message = format!("Position gestrichen: {}", item.description);
                let message = self.message.clone();
                self.session
                    .remember_inventory(before, &item.mail_id, &item.description, &message);
            }
        }
    }

    /// The first action that reads a mail onto the inventory list.
    fn inventory_action(&self) -> Option<String> {
        let mut actions = self.session.actions.iter();
        actions.find(|a| a.effect == Effect::Inventory).map(|a| a.name.clone())
    }

    /// Clicks the action `name` of the mail at `index` of the list: on if it was off, off if it
    /// was on. What the action does happens right away.
    pub fn toggle_tag(&mut self, index: usize, name: &str) {
        let Some(mail) = self.mails.get(index).cloned() else {
            return;
        };
        self.message = match self.session.toggle_tag(&mail, name) {
            Ok(note) => format!("{} – {note}", mail.subject),
            Err(err) => {
                self.session.report(Level::Error, err.to_string(), None);
                err.to_string()
            }
        };
    }

    /// The message list: sender, subject, preview, date and the tags, like Outlook.
    fn show_mail_list(&mut self, ui: &mut egui::Ui, height: f32) {
        if self.mails.is_empty() {
            ui.weak("Keine Mails in diesem Ordner.");
        }
        // Rows keep this height; the one under the pointer grows over the next row (see `mail_row`).
        let row_height = 88.0;
        let count = self.mails.len();
        let mut clicked: Option<(usize, Option<String>)> = None;
        let prev_hot = self.hot_row;
        let mut hot_now = None;
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let mut blocked = false;
        // A solid scroll bar takes its own strip at the edge. A floating one lies over the rows, and
        // the selection and the hover highlight, which are painted later, would cover it.
        ui.scope(|ui| {
            ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
            egui::ScrollArea::vertical()
                .id_salt("mails")
                .max_height(height)
                .show_rows(ui, row_height, count, |ui, range| {
                    for i in range {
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
                            RowClick::Row => clicked = Some((i, None)),
                            RowClick::Tag(tag) => clicked = Some((i, Some(tag))),
                        }
                    }
                });
        });
        self.hot_row = hot_now;
        if let Some((i, tag)) = clicked {
            self.selected = i;
            if let Some(tag) = tag {
                self.toggle_tag(i, &tag);
            }
        }
    }

    /// The mail as it arrived: header, text and the PDF page, so it can be compared with what the
    /// program read out of it.
    fn show_original(&mut self, ui: &mut egui::Ui, mail: &Mail, height: f32) {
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
            .show(ui, |ui| {
                if !mail.body.trim().is_empty() {
                    ui.label(&mail.body);
                } else {
                    ui.weak("(Mail ohne Text)");
                }
            });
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
    fn show_attachment(&mut self, ui: &mut egui::Ui, mail: &Mail) {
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
    fn show_page(&mut self, ui: &mut egui::Ui, texture: &egui::TextureHandle, text: &pdf::PageText, column: f32) {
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
    fn copy_pdf_selection(&mut self, ctx: &egui::Context) {
        let (Some((a, b)), Some((_, text))) = (self.pdf_selection, &self.pdf_text) else {
            return;
        };
        let copied = text.text(a, b);
        if !copied.is_empty() {
            self.message = format!("Kopiert: {}", clip_chars(&copied.replace('\n', " "), 80));
            ctx.copy_text(copied);
        }
    }

    /// The right column of a mail that is not marked for the inventory: nothing is read from it.
    fn show_not_marked(ui: &mut egui::Ui, inventory_action: Option<&str>) {
        ui.label(egui::RichText::new("Inventar").size(18.0).strong());
        ui.separator();
        ui.weak(match inventory_action {
            Some(name) => format!(
                "Diese Mail ist nicht zum Inventarisieren markiert, deshalb wird nichts aus ihr gelesen. \
                 Mit der Aktion \"{name}\" (oder der Taste I) wird sie gelesen und ins Inventar aufgenommen."
            ),
            None => "Keine Aktion nimmt Mails ins Inventar auf (Reiter Aktionen).".into(),
        });
    }

    /// The editor for the person's actions. Changes count once they are saved.
    fn show_actions(&mut self, ui: &mut egui::Ui) {
        ui.weak(
            "Eine Aktion ist eine Marke an der Mail, die etwas auslöst. Weiterleiten schickt nichts ab: \
             Es legt einen Entwurf im Ordner \"ausgang\" ab, den Sie im Mailprogramm öffnen und senden.",
        );
        let draft = self.action_draft.get_or_insert_with(|| {
            let actions = self.session.actions.iter();
            actions.map(|a| (Some(a.name.clone()), a.clone())).collect()
        });
        let mut remove = None;
        egui::ScrollArea::vertical()
            .max_height((ui.available_height() - 40.0).max(80.0))
            .show(ui, |ui| {
                for (i, (_, action)) in draft.iter_mut().enumerate() {
                    ui.push_id(i, |ui| {
                        ui.horizontal(|ui| {
                            ui.color_edit_button_srgb(&mut action.color);
                            ui.add(egui::TextEdit::singleline(&mut action.name).desired_width(200.0))
                                .on_hover_text("Name");
                            let label = |e: &Effect| match e {
                                Effect::Mark => "nur markieren",
                                Effect::Forward { .. } => "weiterleiten",
                                Effect::Inventory => "ins Inventar",
                            };
                            let title = ui.label("löst aus:").id;
                            let combo = egui::ComboBox::from_id_salt("effect")
                                .selected_text(label(&action.effect))
                                .show_ui(ui, |ui| {
                                    for effect in
                                        [Effect::Forward { to: String::new() }, Effect::Inventory, Effect::Mark]
                                    {
                                        let chosen = label(&action.effect) == label(&effect);
                                        if ui.selectable_label(chosen, label(&effect)).clicked() && !chosen {
                                            action.effect = effect;
                                        }
                                    }
                                });
                            combo.response.labelled_by(title);
                            if let Effect::Forward { to } = &mut action.effect {
                                let field = egui::TextEdit::singleline(to)
                                    .hint_text("E-Mail-Adresse")
                                    .desired_width(260.0);
                                ui.add(field).on_hover_text("Weiterleiten an");
                            }
                            if ui.button("Löschen").clicked() {
                                remove = Some(i);
                            }
                        });
                    });
                }
            });
        if let Some(i) = remove {
            draft.remove(i);
        }
        ui.horizontal(|ui| {
            if ui.button("Neue Aktion").clicked() {
                let action = ActionDef {
                    color: [110, 110, 110],
                    ..ActionDef::default()
                };
                draft.push((None, action));
            }
            if ui.button("Aktionen speichern").clicked() {
                let mut list: Vec<ActionDef> = draft.iter().map(|(_, a)| a.clone()).collect();
                for a in &mut list {
                    a.name = a.name.trim().to_string();
                    if let Effect::Forward { to } = &mut a.effect {
                        *to = to.trim().to_string();
                    }
                }
                let renames: Vec<(&str, &str)> = draft
                    .iter()
                    .zip(&list)
                    .filter_map(|((old, _), new)| old.as_deref().map(|old| (old, new.name.as_str())))
                    .collect();
                self.message = match self.session.set_actions(list.clone(), &renames) {
                    Ok(()) => {
                        for ((old, _), new) in draft.iter_mut().zip(&list) {
                            *old = Some(new.name.clone());
                        }
                        "Aktionen gespeichert".into()
                    }
                    Err(err) => {
                        self.session.report(Level::Warning, err.clone(), None);
                        err
                    }
                };
            }
            if ui.button("Verwerfen").clicked() {
                draft.clear();
                let actions = self.session.actions.iter();
                draft.extend(actions.map(|a| (Some(a.name.clone()), a.clone())));
            }
        });
    }

    /// What the program read from the mail and what went onto the inventory list for it.
    fn show_analysis(ui: &mut egui::Ui, mail: &Mail, rows: &[InventoryItem], height: f32) -> Option<usize> {
        let mut clicked = None;
        ui.label(egui::RichText::new("Positionen fürs Inventar").size(18.0).strong());
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("analysis")
            .max_height(height)
            .show(ui, |ui| {
                clicked = show_inventory_rows(ui, rows);
                ui.separator();
                for a in &mail.attachments {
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
        clicked
    }

    /// What is waiting to be done, grouped by what happens: where mails go and whom they are
    /// forwarded to.
    fn show_jobs(&mut self, ui: &mut egui::Ui) {
        let jobs = self.session.jobs();
        if jobs.is_empty() {
            ui.weak("Nichts vorgemerkt. Wählen Sie im Postfach einen Ordner oder eine Aktion.");
            return;
        }
        // (where the group stands, its heading, whether something is missing)
        let mut groups: BTreeMap<(u8, String), (bool, Vec<&Job>)> = BTreeMap::new();
        for job in &jobs {
            let (key, missing) = match &job.task {
                Task::Move { to, .. } => ((0, format!("Verschieben nach {}", folder_label(to))), false),
                Task::Action { name, effect } => match effect {
                    Effect::Forward { to } if to.trim().is_empty() => {
                        ((1, format!("Weiterleiten ({name}): keine Adresse hinterlegt")), true)
                    }
                    Effect::Forward { to } => ((1, format!("Weiterleiten an {} ({name})", to.trim())), false),
                    // Only forwards are jobs; the other actions work at once.
                    Effect::Inventory | Effect::Mark => continue,
                },
            };
            let group = groups.entry(key).or_default();
            group.0 = missing;
            group.1.push(job);
        }
        let mut remove = None;
        egui::ScrollArea::vertical()
            .id_salt("jobs")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for ((_, heading), (missing, jobs)) in &groups {
                    let mut text = egui::RichText::new(format!("{heading}  –  {} Mail(s)", jobs.len()))
                        .size(15.0)
                        .strong();
                    if *missing {
                        text = text.color(ORANGE);
                    }
                    ui.label(text);
                    for job in jobs {
                        ui.horizontal(|ui| {
                            ui.add_space(12.0);
                            let button = ui.button("Entfernen");
                            button.widget_info(|| {
                                let name = format!("Entfernen: {} – {heading}", job.subject);
                                egui::WidgetInfo::labeled(egui::Role::Button, true, name)
                            });
                            if button.clicked() {
                                remove = Some((*job).clone());
                            }
                            ui.add(egui::Label::new(&job.subject).truncate());
                        });
                    }
                    ui.add_space(10.0);
                }
            });
        if let Some(job) = remove {
            self.remove_job(&job);
        }
    }

    fn remove_job(&mut self, job: &Job) {
        match &job.task {
            Task::Move { .. } => {
                self.session.drop_move(&job.mail_id);
                self.message = format!("{} – wird nicht verschoben", job.subject);
            }
            Task::Action { name, .. } => {
                // Taking an action off needs the mail itself, wherever it is in the source.
                let folders = self.session.folders().unwrap_or_default();
                let mail = folders
                    .iter()
                    .filter_map(|f| self.session.list(f).ok())
                    .flatten()
                    .find(|m| m.id == job.mail_id);
                let Some(mail) = mail else {
                    self.fail(Level::Warning, format!("{} ist nicht in dieser Quelle", job.subject));
                    return;
                };
                self.message = match self.session.toggle_tag(&mail, name) {
                    Ok(note) => format!("{} – {note}", mail.subject),
                    Err(err) => {
                        self.session.report(Level::Error, err.to_string(), None);
                        err.to_string()
                    }
                };
            }
        }
    }

    fn show_rules(&mut self, ui: &mut egui::Ui) {
        let folders = self.session.folders().unwrap_or_default();
        ui.weak(
            "Alle Bedingungen müssen zutreffen. Mit | trennen Sie Alternativen (\"mahnung|erinnerung\"). \
             Groß-/Kleinschreibung ist egal. Regeln mit abgeleiteten Feldern laufen nach den Text-Regeln; \
             die erste passende Regel mit Ordner bestimmt den Ordner.",
        );
        let mut action = None;
        let count = self.session.rules.rules.len();
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (i, rule) in self.session.rules.rules.iter_mut().enumerate() {
                ui.push_id(i, |ui| {
                    if let Some(a) = edit_rule(ui, rule, i, count, &folders) {
                        action = Some((i, a));
                    }
                });
            }
        });
        match action {
            Some((i, RuleAction::Delete)) => {
                self.session.rules.rules.remove(i);
            }
            Some((i, RuleAction::Up)) if i > 0 => self.session.rules.rules.swap(i, i - 1),
            Some((i, RuleAction::Down)) if i + 1 < count => self.session.rules.rules.swap(i, i + 1),
            _ => {}
        }
        ui.horizontal(|ui| {
            if ui.button("Neue Regel").clicked() {
                self.session.rules.rules.push(Rule::default());
            }
            if ui.button("Regeln speichern").clicked() {
                self.message = match std::fs::write(RULES_FILE, self.session.rules.to_json()) {
                    Ok(()) => {
                        self.session.event("Regeln gespeichert", None);
                        format!("{RULES_FILE} gespeichert")
                    }
                    Err(err) => {
                        let text = format!("Speichern fehlgeschlagen: {err}");
                        self.session.report(Level::Error, text.clone(), None);
                        text
                    }
                };
            }
            if ui.button("Startvorlage laden").clicked() {
                self.session.rules = RuleSet::starter();
                self.message = "Startvorlage geladen (noch nicht gespeichert)".into();
            }
        });
    }

    /// The inventory list: dealer, dealer's article number, quantity, description and net price.
    /// Every cell can be corrected, and rows that do not belong (shipping) can be removed.
    fn show_inventory(&mut self, ui: &mut egui::Ui) {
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
        ui.label(format!(
            "{} Position(en) aus {} Rechnung(en)",
            self.session.inventory.listed().count(),
            groups.len()
        ));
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
                                let mut changed = ui
                                    .add_sized(
                                        [widths[2], row_h],
                                        egui::DragValue::new(&mut item.quantity).range(1..=99_999),
                                    )
                                    .labelled_by(heads[2])
                                    .changed();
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
                                        "Nimmt die Position aus der Liste. In der Mail-Ansicht steht sie \
                                         rot durchgestrichen und lässt sich dort zurücknehmen.",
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
        if ui.button("Als CSV speichern (inventar.csv)").clicked() {
            self.message = match std::fs::write("inventar.csv", self.session.inventory.to_csv()) {
                Ok(()) => {
                    self.session.event("Inventar als inventar.csv gespeichert", None);
                    "inventar.csv gespeichert".into()
                }
                Err(err) => {
                    let text = format!("Speichern fehlgeschlagen: {err}");
                    self.session.report(Level::Error, text.clone(), None);
                    text
                }
            };
        }
    }

    /// Once a correction in the inventory is finished (nothing focused, button up), says in the
    /// log what changed: once per field, not once per key.
    fn log_finished_edits(&mut self, ui: &egui::Ui) {
        let busy = ui.memory(|m| m.focused().is_some()) || ui.input(|i| i.pointer.any_down());
        if busy {
            return;
        }
        let Some(before) = self.edit_before.take() else {
            return;
        };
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

    /// Everything that happened, newest first, earlier runs included.
    fn show_log(&self, ui: &mut egui::Ui) {
        let log = &self.session.log;
        if log.is_empty() {
            ui.weak("Noch nichts passiert.");
            return;
        }
        let line_height = ui.text_style_height(&egui::TextStyle::Body);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, line_height, log.len(), |ui, range| {
                for e in range.map(|i| &log[log.len() - 1 - i]) {
                    let (word, color) = match e.level {
                        Level::Info => ("INFO", None),
                        Level::Warning => ("WARNUNG", Some(ui.visuals().warn_fg_color)),
                        Level::Error => ("FEHLER", Some(ui.visuals().error_fg_color)),
                    };
                    let mut line = format!("{}   {word}   {}", time_stamp(e.unix_time), describe(e));
                    if !e.subject.is_empty() {
                        line.push_str("   —   ");
                        line.push_str(&e.subject);
                    }
                    let mut text = egui::RichText::new(&line);
                    if let Some(color) = color {
                        text = text.color(color).strong();
                    }
                    // One line each, so the rows keep their height; the whole text is in the tooltip.
                    ui.add(egui::Label::new(text).truncate()).on_hover_text(&line);
                }
            });
    }

    /// The update section: what is going on, and the one button that moves it on.
    fn show_updates(&mut self, ui: &mut egui::Ui, commands: &mut Vec<Command>) {
        let status = self.updater.poll().clone();
        let mut restart = false;
        ui.horizontal(|ui| match &status {
            Status::Unavailable(_) | Status::UpToDate | Status::Idle | Status::Failed(_) => {
                if !matches!(status, Status::Unavailable(_)) && ui.button("Check for updates").clicked() {
                    self.updater.check();
                }
            }
            Status::Checking => {
                ui.spinner();
                ui.label("Checking for updates…");
            }
            Status::Available { version, .. } => {
                if ui.button(format!("Update to {version} and restart")).clicked() {
                    self.updater.download(true);
                }
            }
            Status::Downloading { version } => {
                ui.spinner();
                ui.label(format!("Downloading {version}…"));
            }
            Status::Ready { version } => {
                if ui.button(format!("Restart to finish update to {version}")).clicked() {
                    restart = true;
                }
            }
            Status::Restarting => {
                ui.label("Restarting…");
            }
        });
        match &status {
            Status::UpToDate => {
                ui.label("Programm ist aktuell.");
            }
            Status::Failed(why) => {
                ui.colored_label(ui.visuals().error_fg_color, format!("Update failed: {why}"));
            }
            Status::Unavailable(why) => {
                ui.weak(format!("Updates off: {why}."));
            }
            _ => {}
        }
        if !matches!(status, Status::Unavailable(_)) {
            let mut at_start = self.state.check_updates_at_start;
            if ui
                .checkbox(&mut at_start, "Check for updates when Mailstash starts")
                .changed()
            {
                commands.push(Command::SetCheckUpdatesAtStart(at_start));
            }
        }
        if restart {
            self.updater.install_and_restart();
        }
        if matches!(self.updater.status(), Status::Restarting) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

enum RuleAction {
    Delete,
    Up,
    Down,
}

fn paid_label(paid: Option<PaidStatus>) -> &'static str {
    match paid {
        None => "(nicht ändern)",
        Some(PaidStatus::Paid) => "bezahlt",
        Some(PaidStatus::Open) => "offen",
        Some(PaidStatus::Unknown) => "unklar",
    }
}

/// One rule as an editable card. Returns what the person asked to do with the rule itself.
fn edit_rule(ui: &mut egui::Ui, rule: &mut Rule, index: usize, count: usize, folders: &[String]) -> Option<RuleAction> {
    let mut action = None;
    let title = format!("{}. {}", index + 1, rule.name);
    egui::CollapsingHeader::new(title)
        .id_salt(("rule", index))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.checkbox(&mut rule.enabled, "aktiv");
                let label = ui.label("Name");
                ui.text_edit_singleline(&mut rule.name).labelled_by(label.id);
                if ui.add_enabled(index > 0, egui::Button::new("Hoch")).clicked() {
                    action = Some(RuleAction::Up);
                }
                if ui.add_enabled(index + 1 < count, egui::Button::new("Runter")).clicked() {
                    action = Some(RuleAction::Down);
                }
                if ui.button("Löschen").clicked() {
                    action = Some(RuleAction::Delete);
                }
            });
            ui.strong("Wenn");
            let mut remove = None;
            for (c, cond) in rule.conditions.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt(("field", index, c))
                        .selected_text(cond.field.label())
                        .show_ui(ui, |ui| {
                            for f in Field::ALL {
                                ui.selectable_value(&mut cond.field, f, f.label());
                            }
                        });
                    egui::ComboBox::from_id_salt(("op", index, c))
                        .selected_text(cond.op.label())
                        .show_ui(ui, |ui| {
                            for o in [Op::Contains, Op::NotContains] {
                                ui.selectable_value(&mut cond.op, o, o.label());
                            }
                        });
                    let label = ui.label("Wert");
                    ui.text_edit_singleline(&mut cond.value).labelled_by(label.id);
                    if ui.button("Bedingung entfernen").clicked() {
                        remove = Some(c);
                    }
                });
            }
            if let Some(c) = remove {
                rule.conditions.remove(c);
            }
            if ui.button("Bedingung hinzufügen").clicked() {
                rule.conditions.push(Condition {
                    field: Field::Anything,
                    op: Op::Contains,
                    value: String::new(),
                });
            }
            ui.strong("Dann");
            ui.horizontal(|ui| {
                ui.label("Zahlstatus");
                egui::ComboBox::from_id_salt(("paid", index))
                    .selected_text(paid_label(rule.outcome.paid))
                    .show_ui(ui, |ui| {
                        for p in [None, Some(PaidStatus::Paid), Some(PaidStatus::Open)] {
                            ui.selectable_value(&mut rule.outcome.paid, p, paid_label(p));
                        }
                    });
                ui.checkbox(&mut rule.outcome.invoice, "ist Rechnung");
                ui.checkbox(&mut rule.outcome.reminder, "ist Mahnung");
                ui.checkbox(&mut rule.outcome.not_invoice, "Sonstiges (keine Rechnung)");
            });
            ui.horizontal(|ui| {
                let label = ui.label("Zielordner");
                let mut folder = rule.outcome.move_to.clone().unwrap_or_default();
                if ui.text_edit_singleline(&mut folder).labelled_by(label.id).changed() {
                    rule.outcome.move_to = if folder.trim().is_empty() { None } else { Some(folder) };
                }
                if !folders.is_empty() {
                    ui.menu_button("vorhandene Ordner", |ui| {
                        for f in folders {
                            if ui.button(f).clicked() {
                                rule.outcome.move_to = Some(f.clone());
                                ui.close();
                            }
                        }
                    });
                }
            });
        });
    action
}

/// The rows the inventory list has for the open mail, with the five fields that are kept.
fn show_inventory_rows(ui: &mut egui::Ui, items: &[InventoryItem]) -> Option<usize> {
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

/// A large ribbon button: a drawn icon above its name.
fn ribbon_button(ui: &mut egui::Ui, label: &str, hint: &str, icon: fn(&egui::Painter, egui::Rect)) -> egui::Response {
    let width = text_width(ui, std::iter::once(label), 64.0, 200.0) + 12.0;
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
    ui.painter().text(
        egui::pos2(rect.center().x, rect.bottom() - 11.0),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(13.0),
        visuals.text_color(),
    );
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    response.on_hover_text(hint).on_disabled_hover_text(hint)
}

/// An arrow bending back to the left.
fn undo_icon(painter: &egui::Painter, area: egui::Rect) {
    bent_arrow(painter, area, false);
}

/// The same arrow, mirrored.
fn redo_icon(painter: &egui::Painter, area: egui::Rect) {
    bent_arrow(painter, area, true);
}

fn bent_arrow(painter: &egui::Painter, area: egui::Rect, mirrored: bool) {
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
fn run_icon(painter: &egui::Painter, area: egui::Rect) {
    let (middle, size) = (area.center(), area.height() / 2.0);
    let points = vec![
        middle + egui::vec2(-size * 0.7, -size),
        middle + egui::vec2(size, 0.0),
        middle + egui::vec2(-size * 0.7, size),
    ];
    painter.add(egui::Shape::convex_polygon(points, OUTLOOK_BLUE, egui::Stroke::NONE));
}

/// Two arrows going round in a circle.
fn sync_icon(painter: &egui::Painter, area: egui::Rect) {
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

/// The width a text field needs for the longest of `texts`, between `min` and `max`.
fn text_width<'a>(ui: &egui::Ui, texts: impl Iterator<Item = &'a str>, min: f32, max: f32) -> f32 {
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

fn show_or_dash(text: &str) -> String {
    if text.trim().is_empty() {
        "-".into()
    } else {
        text.to_string()
    }
}

/// Date and time of a log entry in the computer's time zone.
fn time_stamp(unix_time: u64) -> String {
    i64::try_from(unix_time)
        .ok()
        .and_then(|secs| chrono::DateTime::from_timestamp(secs, 0))
        .map_or_else(
            || "?".into(),
            |t| t.with_timezone(&chrono::Local).format("%d.%m.%Y %H:%M:%S").to_string(),
        )
}

/// What happened, in words.
fn describe(entry: &LogEntry) -> String {
    match &entry.action {
        Action::MoveTo(folder) if !entry.note.starts_with("rückgängig") => {
            if entry.applied {
                format!("Verschoben nach {folder}")
            } else {
                format!("vorgemerkt: nach {folder}")
            }
        }
        _ => entry.note.clone(),
    }
}

/// One chip as drawn in a row.
struct Chip<'a> {
    action: &'a ActionDef,
    galley: Arc<egui::Galley>,
    rect: egui::Rect,
}

/// What a click in a list row hit.
enum RowClick {
    None,
    Row,
    Tag(String),
}

/// What `mail_row` needs to know besides the mail.
struct RowContext {
    selected: bool,
    /// The height of the row's slot in the list.
    height: f32,
    pointer: Option<egui::Pos2>,
    /// This row was the one under the pointer in the last frame, so its enlarged part is live.
    was_hot: bool,
    /// The row above is enlarged over this one and has the pointer: this row stays quiet.
    blocked: bool,
}

struct RowOut {
    click: RowClick,
    hot: bool,
    /// The pointer is in the part of this row that reaches over the next one.
    pointer_in_extension: bool,
}

/// One row of the message list, painted by hand so it can have several lines of different weight.
///
/// At rest it shows only the actions the person set, in full colour, in the usual row height. With the
/// pointer over it the row grows downwards over the next row and shows all tags, the unset ones
/// greyed out; a click on one sets it.
fn mail_row<'a>(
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
    let left = rect.left() + 12.0;
    let right = rect.right() - 8.0;
    let chip_top = rect.top() + 66.0;

    // Lay out every chip once: their height tells how far the row has to grow when all are shown.
    let probe = ui.painter().with_clip_rect(rect);
    let place = |items: &mut dyn Iterator<Item = &'a ActionDef>| {
        let (mut x, mut y) = (left, chip_top);
        let mut bottom = chip_top;
        let mut placed: Vec<Chip> = Vec::new();
        for action in items {
            let galley = probe.layout_no_wrap(action.name.clone(), egui::FontId::proportional(11.5), text_color);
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
    };
    let (all_chips, all_bottom) = place(&mut actions.iter());
    let extra = (all_bottom + 6.0 - rect.bottom()).max(0.0);
    let extension = egui::Rect::from_min_max(rect.left_bottom(), egui::pos2(rect.right(), rect.bottom() + extra));

    let inside = |r: egui::Rect| pointer.is_some_and(|p| visible.contains(p) && r.contains(p));
    let in_extension = was_hot && inside(extension);
    let hot = !blocked && (inside(rect) || in_extension);
    let grown = hot && extra > 0.0;

    let (chips, _) = if hot {
        (all_chips, 0.0)
    } else {
        // At rest only the set ones show.
        place(&mut actions.iter().filter(|a| active.contains(&a.name)))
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
    painter.text(
        egui::pos2(left, rect.top() + 43.0),
        egui::Align2::LEFT_TOP,
        clip_chars(&third, chars.saturating_sub(if assigned.is_some() { 0 } else { 14 })),
        egui::FontId::proportional(12.0),
        color,
    );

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
        None => RowClick::None,
        Some(pos) => match chips.iter().find(|c| c.rect.contains(pos)) {
            Some(c) => RowClick::Tag(c.action.name.clone()),
            None => RowClick::Row,
        },
    };
    RowOut {
        click,
        hot,
        pointer_in_extension: in_extension || (hot && inside(extension)),
    }
}

/// The display name of `Name <address>`, or the address itself.
fn sender_name(from: &str) -> String {
    let name = from.split('<').next().unwrap_or(from).trim().trim_matches('"').trim();
    if name.is_empty() {
        from.trim_matches(['<', '>']).to_string()
    } else {
        name.to_string()
    }
}

fn initials(from: &str) -> String {
    let name = sender_name(from);
    let mut letters: Vec<char> = name
        .split_whitespace()
        .filter_map(|w| w.chars().find(|c| c.is_alphanumeric()))
        .take(2)
        .collect();
    if letters.is_empty() {
        letters.push('?');
    }
    letters.iter().flat_map(|c| c.to_uppercase()).collect()
}

/// A stable colour per sender, like the round avatars in Outlook.
fn avatar_color(from: &str) -> egui::Color32 {
    const PALETTE: [egui::Color32; 6] = [
        egui::Color32::from_rgb(15, 108, 189),
        egui::Color32::from_rgb(0, 130, 120),
        egui::Color32::from_rgb(135, 100, 184),
        egui::Color32::from_rgb(194, 57, 179),
        egui::Color32::from_rgb(202, 80, 16),
        egui::Color32::from_rgb(73, 130, 5),
    ];
    let sum = from
        .bytes()
        .fold(0usize, |a, b| a.wrapping_mul(31).wrapping_add(usize::from(b)));
    PALETTE[sum % PALETTE.len()]
}

/// The first characters of the body on one line, as the list preview.
fn preview(body: &str) -> String {
    body.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clip_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let cut: String = text.chars().take(max.saturating_sub(1)).collect();
        format!("{cut}…")
    }
}

/// `2026-12-01 09:30` or `2026-12-01T09:30:00+01:00` as `01.12.2026`.
fn short_date(date: &str) -> String {
    let day = date.get(..10).unwrap_or(date);
    match day.split('-').collect::<Vec<_>>().as_slice() {
        [y, m, d] if y.len() == 4 => format!("{d}.{m}.{y}"),
        _ => date.to_string(),
    }
}

fn long_date(date: &str) -> String {
    let time = date.get(11..16).filter(|t| t.contains(':'));
    match time {
        Some(t) => format!("{} {t}", short_date(date)),
        None => short_date(date),
    }
}

/// Outlook-like look: blue selection, small corners, roomy buttons, light grey surfaces.
fn apply_style(ctx: &egui::Context) {
    ctx.all_styles_mut(|style| {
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

fn apply_theme(ctx: &egui::Context, theme: Theme) {
    apply_style(ctx);
    ctx.set_theme(match theme {
        Theme::System => egui::ThemePreference::System,
        Theme::Light => egui::ThemePreference::Light,
        Theme::Dark => egui::ThemePreference::Dark,
    });
}

impl eframe::App for MailstashApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| self.show(ui));
        mascot::show(ui.ctx());
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        storage.set_string(STORAGE_KEY, self.state.to_json());
    }
}

#[cfg(test)]
mod tests {
    use super::{find_default_source, startup_source};

    #[test]
    fn the_default_source_is_a_pst_first_then_an_eml_folder_else_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(find_default_source(dir.path()), None);
        std::fs::write(dir.path().join("a.eml"), "x").unwrap();
        assert_eq!(
            find_default_source(dir.path()),
            Some(dir.path().to_string_lossy().into_owned())
        );
        std::fs::write(dir.path().join("Backup.PST"), "x").unwrap();
        let found = find_default_source(dir.path()).unwrap();
        assert!(found.ends_with("Backup.PST"), "{found}");
        assert_eq!(find_default_source(&dir.path().join("fehlt")), None);
    }

    #[test]
    fn a_folder_with_all_mails_sorted_into_subfolders_is_still_a_source() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("Einkauf/Shops")).unwrap();
        assert_eq!(find_default_source(dir.path()), None);
        std::fs::write(dir.path().join("Einkauf/Shops/a.eml"), "x").unwrap();
        assert!(find_default_source(dir.path()).is_some());
    }

    #[test]
    fn a_debug_build_always_opens_the_data_set_and_a_normal_build_the_last_source() {
        let (last, set) = (Some("zuletzt".to_string()), Some("samples/echt/x.pst".to_string()));
        assert_eq!(
            startup_source(true, last.clone(), set.clone()),
            Some(("samples/echt/x.pst".into(), true))
        );
        assert_eq!(
            startup_source(false, last.clone(), set.clone()),
            Some(("zuletzt".into(), false))
        );
        // Without a data set a debug build falls back to the last source, and the field stays visible.
        assert_eq!(startup_source(true, last, None), Some(("zuletzt".into(), false)));
        assert_eq!(
            startup_source(false, None, set),
            Some(("samples/echt/x.pst".into(), false))
        );
        assert_eq!(startup_source(true, None, None), None);
    }
}
