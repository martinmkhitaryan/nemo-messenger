package org.nemo

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.nemo.CallView
import uniffi.nemo.DisplayRow
import uniffi.nemo.FfiException
import uniffi.nemo.GroupView
import uniffi.nemo.NemoClient
import uniffi.nemo.checkPassphrase
import java.io.File
import java.util.IdentityHashMap
import kotlin.coroutines.cancellation.CancellationException
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeMark
import kotlin.time.TimeSource

/**
 * Everyone numbers their own messages, so crossing sends can share a
 * sequence. The author is part of a row's identity.
 */
internal fun sameAuthor(a: DisplayRow, b: DisplayRow): Boolean = a.outgoing == b.outgoing && (a.outgoing || a.senderId == b.senderId)

internal fun sameStoredRow(a: DisplayRow, b: DisplayRow): Boolean =
    a.convId == b.convId && a.convSeq == b.convSeq && a.kind == b.kind && sameAuthor(a, b)

/** Adds [row] unless it is there. A call that took the place of another one gets its line. */
internal fun MutableList<DisplayRow>.addStored(row: DisplayRow) {
    val at = indexOfFirst { sameStoredRow(it, row) }
    if (at < 0) {
        add(row)
    } else if (row.kind == "call_invite" && this[at].emoji != row.emoji) {
        this[at] = row
    }
}

/** Text rows expire by their own sequence (`target` is 0); other rows name a target. */
internal fun expiredSeq(row: DisplayRow): ULong = if (row.target != 0UL) row.target else row.convSeq

/**
 * Pure merge of fetched rows into a snapshot, mirroring [applyIncoming]
 * without Compose side effects (no audio, no outgoing tracking).
 *
 * Hard delete: `removed` markers drop the target + its reaction pills and
 * clear quotes (`replyTo`), the marker itself is never stored. `expired`
 * rows still tombstone. `reaction_removed` drops the matching pill.
 * Everything else is deduped by `convId + convSeq + kind (+ emoji/target
 * for reactions so multi-emoji per user coexists)`.
 */
/**
 * Takes out the message that [marker] names. Everyone numbers their own messages, so another one can have the same
 * number. Reactions and quotes name only the number: they stay while there is another one.
 */
internal fun MutableList<DisplayRow>.removeMessage(marker: DisplayRow) {
    fun isIt(row: DisplayRow) = row.convId == marker.convId && row.convSeq == marker.target && row.kind != "reaction"

    fun sameAuthor(row: DisplayRow) = row.outgoing == marker.outgoing && (row.outgoing || row.senderId == marker.senderId)

    removeAll { isIt(it) && sameAuthor(it) || it.convId == marker.convId && it.kind == "deleted" && it.target == marker.target }
    if (any { isIt(it) && (it.kind.isEmpty() || it.kind == "file") }) return
    removeAll { it.convId == marker.convId && it.kind == "reaction" && it.target == marker.target }
    for (i in indices) {
        val row = this[i]
        if (row.convId == marker.convId && row.replyTo == marker.target && marker.target != 0UL) this[i] = row.copy(replyTo = 0UL)
    }
}

