package org.nemo

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.animation.core.spring
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

/** The time below a new message follows when the message is nearly there. */
internal const val TIME_LATE_MS = 200

/** Longer than any movement of the list takes. */
private const val MOVES_MS = 560L

/**
 * For a new message, and for those that make room or close a gap. A spring, because a second message can
 * come while the first one still moves: springs add up, so all rows stay together.
 */
internal fun <T> glide(): FiniteAnimationSpec<T> = spring(dampingRatio = 1f, stiffness = 500f)

/** What happens in the list of messages right now: the others move while [active], and [arrived] came with [change]. */
internal class ListMoves(val active: Boolean, val change: Int, val arrived: Set<String>, val underway: Underway)

/** How far the messages of the last moment still are from their places. */
internal class Underway {
    private class Row(val change: Int, val left: () -> Float)

    private val rows = mutableMapOf<String, Row>()

    fun add(key: String, change: Int, left: () -> Float) {
        rows[key] = Row(change, left)
    }

    fun remove(key: String) {
        rows.remove(key)
    }

    /** What the messages before [change] have left. */
    fun before(change: Int): Float = rows.values.filter { it.change < change }.maxOfOrNull { it.left() } ?: 0f
}

/**
 * The messages in [now] that were not there [before]: none when some only went away. Null when nothing
 * moves, as when the chat opens or when one message takes the place of another.
 */
internal fun cameIn(before: Set<String>, now: Set<String>): Set<String>? {
    if (before.isEmpty() || now.size == before.size) return null
    val new = now - before
    return new.takeIf { it.isEmpty() || now.containsAll(before) }
}

/** Follows [keys], the messages of [chatId], from one change to the next. */
@Composable
internal fun rememberListMoves(chatId: String, keys: List<String>): ListMoves {
    val seen = remember(chatId) { arrayOf(emptySet<String>()) }
    val arrived = remember(chatId) { arrayOf(emptySet<String>()) }
    val changes = remember(chatId) { intArrayOf(0) }
    val underway = remember(chatId) { Underway() }
    var settled by remember(chatId) { mutableIntStateOf(0) }
    remember(chatId, keys) {
        val before = seen[0]
        val now = keys.toSet()
        seen[0] = now
        cameIn(before, now)?.let {
            arrived[0] = it
            changes[0]++
        }
    }
    val change = changes[0]
    LaunchedEffect(chatId, change) {
        delay(MOVES_MS)
        settled = change
    }
    val active = change != settled
    return ListMoves(active, change, if (active) arrived[0] else emptySet(), underway)
}

/**
 * Brings a new message with this [key] to its place, from behind the message bar. [room] is how high all
 * the messages are that came with it. They move as one, and start below those that are still on their way.
 */
@Composable
internal fun Modifier.arriving(key: String, moves: ListMoves, room: () -> Int): Modifier {
    val isNew = remember { key in moves.arrived }
    if (!isNew) return this
    val change = remember { moves.change }
    val way = remember { Animatable(0f) }
    // Measured once: the next message can come while this one is still on its way.
    val start = remember { floatArrayOf(Float.NaN) }
    val now = remember { floatArrayOf(0f) }
    DisposableEffect(Unit) {
        moves.underway.add(key, change) { now[0] }
        onDispose { moves.underway.remove(key) }
    }
    LaunchedEffect(Unit) { way.animateTo(1f, glide()) }
    return graphicsLayer {
        val high = room()
        if (start[0].isNaN() && high > 0) start[0] = moves.underway.before(change) + high + 14.dp.toPx()
        now[0] = if (start[0].isNaN()) 0f else (1f - way.value) * start[0]
        translationY = now[0]
    }
}

/**
 * A message loses the time below it when another one follows, and gets it back when that one goes.
 * This keeps its bubble where it was, and lets it travel from there.
 */
@Composable
internal fun Modifier.steadyWithTime(timeShown: Boolean, listMoves: Boolean): Modifier {
    val before = remember { booleanArrayOf(timeShown) }
    val shift = remember(timeShown) {
        val changed = before[0] != timeShown
        before[0] = timeShown
        val from = when {
            !changed || !listMoves -> 0f
            timeShown -> 1f
            else -> -1f
        }
        Animatable(from)
    }
    LaunchedEffect(shift) { shift.animateTo(0f, glide()) }
    val timeHeight = with(LocalDensity.current) { TIME_GAP.toPx() + MaterialTheme.typography.labelSmall.lineHeight.toPx() }
    return graphicsLayer { translationY = shift.value * timeHeight }
}
