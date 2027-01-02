package org.nemo

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.VolumeUp
import androidx.compose.material.icons.filled.Headphones
import androidx.compose.material.icons.filled.Mic
import androidx.compose.material.icons.filled.PhoneAndroid
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/** What the call is heard on, and what it is spoken into. */
@Composable
internal fun SoundSheet(sound: CallSound, onClose: () -> Unit) {
    ChatSheet(onClose) {
        Column(
            Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 12.dp, vertical = 14.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            SideOfSound("Sound", sound.output, Icons.AutoMirrored.Filled.VolumeUp)
            SideOfSound("Microphone", sound.microphone, Icons.Filled.Mic)
        }
    }
}

@Composable
private fun SideOfSound(title: String, side: SoundSide, onComputer: ImageVector) {
    val devices by side.devices.collectAsState()
    val used by side.used.collectAsState(side.usedNow)
    Column(Modifier.selectableGroup(), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(
            title,
            Modifier.padding(start = 12.dp, top = 4.dp, bottom = 2.dp).semantics { heading() },
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.SemiBold,
        )
        // The same number in every line, so that a headset is in the same place on both sides.
        devices.chunked(IN_A_LINE).forEach { line ->
            Row(Modifier.fillMaxWidth()) {
                line.forEach { DeviceButton(it, it.icon(onComputer), it == used, Modifier.weight(1f)) { side.pick(it) } }
                repeat(IN_A_LINE - line.size) { Spacer(Modifier.weight(1f)) }
            }
        }
    }
}

private const val IN_A_LINE = 3
private const val MOVE_MILLIS = 180

/** Like the buttons of the call itself: the one that is used stands out. */
@Composable
private fun DeviceButton(device: SoundDevice, icon: ImageVector, used: Boolean, modifier: Modifier, onUse: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val circle by animateColorAsState(if (used) scheme.primary else scheme.onSurface.copy(alpha = 0.1f), tween(MOVE_MILLIS))
    val inside by animateColorAsState(if (used) scheme.onPrimary else scheme.onSurface, tween(MOVE_MILLIS))
    val name by animateColorAsState(if (used) scheme.onSurface else scheme.onSurfaceVariant, tween(MOVE_MILLIS))
    Column(
        modifier
            .clip(RoundedCornerShape(16.dp))
            .selectable(used, role = Role.RadioButton, onClick = onUse)
            .padding(horizontal = 4.dp, vertical = 8.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Box(
            Modifier.size(60.dp).background(circle, CircleShape),
            contentAlignment = Alignment.Center,
        ) {
            Icon(icon, contentDescription = null, Modifier.size(27.dp), tint = inside)
        }
        // As bold as the others: a name that gets wider could need another line, and the sheet would jump.
        Text(
            device.name,
            color = name,
            style = MaterialTheme.typography.bodyMedium,
            fontWeight = FontWeight.SemiBold,
            textAlign = TextAlign.Center,
            maxLines = 3,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

internal fun SoundDevice.icon(onComputer: ImageVector): ImageVector = when (place) {
    SoundPlace.Ear -> Icons.Filled.PhoneAndroid
    SoundPlace.Loud -> Icons.AutoMirrored.Filled.VolumeUp
    SoundPlace.Headset -> Icons.Filled.Headphones
    SoundPlace.Computer -> onComputer
}
