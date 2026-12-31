package org.nemo

import uniffi.nemo.NemoClient
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.atomic.AtomicBoolean
import javax.sound.sampled.AudioFormat
import javax.sound.sampled.AudioSystem
import javax.sound.sampled.DataLine
import javax.sound.sampled.SourceDataLine
import javax.sound.sampled.TargetDataLine
import kotlin.concurrent.thread

/** The microphone and speaker of a call. The two-pane window has both sides of one, so each account has its own. */
internal object DesktopCallAudio {
    private const val SAMPLE_RATE = 48_000
    private val open = mutableMapOf<NemoClient, AtomicBoolean>()

    @Synchronized
    fun start(client: NemoClient, sound: CallSound) {
        if (client in open) return
        val format = AudioFormat(SAMPLE_RATE.toFloat(), 16, 1, true, false)
        val rec = tryOpen<TargetDataLine>(format)
        val play = tryOpen<SourceDataLine>(format)
        if (rec == null && play == null) return
        val running = AtomicBoolean(true)
        open[client] = running
        if (rec != null) thread(name = "nemo-capture", isDaemon = true) { capture(rec, client, sound, running) }
        if (play != null) thread(name = "nemo-playback", isDaemon = true) { play(play, client, sound, running) }
    }

    @Synchronized
    fun stop(client: NemoClient) {
        open.remove(client)?.set(false)
    }

    private fun capture(line: TargetDataLine, client: NemoClient, sound: CallSound, running: AtomicBoolean) {
        line.start()
        val buf = ByteArray(960 * 2)
        while (running.get()) {
            val n = line.read(buf, 0, buf.size)
            if (n <= 0) continue
            val shorts = micSamples(buf.copyOf(n), sound.muted.value)
            if (runCatching { client.pushCapturePcm(shorts.toList(), SAMPLE_RATE.toUInt(), 1u) }.isFailure) break
        }
        close(line)
    }

    private fun play(line: SourceDataLine, client: NemoClient, sound: CallSound, running: AtomicBoolean) {
        line.start()
        while (running.get()) {
            val pcm = runCatching { client.pullPlaybackPcm(960u) }.getOrNull() ?: break
            sound.heard(pcm)
            if (pcm.isEmpty()) {
                Thread.sleep(5)
                continue
            }
            val bytes = shortsToBytes(pcm.toShortArray())
            line.write(bytes, 0, bytes.size)
        }
        close(line)
    }

    private fun close(line: DataLine) {
        runCatching {
            line.stop()
            line.close()
        }
    }

    private inline fun <reified T : DataLine> tryOpen(format: AudioFormat): T? {
        return try {
            val info = DataLine.Info(T::class.java, format)
            if (!AudioSystem.isLineSupported(info)) return null
            @Suppress("UNCHECKED_CAST")
            (AudioSystem.getLine(info) as T).also { line ->
                when (line) {
                    is TargetDataLine -> line.open(format)
                    is SourceDataLine -> line.open(format)
                    else -> line.open()
                }
            }
        } catch (_: Throwable) {
            null
        }
    }

    private fun shortsToBytes(samples: ShortArray): ByteArray {
        val buf = ByteBuffer.allocate(samples.size * 2).order(ByteOrder.LITTLE_ENDIAN)
        buf.asShortBuffer().put(samples)
        return buf.array()
    }
}
