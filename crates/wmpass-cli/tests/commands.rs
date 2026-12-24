//! The subcommands one by one, against real files. Vaults are made here with the cheapest key
//! settings a file may have, so that opening one many times stays quick.
#![allow(missing_docs, clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use assert_cmd::Command;
use wmpass_core::Secret;
use wmpass_core::clock::Hlc;
use wmpass_core::crypto::KdfParams;
use wmpass_core::format::KdfConfig;
use wmpass_core::model::{Attachment, Kind, Lww, SiteMatcher};
use wmpass_core::otp::OtpConfig;
use wmpass_core::vault::{OpenOutcome, Vault, login_entry, open_set};

const GOOD: &str = "correct-horse-battery-staple-9";
const BETTER: &str = "violet-anchor-mosaic-puddle-4";

struct Place {
    dir: tempfile::TempDir,
    vault: PathBuf,
}

fn now() -> u64 {
    u64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis()).unwrap()
}

fn cheap() -> KdfConfig {
    KdfConfig::new(KdfParams::for_memory(1.0)).unwrap()
}

impl Place {
    /// A vault file with the password `GOOD`, after `fill`.
    fn new(fill: impl FnOnce(&mut Vault)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path().join("v.wmvault");
        std::fs::write(&vault, sealed(fill)).unwrap();
        Self { dir, vault }
    }

    /// The same in a folder kept as the desktop app keeps its own.
    fn app(fill: impl FnOnce(&mut Vault)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        std::fs::create_dir_all(root.join("vaults")).unwrap();
        std::fs::write(root.join("vaults").join("0a0a"), sealed(fill)).unwrap();
        Self { dir, vault: root }
    }

    fn with(&self, password: &str, args: &[&str]) -> Command {
        let mut command = Command::cargo_bin("wmpass").unwrap();
        command
            .env("WMPASS_PASSWORD", password)
            .env("WMPASS_STATE_DIR", self.dir.path().join("state"))
            .env_remove("WMPASS_KEY_FILE")
            .env_remove("WMPASS_NEW_PASSWORD")
            .args(args);
        command
    }

    /// A subcommand on the vault, whose path goes after `words` of the command.
    fn cmd(&self, command: &str, args: &[&str]) -> Command {
        let mut all: Vec<&str> = command.split(' ').collect();
        all.push(self.vault.to_str().unwrap());
        all.extend(args);
        self.with(GOOD, &all)
    }

    fn ok(&self, command: &str, args: &[&str]) -> String {
        said(&mut self.cmd(command, args))
    }

    fn fails(&self, command: &str, args: &[&str]) -> String {
        failed(&mut self.cmd(command, args))
    }

    fn opened(&self) -> Vault {
        opened(&self.vault, GOOD).unwrap()
    }
}

fn sealed(fill: impl FnOnce(&mut Vault)) -> Vec<u8> {
    let mut vault = Vault::create("Test", GOOD.as_bytes(), &cheap(), 1, now()).unwrap();
    fill(&mut vault);
    vault.save().unwrap()
}

fn opened(path: &Path, password: &str) -> Option<Vault> {
    match open_set(&[&std::fs::read(path).unwrap()], password.as_bytes(), &[], 9).unwrap() {
        OpenOutcome::Opened { vault, .. } => Some(*vault),
        _ => None,
    }
}

fn said(command: &mut Command) -> String {
    let output = command.output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}

fn failed(command: &mut Command) -> String {
    let output = command.output().unwrap();
    assert!(!output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
    String::from_utf8(output.stderr).unwrap()
}

fn login(vault: &mut Vault, title: &str, password: &str) -> String {
    let at = vault.tick(now());
    vault.add(login_entry(title, "me", password, at), now()).unwrap()
}

/// Every file under a folder, with what is in it.
fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        if entry.path().is_dir() {
            out.extend(files(&entry.path()));
        } else {
            out.push((entry.path(), std::fs::read(entry.path()).unwrap()));
        }
    }
    out.sort();
    out
}

#[test]
fn a_counter_based_code_is_used_up_once_it_is_printed() {
    let place = Place::new(|vault| {
        let id = login(vault, "Bank", "x");
        let config = OtpConfig::from_uri("otpauth://hotp/x?secret=JBSWY3DPEHPK3PXP&counter=0").unwrap();
        vault.edit(&id, now(), |entry, at| entry.login_mut().unwrap().otp = Lww::new(Some(config), at)).unwrap();
    });
    let config = place.opened().doc.entries.values().next().unwrap().otp().unwrap().clone();
    let first = place.ok("otp", &["Bank"]);
    assert_eq!(first.trim(), config.code(0).unwrap().expose());
    let second = place.ok("otp", &["Bank"]);
    assert_ne!(first, second);
    let mut after = config;
    after.advance();
    assert_eq!(second.trim(), after.code(0).unwrap().expose());
    after.advance();
    let held = place.opened();
    assert_eq!(held.doc.entries.values().next().unwrap().otp().unwrap(), &after, "the file has moved on too");
}

#[test]
fn a_newer_vault_is_read_but_never_written() {
    let place = Place::new(|vault| {
        let id = login(vault, "One", "x");
        let config = OtpConfig::from_uri("otpauth://hotp/x?secret=JBSWY3DPEHPK3PXP&counter=0").unwrap();
        vault.edit(&id, now(), |entry, at| entry.login_mut().unwrap().otp = Lww::new(Some(config), at)).unwrap();
        vault.doc.minor = wmpass_core::vault::DOC_MINOR + 1;
    });
    let before = files(place.dir.path());
    assert!(place.ok("ls", &[]).contains("One"));
    for (command, args) in [("add", ["Two"]), ("rm", ["One"]), ("rename", ["Other"])] {
        assert!(place.fails(command, &args).contains("newer version"), "{command}");
    }
    assert!(place.fails("otp", &["One"]).contains("read-only"), "the same code would come out twice");
    std::fs::remove_dir_all(place.dir.path().join("state")).unwrap();
    assert_eq!(files(place.dir.path()), before);
}

