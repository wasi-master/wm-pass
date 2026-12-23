//! Files on disk: the vault itself, and the little the terminal app remembers between runs.
//!
//! Nothing written here holds a secret. The preferences file keeps paths, a theme and two
//! timers; the generation file keeps vault ids and revision numbers, shared with `wmpass`
//! so either one notices a copy rolled back behind the other's back.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use wmpass_core::vault::{Freshness, check_freshness, hex};

/// Where state lives: `WMPASS_STATE_DIR`, then the platform's usual place.
pub fn state_dir() -> Option<PathBuf> {
    // Tests never touch the real state of whoever runs them.
    if cfg!(test) {
        return Some(std::env::temp_dir().join(format!("wmpass-tui-test-{}", std::process::id())));
    }
    if let Some(dir) = std::env::var_os("WMPASS_STATE_DIR") {
        return Some(PathBuf::from(dir));
    }
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))?;
    Some(base.join("wmpass"))
}

/// What the terminal app remembers.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Prefs {
    /// Vault files opened before, most recent first.
    pub recent: Vec<PathBuf>,
    /// Theme name.
    pub theme: String,
    /// `nerd` for Nerd Font icons.
    pub icons: String,
    /// Whether pages, popups and messages fade in.
    pub motion: bool,
    /// Lock after this many minutes without a key press. Zero never locks.
    pub lock_minutes: u32,
    /// Clear a copied secret after this many seconds. Zero leaves it. Stored under the apps' own
    /// name: the 30 seconds older versions saved, with no way to change it, give way to 60.
    #[serde(rename = "clipboard_seconds")]
    pub clip_seconds: u32,
    /// Hide a revealed secret after this many seconds. Zero keeps it until the item is left.
    pub reveal_seconds: u32,
    /// This device's number, which breaks ties when two copies merge.
    pub device: u32,
    /// Whether the settings in [`SYNCED`] follow the vault to other devices.
    pub sync_settings: bool,
    /// Keys from those that stay on this device, such as `tui_theme`.
    pub sync_skip: Vec<String>,
    /// Items left out of one health check, as `check:id`, the way every app keeps them.
    pub health_ignored: Vec<String>,
    /// Leaves logins only for the router, a NAS or other devices at home out of Health.
    pub health_skip_local: bool,
    /// Checks Health does not list, by the names every app uses. One the terminal has no group
    /// for, such as `breached`, is kept as it came.
    pub health_hidden: Vec<String>,
    /// Whether Health shows its score.
    pub health_score: bool,
    /// Whether a new item without tags gets the one its site is known for.
    pub auto_tag: bool,
    /// Whether the Codes tab hides each code until it is asked for.
    pub code_hidden: bool,
    /// `name`, or `default` for the vault's own order.
    pub code_sort: String,
    /// Whether the code after this one shows near the change.
    pub code_next: bool,
    /// Whether a code is written in two groups.
    pub code_groups: bool,
    /// What the generator starts with: a type by the apps' name for it. One the terminal does
    /// not have is kept, and a random password made in its place.
    pub gen_mode: String,
    pub gen_length: u32,
    pub gen_words: u32,
    pub gen_symbols: bool,
    pub gen_no_ambiguous: bool,
    /// Whether the generator shows strength in bits.
    pub gen_show_bits: bool,
}

/// The settings that follow the vault, by the key they travel under. The terminal's themes are
/// not the apps' themes, so they and the icons travel under names of their own; the rest are
/// shared with every app.
pub const SYNCED: [&str; 18] = [
    "tui_theme",
    "tui_icons",
    "reveal_seconds",
    "health_ignored",
    "health_skip_local",
    "health_hidden",
    "health_score",
    "auto_tag",
    "code_hidden",
    "code_sort",
    "code_next",
    "code_groups",
    "gen_mode",
    "gen_length",
    "gen_words",
    "gen_symbols",
    "gen_no_ambiguous",
    "gen_show_bits",
];

/// The longest time a shown secret can stay, in seconds, other than until the item is left.
pub const REVEAL_MOST: u32 = 3600;

/// Puts `new` in `slot`. Returns whether that changed it.
fn put<T: PartialEq>(slot: &mut T, new: T) -> bool {
    let changed = *slot != new;
    *slot = new;
    changed
}

