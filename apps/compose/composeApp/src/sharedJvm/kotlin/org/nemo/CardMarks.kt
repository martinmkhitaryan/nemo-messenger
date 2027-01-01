package org.nemo

import androidx.compose.runtime.snapshotFlow
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.nemo.DisplayRow
import uniffi.nemo.GroupRow
import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption

internal const val CARD_MARKS_FILE = "card_marks"

/** The button of a group card: [status] replaces it, [busy] disables it while its request runs. */
internal data class CardState(val status: String? = null, val busy: Boolean = false)

internal fun List<GroupRow>.left(): Set<String> = filterNot { it.isMember }.map { it.groupId }.toSet()

internal fun cardStatus(row: DisplayRow, myGroups: Set<String>, accepted: Set<String>, admitted: Set<String>): String? {
    val key = messageListKey(row)
    return when {
        // The link holds the id of its group, as the same hex digits.
        isGroupInviteUri(row.text) && myGroups.any { it in row.text } -> "Joined ✓"

        isGroupInviteUri(row.text) && key in accepted -> "Request sent"

        isJoinRequestUri(row.text) && key in admitted -> "Admitted ✓"

        else -> null
    }
}

/**
 * Adds the saved marks to [accepted] and [admitted], then saves every change.
 * One after the other: saving the sets before they are loaded would erase the marks.
 */
internal suspend fun keepCardMarks(vaultDir: File, accepted: MutableSet<String>, admitted: MutableSet<String>) {
    val (oldAccepted, oldAdmitted) = withContext(Dispatchers.IO) { loadCardMarks(vaultDir) }
    accepted.addAll(oldAccepted)
    admitted.addAll(oldAdmitted)
    snapshotFlow { accepted.toSet() to admitted.toSet() }.collect { (a, j) ->
        withContext(Dispatchers.IO) { saveCardMarks(vaultDir, a, j) }
    }
}

/**
 * Accepted group invites + admitted join requests, keyed by [messageListKey].
 * In-memory sets reset on restart, which resurrects Accept/Admit buttons for
 * already-handled cards — so the marks persist here (one pane = one vault,
 * same pattern as `unread_seen`).
 */
internal fun loadCardMarks(vaultDir: File): Pair<Set<String>, Set<String>> {
    val file = File(vaultDir, CARD_MARKS_FILE)
    if (!file.isFile) return emptySet<String>() to emptySet<String>()
    val accepted = mutableSetOf<String>()
    val admitted = mutableSetOf<String>()
    runCatching {
        file.readLines().forEach { line ->
            when {
                line.startsWith("a ") -> accepted.add(line.removePrefix("a "))
                line.startsWith("j ") -> admitted.add(line.removePrefix("j "))
            }
        }
    }
    return accepted to admitted
}

internal fun saveCardMarks(vaultDir: File, accepted: Set<String>, admitted: Set<String>) {
    runCatching {
        vaultDir.mkdirs()
        val text = buildString {
            for (k in accepted) append("a ").append(k).append('\n')
            for (k in admitted) append("j ").append(k).append('\n')
        }
        // Swapped in as a whole: the marks are never half written.
        val new = File(vaultDir, "$CARD_MARKS_FILE.new")
        new.writeText(text)
        Files.move(
            new.toPath(),
            File(vaultDir, CARD_MARKS_FILE).toPath(),
            StandardCopyOption.ATOMIC_MOVE,
            StandardCopyOption.REPLACE_EXISTING,
        )
    }
}
