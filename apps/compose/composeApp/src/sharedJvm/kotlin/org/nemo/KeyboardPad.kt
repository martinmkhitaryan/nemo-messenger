package org.nemo

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.PlatformTextInputMethodRequest
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.io.File
import kotlin.math.abs

private const val SHIFT_TWICE_MS = 300L
private const val HOLD_MS = 350L
private const val ERASE_MS = 50L

/** The text field that is in use, as a keyboard sees it. */
internal interface Typist {
    fun type(text: String)

    fun before(max: Int): String

    fun after(max: Int): String

    fun hasSelection(): Boolean

    /** Deletes [chars] before the cursor. */
    fun delete(chars: Int)

    /** Moves the cursor by [chars], to the left when it is negative. */
    fun moveCursor(chars: Int)

    /** A new line, or what the field does when it is done. */
    fun enter()
}

internal fun Typist.erase() {
    if (hasSelection()) return type("")
    val length = lastSignLength(before(64))
    if (length > 0) delete(length)
}

/** Moves the cursor over whole signs: never into the middle of an emoji. */
internal fun Typist.slide(signs: Int) = repeat(abs(signs)) {
    val chars = if (signs < 0) -lastSignLength(before(64)) else firstSignLength(after(64))
    if (chars != 0) moveCursor(chars)
}

@OptIn(ExperimentalComposeUiApi::class)
internal expect fun PlatformTextInputMethodRequest.typist(): Typist

/** Where the keyboard settings are, or null where Nemo has no keyboard of its own. */
internal expect fun keyboardPrefsFile(): File?

/** What a finger feels when it touches a key. */
internal expect fun vibrateKey()

/** Whether the phone lets anything vibrate, and the way to where that is changed. */
internal class PhoneVibration(val on: Boolean, val change: () -> Unit)

@Composable
internal expect fun rememberPhoneVibration(): PhoneVibration

/** Nemo's own keyboard: what it looks like, and the field it types into. */
internal class NemoKeyboard(
    prefs: KeyboardPrefs,
    private val clock: () -> Long = System::currentTimeMillis,
    private val save: (KeyboardPrefs) -> Unit = {},
) {
    var prefs by mutableStateOf(prefs)
        private set

    var typist by mutableStateOf<Typist?>(null)

    var use by mutableStateOf(FieldUse.Message)
        private set

    /** The color of the page around a keyboard that floats. */
    var behind by mutableStateOf(Color.Transparent)
        private set

    /** There is no way from a passphrase to the keyboard of the phone. */
    val secret: Boolean get() = use == FieldUse.Passphrase

    /** Chosen for this field only. */
    private var ownLanguage by mutableStateOf<KeyLanguage?>(null)

    /**
     * A passphrase has all languages: whoever turned one off could not get to the settings to
     * turn it on again. Links have English letters.
     */
    val shown: KeyboardPrefs
        get() = when (use) {
            FieldUse.Passphrase -> prefs.copy(languages = KeyLanguage.entries.toSet(), language = ownLanguage ?: prefs.language)
            FieldUse.Link -> prefs.copy(languages = prefs.languages + KeyLanguage.English, language = ownLanguage ?: KeyLanguage.English)
            else -> prefs
        }

    /** The phone's own keyboard was asked for. It stays until the field is left. */
    var phone by mutableStateOf(false)

    /** The keyboard settings are open above the field. It is still in use, and the keyboard comes back after them. */
    var settings by mutableStateOf(false)

    /** Leaves the field, and so closes the keyboard. */
    var hide: () -> Unit = {}

    /** Height of the screen that is covered, in pixels. */
    var covered by mutableIntStateOf(0)

    var page by mutableStateOf(KeyPage.Letters)
    var shift by mutableStateOf(Shift.Off)
    private var shiftAt = 0L

    fun change(next: KeyboardPrefs, keep: Boolean = true) {
        prefs = next
        if (keep) save(next)
    }

    fun start(typist: Typist, use: FieldUse, behind: Color = Color.Transparent) {
        this.typist = typist
        if (use != this.use) ownLanguage = null
        this.use = use
        this.behind = behind
        page = if (use == FieldUse.Number) KeyPage.Symbols else KeyPage.Letters
        shift = Shift.Off
    }

    /** The language of a passphrase is not kept: it would say something about it. */
    fun speak(language: KeyLanguage) {
        if (secret || use == FieldUse.Link) ownLanguage = language else change(prefs.copy(language = language))
    }

    fun press(key: Key) {
        when (key.job) {
            KeyJob.Type -> type(key.text)

            KeyJob.Space -> {
                type(" ")
                if (page != KeyPage.Emoji && use != FieldUse.Number) page = KeyPage.Letters
            }

            KeyJob.Shift -> {
                val now = clock()
                shift = when {
                    shift == Shift.Off -> Shift.Once
                    shift == Shift.Once && now - shiftAt < SHIFT_TWICE_MS -> Shift.Locked
                    else -> Shift.Off
                }
                shiftAt = now
            }

            KeyJob.Delete -> typist?.erase()

            KeyJob.Page -> page = key.page

            KeyJob.Language -> speak(shown.nextLanguage().language)

            KeyJob.Enter -> typist?.enter()

            KeyJob.Hide -> hide()

            KeyJob.Settings -> settings = true

            KeyJob.Group -> Unit
        }
    }

    fun type(text: String) {
        typist?.type(text)
        if (shift == Shift.Once) shift = Shift.Off
    }
}

