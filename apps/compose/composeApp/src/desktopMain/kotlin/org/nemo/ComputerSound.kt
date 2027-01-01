package org.nemo

import java.util.concurrent.CompletableFuture
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit
import javax.sound.sampled.AudioFormat
import javax.sound.sampled.AudioSystem
import javax.sound.sampled.DataLine
import javax.sound.sampled.Mixer
import javax.sound.sampled.SourceDataLine
import javax.sound.sampled.TargetDataLine
import kotlin.concurrent.thread

private const val DEFAULT = "default"
private val SYSTEM = SoundDevice(DEFAULT, "System default", SoundPlace.Computer)
private val ON_MAC = System.getProperty("os.name").startsWith("Mac")

/** The loudspeakers and microphones of this computer. */
internal interface ComputerSound {
    fun outputs(): List<SoundDevice>

    fun microphones(): List<SoundDevice>

    /** Ready to play, or nothing when that does not work. */
    fun play(device: SoundDevice, format: AudioFormat, bufferBytes: Int): SourceDataLine?

    fun record(device: SoundDevice, format: AudioFormat): TargetDataLine?

    companion object {
        /** Java sees every device on a Mac. On Linux it does not see Bluetooth, the sound server does. */
        fun ofThisComputer(): ComputerSound = PulseSound().takeIf { it.works() } ?: JavaSound()
    }
}

internal class JavaSound(private val bluetooth: (() -> Set<String>?)? = if (ON_MAC) ::bluetoothOfTheMac else null) : ComputerSound {
    private var known: Pair<List<SoundDevice>, Set<String>>? = null

    /** Java does not say what is connected over Bluetooth. The Mac is asked when the list has changed. */
    override fun outputs(): List<SoundDevice> {
        val all = devices(SourceDataLine::class.java)
        if (known?.first != all) known = bluetooth?.invoke()?.let { all to it }
        return all.map { if (it.name in known?.second.orEmpty()) it.copy(place = SoundPlace.Headset) else it }
    }

    override fun microphones() = devices(TargetDataLine::class.java)

    override fun play(device: SoundDevice, format: AudioFormat, bufferBytes: Int): SourceDataLine? =
        line(SourceDataLine::class.java, device, format) { open(format, bufferBytes) }

    override fun record(device: SoundDevice, format: AudioFormat): TargetDataLine? =
        line(TargetDataLine::class.java, device, format) { open(format) }

    private fun mixers(kind: Class<out DataLine>): List<Mixer.Info> {
        val line = DataLine.Info(kind, null)
        return AudioSystem.getMixerInfo().filter { runCatching { AudioSystem.getMixer(it).isLineSupported(line) }.getOrDefault(false) }
    }

    /** The first one is what the system uses by default, under a name of Java's own. */
    private fun devices(kind: Class<out DataLine>): List<SoundDevice> {
        val mixers = mixers(kind)
        if (mixers.isEmpty()) return emptyList()
        return listOf(SYSTEM) + mixers.drop(1).map { SoundDevice(it.name, it.name, SoundPlace.Computer) }.distinctBy { it.id }
    }

    private fun <T : DataLine> line(kind: Class<T>, device: SoundDevice, format: AudioFormat, open: T.() -> Unit): T? = runCatching {
        val info = DataLine.Info(kind, format)
        val mixer = if (device.id == DEFAULT) null else mixers(kind).find { it.name == device.id }?.let(AudioSystem::getMixer)
        kind.cast(if (mixer == null) AudioSystem.getLine(info) else mixer.getLine(info)).also(open).also { it.start() }
    }.getOrNull()
}

