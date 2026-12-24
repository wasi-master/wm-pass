//! What opens the vault: its passwords and key files, the passwords that lock or wipe instead,
//! the decoy beside it, a new key for it, and the emergency kit.
//!
//! The engine keeps the last way in, but counts one that only locks or wipes as a way in too. So
//! nothing is taken away here unless the password just typed still opens what is left.

use wmpass_core::emergency::KIT_LABEL;

use super::{
    BTreeMap, Call, Deserialize, Engine, HashSet, Path, PathBuf, Service, Value, Zeroizing, app_folder, err, json, kdf, now_ms, reply_json, store,
};

/// One way in, by the name its owner gave it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Slot {
    pub index: usize,
    pub label: String,
}

impl Slot {
    /// Its name, or its place for one without.
    pub fn name(&self) -> String {
        if self.label.trim().is_empty() { format!("Password {}", self.index + 1) } else { self.label.clone() }
    }
}

/// What a password does when it is typed at the door.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Open,
    /// Every password is refused for an hour.
    Lock,
    /// The vault is erased from this device.
    Wipe,
}

impl Way {
    fn action(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Lock => "lock",
            Self::Wipe => "wipe",
        }
    }
}

/// The vault's password as typed again, with its key file if it has one, for the change that
/// asked for it.
#[derive(Clone)]
pub struct Proof {
    password: Zeroizing<String>,
    key_file: Option<Zeroizing<Vec<u8>>>,
}

impl std::fmt::Debug for Proof {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Proof(..)")
    }
}

impl Proof {
    pub fn new(password: &str, key_file: Option<Zeroizing<Vec<u8>>>) -> Self {
        Self { password: Zeroizing::new(password.to_owned()), key_file }
    }
}

/// Whether what was typed opens the vault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    Yes,
    No,
    /// The password is right, and a key file goes with it.
    NeedsKeyFile,
}

/// What `vault.open` and `vault.verify` take for a password with or without a key file, with the
/// key file ahead of `files`.
fn with_key<'a>(key_file: Option<&'a [u8]>, files: &[&'a [u8]]) -> (Value, Vec<&'a [u8]>) {
    let args = if key_file.is_some() { json!({"factors": ["key_file"]}) } else { json!({}) };
    (args, key_file.into_iter().chain(files.iter().copied()).collect())
}

/// Whether a password does anything at all with these files: opens one, sets off a duress
/// action, or lacks only a key file.
fn answers(service: &mut Service, files: &[&[u8]], password: &str) -> Result<bool, String> {
    if files.is_empty() {
        return Ok(false);
    }
    let call = Call { args: "{}", secret: password.as_bytes(), blobs: files, now_ms: now_ms(), ..Call::default() };
    let outcome: Value = reply_json(&service.call("vault.open", call).map_err(err)?)?;
    if let Some(handle) = outcome["handle"].as_u64() {
        let _ = service.call("vault.lock", Call { handle, args: "{}", ..Call::default() });
    }
    Ok(outcome["outcome"] != "no_match")
}

impl Engine {
    fn call_on(&mut self, handle: u64, method: &str, args: &Value, secret: &[u8], blobs: &[&[u8]]) -> Result<Value, String> {
        let args = args.to_string();
        let reply = self.service.call(method, Call { handle, args: &args, secret, blobs, now_ms: now_ms() }).map_err(err)?;
        reply_json(&reply)
    }

    fn opens(&mut self, handle: u64, proof: &Proof) -> Result<bool, String> {
        let (args, blobs) = with_key(proof.key_file.as_ref().map(|k| k.as_slice()), &[]);
        Ok(self.call_on(handle, "vault.verify", &args, proof.password.as_bytes(), &blobs)?["ok"] == true)
    }

    /// Whether this opens the vault.
    pub fn prove(&mut self, proof: &Proof) -> Result<Check, String> {
        if self.opens(self.handle, proof)? {
            return Ok(Check::Yes);
        }
        if proof.key_file.is_some() {
            return Ok(Check::No);
        }
        let file = self.as_it_is()?;
        let handle = self.handle;
        let found = self.call_on(handle, "vault.open", &json!({}), proof.password.as_bytes(), &[&file])?;
        let wants = found["factors"].as_array().is_some_and(|f| f.iter().any(|v| v["kind"] == "key_file"));
        Ok(if found["outcome"] == "needs_factor" && wants { Check::NeedsKeyFile } else { Check::No })
    }

    /// The vault as it would be written now.
    fn as_it_is(&mut self) -> Result<Vec<u8>, String> {
        let reply = self.call("vault.save", &json!({}), &[], &[])?;
        reply.blobs.into_iter().next().ok_or_else(|| "nothing came back to try it on".to_owned())
    }

