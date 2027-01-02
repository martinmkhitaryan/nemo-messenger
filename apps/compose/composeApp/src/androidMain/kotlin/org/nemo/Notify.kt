package org.nemo

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.platform.LocalContext
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import org.nemo.shared.R
import uniffi.nemo.DisplayRow
import uniffi.nemo.NemoClient
import java.io.File

private const val SYNC_CHANNEL = "nemo_sync"
private const val MSG_CHANNEL = "nemo_message_popups"

/** Up to 0.16.3. It did not pop up. */
private const val QUIET_MSG_CHANNEL = "nemo_message_alerts"

/** Up to 0.14.0. It did not vibrate either. */
private const val STILL_MSG_CHANNEL = "nemo_messages"
private const val SEEN_FILE = "notify_seen"
private val seenLock = Any()

/**
 * One wake-up fetch from the home server, notifying for new incoming rows.
 * Shared by the foreground service (real-time) and the periodic worker
 * (fallback). Never surfaces message content: title is the chat, body is a
 * generic label. System rows (reactions, receipts, deletions, revocations)
 * stay silent.
 *
 * Legacy direct-fetch path. Used when no [NemoVaultStore] owns the client
 * (tests, service race before unlock). Production uses [syncStoreAndNotify],
 * which fetches exactly once via the store so the open chat list sees the
 * same rows that trigger the notification.
 */
internal fun syncNow(client: NemoClient) {
    val ctx = appContext ?: return
    // Single-owner fast path: delegate consumption to the store when present
    // so background fetch cannot steal rows from the open list.
    VaultStores.findByClient(client)?.let { store ->
        // syncNow is blocking; bridge to the suspending store refresh.
        // The worker calls syncStoreAndNotify directly; this covers strays.
        runCatching {
            kotlinx.coroutines.runBlocking { syncStoreAndNotify(store) }
        }
        return
    }
    val rows = runCatching { client.fetchNow() }.getOrNull() ?: return
    val pending = claimPending(ctx, rows)
    if (pending.isEmpty()) return
    val titles = conversationTitles(client)
    for (item in pending) {
        notifyMessage(ctx, titles[item.convId] ?: shortId(item.convId))
    }
}

/**
 * Store-owned refresh + filtered notification. The only production fetch
 * path: exactly one consumer advances the server cursor, every collector
 * (open list via [NemoVaultStore.messagesFlow], tray here) sees the result.
 *
 * Suppression: foreground rows for [NemoVaultStore.visibleChatId] post no
 * tray (the user already sees them). Calls use live engine state separately.
 * Suppressed rows still advance the seen mark so leaving the chat does not
 * re-notify.
 *
 * Callers must pass their own [Context] (service/worker), never the static
 * [appContext]: after a system restart the background components can run
 * before any activity sets it, and a null check here would silently drop
 * background delivery.
 */
internal suspend fun syncStoreAndNotify(store: NemoVaultStore, ctx: Context, post: (Context, String) -> Unit = ::notifyMessage) {
    // The wake loop may have consumed some or all of the delta before this poll.
    store.refresh()
    notifyMessagesState(ctx, store, store.messagesFlow.value, post)
}

/** Overload for call sites that only have the static context (tests, strays). */
internal suspend fun syncStoreAndNotify(store: NemoVaultStore) {
    val ctx = appContext ?: return
    syncStoreAndNotify(store, ctx)
}

/** The service and worker can overlap during a mode switch. Claim each row once before posting. */
private fun claimPending(ctx: Context, rows: List<DisplayRow>): List<PendingNotify> = synchronized(seenLock) {
    val seen = loadSeen(ctx)
    val (pending, next) = pendingNotifies(rows, seen)
    if (next != seen) saveSeen(ctx, next)
    pending
}

/**
 * State-based notify for the service and periodic worker. Diffs the full
 * [messages] snapshot against the persisted mark, so a late subscriber that
 * missed [NemoVaultStore.freshRows] emissions still notifies exactly once.
 */
internal fun notifyMessagesState(
    ctx: Context,
    store: NemoVaultStore,
    messages: List<DisplayRow>,
    post: (Context, String) -> Unit = ::notifyMessage,
) {
    if (messages.isEmpty()) return
    val pending = claimPending(ctx, messages)
    if (pending.isEmpty()) return
    postPending(ctx, store, pending, post)
}

private fun postPending(ctx: Context, store: NemoVaultStore, pending: List<PendingNotify>, post: (Context, String) -> Unit) {
    val visible = store.visibleChatId.value
    val foreground = store.appForeground.value
    for (item in pending) {
        if (!shouldNotifyRow(item.convId, item.kind, visible, foreground)) continue
        post(ctx, notifyTitle(store, item.convId))
    }
}

private fun notifyMessage(ctx: Context, title: String) {
    ensureChannels(ctx)
    if (ContextCompat.checkSelfPermission(ctx, Manifest.permission.POST_NOTIFICATIONS) !=
        PackageManager.PERMISSION_GRANTED
    ) {
        return
    }
    val open = PendingIntent.getActivity(
        ctx,
        0,
        Intent(ctx, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP),
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )
    val notification = NotificationCompat.Builder(ctx, MSG_CHANNEL)
        .setSmallIcon(R.drawable.ic_nemo_notify)
        .setLargeIcon(BitmapFactory.decodeResource(ctx.resources, R.drawable.nemo_brand_round))
        .setContentTitle(title)
        .setContentText("New message")
        // NOTE: no setOnlyAlertOnce here. The tray row is keyed per
        // conversation (see messageNotifyId), so silencing reposts would make
        // every message after the first one arrive silently until the user
        // taps/dismisses the old row: "works once, then never again".
        .setAutoCancel(true)
        .setContentIntent(open)
        .build()
    NotificationManagerCompat.from(ctx).notify(MSG_CHANNEL, messageNotifyId(title), notification)
}

