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
            sound.output.wanted.value = LOUDSPEAKER
            until { audio.communicationDevice?.type == AudioDeviceInfo.TYPE_BUILTIN_SPEAKER }
        } finally {
            instrumentation.runOnMainSync { route.stop() }
            record.release()
            audio.mode = mode
        }
        assertTrue(sound.output.devices.value.isEmpty())
    }

    private fun until(isSo: () -> Boolean) {
        val end = System.currentTimeMillis() + 10_000
        while (!isSo()) {
            check(System.currentTimeMillis() < end) { "not in time" }
            Thread.sleep(50)
        }
    }
}
