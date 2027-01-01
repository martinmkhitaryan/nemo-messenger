package org.nemo

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.nemo.CallView
import java.util.Locale
import kotlin.time.TimeMark

/** Red in every theme, with a white icon on it. */
internal val HANG_UP = Color(0xFFE5484D)

/** One call as the screen shows it, and what can be done with it. [since] is when both sides got through. */
internal data class CallScreen(
    /** Empty while the call is still being set up. */
    val id: String,
    val name: String,
    val phase: String,
    val since: TimeMark?,
    val answering: Boolean,
    val busy: Boolean,
    val sound: CallSound,
    val onAnswer: () -> Unit,
    val onHangUp: () -> Unit,
    /** A phone is held to the ear, or its loudspeaker is on. */
    val hasEarpiece: Boolean = isPhone(),
    val video: CallVideo = CallVideo(),
    /** Both sides can show pictures. */
    val hasVideo: Boolean = false,
) {
    /** Both sides got through. */
    val isOn: Boolean get() = phase == "live"
}

/** The call there is right now, once the chats are open. */
@Composable
internal fun currentCall(store: NemoVaultStore?, atHome: Boolean, onError: (String) -> Unit): CallScreen? {
    if (store == null || !atHome) return null
    val view by store.call.collectAsState()
    val dial by store.dial.collectAsState()
    val contacts by store.contactsFlow.collectAsState()
    view?.let { return rememberCallScreen(store, it, onError = onError) }
    return dial?.let {
        val name = contacts.nameOf(it.peerId)
        CallScreen("", name, "calling", since = null, answering = false, busy = false, store.sound, onAnswer = {}, store::cancelDial)
    }
}

/** Calls look the same in the app and from a notification. Keep this in place for as long as the call lasts. */
@Composable
internal fun rememberCallScreen(store: NemoVaultStore, call: CallView, autoAnswer: Boolean = false, onError: (String) -> Unit): CallScreen =
    key(call.callId, call.peerId) {
        val scope = rememberCoroutineScope()
        val contacts by store.contactsFlow.collectAsState()
        val name = contacts.nameOf(call.peerId)
        // The same in the app and in a notification: both can be on the screen.
        val answering by store.answering.collectAsState()
        fun respond(answer: Boolean) {
            if (!store.answering.compareAndSet(null, answer)) return
            scope.launch {
                try {
                    store.respondToCall(call, answer)
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    onError(friendlyErrorMessage(e))
                } finally {
                    store.answering.value = null
                }
            }
        }
        if (call.video) CameraFeed(store)
        val requestMic = rememberEnsureMic { respond(true) }
        LaunchedEffect(autoAnswer) {
            if (autoAnswer && call.canAnswer()) requestMic()
        }
        CallScreen(
            call.callId,
            name,
            call.phase,
            store.callSince,
            answering = answering == true,
            busy = answering != null,
            store.sound,
            onAnswer = requestMic,
            onHangUp = { respond(false) },
            video = store.video,
            hasVideo = call.video,
        )
    }

/** What the call is doing, in a word or as the time it has been on. */
@Composable
internal fun callStatus(call: CallScreen): String = when {
    call.answering -> "Connecting…"
    call.phase == "ringing" -> "Incoming call"
    call.phase == "calling" -> "Calling…"
    else -> callTime(call.since)
}

/** Counts up while it is on screen. */
@Composable
private fun callTime(since: TimeMark?): String {
    var seconds by remember(since) { mutableLongStateOf(since?.elapsedNow()?.inWholeSeconds ?: 0L) }
    LaunchedEffect(since) {
        while (since != null) {
            val passed = since.elapsedNow().inWholeMilliseconds
            seconds = passed / 1000L
            delay(1000L - passed % 1000L)
        }
    }
    return callClock(seconds)
}

/** 02:14, and 1:02:14 from an hour on. */
internal fun callClock(seconds: Long): String {
    val rest = "%02d:%02d".format(Locale.ROOT, seconds / 60 % 60, seconds % 60)
    return if (seconds < 3_600) rest else "${seconds / 3_600}:$rest"
}
