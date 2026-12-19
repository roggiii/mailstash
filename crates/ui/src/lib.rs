//! The egui interface. All state changes go through [`mailstash_core::Command`].

// The submodules are parts of this module, split off for size: they share its imports.
#![allow(clippy::wildcard_imports)]

use std::collections::HashMap;
use std::sync::Arc;

use mailstash_core::actions::{ActionDef, Effect};
use mailstash_core::inventory::InventoryItem;
use mailstash_core::invoice::{Invoice, format_cents, parse_amount_cents};
use mailstash_core::mail::{EmlFolderBackend, Mail, MailBackend, MockBackend, create_demo_folder, demo_backend};
use mailstash_core::pdf;
use mailstash_core::session::{Action, Job, Level, LogEntry, Session, Task};
use mailstash_core::{Command, State, Theme};
use mailstash_update::{Config, Status, Updater, UreqHttp};
use std::collections::BTreeMap;

mod actions_tab;
mod agent_settings;
mod claude_app;
mod connection;
#[cfg(debug_assertions)]
mod debug_menu;
mod fake_server;
mod folders;
mod help_page;
mod html_view;
mod inventory_tab;
mod inventory_versions;
mod job_run;
mod jobs_tab;
mod live;
mod log_tab;
mod mail_cache;
mod mail_list;
mod mailbox;
pub mod mascot;
mod mcp;
mod mcp_server;
mod moved;
mod preview;
mod shell;
mod style;
mod switcher;
mod text;
mod update_popup;
mod widgets;
use actions_tab::*;
use connection::ConnectionDialog;
use folders::*;
use help_page::help_page;
use inventory_tab::{ItemForm, ListState};
use live::Live;
use mailbox::*;
pub use mcp::mcp_without_program;
pub use mcp_server::{MCP_KEY_FILE, MCP_PORT, McpServer};
use moved::Moved;
use style::*;
use switcher::Switcher;
use text::*;
use update_popup::UpdatePopup;
use widgets::*;

/// Key under which eframe stores the persisted [`State`].
const STORAGE_KEY: &str = "mailstash.state";

/// Where the decision log of an opened `.eml` folder is written (next to the program's working dir).
const LOG_FILE: &str = "mailstash-log.jsonl";
/// The same log as plain text, for reading outside the program.
const TEXT_LOG_FILE: &str = "mailstash-log.txt";
/// The tags the person has put on mails.
const TAGS_FILE: &str = "tags.json";
/// Where the dividers are kept: the split between mail and attachment, and between preview and inventory.
const LAYOUT_FILE: &str = "ansicht.json";
/// The inventory list, kept between runs.
const INVENTORY_FILE: &str = "inventar.json";
/// The person's actions (names, colours, what they do); each mailbox has its own.
const ACTIONS_FILE: &str = "aktionen.json";
/// How the mailbox is reached: no password, no token.
const CONNECTION_FILE: &str = "verbindung.json";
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
const FOOTER_HEIGHT: f32 = 40.0;
/// How long the progress bar is shown at least.
const BUSY_TIME: std::time::Duration = std::time::Duration::from_millis(800);
/// Height of the status line at the bottom. Fixed, so that nothing moves when a message comes or goes.
const FOOTER_LINE: f32 = 22.0;
/// What the keyboard sign in the status line shows.
const SHORTCUTS: &str =
    "I  Inventar\nS  überspringen\nU  rückgängig\nJ / K  wählen\nF9  synchronisieren\nStrg+Z / Strg+Y  zurück / wieder";

/// The description field in the inventory tab gets at most this width; longer text wraps.
const DESCRIPTION_MAX_WIDTH: f32 = 420.0;

/// How wide the mail list is, always: the chips of the three starting actions fit side by side in
/// one line. With more or longer actions they wrap, and the row under the pointer grows.
const MAIL_LIST_WIDTH: f32 = 370.0;
/// The least size of a question popup: they do not shrink to their text.
pub(crate) const POPUP_SIZE: egui::Vec2 = egui::vec2(480.0, 170.0);

