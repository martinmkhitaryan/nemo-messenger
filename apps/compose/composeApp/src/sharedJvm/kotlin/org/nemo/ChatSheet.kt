package org.nemo

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties

/** Slides up from the bottom of a phone; a small card in the middle of a wide window. */
@Composable
internal fun ChatSheet(onClose: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    Dialog(onDismissRequest = onClose, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        var open by remember { mutableStateOf(false) }
        LaunchedEffect(Unit) { open = true }
        val shown by animateFloatAsState(if (open) 1f else 0f, tween(160), label = "sheet")
        BoxWithConstraints(Modifier.fillMaxSize()) {
            val wide = maxWidth >= TWO_PANES
            val most = maxHeight * 0.7f
            Box(
                Modifier
                    .fillMaxSize()
                    .clickable(interactionSource = null, indication = null, onClickLabel = "Close", role = Role.Button, onClick = onClose),
            )
            Surface(
                modifier = Modifier
                    .align(if (wide) Alignment.Center else Alignment.BottomCenter)
                    .navigationBarsPadding()
                    .padding(8.dp)
                    .widthIn(max = if (wide) 340.dp else 480.dp)
                    .fillMaxWidth()
                    .heightIn(max = most)
                    .graphicsLayer {
                        alpha = shown
                        translationY = (1f - shown) * 32.dp.toPx()
                    },
                shape = RoundedCornerShape(24.dp),
                color = MaterialTheme.colorScheme.surface,
                shadowElevation = 12.dp,
            ) {
                Column(content = content)
            }
        }
    }
}

@Composable
internal fun DeleteSheet(onEveryone: () -> Unit, onMe: () -> Unit, onClose: () -> Unit) {
    ChatSheet(onClose) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            SheetButton("Delete for everyone", MaterialTheme.colorScheme.error, onEveryone)
            SheetButton("Delete for me", MaterialTheme.colorScheme.onSurface, onMe)
            TextButton(onClick = onClose, modifier = Modifier.fillMaxWidth().heightIn(min = 50.dp)) {
                Text("Cancel", color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}

@Composable
private fun SheetButton(text: String, ink: Color, onClick: () -> Unit) {
    Button(
        onClick = onClick,
        modifier = Modifier.fillMaxWidth().heightIn(min = 50.dp),
        shape = RoundedCornerShape(14.dp),
        colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.surfaceVariant, contentColor = ink),
    ) { Text(text, fontWeight = FontWeight.SemiBold) }
}

/** One line of a [PeopleSheet]: who, and the emoji they left, if any. */
internal data class SheetPerson(val name: String, val emoji: String = "")

/** Everyone who reacted, in the order of the reactions under the message. */
internal fun reactionPeople(pills: List<ReactionPill>): List<SheetPerson> =
    pills.flatMap { pill -> pill.authors.map { SheetPerson(it.displayName, pill.emoji) } }

@Composable
internal fun PeopleSheet(title: String, people: List<SheetPerson>, onClose: () -> Unit) {
    ChatSheet(onClose) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 18.dp, vertical = 16.dp)) {
            Text(
                title,
                Modifier.padding(start = 4.dp, bottom = 6.dp).semantics { heading() },
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold,
            )
            if (people.isEmpty()) {
                Text("No one yet", Modifier.padding(start = 4.dp, bottom = 8.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            people.forEach { person ->
                PersonRow(person.name, Modifier) {
                    if (person.emoji.isNotEmpty()) Text(person.emoji, fontSize = 20.sp)
                }
            }
        }
    }
}
