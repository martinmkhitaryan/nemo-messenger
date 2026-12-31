package org.nemo

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.unit.dp

/** What the [camera] sees, darker around the place for the code. */
@Composable
internal fun ScanPage(onBack: () -> Unit, camera: @Composable (Modifier) -> Unit) {
    Box(Modifier.fillMaxSize().background(Color.Black)) {
        camera(Modifier.fillMaxSize())
        Box(
            Modifier.fillMaxSize().drawWithCache {
                val side = (size.minDimension * 0.74f).coerceAtMost(340.dp.toPx())
                val round = 28.dp.toPx()
                val window = Rect(center = Rect(Offset.Zero, size).center, radius = side / 2)
                val around = Path().apply {
                    fillType = PathFillType.EvenOdd
                    addRect(Rect(Offset.Zero, size))
                    addRoundRect(RoundRect(window, CornerRadius(round)))
                }
                val corner = Path().apply {
                    moveTo(window.left, window.top + round * 1.9f)
                    lineTo(window.left, window.top + round)
                    arcTo(Rect(window.topLeft, Size(round * 2, round * 2)), 180f, 90f, forceMoveTo = false)
                    lineTo(window.left + round * 1.9f, window.top)
                }
                val line = Stroke(4.dp.toPx(), cap = StrokeCap.Round)
                onDrawBehind {
                    drawPath(around, Color.Black.copy(alpha = 0.55f))
                    for (x in listOf(1f, -1f)) for (y in listOf(1f, -1f)) scale(x, y) { drawPath(corner, Color.White, style = line) }
                }
            },
        )
        Box(Modifier.statusBarsPadding().padding(start = 16.dp, end = 16.dp, top = 10.dp)) { PanelTitle("Scan QR", onBack, Color.White) }
    }
}