    /// Runs `trial` on a copy of the vault in memory, opened with `proof`, that is then dropped.
    fn on_copy<T>(&mut self, proof: &Proof, trial: impl FnOnce(&mut Self, u64) -> Result<T, String>) -> Result<T, String> {
        let file = self.as_it_is()?;
        let (args, blobs) = with_key(proof.key_file.as_ref().map(|k| k.as_slice()), &[&file]);
        let opened = self.call_on(self.handle, "vault.open", &args, proof.password.as_bytes(), &blobs)?;
        let copy = opened["handle"].as_u64().ok_or("that password no longer opens the vault")?;
        let result = trial(self, copy);
        let _ = self.call_on(copy, "vault.lock", &json!({}), &[], &[]);
        result
    }

    /// The ways in, in order.
    pub fn slots(&mut self) -> Result<Vec<Slot>, String> {
        self.view("slot.list", &json!({}))
    }

    /// How many emergency kits still open the vault.
    pub fn kits(&mut self) -> usize {
        self.slots().map_or(0, |slots| slots.iter().filter(|s| s.label == KIT_LABEL).count())
    }

    /// Which way in `proof` uses: the one it stops opening the vault without.
    fn slot_of(&mut self, proof: &Proof) -> Result<usize, String> {
        let slots = self.slots()?;
        if let [only] = slots.as_slice() {
            return Ok(only.index);
        }
        self.on_copy(proof, |engine, copy| {
            for slot in &slots {
                // The last one left cannot be removed, and is then the one.
                let last = engine.call_on(copy, "slot.remove", &json!({"index": slot.index}), &[], &[]).is_err();
                if last || !engine.opens(copy, proof)? {
                    return Ok(slot.index);
                }
            }
            Err("that password no longer opens the vault".to_owned())
        })
    }

    /// Refuses a password that already does something with another vault in the app's folder:
    /// only one of the two would ever answer to it.
    fn free_in_folder(&mut self, password: &str, own_too: bool) -> Result<(), String> {
        let Some(root) = self.root.clone() else { return Ok(()) };
        let own = self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let files = app_folder::files(&root)?;
        let files: Vec<&[u8]> = files.iter().filter(|(name, _)| own_too || *name != own).map(|(_, bytes)| bytes.as_slice()).collect();
        if answers(&mut self.service, &files, password)? {
            return Err("That password is in use already. Choose another".to_owned());
        }
        Ok(())
    }

    /// Refuses a password that does something with this vault on its own, whichever slot
    /// `leaving` holds.
    fn free_here(&mut self, proof: &Proof, password: &str, leaving: Option<usize>) -> Result<(), String> {
        self.on_copy(proof, |engine, copy| {
            if let Some(index) = leaving {
                let _ = engine.call_on(copy, "slot.remove", &json!({"index": index}), &[], &[]);
            }
            engine.call_on(copy, "slot.add", &json!({"label": "", "action": "open"}), password.as_bytes(), &[]).map(drop)
        })
    }

    /// Makes a change that adds a way in, and writes the file. One that could not be written is
    /// taken back, so that nothing opens the vault that its owner was told failed.
    fn adding(&mut self, method: &str, args: &Value, secret: &[u8], blobs: &[&[u8]]) -> Result<super::Reply, String> {
        self.writable()?;
        let before: Vec<usize> = self.slots()?.into_iter().map(|s| s.index).collect();
        let reply = self.call(method, args, secret, blobs)?;
        if let Err(e) = self.save() {
            for slot in self.slots()?.into_iter().filter(|s| !before.contains(&s.index)) {
                let _ = self.call("slot.remove", &json!({"index": slot.index}), &[], &[]);
            }
            return Err(e);
        }
        Ok(reply)
    }

    /// Adds a password, or a password with a key file.
    pub fn add_slot(&mut self, proof: &Proof, way: Way, label: &str, password: &str, key_file: Option<&[u8]>) -> Result<(), String> {
        self.writable()?;
        self.free_in_folder(password, false)?;
        let mut args = json!({"label": label.trim(), "action": way.action()});
        if let Some(key) = key_file {
            if key.is_empty() {
                return Err("That file is empty, so it would add nothing".to_owned());
            }
            // The engine does not look here for one with a file, which would then not be needed.
            self.free_here(proof, password, None)?;
            args["factor"] = json!({"kind": "key_file"});
        }
        let blobs: Vec<&[u8]> = key_file.into_iter().collect();
        self.adding("slot.add", &args, password.as_bytes(), &blobs).map(drop)
    }

