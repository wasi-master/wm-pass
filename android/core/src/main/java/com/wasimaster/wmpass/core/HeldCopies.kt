package com.wasimaster.wmpass.core

import java.io.File
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * What came of changes a lock came before they could be saved, by the names of their vaults: the
 * ones the change is [back] in, those it is still [waiting] for until they are next opened, and
 * those it could not be put into.
 */
data class PutBack(val back: Set<String> = emptySet(), val waiting: Set<String> = emptySet(), val stuck: Set<String> = emptySet())

/**
 * The sealed copies of changes that could not be saved, each a file in [folder]. One that cannot be
 * written there either, as the disk is full, stays in memory and is tried again every [retryMs].
 *
 * A copy is called by the name the core gives its vault, which looks random, and a random ending,
 * so that one waiting is not written over by the next.
 */
internal class HeldCopies(private val folder: File, private val scope: CoroutineScope, private val retryMs: () -> Long) {
    private val inMemory = ConcurrentHashMap<String, ByteArray>()
    private var retry: Job? = null

    /** The copies of the vault the core calls [name], oldest first. */
    fun of(name: String): List<String> {
        val found = folder.list().orEmpty().filter { it.startsWith("$name-") }
        return (found.sortedBy { File(folder, it).lastModified() } + inMemory.keys.filter { it.startsWith("$name-") }).distinct()
    }

    val none: Boolean get() = inMemory.isEmpty() && folder.list().isNullOrEmpty()

    fun read(copy: String): ByteArray = inMemory[copy] ?: File(folder, copy).readBytes()

    fun put(copy: String, sealed: ByteArray) {
        inMemory[copy] = sealed
        if (!write(copy)) retryLater()
    }

    fun drop(copy: String) {
        inMemory -= copy
        File(folder, copy).delete()
    }

    fun clear() {
        retry?.cancel()
        inMemory.clear()
        folder.deleteRecursively()
    }

    private fun write(copy: String): Boolean {
        val sealed = inMemory[copy] ?: return true
        if (runCatching { File(folder, copy).writeAtomically(sealed) }.isFailure) return false
        // Dropped while it was written: then the file goes too.
        if (!inMemory.remove(copy, sealed) && !inMemory.containsKey(copy)) File(folder, copy).delete()
        return true
    }

    private fun retryLater() {
        if (retry?.isActive == true) return
        retry = scope.launch {
            while (inMemory.isNotEmpty()) {
                delay(retryMs())
                inMemory.keys.toList().forEach(::write)
            }
        }
    }
}
