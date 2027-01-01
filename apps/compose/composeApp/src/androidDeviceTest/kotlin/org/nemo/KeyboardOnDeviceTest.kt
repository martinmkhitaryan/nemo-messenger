package org.nemo

import android.os.PowerManager
import android.os.Process
import android.os.SystemClock
import android.os.VibrationAttributes
import android.os.VibrationEffect
import android.os.VibratorManager
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertFalse

/** Nemo's keyboard with the text fields of Android, which are not the ones of a computer. */
@RunWith(AndroidJUnit4::class)
class KeyboardOnDeviceTest {
    @get:Rule
    val compose = createComposeRule()

    private val keyboard = NemoKeyboard(KeyboardPrefs(language = KeyLanguage.English, vibration = KeyVibration.Strong))

    @Test
    fun aMessageIsTyped() {
        var text by mutableStateOf("")
        compose.setContent {
            NemoTheme(NemoThemeMode.Light, onModeChange = {}) {
                CompositionLocalProvider(LocalNemoKeyboard provides keyboard) {
                    KeyboardSurface(Modifier.fillMaxSize()) {
                        NemoKeys { BasicTextField(text, { text = it }, Modifier.testTag("field")) }
                    }
                }
            }
        }
        compose.onNodeWithTag("field").performClick()
        waitForKeys()

        press("Shift", "H", "i", "x", "Delete", "Space", "New line")
        compose.runOnIdle { assertEquals("Hi \n", text) }
        compose.runOnIdle {
            keyboard.type("👍")
            keyboard.typist?.slide(-1)
            keyboard.type("a")
        }
        compose.runOnIdle { assertEquals("Hi \na👍", text) }
        compose.runOnIdle {
            keyboard.typist?.slide(1)
            keyboard.typist?.erase()
        }
        compose.runOnIdle { assertEquals("Hi \na", text) }

        compose.runOnIdle { keyboard.phone = true }
        compose.waitUntil(40_000) { keys().isEmpty() }
    }

    @Test
    fun aPassphraseIsTypedAndTheArrowGoesOn() {
        val cache = InstrumentationRegistry.getInstrumentation().targetContext.cacheDir
        val dir = File(cache, "keys-${System.nanoTime()}").also { it.mkdirs() }
        compose.setContent {
            NemoTheme(NemoThemeMode.Light, onModeChange = {}) {
                CompositionLocalProvider(LocalNemoKeyboard provides keyboard) {
                    SessionPane(label = "Nemo", vaultDir = dir, modifier = Modifier.fillMaxSize())
                }
            }
        }
        compose.onAllNodesWithContentDescription("Show passphrase")[0].performClick()
        compose.onNodeWithTag("Passphrase (min 8)").performClick()
        waitForKeys()
        press("a", "7", "Done")
        compose.onNodeWithTag("Passphrase (min 8)").assertTextContains("a7")

        // The arrow went to the next field, where the same keyboard is still open.
        compose.onNodeWithContentDescription("Show passphrase").performClick()
        waitForKeys()
        press("b")
        compose.onNodeWithTag("Confirm").assertTextContains("b")

        compose.onNodeWithContentDescription("Phone keyboard").assertDoesNotExist()
        compose.runOnIdle { keyboard.phone = true }
        compose.waitForIdle()
        press("c")
        compose.onNodeWithTag("Confirm").assertTextContains("bc")
    }

    @Test
    fun keysVibrateWhenThePhoneDropsTouchVibration() {
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        assumeTrue(ctx.getSystemService(VibratorManager::class.java).defaultVibrator.hasVibrator())
        compose.setContent { }
        val previous = appContext
        val setting = "system haptic_feedback_enabled"
        val touch = shell("settings get $setting")
        appContext = ctx.applicationContext
        try {
            shell("settings put $setting 0")
            keysVibrateWhereATouchIs("ignored_for_settings")
            shell("settings put $setting 1")
            shell("dumpsys battery unplug")
            // Refused without a word until the phone has noticed that it is unplugged.
            waitFor({ "battery saver stays off" }) {
                shell("cmd power set-mode 1")
                ctx.getSystemService(PowerManager::class.java).isPowerSaveMode
            }
            keysVibrateWhereATouchIs("ignored_for_power")
        } finally {
            shell("cmd power set-mode 0")
            shell("dumpsys battery reset")
            shell(if (touch == "null") "settings delete $setting" else "settings put $setting $touch")
            appContext = previous
        }
    }

    private fun keysVibrateWhereATouchIs(dropped: String) {
        val vibrator = checkNotNull(appContext).getSystemService(VibratorManager::class.java).defaultVibrator
        val touch = VibrationAttributes.createForUsage(VibrationAttributes.USAGE_TOUCH)
        waitFor({ "a touch is not $dropped: ${lastVibration("TOUCH")}" }) {
            vibrator.vibrate(VibrationEffect.createOneShot(20, VibrationEffect.DEFAULT_AMPLITUDE), touch)
            dropped in lastVibration("TOUCH")
        }
        for (level in KeyVibration.entries - KeyVibration.Off) {
            val before = lastVibration("HARDWARE_FEEDBACK")
            vibrateKey(level)
            waitFor({ "$level is not in the log" }) { lastVibration("HARDWARE_FEEDBACK") != before }
            val now = lastVibration("HARDWARE_FEEDBACK")
            assertFalse("ignored" in now, "$level where a touch is $dropped: $now")
        }
    }

    private fun waitFor(problem: () -> String, done: () -> Boolean) {
        val end = SystemClock.uptimeMillis() + 40_000
        while (!done()) {
            check(SystemClock.uptimeMillis() < end, problem)
            SystemClock.sleep(200)
        }
    }

    /** The newest line about this app in the phone's own log. Each starts with its time. */
    private fun lastVibration(usage: String): String = shell("dumpsys vibrator_manager").lines().map { it.trim() }
        .filter { "usage: $usage " in it && "uid=${Process.myUid()}," in it }.maxOrNull().orEmpty()

    private fun keys() = compose.onAllNodesWithContentDescription("Delete").fetchSemanticsNodes()

    private fun waitForKeys() = compose.waitUntil(40_000) { keys().isNotEmpty() && keyboard.covered > 0 }

    private fun press(vararg names: String) = names.forEach { compose.onNodeWithContentDescription(it).performClick() }
}
