//! Items: listing, showing, adding and changing them, and what Health says about them.

use wmpass_core::model::{Entry, FieldKind, Id, Kind, Lww, SiteMatcher};
use wmpass_core::otp::{OtpConfig, base32_decode};
use wmpass_core::vault::Vault;
use wmpass_core::{Secret, categorise, clock, generator, health, io, matching, search};
use wmpass_session::fields::{self, FieldSpec, Input, Shown};

use crate::ask;
use crate::file::Opened;
use crate::now_ms;

/// The shortest start of an id that stands for it, which is what `ls` prints.
const SHORT_ID: usize = 8;

/// Finds one item by its id, the start of its id, or its title.
fn find(vault: &Vault, wanted: &str, trashed: bool) -> Result<Id, String> {
    if let Some(entry) = vault.get(wanted) {
        return Ok(entry.id.clone());
    }
    let ids = |hit: &dyn Fn(&&Entry) -> bool| -> Vec<Id> {
        let entries = vault.doc.entries.values();
        entries.filter(hit).map(|entry| entry.id.clone()).collect()
    };
    let mut matches = ids(&|entry| entry.is_trashed() == trashed && entry.common.title.v == wanted);
    if matches.is_empty() && wanted.len() >= SHORT_ID {
        matches = ids(&|entry| entry.id.starts_with(wanted));
    }
    match matches.as_slice() {
        [one] => Ok(one.clone()),
        [] if trashed => Err(format!("nothing in the trash is called {wanted}")),
        [] => Err(format!("no entry called {wanted}")),
        _ => Err(format!("{} entries are called {wanted}; use an id", matches.len())),
    }
}

pub fn find_id(vault: &Vault, wanted: &str) -> Result<Id, String> {
    find(vault, wanted, false)
}

pub fn line_of(entry: &Entry) -> String {
    let user = entry.login().map_or("", |login| login.username.v.as_str());
    format!(
        "{}  {:<9} {}  {}",
        &entry.id[..SHORT_ID.min(entry.id.len())],
        entry.kind.name(),
        entry.common.title.v,
        user
    )
}

pub fn list(vault: &Vault, query: &str) {
    let now = now_ms();
    let query = search::Query::parse(query);
    // `weak`, `reused` and the like need the report, which takes a moment.
    let flags = query
        .wants_health()
        .then(|| health::report(vault, &health::Choices::held_by(vault).input(now)).flags());
    let context = search::Context { now_ms: now, flags: flags.as_ref(), folder_name: Some(vault) };
    for entry in search::search(vault.doc.entries.values(), &query, &context) {
        println!("{}", line_of(entry));
    }
}

/// A line of `show`. The later lines of a long value are set in under the first.
fn row(label: &str, value: &str) {
    println!("{:<9} {}", format!("{label}:"), value.trim_end_matches('\n').replace('\n', "\n          "));
}

fn secret_row(label: &str, value: &Secret, reveal: bool) {
    row(label, if reveal { value.expose() } else { "(hidden, add --reveal)" });
}

fn date(ms: u64) -> String {
    clock::format_date(ms).split('T').next().unwrap_or_default().to_owned()
}

/// A field's value as text. `None` for a secret one, or one with nothing in it.
fn plain(entry: &mut Entry, spec: &FieldSpec) -> Option<String> {
    let (value, has) = fields::shown(entry, spec.key)?;
    match value.filter(|_| has)? {
        Shown::Text(text) => Some(text),
        Shown::Flag(on) => Some(if on { "yes" } else { "no" }.to_owned()),
        Shown::Number(ms) if spec.input == Input::Date => Some(date(ms)),
        Shown::Number(number) => Some(number.to_string()),
    }
}

/// What an item is for: its websites and apps, as a label and a value.
fn places(entry: &Entry) -> Vec<(&'static str, String)> {
    let matchers = entry.login().map(|login| login.site_matchers.v.as_slice()).unwrap_or_default();
    let named = matchers.iter().map(|matcher| match matching::normalized_matcher(matcher) {
        SiteMatcher::Url(site) | SiteMatcher::Domain(site) | SiteMatcher::Host(site) => ("Address", site),
        SiteMatcher::AndroidApp { package, .. } => ("App", package),
        SiteMatcher::Regex(pattern) => ("Pattern", pattern),
        SiteMatcher::Never => ("Autofill", "never offered".to_owned()),
    });
    named.collect()
}

