package org.nemo

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.ImageComposeScene
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.PointerEventType
import uniffi.nemo.CodeCameraInterface
import uniffi.nemo.CodePicture
import uniffi.nemo.ContactPreview
import uniffi.nemo.FfiException
import uniffi.nemo.VideoPicture
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

class ScanByComputerTest {
    /** Shows [code] in the middle of every picture. */
    private class PretendCamera(private val code: String?, private val problem: String? = null) : CodeCameraInterface {
        val stopped = CountDownLatch(1)

        override fun film() {
            if (problem != null) throw FfiException.Core(problem)
            stopped.await()
        }

        override fun stop() = stopped.countDown()

        override fun waitPicture(after: ULong, timeoutMs: UInt): CodePicture? {
            if (problem != null || stopped.await(10, TimeUnit.MILLISECONDS)) return null
            val light = ByteArray(WIDTH * HEIGHT) { (60 + it % WIDTH / 16).toByte() }
            if (code != null) {
                val (pixels, width, height) = qrMatrixToArgb(encodeContactQr(code), modulePx = 5)
                for (y in 0 until height) {
                    for (x in 0 until width) {
                        val dot = (pixels[y * width + x] and 0xff) * 3 / 4 + 20
                        light[((HEIGHT - height) / 2 + y) * WIDTH + (WIDTH - width) / 2 + x] = dot.toByte()
                    }
                }
            }
            val small = ByteArray(WIDTH / 2 * (HEIGHT / 2) * 4) { at ->
                if (at % 4 == 3) -1 else light[at / 4 / (WIDTH / 2) * 2 * WIDTH + at / 4 % (WIDTH / 2) * 2]
            }
            val picture = VideoPicture(after + 1u, (WIDTH / 2).toUInt(), (HEIGHT / 2).toUInt(), small)
            return CodePicture(picture, light, WIDTH.toUInt(), HEIGHT.toUInt())
        }
    }

    private val bob = "nemo:1:" + "aZ09-_".repeat(60) + "#" + "0f".repeat(32)
    private val done = mutableListOf<String>()
    private var now = 0L

    private fun ImageComposeScene.click(at: Offset) {
        for (type in listOf(PointerEventType.Move, PointerEventType.Press, PointerEventType.Release)) sendPointerEvent(type, at)
        rest()
    }

    /** The camera has threads of its own. */
    private fun ImageComposeScene.rest(frames: Int = 20) = repeat(frames) {
        now += 16_000_000L
        render(now)
        Thread.sleep(5)
    }

    /** The page after "Scan QR" was pressed. */
    private fun scan(camera: PretendCamera, name: String, then: ImageComposeScene.() -> Unit = {}) {
        val actions = NewChatActions(
            onBack = { done += "closed" },
            onRetryLink = {},
            onCopyLink = {},
            onRead = { text -> readLink(text, ownFingerprint = "me") { ContactPreview("b0b", "0123 4567") } },
            onUnusable = { done += it },
            onPerson = { _, _ -> },
            onInvite = { if (it.isNotEmpty()) done += "answer $it" },
            onLetIn = {},
            onJoin = {},
        )
        val state = AddState("nemo:1:me", shareFailed = false, emptyMap(), invite = "", busy = false)
        val scene = ImageComposeScene(400, 800) {
            NemoTheme(NemoThemeMode.Light, onModeChange = {}) {
                CompositionLocalProvider(LocalCodeCamera provides { camera }) { NewChatPanel(state, actions, beside = false) }
            }
        }
        try {
            scene.rest()
            scene.click(Offset(300f, 530f))
            scene.rest(60)
            System.getProperty("nemo.pictures")?.let { File(it, "$name.png").writeBytes(scene.render(now).encodeToData()!!.bytes) }
            scene.then()
        } finally {
            scene.close()
        }
        assertTrue(camera.stopped.await(5, TimeUnit.SECONDS), "the camera is still on")
    }

    @Test
    fun aCodeInViewOpensThePersonAndTurnsTheCameraOff() {
        val camera = PretendCamera(bob)
        scan(camera, "scan-person") { assertTrue(camera.stopped.await(0, TimeUnit.SECONDS), "it is not needed any more") }
        assertEquals(emptyList(), done)
    }

    @Test
    fun anInviteIsAnswered() {
        scan(PretendCamera("nemo-g:1:abc"), "scan-invite")
        assertEquals(listOf("answer nemo-g:1:abc"), done)
    }

    @Test
    fun otherCodesAreNotTaken() {
        val camera = PretendCamera("https://example.org")
        scan(camera, "scan-other") {
            assertEquals(1, camera.stopped.count, "it goes on")
            click(Offset(32f, 34f))
            rest(60)
            assertEquals(0, camera.stopped.count, "back is the end of it")
        }
        assertEquals(emptyList(), done)
    }

    @Test
    fun withoutACameraThereIsStillThePicture() {
        scan(PretendCamera(null, problem = "No camera was found."), "scan-none")
        assertEquals(emptyList(), done)
    }

    private companion object {
        const val WIDTH = 1_280
        const val HEIGHT = 720
    }
}