    /// Takes a way in away, so long as `proof` still opens the vault without it.
    pub fn remove_slot(&mut self, proof: &Proof, slot: &Slot) -> Result<(), String> {
        self.writable()?;
        // Another device may have changed them since they were listed.
        let slots = self.slots()?;
        if !slots.contains(slot) {
            return Err("The ways in have changed since. Look at them again".to_owned());
        }
        if slots.len() < 2 {
            return Err("It is the only way in, so it stays".to_owned());
        }
        let args = json!({"index": slot.index});
        let opens = self.on_copy(proof, |engine, copy| {
            engine.call_on(copy, "slot.remove", &args, &[], &[])?;
            engine.opens(copy, proof)
        })?;
        if !opens {
            return Err("It is the one you just typed, so it stays. Come in with another to remove it".to_owned());
        }
        self.call("slot.remove", &args, &[], &[])?;
        self.save().map_err(|e| format!("It still opens the file, until the next change is written: {e}"))
    }

    /// Changes the password that `proof` holds. A key file that goes with it still does.
    pub fn change_password(&mut self, proof: &Proof, password: &str) -> Result<(), String> {
        self.writable()?;
        self.free_in_folder(password, false)?;
        let slots = self.slots()?;
        let index = self.slot_of(proof)?;
        if slots.len() > 1 {
            // One that locks or wipes would answer to it first, or be answered for.
            self.free_here(proof, password, Some(index))?;
        }
        let Some(key) = &proof.key_file else {
            let at = json!({"index": index});
            self.call("vault.change_password", &at, password.as_bytes(), &[])?;
            return self.save().inspect_err(|_| {
                // The file still has the old one, and the next change must not swap it unasked.
                let _ = self.call("vault.change_password", &at, proof.password.as_bytes(), &[]);
            });
        };
        let label = slots.iter().find(|s| s.index == index).map(|s| s.label.clone()).unwrap_or_default();
        let args = json!({"label": label, "action": "open", "factor": {"kind": "key_file"}});
        let made: Value = reply_json(&self.call("slot.add", &args, password.as_bytes(), &[key])?)?;
        if let Err(e) = self.call("slot.remove", &json!({"index": index}), &[], &[]) {
            let _ = self.call("slot.remove", &json!({"index": made["index"]}), &[], &[]);
            return Err(e);
        }
        self.save().inspect_err(|_| {
            if self.call("slot.add", &args, proof.password.as_bytes(), &[key]).is_ok() {
                let _ = self.call("slot.remove", &json!({"index": made["index"]}), &[], &[]);
            }
        })
    }

    /// Gives the vault a new key and this password, and no other way in.
    pub fn rekey(&mut self, password: &str) -> Result<(), String> {
        self.writable()?;
        self.free_in_folder(password, false)?;
        // What others wrote comes in now: under the new key their file can no longer be read.
        let found = self.on_disk();
        self.pull()?;
        self.rekey_over(password, found)
    }

    /// The rest of a rekey, with everything in the file as `found` taken in. Making the key takes
    /// a moment, and a file written in it by another program stays, as does the old key then.
    fn rekey_over(&mut self, password: &str, found: Option<[u8; 32]>) -> Result<(), String> {
        let partner = self.view::<Value>("vault.chaff_name", &json!({}))?["name"].as_str().unwrap_or_default().to_owned();
        let mut old = self.twin()?;
        let written = self.call("vault.rekey", &json!({"kdf": kdf()}), password.as_bytes(), &[]).and_then(|_| {
            self.write(|engine| {
                let same = engine.on_disk() == found;
                same.then_some(()).ok_or_else(|| "another program changed the vault meanwhile. Try again".to_owned())
            })
        });
        if written.is_err() {
            std::mem::swap(&mut self.handle, &mut old);
            if self.shelf_open {
                let _ = self.call("shelf.open_verified", &json!({}), &[], &[]);
            }
        }
        let _ = self.call_on(old, "vault.lock", &json!({}), &[], &[]);
        let length = written.map_err(|e| format!("Nothing was changed, and the old password still opens the vault: {e}"))?;
        // Nothing of the old goes before the new file is seen to open.
        let file = store::read(&self.path)?;
        if !answers(&mut self.service, &[&file], password)? {
            return Err("The file does not open with the new password. Do not close this: export the vault first".to_owned());
        }
        match self.root.clone() {
            Some(root) => {
                // The decoy that kept pace with the old key's file would now be one that never
                // changes, and nobody would know it for this vault's.
                if !partner.is_empty() && !partner.contains(['/', '\\']) {
                    let _ = std::fs::remove_file(app_folder::vault_path(&root, &partner));
                }
                self.cover(length).map_err(|e| format!("The vault has its new password and key, but its decoy could not be written: {e}"))
            }
            // Written once more, as the copy kept beside it still opens with the old password.
            None => {
                let ours = Some(*blake3::hash(&file).as_bytes());
                let same = |engine: &Self| (engine.on_disk() == ours).then_some(()).ok_or_else(|| "another program changed the vault meanwhile".to_owned());
                self.write(same)
                    .map(drop)
                    .map_err(|e| format!("The vault has its new password and key, but the copy kept beside it still opens with the old password: {e}"))
            }
        }
    }

