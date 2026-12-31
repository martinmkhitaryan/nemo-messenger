package org.nemo

import androidx.compose.animation.ContentTransform
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.lerp
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.unit.dp

private const val FLIGHT_MS = 360
private const val OPEN_MS = 280

/** Size of a picture in the list of chats. */
internal val LIST_FACE = 48.dp

/** How far the messages rise while their chat opens. */
internal const val RISE_MS = 400
internal val RISE = 46.dp

/** Where the pictures of the chats are, so that one can travel when its chat opens or closes. */
@Stable
internal class Faces {
    private val inList = mutableMapOf<String, LayoutCoordinates>()
    private val inChat = mutableMapOf<String, LayoutCoordinates>()

    /** The chat whose picture is on its way. The two it travels between are hidden. */
    var away by mutableStateOf<String?>(null)

    private fun Modifier.face(id: String, places: MutableMap<String, LayoutCoordinates>) =
        onGloballyPositioned { places[id] = it }.graphicsLayer { alpha = if (away == id) 0f else 1f }

    fun listFace(id: String): Modifier = Modifier.face(id, inList)

    fun chatFace(id: String): Modifier = Modifier.face(id, inChat)

    /** From the list to the chat, inside [layer]. Null when one of them is not on screen. */
    fun way(id: String, layer: LayoutCoordinates): Pair<Rect, Rect>? {
        fun at(places: Map<String, LayoutCoordinates>) = places[id]?.takeIf { it.isAttached }?.let { layer.localBoundingBoxOf(it, false) }
        return at(inList)?.let { from -> at(inChat)?.let { from to it } }
    }
}

/** A chat that opens over the list, or closes again. */
internal data class ChatMove(val id: String, val title: String, val isGroup: Boolean, val opens: Boolean)

/** The list stays where it is and the chat appears over it. */
internal fun ChatMove.screens(): ContentTransform = if (opens) {
    // Without a fade of its own the list would be gone before the chat covers it.
    ContentTransform(fadeIn(tween(OPEN_MS)), fadeOut(tween(OPEN_MS), targetAlpha = 0.999f), targetContentZIndex = 1f, sizeTransform = null)
} else {
    ContentTransform(EnterTransition.None, fadeOut(tween(OPEN_MS)), targetContentZIndex = -1f, sizeTransform = null)
}

/** The picture of the chat on its way between the list and the top of the chat. */
@Composable
internal fun FaceFlight(move: ChatMove?, faces: Faces) {
    if (move == null) return
    val progress = remember(move) { Animatable(0f) }
    var layer by remember { mutableStateOf<LayoutCoordinates?>(null) }
    // The screen it leaves is gone before it arrives.
    val lastWay = remember(move) { arrayOfNulls<Pair<Rect, Rect>>(1) }
    LaunchedEffect(move) {
        try {
            faces.away = move.id
            progress.animateTo(1f, tween(FLIGHT_MS, easing = TravelEasing))
        } finally {
            if (faces.away == move.id) faces.away = null
        }
    }
    Box(Modifier.onGloballyPositioned { layer = it }) {
        if (faces.away != move.id) return@Box
        Box(
            Modifier.graphicsLayer {
                val p = if (move.opens) progress.value else 1f - progress.value
                val way = layer?.takeIf { it.isAttached }?.let { faces.way(move.id, it) } ?: lastWay[0]
                lastWay[0] = way
                if (way == null) {
                    alpha = 0f
                } else {
                    val at = lerp(way.first, way.second, p)
                    transformOrigin = TransformOrigin(0f, 0f)
                    scaleX = at.width / size.width
                    scaleY = at.height / size.height
                    translationX = at.left
                    translationY = at.top
                }
            },
        ) { Avatar(move.title, move.isGroup, size = LIST_FACE) }
    }
}
