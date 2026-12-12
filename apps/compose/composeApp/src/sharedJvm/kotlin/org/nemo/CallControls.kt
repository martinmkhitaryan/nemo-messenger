package org.nemo

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import uniffi.nemo.CallView

/** The same controls are available above every chat and from a notification. */
@Composable
internal fun CallControls(store: NemoVaultStore, call: CallView, autoAnswer: Boolean = false, onError: (String) -> Unit) {
    key(call.callId, call.peerId) {
        val scope = rememberCoroutineScope()
        val contacts by store.contactsFlow.collectAsState()
        val name = contacts[call.peerId]?.takeIf { it.isNotBlank() } ?: shortId(call.peerId)
        var busy by remember { mutableStateOf(false) }
        fun respond(answer: Boolean) {
            if (busy) return
            busy = true
            scope.launch {
                try {
                    store.respondToCall(call, answer)
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    onError(friendlyErrorMessage(e))
                } finally {
                    busy = false
                }
            }
        }
        val requestMic = rememberEnsureMic { respond(true) }
        LaunchedEffect(autoAnswer) {
            if (autoAnswer && call.canAnswer()) requestMic()
        }
        Surface(color = MaterialTheme.colorScheme.secondaryContainer) {
            Row(
                Modifier.fillMaxWidth().statusBarsPadding().padding(horizontal = 12.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f)) {
                    Text(name, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    val status = when (call.phase) {
                        "ringing" -> "Incoming call"
                        "calling" -> "Calling…"
                        else -> "In call"
                    }
                    Text(status, style = MaterialTheme.typography.labelSmall)
                }
                TextButton(onClick = { respond(false) }, enabled = !busy) {
                    val label = when (call.phase) {
                        "ringing" -> "Decline"
                        "calling" -> "Cancel"
                        else -> "Hang up"
                    }
                    Text(label, color = MaterialTheme.colorScheme.error)
                }
                if (call.phase == "ringing") {
                    Button(onClick = requestMic, enabled = !busy) { Text("Answer") }
                }
            }
        }
    }
}
