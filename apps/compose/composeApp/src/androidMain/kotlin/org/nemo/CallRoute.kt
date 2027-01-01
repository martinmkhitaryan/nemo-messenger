package org.nemo

import android.content.Context
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.media.AudioRecord
import android.os.Build
import android.os.Handler
import android.os.Looper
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
 */
internal class CallRoute(context: Context, private val sound: CallSound, private val record: AudioRecord) {
    private val audio = context.getSystemService(AudioManager::class.java)
    private val scope = CoroutineScope(Dispatchers.Main.immediate)

    private val changes = object : AudioDeviceCallback() {
        override fun onAudioDevicesAdded(added: Array<out AudioDeviceInfo>) = look()

        override fun onAudioDevicesRemoved(removed: Array<out AudioDeviceInfo>) = look()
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
        audio.clearCommunicationDevice()
        sound.output.forget()
        sound.microphone.forget()
    }

    private fun look() {
        sound.output.update(outputs().map { (info, id) -> info.toDevice(id) })
        lookForMicrophones(justConnected = true)
    }

    /** What was picked stays when the call only moves to other earbuds and back. */
    private fun lookForMicrophones(justConnected: Boolean) {
        val heardOn = sound.output.usedNow
        val own = SoundDevice(PHONE_MICROPHONE, PHONE, SoundPlace.Ear)
        val others = inputs().filter { (info, id) -> info.type !in WIRELESS || id == heardOn?.id }
        sound.microphone.update(listOf(own) + others.map { (info, id) -> info.toDevice(id) }, justConnected)
    }

    private fun hearOn(device: SoundDevice?) {
        val info = outputs().find { (_, id) -> id == device?.id }?.first
        if (info == null || !audio.setCommunicationDevice(info)) audio.clearCommunicationDevice()
        lookForMicrophones(justConnected = false)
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
        AudioDeviceInfo.TYPE_BUILTIN_SPEAKER -> SoundDevice(id, "Loudspeaker", SoundPlace.Loud)
        // Android gives a headset without a name the one of the phone.
        else -> SoundDevice(id, productName.toString().takeUnless { it.isBlank() || it == Build.MODEL } ?: "Headset", SoundPlace.Headset)
    }

    private companion object {
        const val PHONE = "Phone"
        const val PHONE_MICROPHONE = "phone microphone"
        val WIRELESS = setOf(AudioDeviceInfo.TYPE_BLUETOOTH_SCO, AudioDeviceInfo.TYPE_BLE_HEADSET, AudioDeviceInfo.TYPE_HEARING_AID)

        /** In the order in which they are shown. */
        val PLACES = mapOf(
            AudioDeviceInfo.TYPE_BUILTIN_EARPIECE to SoundPlace.Ear,
            AudioDeviceInfo.TYPE_BUILTIN_SPEAKER to SoundPlace.Loud,
            AudioDeviceInfo.TYPE_BLE_HEADSET to SoundPlace.Headset,
            AudioDeviceInfo.TYPE_BLUETOOTH_SCO to SoundPlace.Headset,
            AudioDeviceInfo.TYPE_HEARING_AID to SoundPlace.Headset,
            AudioDeviceInfo.TYPE_WIRED_HEADSET to SoundPlace.Headset,
            AudioDeviceInfo.TYPE_WIRED_HEADPHONES to SoundPlace.Headset,
            AudioDeviceInfo.TYPE_USB_HEADSET to SoundPlace.Headset,
            AudioDeviceInfo.TYPE_USB_DEVICE to SoundPlace.Headset,
        )
    }
}
