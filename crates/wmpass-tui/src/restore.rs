//! Bringing a vault onto this computer from a place its backups are kept: a server, a NAS, a cloud
//! account that takes a password, a Git repository, a mailbox or a folder. The other apps write a copy there now and then; this lists the copies, newest
//! first, reads the one picked and puts its files in place, the way the desktop app keeps
//! them. A copy is ciphertext throughout, so the vault then opens with its master password,
//! as it always did.
//!
//! The network side is plain blocking calls, shared by `wmpass restore` and the full-screen
//! app, which runs them on a thread of its own (see [`RestoreUi`]).
//!
//! Drive, Dropbox, OneDrive and Box sign in through a browser and send it back to an address
//! on this computer; a terminal has neither, so they are not offered here.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::{Map, Value, json};
use wmpass_net::http::{Http, NativeHttp, NetPolicy, PinnedHttp, Request};
use wmpass_sinks::{Fault, backups, nas};
use wmpass_sinks::http::{Blocking, Client, block_on};
use wmpass_sinks::places::{self, Apps, Done, Op};
use zeroize::Zeroizing;

pub use wmpass_sinks::Stored;
pub use wmpass_sinks::places::Place;

use crate::app_folder;
use crate::input::Input;
use crate::store;

/// The kinds of place a terminal can reach without a browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    WebDav,
    S3,
    Sftp,
    Ftp,
    Smb,
    Nfs,
    Synology,
    Qnap,
    Git,
    Imap,
    PCloud,
    Mega,
    ICloud,
    Proton,
    Folder,
}

impl Kind {
    pub const ALL: [Self; 15] = [
        Self::WebDav,
        Self::S3,
        Self::Sftp,
        Self::Ftp,
        Self::Smb,
        Self::Nfs,
        Self::Synology,
        Self::Qnap,
        Self::Git,
        Self::Imap,
        Self::PCloud,
        Self::Mega,
        Self::ICloud,
        Self::Proton,
        Self::Folder,
    ];

    /// Its name, as the other apps have it.
    pub fn label(self) -> &'static str {
        match self {
            Self::WebDav => "WebDAV",
            Self::S3 => "S3",
            Self::Sftp => "SFTP",
            Self::Ftp => "FTP",
            Self::Smb => "SMB",
            Self::Nfs => "NFS",
            Self::Synology => "Synology",
            Self::Qnap => "QNAP",
            Self::Git => "Git",
            Self::Imap => "Email",
            Self::PCloud => "pCloud",
            Self::Mega => "MEGA",
            Self::ICloud => "iCloud Drive",
            Self::Proton => "Proton Drive",
            Self::Folder => "Folder",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::WebDav => "webdav",
            Self::S3 => "s3",
            Self::Sftp => "sftp",
            Self::Ftp => "ftp",
            Self::Smb => "smb",
            Self::Nfs => "nfs",
            Self::Synology => "synology",
            Self::Qnap => "qnap",
            Self::Git => "git",
            Self::Imap => "imap",
            Self::PCloud => "pcloud",
            Self::Mega => "mega",
            Self::ICloud => "icloud",
            Self::Proton => "proton",
            Self::Folder => "folder",
        }
    }

    pub fn is_nas(self) -> bool {
        matches!(self, Self::Synology | Self::Qnap)
    }

    /// Whether it is signed in to, perhaps with a code, before its copies can be listed.
    pub fn signs_in(self) -> bool {
        self.is_nas() || matches!(self, Self::PCloud | Self::Mega | Self::ICloud | Self::Proton)
    }
}

/// Where the copies are, without the secrets.
#[derive(Clone, Debug, Default)]
pub struct Spot {
    pub kind: Kind,
    /// WebDAV: the folder's address.
    pub url: String,
    /// The account's name or email address.
    pub user: String,
    /// S3: empty for AWS, whose address comes from the region.
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    /// S3: a key prefix, without a leading slash.
    pub prefix: String,
    pub access_key: String,
    /// S3: the bucket as a subdomain, as AWS prefers, rather than in the path.
    pub virtual_host: bool,
    /// SFTP, FTP, SMB, NFS and email: the server.
    pub host: String,
    /// The usual one for the kind when 0.
    pub port: u16,
    /// The folder on the server, on the NAS or in the repository. Folder: the folder itself.
    pub path: String,
    /// SFTP: the server key to expect, as `<algorithm> <base64>`, with or without the name a
    /// `known_hosts` line starts with. Empty takes the first one seen, which [`fingerprint`]
    /// shows for checking.
    pub host_key: String,
    /// The rest of what a kind needs, under the names the other apps' settings give it.
    pub extra: Map<String, Value>,
}

/// A server key without the host names of its `known_hosts` line.
fn bare_key(typed: &str) -> String {
    let words: Vec<&str> = typed.split_whitespace().collect();
    let from = usize::from(words.len() > 2 && !words[1].starts_with("AAAA"));
    words[from.min(words.len())..].iter().take(2).copied().collect::<Vec<_>>().join(" ")
}

/// What signs in to a spot.
#[derive(Default)]
pub struct Secrets {
    /// The account's password; S3 secret access key; a Git host's access token.
    pub password: Zeroizing<String>,
    /// SFTP: a private key in OpenSSH or PEM form.
    pub private_key: Zeroizing<String>,
    /// SFTP: what unlocks the private key, when it is encrypted.
    pub key_passphrase: Zeroizing<String>,
}

impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secrets")
    }
}

impl Spot {
    /// The place as the shared sink code reads it.
    pub fn place(&self, secrets: &Secrets) -> Place {
        let mut extra = self.extra.clone();
        let mut put = |key: &str, value: Value| {
            extra.insert(key.to_owned(), value);
        };
        match self.kind {
            Kind::S3 => put("path_style", Value::Bool(!self.virtual_host)),
            Kind::Sftp => {
                put("host", self.host.trim().into());
                put("port", if self.port == 0 { 22 } else { self.port }.into());
                put("private_key", secrets.private_key.as_str().into());
                put("key_passphrase", secrets.key_passphrase.as_str().into());
                put("host_key", bare_key(&self.host_key).into());
            }
            Kind::Ftp | Kind::Smb | Kind::Nfs | Kind::Imap => {
                put("host", self.host.trim().into());
                if self.port != 0 {
                    put("port", self.port.into());
                }
            }
            Kind::Git => {
                put("token", secrets.password.as_str().into());
                // The apps refuse to write to a public repository. Reading one shows nobody more.
                put("allow_public", true.into());
            }
            _ => {}
        }
        let s3 = self.kind == Kind::S3;
        let path = match self.kind {
            Kind::Folder | Kind::Sftp => crate::store::expand(self.path.trim()).to_string_lossy().into_owned(),
            _ => self.path.trim().to_owned(),
        };
        Place {
            kind: self.kind.key().to_owned(),
            path,
            url: self.url.trim().to_owned(),
            user: self.user.clone(),
            password: if s3 || self.kind == Kind::Git { String::new() } else { secrets.password.to_string() },
            endpoint: self.endpoint.trim().to_owned(),
            region: if self.region.trim().is_empty() { "us-east-1".to_owned() } else { self.region.trim().to_owned() },
            bucket: self.bucket.trim().to_owned(),
            prefix: self.prefix.trim().trim_start_matches('/').to_owned(),
            access_key: self.access_key.trim().to_owned(),
            secret_key: if s3 { secrets.password.to_string() } else { String::new() },
            extra,
        }
    }
}

