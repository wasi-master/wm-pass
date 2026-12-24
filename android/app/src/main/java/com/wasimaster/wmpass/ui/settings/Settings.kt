package com.wasimaster.wmpass.ui.settings

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.biometric.BiometricPrompt
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.fragment.app.FragmentActivity
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation.NavGraphBuilder
import com.wasimaster.wmpass.ui.vault.page
import com.wasimaster.wmpass.core.ImportPreview
import com.wasimaster.wmpass.core.NativeFailure
import com.wasimaster.wmpass.core.Pass
import com.wasimaster.wmpass.core.QuickUnlock
import com.wasimaster.wmpass.core.SlotView
import com.wasimaster.wmpass.core.Summary
import com.wasimaster.wmpass.ui.door.PasswordPill
import com.wasimaster.wmpass.ui.help.Help
import com.wasimaster.wmpass.ui.help.helpAnchor
import com.wasimaster.wmpass.ui.icons.PassIcons
import com.wasimaster.wmpass.ui.parts.GlyphTile
import com.wasimaster.wmpass.ui.parts.Pill
import com.wasimaster.wmpass.ui.parts.PrimaryButton
import com.wasimaster.wmpass.ui.parts.QuietButton
import com.wasimaster.wmpass.ui.parts.RowIconButton
import com.wasimaster.wmpass.ui.parts.SiteTile
import com.wasimaster.wmpass.ui.theme.Accent
import com.wasimaster.wmpass.ui.theme.Look
import com.wasimaster.wmpass.ui.theme.palette
import com.wasimaster.wmpass.ui.vault.AllTabs
import com.wasimaster.wmpass.ui.vault.ConfirmSheet
import com.wasimaster.wmpass.ui.vault.LocalShell
import com.wasimaster.wmpass.ui.vault.PassSheet
import com.wasimaster.wmpass.ui.vault.Shell
import com.wasimaster.wmpass.ui.vault.SheetField
import com.wasimaster.wmsuite.settings.ActionRow
import com.wasimaster.wmsuite.settings.ChoiceSetting
import com.wasimaster.wmsuite.settings.NavRow
import com.wasimaster.wmsuite.settings.ReorderableColumn
import com.wasimaster.wmsuite.settings.SettingsGroup
import com.wasimaster.wmsuite.settings.ToggleSetting
import com.wasimaster.wmsuite.settings.WmScreen
import com.wasimaster.wmsuite.settings.routeAccent
import kotlinx.coroutines.launch
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put

/** Every page behind the gear. */
fun NavGraphBuilder.settingsGraph() {
    page("settings") { SettingsRoot() }
    page("settings/security") { SecurityScreen() }
    page("settings/look") { LookScreen() }
    page("settings/appearance") { AppearanceHub() }
    page("settings/editing") { EditingHub() }
    page("settings/tools") { ToolsHub() }
    page("settings/trash") { TrashScreen() }
    page("settings/shelf") { ShelfScreen() }
    page("settings/folders") { FoldersScreen() }
    page("settings/import") { ImportScreen() }
    page("settings/export") { ExportScreen() }
    page("settings/compare") { CompareScreen() }
    page("settings/about") { AboutScreen() }
    page("settings/breaches") { BreachScreen() }
    page("settings/backup") { BackupScreen() }
    page("settings/sync") { SyncScreen() }
    page("settings/aliases") { AliasScreen() }
    page("settings/usernames") { UsernameScreen() }
    page("settings/inbox") { InboxScreen() }
    page("settings/inbox/{id}") { entry -> InboxSessionScreen(entry.arguments?.getString("id").orEmpty()) }
    page("settings/inbox/{id}/{message}") { entry ->
        MailScreen(entry.arguments?.getString("id").orEmpty(), entry.arguments?.getString("message").orEmpty())
    }
    page("settings/hardware") { HardwareScreen() }
    page("settings/vaults") { VaultsScreen() }
    page("settings/receive") { ReceiveScreen() }
    page("settings/shortcuts") { ShortcutsScreen() }
    page("settings/themes") { ThemesScreen() }
    page("settings/icons") { IconsScreen() }
    page("settings/list") { ListSettingsScreen() }
    page("settings/navigation") { NavigationSettingsScreen() }
    page("settings/add") { AddMenuScreen() }
    page("settings/editor") { EditorSettingsScreen() }
    page("settings/tags") { BulkTagsScreen() }
    page("settings/entry") { EntrySettingsScreen() }
    page("settings/codes") { CodesSettingsScreen() }
    page("settings/widgets") { WidgetSettingsScreen() }
    page("settings/generator") { GeneratorSettingsScreen() }
    page("settings/health") { HealthSettingsScreen() }
    page("settings/file") { SettingsFileScreen() }
    page("settings/search") { SettingsSearchScreen() }
    page("settings/guide") { com.wasimaster.wmpass.ui.help.GuideScreen() }
    page("settings/theme_edit/{id}") { entry -> ThemeEditor(entry.arguments?.getString("id").orEmpty()) }
}

@Composable
private fun back(): () -> Unit {
    val shell = LocalShell.current
    return { shell.nav.popBackStack() }
}

@Composable
fun SettingsRoot() {
    // Search opens here, over the same page, rather than as a page of its own; it is saved with
    // the page, so a result that was not the one comes back to the same list.
    var searching by androidx.compose.runtime.saveable.rememberSaveable { mutableStateOf(false) }
    androidx.compose.animation.AnimatedContent(
        searching,
        transitionSpec = {
            androidx.compose.animation.fadeIn(androidx.compose.animation.core.tween(180)) togetherWith
                androidx.compose.animation.fadeOut(androidx.compose.animation.core.tween(120))
        },
        label = "settingsSearch",
    ) { open ->
        if (open) SettingsSearchPane { searching = false } else SettingsHome { searching = true }
    }
}

@Composable
private fun SettingsHome(onSearch: () -> Unit) {
    val shell = LocalShell.current
    val inside = insideAnother()
    val nav = shell.nav
    WmScreen(
        "Settings",
        onBack = back(),
        actions = {
            androidx.compose.material3.IconButton(onClick = onSearch) { Icon(PassIcons.Search, "Search settings") }
        },
    ) {
        SettingsGroup("Protection") {
            item {
                NavRow("Security", "Auto-lock, biometrics, duress and emergency access", route = "settings/security", accent = routeAccent("settings/security"), icon = PassIcons.Shield) { nav.navigate("settings/security") }
            }
            item {
                NavRow("Hidden shelf", "Hide items from lists and autofill", route = "settings/shelf", accent = routeAccent("settings/shelf"), icon = PassIcons.VisibilityLock) { nav.navigate("settings/shelf") }
            }
            item {
                NavRow("Breaches", "Check passwords and email addresses against known leaks", route = "settings/breaches", accent = routeAccent("settings/breaches"), icon = PassIcons.LocalFireDepartment) { nav.navigate("settings/breaches") }
            }
            item {
                NavRow("Health checks", "Which problems are listed", route = "settings/health", accent = routeAccent("settings/health"), icon = PassIcons.EcgHeart) { nav.navigate("settings/health") }
            }
        }
        SettingsGroup("Your vault") {
            // An account and a nested vault are named where they are listed.
            if (!inside) item {
                val state by Pass.state.collectAsStateWithLifecycle()
                val open = state as? com.wasimaster.wmpass.core.LockState.Unlocked
                var renaming by remember { mutableStateOf(false) }
                val fixed = open?.readOnly == true
                NavRow("Vault name", if (fixed) "This vault is read-only" else null, value = open?.name.orEmpty(), icon = PassIcons.Edit) { renaming = !fixed }
                if (renaming) VaultNameSheet(open?.name.orEmpty()) { renaming = false }
            }
            item {
                NavRow("Folders", route = "settings/folders", accent = routeAccent("settings/folders"), icon = PassIcons.Folder) { nav.navigate("settings/folders") }
            }
            item {
                NavRow("Trash", route = "settings/trash", accent = routeAccent("settings/trash"), icon = PassIcons.Delete) { nav.navigate("settings/trash") }
            }
            item {
                NavRow("Import", "From 1Password, Bitwarden, Chrome, KeePass and more", route = "settings/import", accent = routeAccent("settings/import"), icon = PassIcons.Download) { nav.navigate("settings/import") }
            }
            item {
                NavRow("Export", route = "settings/export", accent = routeAccent("settings/export"), icon = PassIcons.Upload) { nav.navigate("settings/export") }
            }
        }
        SettingsGroup("Backup and sync") {
            item {
                NavRow("Backups", "Encrypted copies on a schedule", route = "settings/backup", accent = routeAccent("settings/backup"), icon = PassIcons.Backup) { nav.navigate("settings/backup") }
            }
            item {
                NavRow("Sync and accounts", "Other devices, servers, Bitwarden and KeePass", route = "settings/sync", accent = routeAccent("settings/sync"), icon = PassIcons.Sync) { nav.navigate("settings/sync") }
            }
        }
        SettingsGroup("Tools and customizing") {
            item {
                NavRow("Tools", "Email aliases, a throwaway inbox, names and comparing", route = "settings/tools", accent = routeAccent("settings/tools"), icon = PassIcons.Widgets) { nav.navigate("settings/tools") }
            }
            item {
                NavRow("Appearance", "Style, theme, icons, the list and the item page", route = "settings/appearance", accent = routeAccent("settings/appearance"), icon = PassIcons.Palette) { nav.navigate("settings/appearance") }
            }
            item {
                NavRow("Adding and editing", "The add menu, the editor and the generator", route = "settings/editing", accent = routeAccent("settings/editing"), icon = PassIcons.Edit) { nav.navigate("settings/editing") }
            }
            item {
                NavRow("Keyboard shortcuts", "For a keyboard plugged in or paired", route = "settings/shortcuts", accent = routeAccent("settings/shortcuts"), icon = PassIcons.Keyboard) { nav.navigate("settings/shortcuts") }
            }
        }
        SettingsGroup("This app") {
            item {
                NavRow("Settings file", "Export, import or reset", route = "settings/file", accent = routeAccent("settings/file"), icon = PassIcons.ImportExport) { nav.navigate("settings/file") }
            }
            item {
                NavRow("Guide", "What every setting and screen does, and tours", route = "settings/guide", accent = routeAccent("settings/guide"), icon = PassIcons.Help) { nav.navigate("settings/guide") }
            }
            item {
                NavRow("About", route = "settings/about", accent = routeAccent("settings/about"), icon = PassIcons.Info) { nav.navigate("settings/about") }
            }
        }
    }
}