    /// The vault as it is now, opened once more under its key, and what to call it by.
    fn twin(&mut self) -> Result<u64, String> {
        let file = self.as_it_is()?;
        let key = self.call("vault.key_for_wrapping", &json!({}), &[], &[])?.secret.ok_or("no key came back")?;
        self.call_on(self.handle, "vault.open_key", &json!({}), &key, &[&file])?["handle"].as_u64().ok_or_else(|| "no handle came back".to_owned())
    }

    /// Splits a new key to the vault into shares, any `needed` of which open it.
    pub fn emergency_kit(&mut self, needed: u8, people: u8) -> Result<Vec<Zeroizing<String>>, String> {
        let reply = self.adding("emergency.kit", &json!({"threshold": needed, "total": people}), &[], &[])?;
        let text = super::secret_text(reply)?;
        Ok(text.lines().map(|share| Zeroizing::new(share.to_owned())).collect())
    }

    /// Makes a second vault beside this one in the app's folder, which only its password finds.
    pub fn make_decoy(&mut self, name: &str, password: &str) -> Result<(), String> {
        let root = self.root.clone().ok_or("Only the WM Pass app's vault can have a decoy beside it")?;
        self.free_in_folder(password, true)?;
        let own = self.handle;
        // The same key settings as this one's, so that a try takes as long with it there.
        let made = self.call_on(own, "vault.create", &json!({"name": name, "same_kdf_as": own}), password.as_bytes(), &[])?;
        let handle = made["handle"].as_u64().ok_or("no handle came back")?;
        let saved = self.service.call("vault.save", Call { handle, args: "{}", now_ms: now_ms(), ..Call::default() }).map_err(err);
        let _ = self.call_on(handle, "vault.lock", &json!({}), &[], &[]);
        let file = saved?.blobs.into_iter().next().ok_or("nothing came back to write")?;
        app_folder::write(&app_folder::vault_path(&root, &app_folder::new_name()?), &file)?;
        app_folder::cover_times(&root)
    }
}

/// Opens the vault at `path` with shares of its key: a file, or whichever one in the app's folder
/// they fit.
fn open_shared(path: &Path, shares: &[Zeroizing<String>], device: u32) -> Result<Engine, String> {
    let root = if app_folder::is_app_folder(path) { Some(path.to_owned()) } else { app_folder::root_of(path) };
    let files: Vec<(PathBuf, Vec<u8>)> = match &root {
        Some(root) => {
            // Refused for an hour means by any means.
            if let Some(at) = app_folder::DoorState::load(root).waiting(now_ms()) {
                return Err(super::waiting_text(at));
            }
            app_folder::files(root)?.into_iter().map(|(name, bytes)| (app_folder::vault_path(root, &name), bytes)).collect()
        }
        None => vec![(path.to_owned(), store::read(path)?)],
    };
    let shares: BTreeMap<&str, Vec<&str>> = BTreeMap::from([("shares", shares.iter().map(|s| s.as_str()).collect())]);
    let args = Zeroizing::new(serde_json::to_string(&shares).map_err(|e| e.to_string())?);
    let mut service = Service::new(device);
    let mut why = "There is no vault there".to_owned();
    for (path, file) in files {
        match service.call("emergency.recover", Call { args: &args, blobs: &[&file], now_ms: now_ms(), ..Call::default() }) {
            Ok(reply) => {
                let opened: Value = reply_json(&reply)?;
                return Ok(Engine {
                    handle: opened["handle"].as_u64().ok_or("no handle came back")?,
                    service,
                    name: opened["name"].as_str().unwrap_or("Vault").to_owned(),
                    read_only: opened["read_only"].as_bool().unwrap_or(false),
                    known: if root.is_some() { None } else { store::stamp(&path) },
                    digest: root.is_some().then(|| *blake3::hash(&file).as_bytes()),
                    path,
                    root,
                    referenced: HashSet::new(),
                    doomed: Vec::new(),
                    shelf_open: false,
                    outer: None,
                });
            }
            Err(e) => why = err(e),
        }
    }
    Err(why)
}