internal fun mergeDisplayRows(current: List<DisplayRow>, incoming: List<DisplayRow>): List<DisplayRow> {
    if (incoming.isEmpty()) return current
    val merged = current.toMutableList()
    for (row in incoming) {
        when (row.kind) {
            "removed" -> {
                merged.removeMessage(row)
                continue
            }
            "reaction_removed" -> {
                val idx = merged.indexOfFirst {
                    it.convId == row.convId &&
                        it.kind == "reaction" &&
                        it.target == row.target &&
                        it.emoji == row.emoji &&
                        (if (row.outgoing) it.outgoing else !it.outgoing)
                }
                if (idx >= 0) merged.removeAt(idx)
                continue
            }
            "deleted" -> {
                // Legacy soft-delete from old peers/vaults: migrate to hard delete.
                merged.removeAll {
                    it.convId == row.convId &&
                        (
                            (it.convSeq == row.target && it.kind != "reaction") ||
                                (it.kind == "reaction" && it.target == row.target)
                            )
                }
                for (i in merged.indices) {
                    val m = merged[i]
                    if (m.convId == row.convId && m.replyTo == row.target && row.target != 0UL) {
                        merged[i] = m.copy(replyTo = 0UL)
                    }
                }
                continue
            }
            "expired" -> {
                val seq = expiredSeq(row)
                val idx = merged.indexOfFirst {
                    it.convId == row.convId && it.convSeq == seq && it.kind != "reaction" && sameAuthor(it, row)
                }
                if (idx >= 0) {
                    val old = merged[idx]
                    merged[idx] = old.copy(hidden = true, kind = row.kind, text = "", fileBytes = byteArrayOf())
                }
                // Its reactions go with it.
                merged.removeAll { it.convId == row.convId && it.kind == "reaction" && it.target == seq }
            }
            "reaction" -> {
                // Toggle-off echo may arrive as a duplicate: same author+emoji
                // already present means the peer toggled. Keep multi-emoji.
                val already = merged.any {
                    it.convId == row.convId &&
                        it.kind == "reaction" &&
                        it.target == row.target &&
                        it.emoji == row.emoji &&
                        it.outgoing == row.outgoing &&
                        (it.outgoing || it.senderId == row.senderId)
                }
                if (!already) merged.add(row)
                continue
            }
        }
        merged.addStored(row)
    }
    return merged
}

/** Who is being called. Each call has its own, so an old one can tell that it was cancelled. */
internal class Dial(val peerId: String)

/**
 * Single sync owner per vault.
 *
 * Before this, three loops raced on one destructive `fetchNow()` (two in
 * `SessionPane`, one in `SyncService`): whoever fetched first consumed the
 * server cursor, persisted to the Rust inbox, and left the other collectors
 * with `[]`. The visible symptom was a system notification with a stale
 * chat list until restart (which re-read `inbox()`).
 *
 * Now only the store fetches. The UI collects [messagesFlow] /
 * [contactsFlow] / [groupsFlow] plus [freshRows] deltas; background delivery
 * collects [messagesFlow] state and diffs against the persisted notify mark,
 * so late subscribers never miss a notification.
 * `fetchMutex` serializes the internal poll loop, wake loop, and any
 * externally triggered [refresh] (service, worker) so consumption happens
 * exactly once and every collector sees the same rows.
 */
