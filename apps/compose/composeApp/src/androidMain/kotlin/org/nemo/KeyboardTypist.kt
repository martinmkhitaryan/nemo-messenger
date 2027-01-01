package org.nemo

import android.content.Context
import android.content.Intent
import android.database.ContentObserver
import android.os.Handler
import android.os.Looper
import android.os.VibrationAttributes
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.provider.Settings
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.ExtractedTextRequest
import android.view.inputmethod.InputConnection
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.PlatformTextInputMethodRequest
import java.io.File

internal actual fun keyboardPrefsFile(): File? = appContext?.let { File(it.filesDir, "keyboard") }

/**
 * Not as a touch: Android drops those when touch vibration is off for the whole phone, and on
 * some phones in battery saver. Nemo's keyboard has a switch of its own.
 */
internal actual fun vibrateKey() {
    val vibrator = appContext?.getSystemService(VibratorManager::class.java)?.defaultVibrator ?: return
    val click = VibrationEffect.EFFECT_CLICK
    val known = vibrator.areAllEffectsSupported(click) == Vibrator.VIBRATION_EFFECT_SUPPORT_YES
    vibrator.vibrate(
        if (known) VibrationEffect.createPredefined(click) else VibrationEffect.createOneShot(25, VibrationEffect.DEFAULT_AMPLITUDE),
        VibrationAttributes.createForUsage(VibrationAttributes.USAGE_HARDWARE_FEEDBACK),
    )
}

@Composable
internal actual fun rememberPhoneVibration(): PhoneVibration {
    val ctx = LocalContext.current
    var on by remember { mutableStateOf(ctx.vibrationIsOn()) }
    DisposableEffect(ctx) {
        val watch = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean) {
                on = ctx.vibrationIsOn()
            }
        }
        ctx.contentResolver.registerContentObserver(Settings.System.getUriFor(Settings.System.VIBRATE_ON), false, watch)
        onDispose { ctx.contentResolver.unregisterContentObserver(watch) }
    }
    // Only the user can change it, and Android has no page with just this.
    return PhoneVibration(on) { runCatching { ctx.startActivity(Intent(Settings.ACTION_SOUND_SETTINGS)) } }
}

private fun Context.vibrationIsOn(): Boolean = Settings.System.getInt(contentResolver, Settings.System.VIBRATE_ON, 1) != 0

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