fn text_list(text: &str) -> Vec<String> {
    text.split(',').filter(|part| !part.is_empty()).map(str::to_owned).collect()
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            recent: Vec::new(),
            theme: String::new(),
            icons: String::new(),
            motion: true,
            lock_minutes: 5,
            clip_seconds: 60,
            reveal_seconds: 45,
            device: 0,
            sync_settings: true,
            sync_skip: Vec::new(),
            health_ignored: Vec::new(),
            health_skip_local: true,
            health_hidden: Vec::new(),
            health_score: true,
            auto_tag: true,
            code_hidden: false,
            code_sort: "default".to_owned(),
            code_next: true,
            code_groups: true,
            gen_mode: "password".to_owned(),
            gen_length: 20,
            gen_words: 4,
            gen_symbols: true,
            gen_no_ambiguous: false,
            gen_show_bits: true,
        }
    }
}

const RECENT_KEPT: usize = 8;

impl Prefs {
    /// The switch a synced setting is, if it is one.
    fn flag(&mut self, key: &str) -> Option<&mut bool> {
        Some(match key {
            "health_skip_local" => &mut self.health_skip_local,
            "health_score" => &mut self.health_score,
            "auto_tag" => &mut self.auto_tag,
            "code_hidden" => &mut self.code_hidden,
            "code_next" => &mut self.code_next,
            "code_groups" => &mut self.code_groups,
            "gen_symbols" => &mut self.gen_symbols,
            "gen_no_ambiguous" => &mut self.gen_no_ambiguous,
            "gen_show_bits" => &mut self.gen_show_bits,
            _ => return None,
        })
    }

    /// A setting from [`SYNCED`], as it travels.
    pub fn synced(&self, key: &str) -> Value {
        match key {
            "tui_theme" => json!(self.theme),
            "tui_icons" => json!(self.icons),
            "reveal_seconds" => json!(self.reveal_seconds),
            "health_ignored" => json!(self.ignored_text()),
            "health_skip_local" => json!(self.health_skip_local),
            "health_hidden" => json!(self.health_hidden.join(",")),
            "health_score" => json!(self.health_score),
            "auto_tag" => json!(self.auto_tag),
            "code_hidden" => json!(self.code_hidden),
            "code_sort" => json!(self.code_sort),
            "code_next" => json!(self.code_next),
            "code_groups" => json!(self.code_groups),
            "gen_mode" => json!(self.gen_mode),
            "gen_length" => json!(self.gen_length),
            "gen_words" => json!(self.gen_words),
            "gen_symbols" => json!(self.gen_symbols),
            "gen_no_ambiguous" => json!(self.gen_no_ambiguous),
            "gen_show_bits" => json!(self.gen_show_bits),
            _ => Value::Null,
        }
    }

    /// Takes a setting from [`SYNCED`] as another device left it. Returns whether it changed. A
    /// value of the wrong kind is left alone.
    pub fn take_synced(&mut self, key: &str, value: &Value) -> bool {
        if let Some(flag) = self.flag(key) {
            return value.as_bool().is_some_and(|on| put(flag, on));
        }
        let number = value.as_u64().and_then(|n| u32::try_from(n).ok());
        let word = value.as_str().filter(|word| !word.is_empty() && word.len() <= 32).map(str::to_owned);
        match key {
            "reveal_seconds" => number.filter(|n| *n <= REVEAL_MOST).is_some_and(|n| put(&mut self.reveal_seconds, n)),
            "gen_length" => number.is_some_and(|n| put(&mut self.gen_length, n)),
            "gen_words" => number.is_some_and(|n| put(&mut self.gen_words, n)),
            "gen_mode" => word.is_some_and(|word| put(&mut self.gen_mode, word)),
            "code_sort" => word.filter(|w| w == "default" || w == "name").is_some_and(|word| put(&mut self.code_sort, word)),
            "tui_theme" => value.as_str().is_some_and(|name| put(&mut self.theme, name.to_owned())),
            "tui_icons" => value.as_str().is_some_and(|name| put(&mut self.icons, name.to_owned())),
            "health_hidden" => value.as_str().is_some_and(|text| put(&mut self.health_hidden, text_list(text))),
            "health_ignored" => {
                let before = self.health_ignored.clone();
                if let Some(text) = value.as_str() {
                    self.set_ignored_text(text);
                }
                before != self.health_ignored
            }
            _ => false,
        }
    }

    /// Lists a check in Health, or leaves it out.
    pub fn hide_check(&mut self, check: &str, hide: bool) {
        self.health_hidden.retain(|c| c != check);
        if hide {
            self.health_hidden.push(check.to_owned());
        }
    }

    /// The ignored items by check, as the health report takes them.
    pub fn ignored_checks(&self) -> std::collections::BTreeMap<String, Vec<String>> {
        let mut out: std::collections::BTreeMap<String, Vec<String>> = std::collections::BTreeMap::new();
        for pair in &self.health_ignored {
            if let Some((check, id)) = pair.split_once(':').filter(|(check, id)| !check.is_empty() && !id.is_empty()) {
                out.entry(check.to_owned()).or_default().push(id.to_owned());
            }
        }
        out
    }

