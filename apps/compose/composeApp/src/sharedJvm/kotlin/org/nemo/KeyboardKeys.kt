package org.nemo

import java.io.File
import java.text.BreakIterator
import java.util.Locale
import java.util.Properties

internal enum class KeyStyle(val label: String) { Tiles("Tiles"), Flat("Flat"), Floating("Floating") }

/** The letters are where Gboard has them. [held] is what a key offers when it is held. */
internal enum class KeyLanguage(
    val code: String,
    val label: String,
    val rows: List<String>,
    val held: Map<Char, String>,
    val stop: String,
) {
    English(
        "en",
        "English",
        listOf("qwertyuiop", "asdfghjkl", "zxcvbnm"),
        mapOf(
            'a' to "àáâäãå",
            'c' to "ç",
            'e' to "éèêë",
            'i' to "íìîï",
            'n' to "ñ",
            'o' to "óòôöõ",
            's' to "ß",
            'u' to "úùûü",
            'y' to "ýÿ",
        ),
        ".",
    ),
    Armenian("hy", "Հայերեն", listOf("էթփձջրչճժծ", "քոեռտըւիօպ", "ասդֆգհյկլխ", "զղցվբնմշ"), mapOf('ե' to "և"), "։"),
    Russian("ru", "Русский", listOf("йцукенгшщзх", "фывапролджэ", "ячсмитьбю"), mapOf('е' to "ё", 'ь' to "ъ"), "."),
}

/** What is typed in a field. It decides which keys there are around the space bar. */
internal enum class FieldUse { Message, Name, Passphrase, Link, Number }

/** Kept in a file of its own: the passphrase is typed before the vault is open. Nothing that was typed is stored. */
internal data class KeyboardPrefs(
    /** Otherwise only for the passphrase. */
    val everywhere: Boolean = true,
    val style: KeyStyle = KeyStyle.Tiles,
    val size: Float = 1f,
    val languages: Set<KeyLanguage> = KeyLanguage.entries.toSet(),
    val language: KeyLanguage = phoneLanguage(),
    val numberRow: Boolean = false,
    /** The arrow and the globe below the keys. */
    val bottomRow: Boolean = true,
    val vibration: Boolean = true,
) {
    /** In the order of the list, and never none. */
    fun toggled(language: KeyLanguage): KeyboardPrefs {
        val next = if (language in languages) languages - language else languages + language
        return if (next.isEmpty()) this else copy(languages = next, language = this.language.takeIf { it in next } ?: next.min())
    }

    fun nextLanguage(): KeyboardPrefs {
        val all = languages.sorted()
        return copy(language = all[(all.indexOf(language) + 1) % all.size])
    }

    companion object {
        val SIZES = 0.8f..1.3f
    }
}

private fun phoneLanguage(): KeyLanguage = KeyLanguage.entries.find { it.code == Locale.getDefault().language } ?: KeyLanguage.English

internal fun readKeyboardPrefs(file: File): KeyboardPrefs {
    val saved = Properties()
    runCatching { file.reader().use(saved::load) }
    val plain = KeyboardPrefs()
    fun flag(name: String, unset: Boolean) = saved.getProperty(name)?.toBooleanStrictOrNull() ?: unset
    val languages = saved.getProperty("languages")?.split(',')?.mapNotNull { code -> KeyLanguage.entries.find { it.code == code } }
        ?.toSet()?.ifEmpty { null } ?: plain.languages
    val language = KeyLanguage.entries.find { it.code == saved.getProperty("language") } ?: plain.language
    return KeyboardPrefs(
        // Up to 0.15.0 there was nothing but the chats to choose.
        everywhere = flag("inChats", plain.everywhere),
        style = KeyStyle.entries.find { it.name == saved.getProperty("style") } ?: plain.style,
        size = saved.getProperty("size")?.toFloatOrNull()?.takeIf { it in KeyboardPrefs.SIZES } ?: plain.size,
        languages = languages,
        language = language.takeIf { it in languages } ?: languages.min(),
        numberRow = flag("numberRow", plain.numberRow),
        bottomRow = flag("bottomRow", plain.bottomRow),
        // Up to 0.14.0 it had levels, and one of them was Off.
        vibration = if (saved.getProperty("vibration") == "Off") false else flag("vibration", plain.vibration),
    )
}

internal fun writeKeyboardPrefs(file: File, prefs: KeyboardPrefs) {
    val saved = Properties()
    saved["inChats"] = prefs.everywhere.toString()
    saved["style"] = prefs.style.name
    saved["size"] = prefs.size.toString()
    saved["languages"] = prefs.languages.sorted().joinToString(",") { it.code }
    saved["language"] = prefs.language.code
    saved["numberRow"] = prefs.numberRow.toString()
    saved["bottomRow"] = prefs.bottomRow.toString()
    saved["vibration"] = prefs.vibration.toString()
    runCatching {
        file.parentFile?.mkdirs()
        file.writer().use { saved.store(it, null) }
    }
}

internal enum class KeyPage { Letters, Symbols, MoreSymbols, Emoji }

internal enum class Shift { Off, Once, Locked }

internal enum class KeyJob { Type, Space, Shift, Delete, Page, Group, Language, Enter, Hide, Settings }

/**
 * One key. [text] is what it types, [held] what it offers when it is held, [hint] the small sign
 * in its corner, and [width] is 1 for a letter. [tools] are offered too, and the first one is
 * shown above the text.
 */
internal data class Key(
    val job: KeyJob,
    val text: String = "",
    val width: Float = 1f,
    val held: List<String> = emptyList(),
    val hint: String = "",
    val page: KeyPage = KeyPage.Letters,
    val tools: List<Key> = emptyList(),
) {
    val offers: List<Key> get() = held.map { Key(KeyJob.Type, it) } + tools
}

