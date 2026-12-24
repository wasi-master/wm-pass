---
title: Android
description: The Android app, with its autofill service, passkeys, widgets, Quick Settings tile and panic controls.
---

The Android app is the fullest version of WM Pass.

## Moving from another app

Settings, Import reads exports from other password managers and authenticators, and scans Google Authenticator's transfer codes. **How to export from your old app** lists each app and opens its steps in WM Pass, with a tab for each device, Android first. The same pages are [on this site](/guides/import-export/#exporting-from-your-old-app), with their pictures.

**Import into** picks where the items go: this vault, or one of the vaults nested inside it.

Exports write an app in several ways: `androidapp://com.example.app`, the `android://<certificate>@com.example.app/` form Google Password Manager uses, or a bare package name typed where a website goes. WM Pass reads all three as apps, so they fill in that app and are listed under the item's apps, not as a website. A bare name counts as a package when it is installed on the phone, or when it starts the way package names do (`com.`, `org.`, `io.` and the like) and does not end in a common web ending such as `.com`. The guess can be wrong for an odd name, and the editor shows which way it went.

## Autofill

Set WM Pass as your autofill service in Settings, or tap **Turn on** on the card the vault list shows until you do. It matches apps by package name and signing certificate, not by name alone, and matches browsers by web address only for browsers it knows. A login never fills without your tap, and a WebView inside another app asks first and names what it is filling.

Chrome, since version 135, fills from its own password manager unless you turn on **Autofill using another service** in its settings, and until then WM Pass never sees a page in it. Settings, Security lists Chrome and each browser built on it (Brave, Edge, Vivaldi, Samsung Internet and others) that says which way it is set, and a tap opens that browser's setting. Once WM Pass is your autofill service, the vault list asks once about a browser still on its own manager. Firefox needs nothing.

With inline suggestions on, saved logins also show in the suggestion row of any keyboard that has one, such as Gboard or WM Keyboard, and not only in a dropdown under the field.

A login can name the apps it is for as well as its websites. In the editor, open **Websites and apps** and tap **Add an app** to pick from the apps on your phone. WM Pass saves the app's package name and signing certificate, so a different app wearing the same name does not match.

When WM Pass offers to save a login you just typed somewhere, the name, username, password and website can all be changed before it is kept. A login typed into an app with no website of its own gets the sites that go with that app offered, the first one filled in, and is linked to the app as well.

The name, the websites and the apps suggest each other. Type facebook.com and **Goes with this login** offers Facebook, Facebook Lite and Messenger if they are installed, messenger.com, and Facebook as the name; start from the name or from an app and the rest follow the same way. The families come from Apple's list of sites that share one sign-in and from WM Pass's own, such as Google's sites in every country with YouTube and Gmail. Other names come before the same name under another ending, so google.com offers youtube.com before google.de, and an app is offered for a short word only when that word is the whole first word of its name: one.com does not bring OneDrive.

## Adding and editing items

The editor's sections start folded, each with a line saying what is inside, so a long item opens short. Settings, Adding and editing, Editor can keep open the ones you opened last time.

A new item starts with the fields its kind needs. Everything else waits behind **Add more**: a one-time code, notes, text or secret fields, security questions, an app, a file, a link to another item, and a reminder to change the password. Files and links chosen before the first save are kept with the item when you save it. A code can take a username and password too, and becomes a login that keeps its code.

Some fields offer common values as you type, such as a database's engine or an API key's provider.

The lock beside a custom field turns it secret, or back to plain, and keeps what it holds, so nothing has to be typed again. Renaming a custom field saves the new name without touching its value.

For Wi-Fi, tap **Fill in from a QR code** and scan the code Android's Wi-Fi settings show when you share a network, or share that code's text to WM Pass. Typing a password on an open network switches its security to WPA, and clearing the password switches it back to open.

