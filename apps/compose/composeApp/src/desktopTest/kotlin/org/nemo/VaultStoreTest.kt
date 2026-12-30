package org.nemo

import uniffi.nemo.DisplayRow
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class VaultStoreTest {
    @Test
    fun mergeDedupsByConvSeqKind() {
        val base = listOf(row(convSeq = 1UL), row(convSeq = 2UL))
        val merged = mergeDisplayRows(base, listOf(row(convSeq = 2UL), row(convSeq = 3UL)))
        assertEquals(3, merged.size)
        // Re-applying the full snapshot (UI collect race) must not duplicate.
        assertEquals(3, mergeDisplayRows(merged, base).size)
        assertEquals(3, mergeDisplayRows(merged, merged).size)
    }

    @Test
    fun mergeRemovesDeleteTarget() {
        val base = listOf(
            row(convSeq = 3UL, text = "hello"),
            row(convSeq = 9UL, kind = "reaction", target = 3UL, emoji = "👍"),
            row(convSeq = 4UL, text = "reply", replyTo = 3UL),
        )
        val merged = mergeDisplayRows(base, listOf(row(kind = "removed", convSeq = 3UL, target = 3UL, text = "")))
        // Hard delete: target + pill gone, marker not stored, quote hidden.
        assertTrue(merged.none { it.convSeq == 3UL && it.kind != "reaction" })
        assertTrue(merged.none { it.kind == "reaction" })
        assertTrue(merged.none { it.kind == "removed" })
        assertEquals(0UL, merged.first { it.convSeq == 4UL }.replyTo)
    }

    @Test
    fun crossingSendsWithTheSameSequenceBothSurvive() {
        val mine = row(convSeq = 2UL, text = "mine", outgoing = true)
        val theirs = row(convSeq = 2UL, text = "theirs")
        val merged = mergeDisplayRows(listOf(mine), listOf(theirs))
        assertEquals(listOf("mine", "theirs"), merged.map { it.text })
        assertEquals(2, mergeDisplayRows(merged, listOf(mine, theirs)).size)
        assertTrue(messageListKey(mine) != messageListKey(theirs))
        assertTrue(outgoingMapKey(mine) != outgoingMapKey(theirs))
    }

    @Test
    fun groupMembersWithTheSameSequenceBothSurvive() {
        val ann = row(convSeq = 2UL, text = "ann", senderId = "a1")
        val bob = row(convSeq = 2UL, text = "bob", senderId = "b2")
        val merged = mergeDisplayRows(listOf(ann), listOf(bob))
        assertEquals(listOf("ann", "bob"), merged.map { it.text })
        assertEquals(2, mergeDisplayRows(merged, listOf(ann, bob)).size)
        assertTrue(messageListKey(ann) != messageListKey(bob))
        // Saved card marks use the 1:1 keys.
        val direct = row(convSeq = 2UL, senderId = "ab".repeat(32))
        assertEquals(messageListKey(row(convSeq = 2UL)), messageListKey(direct))

        val expired = mergeDisplayRows(merged, listOf(bob.copy(kind = "expired", text = "", hidden = true)))
        assertEquals(listOf("ann", ""), expired.map { it.text })
    }

    @Test
    fun expiryTakesTheReactionsAlong() {
        val base = listOf(
            row(convSeq = 3UL, text = "hello"),
            row(convSeq = 9UL, kind = "reaction", target = 3UL, emoji = "👍"),
        )
        val merged = mergeDisplayRows(base, listOf(row(convSeq = 3UL, kind = "expired", text = "")))
        assertEquals(listOf("expired"), merged.map { it.kind })
    }

    @Test
    fun expiryReplacesTheOriginalTextRow() {
        // Rust marks a text row expired with the original sequence and target 0.
        val merged = mergeDisplayRows(
            listOf(row(convSeq = 7UL, text = "secret")),
            listOf(row(convSeq = 7UL, kind = "expired", text = "")),
        )
        assertEquals(1, merged.size)
        assertEquals("expired", merged.single().kind)
        assertEquals("", merged.single().text)
        assertTrue(merged.single().hidden)
    }

    @Test
    fun mergeKeepsConversationsIndependent() {
        val merged = mergeDisplayRows(
            listOf(row(convId = "aa", convSeq = 1UL)),
            listOf(row(convId = "bb", convSeq = 1UL)),
        )
        assertEquals(2, merged.size)
    }

    @Test
    fun visibleChatAndCallHistoryNeverTriggerMessageTray() {
        val open = "ab".repeat(32)
        val other = "cd".repeat(32)
        // List page: everything notifies.
        assertTrue(shouldNotifyRow(open, "", null, true))
        // Other chat while inside a thread: notifies.
        assertTrue(shouldNotifyRow(other, "", open, true))
        // Same chat foreground: silent, user already sees it.
        assertFalse(shouldNotifyRow(open, "", open, true))
        // Only the live call state can ring; historical rows must not.
        assertFalse(shouldNotifyRow(open, "call_invite", open, true))
        assertFalse(shouldNotifyRow(open, "call_ringing", open, false))
    }

    @Test
    fun backgroundAlwaysNotifies() {
        val open = "ab".repeat(32)
        // Backgrounded with a thread still selected: tray must fire.
        assertTrue(shouldNotifyRow(open, "", open, false))
        assertTrue(shouldNotifyRow(open, "", null, false))
    }

    @Test
    fun stateDiffCoversMissedEvents() {
        // Service diffs the replayed full snapshot, so a late subscriber that
        // missed freshRows still notifies exactly once via the seen mark.
        val conv = "ab".repeat(32)
        val full = listOf(row(convId = conv, convSeq = 1UL), row(convId = conv, convSeq = 2UL))
        val (firstPending, seen) = pendingNotifies(full, emptyMap())
        assertEquals(2, firstPending.size)
        val (secondPending, _) = pendingNotifies(full, seen)
        assertTrue(secondPending.isEmpty())
    }

    private fun row(
        convId: String = "ab".repeat(32),
        convSeq: ULong = 1UL,
        kind: String = "",
        text: String = "hello",
        target: ULong = 0UL,
        emoji: String = "",
        replyTo: ULong = 0UL,
        outgoing: Boolean = false,
        senderId: String = "",
    ) = DisplayRow(
        convId = convId,
        convSeq = convSeq,
        text = text,
        sentAt = 1UL,
        fileName = "",
        fileMime = "",
        fileBytes = byteArrayOf(),
        fetchToken = "",
        kind = kind,
        emoji = emoji,
        target = target,
        hidden = false,
        displayedAt = 1UL,
        outgoing = outgoing,

        senderId = senderId,
        senderName = "",
        replyTo = replyTo,
    )
}
