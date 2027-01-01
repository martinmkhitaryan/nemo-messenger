package org.nemo

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.window.ApplicationScope
import androidx.compose.ui.window.Tray
import androidx.compose.ui.window.isTraySupported
import com.sun.jna.NativeLibrary
import java.awt.Desktop
import java.awt.EventQueue
import java.awt.Frame
import java.awt.desktop.AppReopenedListener
import java.io.File
import java.io.IOException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.nio.channels.FileChannel
import java.nio.channels.FileLock
import java.nio.channels.OverlappingFileLockException
import java.nio.file.StandardOpenOption
import kotlin.concurrent.thread

/** The window with the chats. An installed Nemo goes on without it: closing it only puts it away. */
internal class AppWindow {
    /** False once it was closed. */
    var open by mutableStateOf(true)
        private set

    /** Someone is looking at it. */
    var inFront by mutableStateOf(false)
    var frame: Frame? = null

    /** New messages in each account since someone last looked. */
    val waitingIn = mutableStateMapOf<NemoVaultStore, Int>()
    val waiting: Int get() = waitingIn.values.sum()

    fun show() = EventQueue.invokeLater {
        open = true
        val window = frame ?: return@invokeLater
        window.isVisible = true
        window.extendedState = window.extendedState and Frame.ICONIFIED.inv()
        window.toFront()
        runCatching { Desktop.getDesktop().requestForeground(true) }
    }

    /**
     * Some Linux desktops have no place for a tray icon. There the window stays in the taskbar, or
     * nobody would find it again, and closing it from there ends Nemo through [exit].
     */
    fun close(exit: () -> Unit) {
        val window = frame
        when {
            !isInstalled -> exit()
            isTraySupported || window == null -> open = false
            window.extendedState and Frame.ICONIFIED != 0 -> exit()
            else -> window.extendedState = window.extendedState or Frame.ICONIFIED
        }
    }
}

/** In the menu bar of a Mac, in the tray elsewhere. */
@Composable
internal fun ApplicationScope.NemoTray(app: AppWindow) {
    if (!isTraySupported) return
    val news = app.waiting > 0
    Tray(
        icon = remember(news) { TrayLogo(news) },
        tooltip = "Nemo",
        onAction = app::show,
        menu = {
            Item("Open Nemo", onClick = app::show)
            Item("Quit", onClick = ::exitApplication)
        },
    )
}

/** The N, with a dot for news. macOS gives it the colour of the menu bar, other systems show it as it is. */
internal class TrayLogo(private val news: Boolean, private val plain: Boolean = onMac) : Painter() {
    override val intrinsicSize = Size.Unspecified

    override fun DrawScope.onDraw() {
        val side = size.minDimension
        val ink = if (plain) Color.Black else Color.White
        if (!plain) drawCircle(Color(0xFF232323))
        drawPath(nemoLogo(side / 2, side * if (plain) 0.74f else 0.5f), ink)
        if (!news) return
        val at = Offset(side * 0.84f, side * 0.17f)
        drawCircle(Color.Transparent, side * 0.22f, at, blendMode = BlendMode.Clear)
        drawCircle(if (plain) ink else HANG_UP, side * 0.15f, at)
    }
}

internal val onMac: Boolean = System.getProperty("os.name").startsWith("Mac")

/** Makes an installed Nemo ready to run without a window. False if it runs already, which then shows its window. */
internal fun startOnce(app: AppWindow): Boolean {
    if (!claimStart(dataDir, app::show)) return false
    // A click on the icon in the Dock.
    runCatching { Desktop.getDesktop().addAppEventListener(AppReopenedListener { app.show() }) }
    if (onMac) runCatching(::stayAwake)
    return true
}

private const val TRIES = 50
private const val TRY_MS = 100L

/** Held until Nemo ends. */
private var claim: FileLock? = null

/**
 * True for one Nemo only, also when two are started at the same moment: both would work on the same account.
 * The other one waits until the first can hear it, and [onStart] is called there.
 */
internal fun claimStart(dir: File, onStart: () -> Unit): Boolean {
    val running = File(dir, "running")
    repeat(TRIES) {
        val mine = lockFile(File(dir, "running.lock"))
        // Nemo up to 0.13.2 runs without the lock.
        if (wakeRunning(running)) return false
        if (mine) {
            runCatching { listenForStarts(running, onStart) }
            return true
        }
        Thread.sleep(TRY_MS)
    }
    return false
}

/** False if another Nemo holds it. The system lets go of it when that one ends, however it does. */
private fun lockFile(file: File): Boolean = try {
    file.parentFile.mkdirs()
    val channel = FileChannel.open(file.toPath(), StandardOpenOption.CREATE, StandardOpenOption.WRITE)
    val lock = channel.tryLock()
    if (lock == null) channel.close() else claim = lock
    lock != null
} catch (_: OverlappingFileLockException) {
    false
} catch (_: IOException) {
    // Not every disk can do this. Nemo starts there all the same.
    true
}

private val HELLO = "nemo".toByteArray()
private const val PATIENCE_MS = 1_000

/** True if Nemo runs already: [file] says where it listens. */
internal fun wakeRunning(file: File): Boolean = runCatching {
    Socket().use {
        it.soTimeout = PATIENCE_MS
        it.connect(InetSocketAddress(InetAddress.getLoopbackAddress(), file.readText().trim().toInt()), PATIENCE_MS)
        // Linux can connect a caller to itself when nobody listens, and it would hear its own hello.
        if (it.localPort == it.port) return@use false
        it.getOutputStream().write(HELLO)
        it.getInputStream().readNBytes(HELLO.size).contentEquals(HELLO)
    }
}.getOrDefault(false)

/** Calls [onStart] whenever someone starts Nemo again. */
internal fun listenForStarts(file: File, onStart: () -> Unit): ServerSocket {
    val door = ServerSocket(0, 0, InetAddress.getLoopbackAddress())
    file.parentFile.mkdirs()
    file.writeText(door.localPort.toString())
    thread(name = "nemo-starts", isDaemon = true) {
        while (!door.isClosed) {
            runCatching {
                door.accept().use {
                    // Whoever comes while the door closes can still be let in, but nobody is at home.
                    if (door.isClosed) return@use
                    it.soTimeout = PATIENCE_MS
                    if (!it.getInputStream().readNBytes(HELLO.size).contentEquals(HELLO)) return@use
                    it.getOutputStream().write(HELLO)
                    onStart()
                }
            }
        }
    }
    return door
}

/** macOS slows down an app without a window, and calls would ring late. The Mac itself may still go to sleep. */
private fun stayAwake() {
    val objc = NativeLibrary.getInstance("objc")
    val send = objc.getFunction("objc_msgSend")
    val type = { name: String -> objc.getFunction("objc_getClass").invokePointer(arrayOf(name)) }
    val selector = { name: String -> objc.getFunction("sel_registerName").invokePointer(arrayOf(name)) }
    val process = send.invokePointer(arrayOf(type("NSProcessInfo"), selector("processInfo")))
    val reason = send.invokePointer(arrayOf(type("NSString"), selector("stringWithUTF8String:"), "Messages and calls"))
    // NSActivityUserInitiatedAllowingIdleSystemSleep
    val activity = send.invokePointer(arrayOf(process, selector("beginActivityWithOptions:reason:"), 0x00EFFFFFL, reason))
    send.invokePointer(arrayOf(activity, selector("retain")))
}
