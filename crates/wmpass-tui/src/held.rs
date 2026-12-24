//! The sealed copies of changes that could not be saved, as the apps keep them (`HeldCopies` in
//! `ui/src/engine/held.ts`): in `held/` in the app's folder, or beside this app's own state for a
//! vault file elsewhere. A copy is called by the name the core gives its vault, which looks random,
//! and a random ending, so that one waiting is not written over by the next. One that cannot be
//! written there either, as the disk is full, stays in memory and is tried again.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::app_folder;

const RETRY: Duration = Duration::from_secs(30);

struct InMemory {
    copies: BTreeMap<PathBuf, Vec<u8>>,
    tried: Option<Instant>,
}

static IN_MEMORY: Mutex<InMemory> = Mutex::new(InMemory { copies: BTreeMap::new(), tried: None });

fn in_memory() -> MutexGuard<'static, InMemory> {
    IN_MEMORY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The copies in `folder` of the vault the core calls `name`.
pub fn of(folder: &Path, name: &str) -> Vec<PathBuf> {
    let ours = |path: &Path| {
        let file = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        !name.is_empty() && !file.ends_with(".part") && file.strip_prefix(name).is_some_and(|end| end.starts_with('-'))
    };
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| ours(p)).collect();
    found.extend(in_memory().copies.keys().filter(|p| p.parent() == Some(folder) && ours(p)).cloned());
    found.sort();
    found.dedup();
    found
}

pub fn read(copy: &Path) -> Result<Vec<u8>, String> {
    if let Some(sealed) = in_memory().copies.get(copy) {
        return Ok(sealed.clone());
    }
    std::fs::read(copy).map_err(|e| e.to_string())
}

/// Never fails: a copy the disk has no room for waits in memory.
pub fn put(copy: &Path, sealed: Vec<u8>) {
    let mut waiting = in_memory();
    waiting.copies.remove(copy);
    if app_folder::write(copy, &sealed).is_err() {
        waiting.copies.insert(copy.to_owned(), sealed);
        waiting.tried = Some(Instant::now());
    }
}

pub fn drop(copy: &Path) {
    in_memory().copies.remove(copy);
    let _ = std::fs::remove_file(copy);
}

/// Whether any copy for `folder`, or for any at all, is only in memory and would go with this app.
pub fn only_in_memory(folder: Option<&Path>) -> bool {
    in_memory().copies.keys().any(|copy| folder.is_none_or(|folder| copy.parent() == Some(folder)))
}

/// Tries again to write what is only in memory, now and then.
pub fn tick() {
    if in_memory().tried.is_none_or(|at| at.elapsed() >= RETRY) {
        retry();
    }
}

/// Tries again to write what is only in memory.
pub fn retry() {
    let mut waiting = in_memory();
    if waiting.copies.is_empty() {
        return;
    }
    waiting.tried = Some(Instant::now());
    waiting.copies.retain(|copy, sealed| app_folder::write(copy, sealed).is_err());
}

/// On a wipe: nothing in memory comes back to `folder`.
pub fn forget(folder: &Path) {
    in_memory().copies.retain(|copy, _| copy.parent() != Some(folder));
}
