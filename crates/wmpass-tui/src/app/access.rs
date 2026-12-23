//! The screens that change what opens the vault, and the door's way in with recovery shares.
//!
//! Each change asks for the vault's password first, whatever is open already: someone who sits
//! down at an unlocked terminal must not be able to let themselves back in later.

use std::path::PathBuf;

use zeroize::Zeroizing;

use super::{Act, App, Level, Overlay, PickFor, PromptFor, Screen, Wiped};
use crate::door;
use crate::engine::{self, Check, Proof, Slot, Way};
use crate::input::Input;
use crate::store;

/// A secret the app holds between two steps, which `Debug` never prints.
#[derive(Clone)]
pub struct Unprinted<T>(T);

impl<T> std::fmt::Debug for Unprinted<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Unprinted(..)")
    }
}

type KeyFile = Unprinted<Zeroizing<Vec<u8>>>;
type Shares = Unprinted<Vec<Zeroizing<String>>>;

/// What was asked for, while its password is being typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Errand {
    Change,
    Rekey,
    Unlocks,
    Duress,
    Kit,
}

impl Errand {
    fn title(self) -> &'static str {
        match self {
            Self::Change => "Change the vault password",
            Self::Rekey => "Change the password and rekey",
            Self::Unlocks => "Unlock methods",
            Self::Duress => "Duress",
            Self::Kit => "Emergency kit",
        }
    }
}

/// What a new password is for.
#[derive(Debug, Clone)]
pub enum Goal {
    Change(Proof),
    Rekey,
    Add { proof: Proof, way: Way, label: String, key_file: Option<KeyFile> },
    Decoy(String),
    Recover { path: PathBuf, shares: Shares },
}

impl Goal {
    fn title(&self) -> &'static str {
        match self {
            Self::Change(_) => Errand::Change.title(),
            Self::Rekey => Errand::Rekey.title(),
            Self::Add { way: Way::Lock, .. } => "Lockout password",
            Self::Add { way: Way::Wipe, .. } => "Wipe password",
            Self::Add { key_file: Some(_), .. } => "Password for the key file",
            Self::Add { .. } => "Add a password",
            Self::Decoy(_) => "A decoy vault",
            Self::Recover { .. } => "Recovery shares",
        }
    }

    fn hint(&self) -> &'static str {
        match self {
            Self::Change(_) => "The new password. The vault key stays the same, so a backup made earlier still opens with the old one",
            Self::Rekey => "The new password. A few random words work well",
            Self::Add { way: Way::Lock, .. } => "The password that locks the vault for an hour",
            Self::Add { way: Way::Wipe, .. } => "The password that erases the vault. Not one you could type by mistake",
            Self::Add { key_file: Some(_), .. } => "This password and the file together will open the vault",
            Self::Add { .. } => "The password to add. It opens the same vault",
            Self::Decoy(_) => "The decoy's own password. A few random words work well",
            Self::Recover { .. } => "The shares fit. Now a new master password. A few random words work well",
        }
    }
}

/// A step that is answered by typing.
#[derive(Debug, Clone)]
pub enum Step {
    /// The vault's password now.
    Password(Errand),
    /// The key file that goes with it.
    KeyFile(Errand, Wiped),
    New(Goal),
    /// The new password again, to be sure of it.
    Again(Goal, Wiped),
    /// The key file to add.
    AddKeyFile(Proof),
    Label { proof: Proof, way: Way, key_file: Option<KeyFile> },
    DecoyName,
    KitPath { people: u8, needed: u8 },
    /// One more recovery share, at the door.
    Share { path: PathBuf, shares: Shares },
}

impl Step {
    /// Whether answering it works a password through the key derivation.
    pub fn is_slow(&self) -> bool {
        matches!(self, Self::Password(_) | Self::KeyFile(..) | Self::Again(..))
    }
}

/// A step that is answered yes or no.
#[derive(Debug, Clone)]
pub enum Go {
    Rekey,
    Duress(Proof, Way),
    Remove(Proof, Slot),
    Kit { people: u8, needed: u8, path: PathBuf },
}

impl Go {
    pub fn is_slow(&self) -> bool {
        matches!(self, Self::Remove(..))
    }
}

