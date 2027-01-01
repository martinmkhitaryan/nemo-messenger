package org.nemo

import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.outlined.Fingerprint
import androidx.compose.material.icons.outlined.Timer
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.nemo.DisplayRow
import uniffi.nemo.GroupMember
import uniffi.nemo.NemoClient

private val TIMERS = listOf(
    0UL to "Never",
    3_600UL to "1 hour",
    86_400UL to "1 day",
    604_800UL to "1 week",
    2_592_000UL to "1 month",
)

private val UNITS = listOf(60UL to "Minutes", 3_600UL to "Hours", 86_400UL to "Days")

/** The timer of a chat. Either side can change it, and each change is a row in the chat. */
@Composable
internal fun rememberTimer(client: NemoClient?, chatId: String?, rows: List<DisplayRow>): ULong = key(chatId) {
    val changes = rows.count { it.kind == "disappear" && it.convId == chatId }
    produceState(0UL, client, changes) {
        val seconds = withContext(Dispatchers.IO) { runCatching { chatId?.let { client?.disappearSecs(it) } } }
        value = seconds.getOrNull() ?: 0UL
    }.value
}

/** The members of a group, read again when one of [changes] differs. */
@Composable
internal fun rememberGroupMembers(client: NemoClient?, groupId: String?, vararg changes: Any?): List<GroupMember> = key(groupId) {
    produceState(emptyList<GroupMember>(), client, *changes) {
        val found = withContext(Dispatchers.IO) { runCatching { groupId?.let { client?.groupMembers(it) } } }
        value = found.getOrNull().orEmpty()
    }.value
}

/** What the panel of one chat shows. */
internal data class ChatDetailsState(
    val id: String,
    /** Safety number for a 1:1 contact (identity id and pinned revocation key); empty for groups. */
    val fingerprint: String,
    val title: String,
    val isGroup: Boolean,
    val nickname: String,
    val timer: ULong,
    val members: List<GroupMember>,
    val contacts: Map<String, String>,
    val busy: Boolean,
)

internal class ChatDetailsActions(
    val onClose: () -> Unit,
    val onNickname: (String) -> Unit,
    val onTimer: (ULong) -> Unit,
    val onInvite: (people: List<String>) -> Unit,
    val onCopyInvite: () -> Unit,
    val onRemove: (GroupMember) -> Unit,
)

private enum class DetailsPage { Main, Timer, Fingerprint, Invite }

/** Settings of one chat. [beside] is the panel next to it; otherwise it fills a phone. */
@Composable
internal fun ChatDetails(state: ChatDetailsState, actions: ChatDetailsActions, beside: Boolean, modifier: Modifier = Modifier) {
    var page by remember(state.id) { mutableStateOf(DetailsPage.Main) }
    val back = { page = DetailsPage.Main }
    NemoBackHandler(enabled = page != DetailsPage.Main, onBack = back)

    Surface(modifier, color = LocalNemoPalette.current.list, contentColor = MaterialTheme.colorScheme.onSurface) {
        Crossfade(page, animationSpec = tween(180), label = "chat-settings") { shown ->
            when (shown) {
                DetailsPage.Main -> MainPage(state, actions, beside) { page = it }

                DetailsPage.Timer -> SubPage("Delete messages", back) {
                    TimerChoices(state.timer) {
                        back()
                        actions.onTimer(it)
                    }
                }

                DetailsPage.Fingerprint -> SubPage("Fingerprint", back) { FingerprintCard(state.fingerprint) }

                DetailsPage.Invite -> InvitePeople(state, actions, back)
            }
        }
    }
}

