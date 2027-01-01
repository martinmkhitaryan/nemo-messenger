package org.nemo

import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import java.io.File
import java.lang.reflect.Proxy
import java.nio.file.Files
import java.util.concurrent.CopyOnWriteArrayList
import javax.sound.sampled.AudioFormat
import javax.sound.sampled.SourceDataLine
import javax.sound.sampled.TargetDataLine
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

class SoundDevicesTest {
    private val ear = SoundDevice(EARPIECE, "Phone", SoundPlace.Ear)
    private val loud = SoundDevice(LOUDSPEAKER, "Speaker", SoundPlace.Loud)
    private val buds = SoundDevice("wireless Buds", "Buds", SoundPlace.Headset)

    @Test
    fun aPhoneUsesAHeadsetAsSoonAsItIsThere() {
        val side = SoundSide()
        assertNull(side.usedNow)
        side.update(listOf(ear, loud))
        assertEquals(ear, side.usedNow)
        side.wanted.value = LOUDSPEAKER
        assertEquals(loud, side.usedNow)
        side.update(listOf(ear, loud, buds))
        assertEquals(buds, side.usedNow)
        side.wanted.value = EARPIECE
        assertEquals(ear, side.usedNow)
        // Nothing new was connected.
        side.update(listOf(ear, loud, buds.copy()))
        assertEquals(ear, side.usedNow)
        side.wanted.value = buds.id
        side.update(listOf(ear, loud))
        assertEquals(ear, side.usedNow)
    }

    @Test
    fun theMicrophoneOfThePhoneStaysWithTheEarbuds() {
        val sound = phoneWithEarbuds()
        sound.microphone.pick(ear)
        assertEquals(buds to ear, sound.now())
        // The call goes to the speaker and back.
        sound.output.pick(loud)
        sound.output.pick(buds)
        assertEquals(buds to ear, sound.now())
    }

    @Test
    fun theMicrophoneOfTheEarbudsTakesTheSoundWithIt() {
        val sound = phoneWithEarbuds()
        assertEquals(buds to budsMicrophone, sound.now())
        // Without the sound it does not work, so the phone's own is used.
        sound.output.pick(loud)
        assertEquals(loud to ear, sound.now())
        assertTrue(budsMicrophone in sound.microphone.devices.value)
        sound.microphone.pick(budsMicrophone)
        assertEquals(buds to budsMicrophone, sound.now())
        // They are put away, and taken out again.
        sound.output.update(listOf(ear, loud))
        sound.microphone.update(listOf(ear))
        assertEquals(ear to ear, sound.now())
        sound.output.update(listOf(ear, buds, loud))
        sound.microphone.update(listOf(ear, budsMicrophone))
        assertEquals(buds to budsMicrophone, sound.now())
    }

    private val budsMicrophone = buds.copy(onlyIfHeard = true)

    private fun phoneWithEarbuds() = CallSound().apply {
        output.update(listOf(ear, buds, loud))
        microphone.update(listOf(ear, budsMicrophone))
    }

    /** What is used right now, which must be what the call is told. */
    private fun CallSound.now(): Pair<SoundDevice?, SoundDevice?> = runBlocking {
        assertEquals(output.usedNow, output.used.first())
        assertEquals(microphone.usedNow, microphone.used.first())
        output.usedNow to microphone.usedNow
    }

    private val lists = mapOf(
        "sinks" to """
            Sink #1
            	State: RUNNING
            	Name: alsa_output.pci-0000_00_1f.3.analog-stereo
            	Description: Built-in Audio
            	Properties:
            		device.description = "Built-in Audio"

            Sink #7
            	Name: bluez_output.AA_BB.1
            	Description: Martin: Buds
        """,
        "sources" to """
            Source #1
            	Name: alsa_output.pci-0000_00_1f.3.analog-stereo.monitor
            	Description: Monitor of Built-in Audio

            Source #2
            	Name: alsa_input.pci-0000_00_1f.3.analog-stereo
            	Description: Built-in Microphone
        """,
        "sink-inputs" to """
            Sink Input #41
            	Properties:
            		application.process.id = "99"

            Sink Input #42
            	Properties:
            		application.process.id = "1234"
        """,
    ).mapValues { it.value.trimIndent() }

    @Test
    fun linuxListsWhatTheSoundServerHas() {
        val linux = PulseSound(1234, FakeComputer()) { lists[it.last()] }
        assertEquals(listOf("System default", "Built-in Audio", "Martin: Buds"), linux.outputs().map { it.name })
        assertEquals("Martin: Buds", deviceToUse(linux.outputs(), wanted = null)?.name)
        assertEquals(listOf("System default", "Built-in Microphone"), linux.microphones().map { it.name })
    }

    @Test
    fun aSoundServerThatDoesNotAnswerChangesNothing() {
        var answers = true
        val linux = PulseSound(1234, FakeComputer()) { asked -> lists[asked.last()].takeIf { answers } }
        val before = linux.outputs()
        answers = false
        assertEquals(before, linux.outputs())
        assertEquals(3, before.size)
    }

    @Test
    fun aProgramThatHangsIsNotWaitedFor() {
        assertEquals("hello\n", runPactl(listOf("hello"), program = "echo"))
        assertNull(runPactl(emptyList(), program = "false"))
        assertNull(runPactl(emptyList(), program = "nemo-no-such-program"))
        val start = System.nanoTime()
        assertNull(runPactl(listOf("30"), program = "sleep"))
        assertTrue(System.nanoTime() - start < 10_000_000_000)
    }

