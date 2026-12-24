//! `wmpass`: scripting access to vault files, and the harness for integration tests.
//! With no subcommand, in a terminal, it opens the full-screen app instead.
//!
//! The password is read from the terminal. `WMPASS_PASSWORD` exists for tests and
//! scripts, and anything else running as the same user can read a process's
//! environment, so it is not for everyday use.

mod access;
mod ask;
mod file;
mod items;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use clap::{Parser, Subcommand};
use wmpass_core::crypto::KdfParams;
use wmpass_core::format::{KdfConfig, SlotAction};
use wmpass_core::generator::{self, PassphraseSpec, PasswordSpec, Recipe};
use wmpass_core::strength::{self, Strength, Winner};
use wmpass_core::vault::Vault;
use wmpass_core::{Secret, io};

use file::{blob_dir, open, open_to_change, read_file, write_atomic, write_blob, write_new};

#[derive(Parser)]
#[command(
    name = "wmpass",
    version,
    about = "WM Pass vaults from the command line"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Open the full-screen app. Running `wmpass` alone in a terminal does the same.
    #[cfg(feature = "tui")]
    Tui {
        /// Vault file. The last one opened if left out.
        vault: Option<PathBuf>,
    },
    /// Get a vault you already have from another device on this network. Shows a QR code for a
    /// phone to scan, or compares six digits with a computer.
    #[cfg(feature = "tui")]
    Join {
        /// Where to keep it. Must not exist yet.
        vault: PathBuf,
    },
    /// Bring a vault onto this computer from a place its backups are kept: a server, a NAS, a
    /// cloud account, a Git repository, a mailbox or a folder. Lists the copies there, newest
    /// first, and restores the one picked. Passwords and keys are asked for, never taken as flags.
    #[cfg(feature = "tui")]
    Restore {
        #[command(subcommand)]
        from: Source,
        /// Folder to keep it in, which must not hold a vault yet. The WM Pass app's folder on
        /// this computer if left out.
        #[arg(long, global = true)]
        into: Option<PathBuf>,
        /// Take the newest copy without asking.
        #[arg(long, global = true)]
        latest: bool,
        /// Only list the copies.
        #[arg(long, global = true)]
        list: bool,
    },
    /// Send a vault to a new device on this network that is waiting to join.
    #[cfg(feature = "tui")]
    AddDevice {
        /// Vault file.
        vault: PathBuf,
        /// The text under the new device's QR code. Without it, the device is found on the
        /// network and six digits are compared.
        #[arg(long)]
        code: Option<String>,
    },
    /// Create a vault file.
    Create {
        /// Path of the new file.
        vault: PathBuf,
        /// Display name.
        #[arg(long, default_value = "Personal")]
        name: String,
        /// Take a password that is easy to guess.
        #[arg(long)]
        weak: bool,
    },
    /// Rename a vault, on this device. Each device keeps its own name for it.
    Rename {
        /// Vault file.
        vault: PathBuf,
        /// New name.
        name: String,
    },
    /// Change the vault password that is typed to open it. A key file it needs is still needed.
    Password {
        /// Vault file.
        vault: PathBuf,
        /// Give the vault a new key too, so that no copy of it written from now on opens with
        /// anything that opened it before. Every other way in has to be added again.
        #[arg(long)]
        rekey: bool,
        /// Take a password that is easy to guess.
        #[arg(long)]
        weak: bool,
    },
    /// List, add or remove what opens the vault.
    Slots {
        #[command(subcommand)]
        what: Slots,
    },
    /// List entries, optionally filtered by a search query.
    Ls {
        /// Vault file.
        vault: PathBuf,
        /// Search query, such as `tag:work has:otp`, `folder:Home` or `weak`.
        query: Option<String>,
    },
    /// Show one entry. Secrets stay hidden unless asked for.
    Show {
        /// Vault file.
        vault: PathBuf,
        /// Entry id or exact title.
        entry: String,
        /// Print the password and other secrets as well.
        #[arg(long)]
        reveal: bool,
        /// Print one value and nothing else: a field such as `username` or `password`, `title`,
        /// `url`, `notes`, `tags`, `folder`, or the name of a field you added.
        #[arg(long, value_name = "KEY")]
        field: Option<String>,
    },
    /// Add an item. A login's password comes from the generator unless it is given.
    Add {
        /// Vault file.
        vault: PathBuf,
        /// Title.
        title: String,
        /// What it is: `login`, `note`, `card`, `identity`, `otp`, `ssh`, `api`, `database`,
        /// `license`, `recovery`, `wifi` or `document`.
        #[arg(long, default_value = "login")]
        kind: String,
        /// Set a field, as key=value. Also takes `title`, `tags` with commas between them, and
        /// `folder`. Secret fields are refused here.
        #[arg(long, value_name = "KEY=VALUE")]
        set: Vec<String>,
        /// Ask for a secret field, such as `password`, `notes` or `otp`. Without a terminal it
        /// is read from stdin: all of it for one field, a line each for more.
        #[arg(long, value_name = "KEY")]
        secret: Vec<String>,
        /// Username.
        #[arg(long)]
        username: Option<String>,
        /// Address. One without `http://` or `https://` is saved with `https://`.
        #[arg(long)]
        url: Option<String>,
        /// Read the password from stdin rather than generating one.
        #[arg(long)]
        password_stdin: bool,
        /// Attach a one-time code from an otpauth link. The link is a secret, so `--secret otp`,
        /// which asks for it, is better at a shell that keeps its history.
        #[arg(long)]
        otp: Option<String>,
    },
    /// Change an entry. A password that is replaced stays among its earlier values.
    Edit {
        /// Vault file.
        vault: PathBuf,
        /// Entry id or exact title.
        entry: String,
        /// Set a field, as key=value. Also takes `title`, `tags` with commas between them, and
        /// `folder`. Secret fields are refused here.
        #[arg(long, value_name = "KEY=VALUE")]
        set: Vec<String>,
        /// Ask for a secret field, such as `password`, `notes` or `otp`. Without a terminal it
        /// is read from stdin: all of it for one field, a line each for more.
        #[arg(long, value_name = "KEY")]
        secret: Vec<String>,
        /// Add an address to a login.
        #[arg(long)]
        url: Vec<String>,
    },
    /// Move an entry to the trash.
    Rm {
        /// Vault file.
        vault: PathBuf,
        /// Entry id or exact title.
        entry: String,
    },
    /// Bring an entry back from the trash.
    RestoreItem {
        /// Vault file.
        vault: PathBuf,
        /// Entry id or exact title.
        entry: String,
    },
    /// Print the current one-time code of an entry. A counter-based code is used up by this, so
    /// the next one comes next time.
    Otp {
        /// Vault file.
        vault: PathBuf,
        /// Entry id or exact title.
        entry: String,
    },
    /// Generate a password without touching any vault.
    Gen(Gen),
    /// Rate a password read from stdin.
    Strength {
        /// Read a second one, and say which is harder to guess.
        #[arg(long)]
        compare: bool,
    },
    /// Print the health report.
    Health {
        /// Vault file.
        vault: PathBuf,
        /// Also count what the vault's Health settings leave out: ignored items, logins on the
        /// local network and hidden checks.
        #[arg(long)]
        all: bool,
    },
    /// Import a file from another app. The format is detected.
    Import {
        /// Vault file.
        vault: PathBuf,
        /// File to read.
        file: PathBuf,
        /// A KeePass database's key file. Such a database may have no password, so an
        /// empty one is then accepted.
        #[arg(long)]
        key_file: Option<PathBuf>,
        /// Only say what the file holds and how much of it is new.
        #[arg(long)]
        dry_run: bool,
    },
    /// Export. These formats hold every secret in the clear, except KDBX.
    Export {
        /// Vault file.
        vault: PathBuf,
        /// `csv`, `bitwarden`, `html` or `kdbx`.
        format: String,
        /// Where to write. Must not already exist.
        out: PathBuf,
    },
    /// Add a duress password. It does nothing visible but take the chosen action.
    Duress {
        /// Vault file.
        vault: PathBuf,
        /// `wipe` or `lock`.
        action: String,
    },
    /// Make Shamir shares for emergency access.
    Shares {
        /// Vault file.
        vault: PathBuf,
        /// Shares needed to open.
        #[arg(long)]
        threshold: u8,
        /// Shares to make.
        #[arg(long)]
        total: u8,
    },
    /// Open a vault with Shamir shares and give it a new password.
    Recover {
        /// Vault file.
        vault: PathBuf,
        /// The shares. Asked for, or read from stdin a line each, if left out.
        shares: Vec<String>,
        /// Only list what the vault holds.
        #[arg(long, conflicts_with_all = ["out", "weak"])]
        list: bool,
        /// Write the vault here with the new password, and leave the original as it is.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Take a password that is easy to guess.
        #[arg(long)]
        weak: bool,
    },
    /// Merge another copy of the same vault into this one: a vault file, or a backup.
    Merge {
        /// Vault file to update.
        vault: PathBuf,
        /// Other copy.
        other: PathBuf,
    },
}

