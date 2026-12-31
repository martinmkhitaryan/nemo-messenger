package org.nemo

import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import kotlin.test.Test
import kotlin.test.assertEquals

class ChatScreensTest {
    @Test
    fun callTimeReadsLikeAClock() {
        assertEquals("00:00", callClock(0))
        assertEquals("02:14", callClock(134))
        assertEquals("59:59", callClock(3_599))
        assertEquals("1:00:00", callClock(3_600))
        assertEquals("25:01:09", callClock(90_069))
    }

    @Test
    fun menuLinesUpWithTheMessage() {
        val message = IntRect(left = 600, top = 400, right = 900, bottom = 440)
        assertEquals(IntOffset(508, 100), place(mine = true, above = true, message))
        assertEquals(IntOffset(508, 440), place(mine = true, above = false, message))
        assertEquals(IntOffset(592, 100), place(mine = false, above = true, message))
    }

    @Test
    fun menuStaysInsideTheWindow() {
        assertEquals(IntOffset(0, 200), place(mine = true, above = true, IntRect(20, 500, 120, 540)))
        assertEquals(IntOffset(600, 200), place(mine = false, above = true, IntRect(900, 500, 990, 540)))
        assertEquals(IntOffset(508, 0), place(mine = true, above = true, IntRect(600, 100, 900, 140)))
        assertEquals(IntOffset(508, 500), place(mine = true, above = false, IntRect(600, 700, 900, 740)))
        // Taller than the window: its top must be reachable.
        assertEquals(0, place(mine = true, above = true, IntRect(600, 100, 900, 140), window = IntSize(1_000, 250)).y)
    }

    private fun place(mine: Boolean, above: Boolean, message: IntRect, window: IntSize = IntSize(1_000, 800)): IntOffset =
        NextToBubble(mine, above, edge = 8).calculatePosition(message, window, LayoutDirection.Ltr, IntSize(400, 300))

    @Test
    fun everyoneWhoReactedIsListedWithTheirEmoji() {
        val pills = listOf(
            ReactionPill("❤️", 2, mine = true, authors = listOf(ReactionAuthor("❤️", "You", true), ReactionAuthor("❤️", "Alice", false))),
            ReactionPill("👍", 1, mine = false, authors = listOf(ReactionAuthor("👍", "Carol", false))),
        )
        assertEquals(
            listOf(SheetPerson("You", "❤️"), SheetPerson("Alice", "❤️"), SheetPerson("Carol", "👍")),
            reactionPeople(pills),
        )
    }
}
