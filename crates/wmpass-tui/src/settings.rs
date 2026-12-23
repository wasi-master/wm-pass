//! The Settings tab: every choice the terminal app has, in one list, grouped as the other apps
//! group them. Each one is changed in place with the arrows, or opened with Enter.

/// One setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Theme,
    Icons,
    Motion,
    LockAfter,
    ClipSeconds,
    RevealSeconds,
    Shelf,
    Password,
    Rekey,
    Unlocks,
    Duress,
    Kit,
    Panic,
    VaultName,
    Nested,
    TrashDays,
    HistoryLimit,
    AutoTag,
    SyncSettings,
    Import,
    Export,
    MergeFile,
    ReceiveItem,
    AddDevice,
    IntoApp,
    CodeHidden,
    CodeSort,
    CodeNext,
    CodeGroups,
    GenMode,
    GenLength,
    GenWords,
    GenSymbols,
    GenAmbiguous,
    GenBits,
    SkipLocal,
    HealthScore,
    HealthChecks,
}

/// How a setting is changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// On or off.
    Toggle,
    /// One of a few values, with the arrows; Enter types one.
    Steps,
    /// Opens something.
    Action,
}

/// The groups, in order.
pub const GROUPS: [(&str, &[Setting]); 7] = [
    ("Look", &[Setting::Theme, Setting::Icons, Setting::Motion]),
    (
        "Security",
        &[
            Setting::LockAfter,
            Setting::ClipSeconds,
            Setting::RevealSeconds,
            Setting::Shelf,
            Setting::Password,
            Setting::Rekey,
            Setting::Unlocks,
            Setting::Duress,
            Setting::Kit,
            Setting::Panic,
        ],
    ),
    ("Vault", &[Setting::VaultName, Setting::Nested, Setting::TrashDays, Setting::HistoryLimit, Setting::AutoTag, Setting::SyncSettings]),
    ("Move and share", &[Setting::Import, Setting::Export, Setting::MergeFile, Setting::ReceiveItem, Setting::AddDevice, Setting::IntoApp]),
    ("Codes", &[Setting::CodeHidden, Setting::CodeSort, Setting::CodeNext, Setting::CodeGroups]),
    (
        "Generator starts with",
        &[Setting::GenMode, Setting::GenLength, Setting::GenWords, Setting::GenSymbols, Setting::GenAmbiguous, Setting::GenBits],
    ),
    ("Health", &[Setting::SkipLocal, Setting::HealthScore, Setting::HealthChecks]),
];

/// Every setting, in the order listed.
pub fn all() -> Vec<Setting> {
    GROUPS.iter().flat_map(|(_, s)| s.iter().copied()).collect()
}

/// The group a setting starts, when it is the first of one.
pub fn heading_before(n: usize) -> Option<&'static str> {
    let mut at = 0;
    for (name, settings) in GROUPS {
        if at == n {
            return Some(name);
        }
        at += settings.len();
    }
    None
}

