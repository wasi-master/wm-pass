package com.wasimaster.wmpass.core

import org.junit.Assert.assertEquals
import org.junit.Test

class WatchCodesTest {
    private fun item(id: String, otp: Boolean = true, hotp: Boolean = false, favourite: Boolean = false, pinned: Boolean = false) =
        Summary(id = id, kind = "login", hasOtp = otp, hotp = hotp, favourite = favourite, pinned = pinned)

    @Test
    fun `favorites and pinned items lead, and the rest keep the vault's order`() {
        val entries = listOf(item("a"), item("b", favourite = true), item("c", otp = false, favourite = true), item("d"), item("e", pinned = true))
        assertEquals(listOf("b", "e", "a", "d"), WatchCodes.chosen(entries))
    }

    @Test
    fun `a counter-based code stays on the phone`() {
        assertEquals(listOf("b"), WatchCodes.chosen(listOf(item("a", hotp = true, favourite = true), item("b"))))
    }

    @Test
    fun `a late favorite is not cut off by the limit`() {
        val entries = List(30) { item("n$it") } + item("last", favourite = true)
        val chosen = WatchCodes.chosen(entries)
        assertEquals(WatchCodes.MOST, chosen.size)
        assertEquals("last", chosen.first())
    }

    @Test
    fun `rows come back in the order asked for, without the blank ones`() {
        val rows = listOf(OtpRow("a", code = "1"), OtpRow("b", code = "2"), OtpRow("c"))
        assertEquals(listOf("b", "a"), WatchCodes.inOrder(listOf("b", "c", "a"), rows).map { it.id })
    }
}