@Composable
private fun MainPage(state: ChatDetailsState, actions: ChatDetailsActions, beside: Boolean, onPage: (DetailsPage) -> Unit) {
    Column(
        Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .statusBarsPadding()
            .navigationBarsPadding()
            .padding(start = 16.dp, end = 16.dp, top = 10.dp, bottom = 24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        if (beside) CloseTitle(actions.onClose) else PanelTitle("Chat settings", actions.onClose, MaterialTheme.colorScheme.onSurface)
        Avatar(state.title, state.isGroup, size = 84.dp)
        if (state.isGroup) {
            Text(state.title, style = MaterialTheme.typography.titleLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
        } else {
            Nickname(state, actions)
        }
        WideTile(Icons.Outlined.Timer, "Delete messages", timerChoice(state.timer)) { onPage(DetailsPage.Timer) }
        if (state.isGroup) {
            Members(state, actions) { onPage(DetailsPage.Invite) }
        } else {
            WideTile(Icons.Outlined.Fingerprint, "Fingerprint", "") { onPage(DetailsPage.Fingerprint) }
        }
    }
}

@Composable
private fun CloseTitle(onClose: () -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text("Chat settings", Modifier.weight(1f).semantics { heading() }, fontSize = 20.sp, fontWeight = FontWeight.SemiBold)
        IconButton(onClick = onClose, modifier = Modifier.offset(x = 12.dp)) {
            Icon(Icons.Filled.Close, contentDescription = "Close")
        }
    }
}

@Composable
private fun Nickname(state: ChatDetailsState, actions: ChatDetailsActions) {
    var name by remember(state.id, state.nickname) { mutableStateOf(state.nickname) }
    val changed = name.trim() != state.nickname && !state.busy
    val save = { if (changed) actions.onNickname(name.trim()) }
    NemoKeys(FieldUse.Name) {
        OutlinedTextField(
            value = name,
            onValueChange = { name = it },
            label = { Text("Name") },
            singleLine = true,
            shape = RoundedCornerShape(14.dp),
            trailingIcon = if (changed) {
                { TextButton(onClick = save) { Text("Save") } }
            } else {
                null
            },
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
            keyboardActions = KeyboardActions(onDone = { save() }),
            modifier = Modifier.fillMaxWidth().testTag("nickname"),
        )
    }
}

internal fun timerChoice(seconds: ULong): String =
    if (seconds == 0UL) "Never" else "After ${TIMERS.find { it.first == seconds }?.second ?: timerLabel(seconds)}"

@Composable
private fun TimerChoices(current: ULong, onPick: (ULong) -> Unit) {
    var custom by remember { mutableStateOf(false) }
    val own = TIMERS.none { it.first == current }
    SettingsCard {
        Column(Modifier.selectableGroup()) {
            TIMERS.forEach { (seconds, _) -> Choice(timerChoice(seconds), current == seconds && !custom, { onPick(seconds) }) }
            Choice(if (own) timerChoice(current) else "Other…", own || custom, { custom = true })
        }
    }
    if (custom) CustomTimer(onPick)
}

/** On the page and not in a window of its own, which would cover the keyboard. */
@Composable
private fun CustomTimer(onSet: (ULong) -> Unit) {
    var count by remember { mutableStateOf("") }
    var unit by remember { mutableStateOf(UNITS[1].first) }
    val seconds = (count.toULongOrNull() ?: 0UL) * unit
    val set = { if (seconds > 0UL) onSet(seconds) }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestShown() }
    SettingsCard(padding = 16.dp) {
        NemoKeys(FieldUse.Number) {
            OutlinedTextField(
                value = count,
                onValueChange = { text -> count = text.filter { it.isDigit() }.take(3) },
                label = { Text("Number") },
                singleLine = true,
                shape = RoundedCornerShape(14.dp),
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { set() }),
                modifier = Modifier.fillMaxWidth().focusRequester(focus).testTag("timer"),
            )
        }
        Row(Modifier.padding(vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            UNITS.forEach { (size, name) ->
                FilterChip(selected = unit == size, onClick = { unit = size }, label = { Text(name) })
            }
        }
        Button(
            onClick = set,
            enabled = seconds > 0UL,
            modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
            shape = RoundedCornerShape(14.dp),
        ) { Text("Set") }
    }
}

@Composable
private fun Members(state: ChatDetailsState, actions: ChatDetailsActions, onInvite: () -> Unit) {
    var removing by remember(state.id) { mutableStateOf<GroupMember?>(null) }
    val count = when (state.members.size) {
        0 -> "Members"
        1 -> "1 member"
        else -> "${state.members.size} members"
    }
    SettingsCard {
        Text(count, Modifier.padding(10.dp).semantics { heading() }, fontWeight = FontWeight.SemiBold)
        state.members.forEach { member ->
            PersonRow(memberName(member), Modifier.padding(horizontal = 6.dp)) {
                if (!member.isSelf) {
                    TextButton(onClick = { removing = member }, enabled = !state.busy) {
                        Text("Remove", color = MaterialTheme.colorScheme.error)
                    }
                }
            }
        }
    }
    OutlinedButton(
        onClick = onInvite,
        enabled = !state.busy,
        modifier = Modifier.fillMaxWidth().heightIn(min = 50.dp),
        shape = RoundedCornerShape(14.dp),
    ) { Text("Invite someone") }
    removing?.let { member ->
        AlertDialog(
            onDismissRequest = { removing = null },
            title = { Text("Remove ${memberName(member)} from ${state.title}?") },
            confirmButton = {
                TextButton(
                    onClick = {
                        removing = null
                        actions.onRemove(member)
                    },
                ) { Text("Remove", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { removing = null }) { Text("Cancel") } },
        )
    }
}

internal fun memberName(member: GroupMember): String = if (member.isSelf) "You" else member.name.ifBlank { shortId(member.identityId) }

/** The same list as for a new group, plus a link for someone who is not a contact. */
@Composable
private fun InvitePeople(state: ChatDetailsState, actions: ChatDetailsActions, onBack: () -> Unit) {
    var people by remember { mutableStateOf(emptySet<String>()) }
    val inside = state.members.map { it.identityId }.toSet()
    val outside = state.contacts.filterKeys { it !in inside }
    val invite = {
        onBack()
        actions.onInvite(people.toList())
    }
    PeoplePage(
        "Invite someone",
        onBack,
        "Invite".takeIf { outside.isNotEmpty() },
        !state.busy && people.isNotEmpty(),
        invite,
        below = {
            TextButton(onClick = actions.onCopyInvite, enabled = !state.busy, modifier = Modifier.fillMaxWidth()) {
                Text("Copy invite link")
            }
        },
    ) { peopleToTick(outside, people) { people = it } }
}
