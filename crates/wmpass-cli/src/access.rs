//! What opens a vault: its passwords and key files, a new key for it, the passwords that lock or
//! wipe instead, and the shares for emergency access.
//!
//! The engine keeps the last way in, but counts one that only locks or wipes as a way in too. So
//! nothing is taken away here unless the password just typed still opens what is left. A change
//! is made in memory, tried on the bytes that would be written, and only then written.

use std::io::{BufRead, IsTerminal};
use std::path::{Path, PathBuf};

use wmpass_core::format::{FactorKind, FactorOutput, KdfConfig, SlotAction, key_file_factor};
use wmpass_core::vault::{OpenOutcome, Vault, open_set};
use wmpass_core::{Error, Secret, emergency};

use crate::ask;
use crate::file::{Opened, open_shared, open_to_change, read_file, write_new};
use crate::{device, kdf_params, now_ms};

/// The name the engine gives an emergency kit's way in.
const KIT_LABEL: &str = "Emergency access";

/// Whether a password opens the vault in `bytes`.
fn opens(bytes: &[u8], password: &Secret, factors: &[FactorOutput]) -> Result<(), String> {
    match open_set(&[bytes], password.expose().as_bytes(), factors, device()) {
        Ok(OpenOutcome::Opened { .. }) => Ok(()),
        _ => Err("the vault would not open with that password, so nothing was written".to_owned()),
    }
}

/// The slots in use, by position.
fn used(vault: &Vault) -> Vec<usize> {
    let slots = vault.doc.slots.iter().enumerate();
    slots.filter(|(_, slot)| slot.used).map(|(index, _)| index).collect()
}

/// The slot the password just typed uses: the one it stops opening the vault without.
fn slot_typed(opened: &mut Opened) -> Result<usize, String> {
    let slots = used(&opened.vault);
    if let [only] = slots.as_slice() {
        return Ok(*only);
    }
    let gone = || "that password no longer opens the vault".to_owned();
    let bytes = opened.vault.save().map_err(|e| e.to_string())?;
    let typed = opened.typed.expose().as_bytes();
    let tried = open_set(&[&bytes], typed, &opened.factors, device()).map_err(|e| e.to_string())?;
    let OpenOutcome::Opened { vault: mut copy, .. } = tried else { return Err(gone()) };
    for index in slots {
        // The last one left cannot be removed, and is then the one.
        let last = copy.remove_slot(index, now_ms()).is_err();
        if last || !copy.verify_password(typed, &opened.factors).map_err(|e| e.to_string())? {
            return Ok(index);
        }
    }
    Err(gone())
}

