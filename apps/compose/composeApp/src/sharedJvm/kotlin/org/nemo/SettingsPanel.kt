package org.nemo

import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.CloudOff
import androidx.compose.material.icons.outlined.Contrast
import androidx.compose.material.icons.outlined.Dns
import androidx.compose.material.icons.outlined.Keyboard
import androidx.compose.material.icons.outlined.Notifications
import androidx.compose.material.icons.outlined.Shield
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import uniffi.nemo.NemoClient

private const val SHARE_RENEW_MS = 20 * 60 * 1000L

private enum class SettingsPage { Card, Privacy, Appearance, Notifications, Server, Fingerprint, Keyboard }

private class PrivacyLevel(val id: String, val name: String, val cost: String)

private val PRIVACY_LEVELS = listOf(
    PrivacyLevel("normal", "Normal", "Instant"),
    PrivacyLevel("private", "Private", "Short delay"),
    PrivacyLevel("high", "High", "Needs Tor, no calls"),
    PrivacyLevel("maximum", "Maximum", "Needs Tor, no calls"),
)

/** The engine refuses calls in these modes: their audio does not go through Tor. */
internal fun callsAllowed(privacyMode: String): Boolean = privacyMode != "high" && privacyMode != "maximum"

/** What the Settings panel shows. [shareUri] is empty until a link was made. */
internal data class SettingsState(
    val registered: Boolean,
    val homeUrl: String,
    val shareUri: String,
    val shareFailed: Boolean,
    val fingerprint: String,
    val privacyMode: String,
    val readReceipts: Boolean,
    val notifyMode: NemoNotifyMode,
    val notificationsAllowed: Boolean,
    val busy: Boolean,
)

internal class SettingsActions(
    val onBack: () -> Unit,
    val onConnect: (String) -> Unit,
    val onFirstConnect: () -> Unit,
    val onCopyLink: () -> Unit,
    val onRetryLink: () -> Unit,
    val onPrivacyMode: (String) -> Unit,
    val onReadReceipts: (Boolean) -> Unit,
    val onNotifyMode: (NemoNotifyMode) -> Unit,
    val onOpenSystemSettings: () -> Unit,
)

internal class ShareLink {
    var uri by mutableStateOf("")
    var failed by mutableStateOf(false)
    var attempt by mutableStateOf(0)
}

/**
 * The link behind the code on screen. It works once and for 30 minutes, so while
 * [shown] it is renewed: in time, and when someone new has written ([known]).
 */
@Composable
internal fun rememberShareLink(client: NemoClient?, shown: Boolean, homeUrl: String, known: Int): ShareLink {
    val link = remember(client) { ShareLink() }
    LaunchedEffect(link, shown, homeUrl, known, link.attempt) {
        if (!shown) {
            link.uri = ""
            return@LaunchedEffect
        }
        link.failed = false
        while (true) {
            try {
                link.uri = withContext(Dispatchers.IO) { client?.mintShareUri().orEmpty() }
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                link.uri = ""
                link.failed = true
                break
            }
            delay(SHARE_RENEW_MS)
        }
    }
    return link
}

/**
 * Settings, card first: the contact QR code on top, everything else behind a
 * tile. [beside] is the narrow panel next to the open chat; otherwise the panel
 * fills a phone.
 */
@Composable
internal fun SettingsPanel(state: SettingsState, actions: SettingsActions, beside: Boolean, modifier: Modifier = Modifier) {
    var page by remember { mutableStateOf(SettingsPage.Card) }
    // A new server means a new card, so show it.
    LaunchedEffect(state.registered, state.homeUrl) { page = SettingsPage.Card }
    NemoBackHandler(enabled = page != SettingsPage.Card) { page = SettingsPage.Card }

    Surface(modifier, color = LocalNemoPalette.current.list, contentColor = MaterialTheme.colorScheme.onSurface) {
        Crossfade(page, animationSpec = tween(180), label = "settings-page") { shown ->
            val toCard = { page = SettingsPage.Card }
            when (shown) {
                SettingsPage.Card -> CardPage(state, actions, beside) { page = it }

                SettingsPage.Privacy -> SubPage("Privacy", toCard) { PrivacyPage(state, actions) }

                SettingsPage.Appearance -> SubPage("Appearance", toCard) { AppearancePage() }

                SettingsPage.Notifications -> SubPage("Notifications", toCard) { NotificationsPage(state, actions) }

                SettingsPage.Server -> SubPage("Home server", toCard) { ServerPage(state, actions) }

                SettingsPage.Fingerprint -> SubPage("Fingerprint", toCard) { FingerprintCard(state.fingerprint) }

                SettingsPage.Keyboard -> SubPage("Keyboard", toCard) { LocalNemoKeyboard.current?.let { KeyboardPage(it) } }
            }
        }
    }
}

