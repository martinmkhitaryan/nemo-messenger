package org.nemo

import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.flowOf

/** Where a [SoundDevice] is. */
internal enum class SoundPlace { Ear, Loud, Headset, Computer }

/**
 * Something that a call can be heard on, or spoken into. A microphone that works [onlyIfHeard] needs the call to be
 * heard on the same device, which has the same [id] there.
 */
internal data class SoundDevice(val id: String, val name: String, val place: SoundPlace, val onlyIfHeard: Boolean = false)

/** The earpiece and the loudspeaker of a phone are always there, also before the call has sound. */
internal const val EARPIECE = "earpiece"
internal const val LOUDSPEAKER = "loudspeaker"

/** One side of the sound: everything there is for it, and what is used. The side of the microphone knows the [output]. */
internal class SoundSide(private val output: SoundSide? = null) {
    val devices = MutableStateFlow<List<SoundDevice>>(emptyList())

    /** What the user wants. Nothing means that Nemo picks. */
    val wanted = MutableStateFlow<String?>(null)

    /** A phone with its camera on is not at the ear. */
    val loud = MutableStateFlow(false)

    /** The one to use: what the user wants if it is there, or else a headset, or else the first one. */
    val used: Flow<SoundDevice?> = combine(devices, wanted, loud, output?.used ?: flowOf(null)) { there, id, isLoud, heardOn ->
        deviceToUse(there.thatWorkWith(heardOn), id, isLoud)
    }

    val usedNow: SoundDevice? get() = deviceToUse(devices.value.thatWorkWith(output?.usedNow), wanted.value, loud.value)

    /** The user picks [device]. If its microphone needs that, the call is heard on it from now on, too. */
    fun pick(device: SoundDevice) {
        if (device.onlyIfHeard) output?.wanted?.value = device.id
        wanted.value = device.id
    }

    /** A headset that was just connected is meant to be used, whatever was picked before. */
    fun update(now: List<SoundDevice>) {
        val before = devices.value
        if (before == now) return
        if (before.isNotEmpty() && now.any { it.place == SoundPlace.Headset && it !in before }) wanted.value = null
        devices.value = now
    }

    /** The sound of the call is over. */
    fun forget() {
        devices.value = emptyList()
    }
}

private fun List<SoundDevice>.thatWorkWith(heardOn: SoundDevice?) = filter { !it.onlyIfHeard || it.id == heardOn?.id }

internal fun deviceToUse(devices: List<SoundDevice>, wanted: String?, loud: Boolean = false): SoundDevice? =
    devices.find { it.id == wanted }
        ?: devices.find { it.place == SoundPlace.Headset }
        ?: devices.find { loud && it.place == SoundPlace.Loud }
        ?: devices.firstOrNull()
