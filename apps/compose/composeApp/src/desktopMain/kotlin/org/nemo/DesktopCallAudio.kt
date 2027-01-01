package org.nemo

import uniffi.nemo.NemoClient
import java.io.File
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference
import javax.sound.sampled.AudioFormat
import javax.sound.sampled.DataLine
import javax.sound.sampled.SourceDataLine
import javax.sound.sampled.TargetDataLine
import kotlin.concurrent.thread

/** The microphone and speaker of a call. The two-pane window has both sides of one, so each account has its own. */
internal object DesktopCallAudio {
    private val open = mutableMapOf<NemoClient, DesktopSound>()
    private val computer by lazy { ComputerSound.ofThisComputer() }

    @Synchronized
    fun start(client: NemoClient, sound: CallSound) {
        if (client in open) return
        open[client] = DesktopSound(
            lazy { computer },
            sound,
            File(dataDir, "call_devices"),
            send = { pcm -> runCatching { client.pushCapturePcm(pcm, SAMPLE_RATE.toUInt(), 1u) }.isSuccess },
            hear = { runCatching { client.pullPlaybackPcm(FRAME.toUInt()) }.getOrNull() },
        ).also { it.start() }
    }

    @Synchronized
    fun stop(client: NemoClient) {
        open.remove(client)?.stop()
    }
}

private const val SAMPLE_RATE = 48_000
private const val FRAME = 960
private const val FRAME_BYTES = FRAME * 2
private const val POLL_MILLIS = 5L
private const val MAX_EARLY = 40
private const val LOOK_MILLIS = 2_000L

/** The Mac plays without a gap from this little. Java's own choice is half a second, all of it delay. */
private val playBufferMillis = if (System.getProperty("os.name").startsWith("Mac")) 60 else 100

/** The sound of one call, on the devices that [sound] says. They can change while it is on. */
internal class DesktopSound(
    computer: Lazy<ComputerSound>,
    private val sound: CallSound,
    private val saved: File,
    private val send: (ByteArray) -> Boolean,
    private val hear: () -> ByteArray?,
) {
    private val computer by computer
    private val format = AudioFormat(SAMPLE_RATE.toFloat(), 16, 1, true, false)
    private val running = AtomicBoolean(true)
    private val microphone = AtomicReference<Opened<TargetDataLine>?>()
    private val output = AtomicReference<Opened<SourceDataLine>?>()

    /** A [line], and what there was when it was opened. */
    private class Opened<T : DataLine>(val line: T, val place: Pair<SoundDevice?, List<SoundDevice>>)

    fun start() {
        thread(name = "nemo-devices", isDaemon = true) {
            look()
            restore()
            thread(name = "nemo-capture", isDaemon = true) { capture() }
            thread(name = "nemo-playback", isDaemon = true) { play() }
            while (running.get()) {
                Thread.sleep(LOOK_MILLIS)
                if (running.get()) look()
            }
        }
    }

    fun stop() {
        running.set(false)
        sound.output.forget()
        sound.microphone.forget()
    }

    private fun look() {
        sound.output.update(computer.outputs())
        sound.microphone.update(computer.microphones())
        // A device that is gone may keep its thread waiting for ever.
        microphone.get()?.takeIf { it.place != sound.microphone.place() }?.let { close(it.line) }
        output.get()?.takeIf { it.place != sound.output.place() }?.let { close(it.line) }
    }

    /** A new device can also be the new default one, so the list counts too. */
    private fun SoundSide.place() = usedNow to devices.value

    /** What was picked in the last call, for both sides. Empty where nothing was. */
    private fun picked(): List<String> {
        val lines = runCatching { saved.readLines() }.getOrDefault(emptyList())
        return List(2) { lines.getOrNull(it).orEmpty() }
    }

    /** What is connected over Bluetooth now comes before something else that was picked. */
    private fun restore() = listOf(sound.output, sound.microphone).zip(picked()).forEach { (side, device) ->
        val headsets = side.devices.value.filter { it.place == SoundPlace.Headset }
        if (device.isNotEmpty() && (headsets.isEmpty() || headsets.any { it.id == device })) side.wanted.compareAndSet(null, device)
    }

    @Synchronized
    private fun save() {
        val before = picked()
        val now = listOf(sound.output, sound.microphone).zip(before) { side, device -> side.wanted.value ?: device }
        if (now != before) runCatching { replaceFile(saved, now.joinToString("\n")) }
    }

    private fun capture() = onDevices(sound.microphone, microphone, { computer.record(it, format) }) { line, goesOn ->
        eachFrame(line, goesOn) { frame -> send(micSound(frame, sound.muted.value)) }
    }

    private fun play() {
        val buffer = SAMPLE_RATE / 1000 * playBufferMillis * 2
        onDevices(sound.output, output, { computer.play(it, format, buffer) }, ::playOn)
    }

    private fun playOn(line: SourceDataLine, goesOn: () -> Boolean): Boolean {
        while (goesOn()) {
            val pcm = hear() ?: return false
            sound.heard(pcm)
            if (pcm.isEmpty()) Thread.sleep(POLL_MILLIS) else line.write(pcm, 0, pcm.size)
        }
        return true
    }

    /** Runs [use] on the device of [side], and again on the next one when that changes. It says no when the call is over. */
    private fun <T : DataLine> onDevices(
        side: SoundSide,
        opened: AtomicReference<Opened<T>?>,
        open: (SoundDevice) -> T?,
        use: (T, goesOn: () -> Boolean) -> Boolean,
    ) {
        while (running.get()) {
            val place = side.place()
            val line = place.first?.let(open)
            if (line == null) {
                Thread.sleep(LOOK_MILLIS / 10)
                continue
            }
            opened.set(Opened(line, place))
            save()
            val more = use(line) { running.get() && line.isOpen && side.place() == place }
            opened.set(null)
            close(line)
            if (!more) return
        }
    }

    private fun close(line: DataLine) {
        runCatching {
            line.stop()
            line.close()
        }
    }
}

/**
 * Every 20 ms of sound as soon as it is recorded, until [use] says no.
 *
 * Java's own read sleeps for a quarter of its buffer, 125 ms, when it is called too early. The sound then
 * comes in lumps with pauses between them, so it is only called when a frame is there. A line that does not
 * say what it has is read anyway after a while.
 */
internal fun eachFrame(line: TargetDataLine, goesOn: () -> Boolean, use: (ByteArray) -> Boolean): Boolean {
    val buf = ByteArray(FRAME_BYTES)
    var early = 0
    while (goesOn()) {
        if (line.available() < buf.size && early < MAX_EARLY) {
            early++
            Thread.sleep(POLL_MILLIS)
            continue
        }
        early = 0
        val n = line.read(buf, 0, buf.size)
        if (n > 0 && !use(buf.copyOf(n))) return false
    }
    return true
}
