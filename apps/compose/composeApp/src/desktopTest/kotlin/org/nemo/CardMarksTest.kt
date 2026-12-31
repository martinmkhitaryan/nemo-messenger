package org.nemo

import androidx.compose.runtime.mutableStateSetOf
import androidx.compose.runtime.snapshots.Snapshot
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import uniffi.nemo.DisplayRow
import java.nio.file.Files
import kotlin.concurrent.thread
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

class CardMarksTest {
    @Test
    fun marksOfAnEarlierRunAreKept() = runBlocking {
        val dir = Files.createTempDirectory("nemo-marks").toFile()
        saveCardMarks(dir, setOf("old invite"), setOf("old request"))
        val accepted = mutableStateSetOf<String>()
        val admitted = mutableStateSetOf<String>()
        val keeping = launch(start = CoroutineStart.UNDISPATCHED) { keepCardMarks(dir, accepted, admitted) }
        withTimeout(5_000) { while (admitted.isEmpty()) delay(5) }
        assertEquals(setOf("old invite") to setOf("old request"), loadCardMarks(dir))

        admitted.add("new request")
        Snapshot.sendApplyNotifications()
        val all = setOf("old invite") to setOf("old request", "new request")
        withTimeout(5_000) { while (loadCardMarks(dir) != all) delay(5) }
        keeping.cancel()
        dir.deleteRecursively()
        Unit
    }

    @Test
    fun marksCanBeReadWhileTheyAreSaved() {
        val dir = Files.createTempDirectory("nemo-marks").toFile()
        val marks = setOf("invite") to setOf("request")
        saveCardMarks(dir, marks.first, marks.second)
        val saving = thread { repeat(2_000) { saveCardMarks(dir, marks.first, marks.second) } }
        while (saving.isAlive) assertEquals(marks, loadCardMarks(dir))
        assertEquals(listOf(CARD_MARKS_FILE), dir.list()?.toList())
        dir.deleteRecursively()
    }

    @Test
    fun aCardSaysHowFarItIs() {
        val group = "ab".repeat(32)
        val invite = row("nemo-g:1:a200015820${group}ff")
        val request = row("nemo-j:1:a2005820${group}ff")
        val key = setOf(messageListKey(invite))
        assertNull(cardStatus(invite, emptySet(), emptySet(), emptySet()), "still to accept")
        assertEquals("Request sent", cardStatus(invite, setOf("cd".repeat(32)), key, emptySet()))
        assertEquals("Joined ✓", cardStatus(invite, setOf(group), key, emptySet()))
        // The person who lets others in is in the group, which says nothing about the request.
        assertNull(cardStatus(request, setOf(group), emptySet(), emptySet()))
        assertEquals("Admitted ✓", cardStatus(request, setOf(group), emptySet(), key))
        assertNull(cardStatus(row("hello"), setOf(group), key, key))
    }

    private fun row(text: String) = DisplayRow(
        convId = "ef".repeat(32),
        convSeq = 1UL,
        text = text,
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
        outgoing = false,
        senderId = "",
        senderName = "",
        replyTo = 0UL,
    )
}
