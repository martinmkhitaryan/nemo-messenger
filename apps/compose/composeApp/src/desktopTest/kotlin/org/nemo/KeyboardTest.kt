package org.nemo

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.ImageComposeScene
import androidx.compose.ui.InternalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.PointerId
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.scene.ComposeScenePointer
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellableContinuation
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Delay
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.InternalCoroutinesApi
import kotlinx.coroutines.Runnable
import java.io.File
import java.util.PriorityQueue
import kotlin.coroutines.CoroutineContext
import kotlin.math.roundToInt
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

class KeyboardTest {
    private fun signs(prefs: KeyboardPrefs, shift: Shift = Shift.Off): Set<String> =
        listOf(KeyPage.Letters, KeyPage.Symbols, KeyPage.MoreSymbols).flatMap { keyRows(it, prefs, shift, FieldUse.Passphrase) }
            .flatMap { it.keys }.flatMap { it.held + it.text }.toSet()

    @Test
    fun everyLetterOfEveryLanguageCanBeTyped() {
        val alphabets = mapOf(
            KeyLanguage.English to ('a'..'z'),
            KeyLanguage.Armenian to ('\u0561'..'\u0587'),
            KeyLanguage.Russian to ('а'..'я') + 'ё',
        )
        for ((language, letters) in alphabets) {
            val prefs = KeyboardPrefs(language = language)
            assertEquals(emptyList(), letters.map { it.toString() } - signs(prefs), language.label)
            // և has no capital letter.
            val capitals = letters.filter { it != '\u0587' }.map { it.uppercase() }
            assertEquals(emptyList(), capitals - signs(prefs, Shift.Once), language.label)
        }
    }

    /** A passphrase that was made on another keyboard can have any of these. */
    @Test
    fun everySignOfAComputerKeyboardCanBeTyped() {
        val prefs = KeyboardPrefs(language = KeyLanguage.English)
        val typed = signs(prefs) + signs(prefs, Shift.Once)
        assertEquals(emptyList(), (' '..'~').map { it.toString() } - typed)
    }

    @Test
    fun theDigitsAreOnTheFirstRow() {
        for (language in KeyLanguage.entries) {
            val first = keyRows(KeyPage.Letters, KeyboardPrefs(language = language), Shift.Off, FieldUse.Message).first()
            val digits = first.keys.flatMap { it.held }.filter { it[0].isDigit() }
            assertEquals("1234567890", digits.joinToString(""), language.label)
        }
    }

    @Test
    fun theNumberRowIsOffUntilItIsTurnedOn() {
        for (language in KeyLanguage.entries) {
            for (use in FieldUse.entries) {
                val plain = KeyboardPrefs(language = language)
                fun rows(prefs: KeyboardPrefs) = keyRows(KeyPage.Letters, prefs, Shift.Off, use).count { it.digits }
                assertEquals(listOf(0, 1), listOf(rows(plain), rows(plain.copy(numberRow = true))), "${language.label} $use")
            }
        }
    }

    @Test
    fun everyEmojiIsOneSignAndIsThereOnce() {
        val all = EMOJI_GROUPS.flatMap { it.emoji }
        assertEquals(all.distinct(), all)
        assertEquals(emptyList(), all.filter { lastSignLength(it) != it.length || firstSignLength(it) != it.length })
    }

    @Test
    fun settingsAreKept() {
        val file = File.createTempFile("keyboard", null)
        try {
            val prefs = KeyboardPrefs(
                everywhere = false,
                style = KeyStyle.Floating,
                size = 1.15f,
                languages = setOf(KeyLanguage.Russian, KeyLanguage.Armenian),
                language = KeyLanguage.Russian,
                numberRow = true,
                bottomRow = false,
                vibration = false,
            )
            writeKeyboardPrefs(file, prefs)
            assertEquals(prefs, readKeyboardPrefs(file))
            file.writeText("size=90\nlanguages=xx\nstyle=\nvibration=3")
            assertEquals(KeyboardPrefs(), readKeyboardPrefs(file))
            // The levels of 0.13.0 to 0.14.0.
            for ((level, on) in listOf("Off" to false, "Light" to true, "Medium" to true, "Strong" to true)) {
                file.writeText("vibration=$level")
                assertEquals(on, readKeyboardPrefs(file).vibration, level)
            }
        } finally {
            file.delete()
        }
        assertTrue(readKeyboardPrefs(file).everywhere)
    }

    @Test
    fun oneLanguageAlwaysStays() {
        val one = KeyboardPrefs(languages = setOf(KeyLanguage.Russian), language = KeyLanguage.Russian)
        assertEquals(one, one.toggled(KeyLanguage.Russian))
        assertEquals(one, one.nextLanguage())
        val two = one.toggled(KeyLanguage.English)
        assertEquals(KeyLanguage.English, two.nextLanguage().language)
        assertEquals(KeyLanguage.English, two.toggled(KeyLanguage.Russian).language)
    }

