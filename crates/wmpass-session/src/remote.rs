//! Accounts that live somewhere else: a KeePass file opened in place, or a Bitwarden account.
//!
//! The shells only know one thing, an open vault behind a handle. So an account is shown through
//! a mirror: an ordinary vault, in memory and never saved, holding the account's entries under
//! their own ids. Every screen and rule then works unchanged. Saving walks the mirror for what
//! changed and hands that to the account, which is the only copy that lasts.

use std::collections::BTreeMap;

use wmpass_core::backend::{Backend, KdbxBackend};
use wmpass_core::clock::Hlc;
use wmpass_core::model::Folder;
use wmpass_core::vault::Vault;
use wmpass_core::{Error, Result};

/// The account behind a mirror.
#[derive(Debug)]
pub(crate) enum Account {
    Kdbx(Box<KdbxBackend>),
    #[cfg(feature = "online")]
    Bitwarden(Box<wmpass_bw::account::Account>),
}

impl Account {
    fn backend(&mut self) -> &mut dyn Backend {
        match self {
            Self::Kdbx(backend) => backend.as_mut(),
            #[cfg(feature = "online")]
            Self::Bitwarden(account) => account.as_mut(),
        }
    }
}

/// An account and what the mirror last showed of it.
#[derive(Debug)]
pub(crate) struct Remote {
    pub account: Account,
    seen: BTreeMap<String, Hlc>,
    /// Folders as the mirror last showed them, for accounts that keep their own.
    folders: Option<BTreeMap<String, (String, Option<String>)>>,
}

/// What of a folder an account keeps.
fn folder_shape(folder: &Folder) -> (String, Option<String>) {
    (folder.name.v.clone(), folder.parent.v.clone())
}

impl Remote {
    pub fn new(account: Account) -> Self {
        Self { account, seen: BTreeMap::new(), folders: None }
    }

    /// Makes the mirror show what the account holds.
    pub fn refresh(&mut self, vault: &mut Vault, now_ms: u64) {
        let entries = self.account.backend().entries(now_ms);
        let mut seen = BTreeMap::new();
        for entry in &entries {
            seen.insert(entry.id.clone(), entry.latest());
        }
        vault.doc.entries.retain(|id, _| seen.contains_key(id));
        for entry in entries {
            vault.doc.entries.insert(entry.id.clone(), entry);
        }
        self.seen = seen;
        self.folders = self.account.backend().folders(now_ms).map(|folders| {
            vault.doc.folders = folders.iter().map(|f| (f.id.clone(), f.clone())).collect();
            folders.iter().map(|f| (f.id.clone(), folder_shape(f))).collect()
        });
    }

    /// Passes what changed in the mirror on to the account.
    pub fn collect(&mut self, vault: &mut Vault, now_ms: u64) -> Result<()> {
        if let Some(shown) = &self.folders {
            let changed: Vec<Folder> =
                vault.doc.folders.values().filter(|f| shown.get(&f.id) != Some(&folder_shape(f))).cloned().collect();
            let removed: Vec<String> = shown.keys().filter(|id| !vault.doc.folders.contains_key(*id)).cloned().collect();
            if !changed.is_empty() || !removed.is_empty() {
                self.account.backend().sync_folders(&changed, &removed)?;
            }
            self.folders = Some(vault.doc.folders.values().map(|f| (f.id.clone(), folder_shape(f))).collect());
        }
        let mut gone: Vec<String> = self.seen.keys().filter(|id| !vault.doc.entries.contains_key(*id)).cloned().collect();
        let mut renamed = Vec::new();
        for entry in vault.doc.entries.values() {
            if entry.is_trashed() {
                if self.seen.contains_key(&entry.id) {
                    gone.push(entry.id.clone());
                }
                continue;
            }
            let latest = entry.latest();
            if self.seen.get(&entry.id) == Some(&latest) {
                continue;
            }
            let id = self.account.backend().upsert(entry.clone(), now_ms)?;
            if id != entry.id {
                renamed.push((entry.id.clone(), id.clone()));
            }
            self.seen.insert(id, latest);
        }
        for (from, to) in renamed {
            let mut entry = vault.doc.entries.remove(&from).ok_or(Error::Encoding)?;
            entry.id.clone_from(&to);
            vault.doc.entries.insert(to, entry);
        }
        for id in gone {
            self.account.backend().remove(&id, now_ms)?;
            self.seen.remove(&id);
        }
        Ok(())
    }

    /// Merges in what a lock kept of a KeePass file that could not be saved, and says whether that
    /// changed anything. A Bitwarden account is opened from its held copy instead, which its
    /// offline copy never gets ahead of.
    pub fn take_back(&mut self, vault: &mut Vault, held: &[u8], now_ms: u64) -> Result<bool> {
        self.refresh(vault, now_ms);
        let before = vault.state_hash()?;
        match &mut self.account {
            Account::Kdbx(backend) => backend.merge(held)?,
            #[cfg(feature = "online")]
            Account::Bitwarden(_) => return Ok(true),
        }
        self.refresh(vault, now_ms);
        Ok(vault.state_hash()? != before)
    }

    /// The bytes that keep the account: the KeePass file, or the sealed offline copy.
    pub fn save(&mut self) -> Result<Vec<u8>> {
        self.account.backend().save()
    }
}
