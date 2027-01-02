package org.nemo

import android.Manifest
import android.annotation.SuppressLint
import android.media.AudioDeviceInfo
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.MediaRecorder
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Test
import org.junit.runner.RunWith
import kotlin.test.assertEquals
import kotlin.test.assertTrue

@RunWith(AndroidJUnit4::class)
class CallRouteTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val ctx = instrumentation.targetContext

    /** An emulator has no headset. What it has must be listed, and used when it is picked. */
    @SuppressLint("MissingPermission")
    @Test
    fun theLoudspeakerCanBePicked() {
        instrumentation.uiAutomation.grantRuntimePermission(ctx.packageName, Manifest.permission.RECORD_AUDIO)
        val audio = ctx.getSystemService(AudioManager::class.java)
        val size = AudioRecord.getMinBufferSize(48_000, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
        val record = AudioRecord(
            MediaRecorder.AudioSource.VOICE_COMMUNICATION,
            48_000,
            AudioFormat.CHANNEL_IN_MONO,
            AudioFormat.ENCODING_PCM_16BIT,
            size,
        )
        val sound = CallSound()
        val route = CallRoute(ctx, sound, record)
        val mode = audio.mode
        audio.mode = AudioManager.MODE_IN_COMMUNICATION
        instrumentation.runOnMainSync { route.start() }
        try {
            until { sound.output.devices.value.any { it.id == LOUDSPEAKER } }
            assertEquals("Phone", sound.microphone.usedNow?.name)
            // The thread that draws has no part in it: here it does nothing but wait.
            var moved = false
            instrumentation.runOnMainSync {
                sound.output.wanted.value = LOUDSPEAKER
                moved = soon { audio.communicationDevice?.type == AudioDeviceInfo.TYPE_BUILTIN_SPEAKER }
            }
            assertTrue(moved, "The call is not on the speaker.")
        } finally {
            instrumentation.runOnMainSync { route.stop() }
            record.release()
            audio.mode = mode
        }
        until { sound.output.devices.value.isEmpty() }
    }

    private fun until(isSo: () -> Boolean) = assertTrue(soon(isSo), "not in time")

    private fun soon(isSo: () -> Boolean): Boolean {
        val end = System.currentTimeMillis() + 10_000
        while (!isSo()) {
            if (System.currentTimeMillis() > end) return false
            Thread.sleep(50)
        }
        return true
    }
}
