package org.nemo

import uniffi.nemo.DisplayRow
import java.io.File
import java.net.InetAddress
import java.net.ServerSocket
import java.util.concurrent.CyclicBarrier
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import kotlin.io.path.createTempDirectory
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class BackgroundTest {
    private val dir = createTempDirectory("nemo-running").toFile()

    @Test
    fun aSecondStartOnlyWakesTheFirst() {
        val running = File(dir, "nemo/running")
        val woken = LinkedBlockingQueue<Unit>()
        assertFalse(wakeRunning(running))
        listenForStarts(running) { woken.add(Unit) }.use {
            assertTrue(wakeRunning(running))
            assertEquals(Unit, woken.poll(5, TimeUnit.SECONDS))
            assertTrue(wakeRunning(running))
            assertEquals(Unit, woken.poll(5, TimeUnit.SECONDS))
        }
        // The file is still there, and nobody listens any more.
        assertFalse(wakeRunning(running))
        assertNull(woken.poll())
    }

    /** On Linux a door that closes may still let someone in. */
    @Test
    fun nobodyAnswersAfterNemoHasQuit() {
        val running = File(dir, "running")
        repeat(200) {
            listenForStarts(running) {}.close()
            assertFalse(wakeRunning(running), "round $it")
        }
    }

    /** As with two clicks on the icon. */
    @Test
    fun twoStartsAtTheSameMomentAreOneNemo() {
        repeat(20) { round ->
            val shared = File(dir, "start-$round")
            val woken = LinkedBlockingQueue<Unit>()
            val together = CyclicBarrier(3)
            val started = LinkedBlockingQueue<Boolean>()
            repeat(3) {
                thread {
                    together.await()
                    started.add(claimStart(shared) { woken.add(Unit) })
                }
            }
            val answers = List(3) { started.poll(10, TimeUnit.SECONDS) }
            assertEquals(1, answers.count { it == true }, "round $round: $answers")
            repeat(2) { assertEquals(Unit, woken.poll(5, TimeUnit.SECONDS), "round $round") }
        }
    }

    @Test
    fun anotherProgramOnTheSamePortIsNotNemo() {
        val running = File(dir, "running")
        ServerSocket(0, 0, InetAddress.getLoopbackAddress()).use { other ->
            running.writeText(other.localPort.toString())
            assertFalse(wakeRunning(running))
        }
    }

    @Test
    fun eachChatHasOneNoticeUntilSomeoneLooks() {
        val old = listOf(row("ann", 1UL))
        val notices = Notices(old)
        assertFalse(notices.messages(old, inFront = false))
        assertEquals(emptyList(), notices.cards)

        val two = old + row("ann", 2UL) + row("bob", 1UL)
        assertTrue(notices.messages(two, inFront = false), "it makes a sound")
        val three = two + row("ann", 3UL)
        notices.messages(three, inFront = false)
        assertEquals(listOf("bob" to "New message", "ann" to "2 new messages"), notices.cards.map { it.chat to it.text })

        notices.putCardsAway()
        assertEquals(3, notices.waiting.sumOf { it.count })
        notices.clear()
        assertEquals(emptyList(), notices.waiting)
    }

    @Test
    fun nothingIsShownToSomeoneWhoLooks() {
        val notices = Notices(emptyList())
        val rows = listOf(row("ann", 1UL))
        assertFalse(notices.messages(rows, inFront = true))
        assertFalse(notices.messages(rows, inFront = false))
        assertEquals(emptyList(), notices.cards)
    }

    @Test
    fun aMissedCallIsNamedOnceItIsOver() {
        val old = listOf(row("max", 1UL, "call_invite", call = "c0"), row("max", 2UL, "call_cancel", call = "c0"))
        val notices = Notices(old)
        val rings = old + row("ann", 1UL, "call_invite", call = "c1")
        notices.messages(rings, inFront = false)
        notices.calls(rings, current = "c1", inFront = false)
        assertEquals(emptyList(), notices.cards)

        val over = rings + row("ann", 2UL, "call_cancel", call = "c1")
        notices.messages(over, inFront = false)
        repeat(2) { notices.calls(over, current = null, inFront = false) }
        assertEquals(listOf("ann" to "Missed call"), notices.cards.map { it.chat to it.text })
        assertEquals(1, notices.waiting.single().count)
    }

    @Test
    fun aDeclinedCallAndAReactionAreNoNews() {
        val notices = Notices(emptyList())
        val declined = row("ann", 1UL, "call_reject", call = "c1").copy(outgoing = true)
        val rows = listOf(row("ann", 1UL, "call_invite", call = "c1"), declined, row("bob", 1UL, "reaction"))
        notices.messages(rows, inFront = false)
        notices.calls(rows, current = null, inFront = false)
        assertEquals(emptyList(), notices.waiting)
    }

    @Test
    fun onlyAFewCardsAtOnce() {
        val notices = Notices(emptyList())
        notices.messages((1..5).map { row("chat$it", 1UL) }, inFront = false)
        assertEquals(listOf("chat3", "chat4", "chat5"), notices.cards.map { it.chat })
        assertEquals(5, notices.waiting.size)
    }

    private fun row(chat: String, convSeq: ULong, kind: String = "", call: String = "") = DisplayRow(
        convId = chat,
        convSeq = convSeq,
        text = "hello",
        sentAt = 1UL,
        fileName = "",
        fileMime = "",
        fileBytes = byteArrayOf(),
        fetchToken = "",
        kind = kind,
        emoji = call,
        target = 0UL,
        hidden = false,
        displayedAt = 1UL,
        outgoing = false,
        senderId = "",
        senderName = "",
        replyTo = 0UL,
    )
}
