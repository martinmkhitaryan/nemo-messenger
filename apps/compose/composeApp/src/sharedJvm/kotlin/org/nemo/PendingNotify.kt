package org.nemo

import uniffi.nemo.DisplayRow
import java.io.File

internal const val UNREAD_SEEN_FILE = "unread_seen"

/** An incoming row worth interrupting the user for (content never included). */
internal data class PendingNotify(val convId: String, val kind: String)

/**
 * Tray title for [convId]. Poster and dismiss must hash the same string, and
 * both must read the in-memory roster — never `listContacts` / `listGroups`.
 * Those take the engine lock, which fetch and read-marks hold across home
 * I/O. Calling them on the UI thread while the server is unreachable blocks
 * chat open until Android kills the process.
 *
 * A group name wins when both maps contain the id. A stored empty contact
 * nickname is kept (it is a real entry). Missing ids fall back to [shortId].
 */
internal fun conversationNotifyTitle(contacts: Map<String, String>, groups: Map<String, String>, convId: String): String {
    groups[convId]?.let { return it.ifBlank { "Group" } }
    contacts[convId]?.let { return it }
    return shortId(convId)
}

/** Only user messages use the message tray. Live calls have their own state and actions. */
internal fun notifiable(kind: String): Boolean = kind.isEmpty() || kind == "file"

/**
 * Kinds that increment the chat-list badge (option 2: user content + missed
 * calls, see [foldCalls]). All other system rows (reactions, deletions, call end states,
 * disappear notices, lost/revoked/binding_conflict, …) update the preview
 * only and never badge.
 */
internal fun countableForBadge(kind: String): Boolean = notifiable(kind) || kind == "call_missed"

/**
 * Where the high-water mark for [row] is kept. Group members number their
 * messages independently, so each of them has a mark. Our own rows have none:
 * a message that crossed one of ours would look old.
 */
private fun markKey(row: DisplayRow): String =
    if (row.senderId.isEmpty() || row.senderId == row.convId) row.convId else "${row.convId}/${row.senderId}"

/** The conversation's mark covers members who have none yet. */
internal fun isPastMark(row: DisplayRow, marks: Map<String, ULong>): Boolean =
    row.convSeq > (marks[markKey(row)] ?: marks[row.convId] ?: 0UL)

/** Highest incoming sequence per mark in [rows] (systems included). */
internal fun marksOf(rows: List<DisplayRow>): Map<String, ULong> {
    val marks = mutableMapOf<String, ULong>()
    for (row in rows) {
        if (row.outgoing || row.convSeq == 0UL) continue
        val key = markKey(row)
        marks[key] = maxOf(marks[key] ?: 0UL, row.convSeq)
    }
    return marks
}

/** Raise [lastRead] to [marks]. False when nothing changed. */
internal fun advanceMarks(lastRead: MutableMap<String, ULong>, marks: Map<String, ULong>): Boolean {
    var changed = false
    for ((key, seq) in marks) {
        if ((lastRead[key] ?: 0UL) >= seq) continue
        lastRead[key] = seq
        changed = true
    }
    return changed
}

/**
 * Pure badge core: incoming countable rows for [convId] newer than the
 * high-water marks in [lastRead].
 *
 * Skipped without counting: optimistic locals, own rows, hidden rows, and
 * already-read sequences. Non-countable system rows never increment but the
 * caller is expected to still advance [lastRead] past them (see
 * [markConversationRead]) so they never re-badge.
 */
internal fun unreadCount(convId: String, messages: List<DisplayRow>, lastRead: Map<String, ULong>): Int {
    var n = 0
    for (row in messages) {
        if (row.convId != convId) continue
        if (row.fetchToken.startsWith("local:")) continue
        if (row.outgoing || row.hidden) continue
        if (!isPastMark(row, lastRead)) continue
        if (!countableForBadge(row.kind)) continue
        n++
    }
    return n
}

/** Advance [lastRead] past every row of [convId] (systems included). */
internal fun markConversationRead(lastRead: MutableMap<String, ULong>, messages: List<DisplayRow>, convId: String): Boolean =
    advanceMarks(lastRead, marksOf(messages.filter { it.convId == convId }))

/** True if [row] can start/contribute to the unread block (badge rule). */
internal fun isBadgeRow(row: DisplayRow): Boolean {
    if (row.fetchToken.startsWith("local:")) return false
    if (row.outgoing || row.hidden) return false
    return countableForBadge(row.kind)
}

/**
 * Oldest countable sequence for [convId] newer than [marks] (jump target /
 * divider anchor). Null when nothing unread.
 */
internal fun firstUnreadSeq(messages: List<DisplayRow>, convId: String, marks: Map<String, ULong>): ULong? = messages
    .filter { it.convId == convId && isPastMark(it, marks) && isBadgeRow(it) }
    .minOfOrNull { it.convSeq }

/**
 * Same as [firstUnreadSeq] but ignores rows newer than [maxSeq], so rows
 * arriving while the thread is open never raise the marker. They are still
 * counted by [unreadCount] until seen.
 */