#[derive(clap::Args)]
struct Gen {
    /// How many characters, or words with `--words`, syllables with `--pronounceable` and
    /// digits with `--pin`. Without it: 20 characters, or 6 of the others.
    #[arg(long, conflicts_with = "pattern")]
    length: Option<u32>,
    /// Use random words.
    #[arg(long, group = "spoken")]
    words: bool,
    /// Use syllables that can be said aloud.
    #[arg(long, group = "spoken")]
    pronounceable: bool,
    /// Use digits only.
    #[arg(long, conflicts_with = "spoken")]
    pin: bool,
    /// Spell out each character: `a` and `A` a letter, `c` and `C` a consonant, `v` and `V` a
    /// vowel, `9` a digit, `#` a symbol, `?` any of these. Others stay, as does what follows `\`.
    #[arg(long, value_name = "TEXT", conflicts_with_all = ["spoken", "pin"])]
    pattern: Option<String>,
    /// Leave out symbols.
    #[arg(long)]
    no_symbols: bool,
    /// Leave out characters that look alike, such as `l` and `1`.
    #[arg(long, conflicts_with_all = ["spoken", "pin", "pattern"])]
    no_ambiguous: bool,
    /// What goes between words or groups of syllables. A hyphen if left out.
    #[arg(long, requires = "spoken")]
    separator: Option<String>,
    /// Start each word with a capital.
    #[arg(long, requires = "words")]
    capitals: bool,
    /// Put a digit after one of the words.
    #[arg(long, requires = "words")]
    digit: bool,
}

