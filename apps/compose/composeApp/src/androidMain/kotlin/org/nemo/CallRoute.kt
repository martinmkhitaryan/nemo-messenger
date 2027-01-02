package org.nemo

import android.content.Context
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.media.AudioRecord
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch

/**
 * Where a call is heard and spoken: the phone itself, or a headset, wired or not.
 *
 * Android does not use Bluetooth earbuds for a call until the app asks for them. Their microphone works only while
 * the call is also heard on them, but the phone's own works with everything.
 *
 * While a call is heard on the earpiece, the screen is off at the ear, so that the cheek presses nothing.
 *
 * Nothing of this is done on the thread that draws: asking for the devices and moving the microphone take a moment.
 */
internal class CallRoute(context: Context, private val sound: CallSound, private val record: AudioRecord) {
    private val audio = context.getSystemService(AudioManager::class.java)
    private val scope = CoroutineScope(ONE_BY_ONE)

    /** Android turns the screen off and on by itself while we hold this. Some devices cannot feel an ear. */
    private val darkAtEar = context.getSystemService(PowerManager::class.java)
        .takeIf { it.isWakeLockLevelSupported(PowerManager.PROXIMITY_SCREEN_OFF_WAKE_LOCK) }
        ?.newWakeLock(PowerManager.PROXIMITY_SCREEN_OFF_WAKE_LOCK, "nemo:ear")
        ?.apply { setReferenceCounted(false) }

    private val changes = object : AudioDeviceCallback() {
        override fun onAudioDevicesAdded(added: Array<out AudioDeviceInfo>) = lookSoon()

        override fun onAudioDevicesRemoved(removed: Array<out AudioDeviceInfo>) = lookSoon()
    }

    fun start() {
        // Tells at once what is there already.
        audio.registerAudioDeviceCallback(changes, Handler(Looper.getMainLooper()))
        scope.launch {
            look()
            launch { sound.output.used.distinctUntilChanged().collect(::hearOn) }
            launch { sound.microphone.used.distinctUntilChanged().collect(::speakInto) }
        }
    }

    fun stop() {
        scope.cancel()
        audio.unregisterAudioDeviceCallback(changes)
        // After a switch that is going on right now, and before the next call.
        CoroutineScope(ONE_BY_ONE).launch {
            stayLit()
            audio.clearCommunicationDevice()
            sound.output.forget()
            sound.microphone.forget()
        }
    }

    private fun lookSoon() {
        scope.launch { look() }
    }

    private fun look() {
        sound.output.update(outputs().map { (info, id) -> info.toDevice(id) })
        val own = SoundDevice(PHONE_MICROPHONE, PHONE, SoundPlace.Ear)
        val others = inputs().map { (info, id) -> info.toDevice(id).copy(onlyIfHeard = info.type in WIRELESS) }
        sound.microphone.update(listOf(own) + others)
    }

    private fun hearOn(device: SoundDevice?) {
        if (device?.place == SoundPlace.Ear) darkAtEar?.acquire() else stayLit()
        val info = outputs().find { (_, id) -> id == device?.id }?.first
        if (info == null || !audio.setCommunicationDevice(info)) audio.clearCommunicationDevice()
    }

    /** Not before the phone is away from the ear. */
    private fun stayLit() {
        if (darkAtEar?.isHeld == true) darkAtEar.release(PowerManager.RELEASE_FLAG_WAIT_FOR_NO_PROXIMITY)
    }

    private fun speakInto(device: SoundDevice?) {
        val info = inputs().find { (_, id) -> id == device?.id }?.first ?: builtInMicrophone()
        record.setPreferredDevice(info)
    }

    private fun outputs(): List<Pair<AudioDeviceInfo, String>> =
        audio.availableCommunicationDevices.filter { it.type in PLACES }.withIds().sortedBy { (info, _) -> PLACES.keys.indexOf(info.type) }

    private fun inputs(): List<Pair<AudioDeviceInfo, String>> =
        audio.getDevices(AudioManager.GET_DEVICES_INPUTS).filter { PLACES[it.type] == SoundPlace.Headset }.withIds()

    private fun builtInMicrophone(): AudioDeviceInfo? =
        audio.getDevices(AudioManager.GET_DEVICES_INPUTS).find { it.type == AudioDeviceInfo.TYPE_BUILTIN_MIC }

    /** The same id for the two sides of a headset. Earbuds can be there twice, for the old and the new kind of Bluetooth. */
    private fun List<AudioDeviceInfo>.withIds(): List<Pair<AudioDeviceInfo, String>> =
        sortedByDescending { it.type == AudioDeviceInfo.TYPE_BLE_HEADSET }.map { info ->
            info to when (info.type) {
                AudioDeviceInfo.TYPE_BUILTIN_EARPIECE -> EARPIECE
                AudioDeviceInfo.TYPE_BUILTIN_SPEAKER -> LOUDSPEAKER
                in WIRELESS -> "wireless ${info.productName}"
                else -> "wired ${info.productName}"
            }
        }.distinctBy { (_, id) -> id }

    private fun AudioDeviceInfo.toDevice(id: String): SoundDevice = when (type) {
        AudioDeviceInfo.TYPE_BUILTIN_EARPIECE -> SoundDevice(id, PHONE, SoundPlace.Ear)
        AudioDeviceInfo.TYPE_BUILTIN_SPEAKER -> SoundDevice(id, "Speaker", SoundPlace.Loud)
        // Android gives a headset without a name the one of the phone.
        else -> SoundDevice(id, productName.toString().takeUnless { it.isBlank() || it == Build.MODEL } ?: "Headset", SoundPlace.Headset)
    }

    private companion object {
        /** The same for all calls, so that the end of one cannot undo the start of the next. */
        val ONE_BY_ONE = Dispatchers.IO.limitedParallelism(1)

        const val PHONE = "Phone"
        const val PHONE_MICROPHONE = "phone microphone"
        val WIRELESS = setOf(AudioDeviceInfo.TYPE_BLUETOOTH_SCO, AudioDeviceInfo.TYPE_BLE_HEADSET, AudioDeviceInfo.TYPE_HEARING_AID)

        /** In the order in which they are shown. */
        val PLACES = mapOf(
            AudioDeviceInfo.TYPE_BUILTIN_EARPIECE to SoundPlace.Ear,
            AudioDeviceInfo.TYPE_BLE_HEADSET to SoundPlace.Headset,
            AudioDeviceInfo.TYPE_BLUETOOTH_SCO to SoundPlace.Headset,
            AudioDeviceInfo.TYPE_HEARING_AID to SoundPlace.Headset,
            AudioDeviceInfo.TYPE_WIRED_HEADSET to SoundPlace.Headset,
            AudioDeviceInfo.TYPE_WIRED_HEADPHONES to SoundPlace.Headset,
            AudioDeviceInfo.TYPE_USB_HEADSET to SoundPlace.Headset,
            AudioDeviceInfo.TYPE_USB_DEVICE to SoundPlace.Headset,
            AudioDeviceInfo.TYPE_BUILTIN_SPEAKER to SoundPlace.Loud,
        )
    }
}
