package com.wasimaster.wmpass

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextReplacement
import androidx.navigation.compose.rememberNavController
import com.wasimaster.wmpass.app.Prefs
import com.wasimaster.wmpass.core.LockState
import com.wasimaster.wmpass.core.Pass
import com.wasimaster.wmpass.ui.fx.FxSupport
import com.wasimaster.wmpass.ui.theme.Look
import com.wasimaster.wmpass.ui.theme.PassTheme
import com.wasimaster.wmpass.ui.theme.rememberHaptics
import com.wasimaster.wmpass.ui.vault.EditorScreen
import com.wasimaster.wmpass.ui.vault.LocalShell
import com.wasimaster.wmpass.ui.vault.Shell
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** What the editor writes, in the one sandbox [HelpTest] explains. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(qualifiers = "w393dp-h852dp-xxhdpi")
class EditorTest {
    @get:Rule val rule = createComposeRule()

    @Before
    fun setUp() {
        FxSupport.shaders = false
        FxSupport.blur = false
        Pass.init(RuntimeEnvironment.getApplication())
    }

    /** Lets the engine's thread answer, then the screen catch up. */
    private fun settle() = repeat(6) {
        Thread.sleep(80)
        Snapshot.sendApplyNotifications()
        rule.mainClock.advanceTimeBy(400)
    }

    /** By its action rather than by touch, which waits on a clock this test moves by hand. */
    private fun SemanticsNodeInteraction.tap() {
        performSemanticsAction(SemanticsActions.OnClick)
        settle()
    }

    private fun answer(id: String, index: Int) = runBlocking {
        Pass.plainCall("entry.reveal_question") {
            put("id", id)
            put("index", index)
        }.secret!!.consumeText()
    }

    @Test
    fun aQuestionIsRewordedOrRemovedWithoutItsAnswer() {
        val id = runBlocking {
            Pass.lock()
            if (Pass.state.value is LockState.NoVault) {
                Pass.create("Personal", "correct horse battery staple".toByteArray())
            } else {
                Pass.unlock("correct horse battery staple".toByteArray())
            }
            val id = Pass.change("entry.create") {
                put("kind", "login")
                put("title", "Bank")
            }.obj["id"]!!.jsonPrimitive.content
            for ((question, answer) in listOf("First pet" to "Rex", "First scool" to "Hill", "First car" to "Mini")) {
                Pass.change("entry.question_set", secret = answer.toByteArray()) {
                    put("id", id)
                    put("question", question)
                }
            }
            id
        }
        rule.mainClock.autoAdvance = false
        rule.setContent {
            PassTheme(Look.DARK, themeId = com.wasimaster.wmpass.ui.theme.BuiltInThemes.DEFAULT, style = "standard") {
                val nav = rememberNavController()
                val scope = rememberCoroutineScope()
                val context = LocalContext.current
                val haptics = rememberHaptics()
                val shell = remember { Shell(nav, Prefs.of(context), scope, context, haptics) }
                CompositionLocalProvider(LocalShell provides shell) { EditorScreen(id, null) }
            }
        }
        settle()
        rule.onNodeWithText("Security questions").tap()
        rule.onAllNodesWithContentDescription("Remove question")[0].tap()
        rule.onNode(hasSetTextAction() and hasText("First scool")).performTextReplacement("First school")
        settle()
        rule.onNodeWithText("Save").tap()
        assertEquals(listOf("First school", "First car"), runBlocking { Pass.detail(id).questions })
        assertEquals(listOf("Hill", "Mini"), listOf(answer(id, 0), answer(id, 1)))
    }
}
