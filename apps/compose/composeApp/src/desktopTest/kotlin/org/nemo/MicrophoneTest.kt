package org.nemo

import java.lang.reflect.Proxy
import javax.sound.sampled.TargetDataLine
import kotlin.test.Test
import kotlin.test.assertEquals

class MicrophoneTest {
    /** A microphone that waits like Java's: 125 ms when there is less than what was asked for. */
    private class Microphone(saysWhatItHas: Boolean = true) {
        private val start = System.nanoTime()
        private var taken = 0

        /** Every one is a pause, and a lump of sound after it. */
        var waits = 0
            private set

        val line = Proxy.newProxyInstance(javaClass.classLoader, arrayOf(TargetDataLine::class.java)) { _, method, args ->
            when (method.name) {
                "available" -> if (saysWhatItHas) there() else 0
                "read" -> {
                    val wanted = args[2] as Int
                    while (there() < wanted) {
                        waits++
                        Thread.sleep(125)
                    }
                    taken += wanted
                    wanted
                }
                else -> error(method.name)
            }
        } as TargetDataLine

        private fun there() = ((System.nanoTime() - start) / 1_000_000 * 96).toInt() - taken
    }

    /** How many frames came, up to a second of them. */
    private fun record(line: TargetDataLine): Int {
        var frames = 0
        eachFrame(line, goesOn = { true }) { ++frames < 50 }
        return frames
    }

    @Test
    fun theSoundOfTheMicrophoneComesEvenly() {
        val microphone = Microphone()
        assertEquals(50, record(microphone.line))
        // Counted and not measured: a busy computer makes pauses of its own.
        assertEquals(0, microphone.waits)
    }

    @Test
    fun aMicrophoneThatSaysNothingIsStillHeard() {
        assertEquals(50, record(Microphone(saysWhatItHas = false).line))
    }
}