@Composable
private fun CardPage(state: SettingsState, actions: SettingsActions, beside: Boolean, onPage: (SettingsPage) -> Unit) {
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).navigationBarsPadding()) {
        TopCard("Settings", actions.onBack) {
            if (state.registered) {
                ShareCard(state, actions, beside) { onPage(SettingsPage.Fingerprint) }
            } else {
                Icon(Icons.Filled.CloudOff, contentDescription = null, tint = Color.White, modifier = Modifier.size(56.dp))
                CardButton("Connect to a server", enabled = !state.busy, onClick = actions.onFirstConnect)
            }
        }
        Tiles(state, beside, onPage)
    }
}

/** The colored top of a panel. */
@Composable
internal fun TopCard(title: String, onBack: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(bottomStart = 30.dp, bottomEnd = 30.dp))
            .background(LocalNemoPalette.current.card)
            .statusBarsPadding()
            .padding(start = 20.dp, end = 20.dp, top = 10.dp, bottom = 22.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        PanelTitle(title, onBack, Color.White)
        content()
    }
}

/** The contact QR code on its card. [uri] is empty until a link was made. */
@Composable
internal fun ShareQr(uri: String, failed: Boolean, beside: Boolean, onRetry: () -> Unit) {
    var large by remember { mutableStateOf(false) }
    val white = Modifier.widthIn(max = if (beside) 200.dp else 312.dp).fillMaxWidth().aspectRatio(1f)
        .clip(RoundedCornerShape(22.dp)).background(Color.White)
    when {
        uri.isNotEmpty() -> ContactQr(
            uri,
            white.clickable(onClickLabel = "Show the QR code large", role = Role.Button) { large = true }.testTag("contact-qr"),
        )

        failed -> Column(
            white.padding(20.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.Center,
        ) {
            Text("Couldn't reach the home server.", color = Color.Black, textAlign = TextAlign.Center)
            TextButton(onClick = onRetry) { Text("Try again", color = LocalNemoPalette.current.cardInk) }
        }

        else -> Box(white, contentAlignment = Alignment.Center) {
            CircularProgressIndicator(color = LocalNemoPalette.current.card)
        }
    }
    if (large && uri.isNotEmpty()) LargeQr(uri, beside) { large = false }
}

@Composable
private fun ShareCard(state: SettingsState, actions: SettingsActions, beside: Boolean, onFingerprint: () -> Unit) {
    ShareQr(state.shareUri, state.shareFailed, beside, actions.onRetryLink)
    CardButtons {
        CopyLinkButton(!state.busy, actions.onCopyLink)
        OutlinedButton(
            onClick = onFingerprint,
            modifier = Modifier.heightIn(min = 46.dp),
            shape = CircleShape,
            colors = ButtonDefaults.outlinedButtonColors(contentColor = Color.White),
            border = BorderStroke(1.dp, Color.White.copy(alpha = 0.7f)),
        ) { Text("Fingerprint", fontWeight = FontWeight.SemiBold) }
    }
}

/** Beside each other where the words fit on one line, else below each other and equally wide. */
@Composable
internal fun CardButtons(buttons: @Composable () -> Unit) = Layout(buttons) { all, room ->
    val gap = 10.dp.roundToPx()
    val natural = all.map { it.maxIntrinsicWidth(Constraints.Infinity) }
    val row = natural.sum() + gap * (all.size - 1)
    val beside = row <= room.maxWidth
    val width = if (beside) row else natural.max().coerceAtMost(room.maxWidth)
    val placed = all.mapIndexed { i, button ->
        val own = if (beside) natural[i] else width
        button.measure(Constraints(minWidth = own, maxWidth = own))
    }
    val height = if (beside) placed.maxOf { it.height } else placed.sumOf { it.height } + gap * (all.size - 1)
    layout(width, height) {
        var at = 0
        placed.forEach { button ->
            if (beside) button.placeRelative(at, 0) else button.placeRelative(0, at)
            at += gap + if (beside) button.width else button.height
        }
    }
}

@Composable
internal fun CopyLinkButton(enabled: Boolean, onClick: () -> Unit) = CardButton("Copy one-time link", enabled, onClick = onClick)

@Composable
internal fun CardButton(text: String, enabled: Boolean, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val ink = LocalNemoPalette.current.cardInk
    Button(
        onClick = onClick,
        enabled = enabled,
        modifier = modifier.heightIn(min = 46.dp),
        shape = CircleShape,
        colors = ButtonDefaults.buttonColors(
            containerColor = Color.White,
            contentColor = ink,
            disabledContainerColor = Color.White.copy(alpha = 0.6f),
            disabledContentColor = ink.copy(alpha = 0.7f),
        ),
    ) { Text(text, fontWeight = FontWeight.SemiBold) }
}

@Composable
private fun LargeQr(uri: String, beside: Boolean, onClose: () -> Unit) {
    Dialog(onDismissRequest = onClose, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        val sheet = if (beside) Modifier.clip(RoundedCornerShape(28.dp)) else Modifier.fillMaxSize()
        Column(
            sheet
                .background(Color.White)
                // No ripple: it would turn the white around the code grey.
                .clickable(interactionSource = null, indication = null, onClickLabel = "Close", role = Role.Button, onClick = onClose)
                .padding(bottom = if (beside) 0.dp else 24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.Center,
        ) {
            ContactQr(uri, Modifier.widthIn(max = if (beside) 460.dp else 600.dp).fillMaxWidth().aspectRatio(1f))
        }
    }
}

@Composable
private fun Tiles(state: SettingsState, beside: Boolean, onPage: (SettingsPage) -> Unit) {
    val level = PRIVACY_LEVELS.find { it.id == state.privacyMode }?.name.orEmpty()
    val alerts = if (state.notificationsAllowed) state.notifyMode.label else "Turned off"
    Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Tile(Icons.Outlined.Shield, "Privacy", level, Modifier.weight(1f)) { onPage(SettingsPage.Privacy) }
            Tile(Icons.Outlined.Contrast, "Appearance", LocalThemeMode.current.label, Modifier.weight(1f)) {
                onPage(SettingsPage.Appearance)
            }
        }
        // Without a server there is no server page to open.
        if (!state.registered) {
            if (hasNotifyModes) {
                WideTile(Icons.Outlined.Notifications, "Notifications", alerts) { onPage(SettingsPage.Notifications) }
            }
        } else if (hasNotifyModes && !beside) {
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Tile(Icons.Outlined.Notifications, "Notifications", alerts, Modifier.weight(1f)) { onPage(SettingsPage.Notifications) }
                Tile(Icons.Outlined.Dns, "Home server", hostOf(state.homeUrl), Modifier.weight(1f)) { onPage(SettingsPage.Server) }
            }
        } else {
            if (hasNotifyModes) {
                WideTile(Icons.Outlined.Notifications, "Notifications", alerts) { onPage(SettingsPage.Notifications) }
            }
            WideTile(Icons.Outlined.Dns, "Home server", hostOf(state.homeUrl)) { onPage(SettingsPage.Server) }
        }
        LocalNemoKeyboard.current?.let { keyboard ->
            WideTile(Icons.Outlined.Keyboard, "Keyboard", keyboard.prefs.style.label) { onPage(SettingsPage.Keyboard) }
        }
    }
}

