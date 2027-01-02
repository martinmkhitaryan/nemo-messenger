package org.nemo

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowForward
import androidx.compose.material.icons.automirrored.filled.KeyboardReturn
import androidx.compose.material.icons.automirrored.outlined.Backspace
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.outlined.EmojiEmotions
import androidx.compose.material.icons.outlined.Language
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.focus.FocusManager
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.path
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.changedToDown
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.InterceptPlatformTextInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.PlatformTextInputInterceptor
import androidx.compose.ui.platform.SoftwareKeyboardController
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

private const val SLIDE_MS = 180

/** From one field to the next there is a moment without any field. */
private const val LEFT_MS = 80L

/** More of the screen is never covered, also when the phone is turned or the keys are large. */
private const val MOST_OF_SCREEN = 0.5f

/** From the lowest keys to the edge of the screen, as in Gboard. Less where the screen is low. */
private val BELOW_KEYS = 60.dp
private const val BELOW_KEYS_SHARE = 0.19f

/** The lowest part of that, where Android has an arrow and a globe for other keyboards. */
private val EDGE = 48.dp

@Composable
private fun phoneBar(): Dp = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()

/** The three buttons of a phone fill all of it. */
@Composable
internal fun roomForBottomRow(): Boolean = phoneBar() < EDGE

/** Null where Nemo has no keyboard of its own. */
internal val LocalNemoKeyboard = staticCompositionLocalOf<NemoKeyboard?> { null }

internal class KeyLook(
    val key: Dp,
    val gapX: Dp,
    val gapY: Dp,
    val sides: Dp,
    val ends: Dp,
    val shape: Shape,
    val tiles: Boolean,
    val floating: Boolean,
)

internal fun lookOf(style: KeyStyle): KeyLook = when (style) {
    KeyStyle.Tiles -> KeyLook(44.dp, 5.dp, 9.dp, 4.dp, 8.dp, RoundedCornerShape(8.dp), tiles = true, floating = false)
    KeyStyle.Flat -> KeyLook(48.dp, 2.dp, 4.dp, 4.dp, 6.dp, RoundedCornerShape(12.dp), tiles = false, floating = false)
    KeyStyle.Floating -> KeyLook(42.dp, 5.dp, 8.dp, 8.dp, 10.dp, CircleShape, tiles = true, floating = true)
}

private val ShiftIcon = ImageVector.Builder("Shift", 24.dp, 24.dp, 24f, 24f).path(
    stroke = SolidColor(Color.Black),
    strokeLineWidth = 2f,
    strokeLineJoin = StrokeJoin.Round,
) {
    moveTo(12f, 4f)
    lineTo(4f, 12.5f)
    horizontalLineTo(8.5f)
    verticalLineTo(19f)
    horizontalLineTo(15.5f)
    verticalLineTo(12.5f)
    horizontalLineTo(20f)
    close()
}.build()

/** The app, and Nemo's keyboard below it while a field of [NemoKeys] is in use. */
@Composable
internal fun KeyboardSurface(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val given = LocalNemoKeyboard.current
    val keyboard = given ?: remember {
        keyboardPrefsFile()?.let { file -> NemoKeyboard(readKeyboardPrefs(file)) { writeKeyboardPrefs(file, it) } }
    }
    Surface(modifier) {
        if (keyboard == null) {
            content()
        } else {
            CompositionLocalProvider(LocalNemoKeyboard provides keyboard) { AboveKeyboard(keyboard, content) }
        }
    }
}

@Composable
private fun AboveKeyboard(keyboard: NemoKeyboard, content: @Composable () -> Unit) {
    var shown by remember { mutableStateOf(false) }
    val wanted = keyboard.typist != null && !keyboard.settings
    LaunchedEffect(wanted) {
        if (!wanted) delay(LEFT_MS)
        shown = wanted
    }
    val rise = animateFloatAsState(if (shown) 1f else 0f, tween(SLIDE_MS), label = "keyboard")
    var height by remember { mutableIntStateOf(0) }
    val covered = if (shown) height else 0
    SideEffect { keyboard.covered = covered }
    val bars = WindowInsets.navigationBars
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val most = maxHeight * MOST_OF_SCREEN
        Box(
            Modifier.fillMaxSize().layout { measurable, constraints ->
                // The app keeps its own room for the bar of the system, which the keyboard covers.
                val cut = ((height * rise.value).roundToInt() - bars.getBottom(this)).coerceIn(0, constraints.maxHeight)
                val room = constraints.copy(minHeight = constraints.maxHeight - cut, maxHeight = constraints.maxHeight - cut)
                val app = measurable.measure(room)
                layout(constraints.maxWidth, constraints.maxHeight) { app.place(0, 0) }
            },
        ) { content() }
        if (shown || rise.value > 0f) {
            val focus = LocalFocusManager.current
            SideEffect { keyboard.hide = { focus.clearFocus() } }
            NemoBackHandler(enabled = shown) { focus.clearFocus() }
            KeyboardPanel(
                keyboard,
                most,
                Modifier
                    .align(Alignment.BottomCenter)
                    .onSizeChanged { height = it.height }
                    .offset { IntOffset(0, (height * (1f - rise.value)).roundToInt()) },
            )
        }
    }
}

