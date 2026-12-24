package com.wasimaster.wmpass.core

import android.annotation.SuppressLint
import android.app.ActivityManager
import android.content.Context
import android.content.SharedPreferences
import java.io.File
import java.security.SecureRandom
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.MapSerializer
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.int
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.add
import kotlinx.serialization.json.contentOrNull

/** An arbitrary fixed time for every file in the vault folder. */
private const val FILE_TIME_MS = 1_600_000_000_000L

/** Where the door stands. */
sealed interface LockState {
    /** Nothing on this device yet: first run, or after a wipe. */
    data object NoVault : LockState

    data object Locked : LockState

    data class Unlocked(val name: String, val file: String, val readOnly: Boolean) : LockState
}

/** What a typed password led to. */
sealed interface UnlockResult {
    data object Opened : UnlockResult

    /** Not right. A wipe looks exactly like this from the outside, on purpose. */
    data class Wrong(val retryAtMs: Long) : UnlockResult

    /** Asked to wait: too many tries. */
    data class Waiting(val retryAtMs: Long) : UnlockResult

    /** Right so far, and a key file or hardware key is also needed. */
    data class NeedsFactor(val factors: List<NeededFactor>) : UnlockResult

    /** A duress password asking for a hard lock. */
    data object HardLocked : UnlockResult
}

/** A backup holds another copy of something already on this phone, and putting it in place would write over it. */
class AlreadyHere : IllegalStateException("A vault in this backup is already on this phone, and the two differ.")

/** Another copy of the open vault, in [file] beside it. [newer] says it was saved more times. */
data class VaultCopy(val file: String, val name: String, val newer: Boolean)

data class NeededFactor(val kind: String, val credentialId: String? = null, val salt: String? = null, val challenge: String? = null, val slot: Int? = null)

/**
 * The vaults on this device, for every part of the app: screens, autofill, passkeys,
 * tiles. They all share one process and so one unlocked state.
 */
@SuppressLint("StaticFieldLeak")
object Pass {
    private lateinit var context: Context
    private lateinit var prefs: SharedPreferences
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    /** One write at a time to each place, kept apart so that one that hangs holds up no other. */
    private val writing = java.util.concurrent.ConcurrentHashMap<String, Mutex>()
    private var saveJob: Job? = null

    private val mutableState = MutableStateFlow<LockState>(LockState.NoVault)
    val state: StateFlow<LockState> = mutableState.asStateFlow()

    private val mutableEntries = MutableStateFlow<List<Summary>>(emptyList())

    /** Everything visible: not trashed and not on the shelf, unless the shelf is open. */
    val entries: StateFlow<List<Summary>> = mutableEntries.asStateFlow()

    private val mutableFolders = MutableStateFlow<List<FolderView>>(emptyList())
    val folders: StateFlow<List<FolderView>> = mutableFolders.asStateFlow()

    /** The glyph picked for each tag, by name. Tags with none are left out. */
    private val mutableTagIcons = MutableStateFlow<Map<String, String>>(emptyMap())
    val tagIcons: StateFlow<Map<String, String>> = mutableTagIcons.asStateFlow()

    /** Rises on every change, for screens that hold a detail view. */
    private val mutableRevision = MutableStateFlow(0L)
    val revision: StateFlow<Long> = mutableRevision.asStateFlow()

    private var handle = 0L
    private var file: File? = null

    /** For an account held elsewhere: where its bytes go when it saves. */
    private var accountWriter: (suspend (ByteArray) -> Unit)? = null

    /** The account behind what is open, if it is not a vault in this folder. */
    private val mutableAccount = MutableStateFlow<String?>(null)
    val account: StateFlow<String?> = mutableAccount.asStateFlow()

    /** Called after an account has saved, to take its changes to a server if it has one. */
    var afterAccountSave: (suspend () -> Unit)? = null

    /** Called after the vault in this folder has saved, for a sync that follows it. */
    var afterSave: (() -> Unit)? = null

    /** Called after the lists reload, which follows every change and every merge. */
    var afterRefresh: (() -> Unit)? = null

    /** Run on a wipe, so that what the app keeps beside the vault goes with it. */
    val onWipe = mutableListOf<() -> Unit>()

    /** Run once the vault has locked, for what the app holds in memory about what was in it. */
    val onLock = mutableListOf<() -> Unit>()

    /** The vault this one was opened from, while inside a nested or shared one. */
    private class Outer(val handle: Long, val file: File?, val state: LockState)

    private var outer: Outer? = null
    private var childWriter: (suspend (ByteArray) -> Unit)? = null
    private var childBefore: (suspend () -> Unit)? = null

    /** The name of the nested or shared vault in use, or null. */
    private val mutableChild = MutableStateFlow<String?>(null)
    val child: StateFlow<String?> = mutableChild.asStateFlow()

    private val mutableCopy = MutableStateFlow<VaultCopy?>(null)

    /**
     * Another copy of the open vault on this phone, or null. A password both copies have opens
     * only one of them, so the other could not be reached until someone hears of it.
     */
    val otherCopy: StateFlow<VaultCopy?> = mutableCopy.asStateFlow()

    /** What a lock had to keep aside, once it is found again. For telling the person. */
    private val mutablePutBack = MutableStateFlow<PutBack?>(null)
    val putBack: StateFlow<PutBack?> = mutablePutBack.asStateFlow()

    private lateinit var held: HeldCopies

    /** The held copies each open vault has in it, or gave: they go once that vault is saved. */
    private val copiesOf = java.util.concurrent.ConcurrentHashMap<Long, Set<String>>()

    /** The copies that could not be put back, and the ones whose wait has been told of. */
    private val stuckCopies = mutableSetOf<String>()
    private val toldWaiting = mutableSetOf<String>()

    /** Counts the locks, for telling that one came in between. */
    @Volatile private var locks = 0

    private val vaultDir: File get() = File(context.filesDir, "vaults")
    private val linkedDir: File get() = File(context.filesDir, "linked")
    private fun blobDir(name: String) = File(File(context.filesDir, "blobs"), name)
    val handleForTests: Long get() = handle

    fun init(appContext: Context) {
        if (::context.isInitialized) return
        context = appContext.applicationContext
        prefs = context.getSharedPreferences("door", Context.MODE_PRIVATE)
        var device = prefs.getInt("device", 0)
        if (device == 0) {
            device = SecureRandom().nextInt().let { if (it == 0) 1 else it }
            prefs.edit().putInt("device", device).apply()
        }
        mutableWait.value = prefs.getLong("retry_at", 0)
        held = HeldCopies(File(context.filesDir, "held"), scope) { retrySaveMs }
        Engine.start(device)
        vaultDir.mkdirs()
        mutableState.value = if (vaultFiles().isEmpty()) LockState.NoVault else LockState.Locked
    }

    private fun vaultFiles(): List<File> =
        vaultDir.listFiles { f -> f.isFile && !f.name.startsWith(".") }?.sortedBy { it.name }.orEmpty()

    /** Memory for the password hash, by what this phone can spare. */
    private fun kdfMemoryKib(): Int {
        val info = ActivityManager.MemoryInfo()
        context.getSystemService(ActivityManager::class.java)?.getMemoryInfo(info)
        val gib = info.totalMem / (1L shl 30)
        return when {
            gib >= 6 -> 256 * 1024
            gib >= 4 -> 128 * 1024
            else -> 64 * 1024
        }
    }

