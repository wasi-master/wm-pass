//! Opening a vault file and writing it back.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

#[cfg(feature = "tui")]
use wmpass_core::format::SlotAction;
use wmpass_core::format::{FactorOutput, Header, key_file_factor};
use wmpass_core::vault::{Freshness, OpenOutcome, Vault, check_freshness, hex, open_set};
use wmpass_core::Secret;

use crate::ask;
use crate::{device, now_ms};

pub fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Writes through a temporary file and a rename, keeping the old file as `.bak`, so
/// a crash at any moment leaves a readable vault.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    fs::write(&temp, bytes).map_err(|e| format!("{}: {e}", temp.display()))?;
    restrict(&temp);
    if path.exists() {
        let mut backup = path.as_os_str().to_owned();
        backup.push(".bak");
        fs::copy(path, PathBuf::from(backup))
            .map_err(|e| format!("could not keep a backup: {e}"))?;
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
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(unix)]
fn restrict(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn restrict(_path: &Path) {}

fn state_file() -> Option<PathBuf> {
    let base = std::env::var_os("WMPASS_STATE_DIR")
        .or_else(|| std::env::var_os("XDG_STATE_HOME"))
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"))
        })?;
    Some(base.join("wmpass").join("seen.json"))
}

fn seen_generations() -> HashMap<String, u64> {
    state_file()
        .and_then(|path| fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn remember_generation(vault_file: &[u8], generation: u64) {
    let Some(path) = state_file() else { return };
    let Ok(header) = Header::parse(vault_file) else {
        return;
    };
    let mut seen = seen_generations();
    let id = hex(header.vault_id());
    let slot = seen.entry(id).or_default();
    *slot = (*slot).max(generation);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_vec(&seen) {
        let _ = fs::write(path, text);
    }
}

fn warn_if_rolled_back(vault_file: &[u8], generation: u64) {
    let Ok(header) = Header::parse(vault_file) else {
        return;
    };
    let seen = seen_generations()
        .get(&hex(header.vault_id()))
        .copied()
        .unwrap_or(0);
    if let Freshness::Rollback { seen, file } = check_freshness(seen, generation) {
        eprintln!(
            "Warning: this copy is older than one already seen here (revision {file}, seen {seen})."
        );
        eprintln!("Someone may have replaced it with an old version. Check your sync location.");
    }
}

/// Where a vault's attachments live, for every app that opens it.
#[cfg(feature = "tui")]
pub fn blob_dir(vault: &Path) -> PathBuf {
    wmpass_tui::blob_dir(vault)
}

/// Where a vault's attachments live, for every app that opens it.
#[cfg(not(feature = "tui"))]
pub fn blob_dir(vault: &Path) -> PathBuf {
    vault.with_extension("blobs")
}

/// Writes one sealed attachment.
pub fn write_blob(path: &Path, sealed: &[u8]) -> Result<(), String> {
    #[cfg(feature = "tui")]
    return wmpass_tui::app_folder::write(path, sealed);
    #[cfg(not(feature = "tui"))]
    {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        write_atomic(path, sealed)
    }
}

pub struct Opened {
    pub path: PathBuf,
    pub vault: Box<Vault>,
    /// The password that opened it, and the key file named beside it.
    pub typed: Secret,
    pub factors: Vec<FactorOutput>,
    /// The file as last read or written here, to notice what another program writes meanwhile.
    file: Vec<u8>,
    /// The desktop app's folder, when the vault is the one it keeps.
    #[cfg(feature = "tui")]
    pub root: Option<PathBuf>,
}

/// The desktop app's folder, for `@app`, the folder's own path or a vault file in it.
#[cfg(feature = "tui")]
pub fn app_root(path: &Path) -> Option<PathBuf> {
    use wmpass_tui::app_folder;
    if path == Path::new("@app") {
        return app_folder::default_root();
    }
    if app_folder::is_app_folder(path) {
        return Some(path.to_owned());
    }
    app_folder::root_of(path)
}

fn named_key_file() -> Result<Vec<FactorOutput>, String> {
    std::env::var_os("WMPASS_KEY_FILE")
        .map(|path| Ok(key_file_factor(&read_file(Path::new(&path))?)))
        .into_iter()
        .collect()
}

/// The app's files, unless it is refusing every password for now.
#[cfg(feature = "tui")]
fn app_files(root: &Path, now: u64) -> Result<Vec<(String, Vec<u8>)>, String> {
    use wmpass_tui::app_folder::{self, DoorState};
    if let Some(at) = DoorState::load(root).waiting(now) {
        return Err(format!("too many wrong passwords; try again in {} min", at.saturating_sub(now).div_ceil(60_000)));
    }
    let files = app_folder::files(root)?;
    if files.is_empty() {
        return Err("the WM Pass app has no vault on this computer yet".to_owned());
    }
    Ok(files)
}

/// Opens the vault in the desktop app's folder that the password opens, counting a wrong one
/// against the app's own limit, as the app and the terminal app do.
#[cfg(feature = "tui")]
fn open_in_app(root: &Path) -> Result<Opened, String> {
    use wmpass_tui::app_folder::{self, DoorState};
    let now = now_ms();
    let mut files = app_files(root, now)?;
    let mut door = DoorState::load(root);
    let typed = ask::password("Vault password: ")?;
    let factors = named_key_file()?;
    let set: Vec<&[u8]> = files.iter().map(|(_, bytes)| bytes.as_slice()).collect();
    match open_set(&set, typed.expose().as_bytes(), &factors, device()).map_err(|e| e.to_string())? {
        OpenOutcome::Opened { index, vault } => {
            door.opened();
            door.save(root);
            let (name, file) = files.swap_remove(index);
            warn_if_rolled_back(&file, vault.doc.generation);
            remember_generation(&file, vault.doc.generation);
            Ok(Opened { path: app_folder::vault_path(root, &name), vault, typed, factors, file, root: Some(root.to_owned()) })
        }
        OpenOutcome::Duress { action, .. } => {
            if action == SlotAction::WipeLocal {
                app_folder::wipe(root, now);
            } else {
                door.hard_lock(now);
                door.save(root);
            }
            Err("wrong password".to_owned())
        }
        OpenOutcome::NoMatch => {
            door.failed(now);
            door.save(root);
            Err("wrong password".to_owned())
        }
        OpenOutcome::NeedsFactor(_) => Err("this vault also needs a second factor; set WMPASS_KEY_FILE".to_owned()),
    }
}

/// Opens a vault to look at it.
pub fn open(path: &Path) -> Result<Opened, String> {
    #[cfg(feature = "tui")]
    if let Some(root) = app_root(path) {
        return open_in_app(&root);
    }
    let file = read_file(path)?;
    let typed = ask::password("Vault password: ")?;
    let factors = named_key_file()?;
    match open_set(&[&file], typed.expose().as_bytes(), &factors, device())
        .map_err(|e| e.to_string())?
    {
        OpenOutcome::Opened { vault, .. } => {
            warn_if_rolled_back(&file, vault.doc.generation);
            remember_generation(&file, vault.doc.generation);
            Ok(Opened {
                path: path.to_owned(),
                vault,
                typed,
                factors,
                file,
                #[cfg(feature = "tui")]
                root: None,
            })
        }
        // A duress password looks like a wrong one from here.
        OpenOutcome::Duress { .. } | OpenOutcome::NoMatch => Err("wrong password".to_owned()),
        OpenOutcome::NeedsFactor(_) => {
            Err("this vault also needs a second factor; set WMPASS_KEY_FILE".to_owned())
        }
    }
}

/// Opens a vault to change it. One this build cannot write is refused before anything is asked
/// for or put beside it.
pub fn open_to_change(path: &Path) -> Result<Opened, String> {
    let opened = open(path)?;
    if opened.vault.is_read_only() {
        return Err("this vault was written by a newer version of WM Pass, so this one only reads it".to_owned());
    }
    Ok(opened)
}

/// Opens a vault with shares of its key: a file, or whichever one in the app's folder they fit.
/// Its password is not known, so nothing that asks for it again works on what this returns.
pub fn open_shared(path: &Path, shares: &[&str]) -> Result<Opened, String> {
    let recover = |file: &[u8]| {
        wmpass_core::emergency::recover(file, shares, device())
            .map(Box::new)
            .map_err(|e| e.to_string())
    };
    #[cfg(feature = "tui")]
    if let Some(root) = app_root(path) {
        let mut why = String::new();
        for (name, file) in app_files(&root, now_ms())? {
            match recover(&file) {
                Ok(vault) => {
                    warn_if_rolled_back(&file, vault.doc.generation);
                    return Ok(Opened {
                        path: wmpass_tui::app_folder::vault_path(&root, &name),
                        vault,
                        typed: Secret::new(""),
                        factors: Vec::new(),
                        file,
                        root: Some(root),
                    });
                }
                Err(e) => why = e,
            }
        }
        return Err(why);
    }
    let file = read_file(path)?;
    let vault = recover(&file)?;
    warn_if_rolled_back(&file, vault.doc.generation);
    Ok(Opened {
        path: path.to_owned(),
        vault,
        typed: Secret::new(""),
        factors: Vec::new(),
        file,
        #[cfg(feature = "tui")]
        root: None,
    })
}

impl Opened {
    /// Takes in what another program wrote since the file was read, so that writing it does not
    /// undo that.
    pub fn pull(&mut self) -> Result<(), String> {
        let file = match fs::read(&self.path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(format!("{}: {e}", self.path.display())),
        };
        if file != self.file {
            self.vault.merge_file(&file).map_err(|_| {
                "the vault was changed by another program meanwhile, in a way that cannot be merged. Nothing was written; try again"
                    .to_owned()
            })?;
            self.file = file;
        }
        Ok(())
    }

    /// Writes the vault, with everything due to go taken out of it.
    pub fn save(&mut self) -> Result<(), String> {
        self.save_if(|_| Ok(()))
    }

    /// As [`Opened::save`], once `check` has passed the new file. Until then the old one stays.
    pub fn save_if(&mut self, check: impl FnOnce(&[u8]) -> Result<(), String>) -> Result<(), String> {
        self.pull()?;
        // The trash's own time limit, and items set to delete themselves.
        let before = self.vault.doc.entries.len();
        let blobs = self.vault.sweep(now_ms());
        let gone = before.saturating_sub(self.vault.doc.entries.len());
        self.write_if(check)?;
        if gone > 0 {
            let items = if gone == 1 { "item" } else { "items" };
            eprintln!("Deleted {gone} {items} for good, past the time set for that.");
            self.delete_blobs(&blobs);
        }
        Ok(())
    }

    /// Writes the vault as it is, once `check` has passed the new file.
    pub fn write_if(&mut self, check: impl FnOnce(&[u8]) -> Result<(), String>) -> Result<(), String> {
        let bytes = self.vault.save().map_err(|e| e.to_string())?;
        check(&bytes)?;
        // Checking a password takes a moment, and another program may have written in it.
        if fs::read(&self.path).is_ok_and(|now| now != self.file) {
            return Err("the vault was changed by another program meanwhile. Nothing was written; try again".to_owned());
        }
        #[cfg(feature = "tui")]
        if let Some(root) = &self.root {
            // As the app writes its folder: no backup beside the file, the partner decoy kept the
            // same size, and every file's time the same.
            use wmpass_tui::app_folder;
            app_folder::write(&self.path, &bytes)?;
            remember_generation(&bytes, self.vault.doc.generation);
            let partner = self.vault.chaff_file_name().map_err(|e| e.to_string())?;
            let config = self.vault.kdf_config().map_err(|e| e.to_string())?;
            let length = bytes.len();
            self.file = bytes;
            return app_folder::cover_tracks(root, &partner, length, |n| wmpass_core::format::chaff_like(&config, n).map_err(|e| e.to_string()));
        }
        write_atomic(&self.path, &bytes)?;
        remember_generation(&bytes, self.vault.doc.generation);
        self.file = bytes;
        Ok(())
    }

    /// Deletes attachments nothing refers to, once the file is written without them.
    fn delete_blobs(&self, names: &[String]) {
        let used = self.vault.referenced_blobs();
        let dir = blob_dir(&self.path);
        for name in names {
            // Names come from the vault; one with a path in it is not ours to delete.
            if !name.contains(['/', '\\']) && !name.contains("..") && !used.contains(name) {
                let _ = fs::remove_file(dir.join(name));
            }
        }
    }

    /// Writes the file once more after a new key, since the copy kept beside it still opens with
    /// the old password. In the app's folder, where no copy is kept, the decoy that went with the
    /// old key goes instead: it would now never change, and nobody would know it for this vault's.
    pub fn drop_old_key(&self, old_partner: &str) -> Result<(), String> {
        #[cfg(feature = "tui")]
        if let Some(root) = &self.root {
            use wmpass_tui::app_folder;
            if !old_partner.is_empty() {
                let _ = fs::remove_file(app_folder::vault_path(root, old_partner));
            }
            return app_folder::cover_times(root);
        }
        let _ = old_partner;
        write_atomic(&self.path, &self.file)
    }
}
