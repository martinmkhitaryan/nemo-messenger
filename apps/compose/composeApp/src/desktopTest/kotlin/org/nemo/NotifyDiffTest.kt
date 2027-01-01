package org.nemo

import uniffi.nemo.CallView
import uniffi.nemo.DisplayRow
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class NotifyDiffTest {
    @Test
    fun incomingTextNotifiesAndAdvancesSeen() {
        val (pending, next) = pendingNotifies(listOf(row(convSeq = 4UL)), emptyMap())
        assertEquals(listOf(PendingNotify(CONV, "")), pending)
        assertEquals(mapOf(CONV to 4UL), next)
    }

    @Test
    fun incomingFileAlertsOnceUnlessChatIsVisible() {
        val files = listOf(
            row(convSeq = 4UL, kind = "file"),
            row(convSeq = 5UL, kind = "file", outgoing = true),
            row(convSeq = 6UL, kind = "file", hidden = true),
        )
        val (pending, seen) = pendingNotifies(files, emptyMap())
        assertEquals(listOf(PendingNotify(CONV, "file")), pending)
        assertEquals(mapOf(CONV to 4UL), seen)
        assertTrue(pendingNotifies(files, seen).first.isEmpty())
        assertFalse(shouldNotifyRow(CONV, "file", CONV, appForeground = true))
        assertTrue(shouldNotifyRow(CONV, "file", CONV, appForeground = false))
        assertTrue(shouldNotifyRow(CONV, "file", null, appForeground = true))
    }

    @Test
    fun secondRunWithSameRowsStaysSilent() {
        val first = pendingNotifies(listOf(row(convSeq = 4UL)), emptyMap()).second
        val (pending, next) = pendingNotifies(listOf(row(convSeq = 4UL)), first)
        assertTrue(pending.isEmpty())
        assertEquals(first, next)
    }

    @Test
    fun ownAndHiddenRowsNeverNotifyAndNeverAdvanceSeen() {
        val rows = listOf(
            row(convSeq = 5UL, outgoing = true),
            row(convSeq = 6UL, hidden = true),
            row(convSeq = 7UL, fetchToken = "local:1"),
        )
        val (pending, next) = pendingNotifies(rows, emptyMap())
        assertTrue(pending.isEmpty())
        assertTrue(next.isEmpty())
    }

    @Test
    fun notifyTitleUsesRosterWithoutFallingThroughEmptyNicknames() {
        val id = "ab".repeat(32)
        assertEquals("Ada", conversationNotifyTitle(mapOf(id to "Ada"), emptyMap(), id))
        assertEquals("", conversationNotifyTitle(mapOf(id to ""), emptyMap(), id))
        assertEquals("Group", conversationNotifyTitle(emptyMap(), mapOf(id to ""), id))
        assertEquals("Crew", conversationNotifyTitle(mapOf(id to "Ada"), mapOf(id to "Crew"), id))
        assertEquals(shortId(id), conversationNotifyTitle(emptyMap(), emptyMap(), id))
    }

    @Test
    fun systemRowsAdvanceSeenButStaySilent() {
        val rows = listOf(
            row(convSeq = 2UL, kind = "reaction"),
            row(convSeq = 3UL, kind = "removed"),
            row(convSeq = 4UL, kind = "call_end"),
            row(convSeq = 5UL, kind = "disappear"),
        )
        val (pending, next) = pendingNotifies(rows, emptyMap())
        assertTrue(pending.isEmpty())
        assertEquals(mapOf(CONV to 5UL), next)
    }

    @Test
    fun historicalCallsNeverPostAsMessages() {
        val rows = listOf("call_invite", "call_ringing", "call_cancel", "call_end", "call_reject", "call_answer")
            .mapIndexed { i, kind -> row(convSeq = (i + 1).toULong(), kind = kind) }
        val (pending, next) = pendingNotifies(rows, emptyMap())
        assertTrue(pending.isEmpty())
        assertEquals(6UL, next[CONV])
    }

    @Test
    fun onlyLiveIncomingInvitesCanBeAnswered() {
        val invite = CallView("id", CONV, "ringing", 60UL, false)
        assertEquals(1L, invite.remainingMillis(59_999L))
        assertTrue(invite.canAnswer(59_999L))
        assertFalse(invite.canAnswer(60_000L))
        assertFalse(invite.copy(phase = "calling").canAnswer(1_000L))
        assertFalse(invite.copy(phase = "live").canAnswer(1_000L))
        assertEquals("Outgoing call", previewLine(row(kind = "call_invite", outgoing = true)))
    }

    @Test
    fun staleSequencesAreIgnored() {
        val (pending, next) = pendingNotifies(listOf(row(convSeq = 2UL)), mapOf(CONV to 9UL))
        assertTrue(pending.isEmpty())
        assertEquals(mapOf(CONV to 9UL), next)
    }

    @Test
    fun groupMembersTrackedIndependently() {
        val ann = row(convSeq = 6UL, senderId = "a1")
        val bob = row(convSeq = 6UL, senderId = "b2")
        val seen = pendingNotifies(listOf(ann), emptyMap()).second
        val (pending, next) = pendingNotifies(listOf(ann, bob), seen)
        assertEquals(listOf(PendingNotify(CONV, "")), pending)
        assertTrue(pendingNotifies(listOf(ann, bob), next).first.isEmpty())
        // A mark from before members had their own covers all of them.
        assertTrue(pendingNotifies(listOf(ann, bob), mapOf(CONV to 6UL)).first.isEmpty())
    }

    @Test
    fun conversationsTrackedIndependently() {
        val rows = listOf(
            row(convId = "aa", convSeq = 1UL),
            row(convId = "bb", convSeq = 7UL),
        )
        val (pending, next) = pendingNotifies(rows, mapOf("aa" to 1UL))
        assertEquals(listOf(PendingNotify("bb", "")), pending)
        assertEquals(mapOf("aa" to 1UL, "bb" to 7UL), next)
    }

    private fun row(
        convId: String = CONV,
        convSeq: ULong = 1UL,
        kind: String = "",
        outgoing: Boolean = false,
        hidden: Boolean = false,
        fetchToken: String = "",
        senderId: String = "",
    ) = DisplayRow(
        convId = convId,
        convSeq = convSeq,
        text = "hello",
        sentAt = 1UL,
        fileName = "",
        fileMime = "",
        fileBytes = byteArrayOf(),
        fetchToken = fetchToken,
        kind = kind,
        emoji = "",
        target = 0UL,
        hidden = hidden,
        displayedAt = 1UL,
        outgoing = outgoing,

        senderId = senderId,
        senderName = "",
        replyTo = 0UL,
    )

    private companion object {
        val CONV = "ab".repeat(32)
    }
}