fn now_ms() -> u64 {
    crate::engine::now_ms()
}

/// One operation against a place, with what it learned (an SFTP server's first key) kept in
/// the place for the next one.
fn run(place: &mut Place, op: Op<'_>) -> Result<Done, String> {
    let http = NativeHttp::default();
    let reach = places::Reach { client: || Client::new(Blocking(&http), NetPolicy::Any), policy: NetPolicy::Any };
    let ran = block_on(places::run(&reach, &Apps::default(), place, op, now_ms()));
    for (key, value) in ran.update {
        place.extra.insert(key, value);
    }
    ran.done.map_err(|fault| problem(place, fault))
}

/// Why a place failed, in a sentence.
fn problem(place: &Place, fault: Fault) -> String {
    let nas = matches!(place.kind.as_str(), "synology" | "qnap");
    if nas && fault == Fault::Unsafe {
        return if place.flag("own_certificate", false) {
            "The NAS now shows another certificate than the one you trusted".to_owned()
        } else {
            "No authority vouches for the NAS's certificate. If the NAS made it itself, choose to accept its own".to_owned()
        };
    }
    if place.kind == "smb" && fault == Fault::Unsafe {
        return "The server does not encrypt. An older one works once encryption is not required".to_owned();
    }
    let mut text = fault.to_string();
    if let Some(first) = text.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    text
}

/// What a sign-in still wants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Need {
    /// A one-time code. `pending` names the sign-in it goes with, for a service that has one.
    Code { pending: String },
    /// Proton's second password, for an account that has two.
    MailboxPassword,
    /// A yes on one of the owner's other devices.
    Approval { pending: String },
}

impl Need {
    /// What to ask for.
    pub fn question(&self) -> &'static str {
        match self {
            Self::Code { .. } => "The code it sent you, or the one your authenticator shows",
            Self::MailboxPassword => "This account has a mailbox password of its own",
            Self::Approval { .. } => "Approve this sign-in on one of your devices, then go on",
        }
    }

    /// The next step of the sign-in, with `answer` to what was asked.
    pub fn step(&self, answer: &str) -> Value {
        match self {
            Self::Code { pending } => json!({"code": answer, "pending": pending}),
            Self::MailboxPassword => json!({"mailbox_password": answer}),
            Self::Approval { pending } => json!({"pending": pending}),
        }
    }
}

/// Signs in to a place that wants it, one step at a time, and keeps in the place what the sign-in
/// gave. `step` is empty to begin with, then what [`Need::step`] makes of each answer.
pub fn sign_in(place: &mut Place, step: &Value) -> Result<Option<Need>, String> {
    let http = NativeHttp::default();
    let reach = places::Reach { client: || Client::new(Blocking(&http), NetPolicy::Any), policy: NetPolicy::Any };
    let answer = block_on(places::sign_in(&reach, place, step, now_ms())).map_err(|fault| problem(place, fault))?;
    signed(place, answer)
}

/// What a step of a sign-in came to.
fn signed(place: &mut Place, mut answer: Value) -> Result<Option<Need>, String> {
    if let Some(extra) = answer["extra"].as_object_mut() {
        place.extra.append(extra);
        return Ok(None);
    }
    let pending = answer["pending"].as_str().unwrap_or_default().to_owned();
    match answer["needs"].as_str() {
        Some("code") => Ok(Some(Need::Code { pending })),
        Some("mailbox_password") => Ok(Some(Need::MailboxPassword)),
        Some("approval") => Ok(Some(Need::Approval { pending })),
        Some("captcha") => Err("The service wants a CAPTCHA first. Sign in once on its website from this network, then try again here".to_owned()),
        _ => Err("The place did not take the sign-in".to_owned()),
    }
}

/// The certificate a NAS made for itself, asked for before anything that signs in is sent. `None`
/// when the place does not go by one, or one was trusted already.
pub fn certificate(place: &Place) -> Result<Option<String>, String> {
    let port = match place.kind.as_str() {
        "synology" => nas::SYNOLOGY_PORT,
        "qnap" => nas::QNAP_PORT,
        _ => return Ok(None),
    };
    if !place.flag("own_certificate", false) || !place.text("cert_pin").is_empty() {
        return Ok(None);
    }
    let url = nas::base_url(place.text("server"), port).filter(|url| url.starts_with("https://")).ok_or("A certificate needs an https address")?;
    let (tx, rx) = mpsc::channel();
    let http = PinnedHttp::new(None, Box::new(move |pin| {
        let _ = tx.send(pin);
    })).map_err(|e| e.to_string())?;
    // Only the certificate is wanted, so what the page says does not matter.
    let _ = http.send(&Request::get(&url));
    rx.try_recv().map(|pin| Some(STANDARD.encode(pin))).map_err(|_| "The NAS could not be reached".to_owned())
}

/// Holds the NAS to a certificate from here on.
pub fn trust_certificate(place: &mut Place, pin: &str) {
    place.extra.insert("cert_pin".to_owned(), pin.into());
}