#[test]
fn recover_sets_a_new_password() {
    let place = Place::new(|vault| {
        login(vault, "Mail", "x");
    });
    let shares = place.ok("shares", &["--threshold", "2", "--total", "3"]);
    let shares: Vec<&str> = shares.lines().filter_map(|l| l.split_once(": ").map(|(_, s)| s)).filter(|s| s.starts_with("WMPS1-")).collect();
    let before = std::fs::read(&place.vault).unwrap();

    let out = place.dir.path().join("out.wmvault");
    let args = [shares[0], shares[1], "--out", out.to_str().unwrap()];
    said(place.cmd("recover", &args).env("WMPASS_NEW_PASSWORD", BETTER));
    assert_eq!(std::fs::read(&place.vault).unwrap(), before, "the original is left alone");
    assert!(opened(&out, BETTER).is_some() && opened(&out, GOOD).is_none());
    assert!(failed(place.cmd("recover", &args).env("WMPASS_NEW_PASSWORD", BETTER)).contains("already exists"));

    assert!(failed(place.cmd("recover", &shares[..1]).env("WMPASS_NEW_PASSWORD", BETTER)).contains("2 shares are needed"));
    assert!(failed(place.cmd("recover", &shares[..2]).env("WMPASS_NEW_PASSWORD", "pw")).contains("--weak"));
    assert_eq!(std::fs::read(&place.vault).unwrap(), before);

    // Shares can come in on standard input, which leaves nothing in the shell's history.
    let typed = format!("{}\n\n{}\n", shares[1], shares[2]);
    let done = said(place.cmd("recover", &[]).env("WMPASS_NEW_PASSWORD", BETTER).write_stdin(typed));
    assert!(done.contains("now opens with the new password") && done.contains("The shares go on working"), "{done}");
    assert!(opened(&place.vault, GOOD).is_none());
    assert_eq!(opened(&place.vault, BETTER).unwrap().doc.entries.len(), 1);
}

#[test]
fn recovering_leaves_the_kit_and_a_duress_password_alone() {
    let place = Place::new(|_| {});
    let v = place.vault.to_str().unwrap();
    // The first place is freed, and the kit takes it.
    said(place.cmd("slots add", &["--label", "Second"]).env("WMPASS_NEW_PASSWORD", BETTER));
    said(&mut place.with(BETTER, &["slots", "remove", v, "1"]));
    let shares = said(&mut place.with(BETTER, &["shares", v, "--threshold", "2", "--total", "2"]));
    let shares: Vec<&str> = shares.lines().filter_map(|l| l.split_once(": ").map(|(_, s)| s)).filter(|s| s.starts_with("WMPS1-")).collect();
    let trap = "marble-canyon-whisper-orbit-7";
    said(place.with(BETTER, &["duress", v, "lock"]).env("WMPASS_NEW_PASSWORD", trap));

    assert!(failed(place.cmd("recover", &shares).env("WMPASS_NEW_PASSWORD", trap)).contains("already in use"));
    said(place.cmd("recover", &shares).env("WMPASS_NEW_PASSWORD", GOOD));
    assert_eq!(place.ok("slots list", &[]), "1  Emergency access\n2  Second\n3  Duress\n4  Master password\n");
    assert!(opened(&place.vault, BETTER).is_some() && opened(&place.vault, trap).is_none());
    let newest = "copper-lantern-drift-saddle-2";
    said(place.cmd("recover", &shares).env("WMPASS_NEW_PASSWORD", newest));
    assert!(opened(&place.vault, newest).is_some() && opened(&place.vault, GOOD).is_none());
}

#[test]
fn a_folder_named_vaults_does_not_make_what_is_beside_it_the_apps() {
    let place = Place::app(|vault| {
        login(vault, "Mail", "x");
    });
    let root = place.vault.clone();
    let mine = root.join("vaults/personal");
    std::fs::rename(root.join("vaults/0a0a"), &mine).unwrap();
    std::fs::create_dir_all(root.join("accounts")).unwrap();
    std::fs::write(root.join("accounts/2024.csv"), b"mine").unwrap();
    let v = mine.to_str().unwrap();
    let said_so = place.with(GOOD, &["duress", v, "wipe"]).env("WMPASS_NEW_PASSWORD", "wipes").output().unwrap();
    assert!(said_so.status.success() && String::from_utf8_lossy(&said_so.stderr).contains("only looks like a wrong password"));
    let before = files(&root);
    assert_eq!(failed(&mut place.with("wipes", &["ls", v])), "wrong password\n");
    assert_eq!(files(&root), before);

    // One the app would have named is wiped, and still nothing beside it.
    std::fs::rename(&mine, root.join("vaults/0a0a")).unwrap();
    assert_eq!(place.with("wipes", &["ls", root.to_str().unwrap()]).output().unwrap().status.code(), Some(1));
    assert!(!root.join("vaults/0a0a").exists());
    assert_eq!(std::fs::read(root.join("accounts/2024.csv")).unwrap(), b"mine");
}

