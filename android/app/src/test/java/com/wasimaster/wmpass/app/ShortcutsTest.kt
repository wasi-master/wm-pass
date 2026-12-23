package com.wasimaster.wmpass.app

import com.wasimaster.wmpass.ui.settings.ShortcutNames
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** The keys each action starts with, in the one sandbox [com.wasimaster.wmpass.HelpTest] explains. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(qualifiers = "w393dp-h852dp-xxhdpi")
class ShortcutsTest {
    private val prefs get() = Prefs.of(RuntimeEnvironment.getApplication())

    @After
    fun putBack() = prefs.resetShortcuts()

    @Test
    fun everyActionHasItsOwnKeysAndARow() {
        val keys = prefs.shortcuts.values.filterNotNull()
        assertEquals(keys.size, keys.distinct().size)
        assertEquals(prefs.shortcuts.keys, ShortcutNames.map { it.first }.toSet())
    }

    @Test
    fun aNewActionLeavesKeysSomeoneAlreadyChose() {
        // As saved before Edit item had a shortcut, by someone who gave its keys to Search.
        prefs.importText("""{"format":"wmpass-settings","version":1,"shortcuts":"search=Ctrl+E\nadd=Ctrl+N\nlock=Ctrl+L"}""")
        assertEquals("Ctrl+E", prefs.shortcuts["search"])
        assertNull(prefs.shortcuts["edit"])
        assertEquals("Ctrl+Shift+P", prefs.shortcuts["copy_password"])
        // And still so once anything else has been changed.
        prefs.updateShortcut("add", "Ctrl+J")
        assertNull(prefs.shortcuts["edit"])
        prefs.updateShortcut("edit", "Ctrl+E")
        assertEquals("Ctrl+E", prefs.shortcuts["edit"])
        assertNull(prefs.shortcuts["search"])
    }
}
