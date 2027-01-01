package org.nemo

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption

/** One for the whole process: a phone can close the page and open a new one while the old one still works. */
private val vaultFiles = Mutex()

/** Creates or opens an account. Unlocking takes a second or more, and must not overlap with [deleteVault]. */
internal suspend fun <T> withVaultFiles(action: () -> T): T = vaultFiles.withLock { withContext(Dispatchers.IO) { action() } }

/** Deletes the account in [vaultDir], so that a new one can be created there. */
internal suspend fun deleteVault(vaultDir: File): Unit = vaultFiles.withLock {
    withContext(Dispatchers.IO) {
        VaultStores.remove(vaultDir)?.settle()
        vaultDir.listFiles()?.forEach { it.deleteRecursively() }
    }
}

/** Swaps [text] in as a whole: [file] is never half written. */
internal fun replaceFile(file: File, text: String) {
    file.absoluteFile.parentFile.mkdirs()
    val new = File(file.path + ".new")
    new.writeText(text)
    Files.move(new.toPath(), file.toPath(), StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING)
}