/** [indent] is the free room on each side, in letters. */
internal class KeyRow(val keys: List<Key>, val indent: Float = 0f, val digits: Boolean = false)

private const val DIGITS = "1234567890"
private const val STOP_HELD = "?!:;-'\"()/"
private const val LINK_STOP_HELD = ":-_/?=&#@"
private const val ARMENIAN_STOP_HELD = "՞՜՛՝.…?!-"

/** As on Gboard, holding the comma leads to these. */
private val COMMA_TOOLS = listOf(Key(KeyJob.Page, page = KeyPage.Emoji), Key(KeyJob.Settings))

private val SYMBOLS = listOf(DIGITS, "@#\$_&-+()/", "*\"':;!?")
private val MORE_SYMBOLS = listOf("~`|•√π÷×§∆", "£¢€¥^°={}\\", "%©®™✓[]")

/** Below the emoji: one sign for every group. */
internal fun emojiRow(): KeyRow = KeyRow(
    listOf(Key(KeyJob.Page, width = 1.5f)) + EMOJI_GROUPS.map { Key(KeyJob.Group, it.emoji.first()) } + Key(KeyJob.Delete, width = 1.5f),
)

internal fun keyRows(page: KeyPage, prefs: KeyboardPrefs, shift: Shift, use: FieldUse): List<KeyRow> {
    val language = prefs.language
    val digits = page == KeyPage.Letters && prefs.numberRow
    val letters = when (page) {
        KeyPage.Symbols -> symbolRows(SYMBOLS, KeyPage.MoreSymbols)
        KeyPage.MoreSymbols -> symbolRows(MORE_SYMBOLS, KeyPage.Symbols)
        else -> letterRows(language, shift != Shift.Off, digits)
    }
    return buildList {
        if (digits) add(KeyRow(typing(DIGITS), digits = true))
        addAll(letters)
        add(KeyRow(lastRow(page, language, use)))
    }
}

private fun typing(text: String): List<Key> = text.map { Key(KeyJob.Type, it.toString()) }

private fun letterRows(language: KeyLanguage, upper: Boolean, digits: Boolean): List<KeyRow> {
    val full = language.rows.maxOf { it.length }
    fun cased(text: String) = if (upper) text.uppercaseLetter() else text
    return language.rows.mapIndexed { i, row ->
        val keys = row.mapIndexed { place, letter ->
            val digit = if (i == 0 && !digits) DIGITS.getOrNull(place)?.toString() else null
            val more = language.held[letter].orEmpty().map { cased(it.toString()) }
            // What the corner shows is what holding gives: a letter of the language, or the digit. Accents come after it.
            val offers = if (language == KeyLanguage.English) listOfNotNull(digit) + more else more + listOfNotNull(digit)
            val hint = offers.firstOrNull()?.takeIf { it == digit || language != KeyLanguage.English }.orEmpty()
            Key(KeyJob.Type, cased(letter.toString()), held = offers, hint = hint)
        }
        val side = (full - row.length) / 2f
        if (i < language.rows.lastIndex) {
            KeyRow(keys, side)
        } else {
            KeyRow(listOf(Key(KeyJob.Shift, width = side)) + keys + Key(KeyJob.Delete, width = side))
        }
    }
}

/** `և` has no capital letter of its own: it would become two letters, and `ß` too. */
private fun String.uppercaseLetter(): String = uppercase(Locale.ROOT).takeIf { it.length == length } ?: this

private fun symbolRows(rows: List<String>, other: KeyPage): List<KeyRow> = listOf(
    KeyRow(typing(rows[0])),
    KeyRow(typing(rows[1])),
    KeyRow(listOf(Key(KeyJob.Page, width = 1.5f, page = other)) + typing(rows[2]) + Key(KeyJob.Delete, width = 1.5f)),
)

/** As wide as on Gboard: the space bar is four letters. */
private fun lastRow(page: KeyPage, language: KeyLanguage, use: FieldUse): List<Key> {
    val link = use == FieldUse.Link
    val stop = if (page == KeyPage.Letters && !link) language.stop else "."
    val held = when {
        link -> LINK_STOP_HELD
        stop == language.stop && language == KeyLanguage.Armenian -> ARMENIAN_STOP_HELD
        else -> STOP_HELD
    }
    val more = page == KeyPage.MoreSymbols
    val first = when {
        more -> "<"
        link && page == KeyPage.Letters -> "/"
        else -> ","
    }
    val tools = if (first == "," && (use == FieldUse.Message || use == FieldUse.Name)) COMMA_TOOLS else emptyList()
    return listOf(
        Key(KeyJob.Page, width = 1.5f, page = if (page == KeyPage.Letters) KeyPage.Symbols else KeyPage.Letters),
        Key(KeyJob.Type, first, tools = tools),
        Key(KeyJob.Language),
        Key(KeyJob.Space, " ", width = 4f),
        if (more) Key(KeyJob.Type, ">") else Key(KeyJob.Type, stop, held = held.map { it.toString() }),
        Key(KeyJob.Enter, width = 1.5f),
    )
}

/** How many chars the last sign before the cursor has. An emoji can have many. */
internal fun lastSignLength(before: String): Int {
    if (before.isEmpty()) return 0
    val signs = signsOf(before)
    return signs.last() - signs.previous()
}

internal fun firstSignLength(after: String): Int = if (after.isEmpty()) 0 else signsOf(after).next()

private fun signsOf(text: String) = BreakIterator.getCharacterInstance(Locale.ROOT).apply { setText(text) }
