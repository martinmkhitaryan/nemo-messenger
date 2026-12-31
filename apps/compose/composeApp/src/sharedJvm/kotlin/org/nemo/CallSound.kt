package org.nemo

import kotlinx.coroutines.flow.MutableStateFlow
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.sqrt

/** What the sound of a call and its screen tell each other. */
internal class CallSound {
    /** Our microphone sends silence. */
    val muted = MutableStateFlow(false)

    /** The other side comes from the loudspeaker of a phone, not from the earpiece. */
    val speaker = MutableStateFlow(false)

    /** How loud the other side is right now, from 0 to 1. */
    val voice = MutableStateFlow(0f)

    @Volatile private var heardAt = 0L

    /** [samples] is what just came from the other side. Without any for a moment, they are quiet. */
    fun heard(samples: List<Short>, now: Long = System.nanoTime()) {
        if (samples.isNotEmpty()) {
            heardAt = now
            voice.value = voiceLevel(samples)
        } else if (now - heardAt > QUIET_NANOS) {
            voice.value = 0f
        }
    }

    /** The next call starts with the microphone on, at the ear. */
    fun reset() {
        muted.value = false
        speaker.value = false
        voice.value = 0f
    }
}

private const val QUIET_NANOS = 200_000_000L

/** Speech at this level moves the call screen all the way. */
private const val LOUD = 6_000.0

/** What the microphone recorded, for the engine. Silence while [muted]: the call itself goes on. */
internal fun micSamples(data: ByteArray, muted: Boolean): ShortArray {
    val samples = ShortArray(data.size / 2)
    if (!muted) ByteBuffer.wrap(data).order(ByteOrder.LITTLE_ENDIAN).asShortBuffer().get(samples)
    return samples
}

internal fun voiceLevel(samples: List<Short>): Float {
    if (samples.isEmpty()) return 0f
    val power = samples.sumOf { it.toDouble() * it } / samples.size
    return (sqrt(power) / LOUD).toFloat().coerceIn(0f, 1f)
}