impl Gen {
    fn recipe(self) -> Recipe {
        let separator = self.separator.unwrap_or_else(|| "-".to_owned());
        // Six words, where the apps start at four: scripts have relied on it.
        let few = self.length.unwrap_or(6);
        if let Some(pattern) = self.pattern {
            Recipe::Pattern(pattern)
        } else if self.words {
            Recipe::Passphrase(PassphraseSpec {
                words: few,
                separator,
                capitalize: self.capitals,
                include_digit: self.digit,
                ..PassphraseSpec::default()
            })
        } else if self.pronounceable {
            Recipe::Pronounceable { syllables: few, separator }
        } else if self.pin {
            Recipe::Pin { length: few }
        } else {
            Recipe::Password(PasswordSpec {
                length: self.length.unwrap_or(20),
                symbols: !self.no_symbols,
                exclude_ambiguous: self.no_ambiguous,
                ..PasswordSpec::default()
            })
        }
    }
}

/// What to do with the ways into a vault.
#[derive(Subcommand)]
enum Slots {
    /// List the passwords and key files that open the vault, by number and name.
    List {
        /// Vault file.
        vault: PathBuf,
    },
    /// Add another password.
    Add {
        /// Vault file.
        vault: PathBuf,
        /// Need this key file along with the new password. `WMPASS_KEY_FILE` names it later.
        #[arg(long)]
        key_file: Option<PathBuf>,
        /// Its name in the list.
        #[arg(long, default_value = "")]
        label: String,
        /// Take a password that is easy to guess.
        #[arg(long)]
        weak: bool,
    },
    /// Remove one. The password typed to open the vault stays.
    Remove {
        /// Vault file.
        vault: PathBuf,
        /// Its number in the list.
        number: usize,
    },
}

/// A place backups are kept.
#[cfg(feature = "tui")]
#[derive(Subcommand)]
enum Source {
    /// A WebDAV folder, such as Nextcloud's, a NAS's or `rclone serve webdav`.
    Webdav {
        /// The folder's address.
        url: String,
        /// User name. The password is asked for.
        #[arg(long)]
        user: Option<String>,
    },
    /// An S3 bucket: AWS, Backblaze B2, Cloudflare R2, MinIO, Garage and others.
    S3 {
        /// Bucket name.
        bucket: String,
        /// Access key id. The secret access key is asked for.
        #[arg(long)]
        access_key: String,
        /// Service address. Empty for AWS, whose address comes from the region.
        #[arg(long, default_value = "")]
        endpoint: String,
        /// Region.
        #[arg(long, default_value = "us-east-1")]
        region: String,
        /// Key prefix the copies are under.
        #[arg(long, default_value = "")]
        prefix: String,
        /// Address the bucket as a subdomain, as AWS prefers, rather than in the path.
        #[arg(long)]
        virtual_host: bool,
    },
    /// A folder on an SSH server.
    Sftp {
        /// Server name or address.
        host: String,
        /// User name.
        #[arg(long)]
        user: String,
        /// Port.
        #[arg(long, default_value_t = 22)]
        port: u16,
        /// Folder on the server the copies are in.
        #[arg(long, default_value = "")]
        path: String,
        /// Private key file to sign in with instead of a password.
        #[arg(long)]
        identity: Option<PathBuf>,
        /// The server key to expect, as `<algorithm> <base64>`, from its known_hosts line.
        /// Without it the first key seen is taken, and its fingerprint shown for checking.
        #[arg(long)]
        host_key: Option<String>,
    },
    /// A folder on an FTP server, over TLS.
    Ftp {
        /// Server name or address.
        host: String,
        /// User name.
        #[arg(long)]
        user: String,
        /// Port. 21, or 990 for implicit TLS, if left out.
        #[arg(long)]
        port: Option<u16>,
        /// Folder on the server the copies are in.
        #[arg(long, default_value = "")]
        path: String,
        /// How the connection is encrypted. With `none`, the password goes as text.
        #[arg(long, default_value = "tls", value_parser = ["tls", "implicit", "none"])]
        security: String,
    },
    /// A Windows or Samba share.
    Smb {
        /// Server name or address.
        host: String,
        /// Share name.
        share: String,
        /// User name.
        #[arg(long)]
        user: String,
        /// Domain or workgroup.
        #[arg(long, default_value = "")]
        domain: String,
        /// Port. 445 if left out.
        #[arg(long)]
        port: Option<u16>,
        /// Folder in the share the copies are in.
        #[arg(long, default_value = "")]
        path: String,
        /// Let an older server sign what it sends without encrypting it.
        #[arg(long)]
        allow_unencrypted: bool,
    },
    /// An NFS export. NFS takes the ids on trust and does not encrypt.
    Nfs {
        /// Server name or address.
        host: String,
        /// The export, such as /srv/nfs.
        export: String,
        /// Folder in the export the copies are in.
        #[arg(long, default_value = "")]
        path: String,
        /// User id to read as.
        #[arg(long, default_value_t = 1000)]
        uid: u32,
        /// Group id to read as.
        #[arg(long, default_value_t = 1000)]
        gid: u32,
    },
    /// A folder on a Synology NAS.
    Synology(NasSource),
    /// A folder on a QNAP NAS.
    Qnap(NasSource),
    /// A folder in a Git repository, through its host. The access token is asked for.
    Git {
        /// The repository, as owner/name.
        repository: String,
        /// Whose service it is.
        #[arg(long, default_value = "github", value_parser = ["github", "gitlab", "gitea"])]
        provider: String,
        /// The host's address, for one of your own.
        #[arg(long, default_value = "")]
        server: String,
        /// Branch. The default one if left out.
        #[arg(long, default_value = "")]
        branch: String,
        /// Folder in the repository the copies are in.
        #[arg(long, default_value = "")]
        path: String,
    },
    /// A mailbox, over IMAP.
    Imap {
        /// Server name or address.
        host: String,
        /// Email address or user name.
        #[arg(long)]
        user: String,
        /// Port. The usual one if left out.
        #[arg(long)]
        port: Option<u16>,
        /// How the connection is encrypted. With `none`, the password goes as text.
        #[arg(long, default_value = "tls", value_parser = ["tls", "starttls", "none"])]
        security: String,
        /// Mailbox the copies are in. "WM Pass backups" if left out.
        #[arg(long, default_value = "")]
        mailbox: String,
    },
    /// A pCloud account.
    #[command(name = "pcloud")]
    PCloud(AccountSource),
    /// A MEGA account.
    Mega(AccountSource),
    /// iCloud Drive.
    #[command(name = "icloud")]
    ICloud(AccountSource),
    /// Proton Drive.
    Proton(AccountSource),
    /// A folder on this computer, or one another app syncs here.
    Folder {
        /// The folder.
        path: PathBuf,
    },
}