/// A certificate's SHA-256 the way browsers and the NAS's own settings write it.
pub fn certificate_text(pin: &str) -> String {
    let bytes = STANDARD.decode(pin).unwrap_or_default();
    bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

/// The copies at a place, newest first.
pub fn copies(place: &mut Place) -> Result<Vec<Stored>, String> {
    match run(place, Op::List)? {
        Done::Files(files) => Ok(backups::copies(files)),
        _ => Ok(Vec::new()),
    }
}

/// Reads one copy.
pub fn fetch(place: &mut Place, copy: &Stored) -> Result<Vec<u8>, String> {
    match run(place, Op::Read(copy))? {
        Done::Bytes(bytes) => Ok(bytes),
        _ => Err("The place answered with no file".to_owned()),
    }
}

/// The SFTP server's key this connection was shown, for checking against the server's own.
pub fn fingerprint(place: &Place) -> Option<String> {
    let key = place.text("host_key");
    (!key.is_empty()).then(|| wmpass_sinks::sftp::fingerprint(key)).flatten()
}

/// When a copy was made, and its size, for a list.
pub fn describe(copy: &Stored) -> String {
    let when = backups::made_at(&copy.name).unwrap_or_else(|| copy.name.clone());
    format!("{when}  {}", size(copy.size))
}

fn size(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    #[allow(clippy::cast_precision_loss)]
    let kb = bytes as f64 / 1024.0;
    if kb < 1024.0 { format!("{kb:.0} KB") } else { format!("{:.1} MB", kb / 1024.0) }
}

/// Where a restored vault goes when nobody says: the WM Pass app's folder, so the app opens
/// it too once it is installed here.
pub fn default_target() -> Option<PathBuf> {
    app_folder::default_root()
}

/// Whether a copy may go in `root`: beside the vaults in a folder kept as the app keeps its own, as
/// the app's own door does it, but not among files that are somebody's. A folder left by a wipe
/// looks like any other with a vault in it, so refusing one would refuse both.
pub fn may_go_in(root: &Path) -> bool {
    !app_folder::is_taken(root) || app_folder::is_app_folder(root)
}

/// Puts a copy's files in `root`, the way the desktop app keeps them, and says how many vault
/// files (vaults and decoys alike) it held. They go beside a vault that is there, and never over
/// one: a copy of that vault itself is refused.
pub fn install(root: &Path, bytes: &[u8]) -> Result<usize, String> {
    if !may_go_in(root) {
        return Err(format!("{} holds files that are not WM Pass's. Restore into another folder", root.join("vaults").display()));
    }
    if root.is_file() {
        return Err(format!("{} is a file; restore into a folder", root.display()));
    }
    let files = if backups::is_vault_file(bytes) {
        vec![backups::BundleFile { name: format!("vaults/{}", app_folder::new_name()?), bytes: bytes.to_vec() }]
    } else {
        backups::unbundle(bytes).ok_or("That is not a WM Pass backup")?
    };
    let placed = |file: &backups::BundleFile| {
        let mut path = root.to_owned();
        path.extend(file.name.split('/'));
        path
    };
    if files.iter().any(|f| !f.name.starts_with("blobs/") && std::fs::read(placed(f)).is_ok_and(|here| here != f.bytes)) {
        return Err(format!("That backup holds another copy of the vault in {}. Open the vault and merge the backup in, or restore into another folder", root.display()));
    }
    // Attachments first and vault files last, so a folder with a vault in it is a whole one.
    let mut ordered: Vec<&backups::BundleFile> = files.iter().filter(|f| !f.name.starts_with("vaults/")).collect();
    ordered.extend(files.iter().filter(|f| f.name.starts_with("vaults/")));
    for file in &ordered {
        app_folder::write(&placed(file), &file.bytes)?;
    }
    app_folder::cover_times(root)?;
    Ok(files.iter().filter(|f| f.name.starts_with("vaults/")).count())
}

/// Merges a file into the open vault: another copy of it, or a backup, which may hold several.
/// `merge` takes in one vault file and fails for one under another key. Attachments that came with
/// a copy that merged go to `blobs`, where one already there stays. Returns how many copies merged.
///
/// The file may hold other vaults and decoys, which look alike here, so nothing says which part of
/// it did not belong. The caller writes the vault afterwards.
pub fn merge_backup(file: &Path, blobs: &Path, mut merge: impl FnMut(&[u8]) -> Result<(), String>) -> Result<usize, String> {
    let bytes = store::read(file)?;
    let mut came: Vec<(String, Vec<u8>)> = Vec::new();
    let mut merged = 0;
    if backups::is_vault_file(&bytes) {
        merge(&bytes).map_err(|_| "That file is not a copy of this vault. Only copies of one vault merge")?;
        merged = 1;
        // Attachments of a vault file on its own are in a folder beside it.
        let beside = store::blob_dir(file);
        for entry in std::fs::read_dir(&beside).into_iter().flatten().flatten() {
            if let Some(name) = entry.file_name().to_str().filter(|_| beside != blobs && entry.path().is_file()) {
                came.push((name.to_owned(), store::read(&entry.path())?));
            }
        }
    } else {
        let files = backups::unbundle(&bytes).ok_or("That is not a WM Pass vault or backup")?;
        let mut ours = Vec::new();
        for file in &files {
            if let Some(name) = file.name.strip_prefix("vaults/").or_else(|| file.name.strip_prefix("linked/"))
                && merge(&file.bytes).is_ok()
            {
                ours.push(format!("blobs/{name}/"));
            }
        }
        merged += ours.len();
        if merged == 0 {
            return Err("That backup holds no copy of this vault. Only copies of one vault merge".to_owned());
        }
        for file in files {
            if let Some(name) = ours.iter().find_map(|prefix| file.name.strip_prefix(prefix.as_str())) {
                came.push((name.to_owned(), file.bytes));
            }
        }
    }
    for (name, sealed) in came {
        let path = blobs.join(&name);
        // Attachments sit side by side, so a name that leads elsewhere is not one.
        if !name.contains(['/', '\\']) && !name.contains("..") && !path.exists() {
            app_folder::write(&path, &sealed)?;
        }
    }
    Ok(merged)
}

// ---- The full-screen form ----

/// Where FTP that is encrypted from the first byte listens.
pub const FTPS_PORT: u16 = 990;

/// A line on the form.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    Kind,
    Url,
    User,
    Password,
    Endpoint,
    Region,
    Bucket,
    Prefix,
    AccessKey,
    SecretKey,
    Host,
    Port,
    Share,
    Domain,
    Export,
    Uid,
    Gid,
    Provider,
    Repository,
    Branch,
    Token,
    Path,
    /// A mailbox, or the folder in a cloud account.
    Named,
    Encryption,
    Certificate,
    KeyFile,
    Passphrase,
    HostKey,
    Into,
}

impl Field {
    pub fn label(self, kind: Kind) -> &'static str {
        match self {
            Self::Kind => "Kind",
            Self::Url => "Address",
            Self::User if matches!(kind, Kind::PCloud | Kind::Mega | Kind::ICloud) => "Email",
            Self::User => "User",
            Self::Password => "Password",
            Self::Endpoint => "Endpoint",
            Self::Region => "Region",
            Self::Bucket => "Bucket",
            Self::Prefix => "Prefix",
            Self::AccessKey => "Access key",
            Self::SecretKey => "Secret key",
            Self::Host => "Server",
            Self::Port => "Port",
            Self::Share => "Share",
            Self::Domain => "Domain",
            Self::Export => "Export",
            Self::Uid => "User id",
            Self::Gid => "Group id",
            Self::Provider => "Provider",
            Self::Repository => "Repository",
            Self::Branch => "Branch",
            Self::Token => "Access token",
            Self::Path if kind == Kind::Folder => "Folder",
            Self::Named if kind == Kind::Imap => "Mailbox",
            Self::Path | Self::Named => "Folder there",
            Self::Encryption => "Encryption",
            Self::Certificate => "Certificate",
            Self::KeyFile => "Private key",
            Self::Passphrase => "Passphrase",
            Self::HostKey => "Server's key",
            Self::Into => "Restore into",
        }
    }

    pub fn hint(self, kind: Kind) -> &'static str {
        match self {
            Self::Url => "https://dav.example.com/WM Pass",
            Self::User if kind == Kind::WebDav => "Empty if none",
            Self::Endpoint => "Empty for AWS",
            Self::Region => "us-east-1",
            Self::Prefix | Self::Domain => "Empty if none",
            Self::Host if kind == Kind::Synology => "nas.local or 192.168.1.20:5001",
            Self::Host if kind == Kind::Qnap => "nas.local or 192.168.1.20",
            Self::Host if kind == Kind::Git => "The provider's own if empty",
            Self::Port => match kind {
                Kind::Ftp => "21 if empty, 990 for implicit TLS",
                Kind::Smb => "445 if empty",
                Kind::Imap => "The usual one if empty",
                _ => "22 if empty",
            },
            Self::Export => "/srv/nfs",
            Self::Uid | Self::Gid => "1000 if empty",
            Self::Repository => "owner/repository",
            Self::Branch => "The default one if empty",
            Self::Path => match kind {
                Kind::Synology => "/home/Drive/WM Pass",
                Kind::Qnap => "/Public/WM Pass",
                Kind::Nfs | Kind::Git => "Empty if none",
                _ => "Where the copies are",
            },
            Self::Named if kind == Kind::Imap => "WM Pass backups if empty",
            Self::Named => "WM Pass if empty",
            Self::KeyFile => "Path to a key file, or empty",
            Self::Passphrase => "Empty if none",
            Self::HostKey => "From known_hosts, or empty to check it after",
            _ => "",
        }
    }

    pub fn secret(self) -> bool {
        matches!(self, Self::Password | Self::SecretKey | Self::Passphrase | Self::Token)
    }

    /// What a line that is turned rather than typed can be: what is kept, and its words.
    pub fn choices(self, kind: Kind) -> &'static [(&'static str, &'static str)] {
        match (self, kind) {
            (Self::Encryption, Kind::Ftp) => &[("", "TLS"), ("implicit", "Implicit TLS"), ("none", "None")],
            (Self::Encryption, Kind::Smb) => &[("", "Required"), ("none", "Not required")],
            (Self::Encryption, _) => &[("tls", "TLS"), ("starttls", "STARTTLS"), ("none", "None")],
            (Self::Certificate, _) => &[("", "From an authority"), ("own", "The NAS's own")],
            (Self::Provider, _) => &[("github", "GitHub"), ("gitlab", "GitLab"), ("gitea", "Gitea")],
            _ => &[],
        }
    }
}