@Composable
private fun VaultNameSheet(now: String, onDismiss: () -> Unit) {
    val shell = LocalShell.current
    val name = androidx.compose.foundation.text.input.rememberTextFieldState(now)
    var saving by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    PassSheet(onDismiss, "Vault name") {
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Text(
                "The name of the copy on this device. Your other devices keep the name they have.",
                color = palette.textMid,
                style = MaterialTheme.typography.bodyMedium,
                modifier = Modifier.padding(horizontal = 6.dp),
            )
            com.wasimaster.wmpass.ui.vault.SheetField(name, "Its name")
            problem?.let { Text(it, color = palette.danger, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(horizontal = 6.dp)) }
            val typed = name.text.toString().trim()
            PrimaryButton("Save", Modifier.fillMaxWidth(), enabled = !saving && typed.isNotEmpty() && typed != now) {
                saving = true
                shell.launch {
                    try {
                        Pass.rename(typed)
                        onDismiss()
                    } catch (cancelled: kotlinx.coroutines.CancellationException) {
                        throw cancelled
                    } catch (failure: Exception) {
                        problem = failure.message ?: "The name could not be saved."
                        shell.haptics.reject()
                    } finally {
                        saving = false
                    }
                }
            }
        }
    }
}

/**
 * Whether what is open is a nested vault, a shared one or an account rather than this phone's own
 * vault. The master password, the ways in, duress and emergency access all belong to that one.
 */
@Composable
internal fun insideAnother(): Boolean {
    val child by Pass.child.collectAsStateWithLifecycle()
    val account by Pass.account.collectAsStateWithLifecycle()
    return child != null || account != null
}

/** A page of pages, so the root lists what a thing is about rather than every screen. */
@Composable
private fun SettingsHub(title: String, route: String, content: @Composable () -> Unit) {
    WmScreen(title, route = route, onBack = back(), content = content)
}

@Composable
private fun AppearanceHub() {
    val nav = LocalShell.current.nav
    SettingsHub("Appearance", "settings/appearance") {
        SettingsGroup("How it looks") {
            item {
                NavRow("Style and theme", "Style, theme, dark mode and motion", route = "settings/look", accent = routeAccent("settings/look"), icon = PassIcons.Palette) { nav.navigate("settings/look") }
            }
            item {
                NavRow("Icons", "App icons, site icons and these ones", route = "settings/icons", accent = routeAccent("settings/icons"), icon = PassIcons.Image) { nav.navigate("settings/icons") }
            }
        }
        SettingsGroup("What it shows") {
            item {
                NavRow("Vault list", "Layout, sorting, rows and gestures", route = "settings/list", accent = routeAccent("settings/list"), icon = PassIcons.ViewAgenda) { nav.navigate("settings/list") }
            }
            item {
                NavRow("Navigation", "Pages, labels and buttons", route = "settings/navigation", accent = routeAccent("settings/navigation"), icon = PassIcons.Dashboard) { nav.navigate("settings/navigation") }
            }
            item {
                NavRow("Item page", "Buttons, fields and history", route = "settings/entry", accent = routeAccent("settings/entry"), icon = PassIcons.Description) { nav.navigate("settings/entry") }
            }
            item {
                NavRow("Codes", "Size, grouping and privacy", route = "settings/codes", accent = routeAccent("settings/codes"), icon = PassIcons.Pin) { nav.navigate("settings/codes") }
            }
            item {
                NavRow("Widgets", "Colors, the quick bar and the lock button", route = "settings/widgets", accent = routeAccent("settings/widgets"), icon = PassIcons.Widgets) { nav.navigate("settings/widgets") }
            }
        }
    }
}

@Composable
private fun EditingHub() {
    val nav = LocalShell.current.nav
    SettingsHub("Adding and editing", "settings/editing") {
        SettingsGroup("New items") {
            item {
                NavRow("Add menu", "Which types are offered, and in what order", route = "settings/add", accent = routeAccent("settings/add"), icon = PassIcons.Add) { nav.navigate("settings/add") }
            }
            item {
                NavRow("Generator", "What a new password looks like", route = "settings/generator", accent = routeAccent("settings/generator"), icon = PassIcons.Casino) { nav.navigate("settings/generator") }
            }
        }
        SettingsGroup("Changing them") {
            item {
                NavRow("Editor", "What starts open or folded", route = "settings/editor", accent = routeAccent("settings/editor"), icon = PassIcons.Edit) { nav.navigate("settings/editor") }
            }
        }
    }
}

@Composable
private fun ToolsHub() {
    val nav = LocalShell.current.nav
    SettingsHub("Tools", "settings/tools") {
        SettingsGroup("Addresses and names") {
            item {
                NavRow("Email aliases", "SimpleLogin, addy.io, Firefox Relay, DuckDuckGo", route = "settings/aliases", accent = routeAccent("settings/aliases"), icon = PassIcons.AlternateEmail) { nav.navigate("settings/aliases") }
            }
            item {
                NavRow("Disposable inbox", "A throwaway address for one sign-up", route = "settings/inbox", accent = routeAccent("settings/inbox"), icon = PassIcons.Inbox) { nav.navigate("settings/inbox") }
            }
            item {
                NavRow("Username checker", "See which sites have a name free", route = "settings/usernames", accent = routeAccent("settings/usernames"), icon = PassIcons.PersonSearch) { nav.navigate("settings/usernames") }
            }
        }
        SettingsGroup("Passwords") {
            item {
                NavRow("Compare two passwords", route = "settings/compare", accent = routeAccent("settings/compare"), icon = PassIcons.Balance) { nav.navigate("settings/compare") }
            }
        }
    }
}

/** The Tools tab: the same tools, a thumb away, for anyone who puts them in the dock. */
@Composable
fun ToolsBody() {
    val nav = LocalShell.current.nav
    SettingsGroup {
        item {
            NavRow("Email aliases", icon = PassIcons.AlternateEmail) { nav.navigate("settings/aliases") }
        }
        item {
            NavRow("Disposable inbox", icon = PassIcons.Inbox) { nav.navigate("settings/inbox") }
        }
        item {
            NavRow("Username checker", icon = PassIcons.PersonSearch) { nav.navigate("settings/usernames") }
        }
        item {
            NavRow("Breaches", icon = PassIcons.LocalFireDepartment) { nav.navigate("settings/breaches") }
        }
        item {
            NavRow("Compare two passwords", icon = PassIcons.Balance) { nav.navigate("settings/compare") }
        }
        item {
            NavRow("Settings", icon = PassIcons.Settings) { nav.navigate("settings") }
        }
    }
}

// ---- security ----