/** PulseAudio, or PipeWire in its place. Java plays and records on the default device, and the server moves that. */
internal class PulseSound(
    private val pid: Long = ProcessHandle.current().pid(),
    private val java: ComputerSound = JavaSound(),
    private val pactl: (List<String>) -> String? = { runPactl(it) },
) : ComputerSound {
    private val known = ConcurrentHashMap<String, List<SoundDevice>>()

    fun works(): Boolean = pactl(listOf("info")) != null

    override fun outputs() = devices("sinks").map { if (it.id.startsWith("bluez")) it.copy(place = SoundPlace.Headset) else it }

    override fun microphones() = devices("sources")

    override fun play(device: SoundDevice, format: AudioFormat, bufferBytes: Int): SourceDataLine? =
        java.play(SYSTEM, format, bufferBytes)?.also { moveSoon("sink-input", if (device.id == DEFAULT) "@DEFAULT_SINK@" else device.id) }

    override fun record(device: SoundDevice, format: AudioFormat): TargetDataLine? =
        java.record(SYSTEM, format)?.also { moveSoon("source-output", if (device.id == DEFAULT) "@DEFAULT_SOURCE@" else device.id) }

    private fun devices(kind: String): List<SoundDevice> {
        // Without an answer everything is as it was: the call must not stop for that.
        val said = pactl(listOf("list", kind)) ?: return known[kind].orEmpty()
        val found = entries(said).mapNotNull { entry ->
            val id = entry.field("Name")
            // What a loudspeaker plays can be recorded too. That is no microphone.
            if (id == null || id.endsWith(".monitor")) null else SoundDevice(id, entry.field("Description") ?: id, SoundPlace.Computer)
        }
        return (if (found.isEmpty()) emptyList() else listOf(SYSTEM) + found).also { known[kind] = it }
    }

    /**
     * The server hears of a stream a moment after it started, and remembers where the last one went: the default has to
     * be asked for as well.
     */
    private fun moveSoon(kind: String, device: String) {
        thread(name = "nemo-sound-move", isDaemon = true) {
            repeat(MOVE_TRIES) {
                if (move(kind, device)) return@thread
                Thread.sleep(MOVE_PAUSE_MILLIS)
            }
        }
    }

    internal fun move(kind: String, device: String): Boolean {
        val ours = entries(pactl(listOf("list", "${kind}s")).orEmpty()).filter { "application.process.id = \"$pid\"" in it }
        ours.forEach { entry ->
            val number = entry.substringBefore('\n').substringAfter('#').trim()
            pactl(listOf("move-$kind", number, device))
        }
        return ours.isNotEmpty()
    }

    /** One for each "Sink #12" and the lines that belong to it. */
    private fun entries(list: String): List<String> = list.split("\n\n").filter { '#' in it.substringBefore('\n') }

    private fun String.field(name: String): String? =
        lineSequence().map { it.trim() }.find { it.startsWith("$name: ") }?.substringAfter(": ")?.takeIf { it.isNotBlank() }

    private companion object {
        const val MOVE_TRIES = 10
        const val MOVE_PAUSE_MILLIS = 100L
    }
}

private fun bluetoothOfTheMac(): Set<String>? =
    runPactl(listOf("SPAudioDataType", "-json"), program = "/usr/sbin/system_profiler")?.let(::bluetoothNames)

/** From the list of all sound devices that a Mac gives. */
internal fun bluetoothNames(json: String): Set<String> = Regex("""\{[^{}]*\}""").findAll(json).map { it.value }
    .filter { Regex(""""coreaudio_device_transport" : "[a-z_]*bluetooth""") in it }
    .mapNotNull { Regex(""""_name" : "((?:[^"\\]|\\.)*)"""").find(it)?.groupValues?.get(1)?.replace(Regex("""\\(.)"""), "$1") }.toSet()

/** What it says, or nothing when it is not there, fails or takes too long. */
internal fun runPactl(args: List<String>, program: String = "pactl"): String? = runCatching {
    val process = ProcessBuilder(listOf(program) + args).redirectError(ProcessBuilder.Redirect.DISCARD).apply {
        // The names of the fields are translated otherwise.
        environment()["LC_ALL"] = "C.UTF-8"
    }.start()
    try {
        process.outputStream.close()
        val said = CompletableFuture.supplyAsync { process.inputStream.bufferedReader().readText() }.get(PACTL_SECONDS, TimeUnit.SECONDS)
        said.takeIf { process.waitFor(1, TimeUnit.SECONDS) && process.exitValue() == 0 }
    } finally {
        process.destroyForcibly()
    }
}.getOrNull()

private const val PACTL_SECONDS = 2L