internal fun firstUnreadSeqCapped(messages: List<DisplayRow>, convId: String, marks: Map<String, ULong>, maxSeq: ULong): ULong? = messages
    .filter { it.convId == convId && isPastMark(it, marks) && it.convSeq <= maxSeq && isBadgeRow(it) }
    .minOfOrNull { it.convSeq }

/**
 * Display index (newest-first order, marker sits right after the anchor
 * bubble) of the unread marker, or null when nothing unread within [maxSeq].
 * [messages] must be chronological (oldest first).
 */
internal fun unreadDividerAt(messages: List<DisplayRow>, convId: String, marks: Map<String, ULong>, maxSeq: ULong): Int? {
    val seq = firstUnreadSeqCapped(messages, convId, marks, maxSeq) ?: return null
    val chrono = messages.indexOfFirst { it.convId == convId && it.convSeq == seq }
    if (chrono < 0) return null
    return (messages.lastIndex - chrono) + 1
}

/**
 * Display index (newest-first order plus the marker slot) of the row at
 * [chronoIndex]. [lastIndex] is `messages.lastIndex`.
 */
internal fun displayIndexFor(chronoIndex: Int, lastIndex: Int, dividerAt: Int?): Int {
    val newestIndex = lastIndex - chronoIndex
    return if (dividerAt != null && newestIndex >= dividerAt) newestIndex + 1 else newestIndex
}

/**
 * Countable unread rows sitting below the viewport ([display][displayIndexFor]
 * below [firstVisible]). Drives the jump-to-latest overlay.
 */
internal fun belowUnreadCount(
    messages: List<DisplayRow>,
    convId: String,
    marks: Map<String, ULong>,
    dividerAt: Int?,
    firstVisible: Int,
): Int {
    if (firstVisible <= 0) return 0
    var n = 0
    for (chrono in messages.indices) {
        val row = messages[chrono]
        if (row.convId != convId) continue
        if (!isPastMark(row, marks) || !isBadgeRow(row)) continue
        if (displayIndexFor(chrono, messages.lastIndex, dividerAt) < firstVisible) n++
    }
    return n
}

/**
 * Bottom-edge scroll position that puts the marker at the top of a
 * [visibleSize]-row window with [contextAbove] seen rows above it.
 * Caller clamps so the anchor bubble stays on screen.
 */
internal fun markerTopTarget(dividerAt: Int, visibleSize: Int, contextAbove: Int): Int =
    (dividerAt + contextAbove - visibleSize.coerceAtLeast(1) + 1).coerceAtLeast(0)

/**
 * Per-vault badge watermark. Stored as `"<mark key> <seq>"` lines in
 * `[vaultDir]/unread_seen` (one pane = one vault, so desktop Left/Right stay
 * independent). Returns null when no watermark exists yet — the caller should
 * then mark current history read instead of badging everything on first
 * unlock. Separate from `notify_seen`: clearing a badge must not re-arm a
 * notification and vice versa.
 */
internal fun loadUnreadSeen(vaultDir: File): Map<String, ULong>? {
    val file = File(vaultDir, UNREAD_SEEN_FILE)
    if (!file.isFile) return null
    return runCatching {
        file.readLines().mapNotNull { line ->
            val parts = line.split(' ', limit = 2)
            if (parts.size != 2) return@mapNotNull null
            val seq = parts[1].toULongOrNull() ?: return@mapNotNull null
            parts[0] to seq
        }.toMap()
    }.getOrNull() ?: emptyMap()
}

internal fun saveUnreadSeen(vaultDir: File, seen: Map<String, ULong>) {
    runCatching {
        vaultDir.mkdirs()
        val text = seen.entries.joinToString("\n") { (id, seq) -> "$id $seq" }
        File(vaultDir, UNREAD_SEEN_FILE).writeText(text)
    }
}

/**
 * Pure core of background sync: fold fetched [rows] into the high-water
 * marks, returning chat notifications for new incoming rows.
 *
 * Skipped without advancing the mark: optimistic locals, own rows, hidden
 * rows, and already-seen sequences. Non-notifiable kinds (reactions,
 * deletions, call end states, …) still advance the mark so they never
 * re-trigger, but produce no notification.
 */
internal fun pendingNotifies(rows: List<DisplayRow>, seen: Map<String, ULong>): Pair<List<PendingNotify>, Map<String, ULong>> {
    val next = seen.toMutableMap()
    val out = mutableListOf<PendingNotify>()
    for (row in rows) {
        if (row.fetchToken.startsWith("local:")) continue
        if (row.outgoing || row.hidden) continue
        if (!isPastMark(row, next)) continue
        next[markKey(row)] = row.convSeq
        if (notifiable(row.kind)) out += PendingNotify(row.convId, row.kind)
    }
    return out to next
}

/**
 * Tray suppression for the single-owner sync: rows for the currently open
 * conversation post no notification while the app is foregrounded (the
 * user already sees them). Live calls are independent of this filter. Null
 * [visibleChatId] (list page) or backgrounded app never suppresses.
 * Suppressed rows still advance the seen mark in [pendingNotifies], so
 * leaving the chat does not re-notify.
 */
internal fun shouldNotifyRow(convId: String, kind: String, visibleChatId: String?, appForeground: Boolean = true): Boolean =
    notifiable(kind) && (!appForeground || convId != visibleChatId)