/**
 * A text [field] that is typed with Nemo's keyboard: always when it is a passphrase, else
 * unless the user wants the one of the phone. Every field of the app is in one of these.
 * [behind] is the color of its page.
 */
@OptIn(ExperimentalComposeUiApi::class)
@Composable
internal fun NemoKeys(use: FieldUse, behind: Color = pageOf(use), field: @Composable () -> Unit) {
    val keyboard = LocalNemoKeyboard.current ?: return field()
    val own = use == FieldUse.Passphrase || (keyboard.prefs.everywhere && !keyboard.phone)
    val focus = LocalFocusManager.current
    val phones = LocalSoftwareKeyboardController.current
    val controller = remember(focus, phones) { KeysController(focus, phones) }
    SideEffect { controller.own = own }
    val interceptor = remember(keyboard, own, use, behind) {
        PlatformTextInputInterceptor { request, phone ->
            if (own) {
                val typist = request.typist()
                keyboard.start(typist, use, behind)
                try {
                    awaitCancellation()
                } finally {
                    if (keyboard.typist === typist) keyboard.typist = null
                }
            } else {
                // The switch for this is in the settings, which the phone's keyboard must not cover.
                snapshotFlow { keyboard.settings }.first { !it }
                try {
                    phone.startInputMethod(request)
                } finally {
                    keyboard.phone = false
                }
            }
        }
    }
    InterceptPlatformTextInput(interceptor) {
        CompositionLocalProvider(LocalSoftwareKeyboardController provides controller) { field() }
    }
}

/** A field that is done closes the keyboard. Nemo's own is open for as long as a field has the focus. */
private class KeysController(private val focus: FocusManager, private val phones: SoftwareKeyboardController?) :
    SoftwareKeyboardController {
    var own = false

    override fun show() {
        if (!own) phones?.show()
    }

    override fun hide() {
        if (own) focus.clearFocus() else phones?.hide()
    }
}

@Composable
private fun pageOf(use: FieldUse): Color = when (use) {
    FieldUse.Message -> LocalNemoPalette.current.chat
    FieldUse.Passphrase -> LocalNemoPalette.current.onboardGradient.last()
    else -> LocalNemoPalette.current.list
}

/** The keyboard. Without [live] it is only a picture of it, for Settings. */
@Composable
internal fun KeyboardPanel(keyboard: NemoKeyboard, most: Dp, modifier: Modifier = Modifier, live: Boolean = true) {
    val look = lookOf(keyboard.prefs.style)
    val colors = MaterialTheme.colorScheme
    val edge = if (look.floating) 8.dp else 0.dp
    val bar = if (live) phoneBar() else 0.dp
    val row = keyboard.prefs.bottomRow && roomForBottomRow()
    val below = if (row) maxOf(bar + edge, minOf(BELOW_KEYS, most * BELOW_KEYS_SHARE) - look.ends) else bar + edge
    Box(modifier.fillMaxWidth().then(if (live) Modifier else Modifier.clearAndSetSemantics {}), Alignment.BottomCenter) {
        if (look.floating) {
            // No clipping: the menu of a held key opens above the card.
            val card = RoundedCornerShape(24.dp)
            Box(
                Modifier.fillMaxWidth().background(if (live) keyboard.behind else LocalNemoPalette.current.chat)
                    .padding(start = edge, end = edge, bottom = below),
                Alignment.Center,
            ) {
                Box(Modifier.widthIn(max = 640.dp).fillMaxWidth().shadow(8.dp, card, clip = false).background(colors.surface, card)) {
                    Keys(keyboard, look, most - below, live)
                }
            }
        } else {
            val back = if (look.tiles) colors.surfaceContainerLow else colors.surface
            Box(Modifier.fillMaxWidth().background(back).padding(bottom = below), Alignment.Center) {
                Box(Modifier.widthIn(max = 640.dp).fillMaxWidth()) { Keys(keyboard, look, most - below, live) }
            }
        }
        if (row && below >= EDGE) EdgeKeys(keyboard, live)
    }
}

