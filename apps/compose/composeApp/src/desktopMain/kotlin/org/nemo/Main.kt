package org.nemo

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.type
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.PopupProperties
import androidx.compose.ui.window.Window
import androidx.compose.ui.window.application
import androidx.compose.ui.window.rememberWindowState
import uniffi.nemo.CallView
import uniffi.nemo.NemoClient
import java.awt.Frame
import java.awt.Toolkit
import java.awt.datatransfer.DataFlavor
import java.awt.datatransfer.StringSelection
import java.awt.event.WindowEvent
import java.awt.event.WindowFocusListener
import java.io.File

fun main() {
    // The icon in the menu bar is white or black, like the others there.
    System.setProperty("apple.awt.enableTemplateImages", "true")
    locateEngine()
    val app = AppWindow()
    if (isInstalled && !startOnce(app)) return
    application {
        var themeMode by remember { mutableStateOf(loadThemeMode()) }
        Window(
            onCloseRequest = { app.close(::exitApplication) },
            visible = app.open,
            title = "Nemo",
            icon = classpathPainter("nemo_logo.png"),
            state = rememberWindowState(width = 1280.dp, height = 800.dp),
            onPreviewKeyEvent = { key ->
                val quit = !onMac && key.type == KeyEventType.KeyDown && key.isCtrlPressed && key.key == Key.Q
                if (quit) exitApplication()
                quit
            },
        ) {
            Watch(app, window)
            NemoTheme(
                mode = themeMode,
                onModeChange = {
                    themeMode = it
                    saveThemeMode(it)
                },
            ) {
                if (isInstalled) {
                    SessionPane(label = "Nemo", vaultDir = File(dataDir, "main"), modifier = Modifier.fillMaxSize())
                } else {
                    TwoPanes()
                }
            }
        }
        if (isInstalled) NemoTray(app)
        Alerts(app, themeMode)
    }
}

/** Tells [app] whether someone is looking at its window. */
@Composable
private fun Watch(app: AppWindow, window: Frame) = DisposableEffect(window) {
    val listener = object : WindowFocusListener {
        override fun windowGainedFocus(e: WindowEvent) {
            app.inFront = true
        }

        override fun windowLostFocus(e: WindowEvent) {
            app.inFront = false
        }
    }
    app.frame = window
    app.inFront = window.isFocused
    window.addWindowFocusListener(listener)
    onDispose { window.removeWindowFocusListener(listener) }
}

/** Two accounts side by side, to try a conversation while developing. */
@Composable
private fun TwoPanes() {
    Row(Modifier.fillMaxSize()) {
        SessionPane(
            label = "Left",
            vaultDir = File(dataDir, "left"),
            modifier = Modifier.weight(1f).fillMaxHeight(),
        )
        VerticalDivider()
        SessionPane(
            label = "Right",
            vaultDir = File(dataDir, "right"),
            modifier = Modifier.weight(1f).fillMaxHeight(),
        )
    }
}

actual fun pickLocalFile(): String? {
    val dlg = java.awt.FileDialog(null as java.awt.Frame?, "Send file", java.awt.FileDialog.LOAD)
    dlg.isVisible = true
    val dir = dlg.directory
    val name = dlg.file
    if (dir.isNullOrEmpty() || name.isNullOrEmpty()) return null
    return File(dir, name).absolutePath
}

actual fun deviceVaultSecret(vaultPath: String): ByteArray = ByteArray(0)

@Composable
actual fun rememberPickFile(onPicked: (String) -> Unit): () -> Unit = {
    pickLocalFile()?.let(onPicked)
}

@Composable
actual fun rememberSaveFile(onResult: (Boolean) -> Unit): (fileName: String, bytes: ByteArray) -> Unit {
    val latest = rememberUpdatedState(onResult)
    return { fileName, bytes ->
        val suggested = fileName.ifBlank { "attachment" }
        val dlg = java.awt.FileDialog(null as java.awt.Frame?, "Save file", java.awt.FileDialog.SAVE)
        dlg.file = suggested
        dlg.isVisible = true
        val dir = dlg.directory
        val name = dlg.file
        if (dir.isNullOrEmpty() || name.isNullOrEmpty()) {
            latest.value.invoke(false)
        } else {
            try {
                File(dir, name).writeBytes(bytes)
                latest.value.invoke(true)
            } catch (_: Throwable) {
                latest.value.invoke(false)
            }
        }
    }
}

@Composable
actual fun rememberScanQr(onText: (String) -> Unit): () -> Unit {
    val latest = rememberUpdatedState(onText)
    return {
        val dlg = java.awt.FileDialog(null as java.awt.Frame?, "Scan QR image", java.awt.FileDialog.LOAD)
        dlg.isVisible = true
        val dir = dlg.directory
        val name = dlg.file
        if (!dir.isNullOrEmpty() && !name.isNullOrEmpty()) {
            val file = java.io.File(dir, name)
            val image = javax.imageio.ImageIO.read(file)
            if (image != null) {
                val w = image.width
                val h = image.height
                val pixels = IntArray(w * h)
                image.getRGB(0, 0, w, h, pixels, 0, w)
                decodeQrArgb(pixels, w, h)?.let(latest.value)
            }
        }
    }
}

actual fun defaultHomeUrl(): String = "https://localhost:8443"

actual fun copyToClipboard(text: String) {
    Toolkit.getDefaultToolkit().systemClipboard.setContents(StringSelection(text), null)
}

internal actual fun pasteFromClipboard(): String? = runCatching {
    Toolkit.getDefaultToolkit().systemClipboard.getData(DataFlavor.stringFlavor) as? String
}.getOrNull()

@Suppress("UNUSED_PARAMETER")
@Composable
actual fun NemoBackHandler(enabled: Boolean, onBack: () -> Unit) {
    // Desktop has no system back gesture; Escape / window chrome stay as-is.
}

internal actual fun isPhone(): Boolean = false

internal actual fun menuOverKeyboard() = PopupProperties(focusable = true)

internal actual fun stopRinging(client: NemoClient) = Ringtone.stop(client)

internal actual fun onCallChanged(client: NemoClient, previous: CallView?, next: CallView?) {
    if (next?.phase == "ringing") Ringtone.start(client, next.remainingMillis()) else Ringtone.stop(client)
    if (next != null && next.phase != "ringing") {
        VaultStores.findByClient(client)?.let { DesktopCallAudio.start(client, it.sound) }
    } else if (previous != null && previous.phase != "ringing") {
        DesktopCallAudio.stop(client)
    }
}

/** The system asks by itself when the camera is used for the first time. */
@Composable
actual fun rememberEnsureCamera(onReady: () -> Unit): () -> Unit = rememberEnsureMic(onReady)

@Composable
actual fun rememberEnsureMic(onReady: () -> Unit): () -> Unit {
    val latest = rememberUpdatedState(onReady)
    return { latest.value.invoke() }
}
