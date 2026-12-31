package org.nemo

import com.google.zxing.common.BitMatrix
import kotlin.math.cos
import kotlin.math.floor
import kotlin.math.sin
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

class QrRoundtripTest {
    @Test
    fun contactQrGivesBackTheLink() {
        // The largest card is 400 bytes, plus the delivery token.
        val link = "nemo:1:" + "aZ09-_".repeat(89) + "#" + "0f".repeat(32)
        val (pixels, w, h) = qrMatrixToArgb(encodeContactQr(link), modulePx = 3)
        assertEquals(link, decodeQrArgb(pixels, w, h))
    }

    @Test
    fun aCodeIsReadFromACameraPicture() {
        val link = "nemo:1:" + "aZ09-_".repeat(80) + "#" + "0f".repeat(32)
        val code = encodeContactQr(link)
        for (degrees in listOf(0, 12, 90, 200)) {
            assertEquals(link, decodeQrLuma(photo(code, degrees), STRIDE, WIDTH, HEIGHT), "turned by $degrees degrees")
        }
        assertNull(decodeQrLuma(ByteArray(STRIDE * HEIGHT) { 90 }, STRIDE, WIDTH, HEIGHT))
        assertNull(decodeQrLuma(ByteArray(10), STRIDE, WIDTH, HEIGHT))
    }

    /** Gray and dim, with the code turned around the middle and rows that are longer than the picture. */
    private fun photo(code: BitMatrix, degrees: Int): ByteArray {
        val turn = Math.toRadians(degrees.toDouble())
        val dot = 620.0 / code.width
        val luma = ByteArray(STRIDE * HEIGHT)
        for (y in 0 until HEIGHT) {
            for (x in 0 until WIDTH) {
                val dx = x - WIDTH / 2.0
                val dy = y - HEIGHT / 2.0
                val u = floor((dx * cos(turn) + dy * sin(turn)) / dot + code.width / 2.0).toInt()
                val v = floor((dy * cos(turn) - dx * sin(turn)) / dot + code.height / 2.0).toInt()
                val light = when {
                    u !in 0 until code.width || v !in 0 until code.height -> 95
                    code[u, v] -> 45
                    else -> 150
                }
                luma[y * STRIDE + x] = (light - x / 100).toByte()
            }
        }
        return luma
    }

    @Test
    fun emptyOrShortBufferIsNotACode() {
        assertNull(decodeQrArgb(intArrayOf(), 0, 0))
        assertNull(decodeQrArgb(IntArray(4) { 0xFFFFFFFF.toInt() }, 2, 2))
    }

    private companion object {
        const val WIDTH = 1_920
        const val HEIGHT = 1_080
        const val STRIDE = 1_984
    }
}
