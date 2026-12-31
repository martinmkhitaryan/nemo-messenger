package org.nemo

import android.content.Context
import android.content.Intent
import android.graphics.Color
import android.os.Bundle
import android.util.Log
import android.util.Size
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContract
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.ui.viewinterop.AndroidView
import java.util.concurrent.Executors

private const val FOUND = "org.nemo.SCANNED"

/** Opens the camera. Gives back the text of a Nemo code, or null if the user left before. */
internal object ScanLink : ActivityResultContract<Unit, String?>() {
    override fun createIntent(context: Context, input: Unit): Intent = Intent(context, ScanActivity::class.java)

    override fun parseResult(resultCode: Int, intent: Intent?): String? = intent?.getStringExtra(FOUND)
}

/** Looks through the camera until a Nemo code is in view. */
internal class ScanActivity : ComponentActivity() {
    private val reader = Executors.newSingleThreadExecutor()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val bars = SystemBarStyle.dark(Color.TRANSPARENT)
        enableEdgeToEdge(bars, bars)
        val picture = PreviewView(this).apply { keepScreenOn = true }
        val theme = loadThemeMode()
        setContent {
            NemoTheme(theme, {}) { ScanPage(onBack = ::finish) { AndroidView({ picture }, it) } }
        }
        val camera = ProcessCameraProvider.getInstance(this)
        camera.addListener({
            try {
                if (!isDestroyed) camera.get().show(picture)
            } catch (e: Exception) {
                Log.w("ScanActivity", "Could not open the camera", e)
                Toast.makeText(this, "Could not open the camera", Toast.LENGTH_SHORT).show()
                finish()
            }
        }, mainExecutor)
    }

    private fun ProcessCameraProvider.show(picture: PreviewView) {
        val preview = Preview.Builder().build()
        preview.setSurfaceProvider(picture.surfaceProvider)
        // The codes are dense. The usual 640 x 480 is too coarse for them.
        val fine = ResolutionStrategy(Size(1_920, 1_080), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER)
        val frames = ImageAnalysis.Builder()
            .setResolutionSelector(ResolutionSelector.Builder().setResolutionStrategy(fine).build())
            .build()
        frames.setAnalyzer(reader) { frame -> frame.use(::read) }
        val back = CameraSelector.DEFAULT_BACK_CAMERA
        bindToLifecycle(this@ScanActivity, if (hasCamera(back)) back else CameraSelector.DEFAULT_FRONT_CAMERA, preview, frames)
    }

    private fun read(frame: ImageProxy) {
        // The first plane is the brightness, and a code needs no more. Its last row can end early.
        val plane = frame.planes[0]
        val luma = ByteArray(plane.rowStride * frame.height)
        plane.buffer.get(luma, 0, minOf(plane.buffer.remaining(), luma.size))
        val text = decodeQrLuma(luma, plane.rowStride, frame.width, frame.height)?.takeIf(::hasLink) ?: return
        runOnUiThread {
            if (isFinishing) return@runOnUiThread
            setResult(RESULT_OK, Intent().putExtra(FOUND, text))
            finish()
        }
    }

    override fun onDestroy() {
        reader.shutdown()
        super.onDestroy()
    }
}