pub fn show(vault: &Vault, id: &str, reveal: bool) -> Result<(), String> {
    let entry = vault.get(id).ok_or("no such entry")?;
    // Reading a field borrows as writing one does. The copy is wiped when it goes.
    let mut scratch = entry.clone();
    row("Title", &entry.common.title.v);
    row("Kind", entry.kind.name());
    row("Id", &entry.id);
    for spec in fields::fields_of(entry.kind.name()) {
        // A login always has both its lines, for scripts that look for them.
        let always = entry.login().is_some();
        if spec.secret {
            let value = fields::secret_of(&mut scratch, spec.key).unwrap_or_default();
            if always || !value.is_empty() {
                secret_row(spec.label, &value, reveal);
            }
        } else if spec.key == "linked_entry" {
            // An id says nothing to a reader, so the item's title stands for it.
            if let Some(linked) = plain(&mut scratch, spec) {
                let title = vault.get(&linked).map_or(linked.as_str(), |other| other.common.title.v.as_str());
                row(spec.label, title);
            }
        } else {
            let value = plain(&mut scratch, spec);
            if always || value.is_some() {
                row(spec.label, &value.unwrap_or_default());
            }
        }
    }
    for (label, place) in places(entry) {
        row(label, &place);
    }
    if let Some(config) = entry.otp() {
        // Beside a login's username and address these would only say the same again.
        if entry.login().is_none() {
            for (label, value) in [("Issuer", &config.issuer), ("Account", &config.account)] {
                if !value.is_empty() {
                    row(label, value);
                }
            }
        }
        row("Code", "yes, `wmpass otp` prints it");
    }
    if let Some(login) = entry.login() {
        for passkey in &login.passkeys.v {
            row("Passkey", &format!("{}  {}", passkey.rp_id, passkey.user_name));
        }
        for question in &login.questions.v {
            row("Question", &question.name);
            secret_row("Answer", &question.value, reveal);
        }
    }
    for field in &entry.common.custom_fields.v {
        if field.kind == FieldKind::Hidden {
            secret_row(&field.name, &field.value, reveal);
        } else {
            row(&field.name, field.value.expose());
        }
    }
    if !entry.common.notes.v.is_empty() {
        secret_row("Notes", &entry.common.notes.v, reveal);
    }
    if !entry.common.tags.v.is_empty() {
        row("Tags", &entry.common.tags.v.join(", "));
    }
    let folder = io::export::folder_path(vault, entry);
    if !folder.is_empty() {
        row("Folder", &folder);
    }
    for file in &entry.common.attachments.v {
        row("File", &format!("{}  {} bytes", file.name, file.size));
    }
    for linked in entry.common.links.v.iter().filter_map(|id| vault.get(id)).filter(|e| !e.is_trashed()) {
        row("Linked", &linked.common.title.v);
    }
    let past = entry.history.len();
    if past > 0 {
        row("History", &format!("{past} earlier value(s)"));
    }
    Ok(())
}

/// Prints one value of an item and nothing else. A secret one only with `reveal`.
pub fn show_field(vault: &Vault, id: &str, key: &str, reveal: bool) -> Result<(), String> {
    let entry = vault.get(id).ok_or("no such entry")?;
    let mut scratch = entry.clone();
    let common = &entry.common;
    let secret = |value: &Secret| (value.clone(), true);
    let open = |value: String| (Secret::from(value), false);
    let custom = || common.custom_fields.v.iter().find(|field| field.name == key);
    let question = || entry.login()?.questions.v.iter().find(|question| question.name == key);
    let (value, hidden) = match fields::fields_of(entry.kind.name()).iter().find(|spec| spec.key == key) {
        Some(spec) if spec.secret => secret(&fields::secret_of(&mut scratch, key).unwrap_or_default()),
        Some(spec) => open(plain(&mut scratch, spec).unwrap_or_default()),
        None => match key {
            "title" => open(common.title.v.clone()),
            "notes" => secret(&common.notes.v),
            "tags" => open(common.tags.v.join(",")),
            "folder" => open(io::export::folder_path(vault, entry)),
            "url" if entry.login().is_some() => {
                let urls = places(entry).into_iter().filter(|(label, _)| *label == "Address");
                open(urls.map(|(_, url)| url).collect::<Vec<_>>().join("\n"))
            }
            _ => match (custom(), question()) {
                (Some(field), _) => (field.value.clone(), field.kind == FieldKind::Hidden),
                (None, Some(question)) => secret(&question.value),
                (None, None) => return Err(unknown_field(entry.kind.name(), key)),
            },
        },
    };
    if hidden && !reveal {
        return Err(format!("{key} is secret; add --reveal to print it"));
    }
    println!("{}", value.expose());
    Ok(())
}

