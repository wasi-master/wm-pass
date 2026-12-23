package com.wasimaster.wmpass.system

import com.wasimaster.wmkeyboard.core.settings.sink.BackupSink
import com.wasimaster.wmkeyboard.core.settings.sink.SinkEntry
import com.wasimaster.wmsuite.sinks.BackupPipeline
import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.io.OutputStream
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** When a backup was made comes from its name, and both the list and the rotation follow it. */
class BackupNamesTest {
    private fun copy(stamp: String, modified: Long = 0) = SinkEntry(stamp, "wmpass-backup-$stamp.wmbackup", 1, modified)

    @Test
    fun theNameSaysWhenItWasMade() {
        assertEquals(1_793_784_600_000, Backups.madeAt("wmpass-backup-20261104-093000.wmbackup"))
        // A place that keeps two files of one name numbers the second.
        assertEquals(1_793_784_600_000, Backups.madeAt("wmpass-backup-20261104-093000 (1).wmbackup"))
        assertNull(Backups.madeAt("wmpass-backup-mine.wmbackup"))
        assertNull(Backups.madeAt("wmpass-backup-20261304-093000.wmbackup"))
        assertNull(Backups.madeAt("notes-20261104-093000.wmbackup"))
    }

    @Test
    fun copiesAreListedByWhenTheyWereMade() {
        // The oldest was copied to the place last, so its file time is the newest.
        val listed = Backups.newestFirst(
            listOf(
                copy("20250101-000000", modified = 9_000_000_000_000),
                copy("20261104-093000"),
                copy("20260601-120000", modified = 5),
                SinkEntry("x", "phone.wmsync", 1, 9_999_999_999_999),
                SinkEntry("y", "wmpass-backup-kept.wmbackup", 1, 1_767_225_600_000),
            ),
        )
        assertEquals(listOf("20261104-093000", "20260601-120000", "y", "20250101-000000"), listed.map { it.id })
        assertEquals(1_793_784_600_000, listed[0].modifiedAtMs)
    }

    /** Git gives no times. Rotation once took that as "all the same age" and deleted the newest. */
    @Test
    fun rotationKeepsTheNewestWhereThePlaceHasNoTimes() = runBlocking {
        val place = Timeless(listOf("20260101-000000", "20260201-000000", "20260301-000000", "20260401-000000"))
        BackupPipeline("wmpass-backup-", ".wmbackup")
            .run(Backups.withTimes(place), byteArrayOf(1, 2), "20260501-000000", keep = 3)
            .getOrThrow()
        assertEquals(listOf("20260301-000000", "20260401-000000", "20260501-000000"), place.stamps())
    }

    private class Timeless(stamps: List<String>) : BackupSink {
        private val files = stamps.associateTo(sortedMapOf()) { "wmpass-backup-$it.wmbackup" to byteArrayOf(0) }

        fun stamps() = files.keys.map { it.removePrefix("wmpass-backup-").removeSuffix(".wmbackup") }

        override val id = "timeless"
        override suspend fun readiness() = Result.success(Unit)
        override suspend fun list() = Result.success(files.map { SinkEntry(it.key, it.key, it.value.size.toLong(), 0) })
        override suspend fun read(entry: SinkEntry): Result<InputStream> = Result.success(files.getValue(entry.name).inputStream())

        override suspend fun write(name: String, mimeType: String, body: (OutputStream) -> Unit): Result<SinkEntry> {
            val out = ByteArrayOutputStream()
            body(out)
            files[name] = out.toByteArray()
            return Result.success(SinkEntry(name, name, out.size().toLong(), 0))
        }

        override suspend fun delete(entry: SinkEntry): Result<Unit> {
            files.remove(entry.name)
            return Result.success(Unit)
        }
    }
}