/** A key and its place, in pixels. */
internal data class KeySpot(val key: Key, val left: Float, val top: Float, val width: Float, val height: Float) {
    val right get() = left + width
    val bottom get() = top + height

    fun isAt(other: KeySpot): Boolean = left == other.left && top == other.top

    fun isNear(x: Float, y: Float, reach: Float): Boolean = x in left - reach..right + reach && y in top - reach..bottom + reach
}

/** Sizes of a keyboard, in pixels. */
internal class KeySizes(
    val width: Float,
    val key: Float,
    val digits: Float,
    val gapX: Float,
    val gapY: Float,
    val sides: Float,
    val ends: Float,
)

internal fun placeKeys(rows: List<KeyRow>, sizes: KeySizes): List<KeySpot> {
    var top = sizes.ends
    return rows.flatMap { row ->
        val cell = (sizes.width - sizes.sides * 2 + sizes.gapX) / (row.keys.sumOf { it.width.toDouble() }.toFloat() + row.indent * 2)
        val height = if (row.digits) sizes.digits else sizes.key
        var left = sizes.sides + row.indent * cell
        val spots = row.keys.map { key ->
            KeySpot(key, left, top, key.width * cell - sizes.gapX, height).also { left += key.width * cell }
        }
        top += height + sizes.gapY
        spots
    }
}

/** The key at a place, or the nearest one: a finger between two keys means one of them. */
internal fun List<KeySpot>.nearest(x: Float, y: Float): KeySpot? {
    fun away(at: Float, from: Float, to: Float) = maxOf(from - at, at - to, 0f)
    return minByOrNull { away(y, it.top, it.bottom) * 1_000f + away(x, it.left, it.right) }
}

/** What a held key offers. [items] are from left to right, or from top to bottom when it is a [list]. */
internal class KeyMenu(
    val items: List<Key>,
    val left: Float,
    val top: Float,
    val itemWidth: Float,
    val itemHeight: Float,
    val list: Boolean,
) {
    fun at(x: Float, y: Float): Int = (if (list) (y - top) / itemHeight else (x - left) / itemWidth).toInt().coerceIn(items.indices)
}

internal class Touch(val id: Long, spot: KeySpot, val x: Float, val y: Float) {
    var spot by mutableStateOf(spot)
    var menu by mutableStateOf<KeyMenu?>(null)
    var choice by mutableIntStateOf(0)
    var moved = false
    var steps = 0
    var job: Job? = null
}

/** What the fingers do. [unit] is the width of one dp in pixels. */
internal class KeyTouches(private val scope: CoroutineScope, private val keyboard: NemoKeyboard, private val unit: Float) {
    var spots: List<KeySpot> = emptyList()
    var width = 0f

    /** How far from a key a finger still means it. */
    var reach = Float.POSITIVE_INFINITY
    var onGroup: (String) -> Unit = {}
    var onTap: () -> Unit = {}
    val touches = mutableStateListOf<Touch>()