/// Where the copies are on a NAS.
#[cfg(feature = "tui")]
#[derive(clap::Args)]
struct NasSource {
    /// The NAS: a name, an address, or either with a port.
    server: String,
    /// User name.
    #[arg(long)]
    user: String,
    /// Folder the copies are in, from the top, such as "/home/Drive/WM Pass".
    #[arg(long)]
    path: String,
    /// Accept a certificate the NAS made itself. It is shown first, and nothing is sent until
    /// you say it is the right one.
    #[arg(long)]
    own_certificate: bool,
    /// The SHA-256 of the NAS's own certificate to expect, rather than being asked about it.
    #[arg(long)]
    certificate: Option<String>,
}

/// Where the copies are in a cloud account.
#[cfg(feature = "tui")]
#[derive(clap::Args)]
struct AccountSource {
    /// The account's email address or user name.
    user: String,
    /// Folder the copies are in. "WM Pass" if left out.
    #[arg(long, default_value = "")]
    folder: String,
}

/// A place's password, asked for. `WMPASS_PLACE_PASSWORD` answers instead, for tests and
/// scripts, with the same warning as `WMPASS_PASSWORD`.
#[cfg(feature = "tui")]
fn place_secret(prompt: &str) -> Result<String, String> {
    if let Ok(value) = std::env::var("WMPASS_PLACE_PASSWORD") {
        return Ok(value);
    }
    rpassword::prompt_password(prompt).map_err(|e| format!("could not read the password: {e}"))
}

/// Asks for a line, on standard error, so what is listed stays alone on standard output.
#[cfg(feature = "tui")]
fn ask(prompt: &str) -> Result<String, String> {
    use std::io::{BufRead, Write};
    eprint!("{prompt}");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).map_err(|e| e.to_string())?;
    Ok(line.trim().to_owned())
}

/// Whether a person says that a fingerprint is the right one.
#[cfg(feature = "tui")]
fn says_yes(prompt: &str) -> Result<bool, String> {
    Ok(matches!(ask(prompt)?.to_lowercase().as_str(), "y" | "yes"))
}

/// Settles which certificate a NAS is held to, before anything that signs in is sent to it.
#[cfg(feature = "tui")]
fn trust_nas(place: &mut wmpass_tui::restore::Place, expected: Option<&str>) -> Result<(), String> {
    use std::io::IsTerminal;
    use wmpass_tui::restore;
    let Some(pin) = restore::certificate(place)? else { return Ok(()) };
    let shown = restore::certificate_text(&pin);
    let plain = |text: &str| text.chars().filter(char::is_ascii_hexdigit).collect::<String>().to_lowercase();
    match expected {
        Some(expected) if plain(expected) == plain(&shown) => {}
        Some(_) => return Err(format!("the NAS shows another certificate: {shown}. Nothing was sent to it")),
        None => {
            eprintln!("The NAS made its own certificate, with this SHA-256:\n{shown}");
            if !std::io::stdin().is_terminal() {
                return Err("check it, then give it with --certificate. Nothing was sent to the NAS".to_owned());
            }
            if !says_yes("Is it the one in the NAS's own settings? [y/N] ")? {
                return Err("not trusted, and nothing was sent to the NAS".to_owned());
            }
        }
    }
    restore::trust_certificate(place, &pin);
    Ok(())
}