internal class NemoVaultStore(val vaultDir: File, client: NemoClient) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val fetchMutex = Mutex()
    private val changes = Mutex()
    private val callMutex = Mutex()
    private val currentCall = MutableStateFlow<CallView?>(null)
    val call = currentCall.asStateFlow()

    /** When the current call got through. Set before [call] says so. */
    @Volatile
    var callSince: TimeMark? = null
        private set

    /** Mute, and how loud the other side is. */
    val sound = CallSound()
    val video = CallVideo { ours -> this.client.pictures(ours) }
    private val currentDial = MutableStateFlow<Dial?>(null)

    /** A call that is still being set up: nobody rings yet and [call] is empty. */
    val dial = currentDial.asStateFlow()
    private val dialMutex = Mutex()
    private var expiry: Job? = null

    @Volatile
    var client: NemoClient = client
        set(value) {
            if (field === value) return
            // Calls belong to the unlocked engine, not the persisted vault.
            field = value
            expiry?.cancel()
            currentCall.value = null
            resetCall()
        }

    /** The chats are open and messages come in. */
    val started = MutableStateFlow(false)
    private var jobs: List<Job> = emptyList()

    val messagesFlow = MutableStateFlow<List<DisplayRow>>(emptyList())
    val contactsFlow = MutableStateFlow<Map<String, String>>(emptyMap())
    val groupsFlow = MutableStateFlow<Map<String, String>>(emptyMap())

    /** Groups this account was removed from. Their chats stay, and a new invite brings them back. */
    val leftGroups = MutableStateFlow<Set<String>>(emptySet())

    /** Currently open conversation, or null on the list page / background. */
    val visibleChatId = MutableStateFlow<String?>(null)

    /** A chat to open, and something to tell, asked for from outside the app's window. */
    val wantedChat = MutableStateFlow<String?>(null)
    val problem = MutableStateFlow<String?>(null)

    /** The answer to a call that is on its way: true to take it, false to end it. */
    val answering = MutableStateFlow<Boolean?>(null)

    /** True while an activity is resumed, or the desktop window is in front. Service uses it to not suppress tray in background. */
    val appForeground = MutableStateFlow(true)

    /** Raw deltas from the last fetch, for notification layers to filter. */
    val freshRows = MutableSharedFlow<List<DisplayRow>>(extraBufferCapacity = 64)

    init {
        scope.launch {
            var filming: NemoClient? = null
            video.camera.collect { on ->
                if (on) filming = this@NemoVaultStore.client
                val c = filming ?: return@collect
                sound.output.loud.value = on
                runCatching { c.setCamera(on) }
                if (!on) return@collect
                launch {
                    try {
                        film(c)
                    } catch (e: FfiException) {
                        video.camera.value = false
                        problem.value = friendlyErrorMessage(e)
                    }
                }
            }
        }
    }

    /** The next call starts with the microphone on and the camera off. */
    private fun resetCall() {
        sound.reset()
        video.camera.value = false
    }

    // Historical invites are not actionable. Refresh from the engine even on
    // empty polls, since expiry can change state without emitting a row.
    suspend fun syncCall(c: NemoClient): Unit = withContext(Dispatchers.IO) {
        callMutex.withLock {
            val next = c.callView()
            val previous = currentCall.value
            if (client !== c || previous == next) return@withLock
            if (next?.phase != "live") {
                callSince = null
            } else if (previous?.phase != "live" || previous.callId != next.callId) {
                callSince = TimeSource.Monotonic.markNow()
            }
            currentCall.value = next
            expiry?.cancel()
            if (next != null && next.expiresAt != 0UL) {
                expiry = scope.launch {
                    delay(next.remainingMillis())
                    if (client !== c || currentCall.value != next) return@launch
                    // Fetch a last-moment answer before the engine times out
                    // an outgoing invite. Incoming expiry needs no network.
                    if (next.phase == "calling") refresh() else syncCall(c)
                }
            }
            onCallChanged(c, previous, next)
            // What was pressed while an outgoing call was set up still counts.
            if (previous?.callId != next?.callId && next?.phase != "calling") resetCall()
        }
    }

    /** Setting up can take seconds, or fail after them, so [dial] says at once who is being called. */
    suspend fun startCall(peerId: String) {
        val c = client
        val mine = Dial(peerId)
        if (!currentDial.compareAndSet(null, mine)) return
        if (call.value == null) resetCall()
        val wanted = { currentDial.value === mine }
        try {
            // A cancelled call may still be setting up. It has to end first.
            dialMutex.withLock {
                if (!wanted()) return
                changeCallRows(c) {
                    val invite = c.startCall(peerId)
                    if (wanted()) listOf(invite) else listOf(invite, c.endCall())
                }
            }
        } catch (e: FfiException) {
            if (wanted()) throw e
        } finally {
            currentDial.compareAndSet(mine, null)
        }
    }

    /** Two people called each other at once. Then one call is enough, and it does not ring. */
    private suspend fun answerCrossedCall(c: NemoClient) {
        val answer = withContext(Dispatchers.IO) { runCatching { c.answerCrossedCall() } }
        if (answer.isFailure || answer.getOrNull() != null) changeCallRows(c) { listOfNotNull(answer.getOrNull()) }
    }

    fun cancelDial() {
        currentDial.value = null
    }

    /** Notification buttons and the open app use the same client and state stream. */
    suspend fun changeCall(c: NemoClient, action: () -> DisplayRow) = changeCallRows(c) { listOf(action()) }

    private suspend fun changeCallRows(c: NemoClient, action: () -> List<DisplayRow>) {
        // Finishing a notification activity must not interrupt a half-completed answer.
        scope.async {
            if (client !== c) return@async
            val rows = try {
                action()
            } finally {
                syncCall(c)
            }
            if (client === c) {
                messagesFlow.update { mergeDisplayRows(it, rows) }
                freshRows.emit(rows)
            }
        }.await()
    }

    /** One after the other, as they were tapped: the engine lets those who wait for it in, in any order. */
    suspend fun <T> inTurn(action: (NemoClient) -> T): T {
        val c = client
        return changes.withLock { withContext(Dispatchers.IO) { action(c) } }
    }

    /** [inTurn], for a reaction or a deletion. The store has it too, even if the page closes meanwhile. */
    suspend fun change(action: (NemoClient) -> DisplayRow): DisplayRow = inTurn { c -> action(c).also(::changed) }

    /** Something was changed on this device. Without it a deleted message would be back with the next [messagesFlow]. */
    fun changed(row: DisplayRow) = messagesFlow.update { mergeDisplayRows(it, listOf(row)) }

    fun seed(contacts: Map<String, String>, groups: Map<String, String>, left: Set<String>) {
        leftGroups.value = left
        if (contacts.isNotEmpty()) contactsFlow.value = contacts
        if (groups.isNotEmpty()) groupsFlow.value = groups
    }

    /** One fetch cycle: mailbox + expiry + roster, published to all collectors. */
    suspend fun refresh(): List<DisplayRow> {
        val c = client
        return fetchMutex.withLock {
            val rows = withContext(Dispatchers.IO) { runCatching { c.fetchNow() }.getOrDefault(emptyList()) }
            val expired = withContext(Dispatchers.IO) { runCatching { c.expireNow() }.getOrDefault(emptyList()) }
            val newRows = rows + expired
            if (newRows.isNotEmpty()) {
                messagesFlow.update { mergeDisplayRows(it, newRows) }
            }
            // Always emit, even when empty: ack-only fetches carry no rows
            // (protocol_ack updates FFI state invisibly), but collectors must
            // still re-run the delivered-marks pass in applyIncoming. Empty
            // emissions write no state, so they never recompose.
            runCatching { freshRows.emit(newRows) }
            if (call.value != null || newRows.any { it.kind.startsWith("call_") }) {
                syncCall(c)
                if (call.value?.phase == "calling") scope.launch { answerCrossedCall(c) }
            }
            val contactRows = withContext(Dispatchers.IO) {
                runCatching { c.listContacts() }.getOrDefault(emptyList())
            }
            val groupRows = withContext(Dispatchers.IO) {
                runCatching { c.listGroups() }.getOrDefault(emptyList())
            }
            if (contactRows.isNotEmpty() || groupRows.isNotEmpty()) {
                contactsFlow.value = contactRows.associate { it.identityId to it.nickname }
                groupsFlow.value = groupRows.associate { it.groupId to it.nickname.ifBlank { "Group" } }
                leftGroups.value = groupRows.left()
            }
            newRows
        }
    }

    /**
     * Full heal from persisted inbox (unlock, Home enter). Cheap deltas stay in [refresh].
     * Nothing may be deleted between reading the inbox and merging it: the merge would bring it back.
     */
    suspend fun reconcile(): List<DisplayRow> = changes.withLock {
        fetchMutex.withLock {
            val c = client
            val inbox = withContext(Dispatchers.IO) { c.inbox() }
            messagesFlow.update { mergeDisplayRows(it, inbox) }
            inbox
        }
    }

    fun start() {
        if (!started.compareAndSet(false, true)) return
        val poll = scope.launch {
            while (isActive) {
                // Foreground polls fast for snappy UI; backgrounded backs off
                // (the wake long-poll stays real-time) to save battery and stay
                // friendly to Doze instead of hammering the radio every 2 s.
                delay(if (appForeground.value) 2_000 else 15_000)
                try {
                    refresh()
                } catch (e: CancellationException) {
                    throw e
                } catch (_: Throwable) {
                }
            }
        }
        val wake = scope.launch {
            while (isActive) {
                try {
                    val c = client
                    withContext(Dispatchers.IO) { c.waitWakeup() }
                    refresh()
                } catch (e: CancellationException) {
                    throw e
                } catch (_: Throwable) {
                    delay(2_000)
                }
            }
        }
        jobs = listOf(poll, wake)
    }

    fun close() {
        jobs.forEach { it.cancel() }
        scope.cancel()
    }

    /** After [close]: waits for what is still on its way to the server, as it is written to the vault afterwards. */
    suspend fun settle() {
        withTimeoutOrNull(SETTLE) { changes.withLock { fetchMutex.withLock { } } }
    }

    private companion object {
        val SETTLE = 15.seconds
    }
}

