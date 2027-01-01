package org.nemo

import androidx.compose.ui.ImageComposeScene
import androidx.compose.ui.InternalComposeUiApi
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.PointerEventType
import kotlin.test.Test
import kotlin.test.assertEquals

class CallButtonsTest {
    @Test
    fun aPhoneChoosesBetweenEarpieceAndSpeaker() {
        assertEquals(listOf("speaker", "", "muted", "hung up"), pressAll("live", hasEarpiece = true))
        // Also while the other side has not answered yet.
        assertEquals(listOf("speaker", "", "muted", "hung up"), pressAll("calling", hasEarpiece = true))
    }

    @Test
    fun aComputerHasNoEarpiece() {
        // The first one opens the list of devices, over the others.
        assertEquals(listOf("", "muted", "hung up"), pressAll("live", hasEarpiece = false, from = 1))
    }

    /** What each button of the row does, from left to right. The camera needs another side that has one, too. */
    @OptIn(InternalComposeUiApi::class)
    private fun pressAll(phase: String, hasEarpiece: Boolean, from: Int = 0): List<String> {
        val sound = CallSound()
        val done = mutableListOf<String>()
        val call = CallScreen("id", "Alice", phase, null, false, false, sound, {}, { done += "hung up" }, hasEarpiece)
        val scene = ImageComposeScene(WIDTH, HEIGHT) { NemoTheme(NemoThemeMode.Light, onModeChange = {}) { CallPage(call) } }
        try {
            // The buttons fly in first, one after the other.
            val start = System.nanoTime()
            while (System.nanoTime() - start < 1_500_000_000L) {
                scene.render(System.nanoTime())
                Thread.sleep(8)
            }
            return listOf(-138f, -46f, 46f, 138f).drop(from).map { x ->
                val at = Offset(WIDTH / 2 + x, HEIGHT - 24f - 24f - 60f)
                scene.sendPointerEvent(PointerEventType.Press, at)
                scene.sendPointerEvent(PointerEventType.Release, at)
                scene.render(System.nanoTime())
                if (sound.output.wanted.value == LOUDSPEAKER) done += "speaker"
                if (sound.muted.value) done += "muted"
                sound.reset()
                done.joinToString().also { done.clear() }
            }
        } finally {
            scene.close()
        }
    }

    private companion object {
        const val WIDTH = 412
        const val HEIGHT = 840
    }
}
