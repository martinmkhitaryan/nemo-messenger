package org.nemo

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp

/** A group invite or an answer to one. Only the person who received it can act on it, once. */
@Composable
internal fun GroupCard(title: String, action: String, ink: Color, mine: Boolean, state: CardState, onAction: () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(title, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.SemiBold, color = ink)
        when {
            mine -> Unit
            state.status != null -> Text(state.status, style = MaterialTheme.typography.bodyMedium, color = ink)
            else -> Button(onClick = onAction, enabled = !state.busy) { Text(action) }
        }
    }
}
