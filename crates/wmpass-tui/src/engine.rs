//! The open vault, through the session every shell uses. Views come back without secrets;
//! a secret comes back only when one is asked for, as bytes wiped once used.
//!
//! The file on disk is written after every change, through a temporary file and a rename.
//! When another program, such as a sync client, writes the file meanwhile, its copy is
//! merged in before the next write rather than overwritten.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use wmpass_core::model::Entry;
use wmpass_lan::LanError;
use wmpass_lan::share::{self, ShareReceiver};
use wmpass_session::{Call, Reply, Service, SessionError};
use zeroize::Zeroizing;

use crate::{app_folder, held};
use crate::store;

mod access;
pub use access::{Check, Proof, Slot, Way, check_shares, recover};

/// The time now, in milliseconds.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// One row in the list, as the session describes it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Row {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub subtitle: String,
    pub site: Option<String>,
    pub color: Option<String>,
    pub folder: Option<String>,
    pub tags: Vec<String>,
    pub pinned: bool,
    pub favourite: bool,
    pub hidden: bool,
    pub trashed: bool,
    pub has_password: bool,
    pub has_otp: bool,
    pub has_passkey: bool,
    pub attachments: usize,
    pub modified_ms: u64,
    /// When it deletes itself for good, if it is set to.
    pub destroy_at_ms: Option<u64>,
}

/// A field of an entry's kind.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct FieldRow {
    pub key: String,
    pub label: String,
    pub input: String,
    pub secret: bool,
    pub choices: Vec<String>,
    /// Values people type often, offered as the field is filled.
    pub suggestions: Vec<String>,
    pub has_value: bool,
    pub value: Option<Value>,
}

/// A field the user added.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct CustomRow {
    pub index: usize,
    pub name: String,
    pub kind: String,
    pub has_value: bool,
    pub value: Option<String>,
}

/// One-time code settings, without the seed.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct OtpInfo {
    pub issuer: String,
    pub account: String,
    pub kind: String,
    pub digits: u32,
    pub period: Option<u32>,
    /// For an entry's own code: the same text for as long as the same code comes next.
    pub set_at: Option<String>,
}

/// An attachment.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Attachment {
    pub blob: String,
    pub name: String,
    pub mime: String,
    pub size: u64,
}

/// A passkey's public side.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Passkey {
    pub rp_id: String,
    pub user_name: String,
    pub created_ms: u64,
}

/// A past value.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Revision {
    pub index: usize,
    pub field: String,
    pub at_ms: u64,
}

/// When an entry's password is due to be changed.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct Reminders {
    pub change_every_days: Option<u32>,
    pub expires_ms: Option<u64>,
    pub warn_days: u32,
}

/// Everything about one entry except its secrets.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Detail {
    #[serde(flatten)]
    pub row: Row,
    pub created_ms: u64,
    pub fields: Vec<FieldRow>,
    pub custom_fields: Vec<CustomRow>,
    pub has_notes: bool,
    pub sites: Vec<Value>,
    pub otp: Option<OtpInfo>,
    pub passkeys: Vec<Passkey>,
    pub attachment_list: Vec<Attachment>,
    pub history: Vec<Revision>,
    pub alias: Option<String>,
    pub questions: Vec<String>,
    /// Where the site lets you change the password, for a login saved for a website.
    pub change_password: Option<String>,
    /// The items this one lists under Linked.
    pub links: Vec<String>,
    pub reminders: Reminders,
}

/// The vault's own settings.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct VaultInfo {
    pub name: String,
    pub entries: usize,
    pub trash_days: u32,
    pub history_limit: u32,
}

/// A live one-time code.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Code {
    pub id: String,
    pub title: String,
    pub site: Option<String>,
    pub otp: OtpInfo,
    pub code: Option<Wiped>,
    pub next_code: Option<Wiped>,
    pub seconds_left: Option<u32>,
}

/// Text that is wiped when dropped and never printed by `Debug`.
#[derive(Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(transparent)]
pub struct Wiped(String);

impl Wiped {
    pub fn new(text: &str) -> Self {
        Self(text.to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Wiped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Wiped(..)")
    }
}

impl Drop for Wiped {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.0.zeroize();
    }
}

/// A folder.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Folder {
    pub id: String,
    pub name: String,
    pub parent: Option<String>,
}

/// The health report, as entry ids.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Health {
    pub weak: Vec<String>,
    pub reused: Vec<Vec<String>>,
    pub old: Vec<String>,
    pub missing_two_factor: Vec<String>,
    pub insecure_url: Vec<String>,
    pub duplicates: Vec<Vec<String>>,
    /// Items sharing a password that look like one account saved twice.
    pub similar: Vec<Vec<String>>,
    pub expiring: Vec<String>,
    pub score: u8,
}

/// An item in a merge, as the plan names it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct MergeItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub changed_ms: u64,
}

/// How strong a password looks.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Strength {
    pub score: u8,
    pub crack_slow_hash: String,
    pub crack_fast_hash: String,
    pub warning: Option<String>,
    pub suggestions: Vec<String>,
}

/// Two passwords held against each other.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Compared {
    pub first: Strength,
    pub second: Strength,
    /// `first`, `second` or `even`.
    pub winner: String,
    /// How many times harder to guess the winner is.
    pub factor: f64,
}

/// What an import found, before it is applied.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ImportPreview {
    pub format: String,
    pub count: usize,
    pub titles: Vec<String>,
    pub skipped: Vec<String>,
}

/// How an unlock went.
#[derive(Debug)]
pub enum Unlock {
    /// Open.
    Opened(Box<Engine>, Option<(u64, u64)>),
    /// The password is wrong, or it is a duress password, which looks the same from here.
    Wrong,
    /// A key file is needed as well.
    NeedsKeyFile,
    /// A hardware key is needed, which this app cannot talk to.
    NeedsHardware,
    /// Too many wrong passwords: the next try is allowed at this time, in ms since 1970.
    Waiting(u64),
}

/// One unlocked vault and its file.
#[derive(Debug)]
pub struct Engine {
    service: Service,
    handle: u64,
    path: PathBuf,
    /// The vault's name.
    pub name: String,
    /// Whether it cannot be changed.
    pub read_only: bool,
    /// The file as last read or written, to notice someone else writing it.
    known: Option<(SystemTime, u64)>,
    /// The desktop app's folder, when the vault is the one it keeps. Its files all carry one
    /// time, so a change shows only in what they hold: `digest` is the file's hash.
    root: Option<PathBuf>,
    digest: Option<[u8; 32]>,
    /// The attachments the vault refers to as last written, which no removal may take: a merged
    /// item and the one in the trash it came from name the same file.
    referenced: HashSet<String>,
    /// Attachments that changes let go of, until the file is written without them.
    doomed: Vec<String>,
    /// Whether the hidden shelf is open.
    shelf_open: bool,
    /// The vault this one is nested in, open behind it, while a nested one is on screen.
    outer: Option<Box<Aside>>,
    /// The held copies whose changes are in the open vault. They go once its file is written.
    copies: Vec<PathBuf>,
    /// What became of changes that could not be saved, until someone is told.
    put_back: PutBack,
}

/// What became of changes that could not be saved, by the names of their vaults.
#[derive(Debug, Default)]
struct PutBack {
    /// In the vault again.
    back: Vec<String>,
    /// Kept until the vault is next opened.
    waiting: Vec<String>,
    /// Kept, but the copy does not open.
    stuck: Vec<String>,
}

/// What says which vault an [`Engine`] is working on, for the one put aside.
#[derive(Debug)]
struct Aside {
    handle: u64,
    path: PathBuf,
    name: String,
    read_only: bool,
    known: Option<(SystemTime, u64)>,
    digest: Option<[u8; 32]>,
    referenced: HashSet<String>,
    doomed: Vec<String>,
    copies: Vec<PathBuf>,
}

/// A vault nested in the open one.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Nested {
    pub file: String,
    pub name: String,
    /// Shared with other people, through a place only the apps reach.
    pub shared: bool,
}

fn reply_json<T: DeserializeOwned>(reply: &Reply) -> Result<T, String> {
    serde_json::from_str(&reply.json).map_err(|e| format!("unexpected reply: {e}"))
}

fn err(error: SessionError) -> String {
    error.message
}

fn secret_text(reply: Reply) -> Result<Zeroizing<String>, String> {
    let bytes = reply.secret.ok_or("no value came back")?;
    let text = std::str::from_utf8(&bytes).map_err(|_| "that value is not text".to_owned())?;
    Ok(Zeroizing::new(text.to_owned()))
}

/// The settings for a new key, which follow the computer's memory as the desktop app's do.
fn kdf() -> Value {
    crate::machine::memory_gib().map_or_else(|| json!({}), |gib| json!({"memory_gib": gib}))
}

/// Why the door refuses every password until `at`, in ms since 1970.
pub fn waiting_text(at: u64) -> String {
    format!("Too many wrong passwords. Try again in {} min", at.saturating_sub(now_ms()).div_ceil(60_000))
}

