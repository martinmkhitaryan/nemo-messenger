package org.nemo

import uniffi.nemo.ContactPreview
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs

class AddPanelTest {
    private val bob = "nemo:1:aZ09-_#0f0f"

    private fun read(text: String?): NemoLink = readLink(text, ownFingerprint = "me") { uri ->
        when (uri) {
            bob -> ContactPreview("b0b", "bob")
            "nemo:1:mine" -> ContactPreview("1", "me")
            else -> throw IllegalArgumentException("not a card")
        }
    }

    @Test
    fun aPastedLinkSaysWhatItIs() {
        assertEquals(NemoLink.Person(bob, "b0b", "bob"), read(bob))
        assertEquals(NemoLink.Person(bob, "b0b", "bob"), read(" $bob\n"))
        assertEquals(NemoLink.Invite("nemo-g:1:abc"), read("nemo-g:1:abc"))
    }

    @Test
    fun aLinkIsFoundInAWholeMessage() {
        assertEquals(NemoLink.Person(bob, "b0b", "bob"), read("Hi, this is my Nemo:\n$bob\nSee you!"))
        assertEquals(NemoLink.Invite("nemo-g:1:abc"), read("Join us nemo-g:1:abc"))
        assertEquals(NemoLink.Request("nemo-j:1:xyz"), read("Let me in: nemo-j:1:xyz"))
    }

    @Test
    fun anythingElseIsExplained() {
        assertEquals("Copy a Nemo link first.", assertIs<NemoLink.Unusable>(read(null)).why)
        assertEquals("Copy a Nemo link first.", assertIs<NemoLink.Unusable>(read("  ")).why)
        assertEquals("That is not a Nemo link.", assertIs<NemoLink.Unusable>(read("https://example.org")).why)
        assertEquals("That is your own link.", assertIs<NemoLink.Unusable>(read("nemo:1:mine")).why)
    }

    @Test
    fun peopleAreListedByName() {
        val id = "ab".repeat(32)
        val contacts = mapOf("3" to "dora", "1" to "Ben", "2" to "Alice", id to "")
        assertEquals(listOf("ababab…", "Alice", "Ben", "dora"), byName(contacts).map { it.second })
    }
}
