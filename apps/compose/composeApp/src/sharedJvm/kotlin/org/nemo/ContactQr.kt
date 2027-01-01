package org.nemo

import androidx.compose.foundation.layout.Spacer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import com.google.zxing.common.BitMatrix
import kotlin.math.hypot

/** White squares around the code. Scanners need them on a coloured background. */
private const val QUIET = 4
private const val EYE = 7

/**
 * Width of the cleared middle as a share of the code. Error correction makes up
 * for it. Codes start to fail in bad light above 0.24, so do not raise this.
 */
private const val LOGO_SHARE = 0.20f

/** Width of the N as a share of the cleared middle. */
private const val LOGO_FILL = 0.64f
private const val LOGO_BOX = 600f

private val QrInk = Color(0xFF0F172A)
private val QrInkMono = Color(0xFF171717)
private val QrEyes = Color(0xFF1B62AD)

private class QrArt(val dots: Path, val eyes: Path, val logo: Path)

/** The contact link as a QR code with rounded dots and the Nemo N in the middle. */
@Composable
internal fun ContactQr(uri: String, modifier: Modifier = Modifier) {
    val matrix = remember(uri) { encodeContactQr(uri) }
    val mono = LocalNemoPalette.current.mono
    val ink = if (mono) QrInkMono else QrInk
    val eyes = if (mono) QrInkMono else QrEyes
    Spacer(
        modifier
            .semantics { contentDescription = "Your QR code" }
            .drawWithCache {
                val art = qrArt(matrix, size.minDimension)
                onDrawBehind {
                    drawRect(Color.White)
                    drawPath(art.dots, ink)
                    drawPath(art.eyes, eyes)
                    drawPath(art.logo, QrInkMono)
                }
            },
    )
}

private fun qrArt(matrix: BitMatrix, side: Float): QrArt {
    // [left, top, width, height] of the code itself, without ZXing's margin.
    val (left, top, n) = matrix.enclosingRectangle
    val cell = side / (n + 2 * QUIET)
    val middle = n / 2f
    val cleared = LOGO_SHARE * n / 2 + 0.3f
    val corners = listOf(0 to 0, n - EYE to 0, 0 to n - EYE)

    fun dark(x: Int, y: Int): Boolean = x < n &&
        y < n &&
        matrix[left + x, top + y] &&
        corners.none { (ex, ey) -> x in ex until ex + EYE && y in ey until ey + EYE } &&
        hypot(x + 0.5f - middle, y + 0.5f - middle) >= cleared

    val dots = Path()
    for (y in 0 until n) {
        for (x in 0 until n) {
            if (!dark(x, y)) continue
            val at = Rect((x + QUIET) * cell, (y + QUIET) * cell, (x + QUIET + 1) * cell, (y + QUIET + 1) * cell)
            dots.addOval(at)
            // Neighbours grow together into one rounded line.
            if (dark(x + 1, y)) dots.addRect(at.translate(cell / 2, 0f))
            if (dark(x, y + 1)) dots.addRect(at.translate(0f, cell / 2))
        }
    }

    val eyes = Path().apply { fillType = PathFillType.EvenOdd }
    for ((ex, ey) in corners) {
        for ((inset, radius) in listOf(0f to 2.2f, 1f to 1.4f, 2f to 0.9f)) {
            val from = Rect(ex + QUIET + inset, ey + QUIET + inset, ex + QUIET + EYE - inset, ey + QUIET + EYE - inset)
            eyes.addRoundRect(
                RoundRect(from.left * cell, from.top * cell, from.right * cell, from.bottom * cell, CornerRadius(radius * cell)),
            )
        }
    }
    return QrArt(dots, eyes, nemoLogo(side / 2, LOGO_FILL * LOGO_SHARE * n * cell))
}

/** The N from `nemo_logo.png` as a shape, [width] wide around ([center], [center]). */
internal fun nemoLogo(center: Float, width: Float): Path {
    val scale = width / LOGO_BOX
    val origin = center - width / 2

    fun p(v: Float) = origin + v * scale

    fun around(radius: Float) = Rect(p(300f - radius), p(301f - radius), p(300f + radius), p(301f + radius))
    return Path().apply {
        fillType = PathFillType.EvenOdd
        moveTo(p(0f), p(94f))
        lineTo(p(163f), p(0f))
        lineTo(p(396f), p(205f))
        arcTo(around(136f), startAngleDegrees = -45f, sweepAngleDegrees = 45f, forceMoveTo = false)
        lineTo(p(436f), p(0f))
        lineTo(p(600f), p(0f))
        lineTo(p(600f), p(507f))
        lineTo(p(436f), p(602f))
        lineTo(p(204f), p(397f))
        arcTo(around(136f), startAngleDegrees = 135f, sweepAngleDegrees = 45f, forceMoveTo = false)
        lineTo(p(163f), p(602f))
        lineTo(p(0f), p(602f))
        close()
        addOval(around(79f))
    }
}
