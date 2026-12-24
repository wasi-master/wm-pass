package com.wasimaster.wmpass.core

import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.add
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.putJsonObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment

/** The door and the vault, end to end through the real Rust library. */
@RunWith(RobolectricTestRunner::class)
class PassTest {
    private val password get() = "correct horse".toByteArray()

    @Test
    fun `a vault survives locking, and the folder holds nothing readable`() = runBlocking {
        val context = RuntimeEnvironment.getApplication()
        Pass.init(context)
        assertEquals(LockState.NoVault, Pass.state.value)
        // As the door does it: in a scope that goes away as soon as the vault opens.
        coroutineScope {
            val door = launch { Pass.create("Personal", password) }
            Pass.state.first { it is LockState.Unlocked }
            door.cancel()
        }
        assertTrue(Pass.state.value is LockState.Unlocked)
        val made = java.io.File(context.filesDir, "vaults").listFiles()!!
        assertEquals("the vault and both decoys are on disk before anything else saves", 3, made.size)
        assertEquals("and already carry the same time", 1, made.map { it.lastModified() }.distinct().size)

        val id = Pass.change("entry.create") {
            put("kind", "login")
            put("title", "Mail")
        }.obj["id"]!!.jsonPrimitive.content
        Pass.change("entry.set_secret", secret = "s3cret-value".toByteArray()) {
            put("id", id)
            put("field", "password")
        }
        assertEquals(1, Pass.entries.value.size)
        assertTrue(Pass.entries.value.single().hasPassword)
        Pass.lock()
        assertEquals(LockState.Locked, Pass.state.value)
        assertTrue(Pass.entries.value.isEmpty())

        val files = java.io.File(context.filesDir, "vaults").listFiles()!!
        assertEquals("the real file and two chaff files", 3, files.size)
        // The vault has grown past the static decoy; its partner has kept pace with it.
        assertTrue("every size but the static one shared", files.map { it.length() }.distinct().size <= 2)
        assertTrue("the largest size is on two files", files.count { it.length() == files.maxOf { f -> f.length() } } >= 2)
        assertEquals("every file carries the same time", 1, files.map { it.lastModified() }.distinct().size)
        for (file in files) {
            assertFalse(String(file.readBytes(), Charsets.ISO_8859_1).contains("s3cret-value"))
        }

        assertTrue(Pass.unlock("wrong".toByteArray()) is UnlockResult.Wrong)
        assertEquals(UnlockResult.Opened, Pass.unlock(password))
        assertEquals(1, Pass.entries.value.size)
        val secret = Pass.reveal(id, "password")
        secret.consume { assertArrayEquals("s3cret-value".toByteArray(), it) }

        // The test codes of RFC 4226: each one handed out is used up, on disk as well.
        val counted = codeItem("otpauth://hotp/Bank?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&counter=0")
        assertTrue(Pass.entries.value.first { it.id == counted }.hotp)
        assertTrue(Pass.detail(counted).hotp)
        assertEquals("755224", Pass.takeCode(counted).consumeText())
        assertEquals("287082", Pass.takeCode(counted).consumeText())
        assertEquals("showing the list uses up nothing", null, Pass.codes(listOf(counted)).single().code)
        Pass.lock()
        assertEquals(UnlockResult.Opened, Pass.unlock(password))
        assertEquals("359152", Pass.takeCode(counted).consumeText())

        val timed = codeItem("otpauth://totp/Mail?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&period=3600")
        assertFalse(Pass.detail(timed).hotp)
        assertEquals("a timed code stays the same", Pass.takeCode(timed).consumeText(), Pass.takeCode(timed).consumeText())

        Pass.rename("  Family ")
        assertEquals("Family", (Pass.state.value as LockState.Unlocked).name)
        assertTrue("a name is not blank", runCatching { Pass.rename(" ") }.isFailure)
        Pass.lock()
        assertEquals(UnlockResult.Opened, Pass.unlock(password))
        assertEquals("Family", (Pass.state.value as LockState.Unlocked).name)
        Pass.lock()

        // One vault serves the whole test, since the first of these is only made where there is none.
        aWaitHoldsBackEveryWayIn(context)
        aBackupAsksBeforeTakingTheVaultsPlace()
        mergedItemsKeepTheirAttachments()
        aRemovedNestedVaultLeavesNothing()
        aFailedSaveLosesNoCode()
        twoCopiesOfTheVaultBecomeOne(context)
        aPlaceThatWentBackIsToldOf()
        aNewPasswordTakesThePlaceOfTheOneTyped()
        aWipeLeavesADoorThatLooksLocked(context)
        aWipeFromAPanicAppLeavesTheSameDoor(context)
    }