/**
 * Stable tray row per conversation. Post and cancel must use the same id,
 * resolved the same way (nickname or short id fallback).
 */
internal fun messageNotifyId(title: String): Int = title.hashCode()

internal fun messageNotifyId(store: NemoVaultStore, convId: String): Int = messageNotifyId(notifyTitle(store, convId))

/**
 * UI-side tray clear: the user opened this chat, so its alert must not
 * linger (and must not silence the next message via repost dedup).
 * Same per-conversation row id as posting. Reads only the store snapshot —
 * never the engine lock — because this runs on the UI thread while a
 * background fetch may be stuck on an unreachable home. Failures are
 * swallowed; a stale tray row is cosmetic, never fatal.
 */
internal actual fun dismissTrayForChat(store: NemoVaultStore, convId: String) {
    val ctx = appContext ?: return
    runCatching {
        NotificationManagerCompat.from(ctx).cancel(MSG_CHANNEL, messageNotifyId(store, convId))
    }
}

/** In-memory roster only. See [conversationNotifyTitle]. */
private fun notifyTitle(store: NemoVaultStore, convId: String): String =
    conversationNotifyTitle(store.contactsFlow.value, store.groupsFlow.value, convId)

internal fun ensureChannels(ctx: Context) {
    val manager = ctx.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
    if (manager.getNotificationChannel(SYNC_CHANNEL) == null) {
        manager.createNotificationChannel(
            NotificationChannel(
                SYNC_CHANNEL,
                "Background sync",
                NotificationManager.IMPORTANCE_LOW,
            ),
        )
    }
    if (manager.getNotificationChannel(MSG_CHANNEL) == null) {
        val old = listOf(QUIET_MSG_CHANNEL, STILL_MSG_CHANNEL)
        manager.createNotificationChannel(messageChannel(old.firstNotNullOfOrNull { manager.getNotificationChannel(it) }))
        old.forEach { manager.deleteNotificationChannel(it) }
    }
}

internal fun messageChannel(old: NotificationChannel?): NotificationChannel =
    NotificationChannel(MSG_CHANNEL, "Messages", NotificationManager.IMPORTANCE_HIGH).apply {
        keepChoices(old, usual = NotificationManager.IMPORTANCE_DEFAULT)
        enableVibration(old == null || old.id == STILL_MSG_CHANNEL || old.shouldVibrate())
    }

/**
 * Android changes nothing in a channel that is there already, so a change needs a new one. Whoever turned
 * the [old] one down or up, or chose a sound for it, keeps that. [usual] is the importance it began with.
 */
internal fun NotificationChannel.keepChoices(old: NotificationChannel?, usual: Int) {
    if (old == null) return
    if (old.importance != usual || old.hasUserSetImportance()) importance = old.importance
    if (old.hasUserSetSound()) setSound(old.sound, old.audioAttributes)
}

internal fun syncChannelId(): String = SYNC_CHANNEL

internal fun messageChannelId(): String = MSG_CHANNEL

internal actual fun areNotificationsAllowed(): Boolean {
    val ctx = appContext ?: return true
    return NotificationManagerCompat.from(ctx).areNotificationsEnabled()
}

internal actual fun openSystemNotificationSettings() {
    val ctx = appContext ?: return
    val intent = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
        Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, ctx.packageName)
    } else {
        Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", ctx.packageName, null))
    }.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    runCatching { ctx.startActivity(intent) }
}

@androidx.compose.runtime.Composable
internal actual fun rememberEnsureNotifications(onReady: () -> Unit): () -> Unit {
    val latest = androidx.compose.runtime.rememberUpdatedState(onReady)
    val ctx = LocalContext.current
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        latest.value.invoke()
    }
    return {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
            ContextCompat.checkSelfPermission(ctx, Manifest.permission.POST_NOTIFICATIONS) ==
            PackageManager.PERMISSION_GRANTED
        ) {
            latest.value.invoke()
        } else {
            launcher.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }
}

private fun conversationTitles(client: NemoClient): Map<String, String> {
    val titles = mutableMapOf<String, String>()
    runCatching { client.listContacts() }.getOrNull()?.forEach {
        titles[it.identityId] = it.nickname
    }
    runCatching { client.listGroups() }.getOrNull()?.forEach {
        titles[it.groupId] = it.nickname.ifBlank { "Group" }
    }
    return titles
}

private fun loadSeen(ctx: Context): Map<String, ULong> {
    val file = File(ctx.filesDir, SEEN_FILE)
    if (!file.isFile) return emptyMap()
    return file.readLines().mapNotNull { line ->
        val parts = line.split(' ', limit = 2)
        if (parts.size != 2) return@mapNotNull null
        val seq = parts[1].toULongOrNull() ?: return@mapNotNull null
        parts[0] to seq
    }.toMap()
}

private fun saveSeen(ctx: Context, seen: Map<String, ULong>) {
    val text = seen.entries.joinToString("\n") { (id, seq) -> "$id $seq" }
    runCatching { replaceFile(File(ctx.filesDir, SEEN_FILE), text) }
}

internal actual fun forgetNotified() {
    val ctx = appContext ?: return
    synchronized(seenLock) { File(ctx.filesDir, SEEN_FILE).delete() }
}
