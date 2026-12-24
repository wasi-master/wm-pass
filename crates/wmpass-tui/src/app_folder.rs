//! The desktop app's own folder, so the terminal app and `wmpass` open the same vault as the WM
//! Pass app on this computer instead of a copy of their own.
//!
//! The app keeps its vaults as files with random names in `vaults/`, beside decoys of the same
//! size, with every file's time set to one moment, so the folder never says which file is a
//! vault or which one changed. Attachments live in `blobs/<vault file>/`. Its door state, a
//! count of wrong passwords and when the next try is allowed, is in `settings/door.json`. All
//! of this is kept the way the app keeps it, so either one can write the folder at any time.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

/// The desktop app's identifier, which names its folder.
pub const APP_ID: &str = "com.wasimaster.wmpass.desktop";

/// The time every file in `vaults/` carries.
const COVER_TIME_MS: u64 = 1_600_000_000_000;

/// Where the desktop app keeps its data on this computer: `WMPASS_APP_DIR`, then the place
/// Tauri's `app_data_dir` uses on each system.
pub fn default_root() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    if let Some(dir) = std::env::var_os("WMPASS_APP_DIR") {
        return Some(PathBuf::from(dir));
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let base = if cfg!(target_os = "macos") {
        home.map(|h| h.join("Library/Application Support"))
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| home.map(|h| h.join(".local/share")))
    };
    base.map(|b| b.join(APP_ID))
}

/// What only the app itself puts in its folder, for knowing it by another name.
const MARKS: [&str; 3] = ["sealed/key", "sealed/places.bin", "sealed/lan.bin"];

/// Whether everything the app would keep in `root` is the app's: it is where the app looks, or the
/// app has left its marks there. Any other folder may hold files of its owner's by the same names.
fn is_the_apps(root: &Path) -> bool {
    let same = |other: &Path| other == root || fs::canonicalize(other).is_ok_and(|a| fs::canonicalize(root).is_ok_and(|b| a == b));
    root.file_name().is_some_and(|name| name == APP_ID)
        || default_root().is_some_and(|other| same(&other))
        || MARKS.iter().any(|mark| root.join(mark).is_file())
}

