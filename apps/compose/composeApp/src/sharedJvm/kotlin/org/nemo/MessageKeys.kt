package org.nemo

import uniffi.nemo.DisplayRow

/** Stable list identity for a vault row (optimistic locals keep their local id). */
internal fun messageListKey(row: DisplayRow): String = if (row.fetchToken.startsWith("local:")) {
    row.fetchToken
} else {
    "${row.convId}:${row.convSeq}:${row.kind}:${row.target}${directionSuffix(row)}"
}

internal fun outgoingMapKey(row: DisplayRow): String = if (row.fetchToken.startsWith("local:")) {
    row.fetchToken
} else {
    "${row.convId}:${row.convSeq}:${row.kind}${directionSuffix(row)}"
}

/** Incoming keys stay unchanged because saved card marks use them. */
private fun directionSuffix(row: DisplayRow): String = if (row.outgoing) ":out" else ""
