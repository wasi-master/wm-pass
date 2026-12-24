package com.wasimaster.wmpass.ui.vault

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.BackEventCompat
import androidx.compose.animation.AnimatedContentScope
import androidx.compose.animation.AnimatedContentTransitionScope
import androidx.compose.animation.AnimatedVisibilityScope
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.ExperimentalSharedTransitionApi
import androidx.compose.animation.SharedTransitionLayout
import androidx.compose.animation.SharedTransitionScope
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.windowInsetsPadding
import com.wasimaster.wmpass.ui.theme.LocalWindowShape
import com.wasimaster.wmpass.ui.theme.WindowShape
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation.NamedNavArgument
import androidx.navigation.NavBackStackEntry
import androidx.navigation.NavGraphBuilder
import androidx.navigation.NavHostController
import androidx.navigation.NavType
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.rememberNavController
import androidx.navigation.navArgument
import com.wasimaster.wmpass.app.Inbox
import com.wasimaster.wmpass.app.Incoming
import com.wasimaster.wmpass.app.LaunchGuard
import com.wasimaster.wmpass.app.Prefs
import com.wasimaster.wmpass.core.Pass
import com.wasimaster.wmpass.core.SecretBytes
import com.wasimaster.wmpass.core.SecureClipboard
import com.wasimaster.wmpass.ui.fx.BackdropSource
import com.wasimaster.wmpass.ui.fx.LocalBackdrop
import com.wasimaster.wmpass.ui.fx.rememberBackdrop
import com.wasimaster.wmpass.ui.settings.settingsGraph
import com.wasimaster.wmpass.ui.theme.Haptics
import com.wasimaster.wmpass.ui.theme.LocalReduceMotion
import com.wasimaster.wmpass.ui.theme.palette
import com.wasimaster.wmpass.ui.theme.rememberHaptics
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put

/**
 * A tab coming in from the side its button sits on, as pages are pushed: the new one slides the
 * whole way across, the old one drifts a third of the way back and fades under it.
 */
fun tabSlide(forward: Boolean): androidx.compose.animation.ContentTransform {
    val shift = if (forward) 1 else -1
    val motion = androidx.compose.animation.core.tween<androidx.compose.ui.unit.IntOffset>(
        340,
        easing = androidx.compose.animation.core.CubicBezierEasing(0.05f, 0.7f, 0.1f, 1f),
    )
    return androidx.compose.animation.ContentTransform(
        androidx.compose.animation.slideInHorizontally(motion) { shift * it },
        androidx.compose.animation.slideOutHorizontally(motion) { -shift * it / 3 } + androidx.compose.animation.fadeOut(androidx.compose.animation.core.tween(260)),
    )
}

/** A search for one tag. A name with a space in it needs the quotes to stay one word. */
internal fun tagQuery(tag: String): String = if (tag.any { it.isWhitespace() }) "tag:\"$tag\"" else "tag:$tag"

/** A line at the bottom of the screen, with a way to take back what it reports when there is one. */
class UndoOffer(val message: String, val action: (suspend () -> Unit)? = null)

