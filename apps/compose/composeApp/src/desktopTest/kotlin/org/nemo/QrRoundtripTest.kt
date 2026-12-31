package org.nemo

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
    fun emptyOrShortBufferIsNotACode() {
        assertNull(decodeQrArgb(intArrayOf(), 0, 0))
        assertNull(decodeQrArgb(IntArray(4) { 0xFFFFFFFF.toInt() }, 2, 2))
    }
}
