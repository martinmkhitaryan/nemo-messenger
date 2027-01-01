package org.nemo

import android.Manifest
import android.app.Activity
import android.app.KeyguardManager
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.pm.PackageManager
import android.os.Bundle
import android.view.WindowManager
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
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.window.PopupProperties
import androidx.core.content.ContextCompat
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
    val latest = rememberUpdatedState(onText)
    val scan = rememberLauncherForActivityResult(ScanLink) { text -> if (text != null) latest.value(text) }
    val camera = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) {
            scan.launch(Unit)
        } else {
            Toast.makeText(ctx, "Camera permission is required to scan a code", Toast.LENGTH_SHORT).show()
        }
    }
    return remember(scan, camera) {
        {
            when (ContextCompat.checkSelfPermission(ctx, Manifest.permission.CAMERA)) {
                PackageManager.PERMISSION_GRANTED -> scan.launch(Unit)
                else -> camera.launch(Manifest.permission.CAMERA)
            }
        }
    }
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

internal actual fun isPhone(): Boolean = true

/** A focusable popup closes the keyboard, unless its window says that it does not need one. */
internal actual fun menuOverKeyboard() = PopupProperties(
    flags = WindowManager.LayoutParams.FLAG_WATCH_OUTSIDE_TOUCH or WindowManager.LayoutParams.FLAG_ALT_FOCUSABLE_IM,
)

/** Android asks for a permission only when the phone is unlocked. */
private fun Context.onceUnlocked(ask: () -> Unit) {
    val lock = getSystemService(KeyguardManager::class.java)
    if (this !is Activity || !lock.isKeyguardLocked) return ask()
    lock.requestDismissKeyguard(
        this,
        object : KeyguardManager.KeyguardDismissCallback() {
            override fun onDismissSucceeded() = ask()
        },
    )
}

@Composable
actual fun rememberEnsureMic(onReady: () -> Unit): () -> Unit =
    rememberEnsure(Manifest.permission.RECORD_AUDIO, "Microphone permission is required for voice calls", onReady)

@Composable
actual fun rememberEnsureCamera(onReady: () -> Unit): () -> Unit =
    rememberEnsure(Manifest.permission.CAMERA, "Camera permission is required for video", onReady)

@Composable
private fun rememberEnsure(permission: String, without: String, onReady: () -> Unit): () -> Unit {
    val ctx = LocalContext.current
    val latest = rememberUpdatedState(onReady)
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) {
            latest.value.invoke()
        } else {
            Toast.makeText(ctx, without, Toast.LENGTH_SHORT).show()
        }
    }
    return remember(launcher) {
        {
            when (ContextCompat.checkSelfPermission(ctx, permission)) {
                PackageManager.PERMISSION_GRANTED -> latest.value.invoke()
                else -> ctx.onceUnlocked { launcher.launch(permission) }
            }
        }
    }
}