    fun isDown(spot: KeySpot): Boolean = touches.any { it.spot.isAt(spot) }

    fun down(id: Long, x: Float, y: Float) {
        // With two thumbs the next key is often down before the last one is up.
        touches.toList().forEach(::finish)
        val spot = spots.nearest(x, y)?.takeIf { it.isNear(x, y, reach) } ?: return
        val touch = Touch(id, spot, x, y)
        touches += touch
        onTap()
        if (spot.key.job == KeyJob.Delete) keyboard.press(spot.key)
        touch.job = scope.launch {
            delay(HOLD_MS)
            held(touch)
        }
    }

    private suspend fun held(touch: Touch) {
        val key = touch.spot.key
        when {
            key.job == KeyJob.Delete -> while (true) {
                keyboard.press(key)
                delay(ERASE_MS)
            }

            key.job == KeyJob.Language -> {
                val languages = keyboard.shown.languages.sorted().map { it.label }
                val names = if (keyboard.secret) languages else languages + PHONE_KEYBOARD
                open(touch, names.map { Key(KeyJob.Language, it) }, list = true)
            }

            key.offers.isNotEmpty() && !touch.moved -> open(touch, key.offers, list = false)
        }
    }

    private fun open(touch: Touch, offers: List<Key>, list: Boolean) {
        val spot = touch.spot
        val itemWidth = if (list) 190 * unit else maxOf(spot.width, 34 * unit)
        val itemHeight = if (list) 48 * unit else 50 * unit
        val wide = if (list) itemWidth else itemWidth * offers.size
        val tall = if (list) itemHeight * offers.size else itemHeight
        // The first offer is right above the finger, so that holding a key is enough to get it.
        val turned = !list && spot.left + wide > width
        val left = (if (turned) spot.right - wide else spot.left).coerceIn(0f, maxOf(0f, width - wide))
        touch.choice = if (list) {
            offers.indexOfFirst { it.text == keyboard.shown.language.label }
        } else if (turned) {
            offers.lastIndex
        } else {
            0
        }
        touch.menu = KeyMenu(if (turned) offers.asReversed() else offers, left, spot.top - tall - 8 * unit, itemWidth, itemHeight, list)
        onTap()
    }

    fun move(id: Long, x: Float, y: Float) {
        val touch = touches.find { it.id == id } ?: return
        val far = maxOf(abs(x - touch.x), abs(y - touch.y)) > 10 * unit
        if (!far && !touch.moved) return
        touch.moved = true
        val menu = touch.menu
        when {
            menu != null -> touch.choice = menu.at(x, y)

            // Sliding on the space bar moves the cursor.
            touch.spot.key.job == KeyJob.Space -> {
                val steps = ((x - touch.x) / (9 * unit)).toInt()
                if (steps != touch.steps) keyboard.typist?.slide(steps - touch.steps)
                touch.steps = steps
            }

            touch.spot.key.job == KeyJob.Type -> spots.nearest(x, y)?.takeIf { it.key.job == KeyJob.Type }?.let { touch.spot = it }
        }
    }

    fun up(id: Long) {
        touches.find { it.id == id }?.let(::finish)
    }

    /** The system took the finger away, for example for the back gesture: nothing is typed. */
    fun cancel() {
        touches.forEach { it.job?.cancel() }
        touches.clear()
    }

    private fun finish(touch: Touch) {
        touch.job?.cancel()
        touches -= touch
        val key = touch.spot.key
        val menu = touch.menu
        when {
            menu != null && key.job == KeyJob.Language -> choose(menu.items[touch.choice].text)
            menu != null -> keyboard.press(menu.items[touch.choice])
            key.job == KeyJob.Delete -> Unit
            key.job == KeyJob.Space && touch.steps != 0 -> Unit
            key.job == KeyJob.Group -> onGroup(key.text)
            else -> keyboard.press(key)
        }
    }

    private fun choose(name: String) {
        val language = KeyLanguage.entries.find { it.label == name }
        if (language == null) keyboard.phone = true else keyboard.speak(language)
    }

    companion object {
        const val PHONE_KEYBOARD = "Phone keyboard"
    }
}