@Composable
private fun EdgeKeys(keyboard: NemoKeyboard, live: Boolean) = BoxWithConstraints(Modifier.widthIn(max = 640.dp).fillMaxWidth()) {
    val density = LocalDensity.current
    val width = constraints.maxWidth.toFloat()
    val spots = remember(width, density) {
        with(density) {
            val (side, wide, high) = listOf(15.dp, 56.dp, 40.dp).map { it.toPx() }
            val top = (EDGE.toPx() - high) / 2
            listOf(
                KeySpot(Key(KeyJob.Hide), side, top, wide, high),
                KeySpot(Key(KeyJob.Language), width - side - wide, top, wide, high),
            )
        }
    }
    KeyField(keyboard, lookOf(KeyStyle.Flat), spots, with(density) { EDGE.toPx() }, live, reach = 0f)
}

/** Every page is as high as the letters, so that the chat does not move. */
internal fun Density.sizesOf(look: KeyLook, prefs: KeyboardPrefs, rows: List<KeyRow>, width: Float, most: Float): KeySizes {
    val crowded = if (prefs.language.rows.size > 3) 0.9f else 1f
    val lines = rows.size - rows.count { it.digits } * 0.14f
    val around = look.gapY.toPx() * (rows.size - 1) + look.ends.toPx() * 2
    val key = minOf(look.key.toPx() * prefs.size * crowded, (most - around) / lines)
    return KeySizes(width, key, key * 0.86f, look.gapX.toPx(), look.gapY.toPx(), look.sides.toPx(), look.ends.toPx())
}

@Composable
private fun Keys(keyboard: NemoKeyboard, look: KeyLook, most: Dp, live: Boolean) = BoxWithConstraints {
    val density = LocalDensity.current
    val prefs = keyboard.shown
    val use = keyboard.use
    val page = keyboard.page
    val letters = remember(prefs, use) { keyRows(KeyPage.Letters, prefs, Shift.Off, use) }
    val width = constraints.maxWidth.toFloat()
    val sizes = with(density) { sizesOf(look, prefs, letters, width, most.toPx()) }
    val total = placeKeys(letters, sizes).last().bottom + sizes.ends
    if (page == KeyPage.Emoji) {
        val groups = remember { listOf(emojiRow()) }
        val spots = remember(sizes.width, sizes.key, look) { placeKeys(groups, sizes) }
        EmojiPage(keyboard, look, spots, total)
    } else {
        val rows = remember(page, prefs, keyboard.shift, use) { keyRows(page, prefs, keyboard.shift, use) }
        // A page with fewer rows gets higher keys.
        val own = if (rows.size == letters.size) sizes else sizes.filling(rows, total)
        KeyField(keyboard, look, placeKeys(rows, own), total, live)
    }
}

private fun KeySizes.filling(rows: List<KeyRow>, total: Float): KeySizes {
    val key = (total - ends * 2 - gapY * (rows.size - 1)) / rows.size
    return KeySizes(width, key, key, gapX, gapY, sides, ends)
}

@Composable
private fun KeyField(
    keyboard: NemoKeyboard,
    look: KeyLook,
    spots: List<KeySpot>,
    total: Float,
    live: Boolean,
    reach: Float = Float.POSITIVE_INFINITY,
    onGroup: (String) -> Unit = {},
) {
    val density = LocalDensity.current
    val scope = rememberCoroutineScope()
    val touches = remember(keyboard, density) { KeyTouches(scope, keyboard, density.density) }
    SideEffect {
        touches.spots = spots
        touches.reach = reach
        touches.onGroup = onGroup
        touches.onTap = { if (keyboard.prefs.vibration) vibrateKey() }
    }
    Box(
        Modifier
            .fillMaxWidth()
            .height(with(density) { total.toDp() })
            .onSizeChanged { touches.width = it.width.toFloat() }
            .then(if (live) Modifier.pointerInput(touches) { follow(touches) } else Modifier),
    ) {
        for (spot in spots) KeyFace(keyboard, look, spot, touches)
        touches.touches.firstOrNull { it.menu != null }?.let { HeldMenu(it) }
    }
}

