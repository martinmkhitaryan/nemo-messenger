package org.nemo

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.toComposeImageBitmap
import org.jetbrains.skia.ColorAlphaType
import org.jetbrains.skia.ColorInfo
import org.jetbrains.skia.ColorSpace
import org.jetbrains.skia.ColorType
import org.jetbrains.skia.Image
import org.jetbrains.skia.ImageInfo
import uniffi.nemo.NemoClient

internal actual fun pictureOf(width: Int, height: Int, rgba: ByteArray): ImageBitmap {
    val info = ImageInfo(ColorInfo(ColorType.RGBA_8888, ColorAlphaType.OPAQUE, ColorSpace.sRGB), width, height)
    return Image.makeRaster(info, rgba, width * 4).toComposeImageBitmap()
}

internal actual fun film(client: NemoClient) = client.film()

@Composable
internal actual fun CameraFeed(store: NemoVaultStore) = Unit

/** A Mac has a program for it. */
@Composable
internal actual fun StayAwake() {
    DisposableEffect(Unit) {
        val awake = if (System.getProperty("os.name").startsWith("Mac")) {
            runCatching { ProcessBuilder("/usr/bin/caffeinate", "-d", "-w", "${ProcessHandle.current().pid()}").start() }.getOrNull()
        } else {
            null
        }
        onDispose { awake?.destroy() }
    }
}