/** What every screen in the vault can ask of the shell around it. */
@Stable
class Shell(
    val nav: NavHostController,
    val prefs: Prefs,
    private val scope: CoroutineScope,
    private val context: Context,
    val haptics: Haptics,
) {
    var undo by mutableStateOf<UndoOffer?>(null)
    var tab by mutableStateOf(
        prefs.lastTab.value.takeIf { prefs.startTab.value == "last" && it in prefs.tabs } ?: prefs.tabs.firstOrNull() ?: "vault",
    )
    var searching by mutableStateOf(false)
    var adding by mutableStateOf(false)

    /** What the search box holds. It outlives a trip to an entry and back. */
    val searchField = TextFieldState()

    /** Opened this session, newest first. Forgotten on lock, since this shell goes with it. */
    val recents = mutableStateListOf<String>()

    /** Searches that led somewhere, kept in the vault. */
    val searchHistory = SearchHistory(scope)

    /** A password just generated, waiting for the editor it was meant for. */
    var pendingPassword: String? = null

    /** An otpauth link or note waiting for the editor it was meant for. */
    var pendingOtp: String? = null
    var pendingNote: String? = null
    var pendingTitle: String? = null

    /** A shared `WIFI:` network waiting for the Wi-Fi editor. */
    var pendingWifi: String? = null

    /** Who gets the next QR code scanned. Setting it opens the scanner over whatever is showing. */
    var scanTarget by mutableStateOf<((String) -> Unit)?>(null)

    /** Who gets the next payment card read. Setting it opens the card scanner the same way. */
    var cardTarget by mutableStateOf<((com.wasimaster.wmpass.core.CardReader.Read) -> Unit)?>(null)
    val selection = mutableStateListOf<String>()

    /** The label of the last plain value copied, for the capsule. */
    var plainCopied by mutableStateOf<Pair<String, Long>?>(null)

    val selecting: Boolean get() = selection.isNotEmpty()

    /**
     * Whether the window has room for an item beside the list (see [WindowShape.panes]). Kept
     * up to date by [VaultShell]; the tabs that hold lists of items then open them beside it.
     */
    var wide by mutableStateOf(false)

    /** The item open beside the list, on a window [wide] enough for both. */
    var paneEntry by mutableStateOf<String?>(null)

    /** Whether the page showing now opens items beside itself rather than over itself. */
    val panes: Boolean get() = wide && tab in PaneTabs && nav.currentDestination?.route == "home"

    fun toggleSelected(id: String) {
        haptics.tick()
        if (!selection.remove(id)) selection.add(id)
    }

    fun open(id: String) {
        if (searching) searchHistory.remember(searchField.text.toString())
        recents.remove(id)
        recents.add(0, id)
        if (recents.size > 8) recents.removeAt(recents.lastIndex)
        if (panes) {
            // Beside the list, which search would otherwise go on covering.
            searching = false
            paneEntry = id
        } else {
            nav.navigate("entry/$id")
        }
    }

    /**
     * Away from the item showing: the pane beside the list closes, or the page over it goes back.
     * While the home page is the destination, the item on show can only be the one in the pane.
     */
    fun leaveEntry() {
        if (paneEntry != null && nav.currentDestination?.route == "home") paneEntry = null else nav.popBackStack()
    }

    /** Everything with [tag], in search. A page over the list goes first, since search is part of the list's. */
    fun browseTag(tag: String) {
        searchField.setTextAndPlaceCursorAtEnd(tagQuery(tag))
        if (nav.currentDestination?.route != "home") nav.popBackStack("home", false)
        searching = true
    }

    fun launch(block: suspend CoroutineScope.() -> Unit) {
        scope.launch(block = block)
    }

    fun copySecret(label: String, fetch: suspend () -> SecretBytes) {
        haptics.confirm()
        scope.launch { orSay(fetch)?.let { SecureClipboard.copy(context, label, it) } }
    }

    /** A counter-based code already on screen, copied as it is, since asking again would use up another. */
    fun copyShownCode(code: String) = copySecret("Code") { SecretBytes(code.toByteArray()) }

    /** The next counter-based code, or null after saying why there is none, as in a read-only vault. */
    suspend fun nextCode(id: String): String? = orSay { Pass.takeCode(id) }?.consumeText()

    /** What [fetch] brings, or null after the reason it failed has been shown. */
    suspend fun <T> orSay(fetch: suspend () -> T): T? = try {
        fetch()
    } catch (cancelled: kotlinx.coroutines.CancellationException) {
        throw cancelled
    } catch (failure: Exception) {
        haptics.reject()
        notice(failure.message?.replaceFirstChar { it.uppercase() } ?: "That did not work")
        null
    }

    fun copyPassword(id: String) = copySecret("Password") { Pass.reveal(id, "password") }

    /** A password just generated and not saved anywhere yet: copied, and left on the clipboard. */
    fun copyGenerated(value: String) {
        haptics.confirm()
        SecureClipboard.copyGenerated(context, "Password", SecretBytes(value.toByteArray()))
        notice("Copied. A new password stays on the clipboard until you copy something else")
    }

    private fun copyUsername(id: String) {
        scope.launch {
            val name = Pass.detail(id).fields.firstOrNull { it.key == "username" || it.key == "user" }?.text.orEmpty()
            if (name.isNotEmpty()) copyPlain("Username", name) else notice("This item has no username to copy")
        }
    }

    /** Whether a chosen row action means anything for this entry. */
    fun canDo(action: String, entry: com.wasimaster.wmpass.core.Summary): Boolean = when (action) {
        "password" -> entry.hasPassword
        "username" -> entry.kind == "login" || entry.kind == "database"
        "code" -> entry.hasOtp
        "none" -> false
        else -> true
    }

    /** Does what a tap, swipe or row button has been set to do. */
    fun perform(action: String, entry: com.wasimaster.wmpass.core.Summary) {
        when (action) {
            "password" -> copyPassword(entry.id)
            "username" -> copyUsername(entry.id)
            "code" -> copySecret("Code") { Pass.takeCode(entry.id) }
            "trash" -> trash(entry.id, entry.title)
            "favourite" -> {
                haptics.click()
                scope.launch {
                    Pass.change("entry.common") {
                        put("id", entry.id)
                        put("favourite", !entry.favourite)
                    }
                }
            }
            "open" -> open(entry.id)
        }
    }

    /**
     * What a swipe, tap or row button set to [action] really does to this entry. Copying falls
     * back from the password to the code to the username, so an imported code still answers a
     * swipe set to copy passwords. Null when nothing fits.
     */
    fun effective(action: String, entry: com.wasimaster.wmpass.core.Summary): String? {
        if (canDo(action, entry)) return action
        if (action != "password" && action != "code" && action != "username") return null
        return listOf("password", "code", "username").firstOrNull { canDo(it, entry) }
    }

    /** Says something at the bottom of the screen, with nothing to undo. */
    fun notice(message: String) {
        undo = UndoOffer(message)
    }

    /** A tap on a row. Something that cannot be copied still opens. */
    fun tapped(entry: com.wasimaster.wmpass.core.Summary) {
        val action = prefs.tapAction.value
        val doing = if (action == "open") null else effective(action, entry)
        if (doing != null) perform(doing, entry) else open(entry.id)
    }

    fun copyPlain(label: String, text: String) {
        haptics.confirm()
        SecureClipboard.copyPlain(context, label, text)
        plainCopied = label to System.currentTimeMillis()
    }

    fun trash(id: String, title: String) {
        haptics.click()
        scope.launch {
            Pass.change("entry.trash") { put("id", id) }
            undo = UndoOffer("“$title” moved to the trash") {
                Pass.change("entry.restore") { put("id", id) }
            }
        }
    }

    fun openUrl(url: String) {
        val target = if (url.contains("://")) url else "https://$url"
        runCatching {
            context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(target)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        }
    }

    /** The item on show: the one with the page to itself, or the one beside the list. */
    val shownEntry: String?
        get() {
            val here = nav.currentBackStackEntry ?: return null
            return when (here.destination.route) {
                "entry/{id}" -> here.arguments?.getString("id")
                "home" -> paneEntry.takeIf { panes }
                else -> null
            }
        }

    /** A counter-based code the item's page is showing, with that item, so that a shortcut copies it. */
    var shownCode: Pair<String, String>? = null

    /** Does one of the shortcuts for the item on show. False, with nothing done, when there is none. */
    fun itemShortcut(action: String): Boolean {
        val id = shownEntry ?: return false
        scope.launch {
            val item = orSay { Pass.detail(id) } ?: return@launch
            // In the trash an item offers none of these.
            if (item.trashed) return@launch
            when (action) {
                "edit" -> nav.navigate("edit/$id")
                "copy_password" -> if (item.hasPassword) copyPassword(id) else notice("This item has no password to copy")
                "copy_username" -> copyUsername(id)
                "copy_code" -> {
                    val shown = shownCode?.takeIf { it.first == id }?.second
                    when {
                        item.otp == null -> notice("This item has no code to copy")
                        shown != null -> copyShownCode(shown)
                        else -> copySecret("Code") { Pass.takeCode(id) }
                    }
                }
                "open_site" -> {
                    val url = item.sites.firstNotNullOfOrNull { siteLine(it)?.openable }
                    if (url != null) openUrl(url) else notice("This item has no site to open")
                }
            }
        }
        return true
    }

    /** The guide, at what is on screen, or its contents where nothing there is about this page. */
    fun explain() {
        val route = nav.currentDestination?.route.orEmpty()
        val topic = when {
            route == "home" && paneEntry != null && panes -> "screen.item"
            route == "home" -> "screen.$tab".takeIf { com.wasimaster.wmpass.ui.help.Help.topic(it) != null } ?: "screen.window"
            route == "entry/{id}" -> "screen.item"
            route.startsWith("edit/") || route.startsWith("new/") -> "screen.editor"
            // A page within a page, such as one message in the inbox, is explained by the outer one.
            else -> com.wasimaster.wmpass.ui.help.Help.forRoute(route.split('/').take(2).joinToString("/"))?.id
        }
        if (topic == null || !com.wasimaster.wmpass.ui.help.Guide.open(topic)) nav.navigate("settings/guide")
    }

    fun lockNow() {
        scope.launch { Pass.lock() }
    }
}