    // ---- the door ----

    /** Makes the first vault, with chaff files beside it so the folder gives nothing away. */
    suspend fun create(name: String, password: ByteArray) {
        // Finished even if the caller goes away: a vault that opened on screen but never
        // reached the disk would go with the process.
        withContext(NonCancellable) {
            val memory = kdfMemoryKib()
            val reply = Engine.call(
                "vault.create",
                args = {
                    put("name", name)
                    put("kdf", kotlinx.serialization.json.buildJsonObject { put("m_kib", memory) })
                },
                secret = password,
            )
            val target = File(vaultDir, randomHex(16))
            adopt(reply.obj["handle"]!!.jsonPrimitive.long, target)
            save()
            // One decoy that never changes, so that a hidden vault's unchanging file is nothing
            // unusual. Its partner is made by saveNow and keeps pace with this vault.
            writeChaff(File(vaultDir, randomHex(16)), target.length())
            refresh()
            showOpen(name, target, false)
        }
    }

    /** Adds a vault with its own password. The door shows no sign of it. */
    suspend fun createHidden(name: String, password: ByteArray) {
        val current = handle
        val reply = Engine.call(
            "vault.create",
            args = {
                put("name", name)
                put("same_kdf_as", current)
            },
            secret = password,
        )
        val saved = Engine.call("vault.save", handle = reply.obj["handle"]!!.jsonPrimitive.long)
        val hidden = File(vaultDir, randomHex(16))
        hidden.writeAtomically(saved.blobs[0])
        Engine.call("vault.lock", handle = reply.obj["handle"]!!.jsonPrimitive.long)
        hidden.setLastModified(FILE_TIME_MS)
    }

    private suspend fun writeChaff(target: File, fileLength: Long) {
        val reply = Engine.call(
            "vault.chaff",
            handle,
            {
                put("file_len", fileLength)
                put("same_kdf_as", handle)
            },
        )
        target.writeAtomically(reply.blobs[0])
        // A fresh time would mark the decoy written last, until the next save covered it.
        target.setLastModified(FILE_TIME_MS)
    }

    /**
     * Keeps the folder from saying which file is the vault. The decoy matches the vault's size
     * as it grows, and every file carries the same time.
     */
    private suspend fun coverTracks(saved: File) {
        val name = Engine.call("vault.chaff_name", handle).obj["name"]!!.jsonPrimitive.content
        val decoy = File(vaultDir, name)
        if (decoy.length() != saved.length()) writeChaff(decoy, saved.length())
        vaultFiles().forEach { it.setLastModified(FILE_TIME_MS) }
    }

    private fun adopt(newHandle: Long, target: File) {
        handle = newHandle
        file = target
        blobDir(target.name).mkdirs()
    }

    /**
     * Always the last step of opening. The door leaves the screen on this change and cancels
     * the coroutine that opened the vault, so nothing after it can be relied on to run.
     */
    private fun showOpen(name: String, target: File, readOnly: Boolean) {
        mutableState.value = LockState.Unlocked(name, target.name, readOnly)
    }

    /** The open vault's name, which a lock may have kept a change to. */
    private suspend fun nameNow(): String = Engine.call("vault.info", handle).obj["name"]!!.jsonPrimitive.content

    private val mutableWait = MutableStateFlow(0L)

    /** When the wait at the door ends, for a door on screen to follow. It may have ended already. */
    val waitUntil: StateFlow<Long> = mutableWait.asStateFlow()

    /** When the door next takes a password or a fingerprint, or 0. */
    fun retryAt(): Long = prefs.getLong("retry_at", 0).takeIf { it > System.currentTimeMillis() } ?: 0

    /** Refuses every way in for an hour. On disk before anything else happens, as the app may be closed next. */
    @SuppressLint("ApplySharedPref")
    private fun refuseForAnHour() {
        val at = System.currentTimeMillis() + 3_600_000L
        prefs.edit().putLong("retry_at", at).commit()
        mutableWait.value = at
    }

    private fun noteFailure(): Long {
        val fails = prefs.getInt("fails", 0) + 1
        // Five free tries, then thirty seconds doubling up to fifteen minutes.
        val wait = if (fails <= 5) 0L else minOf(30_000L shl minOf(fails - 6, 5), 900_000L)
        val at = if (wait == 0L) 0L else System.currentTimeMillis() + wait
        prefs.edit().putInt("fails", fails).putLong("retry_at", at).apply()
        mutableWait.value = at
        return at
    }

    private fun noteSuccess() {
        prefs.edit().remove("fails").remove("retry_at").apply()
        mutableWait.value = 0
    }

    /**
     * The vault files in the order a password is tried on them. What was brought here last, or
     * picked from two copies, goes first: when another opens with the same password, the one asked
     * for still opens.
     */
    private fun doorFiles(): List<File> {
        val arrived = arrived()
        return vaultFiles().sortedBy { it.name !in arrived }
    }

    private fun arrived(): Set<String> = prefs.getStringSet("arrived", null).orEmpty()

    private fun noteArrived(names: Set<String>) = prefs.edit().putStringSet("arrived", names).apply()

    suspend fun unlock(password: ByteArray, factors: List<Pair<String, ByteArray>> = emptyList()): UnlockResult {
        retryAt().takeIf { it != 0L }?.let { return UnlockResult.Waiting(it) }
        val files = doorFiles()
        val blobs = factors.map { it.second } + files.map { it.readBytes() }
        val reply = Engine.call(
            "vault.open",
            args = { putJsonArray("factors") { factors.forEach { add(it.first) } } },
            secret = password,
            blobs = blobs,
        )
        val obj = reply.obj
        return when (obj["outcome"]?.jsonPrimitive?.content) {
            "opened" -> {
                cameTooLate(obj)?.let { return it }
                noteSuccess()
                val index = obj["index"]!!.jsonPrimitive.int
                val target = files[index]
                adopt(obj["handle"]!!.jsonPrimitive.long, target)
                afterOpen(target.name, obj["generation"]!!.jsonPrimitive.long)
                showOpen(nameNow(), target, obj["read_only"]?.jsonPrimitive?.boolean == true)
                UnlockResult.Opened
            }
            "duress" -> when (obj["action"]?.jsonPrimitive?.content) {
                "wipe" -> {
                    wipeEverything()
                    // Indistinguishable from a mistyped password.
                    UnlockResult.Wrong(0)
                }
                else -> {
                    refuseForAnHour()
                    UnlockResult.HardLocked
                }
            }
            "needs_factor" -> UnlockResult.NeedsFactor(
                obj["factors"]!!.jsonArray.map {
                    val f = it as kotlinx.serialization.json.JsonObject
                    NeededFactor(
                        f["kind"]!!.jsonPrimitive.content,
                        f["credential_id"]?.jsonPrimitive?.contentOrNull,
                        f["salt"]?.jsonPrimitive?.contentOrNull,
                        f["challenge"]?.jsonPrimitive?.contentOrNull,
                        f["slot"]?.jsonPrimitive?.int,
                    )
                },
            )
            else -> UnlockResult.Wrong(noteFailure())
        }
    }

