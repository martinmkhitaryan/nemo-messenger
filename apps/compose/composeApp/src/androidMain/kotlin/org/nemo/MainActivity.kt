package org.nemo

import android.Manifest
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.BitmapFactory
import android.os.Bundle
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

internal var appContext: Context? = null

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        appContext = applicationContext
        enableEdgeToEdge()
        val vault = File(filesDir, "vault")
        setContent {
            var themeMode by remember { mutableStateOf(loadThemeMode()) }
            NemoTheme(
                mode = themeMode,
                onModeChange = {
                    themeMode = it
                    saveThemeMode(it)
                },
            ) {
                SessionPane(
                    label = "Nemo",
                    vaultDir = vault,
                    modifier = Modifier.fillMaxSize(),
                )
            }
        }
    }

    override fun onResume() {
        super.onResume()
        // Covers the reboot case: start the saved sync mode (foreground
        // idles until the first unlock hands it a client via publishClient).
        // Also brings the service back after the system stopped it.
        applyNotifyMode(loadNotifyMode())
        VaultStores.setForeground(true)
    }

    override fun onPause() {
        VaultStores.setForeground(false)
        super.onPause()
    }
}

actual fun pickLocalFile(): String? = null

@Composable
actual fun rememberPickFile(onPicked: (String) -> Unit): () -> Unit {
    val ctx = LocalContext.current
    val latest = rememberUpdatedState(onPicked)
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.GetContent()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        val name = uri.lastPathSegment?.substringAfterLast('/') ?: "attachment"
        val out = File(ctx.cacheDir, "nemo-$name")
        ctx.contentResolver.openInputStream(uri)?.use { input ->
            out.outputStream().use { input.copyTo(it) }
        } ?: return@rememberLauncherForActivityResult
        latest.value.invoke(out.absolutePath)
    }
    return remember(launcher) {
        { launcher.launch("*/*") }
    }
}

@Composable
actual fun rememberSaveFile(onResult: (Boolean) -> Unit): (fileName: String, bytes: ByteArray) -> Unit {
    val ctx = LocalContext.current
    val latest = rememberUpdatedState(onResult)
    var pending by remember { mutableStateOf<ByteArray?>(null) }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("*/*")) { uri ->
        val bytes = pending
        pending = null
        if (uri == null || bytes == null) {
            latest.value.invoke(false)
            return@rememberLauncherForActivityResult
        }
        try {
            ctx.contentResolver.openOutputStream(uri)?.use { it.write(bytes) }
                ?: run {
                    latest.value.invoke(false)
                    return@rememberLauncherForActivityResult
                }
            latest.value.invoke(true)
        } catch (_: Throwable) {
            latest.value.invoke(false)
        }
    }
    return remember(launcher) {
        { fileName, bytes ->
            pending = bytes
            launcher.launch(fileName.ifBlank { "attachment" })
        }
    }
}

@Composable
actual fun rememberScanQr(onText: (String) -> Unit): () -> Unit {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val latest = rememberUpdatedState(onText)
    // A full picture: the preview thumbnail is too small for a contact card.
    val file = remember(ctx) { File(ctx.cacheDir, "scan/qr.jpg") }
    val photo = rememberLauncherForActivityResult(ActivityResultContracts.TakePicture()) { taken ->
        if (!taken) return@rememberLauncherForActivityResult
        scope.launch {
            val text = withContext(Dispatchers.Default) { decodeQrPhoto(file) }
            file.delete()
            if (text != null) {
                latest.value.invoke(text)
            } else {
                Toast.makeText(ctx, "No QR code found in the picture", Toast.LENGTH_SHORT).show()
            }
        }
    }
    val takePhoto = {
        file.parentFile?.mkdirs()
        photo.launch(FileProvider.getUriForFile(ctx, "${ctx.packageName}.scan", file))
    }
    val camera = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) takePhoto()
    }
    return remember(photo, camera) {
        {
            when (ContextCompat.checkSelfPermission(ctx, Manifest.permission.CAMERA)) {
                PackageManager.PERMISSION_GRANTED -> takePhoto()
                else -> camera.launch(Manifest.permission.CAMERA)
            }
        }
    }
}

private const val SCAN_MAX_PX = 2_000

private fun decodeQrPhoto(file: File): String? {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeFile(file.path, bounds)
    val options = BitmapFactory.Options()
    options.inSampleSize = 1
    while (maxOf(bounds.outWidth, bounds.outHeight) / options.inSampleSize > SCAN_MAX_PX) {
        options.inSampleSize *= 2
    }
    val bitmap = BitmapFactory.decodeFile(file.path, options) ?: return null
    val w = bitmap.width
    val h = bitmap.height
    val pixels = IntArray(w * h)
    bitmap.getPixels(pixels, 0, w, 0, 0, w, h)
    return decodeQrArgb(pixels, w, h)
}

actual fun defaultHomeUrl(): String = "https://10.0.2.2:8443"

actual fun copyToClipboard(text: String) {
    val ctx = appContext ?: return
    val clipboard = ctx.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
    clipboard.setPrimaryClip(ClipData.newPlainText("nemo", text))
}

internal actual fun pasteFromClipboard(): String? {
    val ctx = appContext ?: return null
    val clipboard = ctx.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
    val clip = clipboard.primaryClip?.takeIf { it.itemCount > 0 } ?: return null
    return clip.getItemAt(0).coerceToText(ctx)?.toString()
}

@Composable
actual fun NemoBackHandler(enabled: Boolean, onBack: () -> Unit) {
    androidx.activity.compose.BackHandler(enabled = enabled, onBack = onBack)
}

internal actual fun messageSendFlyDurationMs(): Int = 460

internal actual fun messageSendFlyMobileFeel(): Boolean = true

@Composable
actual fun rememberEnsureMic(onReady: () -> Unit): () -> Unit {
    val ctx = LocalContext.current
    val latest = rememberUpdatedState(onReady)
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) {
            latest.value.invoke()
        } else {
            Toast.makeText(ctx, "Microphone permission is required for voice calls", Toast.LENGTH_SHORT).show()
        }
    }
    return remember(launcher) {
        {
            when (ContextCompat.checkSelfPermission(ctx, Manifest.permission.RECORD_AUDIO)) {
                PackageManager.PERMISSION_GRANTED -> latest.value.invoke()
                else -> launcher.launch(Manifest.permission.RECORD_AUDIO)
            }
        }
    }
}