    private suspend fun aPlaceThatWentBackIsToldOf() {
        assertEquals(UnlockResult.Opened, Pass.unlock(password))
        val older = Pass.sealedFile()
        login("Made later")
        val newer = Pass.sealedFile()
        Pass.mergeCopy(newer, "cloud/phone")
        Pass.mergeCopy(older, "cloud/laptop")
        assertFalse("another device that saves less often is no warning", Pass.syncRollback.value)
        Pass.mergeCopy(older, "cloud/phone")
        assertTrue("the same file, from before", Pass.syncRollback.value)
        Pass.syncRollback.value = false
        Pass.mergeCopy(older, "cloud/phone")
        assertFalse("told once", Pass.syncRollback.value)
        Pass.lock()
    }

    private suspend fun aNewPasswordTakesThePlaceOfTheOneTyped() {
        assertEquals(UnlockResult.Opened, Pass.unlock(password))
        val second = "a second way in".toByteArray()
        Pass.change("slot.add", secret = second) {
            put("label", "Second")
            put("action", "open")
        }
        val next = "its new password".toByteArray()
        assertFalse(Pass.changePassword("not one of them".toByteArray(), next))
        assertFalse("one in use already is refused", runCatching { Pass.changePassword(second, password) }.isSuccess)
        assertTrue(Pass.changePassword(second, next))
        Pass.lock()
        assertEquals("the first is as it was", UnlockResult.Opened, Pass.unlock(password))
        assertFalse(Pass.verify(second))
        Pass.lock()
        assertEquals(UnlockResult.Opened, Pass.unlock(next))
        Pass.lock()
    }

    private suspend fun aWaitHoldsBackEveryWayIn(context: android.content.Context) {
        assertEquals(UnlockResult.Opened, Pass.unlock(password))
        val name = Pass.currentFileName!!
        var key = ByteArray(0)
        Pass.keyForWrapping().consume { key = it.copyOf() }
        Pass.panic()
        assertEquals(LockState.Locked, Pass.state.value)
        val until = Pass.retryAt()
        assertTrue("an hour", until > System.currentTimeMillis() + 3_500_000)
        assertEquals("a door already on screen hears of it", until, Pass.waitUntil.value)
        assertEquals(UnlockResult.Waiting(until), Pass.unlock(password))
        assertEquals(UnlockResult.Waiting(until), Pass.unlockWithKey(key, name))
        assertEquals("being refused does not end the wait", until, Pass.retryAt())
        assertEquals(LockState.Locked, Pass.state.value)
        // The hour goes by.
        context.getSharedPreferences("door", android.content.Context.MODE_PRIVATE).edit().putLong("retry_at", System.currentTimeMillis() - 1).commit()
        assertEquals(UnlockResult.Opened, Pass.unlockWithKey(key, name))
        assertEquals("opening clears it", 0, Pass.waitUntil.value)
        Pass.lock()
    }

    private suspend fun aBackupAsksBeforeTakingTheVaultsPlace() {
        val backup = Pass.bundle()
        Pass.restore(backup)
        assertEquals("the same files go back without a question", UnlockResult.Opened, Pass.unlock(password))
        val before = Pass.entries.value.size
        login("Made since")
        Pass.lock()
        assertTrue(runCatching { Pass.restore(backup) }.exceptionOrNull() is AlreadyHere)
        assertEquals(UnlockResult.Opened, Pass.unlock(password))
        assertEquals("nothing was replaced", before + 1, Pass.entries.value.size)
        Pass.lock()
        Pass.restore(backup, replace = true)
        assertEquals(UnlockResult.Opened, Pass.unlock(password))
        assertEquals(before, Pass.entries.value.size)
        assertFalse("an older copy that was asked for is no warning", Pass.rollbackWarning.value)
        Pass.lock()

        // A lone vault file goes in beside the one here, and is the one that opens.
        assertEquals(UnlockResult.Opened, Pass.unlock(password))
        val here = Pass.currentFileName
        val copy = Pass.sealedFile()
        Pass.lock()
        Pass.restore(copy)
        assertEquals(UnlockResult.Opened, Pass.unlock(password))
        assertFalse(here == Pass.currentFileName)
        Pass.lock()
    }