/// A step that is answered from a list.
#[derive(Debug, Clone)]
pub enum List {
    Unlocks(Proof, Vec<Slot>),
    Duress(Proof),
    People,
    Needed(u8),
}

const KIT_FILE: &str = "wm-pass-emergency-kit.txt";

/// What an emergency kit's file says, share by share.
fn kit_text(needed: u8, shares: &[Zeroizing<String>]) -> Zeroizing<String> {
    let mut text = Zeroizing::new(String::with_capacity(400 + shares.iter().map(|s| s.len() + 16).sum::<usize>()));
    text.push_str("WM Pass emergency kit\n\nGive each person one share. Any ");
    text.push_str(&needed.to_string());
    text.push_str(
        " of them, together with a copy of the vault file, can open it. They can do so at once: the waiting period is a promise between you, not something the software can enforce.\n\n",
    );
    for (n, share) in shares.iter().enumerate() {
        text.push_str("Share ");
        text.push_str(&(n + 1).to_string());
        text.push('\n');
        text.push_str(share);
        text.push_str("\n\n");
    }
    text
}

impl App {
    fn ask_step(&mut self, title: &str, hint: &str, secret: bool, step: Step) {
        self.prompt(title, hint, secret, PromptFor::Access(step));
    }

    fn ask_new(&mut self, goal: Goal) {
        self.ask_step(goal.title(), goal.hint(), true, Step::New(goal));
    }

    fn ask_list(&mut self, title: &str, items: Vec<(String, String)>, at: usize, list: List) {
        self.overlay = Some(Overlay::Pick { title: title.into(), items, at, then: PickFor::Access(list) });
    }

    /// Starts a change to what opens the vault, with its password.
    pub fn start_access(&mut self, errand: Errand) {
        let Screen::Vault(ui) = &self.screen else { return };
        if ui.engine.read_only {
            return self.say(Level::Info, "This vault is read-only");
        }
        self.ask_step(errand.title(), "First, the password it opens with now", true, Step::Password(errand));
    }

    /// Asks for recovery shares at the door, for the vault its box names.
    pub(super) fn start_recovery(&mut self) {
        let Screen::Door(door) = &mut self.screen else { return };
        let path = store::expand(door.path.text());
        if door.path.is_empty() || !path.exists() {
            door.error = Some("Say which vault first: a copy of its file is needed with the shares".to_owned());
            return;
        }
        door.wipe();
        door.error = None;
        self.ask_share(path, Unprinted(Vec::new()), None);
    }

    fn ask_share(&mut self, path: PathBuf, shares: Shares, needed: Option<usize>) {
        let n = shares.0.len() + 1;
        let hint = match needed {
            Some(needed) => format!("Share {n} of the {needed} that are needed"),
            None => "The first share from the emergency kit. It starts with WMPS1".to_owned(),
        };
        self.ask_step("Recovery shares", &hint, false, Step::Share { path, shares });
    }

    pub(super) fn access_answered(&mut self, step: Step, answer: &str) {
        match step {
            Step::Share { path, shares } => self.share_typed(path, shares, answer),
            Step::New(goal) => self.new_password(goal, answer),
            Step::Again(goal, first) => {
                if first.as_str() != answer {
                    return self.say(Level::Bad, "Those passwords do not match. Nothing was changed");
                }
                self.reach(goal, answer);
            }
            Step::Password(_) if answer.is_empty() => {}
            Step::Password(errand) => self.prove(errand, Proof::new(answer, None), answer),
            Step::KeyFile(errand, password) => match store::read(&store::expand(answer.trim())) {
                Ok(key) => self.prove(errand, Proof::new(password.as_str(), Some(Zeroizing::new(key))), password.as_str()),
                Err(e) => self.say(Level::Bad, e),
            },
            Step::AddKeyFile(proof) => match store::read(&store::expand(answer.trim())) {
                Ok(key) if key.is_empty() => self.say(Level::Bad, "That file is empty, so it would add nothing"),
                Ok(key) => self.ask_label(proof, Way::Open, Some(Unprinted(Zeroizing::new(key)))),
                Err(e) => self.say(Level::Bad, e),
            },
            Step::Label { proof, way, key_file } => self.ask_new(Goal::Add { proof, way, label: answer.trim().to_owned(), key_file }),
            Step::DecoyName => {
                let name = if answer.trim().is_empty() { "Personal" } else { answer.trim() };
                self.ask_new(Goal::Decoy(name.to_owned()));
            }
            Step::KitPath { people, needed } => {
                let path = store::expand(answer.trim());
                if path.as_os_str().is_empty() {
                    return;
                }
                if path.exists() {
                    return self.say(Level::Bad, format!("{} already exists", path.display()));
                }
                self.overlay = Some(Overlay::Confirm {
                    title: "Make the emergency kit?".into(),
                    body: format!(
                        "Your key is split into shares. Any {needed} of the {people} people can open your vault together, and fewer learn nothing. They can do it at once: any waiting period is a promise between you, not something software can enforce."
                    ),
                    act: Act::Access(Go::Kit { people, needed, path }),
                    danger: false,
                });
            }
        }
    }