/**
 * Unlocks the vault. The app can ask for the passphrase while it is still connected in the background,
 * for example after it was swiped away. Then the passphrase is only checked: a new client would not
 * know the call that rings or is on.
 */
internal fun openVault(vaultDir: File, passphrase: String, secret: ByteArray = deviceVaultSecret(vaultDir.absolutePath)): NemoClient {
    val connected = VaultStores.findByPath(vaultDir)?.client ?: return NemoClient.openAt(vaultDir.absolutePath, passphrase, secret)
    checkPassphrase(vaultDir.absolutePath, passphrase, secret)
    return connected
}

/** Registry keyed by vault path; reverse lookup by client instance for services. */
internal object VaultStores {
    private val lock = Any()
    private val byPath = mutableMapOf<String, NemoVaultStore>()
    private val all = MutableStateFlow<List<NemoVaultStore>>(emptyList())

    /** Every unlocked vault. */
    val open = all.asStateFlow()
    private val byClient = IdentityHashMap<NemoClient, NemoVaultStore>()

    fun getOrCreate(vaultDir: File, client: NemoClient): NemoVaultStore {
        synchronized(lock) {
            byClient[client]?.let { return it }
            val key = vaultDir.absolutePath
            val existing = byPath[key]
            if (existing != null) {
                // Same vault reopened (e.g. activity destroyed by swipe, then
                // unlock creates a fresh client): keep the store so its flows
                // stay continuous and existing collectors (service, UI) never
                // wedge on a dead instance. The loops read `client` per
                // iteration, so they pick the new handle up on their own.
                // Genuine identity changes go through remove() on wipe first.
                existing.client = client
                byClient[client] = existing
                return existing
            }
            val store = NemoVaultStore(vaultDir, client)
            byPath[key] = store
            all.value = byPath.values.toList()
            byClient[client] = store
            return store
        }
    }