/// In a question popup: leaves the room that pushes the row of buttons down to the bottom edge.
pub(crate) fn space_above_buttons(ui: &mut egui::Ui) {
    const BUTTON_ROW: f32 = 30.0;
    let used = ui.cursor().top() - ui.min_rect().top();
    ui.add_space((POPUP_SIZE.y - used - BUTTON_ROW).max(8.0));
}

/// The width of the draggable grip between the mail preview and the inventory column.
const COLUMN_GRIP: f32 = 8.0;

/// The least width of the preview and of the inventory column.
const MIN_COLUMN: f32 = 160.0;

/// The width of the folder column until the person drags it; in a narrow window it and the other
/// columns take less.
const FOLDER_WIDTH: f32 = 190.0;
const NARROW_FOLDER_WIDTH: f32 = 130.0;

/// The person's folders for the folder column, one path per line.
/// Where a debug build "forwards" to when an action names no address. `.invalid` is reserved: a
/// draft to it can never arrive anywhere.
const TEST_ADDRESS: &str = "test@example.invalid";

/// The menus of the menu bar and their submenus keep one width, whatever is in them (UI-design.md).
const MENU_WIDTH: f32 = 380.0;
/// Room for the update part of "Einstellungen", so that the menu keeps its size while the state of
/// the update changes.
const UPDATES_HEIGHT: f32 = 64.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Mailbox,
    Jobs,
    Actions,
    Inventory,
    Log,
}

/// A window is open that everything else has to wait for.
fn modal_open(ctx: &egui::Context) -> bool {
    ctx.memory(|m| m.top_modal_layer().is_some())
}