/** Acts on whatever arrived from outside: a shortcut, something shared, a code's link. */
@Composable
private fun ReceiveIncoming() {
    val shell = LocalShell.current
    val context = LocalContext.current
    val incoming by Inbox.pending.collectAsStateWithLifecycle()
    LaunchedEffect(incoming) {
        val what = incoming ?: return@LaunchedEffect
        Inbox.pending.value = null
        when (what) {
            is Incoming.Route -> when {
                what.name == "search" -> shell.searching = true
                what.name == "add" -> shell.adding = true
                // From the Backups widget.
                what.name == "backups" -> shell.nav.navigate("settings/backup")
                // From the Favorites widget: an item id, which names nothing by itself.
                what.name.startsWith("item:") -> shell.open(what.name.removePrefix("item:"))
                else -> shell.tab = what.name
            }
            is Incoming.OtpLink -> {
                shell.pendingOtp = what.uri
                shell.nav.navigate("new/otp")
            }
            is Incoming.SharedText -> {
                val text = what.text.trim()
                when {
                    text.startsWith("otpauth://") -> {
                        shell.pendingOtp = text
                        shell.nav.navigate("new/otp")
                    }
                    text.startsWith("WIFI:", ignoreCase = true) -> {
                        shell.pendingWifi = text
                        shell.nav.navigate("new/wifi")
                    }
                    text.startsWith("http://") || text.startsWith("https://") -> {
                        // A link: show what is saved for it, and search offers to add it if nothing is.
                        val host = runCatching { Uri.parse(text).host }.getOrNull().orEmpty().removePrefix("www.")
                        shell.searchField.setTextAndPlaceCursorAtEnd(host)
                        shell.searching = true
                    }
                    else -> {
                        shell.pendingNote = text
                        shell.nav.navigate("new/note")
                    }
                }
            }
            is Incoming.SharedFile -> {
                val resolver = context.contentResolver
                val name = resolver.query(what.uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
                    if (it.moveToFirst()) it.getString(0) else null
                } ?: "Shared file"
                val bytes = withContext(Dispatchers.IO) { resolver.openInputStream(what.uri)?.use { it.readBytes() } }
                if (bytes != null) {
                    val id = Pass.change("entry.create") {
                        put("kind", "document")
                        put("title", name)
                    }.obj["id"]!!.jsonPrimitive.content
                    Pass.addAttachment(id, name, what.mime, bytes)
                    bytes.fill(0)
                    shell.open(id)
                }
            }
        }
    }
}

