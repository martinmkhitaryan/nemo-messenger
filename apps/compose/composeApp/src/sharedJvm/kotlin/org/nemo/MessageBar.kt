package org.nemo

import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp

/** The list or a panel beside the open chat. */
internal val SIDE_PANE = 340.dp

/** From this width on, the list and the chat are side by side. */
internal val TWO_PANES = 720.dp

/** Room for the list, a chat and its settings side by side. */
internal val THREE_PANES = 1060.dp

/** Shows [text] at once, in place of the message that is up. */
internal suspend fun SnackbarHostState.showNow(text: String) {
    currentSnackbarData?.dismiss()
    showSnackbar(text)
}

/** Says what just happened, in the middle of the open chat and just above the message field. */
@Composable
internal fun MessageBar(host: SnackbarHostState, atHome: Boolean, detailsOpen: Boolean) {
    BoxWithConstraints(Modifier.fillMaxSize().navigationBarsPadding()) {
        val start = if (atHome && maxWidth >= TWO_PANES) SIDE_PANE else 0.dp
        val end = if (atHome && detailsOpen && maxWidth >= THREE_PANES) SIDE_PANE else 0.dp
        SnackbarHost(
            host,
            Modifier.align(Alignment.BottomCenter).padding(start = start + 16.dp, end = end + 16.dp, bottom = 76.dp),
        ) { message ->
            Surface(
                shape = RoundedCornerShape(14.dp),
                color = Color(0xFF3A3A3A),
                contentColor = Color.White,
                shadowElevation = 6.dp,
            ) {
                Text(
                    message.visuals.message,
                    Modifier.padding(horizontal = 16.dp, vertical = 10.dp),
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
        }
    }
}