const WITH_FILE: &str = r#"<?xml version="1.0" encoding="utf-8" standalone="yes"?>
<KeePassFile>
  <Meta><Binaries><Binary ID="0">a2V5IGRhdGE=</Binary></Binaries></Meta>
  <Root><Group><UUID>cm9vdHJvb3Ryb290cm9vdA==</UUID><Name>Root</Name>
    <Entry>
      <String><Key>Title</Key><Value>Mail</Value></String>
      <String><Key>UserName</Key><Value>me</Value></String>
      <String><Key>Password</Key><Value>hunter2-secret</Value></String>
      <Binary><Key>key.txt</Key><Value Ref="0" /></Binary>
    </Entry>
  </Group></Root>
</KeePassFile>"#;

fn attachment(vault: &Vault) -> Attachment {
    vault.doc.entries.values().find_map(|entry| entry.common.attachments.v.first()).unwrap().clone()
}

#[test]
fn an_imported_file_goes_where_the_apps_look_for_it() {
    for (place, inside) in [(Place::new(|_| {}), "v.blobs"), (Place::app(|_| {}), "app/blobs/0a0a")] {
        let xml = place.dir.path().join("in.xml");
        std::fs::write(&xml, WITH_FILE).unwrap();
        let xml = xml.to_str().unwrap();

        let before = files(place.dir.path());
        let preview = place.ok("import", &[xml, "--dry-run"]);
        assert!(preview.contains("1 to add, 0 already present") && preview.contains("login: 1"), "{preview}");
        assert!(!preview.contains("hunter2"));
        let ours = |all: Vec<(PathBuf, Vec<u8>)>| -> Vec<_> { all.into_iter().filter(|(path, _)| !path.ends_with("seen.json") && !path.ends_with("door.json")).collect() };
        assert_eq!(ours(files(place.dir.path())), before, "a look changes nothing");

        assert!(place.ok("import", &[xml]).contains("1 added"));
        let file = if place.vault.is_dir() { place.vault.join("vaults/0a0a") } else { place.vault.clone() };
        let record = attachment(&opened(&file, GOOD).unwrap());
        let sealed = std::fs::read(place.dir.path().join(inside).join(&record.blob)).unwrap();
        assert_eq!(Vault::open_attachment(&record, &sealed).unwrap().as_slice(), b"key data");
        assert!(place.ok("show", &["Mail"]).contains("File:     key.txt  8 bytes"));
    }
}

#[test]
fn what_is_past_its_time_goes_with_the_next_save_and_not_before() {
    let blob = |name: &str| Attachment { blob: name.to_owned(), name: "f".to_owned(), ..Attachment::default() };
    let place = Place::new(|vault| {
        let old = now() - 31 * 86_400_000;
        for (title, name) in [("Old", "aa"), ("Due", "bb"), ("Stays", "cc")] {
            let id = login(vault, title, title);
            vault.edit(&id, old, |entry, at| entry.common.attachments = Lww::new(vec![blob(name)], at)).unwrap();
            match title {
                "Old" => vault.trash(&id, old).unwrap(),
                "Due" => vault.edit(&id, old, |entry, at| entry.common.destroy_at_ms = Lww::new(Some(now() - 1), at)).unwrap(),
                _ => {}
            }
        }
    });
    let blobs = place.dir.path().join("v.blobs");
    std::fs::create_dir_all(&blobs).unwrap();
    for name in ["aa", "bb", "cc"] {
        std::fs::write(blobs.join(name), b"sealed").unwrap();
    }
    place.ok("ls", &[]);
    assert_eq!(place.opened().doc.entries.len(), 3, "looking deletes nothing");
    let output = place.cmd("add", &["New"]).output().unwrap();
    assert!(String::from_utf8_lossy(&output.stderr).contains("Deleted 2 items for good"));
    let held = place.opened();
    let mut titles: Vec<&str> = held.doc.entries.values().map(|e| e.common.title.v.as_str()).collect();
    titles.sort_unstable();
    assert_eq!(titles, ["New", "Stays"]);
    assert_eq!(files(&blobs).len(), 1);
    assert!(blobs.join("cc").exists());
}

#[test]
fn zero_days_keeps_the_trash_until_it_is_emptied() {
    let place = Place::new(|vault| {
        vault.doc.prefs.trash_days = 0;
        let id = login(vault, "Ancient", "x");
        vault.trash(&id, 1000).unwrap();
        login(vault, "Mail", "y");
    });
    assert_eq!(place.ok("rm", &["Mail"]), "Moved to the trash. It stays until the trash is emptied.\n");
    assert_eq!(place.opened().doc.entries.len(), 2);
}

#[test]
fn an_item_comes_back_from_the_trash_by_title_or_id() {
    let place = Place::new(|vault| {
        login(vault, "Mail", "x");
    });
    assert!(place.fails("restore-item", &["Mail"]).contains("nothing in the trash"));
    assert!(place.ok("rm", &["Mail"]).contains("30 days"));
    assert!(!place.ok("ls", &[]).contains("Mail"));
    assert_eq!(place.ok("restore-item", &["Mail"]), "Brought Mail back.\n");
    let row = place.ok("ls", &[]);
    assert!(row.contains("Mail"));
    let id = row.split_whitespace().next().unwrap();
    place.ok("rm", &[id]);
    place.ok("restore-item", &[id]);
    assert!(place.fails("restore-item", &[id]).contains("not in the trash"));
}