/// Signs in to a place that wants it, asking for a code or a second password as it does.
#[cfg(feature = "tui")]
fn sign_in_to(place: &mut wmpass_tui::restore::Place) -> Result<(), String> {
    use wmpass_tui::restore::{self, Need};
    let mut step = serde_json::json!({});
    while let Some(need) = restore::sign_in(place, &step)? {
        eprintln!("{}.", need.question());
        let answer = zeroize::Zeroizing::new(match &need {
            Need::Code { .. } => ask("Code: ")?,
            Need::MailboxPassword => rpassword::prompt_password("Mailbox password: ").map_err(|e| format!("could not read the password: {e}"))?,
            Need::Approval { .. } => ask("Press Enter once you have. ")?,
        });
        if answer.is_empty() && !matches!(need, Need::Approval { .. }) {
            return Err("nothing was typed, so the sign-in stopped".to_owned());
        }
        step = need.step(&answer);
    }
    Ok(())
}

#[cfg(feature = "tui")]
fn restore(from: Source, into: Option<PathBuf>, latest: bool, list_only: bool) -> Result<(), String> {
    use serde_json::json;
    use std::io::{BufRead, IsTerminal, Write};
    use wmpass_tui::restore::{self, Kind, Secrets, Spot};
    use zeroize::Zeroizing;

    let into = match into {
        Some(path) => path,
        None if list_only => PathBuf::new(),
        None => restore::default_target().ok_or("say where to keep the vault with --into")?,
    };
    if !list_only && wmpass_tui::app_folder::is_taken(&into) {
        return Err(format!("{} already holds a vault; open it, or restore somewhere else with --into", into.display()));
    }
    let mut secrets = Secrets::default();
    let mut expected = None;
    let kind = match &from {
        Source::Webdav { .. } => Kind::WebDav,
        Source::S3 { .. } => Kind::S3,
        Source::Sftp { .. } => Kind::Sftp,
        Source::Ftp { .. } => Kind::Ftp,
        Source::Smb { .. } => Kind::Smb,
        Source::Nfs { .. } => Kind::Nfs,
        Source::Synology(_) => Kind::Synology,
        Source::Qnap(_) => Kind::Qnap,
        Source::Git { .. } => Kind::Git,
        Source::Imap { .. } => Kind::Imap,
        Source::PCloud(_) => Kind::PCloud,
        Source::Mega(_) => Kind::Mega,
        Source::ICloud(_) => Kind::ICloud,
        Source::Proton(_) => Kind::Proton,
        Source::Folder { .. } => Kind::Folder,
    };
    let extra = |values: serde_json::Value| values.as_object().cloned().unwrap_or_default();
    let spot = match from {
        Source::Webdav { url, user } => {
            if user.is_some() {
                secrets.password = Zeroizing::new(place_secret("WebDAV password: ")?);
            }
            Spot { kind, url, user: user.unwrap_or_default(), ..Spot::default() }
        }
        Source::S3 { bucket, access_key, endpoint, region, prefix, virtual_host } => {
            secrets.password = Zeroizing::new(place_secret("S3 secret access key: ")?);
            Spot { kind, bucket, access_key, endpoint, region, prefix, virtual_host, ..Spot::default() }
        }
        Source::Sftp { host, user, port, path, identity, host_key } => {
            match identity {
                Some(file) => {
                    let key = Zeroizing::new(read_file(&file)?);
                    secrets.private_key = Zeroizing::new(String::from_utf8(key.to_vec()).map_err(|_| format!("{} is not a key file", file.display()))?);
                    secrets.key_passphrase = Zeroizing::new(place_secret("Key passphrase (Enter if none): ")?);
                }
                None => secrets.password = Zeroizing::new(place_secret("SFTP password: ")?),
            }
            Spot { kind, host, user, port, path, host_key: host_key.unwrap_or_default(), ..Spot::default() }
        }
        Source::Ftp { host, user, port, path, security } => {
            secrets.password = Zeroizing::new(place_secret("FTP password: ")?);
            let port = port.unwrap_or(if security == "implicit" { restore::FTPS_PORT } else { 0 });
            let extra = extra(json!({"security": security, "secure": security != "none"}));
            Spot { kind, host, user, port, path, extra, ..Spot::default() }
        }
        Source::Smb { host, share, user, domain, port, path, allow_unencrypted } => {
            secrets.password = Zeroizing::new(place_secret("SMB password: ")?);
            let extra = extra(json!({"share": share, "domain": domain, "encrypt": !allow_unencrypted}));
            Spot { kind, host, user, port: port.unwrap_or(0), path, extra, ..Spot::default() }
        }
        Source::Nfs { host, export, path, uid, gid } => {
            let extra = extra(json!({"export": export, "uid": uid, "gid": gid}));
            Spot { kind, host, path, extra, ..Spot::default() }
        }
        Source::Synology(nas) | Source::Qnap(nas) => {
            secrets.password = Zeroizing::new(place_secret("NAS password: ")?);
            let extra = extra(json!({"server": nas.server, "own_certificate": nas.own_certificate || nas.certificate.is_some()}));
            expected = nas.certificate;
            Spot { kind, user: nas.user, path: nas.path, extra, ..Spot::default() }
        }
        Source::Git { repository, provider, server, branch, path } => {
            secrets.password = Zeroizing::new(place_secret("Access token: ")?);
            let extra = extra(json!({"repository": repository, "provider": provider, "server": server, "branch": branch}));
            Spot { kind, path, extra, ..Spot::default() }
        }
        Source::Imap { host, user, port, security, mailbox } => {
            secrets.password = Zeroizing::new(place_secret("Mail password: ")?);
            let extra = extra(json!({"security": security, "folder": mailbox}));
            Spot { kind, host, user, port: port.unwrap_or(0), extra, ..Spot::default() }
        }
        Source::PCloud(account) | Source::Mega(account) | Source::ICloud(account) | Source::Proton(account) => {
            secrets.password = Zeroizing::new(place_secret("Password: ")?);
            Spot { kind, user: account.user, extra: extra(json!({"folder": account.folder})), ..Spot::default() }
        }
        Source::Folder { path } => Spot { kind, path: path.to_string_lossy().into_owned(), ..Spot::default() },
    };
    let mut place = spot.place(&secrets);
    drop(secrets);
    trust_nas(&mut place, expected.as_deref())?;
    if kind.signs_in() {
        sign_in_to(&mut place)?;
    }
    let copies = restore::copies(&mut place)?;
    if spot.host_key.is_empty()
        && let Some(key) = restore::fingerprint(&place)
    {
        eprintln!("Server key {key}. Check that it matches your server's.");
        // A script has nobody to ask, and gives the key with --host-key when it has it.
        if std::io::stdin().is_terminal() && !says_yes("Does it? [y/N] ")? {
            return Err("not trusted, so nothing was restored. That server was given your sign-in: change it if the server is not yours".to_owned());
        }
    }
    if copies.is_empty() {
        return Err("no WM Pass backups there; check the address or folder".to_owned());
    }
    for (n, copy) in copies.iter().enumerate() {
        println!("{:>3}  {}", n + 1, restore::describe(copy));
    }
    if list_only {
        return Ok(());
    }
    let picked = if latest {
        0
    } else {
        print!("Which copy? [1] ");
        let _ = std::io::stdout().flush();
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line).map_err(|e| e.to_string())?;
        match line.trim() {
            "" => 0,
            typed => typed.parse::<usize>().ok().filter(|n| (1..=copies.len()).contains(n)).ok_or("pick a number from the list")? - 1,
        }
    };
    let bytes = restore::fetch(&mut place, &copies[picked])?;
    let files = restore::install(&into, &bytes)?;
    println!("Restored {} into {} ({files} vault {}).", copies[picked].name, into.display(), if files == 1 { "file" } else { "files, decoys among them" });
    println!("Open it with: wmpass tui {}", into.display());
    Ok(())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn device() -> u32 {
    let mut bytes = [0u8; 4];
    let _ = getrandom::fill(&mut bytes);
    u32::from_le_bytes(bytes)
}