fn unknown_field(kind: &str, key: &str) -> String {
    let known: Vec<&str> = fields::fields_of(kind).iter().map(|spec| spec.key).chain(["title", "notes", "tags", "folder"]).collect();
    format!("no field {key} on this item; it has {}", known.join(", "))
}

/// A change to one plain value of an item.
enum Change {
    Title(String),
    Tags(Vec<String>),
    Folder(Option<Id>),
    Field(&'static str, serde_json::Value),
}

/// Changes to make to one item, checked before any of them is made.
#[derive(Default)]
struct Changes {
    plain: Vec<Change>,
    secret: Vec<(String, Secret)>,
    sites: Vec<SiteMatcher>,
}

/// What a person types for a plain field, as the field table takes it.
fn typed_value(spec: &FieldSpec, text: &str) -> Result<serde_json::Value, String> {
    let bad = |takes: &str| format!("{} takes {takes}", spec.key);
    Ok(match spec.input {
        Input::Toggle => match text {
            "yes" | "true" | "on" => true.into(),
            "no" | "false" | "off" => false.into(),
            _ => return Err(bad("yes or no")),
        },
        Input::Number | Input::Date if text.is_empty() => serde_json::Value::Null,
        Input::Number => text.parse::<u64>().map_err(|_| bad("a whole number"))?.into(),
        Input::Date => {
            // Read back, so that the 31st of a shorter month is not taken for another day.
            let ms = clock::parse_date(&format!("{text}T00:00:00")).filter(|ms| date(*ms) == text);
            ms.ok_or_else(|| bad("a date such as 2027-01-31"))?.into()
        }
        Input::Choice if !spec.choices.contains(&text) => return Err(bad(&format!("one of {}", spec.choices.join(", ")))),
        _ => text.into(),
    })
}

fn folder_called(vault: &Vault, name: &str) -> Result<Option<Id>, String> {
    if name.is_empty() {
        return Ok(None);
    }
    // The path of a folder is that of an item in it.
    let path = |id: &Id| {
        let mut inside = Entry::default();
        inside.common.folder.v = Some(id.clone());
        io::export::folder_path(vault, &inside)
    };
    let folders: Vec<&Id> = vault.doc.folders.values().filter(|f| f.name.v == name || path(&f.id) == name).map(|f| &f.id).collect();
    match folders.as_slice() {
        [one] => Ok(Some((*one).clone())),
        [] => Err(format!("no folder called {name}")),
        _ => Err(format!("{} folders are called {name}; give the whole path, as in Work/Servers", folders.len())),
    }
}

/// Reads `--set` and `--secret` for an item of `kind`, asking for the secret values last, once
/// everything else is known to be right.
fn read_changes(vault: &Vault, kind: &str, set: &[String], secret: &[String]) -> Result<Changes, String> {
    let specs = fields::fields_of(kind);
    let holds_code = matches!(kind, "login" | "otp");
    let mut plain = Vec::new();
    for pair in set {
        let (key, value) = pair.split_once('=').ok_or_else(|| format!("--set takes key=value, not {pair}"))?;
        let spec = specs.iter().find(|spec| spec.key == key);
        if spec.is_some_and(|spec| spec.secret) || key == "notes" || (key == "otp" && holds_code) {
            // The value is on the command line already, so it is not repeated here.
            return Err(format!("{key} is secret; use --secret {key}, which asks for it"));
        }
        plain.push(match (spec, key) {
            (Some(spec), _) => Change::Field(spec.key, typed_value(spec, value)?),
            (None, "title") if value.trim().is_empty() => return Err("a title cannot be empty".to_owned()),
            (None, "title") => Change::Title(value.to_owned()),
            (None, "tags") => {
                let mut tags: Vec<String> = Vec::new();
                for tag in value.split(',').map(str::trim).filter(|tag| !tag.is_empty()) {
                    if !tags.iter().any(|known| known == tag) {
                        tags.push(tag.to_owned());
                    }
                }
                Change::Tags(tags)
            }
            (None, "folder") => Change::Folder(folder_called(vault, value)?),
            (None, _) => return Err(unknown_field(kind, key)),
        });
    }
    for key in secret {
        let known = specs.iter().find(|spec| spec.key == key);
        if known.is_some_and(|spec| !spec.secret) || matches!(key.as_str(), "title" | "tags" | "folder") {
            return Err(format!("{key} is not secret; use --set {key}=..."));
        }
        if known.is_none() && key != "notes" && !(key == "otp" && holds_code) {
            return Err(unknown_field(kind, key));
        }
    }
    Ok(Changes { plain, secret: ask::values(secret)?, sites: Vec::new() })
}

/// One-time code settings from an otpauth link or a bare key.
fn read_otp(text: &str) -> Result<Option<OtpConfig>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if text.contains("://") {
        return OtpConfig::from_uri(text).map(Some).map_err(|e| e.to_string());
    }
    let seed: String = text.split_whitespace().collect();
    // Checked now so a mistyped one fails here, not at login time.
    base32_decode(&seed).map_err(|e| e.to_string())?;
    Ok(Some(OtpConfig::totp(seed)))
}