    private suspend fun mergedItemsKeepTheirAttachments() {
        assertEquals(UnlockResult.Opened, Pass.unlock(password))
        val first = login("Bank")
        val second = login("Bank")
        Pass.addAttachment(second, "card.txt", "text/plain", "the scan".toByteArray())
        val lone = login("Lone")
        Pass.addAttachment(lone, "gone.txt", "text/plain", "to go".toByteArray())
        Pass.flush()
        val goes = Pass.detail(lone).attachmentList.single().blob
        val kept = Pass.change("entries.merge") {
            put("keep", first)
            putJsonArray("ids") {
                add(first)
                add(second)
            }
        }.let { Pass.detail(first).attachmentList.single().blob }
        // The merged-in item sits in the trash with the same file behind it. Deleting it for good
        // must not take the file from the item that now has it.
        Pass.change("entry.purge") { put("id", second) }
        Pass.change("entry.trash") { put("id", lone) }
        Pass.change("entry.purge") { put("id", lone) }
        Pass.flush()
        assertEquals("the scan", Pass.openAttachment(first, kept).consumeText())
        assertFalse("nothing lists this one any more", goes in Pass.blobNames())
        Pass.lock()
    }

    private suspend fun aRemovedNestedVaultLeavesNothing() {
        assertEquals(UnlockResult.Opened, Pass.unlock(password))
        val made = Pass.change("linked.create", secret = password) {
            put("name", "Work")
            putJsonObject("kdf") { put("m_kib", 64 * 1024) }
        }
        val id = made.obj["file"]!!.jsonPrimitive.content
        Pass.writeLinked(id, made.blobs[0])
        Pass.flush()
        Pass.forgetLinked(id)
        assertFalse(Pass.linkedFile(id).exists())
        Pass.lock()
        assertEquals(UnlockResult.Opened, Pass.unlock(password))
        assertEquals("[]", Pass.plainCall("linked.list").json.toString())
        Pass.lock()
    }

    /** A vault whose place cannot be reached still gives each code once, and is saved when it can be. */
    private suspend fun aFailedSaveLosesNoCode() {
        assertEquals(UnlockResult.Opened, Pass.unlock(password))
        val made = Pass.change("linked.create", secret = password) {
            put("name", "Work")
            putJsonObject("kdf") { put("m_kib", 64 * 1024) }
        }
        val file = made.obj["file"]!!.jsonPrimitive.content
        var kept = made.blobs[0]
        var reachable = true
        suspend fun enter(elsewhere: Boolean) = Pass.enterChild(
            file,
            Pass.plainCall("linked.open", blobs = listOf(kept)) { put("file", file) },
            before = if (elsewhere) ({ }) else null,
        ) { bytes -> if (reachable) kept = bytes else throw java.io.IOException("no connection") }

        Pass.retrySaveMs = 50
        enter(elsewhere = false)
        val counted = codeItem("otpauth://hotp/Bank?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&counter=0")
        Pass.flush()
        assertEquals(null, Pass.saveProblem.value)
        reachable = false
        assertEquals("755224", Pass.takeCode(counted).consumeText())
        assertEquals("no connection", Pass.saveProblem.value?.message)
        assertEquals("the next one, with none skipped", "287082", Pass.takeCode(counted).consumeText())
        reachable = true
        // Tried again without being asked.
        withTimeout(10_000) { Pass.saveProblem.first { it == null } }
        Pass.leaveChild()
        enter(elsewhere = true)
        reachable = false
        assertEquals("359152", Pass.takeCode(counted).consumeText())
        withTimeout(10_000) { Pass.saveProblem.first { it != null } }
        reachable = true
        withTimeout(10_000) { Pass.saveProblem.first { it == null } }
        Pass.leaveChild()
        enter(elsewhere = true)
        assertEquals("969429", Pass.takeCode(counted).consumeText())
        Pass.leaveChild()
        Pass.forgetLinked(file)
        Pass.lock()
    }