/// How much work a new vault's key takes: as much as this computer has the memory for, as in the
/// apps, or the engine's default where that cannot be told.
fn kdf_params() -> KdfParams {
    #[cfg(feature = "tui")]
    if let Some(gib) = wmpass_tui::machine::memory_gib() {
        return KdfParams::for_memory(gib);
    }
    KdfParams::default()
}

fn run(cli: Cli) -> Result<(), String> {
    let Some(command) = cli.command else {
        return no_subcommand();
    };
    match command {
        #[cfg(feature = "tui")]
        Command::Tui { vault } => wmpass_tui::run(vault)?,
        #[cfg(feature = "tui")]
        Command::Join { vault } => wmpass_tui::join(vault)?,
        #[cfg(feature = "tui")]
        Command::AddDevice { vault, code } => wmpass_tui::add_device(vault, code.as_deref())?,
        #[cfg(feature = "tui")]
        Command::Restore { from, into, latest, list } => restore(from, into, latest, list)?,
        Command::Create { vault, name, weak } => create(&vault, &name, weak)?,
        Command::Rename { vault, name } => rename(&vault, &name)?,
        Command::Password { vault, rekey: true, weak } => access::rekey(&vault, weak)?,
        Command::Password { vault, rekey: false, weak } => access::change_password(&vault, weak)?,
        Command::Slots { what } => match what {
            Slots::List { vault } => access::list_slots(&vault)?,
            Slots::Add { vault, key_file, label, weak } => access::add_slot(&vault, &label, key_file.as_deref(), weak)?,
            Slots::Remove { vault, number } => access::remove_slot(&vault, number)?,
        },
        Command::Ls { vault, query } => items::list(&open(&vault)?.vault, query.as_deref().unwrap_or("")),
        Command::Show { vault, entry, reveal, field } => {
            let opened = open(&vault)?;
            let id = items::find_id(&opened.vault, &entry)?;
            match field {
                Some(key) => items::show_field(&opened.vault, &id, &key, reveal)?,
                None => items::show(&opened.vault, &id, reveal)?,
            }
        }
        Command::Add { vault, title, kind, set, secret, username, url, password_stdin, otp } => {
            items::add(&mut open_to_change(&vault)?, items::New { kind, title, username, url, password_stdin, otp, set, secret })?;
        }
        Command::Edit { vault, entry, set, secret, url } => {
            items::edit(&mut open_to_change(&vault)?, &entry, &set, &secret, &url)?;
        }
        Command::Rm { vault, entry } => items::trash(&mut open_to_change(&vault)?, &entry)?,
        Command::RestoreItem { vault, entry } => items::restore(&mut open_to_change(&vault)?, &entry)?,
        Command::Otp { vault, entry } => items::code(&mut open(&vault)?, &entry)?,
        Command::Gen(wanted) => {
            let recipe = wanted.recipe();
            println!(
                "{}",
                generator::generate(&recipe)
                    .map_err(|e| e.to_string())?
                    .expose()
            );
            eprintln!("{:.0} bits of entropy", generator::entropy_bits(&recipe));
        }
        Command::Strength { compare: false } => {
            let secret = ask::line("Password: ")?.unwrap_or_default();
            print_strength(&strength::assess(secret.expose(), &[]));
        }
        Command::Strength { compare: true } => compare()?,
        Command::Health { vault, all } => items::health(&open(&vault)?.vault, all),
        Command::Import { vault, file, key_file, dry_run } => import(&vault, &file, key_file.as_deref(), dry_run)?,
        Command::Export { vault, format, out } => export(&vault, &format, &out)?,
        Command::Duress { vault, action } => {
            let action = match action.as_str() {
                "wipe" => SlotAction::WipeLocal,
                "lock" => SlotAction::HardLock,
                other => return Err(format!("unknown action {other}; use wipe or lock")),
            };
            access::add_duress(&vault, action)?;
        }
        Command::Shares { vault, threshold, total } => access::make_shares(&vault, threshold, total)?,
        Command::Recover { vault, shares, list, out, weak } => {
            let opened = access::open_with(&vault, shares)?;
            if !list {
                return access::recover(opened, out, weak);
            }
            let doc = &opened.vault.doc;
            println!("Opened {}. {} entries:", doc.name, doc.entries.len());
            for entry in doc.entries.values() {
                println!("{}", items::line_of(entry));
            }
        }
        Command::Merge { vault, other } => {
            let mut opened = open_to_change(&vault)?;
            merge(&mut opened, &other)?;
            opened.save()?;
            println!("Merged. {} entries.", opened.vault.doc.entries.len());
        }
    }
    Ok(())
}