fn apply(entry: &mut Entry, changes: Changes, at: clock::Hlc) -> Result<(), String> {
    for change in changes.plain {
        match change {
            Change::Title(title) => entry.common.title = Lww::new(title, at),
            Change::Tags(tags) => entry.common.tags = Lww::new(tags, at),
            Change::Folder(folder) => entry.common.folder = Lww::new(folder, at),
            Change::Field(key, value) => fields::set_plain(entry, key, &value, at).map_err(|e| e.to_string())?,
        }
    }
    for (key, value) in changes.secret {
        match key.as_str() {
            "notes" if entry.common.notes.v == value => {}
            "notes" => entry.common.notes = Lww::new(value, at),
            "otp" => {
                let config = Lww::new(read_otp(value.expose())?, at);
                match &mut entry.kind {
                    Kind::Login(login) => login.otp = config,
                    Kind::Otp(otp) => otp.config = config,
                    _ => return Err("this kind has no one-time codes".to_owned()),
                }
            }
            _ => fields::set_secret(entry, &key, value.expose().as_bytes(), at).map_err(|e| e.to_string())?,
        }
    }
    if !changes.sites.is_empty() {
        let login = entry.login_mut().ok_or("only a login has an address")?;
        let mut sites = login.site_matchers.v.clone();
        sites.extend(changes.sites.into_iter().filter(|site| !login.site_matchers.v.contains(site)));
        login.site_matchers = Lww::new(sites, at);
    }
    Ok(())
}

/// The tag a new item's site is known for. The offline model's guess counts only when the
/// vault's settings say so, as in the apps: a wrong tag costs a hunt to undo.
fn site_tag(vault: &Vault, entry: &Entry) -> Option<String> {
    let on = |key: &str, otherwise: bool| vault.doc.prefs.synced(key).unwrap_or(otherwise);
    let (category, source) = categorise::site_category(entry)?;
    let sure = source != categorise::Source::Classifier || on("auto_tag_guess", false);
    (sure && on("auto_tag", true)).then(|| category.to_owned())
}

pub struct New {
    pub kind: String,
    pub title: String,
    pub username: Option<String>,
    pub url: Option<String>,
    pub password_stdin: bool,
    pub otp: Option<String>,
    pub set: Vec<String>,
    pub secret: Vec<String>,
}