/// Whether a file is named as the app names its vaults and decoys, which its owner's are not.
fn is_random(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Whether `path` is an app folder rather than a vault file, or a folder that only has one named
/// `vaults` in it.
pub fn is_app_folder(path: &Path) -> bool {
    path.join("vaults").is_dir() && (!is_taken(path) || names(path).is_ok_and(|n| !n.is_empty()))
}

/// Whether there is anything at all in `vaults/`.
pub fn is_taken(root: &Path) -> bool {
    listed(root).is_ok_and(|names| !names.is_empty())
}

/// The app's folder, if the app has a vault in it.
pub fn with_vaults() -> Option<PathBuf> {
    default_root().filter(|root| names(root).is_ok_and(|n| !n.is_empty()))
}

fn listed(root: &Path) -> std::io::Result<Vec<String>> {
    Ok(fs::read_dir(root.join("vaults"))?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.') && !n.ends_with(".part"))
        .collect())
}

/// The file names in `vaults/`, in the order the app tries them. In a folder that may not be the
/// app's, only those it would have given.
pub fn names(root: &Path) -> std::io::Result<Vec<String>> {
    let mut out = listed(root)?;
    if !out.iter().all(|n| is_random(n)) && !is_the_apps(root) {
        out.retain(|n| is_random(n));
    }
    out.sort();
    Ok(out)
}

/// Every file in `vaults/`, vaults and decoys alike, with its name.
pub fn files(root: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    names(root)
        .map_err(|e| format!("could not read {}: {e}", root.display()))?
        .into_iter()
        .map(|name| fs::read(vault_path(root, &name)).map(|bytes| (name, bytes)).map_err(|e| e.to_string()))
        .collect()
}

pub fn vault_path(root: &Path, name: &str) -> PathBuf {
    root.join("vaults").join(name)
}

/// The file a vault nested in another is kept in, for the name its link has. `None` when that is
/// not a plain name: it comes from the vault, and must not lead anywhere else.
pub fn linked_path(root: &Path, name: &str) -> Option<PathBuf> {
    let plain = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    plain.then(|| root.join("linked").join(name))
}

/// The app folder a nested vault's file is in, if it is one.
pub fn linked_root_of(vault: &Path) -> Option<PathBuf> {
    let parent = vault.parent().filter(|p| p.file_name().is_some_and(|n| n == "linked"))?;
    parent.parent().filter(|root| is_app_folder(root)).map(Path::to_owned)
}

/// The app folder a vault file is in, if it is in one. A folder named `vaults` does not make its
/// parent the app's: the file has a name the app would give it, or the folder is known to be.
pub fn root_of(vault: &Path) -> Option<PathBuf> {
    let root = under_vaults(vault)?;
    (vault.file_name()?.to_str().is_some_and(is_random) || is_the_apps(root)).then(|| root.to_owned())
}

fn under_vaults(vault: &Path) -> Option<&Path> {
    let parent = vault.parent()?;
    (parent.file_name()? == "vaults" && vault.extension().is_none()).then(|| parent.parent()).flatten()
}

/// Where the attachments of a vault on its own already are, if they were put where the app keeps
/// its own because the folder it is in is named `vaults`. They are found there still.
pub fn misplaced_blobs(vault: &Path) -> Option<PathBuf> {
    Some(under_vaults(vault)?.join("blobs").join(vault.file_name()?)).filter(|dir| dir.is_dir())
}

/// A new random file name, as the app makes them.
pub fn new_name() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| "no randomness available".to_owned())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Writes beside the target and moves over it, readable by this user only.
pub fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or("that path is not allowed")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let name = path.file_name().and_then(|n| n.to_str()).ok_or("that path is not allowed")?;
    let temporary = parent.join(format!("{name}.part"));
    let mut file = fs::File::create(&temporary).map_err(|e| e.to_string())?;
    restrict(&temporary);
    file.write_all(bytes).map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    drop(file);
    fs::rename(&temporary, path).map_err(|e| e.to_string())
}