@Composable
private fun SecurityScreen() {
    val shell = LocalShell.current
    val prefs = shell.prefs
    val context = LocalContext.current
    val inside = insideAnother()
    val revision by Pass.revision.collectAsStateWithLifecycle()
    var slots by remember { mutableStateOf<List<SlotView>>(emptyList()) }
    var sheet by rememberSaveable { mutableStateOf<String?>(null) }
    var refresh by remember { mutableStateOf(0) }
    // Read again each time this page comes back, as from a browser's own settings.
    var browsers by remember { mutableStateOf<List<com.wasimaster.wmpass.system.BrowserAutofill.Browser>>(emptyList()) }
    var passkeysChosen by remember { mutableStateOf<Boolean?>(null) }
    val browserScope = androidx.compose.runtime.rememberCoroutineScope()
    androidx.lifecycle.compose.LifecycleResumeEffect(Unit) {
        if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            passkeysChosen = com.wasimaster.wmpass.system.PasskeyService.chosen(context)
        }
        browserScope.launch { browsers = com.wasimaster.wmpass.system.BrowserAutofill.browsers(context) }
        onPauseOrDispose { }
    }
    LaunchedEffect(revision, refresh) { slots = runCatching { Pass.slots() }.getOrDefault(emptyList()) }
    // Keyboard and watch access start on once their companion is really there; the toggles show what was decided.
    LaunchedEffect(Unit) {
        if (com.wasimaster.wmpass.system.KeyboardProvider.installed(context)) prefs.switchOnFirstTime(prefs.keyboardAccess)
        prefs.wearAccess.load()
    }
    val quick = remember { runCatching { QuickUnlock(context) }.getOrNull() }
    var quickOn by remember { mutableStateOf(quick?.enrolledFile() != null) }
    val keyFile = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            pendingKeyFile = context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
            sheet = "keyfile"
        }
    }
    WmScreen("Security", route = "settings/security", onBack = back()) {
        SettingsGroup("Locking", modifier = Modifier.helpAnchor("group:security.locking")) {
            item {
                ChoiceSetting(
                    "Lock after leaving the app",
                    info = infoFor("lock_after"),
                    options = listOf(0 to "At once", 60 to "1 min", 300 to "5 min", 900 to "15 min", 1800 to "30 min", 3600 to "1 h", -1 to "Never"),
                    selected = prefs.lockAfter,
                    icon = PassIcons.LockClock,
                    detail = choiceDetail("lock_after"),
                ) { prefs.updateLockAfter(it) }
            }
            // Enrolling keeps the key of whatever is open, which here is not the vault the door opens.
            if (!inside) item {
                ToggleSetting(
                    "Unlock with fingerprint",
                    "Your phone's secure hardware holds the key. A new fingerprint added to the phone turns this off.",
                    quickOn,
                    info = Help.info("action.fingerprint_unlock"),
                    icon = PassIcons.Fingerprint,
                    enabled = quick != null,
                ) { on ->
                    if (!on) {
                        quick?.disable()
                        quickOn = false
                    } else {
                        val activity = context as? FragmentActivity ?: return@ToggleSetting
                        val file = Pass.currentFileName ?: return@ToggleSetting
                        val cipher = runCatching { quick?.cipherForEnrolling(file) }.getOrNull() ?: return@ToggleSetting
                        val prompt = BiometricPrompt(
                            activity,
                            ContextCompat.getMainExecutor(context),
                            object : BiometricPrompt.AuthenticationCallback() {
                                override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                                    shell.launch {
                                        quick?.finishEnrolling(file, result.cryptoObject!!.cipher!!, Pass.keyForWrapping())
                                        quickOn = true
                                        shell.haptics.confirm()
                                    }
                                }
                            },
                        )
                        prompt.authenticate(
                            BiometricPrompt.PromptInfo.Builder()
                                .setTitle("Unlock WM Pass with your fingerprint")
                                .setNegativeButtonText("Cancel")
                                .setAllowedAuthenticators(androidx.biometric.BiometricManager.Authenticators.BIOMETRIC_STRONG)
                                .build(),
                            BiometricPrompt.CryptoObject(cipher),
                        )
                    }
                }
            }
            item {
                ToggleSetting(
                    "Block screenshots",
                    "Also hides the app in the recent apps list.",
                    prefs.screenProtection,
                    info = infoFor("screen_protection"),
                    icon = PassIcons.ScreenLockPortrait,
                ) { prefs.updateScreenProtection(it) }
            }
            item {
                ChoiceSetting(
                    "Clear the clipboard after",
                    info = infoFor("clipboard_seconds"),
                    options = listOf(15 to "15 s", 30 to "30 s", 60 to "1 min", 120 to "2 min", 300 to "5 min", 0 to "Never"),
                    selected = prefs.clipboardSeconds,
                    icon = PassIcons.ContentPaste,
                    detail = choiceDetail("clipboard_seconds"),
                ) { prefs.updateClipboard(it) }
            }
            item {
                ToggleSetting("Lock when the screen goes off", null, prefs.lockScreenOff.value, info = infoFor("lock_screen_off"), icon = PassIcons.ScreenLockPortrait) { prefs.lockScreenOff.set(it) }
            }
        }
        if (!inside) {
            SettingsGroup("Master password", modifier = Modifier.helpAnchor("group:security.master")) {
                item {
                    NavRow("Change it", "Old backups still open with the old password", icon = PassIcons.Password, info = Help.info("action.change_password")) { sheet = "change" }
                }
                item {
                    NavRow("Change it and rekey", "A new vault key too, so old copies of the file cannot follow new changes", icon = PassIcons.LockReset, info = Help.info("action.rekey")) { sheet = "rekey" }
                }
            }
            SettingsGroup("Unlock methods", info = Help.info("group.security.methods"), modifier = Modifier.helpAnchor("group:security.methods")) {
                slots.forEach { slot ->
                    item {
                        NavRow(slot.label.ifEmpty { "Password ${slot.index + 1}" }, icon = PassIcons.Key) { sheet = "slot:${slot.index}" }
                    }
                }
                item {
                    NavRow("Add a password", icon = PassIcons.Add, info = Help.info("action.add_password")) { sheet = "add" }
                }
                item {
                    NavRow("Add a key file", "Both the password and the file will be needed", icon = PassIcons.FileOpen, info = Help.info("action.add_key_file")) { keyFile.launch(arrayOf("*/*")) }
                }
                item {
                    NavRow("Add a security key", "YubiKey or another FIDO2 key, by USB or NFC", icon = PassIcons.SecurityKey, info = Help.info("action.add_security_key")) { shell.nav.navigate("settings/hardware") }
                }
            }
            SettingsGroup("Duress", modifier = Modifier.helpAnchor("group:security.duress")) {
                item {
                    NavRow("Wipe password", "Erases the vault on this device.", icon = PassIcons.Dangerous, info = Help.info("action.wipe_password")) { sheet = "duress:wipe" }
                }
                item {
                    NavRow("Lockout password", "Refuses every attempt for an hour.", icon = PassIcons.Lock, info = Help.info("action.lockout_password")) { sheet = "duress:lock" }
                }
                item {
                    NavRow("Decoy vault", "A separate vault with its own password.", icon = PassIcons.Layers, info = Help.info("action.decoy_vault")) { sheet = "decoy" }
                }
                item {
                    NavRow("Lock and refuse passwords now", "Every password is refused for an hour.", icon = PassIcons.LockClock, info = Help.info("action.panic_now")) { sheet = "panic_now" }
                }
            }
        }
        SettingsGroup("Autofill and panic", info = Help.info("group.security.autofill")) {
            item {
                ToggleSetting("Inline suggestions", "Show saved logins in the suggestion row of any keyboard that has one, such as Gboard or WM Keyboard.", prefs.autofillInline.value, info = infoFor("autofill_inline"), icon = PassIcons.Keyboard) { prefs.autofillInline.set(it) }
            }
            item {
                ToggleSetting("Offer to save passwords", "Ask after you sign in with a new or changed password.", prefs.autofillSave.value, info = infoFor("autofill_save"), icon = PassIcons.Key) { prefs.autofillSave.set(it) }
            }
            item {
                ToggleSetting(
                    "Let WM Keyboard fill",
                    "Its WM Pass tool can list your logins and type them, and unlock the vault with your fingerprint or master password without leaving the app you are in. Its settings can fill API keys from here or save new ones. A password it types passes through the keyboard. On by default when WM Keyboard is installed.",
                    prefs.keyboardAccess.value,
                    info = infoFor("keyboard_access"),
                    icon = PassIcons.Keyboard,
                ) { prefs.keyboardAccess.set(it) }
            }
            item {
                ToggleSetting(
                    "Let WM Translate fill",
                    "WM Translate can list your API key items and fill a provider key from one, or save a key you type there. It sees no other kind of item. Off until you turn it on.",
                    prefs.translateAccess.value,
                    info = infoFor("translate_access"),
                    icon = PassIcons.Key,
                ) { prefs.translateAccess.set(it) }
            }
            item {
                ToggleSetting(
                    "Show on widgets",
                    "While the vault is open, the Codes and Favorites widgets on your home screen show codes and the names of favorites. Locked, they show nothing.",
                    prefs.widgetAccess.value,
                    info = infoFor("widget_access"),
                    icon = PassIcons.Widgets,
                ) {
                    prefs.widgetAccess.set(it)
                    com.wasimaster.wmpass.system.widgets.WidgetFeed.redraw(context)
                }
            }
            if (com.wasimaster.wmpass.BuildConfig.WATCH) {
                item {
                    ToggleSetting(
                        "Show on my watch",
                        "While the vault is open here, your paired watch can show one-time codes and favorites. The watch keeps nothing. On once a watch with WM Pass asks.",
                        prefs.wearAccess.value,
                        info = infoFor("wear_access"),
                        icon = PassIcons.Key,
                    ) { prefs.wearAccess.set(it) }
                }
            }
            item {
                NavRow("Autofill service", "Set WM Pass as this device's autofill service", icon = PassIcons.TextFields, info = Help.info("action.autofill_service")) {
                    runCatching {
                        context.startActivity(
                            android.content.Intent(android.provider.Settings.ACTION_REQUEST_SET_AUTOFILL_SERVICE)
                                .setData(android.net.Uri.parse("package:${context.packageName}")),
                        )
                    }
                }
            }
            if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                item {
                    NavRow(
                        "Passkeys",
                        when (passkeysChosen) {
                            true -> "Apps and browsers can save and use passkeys here"
                            false -> "Off. Turn WM Pass on as a passkey provider"
                            null -> "Choose WM Pass as a passkey provider"
                        },
                        icon = PassIcons.KeyVertical,
                        info = Help.info("action.passkey_provider"),
                    ) { com.wasimaster.wmpass.system.PasskeyService.openSetting(context) }
                }
            }
            // Chrome and the browsers built on it fill from their own password manager until told
            // otherwise, and then WM Pass never sees their pages.
            browsers.forEach { browser ->
                item {
                    NavRow(
                        browser.label,
                        if (browser.usesAutofill) {
                            "Fills with your autofill service"
                        } else {
                            "Fills from its own password manager. Open it and turn on Autofill using another service"
                        },
                        icon = PassIcons.Language,
                        info = Help.info("action.browser_autofill"),
                    ) { com.wasimaster.wmpass.system.BrowserAutofill.openSetting(context, browser.pkg) }
                }
            }
            item {
                ChoiceSetting(
                    "When a panic app signals",
                    info = infoFor("panic_action"),
                    subtitle = when (prefs.panicAction) {
                        "wipe" -> "Erases the vault on this phone, for the apps below only."
                        "lock" -> "Locks and refuses passwords for an hour."
                        else -> "Panic signals are ignored."
                    },
                    options = listOf("none" to "None", "lock" to "Lock", "wipe" to "Wipe"),
                    selected = prefs.panicAction,
                    icon = PassIcons.Dangerous,
                    detail = choiceDetail("panic_action"),
                ) { action ->
                    // A wipe needs an app it may come from, so choosing one comes first.
                    if (action == "wipe" && prefs.panicApps.isEmpty()) sheet = "panic:wipe" else prefs.updatePanic(action)
                }
            }
            if (prefs.panicAction != "none") {
                item {
                    val names = prefs.panicApps.map { pkg -> com.wasimaster.wmpass.system.PanicActivity.KNOWN[pkg] ?: com.wasimaster.wmpass.system.Trust.labelOf(context, pkg) }
                    NavRow(
                        "Panic apps",
                        when {
                            names.isNotEmpty() -> names.joinToString(", ")
                            prefs.panicAction == "lock" -> "Any app may ask for a lock. Choose apps to listen to them alone."
                            else -> "None chosen"
                        },
                        icon = PassIcons.Smartphone,
                        info = infoFor("panic_app"),
                    ) { sheet = "panic" }
                }
            }
        }
        if (!inside) {
            SettingsGroup("Emergency access", modifier = Modifier.helpAnchor("group:security.emergency")) {
                item {
                    NavRow("Emergency kit", "Split your key between trusted people", icon = PassIcons.FamilyRestroom, info = Help.info("action.emergency_kit")) { sheet = "kit" }
                }
            }
        }
        if (!com.wasimaster.wmpass.BuildConfig.OFFLINE) {
            SettingsGroup("Network", modifier = Modifier.helpAnchor("group:security.network")) {
                item {
                    ToggleSetting(
                        "Allow network features",
                        "Breach checks, aliases, sync servers and accounts. Off, nothing leaves this phone.",
                        prefs.networkAllowed,
                        info = infoFor("network_allowed"),
                        icon = PassIcons.Language,
                    ) { prefs.updateNetworkAllowed(it) }
                }
            }
        }
    }
    val current = sheet
    when {
        current == "change" -> ChangePasswordSheet(rekey = false) { sheet = null }
        current == "rekey" -> ChangePasswordSheet(rekey = true) { sheet = null }
        current == "add" -> AddPasswordSheet("Add a password", "Opens the same vault.", "open") { sheet = null; refresh++ }
        current == "keyfile" -> AddPasswordSheet("Password for the key file", "This password and the file together will open the vault.", "open", keyFile = true) { sheet = null; refresh++ }
        current == "duress:wipe" -> AddPasswordSheet(
            "Wipe password",
            "Entering this erases the vault on this device. Flash storage may keep traces, and backups and synced copies are not affected.",
            "wipe",
        ) { sheet = null; refresh++ }
        current == "duress:lock" -> AddPasswordSheet("Lockout password", "Refuses every attempt for an hour.", "lock") { sheet = null; refresh++ }
        current == "decoy" -> DecoySheet { sheet = null }
        current == "kit" -> KitSheet { sheet = null }
        current == "panic_now" -> ConfirmSheet(
            "Lock and refuse passwords for an hour?",
            "Nothing is lost. Every password is refused for an hour, the right one included.",
            "Lock it",
            danger = false,
            onDismiss = { sheet = null },
        ) { shell.launch { shell.orSay { Pass.panic() } } }
        current == "panic" || current == "panic:wipe" -> PanicAppsSheet(wiping = current == "panic:wipe" || prefs.panicAction == "wipe", onDismiss = { sheet = null }) { apps ->
            prefs.updatePanic(if (current == "panic:wipe") "wipe" else prefs.panicAction, apps)
            sheet = null
        }
        current?.startsWith("slot:") == true -> {
            val index = current.removePrefix("slot:").toInt()
            ConfirmSheet(
                "Remove this way in?",
                "It will stop opening the vault. The file keeps at least one other way in.",
                "Remove",
                onDismiss = { sheet = null },
            ) {
                shell.launch {
                    runCatching { Pass.change("slot.remove") { put("index", index) } }
                    refresh++
                }
            }
        }
    }
}

