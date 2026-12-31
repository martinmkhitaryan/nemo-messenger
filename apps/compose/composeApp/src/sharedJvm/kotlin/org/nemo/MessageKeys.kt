package org.nemo

import uniffi.nemo.DisplayRow

/** Stable list identity for a vault row (optimistic locals keep their local id). A call keeps its own while its kind changes. */
internal fun messageListKey(row: DisplayRow): String = if (row.fetchToken.startsWith("local:")) {
    row.fetchToken
} else {
    "${row.convId}:${row.convSeq}:${if (isCallKind(row.kind)) "call" else row.kind}:${row.target}${directionSuffix(row)}"
}

internal fun outgoingMapKey(row: DisplayRow): String = if (row.fetchToken.startsWith("local:")) {
    row.fetchToken
} else {
    "${row.convId}:${row.convSeq}:${row.kind}${directionSuffix(row)}"
}

/** Group members can share a sequence. Incoming 1:1 keys stay unchanged because saved card marks use them. */
private fun directionSuffix(row: DisplayRow): String = when {
    row.outgoing -> ":out"
    row.senderId.isEmpty() || row.senderId == row.convId -> ""
    else -> ":${row.senderId}"
}
