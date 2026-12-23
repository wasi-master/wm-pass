package com.wasimaster.wmpass.system

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** Which vault or account a password typed at the door goes to before anything is picked. */
class DoorStartTest {
    private val first = AccountRef("a", "bitwarden", "Work")
    private val second = AccountRef("b", "kdbx", "Home")
    private val both = listOf(first, second)

    @Test
    fun aVaultOnThisPhoneComesBeforeTheAccountOpenedLast() {
        assertNull(Accounts.startsOn(both, justAdded = null, hasLocal = true, last = "b"))
        assertNull(Accounts.startsOn(both, justAdded = null, hasLocal = true, last = null))
    }

    @Test
    fun withNoVaultHereTheAccountOpenedLastIsChosen() {
        assertEquals(second, Accounts.startsOn(both, justAdded = null, hasLocal = false, last = "b"))
        assertEquals(first, Accounts.startsOn(both, justAdded = null, hasLocal = false, last = "gone"))
        assertNull(Accounts.startsOn(emptyList(), justAdded = null, hasLocal = false, last = "b"))
    }

    @Test
    fun anAccountJustAddedComesChosen() {
        assertEquals(second, Accounts.startsOn(both, justAdded = "b", hasLocal = true, last = "a"))
    }
}