    fun findByClient(client: NemoClient): NemoVaultStore? {
        synchronized(lock) { return byClient[client] }
    }

    fun findByPath(vaultDir: File): NemoVaultStore? {
        synchronized(lock) { return byPath[vaultDir.absolutePath] }
    }

    /** Updated from Activity onResume/onPause. */
    fun setForeground(foreground: Boolean) {
        synchronized(lock) {
            byPath.values.forEach { it.appForeground.value = foreground }
        }
    }

    fun remove(vaultDir: File): NemoVaultStore? {
        synchronized(lock) {
            val store = byPath.remove(vaultDir.absolutePath) ?: return null
            all.value = byPath.values.toList()
            val stale = byClient.entries.iterator()
            while (stale.hasNext()) {
                if (stale.next().value === store) stale.remove()
            }
            runCatching { store.close() }
            return store
        }
    }
}

/**
 * Peer-viewed seq lookup honoring the read-receipts setting. When receipts
 * are off the shell neither sends marks nor displays others' (WhatsApp
 * rule), so the lookup short-circuits to zero and ticks cap at delivered.
 */
internal fun readUpToOf(store: NemoVaultStore, enabled: Boolean): (String) -> ULong = { id ->
    if (!enabled) {
        0UL
    } else {
        runCatching { store.client.tryReadUpto(id) }.getOrNull() ?: 0UL
    }
}

private suspend fun MutableStateFlow<String?>.takeEach(use: (String) -> Unit): Nothing = collect {
    if (it != null) {
        value = null
        use(it)
    }
}

