package org.nemo

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.nemo.CodeCamera
import uniffi.nemo.CodeCameraInterface
import uniffi.nemo.FfiException

private const val WAIT_MILLIS = 250

/** Opens the camera of this computer. The tests have another one. */
internal val LocalCodeCamera = staticCompositionLocalOf<() -> CodeCameraInterface> { { CodeCamera() } }

/** Looks through the camera of a computer until a Nemo code is in view. A phone has a [ScanPage] instead. */
@Composable
internal fun ScanByComputer(onBack: () -> Unit, onPicture: () -> Unit, onText: (String) -> Unit) {
    val open = LocalCodeCamera.current
    val scope = rememberCoroutineScope()
    val latest by rememberUpdatedState(onText)
    var seen by remember { mutableStateOf<ImageBitmap?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    DisposableEffect(open) {
        val camera = open()
        scope.launch {
            try {
                // It ends with `stop`.
                withContext(Dispatchers.IO) { camera.film() }
            } catch (e: FfiException) {
                seen = null
                problem = friendlyErrorMessage(e)
            }
        }
        scope.launch { camera.lookForCode(onSeen = { seen = it }, onText = { latest(it) }) }
        onDispose { camera.stop() }
    }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
        TopCard("Scan QR", onBack) {
            Box(
                Modifier.widthIn(max = 312.dp).fillMaxWidth().aspectRatio(1f)
                    .clip(RoundedCornerShape(22.dp)).background(Color.Black.copy(alpha = 0.35f)),
                contentAlignment = Alignment.Center,
            ) {
                Picture("Camera", mirrored = true, Modifier.fillMaxSize(), fill = true) { seen }
                problem?.let { Text(it, Modifier.padding(20.dp), color = Color.White, textAlign = TextAlign.Center) }
            }
            CardButton("Open a picture", enabled = true, onClick = onPicture)
        }
    }
}

/** Shows every picture, and ends with the first Nemo code. */
private suspend fun CodeCameraInterface.lookForCode(onSeen: (ImageBitmap) -> Unit, onText: (String) -> Unit) {
    var number = 0UL
    while (true) {
        val next = withContext(Dispatchers.IO) { next(number) } ?: continue
        number = next.picture.number
        val text = withContext(Dispatchers.Default) {
            onSeen(pictureOf(next.picture.width.toInt(), next.picture.height.toInt(), next.picture.rgba))
            decodeQrLuma(next.light, next.lightWidth.toInt(), next.lightWidth.toInt(), next.lightHeight.toInt())
        }
        if (text != null && hasLink(text)) return onText(text)
    }
}

/** Nothing when there is none for a while. */
private fun CodeCameraInterface.next(after: ULong) = runCatching { waitPicture(after, WAIT_MILLIS.toUInt()) }.getOrNull()
