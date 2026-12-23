//! Small things that are not vault data but are not for anyone else either: the logins for backup
//! places and this computer's network identity. Sealed under a key kept in the system's keychain.
//! Where a session has no keychain, the key sits in a file only this user can read, like an
//! SSH key with no passphrase.

use std::collections::BTreeSet;
use std::sync::Mutex;

use keyring::Entry;
use wmpass_core::crypto;
use zeroize::Zeroizing;

use crate::store::Store;

const SERVICE: &str = "com.wasimaster.wmpass.desktop";
const KEY_USER: &str = "sealing-key";
const AAD: &[u8] = b"wmpass-desktop-sealed-v1";

fn keychain_allowed() -> bool {
    // A debug build under test must not make the system ask the owner anything.
    !(cfg!(debug_assertions) && std::env::var_os("WMPASS_NO_KEYCHAIN").is_some())
}

fn key(store: &Store) -> Result<Zeroizing<[u8; 32]>, String> {
    if keychain_allowed()
        && let Ok(entry) = Entry::new(SERVICE, KEY_USER)
    {
        match entry.get_secret() {
            Ok(raw) => {
                if let Ok(found) = <[u8; 32]>::try_from(raw.as_slice()) {
                    return Ok(Zeroizing::new(found));
                }
            }
            Err(keyring::Error::NoEntry) => {
                let made: [u8; 32] = crypto::random_array().map_err(|e| e.to_string())?;
                if entry.set_secret(&made).is_ok() {
                    return Ok(Zeroizing::new(made));
                }
            }
            Err(_) => {}
        }
    }
    let path = "sealed/key";
    if let Ok(raw) = store.read(path)
        && let Ok(found) = <[u8; 32]>::try_from(raw.as_slice())
    {
        return Ok(Zeroizing::new(found));
    }
    let made: [u8; 32] = crypto::random_array().map_err(|e| e.to_string())?;
    store.write(path, &made)?;
    Ok(Zeroizing::new(made))
}

pub fn load(store: &Store, name: &str) -> Result<Option<String>, String> {
    let Ok(sealed) = store.read(&format!("sealed/{name}.bin")) else {
        return Ok(None);
    };
    let key = key(store)?;
    let plain = crypto::open(&key, &sealed, AAD).ok_or("that could not be unsealed")?;
    Ok(Some(String::from_utf8_lossy(&plain).into_owned()))
}

pub fn save(store: &Store, name: &str, text: &str) -> Result<(), String> {
    let key = key(store)?;
    let sealed = crypto::seal(&key, text.as_bytes(), AAD).map_err(|e| e.to_string())?;
    store.write(&format!("sealed/{name}.bin"), &sealed)
}

fn quick_entry(file: &str) -> Result<Entry, String> {
    Entry::new(SERVICE, &format!("vault-{file}")).map_err(|e| e.to_string())
}

/// Linux only, and off by default: any program in the session can ask the keyring for this.
pub fn quick_available() -> bool {
    cfg!(target_os = "linux") && Entry::new(SERVICE, "probe").is_ok_and(|e| !matches!(e.get_secret(), Err(keyring::Error::NoStorageAccess(_) | keyring::Error::PlatformFailure(_))))
}

pub fn quick_enrolled(store: &Store, file: &str) -> bool {
    let found = quick_available() && quick_entry(file).is_ok_and(|e| e.get_secret().is_ok());
    if found {
        remember(store, |kept| kept.insert(file.to_owned()));
    }
    found
}

pub fn quick_store(store: &Store, file: &str, key: &[u8]) -> Result<(), String> {
    quick_entry(file)?.set_secret(key).map_err(|e| e.to_string())?;
    remember(store, |kept| kept.insert(file.to_owned()));
    Ok(())
}

pub fn quick_read(file: &str) -> Result<Zeroizing<Vec<u8>>, String> {
    quick_entry(file)?.get_secret().map(Zeroizing::new).map_err(|e| e.to_string())
}

pub fn quick_forget(store: &Store, file: &str) -> Result<(), String> {
    match quick_entry(file)?.delete_credential() {
        Err(keyring::Error::NoEntry) | Ok(()) => {
            remember(store, |kept| kept.remove(file));
            Ok(())
        }
        Err(e) => Err(e.to_string()),
    }
}

/// Which vault files have a key in the keyring, since the keyring cannot be asked for a list.
const KEPT: &str = "settings/keyring.json";
static KEPT_LOCK: Mutex<()> = Mutex::new(());

fn kept(store: &Store) -> BTreeSet<String> {
    store.read(KEPT).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default()
}

/// Changes the list, and writes it only if it did change.
fn remember(store: &Store, change: impl FnOnce(&mut BTreeSet<String>) -> bool) {
    let Ok(_guard) = KEPT_LOCK.lock() else { return };
    let mut list = kept(store);
    if !change(&mut list) {
        return;
    }
    let _ = match serde_json::to_vec(&list) {
        Ok(raw) if !list.is_empty() => store.write(KEPT, &raw),
        _ => store.remove(KEPT),
    };
}

/// The files on the list that are no longer in the vault folder.
fn orphans(store: &Store) -> Vec<String> {
    let files = store.list("vaults").unwrap_or_default();
    kept(store).into_iter().filter(|name| !files.iter().any(|f| f.name == *name)).collect()
}

/// Drops the keys of vaults that are gone. The terminal app and `wmpass` share this folder and can
/// wipe it, but have no way to the keyring themselves.
pub fn quick_tidy(store: &Store) {
    if !quick_available() {
        return;
    }
    for file in orphans(store) {
        let _ = quick_forget(store, &file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_of_vaults_that_are_gone_are_found() {
        let root = std::env::temp_dir().join(format!("wmpass-sealed-{}", std::process::id()));
        let store = Store::new(root.clone()).expect("store");
        store.write("vaults/here", b"x").expect("write");
        for name in ["here", "gone"] {
            remember(&store, |kept| kept.insert(name.to_owned()));
        }
        assert_eq!(orphans(&store), ["gone"]);
        remember(&store, |kept| kept.remove("gone"));
        assert!(orphans(&store).is_empty());
        remember(&store, |kept| kept.remove("here"));
        assert!(store.read(KEPT).is_err(), "an empty list leaves no file");
        let _ = std::fs::remove_dir_all(root);
    }

    /// Touches the real keychain, so it is run by hand: `cargo test -p wmpass-desktop -- --ignored`.
    #[test]
    #[ignore = "uses the system keychain"]
    fn the_keychain_keeps_a_secret() {
        let entry = Entry::new(SERVICE, "wmpass-test-entry").expect("entry");
        entry.set_secret(&[1, 2, 3]).expect("set");
        assert_eq!(entry.get_secret().expect("get"), vec![1, 2, 3]);
        entry.delete_credential().expect("delete");
        assert!(matches!(entry.get_secret(), Err(keyring::Error::NoEntry)));
    }
}