/// Creates a vault file and opens it. A folder makes the vault in the desktop app's folder
/// there, beside a decoy, as the app makes its first one.
pub fn create(path: &Path, name: &str, password: &[u8], device: u32) -> Result<Engine, String> {
    if path.is_dir() {
        return create_in_folder(path, name, password, device);
    }
    if path.exists() {
        return Err(format!("{} already exists", path.display()));
    }
    let mut service = Service::new(device);
    let args = json!({"name": name, "kdf": kdf()}).to_string();
    let reply = service
        .call("vault.create", Call { args: &args, secret: password, now_ms: now_ms(), ..Call::default() })
        .map_err(err)?;
    let opened: Value = reply_json(&reply)?;
    let mut engine = Engine {
        service,
        handle: opened["handle"].as_u64().ok_or("no handle came back")?,
        path: path.to_owned(),
        name: name.to_owned(),
        read_only: false,
        known: None,
        root: None,
        digest: None,
        referenced: HashSet::new(),
        doomed: Vec::new(),
        shelf_open: false,
        outer: None,
        copies: Vec::new(),
        put_back: PutBack::default(),
    };
    engine.save()?;
    Ok(engine)
}

fn create_in_folder(root: &Path, name: &str, password: &[u8], device: u32) -> Result<Engine, String> {
    let mut service = Service::new(device);
    let args = json!({"name": name, "kdf": kdf()}).to_string();
    let reply = service
        .call("vault.create", Call { args: &args, secret: password, now_ms: now_ms(), ..Call::default() })
        .map_err(err)?;
    let opened: Value = reply_json(&reply)?;
    let mut engine = Engine {
        service,
        handle: opened["handle"].as_u64().ok_or("no handle came back")?,
        path: app_folder::vault_path(root, &app_folder::new_name()?),
        name: name.to_owned(),
        read_only: false,
        known: None,
        root: Some(root.to_owned()),
        digest: None,
        referenced: HashSet::new(),
        doomed: Vec::new(),
        shelf_open: false,
        outer: None,
        copies: Vec::new(),
        put_back: PutBack::default(),
    };
    engine.save()?;
    // A decoy that never changes, so a hidden vault's unchanging file is nothing unusual. Its
    // partner, which keeps pace with this vault, came with the save.
    let length = usize::try_from(std::fs::metadata(&engine.path).map_err(|e| e.to_string())?.len()).unwrap_or(0);
    let decoy = engine.chaff(length)?;
    app_folder::write(&app_folder::vault_path(root, &app_folder::new_name()?), &decoy)?;
    app_folder::cover_times(root)?;
    Ok(engine)
}

/// Opens the vault the desktop app keeps in `root` that this password opens, trying each file
/// as the app does, and counting a wrong password against the app's own limit.
fn unlock_folder(root: &Path, password: &[u8], key_file: Option<&[u8]>, device: u32) -> Result<Unlock, String> {
    let mut door = app_folder::DoorState::load(root);
    if let Some(at) = door.waiting(now_ms()) {
        return Ok(Unlock::Waiting(at));
    }
    let files = app_folder::files(root)?;
    if files.is_empty() {
        return Err("The WM Pass app has no vault on this computer yet".to_owned());
    }
    let mut service = Service::new(device);
    let mut blobs: Vec<&[u8]> = Vec::new();
    let args = match key_file {
        Some(key) => {
            blobs.push(key);
            json!({"factors": ["key_file"]}).to_string()
        }
        None => "{}".to_owned(),
    };
    blobs.extend(files.iter().map(|(_, bytes)| bytes.as_slice()));
    let reply = service
        .call("vault.open", Call { args: &args, secret: password, blobs: &blobs, now_ms: now_ms(), ..Call::default() })
        .map_err(err)?;
    let opened: Value = reply_json(&reply)?;
    match opened["outcome"].as_str() {
        Some("opened") => {
            door.opened();
            door.save(root);
            let index = usize::try_from(opened["index"].as_u64().unwrap_or(0)).unwrap_or(0);
            let (name, file) = files.get(index).ok_or("the vault file went missing")?;
            let generation = opened["generation"].as_u64().unwrap_or(0);
            let rollback = store::rolled_back(file, generation);
            store::remember_generation(file, generation);
            let mut engine = Engine {
                service,
                handle: opened["handle"].as_u64().ok_or("no handle came back")?,
                path: app_folder::vault_path(root, name),
                name: opened["name"].as_str().unwrap_or("Vault").to_owned(),
                read_only: opened["read_only"].as_bool().unwrap_or(false),
                known: None,
                root: Some(root.to_owned()),
                digest: Some(*blake3::hash(file).as_bytes()),
                referenced: HashSet::new(),
                doomed: Vec::new(),
                shelf_open: false,
                outer: None,
                copies: Vec::new(),
                put_back: PutBack::default(),
            };
            engine.take_back();
            Ok(Unlock::Opened(Box::new(engine), rollback))
        }
        Some("needs_factor") => {
            let wants_file = opened["factors"].as_array().is_some_and(|f| f.iter().any(|v| v["kind"] == "key_file"));
            Ok(if wants_file && key_file.is_none() { Unlock::NeedsKeyFile } else { Unlock::NeedsHardware })
        }
        // A duress password does what it is set to do in the app, and then looks like a wrong
        // one to anyone watching.
        Some("duress") => {
            if opened["action"] == "wipe" {
                app_folder::wipe(root);
            } else {
                door.hard_lock(now_ms());
                door.save(root);
            }
            Ok(Unlock::Wrong)
        }
        _ => {
            door.failed(now_ms());
            door.save(root);
            Ok(Unlock::Wrong)
        }
    }
}

/// Opens a vault file with a password, and a key file if it has one.
pub fn unlock(path: &Path, password: &[u8], key_file: Option<&[u8]>, device: u32) -> Result<Unlock, String> {
    if app_folder::is_app_folder(path) {
        return unlock_folder(path, password, key_file, device);
    }
    if let Some(root) = app_folder::root_of(path) {
        return unlock_folder(&root, password, key_file, device);
    }
    let file = store::read(path)?;
    let mut service = Service::new(device);
    let (args, blobs): (String, Vec<&[u8]>) = match key_file {
        Some(key) => (json!({"factors": ["key_file"]}).to_string(), vec![key, &file]),
        None => ("{}".to_owned(), vec![&file]),
    };
    let reply = service
        .call("vault.open", Call { args: &args, secret: password, blobs: &blobs, now_ms: now_ms(), ..Call::default() })
        .map_err(err)?;
    let opened: Value = reply_json(&reply)?;
    match opened["outcome"].as_str() {
        Some("opened") => {
            let generation = opened["generation"].as_u64().unwrap_or(0);
            let rollback = store::rolled_back(&file, generation);
            store::remember_generation(&file, generation);
            let mut engine = Engine {
                service,
                handle: opened["handle"].as_u64().ok_or("no handle came back")?,
                path: path.to_owned(),
                name: opened["name"].as_str().unwrap_or("Vault").to_owned(),
                read_only: opened["read_only"].as_bool().unwrap_or(false),
                known: store::stamp(path),
                root: None,
                digest: None,
                referenced: HashSet::new(),
                doomed: Vec::new(),
                shelf_open: false,
                outer: None,
                copies: Vec::new(),
                put_back: PutBack::default(),
            };
            engine.take_back();
            Ok(Unlock::Opened(Box::new(engine), rollback))
        }
        Some("needs_factor") => {
            let wants_file = opened["factors"]
                .as_array()
                .is_some_and(|f| f.iter().any(|v| v["kind"] == "key_file"));
            Ok(if wants_file && key_file.is_none() { Unlock::NeedsKeyFile } else { Unlock::NeedsHardware })
        }
        // A duress password must not be told apart from a wrong one by anyone watching.
        _ => Ok(Unlock::Wrong),
    }
}

