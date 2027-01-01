package org.nemo

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt

/** Names and buttons lie on a picture. */
internal val LocalOverPicture = compositionLocalOf { false }

/** Less than this much of a picture left is too little: then it is shown whole, between two bars. */
private const val ENOUGH = 0.6f

/** Where a picture goes that fills [box], or fits into it if that cuts away too much. */
internal fun pictureIn(box: Size, width: Int, height: Int, fill: Boolean = false): Rect {
    val wide = box.width / width
    val high = box.height / height
    val scale = if (fill || minOf(wide, high) >= ENOUGH * maxOf(wide, high)) maxOf(wide, high) else minOf(wide, high)
    val size = Size(width * scale, height * scale)
    return Rect(Offset((box.width - size.width) / 2f, (box.height - size.height) / 2f), size)
}

/** Only drawn again for a new picture. [mirrored] is how people know themselves. */
@Composable
internal fun Picture(name: String, mirrored: Boolean, modifier: Modifier, fill: Boolean = false, picture: () -> ImageBitmap?) {
    Canvas(modifier.clipToBounds().semantics { contentDescription = name }) {
        val now = picture() ?: return@Canvas
        val at = pictureIn(size, now.width, now.height, fill)
        scale(if (mirrored) -1f else 1f, 1f) {
            drawImage(
                now,
                dstOffset = IntOffset(at.left.roundToInt(), at.top.roundToInt()),
                dstSize = IntSize(at.width.roundToInt(), at.height.roundToInt()),
                filterQuality = FilterQuality.Medium,
            )
        }
    }
}

/** The other side, as large as the page. Darker where the name and the buttons are. */
@Composable
internal fun TheirPicture(name: String, pictures: CallPictures, modifier: Modifier) {
    StayAwake()
    val shade = Modifier.drawWithContent {
        drawContent()
        val top = 150.dp.toPx()
        val bottom = 230.dp.toPx()
        drawRect(Brush.verticalGradient(listOf(SHADE, Color.Transparent), endY = top))
        drawRect(Brush.verticalGradient(listOf(Color.Transparent, SHADE), startY = size.height - bottom, endY = size.height))
    }
    Picture(name, mirrored = false, modifier.fillMaxSize().background(Color.Black).then(shade)) { pictures.theirs }
}

private val SHADE = Color.Black.copy(alpha = 0.55f)

/** Ourselves, small in a corner. [long] is the longer side. */
@Composable
internal fun OwnPicture(pictures: CallPictures, long: Dp, modifier: Modifier = Modifier) {
    val shape = pictures.ourShape ?: return
    val corners = RoundedCornerShape(16.dp)
    val size = Modifier.size(long * shape.coerceAtMost(1f), long / shape.coerceAtLeast(1f))
    Picture("You", mirrored = true, modifier.then(size).shadow(8.dp, corners).clip(corners).background(Color.Black), fill = true) {
        pictures.ours
    }
}

/** On top of the card in a wide window. We are alone in it until the other side has a camera on. */
@Composable
internal fun CardPicture(name: String, pictures: CallPictures, onLarge: () -> Unit) {
    val theirs = pictures.theirShape != null
    Box(Modifier.fillMaxWidth().aspectRatio(4f / 3f).background(Color.Black).clickable(onClickLabel = "Larger", onClick = onLarge)) {
        StayAwake()
        if (theirs) {
            Picture(name, mirrored = false, Modifier.fillMaxSize()) { pictures.theirs }
            OwnPicture(pictures, 104.dp, Modifier.align(Alignment.BottomEnd).padding(12.dp))
        } else {
            Picture("You", mirrored = true, Modifier.fillMaxSize()) { pictures.ours }
        }
    }
}