/** Says once that changes are waiting to be saved, and why. Saving goes on being tried. */
@Composable
private fun SayUnsaved() {
    val shell = LocalShell.current
    val problem by Pass.saveProblem.collectAsStateWithLifecycle()
    var said by remember { mutableStateOf<UndoOffer?>(null) }
    LaunchedEffect(problem != null) {
        val why = problem
        if (why != null) {
            shell.notice("Not saved yet. ${com.wasimaster.wmpass.system.sinkProblem(why)}")
            said = shell.undo
        } else {
            // Saved before anyone saw it, as on a settings page: no longer true, so not said later.
            if (said != null && shell.undo === said) shell.undo = null
            said = null
        }
    }
}

val LocalShell = compositionLocalOf<Shell> { error("no shell") }

/** The pages whose rows open items, and so get the item beside them on a wide window. */
val PaneTabs = setOf("vault", "codes", "health")

/**
 * Keeps the item on show when the window changes shape under it. Folding a foldable shut, or
 * narrowing the window, turns the item beside the list into a page of its own; unfolding it
 * again puts the page back beside the list. Either way, the same item stays in front.
 */
@Composable
private fun KeepItemAcrossShapes(shell: Shell, wide: Boolean) {
    LaunchedEffect(wide) {
        shell.wide = wide
        val nav = shell.nav
        val here = nav.currentBackStackEntry ?: return@LaunchedEffect
        if (!wide) {
            val id = shell.paneEntry ?: return@LaunchedEffect
            shell.paneEntry = null
            if (here.destination.route == "home") nav.navigate("entry/$id")
        } else if (here.destination.route == "entry/{id}" && nav.previousBackStackEntry?.destination?.route == "home" && shell.tab in PaneTabs) {
            val id = here.arguments?.getString("id") ?: return@LaunchedEffect
            nav.popBackStack()
            shell.paneEntry = id
        }
    }
}