    /**
     * Opens with a key the phone's secure hardware just gave back. A wait holds this back too,
     * whatever began it, and stays as it was: a door that refused only passwords would show that a
     * lockout password was typed.
     */
    suspend fun unlockWithKey(key: ByteArray, fileName: String): UnlockResult {
        retryAt().takeIf { it != 0L }?.let { return UnlockResult.Waiting(it) }
        return openWithKey(key, fileName)
    }

    private suspend fun openWithKey(key: ByteArray, fileName: String, lookForCopy: Boolean = true): UnlockResult {
        val target = File(vaultDir, fileName)
        val reply = Engine.call("vault.open_key", secret = key, blobs = listOf(target.readBytes()))
        val obj = reply.obj
        cameTooLate(obj)?.let { return it }
        noteSuccess()
        adopt(obj["handle"]!!.jsonPrimitive.long, target)
        afterOpen(target.name, obj["generation"]!!.jsonPrimitive.long, lookForCopy)
        showOpen(nameNow(), target, obj["read_only"]?.jsonPrimitive?.boolean == true)
        return UnlockResult.Opened
    }

    /** A panic while the password was being tried goes before it: what has opened closes again. */
    private suspend fun cameTooLate(opened: JsonObject): UnlockResult? {
        val at = retryAt().takeIf { it != 0L } ?: return null
        runCatching { Engine.call("vault.lock", opened["handle"]!!.jsonPrimitive.long) }
        return UnlockResult.Waiting(at)
    }

    private suspend fun afterOpen(name: String, generation: Long, lookForCopy: Boolean = true) {
        val seen = prefs.getLong("seen_$name", 0)
        if (generation < seen) rollbackWarning.value = true
        // An older one is noted too, so its owner hears of it once and not at every unlock.
        if (generation != seen) prefs.edit().putLong("seen_$name", generation).apply()
        val swept = Engine.call("vault.sweep", handle).obj
        drop(swept["delete_blobs"]?.jsonArray.orEmpty().map { it.jsonPrimitive.content })
        // An item with no files leaves none to delete, and still has to go from the file.
        if ((swept["removed"]?.jsonPrimitive?.intOrNull ?: 0) > 0) scheduleSave()
        takeBack()
        refresh()
        mutableCopy.value = if (lookForCopy) findCopy(name, generation) else null
    }

    /**
     * Another copy of the open vault, known by the key it opens with. Only a file brought here can
     * be one. A different vault that happens to have the same password is never named: it may be a
     * hidden one.
     */
    private suspend fun findCopy(open: String, generation: Long): VaultCopy? {
        if (arrived().isEmpty()) return null
        return keyForWrapping().consume { key ->
            vaultFiles().filter { it.name != open }.firstNotNullOfOrNull { other ->
                val found = try {
                    Engine.call("vault.open_key", secret = key, blobs = listOf(other.readBytes())).obj
                } catch (_: NativeFailure) {
                    return@firstNotNullOfOrNull null
                }
                Engine.call("vault.lock", found["handle"]!!.jsonPrimitive.long)
                VaultCopy(other.name, found["name"]!!.jsonPrimitive.content, found["generation"]!!.jsonPrimitive.long > generation)
            }
        }
    }

    /** Leaves both copies as they are, until the vault is next opened. */
    fun keepBothCopies() {
        mutableCopy.value = null
    }

    /**
     * Merges [otherCopy] into the open vault, which leaves one file. A value that loses moves to
     * history. The file that stays is the one fingerprint unlock is set up for, if either is.
     */
    suspend fun mergeCopies() = withContext(NonCancellable) {
        val copy = mutableCopy.value ?: return@withContext
        val open = file?.takeIf { carriesSettings } ?: return@withContext
        val other = File(vaultDir, copy.file)
        val stays = if (QuickUnlock.enrolledFile(context) == other.name) other else open
        val goes = if (stays == open) other else open
        Engine.call("vault.merge", handle, blobs = listOf(other.readBytes()))
        // An older copy came with the name the vault had then.
        if (copy.newer) Engine.call("vault.rename", handle, { put("name", copy.name) })
        val name = if (copy.newer) copy.name else (mutableState.value as? LockState.Unlocked)?.name ?: copy.name
        blobDir(goes.name).listFiles()?.filter { it.isFile && !it.name.startsWith(".") }?.forEach { sealed ->
            File(blobDir(stays.name), sealed.name).let { if (!it.exists()) it.writeAtomically(sealed.readBytes()) }
        }
        turnHere().withLock { file = stays }
        try {
            flush()
        } catch (failure: Throwable) {
            // Both files are still there, and the open one goes on being the open one.
            file = open
            throw failure
        }
        goes.delete()
        blobDir(goes.name).deleteRecursively()
        prefs.edit().remove("seen_${goes.name}").apply()
        noteArrived(arrived() - goes.name)
        mutableCopy.value = null
        refresh()
        showOpen(name, stays, false)
    }

    /** Closes the open vault and opens [otherCopy], which from now on is the one its password opens. */
    suspend fun openOtherCopy() = withContext(NonCancellable) {
        val copy = mutableCopy.value ?: return@withContext
        keyForWrapping().consume { key ->
            lock()
            noteArrived(setOf(copy.file))
            openWithKey(key, copy.file, lookForCopy = false)
        }
    }

    /** True when the file on disk is older than one this phone has already seen. */
    val rollbackWarning = MutableStateFlow(false)

    /** True when a sync location handed back an older copy than it had before. */
    val syncRollback = MutableStateFlow(false)

    /** How long a lock waits for a change to be saved. */
    internal var lockWaitMs = 5_000L

    /**
     * Forgets every key, whatever happens. A change not saved yet gets [lockWaitMs] to be. One that
     * still is not, as its place cannot be reached or the disk is full, stays behind sealed and goes
     * back in at the next unlock.
     */
    suspend fun lock() = lockWithin(lockWaitMs)

    private suspend fun lockWithin(wait: Long) = withContext(NonCancellable) {
        val before = locks
        saveJob?.cancel()
        saveJob = null
        // The vault in this folder is always written, which counts its saves. A place elsewhere is
        // only gone to with something for it.
        if (wait > 0 && (carriesSettings || unsaved(handle))) {
            // On its own, as a write stuck on a place that never answers does not stop when told to.
            val saving = scope.launch { runCatching { save() } }
            withTimeoutOrNull(wait) { saving.join() } ?: saving.cancel()
        }
        if (locks == before) {
            hold(handle, file, outer, mutableAccount.value)
            outer?.let { hold(it.handle, it.file, null, null) }
        }
        // Another lock did not wait, as in a panic, and the door may have been opened again since.
        if (locks != before) return@withContext
        locks++
        try {
            Engine.lockAll()
        } finally {
            forget()
            mutableState.value = if (vaultFiles().isEmpty()) LockState.NoVault else LockState.Locked
            onLock.forEach { runCatching { it() } }
        }
    }