impl Engine {
    /// The vault file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn call(&mut self, method: &str, args: &Value, secret: &[u8], blobs: &[&[u8]]) -> Result<Reply, String> {
        let args = args.to_string();
        self.service
            .call(method, Call { handle: self.handle, args: &args, secret, blobs, now_ms: now_ms() })
            .map_err(err)
    }

    fn view<T: DeserializeOwned>(&mut self, method: &str, args: &Value) -> Result<T, String> {
        let reply = self.call(method, args, &[], &[])?;
        reply_json(&reply)
    }

    /// Runs a change and writes the file.
    fn change(&mut self, method: &str, args: &Value, secret: &[u8]) -> Result<Reply, String> {
        self.writable()?;
        let reply = self.call(method, args, secret, &[])?;
        self.doom(&reply);
        self.save()?;
        Ok(reply)
    }

    fn writable(&self) -> Result<(), String> {
        if self.read_only {
            return Err("this vault is read-only".to_owned());
        }
        // A nested vault deleted on another device, or with everything else, is not to come back.
        if self.outer.is_some() && !self.path.is_file() {
            return Err(format!("{} is no longer on this computer, so nothing was changed", self.name));
        }
        Ok(())
    }

    /// The desktop app's folder, when this is its vault.
    pub fn app_folder(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// Moves the vault into the desktop app's folder at `root`, attachments too, so the app and
    /// this terminal use one vault. The old file is left where it was.
    pub fn move_into(&mut self, root: &Path) -> Result<(), String> {
        let first = app_folder::names(root).map(|n| n.is_empty()).unwrap_or(true);
        let old_blobs = store::blob_dir(&self.path);
        let path = app_folder::vault_path(root, &app_folder::new_name()?);
        if let Ok(dir) = std::fs::read_dir(&old_blobs) {
            let blobs = store::blob_dir(&path);
            std::fs::create_dir_all(&blobs).map_err(|e| e.to_string())?;
            for entry in dir.flatten() {
                std::fs::copy(entry.path(), blobs.join(entry.file_name())).map_err(|e| e.to_string())?;
            }
        }
        let (old_path, old_known) = (std::mem::replace(&mut self.path, path), self.known.take());
        self.root = Some(root.to_owned());
        if let Err(e) = self.save() {
            self.path = old_path;
            self.known = old_known;
            self.root = None;
            return Err(e);
        }
        if first {
            let length = usize::try_from(std::fs::metadata(&self.path).map_err(|e| e.to_string())?.len()).unwrap_or(0);
            let decoy = self.chaff(length)?;
            app_folder::write(&app_folder::vault_path(root, &app_folder::new_name()?), &decoy)?;
            app_folder::cover_times(root)?;
        }
        Ok(())
    }

    /// A decoy the size of a vault file, under this vault's key settings.
    fn chaff(&mut self, length: usize) -> Result<Vec<u8>, String> {
        let handle = self.handle;
        let reply = self.call("vault.chaff", &json!({"file_len": length, "same_kdf_as": handle}), &[], &[])?;
        reply.blobs.into_iter().next().ok_or_else(|| "no decoy came back".to_owned())
    }

    /// Merges in the file if someone else wrote it since. Returns whether anything came in.
    pub fn pull(&mut self) -> Result<bool, String> {
        if self.root.is_some() {
            let Ok(file) = std::fs::read(&self.path) else { return Ok(false) };
            let digest = *blake3::hash(&file).as_bytes();
            if Some(digest) == self.digest {
                return Ok(false);
            }
            let seen = store::seen_generation(&file);
            self.call("vault.merge", &json!({"seen_generation": seen}), &[], &[&file])?;
            self.digest = Some(digest);
            return Ok(true);
        }
        let now = store::stamp(&self.path);
        if now.is_none() || now == self.known {
            return Ok(false);
        }
        let file = store::read(&self.path)?;
        let seen = store::seen_generation(&file);
        let reply = self.call("vault.merge", &json!({"seen_generation": seen}), &[], &[&file])?;
        let merged: Value = reply_json(&reply)?;
        if merged["rollback"].as_bool() == Some(true) {
            // An older copy merges harmlessly, since the newer changes stay, but it is news.
            self.known = now;
            return Err("the file on disk is older than one seen here before; your copy was kept".to_owned());
        }
        self.known = now;
        Ok(true)
    }

    /// Writes the vault to its file, taking in anyone else's changes first. What cannot be written
    /// is kept sealed as well, since a lock may come before the next try.
    pub fn save(&mut self) -> Result<(), String> {
        let saved = self.save_now();
        if saved.is_err() {
            self.hold();
        }
        saved
    }

    fn save_now(&mut self) -> Result<(), String> {
        if self.outer.is_some() {
            return self.save_nested();
        }
        if self.known.is_some() || self.digest.is_some() {
            // A rollback is reported by `pull` on its own tick; here the write goes ahead.
            let _ = self.pull();
        }
        let length = self.write(|_| Ok(()))?;
        self.cover(length)
    }

    /// Writes the vault to its file as it is, once `ready` has nothing against it, and says how
    /// long the file is. [`Engine::cover`] goes with it.
    fn write(&mut self, ready: impl FnOnce(&Self) -> Result<(), String>) -> Result<usize, String> {
        let reply = self.call("vault.save", &json!({}), &[], &[])?;
        let file = reply.blobs.first().ok_or("nothing came back to write")?;
        let info: Value = reply_json(&reply)?;
        ready(self)?;
        if self.root.is_some() {
            // The app's folder: no backup file beside it, which would be one more file in
            // `vaults/`, and the decoy and the times kept as the app keeps them.
            app_folder::write(&self.path, file)?;
            self.digest = Some(*blake3::hash(file).as_bytes());
        } else {
            store::write_atomic(&self.path, file)?;
            self.known = store::stamp(&self.path);
        }
        self.written(file, &info);
        Ok(file.len())
    }

    /// Keeps the other files in the app's folder in step with a vault file of `length` bytes.
    fn cover(&mut self, length: usize) -> Result<(), String> {
        let Some(root) = self.root.clone() else { return Ok(()) };
        let partner = self.view::<Value>("vault.chaff_name", &json!({}))?["name"].as_str().unwrap_or_default().to_owned();
        app_folder::cover_tracks(&root, &partner, length, |n| self.chaff(n))
    }

    /// What a vault file just written changes here: `info` is what came with it.
    fn written(&mut self, file: &[u8], info: &Value) {
        store::remember_generation(file, info["generation"].as_u64().unwrap_or(0));
        if self.call("vault.saved", &json!({}), &[], &[]).is_ok() {
            self.copies.drain(..).for_each(|copy| held::drop(&copy));
        }
        self.referenced = info["blobs"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)).collect();
        self.delete_blobs();
    }

    /// Whether locking now would lose a change.
    fn unsaved(&mut self) -> bool {
        self.view::<Value>("vault.info", &json!({})).is_ok_and(|info| info["unsaved"] == true)
    }

    /// Where the copies of changes that could not be saved are kept.
    pub fn held_folder(&self) -> Option<PathBuf> {
        self.root.clone().or_else(store::state_dir).map(|dir| dir.join("held"))
    }

    /// How the core is told which vault a held copy is of: a nested one by the one around it, whose
    /// password is typed next.
    fn held_args(&self) -> Value {
        match (&self.outer, self.path.file_name().and_then(|n| n.to_str())) {
            (Some(outer), Some(file)) => json!({"outer": outer.handle, "file": file}),
            _ => json!({}),
        }
    }

    /// Leaves a sealed copy of the open vault if it has a change that is not saved, for
    /// [`Engine::take_back`] to put back.
    fn hold(&mut self) {
        // A vault being made that never reached the disk has no next unlock, and a nested one that
        // is gone from it is not to come back.
        let known = if self.outer.is_some() { self.path.is_file() } else { self.known.is_some() || self.digest.is_some() };
        if !known || !self.unsaved() {
            return;
        }
        let Some(folder) = self.held_folder() else { return };
        let Ok(reply) = self.call("vault.hold", &self.held_args(), &[], &[]) else { return };
        let (Ok(info), Some(sealed)) = (reply_json::<Value>(&reply), reply.blobs.into_iter().next()) else { return };
        let name = info["held"].as_str().unwrap_or_default();
        let mine = held::of(&folder, name).into_iter().find(|copy| self.copies.contains(copy));
        let copy = match (mine, app_folder::new_name()) {
            (Some(copy), _) => copy,
            (None, Ok(ending)) => folder.join(format!("{name}-{}", &ending[..8])),
            (None, Err(_)) => return,
        };
        held::put(&copy, sealed);
        if !self.copies.contains(&copy) {
            self.copies.push(copy);
        }
    }

    /// Puts what could not be saved before a lock back into the vault just opened, and into those
    /// nested in it whose files are here. A shared one gets its change from an app.
    fn take_back(&mut self) {
        let (Some(folder), Ok(names)) = (self.held_folder(), self.view::<Value>("vault.held", &json!({}))) else { return };
        self.take_back_here(&held::of(&folder, names["held"].as_str().unwrap_or_default()));
        for link in names["linked"].as_array().into_iter().flatten() {
            let text = |key: &str| link[key].as_str().unwrap_or_default().to_owned();
            let copies = held::of(&folder, &text("held"));
            if copies.is_empty() {
                continue;
            }
            match self.take_back_nested(&text("file"), link["shared"] == true, &copies) {
                Ok(true) => self.put_back.back.push(text("name")),
                Ok(false) => {}
                Err(_) => self.put_back.waiting.push(text("name")),
            }
        }
    }

    /// Merges `copies` into the open vault and writes it.
    fn take_back_here(&mut self, copies: &[PathBuf]) {
        let mut came = false;
        for copy in copies {
            let args = self.held_args();
            let took = held::read(copy).and_then(|sealed| reply_json::<Value>(&self.call("vault.take_back", &args, &[], &[&sealed])?));
            match took {
                Ok(took) if took["changed"] == true => {
                    if let Some(name) = took["name"].as_str() {
                        name.clone_into(&mut self.name);
                    }
                    self.copies.push(copy.clone());
                    came = true;
                }
                // The save it was made for worked after all, or an earlier copy held it all.
                Ok(_) if came => self.copies.push(copy.clone()),
                Ok(_) => held::drop(copy),
                Err(_) => self.put_back.stuck.push(self.name.clone()),
            }
        }
        if came {
            self.put_back.back.push(self.name.clone());
            // One that fails again keeps its copy, and the change is on screen either way.
            let _ = self.save();
        }
    }

    /// Merges `copies` into the file of a nested vault without going into it. Says whether there
    /// was anything new in them.
    fn take_back_nested(&mut self, file: &str, shared: bool, copies: &[PathBuf]) -> Result<bool, String> {
        let path = self.root.as_deref().filter(|_| !shared).and_then(|root| app_folder::linked_path(root, file)).ok_or("it opens elsewhere")?;
        let outer = self.handle;
        let sealed = store::read(&path)?;
        let nested = self.call_on(outer, "linked.open", &json!({"file": file}), &[], &[&sealed])?["handle"].as_u64().ok_or("no handle came back")?;
        let done = (|| {
            let mut changed = false;
            for copy in copies {
                let took = self.call_on(nested, "vault.take_back", &json!({"outer": outer, "file": file}), &[], &[&held::read(copy)?])?;
                changed |= took["changed"] == true;
            }
            if changed {
                let call = Call { handle: nested, args: "{}", now_ms: now_ms(), ..Call::default() };
                let reply = self.service.call("vault.save", call).map_err(err)?;
                app_folder::write(&path, reply.blobs.first().ok_or("nothing came back to write")?)?;
            }
            copies.iter().for_each(|copy| held::drop(copy));
            Ok(changed)
        })();
        let _ = self.call_on(nested, "vault.lock", &json!({}), &[], &[]);
        done
    }

    /// What became of changes that could not be saved, in words, said once.
    pub fn put_back(&mut self) -> Option<String> {
        let PutBack { back, waiting, stuck } = std::mem::take(&mut self.put_back);
        let mut said = Vec::new();
        for (names, text) in [
            (back, "was not saved before it locked. The change is back in now"),
            (waiting, "could not be saved. A sealed copy goes in when that vault is next opened"),
            (stuck, "was not saved before it locked, and the sealed copy of it does not open"),
        ] {
            if !names.is_empty() {
                said.push(format!("The last change to {} {text}", names.join(" and ")));
            }
        }
        (!said.is_empty()).then(|| said.join(". "))
    }

    /// Seals what is held for the vaults nested in this one again under its new key, and answers the
    /// copies made and the ones they replace. Between `vault.rekey` and the write. One that does not
    /// open under the old key opens under none, and is no reason to keep it.
    fn move_held(&mut self, names: &Value) -> Result<(Vec<PathBuf>, Vec<PathBuf>), String> {
        let Some(folder) = self.held_folder() else { return Ok(Default::default()) };
        let (mut made, mut old) = (Vec::new(), Vec::new());
        for link in names["linked"].as_array().into_iter().flatten() {
            for copy in held::of(&folder, link["held"].as_str().unwrap_or_default()) {
                let args = json!({"file": link["file"]});
                let Ok(reply) = held::read(&copy).and_then(|sealed| self.call("vault.move_held", &args, &[], &[&sealed])) else { continue };
                let info: Value = reply_json(&reply)?;
                let moved = folder.join(format!("{}-{}", info["held"].as_str().unwrap_or_default(), &app_folder::new_name()?[..8]));
                held::put(&moved, reply.blobs.into_iter().next().ok_or("nothing came back to write")?);
                made.push(moved);
                old.push(copy);
            }
        }
        Ok((made, old))
    }

    /// What the vault's file holds, as its hash.
    fn on_disk(&self) -> Option<[u8; 32]> {
        std::fs::read(&self.path).ok().map(|file| *blake3::hash(&file).as_bytes())
    }

    /// Writes a nested vault to its own file, and nothing else: no decoy goes with it, since its
    /// file is not one of those that say nothing about themselves.
    fn save_nested(&mut self) -> Result<(), String> {
        self.writable()?;
        // Whatever is there and does not merge is some other vault, which this must not replace.
        self.pull().map_err(|e| format!("the change was not saved: the file on disk is not this vault any more ({e})"))?;
        let reply = self.call("vault.save", &json!({}), &[], &[])?;
        let file = reply.blobs.first().ok_or("nothing came back to write")?;
        let info: Value = reply_json(&reply)?;
        app_folder::write(&self.path, file)?;
        self.digest = Some(*blake3::hash(file).as_bytes());
        self.written(file, &info);
        Ok(())
    }

    /// The vaults nested in this one, and those shared with other people.
    pub fn nested(&mut self) -> Result<Vec<Nested>, String> {
        self.view("linked.list", &json!({}))
    }

    /// The name of the vault the open one is nested in.
    pub fn nested_in(&self) -> Option<&str> {
        self.outer.as_ref().map(|outer| outer.name.as_str())
    }

    /// The file whose password opens all of this: the vault's own, or that of the one it is in.
    pub fn door_path(&self) -> &Path {
        self.outer.as_ref().map_or(&self.path, |outer| &outer.path)
    }

    /// Trades places with the vault put aside.
    fn trade(&mut self, aside: &mut Aside) {
        use std::mem::swap;
        swap(&mut self.handle, &mut aside.handle);
        swap(&mut self.path, &mut aside.path);
        swap(&mut self.name, &mut aside.name);
        swap(&mut self.read_only, &mut aside.read_only);
        swap(&mut self.known, &mut aside.known);
        swap(&mut self.digest, &mut aside.digest);
        swap(&mut self.referenced, &mut aside.referenced);
        swap(&mut self.doomed, &mut aside.doomed);
        swap(&mut self.copies, &mut aside.copies);
    }

    /// Goes into a vault nested in this one, which stays open behind it. Every call and every
    /// write is then the nested vault's until [`Engine::leave_nested`]. Answers the newest
    /// generation seen here and the file's, when the file is the older.
    pub fn enter_nested(&mut self, file: &str) -> Result<Option<(u64, u64)>, String> {
        if self.outer.is_some() {
            return Err("go back to the vault this one is in first".to_owned());
        }
        let link = self.nested()?.into_iter().find(|n| n.file == file).ok_or("that vault is no longer in this one")?;
        if link.shared {
            return Err("vaults shared with other people open in the WM Pass apps".to_owned());
        }
        let root = self.root.clone().ok_or("nested vaults open from the WM Pass app's folder")?;
        let path = app_folder::linked_path(&root, file).ok_or("that vault has no proper file name")?;
        if !path.is_file() {
            return Err(format!("{} is not on this computer yet. The app brings it when it syncs", link.name));
        }
        let sealed = store::read(&path)?;
        let opened: Value = reply_json(&self.call("linked.open", &json!({"file": file}), &[], &[&sealed])?)?;
        let generation = opened["generation"].as_u64().unwrap_or(0);
        let rollback = store::rolled_back(&sealed, generation);
        store::remember_generation(&sealed, generation);
        let mut aside = Aside {
            handle: opened["handle"].as_u64().ok_or("no handle came back")?,
            path,
            name: opened["name"].as_str().unwrap_or(&link.name).to_owned(),
            read_only: opened["read_only"].as_bool().unwrap_or(false),
            known: None,
            digest: Some(*blake3::hash(&sealed).as_bytes()),
            referenced: HashSet::new(),
            doomed: Vec::new(),
            copies: Vec::new(),
        };
        // The shelf shows again only to whoever opens it again.
        let _ = self.close_shelf();
        self.trade(&mut aside);
        self.outer = Some(Box::new(aside));
        let around = self.outer.as_ref().map_or(0, |outer| outer.handle);
        let names = self.call_on(around, "vault.held", &json!({}), &[], &[]).unwrap_or_default();
        let held_name = names["linked"].as_array().into_iter().flatten().find(|l| l["file"] == file).and_then(|l| l["held"].as_str());
        if let (Some(folder), Some(name)) = (self.held_folder(), held_name) {
            self.take_back_here(&held::of(&folder, name));
        }
        Ok(rollback)
    }

    /// Wipes the nested vault from memory and goes back to the one it is in. Returns whether
    /// there was one to leave.
    pub fn leave_nested(&mut self) -> bool {
        if self.outer.is_some() && self.unsaved() && self.save().is_err() {
            self.put_back.waiting.push(self.name.clone());
        }
        let Some(mut outer) = self.outer.take() else { return false };
        let _ = self.call("vault.lock", &json!({}), &[], &[]);
        self.trade(&mut outer);
        self.shelf_open = false;
        true
    }

    /// Does something with the vault that holds the settings, which a nested one never does.
    fn with_settings<T>(&mut self, work: impl FnOnce(&mut Self) -> T) -> T {
        let Some(mut outer) = self.outer.take() else { return work(self) };
        self.trade(&mut outer);
        let done = work(self);
        self.trade(&mut outer);
        self.outer = Some(outer);
        done
    }

    /// Deletes for good what is due: items past their time in the trash, and those set to destroy
    /// themselves. The file is written first and attachments go after, so a failure between the
    /// two leaves a file nobody refers to and never an item without its file. Returns how many
    /// items went.
    pub fn sweep(&mut self) -> Result<usize, String> {
        if self.read_only {
            return Ok(0);
        }
        let before = self.info()?.entries;
        let reply = self.call("vault.sweep", &json!({}), &[], &[])?;
        self.doom(&reply);
        // The reply names only attachments, and an item may have none.
        let gone = before.saturating_sub(self.info()?.entries);
        if gone > 0 {
            self.save()?;
        }
        Ok(gone)
    }

    /// Takes in another copy of this vault from a file: a vault file, or a backup. Returns how
    /// many copies of this vault it held.
    pub fn merge_file(&mut self, file: &Path) -> Result<usize, String> {
        self.writable()?;
        let blobs = store::blob_dir(&self.path);
        let merged = crate::restore::merge_backup(file, &blobs, |copy| self.call("vault.merge", &json!({}), &[], &[copy]).map(drop))?;
        self.save()?;
        Ok(merged)
    }

    /// The settings other devices left in the vault, by key.
    pub fn synced_settings(&mut self) -> Result<serde_json::Map<String, Value>, String> {
        self.with_settings(|engine| engine.view("prefs.synced", &json!({})))
    }

    /// Leaves settings in the vault for the other devices, writing the file if any changed.
    pub fn sync_settings(&mut self, values: serde_json::Map<String, Value>) -> Result<(), String> {
        if values.is_empty() {
            return Ok(());
        }
        self.with_settings(|engine| {
            if engine.read_only {
                return Ok(());
            }
            let reply = engine.call("prefs.sync", &json!({ "values": values }), &[], &[])?;
            let done: Value = reply_json(&reply)?;
            if done["changed"].as_u64().unwrap_or(0) > 0 {
                engine.save()?;
            }
            Ok(())
        })
    }

    /// Locks the vault, wiping it from memory, and with it the one it is nested in. A change that
    /// could not be saved is tried once more, and kept sealed if that fails too.
    pub fn lock(mut self) {
        if self.unsaved() {
            let _ = self.save();
        }
        self.lock_now();
    }

    /// The same without that try, for a panic. The keys go whatever happens.
    pub fn lock_now(mut self) {
        self.hold();
        self.with_settings(Self::hold);
        self.service.lock_all();
    }

    /// Entries matching a query, in the session's search language.
    pub fn list(&mut self, query: &str, sort: &str) -> Result<Vec<Row>, String> {
        self.view("entry.list", &json!({"query": query, "sort": sort}))
    }

    /// One entry.
    pub fn detail(&mut self, id: &str) -> Result<Detail, String> {
        self.view("entry.get", &json!({"id": id}))
    }

    /// Folders.
    pub fn folders(&mut self) -> Result<Vec<Folder>, String> {
        self.view("folder.list", &json!({}))
    }

    /// Live codes, for every entry or the ones named.
    pub fn codes(&mut self, ids: Option<&[String]>) -> Result<Vec<Code>, String> {
        self.view("otp.codes", &json!({"ids": ids}))
    }

    /// The health report, leaving out what was ignored per check and, if asked, logins only
    /// for addresses on the local network.
    pub fn health(&mut self, ignored: &BTreeMap<String, Vec<String>>, skip_local: bool) -> Result<Health, String> {
        self.view("health.report", &json!({"ignored": ignored, "skip_local": skip_local}))
    }

    /// A secret field's value.
    pub fn reveal(&mut self, what: &Secret, id: &str) -> Result<Zeroizing<String>, String> {
        let reply = match what {
            Secret::Field(field) => self.call("entry.reveal", &json!({"id": id, "field": field}), &[], &[])?,
            Secret::Notes => self.call("entry.reveal", &json!({"id": id, "field": "notes"}), &[], &[])?,
            Secret::Custom(index) => self.call("entry.reveal_custom", &json!({"id": id, "index": index}), &[], &[])?,
            Secret::Question(index) => self.call("entry.reveal_question", &json!({"id": id, "index": index}), &[], &[])?,
            Secret::History(index) => self.call("entry.reveal_history", &json!({"id": id, "index": index}), &[], &[])?,
            Secret::Code => self.call("otp.code", &json!({"id": id}), &[], &[])?,
        };
        secret_text(reply)
    }

    /// The next code of a counter-based entry, which uses it up.
    pub fn hotp_next(&mut self, id: &str) -> Result<Zeroizing<String>, String> {
        if self.read_only {
            return Err("this vault is read-only, so its counter-based code cannot be used up".to_owned());
        }
        let reply = self.change("otp.hotp_next", &json!({"id": id}), &[])?;
        secret_text(reply)
    }

    /// Makes an entry. Plain fields go as JSON; secrets follow one call each.
    pub fn create(&mut self, kind: &str, title: &str, plain: &serde_json::Map<String, Value>, sites: &[Value]) -> Result<String, String> {
        let reply = self.change(
            "entry.create",
            &json!({"kind": kind, "title": title, "fields": plain, "sites": sites}),
            &[],
        )?;
        let made: Value = reply_json(&reply)?;
        made["id"].as_str().map(str::to_owned).ok_or_else(|| "no id came back".to_owned())
    }

    /// Changes plain fields.
    pub fn set_plain(&mut self, id: &str, plain: &serde_json::Map<String, Value>) -> Result<(), String> {
        if plain.is_empty() {
            return Ok(());
        }
        self.change("entry.set", &json!({"id": id, "fields": plain}), &[]).map(drop)
    }

    /// Changes a secret field, or the notes.
    pub fn set_secret(&mut self, id: &str, field: &str, value: &[u8]) -> Result<(), String> {
        self.change("entry.set_secret", &json!({"id": id, "field": field}), value).map(drop)
    }

    /// Sets or clears the one-time code, from an `otpauth://` link or a bare seed. `issuer` names
    /// who it is for.
    pub fn set_otp(&mut self, id: &str, value: Option<&[u8]>, issuer: Option<&str>) -> Result<(), String> {
        match value {
            Some(value) => {
                let mut args = json!({"id": id});
                if let Some(issuer) = issuer {
                    args["issuer"] = json!(issuer);
                }
                self.change("entry.otp_set", &args, value).map(drop)
            }
            None => self.change("entry.otp_set", &json!({"id": id, "clear": true}), &[]).map(drop),
        }
    }

    /// Makes an authenticator code a login, for a username and password beside it.
    pub fn convert(&mut self, id: &str) -> Result<(), String> {
        self.change("entry.convert", &json!({"id": id, "kind": "login"}), &[]).map(drop)
    }

    /// Reminds to change an item's password every so many days, or never. A date it runs out on
    /// and how early to warn stay as they are.
    pub fn set_reminder(&mut self, id: &str, days: Option<u32>) -> Result<(), String> {
        let reminders = Reminders { change_every_days: days, ..self.detail(id)?.reminders };
        self.set_common(id, json!({ "reminders": reminders }))
    }

    /// Sets an item to delete itself for good at a time, or keeps it.
    pub fn set_destroy(&mut self, id: &str, at_ms: Option<u64>) -> Result<(), String> {
        self.set_common(id, json!({ "destroy_at_ms": at_ms }))
    }

    /// Writes a field the user added: the one at `index`, or a new one at the end. `kind` is
    /// `text`, `hidden`, `url`, `email`, `phone`, `date` or `toggle`.
    pub fn set_custom(&mut self, id: &str, index: Option<usize>, name: &str, kind: &str, value: &[u8]) -> Result<(), String> {
        self.change("entry.custom_set", &json!({"id": id, "index": index, "name": name, "kind": kind}), value).map(drop)
    }

    /// Takes away a field the user added.
    pub fn remove_custom(&mut self, id: &str, index: usize) -> Result<(), String> {
        self.change("entry.custom_remove", &json!({"id": id, "index": index}), &[]).map(drop)
    }

    /// Writes a login's security question and its answer: the one at `index`, or a new one.
    pub fn set_question(&mut self, id: &str, index: Option<usize>, question: &str, answer: &[u8]) -> Result<(), String> {
        self.change("entry.question_set", &json!({"id": id, "index": index, "question": question}), answer).map(drop)
    }

    /// Changes a security question's words. Its answer stays where it is.
    pub fn rename_question(&mut self, id: &str, index: usize, question: &str) -> Result<(), String> {
        self.change("entry.question_meta", &json!({"id": id, "index": index, "question": question}), &[]).map(drop)
    }

    /// Takes away a security question and its answer.
    pub fn remove_question(&mut self, id: &str, index: usize) -> Result<(), String> {
        self.change("entry.question_remove", &json!({"id": id, "index": index}), &[]).map(drop)
    }

    /// The tag a new item's site is known for, if a list knows it. The classifier's guess is left
    /// out, as in the apps: a wrong tag costs a hunt to undo.
    pub fn site_tag(&mut self, id: &str) -> Option<String> {
        let found: Value = self.view("categorise.suggest", &json!({"id": id})).ok()?;
        found["site"].as_str().filter(|_| found["site_source"] != "guess").map(str::to_owned)
    }

    /// The items a merge would fold together, and the fields they fill differently whose losing
    /// values can be kept beside the winner.
    pub fn merge_plan(&mut self, ids: &[String]) -> Result<(Vec<MergeItem>, Vec<String>), String> {
        let plan: Value = self.view("entries.merge_plan", &json!({"ids": ids}))?;
        let items = serde_json::from_value(plan["items"].clone()).map_err(|e| format!("unexpected reply: {e}"))?;
        let both = plan["questions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|q| matches!(q["both"].as_str(), Some("field" | "joined")))
            .filter_map(|q| q["key"].as_str().map(str::to_owned))
            .collect();
        Ok((items, both))
    }

    /// Folds items into `keep`, whose own values win, and sends the rest to the trash. Nobody is
    /// asked about each field here, so every value that loses is kept.
    pub fn merge_entries(&mut self, keep: &str, ids: &[String]) -> Result<(), String> {
        let (_, both) = self.merge_plan(ids)?;
        self.change("entries.merge", &json!({"keep": keep, "ids": ids, "both": both}), &[]).map(drop)
    }

    /// The vault's own settings: its name, how long the trash keeps things, how many past values
    /// each field keeps.
    pub fn info(&mut self) -> Result<VaultInfo, String> {
        self.view("vault.info", &json!({}))
    }

    /// Renames the vault.
    pub fn rename(&mut self, name: &str) -> Result<(), String> {
        self.change("vault.rename", &json!({"name": name}), &[])?;
        name.clone_into(&mut self.name);
        Ok(())
    }

    /// Sets how long the trash keeps things and how many past values each field keeps. Zero
    /// keeps them forever.
    pub fn set_vault_prefs(&mut self, trash_days: Option<u32>, history_limit: Option<u32>) -> Result<(), String> {
        self.change("vault.prefs", &json!({"trash_days": trash_days, "history_limit": history_limit}), &[]).map(drop)
    }

    /// Changes what every kind shares: title, tags, folder, flags.
    pub fn set_common(&mut self, id: &str, changes: Value) -> Result<(), String> {
        let mut args = changes;
        args["id"] = json!(id);
        self.change("entry.common", &args, &[]).map(drop)
    }

    /// Does one thing to several entries: `op` is trash, restore, purge, folder, color, favourite,
    /// pin, hide, tag_add or tag_remove, with its value in `extra`.
    pub fn bulk(&mut self, ids: &[String], op: &str, extra: Value) -> Result<(), String> {
        let mut args = if extra.is_object() { extra } else { json!({}) };
        args["ids"] = json!(ids);
        args["op"] = json!(op);
        self.change("entries.bulk", &args, &[]).map(drop)
    }

    /// Notes the attachments a change let go of. They stay until the file is written without
    /// them, however many tries that takes.
    fn doom(&mut self, reply: &Reply) {
        let gone: Value = serde_json::from_str(&reply.json).unwrap_or_default();
        self.doomed.extend(gone["delete_blobs"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)));
    }

    /// Deletes the attachments nothing in the file just written refers to any more.
    fn delete_blobs(&mut self) {
        let dir = store::blob_dir(&self.path);
        for name in std::mem::take(&mut self.doomed) {
            // Names come from the vault; one with a path in it is not ours to delete.
            if !name.contains(['/', '\\']) && !name.contains("..") && !self.referenced.contains(&name) {
                let _ = std::fs::remove_file(dir.join(name));
            }
        }
    }

    /// A copy of an entry.
    pub fn duplicate(&mut self, id: &str) -> Result<String, String> {
        let reply = self.change("entry.duplicate", &json!({"id": id}), &[])?;
        let made: Value = reply_json(&reply)?;
        made["id"].as_str().map(str::to_owned).ok_or_else(|| "no id came back".to_owned())
    }

    /// Makes a folder.
    pub fn add_folder(&mut self, name: &str) -> Result<String, String> {
        let reply = self.change("folder.add", &json!({"name": name}), &[])?;
        let made: Value = reply_json(&reply)?;
        made["id"].as_str().map(str::to_owned).ok_or_else(|| "no id came back".to_owned())
    }

    /// Renames a folder.
    pub fn rename_folder(&mut self, id: &str, name: &str) -> Result<(), String> {
        self.change("folder.rename", &json!({"id": id, "name": name}), &[]).map(drop)
    }

    /// Takes a folder away. The items in it stay, in no folder.
    pub fn remove_folder(&mut self, id: &str) -> Result<(), String> {
        self.change("folder.remove", &json!({"id": id}), &[]).map(drop)
    }

    /// The QR code another phone reads to join a Wi-Fi item's network. The engine builds it, so
    /// the password never comes out as text.
    pub fn wifi_qr(&mut self, id: &str) -> Result<crate::join::Qr, String> {
        let view: Value = self.view("wifi.qr", &json!({"id": id}))?;
        let width = view["size"].as_u64().and_then(|w| usize::try_from(w).ok()).unwrap_or(0);
        crate::join::Qr::from_rows(width, view["rows"].as_str().unwrap_or("")).ok_or_else(|| "no QR code came back".to_owned())
    }

    /// Seals an item to another device's code, giving the text only that device can open. Its past
    /// values, files, folder, tags and links stay behind.
    pub fn seal_item(&mut self, id: &str, offer: &str) -> Result<String, String> {
        let sealed = self
            .service
            .with_vault(self.handle, |vault| vault.get(id).map(|entry| share::seal_to_offer(offer, entry, now_ms())))
            .map_err(err)?
            .ok_or("That item is gone")?;
        sealed.map_err(|e| match e {
            LanError::BadCode => "That is not a code from Receive an item".to_owned(),
            LanError::Expired => "That code has run out. The other device makes a new one".to_owned(),
            LanError::TooLarge => "This item is too long to hand over by code. Sync the vault, or export it".to_owned(),
            e => e.to_string(),
        })
    }

    /// Adds the item another device sealed to this one's code. Returns its id here.
    pub fn receive_item(&mut self, receiver: ShareReceiver, answer: &str) -> Result<String, String> {
        self.writable()?;
        let entry = receiver.open(answer, now_ms()).map_err(|e| match e {
            LanError::BadCode => "That does not answer the code that was here".to_owned(),
            LanError::Expired => "That came too late".to_owned(),
            e => e.to_string(),
        })?;
        // A new id, whatever the other device put there.
        let entry = Entry { id: String::new(), ..entry };
        let id = self.service.with_vault(self.handle, |vault| vault.add(entry, now_ms())).map_err(err)?.map_err(|e| e.to_string())?;
        self.service.touch(self.handle).map_err(err)?;
        if let Err(e) = self.save() {
            // The other device is asked again, so an item left here would come twice.
            let _ = self.call("entries.bulk", &json!({"ids": [id], "op": "purge"}), &[], &[]);
            return Err(e);
        }
        Ok(id)
    }

    /// The items a tag is on, in the lists and on the shelf when it is open.
    fn holders(&mut self, tag: &str) -> Result<Vec<String>, String> {
        Ok(self.list("", "title")?.into_iter().filter(|r| r.tags.iter().any(|t| t == tag)).map(|r| r.id).collect())
    }

    /// Renames a tag on every item that has it, and carries its icon over. Returns how many.
    pub fn rename_tag(&mut self, from: &str, to: &str) -> Result<usize, String> {
        let ids = self.holders(from)?;
        self.change("entries.bulk", &json!({"ids": ids, "op": "tag_rename", "tag": from, "to": to}), &[])?;
        let icons: Value = self.view("tags.icons", &json!({}))?;
        if let Some(icon) = icons[from].as_str() {
            self.change("tags.set_icon", &json!({"tag": to, "icon": icon}), &[])?;
            self.change("tags.set_icon", &json!({"tag": from, "icon": null}), &[])?;
        }
        Ok(ids.len())
    }

    /// Takes a tag off every item. The items stay. Returns how many.
    pub fn remove_tag(&mut self, tag: &str) -> Result<usize, String> {
        let ids = self.holders(tag)?;
        self.change("entries.bulk", &json!({"ids": ids, "op": "tag_remove", "tag": tag}), &[])?;
        let icons: Value = self.view("tags.icons", &json!({}))?;
        if icons.get(tag).is_some() {
            self.change("tags.set_icon", &json!({"tag": tag, "icon": null}), &[])?;
        }
        Ok(ids.len())
    }

    /// Opens the hidden shelf, which asks for the password again.
    pub fn open_shelf(&mut self, password: &[u8]) -> Result<(), String> {
        self.call("shelf.open", &json!({}), password, &[])?;
        self.shelf_open = true;
        Ok(())
    }

    /// Closes the hidden shelf.
    pub fn close_shelf(&mut self) -> Result<(), String> {
        self.shelf_open = false;
        self.call("shelf.close", &json!({}), &[], &[]).map(drop)
    }

    /// Generates a value from a recipe. Needs no vault, but the session is here.
    pub fn generate(&mut self, recipe: &Value) -> Result<(Zeroizing<String>, f64), String> {
        let reply = self.call("gen.generate", recipe, &[], &[])?;
        let bits: Value = reply_json(&reply)?;
        let bits = bits["bits"].as_f64().unwrap_or(0.0);
        Ok((secret_text(reply)?, bits))
    }

    /// Generates a password that a site's published rules allow, or `None` for a site with none
    /// on the list. `site` is an address or a host.
    pub fn generate_for_site(&mut self, site: &str, length: u32) -> Option<Zeroizing<String>> {
        let reply = self.call("gen.for_site", &json!({"domain": site, "length": length}), &[], &[]).ok()?;
        let about: Value = reply_json(&reply).ok()?;
        if about["site_rules"] == true { secret_text(reply).ok() } else { None }
    }

    /// The generator's ready-made recipes, by name.
    pub fn presets(&mut self) -> Result<Vec<(String, Value)>, String> {
        let list: Vec<Value> = self.view("gen.presets", &json!({}))?;
        Ok(list.into_iter().filter_map(|p| Some((p["name"].as_str()?.to_owned(), p["recipe"].clone()))).collect())
    }

    /// Rates a password. What is in `context`, such as the item's name, is an easy guess in it.
    pub fn strength(&mut self, password: &str, context: &[&str]) -> Result<Strength, String> {
        let reply = self.call("strength.assess", &json!({ "context": context }), password.as_bytes(), &[])?;
        reply_json(&reply)
    }

    /// Holds two passwords against each other.
    pub fn compare(&mut self, first: &str, second: &str) -> Result<Compared, String> {
        let reply = self.call("strength.compare", &json!({}), &[], &[first.as_bytes(), second.as_bytes()])?;
        reply_json(&reply)
    }

    /// A new SSH key: the private key, the public one and its fingerprint. Nothing is saved.
    pub fn new_ssh_key(&mut self, comment: &str) -> Result<(Zeroizing<String>, String, String), String> {
        let reply = self.call("ssh.new", &json!({ "comment": comment }), &[], &[])?;
        let about: Value = reply_json(&reply)?;
        let part = |key: &str| about[key].as_str().unwrap_or_default().to_owned();
        Ok((secret_text(reply)?, part("public_key"), part("fingerprint")))
    }

    /// Reads a file from another app, without changing anything yet. `key_file` is a
    /// KeePass database's key file.
    pub fn import_read(&mut self, data: &[u8], password: &[u8], key_file: Option<&[u8]>) -> Result<ImportPreview, String> {
        let blobs: Vec<&[u8]> = std::iter::once(data).chain(key_file).collect();
        let reply = self.call("import.read", &json!({}), password, &blobs)?;
        reply_json(&reply)
    }

    /// Applies the import just read. Returns what was added and what was already there.
    pub fn import_apply(&mut self) -> Result<(u64, u64), String> {
        self.writable()?;
        let reply = self.call("import.apply", &json!({}), &[], &[])?;
        let report: Value = reply_json(&reply)?;
        let names: Vec<String> = report["blob_names"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
        if !names.is_empty() {
            let dir = store::blob_dir(&self.path);
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            for (name, sealed) in names.iter().zip(&reply.blobs) {
                std::fs::write(dir.join(name), sealed).map_err(|e| e.to_string())?;
            }
        }
        self.save()?;
        Ok((report["added"].as_u64().unwrap_or(0), report["duplicates"].as_u64().unwrap_or(0)))
    }

    /// Drops an import that was read but not applied.
    pub fn import_cancel(&mut self) {
        let _ = self.call("import.cancel", &json!({}), &[], &[]);
    }

    /// An export file's bytes. Every format but KDBX holds the secrets in the clear.
    pub fn export(&mut self, format: &str, password: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
        let reply = self.call("export.file", &json!({"format": format}), password, &[])?;
        if let Some(secret) = reply.secret {
            return Ok(secret);
        }
        reply
            .blobs
            .into_iter()
            .next()
            .map(Zeroizing::new)
            .ok_or_else(|| "nothing came back".to_owned())
    }

    /// An attachment's plain bytes.
    pub fn open_attachment(&mut self, id: &str, blob: &str) -> Result<Zeroizing<Vec<u8>>, String> {
        let sealed = store::read(&store::blob_dir(&self.path).join(blob))?;
        let reply = self.call("attachment.open", &json!({"id": id, "blob": blob}), &[], &[&sealed])?;
        reply.secret.ok_or_else(|| "nothing came back".to_owned())
    }

    /// Adds a file to an entry.
    pub fn add_attachment(&mut self, id: &str, file: &Path) -> Result<(), String> {
        self.writable()?;
        let data = Zeroizing::new(store::read(file)?);
        let name = file.file_name().map_or_else(|| "file".to_owned(), |n| n.to_string_lossy().into_owned());
        let reply = self.call("attachment.add", &json!({"id": id, "name": name, "mime": wmpass_core::vault::mime_of(&name)}), &[], &[&data])?;
        let made: Value = reply_json(&reply)?;
        let blob = made["blob"].as_str().ok_or("no name came back")?;
        let dir = store::blob_dir(&self.path);
        let sealed = reply.blobs.first().ok_or("nothing came back")?;
        if let Err(e) = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join(blob), sealed)) {
            // Or the next save would list a file that is not there.
            let _ = self.call("attachment.remove", &json!({"id": id, "blob": blob}), &[], &[]);
            return Err(e.to_string());
        }
        self.save()
    }

    /// Takes a file off an entry and deletes it.
    pub fn remove_attachment(&mut self, id: &str, blob: &str) -> Result<(), String> {
        self.change("attachment.remove", &json!({"id": id, "blob": blob}), &[]).map(drop)
    }
}