/// What a person has to say yes to before going on.
#[derive(Debug)]
pub enum Trust {
    /// A NAS's own certificate, as its pin. Nothing has been sent to it.
    Certificate(String),
    /// An SFTP server's key, and the copies found with it.
    HostKey(Vec<Stored>),
}

/// Where the screen stands.
#[derive(Debug)]
pub enum Stage {
    Form,
    Busy(&'static str),
    /// A server nobody vouches for shows this fingerprint.
    Trust { what: Trust, fingerprint: String },
    /// The sign-in wants something more.
    Ask { need: Need, input: Input },
    Copies { list: Vec<Stored>, at: usize },
}

/// What came back from the thread.
enum Got {
    Certificate(Box<Place>, String),
    Needs(Box<Place>, Need),
    Copies(Box<Place>, Result<Vec<Stored>, String>),
    Restored(Box<Place>, Result<usize, String>),
}

/// Goes as far towards a place's copies as it can without asking: a certificate to be trusted
/// comes first, then the sign-in, then the list.
fn approach(kind: Kind, mut place: Box<Place>, step: &Value) -> Got {
    match certificate(&place) {
        Ok(Some(pin)) => return Got::Certificate(place, pin),
        Ok(None) => {}
        Err(problem) => return Got::Copies(place, Err(problem)),
    }
    if kind.signs_in() {
        match sign_in(&mut place, step) {
            Ok(Some(need)) => return Got::Needs(place, need),
            Ok(None) => {}
            Err(problem) => return Got::Copies(place, Err(problem)),
        }
    }
    let listed = copies(&mut place);
    Got::Copies(place, listed)
}

/// What a key did.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Stay,
    Close,
    /// The vault is in this folder now.
    Restored(PathBuf),
}

/// The restore screen's state.
pub struct RestoreUi {
    pub kind: Kind,
    pub focus: Field,
    /// What was typed, by line. A line is kept when the kind changes, for another that has it.
    typed: HashMap<Field, Input>,
    /// Where each line that is turned stands.
    turned: HashMap<Field, usize>,
    pub stage: Stage,
    pub error: Option<String>,
    place: Option<Box<Place>>,
    /// The copies listed, kept while one is restored so a failure can go back to them.
    listed: Vec<Stored>,
    job: Option<Receiver<Got>>,
    started: Instant,
}

impl std::fmt::Debug for RestoreUi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RestoreUi").field("kind", &self.kind).field("stage", &self.stage).finish_non_exhaustive()
    }
}

impl RestoreUi {
    /// A blank form, restoring into `into` unless changed.
    pub fn new(into: Option<PathBuf>) -> Self {
        let mut typed = HashMap::from([(Field::Region, Input::with("us-east-1"))]);
        if let Some(path) = into {
            typed.insert(Field::Into, Input::with(&path.to_string_lossy()));
        }
        let mut ui = Self {
            kind: Kind::WebDav,
            focus: Field::Kind,
            typed,
            turned: HashMap::new(),
            stage: Stage::Form,
            error: None,
            place: None,
            listed: Vec::new(),
            job: None,
            started: Instant::now(),
        };
        ui.open_lines();
        ui
    }

    /// The lines shown for the kind picked, in order.
    pub fn fields(&self) -> Vec<Field> {
        use Field::{
            AccessKey, Branch, Bucket, Certificate, Domain, Encryption, Endpoint, Export, Gid, Host, HostKey, Into, KeyFile, Named, Passphrase, Password, Path,
            Port, Prefix, Provider, Region, Repository, SecretKey, Share, Token, Uid, Url, User,
        };
        let mut out = vec![Field::Kind];
        out.extend(match self.kind {
            Kind::WebDav => vec![Url, User, Password],
            Kind::S3 => vec![Endpoint, Region, Bucket, Prefix, AccessKey, SecretKey],
            Kind::Sftp => vec![Host, Port, User, Path, Password, KeyFile, Passphrase, HostKey],
            Kind::Ftp => vec![Host, Port, Encryption, User, Password, Path],
            Kind::Smb => vec![Host, Port, Share, Domain, User, Password, Path, Encryption],
            Kind::Nfs => vec![Host, Export, Path, Uid, Gid],
            Kind::Synology | Kind::Qnap => vec![Host, User, Password, Path, Certificate],
            Kind::Git => vec![Provider, Host, Repository, Branch, Path, Token],
            Kind::Imap => vec![Host, Port, Encryption, User, Password, Named],
            Kind::PCloud | Kind::Mega | Kind::ICloud | Kind::Proton => vec![User, Password, Named],
            Kind::Folder => vec![Path],
        });
        out.push(Into);
        out
    }

