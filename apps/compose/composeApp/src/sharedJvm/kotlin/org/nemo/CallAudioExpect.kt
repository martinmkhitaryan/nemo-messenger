package org.nemo

import androidx.compose.runtime.Composable
import uniffi.nemo.CallView
import uniffi.nemo.NemoClient

/** Driven by actual engine transitions, not by replays of saved call history. */
internal expect fun onCallChanged(client: NemoClient, previous: CallView?, next: CallView?)

/** Shows an incoming call to someone who is not looking at the app. Android has its own notification for that. */
@Composable
internal expect fun CallAlert(call: CallScreen?)

internal fun CallView.remainingMillis(now: Long = System.currentTimeMillis()): Long = (expiresAt.toLong() * 1000L - now).coerceAtLeast(0L)

internal fun CallView.canAnswer(now: Long = System.currentTimeMillis()): Boolean = phase == "ringing" && remainingMillis(now) > 0

internal suspend fun NemoVaultStore.respondToCall(expected: CallView, answer: Boolean) {
    val c = client
    changeCall(c) {
        val current = call.value
        check(current?.callId == expected.callId && current.peerId == expected.peerId) { "Call has ended" }
        when {
            answer && expected.canAnswer() && current.canAnswer() -> c.answerCall(expected.callId)
            !answer && expected.canAnswer() && current.canAnswer() -> c.rejectCall(expected.callId)
            !answer && expected.phase != "ringing" && current.phase != "ringing" -> c.endCallById(expected.callId)
            else -> error("Call is no longer available")
        }
    }
}
