//! The event loop, and what each key does.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Position, Rect};
use serde_json::json;
use zeroize::Zeroizing;

use crate::clip::{Clip, Route};
use crate::door::{self, Ask, Door};
use crate::editor::{Editor, Slot};
use crate::engine::{self, ImportPreview, Secret, Unlock, Wiped};
use crate::settings::{self, Look, Setting};
use crate::draw::Hit;
use crate::generator::{Generator, Knob, Mode};
use crate::handover::{HandoverUi, Step};
use crate::held;
use crate::input::Input;
use crate::link::{LinkUi, Role, Stage};
use crate::motion::Motion;
use crate::store::{self, Prefs, SYNCED};
use crate::theme::Theme;
use crate::vault::{CodeLook, HEALTH_GROUPS, Line, Pane, Tab, VaultUi};
use crate::{draw, vault};

pub mod access;

/// A short message at the bottom.
#[derive(Debug, Clone)]
pub struct Toast {
    pub text: String,
    pub level: Level,
    pub at: Instant,
}

/// How a message reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Good,
    Warn,
    Bad,
}

/// What the whole screen is.
#[derive(Debug)]
pub enum Screen {
    Door(Box<Door>),
    Vault(Box<VaultUi>),
}

/// What a prompt's answer is for.
#[derive(Debug, Clone)]
pub enum PromptFor {
    /// A new folder, and the items to move into it.
    NewFolder(Vec<String>),
    AddTag(Vec<String>),
    ImportPath,
    /// A KeePass database's key file, asked for before its password.
    ImportKeyFile(PathBuf),
    ImportPassword(PathBuf, Option<PathBuf>),
    ExportPath(String),
    ExportPassword(String, PathBuf),
    /// The export's password again: a typo in it would lock the copy for good.
    ConfirmExport(String, PathBuf, Wiped),
    /// Another copy of this vault, to merge in.
    MergePath,
    AttachAdd(String),
    AttachSave { id: String, blob: String, name: String },
    ShelfPassword,
    LockMinutes,
    ClipSeconds,
    RevealSeconds,
    TrashDays,
    HistoryLimit,
    GenLength,
    GenWords,
    VaultName,
    /// The template of the generator's pattern.
    GenPattern,
    /// Two passwords to hold against each other.
    CompareFirst,
    CompareSecond(Wiped),
    /// A step of changing what opens the vault.
    Access(access::Step),
    RenameTag(String),
    /// A folder's new name, by the folder's id.
    RenameFolder(String),
}

/// What a confirmation does on yes.
#[derive(Debug, Clone)]
pub enum Act {
    Trash(Vec<String>),
    Purge(Vec<String>),
    Export(String, PathBuf),
    Import,
    DeleteTag(String),
    /// Takes away a folder, by its id and name.
    DeleteFolder(String, String),
    RemoveFile { id: String, blob: String, name: String },
    /// Folds items into the one kept.
    Merge { keep: String, ids: Vec<String> },
    /// Has an item delete itself, this many ms from the answer.
    Destroy { id: String, after_ms: u64 },
    Access(access::Go),
    Panic,
}

/// What a pick is for.
#[derive(Debug, Clone)]
pub enum PickFor {
    NewKind,
    MoveFolder(Vec<String>),
    RemoveTag(Vec<String>),
    Color(Vec<String>),
    ExportFormat,
    /// Which of the marked items a merge keeps.
    MergeInto(Vec<String>),
    /// A check to list in Health or leave out; the list stays open for the next.
    HealthChecks,
    /// How often to be reminded to change an item's password.
    Reminder(String),
    /// When an item deletes itself.
    Destroy(String),
    /// A ready-made recipe for the generator.
    Preset,
    Access(access::List),
    /// A vault nested in this one, by its file.
    Nested,
}

/// A palette command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    New,
    Edit,
    Trash,
    Duplicate,
    Favourite,
    Pin,
    MoveFolder,
    AddTag,
    RemoveTag,
    RenameTag,
    DeleteTag,
    RenameFolder,
    DeleteFolder,
    RemoveLine,
    WifiCode,
    Color,
    Hide,
    Link,
    Merge,
    Mark,
    MarkAll,
    NewFolder,
    CopyPassword,
    CopyUsername,
    CopyCode,
    Import,
    Export,
    MergeFile,
    Attach,
    Shelf,
    Theme,
    Motion,
    Icons,
    SyncSettings,
    SkipLocal,
    SendItem,
    ReceiveItem,
    AddDevice,
    IntoApp,
    Nested,
    LeaveNested,
    LockAfter,
    ClearClipboard,
    Items,
    Codes,
    Generator,
    Health,
    Settings,
    RevealSeconds,
    RenameVault,
    ChangePassword,
    Rekey,
    Unlocks,
    Duress,
    Kit,
    Remind,
    Destroy,
    MakeLogin,
    Compare,
    Help,
    Lock,
    Panic,
    Quit,
}

/// Every palette command, with its words and key.
pub const COMMANDS: [(Command, &str, &str); 63] = [
    (Command::New, "New item", "n"),
    (Command::Edit, "Edit item", "e"),
    (Command::CopyPassword, "Copy password", "c"),
    (Command::CopyUsername, "Copy username", "u"),
    (Command::CopyCode, "Copy one-time code", "t"),
    (Command::Favourite, "Favorite or not", "f"),
    (Command::Pin, "Pin to the top or not", "p"),
    (Command::MoveFolder, "Move to folder", "m"),
    (Command::AddTag, "Add a tag", "+"),
    (Command::RemoveTag, "Remove a tag", "-"),
    (Command::RenameTag, "Rename a tag on every item", "R"),
    (Command::DeleteTag, "Delete a tag from every item", "D"),
    (Command::RenameFolder, "Rename a folder", "R"),
    (Command::DeleteFolder, "Remove a folder, not what is in it", "D"),
    (Command::WifiCode, "Show the Wi-Fi network's QR code", "w"),
    (Command::Color, "Color", ""),
    (Command::Hide, "Put on or take off the hidden shelf", ""),
    (Command::Mark, "Mark or unmark, to act on several", "space"),
    (Command::MarkAll, "Mark all listed, or none", ""),
    (Command::Link, "Link the marked items together", ""),
    (Command::Merge, "Merge the marked items into one", ""),
    (Command::Duplicate, "Duplicate item", "ctrl+d"),
    (Command::Attach, "Attach a file", "a"),
    (Command::RemoveLine, "Remove the picked file or link", "x"),
    (Command::Remind, "Remind me to change its password", ""),
    (Command::Destroy, "Have the item delete itself", ""),
    (Command::MakeLogin, "Make this code a login", ""),
    (Command::SendItem, "Send to a device: hand this item over by code", ""),
    (Command::Trash, "Move to the trash", "d"),
    (Command::NewFolder, "New folder", ""),
    (Command::Import, "Import from another app", ""),
    (Command::Export, "Export", ""),
    (Command::MergeFile, "Merge a file: a copy of this vault or a backup", ""),
    (Command::Shelf, "Open or close the hidden shelf", ""),
    (Command::Theme, "Theme", "ctrl+t"),
    (Command::Icons, "Nerd Font icons on or off", ""),
    (Command::Motion, "Animations on or off", ""),
    (Command::SyncSettings, "Sync settings with the vault on or off", ""),
    (Command::SkipLocal, "Leave local addresses out of Health or not", ""),
    (Command::ReceiveItem, "Receive an item another device sends", ""),
    (Command::AddDevice, "Add a new device: send this vault to it", ""),
    (Command::IntoApp, "Keep this vault in the WM Pass app on this computer", ""),
    (Command::Nested, "Open a vault nested in this one", "ctrl+o"),
    (Command::LeaveNested, "Go back to the vault this one is in", "ctrl+o"),
    (Command::LockAfter, "Lock after…", ""),
    (Command::ClearClipboard, "Clear the clipboard after…", ""),
    (Command::RevealSeconds, "Hide a shown secret after…", ""),
    (Command::RenameVault, "Rename the vault", ""),
    (Command::ChangePassword, "Change the vault password", ""),
    (Command::Rekey, "Change the vault password and rekey", ""),
    (Command::Unlocks, "Unlock methods: passwords and key files", ""),
    (Command::Duress, "Duress: a password that locks or wipes, or a decoy vault", ""),
    (Command::Kit, "Emergency kit: shares for people you trust", ""),
    (Command::Compare, "Compare two passwords", ""),
    (Command::Items, "Go to Items", "1"),
    (Command::Codes, "Go to Codes", "2"),
    (Command::Generator, "Go to Generator", "3"),
    (Command::Health, "Go to Health", "4"),
    (Command::Settings, "Go to Settings", "5"),
    (Command::Help, "Keys", "?"),
    (Command::Lock, "Lock now", "ctrl+l"),
    (Command::Panic, "Lock and refuse passwords for an hour", ""),
    (Command::Quit, "Quit", "q"),
];

/// The colors an item can wear: the apps' twelve hues, by the names the terminal shows them under.
pub const HUES: [(&str, &str); 12] = [
    ("25", "Red"),
    ("55", "Orange"),
    ("85", "Yellow"),
    ("120", "Lime"),
    ("150", "Green"),
    ("180", "Teal"),
    ("210", "Cyan"),
    ("240", "Blue"),
    ("270", "Indigo"),
    ("300", "Purple"),
    ("330", "Pink"),
    ("355", "Rose"),
];

/// How often to be reminded of an old password, as the apps offer it.
const REMIND_DAYS: [u32; 4] = [30, 90, 180, 365];

/// How long from now an item can delete itself, in ms, and what each is called. Zero keeps it.
const DESTROY: [(u64, &str); 5] = [
    (0, "Keep it after all"),
    (3_600_000, "In an hour"),
    (24 * 3_600_000, "Tomorrow"),
    (7 * 24 * 3_600_000, "In a week"),
    (30 * 24 * 3_600_000, "In a month"),
];

/// Said while a password is worked on.
const WORKING: &str = "Working…";

