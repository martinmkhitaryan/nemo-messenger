package org.nemo

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.ImageComposeScene
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.Density
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The fields outside the chat. Each opens Nemo's keyboard, with the keys for what is typed there. */
class EveryFieldTest {
    private val details = ChatDetailsState("ab".repeat(32), "0123 4567", "Bob", false, "Bob", 0UL, emptyList(), emptyMap(), false)

    private val pages = listOf<Triple<FieldUse, List<Offset>, @Composable () -> Unit>>(
        Triple(FieldUse.Link, listOf(Offset(200f, 322f))) { ConnectPage("https://chat.example.org", false, {}, {}) },
        Triple(FieldUse.Link, listOf(Offset(200f, 627f), Offset(200f, 164f), Offset(200f, 176f))) {
            SettingsPanel(connected("nemo:1:abc"), noActions(), beside = false)
        },
        Triple(FieldUse.Name, listOf(Offset(200f, 207f))) { details() },
        Triple(FieldUse.Number, listOf(Offset(200f, 282f), Offset(140f, 387f))) { details() },
        Triple(FieldUse.Link, listOf(Offset(100f, 530f), Offset(80f, 108f))) {
            val actions = NewChatActions({}, {}, {}, { NemoLink.Unusable("") }, {}, { _, _ -> }, {}, {}, {})
            NewChatPanel(AddState("nemo:1:abc", false, emptyMap(), "", false), actions, beside = false)
        },
    )

    @Composable
    private fun details() = ChatDetails(details, ChatDetailsActions({}, {}, {}, {}, {}, {}), beside = false)

    @Test
    fun everyFieldOpensNemosKeyboard() = pages.forEachIndexed { i, (use, clicks, page) ->
        assertEquals(use, opened(KeyboardPrefs(language = KeyLanguage.English), clicks, page), "page $i")
    }

    @Test
    fun turnedOffEveryFieldIsLeftToThePhone() = pages.forEachIndexed { i, (_, clicks, page) ->
        assertNull(opened(KeyboardPrefs(everywhere = false), clicks, page), "page $i")
    }

    /** Nemo cannot switch the phone's own vibration on, so the switch leads to where that is done. */
    @Test
    fun aPhoneWithoutVibrationTurnsTheSwitchOff() {
        val keyboard = NemoKeyboard(KeyboardPrefs(vibration = false))
        var opened = 0
        val height = 1000
        val scene = ImageComposeScene(400, height, Density(1f)) {
            NemoTheme(NemoThemeMode.Light, {}) {
                Column { KeyboardPage(keyboard, PhoneVibration(on = false) { opened++ }) }
            }
        }
        try {
            repeat(4) { scene.render(it * 16_000_000L) }
            // The last line of the last card.
            val line = (height - 1 downTo 0).first { y ->
                scene.sendPointerEvent(PointerEventType.Press, Offset(200f, y.toFloat()))
                scene.sendPointerEvent(PointerEventType.Release, Offset(200f, y.toFloat()))
                opened > 0
            }
            assertEquals(1, opened, "at $line")
            // It is on as soon as the phone allows it.
            assertTrue(keyboard.prefs.vibration)
        } finally {
            scene.close()
        }
    }

    @Test
    fun theSettingsHaveASwitchForEveryRow() {
        val keyboard = NemoKeyboard(KeyboardPrefs(language = KeyLanguage.English))
        val height = 1200
        val scene = ImageComposeScene(400, height, Density(1f)) {
            NemoTheme(NemoThemeMode.Light, {}) {
                Column { KeyboardPage(keyboard, PhoneVibration(on = true) {}) }
            }
        }
        try {
            fun draw() = repeat(4) { scene.render(it * 16_000_000L) }
            fun changes(prefs: KeyboardPrefs) = (height - 1 downTo 0 step 20).any { y ->
                keyboard.change(KeyboardPrefs(language = KeyLanguage.English))
                draw()
                scene.sendPointerEvent(PointerEventType.Press, Offset(200f, y.toFloat()))
                scene.sendPointerEvent(PointerEventType.Release, Offset(200f, y.toFloat()))
                keyboard.prefs == prefs
            }
            assertTrue(changes(KeyboardPrefs(language = KeyLanguage.English, bottomRow = false)))
            assertTrue(changes(KeyboardPrefs(language = KeyLanguage.English, numberRow = true)))
        } finally {
            scene.close()
        }
    }