    @Test
    fun typesIntoAField() = bench {
        type("h")
        tap(KeyJob.Shift)
        type("I", "j")
        tap(KeyJob.Delete)
        tap(KeyJob.Space)
        type("n", "o")
        text("hI no")
    }

    @Test
    fun shiftTwiceKeepsCapitals() = bench {
        tap(KeyJob.Shift)
        tap(KeyJob.Shift)
        assertEquals(Shift.Locked, keyboard.shift)
        type("A", "B")
        tap(KeyJob.Shift)
        type("c")
        text("ABc")
    }

    @Test
    fun holdingAKeyGivesItsOtherSign() = bench(KeyboardPrefs(language = KeyLanguage.Armenian)) {
        val key = spot("ե")
        down(1, key)
        rest(500)
        up(1)
        text("և")
    }

    @Test
    fun holdingTheCommaLeadsToEmojiAndToTheSettings() = bench {
        type(",")
        text(",")
        val comma = spot(",")
        down(1, comma)
        rest(500)
        up(1)
        assertEquals(KeyPage.Emoji, keyboard.page)
        keyboard.page = KeyPage.Letters
        rest(40)
        down(1, comma)
        rest(500)
        move(1, comma, comma.width, up = 54f)
        up(1)
        rest(700)
        assertTrue(keyboard.settings)
        assertEquals(0, keyboard.covered)
        assertEquals(HEIGHT, room)
        keyboard.settings = false
        rest(700)
        assertEquals(HEIGHT - keyboard.covered, room)
        assertTrue(room < HEIGHT)
        type("b")
        text(",b")
        // The arrow back. On a computer, unlike on a phone, it takes the field out of use.
        keyboard.settings = true
        rest(700)
        tapPage(28f, 34f)
        assertFalse(keyboard.settings)
    }

    @Test
    fun anEmojiIsDeletedAsAWhole() = bench {
        type("a")
        keyboard.type("👍")
        keyboard.type("❤️")
        keyboard.type("👨‍👩‍👧")
        tap(KeyJob.Delete)
        text("a👍❤️")
        tap(KeyJob.Delete)
        text("a👍")
        tap(KeyJob.Delete)
        text("a")
    }

    @Test
    fun holdingDeleteClearsEverything() = bench {
        keyboard.type("a longer text 👍")
        down(1, spot(KeyJob.Delete))
        rest(1_600)
        up(1)
        text("")
    }

    /** The second thumb is often down before the first one is up. */
    @Test
    fun twoThumbsLoseNoLetter() = bench {
        down(1, spot("n"))
        down(2, spot("e"))
        up(1)
        down(1, spot("m"))
        up(2)
        up(1)
        text("nem")
    }

    @Test
    fun slidingOnTheSpaceBarMovesTheCursor() = bench {
        keyboard.type("ab👍")
        val space = spot(KeyJob.Space)
        down(1, space)
        move(1, space, -30f)
        up(1)
        type("x")
        text("xab👍")
    }

    @Test
    fun theFieldKeepsItsPlaceAboveTheKeyboard() = bench {
        assertEquals(HEIGHT - keyboard.covered, room)
        for (page in KeyPage.entries) {
            val before = keyboard.covered
            keyboard.page = page
            rest(60)
            assertEquals(before, keyboard.covered, page.name)
        }
        focus(false)
        rest(340)
        assertNull(keyboard.typist)
        assertEquals(HEIGHT, room)
        assertEquals(0, keyboard.covered)
    }

    @Test
    fun itNeverCoversMoreThanHalf() {
        for (style in KeyStyle.entries) {
            for (language in KeyLanguage.entries) {
                bench(KeyboardPrefs(style = style, language = language, size = 1.3f, numberRow = true), height = 480) {
                    assertTrue(keyboard.covered <= 241, "$style $language ${keyboard.covered}")
                }
            }
        }
    }

    @Test
    fun theKeysAreAwayFromTheEdgeOfThePhone() {
        for (style in KeyStyle.entries) {
            val prefs = KeyboardPrefs(style = style, language = KeyLanguage.English)
            bench(prefs, height = 850) { assertEquals(60, keyboard.covered - spots().last().bottom.roundToInt(), "$style") }
            // Without the arrow and the globe, the last keys are where those were.
            bench(prefs.copy(bottomRow = false), height = 850) {
                assertTrue(keyboard.covered - spots().last().bottom.roundToInt() in 1..20, "$style")
                tap(KeySpot(Key(KeyJob.Space), WIDTH / 2f, keyboard.covered - 30f, 0f, 0f))
                text(" ")
            }
        }
    }