/// The application: settings, the mail session and the code that draws them.
pub struct MailstashApp {
    pub state: State,
    pub updater: Updater,
    /// The window that offers a new version.
    update_popup: UpdatePopup,
    pub session: Session,
    pub folder: String,
    pub mails: Vec<Mail>,
    pub selected: usize,
    pub tab: Tab,
    pub message: String,
    /// Where the demo mailbox lives.
    pub demo_dir: std::path::PathBuf,
    /// Whether tags, inventory and log are written to files; off without a window, as in tests.
    keep_files: bool,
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
    /// The same for a quantity.
    quantity_buffers: HashMap<usize, String>,
    /// What was read from the open mail, kept so that a redraw does not read it again.
    analysis_cache: Option<AnalysisCache>,
    /// The form for a position of one's own beside the open mail.
    item_form: ItemForm,
    /// How wide the rows of the mail list were last time: the chips wrap by it.
    row_width: f32,
    /// How much of the middle column the mail text takes (the rest is the attachment).
    pub split: f32,
    /// How much of the width right of the list the mail preview takes (the rest is the inventory).
    pub column_split: f32,
    /// How wide the folder column is, as the person dragged it; a narrow window shows less.
    pub folder_width: f32,
    /// Where the position of the two dividers is kept between runs (none in tests).
    layout_path: Option<std::path::PathBuf>,
    /// The question before jobs are run on a production mailbox is open.
    confirm_run: bool,
    /// Mails that are no longer where their job expects them.
    moved: Moved,
    /// Id and subject of the mails named by the warning before a run; `None` while it is not shown.
    unfiled_warning: Option<Vec<(String, String)>>,
    /// The row the mail list scrolls to in the next frame.
    scroll_to: Option<usize>,
    /// The rows of the mail list that were wholly visible in the last frame.
    pub rows_in_view: std::ops::Range<usize>,
    /// The selected row the list was last scrolled to.
    followed: usize,
    /// The HTML of the shown mail read into blocks, with the id of the mail.
    html_cache: Option<(String, Vec<html_view::Block>)>,
    /// Shows the text of a mail with HTML instead of the HTML.
    html_as_text: bool,
    /// The jobs that are being run in the background on a server mailbox.
    pub(crate) job_run: Option<job_run::JobRun>,
    /// The mail the pointer is on in the warning; its row is lit.
    pub hovered_unfiled: Option<String>,
    /// Mails whose rows are tinted red to point them out, and since when (`None` until the
    /// first frame).
    pub flash: Option<(Vec<String>, Option<f64>)>,
    /// How long the mark blinks when something outside asked for it; `None` for the program's own.
    flash_seconds: Option<f64>,
    mcp_server: Option<McpServer>,
    agent_settings_open: bool,
    /// Where the PDF versions of the inventory are kept (none in tests).
    pdf_dir: Option<std::path::PathBuf>,
    /// Opens a file outside the program.
    opener: fn(&std::path::Path) -> std::io::Result<()>,
    /// The server could not start: not tried again until it is switched off and on.
    mcp_failed: bool,
    /// Forwarding actions without an address get [`TEST_ADDRESS`], so that their jobs can be run.
    test_addresses: bool,
    /// The window for a new or changed action; `None` while it is closed.
    action_dialog: Option<ActionDialog>,
    /// The action whose removal is being asked about.
    delete_question: Option<String>,
    /// The window for the connection to the mailbox; `None` while it is closed.
    connection: Option<ConnectionDialog>,
    /// The mailboxes that are signed in, for changing between them.
    switcher: Switcher,
    /// The mailbox of last time is still to be opened.
    reopen: bool,
    /// The demo mailbox is to be read: counts the frames since it was asked for, so that the
    /// status line shows the progress bar before the window is busy reading.
    demo_loading: u8,
    /// Started with `--simulate_mails`: the invented mailboxes are offered in a release build too.
    simulating: bool,
    /// The test mails of the demo mailbox are what is shown.
    /// The program draws its own title bar, the window has none of Windows.
    pub(crate) own_title_bar: bool,
    pub(crate) demo_open: bool,
    /// When the progress bar was asked for; it stays for `BUSY_TIME`, so that a short load is seen.
    busy_since: Option<std::time::Instant>,
    /// What the bar says while only `busy_until` keeps it.
    busy_text: &'static str,
    /// Where sign-ins are kept: the store of the system, in tests only the memory.
    vault: Arc<dyn mailstash_connect::Vault>,
    /// The server mailbox while it is open.
    live: Option<Live>,
    /// Where the folders of the server mailboxes lie, for keeping their mails (none in tests).
    cache_root: Option<std::path::PathBuf>,
    /// Where the connection is saved (none in tests).
    connection_path: Option<std::path::PathBuf>,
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
            update_popup: UpdatePopup::default(),
            session: Session::new(Box::new(demo_backend())),
            folder: "Inbox".into(),
            mails: Vec::new(),
            selected: 0,
            tab: Tab::Mailbox,
            message: String::new(),
            demo_dir: "demo".into(),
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
            quantity_buffers: HashMap::new(),
            analysis_cache: None,
            item_form: ItemForm::default(),
            row_width: MAIL_LIST_WIDTH - 20.0,
            split: 0.5,
            column_split: 0.5,
            folder_width: FOLDER_WIDTH,
            keep_files: false,
            confirm_run: false,
            moved: Moved::default(),
            unfiled_warning: None,
            flash: None,
            flash_seconds: None,
            mcp_server: None,
            agent_settings_open: false,
            pdf_dir: None,
            opener: log_tab::open_with_system,
            mcp_failed: false,
            scroll_to: None,
            rows_in_view: 0..0,
            followed: 0,
            html_cache: None,
            html_as_text: false,
            job_run: None,
            hovered_unfiled: None,
            test_addresses: false,
            action_dialog: None,
            delete_question: None,
            connection: None,
            switcher: Switcher::default(),
            reopen: false,
            demo_loading: 0,
            simulating: false,
            own_title_bar: true,
            demo_open: false,
            busy_since: None,
            busy_text: "",
            vault: Arc::new(mailstash_connect::MemoryVault::default()),
            connection_path: None,
            live: None,
            cache_root: None,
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
            keep_files: true,
            state,
            updater,
            ..Self::default()
        };
        // The demo mails of `default` are for tests: an installed program starts empty.
        if !cfg!(debug_assertions) {
            app.session = Session::new(Box::new(MockBackend::new(&["Inbox"], Vec::new())));
            app.message = "Noch keine Mails: die Verbindung zum Postfach fehlt noch.".into();
        }
        if cfg!(debug_assertions) {
            app.use_test_address();
        }
        app.load_folders(std::path::Path::new(FOLDERS_FILE), cfg!(debug_assertions));
        app.layout_path = Some(LAYOUT_FILE.into());
        app.connection_path = Some(CONNECTION_FILE.into());
        // The working directory.
        app.cache_root = Some(std::path::PathBuf::new());
        app.vault = Arc::new(mailstash_connect::SystemVault);
        app.reopen = true;
        app.use_pdf_folder(inventory_versions::PDF_DIR);
        app.load_layout();
        // A debug build works on the demo mailbox.
        // Once a mailbox is set up, the test mails stay away: the program starts empty instead.
        let set_up = std::path::Path::new(CONNECTION_FILE).exists();
        if cfg!(debug_assertions) && !set_up {
            app.load_demo_later();
        }
        if set_up {
            app.session = Session::new(Box::new(MockBackend::new(&["Inbox"], Vec::new())));
            app.message = "Postfach öffnen: Einstellungen › Postfächer".into();
        }
        app.reload();
        app
    }

    /// Works on invented mails, whatever mailbox is set up: the start option `--simulate_mails`.
    pub fn simulate_mails(&mut self) {
        self.simulating = true;
        self.reopen = false;
        self.use_test_address();
        self.load_folders(std::path::Path::new(FOLDERS_FILE), true);
        self.load_demo_later();
    }

    /// Reads the demo mailbox in a moment: the next frames show the progress bar first.
    pub(crate) fn load_demo_later(&mut self) {
        self.demo_loading = 1;
        self.show_busy("Lade Testmails …");
    }

    /// Makes the status line show the bar for a moment, however short the work is.
    pub(crate) fn show_busy(&mut self, text: &'static str) {
        self.busy_since = Some(std::time::Instant::now());
        self.busy_text = text;
    }

    /// Whether the bar is still to be shown for the sake of the person's feedback.
    pub(crate) fn is_busy(&self) -> bool {
        self.demo_loading > 0 || self.busy_fraction() < 1.0
    }

    /// How full the bar is when it has nothing to count: it fills up over `BUSY_TIME`.
    pub(crate) fn busy_fraction(&self) -> f32 {
        self.busy_since.map_or(1.0, |since| {
            (since.elapsed().as_secs_f32() / BUSY_TIME.as_secs_f32()).min(1.0)
        })
    }

    /// Counts the frames of a requested demo load and does it when the bar has been drawn.
    pub(crate) fn poll_demo(&mut self, ctx: &egui::Context) {
        if self.demo_loading == 0 {
            return;
        }
        ctx.request_repaint();
        // The first frame draws the bar, the second one does the work.
        if self.demo_loading < 2 {
            self.demo_loading += 1;
            return;
        }
        self.demo_loading = 0;
        self.load_demo();
    }

    /// Re-reads the current folder from the mailbox.
    pub fn reload(&mut self) {
        self.mails = self.session.list(&self.folder).unwrap_or_default();
        self.selected = self.selected.min(self.mails.len().saturating_sub(1));
    }

    /// Opens a folder of `.eml` mails and keeps tags, inventory and log in files. Moves rename the
    /// mail files.
    fn open_folder(&mut self, path: &std::path::Path) {
        let folder = EmlFolderBackend::new(path);
        let backend: Result<Box<dyn MailBackend>, String> = folder
            .folders()
            .map(|_| Box::new(folder) as Box<dyn MailBackend>)
            .map_err(|e| e.to_string());
        match backend {
            Ok(backend) => {
                self.live = None;
                self.read_folders_file();
                self.start_session(backend, "", &path.display().to_string());
                self.demo_open = true;
                self.message = "Demo-Postfach geladen".into();
                self.report_file_problems();
            }
            Err(err) => self.fail(Level::Error, format!("Nicht lesbar: {err}")),
        }
    }

    /// Shows another source. Everything about it (actions, tags, inventory and its saved versions,
    /// log, drafts) is kept in `dir` ("" is the working directory), so open jobs are there again
    /// when the source is shown again.
    fn start_session(&mut self, backend: Box<dyn MailBackend>, dir: &str, name: &str) {
        let dir = std::path::Path::new(dir);
        self.session = if self.keep_files {
            if !dir.as_os_str().is_empty()
                && let Err(err) = std::fs::create_dir_all(dir)
            {
                self.fail(Level::Error, format!("Ordner {} nicht angelegt: {err}", dir.display()));
            }
            take_over_shared_actions(dir);
            if self.pdf_dir.is_some() {
                self.pdf_dir = Some(dir.join(inventory_versions::PDF_DIR));
            }
            Session::new(backend)
                .with_log_file(dir.join(LOG_FILE))
                .with_text_log(dir.join(TEXT_LOG_FILE), log_line)
                .with_tags_file(dir.join(TAGS_FILE))
                .with_inventory_file(dir.join(INVENTORY_FILE))
                .with_actions_file(dir.join(ACTIONS_FILE))
                .with_outbox(dir.join(OUTBOX))
        } else {
            let mut session = Session::new(backend);
            session.actions.clone_from(&self.session.actions);
            session
        };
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
        self.analysis_cache = None;
        self.action_dialog = None;
        self.delete_question = None;
        self.edit_before = None;
        // Nothing typed or asked about in the source before belongs to this one.
        self.price_buffers.clear();
        self.quantity_buffers.clear();
        self.moved = Moved::default();
        self.unfiled_warning = None;
        self.flash = None;
        self.session.event(format!("Geöffnet: {name}"), None);
        self.message = format!("Geöffnet: {name}");
        self.reload();
    }

    /// Says which of the files of the source could not be read.
    fn report_file_problems(&mut self) {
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
            self.message = format!("{} – Achtung: {problem}", self.message);
        }
    }

    /// The demo mailbox, a folder of `.eml` files to which own mails can be added; actions
    /// stay. Used by debug builds (also from their debug menu) and by `--simulate_mails`.
    fn load_demo(&mut self) {
        if let Err(err) = create_demo_folder(&self.demo_dir) {
            self.fail(Level::Error, format!("Demo-Ordner nicht angelegt: {err}"));
            return;
        }
        if self.keep_files {
            let dir = self.demo_dir.clone();
            self.analysis_cache = None;
            self.open_folder(&dir);
            return;
        }
        self.live = None;
        let actions = self.session.actions.clone();
        let backend = EmlFolderBackend::new(&self.demo_dir);
        self.session = Session::new(Box::new(backend));
        self.session.actions = actions;
        self.add_listed_folders();
        self.folder = "Inbox".into();
        self.demo_open = true;
        self.message = "Demo-Postfach geladen".into();
        self.analysis_cache = None;
        self.selected = 0;
        self.reload();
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

    /// Says that something is wrong, in the status line and in the log.
    fn fail(&mut self, level: Level, text: impl Into<String>) {
        self.message = text.into();
        self.session.report(level, self.message.clone(), None);
    }

    /// Fetches new mail into the open folder; the selected mail stays selected.
    pub fn receive(&mut self) {
        // A server is asked in the background.
        if self.live.is_some() {
            self.fetch_live(None);
            return;
        }
        self.show_busy("Synchronisiere …");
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

    /// Strg+Z and Strg+Y. While text is being typed they belong to the text field.
    fn handle_undo_keys(&mut self, ui: &egui::Ui) {
        if ui.ctx().egui_wants_keyboard_input() || modal_open(ui.ctx()) {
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
                self.quantity_buffers.clear();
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
}

impl eframe::App for MailstashApp {
    /// Also runs while the window is hidden, so a minimized program still answers.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.sync_mcp(ctx);
        self.serve_mcp();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        restore_lost_window(ui.ctx());
        if self.own_title_bar {
            egui::Panel::top("title_bar")
                .frame(egui::Frame::NONE)
                .exact_size(32.0)
                .show(ui, |ui| self.show_title_bar(ui));
        }
        egui::CentralPanel::default().show(ui, |ui| self.show(ui));
        if self.own_title_bar {
            shell::resize_edges(ui.ctx());
        }
        mascot::show(ui.ctx());
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        storage.set_string(STORAGE_KEY, self.state.to_json());
    }
}

/// Up to version 0.5 all mailboxes had one list of actions in the working directory. A mailbox
/// that was used then starts with a copy of it; a new one starts with the standard actions.
fn take_over_shared_actions(dir: &std::path::Path) {
    let own = dir.join(ACTIONS_FILE);
    let used = dir.join(LOG_FILE).exists() || dir.join(TAGS_FILE).exists();
    if used && !own.exists() {
        // Without the copy the mailbox shows the standard actions; the shared file stays.
        let _ = std::fs::copy(ACTIONS_FILE, own);
    }
}

/// A window that was closed while minimised is remembered as tiny and far off the screen. It is
/// put back to a usable size and place.
fn restore_lost_window(ctx: &egui::Context) {
    let (inner, outer, minimized) = ctx.input(|i| {
        let viewport = i.viewport();
        (viewport.inner_rect, viewport.outer_rect, viewport.minimized)
    });
    if minimized == Some(true) {
        return;
    }
    // The smallest size the window can be dragged to is 640 x 500: well below that it is broken.
    if inner.is_some_and(|r| r.width() < 320.0 || r.height() < 240.0) {
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(1400.0, 860.0)));
    }
    if outer.is_some_and(|r| r.left() < -10_000.0 || r.top() < -10_000.0) {
        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(80.0, 60.0)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> Box<dyn MailBackend> {
        let mail = Mail {
            id: "1".into(),
            folder: "Inbox".into(),
            subject: "Rechnung".into(),
            ..Mail::default()
        };
        Box::new(MockBackend::new(&["Inbox", "Ablage"], vec![mail]))
    }

    #[test]
    fn every_mailbox_keeps_its_own_jobs_actions_and_inventory_versions() {
        let root = tempfile::tempdir().unwrap();
        let (a, b) = (root.path().join("a"), root.path().join("b"));
        let (a, b) = (a.to_str().unwrap(), b.to_str().unwrap());
        let mut app = MailstashApp {
            keep_files: true,
            ..MailstashApp::default()
        };
        app.use_pdf_folder(inventory_versions::PDF_DIR);
        app.start_session(source(), a, "A");
        let standard = app.session.actions.clone();
        let mut own = standard.clone();
        own[0].name = "Nur in A".into();
        app.session.set_actions(own, &[]).unwrap();
        let mail = app.mails[0].clone();
        app.session.act(&mail, Action::MoveTo("Ablage".into())).unwrap();

        app.start_session(source(), b, "B");
        assert!(app.session.jobs().is_empty());
        assert_eq!(app.session.actions, standard);
        assert_eq!(app.pdf_dir, Some(std::path::Path::new(b).join("inventar")));

        app.start_session(source(), a, "A");
        assert_eq!(app.session.jobs().len(), 1, "the job is there again");
        assert_eq!(app.session.actions[0].name, "Nur in A");
        assert_eq!(app.pdf_dir, Some(std::path::Path::new(a).join("inventar")));
    }
}
