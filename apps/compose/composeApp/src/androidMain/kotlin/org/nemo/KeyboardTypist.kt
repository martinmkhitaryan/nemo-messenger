package org.nemo

import android.os.VibrationAttributes
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.ExtractedTextRequest
import android.view.inputmethod.InputConnection
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.platform.PlatformTextInputMethodRequest
import java.io.File

internal actual fun keyboardPrefsFile(): File? = appContext?.let { File(it.filesDir, "keyboard") }

/**
 * Not as a touch: Android drops those when touch vibration is off for the whole phone, and
 * whenever the phone saves battery. Nemo's keyboard has levels of its own.
 */
internal actual fun vibrateKey(level: KeyVibration) {
    val (effect, millis) = when (level) {
        KeyVibration.Off -> return
        KeyVibration.Light -> VibrationEffect.EFFECT_TICK to 15L
        KeyVibration.Medium -> VibrationEffect.EFFECT_CLICK to 25L
        KeyVibration.Strong -> VibrationEffect.EFFECT_HEAVY_CLICK to 40L
    }
    val vibrator = appContext?.getSystemService(VibratorManager::class.java)?.defaultVibrator ?: return
    // A phone that does not have the effect gets a plain one, so that the levels differ there too.
    val known = vibrator.areAllEffectsSupported(effect) == Vibrator.VIBRATION_EFFECT_SUPPORT_YES
    vibrator.vibrate(
        if (known) VibrationEffect.createPredefined(effect) else VibrationEffect.createOneShot(millis, VibrationEffect.DEFAULT_AMPLITUDE),
        VibrationAttributes.createForUsage(VibrationAttributes.USAGE_HARDWARE_FEEDBACK),
    )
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
