package org.nemo

import androidx.compose.runtime.Composable

/** Platform path helpers and side-effecting APIs. Paths are absolute filesystem strings. */
expect fun pickLocalFile(): String?

expect fun deviceVaultSecret(vaultPath: String): ByteArray

expect fun defaultHomeUrl(): String

expect fun copyToClipboard(text: String)

/** The copied text, or null when nothing or something else was copied. */
internal expect fun pasteFromClipboard(): String?

/** System / gesture back. Android only; desktop is a no-op. */
@Composable
expect fun NemoBackHandler(enabled: Boolean = true, onBack: () -> Unit)

/** True on a phone, where the message field is a little lower. */
internal expect fun isPhone(): Boolean
