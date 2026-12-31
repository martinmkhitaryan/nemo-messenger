package org.nemo

import uniffi.nemo.DisplayRow

/** Hex digits in the id of a call. */
private const val CALL_ID_LENGTH = 32

/** Nobody rings longer than this many seconds. */
private const val RING_SECS = 60UL

/** A call that just started is stored a moment before the app knows that it rings. */
private const val STORED_FIRST_SECS = 5UL

internal fun isCallKind(kind: String): Boolean = kind.startsWith("call_")

/** The call [row] is about, if it is about one. An expired row keeps the id and loses the rest. */
private fun callIdOf(row: DisplayRow): String? =
    row.emoji.takeIf { isCallKind(row.kind) || (row.kind == "expired" && it.length == CALL_ID_LENGTH) }

/**
 * The engine stores every step of a call: the invite, the ringing, the answer and the end.
 * A chat shows one row for all of them, where the call started. Its kind says how the call
 * went, and for `call_end` its text is how many seconds the two talked.
 *
 * [current] is the id of the call that is on or rings right now.
 */
internal fun foldCalls(
    rows: List<DisplayRow>,
    current: String?,
    now: ULong = System.currentTimeMillis().toULong() / 1000UL,
): List<DisplayRow> {
    val calls = rows.filter { callIdOf(it) != null }.groupBy { it.convId to callIdOf(it) }
    if (calls.isEmpty()) return rows
    val shown = mutableSetOf<Pair<String, String?>>()
    return rows.mapNotNull { row ->
        val call = row.convId to callIdOf(row)
        when {
            call.second == null -> row
            shown.add(call) -> oneRow(calls.getValue(call), call.second == current, now)
            else -> null
        }
    }
}

private fun oneRow(steps: List<DisplayRow>, isCurrent: Boolean, now: ULong): DisplayRow {
    val first = steps.first()
    if (first.hidden) return first
    fun step(kind: String) = steps.firstOrNull { it.kind == kind }
    val answer = step("call_answer")
    val cancel = step("call_cancel")
    val end = step("call_end")
    // Without the invite, the other side's steps tell who called.
    val mine = step("call_invite")?.outgoing ?: steps.any { it.kind != "call_end" && it.outgoing == (it.kind == "call_cancel") }
    val rings = isCurrent || now < first.sentAt + STORED_FIRST_SECS
    val kind = when {
        step("call_reject") != null -> "call_reject"
        answer != null && end != null -> "call_end"
        cancel != null && mine && cancel.sentAt >= first.sentAt + RING_SECS -> "call_unanswered"
        cancel != null && !mine && answer == null -> "call_missed"
        cancel != null -> "call_cancel"
        end != null -> "call_end"
        answer != null -> "call_answer"
        rings -> "call_invite"
        else -> if (mine) "call_unanswered" else "call_missed"
    }
    val seconds = if (answer != null && end != null && end.sentAt > answer.sentAt) end.sentAt - answer.sentAt else 0UL
    return first.copy(kind = kind, text = seconds.toString(), outgoing = mine)
}

/** A row made by [foldCalls], in words. */
internal fun callText(row: DisplayRow): String = when (row.kind) {
    "call_invite" -> if (row.outgoing) "Outgoing call" else "Incoming call"
    "call_missed" -> "Missed call"
    "call_unanswered" -> "No answer"
    "call_reject" -> "Declined call"
    "call_cancel" -> "Cancelled call"
    else -> listOfNotNull("Call", row.text.toULongOrNull()?.takeIf { it > 0UL }?.let(::callLength)).joinToString()
}

private fun callLength(seconds: ULong): String {
    val minutes = seconds / 60UL
    return when {
        minutes == 0UL -> "$seconds sec"
        minutes < 60UL -> "$minutes min"
        minutes % 60UL == 0UL -> "${minutes / 60UL} h"
        else -> "${minutes / 60UL} h ${minutes % 60UL} min"
    }
}
