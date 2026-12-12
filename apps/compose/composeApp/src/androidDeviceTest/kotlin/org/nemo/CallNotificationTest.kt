package org.nemo

import android.Manifest
import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.nemo.CallView
import uniffi.nemo.NemoClient
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertNotEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

@RunWith(AndroidJUnit4::class)
class CallNotificationTest {
    private val ctx = InstrumentationRegistry.getInstrumentation().targetContext
    private val invite = CallView("first", "peer", "ringing", (System.currentTimeMillis() / 1000 + 60).toULong())

    private fun Notification.button(label: String): PendingIntent = actions.single { it.title == label }.actionIntent

    private fun Notification.hangUp(): PendingIntent =
        requireNotNull(extras.getParcelable(Notification.EXTRA_HANG_UP_INTENT, PendingIntent::class.java))

    @Test
    fun incomingHasSeparateCallSpecificActionsAndTimeout() {
        val incoming = callNotification(ctx, invite, "Ada")
        assertEquals(Notification.CATEGORY_CALL, incoming.category)
        assertNull(incoming.fullScreenIntent)
        assertTrue(incoming.timeoutAfter in 1..60_000L)
        val answer = incoming.button("Answer")
        val decline = incoming.button("Decline")
        assertTrue(answer.isActivity && answer.isImmutable)
        assertTrue(decline.isBroadcast && decline.isImmutable)
        assertNotEquals(incoming.contentIntent, answer)
        val other = callNotification(ctx, invite.copy(callId = "second"), "Ada")
        assertNotEquals(answer, other.button("Answer"))
        assertNotEquals(decline, other.button("Decline"))
    }

    @Test
    fun ongoingCallHasOnlyHangUp() {
        val ongoing = callNotification(ctx, invite.copy(phase = "live"), "Ada")
        assertEquals(Notification.CallStyle.CALL_TYPE_ONGOING, ongoing.extras.getInt(Notification.EXTRA_CALL_TYPE))
        assertTrue(ongoing.hangUp().isBroadcast)
        assertNull(ongoing.extras.getParcelable(Notification.EXTRA_ANSWER_INTENT, PendingIntent::class.java))
        assertNull(ongoing.extras.getParcelable(Notification.EXTRA_DECLINE_INTENT, PendingIntent::class.java))
    }

    /** Opt in on a disposable emulator with a TURN-enabled test home. No audible audio assertion. */
    @Test
    fun notificationButtonsDriveTwoClients() {
        val home = InstrumentationRegistry.getArguments().getString("nemoCallHome").orEmpty()
        assumeTrue("Requires a TURN-enabled test home", home.isNotEmpty())
        val automation = InstrumentationRegistry.getInstrumentation().uiAutomation
        automation.grantRuntimePermission(ctx.packageName, Manifest.permission.POST_NOTIFICATIONS)
        automation.grantRuntimePermission(ctx.packageName, Manifest.permission.RECORD_AUDIO)
        val previous = appContext
        val previousClient = LocalClient.client
        val caller = NemoClient.create()
        val callee = NemoClient.create()
        val dir = File(ctx.cacheDir, "call-test-${System.nanoTime()}")
        val store = VaultStores.getOrCreate(dir, callee)
        try {
            appContext = ctx.applicationContext
            LocalClient.client = callee
            caller.register(home)
            callee.register(home)
            val peer = caller.addContact(callee.mintShareUri(), "Callee")
            callee.addContact(caller.mintShareUri(), "Caller")
            runBlocking {
                caller.startCall(peer)
                store.refresh()
                val incoming = awaitNotification { it.actions.any { action -> action.title == "Decline" } }
                incoming.button("Decline").send()
                withTimeout(10_000) { store.call.first { it == null } }
                assertTrue(caller.fetchNow().any { it.kind == "call_reject" })

                caller.startCall(peer)
                store.refresh()
                val second = awaitNotification { it.contentIntent != incoming.contentIntent }
                assertNotEquals(incoming.contentIntent, second.contentIntent)
                second.button("Answer").send()
                withTimeout(25_000) { store.call.first { it?.phase == "live" } }
                assertTrue(caller.fetchNow().any { it.kind == "call_answer" })
                val ongoing = awaitNotification {
                    it.extras.getInt(Notification.EXTRA_CALL_TYPE) == Notification.CallStyle.CALL_TYPE_ONGOING
                }
                ongoing.hangUp().send()
                withTimeout(10_000) { store.call.first { it == null } }
                assertTrue(caller.fetchNow().any { it.kind == "call_end" })
            }
        } finally {
            clearCallNotifications(ctx)
            VaultStores.remove(dir)
            LocalClient.client = previousClient
            appContext = previous
            caller.close()
            callee.close()
        }
    }

    private suspend fun awaitNotification(matches: (Notification) -> Boolean): Notification = withTimeout(10_000) {
        val manager = ctx.getSystemService(NotificationManager::class.java)
        var result: Notification? = null
        while (result == null) {
            delay(50)
            result = manager.activeNotifications.map { it.notification }.firstOrNull {
                it.category == Notification.CATEGORY_CALL && matches(it)
            }
        }
        result
    }
}
