package org.nemo

import android.Manifest
import android.app.KeyguardManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.media.AudioAttributes
import androidx.compose.ui.test.ComposeTimeoutException
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performClick
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry
import androidx.test.runner.lifecycle.Stage
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.nemo.CallView
import uniffi.nemo.NemoClient
import uniffi.nemo.VideoPicture
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.test.fail

@RunWith(AndroidJUnit4::class)
class CallNotificationTest {
    @get:Rule
    val compose = createEmptyComposeRule()

    private val ctx = InstrumentationRegistry.getInstrumentation().targetContext
    private val invite = CallView("first", "peer", "ringing", (System.currentTimeMillis() / 1000 + 60).toULong(), false)

    private fun Notification.button(label: String): PendingIntent = actions.single { it.title == label }.actionIntent

    private fun Notification.hangUp(): PendingIntent =
        requireNotNull(extras.getParcelable(Notification.EXTRA_HANG_UP_INTENT, PendingIntent::class.java))

    @Test
    fun incomingHasSeparateCallSpecificActionsAndTimeout() {
        val incoming = callNotification(ctx, invite, "Ada")
        assertEquals(Notification.CATEGORY_CALL, incoming.category)
        assertEquals(incoming.contentIntent, incoming.fullScreenIntent)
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
    fun ringsInARhythmUntilItIsAnswered() {
        val incoming = callNotification(ctx, invite, "Ada")
        assertTrue(incoming.flags and Notification.FLAG_INSISTENT != 0)
        assertEquals(0, callNotification(ctx, invite.copy(phase = "live"), "Ada").flags and Notification.FLAG_INSISTENT)
        val channel = incomingChannel(null)
        assertEquals(channel.id, incoming.channelId)
        assertEquals(listOf(0L, 1_000L, 1_000L), channel.vibrationPattern.toList())
        assertTrue(channel.shouldVibrate())
        // Only with this do others have to wait.
        assertEquals(AudioAttributes.USAGE_NOTIFICATION_RINGTONE, channel.audioAttributes.usage)

        val turnedDown = incomingChannel(NotificationChannel("nemo_incoming_calls", "Incoming calls", NotificationManager.IMPORTANCE_LOW))
        assertEquals(NotificationManager.IMPORTANCE_LOW, turnedDown.importance, "what was set stays")
        assertFalse(turnedDown.shouldVibrate(), "what was set stays")
    }

    @Test
    fun anotherNotificationDoesNotSilenceACall() {
        InstrumentationRegistry.getInstrumentation().uiAutomation
            .grantRuntimePermission(ctx.packageName, Manifest.permission.POST_NOTIFICATIONS)
        val manager = ctx.getSystemService(NotificationManager::class.java)
        ensureChannels(ctx)
        manager.notify(INCOMING_ID, callNotification(ctx, invite, "Ada"))
        try {
            assumeTrue("cannot ring", soon { rings() })
            val message = Notification.Builder(ctx, messageChannelId()).setSmallIcon(android.R.drawable.ic_dialog_info)
            manager.notify(OTHER_ID, message.setContentTitle("Another app").build())
            compose.waitUntil(10_000) { manager.activeNotifications.any { it.id == OTHER_ID } }
            Thread.sleep(1_000)
            assertTrue(rings(), "The call has stopped ringing.")
        } finally {
            manager.cancel(OTHER_ID)
            manager.cancel(INCOMING_ID)
        }
        assertTrue(soon { !rings() }, "It rings although the call is over.")
    }

    /** What Android says it plays right now, over and over: the notification of our call, and no other. */
    private fun rings(): Boolean {
        val playing = Regex("m(?:Sound|Vibrate)NotificationKey=(\\S+)").findAll(shell("dumpsys notification"))
            .map { it.groupValues[1] }.filter { it != "null" }.toList()
        return playing.isNotEmpty() && playing.all { "|${ctx.packageName}|$INCOMING_ID|" in it }
    }

    private fun soon(isSo: () -> Boolean): Boolean {
        repeat(20) {
            if (isSo()) return true
            Thread.sleep(250)
        }
        return false
    }

    @Test
    fun ongoingCallHasOnlyHangUp() {
        val ongoing = callNotification(ctx, invite.copy(phase = "live"), "Ada")
        assertEquals(Notification.CallStyle.CALL_TYPE_ONGOING, ongoing.extras.getInt(Notification.EXTRA_CALL_TYPE))
        assertTrue(ongoing.hangUp().isBroadcast)
        assertNull(ongoing.extras.getParcelable(Notification.EXTRA_ANSWER_INTENT, PendingIntent::class.java))
        assertNull(ongoing.extras.getParcelable(Notification.EXTRA_DECLINE_INTENT, PendingIntent::class.java))
    }

    /** Android ends an app whose service is stopped before it is in the foreground. */
    @Test
    fun aCallThatEndsAtOnceLeavesNothingBehind() {
        val automation = InstrumentationRegistry.getInstrumentation().uiAutomation
        automation.grantRuntimePermission(ctx.packageName, Manifest.permission.RECORD_AUDIO)
        // A microphone service starts only for an app that is on the screen.
        ActivityScenario.launchActivityForResult(ScanActivity::class.java).use {
            repeat(10) {
                startCallService(ctx, invite.copy(phase = "calling"))
                clearCallNotifications(ctx)
            }
            val manager = ctx.getSystemService(NotificationManager::class.java)
            compose.waitUntil(15_000) { manager.activeNotifications.none { it.id == ACTIVE_ID } }
            Thread.sleep(1_000)
            assertTrue(manager.activeNotifications.none { it.id == ACTIVE_ID })
        }
    }

    /** Opt in on a disposable emulator with a TURN-enabled test home. No audible audio assertion. */
    @Test
    fun notificationButtonsDriveTwoClients() = twoClients { caller, peer, store ->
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

    /** The page lies over the lock screen. When the call ends it closes, and the phone is as locked as before. */
    @Test
    fun aLockedPhoneShowsOnlyTheCall() = twoClients { caller, peer, store ->
        val keyguard = ctx.getSystemService(KeyguardManager::class.java)
        shell("locksettings set-pin $PIN")
        try {
            shell("input keyevent KEYCODE_WAKEUP")
            shell("input keyevent KEYCODE_POWER")
            compose.waitUntil(20_000) { keyguard.isDeviceLocked }
            caller.startCall(peer)
            store.refresh()
            compose.waitUntil(30_000) { shows("Answer") }
            assertTrue(keyguard.isDeviceLocked)

            compose.onNodeWithContentDescription("Answer").performClick()
            compose.waitUntil(25_000) { store.call.value?.phase == "live" && shows("Hang up") }
            assertTrue(keyguard.isDeviceLocked)

            compose.onNodeWithContentDescription("Hang up").performClick()
            compose.waitUntil(10_000) { store.call.value == null && !shows("Hang up") }
            assertTrue(keyguard.isDeviceLocked)
        } finally {
            unlock(keyguard)
        }
    }

    /** The emulator has a camera of its own. The other side sees what it films, upright, also while Nemo is not in view. */
    @Test
    fun theCameraShowsTheOtherSideAPicture() = twoClients { caller, peer, store ->
        InstrumentationRegistry.getInstrumentation().uiAutomation.grantRuntimePermission(ctx.packageName, Manifest.permission.CAMERA)
        caller.startCall(peer)
        store.refresh()
        awaitNotification { it.actions.any { action -> action.title == "Answer" } }.button("Answer").send()
        compose.waitUntil(25_000) { store.call.value?.video == true && shows("Turn the camera on") }
        assertTrue(caller.fetchNow().any { it.kind == "call_answer" })

        val seen = mutableMapOf(caller to 0UL, store.client to 0UL)
        fun see(client: NemoClient, what: String, matches: (VideoPicture) -> Boolean) {
            var last = "nothing"
            try {
                // The screen of the app stands still unless a test waits like this.
                compose.waitUntil(40_000) {
                    val next = client.waitPicture(client !== caller, seen.getValue(client), 20u) ?: return@waitUntil false
                    seen[client] = next.number
                    last = "${next.width} x ${next.height}, number ${next.number}"
                    matches(next)
                }
            } catch (e: ComposeTimeoutException) {
                val side = if (client === caller) "The other side" else "Our side"
                throw AssertionError("$side does not see $what, but $last. The camera is on: ${store.video.camera.value}", e)
            }
        }
        fun theySee(what: String, matches: (VideoPicture) -> Boolean) = see(caller, what, matches)

        compose.onNodeWithContentDescription("Turn the camera on").performClick()
        see(store.client, "its own picture, upright") { it.rgba.isNotEmpty() && it.height > it.width }
        theySee("a picture") { it.rgba.isNotEmpty() && it.height > it.width }
        compose.waitUntil(10_000) { shows("You") }

        compose.onNodeWithContentDescription("Turn the camera off").performClick()
        theySee("that the camera is off") { it.rgba.isEmpty() }

        compose.onNodeWithContentDescription("Turn the camera on").performClick()
        theySee("a second picture") { it.rgba.isNotEmpty() }
        shell("input keyevent KEYCODE_HOME")
        compose.waitUntil(20_000) { !inView() }
        var before: ULong? = null
        // More than what was on its way already.
        theySee("new pictures while Nemo is not in view") {
            val first = before ?: it.number.also { number -> before = number }
            it.rgba.isNotEmpty() && it.number > first + 40UL
        }

        shell("input keyevent KEYCODE_SLEEP")
        try {
            theySee("that the screen is off") { it.rgba.isEmpty() }
        } finally {
            unlock(ctx.getSystemService(KeyguardManager::class.java))
        }
        theySee("a picture when the screen is on again") { it.rgba.isNotEmpty() }
        caller.endCall()
        store.refresh()
        withTimeout(10_000) { store.call.first { it == null } }
    }

    /** The tests after this one need an open phone. */
    private fun unlock(keyguard: KeyguardManager) {
        val said = listOf("locksettings clear --old $PIN", "locksettings set-disabled true").map(::shell)
        repeat(40) {
            shell("input keyevent KEYCODE_WAKEUP")
            shell("wm dismiss-keyguard")
            Thread.sleep(500)
            if (!keyguard.isKeyguardLocked) return
            shell("input keyevent KEYCODE_MENU")
        }
        fail("The phone stays locked: $said")
    }

    private fun inView(): Boolean {
        var any = false
        InstrumentationRegistry.getInstrumentation().runOnMainSync {
            any = ActivityLifecycleMonitorRegistry.getInstance().getActivitiesInStage(Stage.RESUMED).isNotEmpty()
        }
        return any
    }

    private fun shows(label: String): Boolean =
        compose.onAllNodesWithContentDescription(label).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()

    private fun twoClients(test: suspend (caller: NemoClient, peer: String, callee: NemoVaultStore) -> Unit) {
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
            runBlocking { test(caller, peer, store) }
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

    private companion object {
        const val PIN = "1234"
        const val OTHER_ID = 77
    }
}