    /** Lets go of everything about what was open. */
    private fun forget() {
        handle = 0
        file = null
        outer = null
        childWriter = null
        childBefore = null
        accountWriter = null
        afterAccountSave = null
        copiesOf.clear()
        stuckCopies.clear()
        mutableChild.value = null
        mutableAccount.value = null
        mutableEntries.value = emptyList()
        mutableFolders.value = emptyList()
        mutableTagIcons.value = emptyMap()
        mutableCopy.value = null
        mutablePutBack.value = null
        mutableSaveProblem.value = null
    }

    /**
     * A panic: locked at once, and every way in refused for an hour. The wait comes first, so the
     * door that appears already has it, and so does the next start if the app is closed midway. A
     * change not saved yet is kept as in [lock], with no try at saving it first.
     */
    suspend fun panic() {
        try {
            refuseForAnHour()
        } finally {
            lockWithin(0)
        }
    }

    suspend fun wipe() = wipeEverything()

    private suspend fun wipeEverything() = withContext(NonCancellable) {
        saveJob?.cancel()
        saveJob = null
        locks++
        Engine.lockAll()
        held.clear()
        vaultDir.deleteRecursively()
        File(context.filesDir, "blobs").deleteRecursively()
        File(context.filesDir, "quick").deleteRecursively()
        linkedDir.deleteRecursively()
        vaultDir.mkdirs()
        prefs.edit().clear().apply()
        mutableWait.value = 0
        dropped.clear()
        onWipe.forEach { runCatching { it() } }
        forget()
        toldWaiting.clear()
        mutableState.value = LockState.NoVault
    }

    // ---- saving ----

    private val mutableSaveProblem = MutableStateFlow<Exception?>(null)

    /** Why the open vault's last save failed, or null once one has worked. Saving goes on being tried. */
    val saveProblem: StateFlow<Exception?> = mutableSaveProblem.asStateFlow()

    /** How long after a save that failed the next one is tried. */
    internal var retrySaveMs = 30_000L