/**
 * Subscribes the Home UI to the single [NemoVaultStore] owner. Lives here
 * (not in Session.kt) to keep `SessionPane` under the method/function budget.
 */
@Composable
internal fun BindVaultStore(
    store: NemoVaultStore?,
    atHome: Boolean,
    messages: MutableList<DisplayRow>,
    contacts: MutableMap<String, String>,
    groups: MutableMap<String, String>,
    outgoing: MutableMap<String, Boolean>,
    outgoingStatus: MutableMap<String, OutgoingStatus>,
    selectedId: String?,
    readReceiptsEnabled: Boolean,
    groupViews: MutableMap<String, GroupView>,
    onOpenChat: (String) -> Unit,
    onProblem: (String) -> Unit,
) {
    val openChat by rememberUpdatedState(onOpenChat)
    val tell by rememberUpdatedState(onProblem)
    LaunchedEffect(store) { store?.wantedChat?.takeEach { openChat(it) } }
    LaunchedEffect(store) { store?.problem?.takeEach { tell(it) } }

    LaunchedEffect(store, atHome, readReceiptsEnabled) {
        val s = store ?: return@LaunchedEffect
        if (!atHome) return@LaunchedEffect
        s.start()
        // Seed from the store snapshot, then heal from anything the background
        // persisted while we were away. Deltas stream below via freshRows.
        syncGroupViews(s.client, groupViews, readReceiptsEnabled)
        applyIncoming(
            messages,
            s.messagesFlow.value,
            outgoing,
            outgoingStatus,
            ackedUpTo = { id -> runCatching { s.client.tryAckedUpto(id) }.getOrNull() ?: 0UL },
            readUpTo = readUpToOf(s, readReceiptsEnabled),
            groupFullySeen = { id, seq ->
                readReceiptsEnabled && groupViewFullyRead(groupViews[id], seq)
            },
            isGroup = { id -> groupViews.containsKey(id) || groups.containsKey(id) },
        )
        contacts.clear()
        contacts.putAll(s.contactsFlow.value)
        groups.clear()
        groups.putAll(s.groupsFlow.value)
        try {
            s.reconcile()
            // What was deleted while nobody listened here, as between unlocking and the chats.
            val stored = s.messagesFlow.value.mapTo(HashSet(), ::messageListKey)
            messages.removeAll { !it.fetchToken.startsWith("local:") && messageListKey(it) !in stored }
        } catch (_: Throwable) {
        }
    }

    LaunchedEffect(store, atHome, readReceiptsEnabled) {
        val s = store ?: return@LaunchedEffect
        if (!atHome) return@LaunchedEffect
        s.freshRows.collect { rows ->
            syncGroupViews(s.client, groupViews, readReceiptsEnabled)
            applyIncoming(
                messages,
                rows,
                outgoing,
                outgoingStatus,
                ackedUpTo = { id -> runCatching { s.client.tryAckedUpto(id) }.getOrNull() ?: 0UL },
                readUpTo = readUpToOf(s, readReceiptsEnabled),
                groupFullySeen = { id, seq ->
                    readReceiptsEnabled && groupViewFullyRead(groupViews[id], seq)
                },
                isGroup = { id -> groupViews.containsKey(id) || groups.containsKey(id) },
            )
        }
    }

    LaunchedEffect(store, atHome) {
        val s = store ?: return@LaunchedEffect
        if (!atHome) return@LaunchedEffect
        s.contactsFlow.collect { map ->
            contacts.clear()
            contacts.putAll(map)
        }
    }

    LaunchedEffect(store, atHome) {
        val s = store ?: return@LaunchedEffect
        if (!atHome) return@LaunchedEffect
        s.groupsFlow.collect { map ->
            groups.clear()
            groups.putAll(map)
        }
    }

    LaunchedEffect(store, selectedId) {
        store?.visibleChatId?.value = selectedId
        // UI owns its tray row: opening the chat clears the alert locally.
        // The background service never observes this state (decoupled — see
        // SyncService), it only suppresses at post time.
        if (store != null && selectedId != null) {
            runCatching { dismissTrayForChat(store, selectedId) }
        }
    }
}
