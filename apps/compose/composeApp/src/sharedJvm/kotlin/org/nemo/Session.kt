package org.nemo

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.AnimatedVisibilityScope
import androidx.compose.animation.ContentTransform
import androidx.compose.animation.Crossfade
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.ArrowDownward
import androidx.compose.material.icons.filled.AttachFile
import androidx.compose.material.icons.filled.Call
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.CloudOff
import androidx.compose.material.icons.filled.Done
import androidx.compose.material.icons.filled.Group
import androidx.compose.material.icons.filled.PersonAdd
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.outlined.Timer
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CenterAlignedTopAppBar
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.mutableStateSetOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.scale
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.findRootCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.password
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.zIndex
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.nemo.DisplayRow
import uniffi.nemo.FfiException
import uniffi.nemo.GroupView
import uniffi.nemo.NemoClient
import java.io.File
import java.util.Locale
import java.util.concurrent.atomic.AtomicLong

internal const val CANNOT_RECOVER =
    "This identity cannot be recovered or exported. If you lose the passphrase, the keys and history are gone."

/** Quiet create-screen footnote — full policy stays in [CANNOT_RECOVER]. */
internal const val CREATE_FOOTNOTE = "No recovery if you lose this passphrase."

/**
 * Human-readable one-liner for backend/transport failures. Raw engine
 * strings ("busy", connection stack traces) must never reach the UI.
 */
internal fun friendlyErrorMessage(e: Throwable): String {
    val raw = (e.message ?: e.toString()).trim()
    if (raw.equals("busy", ignoreCase = true) || raw.equals("lock", ignoreCase = true)) {
        return "Still working — please try again in a moment."
    }
    val lower = raw.lowercase(Locale.US)
    val networkHints = listOf(
        "error sending request", "connection refused", "connection reset", "connection timed out",
        "timed out", "timeout", "failed to connect", "unable to connect",
        "couldn't connect", "cannot connect", "network is unreachable",
        "no route to host", "unknown host", "name resolution",
        "nodename nor servname", "handshake", "certificate", " tls", "tls ",
        "ssl", "broken pipe", "stream reset", "econn", "enotfound",
        "etimedout", "econnrefused", "econnreset", "ehostunreach",
        "connectexception", "sockettimeout", "unknownhostexception",
    )
    return when {
        "unknown group" in lower -> "You are not in that group."
        "not registered" in lower -> "Connect to a home server first."
        "already registered" in lower -> "Already connected to this home server."
        "builder error" in lower -> "That is not a server address. It looks like https://chat.example.org."
        "exceeds 8192" in lower || "too long" in lower -> "Message is too long — keep it under 8192 bytes."
        "call: " in lower -> "Couldn't connect the call. Try again later."
        "home http status" in lower -> "The home server returned an error. Try again later."
        networkHints.any { it in lower } -> "Couldn't reach the home server. Check the address and try again."
        else -> raw.ifBlank { "Something went wrong. Try again." }
    }
}

internal fun isAlreadyRegisteredError(e: Throwable): Boolean {
    val lower = (e.message ?: e.toString()).lowercase(Locale.US)
    return "already registered" in lower
}

private enum class Phase { Locked, Create, Mnemonic, Connect, Home }

/** What stands in the place of the chat list. */
private enum class Side(val showsCode: Boolean = false) {
    List,
    Settings(showsCode = true),
    NewChat(showsCode = true),
    NewGroup,
}

/**
 * Screen-transition motion for top-level navigation.
 *
 * All specs share one language: 300 ms [FastOutSlowInEasing] slide + 220 ms fade.
 * Phase changes slide ~1/6 width (subtle), push navigation (list to thread, settings)
 * slides ~1/4 width to read as forward/back. Split-pane thread swaps use [Crossfade]
 * only so the list pane never moves.
 */
private fun phaseOrder(p: Phase): Int = when (p) {
    Phase.Locked -> 0
    Phase.Create -> 1
    Phase.Mnemonic -> 2
    Phase.Connect -> 3
    Phase.Home -> 4
}

private const val SCREEN_SLIDE_MS = 300
private const val SCREEN_FADE_MS = 220
private const val THREAD_FADE_MS = 180
private const val LIST_MOVE_MS = 420

/** Less than the 30 minutes that a contact link works. */

/** Seen rows kept above the unread marker on open. */
private const val UNREAD_CONTEXT_ABOVE = 2

private data class ChatTarget(val id: String, val title: String, val isGroup: Boolean)

/** The one screen a phone shows. [depth] tells forward from back. */
private data class PhoneScreen(val side: Side, val chat: ChatTarget?, val details: Boolean) {
    val depth: Int
        get() = when {
            side == Side.Settings -> 5
            // These two lead forward to the new chat.
            side != Side.List -> if (chat == null) 1 else 4
            chat == null -> LIST
            details -> 3
            else -> CHAT
        }

    /** A renamed chat is still the same screen. */
    val key: String
        get() = "$side $depth ${chat?.id.takeIf { side == Side.List }.orEmpty()}"

    companion object {
        const val LIST = 0
        const val CHAT = 2
    }
}

/** Set when a phone goes from the list to a chat or back, until it goes anywhere else. */
@Composable
private fun rememberChatMove(screen: PhoneScreen): ChatMove? {
    val last = remember { arrayOf(screen) }
    return remember(screen.key) {
        val from = last[0]
        last[0] = screen
        val list = setOf(from.depth, screen.depth) == setOf(PhoneScreen.LIST, PhoneScreen.CHAT)
        (screen.chat ?: from.chat)?.takeIf { list }?.let { ChatMove(it.id, it.title, it.isGroup, opens = screen.chat != null) }
    }
}

/** The messages come up while their chat opens, and go down with it. */
@Composable
private fun AnimatedVisibilityScope.risingMessages(move: ChatMove?): Modifier {
    if (move == null) return Modifier
    val rise = with(LocalDensity.current) { RISE.roundToPx() }
    val spec = tween<IntOffset>(RISE_MS, easing = TravelEasing)
    return Modifier.animateEnterExit(slideInVertically(spec) { rise }, slideOutVertically(spec) { rise })
}

/** One screen slides in over another. [from] and [to] are fractions of the width: 4 is a quarter to the right. */
private fun push(from: Int, to: Int): ContentTransform {
    val slide = tween<IntOffset>(SCREEN_SLIDE_MS, easing = FastOutSlowInEasing)
    val enter = slideInHorizontally(slide) { it / from } + fadeIn(tween(SCREEN_FADE_MS))
    val leave = slideOutHorizontally(slide) { it / to } + fadeOut(tween(SCREEN_FADE_MS))
    return (enter togetherWith leave).apply { targetContentZIndex = 1f }
}

/** Ticks for outgoing bubbles: single ✓ on network accept, faded ✓✓ on
 * peer delivery, full-emphasis ✓✓ once the peer views it (read receipts). */
internal enum class OutgoingStatus {
    Pending,
    Sent,
    Delivered,
    Read,
    Failed,
}

private val localMsgSeq = AtomicLong(0)

/** Composer → bubble flight: mobile only. See [MessageSendAnimation]. */

/** Map [child] window bounds into [parent]'s local coordinates (parent need not be an ancestor). */
internal fun boundsInParent(parent: LayoutCoordinates, child: LayoutCoordinates): Rect {
    val b = child.boundsInWindow()
    val origin = parent.positionInWindow()
    return Rect(
        left = b.left - origin.x,
        top = b.top - origin.y,
        right = b.right - origin.x,
        bottom = b.bottom - origin.y,
    )
}

/**
 * Keep the newest message pinned to the composer (list start when [reverseLayout] is true).
 * Short threads then sit above the input with empty space above.
 */
private suspend fun LazyListState.animateChatToBottom(animated: Boolean) {
    if (layoutInfo.totalItemsCount <= 0) return
    if (animated) {
        animateScrollToItem(0)
    } else {
        scrollToItem(0)
    }
}

private fun newLocalId(): String = "local:${System.nanoTime()}-${localMsgSeq.incrementAndGet()}"

private fun nowUnixSecs(): ULong = (System.currentTimeMillis() / 1000L).toULong()

private fun optimisticTextRow(chatId: String, text: String, localId: String, replyTo: ULong = 0UL): DisplayRow = DisplayRow(
    convId = chatId,
    convSeq = 0UL,
    text = text,
    sentAt = nowUnixSecs(),
    fileName = "",
    fileMime = "",
    fileBytes = byteArrayOf(),
    fetchToken = localId,
    kind = "",
    emoji = "",
    target = 0UL,
    hidden = false,
    displayedAt = nowUnixSecs(),
    outgoing = true,

    senderId = "",
    senderName = "",
    replyTo = replyTo,
)

