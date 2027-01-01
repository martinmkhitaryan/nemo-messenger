package org.nemo

import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.ImageComposeScene
import androidx.compose.ui.InternalComposeUiApi
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.pointer.PointerEventType
import uniffi.nemo.ContactPreview
import java.awt.Canvas
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertTrue

class AddPanelTest {
    private val bob = "nemo:1:aZ09-_#0f0f"
    private val carol = "nemo:1:car0l#0f0f"

    private fun read(text: String?): NemoLink = readLink(text, ownFingerprint = "me") { uri ->
        when (uri) {
            bob -> ContactPreview("b0b", "bob")
            carol -> ContactPreview("ca", "carol")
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
    fun aScannerWaitsForANemoCode() {
        assertTrue(hasLink(bob))
        assertTrue(hasLink("nemo-g:1:abc"))
        assertFalse(hasLink("https://example.org"))
        assertFalse(hasLink("WIFI:S:nemo;P:secret;;"))
    }

    @Test
    fun anythingElseIsExplained() {
        assertEquals("Copy a Nemo link first.", assertIs<NemoLink.Unusable>(read(null)).why)
        assertEquals("Copy a Nemo link first.", assertIs<NemoLink.Unusable>(read("  ")).why)
        assertEquals("That is not a Nemo link.", assertIs<NemoLink.Unusable>(read("https://example.org")).why)
        assertEquals("That is your own link.", assertIs<NemoLink.Unusable>(read("nemo:1:mine")).why)
    }

    @Test
    fun aLinkAndANameAddAPerson() {
        assertEquals(listOf("add $bob Bob"), addByLink(emptyMap(), bob, "Bob", "\n"))
        // Out of a whole message, and nobody is added without a name.
        assertEquals(emptyList(), addByLink(emptyMap(), "my link: $bob", "\n"))
        assertEquals(emptyList(), addByLink(emptyMap(), "not a link", "\n"))
    }

    @Test
    fun aKnownPersonKeepsTheirName() {
        assertEquals(listOf("add $bob Bobby"), addByLink(mapOf("b0b" to "Bobby"), bob, "\n"))
    }

    @Test
    fun backFromAPersonTakesAnotherLink() {
        assertEquals(listOf("add $carol Carol"), addByLink(emptyMap(), bob, "Bob", BACK, carol, "Carol", "\n"))
    }

    @Test
    fun anInviteIsAnsweredAndAJoinRequestWaitsForAdmit() {
        assertEquals(listOf("answer nemo-g:1:"), addByLink(emptyMap(), "nemo-g:1:"))
        assertEquals(emptyList(), addByLink(emptyMap(), "nemo-j:1:xyz", "\n"))
    }

    /** What happened after "Add by link" was pressed and [steps] were typed into the field that has the focus. */
    private fun addByLink(contacts: Map<String, String>, vararg steps: String): List<String> {
        val done = mutableListOf<String>()
        val actions = NewChatActions(
            onBack = { done += "closed" },
            onRetryLink = {},
            onCopyLink = {},
            onRead = ::read,
            onUnusable = { done += it },
            onPerson = { uri, name -> done += "add $uri $name" },
            onInvite = { if (it.isNotEmpty()) done += "answer $it" },
            onLetIn = { done += "admit $it" },
            onJoin = {},
        )
        val state = AddState("", shareFailed = false, contacts, invite = "", busy = false)
        val scene = ImageComposeScene(400, 800) {
            NemoTheme(NemoThemeMode.Light, onModeChange = {}) { NewChatPanel(state, actions, beside = false) }
        }
        try {
            scene.settle()
            scene.click(Offset(100f, 530f))
            steps.forEach { if (it == BACK) scene.click(Offset(32f, 34f)) else scene.type(it) }
        } finally {
            scene.close()
        }
        return done
    }

    private fun ImageComposeScene.click(at: Offset) {
        for (type in listOf(PointerEventType.Move, PointerEventType.Press, PointerEventType.Release)) {
            sendPointerEvent(type, at)
            render(now)
        }
        settle()
    }

    private var now = 0L

    private fun ImageComposeScene.settle() = repeat(20) {
        now += 16_000_000L
        render(now)
    }

    @OptIn(InternalComposeUiApi::class, ExperimentalComposeUiApi::class)
    private fun ImageComposeScene.type(text: String) {
        text.forEach { char ->
            if (char == '\n') {
                sendKeyEvent(KeyEvent(Key.Enter, KeyEventType.KeyDown))
                sendKeyEvent(KeyEvent(Key.Enter, KeyEventType.KeyUp))
            } else {
                val event = java.awt.event.KeyEvent(Canvas(), java.awt.event.KeyEvent.KEY_TYPED, 0, 0, 0, char)
                sendKeyEvent(KeyEvent(Key.Unknown, KeyEventType.Unknown, codePoint = char.code, nativeEvent = event))
            }
            render(now)
        }
        settle()
    }

    @Test
    fun peopleArePickedByTheirRow() {
        var made: Pair<String, List<String>>? = null
        val scene = ImageComposeScene(400, 800) {
            NemoTheme(NemoThemeMode.Light, onModeChange = {}) {
                NewGroupPanel(mapOf("1" to "Ben", "2" to "Alice"), busy = false, onBack = {}) { name, people -> made = name to people }
            }
        }
        try {
            scene.settle()
            scene.type("Crew")
            val (alice, ben, create) = listOf(178f, 234f, 301f).map { Offset(200f, it) }
            listOf(alice, ben, alice, create).forEach { scene.click(it) }
        } finally {
            scene.close()
        }
        assertEquals("Crew" to listOf("1"), made)
    }

    @Test
    fun peopleAreListedByName() {
        val id = "ab".repeat(32)
        val contacts = mapOf("3" to "dora", "1" to "Ben", "2" to "Alice", id to "")
        assertEquals(listOf("ababab…", "Alice", "Ben", "dora"), byName(contacts).map { it.second })
    }

    private companion object {
        const val BACK = "back"
    }
}