    /** What the keyboard of a phone does with a field that has nothing else to do. */
    @Test
    fun doneClosesTheKeyboard() {
        val keyboard = NemoKeyboard(KeyboardPrefs(language = KeyLanguage.English))
        val scene = ImageComposeScene(390, 800, Density(1f)) {
            NemoTheme(NemoThemeMode.Light, {}) {
                CompositionLocalProvider(LocalNemoKeyboard provides keyboard) {
                    KeyboardSurface(Modifier.fillMaxSize()) {
                        val field = remember { FocusRequester() }
                        NemoKeys(FieldUse.Name) {
                            BasicTextField(
                                "",
                                {},
                                Modifier.focusRequester(field),
                                singleLine = true,
                                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                            )
                        }
                        LaunchedEffect(Unit) { field.requestFocus() }
                    }
                }
            }
        }
        try {
            var at = 0L
            fun rest() = repeat(30) { scene.render(at++ * 16_000_000) }
            rest()
            assertNotNull(keyboard.typist).enter()
            rest()
            assertNull(keyboard.typist)
        } finally {
            scene.close()
        }
    }

    /** Above the passphrase there is no way to anything else, and addresses and numbers have no emoji. */
    @Test
    fun onlyTextHasMoreOnTheComma() {
        for (use in FieldUse.entries) {
            val keys = listOf(KeyPage.Letters, KeyPage.Symbols).flatMap { keyRows(it, KeyboardPrefs(), Shift.Off, use) }.flatMap { it.keys }
            val more = keys.filter { it.tools.isNotEmpty() }.map { it.text }
            assertEquals(if (use == FieldUse.Message || use == FieldUse.Name) listOf(",", ",") else emptyList(), more, "$use")
            assertTrue(keys.none { it.job == KeyJob.Page && it.page == KeyPage.Emoji })
        }
    }

    @Test
    fun holdingGivesWhatTheCornerShows() {
        for (language in KeyLanguage.entries) {
            val keys = keyRows(KeyPage.Letters, KeyboardPrefs(language = language), Shift.Off, FieldUse.Message).flatMap { it.keys }
            keys.filter { it.hint.isNotEmpty() }.forEach { assertEquals(it.hint, it.held.first(), it.text) }
        }
    }

    /** As wide as on Gboard, whatever is around it. */
    @Test
    fun theSpaceBarIsAsWideAsFourLetters() {
        for (use in FieldUse.entries) {
            for (page in listOf(KeyPage.Letters, KeyPage.Symbols, KeyPage.MoreSymbols)) {
                val keys = keyRows(page, KeyboardPrefs(language = KeyLanguage.English), Shift.Off, use).last().keys
                assertEquals(4f, keys.single { it.job == KeyJob.Space }.width)
                assertEquals(10f, keys.sumOf { it.width.toDouble() }.toFloat(), 0.001f, "$use $page")
            }
        }
    }

    /** What Nemo's keyboard is open for, or null. */
    private fun opened(prefs: KeyboardPrefs, clicks: List<Offset>, page: @Composable () -> Unit): FieldUse? {
        val keyboard = NemoKeyboard(prefs)
        val scene = ImageComposeScene(400, 900) {
            NemoTheme(NemoThemeMode.Light, onModeChange = {}) {
                CompositionLocalProvider(LocalNemoKeyboard provides keyboard) { KeyboardSurface(Modifier.fillMaxSize()) { page() } }
            }
        }
        var at = 0L
        fun rest() = repeat(40) { scene.render(at++ * 16_000_000) }
        try {
            rest()
            for (spot in clicks) {
                scene.sendPointerEvent(PointerEventType.Press, spot)
                scene.sendPointerEvent(PointerEventType.Release, spot)
                rest()
            }
            return keyboard.use.takeIf { keyboard.typist != null }
        } finally {
            scene.close()
        }
    }
}
