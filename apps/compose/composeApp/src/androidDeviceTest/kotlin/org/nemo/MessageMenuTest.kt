package org.nemo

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
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.nemo.DisplayRow
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlin.test.fail

@RunWith(AndroidJUnit4::class)
class MessageMenuTest {
    @get:Rule
    val compose = createComposeRule()

    private lateinit var view: View

    @Test
    fun theKeyboardStaysOpenWhileReacting() {
        // An emulator may count as having a real keyboard, and then shows none on the screen.
        shell("settings put secure show_ime_with_hard_keyboard 1")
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
        openKeyboard()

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

    /** A phone that was just unlocked may close its first keyboard again. */
    private fun openKeyboard() {
        repeat(5) {
            compose.onNodeWithTag("field").performClick()
            compose.waitUntil(40_000) { keyboardHeight() > 0 }
            if (staysOpen()) return
        }
        fail("the keyboard does not stay open, in front: ${inFront()}")
    }

    private fun keyboardStaysOpen() {
        if (!staysOpen()) fail("the keyboard was closed, in front: ${inFront()}")
    }

    /** Looks longer than the phone takes to close it. */
    private fun staysOpen(): Boolean {
        val end = SystemClock.uptimeMillis() + 1_500
        while (SystemClock.uptimeMillis() < end) {
            if (keyboardHeight() == 0) return false
            Thread.sleep(50)
        }
        return true
    }

    private fun inFront(): List<String> = shell("dumpsys window").lines().filter { "mCurrentFocus" in it }.map { it.trim() }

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