    /** An older file of the same vault opens first. The newer one can still be reached, and merged. */
    private suspend fun twoCopiesOfTheVaultBecomeOne(context: android.content.Context) {
        // One vault to start from: what the steps before this left beside it is merged as well.
        assertEquals(UnlockResult.Opened, Pass.unlock(password))
        while (Pass.otherCopy.value != null) {
            Pass.mergeCopies()
            Pass.lock()
            assertEquals(UnlockResult.Opened, Pass.unlock(password))
        }
        val current = Pass.currentFileName!!
        val older = Pass.sealedFile()
        val since = login("Made since")
        Pass.addAttachment(since, "card.txt", "text/plain", "the scan".toByteArray())
        Pass.rename("Renamed since")
        val blob = Pass.detail(since).attachmentList.single().blob
        val items = Pass.entries.value.size
        Pass.lock()

        Pass.restore(older)
        assertEquals(UnlockResult.Opened, Pass.unlock(password))
        val brought = Pass.currentFileName!!
        assertFalse(current == brought)
        assertEquals(items - 1, Pass.entries.value.size)
        assertEquals(VaultCopy(current, "Renamed since", newer = true), Pass.otherCopy.value)

        // The other one is a choice away, and stays the one the password opens.
        Pass.openOtherCopy()
        assertEquals(current, Pass.currentFileName)
        assertEquals(items, Pass.entries.value.size)
        assertEquals("not asked twice in a row", null, Pass.otherCopy.value)
        Pass.lock()
        assertEquals(UnlockResult.Opened, Pass.unlock(password))
        assertEquals(current, Pass.currentFileName)
        assertEquals(VaultCopy(brought, "Family", newer = false), Pass.otherCopy.value)

        // Merged from the older one, with fingerprint unlock set up for the newer.
        Pass.openOtherCopy()
        assertEquals(brought, Pass.currentFileName)
        login("Made in the older one")
        Pass.lock()
        assertEquals(UnlockResult.Opened, Pass.unlock(password))
        val enrolled = java.io.File(context.filesDir, "quick/$current")
        enrolled.parentFile!!.mkdirs()
        enrolled.writeText("sealed")
        Pass.mergeCopies()
        assertEquals("fingerprint unlock still has its file", current, Pass.currentFileName)
        assertEquals(current, (Pass.state.value as LockState.Unlocked).file)
        assertEquals("Renamed since", (Pass.state.value as LockState.Unlocked).name)
        assertEquals(null, Pass.otherCopy.value)
        assertFalse(java.io.File(context.filesDir, "vaults/$brought").exists())
        Pass.lock()
        assertEquals(UnlockResult.Opened, Pass.unlock(password))
        assertEquals(current, Pass.currentFileName)
        assertEquals("Renamed since", (Pass.state.value as LockState.Unlocked).name)
        assertEquals(null, Pass.otherCopy.value)
        assertEquals(items + 1, Pass.entries.value.size)
        assertEquals("the scan", Pass.openAttachment(since, blob).consumeText())
        Pass.lock()
        enrolled.delete()
    }