private fun optimisticFileRow(chatId: String, fileName: String, bytes: ByteArray, localId: String, replyTo: ULong = 0UL): DisplayRow =
    DisplayRow(
        convId = chatId,
        convSeq = 0UL,
        text = "",
        sentAt = nowUnixSecs(),
        fileName = fileName,
        fileMime = "application/octet-stream",
        fileBytes = bytes,
        fetchToken = localId,
        kind = "",
        emoji = "",
        target = 0UL,
        hidden = false,
        displayedAt = nowUnixSecs(),
        outgoing = true,

        senderId = "",
        senderName = "",
        replyTo = replyTo,
    )

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun SessionPane(label: String, vaultDir: File, modifier: Modifier = Modifier) {
    val scope = rememberCoroutineScope()
    val snackbar = remember { SnackbarHostState() }
    var phase by remember {
        mutableStateOf(if (File(vaultDir, "kdf.cbor").isFile) Phase.Locked else Phase.Create)
    }
    var client by remember { mutableStateOf<NemoClient?>(null) }
    var passphrase by remember { mutableStateOf("") }
    var confirm by remember { mutableStateOf("") }
    var confirmWipe by remember { mutableStateOf(false) }
    var mnemonic by remember { mutableStateOf<String?>(null) }
    var fingerprint by remember { mutableStateOf("") }
    var homeUrl by remember { mutableStateOf(defaultHomeUrl()) }
    var registered by remember { mutableStateOf(false) }
    var privacyMode by remember { mutableStateOf("normal") }
    var notifyMode by remember { mutableStateOf(loadNotifyMode()) }
    var readReceipts by remember { mutableStateOf(loadReadReceiptsEnabled()) }
    var pendingNotify by remember { mutableStateOf<NemoNotifyMode?>(null) }
    var notificationsAllowed by remember { mutableStateOf(areNotificationsAllowed()) }
    val ensureNotifications = rememberEnsureNotifications {
        pendingNotify?.let { mode ->
            saveNotifyMode(mode)
            notifyMode = mode
            applyNotifyMode(mode)
        }
        pendingNotify = null
    }
    // The group invite being answered. Once accepted, the join request that is
    // still to be sent: an invite can only be accepted once.
    var invite by remember { mutableStateOf("") }
    var draft by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var side by remember { mutableStateOf(Side.List) }
    var selected by remember { mutableStateOf<ChatTarget?>(null) }
    // The chat whose settings are open. Another chat closes them.
    var detailsFor by remember { mutableStateOf<String?>(null) }
    var membersChanged by remember { mutableStateOf(0) }
    val messages = remember { mutableStateListOf<DisplayRow>() }
    val outgoing = remember { mutableStateMapOf<String, Boolean>() }
    val outgoingStatus = remember { mutableStateMapOf<String, OutgoingStatus>() }
    // Card actions already taken, keyed by messageListKey: accepted invites
    // (join request sent) and completed admits. Hides the action buttons so
    // the same invite/join can't be submitted twice.
    val acceptedInvites = remember { mutableStateSetOf<String>() }
    val admittedJoins = remember { mutableStateSetOf<String>() }
    // Card marks persist across restarts (in-memory sets alone resurrect
    // Accept/Admit buttons for already-handled cards).
    LaunchedEffect(vaultDir) { keepCardMarks(vaultDir, acceptedInvites, admittedJoins) }
    val contacts = remember { mutableStateMapOf<String, String>() }
    val groups = remember { mutableStateMapOf<String, String>() }
    val groupViews = remember { mutableStateMapOf<String, GroupView>() }
    val lastRead = remember { mutableStateMapOf<String, ULong>() }

    /** Unlike a message shown inside [runIo], this does not keep buttons disabled. */
    fun notice(text: String) {
        scope.launch { snackbar.showNow(text) }
    }

    fun runIo(block: suspend () -> Unit) {
        if (busy) return
        busy = true
        scope.launch {
            try {
                block()
            } catch (e: Throwable) {
                notice(friendlyErrorMessage(e))
            } finally {
                busy = false
            }
        }
    }

    /** Also moves an account that already has a server. */
    fun connectTo(address: String) = runIo {
        val moving = registered
        try {
            withContext(Dispatchers.IO) { client?.register(address) }
            homeUrl = withContext(Dispatchers.IO) { runCatching { client?.homeUrl() }.getOrNull() } ?: address
            notice(if (moving) "Moved to new home" else "Connected to home")
        } catch (e: Throwable) {
            // Same URL on an already-connected client is not a failure, just confirm the state.
            if (!isAlreadyRegisteredError(e)) throw e
            notice("Already connected to this home server.")
        }
        registered = true
        if (phase == Phase.Connect) phase = Phase.Home
    }

    fun markOutgoing(row: DisplayRow, status: OutgoingStatus = OutgoingStatus.Sent) {
        val key = outgoingMapKey(row)
        outgoing[key] = true
        outgoingStatus[key] = status
    }

    fun showInvites(invites: Invites) {
        messages.addAll(invites.sent)
        invites.sent.forEach { markOutgoing(it) }
        val missed = invites.missed.joinToString { contacts.nameOf(it) }
        when {
            missed.isNotEmpty() -> notice("Couldn't invite $missed")
            invites.sent.size == 1 -> notice("Invite sent")
            invites.sent.isNotEmpty() -> notice("Invites sent")
        }
    }

    /** An invite that did not come from a contact: ask who sent it. */
    fun acceptFallback(joinRequest: String) {
        invite = joinRequest
        side = Side.NewChat
    }

    fun reloadRoster(c: NemoClient) {
        contacts.clear()
        c.listContacts().forEach { contacts[it.identityId] = it.nickname }
        groups.clear()
        c.listGroups().forEach { groups[it.groupId] = it.nickname.ifBlank { "Group" } }
    }

    fun chats(): List<ChatTarget> {
        val fromMessages = messages.map { it.convId }.distinct()
        val ids = (contacts.keys + groups.keys + fromMessages).distinct()
        return ids.map { id ->
            val isGroup = groups.containsKey(id)
            ChatTarget(
                id = id,
                title = contacts[id] ?: groups[id] ?: shortId(id),
                isGroup = isGroup,
            )
        }.sortedByDescending { chat ->
            messages.lastOrNull { it.convId == chat.id }?.sentAt ?: 0UL
        }
    }

    // Single sync owner: VaultStore fetches once, UI + background collect.
    // This replaces the old dual fetchNow/waitWakeup loops that raced with
    // SyncService on the same destructive cursor (notification shown, list stale).
    val store = remember(client, vaultDir.absolutePath) {
        val c = client
        if (c == null) {
            null
        } else {
            VaultStores.getOrCreate(vaultDir, c).also { it.client = c }
        }
    }
    BindVaultStore(
        store = store,
        atHome = phase == Phase.Home,
        messages = messages,
        contacts = contacts,
        groups = groups,
        outgoing = outgoing,
        outgoingStatus = outgoingStatus,
        selectedId = selected?.id,
        readReceiptsEnabled = readReceipts,
        groupViews = groupViews,
    )

    // Foreground flag for peer read-mark flushing (backgrounding flushes the
    // accumulated viewed max). Desktop stays foreground.
    var isForeground by remember(store) { mutableStateOf(true) }
    LaunchedEffect(store) {
        store?.appForeground?.collect { isForeground = it }
    }

    // Foreground sync is the default but needs the system permission to show
    // anything — ask once on entry instead of failing silently.
    LaunchedEffect(phase) {
        if (phase == Phase.Home && notifyMode == NemoNotifyMode.Foreground) {
            ensureNotifications()
            notificationsAllowed = areNotificationsAllowed()
        }
    }

    LaunchedEffect(side) {
        notificationsAllowed = areNotificationsAllowed()
    }

    val call = currentCall(store, atHome = phase == Phase.Home, onError = ::notice)
    val callStage = remember { CallStage() }
    val listState = rememberLazyListState()
    val faces = remember { Faces() }
    CallAlert(call)

    Surface(modifier) {
        val density = LocalDensity.current
        Box(
            Modifier
                .fillMaxSize()
                .onSizeChanged { callStage.width = with(density) { it.width.toDp() } }
                .imePadding(),
        ) {
            AnimatedContent(
                targetState = phase,
                modifier = Modifier.fillMaxSize(),
                transitionSpec = {
                    val forward = phaseOrder(targetState) >= phaseOrder(initialState)
                    val slide = SCREEN_SLIDE_MS
                    val fade = SCREEN_FADE_MS
                    val transform = if (forward) {
                        (
                            slideInHorizontally(tween(slide, easing = FastOutSlowInEasing)) { it / 6 } +
                                fadeIn(tween(fade))
                            ) togetherWith
                            (
                                slideOutHorizontally(tween(slide, easing = FastOutSlowInEasing)) { -it / 6 } +
                                    fadeOut(tween(fade))
                                )
                    } else {
                        (
                            slideInHorizontally(tween(slide, easing = FastOutSlowInEasing)) { -it / 6 } +
                                fadeIn(tween(fade))
                            ) togetherWith
                            (
                                slideOutHorizontally(tween(slide, easing = FastOutSlowInEasing)) { it / 6 } +
                                    fadeOut(tween(fade))
                                )
                    }
                    transform.using(SizeTransform(clip = false)).apply { targetContentZIndex = 1f }
                },
                label = "phase",
            ) { targetPhase ->
                Column(Modifier.fillMaxSize()) {
                    when (targetPhase) {
                        Phase.Create -> {
                            val createIdentity: () -> Unit = {
                                if (!busy) {
                                    runIo {
                                        if (passphrase.length < 8) {
                                            throw IllegalArgumentException("Passphrase must be at least 8 characters")
                                        }
                                        if (passphrase != confirm) {
                                            throw IllegalArgumentException("Passphrases do not match")
                                        }
                                        val c = withContext(Dispatchers.IO) {
                                            vaultDir.mkdirs()
                                            NemoClient.createAt(
                                                vaultDir.absolutePath,
                                                passphrase,
                                                deviceVaultSecret(vaultDir.absolutePath),
                                            )
                                        }
                                        mnemonic = withContext(Dispatchers.IO) { c.takeRevocationMnemonic() }
                                        client = c
                                        VaultStores.getOrCreate(vaultDir, c).also { it.client = c }
                                        publishClient(c)
                                        phase = Phase.Mnemonic
                                    }
                                }
                            }
                            val hasVault = File(vaultDir, "kdf.cbor").isFile
                            OnboardScaffold(
                                headline = "Create identity",
                                footnote = CREATE_FOOTNOTE,
                                footer = if (hasVault) {
                                    {
                                        TextButton(onClick = { phase = Phase.Locked }) {
                                            Text("Unlock existing instead")
                                        }
                                    }
                                } else {
                                    null
                                },
                            ) {
                                PassField(
                                    label = "Passphrase (min 8)",
                                    value = passphrase,
                                    onChange = { passphrase = it },
                                )
                                Spacer(Modifier.height(10.dp))
                                PassField(
                                    label = "Confirm",
                                    value = confirm,
                                    onChange = { confirm = it },
                                    onSubmit = createIdentity,
                                )
                                Spacer(Modifier.height(20.dp))
                                Button(
                                    enabled = !busy,
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .height(52.dp)
                                        .testTag("create-identity"),
                                    onClick = createIdentity,
                                    shape = RoundedCornerShape(14.dp),
                                ) {
                                    if (busy) {
                                        CircularProgressIndicator(Modifier.size(22.dp))
                                    } else {
                                        Text("Create identity")
                                    }
                                }
                            }
                        }
                        Phase.Locked -> {
                            val unlock: () -> Unit = {
                                if (!busy) {
                                    runIo {
                                        val c = withContext(Dispatchers.IO) {
                                            NemoClient.openAt(
                                                vaultDir.absolutePath,
                                                passphrase,
                                                deviceVaultSecret(vaultDir.absolutePath),
                                            )
                                        }
                                        client = c
                                        // Register the single sync owner before publishing,
                                        // so SyncService never sees a client without a store.
                                        VaultStores.getOrCreate(vaultDir, c).also { it.client = c }
                                        publishClient(c)
                                        fingerprint = withContext(Dispatchers.IO) { c.fingerprint() }
                                        withContext(Dispatchers.IO) { reloadRoster(c) }
                                        val inbox = withContext(Dispatchers.IO) { c.inbox() }
                                        applyIncoming(
                                            messages,
                                            inbox,
                                            outgoing,
                                            outgoingStatus,
                                            ackedUpTo = { id ->
                                                runCatching { c.tryAckedUpto(id) }.getOrNull() ?: 0UL
                                            },
                                            readUpTo = { id ->
                                                if (!readReceipts) {
                                                    0UL
                                                } else {
                                                    runCatching { c.tryReadUpto(id) }.getOrNull() ?: 0UL
                                                }
                                            },
                                        )
                                        VaultStores.findByClient(c)
                                            ?.seed(inbox, contacts.toMap(), groups.toMap())
                                        loadUnreadAfterInbox(vaultDir, messages, lastRead)
                                        // A never-connected vault has no privacy mode yet;
                                        // that must not block unlock — it just means the
                                        // home server step is still pending.
                                        val privacy = withContext(Dispatchers.IO) {
                                            runCatching { c.privacyMode() }
                                        }
                                        privacyMode = privacy.getOrDefault("normal")
                                        registered = privacy.isSuccess
                                        // Settings must offer the server in use: connecting
                                        // to any other address moves the account.
                                        homeUrl = withContext(Dispatchers.IO) {
                                            runCatching { c.homeUrl() }
                                        }.getOrDefault(homeUrl)
                                        phase = Phase.Home
                                    }
                                }
                            }
                            OnboardScaffold(
                                headline = "Welcome back",
                                footer = {
                                    TextButton(onClick = { confirmWipe = true }) {
                                        Text("Create a new identity")
                                    }
                                },
                            ) {
                                PassField(
                                    label = "Passphrase",
                                    value = passphrase,
                                    onChange = { passphrase = it },
                                    onSubmit = unlock,
                                )
                                Spacer(Modifier.height(20.dp))
                                Button(
                                    enabled = !busy,
                                    modifier = Modifier.fillMaxWidth().height(52.dp),
                                    onClick = unlock,
                                    shape = RoundedCornerShape(14.dp),
                                ) {
                                    if (busy) {
                                        CircularProgressIndicator(Modifier.size(22.dp))
                                    } else {
                                        Text("Unlock")
                                    }
                                }
                            }
                            if (confirmWipe) {
                                AlertDialog(
                                    onDismissRequest = { confirmWipe = false },
                                    title = { Text("Replace this identity?") },
                                    text = {
                                        Text(
                                            "This deletes the keys and history on this pane permanently. " +
                                                "There is no recovery. Contacts must add the new identity again.",
                                        )
                                    },
                                    confirmButton = {
                                        TextButton(
                                            onClick = {
                                                confirmWipe = false
                                                wipeVaultDir(vaultDir)
                                                VaultStores.remove(vaultDir)
                                                client = null
                                                publishClient(null)
                                                mnemonic = null
                                                fingerprint = ""
                                                registered = false
                                                messages.clear()
                                                contacts.clear()
                                                groups.clear()
                                                outgoing.clear()
                                                outgoingStatus.clear()
                                                lastRead.clear()
                                                passphrase = ""
                                                confirm = ""
                                                phase = Phase.Create
                                            },
                                        ) { Text("Delete and create new") }
                                    },
                                    dismissButton = {
                                        TextButton(onClick = { confirmWipe = false }) { Text("Cancel") }
                                    },
                                )
                            }
                        }
                        Phase.Mnemonic -> {
                            val words = (mnemonic ?: "").trim().split(Regex("\\s+")).filter { it.isNotEmpty() }
                            val chipBg = MaterialTheme.colorScheme.surface.copy(
                                alpha = if (nemoDarkTheme()) 0.55f else 0.72f,
                            )
                            OnboardScaffold(
                                headline = "Revocation phrase",
                                footnote = "Write it down offline. It revokes this identity — it cannot unlock or restore anything.",
                            ) {
                                SelectionContainer {
                                    Column(
                                        Modifier.fillMaxWidth(),
                                        verticalArrangement = Arrangement.spacedBy(4.dp),
                                    ) {
                                        words.chunked(3).forEachIndexed { rowIdx, rowWords ->
                                            Row(
                                                Modifier.fillMaxWidth(),
                                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                                            ) {
                                                rowWords.forEachIndexed { colIdx, word ->
                                                    val index = rowIdx * 3 + colIdx + 1
                                                    // Fixed height + fixed-width number slot: every chip
                                                    // measures the same, so long words can never
                                                    // stagger the row (see the wrapped "business" chip).
                                                    Row(
                                                        modifier = Modifier
                                                            .weight(1f)
                                                            .height(34.dp)
                                                            .clip(RoundedCornerShape(10.dp))
                                                            .background(chipBg)
                                                            .padding(horizontal = 6.dp),
                                                        verticalAlignment = Alignment.CenterVertically,
                                                    ) {
                                                        Text(
                                                            "$index",
                                                            style = MaterialTheme.typography.bodySmall,
                                                            fontFamily = FontFamily.Monospace,
                                                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                                                            textAlign = TextAlign.End,
                                                            maxLines = 1,
                                                            modifier = Modifier.width(16.dp),
                                                        )
                                                        Spacer(Modifier.width(6.dp))
                                                        Text(
                                                            word,
                                                            style = MaterialTheme.typography.bodySmall,
                                                            fontFamily = FontFamily.Monospace,
                                                            color = MaterialTheme.colorScheme.onSurface,
                                                            maxLines = 1,
                                                            softWrap = false,
                                                            overflow = TextOverflow.Ellipsis,
                                                            modifier = Modifier.weight(1f),
                                                        )
                                                    }
                                                }
                                                repeat(3 - rowWords.size) {
                                                    Spacer(Modifier.weight(1f))
                                                }
                                            }
                                        }
                                    }
                                }
                                Spacer(Modifier.height(8.dp))
                                TextButton(
                                    modifier = Modifier.fillMaxWidth(),
                                    onClick = {
                                        val phrase = mnemonic.orEmpty()
                                        if (phrase.isNotEmpty()) {
                                            copyToClipboard(phrase)
                                            scope.launch { snackbar.showNow("Copied") }
                                        }
                                    },
                                ) { Text("Copy phrase") }
                                Spacer(Modifier.height(4.dp))
                                Button(
                                    modifier = Modifier.fillMaxWidth().height(52.dp),
                                    onClick = {
                                        runIo {
                                            val c = client ?: return@runIo
                                            fingerprint = withContext(Dispatchers.IO) { c.fingerprint() }
                                            phase = Phase.Connect
                                        }
                                    },
                                    shape = RoundedCornerShape(14.dp),
                                ) { Text("I wrote it down") }
                            }
                        }
                        Phase.Connect -> {
                            val skip = { phase = Phase.Home }
                            NemoBackHandler(enabled = true, onBack = skip)
                            ConnectPage(homeUrl, busy, onConnect = { connectTo(it) }, onSkip = skip)
                        }
                        Phase.Home -> {
                            val c = client
                            val belowBar = callBarAbove(call, callStage)
                            val callStore = store?.takeIf { registered && privacyMode != "maximum" && call == null }
                            val pickFile = rememberPickFile { path ->
                                val chat = selected ?: return@rememberPickFile
                                attachFilePath(c, chat, path, messages, outgoing, outgoingStatus, snackbar, scope)
                            }
                            val saveFile = rememberSaveFile { ok ->
                                if (ok) {
                                    scope.launch { snackbar.showNow("Saved") }
                                }
                            }
                            // Hoisted here so the AnimatedContent below stays pure (minting must not
                            // replay for both children mid-transition).
                            val known = messages.asSequence().map { it.convId }.toSet().size
                            val link = rememberShareLink(c, shown = registered && side.showsCode, homeUrl, known)
                            val timer = rememberTimer(c, selected?.id, messages)
                            val openGroup = detailsFor?.takeIf { groups.containsKey(it) }
                            val joined = groupViews[openGroup]?.others
                            val members = rememberGroupMembers(c, openGroup, membersChanged, admittedJoins.size, joined)
                            val runIoFn: (suspend () -> Unit) -> Unit = { block -> runIo(block) }
                            val markOutgoingFn: (DisplayRow) -> Unit = { markOutgoing(it) }
                            BoxWithConstraints(belowBar.fillMaxSize()) {
                                val split = maxWidth >= TWO_PANES
                                val roomy = maxWidth >= THREE_PANES
                                val chat = selected
                                val chatList = chats()
                                val detailsOpen = chat != null && detailsFor == chat.id
                                // System / edge-swipe back: settings -> chat settings -> chat list -> leave app.
                                NemoBackHandler(enabled = side != Side.List || selected != null) {
                                    when {
                                        side != Side.List -> side = Side.List
                                        detailsOpen -> detailsFor = null
                                        else -> selected = null
                                    }
                                }
                                val settingsPane: @Composable (Modifier) -> Unit = { pane ->
                                    SettingsPanel(
                                        state = SettingsState(
                                            registered = registered,
                                            homeUrl = homeUrl,
                                            shareUri = link.uri,
                                            shareFailed = link.failed,
                                            fingerprint = fingerprint,
                                            privacyMode = privacyMode,
                                            readReceipts = readReceipts,
                                            notifyMode = notifyMode,
                                            notificationsAllowed = notificationsAllowed,
                                            busy = busy,
                                        ),
                                        actions = SettingsActions(
                                            onBack = { side = Side.List },
                                            onConnect = { connectTo(it) },
                                            onFirstConnect = { phase = Phase.Connect },
                                            onCopyLink = {
                                                // Its own link: the code on screen can add someone else.
                                                runIo {
                                                    val uri = withContext(Dispatchers.IO) { c?.mintShareUri().orEmpty() }
                                                    if (uri.isEmpty()) return@runIo
                                                    copyToClipboard(uri)
                                                    notice("Link copied. It adds one person and works for 30 minutes.")
                                                }
                                            },
                                            onRetryLink = { link.attempt++ },
                                            onPrivacyMode = { mode ->
                                                runIo {
                                                    withContext(Dispatchers.IO) { c?.setPrivacyMode(mode) }
                                                    if (c != null) store?.syncCall(c)
                                                    privacyMode = mode
                                                }
                                            },
                                            onReadReceipts = { enabled ->
                                                saveReadReceiptsEnabled(enabled)
                                                readReceipts = enabled
                                            },
                                            onNotifyMode = { mode ->
                                                pendingNotify = mode
                                                ensureNotifications()
                                            },
                                            onOpenSystemSettings = { openSystemNotificationSettings() },
                                        ),
                                        beside = split,
                                        modifier = pane,
                                    )
                                }
                                val listPane: @Composable (Modifier) -> Unit = { pane ->
                                    ChatListPane(
                                        label = label,
                                        chats = chatList,
                                        messages = messages,
                                        lastRead = lastRead,
                                        selectedId = chat?.id?.takeIf { split },
                                        modifier = pane,
                                        onSelect = { selected = it },
                                        onSettings = { side = Side.Settings },
                                        onNewChat = {
                                            invite = ""
                                            side = Side.NewChat
                                        },
                                        onNewGroup = { side = Side.NewGroup },
                                        listState = listState,
                                        faces = faces,
                                        callId = call?.id,
                                        showConnectBanner = !registered,
                                        onConnect = { phase = Phase.Connect },
                                    )
                                }
                                val newChatPane: @Composable (Modifier) -> Unit = { pane ->
                                    NewChatPanel(
                                        state = AddState(link.uri, link.failed, contacts, invite, busy),
                                        actions = NewChatActions(
                                            onBack = { side = Side.List },
                                            onRetryLink = { link.attempt++ },
                                            onRead = { text -> readLink(text, fingerprint) { c!!.previewContact(it) } },
                                            onUnusable = { notice(it) },
                                            onPerson = { uri, name ->
                                                runIo {
                                                    val peer = withContext(Dispatchers.IO) { c?.addContact(uri, name) } ?: return@runIo
                                                    contacts[peer] = name
                                                    selected = ChatTarget(peer, name, false)
                                                    side = Side.List
                                                }
                                            },
                                            onInvite = { invite = it },
                                            onLetIn = { request ->
                                                runIo {
                                                    withContext(Dispatchers.IO) { c?.admitJoin(request) }
                                                    membersChanged++
                                                    side = Side.List
                                                    notice("Added to the group")
                                                }
                                            },
                                            onJoin = { from ->
                                                runIo {
                                                    val nemo = c ?: return@runIo
                                                    val request = withContext(Dispatchers.IO) { nemo.joinRequestFor(invite) }
                                                    invite = request
                                                    if (from == null) {
                                                        copyToClipboard(request)
                                                        notice("Join request copied. Send it to the person who invited you.")
                                                    } else {
                                                        val row = withContext(Dispatchers.IO) { nemo.sendText(from, request) }
                                                        messages.add(row)
                                                        markOutgoing(row)
                                                        selected = ChatTarget(from, contacts.nameOf(from), false)
                                                    }
                                                    side = Side.List
                                                }
                                            },
                                        ),
                                        beside = split,
                                        modifier = pane,
                                    )
                                }
                                val newGroupPane: @Composable (Modifier) -> Unit = { pane ->
                                    NewGroupPanel(contacts, busy, onBack = { side = Side.List }, modifier = pane) { name, people ->
                                        runIo {
                                            val nemo = c ?: return@runIo
                                            val id = withContext(Dispatchers.IO) { nemo.createGroup(name) }
                                            groups[id] = name
                                            selected = ChatTarget(id, name, true)
                                            side = Side.List
                                            // The group stays when an invite fails: its settings can send another.
                                            showInvites(withContext(Dispatchers.IO) { nemo.inviteToGroup(id, people) })
                                        }
                                    }
                                }
                                val threadPane: @Composable (ChatTarget, Modifier) -> Unit = { target, rise ->
                                    ActiveChatThread(
                                        callId = call?.id,
                                        faces = faces,
                                        rise = rise,
                                        c = c,
                                        callStore = callStore,
                                        target = target,
                                        messages = messages,
                                        outgoing = outgoing,
                                        outgoingStatus = outgoingStatus,
                                        draft = draft,
                                        onDraft = { draft = it },
                                        showBack = !split,
                                        onBack = { selected = null },
                                        timer = timer,
                                        onDetails = { detailsFor = if (detailsOpen) null else target.id },
                                        scope = scope,
                                        snackbar = snackbar,
                                        runIo = runIoFn,
                                        onMarkOutgoing = markOutgoingFn,
                                        saveFile = saveFile,
                                        lastRead = lastRead,
                                        vaultDir = vaultDir,
                                        readReceiptsEnabled = readReceipts,
                                        isForeground = isForeground,
                                        acceptedInvites = acceptedInvites,
                                        admittedJoins = admittedJoins,
                                        myGroups = groups.keys,
                                        onAcceptFallback = ::acceptFallback,
                                        contacts = contacts,
                                        groupViews = groupViews,
                                    )
                                }
                                val detailsPane: @Composable (ChatTarget, Modifier) -> Unit = { target, pane ->
                                    val id = target.id
                                    ChatDetails(
                                        state = ChatDetailsState(
                                            id = id,
                                            title = target.title,
                                            isGroup = target.isGroup,
                                            nickname = contacts[id].orEmpty(),
                                            timer = timer,
                                            members = members,
                                            contacts = contacts,
                                            busy = busy,
                                        ),
                                        actions = ChatDetailsActions(
                                            onClose = { detailsFor = null },
                                            onNickname = { name ->
                                                runIo {
                                                    withContext(Dispatchers.IO) { c?.setNickname(id, name) }
                                                    if (name.isEmpty()) contacts.remove(id) else contacts[id] = name
                                                    if (selected?.id == id) selected = target.copy(title = name.ifBlank { shortId(id) })
                                                    notice("Contact name saved")
                                                }
                                            },
                                            onTimer = { seconds ->
                                                runIo {
                                                    val row = withContext(Dispatchers.IO) { c?.setDisappear(id, seconds) } ?: return@runIo
                                                    messages.add(row)
                                                    markOutgoing(row)
                                                }
                                            },
                                            onInvite = { people ->
                                                runIo {
                                                    val nemo = c ?: return@runIo
                                                    showInvites(withContext(Dispatchers.IO) { nemo.inviteToGroup(id, people) })
                                                }
                                            },
                                            onCopyInvite = {
                                                runIo {
                                                    copyToClipboard(withContext(Dispatchers.IO) { c?.mintGroupInvite(id).orEmpty() })
                                                    notice("Invite link copied")
                                                }
                                            },
                                            onRemove = { member ->
                                                runIo {
                                                    try {
                                                        withContext(Dispatchers.IO) { c?.removeGroupMember(id, member.credentialId) }
                                                    } finally {
                                                        membersChanged++
                                                    }
                                                    notice("${memberName(member)} was removed")
                                                }
                                            },
                                        ),
                                        beside = split,
                                        modifier = pane,
                                    )
                                }
                                if (split) {
                                    Row(Modifier.fillMaxSize()) {
                                        // Panels take the place of the list, so the chat stays in view.
                                        Crossfade(
                                            targetState = side,
                                            animationSpec = tween(THREAD_FADE_MS),
                                            label = "side",
                                            modifier = Modifier.width(SIDE_PANE).fillMaxHeight(),
                                        ) { shown ->
                                            when (shown) {
                                                Side.List -> listPane(Modifier.fillMaxSize())
                                                Side.Settings -> settingsPane(Modifier.fillMaxSize())
                                                Side.NewChat -> newChatPane(Modifier.fillMaxSize())
                                                Side.NewGroup -> newGroupPane(Modifier.fillMaxSize())
                                            }
                                        }
                                        VerticalDivider()
                                        // Split pane: crossfade only, the list never moves.
                                        AnimatedContent(
                                            targetState = PhoneScreen(Side.List, chat = chat, details = detailsOpen && !roomy),
                                            transitionSpec = { fadeIn(tween(THREAD_FADE_MS)) togetherWith fadeOut(tween(THREAD_FADE_MS)) },
                                            contentKey = { it.key },
                                            label = "thread",
                                            modifier = Modifier.weight(1f).fillMaxHeight(),
                                        ) { shown ->
                                            when {
                                                shown.chat == null -> NoChat()
                                                shown.details -> detailsPane(shown.chat, Modifier.fillMaxSize())
                                                else -> threadPane(shown.chat, Modifier)
                                            }
                                        }
                                        if (chat != null && detailsOpen && roomy) {
                                            VerticalDivider()
                                            detailsPane(chat, Modifier.width(SIDE_PANE).fillMaxHeight())
                                        }
                                    }
                                } else {
                                    val screen = PhoneScreen(side, chat, detailsOpen)
                                    val move = rememberChatMove(screen)
                                    // Phone: a chat opens over the list. Every other screen slides in from the right.
                                    AnimatedContent(
                                        targetState = screen,
                                        modifier = Modifier.fillMaxSize(),
                                        transitionSpec = {
                                            move?.let { return@AnimatedContent it.screens() }
                                            val forward = targetState.depth > initialState.depth
                                            val next = if (forward) push(from = 4, to = -8) else push(from = -8, to = 4)
                                            next.using(SizeTransform(clip = false))
                                        },
                                        contentKey = { it.key },
                                        label = "phone",
                                    ) { shown ->
                                        when {
                                            shown.side == Side.Settings -> settingsPane(Modifier.fillMaxSize())
                                            shown.side == Side.NewChat -> newChatPane(Modifier.fillMaxSize())
                                            shown.side == Side.NewGroup -> newGroupPane(Modifier.fillMaxSize())
                                            shown.chat == null -> listPane(Modifier.fillMaxSize())
                                            shown.details -> detailsPane(shown.chat, Modifier.fillMaxSize())
                                            else -> threadPane(shown.chat, risingMessages(move))
                                        }
                                    }
                                    FaceFlight(move, faces)
                                }
                            }
                        }
                    }
                }
            }
            val detailsOpen = detailsFor != null && detailsFor == selected?.id
            CallLayer(call, callStage, detailsOpen)
            MessageBar(snackbar, atHome = phase == Phase.Home, detailsOpen)
        }
    }
}

