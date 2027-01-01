package org.nemo

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.platform.PlatformTextInputMethodRequest
import androidx.compose.ui.text.input.CommitTextCommand
import androidx.compose.ui.text.input.DeleteSurroundingTextCommand
import androidx.compose.ui.text.input.EditCommand
import androidx.compose.ui.text.input.SetSelectionCommand
import java.io.File

/** A computer has a keyboard. */
internal actual fun keyboardPrefsFile(): File? = null

internal actual fun vibrateKey() = Unit

@Composable
internal actual fun rememberPhoneVibration(): PhoneVibration = remember { PhoneVibration(on = true, change = {}) }

/** Only tests type with Nemo's keyboard on a computer. */
@OptIn(ExperimentalComposeUiApi::class)
internal actual fun PlatformTextInputMethodRequest.typist(): Typist = object : Typist {
    private fun edit(command: EditCommand) = onEditCommand(listOf(command))

    override fun type(text: String) = edit(CommitTextCommand(text, 1))

    override fun before(max: Int): String = value().let { it.text.substring(0, it.selection.min).takeLast(max) }

    override fun after(max: Int): String = value().let { it.text.substring(it.selection.max).take(max) }

    override fun hasSelection(): Boolean = !value().selection.collapsed

    override fun delete(chars: Int) = edit(DeleteSurroundingTextCommand(chars, 0))

    override fun moveCursor(chars: Int) {
        val to = value().let { (it.selection.end + chars).coerceIn(0, it.text.length) }
        edit(SetSelectionCommand(to, to))
    }

    override fun enter() {
        if (imeOptions.singleLine) onImeAction?.invoke(imeOptions.imeAction) else type("\n")
    }
}