/// "12", "1,200", and for more than anyone counts, "over a billion".
fn times(factor: f64) -> String {
    if factor >= 1e9 {
        return "over a billion".to_owned();
    }
    let digits = format!("{:.0}", factor.max(1.0));
    let mut out = String::new();
    for (n, ch) in digits.chars().enumerate() {
        if n > 0 && (digits.len() - n) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// "1 item", "3 items".
fn items(n: usize) -> String {
    if n == 1 { "1 item".to_owned() } else { format!("{n} items") }
}

/// Has each item list the others under Linked, keeping the links it had.
fn link_together(engine: &mut engine::Engine, ids: &[String]) -> Result<(), String> {
    for id in ids {
        let mut links = engine.detail(id)?.links;
        let before = links.len();
        for other in ids.iter().filter(|o| *o != id) {
            if !links.contains(other) {
                links.push(other.clone());
            }
        }
        if links.len() != before {
            engine.set_common(id, json!({"links": links}))?;
        }
    }
    Ok(())
}

/// Whether a folder already holds a vault, so a restore must not go there.
fn app_folder_has_vault(root: &std::path::Path) -> bool {
    crate::app_folder::names(root).is_ok_and(|names| !names.is_empty())
}

/// What the editor does after a key.
enum EditorDo {
    Stay,
    Close,
    Save,
}

/// Something drawn over the screen.
#[derive(Debug)]
pub enum Overlay {
    Help { scroll: u16 },
    /// Every theme, each shown on the whole screen as it is moved to. The saved one comes back
    /// unless another is kept.
    Themes { at: usize },
    Palette { input: Input, at: usize },
    Confirm { title: String, body: String, act: Act, danger: bool },
    Prompt { title: String, hint: String, input: Input, secret: bool, then: PromptFor },
    Pick { title: String, items: Vec<(String, String)>, at: usize, then: PickFor },
    Editor(Box<Editor>),
    Import(ImportPreview),
    /// Moving the vault to or from another device.
    Link(Box<LinkUi>),
    /// Handing one item to or from another device.
    Handover(Box<HandoverUi>),
    /// Bringing a vault here from a place its backups are kept.
    Restore(Box<crate::restore::RestoreUi>),
    /// A Wi-Fi network's code, for another phone's camera.
    WifiCode { ssid: String, qr: crate::join::Qr },
    /// Something to read, too long for a message at the bottom.
    Notice { title: String, body: Wiped, scroll: u16 },
}

impl Overlay {
    /// Which one it is, as a number: two of a kind look alike to what animates them.
    pub fn kind(&self) -> u8 {
        match self {
            Self::Help { .. } => 1,
            Self::Themes { .. } => 2,
            Self::Palette { .. } => 3,
            Self::Confirm { .. } => 4,
            Self::Prompt { .. } => 5,
            Self::Pick { .. } => 6,
            Self::Editor(_) => 7,
            Self::Import(_) => 8,
            Self::Link(_) => 9,
            Self::Restore(_) => 10,
            Self::WifiCode { .. } => 11,
            Self::Notice { .. } => 12,
            Self::Handover(_) => 13,
        }
    }
}

fn plural_items(n: usize) -> String {
    if n == 1 { "1 item".to_owned() } else { format!("{n} items") }
}

/// The palette's matches for what was typed, best first.
pub fn palette_matches(text: &str) -> Vec<(Command, &'static str, &'static str)> {
    let wanted = text.to_lowercase();
    let mut scored: Vec<(usize, (Command, &str, &str))> = COMMANDS
        .iter()
        .filter_map(|c| fuzzy(&c.1.to_lowercase(), &wanted).map(|score| (score, *c)))
        .collect();
    scored.sort_by_key(|(score, _)| *score);
    scored.into_iter().map(|(_, c)| c).collect()
}

/// A small fuzzy match: every typed character in order, scored by how spread out they are.
fn fuzzy(haystack: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    if let Some(at) = haystack.find(needle) {
        // Inside a word is a worse find than the start of one: "gen" is not for "emergency".
        let inside = haystack[..at].ends_with(char::is_alphanumeric);
        return Some(at + if inside { 50 } else { 0 });
    }
    let mut chars = haystack.char_indices();
    let (mut first, mut last) = (None, 0);
    for wanted in needle.chars() {
        let (at, _) = chars.find(|(_, c)| *c == wanted)?;
        first.get_or_insert(at);
        last = at;
    }
    Some(100 + last - first.unwrap_or(0))
}

/// The application.
#[derive(Debug)]
pub struct App {
    pub prefs: Prefs,
    pub theme: Theme,
    pub clip: Clip,
    pub screen: Screen,
    pub overlay: Option<Overlay>,
    pub toast: Option<Toast>,
    last_input: Instant,
    quit: bool,
    /// Work to do once the next frame shows that it is happening.
    deferred: Option<Ask>,
    /// What the last frame drew where, for the mouse.
    pub hits: Vec<(Rect, Hit)>,
    /// Where the overlay's part of `hits` begins, when one is open.
    pub overlay_from: Option<usize>,
    /// The last left click, to tell a double click.
    last_click: Option<(Position, Instant)>,
    /// Whether the last QR code drawn used big cells, for flipping its size.
    pub link_drew_big: bool,
    pub motion: Motion,
}

impl App {
    pub fn new(path: Option<PathBuf>) -> Self {
        let prefs = Prefs::load();
        let mut theme = Theme::pick(&prefs.theme);
        theme.g = crate::glyphs::Glyphs::pick(&prefs.icons);
        let mut door = Door::new(path.clone(), &prefs.recent);
        if let Some(path) = &path
            && !path.exists()
        {
            door.toggle_mode();
            door.path.set(&path.to_string_lossy());
            door.notice = Some("No vault there yet. Make one?".to_owned());
        }
        Self {
            prefs,
            theme,
            clip: Clip::new(),
            screen: Screen::Door(Box::new(door)),
            overlay: None,
            toast: None,
            last_input: Instant::now(),
            quit: false,
            deferred: None,
            hits: Vec::new(),
            overlay_from: None,
            last_click: None,
            link_drew_big: false,
            motion: Motion::default(),
        }
    }

    /// Opens straight onto moving a vault: waiting for it at `path`, or sending the one there.
    pub fn linking(role: Role, path: PathBuf) -> Self {
        let mut app = Self::new(if role == Role::Send { Some(path.clone()) } else { None });
        app.overlay = Some(Overlay::Link(Box::new(match role {
            Role::Receive => LinkUi::receive(path),
            Role::Send => LinkUi::send(path),
        })));
        app
    }

    /// For tests: an app over an open vault, with no clipboard and no saved preferences.
    #[cfg(test)]
    pub fn over(engine: Box<engine::Engine>) -> Self {
        Self {
            prefs: Prefs { motion: false, ..Prefs::default() },
            theme: crate::theme::NIGHT.ready(true),
            clip: Clip::none(),
            screen: Screen::Vault(Box::new(VaultUi::new(engine))),
            overlay: None,
            toast: None,
            last_input: Instant::now(),
            quit: false,
            deferred: None,
            hits: Vec::new(),
            overlay_from: None,
            last_click: None,
            link_drew_big: false,
            motion: Motion::default(),
        }
    }

    /// Time left before the vault locks itself, if it will.
    pub fn lock_in(&self) -> Option<Duration> {
        let minutes = self.prefs.lock_minutes;
        (minutes > 0).then(|| Duration::from_secs(u64::from(minutes) * 60).saturating_sub(self.last_input.elapsed()))
    }

    /// For tests: a mouse event, as if it happened.
    #[cfg(test)]
    pub fn mouse_for_test(&mut self, mouse: MouseEvent) {
        self.mouse(mouse);
    }

    /// For tests: one key, as if pressed.
    #[cfg(test)]
    pub fn key_for_test(&mut self, key: KeyEvent) {
        self.key(key);
    }

    /// For tests: as though no key had been pressed for this long. Answers whether the clock goes
    /// back that far.
    #[cfg(test)]
    pub fn idle_for_test(&mut self, time: Duration) -> bool {
        Instant::now().checked_sub(time).map(|then| self.last_input = then).is_some()
    }

    /// For tests: the slow work a key left for after the next frame.
    #[cfg(test)]
    pub fn finish_for_test(&mut self) {
        if let Some(ask) = self.deferred.take() {
            self.finish_door(ask);
        }
    }

    /// For tests: settings read from the vault, as when it opens.
    #[cfg(test)]
    pub fn pull_for_test(&mut self) {
        self.pull_settings();
    }

    pub fn say(&mut self, level: Level, text: impl Into<String>) {
        self.toast = Some(Toast { text: text.into(), level, at: Instant::now() });
    }

    /// Runs until quit.
    pub fn run(&mut self, terminal: &mut DefaultTerminal) -> std::io::Result<()> {
        let mut dirty = true;
        while !self.quit {
            if dirty {
                terminal.draw(|frame| draw::draw(frame, self))?;
                dirty = false;
            }
            if let Some(ask) = self.deferred.take() {
                self.finish_door(ask);
                dirty = true;
                continue;
            }
            let wait = if self.motion.running() { 16 } else { 250 };
            if event::poll(Duration::from_millis(wait))? {
                match event::read()? {
                    // Windows reports releases too; only presses do anything.
                    Event::Key(key) if key.kind != KeyEventKind::Release => {
                        self.last_input = Instant::now();
                        let slow = self.takes_a_moment(key);
                        if slow {
                            // Said at once: a message still fading in would not be seen.
                            self.say(Level::Info, WORKING);
                            let motion = std::mem::replace(&mut self.prefs.motion, false);
                            terminal.draw(|frame| draw::draw(frame, self))?;
                            self.prefs.motion = motion;
                        }
                        self.key(key);
                        if slow && self.toast.as_ref().is_some_and(|t| t.text == WORKING) {
                            self.toast = None;
                        }
                    }
                    Event::Mouse(mouse) => {
                        self.last_input = Instant::now();
                        self.mouse(mouse);
                    }
                    Event::Paste(text) => {
                        self.last_input = Instant::now();
                        let text = Zeroizing::new(text);
                        for ch in text.chars().filter(|c| *c != '\r') {
                            let code = if ch == '\n' { KeyCode::Enter } else { KeyCode::Char(ch) };
                            if code == KeyCode::Enter && !self.typing_multiline() {
                                continue;
                            }
                            self.key(KeyEvent::new(code, KeyModifiers::NONE));
                        }
                    }
                    _ => {}
                }
                dirty = true;
            }
            dirty |= self.tick() || self.motion.running();
        }
        self.clip.clear_now();
        if let Screen::Vault(_) = self.screen {
            self.lock("");
        }
        Ok(())
    }

    /// Whether a key starts work with the vault's password, which takes a second or more on
    /// purpose.
    fn takes_a_moment(&self, key: KeyEvent) -> bool {
        key.code == KeyCode::Enter
            && match &self.overlay {
                Some(Overlay::Prompt { then: PromptFor::Access(step), .. }) => step.is_slow(),
                Some(Overlay::Prompt { then: PromptFor::ShelfPassword, .. }) => true,
                Some(Overlay::Confirm { act: Act::Access(go), .. }) => go.is_slow(),
                _ => false,
            }
    }

    fn typing_multiline(&self) -> bool {
        match &self.overlay {
            Some(Overlay::Editor(editor)) => editor.rows.get(editor.at).is_some_and(|r| r.value.multiline),
            _ => false,
        }
    }

    /// Timers. Returns whether anything on screen changed.
    pub fn tick(&mut self) -> bool {
        held::tick();
        let mut changed = false;
        if self.clip.tick() {
            self.say(Level::Info, "Clipboard cleared");
            changed = true;
        }
        if let Some(Overlay::Link(link)) = &mut self.overlay {
            link.tick();
            // The spinner and the countdown move.
            changed = true;
        }
        if let Some(Overlay::Handover(ui)) = &mut self.overlay {
            // The countdown moves.
            ui.tick();
            changed = true;
        }
        if let Some(Overlay::Restore(ui)) = &mut self.overlay {
            // The spinner moves while the place is asked.
            changed |= ui.busy();
            if let Some(root) = ui.tick() {
                self.overlay = None;
                self.restored(&root);
                changed = true;
            }
        }
        if self.toast.as_ref().is_some_and(|t| t.at.elapsed() > Duration::from_secs(6)) {
            self.toast = None;
            changed = true;
        }
        if let Screen::Vault(ui) = &mut self.screen {
            let minutes = self.prefs.lock_minutes;
            if minutes > 0 && self.last_input.elapsed() >= Duration::from_secs(u64::from(minutes) * 60) {
                self.lock(&format!("Locked after {minutes} minutes without a key press"));
                return true;
            }
            // Zero leaves a shown secret until the item is left.
            let reveal_for = Some(self.prefs.reveal_seconds).filter(|s| *s > 0).map(|s| Duration::from_secs(u64::from(s.max(5))));
            let (redraw, news) = ui.tick(reveal_for);
            changed |= redraw;
            if std::mem::take(&mut ui.merged) {
                self.pull_settings();
            }
            if let Some(text) = news {
                let level = if text.contains("older") { Level::Warn } else { Level::Info };
                self.say(level, text);
                changed = true;
            }
        }
        // The countdowns in the status bar move every second.
        changed || self.clip.seconds_left().is_some() || matches!(self.screen, Screen::Vault(_))
    }

    /// The desktop app's vault follows the app's own timers, which stay on this computer.
    fn follow_app_timers(&mut self, root: &std::path::Path) {
        let (lock, clip, reveal) = crate::app_folder::app_timers(root);
        if let Some(seconds) = lock {
            // The app's never is below zero, and the terminal's is zero. The app's own zero locks
            // almost at once, for which the shortest time here is the nearest.
            self.prefs.lock_minutes = match u64::try_from(seconds) {
                Err(_) => 0,
                Ok(seconds) => u32::try_from(seconds.div_ceil(60)).unwrap_or(u32::MAX).clamp(1, 24 * 60),
            };
        }
        if let Some(seconds) = clip {
            self.prefs.clip_seconds = u32::try_from(seconds).unwrap_or(u32::MAX).min(3600);
        }
        if let Some(seconds) = reveal {
            self.prefs.reveal_seconds = u32::try_from(seconds).unwrap_or(u32::MAX).min(store::REVEAL_MOST);
        }
    }

    // ---- settings that follow the vault ----

    fn syncs(&self, key: &str) -> bool {
        self.prefs.sync_settings && !self.prefs.sync_skip.iter().any(|skipped| skipped == key)
    }

    /// Takes the settings other devices left in the vault, then leaves any this terminal has
    /// changed that the vault has never held, but for the reveal time older versions saved unasked.
    fn pull_settings(&mut self) {
        if !self.prefs.sync_settings {
            return;
        }
        let Screen::Vault(ui) = &mut self.screen else { return };
        let Ok(held) = ui.engine.synced_settings() else { return };
        let defaults = Prefs::default();
        let mut changed = Vec::new();
        let mut missing = serde_json::Map::new();
        for key in SYNCED {
            if !self.syncs(key) {
                continue;
            }
            let Some(value) = held.get(key) else {
                let old = key == "reveal_seconds" && self.prefs.reveal_seconds == store::REVEAL_OLD;
                if !old && self.prefs.synced(key) != defaults.synced(key) {
                    missing.insert(key.to_owned(), self.prefs.synced(key));
                }
                continue;
            };
            if self.prefs.take_synced(key, value) {
                changed.push(key);
            }
        }
        self.prefs.save();
        self.apply_synced(&changed);
        if let Screen::Vault(ui) = &mut self.screen {
            let _ = ui.engine.sync_settings(missing);
        }
    }

    /// Brings the screen in step with settings that changed, by their keys.
    fn apply_synced(&mut self, changed: &[&str]) {
        for key in changed {
            match *key {
                "tui_theme" => self.saved_theme(),
                "tui_icons" => self.theme.g = crate::glyphs::Glyphs::pick(&self.prefs.icons),
                _ => {}
            }
        }
        let Screen::Vault(ui) = &mut self.screen else { return };
        ui.code_look = CodeLook {
            hidden: self.prefs.code_hidden,
            by_name: self.prefs.code_sort == "name",
            next: self.prefs.code_next,
            groups: self.prefs.code_groups,
        };
        ui.health_hidden.clone_from(&self.prefs.health_hidden);
        // What is being made on the Generator tab is left alone; a new start is for next time.
        if ui.tab != Tab::Generator && changed.iter().any(|key| key.starts_with("gen_") && *key != "gen_show_bits") {
            ui.generator = Generator::from_prefs(&self.prefs);
        }
        if ui.tab == Tab::Codes {
            ui.refresh_codes();
        }
        if changed.iter().any(|key| matches!(*key, "health_ignored" | "health_skip_local")) {
            self.refresh_health();
        } else {
            ui.settle_health();
        }
    }

    /// Changes a setting that follows the vault.
    fn set_synced(&mut self, key: &str, value: &serde_json::Value) {
        if self.prefs.take_synced(key, value) {
            self.prefs.save();
            self.push_setting(key);
            self.apply_synced(&[key]);
        }
    }

    /// Works the health report out again, with what was ignored and whether local addresses
    /// count.
    fn refresh_health(&mut self) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        ui.health = ui.engine.health(&self.prefs.ignored_checks(), self.prefs.health_skip_local).ok();
        ui.health_ignored.clone_from(&self.prefs.health_ignored);
        ui.settle_health();
    }

    /// Leaves one setting in the vault for the other devices, if this terminal lets it go.
    fn push_setting(&mut self, key: &str) {
        if !self.syncs(key) {
            return;
        }
        let mut values = serde_json::Map::new();
        values.insert(key.to_owned(), self.prefs.synced(key));
        if let Screen::Vault(ui) = &mut self.screen {
            let _ = ui.engine.sync_settings(values);
        }
    }

    /// Locks, back to the door.
    pub fn lock(&mut self, why: &str) {
        self.lock_with(why, engine::Engine::lock);
    }

    fn lock_with(&mut self, why: &str, lock: impl FnOnce(engine::Engine)) {
        self.clip.clear_now();
        if matches!(self.overlay, Some(Overlay::Themes { .. })) {
            self.saved_theme();
        }
        self.overlay = None;
        let door = Door::new(None, &self.prefs.recent);
        if let Screen::Vault(ui) = std::mem::replace(&mut self.screen, Screen::Door(Box::new(door))) {
            let path = ui.engine.door_path().to_owned();
            let folder = ui.engine.held_folder();
            lock(*ui.engine);
            let mut why = why.to_owned();
            if folder.is_some_and(|folder| held::only_in_memory(Some(&folder))) {
                if !why.is_empty() {
                    why.push_str(". ");
                }
                why.push_str("The last change does not fit on the disk: leave this open until there is room");
            }
            if let Screen::Door(door) = &mut self.screen {
                door.path.set(&path.to_string_lossy());
                door.focus = door::Field::Password;
                if !why.is_empty() {
                    door.notice = Some(why);
                }
            }
        }
    }

    fn key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('c') {
            self.quit = true;
            return;
        }
        if self.overlay.is_some() {
            self.overlay_key(key);
            return;
        }
        match &mut self.screen {
            Screen::Door(door) => {
                if door.busy.is_some() {
                    return;
                }
                match door.key(key, &self.prefs.recent) {
                    Ask::Quit => self.quit = true,
                    Ask::Nothing => {}
                    Ask::Join => {
                        let path = door::join_target(if door.mode == door::Mode::Create { door.path.text() } else { "" });
                        self.overlay = Some(Overlay::Link(Box::new(LinkUi::receive(path))));
                    }
                    Ask::Restore => {
                        let into = crate::restore::default_target().filter(|root| !app_folder_has_vault(root));
                        self.overlay = Some(Overlay::Restore(Box::new(crate::restore::RestoreUi::new(into))));
                    }
                    Ask::Shares => self.start_recovery(),
                    ask => {
                        door.busy = Some(if ask == Ask::Create { "Making your vault…" } else { "Unlocking…" });
                        door.error = None;
                        self.deferred = Some(ask);
                    }
                }
            }
            Screen::Vault(_) => self.vault_key(key),
        }
    }

    /// Back at the door after a restore, ready for the vault's master password.
    fn restored(&mut self, root: &std::path::Path) {
        if let Screen::Door(door) = &mut self.screen {
            if door.mode == door::Mode::Create {
                door.toggle_mode();
            }
            door.path.set(&root.to_string_lossy());
            door.focus = door::Field::Password;
            door.error = None;
            door.notice = Some("Restored. Type the vault's master password to open it".to_owned());
        }
    }

    /// Runs the slow part of an unlock or create, after a frame saying so.
    fn finish_door(&mut self, ask: Ask) {
        let Screen::Door(door) = &mut self.screen else { return };
        door.busy = None;
        let path = store::expand(door.path.text());
        let device = self.prefs.device;
        let result = match ask {
            Ask::Create => {
                if door.password.text() != door.confirm.text() {
                    door.error = Some("Those passwords do not match".into());
                    door.confirm.clear();
                    door.focus = door::Field::Confirm;
                    return;
                }
                if let Some(why) = door::too_weak(door.password.text()) {
                    door.error = Some(why);
                    door.focus = door::Field::Password;
                    return;
                }
                let name = if door.name.is_empty() { "Personal".to_owned() } else { door.name.text().to_owned() };
                engine::create(&path, &name, door.password.text().as_bytes(), device).map(|e| (Box::new(e), None))
            }
            Ask::Unlock => {
                let key = if door.wants_key && !door.key_file.is_empty() {
                    match store::read(&store::expand(door.key_file.text())) {
                        Ok(bytes) => Some(Zeroizing::new(bytes)),
                        Err(e) => {
                            door.error = Some(e);
                            return;
                        }
                    }
                } else {
                    None
                };
                match engine::unlock(&path, door.password.text().as_bytes(), key.as_deref().map(Vec::as_slice), device) {
                    Ok(Unlock::Opened(engine, rollback)) => Ok((engine, rollback)),
                    Ok(Unlock::Wrong) => Err(if door.wants_key { "Wrong password or key file" } else { "Wrong password" }.to_owned()),
                    Ok(Unlock::NeedsKeyFile) => {
                        door.wants_key = true;
                        door.focus = door::Field::KeyFile;
                        door.error = Some("This vault also needs its key file".into());
                        return;
                    }
                    Ok(Unlock::NeedsHardware) => Err("This vault needs a hardware key. Open it in the desktop or phone app".into()),
                    Ok(Unlock::Waiting(at)) => Err(engine::waiting_text(at)),
                    Err(e) => Err(e),
                }
            }
            _ => return,
        };
        match result {
            Ok((engine, rollback)) => {
                door.wipe();
                self.enter(engine, rollback, &path);
            }
            Err(message) => {
                door.wipe();
                door.focus = door::Field::Password;
                door.error = Some(message);
            }
        }
    }

    /// Goes in to a vault that has just been opened from `path`.
    fn enter(&mut self, engine: Box<engine::Engine>, rollback: Option<(u64, u64)>, path: &std::path::Path) {
        self.prefs.remember(path);
        if let Some(root) = engine.app_folder() {
            self.follow_app_timers(root);
        }
        self.show_vault(engine, rollback, "unlocked");
    }

    /// Puts an open vault on screen from the start, with nothing of the one before it, and says
    /// what `came` of it.
    fn show_vault(&mut self, mut engine: Box<engine::Engine>, rollback: Option<(u64, u64)>, came: &str) {
        let name = engine.name.clone();
        let swept = engine.sweep();
        let put_back = engine.put_back();
        let mut ui = VaultUi::new(engine);
        ui.generator = Generator::from_prefs(&self.prefs);
        self.screen = Screen::Vault(Box::new(ui));
        self.apply_synced(&[]);
        self.pull_settings();
        match (rollback, swept) {
            (Some((seen, file)), _) => self.say(
                Level::Warn,
                format!("This copy is older than one seen here (revision {file}, seen {seen}). Check your sync"),
            ),
            (None, Err(e)) => self.say(Level::Warn, format!("What was due to be deleted is still there: {e}")),
            (None, Ok(0)) => self.say(Level::Good, format!("{name} {came}")),
            (None, Ok(n)) => self.say(Level::Good, format!("{name} {came}. {} due to be deleted went for good", items(n))),
        }
        if let Some(text) = put_back {
            let text = match rollback {
                Some((seen, file)) => format!("{text}. This copy is older than one seen here (revision {file}, seen {seen})"),
                None => text,
            };
            self.say(Level::Warn, text);
        }
    }

    /// Goes into a nested vault, or back out of it when `file` is `None`.
    fn trade_vault(&mut self, file: Option<&str>) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        let (rollback, came) = match file {
            Some(file) => match ui.engine.enter_nested(file) {
                Ok(rollback) => (rollback, "opened"),
                Err(e) => return self.say(Level::Bad, e),
            },
            None if ui.engine.leave_nested() => (None, "is open again"),
            None => return self.say(Level::Info, "This vault is not in another one"),
        };
        let door = Screen::Door(Box::new(Door::new(None, &self.prefs.recent)));
        if let Screen::Vault(ui) = std::mem::replace(&mut self.screen, door) {
            self.show_vault(ui.engine, rollback, came);
        }
    }

    fn vault_key(&mut self, key: KeyEvent) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);

        // Typing in a search box takes every key but the few that leave it.
        if ui.searching {
            match key.code {
                KeyCode::Esc => {
                    ui.searching = false;
                    ui.search.clear();
                    ui.refresh_list(None);
                }
                KeyCode::Enter | KeyCode::Down | KeyCode::Tab => {
                    ui.searching = false;
                    ui.pane = Pane::List;
                }
                _ => {
                    if ui.search.key(key) == crate::input::Edit::Changed {
                        ui.list.select(Some(0));
                        ui.refresh_list(None);
                    }
                }
            }
            return;
        }
        if ui.filtering_codes {
            match key.code {
                KeyCode::Esc => {
                    ui.filtering_codes = false;
                    ui.code_filter.clear();
                    ui.refresh_codes();
                }
                KeyCode::Enter | KeyCode::Down => ui.filtering_codes = false,
                _ => {
                    if ui.code_filter.key(key) == crate::input::Edit::Changed {
                        ui.refresh_codes();
                    }
                }
            }
            return;
        }

        match key.code {
            KeyCode::Char('l') if ctrl => return self.lock("Locked"),
            KeyCode::Char('k' | 'p') if ctrl => return self.open_palette(),
            KeyCode::Char(':') => return self.open_palette(),
            KeyCode::Char('t') if ctrl => return self.command(Command::Theme),
            KeyCode::Char('d') if ctrl => return self.command(Command::Duplicate),
            KeyCode::Char('o') if ctrl => {
                let inside = ui.engine.nested_in().is_some();
                return self.command(if inside { Command::LeaveNested } else { Command::Nested });
            }
            KeyCode::Char('?') => return self.command(Command::Help),
            KeyCode::Char('q') => return self.command(Command::Quit),
            KeyCode::Char(n @ '1'..='5') => {
                let tab = Tab::ALL[(n as usize) - ('1' as usize)];
                return self.switch_tab(tab);
            }
            KeyCode::Tab if ui.tab != Tab::Items => {
                let at = Tab::ALL.iter().position(|t| *t == ui.tab).unwrap_or(0);
                return self.switch_tab(Tab::ALL[(at + 1) % Tab::ALL.len()]);
            }
            _ => {}
        }
        match ui.tab {
            Tab::Items => self.items_key(key),
            Tab::Codes => self.codes_key(key),
            Tab::Generator => self.generator_key(key),
            Tab::Health => self.health_key(key),
            Tab::Settings => self.settings_key(key),
        }
    }

    fn switch_tab(&mut self, tab: Tab) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        if tab != ui.tab {
            ui.revealed.clear();
        }
        ui.tab = tab;
        match tab {
            Tab::Codes => ui.refresh_codes(),
            Tab::Generator if ui.generator.value.is_empty() => self.regenerate(),
            Tab::Health if ui.health.is_none() => self.refresh_health(),
            Tab::Settings => ui.info = ui.engine.info().ok(),
            _ => {}
        }
    }

    fn items_key(&mut self, key: KeyEvent) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        let page = (ui.areas.list.height.saturating_sub(2) / 2).max(1) as isize;
        match key.code {
            KeyCode::Char('/') => {
                ui.searching = true;
                return;
            }
            KeyCode::Esc if !ui.search.is_empty() => {
                ui.search.clear();
                ui.refresh_list(None);
                return;
            }
            KeyCode::Esc if ui.pane == Pane::Detail => {
                ui.pane = Pane::List;
                return;
            }
            KeyCode::Esc if !ui.marked.is_empty() => {
                ui.marked.clear();
                return self.say(Level::Info, "Nothing marked");
            }
            KeyCode::Tab => {
                ui.pane = match ui.pane {
                    Pane::Sidebar => Pane::List,
                    Pane::List => Pane::Detail,
                    Pane::Detail => Pane::Sidebar,
                };
                return;
            }
            KeyCode::BackTab => {
                ui.pane = match ui.pane {
                    Pane::Sidebar => Pane::Detail,
                    Pane::List => Pane::Sidebar,
                    Pane::Detail => Pane::List,
                };
                return;
            }
            KeyCode::Left | KeyCode::Char('h') => {
                ui.pane = match ui.pane {
                    Pane::Detail => Pane::List,
                    _ => Pane::Sidebar,
                };
                return;
            }
            KeyCode::Right | KeyCode::Char('l') => {
                ui.pane = match ui.pane {
                    Pane::Sidebar => Pane::List,
                    _ => Pane::Detail,
                };
                return;
            }
            KeyCode::Char('s') => {
                ui.sort = ui.sort.next();
                let sort = ui.sort.name();
                ui.refresh_list(None);
                self.say(Level::Info, format!("Sorted by {sort}"));
                return;
            }
            _ => {}
        }
        match ui.pane {
            Pane::Sidebar => match key.code {
                KeyCode::Down | KeyCode::Char('j') => ui.move_section(1),
                KeyCode::Up | KeyCode::Char('k') => ui.move_section(-1),
                KeyCode::Enter => ui.pane = Pane::List,
                KeyCode::Char('R') if ui.picked_tag().is_some() => self.command(Command::RenameTag),
                KeyCode::Char('D') | KeyCode::Delete if ui.picked_tag().is_some() => self.command(Command::DeleteTag),
                KeyCode::Char('R') if ui.picked_folder().is_some() => self.command(Command::RenameFolder),
                KeyCode::Char('D') | KeyCode::Delete if ui.picked_folder().is_some() => self.command(Command::DeleteFolder),
                _ => self.item_action(key),
            },
            Pane::List => match key.code {
                KeyCode::Down | KeyCode::Char('j') => ui.move_list(1),
                KeyCode::Up | KeyCode::Char('k') => ui.move_list(-1),
                KeyCode::PageDown => ui.move_list(page),
                KeyCode::PageUp => ui.move_list(-page),
                KeyCode::Home | KeyCode::Char('g') => ui.move_list(-isize::MAX / 2),
                KeyCode::End | KeyCode::Char('G') => ui.move_list(isize::MAX / 2),
                KeyCode::Enter => ui.pane = Pane::Detail,
                KeyCode::Char(' ') => ui.toggle_mark(),
                _ => self.item_action(key),
            },
            Pane::Detail => match key.code {
                KeyCode::Down | KeyCode::Char('j') => ui.move_line(1),
                KeyCode::Up | KeyCode::Char('k') => ui.move_line(-1),
                KeyCode::Enter | KeyCode::Char('y') => self.copy_line(),
                KeyCode::Char('r') | KeyCode::Char(' ') => self.reveal_line(),
                KeyCode::Char('o') => self.save_attachment(),
                KeyCode::Char('x') => self.command(Command::RemoveLine),
                _ => self.item_action(key),
            },
        }
    }

    /// Keys that act on the picked item from any pane.
    fn item_action(&mut self, key: KeyEvent) {
        let Screen::Vault(ui) = &self.screen else { return };
        let trash = ui.in_trash();
        let command = match key.code {
            KeyCode::Char('n') => Command::New,
            KeyCode::Char('e') if !trash => Command::Edit,
            KeyCode::Char('c') => Command::CopyPassword,
            KeyCode::Char('u') if !trash => Command::CopyUsername,
            KeyCode::Char('t') => Command::CopyCode,
            KeyCode::Char('f') if !trash => Command::Favourite,
            KeyCode::Char('p') if !trash => Command::Pin,
            KeyCode::Char('m') if !trash => Command::MoveFolder,
            KeyCode::Char('+') if !trash => Command::AddTag,
            KeyCode::Char('-') if !trash => Command::RemoveTag,
            KeyCode::Char('a') if !trash => Command::Attach,
            KeyCode::Char('w') if !trash => Command::WifiCode,
            KeyCode::Char('d') | KeyCode::Delete if !trash => Command::Trash,
            KeyCode::Char('u') if trash => return self.restore(),
            KeyCode::Char('D') | KeyCode::Delete if trash => return self.ask_purge(),
            KeyCode::Char('r') => return self.reveal_main(),
            _ => return,
        };
        self.command(command);
    }

    fn open_palette(&mut self) {
        self.overlay = Some(Overlay::Palette { input: Input::new(), at: 0 });
    }

    /// Runs a command.
    pub fn command(&mut self, command: Command) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        let picked = ui.current_id();
        let need = |app: &mut Self| -> Option<String> {
            if picked.is_none() {
                app.say(Level::Info, "Pick an item first");
            }
            picked.clone()
        };
        // Its password, its name and its place are looked after from the vault it is in.
        if let Some(outer) = ui.engine.nested_in()
            && matches!(
                command,
                Command::ChangePassword
                    | Command::Rekey
                    | Command::Unlocks
                    | Command::Duress
                    | Command::Kit
                    | Command::RenameVault
                    | Command::AddDevice
                    | Command::IntoApp
            )
        {
            let text = format!("That is for {outer}, which this vault is in. ctrl+o goes back to it");
            return self.say(Level::Info, text);
        }
        match command {
            Command::Nested => {
                if let Some(outer) = ui.engine.nested_in() {
                    let text = format!("Go back to {outer} first, with ctrl+o");
                    return self.say(Level::Info, text);
                }
                if ui.engine.app_folder().is_none() {
                    return self.say(Level::Info, "Only the WM Pass app's vault can have others in it");
                }
                let held = match ui.engine.nested() {
                    Ok(held) => held,
                    Err(e) => return self.say(Level::Bad, e),
                };
                let items: Vec<(String, String)> = held.iter().filter(|n| !n.shared).map(|n| (n.file.clone(), n.name.clone())).collect();
                if items.is_empty() {
                    let shared = !held.is_empty();
                    return self.say(Level::Info, if shared { "Vaults shared with other people open in the WM Pass apps" } else { "No vault is nested in this one. The WM Pass apps make them" });
                }
                self.overlay = Some(Overlay::Pick { title: "Open a nested vault".into(), items, at: 0, then: PickFor::Nested });
            }
            Command::LeaveNested => self.trade_vault(None),
            Command::New => {
                let glyphs = self.theme.g;
                let items = vault::KINDS.iter().map(|(k, name)| ((*k).to_owned(), format!("{}  {name}", glyphs.kind(k)))).collect();
                self.overlay = Some(Overlay::Pick { title: "New item".into(), items, at: 0, then: PickFor::NewKind });
            }
            Command::Edit => {
                if let Some(detail) = ui.detail.clone() {
                    let mut editor = Editor::open(&detail, &mut ui.engine);
                    editor.organize(&ui.folders, Some(&detail));
                    self.overlay = Some(Overlay::Editor(Box::new(editor)));
                } else {
                    self.say(Level::Info, "Pick an item first");
                }
            }
            Command::Trash => {
                let ids = ui.targets();
                let body = match (ids.len(), ui.current()) {
                    (0, _) => return self.say(Level::Info, "Pick an item first"),
                    (1, Some(row)) if ui.marked.is_empty() => format!("{} stays in the trash for a while and can be brought back.", row.title),
                    (n, _) => format!("{} stay in the trash for a while and can be brought back.", items(n)),
                };
                self.overlay = Some(Overlay::Confirm { title: "Move to the trash?".into(), body, act: Act::Trash(ids), danger: false });
            }
            Command::Duplicate => {
                let Some(id) = need(self) else { return };
                let Screen::Vault(ui) = &mut self.screen else { return };
                match ui.engine.duplicate(&id) {
                    Ok(copy) => {
                        ui.reload();
                        ui.refresh_list(Some(copy));
                        self.say(Level::Good, "Duplicated");
                    }
                    Err(e) => self.say(Level::Bad, e),
                }
            }
            Command::Favourite | Command::Pin => {
                let ids = ui.targets();
                if ids.is_empty() {
                    return self.say(Level::Info, "Pick an item first");
                }
                let flag = |r: &engine::Row| if command == Command::Favourite { r.favourite } else { r.pinned };
                let all = ids.iter().all(|id| ui.rows.iter().find(|r| r.id == *id).is_some_and(flag));
                let op = if command == Command::Favourite { "favourite" } else { "pin" };
                match ui.engine.bulk(&ids, op, json!({"flag": !all})) {
                    Ok(()) => {
                        ui.reload();
                        let what = match (command, !all) {
                            (Command::Favourite, true) => "Added to favorites",
                            (Command::Favourite, false) => "Taken out of favorites",
                            (_, true) => "Pinned",
                            (_, false) => "Unpinned",
                        };
                        self.say(Level::Good, what);
                    }
                    Err(e) => self.say(Level::Bad, e),
                }
            }
            Command::MoveFolder => {
                let ids = ui.targets();
                if ids.is_empty() {
                    return self.say(Level::Info, "Pick an item first");
                }
                let mut items = vec![(String::new(), "—  No folder".to_owned())];
                let mut folders = ui.folders.clone();
                folders.sort_by_key(|f| f.name.to_lowercase());
                items.extend(folders.into_iter().map(|f| (f.id, format!("▸  {}", f.name))));
                items.push(("+".into(), "+  New folder…".into()));
                self.overlay = Some(Overlay::Pick { title: "Move to folder".into(), items, at: 0, then: PickFor::MoveFolder(ids) });
            }
            Command::AddTag => {
                let ids = ui.targets();
                if ids.is_empty() {
                    return self.say(Level::Info, "Pick an item first");
                }
                self.prompt("Add a tag", "One word or a few, such as work", false, PromptFor::AddTag(ids));
            }
            Command::RemoveTag => {
                let ids = ui.targets();
                // Any tag one of them has; it comes off every one.
                let mut tags: Vec<String> = Vec::new();
                for row in ui.rows.iter().filter(|r| ids.contains(&r.id)) {
                    for tag in &row.tags {
                        if !tags.contains(tag) {
                            tags.push(tag.clone());
                        }
                    }
                }
                if ids.is_empty() {
                    return self.say(Level::Info, "Pick an item first");
                }
                if tags.is_empty() {
                    return self.say(Level::Info, if ids.len() == 1 { "It has no tags" } else { "They have no tags" });
                }
                tags.sort_by_key(|t| t.to_lowercase());
                let items = tags.into_iter().map(|t| (t.clone(), format!("#  {t}"))).collect();
                self.overlay = Some(Overlay::Pick { title: "Remove a tag".into(), items, at: 0, then: PickFor::RemoveTag(ids) });
            }
            Command::Color => {
                let ids = ui.targets();
                if ids.is_empty() {
                    return self.say(Level::Info, "Pick an item first");
                }
                let mut items = vec![(String::new(), "The site's own color".to_owned())];
                items.extend(HUES.iter().map(|(hue, name)| ((*hue).to_owned(), (*name).to_owned())));
                self.overlay = Some(Overlay::Pick { title: "Color".into(), items, at: 0, then: PickFor::Color(ids) });
            }
            Command::Hide => {
                let ids = ui.targets();
                if ids.is_empty() {
                    return self.say(Level::Info, "Pick an item first");
                }
                let on_shelf = ui.sections.get(ui.section).is_some_and(|s| s.query == "hidden");
                match ui.engine.bulk(&ids, "hide", json!({"flag": !on_shelf})) {
                    Ok(()) => {
                        ui.marked.clear();
                        ui.reload();
                        let text = if on_shelf {
                            "Taken off the hidden shelf"
                        } else {
                            "Moved to the hidden shelf. Open it from the commands to see them"
                        };
                        self.say(Level::Good, text);
                    }
                    Err(e) => self.say(Level::Bad, e),
                }
            }
            Command::Mark => ui.toggle_mark(),
            Command::MarkAll => ui.mark_all(),
            Command::Link => {
                let ids = ui.marked.clone();
                if ids.len() < 2 {
                    return self.say(Level::Info, "Mark two or more with space first");
                }
                match link_together(&mut ui.engine, &ids) {
                    Ok(()) => {
                        ui.marked.clear();
                        ui.reload();
                        let text = if ids.len() == 2 { "Linked the two".to_owned() } else { format!("Linked all {}", ids.len()) };
                        self.say(Level::Good, text);
                    }
                    Err(e) => self.say(Level::Bad, e),
                }
            }
            Command::Merge => {
                let ids = ui.marked.clone();
                if ids.len() < 2 {
                    return self.say(Level::Info, "Mark two or more with space first");
                }
                if ui.engine.read_only {
                    return self.say(Level::Info, "This vault is read-only");
                }
                self.ask_merge("Merge into which one?", ids);
            }
            Command::Remind | Command::Destroy | Command::MakeLogin => {
                let Some(detail) = ui.detail.clone() else {
                    return self.say(Level::Info, "Pick an item first");
                };
                if ui.in_trash() {
                    return self.say(Level::Info, "Bring the item back from the trash first");
                }
                if ui.engine.read_only {
                    return self.say(Level::Info, "This vault is read-only");
                }
                self.item_later(command, detail);
            }
            Command::Compare => self.prompt("Compare two passwords", "The first one. Neither is saved or shown", true, PromptFor::CompareFirst),
            Command::RemoveLine => {
                let (Some(line), Some(id)) = (ui.lines.get(ui.line).cloned(), ui.current_id()) else {
                    return self.say(Level::Info, "Pick a file or a link in the item first");
                };
                if ui.in_trash() {
                    return self.say(Level::Info, "Bring the item back from the trash first");
                }
                match line {
                    Line::File(file) => {
                        self.overlay = Some(Overlay::Confirm {
                            title: "Remove the file?".into(),
                            body: format!("{} is deleted from this item for good. This cannot be undone.", file.name),
                            act: Act::RemoveFile { id, blob: file.blob, name: file.name },
                            danger: true,
                        });
                    }
                    Line::Link(other) => {
                        let links = ui.detail.as_ref().map(|d| d.links.iter().filter(|l| **l != other).cloned().collect::<Vec<_>>()).unwrap_or_default();
                        let title = ui.titles.get(&other).map_or_else(|| "The item".to_owned(), |(title, _)| title.clone());
                        match ui.engine.set_common(&id, json!({"links": links})) {
                            Ok(()) => {
                                ui.reload();
                                self.say(Level::Good, format!("{title} is no longer listed here. It may still list this item"));
                            }
                            Err(e) => self.say(Level::Bad, e),
                        }
                    }
                    _ => self.say(Level::Info, "Pick a file or a link in the item first"),
                }
            }
            Command::RenameFolder | Command::DeleteFolder => {
                let Some((id, name)) = ui.picked_folder() else {
                    return self.say(Level::Info, "Pick a folder in the sidebar first");
                };
                if command == Command::RenameFolder {
                    self.overlay = Some(Overlay::Prompt {
                        title: format!("Rename {name}"),
                        hint: "The folder's new name. What is in it stays in it".into(),
                        input: Input::with(&name),
                        secret: false,
                        then: PromptFor::RenameFolder(id),
                    });
                } else {
                    let items = plural_items(ui.sections.get(ui.section).map_or(0, |s| s.count));
                    self.overlay = Some(Overlay::Confirm {
                        title: format!("Remove the folder {name}?"),
                        body: format!("It holds {items}. Nothing in it is deleted: the items stay in the vault, without a folder."),
                        act: Act::DeleteFolder(id, name),
                        danger: false,
                    });
                }
            }
            Command::MergeFile => {
                if ui.engine.read_only {
                    return self.say(Level::Info, "This vault is read-only");
                }
                self.prompt("Merge a file", "Path of another copy of this vault: a vault file, or a backup", false, PromptFor::MergePath);
            }
            Command::Panic => {
                if ui.engine.app_folder().is_none() {
                    return self.say(Level::Info, "Only the WM Pass app's vault can refuse passwords. ctrl+l locks this one");
                }
                self.overlay = Some(Overlay::Confirm {
                    title: "Lock and refuse passwords for an hour?".into(),
                    body: "Nothing is lost. Every password is refused for an hour, the right one included, here and in the app.".into(),
                    act: Act::Panic,
                    danger: true,
                });
            }
            Command::NewFolder => {
                let ids = ui.current_id().into_iter().collect();
                self.prompt("New folder", "Its name", false, PromptFor::NewFolder(ids));
            }
            Command::RenameTag | Command::DeleteTag => {
                let Some(tag) = ui.picked_tag() else {
                    return self.say(Level::Info, "Pick a tag in the sidebar first");
                };
                let items = plural_items(ui.sections.get(ui.section).map_or(0, |s| s.count));
                if command == Command::RenameTag {
                    self.overlay = Some(Overlay::Prompt {
                        title: format!("Rename #{tag}"),
                        hint: format!("On {items}. The new name goes on every one of them."),
                        input: Input::with(&tag),
                        secret: false,
                        then: PromptFor::RenameTag(tag),
                    });
                } else {
                    self.overlay = Some(Overlay::Confirm {
                        title: format!("Delete #{tag}?"),
                        body: format!("It comes off every item that has it, {items} now. The items stay."),
                        act: Act::DeleteTag(tag),
                        danger: true,
                    });
                }
            }
            Command::WifiCode => {
                let Some(detail) = ui.detail.clone() else {
                    return self.say(Level::Info, "Pick an item first");
                };
                if detail.row.kind != "wifi" {
                    return self.say(Level::Info, "Only a Wi-Fi network has a QR code");
                }
                let ssid = detail
                    .fields
                    .iter()
                    .find(|f| f.key == "ssid")
                    .and_then(|f| f.value.as_ref())
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_owned();
                match ui.engine.wifi_qr(&detail.row.id) {
                    Ok(qr) => self.overlay = Some(Overlay::WifiCode { ssid, qr }),
                    Err(e) => self.say(Level::Bad, e),
                }
            }
            Command::CopyPassword => self.copy_main(),
            Command::CopyUsername => self.copy_username(),
            Command::CopyCode => self.copy_code(),
            Command::Import => self.prompt(
                "Import",
                "Path of a file from another app: Bitwarden, 1Password, KeePass, Chrome, Aegis and more",
                false,
                PromptFor::ImportPath,
            ),
            Command::Export => {
                let items = vec![
                    ("kdbx".into(), "KeePass (.kdbx), with a password of its own".into()),
                    ("csv".into(), "CSV, readable by anyone who has the file".into()),
                    ("bitwarden".into(), "Bitwarden JSON, readable by anyone who has the file".into()),
                    ("html".into(), "A page to print, readable by anyone who has the file".into()),
                ];
                self.overlay = Some(Overlay::Pick { title: "Export".into(), items, at: 0, then: PickFor::ExportFormat });
            }
            Command::Attach => {
                let Some(id) = need(self) else { return };
                self.prompt("Attach a file", "Its path. It is sealed with the vault's key", false, PromptFor::AttachAdd(id));
            }
            Command::Shelf => {
                if ui.shelf_open {
                    let _ = ui.engine.close_shelf();
                    ui.shelf_open = false;
                    ui.reload();
                    self.say(Level::Info, "Hidden shelf closed");
                } else {
                    self.prompt("Open the hidden shelf", "Your vault password", true, PromptFor::ShelfPassword);
                }
            }
            Command::Theme => {
                let at = crate::theme::ALL.iter().position(|t| t.name == self.theme.name).unwrap_or(0);
                self.overlay = Some(Overlay::Themes { at });
            }
            Command::Icons => {
                self.theme.g.nerd = !self.theme.g.nerd;
                self.prefs.icons = self.theme.g.name().to_owned();
                self.prefs.save();
                self.push_setting("tui_icons");
                let text = if self.theme.g.nerd {
                    "Nerd Font icons on. Boxes instead of icons mean the terminal's font has none"
                } else {
                    "Plain icons"
                };
                self.say(Level::Info, text);
            }
            Command::Motion => {
                self.prefs.motion = !self.prefs.motion;
                self.prefs.save();
                self.say(Level::Info, if self.prefs.motion { "Animations on" } else { "Animations off" });
            }
            Command::SyncSettings => {
                self.prefs.sync_settings = !self.prefs.sync_settings;
                self.prefs.save();
                if self.prefs.sync_settings {
                    self.pull_settings();
                    self.say(Level::Info, "Theme, icons, reveal time and the other shared settings now follow the vault");
                } else {
                    self.say(Level::Info, "Settings stay on this computer");
                }
            }
            Command::SkipLocal => {
                self.prefs.health_skip_local = !self.prefs.health_skip_local;
                self.prefs.save();
                self.push_setting("health_skip_local");
                self.refresh_health();
                let text = if self.prefs.health_skip_local {
                    "Health leaves out logins only for your router, NAS or other devices at home"
                } else {
                    "Health checks logins for devices at home too"
                };
                self.say(Level::Info, text);
            }
            Command::LockAfter => {
                let mut input = Input::with(&self.prefs.lock_minutes.to_string());
                input.multiline = false;
                self.overlay = Some(Overlay::Prompt {
                    title: "Lock after".into(),
                    hint: "Minutes without a key press. 0 never locks".into(),
                    input,
                    secret: false,
                    then: PromptFor::LockMinutes,
                });
            }
            Command::ClearClipboard => {
                let mut input = Input::with(&self.prefs.clip_seconds.to_string());
                input.multiline = false;
                self.overlay = Some(Overlay::Prompt {
                    title: "Clear the clipboard after".into(),
                    hint: "Seconds before a copied secret is cleared. 0 leaves it".into(),
                    input,
                    secret: false,
                    then: PromptFor::ClipSeconds,
                });
            }
            Command::Items => self.switch_tab(Tab::Items),
            Command::Codes => self.switch_tab(Tab::Codes),
            Command::Generator => self.switch_tab(Tab::Generator),
            Command::Health => self.switch_tab(Tab::Health),
            Command::Settings => self.switch_tab(Tab::Settings),
            Command::RevealSeconds => {
                let input = Input::with(&self.prefs.reveal_seconds.to_string());
                self.overlay = Some(Overlay::Prompt {
                    title: "Hide a shown secret after".into(),
                    hint: "Seconds a password stays on the screen once shown. 0 keeps it until you leave the item".into(),
                    input,
                    secret: false,
                    then: PromptFor::RevealSeconds,
                });
            }
            Command::RenameVault => {
                let input = Input::with(&ui.engine.name);
                self.overlay = Some(Overlay::Prompt {
                    title: "Rename the vault".into(),
                    hint: "Its name on this device. Each device keeps its own".into(),
                    input,
                    secret: false,
                    then: PromptFor::VaultName,
                });
            }
            Command::ChangePassword => self.start_access(access::Errand::Change),
            Command::Rekey => self.start_access(access::Errand::Rekey),
            Command::Unlocks => self.start_access(access::Errand::Unlocks),
            Command::Duress => self.start_access(access::Errand::Duress),
            Command::Kit => self.start_access(access::Errand::Kit),
            Command::Help => self.overlay = Some(Overlay::Help { scroll: 0 }),
            Command::Lock => self.lock("Locked"),
            Command::IntoApp => {
                if ui.engine.app_folder().is_some() {
                    return self.say(Level::Info, "This is already the WM Pass app's vault");
                }
                let Some(root) = crate::app_folder::default_root() else {
                    return self.say(Level::Bad, "No WM Pass app folder on this computer");
                };
                let old = ui.engine.path().to_owned();
                match ui.engine.move_into(&root) {
                    Ok(()) => {
                        self.prefs.recent.retain(|p| *p != old && std::fs::canonicalize(&old).ok().as_ref() != Some(p));
                        self.prefs.remember(&root);
                        self.follow_app_timers(&root);
                        self.say(Level::Good, format!("The app and this terminal now share it. {} is no longer used; delete it once you are sure", old.display()));
                    }
                    Err(e) => self.say(Level::Bad, e),
                }
            }
            Command::SendItem => {
                let Some(detail) = &ui.detail else {
                    return self.say(Level::Info, "Pick an item first");
                };
                if ui.in_trash() {
                    return self.say(Level::Info, "Bring the item back from the trash first");
                }
                let (id, title) = (detail.row.id.clone(), detail.row.title.clone());
                self.overlay = Some(Overlay::Handover(Box::new(HandoverUi::send(id, title))));
            }
            Command::ReceiveItem => {
                if ui.engine.read_only {
                    return self.say(Level::Info, "This vault is read-only");
                }
                self.overlay = Some(Overlay::Handover(Box::new(HandoverUi::receive())));
            }
            Command::AddDevice => {
                if let Screen::Vault(ui) = &self.screen {
                    self.overlay = Some(Overlay::Link(Box::new(LinkUi::send(ui.engine.path().to_owned()))));
                }
            }
            Command::Quit => self.quit = true,
        }
    }

    fn prompt(&mut self, title: &str, hint: &str, secret: bool, then: PromptFor) {
        self.overlay = Some(Overlay::Prompt { title: title.into(), hint: hint.into(), input: Input::new(), secret, then });
    }

    fn clip_for(&self) -> Duration {
        Duration::from_secs(u64::from(self.prefs.clip_seconds))
    }

    fn copied(&mut self, what: &str, route: Result<Route, String>, secret: bool) {
        match route {
            Ok(route) => {
                let tail = match (secret, self.prefs.clip_seconds) {
                    (true, n) if n > 0 => format!(", cleared in {n} s"),
                    _ => String::new(),
                };
                let via = if route == Route::Terminal { " through the terminal" } else { "" };
                self.say(Level::Good, format!("{what} copied{via}{tail}"));
            }
            Err(e) => self.say(Level::Bad, e),
        }
    }

    fn copy_secret(&mut self, what: &str, secret: &Secret) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        let Some(id) = ui.current_id() else { return };
        let value = match ui.engine.reveal(secret, &id) {
            Ok(value) => value,
            Err(e) => return self.say(Level::Bad, e),
        };
        let wait = self.clip_for();
        let route = self.clip.copy(&value, true, wait);
        self.copied(what, route, true);
    }

    /// Copies the item's main secret: a password, a card number, a key.
    fn copy_main(&mut self) {
        let Screen::Vault(ui) = &self.screen else { return };
        let Some(detail) = &ui.detail else { return self.say(Level::Info, "Pick an item first") };
        let main = detail.fields.iter().find(|f| f.secret && f.has_value).map(|f| (f.label.clone(), f.key.clone()));
        let has_code = detail.otp.is_some();
        let has_user = detail.fields.iter().any(|f| matches!(f.key.as_str(), "username" | "email" | "holder" | "user" | "ssid") && f.has_value);
        // As in the apps: with no password, the code, and then the username.
        match main {
            Some((label, key)) => self.copy_secret(&label, &Secret::Field(key)),
            None if has_code => self.copy_code(),
            None if has_user => self.copy_username(),
            None => self.say(Level::Info, "Nothing secret to copy here"),
        }
    }

    fn copy_username(&mut self) {
        let Screen::Vault(ui) = &self.screen else { return };
        let Some(detail) = &ui.detail else { return };
        let user = detail
            .fields
            .iter()
            .find(|f| matches!(f.key.as_str(), "username" | "email" | "holder" | "user" | "ssid") && f.has_value)
            .and_then(|f| f.value.as_ref()?.as_str().map(str::to_owned));
        match user {
            Some(user) => {
                let route = self.clip.copy(&user, false, Duration::ZERO);
                self.copied("Username", route, false);
            }
            None => self.say(Level::Info, "No username here"),
        }
    }

    fn copy_code(&mut self) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        let Some(id) = ui.current_id() else { return };
        let hotp = ui.detail.as_ref().and_then(|d| d.otp.as_ref()).is_some_and(|o| o.kind == "hotp");
        if ui.detail.as_ref().is_some_and(|d| d.otp.is_none()) {
            return self.say(Level::Info, "No one-time code here");
        }
        match ui.take_code(&id, hotp) {
            Ok(code) => {
                let wait = self.clip_for();
                let route = self.clip.copy(&code, true, wait);
                self.copied("Code", route, true);
            }
            Err(e) => self.say(Level::Bad, e),
        }
    }

    fn reveal_main(&mut self) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        let Some(at) = ui.lines.iter().position(|l| matches!(l, Line::Value { secret: Some(_), has_value: true, .. })) else {
            return;
        };
        ui.line = at;
        self.reveal_line();
    }

    fn reveal_line(&mut self) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        let Some(line) = ui.lines.get(ui.line).cloned() else { return };
        match line {
            Line::Value { secret: Some(secret), has_value: true, .. } => {
                if let Err(e) = ui.toggle_reveal(secret) {
                    self.say(Level::Bad, e);
                }
            }
            Line::Past { index, .. } => {
                if let Err(e) = ui.toggle_reveal(Secret::History(index)) {
                    self.say(Level::Bad, e);
                }
            }
            _ => {}
        }
    }

    fn copy_line(&mut self) {
        let Screen::Vault(ui) = &self.screen else { return };
        let Some(line) = ui.lines.get(ui.line).cloned() else { return };
        match line {
            Line::Value { secret: Some(secret), label, has_value: true, .. } => self.copy_secret(&label, &secret),
            Line::Value { text: Some(text), label, .. } => {
                let route = self.clip.copy(&text, false, Duration::ZERO);
                let label = if label.is_empty() { "Value".to_owned() } else { label };
                self.copied(&label, route, false);
            }
            Line::Code => self.copy_code(),
            Line::Past { index, field, .. } => self.copy_secret(&format!("Earlier {field}"), &Secret::History(index)),
            Line::File(_) => self.save_attachment(),
            Line::Link(id) => {
                let Screen::Vault(ui) = &mut self.screen else { return };
                ui.show_entry(&id);
            }
            _ => {}
        }
    }

    fn save_attachment(&mut self) {
        let Screen::Vault(ui) = &self.screen else { return };
        let (Some(Line::File(file)), Some(id)) = (ui.lines.get(ui.line), ui.current_id()) else {
            return self.say(Level::Info, "Pick a file in the item first");
        };
        let file = file.clone();
        let mut input = Input::new();
        let dir = std::env::current_dir().unwrap_or_default();
        input.set(&dir.join(&file.name).to_string_lossy());
        self.overlay = Some(Overlay::Prompt {
            title: format!("Save {}", file.name),
            hint: "Where to write it, unencrypted".into(),
            input,
            secret: false,
            then: PromptFor::AttachSave { id, blob: file.blob, name: file.name },
        });
    }

    fn restore(&mut self) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        let ids = ui.targets();
        if ids.is_empty() {
            return;
        }
        match ui.engine.bulk(&ids, "restore", json!({})) {
            Ok(()) => {
                ui.marked.clear();
                ui.reload();
                self.say(Level::Good, "Brought back");
            }
            Err(e) => self.say(Level::Bad, e),
        }
    }

    fn ask_purge(&mut self) {
        let Screen::Vault(ui) = &self.screen else { return };
        let ids = ui.targets();
        let what = match (ids.len(), ui.current()) {
            (0, _) => return,
            (1, Some(row)) if ui.marked.is_empty() => format!("{} and its files go", row.title),
            (n, _) => format!("{} and their files go", items(n)),
        };
        self.overlay = Some(Overlay::Confirm {
            title: "Delete for good?".into(),
            body: format!("{what} now, on this device and, at the next sync, everywhere else. This cannot be undone."),
            act: Act::Purge(ids),
            danger: true,
        });
    }

    fn codes_key(&mut self, key: KeyEvent) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        let cols = usize::from(ui.areas.code_cols.max(1));
        let last = ui.codes.len().saturating_sub(1);
        match key.code {
            KeyCode::Char('/') => ui.filtering_codes = true,
            KeyCode::Right | KeyCode::Char('l') => ui.code_at = (ui.code_at + 1).min(last),
            KeyCode::Left | KeyCode::Char('h') => ui.code_at = ui.code_at.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => ui.code_at = (ui.code_at + cols).min(last),
            KeyCode::Up | KeyCode::Char('k') => ui.code_at = ui.code_at.saturating_sub(cols),
            KeyCode::Enter | KeyCode::Char('c' | 'y') => {
                let Some(code) = ui.codes.get(ui.code_at) else { return };
                let (id, hotp, title) = (code.id.clone(), code.otp.kind == "hotp", code.title.clone());
                match ui.take_code(&id, hotp) {
                    Ok(value) => {
                        // Asked for, so it shows a while where codes are hidden.
                        ui.code_shown.insert(id, Instant::now());
                        let wait = self.clip_for();
                        let route = self.clip.copy(&value, true, wait);
                        self.copied(&format!("Code for {title}"), route, true);
                    }
                    Err(e) => self.say(Level::Bad, e),
                }
            }
            KeyCode::Char('o') => {
                if let Some(id) = ui.codes.get(ui.code_at).map(|c| c.id.clone()) {
                    ui.show_entry(&id);
                }
            }
            _ => {}
        }
    }

    fn regenerate(&mut self) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        let recipe = ui.generator.recipe();
        match ui.engine.generate(&recipe) {
            // What was made before stays, rather than an empty password to copy.
            Ok((value, _)) if value.is_empty() => self.say(Level::Bad, "That pattern makes nothing"),
            Ok((value, bits)) => {
                ui.generator.strength = ui.engine.strength(&value, &[]).ok();
                ui.generator.value = value;
                ui.generator.bits = bits;
            }
            Err(e) => self.say(Level::Bad, e),
        }
    }

    fn generator_key(&mut self, key: KeyEvent) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        let generator = &mut ui.generator;
        let knobs = generator.knobs().len();
        let fast = if key.modifiers.contains(KeyModifiers::SHIFT) { 4 } else { 1 };
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => generator.at = (generator.at + 1).min(knobs - 1),
            KeyCode::Up | KeyCode::Char('k') => generator.at = generator.at.saturating_sub(1),
            KeyCode::Enter | KeyCode::Char(' ') if generator.knob() == Knob::Pattern => {
                self.overlay = Some(Overlay::Prompt {
                    title: "Pattern".into(),
                    hint: "a A letter, c C consonant, v V vowel, 9 digit, # symbol, ? any of them. The rest stays as typed, and so does what follows \\".into(),
                    input: Input::with(&generator.pattern),
                    secret: false,
                    then: PromptFor::GenPattern,
                });
            }
            KeyCode::Char('p') => match ui.engine.presets() {
                Ok(presets) => {
                    // Each row carries its recipe, which holds no secret.
                    let items = presets.into_iter().map(|(name, recipe)| (recipe.to_string(), name)).collect();
                    self.overlay = Some(Overlay::Pick { title: "Presets".into(), items, at: 0, then: PickFor::Preset });
                }
                Err(e) => self.say(Level::Bad, e),
            },
            KeyCode::Char('s') => {
                let value = generator.value.clone();
                if value.is_empty() {
                    return self.say(Level::Info, "Make one first");
                }
                let mut editor = Self::new_editor(ui, "login");
                if let Some(row) = editor.rows.iter_mut().find(|r| r.input == "password") {
                    row.value.set(&value);
                    row.loaded = true;
                }
                self.overlay = Some(Overlay::Editor(Box::new(editor)));
            }
            KeyCode::Right | KeyCode::Char('l' | 'L') => {
                generator.adjust(fast);
                self.regenerate();
            }
            KeyCode::Left | KeyCode::Char('h' | 'H') => {
                generator.adjust(-fast);
                self.regenerate();
            }
            KeyCode::Char(' ') => {
                generator.adjust(1);
                self.regenerate();
            }
            KeyCode::Enter | KeyCode::Char('g' | 'r') => self.regenerate(),
            KeyCode::Char('c' | 'y') => {
                let value = ui.generator.value.clone();
                if !value.is_empty() {
                    let wait = self.clip_for();
                    let route = self.clip.copy(&value, true, wait);
                    self.copied("Generated value", route, true);
                }
            }
            _ => {}
        }
    }

    fn health_key(&mut self, key: KeyEvent) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        let items = ui.health_items(ui.health_group);
        let ids: Vec<String> = items.iter().map(|(id, _)| id.clone()).collect();
        match key.code {
            KeyCode::Left | KeyCode::Char('h') => {
                ui.step_health_group(-1);
            }
            KeyCode::Right | KeyCode::Char('l') => {
                ui.step_health_group(1);
            }
            KeyCode::Down | KeyCode::Char('j') => ui.health_at = (ui.health_at + 1).min(ids.len().saturating_sub(1)),
            KeyCode::Up | KeyCode::Char('k') => ui.health_at = ui.health_at.saturating_sub(1),
            KeyCode::Char('r') => {
                self.refresh_health();
                self.say(Level::Info, "Checked again");
            }
            KeyCode::Char('m') => {
                let Some(ids) = ui.duplicate_set() else {
                    return self.say(Level::Info, "Only duplicates can be merged. Pick one of them first");
                };
                if ui.engine.read_only {
                    return self.say(Level::Info, "This vault is read-only");
                }
                self.ask_merge("Which one stays?", ids);
            }
            KeyCode::Char('i') => {
                let group = ui.health_group;
                if ui.health_shown().is_empty() {
                    return;
                }
                let Some((id, ignored_for)) = items.get(ui.health_at).cloned() else { return };
                let title = ui.titles.get(&id).map_or_else(|| "A deleted item".to_owned(), |(title, _)| title.clone());
                let (check, ignore) = match ignored_for {
                    Some(check) => (check, false),
                    None => (HEALTH_GROUPS[group].2.to_owned(), true),
                };
                if check.is_empty() {
                    return;
                }
                self.prefs.ignore_health(&check, &id, ignore);
                self.prefs.save();
                self.push_setting("health_ignored");
                self.refresh_health();
                let label = crate::vault::check_label(&check);
                let text = if ignore {
                    format!("{title} no longer counts under {label}. It is listed under Ignored")
                } else {
                    format!("{title} counts under {label} again")
                };
                self.say(Level::Info, text);
            }
            KeyCode::Enter => {
                if let Some(id) = ids.get(ui.health_at) {
                    let id = id.clone();
                    ui.show_entry(&id);
                }
            }
            _ => {}
        }
    }

    fn overlay_key(&mut self, key: KeyEvent) {
        let Some(mut overlay) = self.overlay.take() else { return };
        let mut save = false;
        let keep = match &mut overlay {
            Overlay::Help { scroll } => match key.code {
                // Drawing holds it to what there is to scroll.
                KeyCode::Down | KeyCode::Char('j') => {
                    *scroll = scroll.saturating_add(1);
                    true
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    *scroll = scroll.saturating_sub(1);
                    true
                }
                _ => !matches!(key.code, KeyCode::Esc | KeyCode::Char('?' | 'q') | KeyCode::Enter),
            },
            Overlay::Themes { at } => {
                let last = crate::theme::ALL.len() - 1;
                match key.code {
                    KeyCode::Enter => {
                        self.keep_theme();
                        return;
                    }
                    KeyCode::Esc | KeyCode::Char('q') => {
                        self.saved_theme();
                        return;
                    }
                    KeyCode::Down | KeyCode::Char('j') => *at = (*at + 1).min(last),
                    KeyCode::Up | KeyCode::Char('k') => *at = at.saturating_sub(1),
                    KeyCode::Home | KeyCode::Char('g') => *at = 0,
                    KeyCode::End | KeyCode::Char('G') => *at = last,
                    _ => {}
                }
                self.theme = self.theme.to(crate::theme::ALL[*at]);
                true
            }
            Overlay::Palette { input, at } => match key.code {
                KeyCode::Esc => false,
                KeyCode::Down => {
                    *at = (*at + 1).min(palette_matches(input.text()).len().saturating_sub(1));
                    true
                }
                KeyCode::Up => {
                    *at = at.saturating_sub(1);
                    true
                }
                KeyCode::Enter => {
                    if let Some((command, ..)) = palette_matches(input.text()).get(*at) {
                        self.command(*command);
                    }
                    return;
                }
                _ => {
                    if input.key(key) == crate::input::Edit::Changed {
                        *at = 0;
                    }
                    true
                }
            },
            Overlay::Confirm { act, .. } => match key.code {
                KeyCode::Char('y' | 'Y') | KeyCode::Enter => {
                    let act = act.clone();
                    self.confirmed(act);
                    return;
                }
                KeyCode::Char('n' | 'N') | KeyCode::Esc => false,
                _ => true,
            },
            Overlay::Prompt { input, then, .. } => match key.code {
                KeyCode::Esc => false,
                KeyCode::Enter => {
                    let answer = input.take();
                    let then = then.clone();
                    self.answered(then, answer);
                    return;
                }
                _ => {
                    input.key(key);
                    true
                }
            },
            Overlay::Pick { items, at, then, .. } => match key.code {
                KeyCode::Esc => false,
                KeyCode::Down | KeyCode::Char('j') => {
                    *at = (*at + 1).min(items.len().saturating_sub(1));
                    true
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    *at = at.saturating_sub(1);
                    true
                }
                KeyCode::Enter => {
                    let choice = items.get(*at).map(|i| i.0.clone()).unwrap_or_default();
                    let then = then.clone();
                    self.picked(then, choice);
                    return;
                }
                _ => true,
            },
            Overlay::Import(_) => match key.code {
                KeyCode::Char('y' | 'Y') | KeyCode::Enter => {
                    self.confirmed(Act::Import);
                    return;
                }
                KeyCode::Esc | KeyCode::Char('n' | 'N') => {
                    if let Screen::Vault(ui) = &mut self.screen {
                        ui.engine.import_cancel();
                    }
                    false
                }
                _ => true,
            },
            Overlay::Notice { scroll, .. } => match key.code {
                KeyCode::Down | KeyCode::Char('j') => {
                    *scroll = scroll.saturating_add(1);
                    true
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    *scroll = scroll.saturating_sub(1);
                    true
                }
                _ => !matches!(key.code, KeyCode::Esc | KeyCode::Enter),
            },
            Overlay::WifiCode { .. } => !matches!(key.code, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q' | 'w')),
            Overlay::Link(link) => match self.link_key(link, key) {
                Some(keep) => keep,
                None => return,
            },
            Overlay::Handover(ui) => self.handover_key(ui, key),
            Overlay::Restore(ui) => match ui.key(key) {
                crate::restore::Outcome::Stay => true,
                crate::restore::Outcome::Close => false,
                crate::restore::Outcome::Restored(root) => {
                    self.restored(&root);
                    false
                }
            },
            Overlay::Editor(editor) => {
                let Screen::Vault(ui) = &mut self.screen else { return };
                match Self::editor_key(editor, ui, key) {
                    EditorDo::Stay => true,
                    EditorDo::Close => false,
                    EditorDo::Save => {
                        save = true;
                        true
                    }
                }
            }
        };
        if save
            && let Overlay::Editor(editor) = &mut overlay
            && self.save_editor(editor)
        {
            return;
        }
        if keep && self.overlay.is_none() {
            self.overlay = Some(overlay);
        }
    }

    /// What a key does in the editor.
    fn editor_key(editor: &mut Editor, ui: &mut VaultUi, key: KeyEvent) -> EditorDo {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if std::mem::take(&mut editor.confirm_discard) {
            editor.error = None;
            return match key.code {
                KeyCode::Char('y' | 'Y' | 'd' | 'D') | KeyCode::Esc => EditorDo::Close,
                KeyCode::Char('s') if ctrl => EditorDo::Save,
                _ => EditorDo::Stay,
            };
        }
        if std::mem::take(&mut editor.confirm_key) {
            if matches!(key.code, KeyCode::Char('y' | 'Y')) {
                editor.error = editor.new_ssh_key(&mut ui.engine).err();
            }
            return EditorDo::Stay;
        }
        let at = editor.at.min(editor.rows.len() - 1);
        let (multiline, named, action, slot) = {
            let row = &editor.rows[at];
            (row.value.multiline && !editor.on_name, row.is_named(), row.is_action(), row.slot.clone())
        };
        let last = at + 1 == editor.rows.len();
        editor.note = None;
        match key.code {
            KeyCode::Esc if editor.dirty() => {
                editor.confirm_discard = true;
                return EditorDo::Stay;
            }
            KeyCode::Esc => return EditorDo::Close,
            KeyCode::Char('s') if ctrl => return EditorDo::Save,
            KeyCode::Enter | KeyCode::Char(' ') if action => editor.add(slot == Slot::AddQuestion),
            KeyCode::Char('n') if ctrl => editor.add(false),
            KeyCode::Char('x') if ctrl => match editor.remove() {
                Ok(_) => editor.error = None,
                Err(e) => editor.error = Some(e),
            },
            KeyCode::Char('o') if ctrl => {
                if let Err(e) = editor.toggle_hidden(&mut ui.engine) {
                    editor.error = Some(e);
                }
            }
            KeyCode::Enter if !multiline && last => return EditorDo::Save,
            KeyCode::Tab => editor.forward(),
            KeyCode::Enter if !multiline => editor.forward(),
            KeyCode::BackTab => editor.back(),
            KeyCode::Down => editor.step(true),
            KeyCode::Up => editor.step(false),
            KeyCode::Char('r') if ctrl => {
                editor.show = !editor.show;
                if editor.show
                    && let Err(e) = editor.load_secret(&mut ui.engine)
                {
                    editor.error = Some(e);
                }
            }
            KeyCode::Char('g') if ctrl => {
                if editor.on_ssh_key() {
                    // One there already may be the only copy of what opens a server.
                    if editor.holds_value() {
                        editor.confirm_key = true;
                        return EditorDo::Stay;
                    }
                    match editor.new_ssh_key(&mut ui.engine) {
                        Ok(()) => editor.note = Some("A new key, with its public key and fingerprint below".to_owned()),
                        Err(e) => editor.error = Some(e),
                    }
                }
                if editor.rows[at].input == "password" {
                    // A site's own rules win over the generator's, for a random password: one
                    // the site refuses is no use. Words and PINs were asked for as they are.
                    let ruled = editor
                        .site()
                        .filter(|_| ui.generator.mode == Mode::Password)
                        .and_then(|site| ui.engine.generate_for_site(&site, ui.generator.password.length));
                    editor.note = ruled.is_some().then(|| "Made to fit this site's rules".to_owned());
                    let value = match ruled {
                        Some(value) => Ok(value),
                        None => ui.engine.generate(&ui.generator.recipe()).map(|(value, _)| value),
                    };
                    match value {
                        Ok(value) if value.is_empty() => editor.error = Some("the generator's pattern makes nothing".to_owned()),
                        Ok(value) => {
                            let row = editor.row();
                            row.value.set(&value);
                            row.loaded = true;
                            editor.show = true;
                            editor.error = None;
                        }
                        Err(e) => editor.error = Some(e),
                    }
                }
            }
            // A named row's name and value sit side by side, so the arrows cross between them.
            KeyCode::Left if named && !editor.on_name && editor.rows[at].value.cursor() == 0 => editor.on_name = true,
            KeyCode::Right if named && editor.on_name && editor.rows[at].name.cursor() == editor.rows[at].name.text().chars().count() => {
                editor.on_name = false;
            }
            _ if action => {}
            _ if named && editor.on_name => {
                editor.row().name.key(key);
                editor.error = None;
            }
            _ => {
                // The first key in a saved secret brings its value in, to be edited like any
                // other text.
                if editor.rows[at].unloaded()
                    && slot != Slot::Otp
                    && let Err(e) = editor.load_secret(&mut ui.engine)
                {
                    editor.error = Some(e);
                    return EditorDo::Stay;
                }
                let row = editor.row();
                match row.input.as_str() {
                    "toggle" if matches!(key.code, KeyCode::Char(' ') | KeyCode::Left | KeyCode::Right) => {
                        row.flag = !row.flag;
                    }
                    "choice" if matches!(key.code, KeyCode::Char(' ') | KeyCode::Left | KeyCode::Right) => {
                        let at = row.choices.iter().position(|c| c == row.value.text()).unwrap_or(0);
                        let len = row.choices.len().max(1);
                        let next = if key.code == KeyCode::Left { (at + len - 1) % len } else { (at + 1) % len };
                        if let Some(choice) = row.choices.get(next).cloned() {
                            row.value.set(&choice);
                        }
                    }
                    "toggle" | "choice" => {}
                    _ => {
                        // Right at the end takes the value offered.
                        let at_end = row.value.cursor() == row.value.text().chars().count();
                        match row.suggestion() {
                            Some(offer) if key.code == KeyCode::Right && at_end => row.value.set(&offer),
                            _ => {
                                row.value.key(key);
                            }
                        }
                    }
                }
                editor.error = None;
            }
        }
        editor.rate(&mut ui.engine);
        EditorDo::Stay
    }

    /// Saves the editor. Returns whether it is done with.
    fn save_editor(&mut self, editor: &mut Editor) -> bool {
        let Screen::Vault(ui) = &mut self.screen else { return true };
        let new = editor.id.is_none();
        match editor.save(&mut ui.engine) {
            Ok(id) => {
                // The item is saved either way, so a tag that will not go on is no failure.
                let tag = (new && self.prefs.auto_tag && !editor.tagged())
                    .then(|| ui.engine.site_tag(&id))
                    .flatten()
                    .filter(|tag| ui.engine.set_common(&id, json!({"tags": [tag]})).is_ok());
                ui.reload();
                ui.refresh_list(Some(id));
                let text = match (new, tag) {
                    (true, Some(tag)) => format!("Saved, and tagged #{tag}"),
                    (true, None) => "Saved".to_owned(),
                    (false, _) => "Changes saved".to_owned(),
                };
                self.say(Level::Good, text);
                true
            }
            Err(e) => {
                editor.error = Some(e);
                false
            }
        }
    }

    fn confirmed(&mut self, act: Act) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        let result = match act {
            Act::Trash(ids) => {
                ui.marked.clear();
                let text = if ids.len() == 1 {
                    "Moved to the trash. Restore it from Trash with u".to_owned()
                } else {
                    format!("{} moved to the trash. Restore them from Trash with u", items(ids.len()))
                };
                ui.engine.bulk(&ids, "trash", json!({})).map(|()| text)
            }
            Act::Purge(ids) => {
                ui.marked.clear();
                ui.engine.bulk(&ids, "purge", json!({})).map(|()| "Deleted for good".to_owned())
            }
            Act::Import => ui
                .engine
                .import_apply()
                .map(|(added, dupes)| format!("Imported {added}; {dupes} were already here")),
            Act::Export(format, path) => {
                let password = Zeroizing::new(String::new());
                Self::write_export(ui, &format, &path, &password)
            }
            Act::DeleteTag(tag) => ui.engine.remove_tag(&tag).map(|n| format!("Took #{tag} off {}", plural_items(n))),
            Act::DeleteFolder(id, name) => ui.engine.remove_folder(&id).map(|()| format!("Folder {name} removed. Its items stay")),
            Act::RemoveFile { id, blob, name } => ui.engine.remove_attachment(&id, &blob).map(|()| format!("Removed {name}")),
            Act::Merge { keep, ids } => {
                let done = ui.engine.merge_entries(&keep, &ids);
                if done.is_ok() {
                    ui.marked.clear();
                    ui.reload();
                    ui.refresh_list(Some(keep));
                }
                done.map(|()| format!("Merged {}. The others are in the trash", items(ids.len())))
            }
            Act::Destroy { id, after_ms } => {
                let at = engine::now_ms().saturating_add(after_ms);
                ui.engine.set_destroy(&id, Some(at)).map(|()| format!("Deletes itself: {}", vault::due_text(at, engine::now_ms()).to_lowercase()))
            }
            Act::Access(go) => return self.access_confirmed(go),
            Act::Panic => return self.panic_lock(),
        };
        ui.reload();
        if ui.tab == Tab::Health {
            self.refresh_health();
        } else {
            // Worked out again when it is next looked at.
            ui.health = None;
        }
        match result {
            Ok(text) => self.say(Level::Good, text),
            Err(e) => self.say(Level::Bad, e),
        }
    }

    /// Refuses every password for the app's vault for an hour, then locks. The wait is written
    /// first: a lock that then opened to the password would be worse than none.
    fn panic_lock(&mut self) {
        let Screen::Vault(ui) = &self.screen else { return };
        let Some(root) = ui.engine.app_folder() else { return };
        let now = engine::now_ms();
        let mut door = crate::app_folder::DoorState::load(root);
        door.hard_lock(now);
        door.save(root);
        let refused = crate::app_folder::DoorState::load(root).waiting(now).is_some();
        let why = if refused { "Locked. Every password is refused for an hour" } else { "Locked, but the wait could not be saved: the password still opens it" };
        self.lock_with(why, engine::Engine::lock_now);
    }

    fn write_export(ui: &mut VaultUi, format: &str, path: &std::path::Path, password: &str) -> Result<String, String> {
        let bytes = ui.engine.export(format, password.as_bytes())?;
        store::write_new(path, &bytes)?;
        Ok(if format == "kdbx" {
            format!("Wrote {}", path.display())
        } else {
            format!("Wrote {}. It holds your secrets in the clear: delete it when done", path.display())
        })
    }

    /// An editor for a new item, in the folder or with the tag that is listed.
    fn new_editor(ui: &VaultUi, kind: &str) -> Editor {
        let fields: Vec<engine::FieldRow> = wmpass_session::fields::fields_of(kind)
            .iter()
            .map(|f| engine::FieldRow {
                key: f.key.to_owned(),
                label: f.label.to_owned(),
                input: serde_json::to_value(f.input).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default(),
                secret: f.secret,
                choices: f.choices.iter().map(|c| (*c).to_owned()).collect(),
                suggestions: f.suggestions.iter().map(|c| (*c).to_owned()).collect(),
                has_value: false,
                value: None,
            })
            .collect();
        let mut editor = Editor::new(kind, &fields);
        editor.organize(&ui.folders, None);
        let section = ui.sections.get(ui.section);
        if let Some(tag) = section.filter(|s| s.query.starts_with("tag:"))
            && let Some(row) = editor.rows.iter_mut().find(|r| r.slot == Slot::Tags)
        {
            row.value.set(&tag.label);
        }
        // A new item made while a folder is listed goes into it.
        if let Some(folder) = section.filter(|s| s.query.starts_with("folder:"))
            && let Some(row) = editor.rows.iter_mut().find(|r| r.slot == Slot::Folder)
            && row.choices.contains(&folder.label)
        {
            row.value.set(&folder.label);
        }
        editor
    }

    /// Asks which of these items a merge keeps.
    fn ask_merge(&mut self, title: &str, ids: Vec<String>) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        match ui.engine.merge_plan(&ids) {
            Ok((plan, _)) => {
                let items = plan
                    .into_iter()
                    .map(|item| {
                        let who = if item.subtitle.is_empty() { String::new() } else { format!(" · {}", item.subtitle) };
                        let text = format!("{}{who} · changed {}", item.title, crate::editor::date_text(item.changed_ms));
                        (item.id, text)
                    })
                    .collect();
                self.overlay = Some(Overlay::Pick { title: title.into(), items, at: 0, then: PickFor::MergeInto(ids) });
            }
            Err(e) => self.say(Level::Bad, e),
        }
    }

    /// The commands that set something about one item for later, or make a code a login.
    fn item_later(&mut self, command: Command, detail: engine::Detail) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        let id = detail.row.id.clone();
        match command {
            Command::Remind => {
                let now = detail.reminders.change_every_days;
                if !detail.row.has_password && now.is_none() && detail.reminders.expires_ms.is_none() {
                    return self.say(Level::Info, "It has no password to change");
                }
                let mut items = vec![(String::new(), "Never".to_owned())];
                items.extend(REMIND_DAYS.iter().map(|days| (days.to_string(), format!("Every {days} days"))));
                let at = items.iter().position(|(days, _)| days.parse().ok() == now).unwrap_or(0);
                self.overlay = Some(Overlay::Pick { title: "Remind me to change it".into(), items, at, then: PickFor::Reminder(id) });
            }
            Command::Destroy => {
                let set = detail.row.destroy_at_ms.is_some();
                let items = DESTROY.iter().filter(|(ms, _)| *ms > 0 || set).map(|(ms, when)| (ms.to_string(), (*when).to_owned())).collect();
                self.overlay = Some(Overlay::Pick { title: "Destroy itself".into(), items, at: 0, then: PickFor::Destroy(id) });
            }
            _ => {
                if detail.row.kind != "otp" {
                    return self.say(Level::Info, "Only an authenticator code can become a login");
                }
                match ui.engine.convert(&id) {
                    Ok(()) => {
                        ui.reload();
                        ui.refresh_list(Some(id));
                        self.command(Command::Edit);
                    }
                    Err(e) => self.say(Level::Bad, e),
                }
            }
        }
    }

    fn picked(&mut self, then: PickFor, choice: String) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        match then {
            PickFor::NewKind => {
                let editor = Self::new_editor(ui, &choice);
                self.overlay = Some(Overlay::Editor(Box::new(editor)));
            }
            PickFor::MoveFolder(ids) if choice == "+" => {
                let hint = if ids.len() == 1 { "Its name. The item moves into it" } else { "Its name. The items move into it" };
                self.prompt("New folder", hint, false, PromptFor::NewFolder(ids));
            }
            PickFor::MoveFolder(ids) => {
                let folder = (!choice.is_empty()).then_some(choice);
                match ui.engine.bulk(&ids, "folder", json!({"folder": folder})) {
                    Ok(()) => {
                        ui.marked.clear();
                        ui.reload();
                        self.say(Level::Good, "Moved");
                    }
                    Err(e) => self.say(Level::Bad, e),
                }
            }
            PickFor::RemoveTag(ids) => match ui.engine.bulk(&ids, "tag_remove", json!({"tag": choice})) {
                Ok(()) => {
                    ui.reload();
                    self.say(Level::Good, format!("Removed #{choice}"));
                }
                Err(e) => self.say(Level::Bad, e),
            },
            PickFor::Color(ids) => {
                let color = (!choice.is_empty()).then_some(choice);
                match ui.engine.bulk(&ids, "color", json!({"color": color})) {
                    Ok(()) => {
                        ui.marked.clear();
                        ui.reload();
                        self.say(Level::Good, if color.is_some() { "Color set" } else { "Back to the site's own color" });
                    }
                    Err(e) => self.say(Level::Bad, e),
                }
            }
            PickFor::MergeInto(ids) => {
                let title = ui.titles.get(&choice).map_or_else(|| "The item".to_owned(), |(title, _)| title.clone());
                let others = ids.len() - 1;
                self.overlay = Some(Overlay::Confirm {
                    title: format!("Merge {} into one?", items(ids.len())),
                    body: format!(
                        "{title} keeps its own values. What differs in the other{} is kept beside them or in its earlier values. The other{} to the trash.",
                        if others == 1 { "" } else { "s" },
                        if others == 1 { " goes" } else { "s go" },
                    ),
                    act: Act::Merge { keep: choice, ids },
                    danger: false,
                });
            }
            PickFor::Reminder(id) => {
                let days = choice.parse().ok();
                match ui.engine.set_reminder(&id, days) {
                    Ok(()) => {
                        ui.reload();
                        self.say(Level::Good, days.map_or_else(|| "No reminder to change it".to_owned(), |n| format!("Health lists it when its password is {n} days old")));
                    }
                    Err(e) => self.say(Level::Bad, e),
                }
            }
            PickFor::Destroy(id) => {
                let title = ui.titles.get(&id).map_or_else(|| "The item".to_owned(), |(title, _)| title.clone());
                let Some((_, when)) = DESTROY.iter().find(|(ms, _)| ms.to_string() == choice).filter(|(ms, _)| *ms > 0) else {
                    match ui.engine.set_destroy(&id, None) {
                        Ok(()) => {
                            ui.reload();
                            self.say(Level::Good, format!("{title} stays"));
                        }
                        Err(e) => self.say(Level::Bad, e),
                    }
                    return;
                };
                self.overlay = Some(Overlay::Confirm {
                    title: format!("Delete itself {}?", when.to_lowercase()),
                    body: format!(
                        "{title}: on the day, its secrets and attachments are erased on every device that syncs. A copy taken before then still holds them."
                    ),
                    act: Act::Destroy { id, after_ms: choice.parse().unwrap_or(0) },
                    danger: true,
                });
            }
            PickFor::Preset => {
                if serde_json::from_str(&choice).is_ok_and(|recipe| ui.generator.apply(recipe)) {
                    self.regenerate();
                }
            }
            PickFor::Access(list) => self.access_picked(list, &choice),
            PickFor::Nested => self.trade_vault(Some(&choice)),
            PickFor::HealthChecks => {
                self.prefs.hide_check(&choice, !self.prefs.health_hidden.contains(&choice));
                self.prefs.save();
                self.push_setting("health_hidden");
                self.apply_synced(&["health_hidden"]);
                self.pick_checks(&choice);
            }
            PickFor::ExportFormat => {
                let name = ui.engine.path().file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "vault".into());
                let ext = match choice.as_str() {
                    "bitwarden" => "json",
                    other => other,
                };
                let dir = std::env::current_dir().unwrap_or_default();
                let mut input = Input::new();
                input.set(&dir.join(format!("{name}-export.{ext}")).to_string_lossy());
                self.overlay = Some(Overlay::Prompt {
                    title: "Export to".into(),
                    hint: "A new file. An existing one is never replaced".into(),
                    input,
                    secret: false,
                    then: PromptFor::ExportPath(choice),
                });
            }
        }
    }

    /// The checks Health can list, each with whether it does, the cursor on `at`.
    fn pick_checks(&mut self, at: &str) {
        let items: Vec<(String, String)> = HEALTH_GROUPS
            .iter()
            .filter(|(_, _, check)| !check.is_empty())
            .map(|(label, _, check)| {
                let on = !self.prefs.health_hidden.iter().any(|hidden| hidden == check);
                ((*check).to_owned(), format!("{}  {label}", if on { "[x]" } else { "[ ]" }))
            })
            .collect();
        let at = items.iter().position(|(check, _)| check == at).unwrap_or(0);
        self.overlay = Some(Overlay::Pick { title: "Problems to list".into(), items, at, then: PickFor::HealthChecks });
    }

    fn answered(&mut self, then: PromptFor, answer: Zeroizing<String>) {
        // Recovery shares are asked for at the door, with no vault open yet.
        let then = match then {
            PromptFor::Access(step) => return self.access_answered(step, &answer),
            then => then,
        };
        let Screen::Vault(ui) = &mut self.screen else { return };
        let text = answer.trim();
        match then {
            PromptFor::NewFolder(ids) => {
                if text.is_empty() {
                    return;
                }
                match ui.engine.add_folder(text) {
                    Ok(folder) => {
                        if !ids.is_empty() {
                            let _ = ui.engine.bulk(&ids, "folder", json!({"folder": folder}));
                            ui.marked.clear();
                        }
                        ui.reload();
                        self.say(Level::Good, format!("Folder {text} made"));
                    }
                    Err(e) => self.say(Level::Bad, e),
                }
            }
            PromptFor::RenameTag(from) => {
                let to = text.trim().trim_start_matches('#').trim().to_owned();
                if to.is_empty() || to == from {
                    return;
                }
                match ui.engine.rename_tag(&from, &to) {
                    Ok(n) => {
                        ui.reload();
                        let query = format!("tag:{}", crate::vault::quoted(&to.to_lowercase()));
                        if let Some(at) = ui.sections.iter().position(|s| s.query == query) {
                            ui.section = at;
                            ui.refresh_list(None);
                        }
                        self.say(Level::Good, format!("Renamed #{from} to #{to} on {}", plural_items(n)));
                    }
                    Err(e) => self.say(Level::Bad, e),
                }
            }
            PromptFor::RenameFolder(id) => {
                if text.is_empty() {
                    return self.say(Level::Info, "A folder needs a name");
                }
                match ui.engine.rename_folder(&id, text) {
                    Ok(()) => {
                        ui.reload();
                        if let Some(at) = ui.sections.iter().position(|s| s.folder.as_deref() == Some(id.as_str())) {
                            ui.section = at;
                            ui.refresh_list(None);
                        }
                        self.say(Level::Good, format!("Folder renamed {text}"));
                    }
                    Err(e) => self.say(Level::Bad, e),
                }
            }
            PromptFor::MergePath => {
                if text.is_empty() {
                    return;
                }
                let result = ui.engine.merge_file(&store::expand(text)).and_then(|copies| ui.engine.sweep().map(|_| copies));
                // Even one that failed half way may have brought something in.
                ui.reload();
                self.pull_settings();
                match result {
                    Ok(1) => self.say(Level::Good, "Merged. The vault now has what both copies had"),
                    Ok(copies) => self.say(Level::Good, format!("Merged {copies} copies of this vault")),
                    Err(e) => self.say(Level::Bad, e),
                }
            }
            PromptFor::AddTag(ids) => {
                if text.is_empty() {
                    return;
                }
                let tag = text.trim_start_matches('#').to_owned();
                match ui.engine.bulk(&ids, "tag_add", json!({"tag": tag})) {
                    Ok(()) => {
                        ui.reload();
                        self.say(Level::Good, format!("Tagged #{tag}"));
                    }
                    Err(e) => self.say(Level::Bad, e),
                }
            }
            PromptFor::ImportPath => {
                let path = store::expand(text);
                let data = match store::read(&path) {
                    Ok(data) => Zeroizing::new(data),
                    Err(e) => return self.say(Level::Bad, e),
                };
                if wmpass_core::io::detect(&data) == Some(wmpass_core::io::Format::Kdbx) {
                    return self.prompt("Key file", "Path of the database's key file. Leave empty if it has none", false, PromptFor::ImportKeyFile(path));
                }
                if wmpass_core::io::needs_password(&data) {
                    return self.prompt("File password", "The password of the file being imported", true, PromptFor::ImportPassword(path, None));
                }
                match ui.engine.import_read(&data, &[], None) {
                    Ok(preview) => self.overlay = Some(Overlay::Import(preview)),
                    Err(e) => self.say(Level::Bad, e),
                }
            }
            PromptFor::ImportKeyFile(path) => {
                let key = (!text.is_empty()).then(|| store::expand(text));
                let hint = if key.is_some() {
                    "The database's password. Leave empty if the key file alone opens it"
                } else {
                    "The password of the file being imported"
                };
                self.prompt("File password", hint, true, PromptFor::ImportPassword(path, key));
            }
            PromptFor::ImportPassword(path, key) => {
                let data = match store::read(&path) {
                    Ok(data) => Zeroizing::new(data),
                    Err(e) => return self.say(Level::Bad, e),
                };
                let key = match key.map(|key| store::read(&key)).transpose() {
                    Ok(key) => key.map(Zeroizing::new),
                    Err(e) => return self.say(Level::Bad, e),
                };
                match ui.engine.import_read(&data, answer.as_bytes(), key.as_deref().map(Vec::as_slice)) {
                    Ok(preview) => self.overlay = Some(Overlay::Import(preview)),
                    Err(e) => self.say(Level::Bad, e),
                }
            }
            PromptFor::ExportPath(format) => {
                let path = store::expand(text);
                if path.exists() {
                    return self.say(Level::Bad, format!("{} already exists", path.display()));
                }
                if format == "kdbx" {
                    self.prompt("Password for the export", "KeePass will ask for it", true, PromptFor::ExportPassword(format, path));
                } else {
                    self.overlay = Some(Overlay::Confirm {
                        title: "Write every secret in the clear?".into(),
                        body: format!(
                            "{} will hold every password and note unencrypted. Anyone or anything that can read the file can read them.",
                            path.display()
                        ),
                        act: Act::Export(format, path),
                        danger: true,
                    });
                }
            }
            PromptFor::ExportPassword(format, path) => {
                if answer.chars().count() < 8 {
                    self.say(Level::Bad, "Use at least 8 characters for the export's password");
                    return self.prompt("Password for the export", "KeePass will ask for it", true, PromptFor::ExportPassword(format, path));
                }
                self.prompt("Password for the export", "The same password again", true, PromptFor::ConfirmExport(format, path, Wiped::new(&answer)));
            }
            PromptFor::ConfirmExport(format, path, first) => {
                if first.as_str() != answer.as_str() {
                    return self.say(Level::Bad, "Those passwords do not match. Nothing was written");
                }
                let result = Self::write_export(ui, &format, &path, &answer);
                match result {
                    Ok(text) => self.say(Level::Good, text),
                    Err(e) => self.say(Level::Bad, e),
                }
            }
            PromptFor::AttachAdd(id) => match ui.engine.add_attachment(&id, &store::expand(text)) {
                Ok(()) => {
                    ui.reload();
                    self.say(Level::Good, "Attached");
                }
                Err(e) => self.say(Level::Bad, e),
            },
            PromptFor::AttachSave { id, blob, name } => {
                let path = store::expand(text);
                let result = ui.engine.open_attachment(&id, &blob).and_then(|plain| store::write_new(&path, &plain));
                match result {
                    Ok(()) => self.say(Level::Good, format!("Saved {name}")),
                    Err(e) => self.say(Level::Bad, e),
                }
            }
            PromptFor::ShelfPassword => match ui.engine.open_shelf(answer.as_bytes()) {
                Ok(()) => {
                    ui.shelf_open = true;
                    ui.reload();
                    if let Some(at) = ui.sections.iter().position(|s| s.query == "hidden") {
                        ui.section = at;
                        ui.refresh_list(None);
                    }
                    self.say(Level::Good, "Hidden shelf open until you lock");
                }
                Err(e) => self.say(Level::Bad, e),
            },
            PromptFor::LockMinutes => match text.parse::<u32>() {
                Ok(minutes) => {
                    self.prefs.lock_minutes = minutes.min(24 * 60);
                    self.prefs.save();
                    let text = if minutes == 0 { "Never locks on its own".to_owned() } else { format!("Locks after {minutes} minutes") };
                    self.say(Level::Good, text);
                }
                Err(_) => self.say(Level::Bad, "That is not a number of minutes"),
            },
            PromptFor::ClipSeconds => match text.parse::<u32>() {
                Ok(seconds) => {
                    self.prefs.clip_seconds = seconds.min(3600);
                    self.prefs.save();
                    let text = if seconds == 0 { "Copied secrets stay on the clipboard".to_owned() } else { format!("Copied secrets are cleared after {} seconds", seconds.min(3600)) };
                    self.say(Level::Good, text);
                }
                Err(_) => self.say(Level::Bad, "That is not a number of seconds"),
            },
            PromptFor::RevealSeconds => match text.parse::<u32>() {
                Ok(seconds) => self.set_reveal(seconds),
                Err(_) => self.say(Level::Bad, "That is not a number of seconds"),
            },
            PromptFor::TrashDays | PromptFor::HistoryLimit => match text.parse::<u32>() {
                Ok(n) => {
                    let trash = matches!(then, PromptFor::TrashDays);
                    self.set_vault_pref(trash, n);
                }
                Err(_) => self.say(Level::Bad, "That is not a whole number"),
            },
            PromptFor::GenLength | PromptFor::GenWords => match text.parse::<u32>() {
                Ok(n) => {
                    let (key, (least, most)) = if matches!(then, PromptFor::GenLength) {
                        ("gen_length", crate::generator::LENGTHS)
                    } else {
                        ("gen_words", crate::generator::WORDS)
                    };
                    self.set_synced(key, &json!(n.clamp(least, most)));
                }
                Err(_) => self.say(Level::Bad, "That is not a whole number"),
            },
            PromptFor::VaultName => {
                if text.is_empty() {
                    return self.say(Level::Info, "A vault needs a name");
                }
                match ui.engine.rename(text) {
                    Ok(()) => {
                        ui.info = ui.engine.info().ok();
                        self.say(Level::Good, format!("Renamed {text}"));
                    }
                    Err(e) => self.say(Level::Bad, e),
                }
            }
            PromptFor::GenPattern => {
                // As typed, spaces and all: they are part of what it makes.
                if answer.is_empty() {
                    return self.say(Level::Info, "A pattern needs at least one letter");
                }
                answer.as_str().clone_into(&mut ui.generator.pattern);
                self.regenerate();
            }
            PromptFor::CompareFirst if answer.is_empty() => {}
            PromptFor::CompareFirst => {
                self.prompt("Compare two passwords", "The second one", true, PromptFor::CompareSecond(Wiped::new(&answer)));
            }
            PromptFor::CompareSecond(first) => {
                if answer.is_empty() {
                    return;
                }
                match ui.engine.compare(first.as_str(), &answer) {
                    Ok(found) => {
                        let verdict = if found.winner == "even" {
                            "About the same.".to_owned()
                        } else {
                            format!("The {} is about {} times harder to guess.", found.winner, times(found.factor))
                        };
                        let body = format!(
                            "{verdict}\n\nThe first would hold for {}.\nThe second would hold for {}.",
                            found.first.crack_slow_hash, found.second.crack_slow_hash
                        );
                        self.notice("Compare two passwords", &body);
                    }
                    Err(e) => self.say(Level::Bad, e),
                }
            }
            // Taken before the vault was looked for.
            PromptFor::Access(_) => {}
        }
    }

    fn notice(&mut self, title: &str, body: &str) {
        self.overlay = Some(Overlay::Notice { title: title.into(), body: Wiped::new(body), scroll: 0 });
    }

    fn set_reveal(&mut self, seconds: u32) {
        self.prefs.reveal_seconds = if seconds == 0 { 0 } else { seconds.clamp(5, store::REVEAL_MOST) };
        self.prefs.save();
        self.push_setting("reveal_seconds");
        let seconds = self.prefs.reveal_seconds;
        let text = if seconds == 0 {
            "A shown secret stays until you leave the item".to_owned()
        } else {
            format!("A shown secret hides again after {}", settings::seconds(seconds))
        };
        self.say(Level::Good, text);
    }

    /// Sets how long the trash keeps things, or how many past values a field keeps.
    fn set_vault_pref(&mut self, trash: bool, n: u32) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        let result = if trash { ui.engine.set_vault_prefs(Some(n), None) } else { ui.engine.set_vault_prefs(None, Some(n)) };
        match result {
            Ok(()) => {
                ui.info = ui.engine.info().ok();
                let text = match (trash, n) {
                    (true, 0) => "The trash keeps things until you empty it".to_owned(),
                    (true, n) => format!("The trash empties itself after {n} days"),
                    (false, 0) => "Every past value is kept".to_owned(),
                    (false, n) => format!("Each field keeps its last {n} values"),
                };
                self.say(Level::Good, text);
            }
            Err(e) => self.say(Level::Bad, e),
        }
    }

    /// The Settings tab.
    fn settings_key(&mut self, key: KeyEvent) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        let list = settings::all();
        let at = ui.settings_at.min(list.len() - 1);
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => ui.settings_at = (at + 1).min(list.len() - 1),
            KeyCode::Up | KeyCode::Char('k') => ui.settings_at = at.saturating_sub(1),
            KeyCode::Home | KeyCode::Char('g') => ui.settings_at = 0,
            KeyCode::End | KeyCode::Char('G') => ui.settings_at = list.len() - 1,
            KeyCode::Left | KeyCode::Right | KeyCode::Char('h' | 'l') => {
                let up = matches!(key.code, KeyCode::Right | KeyCode::Char('l'));
                self.adjust(list[at], up);
            }
            KeyCode::Enter | KeyCode::Char(' ') => self.open_setting(list[at]),
            _ => {}
        }
    }

    /// Moves a setting one step with the arrows. A toggle flips either way.
    fn adjust(&mut self, setting: Setting, up: bool) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        match setting {
            Setting::Theme => {
                self.theme = self.theme.along(if up { 1 } else { -1 });
                self.keep_theme();
            }
            Setting::LockAfter => {
                self.prefs.lock_minutes = settings::step(&settings::LOCK_MINUTES, self.prefs.lock_minutes, up);
                self.prefs.save();
            }
            Setting::ClipSeconds => {
                self.prefs.clip_seconds = settings::step(&settings::CLIP_SECONDS, self.prefs.clip_seconds, up);
                self.prefs.save();
            }
            Setting::RevealSeconds => {
                self.prefs.reveal_seconds = settings::step(&settings::REVEAL_SECONDS, self.prefs.reveal_seconds, up);
                self.prefs.save();
                self.push_setting("reveal_seconds");
            }
            Setting::TrashDays | Setting::HistoryLimit => {
                let trash = setting == Setting::TrashDays;
                let Some(info) = &ui.info else { return };
                let n = if trash {
                    settings::step(&settings::TRASH_DAYS, info.trash_days, up)
                } else {
                    settings::step(&settings::HISTORY, info.history_limit, up)
                };
                if n != if trash { info.trash_days } else { info.history_limit } {
                    self.set_vault_pref(trash, n);
                }
            }
            Setting::CodeSort => {
                let other = if self.prefs.code_sort == "name" { "default" } else { "name" };
                self.set_synced("code_sort", &json!(other));
            }
            Setting::GenMode => {
                let at = settings::GEN_MODES.iter().position(|(mode, _)| *mode == self.prefs.gen_mode).unwrap_or(0);
                let len = settings::GEN_MODES.len();
                let next = if up { (at + 1) % len } else { (at + len - 1) % len };
                self.set_synced("gen_mode", &json!(settings::GEN_MODES[next].0));
            }
            Setting::GenLength => {
                let n = settings::step(&settings::GEN_LENGTHS, self.prefs.gen_length, up);
                self.set_synced("gen_length", &json!(n));
            }
            Setting::GenWords => {
                let n = settings::step(&settings::GEN_WORDS, self.prefs.gen_words, up);
                self.set_synced("gen_words", &json!(n));
            }
            _ if setting.look() == Look::Toggle => self.open_setting(setting),
            _ => {}
        }
    }

    /// What Enter does on a setting: flips a toggle, asks for a value, or opens what it names.
    fn open_setting(&mut self, setting: Setting) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        let number = |title: &str, hint: &str, now: u32, then: PromptFor| Overlay::Prompt {
            title: title.into(),
            hint: hint.into(),
            input: Input::with(&now.to_string()),
            secret: false,
            then,
        };
        match setting {
            Setting::Theme => self.command(Command::Theme),
            Setting::Motion => self.command(Command::Motion),
            Setting::Icons => self.command(Command::Icons),
            Setting::LockAfter => self.command(Command::LockAfter),
            Setting::ClipSeconds => self.command(Command::ClearClipboard),
            Setting::RevealSeconds => self.command(Command::RevealSeconds),
            Setting::Shelf => self.command(Command::Shelf),
            Setting::Password => self.command(Command::ChangePassword),
            Setting::Rekey => self.command(Command::Rekey),
            Setting::Unlocks => self.command(Command::Unlocks),
            Setting::Duress => self.command(Command::Duress),
            Setting::Kit => self.command(Command::Kit),
            Setting::VaultName => self.command(Command::RenameVault),
            Setting::Nested => {
                let inside = ui.engine.nested_in().is_some();
                self.command(if inside { Command::LeaveNested } else { Command::Nested });
            }
            Setting::TrashDays => {
                let now = ui.info.as_ref().map_or(0, |i| i.trash_days);
                self.overlay = Some(number("Empty the trash after", "Days. 0 keeps things until you empty it", now, PromptFor::TrashDays));
            }
            Setting::HistoryLimit => {
                let now = ui.info.as_ref().map_or(0, |i| i.history_limit);
                self.overlay = Some(number("Past values kept per field", "How many. 0 keeps them all", now, PromptFor::HistoryLimit));
            }
            Setting::SyncSettings => self.command(Command::SyncSettings),
            Setting::SkipLocal => self.command(Command::SkipLocal),
            Setting::Import => self.command(Command::Import),
            Setting::Export => self.command(Command::Export),
            Setting::MergeFile => self.command(Command::MergeFile),
            Setting::ReceiveItem => self.command(Command::ReceiveItem),
            Setting::AddDevice => self.command(Command::AddDevice),
            Setting::IntoApp => self.command(Command::IntoApp),
            Setting::Panic => self.command(Command::Panic),
            Setting::HealthChecks => self.pick_checks(""),
            Setting::CodeSort | Setting::GenMode => self.adjust(setting, true),
            Setting::GenLength => {
                self.overlay = Some(number("Length", "How long a random password starts out, 8 to 128", self.prefs.gen_length, PromptFor::GenLength));
            }
            Setting::GenWords => {
                self.overlay = Some(number("Words", "How many words a passphrase starts out with, 3 to 20", self.prefs.gen_words, PromptFor::GenWords));
            }
            Setting::AutoTag
            | Setting::CodeHidden
            | Setting::CodeNext
            | Setting::CodeGroups
            | Setting::GenSymbols
            | Setting::GenAmbiguous
            | Setting::GenBits
            | Setting::HealthScore => {
                if let Some(key) = setting.synced_toggle() {
                    let on = self.prefs.synced(key) == json!(true);
                    self.set_synced(key, &json!(!on));
                }
            }
        }
    }

    /// Keeps the theme on screen.
    fn keep_theme(&mut self) {
        self.theme.name.clone_into(&mut self.prefs.theme);
        self.prefs.save();
        self.push_setting("tui_theme");
    }

    /// Goes back to the saved theme from one only being looked at.
    fn saved_theme(&mut self) {
        self.theme = Theme { g: self.theme.g, ..Theme::pick(&self.prefs.theme) };
    }

    /// A key on the screen that moves a vault. Returns whether the screen stays, or `None` when
    /// this has already decided what is open.
    fn link_key(&mut self, link: &mut LinkUi, key: KeyEvent) -> Option<bool> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match (&link.stage, key.code) {
            (Stage::Received { path, .. }, KeyCode::Enter | KeyCode::Esc) => {
                // A vault that went into the app's folder opens as the app's.
                let path = crate::app_folder::root_of(path).unwrap_or_else(|| path.clone());
                if let Screen::Door(door) = &mut self.screen {
                    if door.mode == door::Mode::Create {
                        door.toggle_mode();
                    }
                    door.path.set(&path.to_string_lossy());
                    door.focus = door::Field::Password;
                    door.notice = Some("Your vault is here. Unlock it with its master password".into());
                }
                Some(false)
            }
            (Stage::Sent { .. }, KeyCode::Enter | KeyCode::Esc) => {
                self.say(Level::Good, "Sent. Unlock it on the other device with the master password");
                Some(false)
            }
            (Stage::Failed(_), KeyCode::Char('r') | KeyCode::Enter) => {
                link.restart();
                Some(true)
            }
            (Stage::Digits { .. }, KeyCode::Char('y' | 'Y') | KeyCode::Enter) => {
                link.answer(true);
                Some(true)
            }
            (Stage::Digits { .. }, KeyCode::Char('n' | 'N')) => {
                link.answer(false);
                Some(true)
            }
            (Stage::Waiting { code: Some(code), .. }, KeyCode::Char('c' | 'y')) if !ctrl => {
                let code = code.clone();
                let wait = self.clip_for();
                let route = self.clip.copy(&code, true, wait);
                self.copied("Code", route, true);
                Some(true)
            }
            (Stage::Waiting { .. }, KeyCode::Char('z')) => {
                // Flip whatever was drawn last; with no choice yet, that was what fitted.
                let big = !link.big.unwrap_or(self.link_drew_big);
                link.big = Some(big);
                Some(true)
            }
            (Stage::Searching, KeyCode::Up) => {
                link.at = link.at.saturating_sub(1);
                Some(true)
            }
            (Stage::Searching, KeyCode::Down) => {
                link.at = (link.at + 1).min(link.found.len().saturating_sub(1));
                Some(true)
            }
            (Stage::Searching, KeyCode::Enter) => {
                if link.code.is_empty() {
                    link.send_to_picked();
                } else {
                    link.send_to_code();
                }
                Some(true)
            }
            (Stage::Searching, KeyCode::Esc) if !link.code.is_empty() => {
                link.code.clear();
                Some(true)
            }
            (_, KeyCode::Esc) => Some(false),
            (Stage::Searching, _) => {
                link.code.key(key);
                Some(true)
            }
            _ => Some(true),
        }
    }

    /// A key while one item is handed over. Returns whether the screen stays.
    fn handover_key(&mut self, ui: &mut HandoverUi, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        // With a box on screen, letters go in it.
        let typing = !matches!(ui.step, Step::Sealed { .. });
        match key.code {
            KeyCode::Esc => false,
            KeyCode::Char('y') if ctrl => self.copy_handover(ui),
            KeyCode::Char('c' | 'y') if !typing => self.copy_handover(ui),
            KeyCode::Char('z') if ctrl || !typing => {
                // Flip whatever was drawn last; with no choice yet, that was what fitted.
                ui.big = Some(!ui.big.unwrap_or(self.link_drew_big));
                true
            }
            KeyCode::Enter if !typing => false,
            KeyCode::Enter => {
                let Screen::Vault(vault) = &mut self.screen else { return false };
                if matches!(ui.step, Step::Ask { .. }) {
                    ui.seal(&mut vault.engine);
                    return true;
                }
                let Some(id) = ui.open(&mut vault.engine) else { return true };
                vault.reload();
                vault.show_entry(&id);
                let title = vault.detail.as_ref().map_or_else(|| "The item".to_owned(), |d| d.row.title.clone());
                self.say(Level::Good, format!("{title} is here"));
                false
            }
            _ => {
                if typing && ui.input.key(key) == crate::input::Edit::Changed {
                    ui.error = None;
                }
                true
            }
        }
    }

    /// Copies the code a handover shows. It holds nothing anyone else can open, so it is not
    /// cleared again.
    fn copy_handover(&mut self, ui: &HandoverUi) -> bool {
        if let Some(code) = ui.code() {
            let route = self.clip.copy(code, false, Duration::ZERO);
            self.copied(if matches!(ui.step, Step::Sealed { .. }) { "Sealed item" } else { "Code" }, route, false);
        }
        true
    }

    fn mouse(&mut self, mouse: MouseEvent) {
        let at = Position::new(mouse.column, mouse.row);
        let landed = crate::draw::hit_at(&self.hits, self.overlay_from, at);
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let double = self
                    .last_click
                    .is_some_and(|(where_, when)| where_ == at && when.elapsed() < Duration::from_millis(400));
                self.last_click = Some((at, Instant::now()));
                match landed {
                    // Outside an open overlay: the light ones close, the rest stay.
                    Some(None) => {
                        if matches!(self.overlay, Some(Overlay::Themes { .. })) {
                            self.saved_theme();
                        }
                        if matches!(self.overlay, Some(Overlay::Help { .. } | Overlay::Themes { .. } | Overlay::Palette { .. } | Overlay::Pick { .. })) {
                            self.overlay = None;
                        }
                    }
                    Some(Some(hit)) => self.click(hit, double),
                    None => {}
                }
            }
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                let by: isize = if mouse.kind == MouseEventKind::ScrollDown { 1 } else { -1 };
                let landed = landed.flatten();
                self.scroll(by, landed, at);
            }
            _ => {}
        }
    }

    /// A left click on something drawn.
    fn click(&mut self, hit: Hit, double: bool) {
        let plain = |code| KeyEvent::new(code, KeyModifiers::NONE);
        match hit {
            Hit::Cover => {
                if matches!(self.overlay, Some(Overlay::Help { .. })) {
                    self.overlay = None;
                }
            }
            Hit::Key(key) => self.key(key),
            Hit::DoorField(field) => {
                if let Screen::Door(door) = &mut self.screen {
                    door.focus = field;
                }
            }
            Hit::Recent(n) => {
                if let Screen::Door(door) = &mut self.screen {
                    door.recent = Some(n);
                }
                self.key(plain(KeyCode::Enter));
            }
            Hit::PaletteRow(n) => {
                if let Some(Overlay::Palette { at, .. }) = &mut self.overlay {
                    *at = n;
                }
                self.key(plain(KeyCode::Enter));
            }
            Hit::PickRow(n) => {
                if let Some(Overlay::Pick { at, .. }) = &mut self.overlay {
                    *at = n;
                }
                self.key(plain(KeyCode::Enter));
            }
            Hit::ThemeRow(n) => {
                if let Some(Overlay::Themes { at }) = &mut self.overlay {
                    let same = *at == n;
                    *at = n;
                    self.theme = self.theme.to(crate::theme::ALL[n]);
                    if same || double {
                        self.key(plain(KeyCode::Enter));
                    }
                }
            }
            Hit::EditorRow(n) | Hit::EditorName(n) => {
                if let Some(Overlay::Editor(editor)) = &mut self.overlay {
                    editor.at = n.min(editor.rows.len().saturating_sub(1));
                    editor.on_name = matches!(hit, Hit::EditorName(_));
                    let row = editor.row();
                    if row.is_action() || (double && matches!(row.input.as_str(), "toggle" | "choice")) {
                        self.key(plain(KeyCode::Char(' ')));
                    }
                }
            }
            Hit::LinkDevice(n) => {
                if let Some(Overlay::Link(link)) = &mut self.overlay {
                    link.at = n;
                    link.send_to_picked();
                }
            }
            Hit::Section(n) => {
                let Screen::Vault(ui) = &mut self.screen else { return };
                // The sidebar is beside every tab where there is room for it.
                ui.tab = Tab::Items;
                ui.pane = Pane::Sidebar;
                if n != ui.section {
                    ui.section = n;
                    ui.list.select(Some(0));
                    ui.refresh_list(None);
                }
            }
            Hit::Row(n) => {
                let Screen::Vault(ui) = &mut self.screen else { return };
                ui.pane = Pane::List;
                if ui.list.selected() != Some(n) {
                    ui.list.select(Some(n));
                    ui.load_detail();
                }
                if double {
                    ui.pane = Pane::Detail;
                }
            }
            Hit::Line(n) => {
                let Screen::Vault(ui) = &mut self.screen else { return };
                ui.pane = Pane::Detail;
                ui.line = n;
                if double {
                    self.copy_line();
                }
            }
            Hit::Code(n) => {
                let Screen::Vault(ui) = &mut self.screen else { return };
                ui.code_at = n;
                if double {
                    self.codes_key(plain(KeyCode::Enter));
                }
            }
            Hit::Knob(n) => {
                let Screen::Vault(ui) = &mut self.screen else { return };
                let same = ui.generator.at == n;
                ui.generator.at = n;
                if same || double {
                    self.generator_key(plain(KeyCode::Char(' ')));
                }
            }
            Hit::HealthGroup(n) => {
                let Screen::Vault(ui) = &mut self.screen else { return };
                ui.health_group = n;
                ui.health_at = 0;
            }
            Hit::HealthEntry(n) => {
                let Screen::Vault(ui) = &mut self.screen else { return };
                ui.health_at = n;
                if double {
                    self.health_key(plain(KeyCode::Enter));
                }
            }
            Hit::Setting(n) => {
                let Screen::Vault(ui) = &mut self.screen else { return };
                let same = ui.settings_at == n;
                ui.settings_at = n;
                if same || double {
                    self.settings_key(plain(KeyCode::Enter));
                }
            }
        }
    }

    /// The wheel, over whatever is under the pointer.
    fn scroll(&mut self, by: isize, over: Option<Hit>, at: Position) {
        let step = |n: usize, by: isize, len: usize| n.saturating_add_signed(by).min(len.saturating_sub(1));
        match &mut self.overlay {
            Some(Overlay::Palette { input, at: picked }) => {
                *picked = step(*picked, by, palette_matches(input.text()).len());
                return;
            }
            Some(Overlay::Pick { items, at: picked, .. }) => {
                *picked = step(*picked, by, items.len());
                return;
            }
            Some(Overlay::Help { scroll } | Overlay::Notice { scroll, .. }) => {
                *scroll = scroll.saturating_add_signed(by as i16);
                return;
            }
            Some(Overlay::Themes { at: picked }) => {
                *picked = step(*picked, by, crate::theme::ALL.len());
                self.theme = self.theme.to(crate::theme::ALL[*picked]);
                return;
            }
            Some(Overlay::Editor(editor)) => {
                editor.at = step(editor.at, by, editor.rows.len());
                editor.on_name = false;
                return;
            }
            Some(Overlay::Link(link)) => {
                link.at = step(link.at, by, link.found.len());
                return;
            }
            Some(_) => return,
            None => {}
        }
        let Screen::Vault(ui) = &mut self.screen else { return };
        match ui.tab {
            Tab::Items => {
                if matches!(over, Some(Hit::Line(_))) || ui.areas.detail.contains(at) {
                    ui.move_line(by);
                } else if matches!(over, Some(Hit::Section(_))) || ui.areas.sidebar.contains(at) {
                    ui.move_section(by);
                } else {
                    ui.move_list(by);
                }
            }
            Tab::Codes => {
                let cols = ui.areas.code_cols.max(1) as isize;
                ui.code_at = step(ui.code_at, by * cols, ui.codes.len());
            }
            Tab::Generator => {
                // Over a setting, the wheel changes it; elsewhere it moves between them.
                if let Some(Hit::Knob(n)) = over {
                    ui.generator.at = n;
                    ui.generator.adjust(-by.signum() as i32);
                    self.regenerate();
                } else {
                    let len = ui.generator.knobs().len();
                    ui.generator.at = step(ui.generator.at, by, len);
                }
            }
            Tab::Health => {
                if let Some(Hit::HealthGroup(_)) = over {
                    ui.step_health_group(by);
                } else {
                    let len = ui.health_ids(ui.health_group).len();
                    ui.health_at = step(ui.health_at, by, len);
                }
            }
            Tab::Settings => ui.settings_at = step(ui.settings_at, by, settings::all().len()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_prefers_close_matches() {
        let found = palette_matches("copy pa");
        assert_eq!(found[0].0, Command::CopyPassword);
        let found = palette_matches("gen");
        assert_eq!(found[0].0, Command::Generator);
        assert!(palette_matches("zzzz").is_empty());
        assert_eq!(palette_matches("").len(), COMMANDS.len());
    }
}
