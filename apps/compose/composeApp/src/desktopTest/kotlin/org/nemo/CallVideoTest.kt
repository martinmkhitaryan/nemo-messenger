package org.nemo

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.ui.ImageComposeScene
import androidx.compose.ui.InternalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.flow.MutableStateFlow
import org.jetbrains.skia.Bitmap
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class CallVideoTest {
    @Test
    fun aPictureFillsThePageUnlessThatCutsTooMuchAway() {
        // From a phone, on a phone: a little of both sides is left out.
        assertEquals(Rect(-100f, 0f, 500f, 800f), pictureIn(Size(400f, 800f), 480, 640))
        // From a computer, on a phone.
        assertEquals(Rect(0f, 250f, 400f, 550f), pictureIn(Size(400f, 800f), 640, 480))
        assertEquals(Rect(-250f, 0f, 550f, 600f), pictureIn(Size(300f, 600f), 640, 480, fill = true))
        // From a phone, on a computer.
        assertEquals(Rect(412.5f, 0f, 1_087.5f, 900f), pictureIn(Size(1_500f, 900f), 480, 640))
    }

    @Test
    fun aPhoneWithItsCameraOnIsNotAtTheEar() {
        val ear = SoundDevice(EARPIECE, "Phone", SoundPlace.Ear)
        val loud = SoundDevice(LOUDSPEAKER, "Loudspeaker", SoundPlace.Loud)
        val buds = SoundDevice("wireless Buds", "Buds", SoundPlace.Headset)
        val side = SoundSide().apply { update(listOf(ear, loud)) }
        side.loud.value = true
        assertEquals(loud, side.usedNow)
        side.wanted.value = EARPIECE
        assertEquals(ear, side.usedNow)
        side.update(listOf(ear, loud, buds))
        assertEquals(buds, side.usedNow)
    }

    /** The screen of a call whose cameras show one colour each. */
    @OptIn(InternalComposeUiApi::class)
    private class Shown(val width: Int, val height: Int, phase: String = "live", hasVideo: Boolean = true) : AutoCloseable {
        val theirs = MutableStateFlow<ImageBitmap?>(null)
        val ours = MutableStateFlow<ImageBitmap?>(null)
        val video = CallVideo { own -> if (own) ours else theirs }
        val stage = CallStage().also { it.width = width.dp }
        private val call = CallScreen("id", "Alice", phase, null, false, false, CallSound(), {}, {}, width < 700, video, hasVideo)
        private val scene = ImageComposeScene(width, height) {
            NemoTheme(NemoThemeMode.Light, onModeChange = {}) {
                Box(Modifier.fillMaxSize()) { CallLayer(call, stage, detailsOpen = false) }
            }
        }

        fun run(millis: Long = 1_200): Shown {
            val start = System.nanoTime()
            while (System.nanoTime() - start < millis * 1_000_000) {
                scene.render(System.nanoTime())
                Thread.sleep(8)
            }
            return this
        }

        fun press(x: Float, y: Float) {
            scene.sendPointerEvent(PointerEventType.Press, Offset(x, y))
            scene.sendPointerEvent(PointerEventType.Release, Offset(x, y))
            run(600)
        }

        fun color(x: Int, y: Int): Int = Bitmap.makeFromImage(scene.render(System.nanoTime())).use { it.getColor(x, y) }

        override fun close() = scene.close()
    }

    private fun one(color: Int, width: Int = 48, height: Int = 64): ImageBitmap {
        val pixel = listOf(color shr 16, color shr 8, color, 255).map { it.toByte() }
        return pictureOf(width, height, ByteArray(width * height * 4) { pixel[it % 4] })
    }

    @Test
    fun theOtherSideFillsThePageAndWeAreInACorner() = Shown(412, 840).use { phone ->
        phone.run()
        val page = phone.color(206, 420)
        phone.theirs.value = one(GREEN)
        phone.ours.value = one(BLUE)
        phone.run(300)
        assertEquals(GREEN, phone.color(206, 420))
        assertEquals(GREEN, phone.color(10, 420))
        // 24 from the edge, and 24 above the buttons.
        assertEquals(BLUE, phone.color(412 - 24 - 50, 840 - 48 - 90 - 24 - 60))
        // Their camera goes off: there is the page again, with us in the corner.
        phone.theirs.value = null
        phone.run(300)
        assertEquals(page, phone.color(10, 420))
        assertEquals(BLUE, phone.color(412 - 24 - 50, 840 - 48 - 90 - 24 - 60))
    }

    @Test
    fun theCameraButtonTurnsItOnAndOff() = Shown(412, 840).use { phone ->
        phone.run(1_500)
        assertFalse(phone.video.camera.value)
        phone.press(CAMERA_X, BUTTONS_Y)
        assertTrue(phone.video.camera.value)
        phone.press(CAMERA_X, BUTTONS_Y)
        assertFalse(phone.video.camera.value)
    }

    @Test
    fun theCameraButtonNeedsACallWithPictures() {
        for ((phase, hasVideo) in listOf("calling" to true, "live" to false)) {
            Shown(412, 840, phase, hasVideo).use { phone ->
                phone.run(1_500)
                phone.press(CAMERA_X, BUTTONS_Y)
                assertFalse(phone.video.camera.value, "$phase $hasVideo")
            }
        }
    }

    @Test
    fun thePictureOnACardCanCoverTheWindow() = Shown(1_100, 720).use { mac ->
        mac.theirs.value = one(GREEN, 64, 48)
        mac.run()
        // The card is in the corner, and the chats stay free.
        assertEquals(GREEN, mac.color(1_100 - 200, 150))
        assertTrue(mac.color(300, 400) != GREEN)
        mac.press(1_100f - 200f, 150f)
        assertTrue(mac.stage.large)
        assertEquals(GREEN, mac.color(300, 400))
        // The button in the corner puts it back.
        mac.press(12f + 22f, 12f + 22f)
        assertFalse(mac.stage.large)
        assertTrue(mac.color(300, 400) != GREEN)
        assertEquals(GREEN, mac.color(1_100 - 200, 150))
        // Without a picture there is nothing to make large.
        mac.press(1_100f - 200f, 150f)
        assertTrue(mac.stage.large)
        mac.theirs.value = null
        mac.run(600)
        assertFalse(mac.stage.large)
    }

    private companion object {
        const val GREEN = 0xFF2E9E4F.toInt()
        const val BLUE = 0xFF2F5D8A.toInt()
        const val CAMERA_X = 206f - 46f
        const val BUTTONS_Y = 840f - 24f - 24f - 60f
    }
}
