package org.nemo

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Window
import androidx.compose.ui.window.WindowPosition
import androidx.compose.ui.window.rememberWindowState
import java.awt.Desktop
import java.awt.Frame
import java.awt.Taskbar
import java.awt.event.WindowEvent
import java.awt.event.WindowFocusListener

/** The window of the app, which knows whether someone is looking at it. Null in tests. */
internal val LocalAppWindow = staticCompositionLocalOf<Frame?> { null }

/** The call card in a corner of the screen, above every other app, until the call is taken or Nemo comes to the front. */
@Composable
internal actual fun CallAlert(call: CallScreen?) {
    val app = LocalAppWindow.current ?: return
    var inFront by remember(app) { mutableStateOf(app.isFocused) }
    DisposableEffect(app) {
        val listener = object : WindowFocusListener {
            override fun windowGainedFocus(e: WindowEvent) {
                inFront = true
            }

            override fun windowLostFocus(e: WindowEvent) {
                inFront = false
            }
        }
        app.addWindowFocusListener(listener)
        onDispose { app.removeWindowFocusListener(listener) }
    }
    if (inFront || call?.phase != "ringing") return
    DisposableEffect(Unit) {
        bounce(true)
        onDispose { bounce(false) }
    }
    Window(
        onCloseRequest = call.onHangUp,
        state = rememberWindowState(position = WindowPosition(Alignment.TopEnd), size = DpSize(430.dp, 130.dp)),
        title = call.name,
        undecorated = true,
        transparent = true,
        resizable = false,
        // Whoever is typing somewhere else goes on typing there.
        focusable = false,
        alwaysOnTop = true,
    ) {
        val answer = {
            bringToFront(app)
            call.onAnswer()
        }
        CallCard(call.copy(onAnswer = answer), Modifier.fillMaxWidth().padding(20.dp), onOpen = { bringToFront(app) })
    }
}

/** In the Dock or the taskbar. Not every system can. */
private fun bounce(on: Boolean) {
    runCatching { Taskbar.getTaskbar().requestUserAttention(on, true) }
}

private fun bringToFront(app: Frame) {
    app.extendedState = app.extendedState and Frame.ICONIFIED.inv()
    app.toFront()
    runCatching { Desktop.getDesktop().requestForeground(true) }
}
