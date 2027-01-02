package org.nemo

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Person
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.graphics.drawable.Icon
import android.media.AudioAttributes
import android.media.RingtoneManager
import android.os.Bundle
import android.os.IBinder
import android.util.Log
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.platform.LocalView
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import org.nemo.shared.R
import uniffi.nemo.CallView
import uniffi.nemo.NemoClient
import java.util.concurrent.atomic.AtomicInteger

private const val INCOMING_CHANNEL = "nemo_ringing_calls"

/** Up to 0.16.3. It had no rhythm of its own. */
private const val OLD_INCOMING_CHANNEL = "nemo_incoming_calls"
private const val ACTIVE_CHANNEL = "nemo_active_calls"
internal const val INCOMING_ID = 2
internal const val ACTIVE_ID = 3
private const val ANSWER = "org.nemo.ANSWER"
private const val DECLINE = "org.nemo.DECLINE"
private const val END = "org.nemo.END"

/** Waits for nothing, then a second on and a second off. */
private val RING_RHYTHM = longArrayOf(0, 1_000, 1_000)

// Unlike extras, the identifier participates in PendingIntent equality. Never
// reuse an old action for a different call, including after an identity change.
private fun CallView.token() = "${LocalClient.generation}:$peerId:$callId"

/** Until the service of a call is in the foreground. Android ends an app that stops its service before that. */
private val starting = AtomicInteger()

internal fun startCallService(ctx: Context, call: CallView) {
    starting.incrementAndGet()
    try {
        ctx.startForegroundService(Intent(ctx, CallService::class.java).setIdentifier(call.token()))
    } catch (e: RuntimeException) {
        starting.decrementAndGet()
        throw e
    }
}

/** A service that is still starting sees by itself that its call is over. */
private fun stopCallService(ctx: Context) {
    if (starting.get() == 0) ctx.stopService(Intent(ctx, CallService::class.java))
}

private fun activeStore(): NemoVaultStore? = LocalClient.client?.let(VaultStores::findByClient)

internal fun callNotification(ctx: Context, call: CallView, title: String): Notification {
    val manager = ctx.getSystemService(NotificationManager::class.java)
    val incoming = call.phase == "ringing"
    val channel = if (incoming) {
        incomingChannel(manager.getNotificationChannel(OLD_INCOMING_CHANNEL))
    } else {
        NotificationChannel(ACTIVE_CHANNEL, "Ongoing calls", NotificationManager.IMPORTANCE_LOW)
    }
    manager.createNotificationChannel(channel)
    if (incoming) manager.deleteNotificationChannel(OLD_INCOMING_CHANNEL)
    val flags = PendingIntent.FLAG_IMMUTABLE
    fun open(action: String): PendingIntent {
        val intent = Intent(ctx, CallActivity::class.java).setIdentifier(call.token()).setAction(action)
        return PendingIntent.getActivity(ctx, 0, intent, flags)
    }
    val stop = Intent(ctx, CallActionReceiver::class.java)
        .setIdentifier(call.token())
        .setAction(if (incoming) DECLINE else END)
    val stopIntent = PendingIntent.getBroadcast(ctx, 0, stop, flags)
    val builder = Notification.Builder(ctx, channel.id)
        .setSmallIcon(R.drawable.ic_nemo_notify)
        .setCategory(Notification.CATEGORY_CALL)
        .setVisibility(Notification.VISIBILITY_PRIVATE)
        .setContentIntent(open(Intent.ACTION_VIEW))
        .setOngoing(true)
    if (incoming) {
        // On a phone in use Android shows only the notification, otherwise the call page.
        val icon = Icon.createWithResource(ctx, R.drawable.ic_nemo_notify)
        builder.setContentTitle(title)
            .setContentText("Incoming voice call")
            .setTimeoutAfter(call.remainingMillis().coerceAtLeast(1))
            .setFullScreenIntent(open(Intent.ACTION_VIEW), true)
            .addAction(Notification.Action.Builder(icon, "Decline", stopIntent).build())
            .addAction(Notification.Action.Builder(icon, "Answer", open(ANSWER)).build())
    } else {
        val person = Person.Builder().setName(title).build()
        builder.setStyle(Notification.CallStyle.forOngoingCall(person, stopIntent))
    }
    // Rings and vibrates over and over. Until it ends, Android also lets no other notification play its sound over it.
    return builder.build().also { if (incoming) it.flags = it.flags or Notification.FLAG_INSISTENT }
}

internal fun incomingChannel(old: NotificationChannel?): NotificationChannel =
    NotificationChannel(INCOMING_CHANNEL, "Incoming calls", NotificationManager.IMPORTANCE_HIGH).apply {
        val audio = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_NOTIFICATION_RINGTONE).build()
        setSound(RingtoneManager.getDefaultUri(RingtoneManager.TYPE_RINGTONE), audio)
        keepChoices(old, usual = NotificationManager.IMPORTANCE_HIGH)
        vibrationPattern = RING_RHYTHM
        enableVibration(old == null || old.shouldVibrate())
    }

/** Seen for a moment at most. */
private fun endedCall(ctx: Context): Notification {
    val channel = NotificationChannel(ACTIVE_CHANNEL, "Ongoing calls", NotificationManager.IMPORTANCE_LOW)
    ctx.getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
    return Notification.Builder(ctx, ACTIVE_CHANNEL).setSmallIcon(R.drawable.ic_nemo_notify).build()
}

private fun CallView.title(store: NemoVaultStore): String = store.contactsFlow.value[peerId]?.takeIf { it.isNotBlank() } ?: shortId(peerId)