/** Key file bytes between the picker and the sheet that uses them. */
private var pendingKeyFile: ByteArray? = null

@Composable
private fun ChangePasswordSheet(rekey: Boolean, onDismiss: () -> Unit) {
    val colors = palette
    val shell = LocalShell.current
    val old = rememberTextFieldState()
    val new = rememberTextFieldState()
    var error by remember { mutableStateOf<String?>(null) }
    // A wrong current password is said under that field, not under the new one.
    var wrongCurrent by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    PassSheet(onDismiss, if (rekey) "Change it and rekey" else "Change your password") {
        Text(
            if (rekey) {
                "The vault gets a new key and is encrypted again. Any other way in stops working until you add it back."
            } else {
                "The vault key stays the same, so a backup made earlier still opens with the old password."
            },
            color = colors.textMid,
            style = MaterialTheme.typography.bodyMedium,
        )
        Spacer(Modifier.height(14.dp))
        PasswordPill(old, "Current password", error = wrongCurrent)
        if (wrongCurrent) {
            Spacer(Modifier.height(4.dp))
            Text("That is not the current password.", color = colors.danger, style = MaterialTheme.typography.bodySmall)
        }
        Spacer(Modifier.height(10.dp))
        PasswordPill(new, "New password")
        error?.let {
            Spacer(Modifier.height(8.dp))
            Text(it, color = colors.danger, style = MaterialTheme.typography.bodyMedium)
        }
        Spacer(Modifier.height(16.dp))
        PrimaryButton(if (busy) "Working…" else "Change", Modifier.fillMaxWidth(), enabled = !busy && old.text.isNotEmpty() && new.text.isNotEmpty()) {
            busy = true
            error = null
            wrongCurrent = false
            shell.launch {
                val current = old.text.toString().toByteArray()
                val next = new.text.toString().toByteArray()
                try {
                    val right = if (rekey) Pass.verify(current) else Pass.changePassword(current, next)
                    if (!right) {
                        wrongCurrent = true
                        shell.haptics.reject()
                    } else {
                        if (rekey) Pass.rekey(next)
                        shell.haptics.confirm()
                        onDismiss()
                    }
                } catch (failure: NativeFailure) {
                    error = failure.message
                } finally {
                    current.fill(0)
                    next.fill(0)
                    busy = false
                }
            }
        }
    }
}

@Composable
private fun AddPasswordSheet(title: String, body: String, action: String, keyFile: Boolean = false, onDismiss: () -> Unit) {
    val colors = palette
    val shell = LocalShell.current
    val field = rememberTextFieldState()
    val label = rememberTextFieldState()
    var error by remember { mutableStateOf<String?>(null) }
    PassSheet(onDismiss, title) {
        Text(body, color = colors.textMid, style = MaterialTheme.typography.bodyMedium)
        Spacer(Modifier.height(14.dp))
        SheetField(label, "A name only you will see")
        Spacer(Modifier.height(10.dp))
        PasswordPill(field, "Password")
        error?.let {
            Spacer(Modifier.height(8.dp))
            Text(it, color = colors.danger, style = MaterialTheme.typography.bodyMedium)
        }
        Spacer(Modifier.height(16.dp))
        PrimaryButton("Add", Modifier.fillMaxWidth(), enabled = field.text.isNotEmpty()) {
            shell.launch {
                val secret = field.text.toString().toByteArray()
                val file = if (keyFile) pendingKeyFile else null
                try {
                    Pass.change("slot.add", secret = secret, blobs = listOfNotNull(file)) {
                        put("label", label.text.toString())
                        put("action", action)
                        if (file != null) put("factor", buildJsonObject { put("kind", "key_file") })
                    }
                    shell.haptics.confirm()
                    onDismiss()
                } catch (failure: NativeFailure) {
                    error = failure.message
                    shell.haptics.reject()
                } finally {
                    secret.fill(0)
                    file?.fill(0)
                    pendingKeyFile = null
                }
            }
        }
    }
}

@Composable
private fun DecoySheet(onDismiss: () -> Unit) {
    val colors = palette
    val shell = LocalShell.current
    val field = rememberTextFieldState()
    val name = rememberTextFieldState("Personal")
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    PassSheet(onDismiss, "A decoy vault") {
        Text(
            "A second vault, opened by its own password. The door looks the same either way and nothing in the file says it exists. This resists a quick look under pressure. It does not stand up to forensics, or to someone who has an older copy of your files.",
            color = colors.textMid,
            style = MaterialTheme.typography.bodyMedium,
        )
        Spacer(Modifier.height(14.dp))
        SheetField(name, "Its name")
        Spacer(Modifier.height(10.dp))
        PasswordPill(field, "Its password")
        error?.let {
            Spacer(Modifier.height(8.dp))
            Text(it, color = colors.danger, style = MaterialTheme.typography.bodyMedium)
        }
        Spacer(Modifier.height(16.dp))
        PrimaryButton(if (busy) "Making it…" else "Make it", Modifier.fillMaxWidth(), enabled = !busy && field.text.isNotEmpty()) {
            busy = true
            error = null
            shell.launch {
                val secret = field.text.toString().toByteArray()
                try {
                    Pass.createHidden(name.text.toString().ifBlank { "Personal" }, secret)
                    shell.haptics.confirm()
                    onDismiss()
                } catch (cancelled: kotlinx.coroutines.CancellationException) {
                    throw cancelled
                } catch (failure: Exception) {
                    error = failure.message ?: "The decoy vault could not be made."
                    shell.haptics.reject()
                } finally {
                    secret.fill(0)
                    busy = false
                }
            }
        }
    }
}

@Composable
private fun KitSheet(onDismiss: () -> Unit) {
    val colors = palette
    val shell = LocalShell.current
    var total by remember { mutableStateOf(3) }
    var threshold by remember { mutableStateOf(2) }
    var shares by remember { mutableStateOf<List<String>?>(null) }
    val save = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/plain")) { uri ->
        val list = shares
        if (uri != null && list != null) {
            val context = shell.nav.context
            context.contentResolver.openOutputStream(uri)?.use { out ->
                out.write(
                    buildString {
                        append("WM Pass emergency kit\n\nGive each person one share. Any $threshold of them, together with a copy of the vault file, can open it. They can do so at once: the waiting period is a promise between you, not something the software can enforce.\n\n")
                        list.forEachIndexed { index, share -> append("Share ${index + 1}\n$share\n\n") }
                    }.toByteArray(),
                )
            }
        }
    }
    PassSheet(onDismiss, "Emergency kit") {
        Text(
            "Your key is split into shares. Any $threshold of the $total people can open your vault together, and fewer learn nothing. They can do it at once: any waiting period is a promise between you, not something software can enforce.",
            color = colors.textMid,
            style = MaterialTheme.typography.bodyMedium,
        )
        Spacer(Modifier.height(14.dp))
        val list = shares
        if (list == null) {
            ChoiceSetting("People", options = (2..7).map { it to it.toString() }, selected = total) {
                total = it
                threshold = threshold.coerceAtMost(it)
            }
            ChoiceSetting("Needed together", options = (2..total).map { it to it.toString() }, selected = threshold) { threshold = it }
            Spacer(Modifier.height(12.dp))
            PrimaryButton("Make the shares", Modifier.fillMaxWidth()) {
                shell.launch {
                    val reply = Pass.change("emergency.kit") {
                        put("threshold", threshold)
                        put("total", total)
                    }
                    shares = reply.secret?.consumeText()?.split('\n')
                }
            }
        } else {
            Text("Save this file, print it, and delete the file once each person has their share.", color = colors.text, style = MaterialTheme.typography.bodyMedium)
            Spacer(Modifier.height(12.dp))
            PrimaryButton("Save the kit", Modifier.fillMaxWidth(), icon = PassIcons.Download) { save.launch("wm-pass-emergency-kit.txt") }
        }
    }
}

// ---- look ----

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun LookScreen() {
    val shell = LocalShell.current
    val prefs = shell.prefs
    val colors = palette
    WmScreen("Style and theme", route = "settings/look", onBack = back()) {
        SettingsGroup("Interface") {
            item {
                ChoiceSetting(
                    "Style",
                    subtitle = if (prefs.uiStyle == "glass") "Blur, glow and larger animations." else "Plain surfaces and the usual Android layout.",
                    info = infoFor("ui_style"),
                    options = listOf("standard" to "Standard", "glass" to "Glass"),
                    selected = prefs.uiStyle,
                    icon = PassIcons.Layers,
                    detail = choiceDetail("ui_style"),
                ) { prefs.updateUiStyle(it) }
            }
            item {
                NavRow("Theme", "Dracula, Catppuccin, Nord, Solarized and more, or your own", icon = PassIcons.Palette, info = Help.info("action.theme_choose")) { shell.nav.navigate("settings/themes") }
            }
            item {
                ChoiceSetting(
                    "Dark mode",
                    info = infoFor("look"),
                    options = listOf(Look.SYSTEM to "System", Look.LIGHT to "Light", Look.DARK to "Dark", Look.OBSIDIAN to "Black"),
                    selected = prefs.look,
                    icon = PassIcons.Contrast,
                    detail = { look: Look -> Help.effectDetail("look", look.name)?.let { com.wasimaster.wmsuite.settings.ChoiceDetail(description = it) } },
                ) { prefs.updateLook(it) }
            }
            if (prefs.uiStyle == "glass") item {
                FlowRow(
                    Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp),
                    horizontalArrangement = Arrangement.spacedBy(14.dp),
                    verticalArrangement = Arrangement.spacedBy(14.dp),
                ) {
                    Accent.entries.forEach { accent ->
                        Box(
                            Modifier
                                .size(46.dp)
                                .clip(CircleShape)
                                .background(Brush.linearGradient(listOf(accent.from, accent.to)))
                                .then(if (accent == prefs.accent) Modifier.border(3.dp, colors.text, CircleShape) else Modifier)
                                .clickable(onClickLabel = accent.label) {
                                    shell.haptics.tick()
                                    prefs.updateAccent(accent)
                                },
                        )
                    }
                }
            }
        }
        SettingsGroup("Motion and touch") {
            item {
                ToggleSetting("Animations", "Turn off for shorter transitions.", prefs.richMotion.value, info = infoFor("rich_motion"), icon = PassIcons.Animation) { prefs.updateRichMotion(it) }
            }
            item {
                ToggleSetting("Vibration", "A small tap when something happens.", prefs.haptics.value, info = infoFor("haptics"), icon = PassIcons.Vibration) { prefs.haptics.set(it) }
            }
        }
    }
}

