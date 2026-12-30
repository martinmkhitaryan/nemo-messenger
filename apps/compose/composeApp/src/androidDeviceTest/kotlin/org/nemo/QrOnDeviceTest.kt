package org.nemo

import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Test
import org.junit.runner.RunWith
import kotlin.test.assertEquals
import kotlin.test.assertNull

@RunWith(AndroidJUnit4::class)
class QrOnDeviceTest {
    @Test
    fun contactQrRoundtrip() {
        val link = "nemo:1:" + "aZ09-_".repeat(60) + "#" + "0f".repeat(32)
        val (pixels, w, h) = qrMatrixToArgb(encodeContactQr(link))
        assertEquals(link, decodeQrArgb(pixels, w, h))
        assertNull(decodeQrArgb(intArrayOf(), 0, 0))
    }
}
