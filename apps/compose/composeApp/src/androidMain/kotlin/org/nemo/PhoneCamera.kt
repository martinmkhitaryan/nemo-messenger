package org.nemo

import android.graphics.Bitmap
import android.util.Log
import android.util.Size
import android.view.WindowManager
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.LocalActivity
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalConfiguration
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import uniffi.nemo.CameraPicture
import uniffi.nemo.NemoClient
import java.nio.ByteBuffer
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger

/** Twenty pictures a second are enough. */
private const val FRAME_NANOS = 45_000_000L

internal actual fun pictureOf(width: Int, height: Int, rgba: ByteArray): ImageBitmap {
    val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
    bitmap.copyPixelsFromBuffer(ByteBuffer.wrap(rgba))
    return bitmap.asImageBitmap()
}

internal actual fun film(client: NemoClient) = Unit

@Composable
internal actual fun StayAwake() {
    val window = LocalActivity.current?.window ?: return
    DisposableEffect(window) {
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        onDispose { window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) }
    }
}

/** Android gives no pictures to an app that is not in view, so the camera is off for as long. */
@Composable
internal actual fun CameraFeed(store: NemoVaultStore) {
    val on by store.video.camera.collectAsState()
    val activity = LocalActivity.current as? ComponentActivity
    if (!on || activity == null) return
    val camera = remember(store, activity) { PhoneCamera(activity, store) }
    DisposableEffect(camera) {
        // It is told at once where the activity is already.
        val watch = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_START) camera.start()
            if (event == Lifecycle.Event.ON_STOP) camera.stop()
        }
        activity.lifecycle.addObserver(watch)
        onDispose {
            activity.lifecycle.removeObserver(watch)
            camera.stop()
        }
    }
    val turned = LocalConfiguration.current
    LaunchedEffect(camera, turned) { camera.turn() }
}

/** The app and the call over the lock screen can both be there for a moment, when one takes over from the other. */
private val filming = AtomicInteger()

/** The front camera, for the call of [store]. All of it on the main thread, except the pictures. */
private class PhoneCamera(private val activity: ComponentActivity, private val store: NemoVaultStore) {
    private val client = store.client
    private var reader: ExecutorService? = null
    private var frames: ImageAnalysis? = null
    private var provider: ProcessCameraProvider? = null
    private var last = 0L

    fun start() {
        if (reader != null) return
        val mine = Executors.newSingleThreadExecutor()
        reader = mine
        filming.incrementAndGet()
        runCatching { client.setCamera(true) }
        val coming = ProcessCameraProvider.getInstance(activity)
        coming.addListener({
            if (reader !== mine) return@addListener
            try {
                film(coming.get(), mine)
            } catch (e: Exception) {
                Log.w("PhoneCamera", "Could not open the camera", e)
                Toast.makeText(activity, "Could not open the camera", Toast.LENGTH_SHORT).show()
                store.video.camera.value = false
            }
        }, activity.mainExecutor)
    }

    private fun film(camera: ProcessCameraProvider, reader: ExecutorService) {
        val small = ResolutionStrategy(Size(640, 480), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER)
        val look = ImageAnalysis.Builder()
            .setResolutionSelector(ResolutionSelector.Builder().setResolutionStrategy(small).build())
            .build()
        look.setAnalyzer(reader) { frame -> frame.use(::give) }
        frames = look
        provider = camera
        turn()
        val front = CameraSelector.DEFAULT_FRONT_CAMERA
        camera.bindToLifecycle(activity, if (camera.hasCamera(front)) front else CameraSelector.DEFAULT_BACK_CAMERA, look)
    }

    /** The app stays as it is when the phone is turned, so the camera has to hear about it. */
    fun turn() {
        frames?.targetRotation = activity.display?.rotation ?: return
    }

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

    fun stop() {
        val mine = reader ?: return
        reader = null
        frames?.let { provider?.unbind(it) }
        frames = null
        mine.shutdown()
        if (filming.decrementAndGet() == 0) runCatching { client.setCamera(false) }
    }
}
