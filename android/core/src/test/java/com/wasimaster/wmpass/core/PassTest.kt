package com.wasimaster.wmpass.core

import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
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
