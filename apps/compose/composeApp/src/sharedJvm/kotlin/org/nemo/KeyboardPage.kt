package org.nemo

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Check
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt

@Composable
internal fun KeyboardPage(keyboard: NemoKeyboard) {
    val prefs = keyboard.prefs
    SettingsCard(padding = 0.dp) {
        SwitchLine("Use in chats", prefs.inChats) { keyboard.change(prefs.copy(inChats = it)) }
    }
    SettingsCard(padding = 14.dp) {
        Row(Modifier.selectableGroup(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            for (style in KeyStyle.entries) {
                StyleTile(style, style == prefs.style, Modifier.weight(1f)) { keyboard.change(prefs.copy(style = style)) }
            }
        }
    }
    SettingsCard(padding = 0.dp) {
        Row(Modifier.padding(start = 18.dp, end = 18.dp, top = 14.dp)) {
            Text("Size", Modifier.weight(1f), fontWeight = FontWeight.Medium)
            Text("${(prefs.size * 100).roundToInt()}%", color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Slider(
            value = prefs.size,
            onValueChange = { keyboard.change(prefs.copy(size = (it * 100).roundToInt() / 100f), keep = false) },
            onValueChangeFinished = { keyboard.change(keyboard.prefs) },
            valueRange = KeyboardPrefs.SIZES,
            modifier = Modifier.padding(horizontal = 18.dp).semantics { contentDescription = "Size" },
        )
        // Below the slider: a growing picture above it would move it away from the finger.
        // A keyboard of its own: the real one may still have the keys of the passphrase.
        KeyboardPanel(remember(prefs) { NemoKeyboard(prefs) }, most = 400.dp, live = false)
    }
    SettingsCard(padding = 0.dp) {
        for (language in KeyLanguage.entries) {
            val chosen = language in prefs.languages
            Line(
                language.label,
                Modifier.toggleable(chosen, role = Role.Checkbox) { keyboard.change(prefs.toggled(language)) },
            ) { RoundTick(chosen) }
        }
    }
    SettingsCard(padding = 0.dp) {
        SwitchLine("Number row", prefs.numberRow) { keyboard.change(prefs.copy(numberRow = it)) }
    }
    SettingsCard(padding = 18.dp) {
        Text("Vibration", Modifier.padding(bottom = 10.dp), fontWeight = FontWeight.Medium)
        SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
            KeyVibration.entries.forEachIndexed { i, level ->
                SegmentedButton(
                    selected = level == prefs.vibration,
                    onClick = {
                        keyboard.change(prefs.copy(vibration = level))
                        vibrateKey(level)
                    },
                    shape = SegmentedButtonDefaults.itemShape(i, KeyVibration.entries.size),
                    icon = {},
                ) { Text(level.label, maxLines = 1) }
            }
        }
    }
}

@Composable
private fun Line(name: String, modifier: Modifier, end: @Composable () -> Unit) = Row(
    modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 18.dp),
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(16.dp),
) {
    Text(name, Modifier.weight(1f), fontWeight = FontWeight.Medium)
    end()
}

@Composable
private fun SwitchLine(name: String, on: Boolean, onChange: (Boolean) -> Unit) {
    Line(name, Modifier.toggleable(on, role = Role.Switch, onValueChange = onChange)) { Switch(on, onCheckedChange = null) }
}

@Composable
private fun RoundTick(on: Boolean) {
    val colors = MaterialTheme.colorScheme
    val circle = Modifier.size(24.dp).clip(CircleShape)
    Box(if (on) circle.background(colors.primary) else circle.border(2.dp, colors.outline, CircleShape), Alignment.Center) {
        if (on) Icon(Icons.Filled.Check, contentDescription = null, Modifier.size(16.dp), tint = colors.onPrimary)
    }
}

/** A small picture of a keyboard in this style. */
@Composable
private fun StyleTile(style: KeyStyle, chosen: Boolean, modifier: Modifier, onClick: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    val frame = RoundedCornerShape(14.dp)
    val floating = style == KeyStyle.Floating
    val tiles = style != KeyStyle.Flat
    Column(
        modifier.clip(frame).selectable(chosen, role = Role.RadioButton, onClick = onClick),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Box(
            Modifier.fillMaxWidth().height(70.dp).clip(frame).background(colors.surfaceContainerLowest)
                .border(if (chosen) 2.dp else 1.dp, if (chosen) colors.primary else colors.outline, frame),
            Alignment.BottomCenter,
        ) {
            Surface(
                (if (floating) Modifier.padding(6.dp) else Modifier).fillMaxWidth(),
                if (floating) RoundedCornerShape(10.dp) else RoundedCornerShape(0.dp),
                colors.surfaceContainer,
            ) {
                Column(
                    Modifier.padding(6.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    val key = if (style == KeyStyle.Tiles) RoundedCornerShape(3.dp) else CircleShape
                    for (keys in listOf(7, 6)) {
                        Row(horizontalArrangement = Arrangement.spacedBy(if (tiles) 2.5.dp else 5.5.dp)) {
                            repeat(keys) {
                                Box(
                                    (if (tiles) Modifier.size(9.dp, 11.dp) else Modifier.size(6.dp))
                                        .clip(key).background(if (tiles) colors.outline else colors.onSurfaceVariant),
                                )
                            }
                        }
                    }
                    Box(Modifier.size(38.dp, 9.dp).clip(if (floating) CircleShape else RoundedCornerShape(3.dp)).background(colors.outline))
                }
            }
        }
        Text(
            style.label,
            Modifier.padding(vertical = 8.dp),
            style = MaterialTheme.typography.bodyMedium,
            fontWeight = if (chosen) FontWeight.SemiBold else FontWeight.Normal,
        )
    }
}