    private fun scheduleSave(after: Long = 350) {
        saveJob?.cancel()
        saveJob = scope.launch {
            var wait = after
            while (true) {
                delay(wait)
                try {
                    save()
                    return@launch
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (_: Exception) {
                    // The place of a shared vault may be out of reach for now, or the disk full.
                    if (!savable) return@launch
                    wait = retrySaveMs
                }
            }
        }
    }

    /** Whether another try at saving could work: a vault from a newer version is only for reading. */
    private val savable: Boolean get() = (mutableState.value as? LockState.Unlocked)?.readOnly != true

    /** The turn for writing to where the open vault is kept. */
    private fun turnHere(): Mutex = writing.getOrPut(file?.path ?: mutableAccount.value.orEmpty(), ::Mutex)

    private suspend fun save() {
        val active = handle
        while (true) {
            val turn = turnHere()
            turn.withLock {
                // Locked, or gone into another vault, while an earlier write here went on.
                if (active == 0L || handle != active) return
                if (turn === turnHere()) return saveInTurn(active)
            }
        }
    }

    private suspend fun saveInTurn(active: Long) {
        try {
            saveNow(active)
            if (handle == active) mutableSaveProblem.value = null
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Exception) {
            if (handle == active) {
                if (savable) mutableSaveProblem.value = failure
                // The app may be closed before the next try works.
                hold(active, file, outer, mutableAccount.value)
            }
            throw failure
        }
    }

    private suspend fun saveNow(active: Long) {
        childWriter?.let { writer ->
            childBefore?.let { before ->
                // Its place may take long to answer, or never do.
                hold(active, file, outer, null)
                runCatching { before() }
                if (handle != active) return
            }
            val reply = Engine.call("vault.save", active)
            writer(reply.blobs[0])
            if (handle != active) return
            saved(active)
            deleteDropped(reply)
            refresh()
            return
        }
        accountWriter?.let { writer ->
            val reply = Engine.call("remote.save", active)
            writer(reply.blobs[0])
            if (handle != active) return
            saved(active)
            afterAccountSave?.invoke()
            return
        }
        val target = file ?: return
        val reply = Engine.call("vault.save", active)
        target.writeAtomically(reply.blobs[0])
        prefs.edit().putLong("seen_${target.name}", reply.obj["generation"]!!.jsonPrimitive.long).apply()
        if (handle != active) return
        saved(active)
        deleteDropped(reply)
        coverTracks(target)
        afterSave?.invoke()
    }

    // ---- changes a lock comes before ----

    /** Whether locking now would lose a change. */
    private suspend fun unsaved(active: Long): Boolean = active != 0L && try {
        Engine.call("vault.info", active).obj["unsaved"]!!.jsonPrimitive.boolean
    } catch (_: NativeFailure) {
        false
    }

    /**
     * Leaves a sealed copy of a vault with a change that is not saved, for [takeBack]. For a nested
     * or shared one, sealed for the vault [around] it, whose password is typed next. An [account]
     * seals its own. Never fails: it is on the way to a lock.
     */
    private suspend fun hold(active: Long, place: File?, around: Outer?, account: String?) {
        try {
            // A vault being made that never reached the disk has no next unlock.
            if (!unsaved(active) || account == null && around == null && place?.exists() != true) return
            val (name, sealed) = if (account != null) {
                account to Engine.call("remote.save", active).blobs[0]
            } else {
                val reply = Engine.call("vault.hold", active, {
                    if (around != null) {
                        put("outer", around.handle)
                        put("file", place!!.name)
                    }
                })
                reply.obj["held"]!!.jsonPrimitive.content to reply.blobs[0]
            }
            val mine = copiesOf[active].orEmpty()
            val copy = mine.firstOrNull { it.startsWith("$name-") } ?: "$name-${randomHex(4)}"
            copiesOf[active] = mine + copy
            withContext(Dispatchers.IO) { held.put(copy, sealed) }
        } catch (_: Exception) {
            // Nothing more can be done for it, and the lock goes on.
        }
    }

    /** What was last given to be written is. If nothing has changed since, no copy of it is needed. */
    private suspend fun saved(active: Long) {
        if (Engine.call("vault.saved", active).obj["unsaved"]!!.jsonPrimitive.boolean) return
        copiesOf.remove(active)?.forEach(held::drop)
    }

    /** Notes a copy whose change is in the vault again. It goes once that vault is saved. */
    private fun tookBack(active: Long, copy: String, name: String) {
        copiesOf[active] = copiesOf[active].orEmpty() + copy
        mutablePutBack.value = (mutablePutBack.value ?: PutBack()).let { it.copy(back = it.back + name, waiting = it.waiting - name) }
        scheduleSave()
    }

    private fun gotStuck(copy: String, name: String) {
        stuckCopies += copy
        mutablePutBack.value = (mutablePutBack.value ?: PutBack()).let { it.copy(stuck = it.stuck + name, waiting = it.waiting - name) }
    }

    /**
     * Puts what a lock kept back into the vault just opened, and into those nested in it. One whose
     * file is elsewhere gets its change when it is next opened. Never keeps the vault from opening.
     */
    private suspend fun takeBack() {
        if (held.none) return
        try {
            val names = Engine.call("vault.held", handle).obj
            takeBackInto(handle, names["held"]!!.jsonPrimitive.content, null, nameNow())
            for (link in names["linked"]!!.jsonArray) {
                val nested = link as JsonObject
                val copies = held.of(nested["held"]!!.jsonPrimitive.content)
                if (copies.isEmpty()) continue
                val name = nested["name"]!!.jsonPrimitive.content
                val file = nested["file"]!!.jsonPrimitive.content
                val done = nested["shared"]!!.jsonPrimitive.boolean.not() && try {
                    takeBackNested(file, copies, name)
                    true
                } catch (_: Exception) {
                    false
                }
                if (!done && toldWaiting.addAll(copies)) {
                    mutablePutBack.value = (mutablePutBack.value ?: PutBack()).let { it.copy(waiting = it.waiting + name) }
                }
            }
        } catch (_: Exception) {
            // The copies are still there for the next unlock.
        }
    }

    /** Merges the copies called [copies] into the open vault [name], nested in [around] if that is given. */
    private suspend fun takeBackInto(active: Long, copies: String, around: Outer?, name: String) {
        for (copy in held.of(copies)) {
            try {
                val reply = Engine.call(
                    "vault.take_back",
                    active,
                    {
                        if (around != null) {
                            put("outer", around.handle)
                            put("file", file!!.name)
                        }
                    },
                    blobs = listOf(held.read(copy)),
                ).obj
                if (reply["changed"]!!.jsonPrimitive.boolean) {
                    tookBack(active, copy, reply["name"]!!.jsonPrimitive.content)
                } else if (copy !in copiesOf[active].orEmpty()) {
                    // The save it was made for worked after all.
                    held.drop(copy)
                }
            } catch (_: Exception) {
                gotStuck(copy, name)
            }
        }
    }

    /** Puts [copies] into a nested vault's file on this phone, without going into it. */
    private suspend fun takeBackNested(id: String, copies: List<String>, name: String) {
        val opened = Engine.call("linked.open", handle, { put("file", id) }, blobs = listOf(linkedFile(id).readBytes()))
        val nested = opened.obj["handle"]!!.jsonPrimitive.long
        try {
            var changed = false
            for (copy in copies) {
                val reply = Engine.call(
                    "vault.take_back",
                    nested,
                    {
                        put("outer", handle)
                        put("file", id)
                    },
                    blobs = listOf(held.read(copy)),
                )
                changed = reply.obj["changed"]!!.jsonPrimitive.boolean || changed
            }
            if (changed) writeLinked(id, Engine.call("vault.save", nested).blobs[0])
            copies.forEach(held::drop)
            if (changed) mutablePutBack.value = (mutablePutBack.value ?: PutBack()).let { it.copy(back = it.back + name) }
        } finally {
            Engine.call("vault.lock", nested)
        }
    }

    /** The notice has been read. */
    fun putBackSeen() {
        mutablePutBack.value = null
    }

    /** Gives up on the copies that could not be put back. */
    fun dropStuck() {
        stuckCopies.forEach(held::drop)
        stuckCopies.clear()
        putBackSeen()
    }

    /** The newest copy held of an account that is not a file: it is opened from that one. */
    fun heldAccount(accountId: String): ByteArray? = held.of(accountId).lastOrNull()?.let(held::read)

    /** Forgets what is held of an account that is no longer here. */
    fun dropHeldAccount(accountId: String) = held.of(accountId).forEach(held::drop)

    /** Writes pending changes now, before the process may go away. If it fails they are tried again. */
    suspend fun flush() {
        saveJob?.cancel()
        saveJob = null
        try {
            save()
        } catch (failure: Throwable) {
            if (savable) scheduleSave(retrySaveMs)
            throw failure
        }
    }

    private suspend fun refresh() {
        val active = handle.takeIf { it != 0L } ?: return
        mutableEntries.value = Engine.view(
            "entry.list",
            ListSerializer(Summary.serializer()),
            active,
            { put("sort", "title") },
        )
        mutableFolders.value = Engine.view("folder.list", ListSerializer(FolderView.serializer()), active)
        mutableTagIcons.value = Engine.view("tags.icons", MapSerializer(String.serializer(), String.serializer()), active)
        mutableRevision.value++
        afterRefresh?.invoke()
    }

    // ---- settings that follow the vault ----

    /**
     * Whether the vault in this folder is open, the only one that carries the app's settings: not
     * an account held elsewhere, and not a vault opened from inside another.
     */
    val carriesSettings: Boolean get() = handle != 0L && file != null && accountWriter == null && childWriter == null

    /** The settings other devices left in the vault, by key. */
    suspend fun syncedSettings(): JsonObject = Engine.view("prefs.synced", JsonObject.serializer(), handle)

    /** Leaves settings in the vault for the other devices, and saves soon if any changed. */
    suspend fun syncSettings(values: JsonObject) {
        val reply = Engine.call("prefs.sync", handle, { put("values", values) })
        if (reply.obj["changed"]!!.jsonPrimitive.int > 0) scheduleSave()
    }

    // ---- reading ----

    suspend fun search(query: String, sort: String = "title"): List<Summary> = Engine.view(
        "entry.list",
        ListSerializer(Summary.serializer()),
        handle,
        {
            put("query", query)
            put("sort", sort)
        },
    )

    suspend fun detail(id: String): Detail = Engine.view("entry.get", Detail.serializer(), handle, { put("id", id) })

    /** A secret field's value. The caller wipes it. */
    suspend fun reveal(id: String, field: String): SecretBytes = Engine.call(
        "entry.reveal",
        handle,
        {
            put("id", id)
            put("field", field)
        },
    ).secret!!

    suspend fun revealCustom(id: String, index: Int): SecretBytes = Engine.call(
        "entry.reveal_custom",
        handle,
        {
            put("id", id)
            put("index", index)
        },
    ).secret!!

    suspend fun revealHistory(id: String, index: Int): SecretBytes = Engine.call(
        "entry.reveal_history",
        handle,
        {
            put("id", id)
            put("index", index)
        },
    ).secret!!

    suspend fun codes(ids: List<String>? = null): List<OtpRow> = Engine.view(
        "otp.codes",
        ListSerializer(OtpRow.serializer()),
        handle,
        { if (ids != null) putJsonArray("ids") { ids.forEach { add(it) } } },
    )

    /** The code showing now, for a code that changes with the time. [takeCode] hands out either kind. */
    suspend fun code(id: String): SecretBytes = Engine.call("otp.code", handle, { put("id", id) }).secret!!

    /**
     * The code to hand out when a person asks for one. A counter-based code is used up by this, so
     * the counter is on disk before the code leaves: otherwise the same one could come out again.
     * A save that fails does not keep the code back, as it is used up either way and asking again
     * would use up another; [saveProblem] says so, and the save is tried again. A read-only vault
     * refuses.
     */
    suspend fun takeCode(id: String): SecretBytes {
        if (!detail(id).hotp) return code(id)
        val code = change("otp.hotp_next") { put("id", id) }.secret!!
        // A shared vault's place can take long to answer, or not answer at all, so its save goes
        // on behind the code.
        if (childBefore != null) return code
        withContext(NonCancellable) { runCatching { flush() } }
        return code
    }

    suspend fun health(
        breached: Map<String, Long> = emptyMap(),
        ignored: Map<String, Set<String>> = emptyMap(),
        skipLocal: Boolean = false,
    ): HealthView = Engine.view(
        "health.report",
        HealthView.serializer(),
        handle,
        {
            put(
                "breached",
                kotlinx.serialization.json.buildJsonObject { breached.forEach { (k, v) -> put(k, v) } },
            )
            put(
                "ignored",
                kotlinx.serialization.json.buildJsonObject {
                    ignored.forEach { (check, ids) -> put(check, kotlinx.serialization.json.JsonArray(ids.map { kotlinx.serialization.json.JsonPrimitive(it) })) }
                },
            )
            put("skip_local", skipLocal)
        },
    )

    suspend fun presets(): List<PresetView> = Engine.view("gen.presets", ListSerializer(PresetView.serializer()))

    /** Trashed entries, newest first. */
    suspend fun trashed(): List<Summary> = search("trashed", "modified")

    suspend fun kinds(): List<KindSpec> = Engine.view("kinds", ListSerializer(KindSpec.serializer()))

    suspend fun info(): VaultInfo = Engine.view("vault.info", VaultInfo.serializer(), handle)

    suspend fun slots(): List<SlotView> = Engine.view("slot.list", ListSerializer(SlotView.serializer()), handle)

    suspend fun matchWeb(url: String): List<MatchRow> =
        Engine.view("match.web", ListSerializer(MatchRow.serializer()), handle, { put("url", url) })

    suspend fun matchApp(pkg: String, certSha256: String): List<MatchRow> = Engine.view(
        "match.app",
        ListSerializer(MatchRow.serializer()),
        handle,
        {
            put("package", pkg)
            put("cert_sha256", certSha256)
        },
    )

    suspend fun strength(password: ByteArray, context: List<String> = emptyList()): StrengthView = Engine.view(
        "strength.assess",
        StrengthView.serializer(),
        args = { putJsonArray("context") { context.forEach { add(it) } } },
        secret = password,
    )

    suspend fun compare(first: ByteArray, second: ByteArray): CompareView =
        Engine.view("strength.compare", CompareView.serializer(), blobs = listOf(first, second))

    // ---- writing ----

    /** Any call that changes the vault. Refreshes the lists and schedules a save. */
    suspend fun change(
        method: String,
        secret: ByteArray? = null,
        blobs: List<ByteArray> = emptyList(),
        args: JsonObjectBuilder.() -> Unit = {},
    ): EngineReply {
        val reply = Engine.call(method, handle, args, secret, blobs)
        reply.obj["delete_blobs"]?.jsonArray?.let { gone -> drop(gone.map { it.jsonPrimitive.content }) }
        refresh()
        scheduleSave()
        return reply
    }

    /**
     * Gives the open vault another name and saves it. The name belongs to this copy of the vault:
     * syncing merges the items and leaves each device's name as it is.
     */
    suspend fun rename(name: String) {
        val open = mutableState.value as? LockState.Unlocked ?: return
        change("vault.rename") { put("name", name) }
        flush()
        val said = name.trim()
        if (mutableChild.value != null) mutableChild.value = said
        mutableState.compareAndSet(open, open.copy(name = said))
    }

    /** Files of attachments that are gone from the vault, to delete once it is saved without them. */
    private val dropped: MutableSet<File> = java.util.concurrent.ConcurrentHashMap.newKeySet()

    private fun drop(names: List<String>) {
        val folder = blobFolder() ?: return
        names.forEach { dropped += File(folder, it) }
    }

    /**
     * Deletes the files behind attachments the vault just [saved] no longer lists. Items merged
     * into one share theirs with the ones that went to the trash, so a file any item still lists
     * stays.
     */
    private fun deleteDropped(saved: EngineReply) {
        val folder = blobFolder() ?: return
        val held = saved.obj["blobs"]?.jsonArray.orEmpty().mapTo(HashSet()) { it.jsonPrimitive.content }
        dropped.filter { it.parentFile == folder && it.name !in held }.forEach {
            it.delete()
            dropped -= it
        }
    }

    suspend fun addAttachment(id: String, name: String, mime: String, plain: ByteArray) {
        val reply = change("attachment.add", blobs = listOf(plain)) {
            put("id", id)
            put("name", name)
            put("mime", mime)
        }
        val blob = reply.obj["blob"]!!.jsonPrimitive.content
        File(blobDir(file!!.name), blob).writeAtomically(reply.blobs[0])
    }

    suspend fun openAttachment(id: String, blob: String): SecretBytes {
        val sealed = File(blobDir(file!!.name), blob).readBytes()
        return Engine.call(
            "attachment.open",
            handle,
            {
                put("id", id)
                put("blob", blob)
            },
            blobs = listOf(sealed),
        ).secret!!
    }

    /** The saved file, for a backup or a sync. It is ciphertext. */
    suspend fun sealedFile(): ByteArray {
        flush()
        return file!!.readBytes()
    }

    suspend fun verify(password: ByteArray): Boolean = slotOf(password) != null

    /** Which way in a password is, or null for a wrong one. */
    private suspend fun slotOf(password: ByteArray): Int? =
        Engine.call("vault.verify", handle, secret = password).obj["index"]?.jsonPrimitive?.intOrNull

    /** Puts a new password in the place of the one typed, and of no other. False when that one is wrong. */
    suspend fun changePassword(current: ByteArray, next: ByteArray): Boolean {
        val slot = slotOf(current) ?: return false
        change("vault.change_password", secret = next) { put("index", slot) }
        return true
    }

    /** The key, right after an unlock, for wrapping in the phone's secure hardware. */
    suspend fun keyForWrapping(): SecretBytes = Engine.call("vault.key_for_wrapping", handle).secret!!

    val currentFileName: String? get() = file?.name

    /** A new key for the vault. Its decoy's name follows the key, so the old decoy goes. */
    suspend fun rekey(password: ByteArray) {
        val before = Engine.call("vault.chaff_name", handle).obj["name"]!!.jsonPrimitive.content
        val linked = Engine.call("vault.held", handle).obj["linked"]!!.jsonArray
        change("vault.rekey", secret = password)
        // What waits for a nested or shared vault is sealed under the key that goes.
        for (link in linked) {
            for (copy in held.of((link as JsonObject)["held"]!!.jsonPrimitive.content)) {
                val sealed = held.read(copy)
                val moved = try {
                    Engine.call("vault.move_held", handle, { put("file", link["file"]!!) }, blobs = listOf(sealed))
                } catch (_: NativeFailure) {
                    // One that does not open under the old key opens under none, and is no reason to keep it.
                    continue
                }
                held.put("${moved.obj["held"]!!.jsonPrimitive.content}-${randomHex(4)}", moved.blobs[0])
                copiesOf[handle] = copiesOf[handle].orEmpty() + copy
            }
        }
        flush()
        File(vaultDir, before).delete()
    }

    /** Takes a vault file from elsewhere as this phone's vault. */
    suspend fun adoptFile(bytes: ByteArray, name: String = randomHex(16)) {
        File(vaultDir, name).writeAtomically(bytes)
        // A chaff file of its own, or a lone file would say which one is the vault.
        val chaff = Engine.call(
            "vault.chaff",
            args = {
                put("file_len", bytes.size)
                put("kdf", kotlinx.serialization.json.buildJsonObject { put("m_kib", kdfMemoryKib()) })
            },
        )
        File(vaultDir, randomHex(16)).writeAtomically(chaff.blobs[0])
        vaultFiles().forEach { it.setLastModified(FILE_TIME_MS) }
        noteArrived(setOf(name))
        if (handle == 0L) mutableState.value = LockState.Locked
    }

    /**
     * Puts a vault file from elsewhere in place of the open one, as a merge on the local network
     * ends when the other device's vault is kept. The open vault locks first; then its file, its
     * decoy and its attachments go, and so does fingerprint unlock set up for it. [name] is the
     * name whose attachment folder already holds the new vault's attachments. Any other vault
     * in the folder, hidden ones included, stays as it is.
     */
    suspend fun replaceWith(bytes: ByteArray, name: String) {
        val old = file ?: throw IllegalStateException("no vault in this folder is open")
        // The decoy's name follows the key, so it can only be asked while the vault is open.
        val decoy = Engine.call("vault.chaff_name", handle).obj["name"]!!.jsonPrimitive.content
        val copies = Engine.call("vault.held", handle).obj.let { names ->
            names["linked"]!!.jsonArray.map { (it as JsonObject)["held"]!!.jsonPrimitive.content } + names["held"]!!.jsonPrimitive.content
        }
        lock()
        adoptFile(bytes, name)
        copies.flatMap(held::of).forEach(held::drop)
        File(vaultDir, old.name).delete()
        File(vaultDir, decoy).delete()
        blobDir(old.name).deleteRecursively()
        prefs.edit().remove("seen_${old.name}").apply()
        QuickUnlock(context).let { if (it.enrolledFile() == old.name) it.disable() }
        vaultFiles().forEach { it.setLastModified(FILE_TIME_MS) }
    }

    /**
     * Shows an account through the same screens as a vault. [writer] keeps what it saves: the
     * KeePass file itself, or the account's sealed offline copy. [fromHeld] says it was opened from
     * [heldAccount]; otherwise what is held of it is merged in here.
     */
    suspend fun adoptAccount(accountId: String, reply: EngineReply, fromHeld: Boolean = false, writer: suspend (ByteArray) -> Unit) {
        val obj = reply.obj
        handle = obj["handle"]!!.jsonPrimitive.long
        file = null
        accountWriter = writer
        mutableAccount.value = accountId
        noteSuccess()
        val name = obj["name"]!!.jsonPrimitive.content
        for (copy in held.of(accountId)) {
            try {
                if (fromHeld || Engine.call("remote.take_back", handle, blobs = listOf(held.read(copy))).obj["changed"]!!.jsonPrimitive.boolean) {
                    tookBack(handle, copy, name)
                } else {
                    held.drop(copy)
                }
            } catch (_: Exception) {
                gotStuck(copy, name)
            }
        }
        refresh()
        // Last, as in showOpen.
        mutableState.value = LockState.Unlocked(name, accountId, false)
    }

    // ---- nested and shared vaults ----

    /** A nested vault's file in this phone's storage. */
    fun linkedFile(id: String) = File(linkedDir, id)

    suspend fun writeLinked(id: String, bytes: ByteArray) = linkedFile(id).writeAtomically(bytes)

    /**
     * Takes a nested or shared vault out of this one for good, or gives up waiting to join one.
     * Its file goes only once this vault is saved without it, so a save that fails cannot leave a
     * vault listed with nothing behind it.
     */
    suspend fun forgetLinked(id: String) {
        val copies = held.of(heldNameOf(id, handle).orEmpty())
        change("linked.forget") { put("file", id) }
        flush()
        copies.forEach(held::drop)
        linkedFile(id).delete()
        blobDir(id).deleteRecursively()
    }

    /** What copies held of a nested or shared vault are called, going by the one [around] it. */
    private suspend fun heldNameOf(id: String, around: Long): String? =
        Engine.call("vault.held", around).obj["linked"]!!.jsonArray.map { it as JsonObject }
            .firstOrNull { it["file"]!!.jsonPrimitive.content == id }?.get("held")?.jsonPrimitive?.content

    /**
     * Shows a nested or shared vault through the same screens. The vault it was opened from
     * stays open behind it. [writer] takes each save.
     */
    suspend fun enterChild(
        id: String,
        reply: EngineReply,
        before: (suspend () -> Unit)? = null,
        writer: suspend (ByteArray) -> Unit,
    ) {
        flush()
        val obj = reply.obj
        outer = outer ?: Outer(handle, file, mutableState.value)
        handle = obj["handle"]!!.jsonPrimitive.long
        file = linkedFile(id)
        childWriter = writer
        childBefore = before
        blobDir(id).mkdirs()
        outer?.let { around -> heldNameOf(id, around.handle)?.let { takeBackInto(handle, it, around, nameNow()) } }
        val name = nameNow()
        mutableChild.value = name
        refresh()
        // Last, as in showOpen.
        mutableState.value = LockState.Unlocked(name, id, false)
    }

    /** Back to the vault this one was opened from. */
    suspend fun leaveChild() {
        val back = outer ?: return
        flush()
        Engine.call("vault.lock", handle)
        outer = null
        childWriter = null
        childBefore = null
        handle = back.handle
        file = back.file
        mutableChild.value = null
        mutableState.value = back.state
        refresh()
    }

    // ---- files coming and going ----

    private val bundled get() = listOf("vaults" to vaultDir, "linked" to linkedDir)

    /**
     * Every vault file and sealed attachment as one file, for a backup. All of it is
     * ciphertext and none of it needs a key, so this runs while the vault is locked. Which
     * file is the real vault stays as unclear in the backup as it is in the folder.
     */
    suspend fun bundle(): ByteArray {
        if (handle != 0L) flush()
        val out = java.io.ByteArrayOutputStream()
        java.util.zip.ZipOutputStream(out).use { zip ->
            zip.setLevel(0)
            fun add(name: String, source: File) {
                val entry = java.util.zip.ZipEntry(name)
                entry.time = FILE_TIME_MS
                zip.putNextEntry(entry)
                source.inputStream().use { it.copyTo(zip) }
                zip.closeEntry()
            }
            bundled.forEach { (prefix, folder) ->
                folder.listFiles()?.filter { it.isFile && !it.name.startsWith(".") }?.sortedBy { it.name }?.forEach { add("$prefix/${it.name}", it) }
            }
            File(context.filesDir, "blobs").listFiles()?.sortedBy { it.name }?.forEach { group ->
                group.listFiles()?.filter { it.isFile }?.sortedBy { it.name }?.forEach { add("blobs/${group.name}/${it.name}", it) }
            }
        }
        return out.toByteArray()
    }

    /** Whether [bytes] holds at least one vault file. */
    fun bundleLooksRight(bytes: ByteArray): Boolean = unbundle(bytes).any { it.first.startsWith("vaults/") }

    /**
     * The files in a bundle, with hostile names refused: a backup comes from somewhere else,
     * and an entry named `../../x` must not reach beyond these folders.
     */
    private fun unbundle(bytes: ByteArray): List<Pair<String, ByteArray>> {
        val out = mutableListOf<Pair<String, ByteArray>>()
        runCatching {
            java.util.zip.ZipInputStream(bytes.inputStream()).use { zip ->
                while (true) {
                    val entry = zip.nextEntry ?: break
                    val parts = entry.name.split('/')
                    val fine = parts.none { it.isEmpty() || it == "." || it == ".." || it.startsWith(".") || '\\' in it } &&
                        when (parts.first()) {
                            "vaults", "linked" -> parts.size == 2
                            "blobs" -> parts.size == 3
                            else -> false
                        }
                    if (fine && !entry.isDirectory) out += entry.name to zip.readBytes()
                }
            }
        }
        return out
    }

    private fun isVaultFile(bytes: ByteArray) =
        bytes.size > 4 && bytes[0] == 'W'.code.toByte() && bytes[1] == 'M'.code.toByte() && bytes[2] == 'P'.code.toByte() && bytes[3] == 'V'.code.toByte()

    private fun placeFor(entry: String): File {
        val parts = entry.split('/')
        return when (parts[0]) {
            "vaults" -> File(vaultDir, parts[1])
            "linked" -> File(linkedDir, parts[1])
            else -> File(blobDir(parts[1]), parts[2])
        }
    }

    /**
     * Puts a vault file or a backup in place at the door. The password decides what opens. A lone
     * vault file goes in beside what is here. A backup keeps the names its files had, so one of the
     * vault already here would take its place, with whatever changed since: that throws
     * [AlreadyHere] until [replace] says to.
     */
    suspend fun restore(bytes: ByteArray, replace: Boolean = false) {
        if (isVaultFile(bytes)) {
            adoptFile(bytes)
            return
        }
        val files = unbundle(bytes)
        require(files.any { it.first.startsWith("vaults/") }) { "That is not a WM Pass backup." }
        val clashing = files.filter { (name, data) ->
            !name.startsWith("blobs/") && placeFor(name).let { it.exists() && !it.readBytes().contentEquals(data) }
        }
        if (clashing.isNotEmpty() && !replace) throw AlreadyHere()
        // The vaults last, so one cut off halfway is never there without its attachments.
        files.sortedBy { it.first.startsWith("vaults/") }.forEach { (name, data) -> placeFor(name).writeAtomically(data) }
        vaultFiles().forEach { it.setLastModified(FILE_TIME_MS) }
        // The older copy was asked for, so it is not a file someone put back behind the person's back.
        prefs.edit().apply { clashing.forEach { remove("seen_${it.first.substringAfter('/')}") } }.apply()
        noteArrived(files.filter { it.first.startsWith("vaults/") }.mapTo(HashSet()) { it.first.substringAfter('/') })
        if (handle == 0L) mutableState.value = LockState.Locked
    }

    /**
     * Merges a vault file or a backup into the open vault, and reports how many of its files
     * were copies of this vault. Nothing here is lost: a value that loses moves to history.
     */
    suspend fun mergeIn(bytes: ByteArray): Int {
        val files = if (isVaultFile(bytes)) listOf("vaults/x" to bytes) else unbundle(bytes)
        var merged = 0
        files.filter { it.first.startsWith("vaults/") }.forEach { (_, data) ->
            val fine = runCatching { Engine.call("vault.merge", handle, blobs = listOf(data)) }.isSuccess
            if (fine) merged++
        }
        if (merged > 0) {
            val folder = blobFolder()
            files.filter { it.first.startsWith("blobs/") }.forEach { (name, data) ->
                val target = folder?.let { File(it, name.substringAfterLast('/')) }
                if (target != null && !target.exists()) target.writeAtomically(data)
            }
            refresh()
            flush()
        }
        return merged
    }

    /**
     * Merges one saved copy of the open vault, as a sync brings it in. [from] names that copy. Each
     * device counts its own saves, so a copy can be called older only next to what it was before,
     * never next to this phone's file.
     */
    suspend fun mergeCopy(bytes: ByteArray, from: String): Boolean {
        val key = "seen_sync_$from"
        val seen = prefs.getLong(key, 0)
        val reply = Engine.call("vault.merge", handle, { put("seen_generation", seen) }, blobs = listOf(bytes)).obj
        if (reply["rollback"]?.jsonPrimitive?.boolean == true) syncRollback.value = true
        reply["generation"]?.jsonPrimitive?.longOrNull?.let { if (it != seen) prefs.edit().putLong(key, it).apply() }
        refresh()
        return true
    }

    /** Merges a copy in during a save, when the lists are about to be refreshed anyway. */
    suspend fun absorb(bytes: ByteArray) {
        Engine.call("vault.merge", handle, blobs = listOf(bytes))
    }

    /** What is in the open vault's folder of sealed attachments. */
    fun blobNames(): List<String> = blobFolder()?.list()?.filterNot { it.startsWith(".") }.orEmpty()

    fun readBlob(name: String): ByteArray = File(blobFolder(), name).readBytes()

    fun writeBlob(name: String, bytes: ByteArray) {
        require('/' !in name && !name.startsWith(".")) { "bad name" }
        File(blobFolder(), name).writeAtomically(bytes)
    }

    /** Opens with emergency shares and a vault file, sets a new password and keeps the file. */
    suspend fun recover(file: ByteArray, shares: List<String>, password: ByteArray) = withContext(NonCancellable) {
        // Finished even if the caller goes away, as in create.
        val reply = Engine.call(
            "emergency.recover",
            args = { putJsonArray("shares") { shares.forEach { add(it) } } },
            blobs = listOf(file),
        )
        val obj = reply.obj
        val target = File(vaultDir, randomHex(16))
        adopt(obj["handle"]!!.jsonPrimitive.long, target)
        Engine.call("emergency.set_password", handle, secret = password)
        save()
        writeChaff(File(vaultDir, randomHex(16)), target.length())
        noteArrived(setOf(target.name))
        refresh()
        mutableCopy.value = findCopy(target.name, obj["generation"]!!.jsonPrimitive.long)
        showOpen(obj["name"]!!.jsonPrimitive.content, target, false)
    }

    /** Reloads the lists, after something changed the vault from outside these calls. */
    suspend fun reload() = refresh()

    /** A failed account sign-in counts against the same throttle as a wrong password. */
    fun noteWrongAccountPassword(): Long = noteFailure()

    /** A call that waits on a network, with the open vault's handle. */
    suspend fun net(method: String, online: Boolean, secret: ByteArray? = null, args: JsonObjectBuilder.() -> Unit = {}): EngineReply =
        Engine.net(method, handle, online, secret, args)

    /** A name for a vault file about to arrive, so its attachments can arrive first. */
    fun freshVaultName(): String = randomHex(16)

    /** Where the attachments of the vault file [name] live, made if need be. */
    fun blobFolderFor(name: String): File = blobDir(name).apply { mkdirs() }

    /** Whether the open vault is the one in this folder: the only one that goes to a new device. */
    val isFolderVault: Boolean get() = carriesSettings

    /** Where attachments live, for a sync that carries them. */
    fun blobFolder(): File? = file?.let { blobDir(it.name) }

    /** Reads an arbitrary view-returning call on the open vault. */
    suspend fun plainCall(
        method: String,
        secret: ByteArray? = null,
        blobs: List<ByteArray> = emptyList(),
        args: JsonObjectBuilder.() -> Unit = {},
    ): EngineReply = Engine.call(method, handle, args, secret, blobs)
}