pub fn add(opened: &mut Opened, new: New) -> Result<(), String> {
    let now = now_ms();
    // The stored name is spelled the other way.
    let kind = if new.kind == "license" { "licence" } else { new.kind.as_str() };
    let body = fields::new_kind(kind).map_err(|_| format!("unknown kind {kind}; use one of {}", fields::KINDS.join(", ")))?;
    let login = kind == "login";
    if !login && (new.username.is_some() || new.url.is_some() || new.password_stdin || new.otp.is_some()) {
        return Err("--username, --url, --password-stdin and --otp are for a login; use --set and --secret".to_owned());
    }
    if new.password_stdin && !new.secret.is_empty() {
        return Err("--password-stdin and --secret both read standard input; use --secret password".to_owned());
    }
    let mut changes = read_changes(&opened.vault, kind, &new.set, &new.secret)?;
    changes.sites.extend(new.url.as_deref().and_then(matching::matcher_from_typed));
    let given = changes.secret.iter().any(|(key, _)| key == "password");
    let typed = if new.password_stdin { Some(ask::line("Password: ")?.unwrap_or_default()) } else { None };
    let made = if login && !given && typed.is_none() {
        Some(generator::password(&generator::PasswordSpec::default()).map_err(|e| e.to_string())?)
    } else {
        None
    };

    let at = opened.vault.tick(now);
    let mut entry = Entry { kind: body, ..Entry::default() };
    entry.common.title = Lww::new(new.title, at);
    if let Some(login) = entry.login_mut() {
        login.username = Lww::new(new.username.unwrap_or_default(), at);
        if let Some(password) = typed.or_else(|| made.clone()) {
            login.password = Lww::new(password, at);
        }
        if let Some(uri) = new.otp {
            login.otp = Lww::new(Some(OtpConfig::from_uri(&uri).map_err(|e| e.to_string())?), at);
        }
    }
    apply(&mut entry, changes, at)?;
    if let Kind::Otp(otp) = &mut entry.kind {
        // A code is known by its issuer, which a bare key does not say.
        match &mut otp.config.v {
            Some(config) if config.issuer.is_empty() => config.issuer.clone_from(&entry.common.title.v),
            Some(_) => {}
            None => return Err("a code needs its key; add --secret otp".to_owned()),
        }
    }
    if entry.common.tags.v.is_empty()
        && let Some(tag) = site_tag(&opened.vault, &entry)
    {
        entry.common.tags = Lww::new(vec![tag], at);
    }
    let id = opened.vault.add(entry, now).map_err(|e| e.to_string())?;
    opened.save()?;
    println!("Added {id}.");
    if let Some(password) = made {
        println!("Generated password: {}", password.expose());
    }
    Ok(())
}

pub fn edit(opened: &mut Opened, wanted: &str, set: &[String], secret: &[String], urls: &[String]) -> Result<(), String> {
    if set.is_empty() && secret.is_empty() && urls.is_empty() {
        return Err("say what to change, with --set, --secret or --url".to_owned());
    }
    let id = find_id(&opened.vault, wanted)?;
    let entry = opened.vault.get(&id).ok_or("no such entry")?;
    if !urls.is_empty() && entry.login().is_none() {
        return Err("only a login has an address".to_owned());
    }
    let mut changes = read_changes(&opened.vault, entry.kind.name(), set, secret)?;
    changes.sites.extend(urls.iter().filter_map(|url| matching::matcher_from_typed(url)));
    opened.vault.edit(&id, now_ms(), |entry, at| apply(entry, changes, at)).map_err(|e| e.to_string())??;
    opened.save()?;
    println!("Changed {}.", opened.vault.get(&id).map_or(wanted, |entry| entry.common.title.v.as_str()));
    Ok(())
}

/// Brings an item back from the trash.
pub fn restore(opened: &mut Opened, wanted: &str) -> Result<(), String> {
    let id = find(&opened.vault, wanted, true)?;
    let entry = opened.vault.get(&id).ok_or("no such entry")?;
    let title = entry.common.title.v.clone();
    if !entry.is_trashed() {
        return Err(format!("{title} is not in the trash"));
    }
    opened.vault.restore(&id, now_ms()).map_err(|e| e.to_string())?;
    opened.save()?;
    println!("Brought {title} back.");
    Ok(())
}

/// Moves an item to the trash.
pub fn trash(opened: &mut Opened, wanted: &str) -> Result<(), String> {
    let id = find_id(&opened.vault, wanted)?;
    opened.vault.trash(&id, now_ms()).map_err(|e| e.to_string())?;
    opened.save()?;
    match opened.vault.doc.prefs.trash_days {
        0 => println!("Moved to the trash. It stays until the trash is emptied."),
        days => println!("Moved to the trash. It stays for {days} days."),
    }
    Ok(())
}

/// Prints the code to use now. A counter-based one is used up by this, and the vault is written
/// before the code is shown.
pub fn code(opened: &mut Opened, wanted: &str) -> Result<(), String> {
    let now = now_ms();
    let id = find_id(&opened.vault, wanted)?;
    let config = opened.vault.get(&id).and_then(Entry::otp).ok_or("that entry has no one-time code")?;
    let (counted, left) = (config.is_counter(), config.seconds_left(now / 1000));
    let code = opened.vault.take_code(&id, now).map_err(|e| e.to_string())?;
    if counted {
        opened.save()?;
    }
    println!("{}", code.expose());
    if counted {
        eprintln!("This code is used up; the next one comes next time.");
    } else if let Some(left) = left {
        eprintln!("{left} seconds left");
    }
    Ok(())
}

