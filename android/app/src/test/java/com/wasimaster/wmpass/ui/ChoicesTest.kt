package com.wasimaster.wmpass.ui

import com.wasimaster.wmpass.core.Summary
import com.wasimaster.wmpass.ui.settings.revealOptions
import com.wasimaster.wmpass.ui.settings.trashDaysText
import com.wasimaster.wmpass.ui.settings.withNoLimit
import com.wasimaster.wmpass.ui.vault.dateText
import com.wasimaster.wmpass.ui.vault.differ
import com.wasimaster.wmpass.ui.vault.filtered
import com.wasimaster.wmpass.ui.vault.linkable
import com.wasimaster.wmpass.ui.vault.shared
import com.wasimaster.wmpass.ui.vault.sharedTags
import com.wasimaster.wmpass.ui.vault.tagQuery
import java.util.Locale
import java.util.TimeZone
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** What the screens work out from the items and the settings before they draw anything. */
class ChoicesTest {
    private fun item(id: String, kind: String = "login", title: String = id, tags: List<String> = emptyList(), folder: String? = null, favourite: Boolean = false, subtitle: String = "") =
        Summary(id = id, kind = kind, title = title, subtitle = subtitle, tags = tags, folder = folder, favourite = favourite)

    @Test
    fun selectingEverythingKeepsToTheListOnShow() {
        val all = listOf(item("a"), item("b", kind = "card"), item("c", favourite = true))
        assertEquals(all, filtered(all, "all"))
        assertEquals(listOf("b"), filtered(all, "card").map { it.id })
        assertEquals(listOf("c"), filtered(all, "favourite").map { it.id })
    }

    @Test
    fun severalItemsShowOnlyWhatTheyAllHave() {
        val chosen = listOf(item("a", tags = listOf("Work", "Bank"), folder = "f1"), item("b", tags = listOf("Bank", "Old"), folder = "f2"))
        assertEquals(listOf("Bank"), sharedTags(chosen))
        assertNull(chosen.shared { it.folder })
        assertTrue(chosen.differ { it.folder })
        val together = chosen.map { it.copy(folder = "f1") }
        assertEquals("f1", together.shared { it.folder })
        assertFalse(together.differ { it.folder })
        // One in a folder and one in none are not alike.
        assertTrue(listOf(item("a", folder = "f1"), item("b")).differ { it.folder })
        assertEquals(emptyList<String>(), sharedTags(emptyList()))
    }

    @Test
    fun anItemIsNotOfferedAsALinkToItselfAndLinkedOnesComeFirst() {
        val all = (0 until 80).map { item("$it", title = "Item $it") } + item("mail", title = "Zebra", subtitle = "me@example.com")
        val offered = linkable(all, except = "3", linked = listOf("mail"), query = "")
        assertEquals("mail", offered.first().id)
        assertFalse(offered.any { it.id == "3" })
        // An item past the end of the list is found by typing, by its second line too.
        assertEquals(listOf("mail"), linkable(all, null, emptyList(), " ME@example ").map { it.id })
    }

    @Test
    fun aTagWithASpaceIsSearchedAsOneWord() {
        assertEquals("tag:Work", tagQuery("Work"))
        assertEquals("tag:\"Side project\"", tagQuery("Side project"))
    }

    @Test
    fun aDateIsTheDayItWasPickedInEveryTimeZone() {
        val zone = TimeZone.getDefault()
        val locale = Locale.getDefault()
        try {
            Locale.setDefault(Locale.US)
            // Midnight UTC on 1 March 2026, as a date picker gives it.
            for (place in listOf("America/Los_Angeles", "UTC", "Asia/Dhaka")) {
                TimeZone.setDefault(TimeZone.getTimeZone(place))
                assertEquals(place, "Mar 1, 2026", dateText(1_772_323_200_000))
            }
        } finally {
            TimeZone.setDefault(zone)
            Locale.setDefault(locale)
        }
    }

    @Test
    fun noLimitIsOfferedLastAndTheOneInUseIsAlwaysThere() {
        assertEquals(listOf(7, 30, 0), withNoLimit(listOf(7, 30), 30))
        assertEquals(listOf(7, 14, 30, 0), withNoLimit(listOf(7, 30), 14))
        assertEquals(listOf(7, 30, 0), withNoLimit(listOf(7, 30), 0))
        assertEquals(listOf("Until I empty it", "1 day", "30 days"), listOf(0, 1, 30).map(::trashDaysText))
        assertEquals(listOf("15 s", "45 s", "2 min", "Leaving"), revealOptions(15).map { it.second })
        assertEquals(listOf("15 s", "45 s", "90 s", "2 min", "Leaving"), revealOptions(90).map { it.second })
    }
}