    /// What to know about the kind picked before going on.
    pub fn note(&self) -> Option<&'static str> {
        Some(match self.kind {
            Kind::Sftp => "Without the server's key here, your sign-in goes to whatever server answers first, and you check its key after.",
            Kind::Ftp if self.chosen(Field::Encryption) == "none" => "Plain FTP sends the password as text.",
            Kind::Imap if self.chosen(Field::Encryption) == "none" => "Without TLS the password crosses the network as text.",
            Kind::Smb if self.chosen(Field::Encryption) == "none" => "An older server may then sign what it sends without encrypting it.",
            Kind::Nfs => "NFS without Kerberos takes these ids on trust and does not encrypt. Use it on a network you control.",
            Kind::Synology | Kind::Qnap if self.chosen(Field::Certificate) == "own" => "You are shown its certificate to check before your password is sent.",
            Kind::Git => "The token needs access to this repository and nothing else.",
            Kind::ICloud => "Apple asks for a code from one of your devices.",
            _ => return None,
        })
    }

    /// The text box of a line that is typed.
    pub fn input(&self, field: Field) -> Option<&Input> {
        self.typed.get(&field).filter(|_| field != Field::Kind && field.choices(self.kind).is_empty())
    }

    /// Which of its choices a line that is turned is at.
    pub fn choice(&self, field: Field) -> usize {
        self.turned.get(&field).copied().unwrap_or(0).min(field.choices(self.kind).len().saturating_sub(1))
    }

    fn chosen(&self, field: Field) -> &'static str {
        field.choices(self.kind).get(self.choice(field)).map_or("", |(value, _)| value)
    }

    fn text(&self, field: Field) -> &str {
        self.typed.get(&field).map_or("", Input::text)
    }

    /// Gives every line of the kind picked its box.
    fn open_lines(&mut self) {
        for field in self.fields() {
            self.typed.entry(field).or_default();
        }
    }

    fn step(&mut self, by: isize) {
        let fields = self.fields();
        let at = fields.iter().position(|f| *f == self.focus).unwrap_or(0);
        let len = fields.len().cast_signed();
        self.focus = fields[(at.cast_signed() + by).rem_euclid(len).cast_unsigned()];
    }

    /// Turns the line the cursor is on, if it is one that turns.
    fn turn(&mut self, by: isize) -> bool {
        let round = |at: usize, len: usize| (at.cast_signed() + by).rem_euclid(len.cast_signed()).cast_unsigned();
        if self.focus == Field::Kind {
            let at = Kind::ALL.iter().position(|k| *k == self.kind).unwrap_or(0);
            self.kind = Kind::ALL[round(at, Kind::ALL.len())];
            // One kind's ways to encrypt are not another's.
            self.turned.remove(&Field::Encryption);
            self.open_lines();
        } else {
            let len = self.focus.choices(self.kind).len();
            if len == 0 {
                return false;
            }
            self.turned.insert(self.focus, round(self.choice(self.focus), len));
        }
        self.error = None;
        true
    }

    /// A frame of a small spinner.
    pub fn spinner(&self) -> &'static str {
        const FRAMES: [&str; 4] = ["◐", "◓", "◑", "◒"];
        FRAMES[(self.started.elapsed().as_millis() / 250 % 4) as usize]
    }

    /// The form as a place, or what is missing.
    fn spot(&self) -> Result<(Spot, Secrets), String> {
        let text = |field: Field| self.text(field).trim().to_owned();
        let need = |field: Field| {
            if self.text(field).trim().is_empty() { Err(format!("Type the {}", field.label(self.kind).to_lowercase())) } else { Ok(()) }
        };
        let needed: &[Field] = match self.kind {
            Kind::WebDav => &[Field::Url],
            Kind::S3 => &[Field::Bucket, Field::AccessKey, Field::SecretKey],
            Kind::Sftp | Kind::Ftp => &[Field::Host, Field::User],
            Kind::Smb => &[Field::Host, Field::Share, Field::User],
            Kind::Nfs => &[Field::Host, Field::Export],
            Kind::Synology | Kind::Qnap | Kind::Imap => &[Field::Host, Field::User, Field::Password],
            Kind::Git => &[Field::Repository, Field::Token],
            Kind::PCloud | Kind::Mega | Kind::ICloud | Kind::Proton => &[Field::User, Field::Password],
            Kind::Folder => &[Field::Path],
        };
        needed.iter().try_for_each(|field| need(*field))?;
        if self.kind == Kind::Sftp && self.text(Field::Password).is_empty() && self.text(Field::KeyFile).trim().is_empty() {
            return Err("Type a password, or the path to a private key".to_owned());
        }
        if self.kind == Kind::Git && !self.text(Field::Repository).contains('/') {
            return Err("The repository is its owner and name, as owner/repository".to_owned());
        }
        if text(Field::Into).is_empty() {
            return Err("Type the folder to restore into".to_owned());
        }
        let shown = self.fields();
        // A line left from another kind says nothing here.
        let number = |field: Field, what: &str| match text(field) {
            typed if typed.is_empty() || !shown.contains(&field) => Ok(None),
            typed => typed.parse::<u32>().map(Some).map_err(|_| format!("The {what} is a number")),
        };
        let port = number(Field::Port, "port")?.map_or(Ok(0), |n| u16::try_from(n).map_err(|_| "The port is at most 65535".to_owned()))?;
        let mut extra = Map::new();
        let mut put = |key: &str, value: Value| {
            extra.insert(key.to_owned(), value);
        };
        match self.kind {
            Kind::Ftp => {
                put("security", self.chosen(Field::Encryption).into());
                put("secure", (self.chosen(Field::Encryption) != "none").into());
            }
            Kind::Smb => {
                put("share", text(Field::Share).into());
                put("domain", text(Field::Domain).into());
                put("encrypt", (self.chosen(Field::Encryption) != "none").into());
            }
            Kind::Nfs => {
                put("export", text(Field::Export).into());
                put("uid", number(Field::Uid, "user id")?.unwrap_or(1000).into());
                put("gid", number(Field::Gid, "group id")?.unwrap_or(1000).into());
            }
            Kind::Synology | Kind::Qnap => {
                put("server", text(Field::Host).into());
                put("own_certificate", (self.chosen(Field::Certificate) == "own").into());
            }
            Kind::Git => {
                put("provider", self.chosen(Field::Provider).into());
                put("server", text(Field::Host).into());
                put("repository", text(Field::Repository).into());
                put("branch", text(Field::Branch).into());
            }
            Kind::Imap => {
                put("security", self.chosen(Field::Encryption).into());
                put("folder", text(Field::Named).into());
            }
            Kind::PCloud | Kind::Mega | Kind::ICloud | Kind::Proton => put("folder", text(Field::Named).into()),
            Kind::WebDav | Kind::S3 | Kind::Sftp | Kind::Folder => {}
        }
        let private_key = match self.text(Field::KeyFile).trim() {
            path if path.is_empty() || self.kind != Kind::Sftp => Zeroizing::new(String::new()),
            path => {
                let bytes = Zeroizing::new(crate::store::read(&crate::store::expand(path))?);
                Zeroizing::new(String::from_utf8(bytes.to_vec()).map_err(|_| "That key file is not text".to_owned())?)
            }
        };
        let spot = Spot {
            kind: self.kind,
            url: text(Field::Url),
            user: if self.kind == Kind::WebDav { self.text(Field::User).to_owned() } else { text(Field::User) },
            endpoint: text(Field::Endpoint),
            region: text(Field::Region),
            bucket: text(Field::Bucket),
            prefix: text(Field::Prefix),
            access_key: text(Field::AccessKey),
            virtual_host: false,
            host: text(Field::Host),
            port: if port == 0 && self.kind == Kind::Ftp && self.chosen(Field::Encryption) == "implicit" { FTPS_PORT } else { port },
            path: text(Field::Path),
            host_key: text(Field::HostKey),
            extra,
        };
        let password = match self.kind {
            Kind::S3 => Field::SecretKey,
            Kind::Git => Field::Token,
            _ => Field::Password,
        };
        let secrets = Secrets {
            password: Zeroizing::new(self.text(password).to_owned()),
            private_key,
            key_passphrase: Zeroizing::new(self.text(Field::Passphrase).to_owned()),
        };
        Ok((spot, secrets))
    }

    /// Looks for the copies.
    fn connect(&mut self) {
        match self.spot() {
            Ok((spot, secrets)) => self.approach(Box::new(spot.place(&secrets)), json!({}), "Looking for copies…"),
            Err(problem) => self.error = Some(problem),
        }
    }

    /// Goes on towards the copies, on a thread of its own.
    fn approach(&mut self, place: Box<Place>, step: Value, what: &'static str) {
        let kind = self.kind;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(approach(kind, place, &step));
        });
        self.begin(rx, what);
    }

    /// Reads the copy picked and puts it in place, on a thread of its own.
    fn restore(&mut self, list: Vec<Stored>, at: usize) {
        let Some(copy) = list.get(at).cloned() else { return };
        let Some(mut place) = self.place.take() else { return };
        self.listed = list;
        let root = crate::store::expand(self.text(Field::Into).trim());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let done = fetch(&mut place, &copy).and_then(|bytes| install(&root, &bytes));
            let _ = tx.send(Got::Restored(place, done));
        });
        self.begin(rx, "Restoring…");
    }

    fn begin(&mut self, job: Receiver<Got>, what: &'static str) {
        self.error = None;
        self.job = Some(job);
        self.started = Instant::now();
        self.stage = Stage::Busy(what);
    }

    /// Takes in what the thread said. Returns the folder once a vault is in it.
    pub fn tick(&mut self) -> Option<PathBuf> {
        let got = self.job.as_ref()?.try_recv().ok()?;
        self.job = None;
        match got {
            Got::Certificate(place, pin) => {
                self.place = Some(place);
                self.stage = Stage::Trust { fingerprint: certificate_text(&pin), what: Trust::Certificate(pin) };
                None
            }
            Got::Needs(place, need) => {
                self.place = Some(place);
                self.stage = Stage::Ask { need, input: Input::new() };
                None
            }
            Got::Copies(place, listed) => {
                self.error = None;
                let server_key = fingerprint(&place).filter(|_| self.text(Field::HostKey).trim().is_empty());
                self.place = Some(place);
                match listed {
                    Ok(list) if list.is_empty() => {
                        self.stage = Stage::Form;
                        self.error = Some("No WM Pass backups there. Check the address or folder".to_owned());
                    }
                    Ok(list) => {
                        self.stage = match server_key {
                            Some(fingerprint) => Stage::Trust { what: Trust::HostKey(list), fingerprint },
                            None => Stage::Copies { list, at: 0 },
                        };
                    }
                    Err(problem) => {
                        self.stage = Stage::Form;
                        self.error = Some(problem);
                    }
                }
                None
            }
            Got::Restored(place, done) => {
                self.place = Some(place);
                match done {
                    Ok(_) => {
                        self.wipe();
                        return Some(crate::store::expand(self.text(Field::Into).trim()));
                    }
                    Err(problem) => {
                        let list = std::mem::take(&mut self.listed);
                        self.stage = if list.is_empty() { Stage::Form } else { Stage::Copies { list, at: 0 } };
                        self.error = Some(problem);
                    }
                }
                None
            }
        }
    }

    /// Whether the thread is still at work.
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Clears every secret on the form.
    pub fn wipe(&mut self) {
        for (field, input) in &mut self.typed {
            if field.secret() {
                input.clear();
            }
        }
        self.place = None;
    }

    /// Applies a key.
    pub fn key(&mut self, key: KeyEvent) -> Outcome {
        if let Stage::Copies { list, at } = &mut self.stage {
            match key.code {
                KeyCode::Up | KeyCode::Char('k') => *at = at.saturating_sub(1),
                KeyCode::Down | KeyCode::Char('j') => *at = (*at + 1).min(list.len().saturating_sub(1)),
                KeyCode::Enter => {
                    let (list, at) = (std::mem::take(list), *at);
                    self.restore(list, at);
                }
                KeyCode::Esc => {
                    self.error = None;
                    self.stage = Stage::Form;
                }
                _ => {}
            }
            return Outcome::Stay;
        }
        if let Stage::Trust { what, .. } = &mut self.stage {
            match (what, key.code) {
                (Trust::Certificate(pin), KeyCode::Char('y' | 'Y')) => {
                    let pin = std::mem::take(pin);
                    if let Some(mut place) = self.place.take() {
                        trust_certificate(&mut place, &pin);
                        self.approach(place, json!({}), "Signing in…");
                    }
                }
                (Trust::HostKey(list), KeyCode::Char('y' | 'Y')) => {
                    let list = std::mem::take(list);
                    self.stage = Stage::Copies { list, at: 0 };
                }
                (what, KeyCode::Char('n' | 'N') | KeyCode::Esc) => {
                    self.error = Some(match what {
                        Trust::Certificate(_) => "Not trusted. Your password was not sent".to_owned(),
                        Trust::HostKey(_) => "Not trusted. That server was given your sign-in, so change it if the server is not yours".to_owned(),
                    });
                    self.place = None;
                    self.stage = Stage::Form;
                }
                _ => {}
            }
            return Outcome::Stay;
        }
        if let Stage::Ask { need, input } = &mut self.stage {
            match key.code {
                KeyCode::Esc => {
                    self.place = None;
                    self.stage = Stage::Form;
                }
                KeyCode::Enter => {
                    if input.is_empty() && !matches!(need, Need::Approval { .. }) {
                        return Outcome::Stay;
                    }
                    let step = need.step(input.text());
                    if let Some(place) = self.place.take() {
                        self.approach(place, step, "Signing in…");
                    }
                }
                _ if matches!(need, Need::Approval { .. }) => {}
                _ => {
                    input.key(key);
                }
            }
            return Outcome::Stay;
        }
        if let Stage::Busy(_) = self.stage {
            if key.code == KeyCode::Esc {
                // The thread finishes on its own; what it says is no longer listened to.
                self.job = None;
                self.stage = Stage::Form;
            }
            return Outcome::Stay;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => {
                self.wipe();
                return Outcome::Close;
            }
            KeyCode::Left if self.turn(-1) => {}
            KeyCode::Right | KeyCode::Char(' ') if self.turn(1) => {}
            KeyCode::Tab | KeyCode::Down => self.step(1),
            KeyCode::BackTab | KeyCode::Up => self.step(-1),
            KeyCode::Char('s') if ctrl => self.connect(),
            KeyCode::Enter => {
                if self.fields().last() == Some(&self.focus) {
                    self.connect();
                } else {
                    self.step(1);
                }
            }
            _ => {
                let focus = self.focus;
                let turns = focus == Field::Kind || !focus.choices(self.kind).is_empty();
                if let Some(input) = self.typed.get_mut(&focus).filter(|_| !turns)
                    && input.key(key) == crate::input::Edit::Changed
                {
                    self.error = None;
                }
            }
        }
        Outcome::Stay
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wmpass_sinks::backups::{BundleFile, bundle};

    fn copy(files: &[(&str, &[u8])]) -> Vec<u8> {
        bundle(&files.iter().map(|(name, bytes)| BundleFile { name: (*name).to_owned(), bytes: bytes.to_vec() }).collect::<Vec<_>>())
    }

    #[test]
    fn a_copy_lands_as_the_app_keeps_it() {
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path().join("app");
        let bytes = copy(&[("vaults/aa", b"WMPV vault"), ("vaults/bb", b"WMPV decoy"), ("blobs/aa/f1", b"sealed")]);
        assert_eq!(install(&root, &bytes), Ok(2));
        assert!(app_folder::is_app_folder(&root));
        assert_eq!(app_folder::names(&root).expect("names"), ["aa", "bb"]);
        assert_eq!(std::fs::read(root.join("blobs/aa/f1")).expect("blob"), b"sealed");

        // Another vault goes beside it, and a changed copy of it does not go over it.
        assert_eq!(install(&root, &copy(&[("vaults/cc", b"WMPV other")])), Ok(1));
        assert_eq!(app_folder::names(&root).expect("names"), ["aa", "bb", "cc"]);
        let over = install(&root, &copy(&[("vaults/dd", b"WMPV new"), ("vaults/aa", b"WMPV older")])).expect_err("over the first");
        assert!(over.contains("another copy"), "{over}");
        assert_eq!(std::fs::read(root.join("vaults/aa")).expect("vault"), b"WMPV vault");
        assert!(!root.join("vaults/dd").exists());

        // A folder of somebody's own that happens to have the name.
        let mine = dir.path().join("mine");
        app_folder::write(&mine.join("vaults/notes.txt"), b"mine").expect("write");
        assert!(install(&mine, &bytes).expect_err("among other files").contains("not WM Pass's"));
    }

    #[test]
    fn a_lone_vault_file_or_something_else() {
        let dir = tempfile::tempdir().expect("dir");
        assert_eq!(install(&dir.path().join("one"), b"WMPV a lone vault"), Ok(1));
        assert_eq!(install(&dir.path().join("two"), b"PK not really"), Err("That is not a WM Pass backup".to_owned()));
        assert!(!dir.path().join("two/vaults").exists());
    }

    #[test]
    fn a_folder_place_lists_only_copies_newest_first_and_reads_one() {
        let dir = tempfile::tempdir().expect("dir");
        for name in ["wmpass-backup-20260101-000000.wmbackup", "wmpass-backup-20261104-093000.wmbackup", "phone.wmsync"] {
            std::fs::write(dir.path().join(name), name).expect("write");
        }
        let spot = Spot { kind: Kind::Folder, path: dir.path().to_string_lossy().into_owned(), ..Spot::default() };
        let mut place = spot.place(&Secrets::default());
        let found = copies(&mut place).expect("list");
        let names: Vec<&str> = found.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["wmpass-backup-20261104-093000.wmbackup", "wmpass-backup-20260101-000000.wmbackup"]);
        assert_eq!(fetch(&mut place, &found[0]).expect("read"), found[0].name.as_bytes());
        assert!(describe(&found[0]).starts_with("2026-11-04 09:30 UTC"));
    }

    #[test]
    fn each_kind_is_read_the_way_the_sinks_expect() {
        let secrets = Secrets { password: Zeroizing::new("pw".into()), ..Secrets::default() };
        let s3 = Spot { kind: Kind::S3, bucket: " b ".into(), prefix: "/p".into(), access_key: "AK".into(), ..Spot::default() }.place(&secrets);
        assert_eq!((s3.kind.as_str(), s3.bucket.as_str(), s3.prefix.as_str(), s3.region.as_str()), ("s3", "b", "p", "us-east-1"));
        assert_eq!((s3.secret_key.as_str(), s3.password.as_str()), ("pw", ""));
        assert!(s3.flag("path_style", false));
        let sftp = Spot { kind: Kind::Sftp, host: "nas".into(), user: "me".into(), ..Spot::default() }.place(&secrets);
        assert_eq!((sftp.text("host"), sftp.number("port"), sftp.password.as_str()), ("nas", Some(22), "pw"));
    }

    #[test]
    fn the_form_asks_for_what_each_kind_needs() {
        let mut ui = RestoreUi::new(Some(PathBuf::from("/tmp/x")));
        assert_eq!(ui.fields(), [Field::Kind, Field::Url, Field::User, Field::Password, Field::Into]);
        ui.key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        assert_eq!(ui.kind, Kind::S3);
        ui.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
        assert_eq!(ui.error.as_deref(), Some("Type the bucket"));
        assert!(matches!(ui.stage, Stage::Form));
        ui.key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        ui.key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        assert_eq!(ui.kind, Kind::Folder);
        assert_eq!(ui.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)), Outcome::Close);
    }

    fn press(ui: &mut RestoreUi, code: KeyCode) -> Outcome {
        ui.key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    /// A form with the kind picked and these lines typed.
    fn filled(kind: Kind, lines: &[(Field, &str)]) -> RestoreUi {
        let mut ui = RestoreUi::new(Some(PathBuf::from("/tmp/x")));
        while ui.kind != kind {
            press(&mut ui, KeyCode::Right);
        }
        for (field, text) in lines {
            ui.focus = *field;
            text.chars().for_each(|c| drop(press(&mut ui, KeyCode::Char(c))));
        }
        ui
    }

    fn placed(ui: &RestoreUi) -> Place {
        let (spot, secrets) = ui.spot().expect("whole");
        spot.place(&secrets)
    }

    #[test]
    fn every_kind_the_sinks_reach_without_a_browser_is_here() {
        let browser = ["drive", "dropbox", "onedrive", "box"];
        let mut ours: Vec<&str> = Kind::ALL.iter().map(|k| k.key()).collect();
        let mut theirs: Vec<&str> = places::kinds().into_iter().filter(|k| !browser.contains(k)).collect();
        ours.sort_unstable();
        theirs.sort_unstable();
        assert_eq!(ours, theirs);
        for kind in Kind::ALL {
            let ui = filled(kind, &[]);
            assert!(ui.spot().is_err(), "{kind:?} asks for something");
            assert!(ui.fields().iter().all(|f| *f == Field::Kind || !f.choices(kind).is_empty() || ui.input(*f).is_some()), "{kind:?}");
        }
    }

    #[test]
    fn the_form_says_what_the_settings_page_would() {
        let mut ftp = filled(Kind::Ftp, &[(Field::Host, "nas"), (Field::User, "me"), (Field::Password, "p w")]);
        let place = placed(&ftp);
        assert_eq!((place.kind.as_str(), place.text("host"), place.password.as_str(), place.number("port")), ("ftp", "nas", "p w", None));
        assert!(place.flag("secure", false));
        ftp.focus = Field::Encryption;
        press(&mut ftp, KeyCode::Right);
        assert_eq!((placed(&ftp).text("security").to_owned(), placed(&ftp).number("port")), ("implicit".to_owned(), Some(990)));
        press(&mut ftp, KeyCode::Right);
        assert!(!placed(&ftp).flag("secure", true));
        assert!(ftp.note().expect("a warning").contains("as text"));

        let smb = placed(&filled(Kind::Smb, &[(Field::Host, "nas"), (Field::Share, "home"), (Field::Domain, "WG"), (Field::User, "me"), (Field::Port, "4450")]));
        assert_eq!((smb.text("share"), smb.text("domain"), smb.number("port"), smb.flag("encrypt", false)), ("home", "WG", Some(4450), true));

        let nfs = placed(&filled(Kind::Nfs, &[(Field::Host, "nas"), (Field::Export, "/srv"), (Field::Gid, "0")]));
        assert_eq!((nfs.text("export"), nfs.number("uid"), nfs.number("gid")), ("/srv", Some(1000), Some(0)));

        let git = placed(&filled(Kind::Git, &[(Field::Repository, "me/copies"), (Field::Token, "tok")]));
        assert_eq!((git.text("provider"), git.text("repository"), git.text("token"), git.password.as_str()), ("github", "me/copies", "tok", ""));

        let mail = placed(&filled(Kind::Imap, &[(Field::Host, "imap.example.com"), (Field::User, "me"), (Field::Password, "pw")]));
        assert_eq!((mail.text("security"), mail.number("port"), mail.text("folder")), ("tls", None, ""));

        let mut nas = filled(Kind::Synology, &[(Field::Host, "nas.local"), (Field::User, "me"), (Field::Password, "pw"), (Field::Path, "/home/x")]);
        assert_eq!((placed(&nas).text("server").to_owned(), placed(&nas).flag("own_certificate", true)), ("nas.local".to_owned(), false));
        nas.focus = Field::Certificate;
        press(&mut nas, KeyCode::Char(' '));
        assert!(placed(&nas).flag("own_certificate", false));
        // A port typed for another kind is not the NAS's, and stays out of its way.
        nas.typed.insert(Field::Port, Input::with("not a port"));
        assert!(nas.spot().is_ok());
    }

    #[test]
    fn a_server_key_comes_from_a_known_hosts_line() {
        for typed in ["ssh-ed25519 AAAAC3Nz", " nas.local,192.168.1.2 ssh-ed25519 AAAAC3Nz\n", "ssh-ed25519 AAAAC3Nz root@nas"] {
            assert_eq!(bare_key(typed), "ssh-ed25519 AAAAC3Nz", "{typed}");
        }
        assert_eq!(bare_key(""), "");
    }

    /// Hands the form what its thread would have found.
    fn found(ui: &mut RestoreUi, got: Got) {
        let (tx, rx) = mpsc::channel();
        assert!(tx.send(got).is_ok());
        ui.begin(rx, "Looking for copies…");
        ui.tick();
    }

    #[test]
    fn a_nas_certificate_is_asked_about_before_the_password_goes() {
        let mut ui = filled(Kind::Qnap, &[(Field::Host, "127.0.0.1:1"), (Field::User, "me"), (Field::Password, "pw")]);
        ui.focus = Field::Certificate;
        press(&mut ui, KeyCode::Right);
        let place = placed(&ui);
        assert_eq!(certificate(&place), Err("The NAS could not be reached".to_owned()));
        let pin = STANDARD.encode([0xab; 32]);
        for answer in [KeyCode::Enter, KeyCode::Char('n')] {
            found(&mut ui, Got::Certificate(Box::new(place.clone()), pin.clone()));
            let Stage::Trust { fingerprint, .. } = &ui.stage else { panic!("{:?}", ui.stage) };
            assert!(fingerprint.starts_with("AB:AB:") && fingerprint.len() == 95, "{fingerprint}");
            press(&mut ui, answer);
        }
        assert!(matches!(ui.stage, Stage::Form));
        assert_eq!(ui.error.as_deref(), Some("Not trusted. Your password was not sent"));

        found(&mut ui, Got::Certificate(Box::new(place), pin.clone()));
        press(&mut ui, KeyCode::Enter);
        assert!(matches!(ui.stage, Stage::Trust { .. }), "Enter alone does not trust it");
        press(&mut ui, KeyCode::Char('y'));
        assert!(ui.busy());
        let mut trusted = placed(&ui);
        trust_certificate(&mut trusted, &pin);
        assert_eq!(certificate(&trusted), Ok(None), "asked once");
    }

    #[test]
    fn an_ssh_server_is_checked_before_a_copy_is_taken_from_it() {
        let copies = || Ok(vec![Stored { id: "a".into(), name: "wmpass-backup-20260101-000000.wmbackup".into(), size: 3 }]);
        let key = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGJ5dGVzYnl0ZXNieXRlc2J5dGVzYnl0ZXNieXRlc2J5";
        let mut ui = filled(Kind::Sftp, &[(Field::Host, "nas"), (Field::User, "me"), (Field::Password, "pw")]);
        let mut place = placed(&ui);
        place.extra.insert("host_key".into(), key.into());
        found(&mut ui, Got::Copies(Box::new(place.clone()), copies()));
        assert!(matches!(ui.stage, Stage::Trust { what: Trust::HostKey(_), .. }), "{:?}", ui.stage);
        press(&mut ui, KeyCode::Char('n'));
        assert!(ui.error.as_deref().is_some_and(|e| e.contains("given your sign-in")), "{:?}", ui.error);
        found(&mut ui, Got::Copies(Box::new(place.clone()), copies()));
        press(&mut ui, KeyCode::Char('y'));
        assert!(matches!(&ui.stage, Stage::Copies { list, .. } if list.len() == 1));

        // With the key given, a server that shows another was refused before this.
        press(&mut ui, KeyCode::Esc);
        ui.typed.insert(Field::HostKey, Input::with(key));
        assert_eq!(placed(&ui).text("host_key"), key);
        found(&mut ui, Got::Copies(Box::new(place), copies()));
        assert!(matches!(ui.stage, Stage::Copies { .. }));
    }

    #[test]
    fn a_sign_in_asks_for_what_it_still_wants() {
        let mut place = Place { kind: "proton".into(), password: "pw".into(), ..Place::default() };
        let code = signed(&mut place, json!({"needs": "code", "pending": "p1"})).expect("a step").expect("a need");
        assert_eq!(code.step("123456"), json!({"code": "123456", "pending": "p1"}));
        let mailbox = signed(&mut place, json!({"needs": "mailbox_password"})).expect("a step").expect("a need");
        assert_eq!(mailbox.step("second"), json!({"mailbox_password": "second"}));
        let approval = signed(&mut place, json!({"needs": "approval", "pending": "p2"})).expect("a step").expect("a need");
        assert_eq!(approval.step(""), json!({"pending": "p2"}));
        assert!(signed(&mut place, json!({"needs": "captcha"})).unwrap_err().contains("CAPTCHA"));
        assert_eq!(signed(&mut place, json!({"extra": {"uid": "u"}})), Ok(None));
        assert_eq!(place.text("uid"), "u");
    }
}
