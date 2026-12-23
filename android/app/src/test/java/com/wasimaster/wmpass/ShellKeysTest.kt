package com.wasimaster.wmpass

import android.view.KeyEvent as NativeKeyEvent
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.InputModeManager
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.isRoot
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performKeyPress
import androidx.compose.ui.test.performSemanticsAction
import com.wasimaster.wmpass.app.Inbox
import com.wasimaster.wmpass.app.Incoming
import com.wasimaster.wmpass.app.Prefs
import com.wasimaster.wmpass.core.LockState
import com.wasimaster.wmpass.core.Pass
import com.wasimaster.wmpass.ui.fx.FxSupport
import com.wasimaster.wmpass.ui.settings.chordOf
import com.wasimaster.wmpass.ui.theme.Look
import com.wasimaster.wmpass.ui.theme.PassTheme
import com.wasimaster.wmpass.ui.vault.VaultShell
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** The shortcuts for the item on show, in the one sandbox [HelpTest] explains. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(qualifiers = "w393dp-h852dp-xxhdpi")
class ShellKeysTest {
    @get:Rule val rule = createComposeRule()

    @Before
    fun setUp() {
        FxSupport.shaders = false
        FxSupport.blur = false
        Pass.init(RuntimeEnvironment.getApplication())
    }

    /** A button takes the focus only while a keyboard is what is being used, not a finger. */
    private object WithKeyboard : InputModeManager {
        override val inputMode = InputMode.Keyboard
        override fun requestInputMode(inputMode: InputMode) = inputMode == InputMode.Keyboard
    }

    @After
    fun putBack() = Prefs.of(RuntimeEnvironment.getApplication()).resetShortcuts()

    private fun settle() = repeat(8) {
        Thread.sleep(80)
        Snapshot.sendApplyNotifications()
        rule.mainClock.advanceTimeBy(400)
    }

    @Test
    fun holdingCopyCodeUsesUpOneCode() {
        val id = runBlocking {
            Pass.lock()
            if (Pass.state.value is LockState.NoVault) {
                Pass.create("Personal", "correct horse battery staple".toByteArray())
            } else {
                Pass.unlock("correct horse battery staple".toByteArray())
            }
            val id = Pass.change("entry.create") {
                put("kind", "otp")
                put("title", "Code")
            }.obj["id"]!!.jsonPrimitive.content
            Pass.change("entry.otp_set", secret = "otpauth://hotp/Bank?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&counter=0".toByteArray()) { put("id", id) }
            id
        }
        val prefs = Prefs.of(RuntimeEnvironment.getApplication())
        fun press(repeat: Int) = KeyEvent(NativeKeyEvent(0, 0, NativeKeyEvent.ACTION_DOWN, NativeKeyEvent.KEYCODE_O, repeat, NativeKeyEvent.META_CTRL_ON or NativeKeyEvent.META_SHIFT_ON))
        // Asked for by name, since the system's names for keys are not there in a test.
        prefs.updateShortcut("copy_code", chordOf(press(0)))
        prefs.helpWelcomeSeen.set(true)
        rule.mainClock.autoAdvance = false
        Inbox.pending.value = Incoming.Route("item:$id")
        rule.setContent {
            PassTheme(Look.DARK, themeId = com.wasimaster.wmpass.ui.theme.BuiltInThemes.DEFAULT, style = "standard") {
                CompositionLocalProvider(LocalInputModeManager provides WithKeyboard) { VaultShell(prefs) }
            }
        }
        settle()
        // Keys go to what has the focus.
        rule.onNodeWithText("New code").performSemanticsAction(SemanticsActions.RequestFocus)
        settle()
        for (repeat in 0..9) {
            val taken = rule.onNode(isRoot()).performKeyPress(press(repeat))
            assertTrue("the keys are for the item each time", taken)
        }
        settle()
        // The first test code of RFC 4226 went to the clipboard, so the second is next.
        assertEquals("287082", runBlocking { Pass.takeCode(id).consumeText() })
    }
}