private fun sendChat(
    client: NemoClient?,
    chat: ChatTarget,
    draft: String,
    messages: MutableList<DisplayRow>,
    outgoing: MutableMap<String, Boolean>,
    outgoingStatus: MutableMap<String, OutgoingStatus>,
    scope: CoroutineScope,
    snackbar: SnackbarHostState,
    clear: () -> Unit,
    replyTo: ULong = 0UL,
) {
    val text = draft.trim()
    if (text.isEmpty()) return
    if (isOverTextLimit(text)) {
        scope.launch {
            snackbar.showNow("Message is too long — keep it under 8192 bytes.")
        }
        return
    }
    clear()
    val localId = newLocalId()
    val pending = optimisticTextRow(chat.id, text, localId, replyTo)
    messages.add(pending)
    outgoing[localId] = true
    outgoingStatus[localId] = OutgoingStatus.Pending
    scope.launch {
        try {
            val row = withContext(Dispatchers.IO) {
                if (chat.isGroup) {
                    if (replyTo != 0UL) {
                        client?.sendGroupTextWithReply(chat.id, text, replyTo)
                    } else {
                        client?.sendGroupText(chat.id, text)
                    }
                } else {
                    if (replyTo != 0UL) {
                        client?.sendTextWithReply(chat.id, text, replyTo)
                    } else {
                        client?.sendText(chat.id, text)
                    }
                }
            } ?: throw IllegalStateException("Send failed")
            val idx = messages.indexOfFirst { it.fetchToken == localId }
            if (idx >= 0) {
                messages[idx] = row.copy(fetchToken = localId)
            }
            // Drop a duplicate if fetch raced in the same seq without the local key.
            val dupes = messages.withIndex().filter { (i, m) ->
                i != idx && sameStoredRow(m, row) && !m.fetchToken.startsWith("local:")
            }.map { it.index }.sortedDescending()
            for (i in dupes) messages.removeAt(i)
            // Network send finished: single ✓ (Sent). The second tick (✓✓)
            // arrives only via a real peer protocol_ack (see applyIncoming).
            outgoingStatus[localId] = OutgoingStatus.Sent
        } catch (e: Throwable) {
            outgoingStatus[localId] = OutgoingStatus.Failed
            snackbar.showNow(e.message ?: e.toString())
        }
    }
}

