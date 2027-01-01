package org.nemo

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.ImageBitmap
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.launch
import uniffi.nemo.NemoClient

private const val WAIT_MILLIS = 250
private const val PAUSE_MILLIS = 20L

/** The cameras of a call. [pictures] gives what ours or theirs shows, and nothing while it is off. */
internal class CallVideo(val pictures: (ours: Boolean) -> Flow<ImageBitmap?> = { emptyFlow() }) {
    /** Ours is on. Every call starts without. */
    val camera = MutableStateFlow(false)
}

/** Only while someone looks, and never more than can be drawn. */
internal fun NemoClient.pictures(ours: Boolean): Flow<ImageBitmap?> = flow {
    var number = 0UL
    while (true) {
        val next = runCatching { waitPicture(ours, number, WAIT_MILLIS.toUInt()) }.getOrNull()
        if (next == null) {
            // It does not wait when there is no call.
            delay(PAUSE_MILLIS)
            continue
        }
        number = next.number
        emit(if (next.rgba.isEmpty()) null else pictureOf(next.width.toInt(), next.height.toInt(), next.rgba))
    }
}.conflate().flowOn(Dispatchers.IO)

/** Four bytes for every pixel: red, green, blue and 255. */
internal expect fun pictureOf(width: Int, height: Int, rgba: ByteArray): ImageBitmap

/** Films until the camera is off, on a computer. A phone does it in [CameraFeed]. */
internal expect fun film(client: NemoClient)

/** Films while the camera is on and Nemo is in view, on a phone. A computer does it in [film]. */
@Composable
internal expect fun CameraFeed(store: NemoVaultStore)

/** The screen does not go dark while this is shown. */
@Composable
internal expect fun StayAwake()

/** What the cameras of a call show right now. */
@Stable
internal class CallPictures {
    var theirs by mutableStateOf<ImageBitmap?>(null)
    var ours by mutableStateOf<ImageBitmap?>(null)

    /** Width by height. It changes much less often than the picture. */
    val theirShape by derivedStateOf { theirs?.shape }
    val ourShape by derivedStateOf { ours?.shape }

    val any: Boolean get() = theirShape != null || ourShape != null

    private val ImageBitmap.shape: Float get() = width.toFloat() / height
}

/** The last ones stay when the call is over, for as long as it takes to leave the screen. */
@Composable
internal fun rememberPictures(call: CallScreen?): CallPictures {
    val id = rememberLast(call)?.id
    val pictures = remember(id) { CallPictures() }
    val video = call?.video?.takeIf { call.hasVideo }
    LaunchedEffect(pictures, video) {
        if (video == null) return@LaunchedEffect
        launch { video.pictures(false).collect { pictures.theirs = it } }
        launch { video.pictures(true).collect { pictures.ours = it } }
    }
    return pictures
}