// ---- lists ----

@OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class)
@Composable
private fun EntryLine(entry: Summary, selected: Boolean, onHold: () -> Unit, onClick: () -> Unit) {
    val colors = palette
    Row(
        Modifier
            .fillMaxWidth()
            .then(if (selected) Modifier.background(colors.primary.copy(alpha = 0.16f)) else Modifier)
            .semantics { this.selected = selected }
            .combinedClickable(onClick = onClick, onLongClick = onHold, onLongClickLabel = "Select")
            .padding(horizontal = 16.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        SiteTile(entry.title, entry.site, entry.kind, size = 42.dp, label = entry.color, icon = entry.icon, app = entry.app)
        Spacer(Modifier.width(14.dp))
        Column(Modifier.weight(1f)) {
            Text(entry.title, color = colors.text, style = MaterialTheme.typography.bodyLarge.copy(fontWeight = FontWeight.SemiBold), maxLines = 1)
            if (entry.subtitle.isNotEmpty()) Text(entry.subtitle, color = colors.textMid, style = MaterialTheme.typography.bodyMedium, maxLines = 1)
        }
        if (selected) Icon(PassIcons.Check, null, tint = colors.primary, modifier = Modifier.size(22.dp))
    }
}

/**
 * The items picked on a page with a list of its own, by holding one and then tapping others. Only
 * those still in [items] count, so one restored or deleted meanwhile is not acted on again.
 */
@Stable
private class Picking(private val shell: Shell, private val ids: MutableList<String>, items: List<Summary>) {
    val chosen: List<String> = items.map { it.id }.filter { it in ids }

    fun toggle(id: String) {
        shell.haptics.tick()
        if (!ids.remove(id)) ids.add(id)
    }

    fun clear() = ids.clear()

    /** A tap: picks too while anything is picked, and opens the item otherwise. */
    fun tapped(id: String) = if (chosen.isEmpty()) shell.open(id) else toggle(id)

    /** One `entries.bulk` call on everything picked. */
    fun bulk(op: String, args: kotlinx.serialization.json.JsonObjectBuilder.() -> Unit = {}) {
        val acted = chosen
        clear()
        shell.launch {
            Pass.change("entries.bulk") {
                put("ids", kotlinx.serialization.json.buildJsonArray { acted.forEach { add(kotlinx.serialization.json.JsonPrimitive(it)) } })
                put("op", op)
                args()
            }
        }
    }
}

@Composable
private fun rememberPicking(items: List<Summary>): Picking {
    val shell = LocalShell.current
    val ids = remember { androidx.compose.runtime.mutableStateListOf<String>() }
    val picking = Picking(shell, ids, items)
    androidx.activity.compose.BackHandler(picking.chosen.isNotEmpty()) { picking.clear() }
    return picking
}

/** How many are picked and what can be done to them, held under the title while the list scrolls. */
@Composable
private fun PickedBar(picking: Picking, actions: @Composable androidx.compose.foundation.layout.RowScope.() -> Unit) {
    if (picking.chosen.isEmpty()) return
    val colors = palette
    Row(
        Modifier.fillMaxWidth().background(colors.surface2).padding(horizontal = 8.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        RowIconButton(PassIcons.Close, "Stop selecting") { picking.clear() }
        Text("${picking.chosen.size} selected", color = colors.text, style = MaterialTheme.typography.titleSmall, maxLines = 1, modifier = Modifier.weight(1f))
        actions()
    }
}

/** How long deleted items are kept, in words. 0 is until the trash is emptied by hand. */
internal fun trashDaysText(days: Int): String = when (days) {
    0 -> "Until I empty it"
    1 -> "1 day"
    else -> "$days days"
}

/** The [offered] amounts and the one in use, smallest first, with 0 last since here it means no limit. */
internal fun withNoLimit(offered: List<Int>, current: Int): List<Int> =
    (offered + current + 0).distinct().sortedBy { if (it == 0) Int.MAX_VALUE else it }

@Composable
private fun TrashScreen() {
    val shell = LocalShell.current
    val colors = palette
    val revision by Pass.revision.collectAsStateWithLifecycle()
    var items by remember { mutableStateOf<List<Summary>>(emptyList()) }
    var days by remember { mutableStateOf(30) }
    var confirm by remember { mutableStateOf(false) }
    LaunchedEffect(revision) {
        items = runCatching { Pass.trashed() }.getOrDefault(emptyList())
        days = runCatching { Pass.info().trashDays }.getOrDefault(30)
    }
    val picking = rememberPicking(items)
    var purging by remember { mutableStateOf(false) }
    WmScreen(
        "Trash",
        route = "settings/trash",
        onBack = back(),
        pinned = {
            PickedBar(picking) {
                QuietButton("Restore", height = 40.dp, tint = colors.primary, icon = PassIcons.RestoreFromTrash) { picking.bulk("restore") }
                QuietButton("Delete", height = 40.dp, tint = colors.danger, icon = PassIcons.Delete) { purging = true }
            }
        },
    ) {
        SettingsGroup {
            item {
                ChoiceSetting(
                    "Keep deleted items for",
                    info = Help.info("action.trash_keep"),
                    options = withNoLimit(listOf(7, 30, 90, 365), days).map { it to trashDaysText(it) },
                    selected = days,
                    icon = PassIcons.Timer,
                ) { value ->
                    days = value
                    shell.launch { Pass.change("vault.prefs") { put("trash_days", value) } }
                }
            }
        }
        if (items.isEmpty()) {
            Text("Nothing in the trash.", color = colors.textMid, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.padding(24.dp))
        } else {
            SettingsGroup {
                items.forEach { entry ->
                    item {
                        EntryLine(entry, entry.id in picking.chosen, onHold = { picking.toggle(entry.id) }) { picking.tapped(entry.id) }
                    }
                }
            }
            Spacer(Modifier.height(16.dp))
            QuietButton("Empty the trash", Modifier.fillMaxWidth().padding(horizontal = 16.dp), PassIcons.Delete, colors.danger) { confirm = true }
        }
    }
    if (purging) {
        val count = picking.chosen.size
        ConfirmSheet(
            if (count == 1) "Delete 1 item for good?" else "Delete $count items for good?",
            "Their passwords, history and attachments go with them. A backup made before now would still hold them.",
            "Delete for good",
            onDismiss = { purging = false },
        ) { picking.bulk("purge") }
    }
    if (confirm) {
        ConfirmSheet("Empty the trash?", "These ${items.size} items and their attachments will be deleted for good.", "Delete them for good", onDismiss = { confirm = false }) {
            shell.launch {
                Pass.change("entries.bulk") {
                    put("op", "purge")
                    put("ids", kotlinx.serialization.json.buildJsonArray { items.forEach { add(kotlinx.serialization.json.JsonPrimitive(it.id)) } })
                }
            }
        }
    }
}

@Composable
private fun ShelfScreen() {
    val shell = LocalShell.current
    val colors = palette
    val revision by Pass.revision.collectAsStateWithLifecycle()
    val field = rememberTextFieldState()
    var open by remember { mutableStateOf(false) }
    var checking by remember { mutableStateOf(false) }
    var items by remember { mutableStateOf<List<Summary>>(emptyList()) }
    var error by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(revision, open) {
        open = runCatching { Pass.info().shelfOpen }.getOrDefault(false)
        if (open) items = runCatching { Pass.search("hidden") }.getOrDefault(emptyList())
    }
    // Leaving the page puts the shelf away again; opening one of its items does not.
    fun leave() {
        if (open) shell.launch { runCatching { Pass.change("shelf.close") } }
        field.clearText()
        shell.nav.popBackStack()
    }
    androidx.activity.compose.BackHandler { leave() }
    // After the page's own, so going back first lets go of what is picked.
    val picking = rememberPicking(if (open) items else emptyList())
    WmScreen(
        "Hidden shelf",
        route = "settings/shelf",
        onBack = { leave() },
        pinned = {
            PickedBar(picking) {
                QuietButton("Take off the shelf", height = 40.dp, tint = colors.primary, icon = PassIcons.Visibility) { picking.bulk("hide") { put("flag", false) } }
            }
        },
    ) {
        com.wasimaster.wmpass.ui.help.Hint(shell.prefs, "shelf", "screen.shelf", Modifier.padding(horizontal = 16.dp, vertical = 4.dp))
        if (!open) {
            Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
                Text(
                    "Entries on the shelf stay out of every list, search and autofill until you open it with your password. It closes again when you leave this page or the vault locks.",
                    color = colors.textMid,
                    style = MaterialTheme.typography.bodyLarge,
                    modifier = Modifier.padding(horizontal = 4.dp),
                )
                Spacer(Modifier.height(16.dp))
                PasswordPill(field, "Master password")
                error?.let {
                    Spacer(Modifier.height(8.dp))
                    Text(it, color = colors.danger, style = MaterialTheme.typography.bodyMedium)
                }
                Spacer(Modifier.height(12.dp))
                // The password is stretched the same way as at the door, which takes a moment.
                androidx.compose.animation.AnimatedVisibility(checking) {
                    androidx.compose.material3.LinearProgressIndicator(
                        color = colors.primary,
                        trackColor = colors.surface3,
                        modifier = Modifier.fillMaxWidth().padding(bottom = 12.dp).clip(androidx.compose.foundation.shape.CircleShape),
                    )
                }
                PrimaryButton(if (checking) "Checking the password…" else "Open the shelf", Modifier.fillMaxWidth(), enabled = field.text.isNotEmpty() && !checking) {
                    checking = true
                    error = null
                    shell.launch {
                        val secret = field.text.toString().toByteArray()
                        try {
                            Pass.change("shelf.open", secret = secret)
                            field.clearText()
                            open = true
                            shell.haptics.confirm()
                        } catch (failure: NativeFailure) {
                            error = failure.message
                            shell.haptics.reject()
                        } finally {
                            secret.fill(0)
                            checking = false
                        }
                    }
                }
            }
        } else {
            if (items.isEmpty()) {
                Text("The shelf is empty.", color = colors.textMid, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.padding(24.dp))
            } else {
                SettingsGroup {
                    items.forEach { entry ->
                        item {
                            EntryLine(entry, entry.id in picking.chosen, onHold = { picking.toggle(entry.id) }) { picking.tapped(entry.id) }
                        }
                    }
                }
            }
            Spacer(Modifier.height(16.dp))
            QuietButton("Close the shelf", Modifier.fillMaxWidth().padding(horizontal = 16.dp), PassIcons.VisibilityLock) {
                shell.launch {
                    Pass.change("shelf.close")
                    open = false
                }
            }
        }
    }
}

@Composable
private fun FoldersScreen() {
    val shell = LocalShell.current
    val colors = palette
    val folders by Pass.folders.collectAsStateWithLifecycle()
    val entries by Pass.entries.collectAsStateWithLifecycle()
    var editing by remember { mutableStateOf<String?>(null) }
    var removing by remember { mutableStateOf(false) }
    var adding by remember { mutableStateOf(false) }
    WmScreen("Folders", route = "settings/folders", onBack = back()) {
        SettingsGroup {
            folders.forEach { folder ->
                val count = entries.count { it.folder == folder.id }
                item {
                    NavRow(folder.name, value = count.toString(), icon = PassIcons.Folder) { editing = folder.id }
                }
            }
            item {
                NavRow("New folder", icon = PassIcons.Add, info = Help.info("action.new_folder")) { adding = true }
            }
        }
    }
    if (adding) {
        NameSheet("New folder", "", onDismiss = { adding = false }) { name ->
            shell.launch { Pass.change("folder.add") { put("name", name) } }
        }
    }
    val folder = folders.firstOrNull { it.id == editing }
    if (folder != null) {
        PassSheet({ editing = null }, folder.name) {
            val name = rememberTextFieldState(folder.name)
            SheetField(name, "Name")
            Spacer(Modifier.height(14.dp))
            PrimaryButton("Rename", Modifier.fillMaxWidth(), enabled = name.text.isNotBlank()) {
                shell.launch {
                    Pass.change("folder.rename") {
                        put("id", folder.id)
                        put("name", name.text.toString().trim())
                    }
                    editing = null
                }
            }
            Spacer(Modifier.height(10.dp))
            QuietButton("Remove the folder", Modifier.fillMaxWidth(), PassIcons.Delete, colors.danger) { removing = true }
            Spacer(Modifier.height(6.dp))
            Text("What is in it stays in the vault, in no folder.", color = colors.textMid, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(start = 6.dp))
        }
    }
    if (folder != null && removing) {
        ConfirmSheet("Remove the folder?", "What is in it stays in the vault, in no folder.", "Remove", onDismiss = { removing = false }) {
            editing = null
            shell.launch { Pass.change("folder.remove") { put("id", folder.id) } }
        }
    }
}

@Composable
fun NameSheet(title: String, initial: String, onDismiss: () -> Unit, onDone: (String) -> Unit) {
    val name = remember { TextFieldState(initial) }
    PassSheet(onDismiss, title) {
        SheetField(name, "Name")
        Spacer(Modifier.height(14.dp))
        PrimaryButton("Done", Modifier.fillMaxWidth(), enabled = name.text.isNotBlank()) {
            onDone(name.text.toString().trim())
            onDismiss()
        }
    }
}

// ---- import and export ----

private val ImportFormats = "1Password, Apple Passwords, Avast, Avira, Bitwarden, Buttercup, Chrome and other Chromium browsers, Dashlane, Enpass, Firefox, Kaspersky, KeePass and KeePassXC, Keeper, LastPass, mSecure, NordPass, Password Safe, Proton Pass, Psono, RoboForm, SafeInCloud, Sticky Password and Zoho Vault. Authenticators: Aegis, 2FAS, andOTP, Authenticator Pro, Bitwarden Authenticator, Ente, FreeOTP+, LastPass Authenticator, Proton Authenticator and Raivo files, and Google Authenticator's export codes, scanned or from a screenshot."

/** Each app's export steps, on the website, with the mark the vault would give it. */
private class ExportGuide(val page: String, val name: String, val brand: String? = null)

private const val ExportGuides = "https://wmpass.pages.dev/guides/import/"

private val ExportGuideList = listOf(
    ExportGuide("1password", "1Password", "1password"),
    ExportGuide("apple-passwords", "Apple Passwords", "apple"),
    ExportGuide("avast-passwords", "Avast Passwords", "avast"),
    ExportGuide("avira-password-manager", "Avira Password Manager", "avira"),
    ExportGuide("bitwarden", "Bitwarden", "bitwarden"),
    ExportGuide("brave", "Brave", "brave"),
    ExportGuide("buttercup", "Buttercup"),
    ExportGuide("dashlane", "Dashlane", "dashlane"),
    ExportGuide("enpass", "Enpass", "enpass"),
    ExportGuide("firefox", "Firefox", "firefox"),
    ExportGuide("chrome", "Google Password Manager", "googlechrome"),
    ExportGuide("kaspersky-password-manager", "Kaspersky Password Manager", "kaspersky"),
    ExportGuide("keepass", "KeePass and KeePassXC", "keepassxc"),
    ExportGuide("keepass2android", "Keepass2Android"),
    ExportGuide("keepassdx", "KeePassDX"),
    ExportGuide("keeper", "Keeper", "keeper"),
    ExportGuide("lastpass", "LastPass", "lastpass"),
    ExportGuide("microsoft-edge", "Microsoft Edge"),
    ExportGuide("msecure", "mSecure"),
    ExportGuide("nordpass", "NordPass"),
    ExportGuide("opera", "Opera", "opera"),
    ExportGuide("password-safe", "Password Safe"),
    ExportGuide("proton-pass", "Proton Pass", "proton"),
    ExportGuide("psono", "Psono"),
    ExportGuide("roboform", "RoboForm"),
    ExportGuide("safeincloud", "SafeInCloud"),
    ExportGuide("sticky-password", "Sticky Password"),
    ExportGuide("zoho-vault", "Zoho Vault", "zoho"),
    ExportGuide("google-authenticator", "Google Authenticator", "googleauthenticator"),
    ExportGuide("2fas", "2FAS", "2fas"),
    ExportGuide("aegis", "Aegis", "aegisauthenticator"),
    ExportGuide("andotp", "andOTP"),
    ExportGuide("authenticator-pro", "Authenticator Pro"),
    ExportGuide("bitwarden-authenticator", "Bitwarden Authenticator", "bitwarden"),
    ExportGuide("ente-auth", "Ente Auth", "ente"),
    ExportGuide("freeotp-plus", "FreeOTP+"),
    ExportGuide("lastpass-authenticator", "LastPass Authenticator", "lastpass"),
    ExportGuide("proton-authenticator", "Proton Authenticator", "proton"),
    ExportGuide("raivo", "Raivo"),
)

/** The apps with a guide on the website. Each opens its page here, Android steps first. */
@Composable
private fun ExportGuideSheet(onDismiss: () -> Unit) {
    val colors = palette
    var reading by remember { mutableStateOf<ExportGuide?>(null) }
    reading?.let { guide ->
        // Back from a page comes back to the list.
        GuidePageSheet("${guide.page}.mdx", ExportGuides + guide.page + "/") { reading = null }
        return
    }
    PassSheet(onDismiss, "Export from your old app") {
        Column(Modifier.heightIn(max = 520.dp).verticalScroll(rememberScrollState())) {
            ExportGuideList.forEach { guide ->
                Row(
                    Modifier
                        .fillMaxWidth()
                        .clickable { reading = guide }
                        .padding(vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    SiteTile(guide.name, null, "login", size = 36.dp, icon = guide.brand?.let { "brand:$it" })
                    Spacer(Modifier.width(14.dp))
                    Text(guide.name, color = colors.text, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
                    Icon(PassIcons.ChevronRight, null, tint = colors.textLow, modifier = Modifier.size(18.dp))
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ImportScreen() {
    val shell = LocalShell.current
    val colors = palette
    val context = LocalContext.current
    var preview by remember { mutableStateOf<ImportPreview?>(null) }
    // Where the items go: this vault, or a nested one stepped into for the import and left after.
    val child by Pass.child.collectAsStateWithLifecycle()
    val state by Pass.state.collectAsStateWithLifecycle()
    var nested by remember { mutableStateOf<List<Pair<String, String>>>(emptyList()) }
    var enteredFor by remember { mutableStateOf<String?>(null) }
    var home by remember { mutableStateOf("") }
    LaunchedEffect(Unit) {
        if (child != null) return@LaunchedEffect
        home = (state as? com.wasimaster.wmpass.core.LockState.Unlocked)?.name.orEmpty()
        nested = runCatching {
            (Pass.plainCall("linked.list").json as kotlinx.serialization.json.JsonArray)
                .map { it as kotlinx.serialization.json.JsonObject }
                // A shared vault lives at a place of its own, set up from its page.
                .filter { it["shared"]?.jsonPrimitive?.content != "true" }
                .map { it["file"]!!.jsonPrimitive.content to it["name"]!!.jsonPrimitive.content }
        }.getOrDefault(emptyList())
    }
    // Leaving the page part-way puts the vault back as it was.
    DisposableEffect(Unit) {
        onDispose {
            if (enteredFor != null) shell.launch { Pass.leaveChild() }
        }
    }
    var bytes by remember { mutableStateOf<ByteArray?>(null) }
    var needsPassword by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var result by remember { mutableStateOf<String?>(null) }
    val password = rememberTextFieldState()
    // A KeePass database may also need its key file, or only that.
    var keyFile by remember { mutableStateOf<ByteArray?>(null) }
    // Or a YubiKey's challenge-response slot, as KeePassXC sets one up. Zero is none.
    var keySlot by remember { mutableStateOf(0) }
    val activity = context as? androidx.fragment.app.FragmentActivity
    val isKeePass = bytes?.let { it.size > 4 && it[0] == 0x03.toByte() && it[1] == 0xd9.toByte() && it[2] == 0xa2.toByte() && it[3] == 0x9a.toByte() } == true
    suspend fun read() {
        val data = bytes ?: return
        val secret = password.text.toString().toByteArray()
        var answer: ByteArray? = null
        try {
            // A YubiKey answers this file's challenge, and the answer goes in last.
            val host = activity
            if (keySlot != 0 && isKeePass && host != null) answer = com.wasimaster.wmpass.system.HardwareKeys.keepassAnswer(host, data, keySlot)
            val reply = Pass.plainCall("import.read", secret = secret, blobs = listOfNotNull(data, keyFile?.takeIf { isKeePass }, answer)) {
                put("response", answer != null)
            }
            preview = com.wasimaster.wmpass.core.Engine.json.decodeFromJsonElement(ImportPreview.serializer(), reply.json)
            needsPassword = false
            error = null
        } catch (failure: NativeFailure) {
            // A key that did not answer leaves the form as it is, with the reason.
            if (answer == null && keySlot != 0 && isKeePass) {
                error = failure.message
                return
            }
            needsPassword = failure.code == "needs_password" || failure.code == "wrong_password" || failure.message.orEmpty().contains("password", ignoreCase = true)
            error = if (needsPassword && password.text.isEmpty() && keyFile == null && keySlot == 0) null else failure.message
        } finally {
            secret.fill(0)
            answer?.fill(0)
        }
    }
    // Google Authenticator's export links, scanned or read from pictures. A long list comes as
    // several codes, and one import takes them all.
    var codes by remember { mutableStateOf(emptyList<String>()) }
    suspend fun takeCodes(found: List<String>) {
        val links = found.filter { it.startsWith("otpauth") }
        if (links.isEmpty()) {
            error = if (found.isEmpty()) "No QR code was found in that picture." else "That code is not an export from an authenticator app."
            return
        }
        codes = (codes + links).distinct()
        bytes?.fill(0)
        bytes = codes.joinToString("\n").toByteArray()
        preview = null
        result = null
        read()
    }
    fun scanCode() {
        error = null
        shell.scanTarget = { text -> shell.launch { takeCodes(listOf(text)) } }
    }
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            shell.launch {
                error = null
                // A screenshot or photo of an export code, rather than an export file.
                if (context.contentResolver.getType(uri)?.startsWith("image/") == true) {
                    takeCodes(com.wasimaster.wmpass.ui.vault.qrCodesIn(context, uri))
                    return@launch
                }
                codes = emptyList()
                bytes = context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
                preview = null
                result = null
                password.clearText()
                keyFile?.fill(0)
                keyFile = null
                keySlot = 0
                read()
            }
        }
    }
    val pickKeyFile = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            keyFile?.fill(0)
            keyFile = context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
            error = null
        }
    }
    var savedWifi by remember { mutableStateOf(false) }
    if (savedWifi) {
        com.wasimaster.wmpass.ui.vault.SavedWifiSheet(
            { savedWifi = false },
            onAdd = { network, existing ->
                val id = existing ?: Pass.change("entry.create") {
                    put("kind", "wifi")
                    put("title", network.ssid)
                    put(
                        "fields",
                        kotlinx.serialization.json.buildJsonObject {
                            put("ssid", network.ssid)
                            put("security", network.security)
                            put("hidden_ssid", network.hidden)
                        },
                    )
                }.obj["id"]!!.jsonPrimitive.content
                if (network.password.isNotEmpty()) {
                    val bytes = network.password.toByteArray()
                    Pass.change("entry.set_secret", secret = bytes) {
                        put("id", id)
                        put("field", "password")
                    }
                    bytes.fill(0)
                }
            },
            onFinished = { done ->
                shell.haptics.confirm()
                result = listOfNotNull(
                    done.added.takeIf { it > 0 }?.let { if (it == 1) "Added 1 Wi-Fi network." else "Added $it Wi-Fi networks." },
                    done.updated.takeIf { it > 0 }?.let { if (it == 1) "Updated 1." else "Updated $it." },
                    done.failed.takeIf { it > 0 }?.let { if (it == 1) "1 could not be saved." else "$it could not be saved." },
                ).joinToString(" ").ifEmpty { null }
            },
        )
    }
    var guides by remember { mutableStateOf(false) }
    if (guides) ExportGuideSheet { guides = false }
    // A vault under "Import into" that would not open is named under those choices.
    var intoError by remember { mutableStateOf<String?>(null) }
    suspend fun importInto(file: String?) {
        if (file == enteredFor) return
        if (preview != null) Pass.plainCall("import.cancel")
        preview = null
        error = null
        intoError = null
        try {
            if (enteredFor != null) {
                Pass.leaveChild()
                enteredFor = null
            }
            if (file != null) {
                val sealed = Pass.linkedFile(file).readBytes()
                val reply = Pass.plainCall("linked.open", blobs = listOf(sealed)) { put("file", file) }
                Pass.enterChild(file, reply) { bytes -> Pass.writeLinked(file, bytes) }
                enteredFor = file
            }
            if (bytes != null) read()
        } catch (failure: Exception) {
            val name = if (file == null) home.ifEmpty { "This vault" } else nested.firstOrNull { it.first == file }?.second ?: "That vault"
            intoError = listOfNotNull("$name could not be opened.", failure.message).joinToString(" ")
        }
    }
    WmScreen("Import", route = "settings/import", onBack = back()) {
        Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            val shown = preview
            if (result == null && child == null || enteredFor != null) {
                if (nested.isNotEmpty()) {
                    Text("Import into", color = colors.textMid, style = MaterialTheme.typography.labelLarge)
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Pill(home.ifEmpty { "This vault" }, enteredFor == null, icon = PassIcons.Lock) { shell.launch { importInto(null) } }
                        nested.forEach { (file, name) ->
                            Pill(name, enteredFor == file, icon = PassIcons.Layers) { shell.launch { importInto(file) } }
                        }
                    }
                    intoError?.let { Text(it, color = colors.danger, style = MaterialTheme.typography.bodyMedium) }
                }
            } else if (child != null && result == null) {
                Text("Importing into ${child.orEmpty()}, the nested vault you are inside.", color = colors.textMid, style = MaterialTheme.typography.bodyMedium)
            }
            when {
                result != null -> {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        GlyphTile(PassIcons.CheckCircleFilled, colors.primary, size = 44.dp)
                        Spacer(Modifier.width(14.dp))
                        Text(result!!, color = colors.text, style = MaterialTheme.typography.bodyLarge)
                    }
                    PrimaryButton("Done", Modifier.fillMaxWidth()) {
                        shell.launch {
                            if (enteredFor != null) Pass.leaveChild()
                            enteredFor = null
                            shell.nav.popBackStack()
                        }
                    }
                }
                shown != null -> {
                    Text("${shown.count} items from ${shown.format}", color = colors.text, style = MaterialTheme.typography.titleLarge)
                    Text(shown.titles.take(6).joinToString(", ") + if (shown.count > 6) " and more" else "", color = colors.textMid, style = MaterialTheme.typography.bodyMedium)
                    if (shown.skipped.isNotEmpty()) {
                        Text("${shown.skipped.size} could not be read: ${shown.skipped.take(3).joinToString(", ")}", color = colors.warn, style = MaterialTheme.typography.bodyMedium)
                    }
                    PrimaryButton("Import ${shown.count} items", Modifier.fillMaxWidth(), icon = PassIcons.Download) {
                        shell.launch {
                            val reply = Pass.change("import.apply")
                            val added = reply.obj["added"]?.jsonPrimitive?.content ?: "0"
                            val dupes = reply.obj["duplicates"]?.jsonPrimitive?.content ?: "0"
                            shell.haptics.confirm()
                            val into = nested.firstOrNull { it.first == enteredFor }?.second?.let { " to $it" }.orEmpty()
                            result = "Added $added$into. Skipped $dupes already there."
                            bytes?.fill(0)
                            bytes = null
                            codes = emptyList()
                        }
                    }
                    if (codes.isNotEmpty()) {
                        Text(
                            "${codes.size} ${if (codes.size == 1) "code" else "codes"} read. Google splits a long list across several codes, so scan each one before importing.",
                            color = colors.textMid,
                            style = MaterialTheme.typography.bodyMedium,
                        )
                        error?.let { Text(it, color = colors.danger, style = MaterialTheme.typography.bodyMedium) }
                        QuietButton("Scan the next code", Modifier.fillMaxWidth(), PassIcons.QrCodeScanner, colors.primary) { scanCode() }
                    }
                    QuietButton("Choose another file", Modifier.fillMaxWidth()) {
                        shell.launch { Pass.plainCall("import.cancel") }
                        preview = null
                        codes = emptyList()
                        pick.launch(arrayOf("*/*"))
                    }
                }
                needsPassword -> {
                    Text(if (isKeePass) "This database is locked" else "This file has a password", color = colors.text, style = MaterialTheme.typography.titleLarge)
                    if (isKeePass) {
                        Text("Enter its password. If it also uses a key file or a security key, add those too. A database locked by a key file or security key alone needs no password.", color = colors.textMid, style = MaterialTheme.typography.bodyMedium)
                    }
                    PasswordPill(password, if (keyFile != null || keySlot != 0) "The password, if it has one" else "The file's password")
                    error?.let { Text(it, color = colors.danger, style = MaterialTheme.typography.bodyMedium) }
                    PrimaryButton("Open", Modifier.fillMaxWidth(), enabled = password.text.isNotEmpty() || keyFile != null || keySlot != 0) { shell.launch { read() } }
                    if (isKeePass) {
                        QuietButton(if (keyFile == null) "Add key file" else "Key file added", Modifier.fillMaxWidth(), PassIcons.Key, colors.primary) { pickKeyFile.launch(arrayOf("*/*")) }
                        if (activity != null) com.wasimaster.wmpass.ui.parts.SecurityKeySlot(keySlot) { keySlot = it }
                    }
                }
                else -> {
                    Text("Bring everything over", color = colors.text, style = MaterialTheme.typography.titleLarge)
                    Text(ImportFormats, color = colors.textMid, style = MaterialTheme.typography.bodyMedium)
                    error?.let { Text(it, color = colors.danger, style = MaterialTheme.typography.bodyMedium) }
                    PrimaryButton("Choose a file", Modifier.fillMaxWidth(), icon = PassIcons.FileOpen) { pick.launch(arrayOf("*/*")) }
                    QuietButton("Scan Google Authenticator's code", Modifier.fillMaxWidth(), PassIcons.QrCodeScanner, colors.primary) { scanCode() }
                    QuietButton("Wi-Fi saved on this phone", Modifier.fillMaxWidth(), PassIcons.Wifi, colors.primary) { savedWifi = true }
                    Text("Delete the exported file afterwards. It holds your passwords in plain text.", color = colors.textLow, style = MaterialTheme.typography.bodySmall)
                    QuietButton("How to export from your old app", Modifier.fillMaxWidth(), PassIcons.MenuBook) { guides = true }
                }
            }
        }
    }
}

@Composable
private fun ExportScreen() {
    val shell = LocalShell.current
    val context = LocalContext.current
    var format by remember { mutableStateOf<String?>(null) }
    var pendingName by remember { mutableStateOf("wm-pass") }
    val password = rememberTextFieldState()
    val again = rememberTextFieldState()
    fun forgetPassword() {
        password.clearText()
        again.clearText()
    }
    var askingPassword by remember { mutableStateOf(false) }
    var warned by remember { mutableStateOf<String?>(null) }
    // Said on this page: the vault's own notice bar is not on it.
    var problem by remember { mutableStateOf<String?>(null) }
    fun writing(work: suspend () -> Unit) {
        problem = null
        shell.launch {
            try {
                work()
                shell.haptics.confirm()
            } catch (cancelled: kotlinx.coroutines.CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                problem = failure.message ?: "The file could not be written."
                shell.haptics.reject()
            }
        }
    }
    val save = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri ->
        val chosen = format
        val secret = if (uri != null && chosen == "kdbx") password.text.toString().toByteArray() else null
        forgetPassword()
        if (uri != null && chosen != null) {
            writing {
                try {
                    val reply = Pass.plainCall("export.file", secret = secret) { put("format", chosen) }
                    val out = context.contentResolver.openOutputStream(uri) ?: error("The file could not be written.")
                    out.use { if (reply.blobs.isNotEmpty()) it.write(reply.blobs[0]) else reply.secret?.consume { bytes -> it.write(bytes) } }
                } finally {
                    secret?.fill(0)
                }
            }
        }
    }
    val sealed = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri ->
        if (uri != null) {
            writing {
                val file = Pass.sealedFile()
                val out = context.contentResolver.openOutputStream(uri) ?: error("The file could not be written.")
                out.use { it.write(file) }
            }
        }
    }
    WmScreen("Export", route = "settings/export", onBack = back()) {
        SettingsGroup("Stays encrypted") {
            item {
                NavRow("WM Pass vault", "The vault file itself, sealed. Opens with your password.", icon = PassIcons.Encrypted, info = Help.info("action.export_wmvault")) {
                    sealed.launch("vault.wmvault")
                }
            }
            item {
                NavRow("KeePass database", "A new .kdbx file with a password you choose.", icon = PassIcons.Database, info = Help.info("action.export_kdbx")) {
                    format = "kdbx"
                    askingPassword = true
                }
            }
        }
        SettingsGroup("Plain text", info = Help.info("group.export.plain")) {
            listOf(
                Triple("bitwarden", "Bitwarden JSON", "wm-pass-bitwarden.json"),
                Triple("csv", "CSV", "wm-pass.csv"),
                Triple("html", "Printable page", "wm-pass.html"),
                Triple("pdf", "PDF or printer", ""),
            ).forEach { (id, label, name) ->
                item {
                    NavRow(label, "Anyone who opens this file can read every password.", icon = PassIcons.Warning, info = Help.info("action.export_$id")) {
                        format = id
                        pendingName = name
                        warned = label
                    }
                }
            }
        }
        problem?.let { Text(it, color = palette.danger, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(horizontal = 22.dp, vertical = 10.dp)) }
    }
    warned?.let { label ->
        ConfirmSheet(
            "Export without encryption?",
            "$label holds every password in plain text. Keep it off shared storage and delete it when you are done.",
            "Export",
            danger = false,
            onDismiss = { warned = null },
        ) {
            if (format != "pdf") {
                save.launch(pendingName)
            } else {
                // Android's print screen saves the PDF, or sends it to a printer, wherever the person picks.
                val activity = context as? android.app.Activity
                if (activity != null) {
                    writing {
                        val reply = Pass.plainCall("export.file") { put("format", "html") }
                        val page = if (reply.blobs.isNotEmpty()) reply.blobs[0].decodeToString() else reply.secret?.consume { it.decodeToString() }.orEmpty()
                        com.wasimaster.wmpass.system.PrintPage.print(activity, page, "WM Pass")
                    }
                }
            }
        }
    }
    if (askingPassword) {
        // What the master password asks for too. A slip in either leaves a file nobody can open.
        val short = password.text.length < 8
        val same = password.text.contentEquals(again.text)
        val export = {
            askingPassword = false
            save.launch("wm-pass.kdbx")
        }
        PassSheet(
            {
                askingPassword = false
                forgetPassword()
            },
            "Password for the new file",
        ) {
            PasswordPill(password, "Password", imeAction = androidx.compose.ui.text.input.ImeAction.Next)
            Spacer(Modifier.height(10.dp))
            PasswordPill(again, "Confirm password", error = again.text.isNotEmpty() && !same, onSubmit = { if (!short && same) export() })
            val hint = when {
                password.text.isNotEmpty() && short -> "Use at least 8 characters."
                again.text.isNotEmpty() && !same -> "Passwords do not match."
                else -> null
            }
            hint?.let {
                Spacer(Modifier.height(8.dp))
                Text(it, color = if (short) palette.textMid else palette.danger, style = MaterialTheme.typography.bodyMedium)
            }
            Spacer(Modifier.height(14.dp))
            PrimaryButton("Export", Modifier.fillMaxWidth(), enabled = !short && same) { export() }
        }
    }
}

