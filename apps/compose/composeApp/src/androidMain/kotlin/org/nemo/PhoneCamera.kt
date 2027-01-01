package org.nemo

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.Bitmap
import android.hardware.display.DisplayManager
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.util.Size
import android.view.Display
import android.view.WindowManager
import androidx.activity.compose.LocalActivity
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.lifecycle.awaitInstance
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import uniffi.nemo.CameraPicture
import uniffi.nemo.NemoClient
import java.nio.ByteBuffer
import java.util.concurrent.Executors

/** Twenty pictures a second are enough. */
private const val FRAME_NANOS = 45_000_000L

internal actual fun pictureOf(width: Int, height: Int, rgba: ByteArray): ImageBitmap {
    val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
    bitmap.copyPixelsFromBuffer(ByteBuffer.wrap(rgba))
    return bitmap.asImageBitmap()
}

/** [CallService] does it, because a call goes on outside Nemo. */
internal actual fun film(client: NemoClient) = Unit

@Composable
internal actual fun StayAwake() {
    val window = LocalActivity.current?.window ?: return
    DisposableEffect(window) {
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        onDispose { window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) }
    }
}

/** The front camera, until this is cancelled. All of it on the main thread, except the pictures. */
internal suspend fun filmWithPhone(ctx: Context, client: NemoClient) {
    val camera = ProcessCameraProvider.awaitInstance(ctx)
    val small = ResolutionStrategy(Size(640, 480), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER)
    val look = ImageAnalysis.Builder()
        .setResolutionSelector(ResolutionSelector.Builder().setResolutionStrategy(small).build())
        .build()
    val reader = Executors.newSingleThreadExecutor()
    look.setAnalyzer(reader, PhonePictures(client))
    val front = CameraSelector.DEFAULT_FRONT_CAMERA
    val filming = Filming()
    try {
        runCatching { client.setCamera(true) }
        filming.lifecycle.currentState = Lifecycle.State.RESUMED
        camera.bindToLifecycle(filming, if (camera.hasCamera(front)) front else CameraSelector.DEFAULT_BACK_CAMERA, look)
        turns(ctx).collect { look.targetRotation = it }
    } finally {
        camera.unbind(look)
        filming.lifecycle.currentState = Lifecycle.State.DESTROYED
        reader.shutdown()
        runCatching { client.setCamera(false) }
    }
}

/** The camera stays on for as long as we say, and not for as long as a page is in view. */
private class Filming : LifecycleOwner {
    override val lifecycle = LifecycleRegistry(this)
}

/** How the phone is held. The app stays as it is when it is turned, so the camera has to hear about it. */
private fun turns(ctx: Context): Flow<Int> = callbackFlow {
    val displays = ctx.getSystemService(DisplayManager::class.java)
    fun tell() {
        displays.getDisplay(Display.DEFAULT_DISPLAY)?.let { trySend(it.rotation) }
    }
    val watch = object : DisplayManager.DisplayListener {
        override fun onDisplayAdded(displayId: Int) = Unit

        override fun onDisplayRemoved(displayId: Int) = Unit

        override fun onDisplayChanged(displayId: Int) = tell()
    }
    displays.registerDisplayListener(watch, Handler(Looper.getMainLooper()))
    tell()
    awaitClose { displays.unregisterDisplayListener(watch) }
}.distinctUntilChanged()

/** Whether somebody can use the phone: its screen is not off. */
internal fun screenIsOn(ctx: Context): Flow<Boolean> = callbackFlow {
    val watch = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            trySend(intent.action == Intent.ACTION_SCREEN_ON)
        }
    }
    val changes = IntentFilter(Intent.ACTION_SCREEN_ON).apply { addAction(Intent.ACTION_SCREEN_OFF) }
    ctx.registerReceiver(watch, changes)
    trySend(ctx.getSystemService(PowerManager::class.java).isInteractive)
    awaitClose { ctx.unregisterReceiver(watch) }
}.distinctUntilChanged()

private class PhonePictures(private val client: NemoClient) : ImageAnalysis.Analyzer {
    private var last = 0L

    override fun analyze(image: ImageProxy) = image.use(::give)

    private fun give(frame: ImageProxy) {
        val now = frame.imageInfo.timestamp
        if (now - last in 0 until FRAME_NANOS) return
        last = now
        val (y, u, v) = frame.planes
        val picture = CameraPicture(
            width = frame.width.toUInt(),
            height = frame.height.toUInt(),
            y = y.bytes(),
            u = u.bytes(),
            v = v.bytes(),
            yStride = y.rowStride.toUInt(),
            uvStride = u.rowStride.toUInt(),
            uvStep = u.pixelStride.toUInt(),
            turn = frame.imageInfo.rotationDegrees.toUInt(),
        )
        runCatching { client.pushCamera(picture) }
    }

    private fun ImageProxy.PlaneProxy.bytes(): ByteArray = ByteArray(buffer.remaining()).also { buffer.get(it) }
}