**Pick a network saved on this phone** fills the item from a network Android already knows, password included, and Import has **Wi-Fi saved on this phone** to add several at once. A network already in your vault says so and starts unticked; tick it and its item is updated rather than copied. The sheet counts while it saves and ends on each network by name: added, updated, left as it was, or not saved and why. Android keeps those passwords from apps, so this goes through [Shizuku](https://shizuku.rikka.app/), which you install and start yourself and which asks once whether WM Pass may use it. WM Pass uses it only to read saved networks, and only when you open one of these. The way of asking comes from [wifi-password-manager](https://github.com/Khh-vu/wifi-password-manager).

A Wi-Fi item's page has two more buttons beside **Copy password**. **QR code** shows the same code Android's Wi-Fi settings show, so another phone's camera can join the network; the password is in the code, so anyone who can see it can read it. Enterprise networks have no such code. **Add to this phone**, on Android 11 and later, opens Android's own page for saving a network. Android asks before it saves anything, keeps the network with the ones you typed in yourself, and joins it when it is in range. It takes WPA, WPA3 and open networks; a WEP network, or a password written as 64 hex digits, has to go through Android's Wi-Fi settings.

For a payment card, tap **Scan the card** and hold the card inside the frame, or tap the picture button to read a photo of the card you already have. The number fills in once three camera frames agree on it and it passes the checksum every card number carries, and it stays visible so you can compare it with the card. Two readers can do this, and both run on the phone:

- **WM Pass's own reader** is Stripe's CardScan digit model (MIT), built into every build. It sends nothing to anyone, but it was trained on card numbers alone, so you type the expiry date and the name yourself.
- **Google's reader** is ML Kit's text recognizer, which Play services provides. It reads the expiry date and the name as well as the number, and WM Pass's own reader runs beside it on the same pictures: ML Kit reads text in general and often misses the raised or foil digits of a card number, which the built-in reader was trained on, so the number comes from whichever is sure first. The picture and what it reads stay on the phone, though Google's library sends Google statistics about how it runs, with details of the phone and app. Play services fetches it the first time, and until then the scan falls back to WM Pass's own reader.

The standard build asks which one to use before the first scan, and you can change it later under Settings, Adding and editing, Editor, **Card scanner**. The F-Droid and offline builds carry nothing of Google's, so they have only WM Pass's own reader. No frame is kept or sent anywhere.

## Tags

Tags show as chips on the item's page. The cross on a chip takes the tag off that item. Holding a chip renames the tag, gives it an icon or deletes it, on every item that has it. Below them, WM Pass suggests tags from the site, such as Banking or Social, and for a code also Authenticator.

A new item saved without tags gets the one its site suggests, from WM Pass's list of known sites, or from its name when that is a known site's, such as PyPI. The offline model's guesses tag a new item only with **Use guesses too** on. Turn tagging off under Settings, Adding and editing, Editor, **Tag new items**.

For the items you already have, Settings, Adding and editing, Editor, **Add suggested tags** lists every tag WM Pass would add, grouped by tag. Each suggestion says where it came from: the site list and known names are on to start with, the item's kind and the model's guesses are off. Open a group to leave items out, or untick a whole tag, then add the rest in one go. The message afterwards offers **Undo**.

**Add a tag** lists the item's own tags and the ones you use most, with a search and a button for the rest.

Tag names and their icons are stored inside the encrypted vault.

## Icons

The picture beside each item comes from the sources under Settings, Appearance, Icons, **Pictures, in order**, tried from the top: the brand marks that ship with the app, then the icon of the app an item is for if it is installed. **Website icons** can be added to the order; they are fetched once per site, from the site itself or from DuckDuckGo, kept encrypted on the phone, and never asked for local addresses. An item none of them covers shows its first letter on a soft color of its own.

The item's page lists **Websites and apps** together, every address in full however long, with its parts set apart: the site's own name strong, the rest of the address quieter. Each app shows with its name and icon, and opens an installed app when you tap it. One that is not installed offers the app stores on the phone, or Google Play and F-Droid in the browser when there are none. A login also has **Change the password on the site**, but only for a site that has a page for it: one on Apple's list of 805 known pages, or one that answers at its `/.well-known/change-password` address after first refusing an address no site has. A site is asked that once, and the answer is kept sealed on the phone for a month.

The icon picker shows what Automatic would draw, then every symbol and every brand in one grid that fills the screen's width. Search narrows both. Hold an icon to see its name and where it comes from: symbols come from the icon style you picked, and brand marks come from Simple Icons (CC0) and belong to their owners.

Settings, Appearance, Icons has eight styles for the app's own symbols: four versions of Material Symbols (Apache License 2.0), Phosphor in regular, bold and light (MIT), and Lucide (ISC). All of them are in the app, so switching needs no download. Lucide is drawn in lines only, so a selected tab keeps its outline instead of filling in.

## Throwaway addresses and usernames

Under Settings, Tools, **Disposable inbox** makes throwaway email addresses for sign-ups that only need a confirmation mail. Each address stays in a list, kept inside the encrypted vault, until you close it, so leaving the page does not lose it. Addresses can come from mail.tm, mail.gw or Guerrilla Mail, from your own server running the mail.tm API, or from an [Inbucket](https://inbucket.org/) server you run. Opening an address shows its mail, checked every few seconds while the page is open.

A mail opens the way a mail app shows it, with its layout and links, but no script in it runs, and pictures stay unloaded until you tap **Load**, so the sender cannot see that you opened it. The page is fitted to the phone's width, as a mail app would show it. A code in the mail gets its own copy button. The share button forwards the mail to another app, and the menu copies its text or saves it as a file; it can also be saved to the vault as a note. Closing an address can also delete it on the service. The service, and possibly others, can read what arrives at these addresses: never use one for an account you want to keep.

**Username checker** asks every site at once whether a name is taken, and shows how far it has got. Type up to ten names with spaces between them to check them together: each gets a chip saying how many sites it is free on, and tapping a chip lists that name's answer from every site. The sites are listed with the most used first. TikTok and Instagram only answer a browser, so they are read one after the other in a hidden browser view. A site that fails, for instance because it got too many requests, says so on its own row and can be asked again. Tapping a site opens that name's page there, and sites that give no readable answer are listed under **Look for yourself**.

## Passkeys

On Android 14 and up, WM Pass can be your passkey provider. Turn it on from Settings, Security, **Passkeys**, which opens the phone's own page for it. Apps other than known browsers get a confirmation that names them, in place of a check against the site's published app list.

A site adds a passkey itself, when you create one there with WM Pass chosen as the provider. The editor's **Passkeys** section lists the ones a login has, with the site and the account each is for, but cannot add or change one: its private half never leaves WM Pass.

## Other ways in

- A Quick Settings tile that locks everything at once.
- Home screen widgets: a quick bar, lock status, health, backups and a generator, plus codes and favorites if you turn on Show on widgets. See [Widgets](/guide/how-it-works/#feature-home-widget).
- App shortcuts, and a share target for adding things to your vault.
- Panic support, so Ripple and similar apps can lock or wipe it.

## Panic apps

**Lock and refuse passwords now**, under Settings, Security, locks the vault and refuses every password and fingerprint for an hour. Nothing is lost.

Settings, Security, **When a panic app signals** starts at None, so no other app can act on WM Pass until you choose. **Lock** locks it when any panic app signals, or only the ones you pick under **Panic apps**. **Wipe** deletes the vault on this phone, and only for an app you picked, so choosing it with none picked opens the list. Afterwards WM Pass still looks locked, and says that every password is wrong. Apps known to send panic signals, such as Ripple and Panic Button, come first in the list.

## The unlock screen

With a vault on this phone, the unlock screen always starts on it, even if you opened a Bitwarden account or a KeePass file last; tap an account above the password to open that instead. A duress password typed there reaches your own vault, and is not sent to an account's server. With no vault of its own, the phone starts on the account opened last.

Restoring an older `.wmvault` file next to the vault it came from leaves two copies with one password, which opens the one you brought in. When you unlock, WM Pass says so and offers **Merge them**, which keeps what is in both, or **Open the other copy**. **Not now** leaves both, and it asks again the next time you unlock.

## The vault list

The list opens on types, then folders, the way Bitwarden's vault does: a row for each type of item you have (logins, cards, notes and the rest) with its count, then a row for each folder and **No folder**. Each row opens in place. An item shows under its type and under its folder, and tapping a type chip above the list shows that type as one plain list. Settings, Appearance, Vault list, **Grouping** changes this to **By site**, one list with several logins for one site folded into a row, or to **By folder**. Logins listed under an open site, type or folder are set in a little, so they read as inside it. Opening an item and coming back finds the list where you left it, with the same groups open.

A scroll bar runs down the right edge of the vault list and the Health page. Drag it to move through a long list fast; while it is held, a label says which letter or part you are in.

Hold an item to start choosing several. With two or more chosen, **More**, **Link together** links each to the others, so every one lists the rest under **Linked**. **Merge into one**, for items of one kind, asks which one stays and, for each field they fill differently, which value to keep; a value that loses can be kept as a field of its own, and a losing password always goes to the history. Websites, tags, files, passkeys and custom fields from each join the kept item, and the others go to the trash.

The scroll bar keeps the height of every row it has seen, so a list of short folder rows under a tall header no longer makes it jump as you scroll or as folders open and close.

**Compact** fits more rows on screen, with a small icon and the second line beside the name.

## Health and breaches

The vault list's health row can be put away until something new needs attention, or for good. On the Health page, **Used more than once** groups logins by the password they share, and each group can show the password it shares. Tapping a login shows its password and fixes it there: **Open the item** comes first; **Set a new password** makes one with the generator and saves it, keeping the old one in the history, and once it is copied offers to open the site or the app; **Change the password on the site** shows for sites that have such a page; a plain http address offers **Switch the address to https**. **Ignore for this check** and opening the item are there too.

**Maybe the same account** lists logins that share a password and look like one account saved twice: the same site or name, with usernames that differ by spelling, or one an email and the other its first part. Health offers to merge those, and plain duplicates, with the same sheet as the vault list. Settings, Health checks, **Leave out local addresses** keeps routers, printers and other devices on your own network out of the checks, and is on to start with.

Settings, Breaches checks every password against Have I Been Pwned or XposedOrNot. The check keeps running after you leave the page, with a notification and a **Stop** button, and the page says when it last ran and lets you sort what it found by how often each password was seen.

## Settings search

The search button on the Settings page turns its bar into a search field. Each result is a card with the icon of the page it opens and where it lives, and the words you typed in bold. Back out of a result and the same results are still there.

## QR codes

Wherever WM Pass asks you to scan a code, you can pick a picture of it instead, such as a screenshot. The picture is read on the phone through Android's photo picker, which shares only the one you choose, and WM Pass keeps nothing of it.

Pairing a device, sending this vault to a new one and handing over a single item also work without a camera: copy the code's text on one device and paste it on the other.

## Keyboard shortcuts

With a keyboard plugged in or paired, Settings, Keyboard shortcuts lists the keys for searching, adding, locking and the main pages. With an item open, or picked beside the list on a wide screen, more keys edit it, copy its password, username or code, and open its site. Each can be changed or turned off.

## Screenshots

Screenshots and screen recording are blocked by default. You can change this under Settings, Security.

## Accessibility services

A password field you have not shown gives screen readers and other accessibility services a row of dots, as Android's own password fields do. Once you tap Show, the text is read like anything else on screen.

## If the app keeps closing

If WM Pass closes by itself within a few seconds of opening, twice in a row, the next launch puts Appearance back to the standard style, theme, icons and list layout, and the unlock screen says why. Your vault and your other settings stay as they were. Leaving the app, locking it or swiping it away never counts, and you never need to clear the app's storage, which would delete the vault.

## The build without internet

An offline build drops the internet permission, so no line of code can reach a network. It cannot sync over your local network either, since that needs the same permission.
