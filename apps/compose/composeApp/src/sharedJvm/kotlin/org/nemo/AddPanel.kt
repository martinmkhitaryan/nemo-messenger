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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ContentPaste
import androidx.compose.material.icons.outlined.QrCodeScanner
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import uniffi.nemo.ContactPreview
import uniffi.nemo.DisplayRow
import uniffi.nemo.NemoClient

/** What a pasted or scanned text is. */
internal sealed interface NemoLink {
    data class Person(val uri: String, val id: String, val fingerprint: String) : NemoLink

    data class Invite(val uri: String) : NemoLink

    /** Someone answers an invite to a group of ours. */
    data class Request(val uri: String) : NemoLink

    data class Unusable(val why: String) : NemoLink
}

private val LINK = Regex("""nemo(-[gj])?:1:\S+""")

/** The link in a copied text, which may be a whole message around it. */
internal fun findLink(text: String?): String = text?.let { LINK.find(it)?.value ?: it.trim() }.orEmpty()

internal fun readLink(text: String?, ownFingerprint: String, preview: (String) -> ContactPreview): NemoLink {
    val uri = findLink(text)
    if (uri.isEmpty()) return NemoLink.Unusable("Copy a Nemo link first.")
    if (isGroupInviteUri(uri)) return NemoLink.Invite(uri)
    if (isJoinRequestUri(uri)) return NemoLink.Request(uri)
    val person = runCatching { preview(uri) }.getOrNull() ?: return NemoLink.Unusable("That is not a Nemo link.")
    if (person.fingerprint == ownFingerprint) return NemoLink.Unusable("That is your own link.")
    return NemoLink.Person(uri, person.identityIdHex, person.fingerprint)
}

/** Turns [link], an invite or a request made from it earlier, into a join request. */
internal fun NemoClient.joinRequestFor(link: String): String = if (isGroupInviteUri(link)) acceptGroupInvite(link) else link

/** The invites that were [sent], and the contacts who could not be sent one. */
internal class Invites(val sent: List<DisplayRow>, val missed: List<String>)

internal fun NemoClient.inviteToGroup(groupId: String, people: List<String>): Invites {
    val sent = people.associateWith { runCatching { sendText(it, mintGroupInvite(groupId)) }.getOrNull() }
    return Invites(sent.values.filterNotNull(), sent.filterValues { it == null }.keys.toList())
}

/** What the New chat and New group panels show. [invite] is the group invite being answered, or empty. */
internal data class AddState(
    val shareUri: String,
    val shareFailed: Boolean,
    val contacts: Map<String, String>,
    val invite: String,
    val busy: Boolean,
)

internal class NewChatActions(
    val onBack: () -> Unit,
    val onRetryLink: () -> Unit,
    val onRead: (String?) -> NemoLink,
    val onUnusable: (why: String) -> Unit,
    val onPerson: (uri: String, name: String) -> Unit,
    /** Empty to stop answering an invite. */
    val onInvite: (uri: String) -> Unit,
    val onLetIn: (joinRequest: String) -> Unit,
    /** Null when the invite came from someone who is not a contact. */
    val onJoin: (contact: String?) -> Unit,
)

/** Adds a person from a link or a QR code. A group invite is recognized and answered here too. */
@Composable
internal fun NewChatPanel(state: AddState, actions: NewChatActions, beside: Boolean, modifier: Modifier = Modifier) {
    var person by remember { mutableStateOf<NemoLink.Person?>(null) }
    val page: NemoLink? = if (state.invite.isEmpty()) person else NemoLink.Invite(state.invite)
    val toStart = {
        person = null
        actions.onInvite("")
    }
    val read: (String?) -> Unit = { text ->
        when (val link = actions.onRead(text)) {
            is NemoLink.Person -> person = link
            is NemoLink.Invite -> actions.onInvite(link.uri)
            is NemoLink.Request -> actions.onLetIn(link.uri)
            is NemoLink.Unusable -> actions.onUnusable(link.why)
        }
    }
    NemoBackHandler(enabled = page != null) { toStart() }

    Surface(modifier, color = LocalNemoPalette.current.list, contentColor = MaterialTheme.colorScheme.onSurface) {
        // An invite becomes a join request while it is answered: still the same page.
        val shown = if (page is NemoLink.Invite) INVITE_PAGE else page
        Crossfade(shown, animationSpec = tween(180), label = "new-chat") { now ->
            when (now) {
                is NemoLink.Person -> PersonPage(now, state, toStart, actions.onPerson)
                is NemoLink.Invite -> InvitePage(state, toStart, actions.onJoin)
                else -> StartPage(state, actions, beside, read)
            }
        }
    }
}

private val ROW = RoundedCornerShape(14.dp)

private val INVITE_PAGE = NemoLink.Invite("")

@Composable
private fun StartPage(state: AddState, actions: NewChatActions, beside: Boolean, onText: (String?) -> Unit) {
    val scan = rememberScanQr(onText)
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).navigationBarsPadding()) {
        TopCard("New chat", actions.onBack) { ShareQr(state.shareUri, state.shareFailed, beside, actions.onRetryLink) }
        Row(Modifier.padding(16.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Tile(Icons.Outlined.ContentPaste, "Paste a link", "", Modifier.weight(1f)) { onText(pasteFromClipboard()) }
            Tile(Icons.Outlined.QrCodeScanner, "Scan QR", "", Modifier.weight(1f), scan)
        }
    }
}