    /** Last but one: the vault the other steps used is gone after it, but for a backup. */
    private suspend fun aWipeLeavesADoorThatLooksLocked(context: android.content.Context) {
        fun files(folder: String) = java.io.File(context.filesDir, folder).walk().filter { it.isFile }.toList()
        val door = context.getSharedPreferences("door", android.content.Context.MODE_PRIVATE)
        val wiping = "a wipe password".toByteArray()
        assertEquals(UnlockResult.Opened, Pass.unlock(password))
        Pass.change("slot.add", secret = wiping) {
            put("label", "Panic")
            put("action", "wipe")
        }
        Pass.lock()
        val backup = Pass.bundle()
        java.io.File(context.filesDir, "quick").mkdirs()
        java.io.File(context.filesDir, "quick/enrolled").writeText("sealed")
        val before = files("vaults")
        val sizes = before.map { it.length() }.sorted()
        val seen = mutableListOf<LockState>()
        coroutineScope {
            val watching = launch(kotlinx.coroutines.Dispatchers.Unconfined) { Pass.state.collect { seen += it } }
            assertEquals(UnlockResult.Wrong(0), Pass.unlock("mistyped".toByteArray()))
            assertEquals("the same answer as for a mistyped one", UnlockResult.Wrong(0), Pass.unlock(wiping))
            watching.cancel()
        }
        assertEquals("a door on screen is never told of anything else", listOf<LockState>(LockState.Locked), seen)

        val after = files("vaults")
        assertTrue("none of the old files", after.none { new -> before.any { it.name == new.name } })
        assertEquals("the folder is as full as it was", sizes, after.map { it.length() }.sorted())
        assertEquals("and gives no time away", setOf(1_600_000_000_000L), after.map { it.lastModified() }.toSet())
        for (gone in listOf("blobs", "linked", "quick")) assertTrue(gone, files(gone).isEmpty())
        assertTrue("nor is any vault remembered", door.all.keys.none { it.startsWith("seen_") || it == "arrived" })

        // Locking looks at the folder as a restart does.
        Pass.lock()
        assertEquals(LockState.Locked, Pass.state.value)
        for (typed in listOf(password, wiping, password)) assertEquals(UnlockResult.Wrong(0), Pass.unlock(typed))
        val until = (Pass.unlock(password) as UnlockResult.Wrong).retryAtMs
        assertTrue("the wipe password was the second wrong one, so the sixth waits", until > System.currentTimeMillis())
        assertEquals(UnlockResult.Waiting(until), Pass.unlock(password))
        assertEquals("on disk, for a restart", until, door.getLong("retry_at", 0))
        door.edit().putLong("retry_at", 0).commit()

        // The owner starts again beside what is left, or brings the backup back.
        val fresh = "the start of another".toByteArray()
        Pass.create("Another", fresh)
        Pass.lock()
        assertEquals(UnlockResult.Opened, Pass.unlock(fresh))
        assertEquals("Another", (Pass.state.value as LockState.Unlocked).name)
        assertTrue(Pass.entries.value.isEmpty())
        Pass.lock()
        Pass.restore(backup)
        assertEquals(UnlockResult.Opened, Pass.unlock(password))
        assertTrue(Pass.entries.value.isNotEmpty())
    }

    /** Starts with the vault open, as a panic app may find it. */
    private suspend fun aWipeFromAPanicAppLeavesTheSameDoor(context: android.content.Context) {
        val door = context.getSharedPreferences("door", android.content.Context.MODE_PRIVATE)
        val until = System.currentTimeMillis() + 60_000
        door.edit().putInt("fails", 6).putLong("retry_at", until).commit()
        Pass.wipe()
        assertEquals(LockState.Locked, Pass.state.value)
        assertEquals("nobody typed a password, so a wait goes on as it was", until, Pass.retryAt())
        assertEquals(6, door.getInt("fails", 0))
        door.edit().putLong("retry_at", 0).commit()
        assertTrue(Pass.unlock(password) is UnlockResult.Wrong)
        assertEquals(7, door.getInt("fails", 0))

        // With no vault there is nothing to stand in for.
        java.io.File(context.filesDir, "vaults").deleteRecursively()
        Pass.wipe()
        assertEquals(LockState.NoVault, Pass.state.value)
    }

    private suspend fun login(title: String): String = Pass.change("entry.create") {
        put("kind", "login")
        put("title", title)
    }.obj["id"]!!.jsonPrimitive.content

    private suspend fun codeItem(link: String): String {
        val id = Pass.change("entry.create") {
            put("kind", "otp")
            put("title", "Code")
        }.obj["id"]!!.jsonPrimitive.content
        Pass.change("entry.otp_set", secret = link.toByteArray()) { put("id", id) }
        return id
    }
}