/// The health report, following the choices the vault carries unless `all`.
pub fn health(vault: &Vault, all: bool) {
    let now = now_ms();
    let choices = health::Choices::held_by(vault);
    let hidden = if all { Default::default() } else { choices.hidden.clone() };
    let there = |id: &&Id| vault.get(id).is_some_and(|entry| !entry.is_trashed());
    let ignored: usize = choices.ignored.values().map(|ids| ids.iter().filter(there).count()).sum();
    let input = if all { health::HealthInput { now_ms: now, ..Default::default() } } else { choices.input(now) };
    let report = health::report(vault, &input);

    let name = |id: &Id| {
        let Some(entry) = vault.get(id) else { return String::new() };
        // The shelf is out of sight in a list, and so in this one.
        if entry.common.hidden.v {
            return "(on the hidden shelf)".to_owned();
        }
        let title = &entry.common.title.v;
        match entry.login().map(|login| login.username.v.as_str()) {
            Some(user) if !user.is_empty() => format!("{title}  {user}"),
            _ => title.clone(),
        }
    };
    let part = |check: &str, label: &str, lines: Vec<String>| {
        println!("{label}: {}", lines.len());
        if !hidden.contains(check) {
            lines.iter().for_each(|line| println!("  {line}"));
        }
    };
    let each = |ids: &[Id]| ids.iter().map(name).collect::<Vec<_>>();
    let sets = |groups: &[Vec<Id>]| groups.iter().map(|ids| each(ids).join(", ")).collect::<Vec<_>>();
    println!("Score: {}/100", report.score);
    part("weak", "Weak", each(&report.weak));
    part("reused", "Reused groups", sets(&report.reused));
    part("old", "Old", each(&report.old));
    part("twofactor", "Missing two-factor", each(&report.missing_two_factor));
    part("insecure", "Plain http addresses", each(&report.insecure_url));
    part("duplicates", "Duplicate groups", sets(&report.duplicates));
    part("similar", "Similar groups", sets(&report.similar));
    part("expiring", "Expiring", each(&report.expiring));
    if !all && ignored > 0 {
        println!("Ignored: {ignored}. --all counts them too.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(kind: &str, key: &str) -> FieldSpec {
        *fields::fields_of(kind).iter().find(|spec| spec.key == key).expect("field")
    }

    #[test]
    fn plain_values_are_read_by_their_kind() {
        let day = typed_value(&spec("api", "expires_ms"), "2027-01-31").expect("date");
        assert_eq!(day.as_u64().map(date).as_deref(), Some("2027-01-31"));
        assert_eq!(day.as_u64().map(|ms| ms % 86_400_000), Some(0));
        assert!(typed_value(&spec("api", "expires_ms"), "2027-02-31").is_err());
        assert!(typed_value(&spec("api", "expires_ms"), "soon").is_err());
        assert!(typed_value(&spec("api", "expires_ms"), "").expect("cleared").is_null());
        assert_eq!(typed_value(&spec("database", "port"), "5432").expect("port"), 5432);
        assert!(typed_value(&spec("database", "port"), "five").is_err());
        assert_eq!(typed_value(&spec("database", "tls"), "yes").expect("flag"), true);
        assert!(typed_value(&spec("database", "tls"), "maybe").is_err());
        assert!(typed_value(&spec("wifi", "security"), "wpa9").is_err_and(|why| why.contains("sae")));
        assert_eq!(typed_value(&spec("card", "holder"), "").expect("text"), "");
    }

    #[test]
    fn a_code_takes_a_link_or_a_bare_key() {
        assert!(read_otp("otpauth://hotp/x?secret=JBSWY3DPEHPK3PXP&counter=3").expect("link").is_some_and(|c| c.is_counter()));
        assert!(read_otp(" JBSW Y3DP EHPK 3PXP ").expect("key").is_some_and(|c| !c.is_counter()));
        assert!(read_otp("not a key!").is_err());
        assert!(read_otp("").expect("cleared").is_none());
    }
}
