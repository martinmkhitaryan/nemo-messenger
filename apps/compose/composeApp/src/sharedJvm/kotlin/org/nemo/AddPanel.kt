package org.nemo

import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Link
import androidx.compose.material.icons.outlined.QrCodeScanner
import androidx.compose.material3.Button
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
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

/** A scanner keeps looking until this is true: other codes may be in view as well. */
internal fun hasLink(text: String): Boolean = LINK.containsMatchIn(text)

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
    val onCopyLink: () -> Unit,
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
    // The page with the link field is open. A scanned link comes without it.
    var byLink by remember { mutableStateOf(false) }
    var scanning by remember { mutableStateOf(false) }
    var link by remember { mutableStateOf("") }
    val found = remember(link) { if (link.isEmpty()) null else actions.onRead(link) }
    // An invite becomes a join request while it is answered: still the same page.
    val page = when {
        state.invite.isNotEmpty() -> AddPage.Invite
        found is NemoLink.Person -> AddPage.Person(found)
        byLink || found != null -> AddPage.Link
        scanning -> AddPage.Scan
        else -> AddPage.Start
    }
    val onBack = {
        // From a person back to the empty link field, for another link.
        if (page !is AddPage.Person) byLink = false
        scanning = false
        link = ""
        actions.onInvite("")
    }
    val onLink: (String) -> Unit = { text ->
        val uri = findLink(text)
        if (isGroupInviteUri(uri)) actions.onInvite(uri) else link = uri
    }
    val onFound: (String?) -> Unit = { text ->
        scanning = false
        when (val read = actions.onRead(text)) {
            is NemoLink.Unusable -> actions.onUnusable(read.why)
            else -> onLink(text.orEmpty())
        }
    }
    val scan = rememberScanQr(onFound)
    val onScan = { if (isPhone()) scan() else scanning = true }
    NemoBackHandler(enabled = page != AddPage.Start) { onBack() }

    Surface(modifier, color = LocalNemoPalette.current.list, contentColor = MaterialTheme.colorScheme.onSurface) {
        Crossfade(page, animationSpec = tween(180), label = "new-chat") { now ->
            when (now) {
                AddPage.Start -> StartPage(state, actions, beside, onByLink = { byLink = true }, onScan)

                AddPage.Link -> SubPage("New chat", onBack) {
                    LinkField(link, (found as? NemoLink.Unusable)?.why, { onFound(pasteFromClipboard()) }, onLink)
                    if (found is NemoLink.Request) MainButton("Admit", !state.busy) { actions.onLetIn(found.uri) }
                }

                is AddPage.Person -> PersonPage(now.link, state, onBack, actions.onPerson)

                AddPage.Scan -> ScanByComputer(onBack, onPicture = scan, onText = onFound)

                AddPage.Invite -> InvitePage(state, onBack, actions.onJoin)
            }
        }
    }
}

private val ROW = RoundedCornerShape(14.dp)

private sealed interface AddPage {
    data object Start : AddPage

    data object Link : AddPage

    data class Person(val link: NemoLink.Person) : AddPage

    data object Scan : AddPage

    data object Invite : AddPage
}

@Composable
private fun StartPage(state: AddState, actions: NewChatActions, beside: Boolean, onByLink: () -> Unit, onScan: () -> Unit) {
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).navigationBarsPadding()) {
        TopCard("New chat", actions.onBack) {
            ShareQr(state.shareUri, state.shareFailed, beside, actions.onRetryLink)
            CopyLinkButton(!state.busy, actions.onCopyLink)
        }
        Row(Modifier.padding(16.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Tile(Icons.Outlined.Link, "Add by link", "", Modifier.weight(1f), onByLink)
            Tile(Icons.Outlined.QrCodeScanner, "Scan QR", "", Modifier.weight(1f), onScan)
        }
    }
}

/** The person of a link. The letter in the picture follows the name that is typed. */
@Composable
private fun PersonPage(link: NemoLink.Person, state: AddState, onBack: () -> Unit, onAdd: (uri: String, name: String) -> Unit) {
    var name by remember(link) { mutableStateOf(state.contacts[link.id].orEmpty()) }
    val ready = !state.busy && name.isNotBlank()
    val add = { if (ready) onAdd(link.uri, name.trim()) }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).navigationBarsPadding()) {
        TopCard("New chat", onBack) {
            // One color: that of a contact depends on the whole name and would change with every letter.
            Avatar(name, isGroup = false, size = 84.dp, color = Color.White.copy(alpha = 0.25f))
            Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text("Fingerprint", color = Color.White.copy(alpha = 0.75f), style = MaterialTheme.typography.bodyMedium)
                FingerprintText(link.fingerprint, 16.sp, Color.White)
            }
        }
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
            NameField(name, add) { name = it }
            MainButton("Add", ready, add)
        }
    }
}

@Composable
private fun LinkField(link: String, error: String?, onPaste: () -> Unit, onLink: (String) -> Unit) {
    val focus = remember { FocusRequester() }
    // A phone would open its keyboard over the page, and nobody types a link there.
    LaunchedEffect(link.isEmpty()) { if (link.isEmpty() && !isPhone()) focus.requestShown() }
    NemoKeys(FieldUse.Link) {
        OutlinedTextField(
            value = link,
            onValueChange = onLink,
            label = { Text("Link") },
            trailingIcon = {
                if (link.isEmpty()) {
                    FilledTonalButton(onPaste, Modifier.padding(end = 8.dp), shape = RoundedCornerShape(10.dp)) { Text("Paste") }
                } else {
                    IconButton({ onLink("") }) { Icon(Icons.Outlined.Close, contentDescription = "Clear") }
                }
            },
            supportingText = error?.let { { Text(it) } },
            isError = error != null,
            singleLine = true,
            shape = RoundedCornerShape(14.dp),
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
            modifier = Modifier.fillMaxWidth().focusRequester(focus).testTag("add-link"),
        )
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
            PersonRow(name, pick, picked)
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
        PersonRow(person, toggle, picked)
    }
}

internal fun Map<String, String>.nameOf(id: String): String = this[id].orEmpty().ifBlank { shortId(id) }

internal fun chatName(id: String, contacts: Map<String, String>, groups: Map<String, String>): String = groups[id] ?: contacts.nameOf(id)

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
internal fun PersonRow(name: String, modifier: Modifier, picked: Boolean = false, mark: @Composable () -> Unit = {}) {
    Row(
        modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Box {
            Avatar(name, isGroup = false, size = 40.dp)
            if (picked) Tick(Modifier.align(Alignment.BottomEnd).offset(5.dp, 5.dp))
        }
        Text(name, Modifier.weight(1f), fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
        mark()
    }
}

/** Cut out of the picture by a ring in the colour of the page, so it does not touch the letter. */
@Composable
private fun Tick(modifier: Modifier) {
    Icon(
        Icons.Filled.Check,
        contentDescription = null,
        tint = MaterialTheme.colorScheme.onPrimary,
        modifier = modifier
            .background(LocalNemoPalette.current.list, CircleShape)
            .padding(2.dp)
            .background(MaterialTheme.colorScheme.primary, CircleShape)
            .padding(2.5.dp)
            .size(11.dp),
    )
}

/** One picture later than the field: it does not draw that it is in use when it hears of it too early. */
internal suspend fun FocusRequester.requestShown() {
    withFrameNanos { }
    requestFocus()
}

@Composable
private fun NameField(value: String, onDone: () -> Unit, onChange: (String) -> Unit) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestShown() }
    NemoKeys(FieldUse.Name) {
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