// ---- small tools ----

@Composable
private fun CompareScreen() {
    val colors = palette
    val first = rememberTextFieldState()
    val second = rememberTextFieldState()
    var result by remember { mutableStateOf<com.wasimaster.wmpass.core.CompareView?>(null) }
    LaunchedEffect(first.text, second.text) {
        if (first.text.isEmpty() || second.text.isEmpty()) {
            result = null
        } else {
            val a = first.text.toString().toByteArray()
            val b = second.text.toString().toByteArray()
            result = runCatching { Pass.compare(a, b) }.getOrNull()
            a.fill(0)
            b.fill(0)
        }
    }
    WmScreen("Compare two passwords", route = "settings/compare", onBack = back()) {
        Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            PasswordPill(first, "First password")
            result?.let { Side(it.first, it.winner == "first") }
            PasswordPill(second, "Second password")
            result?.let { Side(it.second, it.winner == "second") }
            result?.let { compared ->
                Text(
                    when (compared.winner) {
                        "even" -> "About the same."
                        else -> "The ${compared.winner} is about %,.0f times harder to guess.".format(compared.factor)
                    },
                    color = colors.text,
                    style = MaterialTheme.typography.titleMedium,
                    modifier = Modifier.padding(start = 6.dp, top = 8.dp),
                )
            }
        }
    }
}