/// Whether these shares open the vault: how many are needed when that is all that is wrong, and
/// nothing when they do.
pub fn check_shares(path: &Path, shares: &[Zeroizing<String>], device: u32) -> Result<Option<usize>, String> {
    match open_shared(path, shares, device) {
        Ok(engine) => {
            engine.lock();
            Ok(None)
        }
        // "3 shares are needed, and 1 were given"
        Err(e) => match e.split_once(" shares are needed").and_then(|(n, _)| n.parse().ok()) {
            Some(needed) => Ok(Some(needed)),
            None => Err(e),
        },
    }
}

/// Opens the vault with shares of its key and gives it a new master password, in the place of the
/// one that was lost. Its other ways in stay as they are.
pub fn recover(path: &Path, shares: &[Zeroizing<String>], password: &str, device: u32) -> Result<Engine, String> {
    let mut engine = open_shared(path, shares, device)?;
    engine.free_in_folder(password, false)?;
    engine.change("emergency.set_password", &json!({}), password.as_bytes())?;
    if let Some(root) = engine.app_folder() {
        let mut door = app_folder::DoorState::load(root);
        door.opened();
        door.save(root);
    }
    Ok(engine)
}

#[cfg(test)]
mod tests {
    use super::super::{Unlock, create, unlock};
    use super::*;

    fn opened(path: &Path, password: &str, key: Option<&[u8]>) -> Option<Box<Engine>> {
        match unlock(path, password.as_bytes(), key, 7).expect("tries") {
            Unlock::Opened(engine, _) => Some(engine),
            _ => None,
        }
    }

    fn proof(password: &str) -> Proof {
        Proof::new(password, None)
    }

    #[test]
    fn a_way_in_is_added_and_removed_but_never_the_one_that_was_typed() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("t.wmvault");
        let mut engine = create(&path, "Test", b"first", 1).expect("create");
        let master = engine.slots().expect("slots")[0].clone();
        assert!(engine.remove_slot(&proof("first"), &master).unwrap_err().contains("only way in"));
        assert_eq!(engine.prove(&proof("nope")).expect("tries"), Check::No);
        assert_eq!(engine.prove(&proof("first")).expect("tries"), Check::Yes);

        // A lockout password counts as a way in to the engine. It must not stand in for one here.
        engine.add_slot(&proof("first"), Way::Lock, "Lockout", "locks", None).expect("lock");
        assert_eq!(engine.prove(&proof("locks")).expect("tries"), Check::No, "it proves nothing");
        assert!(engine.remove_slot(&proof("first"), &master).unwrap_err().contains("one you just typed"));
        assert!(opened(&path, "first", None).is_some());

        engine.add_slot(&proof("first"), Way::Open, " Second ", "second", None).expect("second");
        assert!(engine.add_slot(&proof("first"), Way::Wipe, "", "second", None).unwrap_err().contains("already in use"));
        let names: Vec<String> = engine.slots().expect("slots").iter().map(Slot::name).collect();
        assert_eq!(names, ["Master password", "Lockout", "Second"]);
        engine.remove_slot(&proof("second"), &master).expect("removed");
        assert!(engine.remove_slot(&proof("second"), &master).unwrap_err().contains("changed since"));
        assert!(opened(&path, "first", None).is_none());
        assert!(opened(&path, "second", None).is_some());

