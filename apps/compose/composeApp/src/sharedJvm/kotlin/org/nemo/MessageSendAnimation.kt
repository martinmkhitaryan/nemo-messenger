package org.nemo

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.Easing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlin.math.roundToInt

/** Quint-style ease-out for the flight (fast start, long settle). */
private val FlightEasing = CubicBezierEasing(0.22f, 1f, 0.36f, 1f)

/** Quadratic ease-out for the delayed fade-in. */
private val BoxEasing = Easing { t -> 1f - (1f - t) * (1f - t) }

/**
 * Message send animation.
 *
 * Platform split — not the same effect on both platforms:
 * - Mobile: composer → bubble morph overlay ([MessageSendFlyOverlay]).
 * - Desktop: no morph. New bubbles appear in place (fade + scale + rise,
 *   250 ms cubic-bezier(.4,0,.2,1)). There is no source→target geometry on desktop.
 *
 * Desktop bubbles appear via MessageBubble's enter animation in Session.kt.
 */
internal data class MessageSendAnimation(
    val listKey: String,
    val text: String,
    /** Composer field bounds in overlay-local coordinates. */
    val source: Rect,
    val clusteredAbove: Boolean = false,
    val clusteredBelow: Boolean = false,
)

internal data class PendingMessageSend(val text: String, val source: Rect)

/** Screen-space outgoing ribbon shared with [MessageBubble]. */
internal fun outgoingScreenBrush(stops: List<Color>, windowTopY: Float, rootHeightPx: Float): Brush {
    val h = rootHeightPx.coerceAtLeast(1f)
    return Brush.verticalGradient(
        colors = stops,
        startY = -windowTopY,
        endY = -windowTopY + h,
    )
}

/**
 * Mobile-only overlay that morphs from the composer Surface into the list bubble.
 *
 * [liveTarget] must be the current screen-space bubble rect (updated while scrolling).
 * The list row stays concealed until [onFinished].
 *
 * Separate tracks: a single 460 ms eased flight carries the block diagonally from the
 * composer center to the bubble center. The box reveals right-anchored from narrow to full
 * width early in the flight with full-size content from the first frame — nothing reflows
 * or squashes, it only grows while traveling. Transparency ramps fast alongside the reveal
 * before settling on the target. No exaggerated bounce.
 * Desktop never uses this — see file header.
 */
@Composable
internal fun MessageSendFlyOverlay(
    animation: MessageSendAnimation,
    liveTarget: Rect?,
    overlayWindowOrigin: Offset,
    rootHeightPx: Float,
    onFinished: () -> Unit,
) {
    val density = LocalDensity.current
    val flight = remember(animation.listKey) { Animatable(0f) }
    var finished by remember(animation.listKey) { mutableStateOf(false) }
    val flightMs = messageSendFlyDurationMs()

    LaunchedEffect(animation.listKey, liveTarget == null) {
        if (liveTarget == null) return@LaunchedEffect
        // Hold at source until the list lays out the optimistic row, then fly.
        if (!finished && flight.value < 1f) {
            flight.animateTo(1f, tween(flightMs, easing = FlightEasing))
        }
        if (!finished) {
            finished = true
            onFinished()
        }
    }
    LaunchedEffect(animation.listKey) {
        delay(flightMs + 400L)
        if (!finished) {
            finished = true
            onFinished()
        }
    }

    // One diagonal: source center → target center on a single eased clock. The box reveals
    // right-anchored from narrow to full width early in the flight, with full-size content
    // from the first frame — nothing reflows or squashes, it only grows while traveling.
    val to = liveTarget ?: animation.source
    val t = if (liveTarget == null) 0f else flight.value
    val revealT = BoxEasing.transform((t / 0.5f).coerceIn(0f, 1f))
    val startWidth = (to.width * 0.35f).coerceAtLeast(48f)
    val width = androidx.compose.ui.util.lerp(startWidth, to.width, revealT)
    val right = androidx.compose.ui.util.lerp(animation.source.right, to.right, t)
    val centerY = androidx.compose.ui.util.lerp(animation.source.center.y, to.center.y, t)
    val rect = Rect(
        left = right - width,
        top = centerY - to.height / 2f,
        right = right,
        bottom = centerY + to.height / 2f,
    )

    // Fast early fade with the reveal.
    val boxAlpha = revealT

    val palette = LocalNemoPalette.current
    val shape = bubbleShape(mine = true, animation.clusteredAbove, animation.clusteredBelow)
    val windowTopY = overlayWindowOrigin.y + rect.top
    val brush = outgoingScreenBrush(palette.outgoingGradient, windowTopY, rootHeightPx)
    val shadow = palette.bubbleShadow

    Box(
        Modifier
            .offset { IntOffset(rect.left.roundToInt(), rect.top.roundToInt()) }
            .width(with(density) { rect.width.toDp().coerceAtLeast(48.dp) })
            .height(with(density) { rect.height.toDp().coerceAtLeast(32.dp) })
            .graphicsLayer {
                alpha = boxAlpha
            }
            .shadow(2.dp, shape, ambientColor = shadow, spotColor = shadow)
            .clip(shape),
    ) {
        Box(Modifier.fillMaxSize().background(brush))
        // Fixed full-width content pinned right: as the outer box grows leftward it reveals
        // the content, which never reflows. One pixel of slack keeps rounding from
        // wrapping a line that fits in the bubble.
        Box(
            Modifier
                .width(with(density) { (to.width + 1f).toDp() })
                .align(Alignment.CenterEnd)
                .fillMaxHeight()
                .padding(BUBBLE_PADDING),
        ) {
            Text(animation.text, style = MaterialTheme.typography.bodyLarge, color = palette.mineBody)
        }
    }
}