#[test]
fn a_new_login_is_tagged_when_a_list_knows_its_site() {
    let place = Place::new(|_| {});
    place.ok("add", &["Work code", "--url", "github.com"]);
    // The classifier would call this shopping, on its name alone.
    place.ok("add", &["Corner discount store checkout", "--url", "https://corner-discount-store.example"]);
    let vault = place.opened();
    let named = |title: &str| vault.doc.entries.values().find(|e| e.common.title.v == title).unwrap();
    assert_eq!(named("Work code").common.tags.v, ["Developer"]);
    assert_eq!(named("Work code").login().unwrap().site_matchers.v, [SiteMatcher::Url("https://github.com".to_owned())]);
    let guessed = named("Corner discount store checkout");
    assert!(wmpass_core::categorise::site_category(guessed).is_some(), "there is a guess to leave out");
    assert!(guessed.common.tags.v.is_empty(), "{:?}", guessed.common.tags.v);

    let place = Place::new(|vault| {
        let at = vault.tick(now());
        vault.doc.prefs.app.insert("auto_tag".to_owned(), Lww::new("false".to_owned(), at));
    });
    place.ok("add", &["Work code", "--url", "github.com"]);
    assert!(place.opened().doc.entries.values().all(|e| e.common.tags.v.is_empty()));
}

#[test]
fn folders_and_health_words_find_items() {
    let place = Place::new(|vault| {
        let folder = vault.add_folder("Work", None, now()).unwrap();
        let id = login(vault, "Weak one", "password");
        vault.edit(&id, now(), |entry, at| entry.common.folder = Lww::new(Some(folder), at)).unwrap();
        login(vault, "Strong one", BETTER);
    });
    for query in ["folder:Work", "weak"] {
        let found = place.ok("ls", &[query]);
        assert!(found.contains("Weak one") && !found.contains("Strong one"), "{query}: {found}");
    }
    assert!(place.ok("show", &["Weak one"]).contains("Folder:   Work"));
}

#[test]
fn health_follows_the_vaults_choices_unless_told_to_count_all() {
    let place = Place::new(|vault| {
        let ignored = login(vault, "Ignored", "password");
        login(vault, "Counted", "12345678");
        let router = login(vault, "Router", "letmein");
        vault.edit(&router, now(), |entry, at| entry.login_mut().unwrap().site_matchers = Lww::new(vec![SiteMatcher::Url("http://192.168.1.1".into())], at)).unwrap();
        let at = vault.tick(now());
        vault.doc.prefs.app.insert("health_ignored".to_owned(), Lww::new(format!("\"weak:{ignored}\""), at));
    });
    let report = place.ok("health", &[]);
    assert!(report.contains("Weak: 1\n  Counted  me\n"), "{report}");
    assert!(report.contains("Plain http addresses: 0\n") && report.contains("Ignored: 1."), "{report}");
    let all = place.ok("health", &["--all"]);
    assert!(all.contains("Weak: 3\n") && all.contains("  Ignored  me\n") && all.contains("Plain http addresses: 1\n  Router"), "{all}");
    assert!(!all.contains("--all"));
}

#[test]
fn health_names_what_looks_like_one_account() {
    let place = Place::new(|vault| {
        for user in ["sam", "sam@mail.example"] {
            let at = vault.tick(now());
            let mut entry = login_entry("Forum", user, BETTER, at);
            entry.login_mut().unwrap().site_matchers = Lww::new(vec![SiteMatcher::Url("https://forum.example".into())], at);
            vault.add(entry, now()).unwrap();
        }
    });
    let report = place.ok("health", &[]);
    assert!(report.contains("Similar groups: 1\n  Forum  sam"), "{report}");
}

#[test]
fn a_card_shows_its_fields_and_hides_its_number() {
    let place = Place::new(|_| {});
    let args = ["Visa", "--kind", "card", "--set", "holder=Sam Doe", "--set", "expiry=01/29", "--set", "tags=bank, daily,bank", "--secret", "number", "--secret", "pin", "--secret", "notes"];
    place.cmd("add", &args).write_stdin("4111111111111111\n9876\nblue one\n").assert().success();
    let hidden = place.ok("show", &["Visa"]);
    assert!(hidden.contains("Name on card: Sam Doe") && hidden.contains("Tags:     bank, daily"), "{hidden}");
    assert!(hidden.contains("Card number: (hidden, add --reveal)"), "{hidden}");
    for secret in ["4111", "9876", "blue"] {
        assert!(!hidden.contains(secret), "{hidden}");
    }
    let shown = place.ok("show", &["Visa", "--reveal"]);
    assert!(shown.contains("4111111111111111") && shown.contains("PIN:      9876") && shown.contains("Notes:    blue one"), "{shown}");

    assert_eq!(place.ok("show", &["Visa", "--field", "holder"]), "Sam Doe\n");
    assert!(place.fails("show", &["Visa", "--field", "number"]).contains("--reveal"));
    assert_eq!(place.ok("show", &["Visa", "--field", "number", "--reveal"]), "4111111111111111\n");
    assert!(place.fails("show", &["Visa", "--field", "colour"]).contains("holder, number"));
}

#[test]
fn a_login_shows_the_lines_scripts_know_in_the_same_order() {
    let place = Place::new(|_| {});
    place.cmd("add", &["Mail", "--username", "me", "--url", "https://m.example", "--password-stdin"]).write_stdin("hunter2 \n").assert().success();
    let shown = place.ok("show", &["Mail", "--reveal"]);
    let lines: Vec<&str> = shown.lines().collect();
    assert_eq!((lines[0], lines[1]), ("Title:    Mail", "Kind:     login"));
    assert!(lines[2].starts_with("Id:       "));
    assert_eq!(lines[3..6], ["Username: me", "Password: hunter2 ", "Address:  https://m.example"]);
}

