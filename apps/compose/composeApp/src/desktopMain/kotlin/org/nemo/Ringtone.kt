package org.nemo

import uniffi.nemo.NemoClient
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.atomic.AtomicBoolean
import javax.sound.sampled.AudioFormat
import javax.sound.sampled.AudioSystem
import kotlin.concurrent.thread
import kotlin.math.PI
import kotlin.math.exp
import kotlin.math.sin

/** Rings while someone calls. */
internal object Ringtone {
    /** 20 ms: how soon it goes quiet. */
    private const val STEP = SAMPLE_RATE / 50
    private const val PEAK = 9_000
    private const val ROUND_MS = 3_000

    /** Two short phrases and a pause. */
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
        // Without a sound card the call still shows on screen.
        val line = runCatching { AudioSystem.getSourceDataLine(FORMAT).apply { open(FORMAT, STEP * 2 * 5) } }.getOrNull()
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
    internal fun round(): ByteArray = tune(NOTES, ROUND_MS, PEAK)
}

/** Two notes for a new message. */
internal object MessageSound {
    private val NOTES = listOf(0 to 987.8, 110 to 1_318.5)
    private const val LENGTH_MS = 1_200
    private const val PEAK = 7_000

    private val playing = AtomicBoolean()

    /** Several messages at once make one sound. */
    fun play() {
        if (!playing.compareAndSet(false, true)) return
        thread(name = "nemo-message-sound", isDaemon = true) {
            // Without a sound card the message still shows on screen.
            runCatching {
                AudioSystem.getSourceDataLine(FORMAT).use { line ->
                    line.open(FORMAT)
                    line.start()
                    val sound = sound()
                    line.write(sound, 0, sound.size)
                    line.drain()
                }
            }
            playing.set(false)
        }
    }

    internal fun sound(): ByteArray = tune(NOTES, LENGTH_MS, PEAK)
}

private const val SAMPLE_RATE = 44_100
private val FORMAT = AudioFormat(SAMPLE_RATE.toFloat(), 16, 1, true, false)

/** [notes] say when each one starts, and its pitch in hertz. 16 bit and mono. */
private fun tune(notes: List<Pair<Int, Double>>, millis: Int, peak: Int): ByteArray {
    val samples = DoubleArray(millis * SAMPLE_RATE / 1_000)
    for ((startMs, pitch) in notes) {
        val start = startMs * SAMPLE_RATE / 1_000
        for (i in start until samples.size) {
            val t = (i - start).toDouble() / SAMPLE_RATE
            // A soft start, or every note would click.
            val body = (1 - exp(-t * 400)) * exp(-t * 5)
            samples[i] += body * (sin(2 * PI * pitch * t) + 0.3 * exp(-t * 14) * sin(8 * PI * pitch * t))
        }
    }
    val scale = peak / samples.maxOf { kotlin.math.abs(it) }
    val out = ByteBuffer.allocate(samples.size * 2).order(ByteOrder.LITTLE_ENDIAN)
    samples.forEach { out.putShort((it * scale).toInt().toShort()) }
    return out.array()
}