    /// Goes on with what was asked for once the password is seen to open the vault.
    fn prove(&mut self, errand: Errand, proof: Proof, password: &str) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        match ui.engine.prove(&proof) {
            Ok(Check::Yes) => {}
            Ok(Check::No) => return self.say(Level::Bad, "That is not the vault's password"),
            Ok(Check::NeedsKeyFile) => {
                return self.ask_step(errand.title(), "Its key file too: the path to it", false, Step::KeyFile(errand, Wiped::new(password)));
            }
            Err(e) => return self.say(Level::Bad, e),
        }
        match errand {
            Errand::Change => self.ask_new(Goal::Change(proof)),
            Errand::Rekey => {
                self.overlay = Some(Overlay::Confirm {
                    title: "Give the vault a new key?".into(),
                    body: "The vault gets a new key and is encrypted again. Any other way in stops working until you add it back. On your other devices, open it again with the new password afterwards.".into(),
                    act: Act::Access(Go::Rekey),
                    danger: true,
                });
            }
            Errand::Unlocks => match ui.engine.slots() {
                Ok(slots) => {
                    let mut items: Vec<(String, String)> = slots.iter().map(|s| (s.index.to_string(), format!("Remove {}", s.name()))).collect();
                    // What takes nothing away comes first.
                    items.splice(0..0, [("+".to_owned(), "Add a password".to_owned()), ("+file".to_owned(), "Add a password with a key file".to_owned())]);
                    self.ask_list("Unlock methods", items, 0, List::Unlocks(proof, slots));
                }
                Err(e) => self.say(Level::Bad, e),
            },
            Errand::Duress => {
                let mut items = vec![
                    ("lock".to_owned(), "Add a password that locks the vault for an hour".to_owned()),
                    ("wipe".to_owned(), "Add a password that erases the vault".to_owned()),
                ];
                if ui.engine.app_folder().is_some() {
                    items.push(("decoy".to_owned(), "Make a decoy vault".to_owned()));
                }
                self.ask_list("Duress", items, 0, List::Duress(proof));
            }
            Errand::Kit => {
                let items = (2..=7).map(|n| (n.to_string(), format!("{n} people"))).collect();
                self.ask_list("How many people get a share?", items, 1, List::People);
            }
        }
    }

    pub(super) fn access_picked(&mut self, list: List, choice: &str) {
        match list {
            List::Unlocks(proof, _) if choice == "+" => self.ask_label(proof, Way::Open, None),
            List::Unlocks(proof, _) if choice == "+file" => self.ask_step(
                "Add a password with a key file",
                "The path to a file that never changes. Both the password and the file will be needed",
                false,
                Step::AddKeyFile(proof),
            ),
            List::Unlocks(proof, slots) => {
                if slots.len() < 2 {
                    return self.say(Level::Info, "It is the only way in, so it stays. Add another first");
                }
                let Some(slot) = slots.into_iter().find(|s| s.index.to_string() == choice) else { return };
                self.overlay = Some(Overlay::Confirm {
                    title: "Remove this way in?".into(),
                    body: format!("{} will stop working on this vault. The file keeps at least one other way in.", slot.name()),
                    act: Act::Access(Go::Remove(proof, slot)),
                    danger: true,
                });
            }
            List::Duress(_) if choice == "decoy" => self.confirm_decoy(),
            List::Duress(proof) => {
                let Screen::Vault(ui) = &self.screen else { return };
                let (way, title, does) = if choice == "wipe" {
                    (
                        Way::Wipe,
                        "Add a wipe password?",
                        "Entering this erases the vault on this device. Disks may keep traces, and backups and synced copies are not affected.",
                    )
                } else {
                    (Way::Lock, "Add a lockout password?", "Entering this refuses every attempt for an hour, the right password too.")
                };
                let body = if ui.engine.app_folder().is_some() {
                    format!("{does} It looks like a wrong password.")
                } else {
                    // Only the app's folder has a door to lock or a vault it may erase.
                    "This vault is a file of its own, and there the password only looks wrong when it is typed: nothing is locked or erased. It works in the WM Pass app's vault. Add it all the same?".to_owned()
                };
                self.overlay = Some(Overlay::Confirm { title: title.into(), body, act: Act::Access(Go::Duress(proof, way)), danger: way == Way::Wipe });
            }
            List::People => {
                let Ok(people) = choice.parse::<u8>() else { return };
                let items = (2..=people).map(|n| (n.to_string(), format!("Any {n} of the {people}"))).collect();
                self.ask_list("How many open it together?", items, 0, List::Needed(people));
            }
            List::Needed(people) => {
                let Ok(needed) = choice.parse::<u8>() else { return };
                self.overlay = Some(Overlay::Prompt {
                    title: "Emergency kit".into(),
                    hint: "Where to write it, to print. A new file, which anyone who can read it can use".into(),
                    input: Input::with(&format!("~/{KIT_FILE}")),
                    secret: false,
                    then: PromptFor::Access(Step::KitPath { people, needed }),
                });
            }
        }
    }

    fn confirm_decoy(&mut self) {
        self.ask_step(
            "A decoy vault",
            "A second vault, opened by its own password. The door looks the same either way and nothing in the file says it exists. This resists a quick look under pressure. It does not stand up to forensics, or to someone who has an older copy of your files. Its name, or Enter for Personal:",
            false,
            Step::DecoyName,
        );
    }

    fn ask_label(&mut self, proof: Proof, way: Way, key_file: Option<KeyFile>) {
        let hint = match way {
            Way::Open => "A name for it, to know it by in Unlock methods. It can stay empty",
            // The name is in the list of ways in, for whoever has the vault open.
            Way::Lock | Way::Wipe => "A name only you will see the meaning of. Unlock methods lists it to anyone who has the vault open",
        };
        let goal = Goal::Add { proof: proof.clone(), way, label: String::new(), key_file: key_file.clone() };
        self.ask_step(goal.title(), hint, false, Step::Label { proof, way, key_file });
    }

    pub(super) fn access_confirmed(&mut self, go: Go) {
        let Screen::Vault(ui) = &mut self.screen else { return };
        match go {
            Go::Rekey => self.ask_new(Goal::Rekey),
            Go::Duress(proof, way) => self.ask_label(proof, way, None),
            Go::Remove(proof, slot) => match ui.engine.remove_slot(&proof, &slot) {
                Ok(()) => self.say(Level::Good, format!("{} no longer works on this vault. A copy made earlier still takes it", slot.name())),
                Err(e) => self.say(Level::Bad, e),
            },
            Go::Kit { people, needed, path } => match ui.engine.emergency_kit(needed, people) {
                Ok(shares) => {
                    let text = kit_text(needed, &shares);
                    match store::write_new(&path, text.as_bytes()) {
                        Ok(()) => self.notice(
                            "Emergency kit",
                            &format!("{} is written. Print it, and delete the file once each person has their share.", path.display()),
                        ),
                        // The shares open the vault already, and are nowhere else.
                        Err(e) => {
                            let body = Zeroizing::new(format!("The file could not be written: {e}. Copy the shares from here, or remove Emergency access under Unlock methods.\n\n{}", text.as_str()));
                            self.notice("Emergency kit", &body);
                        }
                    }
                }
                Err(e) => self.say(Level::Bad, e),
            },
        }
    }

    fn new_password(&mut self, goal: Goal, answer: &str) {
        // One that opens nothing has nothing to protect, and may be as short as is remembered.
        let duress = matches!(goal, Goal::Add { way: Way::Lock | Way::Wipe, .. });
        let refused = if answer.is_empty() {
            Some("Type a password, or Esc to stop".to_owned())
        } else if duress {
            None
        } else {
            door::too_weak(answer)
        };
        if let Some(why) = refused {
            self.say(Level::Bad, why);
            return self.ask_new(goal);
        }
        self.ask_step(goal.title(), "The same password again", true, Step::Again(goal, Wiped::new(answer)));
    }

    /// Does what the new password was for.
    fn reach(&mut self, goal: Goal, password: &str) {
        let goal = match goal {
            Goal::Recover { path, shares } => return self.recovered(&path, &shares.0, password),
            goal => goal,
        };
        let Screen::Vault(ui) = &mut self.screen else { return };
        let done = match goal {
            Goal::Change(proof) => ui.engine.change_password(&proof, password).map(|()| {
                let mut text = "Password changed. Your other devices take the new one with the next sync".to_owned();
                if ui.engine.kits() > 0 {
                    text.push_str(". The emergency kit still works");
                }
                text
            }),
            Goal::Rekey => ui
                .engine
                .rekey(password)
                .map(|()| "New password and key. Lock and open it again wherever else it is open".to_owned()),
            Goal::Add { proof, way, label, key_file } => {
                ui.engine.add_slot(&proof, way, &label, password, key_file.as_ref().map(|k| k.0.as_slice())).map(|()| match (way, key_file) {
                    // Added beside the password, not to it.
                    (Way::Open, Some(_)) => "Added. The earlier passwords still open it without the file".to_owned(),
                    (Way::Open, None) => "Added. It opens the same vault".to_owned(),
                    (Way::Lock, _) => "Lockout password added".to_owned(),
                    (Way::Wipe, _) => "Wipe password added".to_owned(),
                })
            }
            Goal::Decoy(name) => ui.engine.make_decoy(&name, password).map(|()| "The decoy vault is ready. Lock this one to open it".to_owned()),
            Goal::Recover { .. } => return,
        };
        match done {
            Ok(text) => self.say(Level::Good, text),
            Err(e) => self.say(Level::Bad, e),
        }
    }

    fn share_typed(&mut self, path: PathBuf, mut shares: Shares, answer: &str) {
        let share = answer.trim();
        if share.is_empty() {
            return;
        }
        let plain = |text: &str| Zeroizing::new(text.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_uppercase());
        if shares.0.iter().any(|s| plain(s) == plain(share)) {
            self.say(Level::Info, "That share is in already. Another person's is needed");
            let needed = engine::check_shares(&path, &shares.0, self.prefs.device).ok().flatten();
            return self.ask_share(path, shares, needed);
        }
        let before = shares.clone();
        shares.0.push(Zeroizing::new(share.to_owned()));
        match engine::check_shares(&path, &shares.0, self.prefs.device) {
            Ok(None) => self.ask_new(Goal::Recover { path, shares }),
            Ok(needed) => self.ask_share(path, shares, needed),
            Err(e) => {
                // The ones before it were taken, so only this one is asked for again.
                let again = e.contains("typed correctly");
                self.say(Level::Bad, e);
                if again {
                    let needed = if before.0.is_empty() { None } else { engine::check_shares(&path, &before.0, self.prefs.device).ok().flatten() };
                    self.ask_share(path, before, needed);
                }
            }
        }
    }

    fn recovered(&mut self, path: &std::path::Path, shares: &[Zeroizing<String>], password: &str) {
        match engine::recover(path, shares, password, self.prefs.device) {
            Ok(mut engine) => {
                let shares = if engine.kits() > 0 { ". The shares still work: Unlock methods can remove them" } else { "" };
                self.enter(Box::new(engine), None, path);
                self.say(Level::Good, format!("Open again, with the new password{shares}"));
            }
            Err(e) => self.say(Level::Bad, e),
        }
    }
}