fn create(vault: &Path, name: &str, weak: bool) -> Result<(), String> {
    #[cfg(feature = "tui")]
    if vault == Path::new("@app") {
        return Err("make the WM Pass app's vault in the app, or with Ctrl+N in `wmpass tui`".to_owned());
    }
    if vault.exists() {
        return Err(format!("{} already exists", vault.display()));
    }
    let secret = ask::new_vault_password("New vault password: ", weak)?;
    let config = KdfConfig::new(kdf_params()).map_err(|e| e.to_string())?;
    let mut created = Vault::create(name, secret.expose().as_bytes(), &config, device(), now_ms())
        .map_err(|e| e.to_string())?;
    let bytes = created.save().map_err(|e| e.to_string())?;
    write_atomic(vault, &bytes)?;
    println!("Created {}.", vault.display());
    Ok(())
}

fn rename(vault: &Path, name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("a vault needs a name".to_owned());
    }
    let mut opened = open_to_change(vault)?;
    name.clone_into(&mut opened.vault.doc.name);
    opened.save()?;
    println!("Renamed to {name} on this device. Your other devices keep their own name for it.");
    Ok(())
}

fn print_strength(found: &Strength) {
    println!("Score: {}/4", found.score);
    println!("Offline, slow hash: {}", found.crack_slow_hash);
    println!("Offline, fast hash: {}", found.crack_fast_hash);
    if let Some(warning) = &found.warning {
        println!("Warning: {warning}");
    }
    for tip in &found.suggestions {
        println!("Tip: {tip}");
    }
}

/// Rates two passwords side by side. Neither is shown.
fn compare() -> Result<(), String> {
    let missing = || "two passwords are needed, one to a line".to_owned();
    let first = ask::line("First password: ")?.ok_or_else(missing)?;
    let second = ask::line("Second password: ")?.ok_or_else(missing)?;
    let found = strength::compare(first.expose(), second.expose(), &[]);
    println!("First");
    print_strength(&found.first);
    println!("Second");
    print_strength(&found.second);
    let harder = match found.winner {
        Winner::First => "first",
        Winner::Second => "second",
        Winner::Even => {
            println!("About the same.");
            return Ok(());
        }
    };
    let times = if found.factor >= 1e9 { "over a billion".to_owned() } else { format!("about {:.0}", found.factor) };
    println!("The {harder} is {times} times harder to guess.");
    Ok(())
}