internal fun hostOf(url: String): String = url.substringAfter("://").trimEnd('/')

@Composable
internal fun Tile(icon: ImageVector, name: String, value: String, modifier: Modifier, onClick: () -> Unit) {
    Surface(onClick, modifier, shape = RoundedCornerShape(20.dp), color = MaterialTheme.colorScheme.surface) {
        Column(
            Modifier.heightIn(min = 98.dp).padding(horizontal = 16.dp, vertical = 14.dp),
            verticalArrangement = Arrangement.SpaceBetween,
        ) {
            Icon(icon, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
            TileText(name, value)
        }
    }
}

@Composable
internal fun WideTile(icon: ImageVector, name: String, value: String, onClick: () -> Unit) {
    Surface(onClick, Modifier.fillMaxWidth(), shape = RoundedCornerShape(20.dp), color = MaterialTheme.colorScheme.surface) {
        Row(
            Modifier.heightIn(min = 66.dp).padding(horizontal = 16.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Icon(icon, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
            TileText(name, value, Modifier.weight(1f))
            Icon(
                Icons.AutoMirrored.Filled.KeyboardArrowRight,
                contentDescription = null,
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun TileText(name: String, value: String, modifier: Modifier = Modifier) {
    Column(modifier) {
        Text(name, fontWeight = FontWeight.Medium)
        if (value.isNotEmpty()) {
            Text(
                value,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
internal fun PanelTitle(title: String, onBack: () -> Unit, color: Color) {
    Row(Modifier.fillMaxWidth().offset(x = (-8).dp), verticalAlignment = Alignment.CenterVertically) {
        IconButton(onClick = onBack) {
            Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back", tint = color)
        }
        Spacer(Modifier.width(4.dp))
        Text(
            title,
            color = color,
            fontSize = 20.sp,
            fontWeight = FontWeight.SemiBold,
            modifier = Modifier.semantics { heading() },
        )
    }
}

@Composable
internal fun SubPage(title: String, onBack: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    Column(
        Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .statusBarsPadding()
            .navigationBarsPadding()
            .padding(start = 16.dp, end = 16.dp, top = 10.dp, bottom = 24.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        PanelTitle(title, onBack, MaterialTheme.colorScheme.onSurface)
        content()
    }
}

@Composable
internal fun SettingsCard(padding: Dp = 8.dp, content: @Composable ColumnScope.() -> Unit) {
    Surface(Modifier.fillMaxWidth(), shape = RoundedCornerShape(20.dp), color = MaterialTheme.colorScheme.surface) {
        Column(Modifier.padding(padding), content = content)
    }
}

@Composable
private fun Hint(text: String) {
    Text(text, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

/** One choice of a list. [end] is a short note or swatch on the right. */
@Composable
internal fun Choice(name: String, selected: Boolean, onClick: () -> Unit, end: @Composable () -> Unit = {}) {
    val fill = if (selected) MaterialTheme.colorScheme.primaryContainer.copy(alpha = 0.55f) else Color.Transparent
    Row(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(fill)
            .selectable(selected, role = Role.RadioButton, onClick = onClick)
            .heightIn(min = 56.dp)
            .padding(horizontal = 10.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        RadioButton(selected, onClick = null)
        Text(name, Modifier.weight(1f), fontWeight = FontWeight.Medium)
        end()
    }
}

@Composable
private fun PrivacyPage(state: SettingsState, actions: SettingsActions) {
    SettingsCard {
        Column(Modifier.selectableGroup()) {
            PRIVACY_LEVELS.forEach { level ->
                Choice(level.name, state.privacyMode == level.id, { actions.onPrivacyMode(level.id) }) {
                    Hint(level.cost)
                }
            }
        }
    }
    if (state.privacyMode == "high" || state.privacyMode == "maximum") {
        Hint("Tor must be running on this device.")
    }
    SettingsCard(padding = 0.dp) {
        Row(
            Modifier
                .toggleable(state.readReceipts, role = Role.Switch, onValueChange = actions.onReadReceipts)
                .padding(horizontal = 18.dp, vertical = 14.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Text("Read receipts", Modifier.weight(1f), fontWeight = FontWeight.Medium)
            Switch(state.readReceipts, onCheckedChange = null)
        }
    }
}

@Composable
private fun AppearancePage() {
    val current = LocalThemeMode.current
    val onChange = LocalOnThemeModeChange.current
    SettingsCard {
        Column(Modifier.selectableGroup()) {
            NemoThemeMode.entries.forEach { mode ->
                Choice(mode.label, current == mode, { onChange(mode) }) {
                    Box(
                        Modifier
                            .size(36.dp)
                            .clip(CircleShape)
                            .background(MaterialTheme.colorScheme.outline)
                            .padding(1.dp)
                            .clip(CircleShape)
                            .background(swatch(mode)),
                    )
                }
            }
        }
    }
}

/** Two halves: the background, and what stands out on it. */
private fun swatch(mode: NemoThemeMode): Brush {
    val (left, right) = when (mode) {
        NemoThemeMode.System -> Color.White to Color(0xFF17212B)
        NemoThemeMode.Light -> Color(0xFFD9E3EC) to NemoBlue
        NemoThemeMode.Dark -> Color(0xFF17212B) to NemoBlueBright
        NemoThemeMode.MonoLight -> Color(0xFFF5F3EC) to Color(0xFF222222)
        NemoThemeMode.MonoDark -> Color(0xFF141414) to Color(0xFFD4D4D4)
    }
    return Brush.horizontalGradient(0f to left, 0.5f to left, 0.5f to right, 1f to right)
}

@Composable
private fun NotificationsPage(state: SettingsState, actions: SettingsActions) {
    if (!state.notificationsAllowed) {
        SettingsCard(padding = 16.dp) {
            Text("Notifications are turned off for Nemo", fontWeight = FontWeight.Medium)
            TextButton(onClick = actions.onOpenSystemSettings) { Text("Open system settings") }
        }
    }
    SettingsCard {
        Column(Modifier.selectableGroup()) {
            NemoNotifyMode.entries.forEach { mode ->
                Choice(mode.label, state.notifyMode == mode, { actions.onNotifyMode(mode) })
            }
        }
    }
}

@Composable
private fun ServerPage(state: SettingsState, actions: SettingsActions) {
    var moving by remember { mutableStateOf(false) }
    var address by remember { mutableStateOf("") }
    SettingsCard(padding = 16.dp) {
        SelectionContainer { Text(state.homeUrl, fontWeight = FontWeight.Medium) }
    }
    val ready = !state.busy && address.isNotBlank()
    if (!moving) {
        OutlinedButton(
            onClick = { moving = true },
            modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
            shape = RoundedCornerShape(14.dp),
        ) { Text("Move to another server") }
        return
    }
    NemoKeys(FieldUse.Link) {
        OutlinedTextField(
            value = address,
            onValueChange = { address = it },
            label = { Text("New server address") },
            placeholder = { Text("https://") },
            singleLine = true,
            shape = RoundedCornerShape(14.dp),
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Done),
            modifier = Modifier.fillMaxWidth(),
        )
    }
    Hint("You can't go back to the old server.")
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Button(
            onClick = { actions.onConnect(address.trim()) },
            enabled = ready,
            modifier = Modifier.heightIn(min = 48.dp),
            shape = RoundedCornerShape(14.dp),
        ) { Text("Move account") }
        TextButton(onClick = { moving = false }, modifier = Modifier.heightIn(min = 48.dp)) { Text("Cancel") }
    }
}

@Composable
internal fun FingerprintCard(fingerprint: String) {
    SettingsCard(padding = 20.dp) {
        FingerprintText(fingerprint, 19.sp, modifier = Modifier.align(Alignment.CenterHorizontally))
    }
}

/** The same four lines everywhere, so that two screens can be compared line by line. */
@Composable
internal fun FingerprintText(fingerprint: String, size: TextUnit, color: Color = Color.Unspecified, modifier: Modifier = Modifier) {
    SelectionContainer(modifier) {
        Text(
            fingerprintGroups(fingerprint).chunked(2).joinToString("\n") { it.joinToString(" ") },
            color = color,
            fontFamily = FontFamily.Monospace,
            fontSize = size,
            lineHeight = size * 1.7f,
            textAlign = TextAlign.Center,
        )
    }
}
