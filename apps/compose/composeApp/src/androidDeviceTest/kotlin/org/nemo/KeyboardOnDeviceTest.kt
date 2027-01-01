package org.nemo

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
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import kotlin.test.assertEquals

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

    private fun keys() = compose.onAllNodesWithContentDescription("Delete").fetchSemanticsNodes()

    private fun waitForKeys() = compose.waitUntil(40_000) { keys().isNotEmpty() && keyboard.covered > 0 }

    private fun press(vararg names: String) = names.forEach { compose.onNodeWithContentDescription(it).performClick() }
}