#[test]
fn an_edit_keeps_the_old_password_and_takes_no_secret_as_an_argument() {
    let place = Place::new(|vault| {
        login(vault, "Mail", "first");
        vault.add_folder("Home", None, now()).unwrap();
    });
    let before = std::fs::read(&place.vault).unwrap();
    let refused = place.fails("edit", &["Mail", "--set", "password=second"]);
    assert!(refused.contains("--secret password") && !refused.contains("second"), "{refused}");
    for args in [["--set", "notes=x"], ["--set", "otp=x"], ["--set", "pin=1"], ["--set", "folder=Hme"], ["--set", "title= "], ["--secret", "username"], ["--secret", "pin"]] {
        place.fails("edit", &[&["Mail"][..], &args].concat());
    }
    // Nothing on standard input is not the same as an empty value.
    place.cmd("edit", &["Mail", "--secret", "password"]).write_stdin("").assert().failure();
    place.cmd("edit", &["Mail", "--secret", "password", "--secret", "notes"]).write_stdin("one\n").assert().failure();
    assert!(place.fails("edit", &["Mail"]).contains("say what to change"));
    assert_eq!(std::fs::read(&place.vault).unwrap(), before);

    place.cmd("edit", &["Mail", "--set", "username=you", "--set", "folder=Home", "--url", "m.example", "--secret", "password"]).write_stdin("second\n").assert().success();
    place.cmd("edit", &["Mail", "--set", "title=Post", "--secret", "notes"]).write_stdin("line one\nline two\n").assert().success();
    place.cmd("edit", &["Post", "--secret", "otp"]).write_stdin("JBSW Y3DP EHPK 3PXP\n").assert().success();
    let shown = place.ok("show", &["Post", "--reveal"]);
    for line in ["Username: you", "Password: second", "Address:  https://m.example", "Notes:    line one\n          line two\n", "Folder:   Home", "History:  1 earlier value(s)"] {
        assert!(shown.contains(line), "{line}: {shown}");
    }
    assert_eq!(place.ok("otp", &["Post"]).trim().len(), 6);
    let vault = place.opened();
    let entry = vault.doc.entries.values().next().unwrap();
    assert_eq!(entry.history[0].value, Secret::new("first"));
}