/**
 * A destination that draws its own ground. Pages slide during a push, a pop and the back gesture;
 * drawn straight onto the shell's ground, a page would move its text but not its backdrop.
 */
fun NavGraphBuilder.page(
    route: String,
    arguments: List<NamedNavArgument> = emptyList(),
    enterTransition: (AnimatedContentTransitionScope<NavBackStackEntry>.() -> EnterTransition?)? = null,
    exitTransition: (AnimatedContentTransitionScope<NavBackStackEntry>.() -> ExitTransition?)? = null,
    popEnterTransition: (AnimatedContentTransitionScope<NavBackStackEntry>.() -> EnterTransition?)? = enterTransition,
    popExitTransition: (AnimatedContentTransitionScope<NavBackStackEntry>.() -> ExitTransition?)? = exitTransition,
    content: @Composable AnimatedContentScope.(NavBackStackEntry) -> Unit,
) = composable(
    route,
    arguments,
    enterTransition = enterTransition,
    exitTransition = exitTransition,
    popEnterTransition = popEnterTransition,
    popExitTransition = popExitTransition,
) { entry ->
    val scope = this
    Box(Modifier.fillMaxSize().background(palette.ground)) { scope.content(entry) }
}

@OptIn(ExperimentalSharedTransitionApi::class)
val LocalShared = compositionLocalOf<SharedTransitionScope?> { null }
val LocalRouteScope = compositionLocalOf<AnimatedVisibilityScope?> { null }