private suspend fun PointerInputScope.follow(touches: KeyTouches) = try {
    awaitPointerEventScope {
        while (true) {
            val event = awaitPointerEvent()
            for (change in event.changes) {
                val (x, y) = change.position
                when {
                    change.changedToDown() -> touches.down(change.id.value, x, y)
                    change.changedToUp() -> touches.up(change.id.value)
                    event.type == PointerEventType.Move -> touches.move(change.id.value, x, y)
                }
                change.consume()
            }
        }
    }
} finally {
    touches.cancel()
}

@Composable
private fun KeyFace(keyboard: NemoKeyboard, look: KeyLook, spot: KeySpot, touches: KeyTouches) {
    val density = LocalDensity.current
    val colors = MaterialTheme.colorScheme
    val key = spot.key
    val pressed by remember(touches, spot, keyboard) { derivedStateOf { touches.isDown(spot) } }
    val go = key.job == KeyJob.Enter && keyboard.use != FieldUse.Message
    val quiet = key.job != KeyJob.Type && key.job != KeyJob.Space
    val lit = pressed || go || (key.job == KeyJob.Shift && keyboard.shift == Shift.Locked)
    val fill = when {
        lit -> colors.primary
        key.job == KeyJob.Space -> colors.surfaceContainerHighest
        !look.tiles || key.job == KeyJob.Group -> Color.Transparent
        quiet -> colors.surfaceContainerHigh.copy(alpha = if (look.floating) 1f else 0.75f)
        else -> colors.surfaceContainerHighest
    }
    val ink = if (lit) {
        colors.onPrimary
    } else if (quiet && !(key.job == KeyJob.Shift && keyboard.shift == Shift.Once)) {
        colors.onSurfaceVariant
    } else {
        colors.onSurface
    }
    val label = labelOf(key, keyboard.shown.language)
    Box(
        Modifier
            .offset { IntOffset(spot.left.roundToInt(), spot.top.roundToInt()) }
            .size(with(density) { spot.width.toDp() }, with(density) { spot.height.toDp() })
            .clip(look.shape)
            .background(fill)
            .semantics {
                contentDescription = spokenName(key, keyboard)
                role = Role.Button
                onClick {
                    if (key.job == KeyJob.Group) touches.onGroup(key.text) else keyboard.press(key)
                    true
                }
                // For a screen reader, which cannot hold a key and slide.
                customActions = key.tools.map { tool ->
                    CustomAccessibilityAction(spokenName(tool, keyboard)) {
                        keyboard.press(tool)
                        true
                    }
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        val icon = iconOf(key, go)
        // Keys have a fixed size, so their letters do not follow the text size of the phone.
        val side = with(density) { minOf(spot.height * 0.48f, 30.dp.toPx()).toSp() }
        val tool = key.tools.firstOrNull()?.let { iconOf(it, go = false) }
        when {
            icon != null -> Icon(icon, null, Modifier.size(with(density) { minOf(spot.height * 0.5f, 26.dp.toPx()).toDp() }), tint = ink)

            tool != null -> {
                val (small, up, down) = with(density) { listOf(0.37f, 0.18f, 0.12f).map { (spot.height * it).toDp() } }
                Icon(tool, null, Modifier.offset(y = -up).size(small), tint = ink)
                Text(label, Modifier.offset(y = down), color = ink, fontSize = side, maxLines = 1)
            }

            label.length > 2 && key.job != KeyJob.Group -> Text(
                label,
                color = ink,
                fontSize = side * 0.66f,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
            )

            else -> Text(label, color = ink, fontSize = side, maxLines = 1)
        }
        if (key.hint.isNotEmpty()) {
            Text(
                key.hint,
                Modifier.align(Alignment.TopEnd).padding(end = if (look.floating) 7.dp else 4.dp, top = 1.dp),
                color = if (lit) ink else colors.onSurfaceVariant,
                fontSize = side * 0.45f,
                lineHeight = side * 0.6f,
            )
        }
    }
}

private fun labelOf(key: Key, language: KeyLanguage): String = when (key.job) {
    KeyJob.Space -> language.label

    KeyJob.Page -> when (key.page) {
        KeyPage.Letters -> if (language == KeyLanguage.English) "ABC" else language.rows[1].take(3)
        KeyPage.MoreSymbols -> "=\\<"
        else -> "?123"
    }

    else -> key.text
}

private fun iconOf(key: Key, go: Boolean): ImageVector? = when (key.job) {
    KeyJob.Shift -> ShiftIcon
    KeyJob.Delete -> Icons.AutoMirrored.Outlined.Backspace
    KeyJob.Language -> Icons.Outlined.Language
    KeyJob.Hide -> Icons.Filled.KeyboardArrowDown
    KeyJob.Enter -> if (go) Icons.AutoMirrored.Filled.ArrowForward else Icons.AutoMirrored.Filled.KeyboardReturn
    KeyJob.Settings -> Icons.Outlined.Settings
    KeyJob.Page -> Icons.Outlined.EmojiEmotions.takeIf { key.page == KeyPage.Emoji }
    else -> null
}

private fun spokenName(key: Key, keyboard: NemoKeyboard): String = when (key.job) {
    KeyJob.Type -> key.text

    KeyJob.Space -> "Space"

    KeyJob.Shift -> "Shift"

    KeyJob.Delete -> "Delete"

    KeyJob.Language -> "Language"

    KeyJob.Hide -> "Hide keyboard"

    KeyJob.Settings -> "Keyboard settings"

    KeyJob.Enter -> if (keyboard.use == FieldUse.Message) "New line" else "Done"

    KeyJob.Group -> EMOJI_GROUPS.first { it.emoji.first() == key.text }.name

    KeyJob.Page -> when (key.page) {
        KeyPage.Letters -> "Letters"
        KeyPage.Symbols -> "Symbols"
        KeyPage.MoreSymbols -> "More symbols"
        KeyPage.Emoji -> "Emoji"
    }
}

@Composable
private fun HeldMenu(touch: Touch) {
    val menu = touch.menu ?: return
    val density = LocalDensity.current
    val colors = MaterialTheme.colorScheme
    val item = with(density) { Modifier.size(menu.itemWidth.toDp(), menu.itemHeight.toDp()) }
    Surface(
        // It may be larger than the keyboard, above which it opens.
        Modifier.layout { measurable, _ ->
            val all = measurable.measure(Constraints())
            layout(0, 0) { all.place(menu.left.roundToInt(), menu.top.roundToInt()) }
        },
        RoundedCornerShape(12.dp),
        colors.surfaceContainerHighest,
        shadowElevation = 8.dp,
    ) {
        val offers = @Composable {
            menu.items.forEachIndexed { i, offer ->
                val chosen = i == touch.choice
                val ink = if (chosen) colors.onPrimary else colors.onSurface
                val icon = if (menu.list) null else iconOf(offer, go = false)
                Box(
                    item.clip(RoundedCornerShape(12.dp)).background(if (chosen) colors.primary else Color.Transparent),
                    if (menu.list) Alignment.CenterStart else Alignment.Center,
                ) {
                    if (icon != null) {
                        Icon(icon, null, Modifier.size(24.dp), tint = ink)
                    } else {
                        Text(
                            offer.text,
                            if (menu.list) Modifier.padding(horizontal = 16.dp) else Modifier,
                            color = ink,
                            fontSize = with(density) { (if (menu.list) 16.dp else 22.dp).toSp() },
                        )
                    }
                }
            }
        }
        if (menu.list) Column { offers() } else Row { offers() }
    }
}

@Composable
private fun EmojiPage(keyboard: NemoKeyboard, look: KeyLook, groups: List<KeySpot>, total: Float) {
    val density = LocalDensity.current
    val grid = rememberLazyGridState()
    val scope = rememberCoroutineScope()
    val all = remember { EMOJI_GROUPS.flatMap { it.emoji } }
    val row = groups.last().let { it.bottom + it.top }
    Column(Modifier.height(with(density) { total.toDp() })) {
        LazyVerticalGrid(
            GridCells.Adaptive(44.dp),
            Modifier.fillMaxWidth().weight(1f),
            grid,
            contentPadding = PaddingValues(start = 6.dp, end = 6.dp, top = 6.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            items(all) { emoji ->
                val write = {
                    if (keyboard.prefs.vibration) vibrateKey()
                    keyboard.type(emoji)
                }
                Box(Modifier.height(44.dp).clip(CircleShape).clickable(role = Role.Button, onClick = write), Alignment.Center) {
                    Text(emoji, fontSize = with(density) { 26.dp.toSp() })
                }
            }
        }
        KeyField(keyboard, look, groups, row, live = true) { first ->
            scope.launch { grid.scrollToItem(all.indexOf(first)) }
        }
    }
}