private fun attachFilePath(
    client: NemoClient?,
    chat: ChatTarget,
    path: String,
    messages: MutableList<DisplayRow>,
    outgoing: MutableMap<String, Boolean>,
    outgoingStatus: MutableMap<String, OutgoingStatus>,
    snackbar: SnackbarHostState,
    scope: CoroutineScope,
) {
    val f = File(path)
    if (!f.isFile) {
        scope.launch { snackbar.showNow("File not found") }
        return
    }
    val bytes = try {
        f.readBytes()
    } catch (e: Throwable) {
        scope.launch { snackbar.showNow(e.message ?: e.toString()) }
        return
    }
    val localId = newLocalId()
    val pending = optimisticFileRow(chat.id, f.name, bytes, localId)
    messages.add(pending)
    outgoing[localId] = true
    outgoingStatus[localId] = OutgoingStatus.Pending
    scope.launch {
        try {
            val row = withContext(Dispatchers.IO) {
                if (chat.isGroup) {
                    client?.sendGroupFile(chat.id, f.name, "application/octet-stream", bytes)
                } else {
                    client?.sendFile(chat.id, f.name, "application/octet-stream", bytes)
                }
            } ?: throw IllegalStateException("Send failed")
            val idx = messages.indexOfFirst { it.fetchToken == localId }
            if (idx >= 0) {
                messages[idx] = row.copy(fetchToken = localId)
            }
            val dupes = messages.withIndex().filter { (i, m) ->
                i != idx && sameStoredRow(m, row) && !m.fetchToken.startsWith("local:")
            }.map { it.index }.sortedDescending()
            for (i in dupes) messages.removeAt(i)
            // Single ✓ (Sent); ✓✓ comes only via peer protocol_ack.
            outgoingStatus[localId] = OutgoingStatus.Sent
            snackbar.showNow("Sent ${f.name}")
        } catch (e: Throwable) {
            outgoingStatus[localId] = OutgoingStatus.Failed
            snackbar.showNow(e.message ?: e.toString())
        }
    }
}

@Composable
internal fun OnboardScaffold(
    headline: String,
    footnote: String? = null,
    footer: (@Composable () -> Unit)? = null,
    content: @Composable () -> Unit,
) {
    val atmosphere = Brush.verticalGradient(colors = LocalNemoPalette.current.onboardGradient)
    val brandEnter = remember { Animatable(0f) }
    LaunchedEffect(Unit) {
        brandEnter.animateTo(
            targetValue = 1f,
            animationSpec = tween(durationMillis = 420, easing = FastOutSlowInEasing),
        )
    }
    val t = brandEnter.value
    Box(
        Modifier
            .fillMaxSize()
            .background(atmosphere)
            .statusBarsPadding()
            .navigationBarsPadding(),
    ) {
        Column(
            Modifier
                .align(Alignment.TopCenter)
                .widthIn(max = 420.dp)
                .fillMaxSize()
                .padding(horizontal = 28.dp, vertical = 20.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Spacer(Modifier.height(28.dp))
            Column(
                Modifier.graphicsLayer {
                    alpha = t
                    scaleX = 0.92f + 0.08f * t
                    scaleY = 0.92f + 0.08f * t
                },
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                NemoBrandMark(Modifier.size(112.dp))
                Spacer(Modifier.height(14.dp))
                Text(
                    "Nemo",
                    style = MaterialTheme.typography.headlineLarge,
                    fontWeight = FontWeight.SemiBold,
                    color = MaterialTheme.colorScheme.onBackground,
                )
            }
            Spacer(Modifier.height(36.dp))
            Text(
                headline,
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.SemiBold,
                textAlign = TextAlign.Center,
                color = MaterialTheme.colorScheme.onBackground,
            )
            Spacer(Modifier.height(18.dp))
            content()
            if (!footnote.isNullOrBlank()) {
                Spacer(Modifier.height(14.dp))
                Text(
                    footnote,
                    style = MaterialTheme.typography.bodySmall,
                    textAlign = TextAlign.Center,
                    color = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.9f),
                    modifier = Modifier.padding(horizontal = 8.dp),
                )
            }
            Spacer(Modifier.weight(1f))
            if (footer != null) {
                footer()
                Spacer(Modifier.height(8.dp))
            }
        }
    }
}