        // The first in the list is now the lockout one, and a change must leave it be.
        assert!(engine.change_password(&proof("second"), "locks").unwrap_err().contains("already in use"));
        engine.change_password(&proof("second"), "third").expect("changed");
        assert!(opened(&path, "second", None).is_none());
        assert!(opened(&path, "third", None).is_some());
        assert_eq!(engine.slots().expect("slots").len(), 2);
        assert!(engine.add_slot(&proof("third"), Way::Open, "", "locks", None).unwrap_err().contains("already in use"));
    }

    #[test]
    fn a_key_file_is_needed_with_its_password_and_stays_through_a_change() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("t.wmvault");
        let mut engine = create(&path, "Test", b"first", 1).expect("create");
        let master = engine.slots().expect("slots")[0].clone();
        let key = b"the key file".as_slice();
        let first = proof("first");
        assert!(engine.add_slot(&first, Way::Open, "", "first", Some(key)).is_err(), "the password alone would still open it");
        assert!(engine.add_slot(&first, Way::Open, "", "with file", Some(b"")).unwrap_err().contains("empty"));
        engine.add_slot(&first, Way::Open, "Stick", "with file", Some(key)).expect("added");
        assert_eq!(engine.prove(&proof("with file")).expect("tries"), Check::NeedsKeyFile);
        let both = Proof::new("with file", Some(Zeroizing::new(key.to_vec())));
        assert_eq!(engine.prove(&both).expect("tries"), Check::Yes);
        assert_eq!(engine.prove(&Proof::new("with file", Some(Zeroizing::new(b"other".to_vec())))).expect("tries"), Check::No);
        engine.remove_slot(&both, &master).expect("removed");
        assert!(matches!(unlock(&path, b"with file", None, 7).expect("tries"), Unlock::NeedsKeyFile));
        assert!(opened(&path, "with file", Some(key)).is_some());

        engine.change_password(&both, "new one").expect("changed");
        assert!(matches!(unlock(&path, b"new one", None, 7).expect("tries"), Unlock::NeedsKeyFile), "the file is still needed");
        assert!(opened(&path, "new one", Some(key)).is_some());
        assert!(opened(&path, "with file", Some(key)).is_none());
        let slots = engine.slots().expect("slots");
        assert_eq!((slots.len(), slots[0].label.as_str()), (1, "Stick"));
    }

    #[test]
    #[cfg(unix)]
    fn a_change_that_cannot_be_written_is_taken_back() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("t.wmvault");
        let mut engine = create(&path, "Test", b"first", 1).expect("create");
        // A folder in the way of the file: root would write past a missing permission.
        let aside = dir.path().join("aside");
        std::fs::rename(&path, &aside).expect("aside");
        std::fs::create_dir(&path).expect("folder");
        assert!(engine.change_password(&proof("first"), "second").is_err());
        assert!(engine.add_slot(&proof("first"), Way::Open, "", "third", None).is_err());
        assert!(engine.emergency_kit(2, 3).is_err());
        std::fs::remove_dir(&path).expect("clear");
        std::fs::rename(&aside, &path).expect("back");
        engine.create("note", "Later", &serde_json::Map::new(), &[]).expect("note");
        assert!(opened(&path, "first", None).is_some());
        assert!(opened(&path, "second", None).is_none() && opened(&path, "third", None).is_none());
        assert_eq!(engine.slots().expect("slots").len(), 1);
    }

    #[test]
    fn a_new_key_leaves_one_way_in_and_no_copy_under_the_old_one() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("t.wmvault");
        let mut engine = create(&path, "Test", b"first", 1).expect("create");
        engine.create("note", "Kept", &serde_json::Map::new(), &[]).expect("note");
        engine.add_slot(&proof("first"), Way::Open, "", "second", None).expect("second");
        let old = std::fs::read(&path).expect("read");
        engine.rekey("new one").expect("rekey");
        for gone in ["first", "second"] {
            assert!(opened(&path, gone, None).is_none(), "{gone}");
        }
        assert_eq!(opened(&path, "new one", None).expect("opens").list("Kept", "").expect("list").len(), 1);
        let copy = dir.path().join("copy.wmvault");
        std::fs::copy(dir.path().join("t.wmvault.bak"), &copy).expect("copy");
        assert!(opened(&copy, "first", None).is_none() && opened(&copy, "new one", None).is_some(), "the copy beside it too");
        // The old file is of no use to the vault any more.
        std::fs::write(&copy, old).expect("write");
        assert!(engine.merge_file(&copy).is_err());
        engine.create("note", "After", &serde_json::Map::new(), &[]).expect("note");
        assert_eq!(opened(&path, "new one", None).expect("opens").list("", "").expect("list").len(), 2);
    }

    #[test]
    fn a_rekey_never_writes_over_what_came_meanwhile_or_keeps_a_key_it_could_not_write() {
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path().join("app");
        std::fs::create_dir_all(&root).expect("root");
        let none = serde_json::Map::new();
        for path in [dir.path().join("t.wmvault"), root] {
            let mut engine = create(&path, "Personal", b"first", 1).expect("create");
            let shelved = engine.create("note", "Shelved", &none, &[]).expect("note");
            engine.set_common(&shelved, json!({"hidden": true})).expect("hidden");
            engine.open_shelf(b"first").expect("shelf");

            // Another program writes the file while the key is being made.
            let found = engine.on_disk();
            opened(&path, "first", None).expect("opens").create("note", "Meanwhile", &none, &[]).expect("note");
            let theirs = engine.on_disk();
            let refused = engine.rekey_over("new one", found).unwrap_err();
            assert!(refused.contains("Nothing was changed") && refused.contains("another program"), "{refused}");
            assert_eq!(engine.on_disk(), theirs);
            assert_eq!(engine.list("hidden", "").expect("list").len(), 1, "the shelf stays as it was");

            // The file cannot be written.
            let name = engine.path().file_name().expect("name").to_string_lossy().into_owned();
            let through = engine.path().with_file_name(name + if engine.app_folder().is_some() { ".part" } else { ".tmp" });
            std::fs::create_dir(&through).expect("folder");
            assert!(engine.rekey("new one").unwrap_err().contains("Nothing was changed"));
            std::fs::remove_dir(&through).expect("clear");
            engine.create("note", "After", &none, &[]).expect("note");
            assert!(opened(&path, "new one", None).is_none());
            assert_eq!(opened(&path, "first", None).expect("opens").list("", "").expect("list").len(), 2);

            engine.rekey("new one").expect("rekey");
            assert!(opened(&path, "first", None).is_none());
            assert_eq!(opened(&path, "new one", None).expect("opens").list("", "").expect("list").len(), 2);
        }
    }

    #[test]
    fn a_new_key_in_the_apps_folder_replaces_its_decoy() {
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path();
        let mut engine = create(root, "Personal", b"first", 1).expect("create");
        let partner = |engine: &mut Engine| engine.view::<Value>("vault.chaff_name", &json!({})).expect("name")["name"].as_str().expect("text").to_owned();
        let old = partner(&mut engine);
        engine.rekey("new one").expect("rekey");
        let new = partner(&mut engine);
        let names = app_folder::names(root).expect("names");
        assert!(old != new && !names.contains(&old) && names.contains(&new), "{names:?}");
        assert_eq!(names.len(), 3, "as many files as before");
        let size = |name: &str| std::fs::metadata(app_folder::vault_path(root, name)).expect("file").len();
        assert_eq!(size(&new), std::fs::metadata(engine.path()).expect("file").len());
        assert!(opened(root, "first", None).is_none());
        assert!(opened(root, "new one", None).is_some());
    }

    #[test]
    fn duress_passwords_act_in_the_apps_folder_and_only_look_wrong_for_a_file() {
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path().join("app");
        std::fs::create_dir_all(&root).expect("root");
        let file = dir.path().join("t.wmvault");
        for path in [&root, &file] {
            let mut engine = create(path, "Personal", b"first", 1).expect("create");
            engine.add_slot(&proof("first"), Way::Lock, "", "locks", None).expect("lock");
            engine.add_slot(&proof("first"), Way::Wipe, "", "wipes", None).expect("wipe");
        }
        assert!(matches!(unlock(&file, b"wipes", None, 7).expect("tries"), Unlock::Wrong));
        assert!(matches!(unlock(&file, b"locks", None, 7).expect("tries"), Unlock::Wrong));
        assert!(opened(&file, "first", None).is_some(), "nothing happened to it");

        assert!(matches!(unlock(&root, b"locks", None, 7).expect("tries"), Unlock::Wrong));
        assert!(matches!(unlock(&root, b"first", None, 7).expect("tries"), Unlock::Waiting(_)));
        app_folder::DoorState::default().save(&root);
        assert!(opened(&root, "first", None).is_some());
        let before = app_folder::names(&root).expect("names");
        assert!(matches!(unlock(&root, b"wipes", None, 7).expect("tries"), Unlock::Wrong));
        let after = app_folder::names(&root).expect("names");
        assert_eq!(after.len(), before.len());
        assert!(after.iter().all(|name| !before.contains(name)), "none of the old files");
        // From here it is a locked vault that nothing opens, with the usual waits.
        for password in ["first", "wipes", "locks", "first"] {
            assert!(matches!(unlock(&root, password.as_bytes(), None, 7).expect("tries"), Unlock::Wrong), "{password}");
        }
        assert_eq!(app_folder::DoorState::load(&root).fails, 5, "the wipe password is the first of them");
        assert!(matches!(unlock(&root, b"first", None, 7).expect("tries"), Unlock::Wrong));
        assert!(matches!(unlock(&root, b"first", None, 7).expect("tries"), Unlock::Waiting(_)));

        // Its owner brings a backup back beside what the wipe left.
        crate::restore::install(&root, &std::fs::read(&file).expect("file")).expect("restores");
        app_folder::DoorState::default().save(&root);
        assert!(opened(&root, "first", None).is_some());
    }

    #[test]
    fn a_decoy_opens_with_its_own_password_and_no_two_share_one() {
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path().join("app");
        std::fs::create_dir_all(&root).expect("root");
        let mut engine = create(&root, "Personal", b"first", 1).expect("create");
        engine.create("note", "Real", &serde_json::Map::new(), &[]).expect("note");
        engine.add_slot(&proof("first"), Way::Lock, "", "locks", None).expect("lock");
        for taken in ["first", "locks"] {
            assert!(engine.make_decoy("Decoy", taken).unwrap_err().contains("in use"), "{taken}");
        }
        let before = app_folder::names(&root).expect("names").len();
        engine.make_decoy("Decoy", "decoy").expect("decoy");
        assert_eq!(app_folder::names(&root).expect("names").len(), before + 1);
        let times: HashSet<_> = app_folder::names(&root)
            .expect("names")
            .iter()
            .map(|n| std::fs::metadata(app_folder::vault_path(&root, n)).and_then(|m| m.modified()).expect("time"))
            .collect();
        assert_eq!(times.len(), 1, "nothing says which is new");
        let mut decoy = opened(&root, "decoy", None).expect("opens");
        assert_eq!(decoy.name, "Decoy");
        assert!(decoy.list("", "").expect("list").is_empty());
        assert_eq!(opened(&root, "first", None).expect("opens").list("", "").expect("list").len(), 1);
        // Neither may take the other's password, or one of them could never be opened again.
        assert!(engine.change_password(&proof("first"), "decoy").unwrap_err().contains("in use"));
        assert!(engine.rekey("decoy").unwrap_err().contains("in use"));
        assert!(engine.add_slot(&proof("first"), Way::Wipe, "", "decoy", None).unwrap_err().contains("in use"));

        let mut alone = create(&dir.path().join("t.wmvault"), "Alone", b"first", 1).expect("create");
        assert!(alone.make_decoy("Decoy", "decoy").unwrap_err().contains("Only the WM Pass app's vault"));
    }

    #[test]
    fn enough_shares_set_a_new_password_and_too_few_do_nothing() {
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path().join("app");
        std::fs::create_dir_all(&root).expect("root");
        for path in [dir.path().join("t.wmvault"), root] {
            let mut engine = create(&path, "Personal", b"first", 1).expect("create");
            engine.create("note", "Kept", &serde_json::Map::new(), &[]).expect("note");
            let shares = engine.emergency_kit(2, 3).expect("kit");
            assert_eq!((shares.len(), engine.kits()), (3, 1));
            let file = std::fs::read(engine.path()).expect("read");

            assert_eq!(check_shares(&path, &shares[..1], 5).expect("one"), Some(2));
            assert!(recover(&path, &shares[..1], "after", 5).is_err());
            let typo = Zeroizing::new(shares[1].replace('-', "").replacen('A', "B", 1).replacen('C', "D", 1));
            assert!(check_shares(&path, &[shares[0].clone(), typo], 5).is_err());
            assert_eq!(std::fs::read(engine.path()).expect("read"), file, "nothing was written");
            assert_eq!(check_shares(&path, &shares[1..], 5).expect("two"), None);

            if let Some(root) = engine.app_folder().map(Path::to_owned) {
                let mut door = app_folder::DoorState::load(&root);
                door.hard_lock(now_ms());
                door.save(&root);
                assert!(recover(&path, &shares[1..], "after", 5).unwrap_err().contains("Try again"));
                assert!(app_folder::DoorState::load(&root).waiting(now_ms()).is_some(), "and the wait goes on");
                app_folder::DoorState::default().save(&root);
            }
            let mut back = recover(&path, &shares[1..], "after", 5).expect("recovers");
            assert_eq!(back.list("Kept", "").expect("list").len(), 1);
            assert_eq!(back.path(), engine.path());
            assert!(opened(&path, "after", None).is_some());
            assert!(opened(&path, "first", None).is_none());
        }
    }

    #[test]
    fn a_recovery_leaves_the_kit_and_a_lockout_password_where_they_are() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("t.wmvault");
        let mut engine = create(&path, "Personal", b"first", 1).expect("create");
        engine.add_slot(&proof("first"), Way::Open, "Second", "second", None).expect("second");
        let master = engine.slots().expect("slots")[0].clone();
        engine.remove_slot(&proof("second"), &master).expect("removed");
        let shares = engine.emergency_kit(2, 2).expect("kit");
        engine.add_slot(&proof("second"), Way::Lock, "Lockout", "locks", None).expect("lock");
        assert_eq!(engine.slots().expect("slots")[0].label, KIT_LABEL);

        assert!(recover(&path, &shares, "locks", 5).unwrap_err().contains("already in use"));
        let mut back = recover(&path, &shares, "after", 5).expect("recovers");
        let names: Vec<String> = back.slots().expect("slots").iter().map(Slot::name).collect();
        assert_eq!(names, [KIT_LABEL, "Second", "Lockout", "Master password"]);
        assert!(opened(&path, "after", None).is_some() && opened(&path, "second", None).is_some());
        assert_eq!(check_shares(&path, &shares, 5).expect("tries"), None, "the shares still work");
        assert!(back.add_slot(&proof("after"), Way::Open, "", "locks", None).unwrap_err().contains("already in use"));

        // Lost again: now there is a master password to replace.
        let back = recover(&path, &shares, "later", 5).expect("recovers");
        assert!(opened(&path, "after", None).is_none() && opened(&path, "later", None).is_some());
        drop(back);
    }
}
