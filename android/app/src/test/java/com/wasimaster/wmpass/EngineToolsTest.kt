package com.wasimaster.wmpass

import com.wasimaster.wmpass.core.Pass
import com.wasimaster.wmpass.system.Related
import com.wasimaster.wmpass.ui.parts.qrModules
import com.wasimaster.wmpass.ui.vault.GenState
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** The generator and the suggestions against the real engine, in the one sandbox [HelpTest] explains. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(qualifiers = "w393dp-h852dp-xxhdpi")
class EngineToolsTest {
    @Before
    fun setUp() = Pass.init(RuntimeEnvironment.getApplication())

    @Test
    fun aPasswordFollowsItsSitesRulesUntilToldNotTo() = runBlocking {
        val state = GenState().apply {
            site = "https://signin.costco.com/login"
            length = 128
        }
        state.roll()
        assertTrue(state.siteHasRules && state.fitted)
        // The site takes fewer characters than asked for.
        assertTrue(state.value.length in 1 until 128)
        // Another length means another password, since the rules have a say in all of it.
        val before = state.value
        state.length = 12
        state.settle()
        assertNotEquals(before, state.value)
        assertEquals(12, state.value.length)

        state.followSite = false
        state.symbols = false
        state.length = 128
        state.roll()
        assertFalse(state.fitted)
        assertTrue("still offered", state.siteHasRules)
        assertEquals(128, state.value.length)
        assertTrue(state.value.all { it.isLetterOrDigit() })
    }

    @Test
    fun aSiteWithNoRulesLeavesTheChoiceAlone() = runBlocking {
        val state = GenState().apply {
            site = "not-a-listed-site.example"
            symbols = false
        }
        state.roll()
        assertFalse(state.siteHasRules || state.fitted)
        assertEquals(state.length, state.value.length)
        assertTrue(state.value.all { it.isLetterOrDigit() })
        // Words are never made to a site's rules.
        state.site = "costco.com"
        state.mode = "passphrase"
        state.separator = ""
        state.roll()
        assertFalse(state.fitted)
        assertTrue(state.value.isNotEmpty())
    }

    @Test
    fun suggestionsComeFromTheEngine() = runBlocking {
        val found = Related.find(RuntimeEnvironment.getApplication(), "", listOf("https://www.facebook.com/login", ""), emptyList())
        assertTrue("${found.sites}", "messenger.com" in found.sites)
        assertFalse("facebook.com" in found.sites)
        // Only installed apps are offered, and none are here.
        assertTrue(found.apps.isEmpty())
        assertEquals("Facebook", found.name)
        assertNull(Related.find(RuntimeEnvironment.getApplication(), "Mine", listOf("facebook.com"), emptyList()).name)

        assertEquals("Messenger", Related.knownName("com.facebook.orca"))
        assertNull(Related.knownName("com.example.nothing"))
        val addresses = listOf("m.facebook.com/login", "shop.example.co.uk", "192.168.1.1", "nas")
        assertEquals(mapOf(addresses[0] to "facebook.com", addresses[1] to "example.co.uk"), Related.domains(addresses))
    }

    @Test
    fun aQrAnswerThatIsNotASquareIsRefused() {
        fun reply(size: Int, rows: String) = buildJsonObject {
            put("size", size)
            put("rows", rows)
        }
        val modules = qrModules(reply(2, "1001"))!!
        assertEquals(listOf(true, false, false, true), modules.on.toList())
        assertNull(qrModules(reply(2, "101")))
        assertNull(qrModules(buildJsonObject { }))
    }
}