/// What to reveal.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Secret {
    /// A field of the kind, by key.
    Field(String),
    /// The notes.
    Notes,
    /// A custom field, by position.
    Custom(usize),
    /// A security question's answer.
    Question(usize),
    /// A past value.
    History(usize),
    /// The current one-time code.
    Code,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vault_round_trips_through_its_file() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("t.wmvault");
        let mut engine = create(&path, "Test", b"pw", 9).expect("create");
        let mut plain = serde_json::Map::new();
        plain.insert("username".into(), json!("octo"));
        let id = engine
            .create("login", "GitHub", &plain, &[json!({"Domain": "github.com"})])
            .expect("entry");
        engine.set_secret(&id, "password", b"hunter2-long-enough").expect("secret");
        engine.lock();

        assert!(matches!(unlock(&path, b"nope", None, 9).expect("tries"), Unlock::Wrong));
        let Unlock::Opened(mut engine, rollback) = unlock(&path, b"pw", None, 9).expect("opens") else {
            panic!("did not open");
        };
        assert!(rollback.is_none());
        let rows = engine.list("git", "").expect("list");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].subtitle, "octo");
        let detail = engine.detail(&rows[0].id).expect("detail");
        assert!(
            detail.fields.iter().all(|f| !f.secret || f.value.is_none()),
            "a view never carries a secret"
        );
        let password = engine.reveal(&Secret::Field("password".into()), &rows[0].id).expect("reveal");
        assert_eq!(password.as_str(), "hunter2-long-enough");
    }

    #[test]
    fn someone_elses_write_is_merged_not_lost() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("t.wmvault");
        let mut first = create(&path, "Test", b"pw", 1).expect("create");
        let Unlock::Opened(mut second, _) = unlock(&path, b"pw", None, 2).expect("opens") else {
            panic!("did not open");
        };
        first.create("note", "From one", &serde_json::Map::new(), &[]).expect("one");
        // Make sure the second sees a different stamp even on coarse file clocks.
        std::thread::sleep(std::time::Duration::from_millis(20));
        second.known = Some((SystemTime::UNIX_EPOCH, 0));
        second.create("note", "From two", &serde_json::Map::new(), &[]).expect("two");
        let titles: Vec<String> = second.list("", "title").expect("list").into_iter().map(|r| r.title).collect();
        assert_eq!(titles, ["From one", "From two"]);
    }

    #[test]
    fn what_is_due_goes_for_good_with_its_files() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("t.wmvault");
        let mut engine = create(&path, "Test", b"pw", 1).expect("create");
        let none = serde_json::Map::new();
        let [old, fresh, due, kept] = ["Old", "Fresh", "Due", "Kept"].map(|t| engine.create("note", t, &none, &[]).expect("note"));
        let file = dir.path().join("scan.pdf");
        std::fs::write(&file, b"a scan").expect("file");
        for id in [&due, &kept] {
            engine.add_attachment(id, &file).expect("attach");
        }
        let blobs = |engine: &Engine| std::fs::read_dir(store::blob_dir(engine.path())).expect("blobs").count();
        assert_eq!(blobs(&engine), 2);

        // One went to the trash long ago and one just now; a third was set to destroy itself.
        let args = json!({"ids": [old], "op": "trash"}).to_string();
        let long_ago = now_ms() - 400 * 86_400_000;
        engine.service.call("entries.bulk", Call { args: &args, handle: engine.handle, now_ms: long_ago, ..Call::default() }).expect("trash");
        engine.bulk(&[fresh], "trash", json!({})).expect("trash");
        engine.set_common(&due, json!({"destroy_at_ms": now_ms() - 1000})).expect("destroy");

        assert_eq!(engine.sweep().expect("sweep"), 2);
        assert_eq!(blobs(&engine), 1, "its file goes, the other's stays");
        assert_eq!(engine.sweep().expect("again"), 0);
        // It is so in the file, not only in memory, and the file that stayed still opens.
        let Unlock::Opened(mut again, _) = unlock(&path, b"pw", None, 2).expect("opens") else { panic!("did not open") };
        let titles = |rows: Vec<Row>| rows.into_iter().map(|r| r.title).collect::<Vec<_>>();
        assert_eq!(titles(again.list("", "title").expect("list")), ["Kept"]);
        assert_eq!(titles(again.list("trashed", "title").expect("list")), ["Fresh"]);
        let blob = again.detail(&kept).expect("detail").attachment_list[0].blob.clone();
        assert_eq!(again.open_attachment(&kept, &blob).expect("open").as_slice(), b"a scan");

        // Zero days keeps the trash until it is emptied by hand.
        again.set_vault_prefs(Some(0), None).expect("never");
        let args = json!({"ids": [kept], "op": "trash"}).to_string();
        again.service.call("entries.bulk", Call { args: &args, handle: again.handle, now_ms: long_ago, ..Call::default() }).expect("trash");
        assert_eq!(again.sweep().expect("sweep"), 0);
    }

    #[test]
    fn a_file_whose_item_is_gone_goes_with_the_first_write_that_works() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("t.wmvault");
        let mut engine = create(&path, "Test", b"pw", 1).expect("create");
        let file = dir.path().join("scan.pdf");
        std::fs::write(&file, b"a scan").expect("file");
        let none = serde_json::Map::new();
        for title in ["Due", "Purged"] {
            let id = engine.create("note", title, &none, &[]).expect("note");
            engine.add_attachment(&id, &file).expect("attach");
            if title == "Due" {
                engine.set_common(&id, json!({"destroy_at_ms": now_ms() - 1000})).expect("destroy");
            }
        }
        let left = |engine: &Engine| std::fs::read_dir(store::blob_dir(engine.path())).expect("blobs").count();
        // Something in the way of the file it is written through.
        let tmp = dir.path().join("t.wmvault.tmp");
        std::fs::create_dir(&tmp).expect("folder");
        assert!(engine.sweep().is_err());
        let purged = engine.list("Purged", "").expect("list")[0].id.clone();
        assert!(engine.bulk(&[purged], "purge", json!({})).is_err());
        assert_eq!(left(&engine), 2, "the file on disk still has both");
        std::fs::remove_dir(&tmp).expect("clear");
        assert_eq!(engine.sweep().expect("again"), 0, "nothing more is due");
        engine.create("note", "Later", &none, &[]).expect("note");
        assert_eq!(left(&engine), 0);
    }

    #[test]
    fn a_merge_loses_no_value_and_no_file() {
        let dir = tempfile::tempdir().expect("dir");
        let mut engine = create(&dir.path().join("t.wmvault"), "Test", b"pw", 1).expect("create");
        let mut made = Vec::new();
        for (user, password) in [("octo", "first-password"), ("octo@example.com", "second-password")] {
            let plain = serde_json::Map::from_iter([("username".to_owned(), json!(user))]);
            let id = engine.create("login", "GitHub", &plain, &[json!({"Url": "https://github.com"})]).expect("login");
            engine.set_secret(&id, "password", password.as_bytes()).expect("password");
            made.push(id);
        }
        let (keep, other) = (made[0].clone(), made[1].clone());
        let file = dir.path().join("codes.txt");
        std::fs::write(&file, b"recovery").expect("file");
        engine.add_attachment(&other, &file).expect("attach");
        let note = engine.create("note", "Note", &serde_json::Map::new(), &[]).expect("note");
        assert!(engine.merge_entries(&keep, &[keep.clone(), note]).is_err(), "two kinds do not merge");

        engine.merge_entries(&keep, &made).expect("merge");
        let detail = engine.detail(&keep).expect("detail");
        assert_eq!(engine.reveal(&Secret::Field("password".into()), &keep).expect("password").as_str(), "first-password");
        let earlier: Vec<String> =
            detail.history.iter().map(|h| engine.reveal(&Secret::History(h.index), &keep).expect("past").to_string()).collect();
        assert!(earlier.contains(&"second-password".to_owned()), "{earlier:?}");
        let kept = serde_json::to_string(&detail.custom_fields.iter().map(|c| c.value.clone()).collect::<Vec<_>>()).expect("json");
        assert!(kept.contains("octo@example.com") || earlier.contains(&"octo@example.com".to_owned()), "{kept} {earlier:?}");
        assert_eq!(engine.list("trashed", "").expect("trash").len(), 1);

        // The one in the trash names the same file, which outlives it.
        engine.bulk(&[other], "purge", json!({})).expect("purge");
        let blob = detail.attachment_list[0].blob.clone();
        assert_eq!(engine.open_attachment(&keep, &blob).expect("file").as_slice(), b"recovery");
    }

    #[test]
    fn a_copy_of_the_vault_merges_from_a_file_or_a_backup() {
        use wmpass_sinks::backups::{BundleFile, bundle};
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("t.wmvault");
        let none = serde_json::Map::new();
        let mut engine = create(&path, "Test", b"pw", 1).expect("create");
        let shared = engine.create("note", "Shared", &none, &[]).expect("note");
        // Two copies go their own ways, each with an item and a file the vault does not have.
        let copies = ["lone", "bundled"].map(|name| {
            let copy = dir.path().join(format!("{name}.wmvault"));
            std::fs::copy(&path, &copy).expect("copy");
            let Unlock::Opened(mut other, _) = unlock(&copy, b"pw", None, 5).expect("opens") else { panic!("did not open") };
            let id = other.create("note", name, &none, &[]).expect("note");
            let file = dir.path().join(format!("{name}.txt"));
            std::fs::write(&file, name).expect("file");
            other.add_attachment(&id, &file).expect("attach");
            (copy, id)
        });
        let (lone, bundled) = (&copies[0], &copies[1]);
        engine.create("note", "Here", &none, &[]).expect("note");

        assert_eq!(engine.merge_file(&lone.0).expect("lone"), 1);
        let blob = std::fs::read_dir(store::blob_dir(&bundled.0)).expect("blobs").next().expect("one").expect("entry");
        let blob_name = blob.file_name().to_string_lossy().into_owned();
        let stranger = create(&dir.path().join("s.wmvault"), "Stranger", b"pw", 6).expect("create");
        let stranger_file = std::fs::read(stranger.path()).expect("read");
        let backup = dir.path().join("b.wmbackup");
        let files = [
            BundleFile { name: "vaults/0a".into(), bytes: stranger_file.clone() },
            BundleFile { name: "vaults/0b".into(), bytes: std::fs::read(&bundled.0).expect("read") },
            BundleFile { name: "vaults/0c".into(), bytes: vec![7; 64] },
            BundleFile { name: "blobs/0a/aaaa".into(), bytes: b"not ours".to_vec() },
            BundleFile { name: format!("blobs/0b/{blob_name}"), bytes: std::fs::read(blob.path()).expect("read") },
        ];
        std::fs::write(&backup, bundle(&files)).expect("write");
        assert_eq!(engine.merge_file(&backup).expect("backup"), 1, "one of the three is this vault");

        let Unlock::Opened(mut again, _) = unlock(&path, b"pw", None, 2).expect("opens") else { panic!("did not open") };
        let titles: Vec<String> = again.list("", "title").expect("list").into_iter().map(|r| r.title).collect();
        assert_eq!(titles.len(), 4, "{titles:?}");
        assert!(again.detail(&shared).is_ok());
        for (name, id) in [("lone", &lone.1), ("bundled", &bundled.1)] {
            let blob = again.detail(id).expect("detail").attachment_list[0].blob.clone();
            assert_eq!(again.open_attachment(id, &blob).expect("open").as_slice(), name.as_bytes());
        }
        assert!(!store::blob_dir(&path).join("aaaa").exists(), "another vault's files stay out");

        // Another vault, or no vault at all, is refused and changes nothing.
        let before = std::fs::read(&path).expect("read");
        assert!(engine.merge_file(stranger.path()).unwrap_err().contains("not a copy of this vault"));
        std::fs::write(&backup, bundle(&files[..1])).expect("write");
        assert!(engine.merge_file(&backup).unwrap_err().contains("no copy of this vault"));
        assert!(engine.merge_file(&dir.path().join("lone.txt")).is_err());
        assert_eq!(std::fs::read(&path).expect("read"), before);
    }

    #[test]
    fn the_desktop_apps_folder_is_shared_not_copied() {
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path();
        let mut first = create(root, "Personal", b"pw", 1).expect("create");
        let names = app_folder::names(root).expect("names");
        assert_eq!(names.len(), 3, "the vault, its partner decoy, and a decoy that never changes");
        let times: std::collections::HashSet<_> = names
            .iter()
            .map(|n| std::fs::metadata(app_folder::vault_path(root, n)).and_then(|m| m.modified()).expect("time"))
            .collect();
        assert_eq!(times.len(), 1, "every file carries the same time");
        assert!(!names.iter().any(|n| n.ends_with(".bak") || n.ends_with(".tmp")));

        // Another program, as the desktop app would, opens the same folder and adds an item.
        let Unlock::Opened(mut second, _) = unlock(root, b"pw", None, 2).expect("opens") else { panic!("did not open") };
        assert_eq!(second.path(), first.path());
        second.create("note", "From the app", &serde_json::Map::new(), &[]).expect("note");
        // The file's time did not move, so only its contents say it changed.
        assert!(first.pull().expect("pull"));
        assert_eq!(first.list("From the app", "").expect("list").len(), 1);
        first.create("note", "From the terminal", &serde_json::Map::new(), &[]).expect("note");
        assert!(second.pull().expect("pull"));
        assert_eq!(second.list("", "").expect("list").len(), 2);
        assert_eq!(app_folder::names(root).expect("names").len(), 3, "writes add no files");

        // Wrong passwords count against the app's own limit.
        for _ in 0..6 {
            assert!(matches!(unlock(root, b"nope", None, 3).expect("tries"), Unlock::Wrong));
        }
        assert!(matches!(unlock(root, b"pw", None, 3).expect("tries"), Unlock::Waiting(_)));
    }
}
