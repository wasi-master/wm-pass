package com.wasimaster.wmpass

import android.app.Activity
import android.content.ComponentName
import android.content.Intent
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextReplacement
import com.wasimaster.wmpass.app.Prefs
import com.wasimaster.wmpass.core.LockState
import com.wasimaster.wmpass.core.Pass
import com.wasimaster.wmpass.core.UnlockResult
import com.wasimaster.wmpass.system.PanicActivity
import com.wasimaster.wmpass.ui.door.DoorScreen
import com.wasimaster.wmpass.ui.fx.FxSupport
import com.wasimaster.wmpass.ui.theme.Look
import com.wasimaster.wmpass.ui.theme.PassTheme
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.put
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** What is on screen once the vault has been erased, in the one sandbox [HelpTest] explains. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(qualifiers = "w393dp-h852dp-xxhdpi")
class WipeTest {
    @get:Rule val rule = createComposeRule()

    private val context get() = RuntimeEnvironment.getApplication()

    // The one every test here that opens the vault uses.
    private val password get() = "correct horse battery staple".toByteArray()
    private val wiping = "all of it gone"

    @Before
    fun setUp() = runBlocking {
        FxSupport.shaders = false
        FxSupport.blur = false
        Pass.init(context)
        Pass.lock()
        if (Pass.state.value is LockState.NoVault) Pass.create("Personal", password)
        else assertEquals(UnlockResult.Opened, Pass.unlock(password))
        runCatching {
            Pass.change("slot.add", secret = wiping.toByteArray()) {
                put("label", "Panic")
                put("action", "wipe")
            }
        }
        Unit
    }

    /** The tests after this one share its vault, and expect theirs or none. */
    @After
    fun tearDown() = runBlocking {
        Prefs.of(context).updatePanic("none", emptySet())
        Pass.lock()
        if (Pass.unlock(password) !is UnlockResult.Opened) Pass.create("Personal", password)
        Pass.lock()
        assertEquals(UnlockResult.Opened, Pass.unlock(password))
        Pass.lock()
    }

    /** Lets the engine's thread answer, then the screen catch up. */
    private fun settle() {
        Thread.sleep(80)
        Snapshot.sendApplyNotifications()
        rule.mainClock.advanceTimeBy(400)
    }

    private fun shown(text: String) = rule.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty()

    private fun waitFor(text: String) {
        repeat(150) {
            settle()
            if (shown(text)) return
        }
        throw AssertionError("never shown: $text")
    }

    private fun SemanticsNodeInteraction.tap() {
        performSemanticsAction(SemanticsActions.OnClick)
        repeat(4) { settle() }
    }

    private fun door(style: String) {
        rule.mainClock.autoAdvance = false
        rule.setContent {
            PassTheme(Look.DARK, themeId = com.wasimaster.wmpass.ui.theme.BuiltInThemes.DEFAULT, style = style) {
                val state by Pass.state.collectAsState()
                DoorScreen(state, Prefs.of(context))
            }
        }
        repeat(4) { settle() }
    }

    @Test
    fun aWipePasswordLeavesTheDoorAsAWrongOneDoes() {
        runBlocking { Pass.lock() }
        door("standard")
        rule.onNode(hasSetTextAction()).performTextReplacement(wiping)
        settle()
        rule.onNodeWithText("Unlock").tap()
        waitFor("Wrong password.")
        repeat(4) { settle() }
        assertTrue("still the door of a locked vault", shown("Enter your password to unlock.") && shown("Unlock"))
        assertTrue("and not the first visit", !shown("Create your vault"))
        assertEquals(LockState.Locked, Pass.state.value)

        // From it the owner can start again, and go back.
        rule.onNodeWithText("Add another vault or account").tap()
        assertTrue(shown("Restore from a file"))
        rule.onNodeWithText("Make a new vault").tap()
        waitFor("Create your vault")
        assertTrue(shown("The vault already on this phone stays. The password you type decides which one opens, so give this one its own."))
    }

    @Test
    fun aPanicAppsWipeLeavesALockedDoor() {
        val app = "info.guardianproject.ripple"
        fun signal(from: String) {
            val activity = Robolectric.buildActivity(PanicActivity::class.java, Intent(PanicActivity.ACTION_TRIGGER))
            shadowOf(activity.get() as Activity).setCallingActivity(ComponentName(from, "Main"))
            activity.create()
            // The wipe runs on the engine's thread and ends back on this one.
            repeat(100) {
                shadowOf(android.os.Looper.getMainLooper()).idle()
                if (activity.get().isFinishing) return
                Thread.sleep(50)
            }
            throw AssertionError("the signal was never dealt with")
        }
        Prefs.of(context).updatePanic("wipe", setOf(app))
        signal("some.other.app")
        assertTrue("not an app that was picked", Pass.state.value is LockState.Unlocked)
        signal(app)
        assertEquals(LockState.Locked, Pass.state.value)
        assertEquals(UnlockResult.Wrong(0), runBlocking { Pass.unlock(password) })
    }
}
