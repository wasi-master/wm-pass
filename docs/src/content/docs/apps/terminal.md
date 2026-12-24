---
title: Terminal
description: The full-screen terminal app and the wmpass command line, for macOS, Linux and Windows.
---

`wmpass` is one program with two faces. Run it on its own in a terminal and it opens a full-screen app with your items, one-time codes, the generator and the health report. Give it a subcommand and it does that one thing and exits, which is what scripts want.

```bash
wmpass
```

```bash
wmpass tui ~/Sync/Personal.wmvault
```

With no file named, it opens the WM Pass desktop app's vault when the app is on this computer, and otherwise the vault you used last.

## Getting it

Downloads for macOS, Linux and Windows are in each release on the [releases page](https://github.com/wasi-master/wm-pass/releases), with names that start with `wmpass-`. Each holds a single file to put somewhere on your `PATH`. To build it yourself from a checkout of the repository:

```bash
cargo install --path crates/wmpass-cli
```

## The same vault as the desktop app

On a computer with the WM Pass desktop app, the terminal app opens the app's own vault. The app and the terminal are then working on one vault, with no copy to keep in step. Each one merges in what the other wrote within a few seconds, and a change made in both at once keeps both edits. Settings that follow the vault, such as how long a revealed password stays, reach the terminal the same way. With the app's vault open, the terminal also uses the app's auto-lock and clipboard timers, which never leave this computer; an app set never to lock on its own does not lock here either.

Wrong passwords count against the app's own limit, whichever one they are typed into. A duress password does what it is set to do in the app.

With the app's vault open, `:` then **Lock and refuse passwords for an hour** locks the terminal at once. Every password is then refused for an hour, the right one included, in the app and in the terminal. An app that is already unlocked stays open until it next locks. Nothing is lost. A vault in a file of its own has no such wait, since anyone could copy the file and try there.

A vault the terminal made before it knew about the app can move in: run **Keep this vault in the WM Pass app on this computer** from the `:` palette. The old file stays where it was until you delete it.

Subcommands take `@app` in place of a file for the same vault:

```bash
wmpass ls @app
```

The app's folder is `~/Library/Application Support/com.wasimaster.wmpass.desktop` on macOS, `%APPDATA%\com.wasimaster.wmpass.desktop` on Windows and `~/.local/share/com.wasimaster.wmpass.desktop` on Linux. `WMPASS_APP_DIR` points somewhere else. A vault you keep in a folder of your own that is named `vaults` stays a file on its own.

## Nested vaults

A vault you made inside another one in the app opens here too, when the app's vault is the one open. Press `Ctrl+O`, or choose **Open a vault nested in this one** in the `:` palette, and pick it. The top of the screen then names both, such as Personal › Work, and everything you do is done in the nested one: it is saved to a file of its own, and nothing in the outer vault changes. `Ctrl+O` again goes back. Locking, by hand or by the timer, locks both.

- The vault's password, its other ways in and its name are changed from the outer vault, so those commands ask you to go back first. Settings that follow the vault are kept in the outer one throughout.
- One that has not synced to this computer yet cannot be opened until the app has brought its file, and one deleted on another device is not saved again.
- Have a nested vault open in the terminal or in the app, not in both at once. The terminal merges in what the app wrote, but the app does not look for the terminal's changes while it has the nested vault open, and can save over them.
- Nested vaults are made and removed in the apps. Vaults shared with other people open only there, since they need the shared place. A vault file outside the app's folder has nowhere to keep nested ones.

## Getting your vault from another device

If your vault is on a phone or another computer, there is no need to copy the file by hand. Run `wmpass join` with where to keep it:

```bash
wmpass join ~/vaults/personal.wmvault
```

It opens a full screen with a QR code and waits for two minutes. On the device that has the vault, open Settings, then Sync and accounts. On a computer, choose **Add a new device**; on a phone, **Add a device** and then **No, it has no vault yet**. From there, any of three ways works:

- **Scan its code** with a phone's camera.
- **Find it on this network**, then check that both screens show the same six digits. Click **They match** or press `y`.
- **Paste its code**: press `c` here to copy the code's text, then paste it on the other device.

The vault arrives encrypted, and you open it with its master password. If the code is hard to scan, `z` switches between a big code and a small one. A big code needs a terminal about 45 lines tall. In the full-screen app, `Ctrl+G` at the unlock screen opens the same screen. Without a terminal, as in a script, `wmpass join` prints the same steps as plain lines.

Going the other way, `wmpass add-device` sends a vault to a new device that is waiting to join:

```bash
wmpass add-device ~/vaults/personal.wmvault
```

It lists the devices waiting on this network; pick one and compare six digits, since a terminal cannot scan a code. Or paste the text under the new device's QR code into the box on the same screen. With `--code` and that text, it sends without the full screen. From the full-screen app, it is **Add a new device** in the `:` palette. Both devices need to be on the same network.

## Handing one item to another device

One item can go to another device, or to somebody else's vault, without a file and without a network. The two devices show each other a code, as the phone and desktop apps do.

To send, pick the item, then `:` and **Send to a device**. On the other device, open Sync and accounts and choose **Receive an item**; it shows a code. Copy its text, paste it here and press `Enter`. The terminal then shows the item, sealed so that only that device can open it, once. Scan it from there, or press `c` to copy it and paste it there. Most items need a large window for a QR code a camera can read, so the terminal draws one only when all of it fits.

To receive, choose **Receive an item** in the `:` palette or under Settings. Scan the code on screen with the other device, or copy it with `Ctrl+Y`, and paste back the answer that device gives. The code works once and for two minutes, after which a new one takes its place.

Whoever made the code can open the item, and neither side shows anything to compare, so use a code taken straight from the other device's screen. The copy leaves behind the item's attached files, its earlier values, its folder, its tags and its links. An item with a very long note is too long for this.

## Making a new vault

`Ctrl+N` at the unlock screen makes a vault. Its password has to be one that is hard to guess, as in the other apps, and the screen says why when it is not. Four or five random words work well: `Ctrl+P` makes five and shows them, to write down and type once more. `Ctrl+R` shows or hides what is typed. A new password under Settings is held to the same.

How much memory the vault's key takes to work out follows the memory of the computer, as in the desktop app, so that guessing passwords stays slow. A computer with less than 6 GB gets a lighter setting.

## What opens the vault

These are under Security in the Settings tab, and in the `:` palette. Each one asks for the vault's password first, even though the vault is open, and for its key file if it has one.

- **Change the vault password** gives the vault a new password. The vault key stays the same, so a backup made earlier still opens with the old one. A key file that goes with the password still does.
- **Change the password and rekey** gives the vault a new key too and encrypts it again. Every other way in stops working until you add it back: other passwords, key files, duress passwords and an emergency kit. Lock the vault and open it again with the new password wherever else it is open, since an app that still has the old key cannot read the new file. If the file cannot be written, or another program writes it at that moment, nothing changes and the old password stays.
- **Unlock methods** lists every password and key file by its name. Add a password, or a password with a key file, where both are needed; the passwords there already go on working without the file. Choose one from the list to remove it. The password you just typed cannot be removed, so there is always a way in that you know.
- **Duress** adds a password that locks the vault for an hour, or one that erases it from this computer. Both look like a wrong password, here and in the app. After an erase, both still show a locked vault that no password opens; `Ctrl+B` on the unlock screen brings a backup back beside it. They act only on the WM Pass app's vault: for a vault in a file of its own, the password looks wrong and does nothing else.
- **Duress** can also make a decoy vault beside the app's own, opened by a password of its own. The unlock screen looks the same either way, and nothing in the files says it exists. This resists a quick look under pressure. It does not stand up to forensics, or to someone who has an older copy of your files.
- **Emergency kit** splits a key to the vault into shares for two to seven people, and any number of them you choose can open the vault together. They can do it at once: any waiting period is a promise between you, not something software can enforce. The shares go into a text file. Print it, and delete the file once each person has their share.

To use the shares, put the vault's file or the app's folder in the first box at the unlock screen and press `Ctrl+S`. Type or paste one share at a time. When there are enough, choose a new master password, and the vault opens. It replaces the lost master password; every other way in stays. The shares go on working until you remove **Emergency access** under **Unlock methods**. While the app's vault refuses passwords for an hour, it refuses shares too.

## Restoring from a backup location

If the desktop or phone app backs your vault up somewhere, a computer with no vault can start from one of those copies. The terminal reads them from WebDAV, S3, SFTP, FTP, SMB and NFS servers, a Synology or QNAP NAS, a Git repository, a mailbox, pCloud, MEGA, iCloud Drive, Proton Drive or a folder. In the full-screen app, press `Ctrl+B` at the unlock screen. Choose the kind with the arrow keys, fill in where the copies are, and press Enter on the last line or `Ctrl+S`. The copies there are listed newest first. Pick one and press Enter, and the unlock screen asks for the vault's master password.

A NAS or a cloud account may want a one-time code, and Proton a mailbox password, before it shows its copies. The screen asks for it when it does. Nothing of the sign-in is kept: the copies are read once, and the terminal does no backups of its own.

From a shell or a script, `wmpass restore` does the same:

```bash
wmpass restore webdav https://dav.example.com/WM%20Pass --user me
```

```bash
wmpass restore s3 my-bucket --access-key AKIA... --region eu-central-1
```

```bash
wmpass restore sftp nas.local --user me --path backups/wmpass
```

```bash
wmpass restore smb nas.local home --user me --path backups/wmpass
```

```bash
wmpass restore synology nas.local --user me --path "/home/Drive/WM Pass"
```

```bash
wmpass restore folder ~/Dropbox/WM\ Pass
```

`wmpass restore --help` lists every kind, and `--help` after one lists what it takes. Each one lists the copies and asks which to restore, Enter taking the newest. `--latest` takes the newest without asking, and `--list` only lists them. Passwords, S3 secret keys, access tokens, codes and key passphrases are asked for, never taken on the command line; `WMPASS_PLACE_PASSWORD` can answer for scripts and tests, with the same warning as `WMPASS_PASSWORD`. For SFTP, `--identity` signs in with a private key file instead of a password.

The vault goes into the desktop app's folder, so the app opens it too once it is installed. `--into`, or **Restore into** on the full-screen form, names another folder. A vault already in the folder stays, and the one you restore goes in beside it, opened by its own password. A backup of the very vault that is there is refused if the two differ: open the vault and merge the backup in instead. Open it afterwards with `wmpass tui` and that folder, or `wmpass tui` alone for the app's own.

A copy is encrypted throughout, so it opens with the master password and nothing else.

Two kinds of server have nobody to vouch for them, and the terminal asks you about those:

- **A NAS with a certificate it made itself.** Choose **The NAS's own** under **Certificate**, or add `--own-certificate`. You are shown the certificate's SHA-256 before your password is sent, to compare with the one in the NAS's settings. `--certificate` gives the one to expect, for scripts.
- **An SFTP server.** The key it shows can be checked only once it has signed you in, so the terminal asks about it before it takes a copy, and by then the server has had your password. To have the wrong server refused before that, give the key from its `known_hosts` line under **Server's key** or with `--host-key`. In a script without `--host-key`, the key's fingerprint is printed and the restore goes on.

FTP and email are encrypted unless you turn that off, and SMB is refused without encryption unless you allow it. NFS never is, so use it only on a network you control.

Google Drive, Dropbox, OneDrive and Box sign in through a browser, which a terminal does not have, so restore from those in the desktop or phone app.

## Merging another copy

`:` then **Merge a file** takes in another copy of the vault that is open: a vault file, or a backup the apps saved. Items only the copy has are added, with their attached files. Where both changed the same thing the newer change stays, and an older password moves to the item's earlier values. A file that holds some other vault is refused, and nothing changes. `wmpass merge` does the same with your vault and the other copy.

## Finding your way

The five tabs along the top are Items, Codes, Generator, Health and Settings. Press `1` to `5` to switch, or click them. In Items, the middle shows what matches and the right side shows the item you picked.

In a window 110 columns or wider, the sidebar stays beside every tab. It lists kinds, folders, tags and the trash, and a click on one goes back to Items. At its foot are the vault's name, the time left before it locks and, after a copy, the time left before the clipboard is cleared. In a narrower window, press `h` in Items to bring the sidebar out; the two countdowns move to the top.

Press `?` for every key, or `:` for a list of commands you can search by name. The ones you will use most:

| Key | Does |
|---|---|
| `/` | Search, with the same words as the apps: `tag:work`, `kind:card`, `has:otp`, `weak` |
| `c` | Copy the password, or for an item with none, its one-time code or else its username |
| `u` | Copy the username |
| `t` | Copy the one-time code |
| `r` | Show the password for a while |
| `n`, `e` | New item, edit item |
| `d` | Move to the trash; in the trash, `u` brings it back |
| `w` | Show a Wi-Fi network's QR code, for another phone's camera |
| `Ctrl+L` | Lock now |
| `Ctrl+O` | Open a nested vault, or go back out of it |

On a tag in the sidebar, `R` renames it on every item that has it and `D` deletes it from all of them; the items stay. The same keys on a folder rename it or remove it, and what was in it stays in the vault without a folder.

In an item, `x` on an attached file deletes it for good, after asking, and `x` on a linked item takes it off this item's list. A login saved for an Android app lists the app by its name when WM Pass knows it, such as Messenger for `com.facebook.orca`.

Arrows and `h` `j` `k` `l` both move. The mouse works everywhere too. Click a tab, a row, a field or a command in the `:` list. Double-click a row to open it, or a line in an item to copy it. The key hints along the bottom are buttons. The wheel scrolls whatever is under the pointer, and over a generator setting it changes the value.

One-time codes are drawn in large digits where there is room for them. In a password you show, digits and symbols have colors of their own, and one too long for its line goes on to the next.

A counter-based code is used up by being shown, so the terminal shows one only when you ask with `t` or `Enter`. It then stays for a minute, and copying it again in that time gives the same code. The Codes tab can hide every code until you press `Enter` on it, which copies the code and shows it for 15 seconds; that and the order of the list are under Settings.

## Health

The Health tab scores the vault and lists what to fix, one group per kind of problem. Reused passwords come one group per password, each under a line such as "2 items share one password", so each group is one password to change. Duplicates come one group per login too: press `m` on one, choose which one stays, and the others are merged into it and go to the trash. The one that stays keeps its own values, and a password that differs in another goes to its earlier values. **Maybe the same account** lists logins that share a password and look like one account saved twice. `Enter` opens an item, and in it the **Change password** line holds the page the site keeps for that, ready to copy into a browser. It shows only for a site on the list of known pages: the terminal app does not ask other sites.

Press `i` on a finding to leave that item out of that check only, for a site with a second factor of its own and the like. It stops counting against the score, and the **Ignored** group, shown once something is in it, lists it again; `i` there counts it again. Logins only for a router, a NAS or other devices at home are left out to begin with; `:` then **Leave local addresses out of Health or not** changes that. Both choices are the same ones the phone and desktop apps make, and travel with the vault the same way.

Settings can hide the score, and **Problems to list** leaves out whole kinds of problem. One left out still counts toward the score.

The terminal app makes no network calls, so it has no breach check. Run one in the phone or desktop app.

## Generator

The Generator tab makes random passwords, words, pronounceable passwords, PINs and patterns. A pattern spells out each character: `a` and `A` are letters, `c` and `C` consonants, `v` and `V` vowels, `9` a digit, `#` a symbol and `?` any of these. Anything else stays as you typed it, and so does whatever follows a `\`. Press `Enter` on the **Pattern** line to change it.

`p` lists ready-made settings, such as a memorable passphrase or a six-digit PIN. `s` opens the editor on a new login with the password that is on screen.

`:` then **Compare two passwords** asks for two and says which is harder to guess, and by how much. Neither is shown or saved.

## Several items at once

In the list, `Space` marks the item under the cursor and steps to the next; press it again on a marked item to unmark it. Marked items show a tick, and the list's title counts them. While any are marked, `f`, `p`, `m`, `+`, `-` and `d` act on all of them, and so do these in the `:` palette:

- **Color**, with the site's own color or one of twelve
- **Put on or take off the hidden shelf**
- **Link the marked items together**, so each lists the others under Linked
- **Merge the marked items into one**, for items of one kind. You pick which one stays, and it keeps its own values. A password that differs in another goes to its earlier values, other values are kept beside its own, and the others go to the trash
- **Mark all listed, or none**

In the trash, `u` and `D` restore or delete every marked item. `Esc` unmarks them all, and so does moving to another part of the sidebar. Moving, coloring, linking, merging, hiding and trashing unmark them when done; tagging, pinning and starring keep them marked for the next step.

## Editing

The editor has the same fields as the phone and desktop apps for every kind, along with the Android apps a login fills in, the fields you added yourself, a login's security questions, and its folder, tags, color and favorite. In a password field, `Ctrl+G` fills in a strong one, made the way the Generator tab is set, and a meter beside it shows how strong it is. If the item's website is on the list of sites with password rules of their own, a random password is made to fit them, and the editor says so. A password made of the item's title counts as weaker. On an SSH key's private key, `Ctrl+G` makes a new Ed25519 key and fills in its public key and fingerprint; it asks first if a key is there already. A field with common values, such as a database's engine, offers the rest of one as you type; `→` takes it.

A website typed without `http://` or `https://` is saved with `https://`, as in the other apps. For something at home that only answers on plain http, type the `http://` too. A new item saved without tags gets the one its website is known for; turn that off with **Tag new items** under Settings. An item saved without a title takes the name of its first website, or is called Untitled.

A saved secret shows as dots until you type in it. The first key brings the saved value into the box, so you edit it like any other text; fixing a title never brings the password onto the screen. `Ctrl+R` shows or hides what is in the box. A note's text is there from the start, since that is what a note is opened for.

Under **More fields**, `Ctrl+N` adds a field with a name of your own, and `Tab` moves from its name to its value. `Ctrl+O` hides a field's value or shows it again, and `Ctrl+X` takes the field away. A security question works the same: change its words and its answer stays, or take both away with `Ctrl+X`. `Ctrl+S` saves; `Esc` with unsaved changes asks before throwing them away.

Three commands in the `:` palette act on the item that is picked:

- **Remind me to change its password** lists the item in Health once its password is 30, 90, 180 or 365 days old.
- **Have the item delete itself** sets a time from an hour to a month away. On the day, its secrets and attachments are erased on every device that syncs. A copy taken before then still holds them. The same command keeps the item after all.
- **Make this code a login** turns an authenticator code into a login that still shows it, and opens the editor for the username and password.

Every change is written to the file at once, with the previous version of a vault file kept beside it as `.bak`. If a sync app changes the file while WM Pass has it open, the two are merged rather than one overwriting the other.

## What stays private

A copied password is kept out of clipboard history where the system allows it, and cleared after 60 seconds unless you have copied something else since; change the time under Settings or `:` then **Clear the clipboard after…**, where 0 leaves it. Quitting or locking clears it straight away. On Linux the clipboard only holds what WM Pass copied while WM Pass is running.

Over SSH there is no local clipboard to reach, so copies go through the terminal as an OSC 52 sequence. Most modern terminals pass that to your computer's clipboard; tmux needs `set -g set-clipboard on`.

A shown password hides itself after 45 seconds, or sooner if you go to another item or tab. Set to 0, it stays until you do. A computer that ran an older version keeps the 20 seconds it had until you change it or the vault brings a time from another device. The vault locks after 5 minutes without a key press. Both times are under Settings. The app draws on the terminal's alternate screen, so nothing is left in the scrollback when it closes.

A KeePass export has a password of its own, which is asked for twice: a slip in it would lock the copy for good.

When the vault opens, and when changes from another device come in, items past their time in the trash and items set to destroy themselves are deleted for good, with their files.

## Colors and icons

The default theme, Night, follows the WM Pass shield on a dark background. `Ctrl+T` lists all sixteen, and the whole screen changes to each one as you move to it. `Enter` keeps it and `Esc` goes back to the one you had. Besides Night there are Day, Black, Catppuccin Mocha and Latte, Nord, Dracula, Tokyo Night, Gruvbox Dark, Rosé Pine, Kanagawa, Everforest, and Solarized Dark and Light. Text colors are adjusted where a palette's own would be hard to read. The last two on the list are the terminal's own sixteen colors and no color at all, and both have lines drawn around each part of the screen.

A terminal with 256 colors gets the nearest ones to the theme's. One with fewer starts on the sixteen-color theme, and setting `NO_COLOR` turns color off. With no color, one-time codes are ordinary text, which a screen reader can read. An item's color from the apps shows as the nearest of the theme's own.

Pages, popups and messages fade in on a terminal with 24-bit color. Turn that off under Settings, or with `:` then **Animations on or off**. That choice stays on this computer.

If your terminal uses a [Nerd Font](https://www.nerdfonts.com), WM Pass can draw proper icons for each kind of item, the sidebar and the tabs, and round the ends of tabs, keys and switches. Turn them on with `:` then Nerd Font icons, or set `WMPASS_ICONS=nerd`. They are off at first because without such a font every icon shows as an empty box.

## Settings

The Settings tab, `5`, holds every choice in one list: the theme, icons and animations, the lock, clipboard and reveal timers, the hidden shelf, the vault's name, password and other ways in, the vaults nested in it, how long the trash keeps things, how many past values each field keeps, whether new items are tagged, import, export, merging a file, receiving an item and adding a device, how codes are shown, what the generator starts with, and what Health lists. The vault's name is for this device; each device keeps its own. `←` and `→` step through a setting's values, and `Enter` turns one on or off, asks for a value of your own, or opens what it names. To change the vault password you type the current one first; your other devices take the new one with the next sync.

## Settings that follow the vault

The theme, the icons, how long a shown secret stays on screen, whether new items are tagged, and the Codes, Generator and Health choices travel inside the vault, so another computer opening the same vault in the terminal picks them up. All but the theme and icons are shared with the phone and desktop apps; those two are the terminal's own. The Android app has a generator type the terminal does not, an unlock pattern to draw. The terminal then makes a random password and leaves the choice as it is. Turn this off with `:` then **Sync settings with the vault on or off**. To keep one of them on this computer only, list its key under `sync_skip` in `tui.json`, in the state folder (`$XDG_STATE_HOME/wmpass`, or `WMPASS_STATE_DIR` when set). The keys are `tui_theme`, `tui_icons`, `reveal_seconds`, `auto_tag`, `code_hidden`, `code_sort`, `code_next`, `code_groups`, `gen_mode`, `gen_length`, `gen_words`, `gen_symbols`, `gen_no_ambiguous`, `gen_show_bits`, `health_ignored`, `health_skip_local`, `health_hidden` and `health_score`. The lock and clipboard timers never leave this computer.

## In scripts

Every subcommand reads the password from the terminal. For scripts and tests, `WMPASS_PASSWORD` can supply it, though any other program running as you can read a process's environment. `WMPASS_NEW_PASSWORD` supplies a new one where a subcommand asks for that. `WMPASS_KEY_FILE` names a key file. `WMPASS_IMPORT_PASSWORD` supplies the password of a file being imported, such as a KeePass database, when it differs from the vault's; `wmpass import --key-file` names that database's key file, and a database locked by its key file alone takes an empty password.

```bash
wmpass ls Personal.wmvault "tag:work has:otp"
```

```bash
wmpass otp Personal.wmvault GitHub
```

```bash
wmpass show Personal.wmvault GitHub --field password --reveal
```

An item is named by its title or by the id that `ls` prints. `wmpass --help` lists every subcommand, and `--help` after one lists its options.

A subcommand that changes the vault takes in whatever another program wrote to the file in the meantime. It also deletes for good any items past their time in the trash and those set to delete themselves, and says how many on standard error. Those that only read never write the vault, with one exception: a counter-based code from `otp` is used up by being printed, so the vault is saved first and the next run gives the next code.

When no terminal is attached, `wmpass` on its own prints the list of subcommands and exits with an error, so a script never waits on a screen nobody sees.

### Items

`show` prints every field an item has, with secret ones hidden until you add `--reveal`. `--field` prints one value and nothing else.

`add` makes a login, with a generated password unless you give one. `--kind` makes any other kind, such as `card` or `wifi`. `edit` changes an item, and a password it replaces stays among the item's earlier values. Both take plain fields as `--set key=value`, along with `title`, `tags` and `folder`. A secret field is named with `--secret` and asked for, so its value never reaches your shell's history:

```bash
wmpass add Personal.wmvault "Home network" --kind wifi --set ssid=Attic --secret password
```

Without a terminal, `--secret` reads standard input: all of it for one field, so a key or a note of many lines fits, or a line each for several. A field the item does not have is refused with a list of those it has.

```bash
wmpass edit Personal.wmvault "Deploy key" --secret private_key < id_ed25519
```

`rm` moves an item to the trash, and `restore-item` brings it back. A new item gets the tag its website is known for, unless **Tag new items** is off in the vault's settings.

### Passwords for the vault

`wmpass create` refuses a password that is easy to guess, and so do `password`, `slots add` and `recover`. `--weak` takes it anyway.

- `wmpass password` changes the password you typed to open the vault. With `--rekey` the vault gets a new key as well, and every other way in is removed.
- `wmpass slots list` numbers the vault's passwords and key files. `slots add` adds a password, and `--key-file` makes it need that file too. `slots remove` takes one away by its number, but never the one you just typed.
- `wmpass recover` opens a vault with emergency shares and sets a new password. It asks for the shares, or reads them from standard input, a line each. `--out` writes the result to a new file and leaves the original alone, and `--list` only lists what the vault holds.
- `wmpass rename` changes the vault's name on this device.

### Health, imports and exports

`wmpass health` prints the score and what to fix, following the choices made in Health: ignored items and logins on your local network are left out. A kind of problem hidden there keeps its count, without the titles. `--all` counts and lists everything.

`wmpass import --dry-run` says what a file holds and how much of it is new, and changes nothing. A KeePass export leaves out the hidden shelf, and says how many items that was; its password needs at least 8 characters.

### Making passwords

```bash
wmpass gen --words
```

`gen` makes 20 random characters, or six words with `--words`, six syllables with `--pronounceable` and six digits with `--pin`. `--length` changes the number. `--pattern` spells out each character, as on the Generator tab. `--no-symbols` and `--no-ambiguous` leave characters out of a random password, `--separator` sets what goes between words, and `--capitals` and `--digit` add to them.

`wmpass strength` rates a password, and `--compare` reads two and says which is harder to guess.

## What it cannot do

The terminal app opens vault files directly. It does not sign in to Bitwarden accounts, open KeePass databases in place, or talk to hardware keys; a vault that needs a security key to unlock has to be opened in the phone or desktop app. A duress password looks like a wrong password here. In the WM Pass app's folder it also does what it is set to do: it locks the vault for an hour, or deletes everything the app keeps about your vaults on this computer, including offline copies of accounts, backup and sync locations with their sign-ins, paired devices and what the widgets show. For a vault file on its own it takes no action.
