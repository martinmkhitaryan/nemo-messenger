package org.nemo

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.VolumeUp
import androidx.compose.material.icons.filled.Check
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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/** What the call is heard on, and what it is spoken into. */
@Composable
internal fun SoundSheet(sound: CallSound, onClose: () -> Unit) {
    ChatSheet(onClose) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(12.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            SideOfSound("Speaker", sound.output, Icons.AutoMirrored.Filled.VolumeUp)
            SideOfSound("Microphone", sound.microphone, Icons.Filled.Mic)
        }
    }
}

@Composable
private fun SideOfSound(title: String, side: SoundSide, onComputer: ImageVector) {
    val devices by side.devices.collectAsState()
    val used by side.used.collectAsState(side.usedNow)
    Column(Modifier.selectableGroup(), verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(
            title,
            Modifier.padding(start = 12.dp, top = 4.dp, bottom = 4.dp).semantics { heading() },
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.SemiBold,
        )
        devices.forEach { device -> DeviceRow(device, device.icon(onComputer), device == used) { side.wanted.value = device.id } }
    }
}

@Composable
private fun DeviceRow(device: SoundDevice, icon: ImageVector, used: Boolean, onUse: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    Row(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .selectable(used, role = Role.RadioButton, onClick = onUse)
            .heightIn(min = 50.dp)
            .padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Icon(icon, contentDescription = null, tint = if (used) scheme.primary else scheme.onSurfaceVariant)
        Text(
            device.name,
            Modifier.weight(1f),
            fontWeight = if (used) FontWeight.SemiBold else FontWeight.Medium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        if (used) Icon(Icons.Filled.Check, contentDescription = null, tint = scheme.primary)
    }
}

internal fun SoundDevice.icon(onComputer: ImageVector): ImageVector = when (place) {
    SoundPlace.Ear -> Icons.Filled.PhoneAndroid
    SoundPlace.Loud -> Icons.AutoMirrored.Filled.VolumeUp
    SoundPlace.Headset -> Icons.Filled.Headphones
    SoundPlace.Computer -> onComputer
}
