package org.nemo

import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine

/** Where a [SoundDevice] is. */
internal enum class SoundPlace { Ear, Loud, Headset, Computer }

/** Something that a call can be heard on, or spoken into. */
internal data class SoundDevice(val id: String, val name: String, val place: SoundPlace)

/** The earpiece and the loudspeaker of a phone are always there, also before the call has sound. */
internal const val EARPIECE = "earpiece"
internal const val LOUDSPEAKER = "loudspeaker"

/** One side of the sound: everything there is for it, and what is used. */
internal class SoundSide {
    val devices = MutableStateFlow<List<SoundDevice>>(emptyList())

    /** What the user wants. Nothing means that Nemo picks. */
    val wanted = MutableStateFlow<String?>(null)

    /** A phone with its camera on is not at the ear. */
    val loud = MutableStateFlow(false)

    /** The one to use: what the user wants if it is there, or else a headset, or else the first one. */
    val used: Flow<SoundDevice?> = combine(devices, wanted, loud, ::deviceToUse)

    val usedNow: SoundDevice? get() = deviceToUse(devices.value, wanted.value, loud.value)

    /** A headset that was [justConnected] is meant to be used, whatever was picked before. */
    fun update(now: List<SoundDevice>, justConnected: Boolean = true) {
        val before = devices.value
        if (before == now) return
        val new = before.isNotEmpty() && now.any { it.place == SoundPlace.Headset && it !in before }
        if (new && justConnected) wanted.value = null
        devices.value = now
    }

    /** The sound of the call is over. */
    fun forget() {
        devices.value = emptyList()
    }
}

internal fun deviceToUse(devices: List<SoundDevice>, wanted: String?, loud: Boolean = false): SoundDevice? =
    devices.find { it.id == wanted }
        ?: devices.find { it.place == SoundPlace.Headset }
        ?: devices.find { loud && it.place == SoundPlace.Loud }
        ?: devices.firstOrNull()