#[cfg(unix)]
fn restrict(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn restrict(_path: &Path) {}

/// After a vault of `saved_len` bytes is written: its partner decoy is brought to the same size,
/// made by `chaff`, and every file's time is set back to the one moment.
pub fn cover_tracks(root: &Path, partner: &str, saved_len: usize, chaff: impl FnOnce(usize) -> Result<Vec<u8>, String>) -> Result<(), String> {
    let path = vault_path(root, partner);
    if fs::metadata(&path).map(|m| m.len()).ok() != u64::try_from(saved_len).ok() {
        write(&path, &chaff(saved_len)?)?;
    }
    cover_times(root)
}

/// Sets every file in `vaults/` to the one moment.
pub fn cover_times(root: &Path) -> Result<(), String> {
    let when = SystemTime::UNIX_EPOCH + Duration::from_millis(COVER_TIME_MS);
    for name in names(root).map_err(|e| e.to_string())? {
        let file = fs::File::options().write(true).open(vault_path(root, &name)).map_err(|e| e.to_string())?;
        file.set_modified(when).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The app's count of wrong passwords, shared so no front end gets more tries than another.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DoorState {
    pub device: u32,
    pub fails: u32,
    /// When typing a password is allowed again, in ms since 1970, or 0.
    pub retry_at: u64,
    /// Vault file name to the newest generation seen, for noticing a rolled-back copy.
    pub seen: serde_json::Map<String, serde_json::Value>,
}

fn door_path(root: &Path) -> PathBuf {
    root.join("settings").join("door.json")
}

impl DoorState {
    pub fn load(root: &Path) -> Self {
        fs::read(door_path(root)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, root: &Path) {
        if let Ok(text) = serde_json::to_vec(self) {
            let _ = write(&door_path(root), &text);
        }
    }

    /// When the next try is allowed, if that is still ahead.
    pub fn waiting(&self, now_ms: u64) -> Option<u64> {
        (self.retry_at > now_ms).then_some(self.retry_at)
    }

    /// A wrong password: five free tries, then thirty seconds doubling up to fifteen minutes,
    /// as the app counts them.
    pub fn failed(&mut self, now_ms: u64) {
        self.fails += 1;
        let wait = if self.fails <= 5 { 0 } else { (30_000u64 << (self.fails - 6).min(5)).min(900_000) };
        self.retry_at = if wait == 0 { 0 } else { now_ms + wait };
    }

    pub fn opened(&mut self) {
        self.fails = 0;
        self.retry_at = 0;
    }

    /// A duress password set to lock: every password refused for an hour.
    pub fn hard_lock(&mut self, now_ms: u64) {
        self.retry_at = now_ms + 3_600_000;
    }
}

/// What a wipe removes, in the order it goes: everything the app's own wipe does, by the names it
/// has in the app's folder. The app keeps this list as `Pass.wipe` in `ui/src/engine/pass.svelte.ts`
/// and whatever has added itself to `pass.onWipe`, so something new there belongs here too. What
/// those hold in memory only, such as site icons, has no file to list.
const WIPED_FOLDERS: [&str; 4] = [
    "vaults",
    "blobs",
    "linked",
    // Offline copies of accounts held elsewhere.
    "accounts",
];
const WIPED_FILES: [&str; 6] = [
    // Which accounts those are.
    "settings/accounts.json",
    // Backup and sync places, with their sign-ins, and when each was last used.
    "sealed/places.bin",
    "settings/places.json",
    // The devices paired for syncing, and this one's key for it.
    "sealed/lan.bin",
    // What the widgets show: the Health score, and codes and favorites.
    "settings/widget-health.json",
    "settings/widgets.json",
];

/// A duress password set to wipe: the vaults go, and with them every sign of what was in them,
/// as in the app. The app's settings stay, apart from the result of the last breach check. One
/// thing that will not go does not keep the rest. In a folder that may not be the app's, only
/// what is named as the app names it goes.
///
/// Random files take the vaults' place, and the password counts as a wrong one. So the app and
/// this terminal both go on showing a locked vault here that no password opens.
pub fn wipe(root: &Path, now_ms: u64) {
    // One that cannot be read is replaced all the same.
    let was: Vec<Vec<u8>> = names(root).unwrap_or_default().iter().map(|name| fs::read(vault_path(root, name)).unwrap_or_default()).collect();
    if is_the_apps(root) {
        wipe_all(root);
    } else {
        wipe_named(root);
    }
    let files: Vec<&[u8]> = was.iter().map(Vec::as_slice).collect();
    for chaff in wmpass_core::format::chaff_for(&files).unwrap_or_default() {
        if let Ok(name) = new_name() {
            let _ = write(&vault_path(root, &name), &chaff);
        }
    }
    let _ = cover_times(root);
    let mut door = DoorState::load(root);
    door.seen.clear();
    door.failed(now_ms);
    door.save(root);
}

/// The vaults, decoys and nested vaults with their attachments, by their names.
fn wipe_named(root: &Path) {
    for part in ["vaults", "linked"] {
        for entry in fs::read_dir(root.join(part)).into_iter().flatten().flatten() {
            let file = entry.file_name();
            let Some(name) = file.to_str().map(|n| n.strip_suffix(".part").unwrap_or(n)).filter(|n| is_random(n)) else { continue };
            let _ = fs::remove_file(entry.path());
            let _ = fs::remove_dir_all(root.join("blobs").join(name));
        }
    }
    // These go only when nothing is left in them.
    for part in ["vaults", "linked", "blobs"] {
        let _ = fs::remove_dir(root.join(part));
    }
}

fn wipe_all(root: &Path) {
    for part in WIPED_FOLDERS {
        let _ = fs::remove_dir_all(root.join(part));
    }
    for file in WIPED_FILES {
        let _ = fs::remove_file(root.join(file));
    }
    let path = root.join("settings").join("prefs.json");
    if let Some(mut prefs) = fs::read(&path).ok().and_then(|raw| serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(&raw).ok())
        && prefs.contains_key("breach_last")
    {
        prefs.insert("breach_last".to_owned(), "".into());
        if let Ok(text) = serde_json::to_vec(&prefs) {
            let _ = write(&path, &text);
        }
    }
}

/// The app's own timers, for using its vault the way it is set to: auto-lock seconds, clipboard
/// seconds and reveal seconds, where it has them. These stay on each device, so they are not in
/// the vault; on one computer the two apps share them. The auto-lock is below zero for never.
pub fn app_timers(root: &Path) -> (Option<i64>, Option<u64>, Option<u64>) {
    let prefs: serde_json::Value = fs::read(root.join("settings").join("prefs.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let get = |key: &str| prefs.get(key).and_then(serde_json::Value::as_u64);
    (prefs.get("lock_after").and_then(serde_json::Value::as_i64), get("clipboard_seconds"), get("reveal_seconds"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn throttle_matches_the_app() {
        let mut door = DoorState::default();
        for _ in 0..5 {
            door.failed(1000);
            assert_eq!(door.waiting(1000), None);
        }
        door.failed(1000);
        assert_eq!(door.waiting(1000), Some(31_000));
        door.failed(1000);
        assert_eq!(door.retry_at, 61_000);
        for _ in 0..10 {
            door.failed(1000);
        }
        assert_eq!(door.retry_at, 901_000);
        door.opened();
        assert_eq!(door.waiting(1000), None);
    }

    #[test]
    fn a_wipe_leaves_only_the_device_and_the_look() {
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path();
        for folder in WIPED_FOLDERS {
            write(&root.join(folder).join("0123abcd"), b"x").expect("write");
        }
        write(&root.join("blobs/4567/ffff"), b"x").expect("write");
        for file in WIPED_FILES {
            write(&root.join(file), b"x").expect("write");
        }
        write(&root.join("sealed/key"), b"key").expect("write");
        write(&root.join("settings/prefs.json"), br#"{"look":"DARK","breach_last":"1|hibp|3|40","lock_after":-1}"#).expect("write");
        let mut seen = serde_json::Map::new();
        seen.insert("0123abcd".into(), 7.into());
        DoorState { device: 42, fails: 3, retry_at: 9, seen }.save(root);

        wipe(root, 1000);
        for part in WIPED_FOLDERS.iter().chain(&WIPED_FILES).filter(|part| **part != "vaults") {
            assert!(!root.join(part).exists(), "{part}");
        }
        assert!(!vault_path(root, "0123abcd").exists());
        assert_eq!(names(root).expect("names").len(), 1, "and a random file in its place");
        let prefs: serde_json::Value = serde_json::from_slice(&fs::read(root.join("settings/prefs.json")).expect("prefs")).expect("json");
        assert_eq!(prefs, serde_json::json!({"look": "DARK", "breach_last": "", "lock_after": -1}));
        assert!(root.join("sealed/key").exists(), "a key that opens nothing now");
        let door = DoorState::load(root);
        assert_eq!((door.device, door.fails, door.retry_at, door.seen.len()), (42, 4, 0, 0), "one more wrong password");
        // With nothing there to remove, nothing is made.
        fs::remove_dir_all(root.join("vaults")).expect("remove");
        wipe(root, 1000);
        assert!(!root.join("vaults").exists());
    }

    #[test]
    fn a_wipe_leaves_the_folder_looking_as_it_did() {
        use wmpass_core::{crypto::KdfParams, format::{KdfConfig, chaff_like}};
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path();
        let config = KdfConfig::new(KdfParams::default()).expect("config");
        for (name, length) in [("aa", 9000), ("bb", 9000), ("cc", 7000)] {
            write(&vault_path(root, name), &chaff_like(&config, length).expect("file")).expect("write");
        }
        write(&root.join("sealed/key"), b"key").expect("write");
        let old = files(root).expect("files");
        DoorState { fails: 5, ..DoorState::default() }.save(root);
        wipe(root, 1000);
        let new = files(root).expect("files");
        let sizes = |files: &[(String, Vec<u8>)]| {
            let mut out: Vec<usize> = files.iter().map(|(_, bytes)| bytes.len()).collect();
            out.sort_unstable();
            out
        };
        assert_eq!(sizes(&new), sizes(&old));
        assert!(new.iter().all(|(name, bytes)| old.iter().all(|(was, had)| was != name && had != bytes)));
        assert!(new.iter().all(|(name, _)| is_random(name) && name.len() == 32));
        let times: std::collections::HashSet<_> = new.iter().map(|(name, _)| fs::metadata(vault_path(root, name)).and_then(|m| m.modified()).expect("time")).collect();
        assert_eq!(times, [SystemTime::UNIX_EPOCH + Duration::from_millis(COVER_TIME_MS)].into());
        assert_eq!(DoorState::load(root).waiting(1000), Some(31_000), "the sixth wrong password makes it wait");
    }

    #[test]
    fn a_folder_that_only_holds_vaults_is_not_the_apps() {
        let dir = tempfile::tempdir().expect("dir");
        let home = dir.path();
        let mine = ["accounts/2024.csv", "settings/accounts.json", "settings/places.json", "linked/notes", "blobs/other/x", "vaults/personal"];
        for file in mine {
            write(&home.join(file), b"mine").expect("write");
        }
        let vault = home.join("vaults/personal");
        assert!(!is_app_folder(home) && is_taken(home));
        assert_eq!(root_of(&vault), None);
        assert_eq!(crate::store::blob_dir(&vault), home.join("vaults/personal.blobs"));
        write(&home.join("blobs/personal/f1"), b"sealed").expect("write");
        assert_eq!(crate::store::blob_dir(&vault), home.join("blobs/personal"), "ones already put there are found");

        // The app's own files copied into it are the app's, and nothing beside them is.
        for file in ["vaults/0123abcd", "vaults/ffff", "vaults/ffff.part", "blobs/0123abcd/f1", "linked/4567", "blobs/4567/f1"] {
            write(&home.join(file), b"x").expect("write");
        }
        assert_eq!(root_of(&home.join("vaults/0123abcd")).as_deref(), Some(home));
        assert_eq!(names(home).expect("names"), ["0123abcd", "ffff"]);
        wipe(home, 1000);
        for file in mine {
            assert_eq!(fs::read(home.join(file)).expect("still there"), b"mine", "{file}");
        }
        assert!(home.join("blobs/personal/f1").exists());
        for gone in ["vaults/0123abcd", "vaults/ffff", "vaults/ffff.part", "blobs/0123abcd", "linked/4567", "blobs/4567"] {
            assert!(!home.join(gone).exists(), "{gone}");
        }
        assert_eq!(names(home).expect("names").len(), 2, "random files in their place");
        // One with the app's marks is the app's, whatever it is called.
        write(&home.join("sealed/lan.bin"), b"x").expect("write");
        assert_eq!(root_of(&vault).as_deref(), Some(home));
    }

    #[test]
    fn the_apps_timers_tell_never_from_not_set() {
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path();
        assert_eq!(app_timers(root), (None, None, None));
        write(&root.join("settings/prefs.json"), br#"{"lock_after":-1,"reveal_seconds":0}"#).expect("write");
        assert_eq!(app_timers(root), (Some(-1), None, Some(0)));
    }

    #[test]
    fn a_vault_in_the_folder_knows_its_folder() {
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path();
        fs::create_dir_all(root.join("vaults")).expect("mkdir");
        assert!(is_app_folder(root));
        let file = vault_path(root, "0123abcd");
        assert_eq!(root_of(&file).as_deref(), Some(root));
        assert_eq!(root_of(Path::new("/x/Personal.wmvault")), None);
        write(&file, b"vault").expect("write");
        write(&vault_path(root, "ffff"), b"decoy").expect("write");
        cover_tracks(root, "ffff", 5, |_| Ok(b"never".to_vec())).expect("cover");
        assert_eq!(fs::read(vault_path(root, "ffff")).expect("read"), b"decoy", "a decoy of the right size stays");
        cover_tracks(root, "eeee", 5, |n| Ok(vec![7; n])).expect("cover");
        assert_eq!(fs::read(vault_path(root, "eeee")).expect("read"), vec![7; 5]);
        let times: Vec<SystemTime> = names(root).expect("names").iter().map(|n| fs::metadata(vault_path(root, n)).and_then(|m| m.modified()).expect("time")).collect();
        assert!(times.windows(2).all(|w| w[0] == w[1]));
    }
}
