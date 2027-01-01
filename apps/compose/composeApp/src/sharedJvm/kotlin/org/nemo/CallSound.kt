package org.nemo

import kotlinx.coroutines.flow.MutableStateFlow
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.sqrt

/** What the sound of a call and its screen tell each other. */
internal class CallSound {
    /** Our microphone sends silence. */
    val muted = MutableStateFlow(false)

    /** What the other side is heard on. */
    val output = SoundSide()

    val microphone = SoundSide(output)

    /** How loud the other side is right now, from 0 to 1. */
    val voice = MutableStateFlow(0f)

    @Volatile private var heardAt = 0L

    /** [pcm] is what just came from the other side. Without any for a moment, they are quiet. */
    fun heard(pcm: ByteArray, now: Long = System.nanoTime()) {
        if (pcm.isNotEmpty()) {
            heardAt = now
            voice.value = voiceLevel(pcm)
        } else if (now - heardAt > QUIET_NANOS) {
            voice.value = 0f
        }
    }

    /** The next call starts with the microphone on, and where Nemo thinks best. */
    fun reset() {
        muted.value = false
        // What there is stays: the sound of the call may be on already.
        output.wanted.value = null
        microphone.wanted.value = null
        voice.value = 0f
    }
}

private const val QUIET_NANOS = 200_000_000L

/** Speech at this level moves the call screen all the way. */
private const val LOUD = 6_000.0

/** What the microphone recorded, for the engine. Silence while [muted]: the call itself goes on. */
internal fun micSound(recorded: ByteArray, muted: Boolean): ByteArray = if (muted) ByteArray(recorded.size) else recorded

/** Sound is 16-bit samples, little-endian, all the way from the microphone to the loudspeaker. */
internal fun pcmSamples(pcm: ByteArray): ShortArray =
    ShortArray(pcm.size / 2).also { ByteBuffer.wrap(pcm).order(ByteOrder.LITTLE_ENDIAN).asShortBuffer().get(it) }

internal fun voiceLevel(pcm: ByteArray): Float {
    val samples = pcmSamples(pcm)
    if (samples.isEmpty()) return 0f
    val power = samples.sumOf { it.toDouble() * it } / samples.size
    return (sqrt(power) / LOUD).toFloat().coerceIn(0f, 1f)
}
