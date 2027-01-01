package org.nemo

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioDeviceInfo
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.AudioTrack
import android.media.MediaRecorder
import android.media.audiofx.AcousticEchoCanceler
import android.media.audiofx.AutomaticGainControl
import android.media.audiofx.NoiseSuppressor
import android.os.Process
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import org.webrtc.audio.JavaAudioDeviceModule
import uniffi.nemo.NemoClient
import java.util.concurrent.atomic.AtomicBoolean

internal object CallAudio {
    private const val SAMPLE_RATE = 48_000

    /** Each call has its own. The threads of the last one may still be ending when the next one starts. */
    private var current: AtomicBoolean? = null

    @Volatile private var record: AudioRecord? = null

    @Volatile private var captureThread: Thread? = null

    @Volatile private var playThread: Thread? = null

    @Volatile private var effects: List<AutoCloseable> = emptyList()

    @Volatile private var savedMode: Int = AudioManager.MODE_NORMAL

    @Volatile private var routing: Job? = null

    @Synchronized
    fun start(context: Context, client: NemoClient, sound: CallSound) {
        if (current != null) return
        val running = AtomicBoolean(true)
        current = running
        val app = context.applicationContext
        val audio = app.getSystemService(Context.AUDIO_SERVICE) as AudioManager
        savedMode = audio.mode
        audio.mode = AudioManager.MODE_IN_COMMUNICATION
        routing = CoroutineScope(Dispatchers.Default).launch { sound.speaker.collect { audio.playOnSpeaker(it) } }
        val minRec = AudioRecord.getMinBufferSize(
            SAMPLE_RATE,
            AudioFormat.CHANNEL_IN_MONO,
            AudioFormat.ENCODING_PCM_16BIT,
        ).coerceAtLeast(SAMPLE_RATE / 25 * 2)
        val rec = AudioRecord.Builder()
            .setAudioSource(MediaRecorder.AudioSource.VOICE_COMMUNICATION)
            .setAudioFormat(
                AudioFormat.Builder()
                    .setSampleRate(SAMPLE_RATE)
                    .setChannelMask(AudioFormat.CHANNEL_IN_MONO)
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .build(),
            )
            .setBufferSizeInBytes(minRec)
            .build()
        val fx = mutableListOf<AutoCloseable>()
        val session = rec.audioSessionId
        if (JavaAudioDeviceModule.isBuiltInAcousticEchoCancelerSupported() &&
            AcousticEchoCanceler.isAvailable()
        ) {
            AcousticEchoCanceler.create(session)?.let {
                it.enabled = true
                fx += AutoCloseable { it.release() }
            }
        }
        if (JavaAudioDeviceModule.isBuiltInNoiseSuppressorSupported() &&
            NoiseSuppressor.isAvailable()
        ) {
            NoiseSuppressor.create(session)?.let {
                it.enabled = true
                fx += AutoCloseable { it.release() }
            }
        }
        if (AutomaticGainControl.isAvailable()) {
            AutomaticGainControl.create(session)?.let {
                it.enabled = true
                fx += AutoCloseable { it.release() }
            }
        }
        effects = fx
        rec.startRecording()
        record = rec
        captureThread = Thread {
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
            val buf = ByteArray(960 * 2)
            while (running.get()) {
                val n = rec.read(buf, 0, buf.size)
                if (n <= 0) continue
                val pcm = micSound(buf.copyOf(n), sound.muted.value)
                try {
                    client.pushCapturePcm(pcm, SAMPLE_RATE.toUInt(), 1u)
                } catch (_: Throwable) {
                    break
                }
            }
        }.also {
            it.name = "nemo-capture"
            it.start()
        }
        val minPlay = AudioTrack.getMinBufferSize(
            SAMPLE_RATE,
            AudioFormat.CHANNEL_OUT_MONO,
            AudioFormat.ENCODING_PCM_16BIT,
        ).coerceAtLeast(SAMPLE_RATE / 25 * 2)
        val track = AudioTrack.Builder()
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION)
                    .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                    .build(),
            )
            .setAudioFormat(
                AudioFormat.Builder()
                    .setSampleRate(SAMPLE_RATE)
                    .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .build(),
            )
            .setBufferSizeInBytes(minPlay)
            .setTransferMode(AudioTrack.MODE_STREAM)
            .build()
        track.play()
        playThread = Thread {
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
            while (running.get()) {
                val pcm = try {
                    client.pullPlaybackPcm(960u)
                } catch (_: Throwable) {
                    break
                }
                sound.heard(pcm)
                if (pcm.isEmpty()) {
                    try {
                        Thread.sleep(5)
                    } catch (_: InterruptedException) {
                        break
                    }
                    continue
                }
                track.write(pcm, 0, pcm.size)
            }
            runCatching {
                track.stop()
                track.release()
            }
        }.also {
            it.name = "nemo-playback"
            it.start()
        }
    }

    @Synchronized
    fun stop() {
        val running = current ?: return
        running.set(false)
        current = null
        captureThread?.interrupt()
        playThread?.interrupt()
        captureThread = null
        playThread = null
        runCatching {
            record?.stop()
            record?.release()
        }
        record = null
        effects.forEach { runCatching { it.close() } }
        effects = emptyList()
        routing?.cancel()
        routing = null
        appContext?.let { ctx ->
            val audio = ctx.getSystemService(Context.AUDIO_SERVICE) as AudioManager
            audio.clearCommunicationDevice()
            audio.mode = savedMode
        }
    }
}

/** Off means what the phone picks by itself: a headset that is connected, or the earpiece. */
private fun AudioManager.playOnSpeaker(on: Boolean) {
    val speaker = availableCommunicationDevices.firstOrNull { it.type == AudioDeviceInfo.TYPE_BUILTIN_SPEAKER }
    if (on && speaker != null) setCommunicationDevice(speaker) else clearCommunicationDevice()
}
