package org.nemo

import androidx.compose.ui.ImageComposeScene
import androidx.compose.ui.InternalComposeUiApi
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.toComposeImageBitmap
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.input.pointer.PointerEventType
import kotlin.test.Test
import kotlin.test.assertEquals

class SoundSheetTest {
    private val sound = CallSound().apply {
        val ear = SoundDevice(EARPIECE, "Phone", SoundPlace.Ear)
        val buds = SoundDevice("wireless Buds", "Buds", SoundPlace.Headset)
        output.update(listOf(ear, buds, SoundDevice(LOUDSPEAKER, "Speaker", SoundPlace.Loud)))
        microphone.update(listOf(ear, buds.copy(onlyIfHeard = true)))
    }

    @OptIn(InternalComposeUiApi::class)
    private fun ImageComposeScene.press(x: Int, y: Int): String {
        val at = Offset(x.toFloat(), y.toFloat())
        sendPointerEvent(PointerEventType.Press, at)
        sendPointerEvent(PointerEventType.Release, at)
        render(System.nanoTime())
        return "${sound.output.usedNow?.name}, ${sound.microphone.usedNow?.name}"
    }

    @Test
    fun theButtonsChooseWhereTheCallIs() {
        val scene = ImageComposeScene(412, 840) { NemoTheme(NemoThemeMode.Light, onModeChange = {}) { SoundSheet(sound) {} } }
        try {
            val start = System.nanoTime()
            while (System.nanoTime() - start < 600_000_000L) {
                scene.render(System.nanoTime())
                Thread.sleep(8)
            }
            assertEquals("Phone, Phone", scene.press(FIRST, HEARD))
            // The earbuds are in the middle on both sides. Their microphone needs the sound, and the phone's does not.
            assertEquals("Buds, Buds", scene.press(SECOND, SPOKEN))
            assertEquals("Buds, Phone", scene.press(FIRST, SPOKEN))
            assertEquals("Speaker, Phone", scene.press(THIRD, HEARD))
            assertEquals("Buds, Buds", scene.press(SECOND, SPOKEN))
            assertEquals("Speaker, Phone", scene.press(THIRD, HEARD))
            // There is nothing under the speaker.
            assertEquals("Speaker, Phone", scene.press(THIRD, SPOKEN))
        } finally {
            scene.close()
        }
    }

    /** The color goes over to the other button, it does not jump. */
    @Test
    fun theButtonsChangeSmoothly() {
        val scene = ImageComposeScene(412, 840) { NemoTheme(NemoThemeMode.Light, onModeChange = {}) { SoundSheet(sound) {} } }
        var now = 0L
        fun color(millis: Int): Int {
            repeat(millis / 16) {
                now += 16_000_000
                scene.render(now)
            }
            // In the circle, above the picture in it.
            return scene.render(now).toComposeImageBitmap().toPixelMap()[THIRD, HEARD - 10].toArgb()
        }
        try {
            val before = color(800)
            // Without a finger, which leaves a color of its own.
            sound.output.wanted.value = LOUDSPEAKER
            val during = color(96)
            val after = color(800)
            assertEquals("Speaker", sound.output.usedNow?.name)
            assertEquals(3, setOf(before, during, after).size)
        } finally {
            scene.close()
        }
    }

    private companion object {
        const val FIRST = 82
        const val SECOND = 206
        const val THIRD = 330
        const val HEARD = 600
        const val SPOKEN = 752
    }
}