    @Test
    fun linuxMovesOnlyOurSound() {
        val asked = mutableListOf<List<String>>()
        val linux = PulseSound(1234, FakeComputer()) {
            asked += it
            lists[it.last()]
        }
        assertTrue(linux.move("sink-input", "bluez_output.AA_BB.1"))
        assertEquals(listOf("move-sink-input", "42", "bluez_output.AA_BB.1"), asked.last())
        assertEquals(2, asked.size)
    }

    @Test
    fun aMacSaysWhatIsConnectedOverBluetooth() {
        fun device(name: String, transport: String) =
            """{ "_name" : "$name", "coreaudio_device_output" : 2, "coreaudio_device_transport" : "coreaudio_device_type_$transport" }"""
        val devices = listOf(device("MacBook Pro Speakers", "builtin"), device("""Ann’s \"AirPods\" 1\/2""", "bluetooth"))
        val said = """{ "SPAudioDataType" : [ { "_items" : [ ${devices.joinToString()} ], "_name" : "coreaudio_device" } ] }"""
        assertEquals(setOf("""Ann’s "AirPods" 1/2"""), bluetoothNames(said))
        assertEquals(emptySet(), bluetoothNames("no json"))
    }

    /** Two microphones and two loudspeakers that say who used them. */
    private class FakeComputer : ComputerSound {
        val opened = CopyOnWriteArrayList<String>()
        val closed = CopyOnWriteArrayList<String>()

        @Volatile var names = listOf("built in", "buds")

        @Volatile var bluetooth = ""

        override fun outputs() = names.map {
            SoundDevice("$it speaker", it, if (it == bluetooth) SoundPlace.Headset else SoundPlace.Computer)
        }

        override fun microphones() = names.map { SoundDevice("$it microphone", it, SoundPlace.Computer) }

        override fun play(device: SoundDevice, format: AudioFormat, bufferBytes: Int) = line(SourceDataLine::class.java, device)

        override fun record(device: SoundDevice, format: AudioFormat) = line(TargetDataLine::class.java, device)

        private fun <T> line(kind: Class<T>, device: SoundDevice): T {
            opened += device.id
            var open = true
            return kind.cast(
                Proxy.newProxyInstance(kind.classLoader, arrayOf(kind)) { _, method, args ->
                    when (method.name) {
                        "available" -> 1_920
                        "read", "write" -> (args[2] as Int).also { Thread.sleep(20) }
                        "isOpen" -> open
                        "close" -> if (open) closed += device.id.also { open = false } else Unit
                        "stop" -> Unit
                        else -> error(method.name)
                    }
                },
            )
        }
    }

    private fun until(what: String, seconds: Int = 30, isSo: () -> Boolean) {
        val end = System.nanoTime() + seconds * 1_000_000_000L
        while (!isSo()) {
            check(System.nanoTime() < end) { what }
            Thread.sleep(10)
        }
    }

    private fun withSound(saved: File, computer: FakeComputer = FakeComputer(), test: (CallSound, FakeComputer, sent: () -> Int) -> Unit) {
        val sound = CallSound()
        var sent = 0
        val call = DesktopSound(lazy { computer }, sound, saved, { ++sent > 0 }, { ByteArray(1_920) })
        call.start()
        try {
            test(sound, computer) { sent }
        } finally {
            call.stop()
            until("still open: ${computer.opened} ${computer.closed}") { computer.opened.size == computer.closed.size }
        }
    }

    @Test
    fun aCallMovesToAnotherDeviceWhileItIsOn() {
        val saved = Files.createTempDirectory("nemo-sound").resolve("call_devices").toFile()
        withSound(saved) { sound, computer, sent ->
            until("no sound") { computer.opened.size == 2 && sent() > 3 }
            assertEquals(listOf("built in microphone", "built in speaker"), computer.opened.sorted())
            // The sound comes from the earbuds, the voice still goes into the computer.
            sound.output.wanted.value = "buds speaker"
            until("not moved") { computer.opened.size == 3 }
            assertEquals("buds speaker", computer.opened.last())
            assertEquals(listOf("built in speaker"), computer.closed.toList())
            // They are put away.
            computer.names = listOf("built in")
            until("the earbuds are still used") { computer.opened.count { it == "built in speaker" } == 2 }
            val before = sent()
            until("the microphone stopped") { sent() > before + 3 }
        }
        // The next call takes what was picked, now that it is there again.
        withSound(saved) { _, computer, _ ->
            until("no sound") { computer.opened.size == 2 }
            assertEquals(listOf("buds speaker", "built in microphone"), computer.opened.sorted())
        }
    }

    @Test
    fun bluetoothComesFirstOnAComputer() {
        val saved = Files.createTempDirectory("nemo-sound").resolve("call_devices").toFile()
        // Picked in a call before, without the earbuds.
        saved.writeText("built in speaker\n")
        withSound(saved, FakeComputer().apply { bluetooth = "buds" }) { sound, computer, _ ->
            until("no sound") { computer.opened.size == 2 }
            assertEquals(listOf("buds speaker", "built in microphone"), computer.opened.sorted())
            // Something else can still be picked.
            sound.output.wanted.value = "built in speaker"
            until("not moved") { computer.opened.last() == "built in speaker" }
        }
        withSound(saved, FakeComputer().apply { names = listOf("built in") }) { sound, computer, _ ->
            until("no sound") { computer.opened.size == 2 }
            // They are connected during the call.
            computer.bluetooth = "buds"
            computer.names = listOf("built in", "buds")
            until("not moved") { "buds speaker" in computer.opened }
            assertEquals("buds speaker", sound.output.usedNow?.id)
        }
    }
}