    /// Leaves one item out of one check, or counts it again.
    pub fn ignore_health(&mut self, check: &str, id: &str, ignore: bool) {
        let pair = format!("{check}:{id}");
        self.health_ignored.retain(|p| *p != pair);
        if ignore {
            self.health_ignored.push(pair);
        }
        self.health_ignored.sort();
    }

    /// The ignored list as the other apps write it: pairs joined by commas.
    pub fn ignored_text(&self) -> String {
        self.health_ignored.join(",")
    }

    /// Takes the ignored list as another app wrote it.
    pub fn set_ignored_text(&mut self, text: &str) {
        self.health_ignored = text.split(',').filter(|p| p.contains(':')).map(str::to_owned).collect();
        self.health_ignored.sort();
    }

    fn path() -> Option<PathBuf> {
        state_dir().map(|dir| dir.join("tui.json"))
    }

    /// The preferences a file holds. The 20 seconds older versions showed a secret for, saved
    /// whether or not anyone chose them, give way to the apps' 45; `auto_tag` is in every file
    /// written since. Left alone, they would travel to the apps as if chosen here.
    fn parse(bytes: &[u8]) -> Option<Self> {
        let raw: Value = serde_json::from_slice(bytes).ok()?;
        let old = raw.get("auto_tag").is_none();
        let mut prefs: Self = serde_json::from_value(raw).ok()?;
        if old && prefs.reveal_seconds == 20 {
            prefs.reveal_seconds = Self::default().reveal_seconds;
        }
        Some(prefs)
    }

    /// Reads the preferences, or the defaults when there are none.
    pub fn load() -> Self {
        let mut prefs: Self = Self::path()
            .and_then(|path| fs::read(path).ok())
            .and_then(|bytes| Self::parse(&bytes))
            .unwrap_or_default();
        if prefs.device == 0 {
            let mut bytes = [0u8; 4];
            let _ = getrandom::fill(&mut bytes);
            prefs.device = u32::from_le_bytes(bytes).max(1);
            prefs.save();
        }
        prefs
    }

    /// Writes the preferences. A failure only costs remembering them.
    pub fn save(&self) {
        let Some(path) = Self::path() else { return };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_vec_pretty(self) {
            let _ = fs::write(path, text);
        }
    }

    /// Moves a path to the top of the recent list.
    pub fn remember(&mut self, path: &Path) {
        let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
        self.recent.retain(|p| *p != path);
        self.recent.insert(0, path);
        self.recent.truncate(RECENT_KEPT);
        self.save();
    }
}

fn seen_file() -> Option<PathBuf> {
    state_dir().map(|dir| dir.join("seen.json"))
}

fn seen_generations() -> HashMap<String, u64> {
    seen_file()
        .and_then(|path| fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn vault_id(file: &[u8]) -> Option<String> {
    wmpass_core::format::Header::parse(file)
        .ok()
        .map(|header| hex(header.vault_id()))
}

/// The highest revision of this vault seen on this device.
pub fn seen_generation(file: &[u8]) -> u64 {
    vault_id(file)
        .and_then(|id| seen_generations().get(&id).copied())
        .unwrap_or(0)
}

/// Whether this copy is older than one seen here before.
pub fn rolled_back(file: &[u8], generation: u64) -> Option<(u64, u64)> {
    match check_freshness(seen_generation(file), generation) {
        Freshness::Rollback { seen, file } => Some((seen, file)),
        _ => None,
    }
}

/// Records the revision just read or written.
pub fn remember_generation(file: &[u8], generation: u64) {
    let (Some(path), Some(id)) = (seen_file(), vault_id(file)) else {
        return;
    };
    let mut seen = seen_generations();
    let slot = seen.entry(id).or_default();
    *slot = (*slot).max(generation);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_vec(&seen) {
        let _ = fs::write(path, text);
    }
}

/// Reads a file, with its name in any error.
pub fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Writes through a temporary file and a rename, keeping the old file as `.bak`, so a crash
/// at any moment leaves a readable vault.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    fs::write(&temp, bytes).map_err(|e| format!("{}: {e}", temp.display()))?;
    restrict(&temp);
    if path.exists() {
        let mut backup = path.as_os_str().to_owned();
        backup.push(".bak");
        fs::copy(path, PathBuf::from(backup)).map_err(|e| format!("could not keep a backup: {e}"))?;
    }
    fs::rename(&temp, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Writes a new file nobody else may read, at any moment. Refuses to replace one.
pub fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => format!("{} already exists", path.display()),
        _ => format!("{}: {e}", path.display()),
    })?;
    file.write_all(bytes).and_then(|()| file.sync_all()).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(unix)]
