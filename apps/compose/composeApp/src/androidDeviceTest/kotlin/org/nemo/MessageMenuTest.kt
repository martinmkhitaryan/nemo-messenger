package org.nemo

import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.view.View
import android.view.WindowInsets
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.nemo.DisplayRow
import kotlin.test.assertEquals
import kotlin.test.assertTrue

@RunWith(AndroidJUnit4::class)
class MessageMenuTest {
    @get:Rule
    val compose = createComposeRule()

    private lateinit var view: View

    @Test
    fun theKeyboardStaysOpenWhileReacting() {
        // An emulator may count as having a real keyboard, and then shows none on the screen.
        val done = InstrumentationRegistry.getInstrumentation().uiAutomation
            .executeShellCommand("settings put secure show_ime_with_hard_keyboard 1")
        ParcelFileDescriptor.AutoCloseInputStream(done).use { it.readBytes() }
        val reactions = mutableListOf<String>()
        compose.setContent {
            view = LocalView.current
            NemoTheme(NemoThemeMode.Light, onModeChange = {}) {
                Column(Modifier.fillMaxSize().imePadding(), verticalArrangement = Arrangement.Bottom) {
                    MessageBubble(
                        row = hello,
                        mine = false,
                        status = null,
                        clusteredAbove = false,
                        clusteredBelow = false,
                        onDelete = {},
                        onSave = {},
                        onQuickReact = { reactions += it.emoji },
                    )
                    BasicTextField("", {}, Modifier.fillMaxWidth().testTag("field"))
                }
            }
        }
        compose.onNodeWithTag("field").performClick()
        compose.waitUntil(40_000) { keyboardHeight() > 0 }
        keyboardStaysOpen()

        compose.onNodeWithText("Hello").performClick()
        compose.onNodeWithText("Reply").assertIsDisplayed()
        keyboardStaysOpen()
        val last = compose.onNodeWithText("Delete").fetchSemanticsNode()
        val menuEnd = last.positionOnScreen.y + last.size.height
        assertTrue(menuEnd <= view.rootView.height - keyboardHeight(), "the keyboard covers the menu")

        compose.onNodeWithText("👍").performClick()
        compose.onNodeWithText("Reply").assertDoesNotExist()
        assertEquals(listOf("👍"), reactions)
        keyboardStaysOpen()
        compose.onNodeWithTag("field").assertIsFocused()
    }

    /** Longer than the phone takes to close it. */
    private fun keyboardStaysOpen() {
        val end = SystemClock.uptimeMillis() + 1_500
        while (SystemClock.uptimeMillis() < end) {
            assertTrue(keyboardHeight() > 0, "the keyboard was closed")
            Thread.sleep(50)
        }
    }

    private fun keyboardHeight(): Int = compose.runOnUiThread {
        val insets = view.rootWindowInsets
        if (insets.isVisible(WindowInsets.Type.ime())) insets.getInsets(WindowInsets.Type.ime()).bottom else 0
    }

    private companion object {
        val hello = DisplayRow(
            convId = "c",
            convSeq = 1UL,
            text = "Hello",
            sentAt = 1UL,
            fileName = "",
            fileMime = "",
            fileBytes = byteArrayOf(),
            fetchToken = "",
            kind = "text",
            emoji = "",
            target = 0UL,
            hidden = false,
            displayedAt = 1UL,
            outgoing = false,
            senderId = "",
            senderName = "",
            replyTo = 0UL,
        )
    }
}
