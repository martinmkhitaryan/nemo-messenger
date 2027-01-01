package org.nemo

import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp

/** The last step before the chats: which server keeps this account's messages. */
@Composable
internal fun ConnectPage(homeUrl: String, busy: Boolean, onConnect: (String) -> Unit, onSkip: () -> Unit) {
    var address by remember(homeUrl) { mutableStateOf(homeUrl) }
    val ready = !busy && address.isNotBlank()
    val connect = { if (ready) onConnect(address.trim()) }
    OnboardScaffold(
        headline = "Connect to a server",
        footer = { TextButton(onClick = onSkip) { Text("Not now") } },
    ) {
        NemoKeys(FieldUse.Link, LocalNemoPalette.current.onboardGradient.last()) {
            OutlinedTextField(
                value = address,
                onValueChange = { address = it },
                placeholder = { Text("https://") },
                singleLine = true,
                shape = RoundedCornerShape(12.dp),
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go),
                keyboardActions = KeyboardActions(onGo = { connect() }),
                modifier = Modifier.fillMaxWidth().testTag("server-address").semantics { contentDescription = "Server address" },
            )
        }
        Spacer(Modifier.height(14.dp))
        Button(
            onClick = connect,
            enabled = ready,
            modifier = Modifier.fillMaxWidth().height(52.dp),
            shape = RoundedCornerShape(14.dp),
        ) {
            if (busy) CircularProgressIndicator(Modifier.size(22.dp)) else Text("Connect")
        }
    }
}