/// Refuses a password that already does something with this vault on its own.
fn free_here(vault: &mut Vault, password: &Secret) -> Result<(), String> {
    let now = now_ms();
    match vault.add_slot(password.expose().as_bytes(), "", SlotAction::Open, None, now) {
        Ok(index) => vault.remove_slot(index, now).map_err(|e| e.to_string()),
        // Whether it is in use is looked at first.
        Err(Error::NoFreeSlot) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

/// Refuses a password that already does something with another vault in the app's folder: only
/// one of the two would ever answer to it.
#[cfg(feature = "tui")]
fn free_in_folder(opened: &Opened, password: &Secret) -> Result<(), String> {
    use wmpass_tui::app_folder;
    let Some(root) = &opened.root else { return Ok(()) };
    let files = app_folder::files(root)?;
    let others = files.iter().filter(|(name, _)| app_folder::vault_path(root, name) != opened.path);
    let others: Vec<&[u8]> = others.map(|(_, bytes)| bytes.as_slice()).collect();
    match open_set(&others, password.expose().as_bytes(), &[], device()).map_err(|e| e.to_string())? {
        OpenOutcome::NoMatch => Ok(()),
        _ => Err("that password is in use already; choose another".to_owned()),
    }
}

#[cfg(not(feature = "tui"))]
fn free_in_folder(_opened: &Opened, _password: &Secret) -> Result<(), String> {
    Ok(())
}

/// Puts a new password in the place of the one in `index`, with the same name and, if it had
/// one, the same key file.
fn replace(vault: &mut Vault, index: usize, label: &str, password: &Secret, key: Option<&FactorOutput>) -> Result<(), String> {
    let now = now_ms();
    let secret = password.expose().as_bytes();
    let factor = key.map(|output| (&FactorKind::KeyFile, output));
    let taken = vault.doc.slots.get(index).is_some_and(|slot| slot.used);
    let add = |vault: &mut Vault| {
        if key.is_some() {
            free_here(vault, password)?;
        }
        vault.add_slot(secret, label, SlotAction::Open, factor, now).map(drop).map_err(|e| e.to_string())
    };
    let remove = |vault: &mut Vault| vault.remove_slot(index, now).map_err(|e| e.to_string());
    match (taken, used(vault).len() > 1) {
        (false, _) => add(vault),
        // Taken out first, so that its own old password does not count as being in use.
        (true, true) => {
            remove(vault)?;
            add(vault)
        }
        // The only way in cannot be taken out, and nothing else can be in use.
        (true, false) if key.is_none() => vault.change_password(index, secret, now).map_err(|e| e.to_string()),
        (true, false) => {
            vault.add_slot(secret, label, SlotAction::Open, factor, now).map_err(|e| e.to_string())?;
            remove(vault)
        }
    }
}

/// Changes the password that was just typed.
pub fn change_password(vault: &Path, weak: bool) -> Result<(), String> {
    let mut opened = open_to_change(vault)?;
    let new = ask::new_vault_password("New vault password: ", weak)?;
    if new == opened.typed {
        return Err("that is the password it has now; give another, in WMPASS_NEW_PASSWORD for a script".to_owned());
    }
    free_in_folder(&opened, &new)?;
    opened.pull()?;
    let index = slot_typed(&mut opened)?;
    // A key file named for the vault may not be what this password needs.
    let alone = opened.vault.verify_password(opened.typed.expose().as_bytes(), &[]).map_err(|e| e.to_string())?;
    let key = if alone { None } else { opened.factors.first().cloned() };
    let label = opened.vault.doc.slots.get(index).map(|slot| slot.label.clone()).unwrap_or_default();
    replace(&mut opened.vault, index, &label, &new, key.as_ref())?;
    let factors: Vec<FactorOutput> = key.into_iter().collect();
    opened.save_if(|bytes| opens(bytes, &new, &factors))?;
    println!("Changed. Copies made before this still open with the old password.");
    if !factors.is_empty() {
        println!("The key file is still needed with it.");
    }
    Ok(())
}

/// Gives the vault a new key and a new password, and no other way in.
pub fn rekey(vault: &Path, weak: bool) -> Result<(), String> {
    let mut opened = open_to_change(vault)?;
    let new = ask::new_vault_password("New vault password: ", weak)?;
    free_in_folder(&opened, &new)?;
    // What others wrote comes in now: under the new key their file can no longer be read. This
    // also takes out what is past its time.
    opened.save()?;
    let gone = used(&opened.vault).len().saturating_sub(1);
    let partner = opened.vault.chaff_file_name().map_err(|e| e.to_string())?;
    let config = KdfConfig::new(kdf_params()).map_err(|e| e.to_string())?;
    opened.vault.rekey(new.expose().as_bytes(), &config, now_ms()).map_err(|e| e.to_string())?;
    opened.write_if(|bytes| opens(bytes, &new, &[]))?;
    opened.drop_old_key(&partner)?;
    println!("The vault has a new key and opens with the new password alone.");
    if gone > 0 {
        println!("Its other ways in are gone ({gone}). Add them again with `wmpass slots add`, `duress` or `shares`.");
    }
    println!("Lock it and open it again wherever else it is open.");
    Ok(())
}

/// A slot's name, or its place for one without. Places are counted from one.
fn slot_name(label: &str, index: usize) -> String {
    if label.trim().is_empty() { format!("Password {}", index + 1) } else { label.to_owned() }
}

pub fn list_slots(vault: &Path) -> Result<(), String> {
    let opened = crate::file::open(vault)?;
    for index in used(&opened.vault) {
        println!("{}  {}", index + 1, slot_name(&opened.vault.doc.slots[index].label, index));
    }
    Ok(())
}

/// Adds a password, or a password that needs a key file with it.
pub fn add_slot(vault: &Path, label: &str, key_file: Option<&Path>, weak: bool) -> Result<(), String> {
    let mut opened = open_to_change(vault)?;
    let key = key_file.map(read_file).transpose()?;
    if key.as_ref().is_some_and(Vec::is_empty) {
        return Err("that key file is empty, so it would add nothing".to_owned());
    }
    let key = key.map(|contents| key_file_factor(&contents));
    let new = ask::new_vault_password("New password: ", weak)?;
    free_in_folder(&opened, &new)?;
    opened.pull()?;
    if key.is_some() {
        // The engine does not look here for one with a file, which would then not be needed.
        free_here(&mut opened.vault, &new)?;
    }
    let factor = key.as_ref().map(|output| (&FactorKind::KeyFile, output));
    opened
        .vault
        .add_slot(new.expose().as_bytes(), label.trim(), SlotAction::Open, factor, now_ms())
        .map_err(|e| e.to_string())?;
    let factors: Vec<FactorOutput> = key.into_iter().collect();
    opened.save_if(|bytes| opens(bytes, &new, &factors))?;
    println!("Added.");
    Ok(())
}

/// Takes a way in away, so long as the password just typed still opens the vault without it.
pub fn remove_slot(vault: &Path, number: usize) -> Result<(), String> {
    let mut opened = open_to_change(vault)?;
    let slots = used(&opened.vault);
    let index = number
        .checked_sub(1)
        .filter(|index| slots.contains(index))
        .ok_or_else(|| format!("there is no {number} in `wmpass slots list`"))?;
    if slots.len() < 2 {
        return Err("it is the only way in, so it stays".to_owned());
    }
    let name = slot_name(&opened.vault.doc.slots[index].label, index);
    opened.vault.remove_slot(index, now_ms()).map_err(|e| e.to_string())?;
    let typed = opened.typed.clone();
    let factors = opened.factors.clone();
    if !opened.vault.verify_password(typed.expose().as_bytes(), &factors).map_err(|e| e.to_string())? {
        return Err("it is the one you just typed, so it stays; open the vault with another to remove it".to_owned());
    }
    opened.save_if(|bytes| opens(bytes, &typed, &factors))?;
    println!("Removed {name}. Copies made before this still open with it.");
    Ok(())
}

/// Adds a password that locks or wipes instead of opening.
pub fn add_duress(vault: &Path, action: SlotAction) -> Result<(), String> {
    let mut opened = open_to_change(vault)?;
    let secret = ask::new_duress_password("Duress password: ")?;
    free_in_folder(&opened, &secret)?;
    opened
        .vault
        .add_slot(secret.expose().as_bytes(), "Duress", action, None, now_ms())
        .map_err(|e| e.to_string())?;
    opened.save()?;
    println!("Added.");
    #[cfg(feature = "tui")]
    if opened.root.is_none() {
        eprintln!("It acts in the WM Pass app's own vault. For a file on its own it only looks like a wrong password.");
    }
    Ok(())
}

pub fn make_shares(vault: &Path, threshold: u8, total: u8) -> Result<(), String> {
    let mut opened = open_to_change(vault)?;
    let shares = emergency::create_shares(&mut opened.vault, threshold, total, now_ms())
        .map_err(|e| e.to_string())?;
    opened.save()?;
    println!("Any {threshold} of these {total} shares open this vault. Give each person one.");
    println!("The waiting period is advice only: people holding enough shares can act at once.");
    for share in shares {
        println!("{}: {}", share.number, share.text);
    }
    Ok(())
}

/// The shares, asked for one at a time, or one to a line of standard input.
fn ask_shares() -> Result<Vec<Secret>, String> {
    let mut shares = Vec::new();
    if std::io::stdin().is_terminal() {
        loop {
            let prompt = format!("Share {} (Enter when there are no more): ", shares.len() + 1);
            match ask::line(&prompt)? {
                Some(share) if !share.expose().trim().is_empty() => shares.push(share),
                _ => return Ok(shares),
            }
        }
    }
    for line in std::io::stdin().lock().lines() {
        let line = Secret::from(line.map_err(|e| e.to_string())?);
        if !line.expose().trim().is_empty() {
            shares.push(line);
        }
    }
    Ok(shares)
}

/// Opens a vault with shares of its key.
pub fn open_with(vault: &Path, given: Vec<String>) -> Result<Opened, String> {
    let given: Vec<Secret> = if given.is_empty() { ask_shares()? } else { given.into_iter().map(Secret::from).collect() };
    if given.is_empty() {
        return Err("no shares were given".to_owned());
    }
    let shares: Vec<&str> = given.iter().map(Secret::expose).collect();
    open_shared(vault, &shares)
}

/// Gives a vault opened with shares a new master password, in its own file or in a new one at
/// `out`. Its other ways in stay as they are.
pub fn recover(mut opened: Opened, out: Option<PathBuf>, weak: bool) -> Result<(), String> {
    if let Some(out) = out.as_ref().filter(|out| out.exists()) {
        return Err(format!("{} already exists", out.display()));
    }
    let new = ask::new_vault_password("New vault password: ", weak)?;
    // A new file stands on its own; what it shares a folder with is no matter there.
    if out.is_none() {
        free_in_folder(&opened, &new)?;
        opened.pull()?;
    }
    // The first place is the master password's, in every app.
    replace(&mut opened.vault, 0, "Master password", &new, None)?;
    let Some(out) = out else {
        opened.save_if(|bytes| opens(bytes, &new, &[]))?;
        #[cfg(feature = "tui")]
        if let Some(root) = &opened.root {
            let mut door = wmpass_tui::app_folder::DoorState::load(root);
            door.opened();
            door.save(root);
        }
        println!("{} now opens with the new password.", opened.vault.doc.name);
        if opened.vault.doc.slots.iter().any(|slot| slot.used && slot.label == KIT_LABEL) {
            println!("The shares go on working too, until \"{KIT_LABEL}\" is removed with `wmpass slots remove`.");
        }
        return Ok(());
    };
    let bytes = opened.vault.save().map_err(|e| e.to_string())?;
    opens(&bytes, &new, &[])?;
    write_new(&out, &bytes)?;
    println!("Wrote {}, which opens with the new password. The original is as it was.", out.display());
    if !opened.vault.referenced_blobs().is_empty() {
        println!("Its attached files stay in {}.", crate::file::blob_dir(&opened.path).display());
    }
    Ok(())
}