internal fun clearCallNotifications(ctx: Context) {
    ctx.getSystemService(NotificationManager::class.java).cancel(INCOMING_ID)
    stopCallService(ctx)
}

internal actual fun stopRinging(client: NemoClient) {
    appContext?.getSystemService(NotificationManager::class.java)?.cancel(INCOMING_ID)
}

internal actual fun onCallChanged(client: NemoClient, previous: CallView?, next: CallView?) {
    val ctx = appContext ?: return
    val store = activeStore() ?: return
    if (client !== store.client || store.call.value != next) return
    val manager = ctx.getSystemService(NotificationManager::class.java)
    if (previous?.phase == "ringing") manager.cancel(INCOMING_ID)
    if (next == null || next.phase == "ringing") {
        if (previous != null && previous.phase != "ringing") stopCallService(ctx)
        val allowed = ctx.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
        if (next != null && next.canAnswer() && allowed) {
            // A system notification failure must not interrupt mailbox delivery.
            try {
                manager.notify(INCOMING_ID, callNotification(ctx, next, next.title(store)))
            } catch (e: RuntimeException) {
                Log.w("CallNotifications", "Could not post incoming call", e)
            }
        }
    } else if (previous?.callId != next.callId || previous.phase == "ringing") {
        // Calls are initiated or answered from a visible activity with mic permission.
        try {
            startCallService(ctx, next)
        } catch (_: RuntimeException) {
            stopFailedCall(ctx, store, next)
        }
    }
}

private fun stopFailedCall(ctx: Context, store: NemoVaultStore, call: CallView) {
    CoroutineScope(Dispatchers.Main).launch {
        Toast.makeText(ctx, "Could not start call audio", Toast.LENGTH_SHORT).show()
        runCatching { store.respondToCall(call, answer = false) }
    }
}

/** Only the call, also on a locked phone. The chats stay closed, before and after it. */
internal class CallActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        show(answer = intent.action == ANSWER && savedInstanceState == null)
    }

    /** The page is open already, and Answer was pressed in the notification. */
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        show(answer = intent.action == ANSWER)
    }

    private fun show(answer: Boolean) {
        val store = activeStore()
        val token = intent.identifier
        if (store == null || token == null || store.call.value?.token() != token) {
            Toast.makeText(this, "Call is no longer available", Toast.LENGTH_SHORT).show()
            finishAndRemoveTask()
            return
        }
        val theme = loadThemeMode()
        setContent {
            val call by store.call.collectAsState()
            val current = call
            if (current == null || current.token() != token) {
                LaunchedEffect(Unit) { finishAndRemoveTask() }
            } else {
                val view = LocalView.current
                SideEffect { view.keepScreenOn = current.phase == "ringing" }
                NemoTheme(theme, {}) {
                    CallPage(
                        rememberCallScreen(store, current, autoAnswer = answer) { message ->
                            Toast.makeText(this@CallActivity, message, Toast.LENGTH_SHORT).show()
                        },
                    )
                }
            }
        }
    }
}

/** Decline and Hang up need neither an activity nor microphone permission. */
internal class CallActionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val store = activeStore() ?: return
        val call = store.call.value ?: return
        val action = if (call.phase == "ringing") DECLINE else END
        if (intent.identifier != call.token() || intent.action != action) return
        val pending = goAsync()
        CoroutineScope(Dispatchers.Main).launch {
            try {
                store.respondToCall(call, answer = false)
            } catch (e: Exception) {
                Toast.makeText(context, friendlyErrorMessage(e), Toast.LENGTH_SHORT).show()
            } finally {
                pending.finish()
            }
        }
    }
}

/** Keep Android's access to the microphone and the camera, and the Hang up action, while the user switches apps. */
internal class CallService : Service() {
    private val scope = MainScope()
    private var camera: Job? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val store = activeStore()
        fun call() = store?.call?.value?.takeIf { it.phase != "ringing" && intent?.identifier == it.token() }
        val asked = call()
        try {
            // Also for a call that is over by now: every start has to end here.
            val notification = if (store == null || asked == null) endedCall(this) else callNotification(this, asked, asked.title(store))
            startForeground(ACTIVE_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE)
            starting.decrementAndGet()
            // Only now: whoever ended the call before this has left it to us.
            if (store == null || call() == null) {
                stopSelf(startId)
            } else {
                CallAudio.start(this, store.client, store.sound)
                camera?.cancel()
                camera = scope.launch { store.video.camera.collectLatest { on -> if (on) film(store, notification) } }
            }
        } catch (_: RuntimeException) {
            starting.set(0)
            if (store != null && asked != null) stopFailedCall(applicationContext, store, asked)
            stopSelf(startId)
        }
        return START_NOT_STICKY
    }

    /** Goes on outside Nemo, which Android wants to know while Nemo is still in view. A dark screen is a pause. */
    private suspend fun film(store: NemoVaultStore, notification: Notification) {
        try {
            val both = ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE or ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA
            startForeground(ACTIVE_ID, notification, both)
            screenIsOn(this).collectLatest { on -> if (on) filmWithPhone(this, store.client) }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Log.w("CallService", "Could not open the camera", e)
            Toast.makeText(this, "Could not open the camera", Toast.LENGTH_SHORT).show()
            store.video.camera.value = false
        }
    }

    override fun onDestroy() {
        scope.cancel()
        CallAudio.stop()
        stopForeground(STOP_FOREGROUND_REMOVE)
        super.onDestroy()
    }
}
