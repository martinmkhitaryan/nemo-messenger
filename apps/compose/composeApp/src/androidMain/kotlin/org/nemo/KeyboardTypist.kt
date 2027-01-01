package org.nemo

import android.os.VibrationAttributes
import android.os.VibrationEffect
import android.os.VibratorManager
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.ExtractedTextRequest
import android.view.inputmethod.InputConnection
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.platform.PlatformTextInputMethodRequest
import java.io.File

internal actual fun keyboardPrefsFile(): File? = appContext?.let { File(it.filesDir, "keyboard") }

/** As a touch, so the phone's own switch for touch vibration counts here too. */
internal actual fun vibrateKey(level: KeyVibration) {
    val effect = when (level) {
        KeyVibration.Off -> return
        KeyVibration.Light -> VibrationEffect.EFFECT_TICK
        KeyVibration.Medium -> VibrationEffect.EFFECT_CLICK
        KeyVibration.Strong -> VibrationEffect.EFFECT_HEAVY_CLICK
    }
    appContext?.getSystemService(VibratorManager::class.java)?.defaultVibrator
        ?.vibrate(VibrationEffect.createPredefined(effect), VibrationAttributes.createForUsage(VibrationAttributes.USAGE_TOUCH))
}

/** The same connection that a keyboard app would get, but it stays inside Nemo. */
@OptIn(ExperimentalComposeUiApi::class)
internal actual fun PlatformTextInputMethodRequest.typist(): Typist {
    val info = EditorInfo()
    return ConnectionTypist(createInputConnection(info), info)
}

private class ConnectionTypist(private val field: InputConnection, private val info: EditorInfo) : Typist {
    override fun type(text: String) {
        field.commitText(text, 1)
    }

    override fun before(max: Int): String = field.getTextBeforeCursor(max, 0)?.toString().orEmpty()

    override fun after(max: Int): String = field.getTextAfterCursor(max, 0)?.toString().orEmpty()

    override fun hasSelection(): Boolean = !field.getSelectedText(0).isNullOrEmpty()

    override fun delete(chars: Int) {
        field.deleteSurroundingText(chars, 0)
    }

    override fun moveCursor(chars: Int) {
        val now = field.getExtractedText(ExtractedTextRequest(), 0) ?: return
        val to = (now.startOffset + now.selectionEnd + chars).coerceIn(0, now.startOffset + now.text.length)
        field.setSelection(to, to)
    }

    override fun enter() {
        if (info.inputType and EditorInfo.TYPE_TEXT_FLAG_MULTI_LINE != 0) {
            type("\n")
        } else {
            field.performEditorAction(info.imeOptions and EditorInfo.IME_MASK_ACTION)
        }
    }
}