@Composable
private fun AddMenuItem(text: String, icon: ImageVector, onClick: () -> Unit) {
    DropdownMenuItem(
        text = { Text(text) },
        leadingIcon = { Icon(icon, contentDescription = null, tint = MaterialTheme.colorScheme.primary) },
        onClick = onClick,
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ChatListPane(
    label: String,
    chats: List<ChatTarget>,
    messages: List<DisplayRow>,
    selectedId: String?,
    modifier: Modifier,
    onSelect: (ChatTarget) -> Unit,
    onSettings: () -> Unit,
    onNewChat: () -> Unit,
    onNewGroup: () -> Unit,
    listState: LazyListState,
    faces: Faces,
    callId: String?,
    showConnectBanner: Boolean = false,
    onConnect: () -> Unit = {},
    lastRead: Map<String, ULong> = emptyMap(),
) {
    val palette = LocalNemoPalette.current
    val listBg = if (palette.dark) palette.chat else palette.list
    Scaffold(
        modifier = modifier,
        containerColor = listBg,
        topBar = {
            CenterAlignedTopAppBar(
                navigationIcon = {
                    NemoBrandMark(
                        Modifier
                            .padding(start = 12.dp)
                            .size(28.dp),
                    )
                },
                title = {
                    Column(horizontalAlignment = Alignment.CenterHorizontally) {
                        Text("Chats", fontWeight = FontWeight.SemiBold)
                        if (label != "Nemo") {
                            Text(
                                label,
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                },
                colors = TopAppBarDefaults.topAppBarColors(
                    containerColor = listBg,
                    scrolledContainerColor = listBg,
                ),
                actions = {
                    IconButton(onClick = onSettings) {
                        Icon(Icons.Filled.Settings, contentDescription = "Settings")
                    }
                },
            )
        },
        floatingActionButton = {
            // Nothing can be added without a server.
            var menu by remember { mutableStateOf(false) }
            Box {
                FloatingActionButton(
                    onClick = { if (showConnectBanner) onConnect() else menu = true },
                    containerColor = MaterialTheme.colorScheme.primary,
                    contentColor = MaterialTheme.colorScheme.onPrimary,
                ) {
                    Icon(Icons.Filled.Add, contentDescription = "Add")
                }
                DropdownMenu(
                    expanded = menu,
                    onDismissRequest = { menu = false },
                    containerColor = MaterialTheme.colorScheme.surface,
                    tonalElevation = 0.dp,
                    shadowElevation = 8.dp,
                ) {
                    AddMenuItem("New chat", Icons.Filled.PersonAdd, onNewChat)
                    AddMenuItem("New group", Icons.Filled.Group, onNewGroup)
                }
            }
        },
    ) { padding ->
        Column(Modifier.fillMaxSize().padding(padding)) {
            if (showConnectBanner) {
                NotConnectedBanner(
                    onConnect = onConnect,
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                )
            }
            if (chats.isEmpty()) {
                Column(
                    Modifier
                        .weight(1f)
                        .fillMaxWidth()
                        .padding(horizontal = 32.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.Center,
                ) {
                    NemoBrandMark(Modifier.size(72.dp))
                    Spacer(Modifier.height(16.dp))
                    Text(
                        "No conversations yet",
                        style = MaterialTheme.typography.titleLarge,
                        fontWeight = FontWeight.SemiBold,
                        textAlign = TextAlign.Center,
                    )
                    Spacer(Modifier.height(24.dp))
                    Button(
                        onClick = if (showConnectBanner) onConnect else onNewChat,
                        modifier = Modifier.height(48.dp),
                        shape = RoundedCornerShape(14.dp),
                    ) { Text("New chat") }
                }
            } else {
                val rows = foldCalls(messages, callId)
                // A chat that moves to the top would end up above the edge of a list that is at its top.
                LaunchedEffect(chats.first().id) {
                    if (listState.firstVisibleItemIndex <= 1 && !listState.isScrollInProgress) listState.requestScrollToItem(0)
                }
                LazyColumn(Modifier.weight(1f).fillMaxWidth(), state = listState) {
                    itemsIndexed(chats, key = { _, chat -> chat.id }) { i, chat ->
                        val last = lastBubble(rows, chat.id)
                        ChatRow(
                            // The one that moves up passes over the others.
                            modifier = Modifier
                                .zIndex(if (i == 0) 1f else 0f)
                                .animateItem(tween(180), tween(LIST_MOVE_MS, easing = TravelEasing), tween(180))
                                .background(listBg),
                            face = faces.listFace(chat.id),
                            chat = chat,
                            preview = last?.let { previewLine(it) } ?: "No messages yet",
                            time = last?.let { formatTime(it.sentAt) }.orEmpty(),
                            selected = chat.id == selectedId,
                            unread = unreadCount(chat.id, rows, lastRead),
                            onClick = { onSelect(chat) },
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun NotConnectedBanner(onConnect: () -> Unit, modifier: Modifier = Modifier) {
    Surface(
        modifier = modifier,
        shape = RoundedCornerShape(14.dp),
        color = MaterialTheme.colorScheme.primaryContainer,
    ) {
        Row(
            Modifier.padding(horizontal = 14.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(
                Icons.Filled.CloudOff,
                contentDescription = null,
                tint = MaterialTheme.colorScheme.onPrimaryContainer,
            )
            Spacer(Modifier.width(12.dp))
            Text(
                "Not connected",
                Modifier.weight(1f),
                fontWeight = FontWeight.SemiBold,
                color = MaterialTheme.colorScheme.onPrimaryContainer,
            )
            TextButton(onClick = onConnect) { Text("Connect") }
        }
    }
}

@Composable
private fun ChatRow(
    chat: ChatTarget,
    preview: String,
    time: String,
    selected: Boolean,
    onClick: () -> Unit,
    unread: Int = 0,
    modifier: Modifier = Modifier,
    face: Modifier = Modifier,
) {
    val bg = when {
        selected -> MaterialTheme.colorScheme.primaryContainer.copy(alpha = 0.55f)
        else -> Color.Transparent
    }
    val hairline = MaterialTheme.colorScheme.outline.copy(alpha = 0.35f)
    val hasUnread = unread > 0
    Column(modifier.fillMaxWidth().background(bg)) {
        Row(
            Modifier
                .fillMaxWidth()
                .clickable(onClick = onClick)
                .padding(horizontal = 16.dp, vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(face) { Avatar(chat.title, chat.isGroup, size = LIST_FACE) }
            Spacer(Modifier.width(14.dp))
            Column(Modifier.weight(1f)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        chat.title,
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = if (hasUnread) FontWeight.Bold else null,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    if (time.isNotEmpty()) {
                        Text(
                            time,
                            style = MaterialTheme.typography.labelSmall,
                            color = if (selected || hasUnread) {
                                MaterialTheme.colorScheme.primary
                            } else {
                                MaterialTheme.colorScheme.onSurfaceVariant
                            },
                            fontWeight = if (hasUnread) FontWeight.Bold else null,
                        )
                    }
                }
                Spacer(Modifier.height(2.dp))
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Crossfade(preview, Modifier.weight(1f), tween(220), label = "preview") { text ->
                        Text(
                            text,
                            style = MaterialTheme.typography.bodyMedium,
                            color = if (hasUnread) {
                                MaterialTheme.colorScheme.onSurface
                            } else {
                                MaterialTheme.colorScheme.onSurfaceVariant
                            },
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    AnimatedVisibility(
                        visible = hasUnread,
                        enter = scaleIn(spring(Spring.DampingRatioMediumBouncy, Spring.StiffnessMedium)),
                        exit = fadeOut(tween(120)),
                    ) {
                        val count = remember { intArrayOf(unread) }
                        if (hasUnread) count[0] = unread
                        Box(Modifier.padding(start = 8.dp)) { UnreadBadge(count = count[0], convId = chat.id) }
                    }
                }
            }
        }
        Box(
            Modifier
                .fillMaxWidth()
                .padding(start = 78.dp)
                .height(1.dp)
                .background(hairline),
        )
    }
}

@Composable
private fun UnreadBadge(count: Int, convId: String) {
    val label = if (count > 99) "99+" else count.toString()
    Box(
        modifier = Modifier
            .heightIn(min = 20.dp)
            .widthIn(min = 20.dp)
            .clip(RoundedCornerShape(10.dp))
            .background(MaterialTheme.colorScheme.primary)
            .padding(horizontal = 7.dp, vertical = 2.dp)
            .testTag("unread-$convId"),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            label,
            style = MaterialTheme.typography.labelSmall,
            fontWeight = FontWeight.Bold,
            color = MaterialTheme.colorScheme.onPrimary,
            maxLines = 1,
        )
    }
}

@Composable
private fun UnreadMarker() {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 8.dp)
            .testTag("unread-marker"),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            Modifier
                .weight(1f)
                .height(1.dp)
                .background(MaterialTheme.colorScheme.primary.copy(alpha = 0.5f)),
        )
        Surface(
            shape = RoundedCornerShape(12.dp),
            color = MaterialTheme.colorScheme.primaryContainer,
            modifier = Modifier.padding(horizontal = 8.dp),
        ) {
            Text(
                "Unread messages",
                style = MaterialTheme.typography.labelSmall,
                fontWeight = FontWeight.SemiBold,
                color = MaterialTheme.colorScheme.onPrimaryContainer,
                modifier = Modifier.padding(horizontal = 10.dp, vertical = 4.dp),
                maxLines = 1,
            )
        }
        Box(
            Modifier
                .weight(1f)
                .height(1.dp)
                .background(MaterialTheme.colorScheme.primary.copy(alpha = 0.5f)),
        )
    }
}

@Composable
private fun JumpLatestButton(count: Int, modifier: Modifier = Modifier, onClick: () -> Unit) {
    Surface(
        onClick = onClick,
        shape = RoundedCornerShape(20.dp),
        color = MaterialTheme.colorScheme.primaryContainer,
        shadowElevation = 4.dp,
        modifier = modifier.testTag("jump-latest"),
    ) {
        Row(
            Modifier.padding(horizontal = 14.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(
                Icons.Filled.ArrowDownward,
                contentDescription = "Jump to new messages",
                tint = MaterialTheme.colorScheme.onPrimaryContainer,
                modifier = Modifier.size(18.dp),
            )
            Spacer(Modifier.width(6.dp))
            Text(
                if (count > 99) "99+ new" else "$count new",
                style = MaterialTheme.typography.labelLarge,
                fontWeight = FontWeight.SemiBold,
                color = MaterialTheme.colorScheme.onPrimaryContainer,
                maxLines = 1,
            )
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ChatThread(
    chat: ChatTarget,
    messages: List<DisplayRow>,
    outgoing: Map<String, Boolean>,
    outgoingStatus: Map<String, OutgoingStatus>,
    draft: String,
    onDraft: (String) -> Unit,
    showBack: Boolean,
    onBack: () -> Unit,
    timer: ULong,
    onDetails: () -> Unit,
    onSend: () -> Unit,
    onAttach: () -> Unit,
    onCall: (() -> Unit)?,
    onDelete: (DisplayRow) -> Unit,
    onSave: (DisplayRow) -> Unit,
    entryMarks: Map<String, ULong> = emptyMap(),
    readMarks: Map<String, ULong> = emptyMap(),
    onVisibleRead: (Map<String, ULong>) -> Unit = {},
    onAdmitJoin: ((DisplayRow) -> Unit)? = null,
    onAcceptInvite: ((DisplayRow) -> Unit)? = null,
    cardState: (DisplayRow) -> CardState = { CardState() },
    showSenderNames: Boolean = false,
    foreground: Boolean = true,
    replyTo: DisplayRow? = null,
    onClearReply: () -> Unit = {},
    onReply: (DisplayRow) -> Unit = {},
    onPillClick: (DisplayRow, String) -> Unit = { _, _ -> },
    onPillLongClick: (DisplayRow) -> Unit = { _ -> },
    contacts: Map<String, String> = emptyMap(),
    onCopy: (DisplayRow) -> Unit = {},
    onQuickReact: (DisplayRow, EmojiJump) -> Unit = { _, _ -> },
    readReceiptsEnabled: Boolean = true,
    onSeenBy: (DisplayRow) -> Unit = {},
    callId: String?,
    faces: Faces,
    rise: Modifier,
    jump: EmojiJump?,
    onJumpEnd: () -> Unit,
    leaving: Set<String>,
) {
    val listState = rememberLazyListState()
    val scope = rememberCoroutineScope()
    val palette = LocalNemoPalette.current
    val dark = palette.dark
    val wallpaper = palette.chat
    val draftBytes = draftByteSize(draft)
    val overLimit = draftBytes > TEXT_MAX_BYTES
    val canSend = draft.isNotBlank() && !overLimit
    val sendScale by animateFloatAsState(
        targetValue = if (canSend) 1f else 0.88f,
        animationSpec = spring(dampingRatio = Spring.DampingRatioMediumBouncy, stiffness = Spring.StiffnessMediumLow),
        label = "sendScale",
    )
    val lastKey = messages.lastOrNull()?.let { messageListKey(it) }
    val knownKeys = remember(chat.id) { mutableSetOf<String>() }
    var seedDone by remember(chat.id) { mutableStateOf(false) }
    // Bubbles only: reaction pills render under their target, transient
    // markers never render, and a call is one row. Every index below (unread marker, floating
    // date, viewport math) runs in this space so positions stay aligned.
    val bubbles = remember(messages, callId) { foldCalls(messages.filter(::isBubbleRow), callId) }
    val gapCloses = rememberGapCloses(bubbles)
    // Jump target: oldest unread at open, frozen for the visit.
    val entryUnreadSeq = remember(chat.id) { firstUnreadSeq(bubbles, chat.id, entryMarks) }
    // Newest seq present at open: rows arriving later never raise the marker,
    // so it can't flash in and out while watching the bottom of the thread.
    val openMaxSeq = remember(chat.id) { bubbles.maxOfOrNull { it.convSeq } ?: 0UL }
    // Start unpinned when jumping, so the bottom-pin below can't yank the
    // list down mid-jump.
    var stickToBottom by remember(chat.id) { mutableStateOf(entryUnreadSeq == null) }
    // Marker anchor: oldest unread at open, frozen for the whole visit. It is
    // cleared only on leave (the persisted mark decides the next visit), so
    // scrolling past it never moves or dismisses it mid-read.
    val dividerAt = remember(bubbles, entryUnreadSeq) {
        val seq = entryUnreadSeq ?: return@remember null
        val chrono = bubbles.indexOfFirst { it.convId == chat.id && it.convSeq == seq }
        if (chrono < 0) return@remember null
        (bubbles.lastIndex - chrono) + 1
    }
    var markEnabled by remember(chat.id) { mutableStateOf(false) }
    // True once the user scrolls themselves. Landing viewport rows must not
    // count as seen on open alone; programmatic jumps never set this.
    var userScrolled by remember(chat.id) { mutableStateOf(false) }
    val latestVisibleRead = rememberUpdatedState(onVisibleRead)

    // Floating date lives in its own state holder so the thread keeps its
    // unread-marker indices and visible-index math untouched.
    // autoScrolling marks programmatic animations (pin-to-bottom on send /
    // receive, jump-to-latest) so the date pill — finger scrolling only —
    // ignores them.
    var autoScrolling by remember(chat.id) { mutableStateOf(false) }
    suspend fun pinToBottomAnimated() {
        autoScrolling = true
        try {
            listState.animateChatToBottom(animated = true)
        } finally {
            autoScrolling = false
        }
    }
    val floatingDate = rememberFloatingDateUiState(bubbles, chat.id, listState, dividerAt, autoScrolling)

    var overlayRoot by remember { mutableStateOf<LayoutCoordinates?>(null) }
    var composerCoords by remember { mutableStateOf<LayoutCoordinates?>(null) }
    var overlayWindowOrigin by remember { mutableStateOf(Offset.Zero) }
    var rootHeightPx by remember { mutableFloatStateOf(1f) }
    var pendingFly by remember(chat.id) { mutableStateOf<PendingMessageSend?>(null) }
    var showMenagerie by remember(chat.id) { mutableStateOf(false) }
    val activeFlies = remember(chat.id) { mutableStateListOf<MessageSendAnimation>() }
    val flyTargets = remember(chat.id) { mutableStateMapOf<String, Rect>() }
    // Platform split: mobile morphs composer → bubble;
    // desktop has no morph — new bubbles just appear (see MessageSendAnimation).
    val useFlyMorph = messageSendFlyMobileFeel()
    val flyingKeys = remember(activeFlies.size, activeFlies.map { it.listKey }) {
        activeFlies.map { it.listKey }.toSet()
    }

    LaunchedEffect(chat.id, bubbles.size) {
        if (!seedDone) {
            knownKeys.clear()
            knownKeys.addAll(bubbles.map { messageListKey(it) })
            seedDone = true
        }
    }
    LaunchedEffect(listState, dividerAt, bubbles.size, messages.size, markEnabled, foreground) {
        // markEnabled is a key (not just a guard): the opening jump enables
        // marking after the first layout, and distinctUntilChanged would
        // otherwise swallow the initial viewport forever — a chat that fits
        // on screen with no scroll would never report anything viewed.
        snapshotFlow {
            val info = listState.layoutInfo
            val visible = info.visibleItemsInfo
            if (visible.isEmpty()) return@snapshotFlow Triple(true, emptyMap<String, ULong>(), false)
            // reverseLayout: index 0 is the newest message at the bottom (above composer).
            val nearBottom = (visible.minOfOrNull { it.index } ?: 0) <= 1
            // With the newest one in sight nothing is left to see, also not what has no
            // bubble of its own, such as the end of a call.
            val rows = if (visible.any { it.index == 0 }) {
                messages
            } else {
                visible.mapNotNull { v ->
                    val d = v.index
                    if (dividerAt != null && d == dividerAt) return@mapNotNull null
                    val newestIndex = if (dividerAt != null && d > dividerAt) d - 1 else d
                    bubbles.getOrNull(bubbles.lastIndex - newestIndex)
                }
            }
            Triple(nearBottom, marksOf(rows), listState.isScrollInProgress)
        }.distinctUntilChanged().collect { (nearBottom, marks, scrolling) ->
            // Never re-pin mid-jump: only upward (away from bottom) updates
            // apply before marking starts.
            stickToBottom = if (nearBottom) markEnabled else false
            if (scrolling) userScrolled = true
            // Landing rows count only after the user scrolls, or when the
            // viewport holds the bottom (at-bottom reading / all fits).
            // Backgrounded layouts still report viewports, so marking is
            // gated on foreground: background arrivals stay unread and are
            // picked up when the effect restarts on return to foreground.
            if (foreground && markEnabled && (userScrolled || nearBottom) && marks.isNotEmpty()) {
                latestVisibleRead.value(marks)
            }
        }
    }
    var chatReady by remember(chat.id) { mutableStateOf(false) }
    LaunchedEffect(chat.id) {
        chatReady = false
        withFrameMillis { }
        chatReady = true
    }
    // Jump so a couple of seen rows, the marker, then the new rows are on
    // screen (heights vary, so placement verifies against the live layout).
    JumpToUnreadEffect(
        chatId = chat.id,
        messages = bubbles,
        entryMarks = entryMarks,
        entryUnreadSeq = entryUnreadSeq,
        openMaxSeq = openMaxSeq,
        listState = listState,
        onStickToBottom = { stickToBottom = it },
        onMarkEnabled = { markEnabled = it },
    )
    LaunchedEffect(lastKey, chat.id) {
        if (bubbles.isEmpty() || !stickToBottom) return@LaunchedEffect
        // Already pinned: the list would hold on to the message that was the newest until
        // now and leave the new one behind the composer. This puts the new one in place in
        // the same layout pass, while scrollToItem after it makes the list "shake" once.
        val alreadyPinned =
            listState.firstVisibleItemIndex == 0 && listState.firstVisibleItemScrollOffset == 0
        if (alreadyPinned && chatReady) {
            listState.requestScrollToItem(0)
            return@LaunchedEffect
        }
        pinToBottomAnimated()
    }
    // Promote pending composer capture → active flight once the optimistic row exists.
    // Mobile only: desktop/web never flies, bubbles just appear.
    LaunchedEffect(lastKey) {
        if (!useFlyMorph) {
            pendingFly = null
            return@LaunchedEffect
        }
        val pending = pendingFly ?: return@LaunchedEffect
        val key = lastKey ?: return@LaunchedEffect
        if (!key.startsWith("local:")) return@LaunchedEffect
        val last = messages.lastOrNull() ?: return@LaunchedEffect
        if (messageListKey(last) != key || last.text != pending.text) return@LaunchedEffect
        pendingFly = null
        if (activeFlies.none { it.listKey == key }) {
            activeFlies.add(messageSendAnimationFor(last, key, pending.source, bubbles, outgoing))
        }
    }

    val requestSend: () -> Unit = requestSend@{
        if (!canSend) return@requestSend
        val text = draft.trim()
        if (text.isEmpty()) return@requestSend
        scope.launch {
            // Scroll to latest first so the new bubble lands above the composer, then send.
            if (!stickToBottom) {
                stickToBottom = true
                pinToBottomAnimated()
                withFrameMillis { }
            }
            val parent = overlayRoot
            val child = composerCoords
            // Capture the *visible* composer rect (includes IME padding on mobile).
            val from = if (parent != null && child != null) {
                boundsInParent(parent, child)
            } else {
                null
            }
            // Insert + clear draft. Mobile starts the morph overlay in the same turn so
            // text transfers continuously (no empty-composer frame before the fly begins).
            // Desktop/web has no morph — the bubble just appears via animateEnter.
            onSend()
            if (!useFlyMorph) {
                pendingFly = null
            } else if (from != null) {
                val last = messages.lastOrNull()
                val key = last?.let { messageListKey(it) }
                if (key != null && key.startsWith("local:") && last.text == text) {
                    pendingFly = null
                    if (activeFlies.none { it.listKey == key }) {
                        activeFlies.add(messageSendAnimationFor(last, key, from, bubbles, outgoing))
                    }
                } else {
                    pendingFly = PendingMessageSend(text = text, source = from)
                }
            } else {
                pendingFly = null
            }
        }
    }

    Box(
        Modifier
            .fillMaxSize()
            .onGloballyPositioned { coords ->
                overlayRoot = coords
                overlayWindowOrigin = coords.positionInWindow()
                rootHeightPx = coords.findRootCoordinates().size.height.toFloat()
            },
    ) {
        Scaffold(
            containerColor = wallpaper,
            modifier = Modifier.fillMaxSize(),
            topBar = {
                val pillColor = MaterialTheme.colorScheme.surface.copy(alpha = if (dark) 0.82f else 0.92f)
                val pillShape = RoundedCornerShape(22.dp)
                Row(
                    Modifier
                        .fillMaxWidth()
                        .statusBarsPadding()
                        .padding(horizontal = 10.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    if (showBack) {
                        Surface(
                            shape = CircleShape,
                            color = pillColor,
                            shadowElevation = 2.dp,
                            tonalElevation = 0.dp,
                        ) {
                            IconButton(onClick = onBack, modifier = Modifier.size(44.dp)) {
                                Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back")
                            }
                        }
                    }
                    Surface(
                        modifier = Modifier.weight(1f).clip(pillShape).combinedClickable(
                            onClickLabel = "Chat settings",
                            onClick = onDetails,
                            onLongClick = { showMenagerie = true },
                        ),
                        shape = pillShape,
                        color = pillColor,
                        shadowElevation = 2.dp,
                        tonalElevation = 0.dp,
                    ) {
                        Row(
                            Modifier.padding(horizontal = 10.dp, vertical = 6.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Box(faces.chatFace(chat.id)) { Avatar(chat.title, chat.isGroup, size = 34.dp) }
                            Spacer(Modifier.width(10.dp))
                            Column(Modifier.weight(1f)) {
                                Text(
                                    chat.title,
                                    fontWeight = FontWeight.SemiBold,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                if (timer != 0UL) TimerMark(timer)
                            }
                        }
                    }
                    if (!chat.isGroup && onCall != null) {
                        Surface(shape = CircleShape, color = pillColor, shadowElevation = 2.dp, tonalElevation = 0.dp) {
                            IconButton(onClick = onCall, modifier = Modifier.size(44.dp)) {
                                Icon(Icons.Filled.Call, contentDescription = "Call")
                            }
                        }
                    }
                }
            },
            bottomBar = {
                // Floating dock detached from the viewport edges: the reply
                // card and the input pill hover over the chat with margins,
                // glass tints, and shadows instead of a full-bleed bar.
                Column(
                    Modifier
                        .fillMaxWidth()
                        .navigationBarsPadding()
                        .imePadding()
                        .padding(start = 8.dp, end = 8.dp, bottom = 8.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    if (replyTo != null) {
                        Surface(
                            shape = RoundedCornerShape(18.dp),
                            color = MaterialTheme.colorScheme.surface.copy(alpha = 0.95f),
                            shadowElevation = 8.dp,
                            tonalElevation = 0.dp,
                        ) {
                            Row(
                                Modifier
                                    .fillMaxWidth()
                                    .padding(horizontal = 12.dp, vertical = 6.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Box(
                                    Modifier
                                        .width(3.dp)
                                        .height(36.dp)
                                        .clip(RoundedCornerShape(2.dp))
                                        .background(
                                            peerAccentColor(
                                                quoteAccentKey(replyTo),
                                            ),
                                        ),
                                )
                                Spacer(Modifier.width(8.dp))
                                Column(Modifier.weight(1f)) {
                                    val replyAuthor = quoteAuthorName(replyTo, mine = false, contacts = contacts)
                                    if (replyAuthor.isNotBlank()) {
                                        Text(
                                            replyAuthor,
                                            style = MaterialTheme.typography.labelSmall,
                                            fontWeight = FontWeight.SemiBold,
                                            color = peerAccentColor(
                                                quoteAccentKey(replyTo),
                                            ),
                                            maxLines = 1,
                                        )
                                    }
                                    Text(
                                        shortQuoteText(
                                            if (replyTo.fileName.isNotEmpty()) {
                                                "📎 ${replyTo.fileName}"
                                            } else {
                                                replyTo.text
                                            },
                                        ),
                                        style = MaterialTheme.typography.bodySmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                        maxLines = 1,
                                    )
                                }
                                IconButton(onClick = onClearReply) {
                                    Icon(
                                        Icons.Filled.Close,
                                        contentDescription = "Cancel reply",
                                    )
                                }
                            }
                        }
                    }
                    Row(
                        Modifier.fillMaxWidth(),
                        // Centers coincide single-line; the send cluster
                        // stays pinned to the bottom when the field grows.
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Surface(
                            modifier = Modifier
                                .weight(1f)
                                .onGloballyPositioned { composerCoords = it },
                            shape = RoundedCornerShape(24.dp),
                            color = MaterialTheme.colorScheme.surface.copy(alpha = 0.92f),
                            tonalElevation = 0.dp,
                            shadowElevation = 8.dp,
                        ) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                BasicTextField(
                                    value = draft,
                                    onValueChange = onDraft,
                                    modifier = Modifier
                                        .weight(1f)
                                        .heightIn(min = if (useFlyMorph) 36.dp else 40.dp)
                                        .padding(
                                            start = 16.dp,
                                            end = 4.dp,
                                            top = if (useFlyMorph) 8.dp else 10.dp,
                                            bottom = if (useFlyMorph) 8.dp else 10.dp,
                                        )
                                        .onPreviewKeyEvent { event ->
                                            if (event.type != KeyEventType.KeyDown) {
                                                return@onPreviewKeyEvent false
                                            }
                                            if (event.key != Key.Enter && event.key != Key.NumPadEnter) {
                                                return@onPreviewKeyEvent false
                                            }
                                            if (event.isShiftPressed) return@onPreviewKeyEvent false
                                            requestSend()
                                            true
                                        },
                                    textStyle = TextStyle(
                                        color = MaterialTheme.colorScheme.onSurface,
                                        fontSize = 16.sp,
                                        lineHeight = 20.sp,
                                    ),
                                    cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
                                    maxLines = 5,
                                    // Soft keyboard keeps its Enter (newline) key — sending
                                    // is the round button's job. Hardware Enter
                                    // still sends via onPreviewKeyEvent above
                                    // (Shift+Enter falls through to newline).
                                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Default),
                                    keyboardActions = KeyboardActions.Default,
                                    decorationBox = { inner ->
                                        // No wrapping Box: it sizes to content and caps the
                                        // paragraph at ~119px, tripping wrap/scroll (and a
                                        // misplaced cursor) once text passes it. inner()
                                        // fills the field on its own.
                                        if (draft.isEmpty()) {
                                            Box {
                                                Text(
                                                    "Message",
                                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                                    fontSize = 16.sp,
                                                )
                                                inner()
                                            }
                                        } else {
                                            inner()
                                        }
                                    },
                                )
                                IconButton(onClick = onAttach) {
                                    Icon(
                                        Icons.Filled.AttachFile,
                                        contentDescription = "Attach",
                                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                                    )
                                }
                            }
                        }
                        Spacer(Modifier.width(6.dp))
                        val limitFraction = (draftBytes / TEXT_MAX_BYTES.toFloat()).coerceIn(0f, 1f)
                        val ringColor = if (overLimit) {
                            MaterialTheme.colorScheme.error
                        } else {
                            MaterialTheme.colorScheme.primary
                        }
                        Box(
                            modifier = Modifier
                                .scale(sendScale)
                                .size(52.dp)
                                .align(Alignment.Bottom),
                            contentAlignment = Alignment.Center,
                        ) {
                            Canvas(Modifier.fillMaxSize()) {
                                if (draft.isNotEmpty()) {
                                    val pad = 2.dp.toPx()
                                    drawArc(
                                        color = ringColor,
                                        startAngle = -90f,
                                        sweepAngle = 360f * limitFraction,
                                        useCenter = false,
                                        topLeft = Offset(pad, pad),
                                        size = Size(size.width - pad * 2, size.height - pad * 2),
                                        style = Stroke(width = 2.5.dp.toPx(), cap = StrokeCap.Round),
                                    )
                                }
                            }
                            FilledIconButton(
                                onClick = requestSend,
                                enabled = canSend,
                                modifier = Modifier.size(46.dp),
                                shape = CircleShape,
                            ) {
                                Icon(Icons.AutoMirrored.Filled.Send, contentDescription = "Send")
                            }
                        }
                    }
                }
            },
        ) { padding ->
            Box(
                Modifier
                    .fillMaxSize()
                    .padding(bottom = padding.calculateBottomPadding()),
            ) {
                ChatWallpaper(modifier = Modifier.fillMaxSize())
                // reverseLayout stacks short threads on the composer (empty space above).
                val newestFirst = remember(bubbles) { bubbles.asReversed() }
                val totalCount = newestFirst.size + if (dividerAt != null) 1 else 0
                LazyColumn(
                    state = listState,
                    reverseLayout = true,
                    modifier = Modifier.fillMaxSize().then(rise),
                    contentPadding = PaddingValues(
                        start = 10.dp,
                        end = 10.dp,
                        top = padding.calculateTopPadding() + 10.dp,
                        bottom = 10.dp,
                    ),
                ) {
                    items(
                        count = totalCount,
                        key = { display ->
                            if (display == dividerAt) {
                                "unread-marker"
                            } else {
                                val newestIndex = if (dividerAt != null && display > dividerAt) display - 1 else display
                                messageListKey(newestFirst[newestIndex])
                            }
                        },
                    ) { display ->
                        if (display == dividerAt) {
                            UnreadMarker()
                        } else {
                            val newestIndex = if (dividerAt != null && display > dividerAt) display - 1 else display
                            val row = newestFirst[newestIndex]
                            // Chronological neighbors for clustering (list is newest-first).
                            val chronoIndex = bubbles.lastIndex - newestIndex
                            DatedMessageItem(
                                // Only a message that goes away moves the others smoothly. A new one shifts
                                // every index of this reversed list, and animating that makes it shake.
                                modifier = Modifier.animateItem(
                                    fadeInSpec = null,
                                    placementSpec = if (gapCloses) tween(LIST_MOVE_MS, easing = TravelEasing) else null,
                                    fadeOutSpec = tween(THREAD_FADE_MS),
                                ),
                                jump = jump,
                                leaving = messageListKey(row) in leaving,
                                row = row,
                                chronoIndex = chronoIndex,
                                firstUnread = dividerAt?.let { bubbles.size - it },
                                messages = bubbles,
                                allMessages = messages,
                                outgoing = outgoing,
                                outgoingStatus = outgoingStatus,
                                floatingDate = floatingDate,
                                seedDone = seedDone,
                                knownKeys = knownKeys,
                                useFlyMorph = useFlyMorph,
                                flyingKeys = flyingKeys,
                                overlayRoot = overlayRoot,
                                flyTargets = flyTargets,
                                onDelete = onDelete,
                                onReply = onReply,
                                onPillClick = onPillClick,
                                onPillLongClick = onPillLongClick,
                                contacts = contacts,
                                onCopy = onCopy,
                                onQuickReact = onQuickReact,
                                onSave = onSave,
                                onAdmitJoin = onAdmitJoin,
                                onAcceptInvite = onAcceptInvite,
                                cardState = cardState,
                                showSenderNames = showSenderNames,
                                readReceiptsEnabled = readReceiptsEnabled,
                                onSeenBy = onSeenBy,
                            )
                        }
                    }
                }
                MessageListTopFade(baseColor = wallpaper, modifier = Modifier.align(Alignment.TopCenter))
                FloatingChatDate(
                    dateText = floatingDate.activeLabel,
                    visible = floatingDate.floatingEffectiveVisible,
                    offsetYPx = floatingDate.floatingPush,
                    modifier = Modifier.align(Alignment.TopCenter).padding(top = padding.calculateTopPadding() + 8.dp),
                    onPositioned = { top, h -> floatingDate.onFloatingPositioned(top, h) },
                )
                val firstVisible = listState.firstVisibleItemIndex
                val belowNew = remember(messages, readMarks, dividerAt, firstVisible) {
                    belowUnreadCount(bubbles, chat.id, readMarks, dividerAt, firstVisible)
                }
                if (belowNew > 0 && !stickToBottom) {
                    JumpLatestButton(
                        count = belowNew,
                        modifier = Modifier.align(Alignment.BottomCenter).padding(bottom = 12.dp),
                        onClick = {
                            scope.launch {
                                stickToBottom = true
                                autoScrolling = true
                                try {
                                    listState.animateScrollToItem(0)
                                } finally {
                                    autoScrolling = false
                                }
                            }
                        },
                    )
                }
            }
        }

        // Mobile only overlay: composer → bubble morph (not a list-item slide-in).
        // Desktop intentionally has no overlay — bubbles appear in place.
        if (useFlyMorph) {
            for (fly in activeFlies.toList()) {
                key(fly.listKey) {
                    MessageSendFlyOverlay(
                        animation = fly,
                        liveTarget = flyTargets[fly.listKey],
                        overlayWindowOrigin = overlayWindowOrigin,
                        rootHeightPx = rootHeightPx,
                        onFinished = {
                            activeFlies.removeAll { it.listKey == fly.listKey }
                            flyTargets.remove(fly.listKey)
                        },
                    )
                }
            }
        }
        jump?.let { key(it) { EmojiJumpOverlay(it, origin = { overlayWindowOrigin }, onDone = onJumpEnd) } }
        if (showMenagerie) {
            MenagerieEasterEggDialog(onDismiss = { showMenagerie = false })
        }
    }
}

/**
 * Single place that hosts a visible chat thread.
 *
 * Owns its file-picker launcher and mic gate per [target] so attach/call always
 * hit the thread on screen (never a stale `selected`). Lets the split
 * [Crossfade] and the mobile push [AnimatedContent] share identical behavior.
 */
@Composable
private fun ActiveChatThread(
    callId: String?,
    faces: Faces,
    rise: Modifier,
    c: NemoClient?,
    callStore: NemoVaultStore?,
    target: ChatTarget,
    messages: MutableList<DisplayRow>,
    outgoing: MutableMap<String, Boolean>,
    outgoingStatus: MutableMap<String, OutgoingStatus>,
    draft: String,
    onDraft: (String) -> Unit,
    showBack: Boolean,
    onBack: () -> Unit,
    timer: ULong,
    onDetails: () -> Unit,
    scope: CoroutineScope,
    snackbar: SnackbarHostState,
    runIo: (suspend () -> Unit) -> Unit,
    onMarkOutgoing: (DisplayRow) -> Unit,
    saveFile: (String, ByteArray) -> Unit,
    lastRead: MutableMap<String, ULong>,
    vaultDir: File,
    readReceiptsEnabled: Boolean,
    isForeground: Boolean,
    onAcceptFallback: ((String) -> Unit)? = null,
    acceptedInvites: MutableSet<String> = mutableSetOf(),
    admittedJoins: MutableSet<String> = mutableSetOf(),
    myGroups: Set<String> = emptySet(),
    contacts: Map<String, String> = emptyMap(),
    groupViews: Map<String, GroupView> = emptyMap(),
) {
    // The group card whose Accept or Admit is on its way to the server.
    var answering by remember { mutableStateOf<String?>(null) }

    fun answerCard(row: DisplayRow, block: suspend () -> Unit) = runIo {
        answering = messageListKey(row)
        try {
            block()
        } finally {
            answering = null
        }
    }
    val pickFile = rememberPickFile { path ->
        attachFilePath(
            c,
            target,
            path,
            messages,
            outgoing,
            outgoingStatus,
            snackbar,
            scope,
        )
    }
    val requestMic = rememberEnsureMic {
        if (callStore != null && !target.isGroup) {
            scope.launch {
                try {
                    callStore.startCall(target.id)
                } catch (e: FfiException) {
                    snackbar.showNow(friendlyErrorMessage(e))
                }
            }
        }
    }
    var replyTo by remember(target.id) { mutableStateOf<DisplayRow?>(null) }
    var deleteTarget by remember(target.id) { mutableStateOf<DisplayRow?>(null) }
    var authorsTarget by remember(target.id) { mutableStateOf<DisplayRow?>(null) }
    var seenTarget by remember(target.id) { mutableStateOf<DisplayRow?>(null) }
    var jump by remember(target.id) { mutableStateOf<EmojiJump?>(null) }
    // Deleted here, and fading while the server is told.
    val leaving = remember(target.id) { mutableStateSetOf<String>() }
    // Peer read receipts: highest viewed seq this visit. Flushed (not streamed)
    // on leave, on background, and as soon as the newest message is visible —
    // never from background fetch. 1:1 and groups, gated by the setting.
    var maxViewedRead by remember(target.id) { mutableStateOf(0UL) }
    var lastSentRead by remember(target.id) { mutableStateOf(0UL) }
    fun flushReadMark() {
        if (!readReceiptsEnabled) return
        val upto = maxViewedRead
        if (upto == 0UL || upto <= lastSentRead) return
        lastSentRead = upto
        val cc = c ?: return
        val id = target.id
        scope.launch(Dispatchers.IO) { runCatching { cc.markRead(id, upto) } }
    }
    DisposableEffect(target.id) {
        onDispose { flushReadMark() }
    }
    LaunchedEffect(isForeground) {
        if (!isForeground) flushReadMark()
    }
    ChatThread(
        callId = callId,
        faces = faces,
        rise = rise,
        jump = jump,
        onJumpEnd = { jump = null },
        leaving = leaving,
        chat = target,
        messages = messages.filter { it.convId == target.id },
        entryMarks = remember(target.id) { lastRead.toMap() },
        readMarks = lastRead.toMap(),
        foreground = isForeground,
        onVisibleRead = { marks ->
            markVisibleRead(lastRead, vaultDir, scope, marks)
            val seq = marks.values.maxOrNull() ?: 0UL
            // Viewport-tracked peer receipts: accumulate the max, flush when
            // the newest message is on screen (live reading). Leave and
            // background flush the rest (see effects above).
            if (seq > maxViewedRead) {
                maxViewedRead = seq
                val latest = messages.filter { it.convId == target.id && !it.outgoing }.maxOfOrNull { it.convSeq } ?: 0UL
                if (latest > 0UL && seq >= latest) flushReadMark()
            }
        },
        outgoing = outgoing,
        outgoingStatus = outgoingStatus,
        draft = draft,
        onDraft = onDraft,
        showBack = showBack,
        onBack = onBack,
        timer = timer,
        onDetails = onDetails,
        onSend = {
            val rt = replyTo?.convSeq ?: 0UL
            sendChat(
                c,
                target,
                draft,
                messages,
                outgoing,
                outgoingStatus,
                scope,
                snackbar,
                clear = {
                    onDraft("")
                    replyTo = null
                },
                replyTo = rt,
            )
        },
        onAttach = { pickFile() },
        onCall = if (callStore != null) requestMic else null,
        onReply = { row ->
            replyTo = row
        },
        onPillClick = { row, emoji ->
            runIo {
                val r = withContext(Dispatchers.IO) {
                    c?.react(target.id, row.convSeq, emoji)
                } ?: return@runIo
                applyIncoming(messages, listOf(r), outgoing, outgoingStatus)
                if (r.outgoing) onMarkOutgoing(r)
            }
        },
        onPillLongClick = { row ->
            authorsTarget = row
        },
        onCopy = { row ->
            copyToClipboard(row.text.ifBlank { row.fileName })
            scope.launch {
                snackbar.showNow("Copied")
            }
        },
        onQuickReact = { row, picked ->
            runIo {
                val taken = reactionsFor(messages, target.id, row.convSeq).any { it.mine && it.emoji == picked.emoji }
                if (!taken) jump = picked
                try {
                    val r = withContext(Dispatchers.IO) {
                        c?.react(target.id, row.convSeq, picked.emoji)
                    } ?: return@runIo
                    applyIncoming(messages, listOf(r), outgoing, outgoingStatus)
                    if (r.outgoing) onMarkOutgoing(r)
                } catch (e: FfiException) {
                    jump = null
                    throw e
                }
            }
        },
        onDelete = { row ->
            deleteTarget = row
        },
        onSave = { row ->
            if (canSaveAttachment(row)) {
                saveFile(row.fileName, row.fileBytes)
            } else {
                scope.launch {
                    snackbar.showNow("File unavailable")
                }
            }
        },
        replyTo = replyTo,
        onClearReply = { replyTo = null },
        contacts = contacts,
        onAdmitJoin = { row ->
            answerCard(row) {
                withContext(Dispatchers.IO) {
                    c?.admitJoin(row.text.trim())
                }
                admittedJoins.add(messageListKey(row))
            }
        },
        onAcceptInvite = { row ->
            answerCard(row) {
                val uri = row.text.trim()
                val sender = row.convId
                val j = withContext(Dispatchers.IO) {
                    c?.acceptGroupInvite(uri).orEmpty()
                }
                copyToClipboard(j)
                acceptedInvites.add(messageListKey(row))
                val sent = runCatching {
                    withContext(Dispatchers.IO) {
                        c?.sendText(sender, j)
                    }
                }.getOrNull()
                if (sent != null) {
                    messages.add(sent)
                    onMarkOutgoing(sent)
                } else {
                    // Invite came from outside a 1:1 (group thread,
                    // clipboard): fall back to manual send.
                    onAcceptFallback?.invoke(j)
                }
            }
        },
        cardState = { row ->
            CardState(cardStatus(row, myGroups, acceptedInvites, admittedJoins), busy = answering == messageListKey(row))
        },
        showSenderNames = target.isGroup,
        readReceiptsEnabled = readReceiptsEnabled,
        onSeenBy = { seenTarget = it },
    )
    deleteTarget?.let { row ->
        val delete: ((NemoClient) -> DisplayRow) -> Unit = { action ->
            deleteTarget = null
            replyTo?.let { if (it.convSeq == row.convSeq && it.convId == row.convId) replyTo = null }
            runIo {
                val key = messageListKey(row)
                leaving.add(key)
                try {
                    val faded = scope.launch { delay(LEAVE_MS.toLong()) }
                    val r = withContext(Dispatchers.IO) { c?.let(action) } ?: return@runIo
                    faded.join()
                    applyIncoming(messages, listOf(r), outgoing, outgoingStatus)
                } catch (e: FfiException) {
                    leaving.remove(key)
                    throw e
                }
            }
        }
        DeleteSheet(
            onEveryone = { delete { it.deleteMessage(target.id, row.convSeq) } },
            onMe = { delete { it.deleteMessageForMe(target.id, row.convSeq) } },
            onClose = { deleteTarget = null },
        )
    }
    authorsTarget?.let { row ->
        PeopleSheet("Reactions", reactionPeople(reactionsFor(messages, row.convId, row.convSeq, contacts))) { authorsTarget = null }
    }
    seenTarget?.let { row ->
        val names = seenNames(seenMarks(groupViews[row.convId]), row.convSeq, contacts)
        PeopleSheet("Seen by", names.map { SheetPerson(it) }) { seenTarget = null }
    }
}

/** How long messages stay in this chat, under its name. */
@Composable
private fun TimerMark(seconds: ULong) {
    val ink = MaterialTheme.colorScheme.onSurfaceVariant
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(3.dp)) {
        Icon(Icons.Outlined.Timer, contentDescription = "Messages disappear after", tint = ink, modifier = Modifier.size(12.dp))
        Text(timerLabel(seconds), style = MaterialTheme.typography.labelSmall, color = ink, maxLines = 1)
    }
}

private fun messageSendAnimationFor(
    row: DisplayRow,
    listKey: String,
    source: Rect,
    bubbles: List<DisplayRow>,
    outgoing: Map<String, Boolean>,
): MessageSendAnimation {
    val idx = bubbles.indexOfFirst { messageListKey(it) == listKey }.coerceAtLeast(0)
    return MessageSendAnimation(
        listKey = listKey,
        text = row.text,
        source = source,
        clusteredAbove = bubbles.getOrNull(idx - 1)?.let { sameRun(it, row, outgoing) } == true,
        clusteredBelow = bubbles.getOrNull(idx + 1)?.let { sameRun(row, it, outgoing) } == true,
    )
}

@Composable
internal fun ChatWallpaper(modifier: Modifier = Modifier) {
    val palette = LocalNemoPalette.current
    val base = palette.chat
    val dot = palette.patternDot
    Canvas(modifier.background(base)) {
        val step = 28.dp.toPx()
        var y = step * 0.5f
        var row = 0
        while (y < size.height + step) {
            var x = if (row % 2 == 0) step * 0.35f else step * 0.85f
            while (x < size.width + step) {
                drawCircle(color = dot, radius = 1.6.dp.toPx(), center = Offset(x, y))
                x += step
            }
            y += step * 0.72f
            row++
        }
    }
}

/** Beside the list while no chat is open. */
@Composable
private fun NoChat() {
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        ChatWallpaper(Modifier.fillMaxSize())
        NemoBrandMark(Modifier.size(156.dp).graphicsLayer { alpha = 0.16f })
    }
}

@Composable
internal fun Avatar(title: String, isGroup: Boolean, size: androidx.compose.ui.unit.Dp = 48.dp) {
    val palette = LocalNemoPalette.current
    // Mono recolors avatars to grayscale; blue keeps the original colorful set.
    val color = avatarColor(title, palette.avatars)
    Box(
        Modifier.size(size).clip(CircleShape).background(color),
        contentAlignment = Alignment.Center,
    ) {
        if (isGroup) {
            Icon(Icons.Filled.Group, null, tint = Color.White, modifier = Modifier.size(size * 0.45f))
        } else {
            Text(
                title.trim().take(1).uppercase(),
                color = Color.White,
                fontWeight = FontWeight.SemiBold,
                fontSize = (size.value * 0.42f).sp,
            )
        }
    }
}

@Composable
private fun PassField(label: String, value: String, onChange: (String) -> Unit, onSubmit: (() -> Unit)? = null) {
    OutlinedTextField(
        value = value,
        onValueChange = onChange,
        label = { Text(label) },
        visualTransformation = PasswordVisualTransformation(),
        modifier = Modifier
            .fillMaxWidth()
            .testTag(label)
            // Tell the IME / autofill this is a secret — no Gboard learning or dictionary hints.
            .semantics { password() }
            .onPreviewKeyEvent { event ->
                if (onSubmit == null) return@onPreviewKeyEvent false
                if (event.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                if (event.key != Key.Enter && event.key != Key.NumPadEnter) return@onPreviewKeyEvent false
                onSubmit()
                true
            },
        singleLine = true,
        shape = RoundedCornerShape(12.dp),
        keyboardOptions = KeyboardOptions(
            capitalization = KeyboardCapitalization.None,
            autoCorrectEnabled = false,
            keyboardType = KeyboardType.Password,
            imeAction = if (onSubmit != null) ImeAction.Go else ImeAction.Done,
        ),
        keyboardActions = KeyboardActions(
            onGo = { onSubmit?.invoke() },
            onDone = { onSubmit?.invoke() },
        ),
    )
}

/**
 * One-shot open jump: land the anchor bubble, then correct from the measured
 * layout until at most context rows sit above the marker. Row heights vary,
 * so index estimates alone could strand the marker off screen.
 */
/** True for a moment after a message went away and none came: then the others close the gap. */
@Composable
private fun rememberGapCloses(bubbles: List<DisplayRow>): Boolean {
    val last = remember { arrayOf(emptySet<String>()) }
    var closes by remember(bubbles) {
        val keys = bubbles.mapTo(mutableSetOf(), ::messageListKey)
        val before = last[0]
        last[0] = keys
        mutableStateOf(keys.size < before.size && before.containsAll(keys))
    }
    LaunchedEffect(bubbles) {
        delay(LIST_MOVE_MS + 100L)
        closes = false
    }
    return closes
}

@Composable
private fun JumpToUnreadEffect(
    chatId: String,
    messages: List<DisplayRow>,
    entryMarks: Map<String, ULong>,
    entryUnreadSeq: ULong?,
    openMaxSeq: ULong,
    listState: LazyListState,
    onStickToBottom: (Boolean) -> Unit,
    onMarkEnabled: (Boolean) -> Unit,
) {
    LaunchedEffect(chatId) {
        if (entryUnreadSeq == null) {
            onMarkEnabled(true)
            return@LaunchedEffect
        }
        onStickToBottom(false)
        // Wait for a settled layout before measuring. The thread can enter
        // through an animated transition (size morphs for its duration), and
        // measuring mid-animation strands the marker and visibly drifts.
        run {
            var signature = ""
            var settled = 0
            repeat(30) {
                withFrameMillis { }
                if (listState.isScrollInProgress) {
                    // User took over before the jump; visible-max marking takes over.
                    onMarkEnabled(true)
                    return@LaunchedEffect
                }
                val info = listState.layoutInfo
                val next = "${info.viewportSize} ${info.visibleItemsInfo.size} ${info.totalItemsCount}"
                if (next == signature) {
                    settled++
                    if (settled >= 2) return@run
                } else {
                    signature = next
                    settled = 0
                }
            }
        }
        var div = unreadDividerAt(messages, chatId, entryMarks, openMaxSeq)
        if (div == null) {
            onMarkEnabled(true)
            return@LaunchedEffect
        }
        val total = messages.size + 1
        val h0 = listState.layoutInfo.visibleItemsInfo.size
        if (total <= h0.coerceAtLeast(1)) {
            // Everything fits: already at the bottom with all rows on screen.
            onMarkEnabled(true)
            return@LaunchedEffect
        }
        listState.scrollToItem((div - 1).coerceAtLeast(0))
        repeat(3) {
            withFrameMillis { }
            if (listState.isScrollInProgress) {
                // User took over mid-jump; visible-max marking takes it from here.
                onMarkEnabled(true)
                return@LaunchedEffect
            }
            div = unreadDividerAt(messages, chatId, entryMarks, openMaxSeq)
            if (div == null) {
                onMarkEnabled(true)
                return@LaunchedEffect
            }
            val vis = listState.layoutInfo.visibleItemsInfo.map { it.index }
            if (vis.isEmpty()) return@repeat
            val first = vis.minOrNull() ?: 0
            val top = vis.maxOrNull() ?: 0
            val low = 0
            val high = (div - 1).coerceAtLeast(0)
            if (div in first..top && top - div <= UNREAD_CONTEXT_ABOVE) {
                onMarkEnabled(true)
                return@LaunchedEffect
            }
            val target = when {
                // Marker above the screen: bring it down with context rows above it.
                div > top -> markerTopTarget(div, vis.size, UNREAD_CONTEXT_ABOVE).coerceIn(low, high)
                // Marker below the screen (list changed under us): anchor back to bottom.
                div < first -> (div - 1).coerceIn(low, high)
                // Marker on screen with too much above it: trim to context size.
                else -> (first + (top - div - UNREAD_CONTEXT_ABOVE)).coerceIn(low, high)
            }
            if (target == first) {
                onMarkEnabled(true)
                return@LaunchedEffect
            }
            listState.scrollToItem(target)
        }
        onMarkEnabled(true)
    }
}

// Visible-only read marking: the thread reports the newest visible seqs,
// unseen newer rows keep their unread count when leaving.
private fun markVisibleRead(lastRead: MutableMap<String, ULong>, vaultDir: File, scope: CoroutineScope, marks: Map<String, ULong>) {
    if (!advanceMarks(lastRead, marks)) return
    scope.launch(Dispatchers.IO) { saveUnreadSeen(vaultDir, lastRead.toMap()) }
}

/** Load the badge watermark after inbox; first unlock marks history read. */
private suspend fun loadUnreadAfterInbox(vaultDir: File, messages: List<DisplayRow>, lastRead: MutableMap<String, ULong>) {
    val persisted = withContext(Dispatchers.IO) { loadUnreadSeen(vaultDir) }
    if (persisted == null) {
        lastRead.clear()
        for (id in messages.map { it.convId }.distinct()) {
            markConversationRead(lastRead, messages, id)
        }
        withContext(Dispatchers.IO) { saveUnreadSeen(vaultDir, lastRead) }
    } else {
        lastRead.clear()
        lastRead.putAll(persisted)
    }
}

/** Wipe a pane vault so [`NemoClient.createAt`] can run again. */
internal fun wipeVaultDir(dir: File) {
    if (!dir.isDirectory) return
    dir.listFiles()?.forEach { child ->
        if (child.isDirectory) child.deleteRecursively() else child.delete()
    }
}

internal fun applyIncoming(
    messages: MutableList<DisplayRow>,
    rows: List<DisplayRow>,
    outgoing: MutableMap<String, Boolean>? = null,
    outgoingStatus: MutableMap<String, OutgoingStatus>? = null,
    /** Peer-confirmed seq per conversation (FFI `ackedUpto`). */
    ackedUpTo: (String) -> ULong = { _ -> 0UL },
    /** Peer-viewed seq per conversation (FFI `readUpto`). Zero disables. */
    readUpTo: (String) -> ULong = { _ -> 0UL },
    /** Group messages every other member has viewed. */
    groupFullySeen: (String, ULong) -> Boolean = { _, _ -> false },
    /** Groups stay on one check until [groupFullySeen]. */
    isGroup: (String) -> Boolean = { _ -> false },
) {
    for (row in rows) {
        when (row.kind) {
            "removed" -> {
                messages.removeAll {
                    it.convId == row.convId &&
                        (
                            (it.convSeq == row.target && it.kind != "reaction") ||
                                (it.kind == "reaction" && it.target == row.target)
                            )
                }
                messages.removeAll {
                    it.convId == row.convId && it.kind == "deleted" && it.target == row.target
                }
                for (i in messages.indices) {
                    val m = messages[i]
                    if (m.convId == row.convId && m.replyTo == row.target && row.target != 0UL) {
                        messages[i] = m.copy(replyTo = 0UL)
                    }
                }
                // Drop any optimistic pending rows for the deleted seq.
                continue
            }
            "reaction_removed" -> {
                val idx = messages.indexOfFirst {
                    it.convId == row.convId &&
                        it.kind == "reaction" &&
                        it.target == row.target &&
                        it.emoji == row.emoji &&
                        (if (row.outgoing) it.outgoing else !it.outgoing)
                }
                if (idx >= 0) messages.removeAt(idx)
                continue
            }
            "deleted" -> {
                // Legacy tombstone: migrate to hard delete.
                messages.removeAll {
                    it.convId == row.convId &&
                        (
                            (it.convSeq == row.target && it.kind != "reaction") ||
                                (it.kind == "reaction" && it.target == row.target)
                            )
                }
                for (i in messages.indices) {
                    val m = messages[i]
                    if (m.convId == row.convId && m.replyTo == row.target && row.target != 0UL) {
                        messages[i] = m.copy(replyTo = 0UL)
                    }
                }
                continue
            }
            "expired" -> {
                val seq = expiredSeq(row)
                val idx = messages.indexOfFirst {
                    it.convId == row.convId && it.convSeq == seq && it.kind != "reaction" && sameAuthor(it, row)
                }
                if (idx >= 0) {
                    val old = messages[idx]
                    messages[idx] = old.copy(hidden = true, kind = row.kind, text = "", fileBytes = byteArrayOf())
                }
                // Its reactions go with it.
                messages.removeAll { it.convId == row.convId && it.kind == "reaction" && it.target == seq }
            }
            "reaction" -> {
                val already = messages.any {
                    it.convId == row.convId &&
                        it.kind == "reaction" &&
                        it.target == row.target &&
                        it.emoji == row.emoji &&
                        it.outgoing == row.outgoing &&
                        (it.outgoing || it.senderId == row.senderId)
                }
                if (already) continue
            }
        }
        if (row.kind != "removed" && row.kind != "reaction_removed" && row.kind != "deleted") {
            if (messages.none { sameStoredRow(it, row) }) {
                messages.add(row)
            }
        }
        if (row.outgoing && outgoing != null) {
            val key = outgoingMapKey(row)
            outgoing[key] = true
            if (outgoingStatus != null && outgoingStatus[key] == null) {
                outgoingStatus[key] = OutgoingStatus.Sent
            }
        }
    }
    if (outgoingStatus != null) {
        // Real receipts: Sent -> Delivered (peer fetched, ✓✓ faded) ->
        // Read (peer viewed, ✓✓ full). Runs on every batch because acks and
        // read marks arrive inside fetches, not as events. One lookup per
        // conversation, cached per pass.
        val confirmed = mutableMapOf<String, ULong>()
        val viewed = mutableMapOf<String, ULong>()
        for (m in messages) {
            if (!m.outgoing || m.convSeq == 0UL) continue
            val key = outgoingMapKey(m)
            if (outgoingStatus[key] == OutgoingStatus.Read) continue
            val upto = confirmed.getOrPut(m.convId) {
                runCatching { ackedUpTo(m.convId) }.getOrDefault(0UL)
            }
            if (!isGroup(m.convId) && m.convSeq <= upto && outgoingStatus[key] != OutgoingStatus.Delivered) {
                outgoingStatus[key] = OutgoingStatus.Delivered
            }
            val seen = viewed.getOrPut(m.convId) {
                runCatching { readUpTo(m.convId) }.getOrDefault(0UL)
            }
            if (m.convSeq <= seen || groupFullySeen(m.convId, m.convSeq)) {
                outgoingStatus[key] = OutgoingStatus.Read
            }
        }
    }
}