@Composable
private fun PersonPage(link: NemoLink.Person, state: AddState, onBack: () -> Unit, onAdd: (String, String) -> Unit) {
    var name by remember(link) { mutableStateOf(state.contacts[link.id].orEmpty()) }
    var fingerprint by remember(link) { mutableStateOf(false) }
    val ready = !state.busy && name.isNotBlank()
    val add = { if (ready) onAdd(link.uri, name.trim()) }
    SubPage("New chat", onBack) {
        NameField(name, add) { name = it }
        if (fingerprint) {
            FingerprintCard(link.fingerprint)
        } else {
            TextButton(onClick = { fingerprint = true }) { Text("Fingerprint") }
        }
        MainButton("Add", ready, add)
    }
}

@Composable
private fun InvitePage(state: AddState, onBack: () -> Unit, onJoin: (String?) -> Unit) {
    // Empty for someone who is not a contact.
    var from by remember(state.invite.isEmpty()) { mutableStateOf<String?>(null) }
    PeoplePage("Who invited you?", onBack, "Join", !state.busy && from != null, { onJoin(from?.ifEmpty { null }) }) {
        items(byName(state.contacts) + ("" to "Someone else"), key = { it.first }) { (id, name) ->
            val picked = from == id
            val pick = Modifier.clip(ROW).selectable(picked, role = Role.RadioButton) { from = id }
            PersonRow(name, pick) { RadioButton(picked, onClick = null) }
        }
    }
}

@Composable
internal fun NewGroupPanel(
    contacts: Map<String, String>,
    busy: Boolean,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    onCreate: (name: String, people: List<String>) -> Unit,
) {
    var name by remember { mutableStateOf("") }
    var people by remember { mutableStateOf(emptySet<String>()) }
    val focus = LocalFocusManager.current
    val ready = !busy && name.isNotBlank()
    Surface(modifier, color = LocalNemoPalette.current.list, contentColor = MaterialTheme.colorScheme.onSurface) {
        PeoplePage(
            "New group",
            onBack,
            "Create",
            ready,
            { onCreate(name.trim(), people.toList()) },
            top = { NameField(name, { focus.clearFocus() }) { name = it } },
        ) { peopleToTick(contacts, people) { people = it } }
    }
}

internal fun LazyListScope.peopleToTick(contacts: Map<String, String>, ticked: Set<String>, onTicked: (Set<String>) -> Unit) {
    items(byName(contacts), key = { it.first }) { (id, person) ->
        val picked = id in ticked
        val toggle = Modifier.clip(ROW).toggleable(picked, role = Role.Checkbox) { onTicked(if (it) ticked + id else ticked - id) }
        PersonRow(person, toggle) { Checkbox(picked, onCheckedChange = null) }
    }
}

internal fun Map<String, String>.nameOf(id: String): String = this[id].orEmpty().ifBlank { shortId(id) }

/** Contacts as id and name, in the order a person would look for them. */
internal fun byName(contacts: Map<String, String>): List<Pair<String, String>> =
    contacts.keys.map { it to contacts.nameOf(it) }.sortedWith(compareBy({ it.second.lowercase() }, { it.first }))

/** The button follows a short list and stays in view below a long one. */
@Composable
internal fun PeoplePage(
    title: String,
    onBack: () -> Unit,
    action: String?,
    ready: Boolean,
    onAction: () -> Unit,
    top: @Composable () -> Unit = {},
    below: @Composable () -> Unit = {},
    people: LazyListScope.() -> Unit,
) {
    Column(
        Modifier
            .fillMaxSize()
            .statusBarsPadding()
            .navigationBarsPadding()
            .padding(start = 16.dp, end = 16.dp, top = 10.dp, bottom = 24.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        PanelTitle(title, onBack, MaterialTheme.colorScheme.onSurface)
        top()
        LazyColumn(Modifier.weight(1f, fill = false), content = people)
        if (action != null) MainButton(action, ready, onAction)
        below()
    }
}

@Composable
internal fun PersonRow(name: String, modifier: Modifier, mark: @Composable () -> Unit) {
    Row(
        modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Avatar(name, isGroup = false, size = 40.dp)
        Text(name, Modifier.weight(1f), fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
        mark()
    }
}

@Composable
private fun NameField(value: String, onDone: () -> Unit, onChange: (String) -> Unit) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    OutlinedTextField(
        value = value,
        onValueChange = onChange,
        label = { Text("Name") },
        singleLine = true,
        shape = RoundedCornerShape(14.dp),
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
        keyboardActions = KeyboardActions(onDone = { onDone() }),
        modifier = Modifier.fillMaxWidth().focusRequester(focus).testTag("add-name"),
    )
}

@Composable
private fun MainButton(text: String, enabled: Boolean, onClick: () -> Unit) {
    Button(
        onClick = onClick,
        enabled = enabled,
        modifier = Modifier.fillMaxWidth().heightIn(min = 50.dp),
        shape = RoundedCornerShape(14.dp),
    ) { Text(text) }
}
