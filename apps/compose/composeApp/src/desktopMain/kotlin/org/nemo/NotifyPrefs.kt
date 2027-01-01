package org.nemo

import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberUpdatedState
import uniffi.nemo.NemoClient
import java.io.File

internal actual val hasNotifyModes: Boolean = false

internal actual fun loadNotifyMode(): NemoNotifyMode {
    val raw = notifyFile().takeIf { it.isFile }?.readText()?.trim().orEmpty()
    // Foreground is the default: real-time delivery unless the user opts out.
    return NemoNotifyMode.entries.find { it.name.equals(raw, ignoreCase = true) }
        ?: NemoNotifyMode.Foreground
}

internal actual fun saveNotifyMode(mode: NemoNotifyMode) {
    val file = notifyFile()
    file.parentFile?.mkdirs()
    file.writeText(mode.name)
}

private fun notifyFile(): File = File(dataDir, "notify_mode")

/** Desktop has no background delivery: the app syncs only while it runs. */
internal actual fun applyNotifyMode(mode: NemoNotifyMode) {
    // No-op.
}

internal actual fun publishClient(client: NemoClient?) {
    // No-op.
}

/** What the desktop has shown lasts only until it ends. */
internal actual fun forgetNotified() = Unit

/** Desktop has no tray rows to clear. */
internal actual fun dismissTrayForChat(store: NemoVaultStore, convId: String) {
    // No-op.
}

internal actual fun areNotificationsAllowed(): Boolean = true

internal actual fun openSystemNotificationSettings() {
    // No-op.
}

@Composable
internal actual fun rememberEnsureNotifications(onReady: () -> Unit): () -> Unit {
    val latest = rememberUpdatedState(onReady)
    return { latest.value.invoke() }
}