/** The vault, once it is open. */
@OptIn(ExperimentalSharedTransitionApi::class)
@Composable
fun VaultShell(prefs: Prefs) {
    val colors = palette
    val context = LocalContext.current
    val nav = rememberNavController()
    val scope = rememberCoroutineScope()
    val haptics = rememberHaptics()
    val shell = remember(nav) { Shell(nav, prefs, scope, context, haptics) }
    val backdrop = rememberBackdrop()
    // WM Keyboard's push, collapsed to a cut when motion is reduced.
    val ms = if (LocalReduceMotion.current) 0 else 340
    val curve = CubicBezierEasing(0.05f, 0.7f, 0.1f, 1f)
    val push = tween<IntOffset>(ms, easing = curve)
    val dim = tween<Float>(ms, easing = curve)
    // Runs as the vault's first frame is put together, before the render thread gets it.
    DisposableEffect(Unit) {
        LaunchGuard.arm()
        onDispose {}
    }
    CompositionLocalProvider(LocalShell provides shell, LocalBackdrop provides backdrop) {
        Box(
            Modifier
                .fillMaxSize()
                .background(colors.ground)
                // A phone on its side puts its camera cutout at the left or right; nothing that
                // can be tapped or read goes under it. The ground still runs to the edge.
                .windowInsetsPadding(WindowInsets.displayCutout.only(WindowInsetsSides.Horizontal))
                .onPreviewKeyEvent { event ->
                    if (event.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                    val chord = com.wasimaster.wmpass.ui.settings.chordOf(event) ?: return@onPreviewKeyEvent false
                    val action = prefs.shortcuts.entries.firstOrNull { it.value == chord }?.key ?: return@onPreviewKeyEvent false
                    when (action) {
                        "search" -> shell.searching = true
                        "add" -> shell.adding = true
                        "lock" -> shell.lockNow()
                        "settings" -> nav.navigate("settings")
                        "help" -> shell.explain()
                        // These wait for the event to come back up, below.
                        in com.wasimaster.wmpass.ui.settings.ItemShortcuts -> return@onPreviewKeyEvent false
                        else -> shell.tab = action
                    }
                    true
                }
                // Only what nothing else wanted, so a key typed into a field stays there.
                .onKeyEvent { event ->
                    if (event.type != KeyEventType.KeyDown) return@onKeyEvent false
                    val chord = com.wasimaster.wmpass.ui.settings.chordOf(event) ?: return@onKeyEvent false
                    val action = prefs.shortcuts.entries.firstOrNull { it.value == chord }?.key
                    if (action !in com.wasimaster.wmpass.ui.settings.ItemShortcuts) return@onKeyEvent false
                    // Keys held down come again and again, and each copy of a counter-based code uses one up.
                    event.nativeKeyEvent.repeatCount > 0 || shell.itemShortcut(action.orEmpty())
                },
        ) {
            ReceiveIncoming()
            SayUnsaved()
            KeepItemAcrossShapes(shell, LocalWindowShape.current.panes)
            BackdropSource(backdrop, Modifier.fillMaxSize()) {
            SharedTransitionLayout(Modifier.fillMaxSize()) {
                CompositionLocalProvider(LocalShared provides this) {
                    com.wasimaster.wmpass.ui.settings.ProvideSettingsKit(prefs) {
                    NavHost(
                        nav,
                        startDestination = "home",
                        // A push: the new page slides in from the right a quarter of the way
                        // while the one under it eases left and dims; a pop is the same pair
                        // reversed. Each page draws its own ground (see page()), so the backdrop
                        // travels with it.
                        enterTransition = { slideInHorizontally(push) { it / 4 } + fadeIn(dim) },
                        exitTransition = { slideOutHorizontally(push) { -it / 12 } + fadeOut(dim, targetAlpha = 0.6f) },
                        popEnterTransition = { slideInHorizontally(push) { -it / 12 } + fadeIn(dim, initialAlpha = 0.6f) },
                        popExitTransition = { slideOutHorizontally(push) { it / 4 } + fadeOut(dim) },
                        // While the back gesture is held these replace the pop pair (left alone,
                        // navigation-compose shrinks the page to 70% and fades it). Linear, so the
                        // page follows the finger; the edge picks the direction.
                        predictivePopEnterTransition = { edge ->
                            val dir = if (edge == BackEventCompat.EDGE_RIGHT) 1 else -1
                            slideInHorizontally(tween(ms, easing = LinearEasing)) { dir * it / 12 } +
                                fadeIn(tween(ms, easing = LinearEasing), initialAlpha = 0.6f)
                        },
                        predictivePopExitTransition = { edge ->
                            val dir = if (edge == BackEventCompat.EDGE_RIGHT) -1 else 1
                            slideOutHorizontally(tween(ms, easing = LinearEasing)) { dir * it / 3 } +
                                fadeOut(tween(ms / 2, delayMillis = ms / 2, easing = LinearEasing))
                        },
                    ) {
                        page("home") {
                            CompositionLocalProvider(LocalRouteScope provides this) { HomeScreen() }
                        }
                        page(
                            "entry/{id}",
                            listOf(navArgument("id") { type = NavType.StringType }),
                            enterTransition = if (colors.flat) null else ({ fadeIn(tween(220, 40)) + scaleIn(tween(340), 0.97f) + slideInVertically(tween(340)) { it / 24 } }),
                            exitTransition = if (colors.flat) null else ({ fadeOut(tween(140)) }),
                            popEnterTransition = if (colors.flat) null else ({ fadeIn(tween(200, 40)) }),
                            popExitTransition = if (colors.flat) null else ({ fadeOut(tween(180)) + scaleOut(tween(280), 0.97f) + slideOutVertically(tween(280)) { it / 24 } }),
                        ) { entry ->
                            CompositionLocalProvider(LocalRouteScope provides this) {
                                EntryScreen(entry.arguments?.getString("id").orEmpty())
                            }
                        }
                        page(
                            "edit/{id}",
                            listOf(navArgument("id") { type = NavType.StringType }),
                            enterTransition = if (colors.flat) ({ fadeIn(tween(210)) + slideInVertically(tween(300)) { it / 12 } }) else null,
                            popExitTransition = if (colors.flat) ({ fadeOut(tween(150)) + slideOutVertically(tween(220)) { it / 12 } }) else null,
                        ) { entry -> EditorScreen(entryId = entry.arguments?.getString("id").orEmpty(), newKind = null) }
                        page(
                            "new/{kind}?title={title}",
                            listOf(
                                navArgument("kind") { type = NavType.StringType },
                                navArgument("title") {
                                    type = NavType.StringType
                                    defaultValue = ""
                                },
                            ),
                            enterTransition = if (colors.flat) ({ fadeIn(tween(210)) + slideInVertically(tween(300)) { it / 12 } }) else null,
                            popExitTransition = if (colors.flat) ({ fadeOut(tween(150)) + slideOutVertically(tween(220)) { it / 12 } }) else null,
                        ) { entry ->
                            EditorScreen(
                                entryId = null,
                                newKind = entry.arguments?.getString("kind").orEmpty(),
                                presetTitle = entry.arguments?.getString("title").orEmpty(),
                            )
                        }
                        settingsGraph()
                    }
                    }
                }
            }
            }
            // Above every page: the capsule that counts a copied secret down.
            if (colors.flat) {
                CopyCapsule(Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(bottom = 88.dp))
            } else {
                CopyCapsule(Modifier.align(Alignment.TopCenter).statusBarsPadding())
            }
            ChildPill(Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(bottom = 96.dp))
            // A paired device asking to merge while this phone waited for it in the background.
            com.wasimaster.wmpass.ui.settings.LanMergeAsk()
            TwoCopies()
            OlderCopy()
            PutBackNotice()
            shell.scanTarget?.let { target ->
                ScanDialog(
                    onCode = { text ->
                        shell.scanTarget = null
                        target(text)
                    },
                    onClose = { shell.scanTarget = null },
                )
            }
            shell.cardTarget?.let { target ->
                CardScanDialog(
                    onCard = { read ->
                        shell.cardTarget = null
                        target(read)
                    },
                    onClose = { shell.cardTarget = null },
                )
            }
            // The guide: its sheet, the first-time welcome and a tour's spotlight, over everything.
            com.wasimaster.wmpass.ui.help.HelpHost(prefs)
        }
    }
}
