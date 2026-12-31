package org.nemo

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

class MessageMotionTest {
    @Test
    fun newMessagesComeIn() {
        assertEquals(setOf("c"), cameIn(setOf("a", "b"), setOf("a", "b", "c")))
        assertEquals(setOf("c", "d"), cameIn(setOf("a", "b"), setOf("a", "b", "c", "d")))
    }

    @Test
    fun aDeletedMessageOnlyClosesTheGap() {
        assertEquals(emptySet(), cameIn(setOf("a", "b", "c"), setOf("a", "c")))
    }

    @Test
    fun anOpenedOrChangedChatDoesNotMove() {
        assertNull(cameIn(emptySet(), setOf("a", "b")))
        assertNull(cameIn(setOf("a", "b"), setOf("a", "b")))
        assertNull(cameIn(setOf("a", "local:1"), setOf("a", "b")))
        assertNull(cameIn(setOf("a", "b"), setOf("b", "c", "d")))
    }

    @Test
    fun aMessageStartsBelowThoseThatAreStillOnTheirWay() {
        val underway = Underway()
        assertEquals(0f, underway.before(1))
        underway.add("a", 1) { 40f }
        underway.add("b", 1) { 25f }
        underway.add("c", 2) { 90f }
        // Those that came with it do not count.
        assertEquals(0f, underway.before(1))
        assertEquals(40f, underway.before(2))
        underway.remove("a")
        assertEquals(25f, underway.before(2))
    }
}