impl Setting {
    pub fn label(self) -> &'static str {
        match self {
            Self::Theme => "Theme",
            Self::Icons => "Nerd Font icons",
            Self::Motion => "Animations",
            Self::LockAfter => "Lock after",
            Self::ClipSeconds => "Clear the clipboard after",
            Self::RevealSeconds => "Hide a shown secret after",
            Self::Shelf => "Hidden shelf",
            Self::Password => "Change the vault password",
            Self::Rekey => "Change the password and rekey",
            Self::Unlocks => "Unlock methods",
            Self::Duress => "Duress",
            Self::Kit => "Emergency kit",
            Self::Panic => "Lock and refuse passwords now",
            Self::VaultName => "Vault name",
            Self::Nested => "Nested vaults",
            Self::TrashDays => "Empty the trash after",
            Self::HistoryLimit => "Past values kept per field",
            Self::AutoTag => "Tag new items",
            Self::SyncSettings => "Settings follow the vault",
            Self::SkipLocal => "Leave out devices at home",
            Self::Import => "Import from another app",
            Self::Export => "Export",
            Self::MergeFile => "Merge a file",
            Self::ReceiveItem => "Receive an item",
            Self::AddDevice => "Add a new device",
            Self::IntoApp => "Keep in the WM Pass app",
            Self::CodeHidden => "Hide codes until asked",
            Self::CodeSort => "Order",
            Self::CodeNext => "Show the next code",
            Self::CodeGroups => "Split in two groups",
            Self::GenMode => "Type",
            Self::GenLength => "Length",
            Self::GenWords => "Words",
            Self::GenSymbols => "Symbols",
            Self::GenAmbiguous => "Avoid look-alikes",
            Self::GenBits => "Show strength in bits",
            Self::HealthScore => "Show the score",
            Self::HealthChecks => "Problems to list",
        }
    }

    pub fn look(self) -> Look {
        match self {
            Self::Icons | Self::Motion | Self::Shelf | Self::SyncSettings => Look::Toggle,
            _ if self.synced_toggle().is_some() => Look::Toggle,
            Self::Theme
            | Self::LockAfter
            | Self::ClipSeconds
            | Self::RevealSeconds
            | Self::TrashDays
            | Self::HistoryLimit
            | Self::CodeSort
            | Self::GenMode
            | Self::GenLength
            | Self::GenWords => Look::Steps,
            _ => Look::Action,
        }
    }

    /// The setting's key, for a switch that follows the vault and does nothing else.
    pub fn synced_toggle(self) -> Option<&'static str> {
        Some(match self {
            Self::AutoTag => "auto_tag",
            Self::CodeHidden => "code_hidden",
            Self::CodeNext => "code_next",
            Self::CodeGroups => "code_groups",
            Self::GenSymbols => "gen_symbols",
            Self::GenAmbiguous => "gen_no_ambiguous",
            Self::GenBits => "gen_show_bits",
            Self::SkipLocal => "health_skip_local",
            Self::HealthScore => "health_score",
            _ => return None,
        })
    }

    /// A sentence or two on what it does.
    pub fn about(self) -> &'static str {
        match self {
            Self::Theme => "The colors the terminal app is drawn in. Enter lists them all and shows each one as you move. No color is for terminals that show colors badly.",
            Self::Icons => "Icons from a Nerd Font for kinds, tabs and the sidebar. Turn it off if they show as boxes: the terminal's font has none.",
            Self::Motion => "Pages, popups and messages fade in. Turn it off if they stutter, as over a slow connection. This stays on this computer.",
            Self::LockAfter => "The vault locks after this long without a key press, and everything shown is cleared from the screen.",
            Self::ClipSeconds => "A copied password or code is wiped from the clipboard after this long, unless something else was copied since.",
            Self::RevealSeconds => "A password or other secret shown with r is hidden again after this long, or when you go to another item or tab, whichever comes first.",
            Self::Shelf => "Items put on the hidden shelf are left out of every list and search until it is opened with the vault password.",
            Self::Password => "The password that opens this vault. Every device takes the new one once the file reaches it.",
            Self::Rekey => "A new password and a new vault key too, so old copies of the file cannot follow new changes. Any other way in stops working until you add it back.",
            Self::Unlocks => "Every password and key file that opens this vault. Add another, or remove one: the file always keeps at least one way in.",
            Self::Duress => "A password that locks or erases the vault instead of opening it, for being made to type one, and a decoy vault that opens in its place.",
            Self::Kit => "Splits a key to the vault into shares for people you trust. Enough of them together can open it, and fewer learn nothing.",
            Self::Panic => "Locks the vault, then refuses every password for an hour, the right one included. Nothing is lost. Only for the WM Pass app's vault, whose door the app and this terminal share.",
            Self::VaultName => "The name shown at the top, on this device. Each device keeps its own name for the vault.",
            Self::Nested => "Open a vault kept inside this one, or go back out of it. The WM Pass apps make them.",
            Self::TrashDays => "Items in the trash are deleted for good after this many days.",
            Self::HistoryLimit => "How many earlier values each password and secret keeps, to look back at under Earlier values.",
            Self::AutoTag => "A new item saved without tags gets the one its site is known for, such as Banking or Social.",
            Self::SyncSettings => "Theme, icons, how long a secret stays shown, and the tagging, Codes, Generator and Health choices travel in the vault to your other devices.",
            Self::SkipLocal => "Health leaves out logins only for your router, a NAS or other devices at home, which rarely have strong passwords.",
            Self::Import => "Bitwarden, 1Password, KeePass, Chrome, Aegis and more. You see what was found before anything is added.",
            Self::Export => "KeePass with a password of its own, or CSV, Bitwarden JSON or a page to print, which anyone with the file can read.",
            Self::MergeFile => "Takes in another copy of this vault: a vault file or a backup. Anything newer here is kept, and older passwords move to the item's earlier values.",
            Self::ReceiveItem => "Shows a code for another device, whose owner opens an item there and chooses Send to a device. Nothing travels over a network. To send one from here, pick it and use : then Send to a device.",
            Self::AddDevice => "Sends this vault to a phone or computer nearby, with a code to type or scan.",
            Self::IntoApp => "Moves this vault into the folder the WM Pass desktop app keeps, so the app and this terminal share one vault.",
            Self::CodeHidden => "The Codes tab shows dots in place of each code. Enter copies one and shows it for 15 seconds.",
            Self::CodeSort => "How the Codes tab lists codes: as in the vault, or by name.",
            Self::CodeNext => "The code after this one shows beside it when the change is close.",
            Self::CodeGroups => "Writes a code as 123 456 rather than 123456.",
            Self::GenMode => "What the generator makes when the vault opens.",
            Self::GenLength => "How long a random password starts out.",
            Self::GenWords => "How many words a passphrase starts out with.",
            Self::GenSymbols => "Whether random passwords start out with symbols in them.",
            Self::GenAmbiguous => "Leaves out characters that are easy to misread, like 0 and O.",
            Self::GenBits => "Shows how much randomness went into a generated value, in bits.",
            Self::HealthScore => "The score out of 100 at the top of Health.",
            Self::HealthChecks => "Which kinds of problem Health lists. One left out still counts toward the score.",
        }
    }
}