    /** At the same places as for Gboard. Between them nothing happens: that is where a swipe goes home. */
    @Test
    fun belowTheKeysAreAnArrowAndAGlobe() = bench(height = 850) {
        fun tapAt(x: Float) = tap(KeySpot(Key(KeyJob.Hide), x, keyboard.covered - 24f, 0f, 0f))
        tapAt(WIDTH - 43f)
        assertEquals(KeyLanguage.Armenian, keyboard.shown.language)
        tapAt(WIDTH / 2f)
        text("")
        assertNotNull(keyboard.typist)
        tapAt(43f)
        rest(340)
        assertNull(keyboard.typist)
        assertEquals(0, keyboard.covered)
    }

    /** An address needs these, and no other alphabet. */
    @Test
    fun aLinkHasItsOwnKeys() = bench(KeyboardPrefs(language = KeyLanguage.Armenian), use = FieldUse.Link) {
        type("n", "/", ".")
        down(1, spot("."))
        rest(500)
        up(1)
        text("n/.:")
        assertEquals(KeyLanguage.Armenian, keyboard.prefs.language)
        tap(KeyJob.Enter)
        assertEquals(1, done)
    }

    @Test
    fun aNumberStartsWithTheDigits() = bench(use = FieldUse.Number) {
        assertEquals(KeyPage.Symbols, keyboard.page)
    }

    @Test
    fun theTouchedKeyLightsUp() {
        for (use in listOf(FieldUse.Message, FieldUse.Passphrase)) {
            bench(use = use) {
                val before = picture()
                down(1, spot("k"))
                rest(100)
                assertFalse(before.contentEquals(picture()))
                up(1)
                text("k")
            }
        }
    }

    @Test
    fun aPassphraseIsSentWithTheArrow() = bench(use = FieldUse.Passphrase) {
        type("b", "a")
        tap(KeyJob.Enter)
        assertEquals(1, done)
        text("ba")
    }

    @Test
    fun aChatCanUseThePhonesKeyboard() = bench {
        down(1, spot(KeyJob.Language))
        rest(500)
        move(1, spot(KeyJob.Language), 0f, up = 54f)
        up(1)
        rest(340)
        assertNull(keyboard.typist)
        assertEquals(HEIGHT, room)
        // The next time it is Nemo's keyboard again.
        focus(false)
        rest(100)
        focus(true)
        rest(340)
        assertNotNull(keyboard.typist)
    }

    /** The same way as in a chat only changes the language there. */
    @Test
    fun aPassphraseHasNoWayToAnotherKeyboard() = bench(use = FieldUse.Passphrase) {
        down(1, spot(KeyJob.Language))
        rest(500)
        move(1, spot(KeyJob.Language), 0f, up = 54f)
        up(1)
        rest(340)
        assertEquals(KeyLanguage.Russian, keyboard.shown.language)
        assertFalse(keyboard.phone)
        // Not even when a chat asked for it just before.
        keyboard.phone = true
        rest(340)
        assertNotNull(keyboard.typist)
        type("ж")
        text("ж")
    }

    /** The settings are behind the passphrase, so a language that is turned off must be there too. */
    @Test
    fun aPassphraseHasEveryLanguage() {
        val english = KeyboardPrefs(languages = setOf(KeyLanguage.English), language = KeyLanguage.English)
        bench(english, use = FieldUse.Passphrase) {
            tap(KeyJob.Language)
            type("է")
            tap(KeyJob.Language)
            type("ю")
            tap(KeyJob.Language)
            type("z")
            text("էюz")
            assertEquals(english, keyboard.prefs)
        }
        bench(english) {
            tap(KeyJob.Language)
            type("z")
            text("z")
        }
    }

    @Test
    fun turnedOffItIsOnlyForThePassphrase() {
        val off = KeyboardPrefs(everywhere = false)
        bench(off) { assertNull(keyboard.typist) }
        bench(off, use = FieldUse.Passphrase) { assertNotNull(keyboard.typist) }
    }

    private fun bench(
        prefs: KeyboardPrefs = KeyboardPrefs(language = KeyLanguage.English),
        use: FieldUse = FieldUse.Message,
        height: Int = HEIGHT,
        steps: Bench.() -> Unit,
    ) {
        val bench = Bench(prefs, use, height)
        try {
            bench.focus(true)
            bench.rest(260)
            bench.steps()
        } finally {
            bench.close()
        }
    }

    private companion object {
        const val WIDTH = 390
        const val HEIGHT = 800
        const val FRAME_MS = 16L
    }