fn import(vault: &Path, file: &Path, key_file: Option<&Path>, dry_run: bool) -> Result<(), String> {
    let now = now_ms();
    let mut opened = if dry_run { open(vault)? } else { open_to_change(vault)? };
    let data = read_file(file)?;
    let format = io::detect(&data).ok_or("the format was not recognised")?;
    let key_file = key_file.map(read_file).transpose()?;
    let source_password = if io::needs_password(&data) {
        // The file's own password, which can differ from the vault's.
        Some(match std::env::var("WMPASS_IMPORT_PASSWORD") {
            Ok(value) => Secret::from(value),
            Err(_) => ask::password("Password of the file being imported: ")?,
        })
    } else {
        None
    };
    let at = opened.vault.tick(now);
    let imported = io::import_with_key_file(
        format,
        &data,
        source_password.as_ref().map(Secret::expose),
        key_file.as_deref(),
        at,
    )
    .map_err(|e| e.to_string())?;
    let skipped = imported.skipped.clone();
    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    for item in &imported.entries {
        *kinds.entry(item.entry.kind.name()).or_default() += 1;
    }
    let report = io::apply(&mut opened.vault, imported, now).map_err(|e| e.to_string())?;
    if dry_run {
        // It went into the vault in memory only, which is dropped here.
        println!("{}: {} to add, {} already present.", format.name(), report.added, report.duplicates);
        for (kind, count) in kinds {
            println!("  {kind}: {count}");
        }
    } else {
        // Attachments first, so that the vault never names a file that is not there.
        let blobs = blob_dir(&opened.path);
        for (name, sealed) in &report.blobs {
            write_blob(&blobs.join(name), sealed)?;
        }
        opened.save()?;
        println!("{}: {} added, {} already present.", format.name(), report.added, report.duplicates);
    }
    for note in skipped {
        println!("Note: {note}");
    }
    if dry_run {
        println!("Nothing was changed.");
    }
    Ok(())
}

fn export(vault: &Path, format: &str, out: &Path) -> Result<(), String> {
    if out.exists() {
        return Err(format!("{} already exists", out.display()));
    }
    let opened = open(vault)?;
    let vault = &opened.vault;
    let mut shelved = 0;
    let write = |text: Secret| write_new(out, text.expose().as_bytes());
    match format {
        "csv" => write(io::export::to_csv(vault).map_err(|e| e.to_string())?)?,
        "bitwarden" => write(io::export::to_bitwarden_json(vault).map_err(|e| e.to_string())?)?,
        "html" => write(io::export::to_print_html(vault))?,
        "kdbx" => {
            let secret = ask::new_export_password("Password for the export: ")?;
            // The hidden shelf stays out of it, as in the apps.
            let entries: Vec<_> = vault.visible().map(|e| (e, io::export::folder_path(vault, e))).collect();
            shelved = vault.doc.entries.values().filter(|e| !e.is_trashed()).count() - entries.len();
            write_new(out, &io::kdbx::export_in_folders(&entries, secret.expose()).map_err(|e| e.to_string())?)?;
        }
        other => return Err(format!("unknown format {other}")),
    }
    if format != "kdbx" {
        eprintln!(
            "{} holds your secrets in the clear. Delete it when you are done.",
            out.display()
        );
    }
    if shelved > 0 {
        eprintln!("Left out {shelved} on the hidden shelf.");
    }
    println!("Wrote {}.", out.display());
    Ok(())
}

/// Merges a vault file, or a backup and the attachments in it.
#[cfg(feature = "tui")]
fn merge(opened: &mut file::Opened, other: &Path) -> Result<(), String> {
    let blobs = blob_dir(&opened.path);
    let take = |copy: &[u8]| opened.vault.merge_file(copy).map(drop).map_err(|e| e.to_string());
    wmpass_tui::restore::merge_backup(other, &blobs, take).map(drop)
}

/// Merges a vault file. Unpacking a backup comes with the full-screen app.
#[cfg(not(feature = "tui"))]
fn merge(opened: &mut file::Opened, other: &Path) -> Result<(), String> {
    let merged = opened.vault.merge_file(&read_file(other)?);
    merged.map(drop).map_err(|_| "that file is not a copy of this vault, or was rekeyed since; this build of wmpass takes no backups".to_owned())
}

/// In a terminal, the full-screen app; anywhere else, the list of subcommands, so a script
/// that forgot one fails plainly rather than hanging on a screen nobody sees.
fn no_subcommand() -> Result<(), String> {
    #[cfg(feature = "tui")]
    use std::io::IsTerminal;
    #[cfg(feature = "tui")]
    if std::io::stdout().is_terminal() && std::io::stdin().is_terminal() {
        return wmpass_tui::run(None);
    }
    let _ = <Cli as clap::CommandFactory>::command().print_help();
    Err(String::new())
}

/// Windows gives a program's first thread 1 MB of stack, which a debug build uses up on the
/// command line alone. Everything runs on a thread with the 8 MB that Linux and macOS give.
const STACK: usize = 8 * 1024 * 1024;

fn main() -> ExitCode {
    let worker = std::thread::Builder::new().name("wmpass".into()).stack_size(STACK).spawn(|| run(Cli::parse()));
    let result = match worker {
        Ok(worker) => worker.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
        Err(e) => Err(format!("could not start: {e}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            if !message.is_empty() {
                eprintln!("{message}");
            }
            ExitCode::FAILURE
        }
    }
}
