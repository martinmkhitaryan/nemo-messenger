package org.nemo

import java.lang.reflect.Proxy
import java.util.concurrent.atomic.AtomicBoolean
import javax.sound.sampled.TargetDataLine
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

class MicrophoneTest {
    /** A microphone that waits like Java's: 125 ms when there is less than what was asked for. */
    private fun microphone(saysWhatItHas: Boolean = true): TargetDataLine {
        val start = System.nanoTime()
        var taken = 0
        fun there() = ((System.nanoTime() - start) / 1_000_000 * 96).toInt() - taken
        return Proxy.newProxyInstance(javaClass.classLoader, arrayOf(TargetDataLine::class.java)) { _, method, args ->
            when (method.name) {
                "available" -> if (saysWhatItHas) there() else 0
                "read" -> {
                    val wanted = args[2] as Int
                    while (there() < wanted) Thread.sleep(125)
                    taken += wanted
                    wanted
                }
                else -> error(method.name)
            }
        } as TargetDataLine
    }

    /** When the frames of one second came, in ms. */
    private fun record(line: TargetDataLine): List<Long> {
        val start = System.nanoTime()
        val times = mutableListOf<Long>()
        DesktopCallAudio.eachFrame(line, AtomicBoolean(true)) {
            times += (System.nanoTime() - start) / 1_000_000
            times.size < 50
        }
        return times
    }

    @Test
    fun theSoundOfTheMicrophoneComesEvenly() {
        val times = record(microphone())
        val longest = times.zipWithNext { a, b -> b - a }.max()
        assertTrue(longest < 60, "$longest ms without a sound: $times")
    }

    @Test
    fun aMicrophoneThatSaysNothingIsStillHeard() {
        assertEquals(50, record(microphone(saysWhatItHas = false)).size)
    }
}