/// Starts an edit, runs `meanwhile` once it has read the vault and waits for its value, and then
/// lets it finish.
fn edit_while(place: &Place, meanwhile: impl FnOnce()) -> std::process::Output {
    use std::io::Write;
    use std::process::Stdio;
    let state = place.dir.path().join("state");
    let mut child = std::process::Command::new(assert_cmd::cargo::cargo_bin("wmpass"))
        .args(["edit", place.vault.to_str().unwrap(), "Mail", "--secret", "password"])
        .env("WMPASS_PASSWORD", GOOD)
        .env("WMPASS_STATE_DIR", &state)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Written as soon as the vault is open.
    let seen = state.join("wmpass/seen.json");
    for _ in 0..600 {
        if seen.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(seen.exists());
    meanwhile();
    child.stdin.take().unwrap().write_all(b"second\n").unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn what_another_program_writes_meanwhile_is_kept() {
    let place = Place::new(|vault| {
        login(vault, "Mail", "first");
    });
    let done = edit_while(&place, || {
        let mut other = place.opened();
        login(&mut other, "Theirs", "x");
        std::fs::write(&place.vault, other.save().unwrap()).unwrap();
    });
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    assert!(place.ok("ls", &[]).contains("Theirs"));
    assert!(place.ok("show", &["Mail", "--reveal"]).contains("Password: second"));

    // Under a new key the two cannot be merged, and theirs is the one that stays.
    let place = Place::new(|vault| {
        login(vault, "Mail", "first");
    });
    let mut theirs = Vec::new();
    let done = edit_while(&place, || {
        let mut other = place.opened();
        other.rekey(BETTER.as_bytes(), &cheap(), now()).unwrap();
        theirs = other.save().unwrap();
        std::fs::write(&place.vault, &theirs).unwrap();
    });
    assert!(!done.status.success());
    assert!(String::from_utf8_lossy(&done.stderr).contains("Nothing was written"));
    assert_eq!(std::fs::read(&place.vault).unwrap(), theirs);
}

#[test]
fn other_kinds_can_be_added() {
    let place = Place::new(|_| {});
    place.cmd("add", &["GitHub", "--kind", "otp", "--secret", "otp"]).write_stdin("JBSWY3DPEHPK3PXP\n").assert().success();
    place.ok("add", &["Editor", "--kind", "license", "--set", "product=Editor", "--set", "expires_ms=2030-06-01"]);
    assert!(place.fails("add", &["Empty", "--kind", "otp"]).contains("--secret otp"));
    assert!(place.fails("add", &["Odd", "--kind", "boat"]).contains("wifi"));
    assert!(place.fails("add", &["Note", "--kind", "note", "--username", "x"]).contains("for a login"));
    assert_eq!(place.ok("otp", &["GitHub"]).trim().len(), 6);
    assert!(place.ok("show", &["GitHub"]).contains("Issuer:   GitHub\nCode:"));
    assert!(place.ok("show", &["Editor"]).contains("Expires:  2030-06-01"));
    assert!(place.ok("ls", &["kind:license"]).contains("Editor"));
    let vault = place.opened();
    let code = vault.doc.entries.values().find(|e| matches!(e.kind, Kind::Otp(_))).unwrap();
    assert_eq!(code.otp().unwrap().issuer, "GitHub");
}

#[test]
fn a_keepass_export_leaves_the_shelf_out_and_wants_a_real_password() {
    let place = Place::new(|vault| {
        login(vault, "Mail", "x");
        let id = login(vault, "Shelved", "y");
        vault.edit(&id, now(), |entry, at| entry.common.hidden = Lww::new(true, at)).unwrap();
    });
    let out = place.dir.path().join("out.kdbx");
    let args = ["kdbx", out.to_str().unwrap()];
    assert!(failed(place.cmd("export", &args).env("WMPASS_NEW_PASSWORD", "short")).contains("at least 8"));
    assert!(!out.exists());
    let done = place.cmd("export", &args).env("WMPASS_NEW_PASSWORD", "export-pw").output().unwrap();
    assert!(done.status.success());
    assert!(String::from_utf8_lossy(&done.stderr).contains("Left out 1 on the hidden shelf"));
    let read = wmpass_core::io::import(wmpass_core::io::Format::Kdbx, &std::fs::read(&out).unwrap(), Some("export-pw"), Hlc::default()).unwrap();
    let titles: Vec<&str> = read.entries.iter().map(|e| e.entry.common.title.v.as_str()).collect();
    assert_eq!(titles, ["Mail"]);
}

#[test]
fn a_new_vault_wants_a_password_that_is_hard_to_guess() {
    let place = Place::new(|_| {});
    let new = place.dir.path().join("new.wmvault");
    let args = ["create", new.to_str().unwrap()];
    assert!(failed(&mut place.with("password1", &args)).contains("--weak"));
    assert!(failed(&mut place.with("", &args)).contains("empty"));
    assert!(!new.exists());
    said(&mut place.with(GOOD, &args));
    assert!(opened(&new, GOOD).is_some());
    assert!(failed(&mut place.with(GOOD, &["create", "@app"])).contains("in the app"));
}

#[test]
fn a_changed_password_replaces_the_one_typed_and_no_other() {
    let place = Place::new(|_| {});
    said(place.cmd("duress", &["lock"]).env("WMPASS_NEW_PASSWORD", "locks"));
    said(place.cmd("slots add", &["--label", "Second"]).env("WMPASS_NEW_PASSWORD", BETTER));
    assert_eq!(place.ok("slots list", &[]), "1  Master password\n2  Duress\n3  Second\n");
    let v = place.vault.to_str().unwrap();

    let before = std::fs::read(&place.vault).unwrap();
    assert!(place.fails("password", &[]).contains("password it has now"));
    for (new, why) in [("pw", "--weak"), (BETTER, "already in use")] {
        assert!(failed(place.cmd("password", &[]).env("WMPASS_NEW_PASSWORD", new)).contains(why), "{new}");
    }
    assert!(failed(place.cmd("password", &["--weak"]).env("WMPASS_NEW_PASSWORD", "locks")).contains("already in use"));
    assert_eq!(std::fs::read(&place.vault).unwrap(), before);

    // The one that opened the vault is the third, and the first is not to be touched.
    said(place.with(BETTER, &["password", v]).env("WMPASS_NEW_PASSWORD", "marble-canyon-whisper-orbit-7"));
    assert!(opened(&place.vault, BETTER).is_none());
    assert!(opened(&place.vault, "marble-canyon-whisper-orbit-7").is_some());
    assert!(opened(&place.vault, GOOD).is_some());
    assert_eq!(place.ok("slots list", &[]), "1  Master password\n2  Duress\n3  Second\n");
}

#[test]
fn a_way_in_goes_but_never_the_one_that_was_typed() {
    let place = Place::new(|_| {});
    let v = place.vault.to_str().unwrap();
    assert!(place.fails("slots remove", &["1"]).contains("only way in"));
    said(place.cmd("duress", &["wipe"]).env("WMPASS_NEW_PASSWORD", "wipes"));
    // To the engine a duress password is a way in. It must not stand in for one here.
    assert!(place.fails("slots remove", &["1"]).contains("just typed"));
    for number in ["0", "3", "9"] {
        assert!(place.fails("slots remove", &[number]).contains("there is no"));
    }
    said(place.cmd("slots add", &[]).env("WMPASS_NEW_PASSWORD", BETTER));
    assert!(place.ok("slots list", &[]).contains("3  Password 3"));
    said(&mut place.with(BETTER, &["slots", "remove", v, "1"]));
    assert!(opened(&place.vault, GOOD).is_none() && opened(&place.vault, BETTER).is_some());
}

#[test]
fn a_key_file_is_needed_with_its_password_and_stays_through_a_change() {
    let place = Place::new(|_| {});
    let v = place.vault.to_str().unwrap();
    let (key, empty) = (place.dir.path().join("key"), place.dir.path().join("empty"));
    std::fs::write(&key, b"the key file").unwrap();
    std::fs::write(&empty, b"").unwrap();
    assert!(failed(place.cmd("slots add", &["--key-file", empty.to_str().unwrap()]).env("WMPASS_NEW_PASSWORD", BETTER)).contains("empty"));
    let args = ["--key-file", key.to_str().unwrap(), "--label", "Stick"];
    assert!(failed(place.cmd("slots add", &args).env("WMPASS_NEW_PASSWORD", GOOD)).contains("already in use"));
    said(place.cmd("slots add", &args).env("WMPASS_NEW_PASSWORD", BETTER));
    assert!(failed(&mut place.with(BETTER, &["ls", v])).contains("second factor"));
    said(place.with(BETTER, &["ls", v]).env("WMPASS_KEY_FILE", &key));

    let newest = "marble-canyon-whisper-orbit-7";
    let done = said(place.with(BETTER, &["password", v]).env("WMPASS_KEY_FILE", &key).env("WMPASS_NEW_PASSWORD", newest));
    assert!(done.contains("still needed"));
    assert!(failed(&mut place.with(newest, &["ls", v])).contains("second factor"));
    said(place.with(newest, &["ls", v]).env("WMPASS_KEY_FILE", &key));
    assert!(place.ok("slots list", &[]).contains("2  Stick"));

    // A key file named for a password that needs none is not tied to it.
    let done = said(place.cmd("password", &[]).env("WMPASS_KEY_FILE", &key).env("WMPASS_NEW_PASSWORD", "copper-lantern-drift-saddle-2"));
    assert!(!done.contains("still needed"));
    assert!(opened(&place.vault, "copper-lantern-drift-saddle-2").is_some());
}

#[test]
fn a_new_key_leaves_one_way_in_and_no_copy_under_the_old_one() {
    let place = Place::new(|vault| {
        login(vault, "Mail", "x");
    });
    said(place.cmd("slots add", &["--weak"]).env("WMPASS_NEW_PASSWORD", "second"));
    let old = place.dir.path().join("old.wmvault");
    std::fs::copy(&place.vault, &old).unwrap();
    let done = said(place.cmd("password", &["--rekey"]).env("WMPASS_NEW_PASSWORD", BETTER));
    assert!(done.contains("ways in are gone (1)"), "{done}");
    for file in ["v.wmvault", "v.wmvault.bak"] {
        let file = place.dir.path().join(file);
        assert!(opened(&file, GOOD).is_none() && opened(&file, "second").is_none());
        assert_eq!(opened(&file, BETTER).unwrap().doc.entries.len(), 1);
    }
    assert!(failed(&mut place.with(BETTER, &["merge", place.vault.to_str().unwrap(), old.to_str().unwrap()])).contains("not a copy of this vault"));
}

#[test]
fn the_apps_folder_keeps_its_decoy_and_its_other_vaults_passwords_apart() {
    let place = Place::app(|_| {});
    let vaults = place.vault.join("vaults");
    // A hidden vault beside it, with a password of its own.
    let mut other = Vault::create("Other", BETTER.as_bytes(), &cheap(), 2, now()).unwrap();
    std::fs::write(vaults.join("ffff"), other.save().unwrap()).unwrap();
    for command in ["password", "slots add"] {
        assert!(failed(place.cmd(command, &[]).env("WMPASS_NEW_PASSWORD", BETTER)).contains("in use already"), "{command}");
    }
    assert!(failed(place.cmd("password", &["--rekey"]).env("WMPASS_NEW_PASSWORD", BETTER)).contains("in use already"));
    assert!(failed(place.cmd("duress", &["lock"]).env("WMPASS_NEW_PASSWORD", BETTER)).contains("in use already"));

    place.ok("add", &["Mail"]);
    let own = vaults.join("0a0a");
    let old = vaults.join(opened(&own, GOOD).unwrap().chaff_file_name().unwrap());
    assert!(old.exists());
    let newest = "marble-canyon-whisper-orbit-7";
    said(place.cmd("password", &["--rekey"]).env("WMPASS_NEW_PASSWORD", newest));
    let new = vaults.join(opened(&own, newest).unwrap().chaff_file_name().unwrap());
    assert!(!old.exists() && new.exists());
    let size = |path: &Path| std::fs::metadata(path).unwrap().len();
    assert_eq!(size(&own), size(&new));
    assert_eq!(files(&vaults).len(), 3);
    let times: std::collections::HashSet<_> = std::fs::read_dir(&vaults).unwrap().map(|e| e.unwrap().metadata().unwrap().modified().unwrap()).collect();
    assert_eq!(times.len(), 1, "nothing says which was written");
    assert!(opened(&vaults.join("ffff"), BETTER).is_some());
}

#[test]
fn duress_acts_in_the_apps_folder_and_shares_wait_as_passwords_do() {
    let place = Place::app(|vault| {
        login(vault, "Mail", "x");
    });
    let root = place.vault.to_str().unwrap();
    let shares = place.ok("shares", &["--threshold", "2", "--total", "2"]);
    let shares: Vec<&str> = shares.lines().filter_map(|l| l.split_once(": ").map(|(_, s)| s)).filter(|s| s.starts_with("WMPS1-")).collect();
    said(place.cmd("duress", &["lock"]).env("WMPASS_NEW_PASSWORD", "locks"));
    said(place.cmd("duress", &["wipe"]).env("WMPASS_NEW_PASSWORD", "wipes"));
    assert_eq!(failed(&mut place.with("locks", &["ls", root])), "wrong password\n");
    assert!(place.fails("ls", &[]).contains("try again in"));
    assert!(failed(place.cmd("recover", &shares).env("WMPASS_NEW_PASSWORD", BETTER)).contains("try again in"));
    assert!(place.fails("ls", &[]).contains("try again in"), "the wait goes on");

    let door = place.vault.join("settings/door.json");
    std::fs::remove_file(&door).unwrap();
    said(place.cmd("recover", &shares).env("WMPASS_NEW_PASSWORD", BETTER));
    assert!(said(&mut place.with(BETTER, &["ls", root])).contains("Mail"));
    assert_eq!(place.fails("ls", &[]), "wrong password\n");

    std::fs::create_dir_all(place.vault.join("accounts/one")).unwrap();
    std::fs::create_dir_all(place.vault.join("sealed")).unwrap();
    std::fs::write(place.vault.join("sealed/places.bin"), b"sign-ins").unwrap();
    assert_eq!(failed(&mut place.with("wipes", &["ls", root])), "wrong password\n");
    for gone in ["accounts", "sealed/places.bin"] {
        assert!(!place.vault.join(gone).exists(), "{gone}");
    }
    // What is left still looks like a vault, which no password opens.
    assert_ne!(std::fs::read_dir(place.vault.join("vaults")).unwrap().count(), 0);
    for password in [BETTER, "wipes", GOOD] {
        assert_eq!(failed(&mut place.with(password, &["ls", root])), "wrong password\n");
    }
}

#[test]
fn merging_a_backup_brings_items_and_their_files() {
    use wmpass_sinks::backups::{BundleFile, bundle};
    let place = Place::new(|vault| {
        login(vault, "Here", "x");
    });
    // Another device's copy, with one more item and a file on it.
    let mut copy = place.opened();
    let (record, sealed) = Vault::seal_attachment("scan.txt", "text/plain", b"hello").unwrap();
    let id = login(&mut copy, "There", "y");
    copy.edit(&id, now(), |entry, at| entry.common.attachments = Lww::new(vec![record.clone()], at)).unwrap();
    let stranger = Vault::create("Other", b"other", &cheap(), 3, now()).unwrap().save().unwrap();
    let backup = |files: &[(&str, &[u8])]| {
        let path = place.dir.path().join("copy.wmbackup");
        let files: Vec<BundleFile> = files.iter().map(|(name, bytes)| BundleFile { name: (*name).to_owned(), bytes: bytes.to_vec() }).collect();
        std::fs::write(&path, bundle(&files)).unwrap();
        path
    };
    let before = std::fs::read(&place.vault).unwrap();
    let path = backup(&[("vaults/0b0b", &stranger)]);
    assert!(place.fails("merge", &[path.to_str().unwrap()]).contains("no copy of this vault"));
    assert_eq!(std::fs::read(&place.vault).unwrap(), before);

    let blob = format!("blobs/0a0a/{}", record.blob);
    let path = backup(&[("vaults/0a0a", &copy.save().unwrap()), ("vaults/0b0b", &stranger), (&blob, &sealed)]);
    assert_eq!(place.ok("merge", &[path.to_str().unwrap()]), "Merged. 2 entries.\n");
    assert!(place.ok("ls", &[]).contains("There"));
    let kept = std::fs::read(place.dir.path().join("v.blobs").join(&record.blob)).unwrap();
    assert_eq!(Vault::open_attachment(&record, &kept).unwrap().as_slice(), b"hello");
}

#[test]
fn a_vault_can_be_renamed() {
    let place = Place::new(|_| {});
    assert!(place.fails("rename", &["  "]).contains("needs a name"));
    assert!(place.ok("rename", &[" Family "]).contains("on this device"));
    assert_eq!(place.opened().doc.name, "Family");
}

#[test]
fn two_passwords_are_compared_and_neither_is_shown() {
    let place = Place::new(|_| {});
    let mut command = place.with("", &["strength", "--compare"]);
    let found = said(command.write_stdin(format!("letmein\n{GOOD}\n")));
    assert!(found.contains("The second is ") && found.ends_with(" times harder to guess.\n"), "{found}");
    assert!(!found.contains("letmein") && !found.contains(GOOD));
    let same = said(place.with("", &["strength", "--compare"]).write_stdin("letmein\nletmein\n"));
    assert!(same.ends_with("About the same.\n"));
    place.with("", &["strength", "--compare"]).write_stdin("letmein\n").assert().failure();
    assert!(said(place.with("", &["strength"]).write_stdin("letmein\n")).starts_with("Score: "));
}

#[test]
fn every_type_of_password_can_be_made() {
    let made = |args: &[&str]| {
        let text = said(Command::cargo_bin("wmpass").unwrap().arg("gen").args(args));
        text.trim_end_matches('\n').to_owned()
    };
    assert_eq!(made(&[]).chars().count(), 20);
    assert_eq!(made(&["--words", "--length", "20", "--separator", " "]).split(' ').count(), 20);
    let words = made(&["--words", "--capitals", "--digit"]);
    assert!(words.split('-').all(|word| word.starts_with(|c: char| c.is_ascii_uppercase())), "{words}");
    assert_eq!(words.chars().filter(char::is_ascii_digit).count(), 1, "{words}");
    let pin = made(&["--pin"]);
    assert!(pin.len() == 6 && pin.chars().all(|c| c.is_ascii_digit()), "{pin}");
    assert_eq!(made(&["--pin", "--length", "4"]).len(), 4);
    assert_eq!(made(&["--pronounceable", "--separator", "."]).len(), 13);
    let pattern = made(&["--pattern", r"A9-\9"]);
    assert!(pattern.ends_with("-9") && pattern.len() == 4, "{pattern}");
    let clear = made(&["--no-ambiguous", "--no-symbols", "--length", "64"]);
    assert!(clear.chars().all(|c| c.is_ascii_alphanumeric() && !"l1IO0".contains(c)), "{clear}");
    for args in [&["--words", "--pin"][..], &["--pin", "--pattern", "9"], &["--pattern", "9", "--length", "4"], &["--capitals"], &["--separator", "."], &["--words", "--pronounceable"], &["--pin", "--length", "2"]] {
        Command::cargo_bin("wmpass").unwrap().arg("gen").args(args).assert().failure();
    }
}
