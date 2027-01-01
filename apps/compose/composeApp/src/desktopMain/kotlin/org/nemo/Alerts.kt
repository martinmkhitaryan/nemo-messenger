package org.nemo

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Window
import androidx.compose.ui.window.WindowPosition
import androidx.compose.ui.window.rememberWindowState
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import uniffi.nemo.DisplayRow
import java.awt.Taskbar

private const val CARDS = 3
private const val CARD_MS = 6_000L
private const val SETTLE_MS = 500L
private val CARD_WINDOW = 430.dp
private val CARD_HEIGHT = 84.dp
private val CARD_GAP = 10.dp
private val CARD_MARGIN = 20.dp

/** What came in from one chat while nobody was looking. */
internal data class Notice(val chat: String, val count: Int, val missedCall: Boolean) {
    val text: String
        get() = when {
            missedCall -> "Missed call"
            count == 1 -> "New message"
            else -> "$count new messages"
        }
}

/** Collects what comes in after [known], until someone looks at Nemo again. */
internal class Notices(known: List<DisplayRow>) {
    private var seen = pendingNotifies(known, emptyMap()).second
    private var missed = missedCalls(known, null)

    /** One for each chat, the latest last. */
    var waiting by mutableStateOf(emptyList<Notice>())
        private set

    /** The ones that are still on the screen. */
    var cards by mutableStateOf(emptyList<Notice>())
        private set

    /** Gives back whether there is something new to tell. */
    fun messages(rows: List<DisplayRow>, inFront: Boolean): Boolean {
        val (fresh, next) = pendingNotifies(rows, seen)
        seen = next
        if (!inFront) fresh.forEach { add(it.convId, missedCall = false) }
        return !inFront && fresh.isNotEmpty()
    }

    /** [current] is the call that is on or rings: it is not missed yet. */
    fun calls(rows: List<DisplayRow>, current: String?, inFront: Boolean) {
        val now = missedCalls(rows, current)
        if (!inFront) (now - missed).forEach { (chat, _) -> add(chat, missedCall = true) }
        missed = now
    }

    private fun missedCalls(rows: List<DisplayRow>, current: String?): Set<Pair<String, String>> =
        foldCalls(rows, current).filter { it.kind == "call_missed" && !it.hidden }.map { it.convId to it.emoji }.toSet()

    private fun add(chat: String, missedCall: Boolean) {
        val before = waiting.find { it.chat == chat }
        val notice = Notice(chat, (before?.count ?: 0) + 1, missedCall)
        waiting = waiting.filter { it.chat != chat } + notice
        cards = (cards.filter { it.chat != chat } + notice).takeLast(CARDS)
    }

    fun putCardsAway() {
        cards = emptyList()
    }

    fun clear() {
        waiting = emptyList()
        putCardsAway()
    }
}

/**
 * Calls and new messages for someone who is not looking at Nemo, in a corner of the screen.
 * They are not part of the app's window: nothing in there is drawn while it is closed.
 */
@Composable
internal fun Alerts(app: AppWindow, mode: NemoThemeMode) {
    val stores by VaultStores.open.collectAsState()
    for (store in stores) {
        key(store) {
            val started by store.started.collectAsState()
            if (started) AccountAlerts(store, app, mode)
        }
    }
    LaunchedEffect(app.waiting) {
        runCatching { Taskbar.getTaskbar().setIconBadge(app.waiting.takeIf { it > 0 }?.toString()) }
    }
}

@Composable
private fun AccountAlerts(store: NemoVaultStore, app: AppWindow, mode: NemoThemeMode) {
    val notices = remember { Notices(store.messagesFlow.value) }
    LaunchedEffect(app.inFront) {
        store.appForeground.value = app.inFront
        if (app.inFront) notices.clear()
    }
    LaunchedEffect(Unit) {
        store.messagesFlow.collect {
            // In a call the other side would hear it too.
            if (notices.messages(it, app.inFront) && store.call.value == null) MessageSound.play()
        }
    }
    LaunchedEffect(Unit) {
        store.messagesFlow.combine(store.call) { rows, call -> rows to call?.callId }.collectLatest { (rows, current) ->
            // A new call is stored a moment before it rings.
            delay(SETTLE_MS)
            notices.calls(rows, current, app.inFront)
        }
    }
    LaunchedEffect(notices.cards) {
        delay(CARD_MS)
        notices.putCardsAway()
    }
    DisposableEffect(notices.waiting) {
        app.waitingIn[store] = notices.waiting.sumOf { it.count }
        onDispose { app.waitingIn.remove(store) }
    }

    val current = currentCall(store, atHome = true, onError = { store.problem.value = it })
    // Without a window there is nowhere else to hang up.
    val call = current?.takeIf { !app.inFront && (it.phase == "ringing" || !app.open) }
    if (call?.phase == "ringing") {
        DisposableEffect(Unit) {
            bounce(true)
            onDispose { bounce(false) }
        }
    }
    if (call == null && notices.cards.isEmpty()) return

    val count = notices.cards.size + if (call == null) 0 else 1
    val height = CARD_HEIGHT * count + CARD_GAP * (count - 1) + CARD_MARGIN * 2
    val state = rememberWindowState(position = WindowPosition(Alignment.TopEnd), size = DpSize(CARD_WINDOW, height))
    LaunchedEffect(height) { state.size = DpSize(CARD_WINDOW, height) }
    Window(
        onCloseRequest = {},
        state = state,
        title = "Nemo",
        undecorated = true,
        transparent = true,
        resizable = false,
        // Whoever is typing somewhere else goes on typing there.
        focusable = false,
        alwaysOnTop = true,
    ) {
        val contacts by store.contactsFlow.collectAsState()
        val groups by store.groupsFlow.collectAsState()
        NemoTheme(mode, onModeChange = {}) {
            Column(Modifier.fillMaxWidth().padding(CARD_MARGIN), Arrangement.spacedBy(CARD_GAP)) {
                if (call != null) {
                    val answer = {
                        app.show()
                        call.onAnswer()
                    }
                    CallCard(call.copy(onAnswer = answer), onOpen = app::show)
                }
                for (notice in notices.cards.reversed()) {
                    val open = {
                        store.wantedChat.value = notice.chat
                        app.show()
                    }
                    NoticeCard(chatName(notice.chat, contacts, groups), notice.chat in groups, notice.text, open)
                }
            }
        }
    }
}

/** In the Dock or the taskbar. Not every system can. */
private fun bounce(on: Boolean) {
    runCatching { Taskbar.getTaskbar().requestUserAttention(on, true) }
}
