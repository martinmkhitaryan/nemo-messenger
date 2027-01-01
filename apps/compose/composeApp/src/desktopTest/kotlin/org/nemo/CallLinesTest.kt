package org.nemo

import uniffi.nemo.DisplayRow
import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertTrue

class CallLinesTest {
    @Test
    fun answeredCallIsOneRowWithItsLength() {
        val call = listOf(step("invite", 100UL), step("ringing", 101UL), step("answer", 110UL, mine = true), step("end", 230UL))
        val rows = listOf(text(1UL)) + call + text(6UL)
        val folded = fold(rows)
        assertEquals(listOf("", "call_end", ""), folded.map { it.kind })
        assertEquals("Call, 2 min", bubbleText(folded[1]))
        assertEquals(0, unreadCount(CONV, folded, mapOf(CONV to 6UL)))
    }

    @Test
    fun theOutcomeDependsOnWhoCalled() {
        assertEquals("Missed call", line(step("invite", 100UL), step("cancel", 110UL)))
        assertEquals("Cancelled call", line(step("invite", 100UL, mine = true), step("cancel", 110UL, mine = true)))
        assertEquals("No answer", line(step("invite", 100UL, mine = true), step("ringing", 101UL), step("cancel", 160UL, mine = true)))
        assertEquals("Declined call", line(step("invite", 100UL), step("reject", 104UL, mine = true)))
        assertEquals("Declined call", line(step("invite", 100UL, mine = true), step("reject", 104UL)))
        assertEquals("Call", line(step("invite", 100UL), step("answer", 104UL, mine = true)))
        // Both hung up, one of them before the answer had arrived.
        val answered = listOf(step("invite", 100UL), step("answer", 104UL, mine = true))
        assertEquals("Call, 6 sec", bubbleText(fold(answered + step("end", 110UL) + step("cancel", 110UL)).single()))
    }

    @Test
    fun aCallRingsOnlyWhileItIsTheCurrentOne() {
        val invite = listOf(step("invite", 100UL))
        assertEquals("Incoming call", bubbleText(foldCalls(invite, CALL, now = 130UL).single()))
        assertEquals("Incoming call", bubbleText(foldCalls(invite, null, now = 101UL).single()))
        assertEquals("Missed call", bubbleText(foldCalls(invite, null, now = 130UL).single()))
        assertEquals("No answer", line(step("invite", 100UL, mine = true)))
    }

    @Test
    fun aLostInviteStillTellsWhoCalled() {
        assertEquals("Missed call", line(step("cancel", 110UL)))
        assertEquals("Declined call", line(step("reject", 110UL, mine = true)))
        assertEquals("Cancelled call", line(step("cancel", 110UL, mine = true)))
    }

    @Test
    fun callsStayApartAndKeepTheirKey() {
        val second = "b".repeat(32)
        val rows = listOf(step("invite", 100UL), step("cancel", 110UL))
        val folded = fold(rows + step("invite", 120UL, id = second) + step("reject", 125UL, id = second, mine = true))
        assertEquals(listOf("call_missed", "call_reject"), folded.map { it.kind })
        assertEquals(messageListKey(rows[0]), messageListKey(folded[0]))
        assertEquals(1, unreadCount(CONV, folded, emptyMap()))
    }

    @Test
    fun twoCallsAtOnceHaveOneLine() {
        val ours = step("invite", 100UL, mine = true)
        val theirs = ours.copy(emoji = "b".repeat(32), text = "b".repeat(32))
        val steps = listOf(theirs, step("answer", 101UL, id = theirs.emoji, mine = true), step("end", 111UL, id = theirs.emoji))
        val rows = mergeDisplayRows(listOf(ours), steps)
        assertEquals("Call, 10 sec", bubbleText(fold(rows).single()))
        val shown = mutableListOf(ours)
        applyIncoming(shown, steps)
        assertEquals(rows, shown)
    }

    @Test
    fun anExpiredCallIsOneRow() {
        val rows = listOf("invite", "answer", "end").mapIndexed { i, s ->
            step(s, 100UL + i.toULong()).copy(kind = "expired", hidden = true, text = "")
        }
        assertEquals(listOf("Expired"), fold(rows).map(::bubbleText))
        // An expired message is not a call.
        val message = text(1UL).copy(kind = "expired", hidden = true, text = "")
        assertEquals(3, fold(listOf(message, message.copy(convSeq = 2UL)) + rows).size)
    }

    @Test
    fun muteSendsSilenceAndTheVoiceHasALevel() {
        val recorded = byteArrayOf(0x10, 0x01, 0x20, 0x02)
        assertContentEquals(recorded, micSound(recorded, muted = false))
        assertContentEquals(ByteArray(4), micSound(recorded, muted = true))
        assertContentEquals(shortArrayOf(0x110, 0x220), pcmSamples(recorded))
        assertEquals(0f, voiceLevel(byteArrayOf()))
        assertEquals(0f, voiceLevel(ByteArray(1920)))
        assertTrue(voiceLevel(loud(3_000)) in 0.4f..0.6f)
        assertEquals(1f, voiceLevel(loud(30_000)))
        val sound = CallSound()
        sound.heard(loud(30_000), now = 1_000_000_000L)
        sound.heard(byteArrayOf(), now = 1_100_000_000L)
        assertEquals(1f, sound.voice.value)
        sound.heard(byteArrayOf(), now = 1_300_000_000L)
        assertEquals(0f, sound.voice.value)
    }

    @Test
    fun theRingtoneIsALoopWithoutClicks() {
        val sound = Ringtone.round()
        val samples = pcmSamples(sound)
        assertEquals(0, sound.size % 4)
        assertTrue(samples.max() in 7_000..9_100)
        // It starts from silence and fades back to it.
        assertTrue(samples.take(3).all { it in -400..400 } && samples.takeLast(500).all { it in -60..60 })
    }

    @Test
    fun theMessageSoundIsShortAndWithoutClicks() {
        val samples = pcmSamples(MessageSound.sound())
        assertTrue(samples.size < 2 * 44_100)
        assertTrue(samples.max() in 5_000..7_100)
        assertTrue(samples.take(3).all { it in -400..400 } && samples.takeLast(500).all { it in -60..60 })
    }

    private fun loud(level: Int) = ByteArray(1920) { i -> (if (i % 2 == 0) level else level shr 8).toByte() }

    private fun fold(rows: List<DisplayRow>) = foldCalls(rows, current = null, now = 100_000UL)

    private fun line(vararg steps: DisplayRow) = bubbleText(fold(steps.toList()).single())

    private fun text(seq: ULong) = row(seq, "", "", 1UL, false)

    private fun step(name: String, at: ULong, mine: Boolean = false, id: String = CALL) = row(at, "call_$name", id, at, mine)

    private fun row(seq: ULong, kind: String, id: String, at: ULong, mine: Boolean) = DisplayRow(
        convId = CONV,
        convSeq = seq,
        text = id.ifEmpty { "hello" },
        sentAt = at,
        fileName = "",
        fileMime = "",
        fileBytes = byteArrayOf(),
        fetchToken = "",
        kind = kind,
        emoji = id,
        target = 0UL,
        hidden = false,
        displayedAt = at,
        outgoing = mine,
        senderId = "",
        senderName = "",
        replyTo = 0UL,
    )

    private companion object {
        const val CONV = "c"
        val CALL = "a".repeat(32)
    }
}
