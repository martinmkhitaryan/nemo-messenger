package org.nemo

import uniffi.nemo.NemoClient
import java.nio.ByteBuffer
import java.nio.ByteOrder
import javax.sound.sampled.AudioFormat
import javax.sound.sampled.AudioSystem
import kotlin.concurrent.thread
import kotlin.math.PI
import kotlin.math.exp
import kotlin.math.sin

/** Rings while someone calls. */
internal object Ringtone {
    private const val SAMPLE_RATE = 44_100

    /** 20 ms: how soon it goes quiet. */
    private const val STEP = SAMPLE_RATE / 50
    private const val PEAK = 9_000
    private const val ROUND_MS = 3_000

    /** Two short phrases and a pause: when each note starts, and its pitch in hertz. */
    private val NOTES = listOf(0 to 659.3, 150 to 830.6, 300 to 987.8, 700 to 659.3, 850 to 830.6, 1_000 to 987.8, 1_150 to 1_318.5)

    private val lock = Any()

    /** Until when each account rings. In the two-pane window both can. */
    private val ringing = mutableMapOf<NemoClient, Long>()
    private var player: Thread? = null

    fun start(client: NemoClient, forMillis: Long): Unit = synchronized(lock) {
        ringing[client] = System.currentTimeMillis() + forMillis
        if (player == null) player = thread(name = "nemo-ringtone", isDaemon = true) { play() }
    }

    fun stop(client: NemoClient): Unit = synchronized(lock) { ringing.remove(client) }

    private fun goesOn(): Boolean = synchronized(lock) {
        val now = System.currentTimeMillis()
        ringing.values.removeIf { it <= now }
        if (ringing.isEmpty()) player = null
        ringing.isNotEmpty()
    }

    private fun play() {
        val format = AudioFormat(SAMPLE_RATE.toFloat(), 16, 1, true, false)
        // Without a sound card the call still shows on screen.
        val line = runCatching { AudioSystem.getSourceDataLine(format).apply { open(format, STEP * 2 * 5) } }.getOrNull()
        val sound = round()
        line?.start()
        var at = 0
        while (goesOn()) {
            if (line == null) Thread.sleep(20) else line.write(sound, at, STEP * 2)
            at = (at + STEP * 2) % sound.size
        }
        line?.run {
            flush()
            close()
        }
    }

    /** One round of the tune, 16 bit and mono. */
    internal fun round(): ByteArray {
        val samples = DoubleArray(ROUND_MS / 20 * STEP)
        for ((startMs, pitch) in NOTES) {
            val start = startMs * SAMPLE_RATE / 1_000
            for (i in start until samples.size) {
                val t = (i - start).toDouble() / SAMPLE_RATE
                // A soft start, or every note would click.
                val body = (1 - exp(-t * 400)) * exp(-t * 5)
                samples[i] += body * (sin(2 * PI * pitch * t) + 0.3 * exp(-t * 14) * sin(8 * PI * pitch * t))
            }
        }
        val scale = PEAK / samples.maxOf { kotlin.math.abs(it) }
        val out = ByteBuffer.allocate(samples.size * 2).order(ByteOrder.LITTLE_ENDIAN)
        samples.forEach { out.putShort((it * scale).toInt().toShort()) }
        return out.array()
    }
}
