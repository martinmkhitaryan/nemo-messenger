package org.nemo

import uniffi.nemo.DisplayRow
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class UiDisplayTest {
    @Test
    fun createCopyForbidsRecoveryAndExport() {
        assertTrue(CANNOT_RECOVER.contains("cannot be recovered or exported"))
        assertTrue(CREATE_FOOTNOTE.contains("No recovery"))
    }

    @Test
    fun previewAndBubbleCoverProtocolKinds() {
        assertEquals("Message expired", previewLine(row(kind = "expired", hidden = true)))
        assertEquals("Expired", bubbleText(row(kind = "expired", hidden = true)))
        // Legacy soft-delete tombstones still render; hard delete removes entirely.
        assertEquals("Message deleted", previewLine(row(kind = "deleted", hidden = true)))
        assertEquals("Deleted", bubbleText(row(kind = "deleted")))
        // Reaction pills and transient remove markers never become previews/bubbles.
        assertEquals("", previewLine(row(kind = "reaction", emoji = "👍")))
        assertEquals("", previewLine(row(kind = "removed", target = 1UL)))
        assertEquals("", previewLine(row(kind = "reaction_removed", emoji = "👍", target = 1UL)))
        assertEquals("Incoming call", previewLine(row(kind = "call_invite")))
        assertEquals("Missed call", previewLine(row(kind = "call_missed")))
        assertEquals("No answer", previewLine(row(kind = "call_unanswered")))
        assertEquals("Declined call", bubbleText(row(kind = "call_reject")))
        assertEquals("Cancelled call", previewLine(row(kind = "call_cancel")))
        assertEquals("Call", bubbleText(row(kind = "call_answer", text = "0")))
        assertEquals("Call, 35 sec", previewLine(row(kind = "call_end", text = "35")))
        assertEquals("Call, 2 min", bubbleText(row(kind = "call_end", text = "154")))
        assertEquals("Call, 1 h", bubbleText(row(kind = "call_end", text = "3600")))
        assertEquals("Call, 1 h 5 min", bubbleText(row(kind = "call_end", text = "3900")))
        assertEquals("Messages lost", previewLine(row(kind = "lost")))
        assertEquals("Identity revoked", previewLine(row(kind = "revoked")))
        assertEquals("Home-server binding conflict", previewLine(row(kind = "binding_conflict")))
        assertEquals("📎 note.txt", previewLine(row(fileName = "note.txt")))
        assertEquals("hello", previewLine(row(text = "hello")))
        assertEquals("Messages disappear after 30 seconds", bubbleText(row(kind = "disappear", text = "30")))
        assertEquals("Messages disappear after 1 day", previewLine(row(kind = "disappear", text = "86400")))
        assertEquals("Messages no longer disappear", previewLine(row(kind = "disappear", text = "0")))
    }

    @Test
    fun saveMenuOnlyWhenFileBytesPresent() {
        assertTrue(canSaveAttachment(row(fileName = "note.txt", fileBytes = byteArrayOf(1))))
        assertTrue(!canSaveAttachment(row(fileName = "note.txt")))
        assertTrue(!canSaveAttachment(row(fileName = "note.txt", fileBytes = byteArrayOf(1), hidden = true)))
        assertTrue(!canSaveAttachment(row(text = "hello")))
    }

    @Test
    fun hideMarksMatchingMessageAndDoesNotDuplicate() {
        // Hard delete: target + pills removed, marker never stored.
        val messages = mutableListOf(
            row(kind = "", convSeq = 3UL, text = "hello"),
            row(kind = "reaction", convSeq = 9UL, target = 3UL, emoji = "👍"),
            row(kind = "", convSeq = 4UL, text = "reply", replyTo = 3UL),
        )
        applyIncoming(
            messages,
            listOf(row(kind = "removed", convSeq = 3UL, target = 3UL, text = "")),
        )
        // Target and its pill are gone; quote hidden (replyTo cleared).
        assertTrue(messages.none { it.convSeq == 3UL && it.kind != "reaction" })
        assertTrue(messages.none { it.kind == "reaction" && it.target == 3UL })
        assertTrue(messages.none { it.kind == "removed" })
        val reply = messages.first { it.convSeq == 4UL }
        assertEquals(0UL, reply.replyTo)
        val sizeAfter = messages.size
        applyIncoming(messages, listOf(messages[0]))
        assertEquals(sizeAfter, messages.size)
    }

    @Test
    fun reactionGroupKeyStripsSelectorsAndTones() {
        assertEquals("👍", reactionGroupKey("👍"))
        assertEquals("👍", reactionGroupKey("👍🏽"))
        assertEquals("❤", reactionGroupKey("❤️"))
        assertEquals("❤", reactionGroupKey("❤"))
    }

    @Test
    fun reactionToggleAndMultiEmoji() {
        val base = mutableListOf(row(kind = "", convSeq = 3UL, text = "hello"))
        applyIncoming(
            base,
            listOf(row(kind = "reaction", convSeq = 9UL, target = 3UL, emoji = "👍")),
        )
        applyIncoming(
            base,
            listOf(row(kind = "reaction", convSeq = 10UL, target = 3UL, emoji = "❤️")),
        )
        assertEquals(2, reactionsFor(base, base[0].convId, 3UL).size)
        // Same emoji toggles off via reaction_removed marker.
        applyIncoming(
            base,
            listOf(row(kind = "reaction_removed", convSeq = 0UL, target = 3UL, emoji = "👍")),
        )
        val pills = reactionsFor(base, base[0].convId, 3UL)
        assertEquals(1, pills.size)
        assertEquals("❤️", pills[0].emoji)
    }

    @Test
    fun replyQuoteHiddenWhenOriginalMissing() {
        val messages = listOf(
            row(kind = "", convSeq = 4UL, text = "reply", replyTo = 99UL),
        )
        // No original with seq 99 -> quote hidden (null).
        assertEquals(null, replyOriginal(messages, messages[0]))
        val withOriginal = listOf(
            row(kind = "", convSeq = 3UL, text = "hello"),
            row(kind = "", convSeq = 4UL, text = "reply", replyTo = 3UL),
        )
        assertEquals("hello", replyOriginal(withOriginal, withOriginal[1])?.text)
    }

    @Test
    fun emptyBatchStillPromotesDeliveredFromAcks() {
        // Regression: ack-only fetches yield zero rows, but the
        // delivered-marks pass must still run (previously it only ran when
        // rows arrived, so ✓✓ appeared only after the peer replied).
        val conv = "cd".repeat(32)
        val sent = DisplayRow(
            convId = conv,
            convSeq = 1UL,
            text = "hi",
            sentAt = 1UL,
            fileName = "",
            fileMime = "",
            fileBytes = byteArrayOf(),
            fetchToken = "",
            kind = "",
            emoji = "",
            target = 0UL,
            hidden = false,
            displayedAt = 1UL,
            outgoing = true,

            senderId = "",
            senderName = "",
            replyTo = 0UL,
        )
        val messages = mutableListOf(sent)
        val outgoing = mutableMapOf<String, Boolean>()
        val status = mutableMapOf<String, OutgoingStatus>()
        applyIncoming(messages, listOf(sent), outgoing, status)
        assertEquals(OutgoingStatus.Sent, status[outgoingMapKey(sent)])
        applyIncoming(messages, emptyList(), outgoing, status, ackedUpTo = { _ -> 1UL })
        assertEquals(OutgoingStatus.Delivered, status[outgoingMapKey(sent)])
    }

    @Test
    fun readPromotionNeedsViewedSeqAndHonorsSetting() {
        val conv = "cd".repeat(32)
        fun sent(seq: ULong) = DisplayRow(
            convId = conv,
            convSeq = seq,
            text = "hi",
            sentAt = 1UL,
            fileName = "",
            fileMime = "",
            fileBytes = byteArrayOf(),
            fetchToken = "",
            kind = "",
            emoji = "",
            target = 0UL,
            hidden = false,
            displayedAt = 1UL,
            outgoing = true,

            senderId = "",
            senderName = "",
            replyTo = 0UL,
        )
        val messages = mutableListOf(sent(1UL), sent(2UL))
        val outgoing = mutableMapOf<String, Boolean>()
        val status = mutableMapOf<String, OutgoingStatus>()
        applyIncoming(messages, messages.toList(), outgoing, status, ackedUpTo = { _ -> 2UL })
        assertEquals(OutgoingStatus.Delivered, status[outgoingMapKey(sent(1UL))])
        assertEquals(OutgoingStatus.Delivered, status[outgoingMapKey(sent(2UL))])
        // Only the viewed prefix flips to Read; the rest stays delivered.
        applyIncoming(
            messages,
            emptyList(),
            outgoing,
            status,
            ackedUpTo = { _ -> 2UL },
            readUpTo = { _ -> 1UL },
        )
        assertEquals(OutgoingStatus.Read, status[outgoingMapKey(sent(1UL))])
        assertEquals(OutgoingStatus.Delivered, status[outgoingMapKey(sent(2UL))])
        // Receipts off: read lookup short-circuits, ticks cap at delivered.
        val off = mutableMapOf<String, OutgoingStatus>()
        applyIncoming(
            mutableListOf(sent(1UL)),
            listOf(sent(1UL)),
            mutableMapOf(),
            off,
            ackedUpTo = { _ -> 1UL },
            readUpTo = { _ -> 0UL },
        )
        assertEquals(OutgoingStatus.Delivered, off[outgoingMapKey(sent(1UL))])
    }

    @Test
    fun groupFullTickNeedsEveryOtherMember() {
        val alice = SeenMark("aa".repeat(32), "Alice", 2UL)
        val bob = SeenMark("bb".repeat(32), "", 1UL)
        val contacts = mapOf("bb".repeat(32) to "Bob")
        assertEquals(listOf("Alice", "Bob"), seenNames(listOf(bob, alice), 1UL, contacts))
        assertEquals(listOf("Alice"), seenNames(listOf(bob, alice), 2UL, contacts))
        assertEquals(false, groupFullyRead(listOf(2UL), 2UL, others = 2))
        assertEquals(true, groupFullyRead(listOf(2UL, 2UL), 2UL, others = 2))
        assertEquals(false, groupFullyRead(emptyList(), 1UL, others = 0))
    }

    @Test
    fun bigEmojiNeedsShortEmojiOnlyText() {
        assertTrue(isBigEmojiMessage(row(text = "😂")))
        assertTrue(isBigEmojiMessage(row(text = "👍🏽")))
        assertTrue(isBigEmojiMessage(row(text = "❤️")))
        assertTrue(!isBigEmojiMessage(row(text = "hello")))
        assertTrue(!isBigEmojiMessage(row(text = "😂😂😂😂")))
        assertTrue(!isBigEmojiMessage(row(text = "hi 😂")))
        assertTrue(!isBigEmojiMessage(row(text = "7")))
        assertTrue(!isBigEmojiMessage(row(text = "?")))
        assertTrue(!isBigEmojiMessage(row(kind = "file", text = "a.png")))
        assertTrue(!isBigEmojiMessage(row(text = "😂", replyTo = 3UL)))
    }

    @Test
    fun quoteAccentStablePerUser() {
        fun q(outgoing: Boolean, senderId: String, convId: String, seq: ULong) = DisplayRow(
            convId = convId,
            convSeq = seq,
            text = "hi",
            sentAt = 1UL,
            fileName = "",
            fileMime = "",
            fileBytes = byteArrayOf(),
            fetchToken = "",
            kind = "",
            emoji = "",
            target = 0UL,
            hidden = false,
            displayedAt = 1UL,
            outgoing = outgoing,
            senderId = senderId,
            senderName = "",
            replyTo = 0UL,
        )
        // Own messages: blank senderId, different seq must still share one color.
        val mine1 = q(true, "", "ab".repeat(32), 1UL)
        val mine2 = q(true, "", "ab".repeat(32), 2UL)
        assertEquals(quoteAccentKey(mine1), quoteAccentKey(mine2))
        assertEquals(peerAccentColor(quoteAccentKey(mine1)), peerAccentColor(quoteAccentKey(mine2)))
        // 1:1 incoming with blank senderId: stable per conversation, ignores seq.
        val peer1 = q(false, "", "cd".repeat(32), 1UL)
        val peer2 = q(false, "", "cd".repeat(32), 2UL)
        assertEquals(quoteAccentKey(peer1), quoteAccentKey(peer2))
        // Group: stable per sender, ignores seq.
        val g1 = q(false, "senderA", "group1", 1UL)
        val g2 = q(false, "senderA", "group1", 9UL)
        assertEquals(quoteAccentKey(g1), quoteAccentKey(g2))
        assertEquals(peerAccentColor(quoteAccentKey(g1)), peerAccentColor(quoteAccentKey(g2)))
    }

    @Test
    fun messagesOfOnePersonShareOneTime() {
        fun at(secs: Int, from: String = "", mine: Boolean = false, kind: String = "") =
            row(kind = kind, text = "60").copy(sentAt = 1_760_724_000UL + secs.toULong(), senderId = from, outgoing = mine)
        assertTrue(sameRun(at(0), at(180)))
        assertFalse(sameRun(at(0), at(181)), "a longer pause gets a time of its own")
        assertFalse(sameRun(at(0), at(1, mine = true)))
        assertTrue(sameRun(at(0, mine = true), at(1, mine = true)))
        assertTrue(sameRun(at(0, from = "aa"), at(1, from = "aa")))
        assertFalse(sameRun(at(0, from = "aa"), at(1, from = "bb")), "two people in a group")
        assertFalse(sameRun(at(0), at(1, kind = "disappear")))
        assertFalse(sameRun(at(0), at(86_400)))
        // A message that is still being sent is known as mine only by its key.
        assertTrue(sameRun(at(0, mine = true), at(1), mapOf(outgoingMapKey(at(1)) to true)))
    }

    @Test
    fun filesShowTheirSize() {
        assertEquals("300 B", fileSize(300))
        assertEquals("47 KB", fileSize(47_200))
        assertEquals("1 KB", fileSize(1_000))
        assertEquals("999 KB", fileSize(999_499))
        assertEquals("1", fileSize(1_000_000).take(1))
        assertTrue(isFileMessage(row(kind = "file", fileName = "menu.pdf")))
        assertFalse(isFileMessage(row(kind = "expired", hidden = true, fileName = "menu.pdf")))
        assertFalse(isFileMessage(row()))
    }

    private fun row(
        kind: String = "",
        text: String = "hello",
        hidden: Boolean = false,
        fileName: String = "",
        fileBytes: ByteArray = byteArrayOf(),
        emoji: String = "",
        convSeq: ULong = 1UL,
        target: ULong = 0UL,
        replyTo: ULong = 0UL,
    ) = DisplayRow(
        convId = "ab".repeat(32),
        convSeq = convSeq,
        text = text,
        sentAt = 1UL,
        fileName = fileName,
        fileMime = "",
        fileBytes = fileBytes,
        fetchToken = "",
        kind = kind,
        emoji = emoji,
        target = target,
        hidden = hidden,
        displayedAt = 1UL,
        outgoing = false,

        senderId = "",
        senderName = "",
        replyTo = replyTo,
    )
}
