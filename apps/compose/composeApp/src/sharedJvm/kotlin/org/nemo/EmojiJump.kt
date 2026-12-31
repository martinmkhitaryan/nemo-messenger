package org.nemo

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.tween
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.lerp
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.sp
import androidx.compose.ui.util.lerp
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull

/** Longer than the server needs, short enough not to be in the way. */
private const val WAIT_MS = 3_000L

/** A reaction on its way from the menu to its message. Places are centers, in window pixels. */
@Stable
internal class EmojiJump(
    /** [messageListKey] of the message. */
    val message: String,
    val emoji: String,
    val from: Offset,
    /** About where it lands, until the reaction is there. */
    private val near: Offset,
) {
    /** The reaction under the message, once there is one. */
    var spot by mutableStateOf<Offset?>(null)

    var landed by mutableStateOf(false)

    val target: Offset get() = spot ?: near
}

/** Jumps up from the menu, waits there for the server if it must, and lands on the message. */
@Composable
internal fun EmojiJumpOverlay(jump: EmojiJump, origin: () -> Offset, onDone: () -> Unit) {
    val up = remember(jump) { Animatable(0f) }
    val down = remember(jump) { Animatable(0f) }
    LaunchedEffect(jump) {
        up.animateTo(1f, tween(200, easing = CubicBezierEasing(0.3f, 0f, 0.6f, 1f)))
        withTimeoutOrNull(WAIT_MS) { snapshotFlow { jump.spot }.first { it != null } }
        down.animateTo(1f, tween(220, easing = CubicBezierEasing(0.4f, 0f, 0.8f, 0.6f)))
        jump.landed = true
        onDone()
    }
    Text(
        jump.emoji,
        Modifier.clearAndSetSemantics {}.graphicsLayer {
            val top = lerp(jump.from, jump.target, 0.3f)
            val at = lerp(lerp(jump.from, top, up.value), jump.target, down.value) - origin()
            val size = lerp(lerp(1f, 1.9f, up.value), 0.55f, down.value)
            translationX = at.x - this.size.width / 2f
            translationY = at.y - this.size.height / 2f
            scaleX = size
            scaleY = size
            // Nothing to land on: the reaction did not get through.
            alpha = if (jump.spot == null) 1f - down.value else 1f
        },
        fontSize = 24.sp,
    )
}