@Composable
private fun Side(view: com.wasimaster.wmpass.core.StrengthView, winner: Boolean) {
    val colors = palette
    Column(Modifier.padding(horizontal = 6.dp)) {
        com.wasimaster.wmpass.ui.parts.StrengthBar(view.score, Modifier.fillMaxWidth())
        Spacer(Modifier.height(6.dp))
        Text("Would hold for ${view.crackSlowHash}", color = if (winner) colors.primary else colors.textMid, style = MaterialTheme.typography.bodyMedium)
    }
}

@Composable
private fun AboutScreen() {
    val colors = palette
    val shell = LocalShell.current
    WmScreen("About", route = "settings/about", onBack = back()) {
        Column(Modifier.padding(horizontal = 20.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Text("WM Pass ${com.wasimaster.wmpass.BuildConfig.VERSION_NAME}", color = colors.text, style = MaterialTheme.typography.titleLarge)
            Text("Part of the WM Suite. Free and open source under the MIT license. It sends nothing anywhere unless you turn on a feature that has to.", color = colors.textMid, style = MaterialTheme.typography.bodyLarge)
        }
        SettingsGroup {
            item {
                NavRow("Source code", "github.com/wasi-master/wm-pass", icon = PassIcons.Language) { shell.openUrl("https://github.com/wasi-master/wm-pass") }
            }
        }
    }
}

/**
 * The apps whose panic signal WM Pass listens to, picked from those installed. Apps known to send
 * the signal come first. Choosing for a wipe says plainly what a signal will then do.
 */
@Composable
private fun PanicAppsSheet(wiping: Boolean, onDismiss: () -> Unit, onDone: (Set<String>) -> Unit) {
    val colors = palette
    val context = LocalContext.current
    val prefs = LocalShell.current.prefs
    val chosen = remember { androidx.compose.runtime.mutableStateListOf<String>().apply { addAll(prefs.panicApps) } }
    var all by remember { mutableStateOf<List<com.wasimaster.wmpass.system.Related.App>?>(null) }
    val query = rememberTextFieldState()
    LaunchedEffect(Unit) { all = com.wasimaster.wmpass.system.Related.installed(context) }
    PassSheet(onDismiss, if (wiping) "Apps that may wipe" else "Panic apps") {
        Text(
            if (wiping) {
                "A signal from one of these erases this phone's vault with no warning. Backups and synced copies stay. Signals from other apps are ignored."
            } else {
                "A signal from one of these locks the vault and refuses passwords for an hour. With none chosen, any app may ask for a lock."
            },
            color = colors.textMid,
            style = MaterialTheme.typography.bodyMedium,
            modifier = Modifier.padding(start = 2.dp, end = 2.dp, bottom = 12.dp),
        )
        SheetField(query, "Search apps")
        Spacer(Modifier.height(8.dp))
        val typed = query.text.toString().trim()
        val known = com.wasimaster.wmpass.system.PanicActivity.KNOWN
        val shown = all
            ?.filter { typed.isEmpty() || it.label.contains(typed, true) || it.pkg.contains(typed, true) }
            ?.sortedWith(compareBy({ it.pkg !in chosen }, { it.pkg !in known }, { it.label.lowercase() }))
        when {
            shown == null -> Text("Looking at your apps…", color = colors.textMid, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(8.dp))
            shown.isEmpty() -> Text("No app matches “$typed”.", color = colors.textMid, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(8.dp))
            else -> androidx.compose.foundation.lazy.LazyColumn(Modifier.fillMaxWidth().heightIn(max = 420.dp)) {
                items(shown.size, key = { shown[it].pkg }) { index ->
                    val app = shown[index]
                    val on = app.pkg in chosen
                    com.wasimaster.wmpass.ui.vault.SheetRow(
                        PassIcons.Smartphone,
                        app.label,
                        if (app.pkg in known) "Sends panic signals" else app.pkg,
                        selected = on,
                    ) { if (!chosen.remove(app.pkg)) chosen.add(app.pkg) }
                }
            }
        }
        Spacer(Modifier.height(14.dp))
        if (wiping) {
            QuietButton("Wipe on their signal", Modifier.fillMaxWidth(), PassIcons.Dangerous, colors.danger, enabled = chosen.isNotEmpty()) { onDone(chosen.toSet()) }
        } else {
            PrimaryButton("Done", Modifier.fillMaxWidth()) { onDone(chosen.toSet()) }
        }
    }
}
