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
        aLockComesBeforeASaveThatFails(context)
        aFullDiskKeepsNoVaultOpen(context)
        aPlaceThatWentBackIsToldOf()
        aNewPasswordTakesThePlaceOfTheOneTyped()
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

    /** The hour after a panic goes by. */
    private fun waitOver(context: android.content.Context) {
        context.getSharedPreferences("door", android.content.Context.MODE_PRIVATE).edit().remove("retry_at").commit()
    }

    private fun heldFiles(context: android.content.Context) = java.io.File(context.filesDir, "held").list().orEmpty().toList()

    /** Locked, with nothing left behind [handle]. */
    private suspend fun assertLocked(handle: Long) {
        assertEquals(LockState.Locked, Pass.state.value)
        assertEquals(0L, Pass.handleForTests)
        assertEquals(null, Pass.child.value)
        assertTrue(Pass.entries.value.isEmpty())
        assertEquals("the key is gone", "locked", (runCatching { Engine.call("vault.info", handle) }.exceptionOrNull() as NativeFailure).code)
    }

    /**
     * Inside a nested or shared vault whose place cannot be reached, or never answers: a lock and a
     * panic both lock, and the change is there when it is next opened.
     */
    private suspend fun aLockComesBeforeASaveThatFails(context: android.content.Context) {
        assertEquals(UnlockResult.Opened, Pass.unlock(password))
        val outer = Pass.handleForTests
        val made = Pass.change("linked.create", secret = password) {
            put("name", "Work")
            putJsonObject("kdf") { put("m_kib", 64 * 1024) }
        }
        val file = made.obj["file"]!!.jsonPrimitive.content
        Pass.writeLinked(file, made.blobs[0])
        Pass.flush()
        val items = Pass.entries.value.size
        val refuses: suspend (ByteArray) -> Unit = { throw java.io.IOException("no connection") }
        val hangs: suspend (ByteArray) -> Unit = { kotlinx.coroutines.awaitCancellation() }
        val blocks: suspend (ByteArray) -> Unit = { kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) { Thread.sleep(3_000) } }
        suspend fun enter(before: (suspend () -> Unit)? = null, writer: suspend (ByteArray) -> Unit) = Pass.enterChild(
            file,
            Pass.plainCall("linked.open", blobs = listOf(Pass.linkedFile(file).readBytes())) { put("file", file) },
            before,
            writer,
        )
        val works: suspend (ByteArray) -> Unit = { Pass.writeLinked(file, it) }

        Pass.lockWaitMs = 300
        var titles = emptyList<String>()
        for ((n, writer) in listOf(refuses, hangs, blocks).withIndex()) for (panic in listOf(false, true)) for (tried in listOf(false, true)) {
            enter(writer = writer)
            val title = "Made as saving fails $n $panic $tried"
            login(title)
            titles = titles + title
            // The save it is about to be tried with, or one that has failed already.
            if (tried && n == 0) assertTrue(runCatching { Pass.flush() }.isFailure)
            val inside = Pass.handleForTests
            val began = System.currentTimeMillis()
            if (panic) Pass.panic() else Pass.lock()
            assertTrue("it does not wait for the place", System.currentTimeMillis() - began < 2_500)
            assertLocked(inside)
            assertLocked(outer)
            assertTrue("kept", heldFiles(context).isNotEmpty())
            if (panic) {
                assertTrue("an hour", Pass.retryAt() > System.currentTimeMillis() + 3_500_000)
                assertTrue(Pass.unlock(password) is UnlockResult.Waiting)
                waitOver(context)
            }
            assertEquals(UnlockResult.Opened, Pass.unlock(password))
            assertEquals("told of it", PutBack(back = setOf("Work")), Pass.putBack.value)
            assertEquals("the vault around it is as it was", items, Pass.entries.value.size)
            assertTrue("nothing left over", heldFiles(context).isEmpty())
            enter(writer = works)
            assertEquals(titles, Pass.entries.value.map { it.title }.sorted().filter { it in titles }.sortedBy(titles::indexOf))
            Pass.leaveChild()
        }

        // One whose file is elsewhere gets its change once it is reached again.
        val away = Pass.linkedFile(file).readBytes()
        for (panic in listOf(false, true)) {
            Pass.linkedFile(file).writeBytes(away)
            enter(before = { kotlinx.coroutines.awaitCancellation() }, writer = works)
            login("Shared $panic")
            Pass.linkedFile(file).delete()
            val inside = Pass.handleForTests
            if (panic) Pass.panic() else Pass.lock()
            assertLocked(inside)
            assertFalse("nothing was written", Pass.linkedFile(file).exists())
            waitOver(context)
            assertEquals(UnlockResult.Opened, Pass.unlock(password))
            assertEquals(PutBack(waiting = setOf("Work")), Pass.putBack.value)
            // The key changes while it waits.
            if (panic) Pass.rekey(password)
            assertEquals(1, heldFiles(context).size)
            Pass.linkedFile(file).writeBytes(away)
            enter(writer = works)
            assertEquals(PutBack(back = setOf("Work")), Pass.putBack.value)
            assertEquals(1, Pass.entries.value.count { it.title == "Shared $panic" })
            Pass.putBackSeen()
            assertEquals(null, Pass.putBack.value)
            Pass.leaveChild()
            assertTrue("saved, so nothing is kept", heldFiles(context).isEmpty())
            Pass.lock()
            assertEquals(UnlockResult.Opened, Pass.unlock(password))
            assertEquals(null, Pass.putBack.value)
        }
        Pass.forgetLinked(file)
        Pass.lock()
        Pass.lockWaitMs = 5_000
    }

    /** The phone's own vault, with a disk that takes nothing: at first not even the sealed copy. */
    private suspend fun aFullDiskKeepsNoVaultOpen(context: android.content.Context) {
        val folder = java.io.File(context.filesDir, "held")
        for (panic in listOf(false, true)) {
            assertEquals(UnlockResult.Opened, Pass.unlock(password))
            val place = java.io.File(context.filesDir, "vaults/${Pass.currentFileName}")
            val before = place.readBytes()
            // Writing over a folder with something in it fails, whoever asks.
            place.delete()
            java.io.File(place, "in the way").apply { parentFile!!.mkdirs() }.writeText("x")
            folder.deleteRecursively()
            folder.writeText("in the way too")
            val was = (Pass.state.value as LockState.Unlocked).name
            login("On a full disk $panic")
            Pass.change("vault.rename") { put("name", "Named on a full disk $panic") }
            val inside = Pass.handleForTests
            if (panic) Pass.panic() else Pass.lock()
            assertLocked(inside)
            // Room again.
            folder.delete()
            withTimeout(10_000) { while (heldFiles(context).none { !it.startsWith(".") }) kotlinx.coroutines.delay(20) }
            place.deleteRecursively()
            place.writeBytes(before)
            waitOver(context)
            assertEquals(UnlockResult.Opened, Pass.unlock(password))
            assertEquals("Named on a full disk $panic", (Pass.state.value as LockState.Unlocked).name)
            assertEquals(1, Pass.entries.value.count { it.title == "On a full disk $panic" })
            assertEquals(PutBack(back = setOf("Named on a full disk $panic")), Pass.putBack.value)
            Pass.rename(was)
            assertTrue("saved, so nothing is kept", heldFiles(context).isEmpty())
            Pass.lock()
            assertEquals(UnlockResult.Opened, Pass.unlock(password))
            assertEquals(null, Pass.putBack.value)
            assertEquals(1, Pass.entries.value.count { it.title == "On a full disk $panic" })
            Pass.lock()
        }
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