fn restrict(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn restrict(_path: &Path) {}

/// Where a vault's attachments live: beside it, as the command line keeps them, or under
/// `blobs/` for a vault in the desktop app's folder.
pub fn blob_dir(vault: &Path) -> PathBuf {
    match (crate::app_folder::root_of(vault), vault.file_name()) {
        (Some(root), Some(name)) => root.join("blobs").join(name),
        _ => vault.with_extension("blobs"),
    }
}

/// A file's size and time, to notice another program writing it.
pub fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// Expands a leading `~`, which a shell would have done for an argument.
pub fn expand(text: &str) -> PathBuf {
    let text = text.trim();
    if let Some(rest) = text.strip_prefix("~/").or_else(|| text.strip_prefix("~\\"))
        && let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))
    {
        return PathBuf::from(home).join(rest);
    }
    PathBuf::from(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_paths_stay_unique_and_few() {
        let mut prefs = Prefs::default();
        for n in 0..12 {
            let path = PathBuf::from(format!("/v{n}"));
            prefs.recent.retain(|p| *p != path);
            prefs.recent.insert(0, path);
            prefs.recent.truncate(RECENT_KEPT);
        }
        assert_eq!(prefs.recent.len(), RECENT_KEPT);
        assert_eq!(prefs.recent[0], PathBuf::from("/v11"));
    }

    #[test]
    fn the_clipboard_waits_a_minute_as_in_the_apps() {
        assert_eq!(Prefs::default().clip_seconds, 60);
        // The 30 seconds older versions saved, under the old key, give way to the new default.
        let old: Prefs = serde_json::from_str(r#"{"clip_seconds": 30, "lock_minutes": 9}"#).expect("old prefs");
        assert_eq!((old.clip_seconds, old.lock_minutes), (60, 9));
        let new: Prefs = serde_json::from_str(r#"{"clipboard_seconds": 15}"#).expect("new prefs");
        assert_eq!(new.clip_seconds, 15);
    }

    #[test]
    fn the_old_reveal_time_gives_way_and_a_chosen_one_stays() {
        let old = Prefs::parse(br#"{"reveal_seconds": 20, "lock_minutes": 9}"#).expect("old");
        assert_eq!((old.reveal_seconds, old.lock_minutes), (45, 9));
        assert_eq!(Prefs::parse(br#"{"reveal_seconds": 60}"#).expect("old").reveal_seconds, 60);
        assert_eq!(Prefs::parse(br#"{"reveal_seconds": 20, "auto_tag": true}"#).expect("new").reveal_seconds, 20);
    }

    #[test]
    fn every_synced_setting_travels_and_a_wrong_kind_is_left() {
        let from = Prefs {
            theme: "day".into(),
            icons: "nerd".into(),
            reveal_seconds: 0,
            health_ignored: vec!["weak:a".into()],
            health_skip_local: false,
            health_hidden: vec!["breached".into(), "old".into()],
            health_score: false,
            auto_tag: false,
            code_hidden: true,
            code_sort: "name".into(),
            code_next: false,
            code_groups: false,
            gen_mode: "pattern".into(),
            gen_length: 32,
            gen_words: 6,
            gen_symbols: false,
            gen_no_ambiguous: true,
            gen_show_bits: false,
            ..Prefs::default()
        };
        let mut to = Prefs::default();
        for key in SYNCED {
            assert_ne!(from.synced(key), Prefs::default().synced(key), "{key} is not one of the test's");
            assert!(to.take_synced(key, &from.synced(key)), "{key}");
            assert!(!to.take_synced(key, &from.synced(key)), "{key} twice is no change");
            assert!(!to.take_synced(key, &json!([1])), "{key} of the wrong kind");
        }
        assert_eq!(to, from);
        assert!(!to.take_synced("code_sort", &json!("sideways")));
        assert!(!to.take_synced("reveal_seconds", &json!(REVEAL_MOST + 1)));
    }

    #[test]
    fn a_tilde_means_home() {
        if let Some(home) = std::env::var_os("HOME") {
            assert_eq!(expand("~/a.wmvault"), PathBuf::from(home).join("a.wmvault"));
        }
        assert_eq!(expand(" /x/y "), PathBuf::from("/x/y"));
    }

    #[test]
    fn writing_keeps_the_last_copy() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("v.wmvault");
        write_atomic(&path, b"one").expect("first");
        write_atomic(&path, b"two").expect("second");
        assert_eq!(fs::read(&path).expect("read"), b"two");
        assert_eq!(fs::read(dir.path().join("v.wmvault.bak")).expect("bak"), b"one");
        assert!(write_new(&path, b"x").is_err(), "never replaces a file");
    }
}
