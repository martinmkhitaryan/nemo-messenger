package org.nemo

import uniffi.nemo.NemoClient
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
    private const val FRAME_BYTES = 960 * 2
    private const val POLL_MILLIS = 5L
    private const val MAX_EARLY = 40

    /** The Mac plays without a gap from this little. Java's own choice is half a second, all of it delay. */
    private val playBufferMillis = if (System.getProperty("os.name").startsWith("Mac")) 60 else 100
    private val open = mutableMapOf<NemoClient, AtomicBoolean>()

    @Synchronized
    fun start(client: NemoClient, sound: CallSound) {
        if (client in open) return
        val format = AudioFormat(SAMPLE_RATE.toFloat(), 16, 1, true, false)
        val rec = tryOpen<TargetDataLine>(format) { open(format) }
        val play = tryOpen<SourceDataLine>(format) { open(format, SAMPLE_RATE / 1000 * playBufferMillis * 2) }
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
        eachFrame(line, running) { frame ->
            val pcm = micSound(frame, sound.muted.value)
            runCatching { client.pushCapturePcm(pcm, SAMPLE_RATE.toUInt(), 1u) }.isSuccess
        }
        close(line)
    }

    /**
     * Every 20 ms of sound as soon as it is recorded, until [use] says no.
     *
     * Java's own read sleeps for a quarter of its buffer, 125 ms, when it is called too early. The sound then
     * comes in lumps with pauses between them, so it is only called when a frame is there. A line that does not
     * say what it has is read anyway after a while.
     */
    internal fun eachFrame(line: TargetDataLine, running: AtomicBoolean, use: (ByteArray) -> Boolean) {
        val buf = ByteArray(FRAME_BYTES)
        var early = 0
        while (running.get()) {
            if (line.available() < buf.size && early < MAX_EARLY) {
                early++
                Thread.sleep(POLL_MILLIS)
                continue
            }
            early = 0
            val n = line.read(buf, 0, buf.size)
            if (n > 0 && !use(buf.copyOf(n))) break
        }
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
            line.write(pcm, 0, pcm.size)
        }
        close(line)
    }

    private fun close(line: DataLine) {
        runCatching {
            line.stop()
            line.close()
        }
    }

    private inline fun <reified T : DataLine> tryOpen(format: AudioFormat, open: T.() -> Unit): T? {
        return try {
            val info = DataLine.Info(T::class.java, format)
            if (!AudioSystem.isLineSupported(info)) return null
            @Suppress("UNCHECKED_CAST")
            (AudioSystem.getLine(info) as T).also(open)
        } catch (_: Throwable) {
            null
        }
    }
}