    /** Time passes only when the test lets it: a slow computer must not turn a tap into holding a key. */
    @OptIn(InternalCoroutinesApi::class, ExperimentalCoroutinesApi::class)
    private class TestClock :
        CoroutineDispatcher(),
        Delay {
        private class Task(val at: Long, val order: Int, val run: () -> Unit)

        var now = 0L
            private set
        private var added = 0
        private val tasks = PriorityQueue<Task>(compareBy({ it.at }, { it.order }))

        private fun add(at: Long, run: () -> Unit) {
            tasks += Task(at, added++, run)
        }

        override fun dispatch(context: CoroutineContext, block: Runnable) = add(now, block::run)

        override fun scheduleResumeAfterDelay(timeMillis: Long, continuation: CancellableContinuation<Unit>) =
            add(now + timeMillis) { with(continuation) { resumeUndispatched(Unit) } }

        fun pass(ms: Long) {
            val end = now + ms
            while (true) {
                val next = tasks.peek()?.takeIf { it.at <= end } ?: break
                tasks.remove(next)
                now = maxOf(now, next.at)
                next.run()
            }
            now = end
        }
    }

    /** One text field on a phone, typed into with fingers. */
    @OptIn(ExperimentalComposeUiApi::class, InternalComposeUiApi::class)
    private class Bench(prefs: KeyboardPrefs, private val use: FieldUse, private val height: Int) {
        private val clock = TestClock()
        val keyboard = NemoKeyboard(prefs, clock = { clock.now })
        var room = 0
        var done = 0
        private val action = if (use == FieldUse.Message) ImeAction.Default else ImeAction.Go
        private var written by mutableStateOf("")
        private val field = FocusRequester()
        private val other = FocusRequester()
        private val fingers = sortedMapOf<Long, Offset>()
        private val scene = ImageComposeScene(WIDTH, height, Density(1f), coroutineContext = clock) {
            NemoTheme(NemoThemeMode.Dark, onModeChange = {}) {
                CompositionLocalProvider(LocalNemoKeyboard provides keyboard) {
                    KeyboardSurface(Modifier.fillMaxSize()) {
                        Column(Modifier.fillMaxSize().onSizeChanged { room = it.height }) {
                            NemoKeys(use) {
                                BasicTextField(
                                    written,
                                    { written = it },
                                    Modifier.focusRequester(field),
                                    singleLine = use != FieldUse.Message,
                                    keyboardOptions = KeyboardOptions(imeAction = action),
                                    keyboardActions = KeyboardActions { done++ },
                                )
                            }
                            Box(Modifier.focusRequester(other)) { BasicTextField("", {}) }
                        }
                        KeyboardSettings()
                    }
                }
            }
        }

        fun focus(here: Boolean) {
            rest(40)
            if (here) field.requestFocus() else other.requestFocus()
        }

        fun rest(ms: Long) {
            val end = clock.now + ms
            do {
                clock.pass(FRAME_MS)
                scene.render(clock.now * 1_000_000)
            } while (clock.now < end)
        }

        fun picture(): ByteArray = scene.render(clock.now * 1_000_000).encodeToData()!!.bytes

        fun spots(): List<KeySpot> = with(Density(1f)) {
            val look = lookOf(keyboard.prefs.style)
            val letters = keyRows(KeyPage.Letters, keyboard.shown, keyboard.shift, use)
            placeKeys(letters, sizesOf(look, keyboard.shown, letters, WIDTH.toFloat(), (height / 2).dp.toPx()))
        }

        fun spot(text: String) = spots().first { it.key.text == text }

        fun spot(job: KeyJob) = spots().first { it.key.job == job }

        fun down(id: Long, spot: KeySpot) {
            fingers[id] = Offset(spot.left + spot.width / 2, height - keyboard.covered + spot.top + spot.height / 2)
            send(PointerEventType.Press, null)
        }

        fun move(id: Long, spot: KeySpot, by: Float, up: Float = 0f) {
            val from = Offset(spot.left + spot.width / 2, height - keyboard.covered + spot.top + spot.height / 2)
            for (step in 1..10) {
                fingers[id] = from + Offset(by, -up) * (step / 10f)
                send(PointerEventType.Move, null)
            }
        }

        fun up(id: Long) {
            send(PointerEventType.Release, id)
            fingers.remove(id)
        }

        private fun send(type: PointerEventType, lifted: Long?) {
            val all = fingers.map { (id, at) -> ComposeScenePointer(PointerId(id), at, pressed = id != lifted, type = PointerType.Touch) }
            scene.sendPointerEvent(type, all)
            rest(20)
        }

        fun tapPage(x: Float, y: Float) {
            fingers[1] = Offset(x, y)
            send(PointerEventType.Press, null)
            up(1)
        }

        fun tap(spot: KeySpot) {
            down(1, spot)
            up(1)
        }

        fun tap(job: KeyJob) = tap(spot(job))

        fun type(vararg keys: String) = keys.forEach { tap(spot(it)) }

        fun text(expected: String) {
            rest(40)
            assertEquals(expected, written)
        }

        fun close() = scene.close()
    }
}