/// The step after or before `now` in `steps`, where 0 means never and sorts last.
pub fn step(steps: &[u32], now: u32, up: bool) -> u32 {
    let rank = |v: u32| if v == 0 { u32::MAX } else { v };
    if let Some(at) = steps.iter().position(|s| *s == now) {
        let next = if up { (at + 1).min(steps.len() - 1) } else { at.saturating_sub(1) };
        return steps[next];
    }
    if up {
        steps.iter().copied().find(|s| rank(*s) > rank(now)).unwrap_or(now)
    } else {
        steps.iter().rev().copied().find(|s| rank(*s) < rank(now)).unwrap_or(now)
    }
}

pub const LOCK_MINUTES: [u32; 9] = [1, 2, 5, 10, 15, 30, 60, 240, 0];
pub const CLIP_SECONDS: [u32; 9] = [10, 20, 30, 45, 60, 90, 120, 300, 0];
pub const REVEAL_SECONDS: [u32; 10] = [5, 10, 15, 20, 30, 45, 60, 120, 300, 0];
pub const TRASH_DAYS: [u32; 8] = [7, 14, 30, 60, 90, 180, 365, 0];
pub const HISTORY: [u32; 7] = [1, 3, 5, 10, 20, 50, 0];

/// The generator's types, by the apps' names for them.
pub const GEN_MODES: [(&str, &str); 5] =
    [("password", "random"), ("passphrase", "words"), ("pronounceable", "pronounceable"), ("pin", "PIN"), ("pattern", "pattern")];
pub const GEN_LENGTHS: [u32; 7] = [12, 16, 20, 24, 32, 48, 64];
pub const GEN_WORDS: [u32; 6] = [3, 4, 5, 6, 7, 8];

/// "5 min", "1 h", "never".
pub fn minutes(n: u32) -> String {
    match n {
        0 => "never".to_owned(),
        n if n >= 60 && n % 60 == 0 => format!("{} h", n / 60),
        n => format!("{n} min"),
    }
}

/// "45 s", "2 min", "never".
pub fn seconds(n: u32) -> String {
    match n {
        0 => "never".to_owned(),
        n if n >= 60 && n % 60 == 0 => format!("{} min", n / 60),
        n => format!("{n} s"),
    }
}

/// "45 s", or "until you leave" for a shown secret with no time limit.
pub fn reveal(n: u32) -> String {
    if n == 0 { "until you leave".to_owned() } else { seconds(n) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_walk_and_never_sorts_last() {
        assert_eq!(step(&LOCK_MINUTES, 5, true), 10);
        assert_eq!(step(&LOCK_MINUTES, 5, false), 2);
        assert_eq!(step(&LOCK_MINUTES, 240, true), 0);
        assert_eq!(step(&LOCK_MINUTES, 0, true), 0);
        assert_eq!(step(&LOCK_MINUTES, 0, false), 240);
        assert_eq!(step(&LOCK_MINUTES, 7, true), 10, "a typed value steps to the next one");
        assert_eq!(step(&LOCK_MINUTES, 7, false), 5);
        assert_eq!(minutes(120), "2 h");
        assert_eq!(seconds(90), "90 s");
        assert_eq!(step(&REVEAL_SECONDS, 300, true), 0);
        assert_eq!((reveal(0), reveal(45)), ("until you leave".to_owned(), "45 s".to_owned()));
        assert_eq!(heading_before(3), Some("Security"));
        assert_eq!(all().len(), GROUPS.iter().map(|g| g.1.len()).sum::<usize>());
    }
}
