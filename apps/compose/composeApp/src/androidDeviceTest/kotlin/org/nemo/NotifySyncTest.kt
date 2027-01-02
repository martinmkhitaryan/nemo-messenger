package org.nemo

import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Context
import android.content.ContextWrapper
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.runBlocking
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.nemo.NemoClient
import java.io.File
import java.net.URI
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.test.fail

/**
 * Background sync against a live home server (same requirement as
 * [OnDeviceClientTest]). Covers fetch → diff → persist integration;
 * notification *content* rules are unit-tested in [NotifyDiffTest].
 */
@RunWith(AndroidJUnit4::class)
class NotifySyncTest {
    @Test
    fun syncNowPersistsSeenAndSecondRunStaysSilent() {
        val home = requireHome()
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        val previousAppContext = appContext
        appContext = ctx
        val leftDir = File(ctx.cacheDir, "nb-l-${System.nanoTime()}").also { it.mkdirs() }
        val rightDir = File(ctx.cacheDir, "nb-r-${System.nanoTime()}").also { it.mkdirs() }
        val pass = "correct horse"
        val left = NemoClient.createAt(leftDir.absolutePath, pass, deviceVaultSecret(leftDir.absolutePath))
        val right = NemoClient.createAt(rightDir.absolutePath, pass, deviceVaultSecret(rightDir.absolutePath))
        try {
            left.takeRevocationMnemonic()
            right.takeRevocationMnemonic()
            left.register(home)
            right.register(home)
            val leftId = left.identityIdHex()
            right.addContact(left.mintShareUri(), "Left")
            right.sendText(leftId, "hello bg")

            // POST_NOTIFICATIONS is denied by default: this run must still
            // fetch and persist without crashing, just without posting.
            syncNow(left)
            val seenFile = File(ctx.filesDir, "notify_seen")
            assertTrue(seenFile.isFile, "syncNow must persist the seen high-water mark")
            val before = seenFile.readText()
            assertTrue(before.isNotEmpty())

            syncNow(left)
            assertEquals(before, seenFile.readText(), "second run must not re-notify or rewrite")
        } finally {
            runCatching { left.close() }
            runCatching { right.close() }
            leftDir.deleteRecursively()
            rightDir.deleteRecursively()
            appContext = previousAppContext
        }
    }

    @Test
    fun messagesMakeASoundAndVibrate() {
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        val manager = ctx.getSystemService(NotificationManager::class.java)
        manager.deleteNotificationChannel(messageChannelId())
        // The one of 0.14.0, where the user has turned it down.
        manager.createNotificationChannel(NotificationChannel("nemo_messages", "Messages", NotificationManager.IMPORTANCE_LOW))
        ensureChannels(ctx)
        val channel = manager.getNotificationChannel(messageChannelId())
        assertTrue(channel.shouldVibrate())
        assertNotNull(channel.sound)
        assertEquals(NotificationManager.IMPORTANCE_LOW, channel.importance, "what was set stays")
        assertNull(manager.getNotificationChannel("nemo_messages"))
    }

    /** Android shows a message above other apps only from this importance on. */
    @Test
    fun messagesPopUp() {
        fun before(id: String, importance: Int) = NotificationChannel(id, "Messages", importance)
        assertEquals(NotificationManager.IMPORTANCE_HIGH, messageChannel(null).importance)
        for (id in listOf("nemo_messages", "nemo_message_alerts")) {
            val usual = messageChannel(before(id, NotificationManager.IMPORTANCE_DEFAULT).apply { enableVibration(true) })
            assertEquals(NotificationManager.IMPORTANCE_HIGH, usual.importance, id)
            assertTrue(usual.shouldVibrate(), id)
            val turnedDown = messageChannel(before(id, NotificationManager.IMPORTANCE_LOW))
            assertEquals(NotificationManager.IMPORTANCE_LOW, turnedDown.importance, id)
        }
        // It vibrated unless someone had stopped that.
        assertFalse(messageChannel(before("nemo_message_alerts", NotificationManager.IMPORTANCE_DEFAULT)).shouldVibrate())
    }

    @Test
    fun lateWorkerSharesServiceWatermarkAndConsumesSuppressedRows() {
        val home = requireHome()
        val target = InstrumentationRegistry.getInstrumentation().targetContext
        val dir = File(target.cacheDir, "notify-${System.nanoTime()}").also { it.mkdirs() }
        val ctx = object : ContextWrapper(target) {
            override fun getFilesDir(): File = dir
        }
        val seen = File(dir, "notify_seen")
        // Count post attempts even without POST_NOTIFICATIONS. Tray rows coalesce by title.
        val posts = mutableListOf<String>()
        val post: (Context, String) -> Unit = { _, title -> posts += title }
        val left = NemoClient.create()
        val right = NemoClient.create()
        val store = NemoVaultStore(dir, left)
        try {
            left.register(home)
            right.register(home)
            val leftId = right.addContact(left.mintShareUri(), "Left")
            val rightId = left.addContact(right.mintShareUri(), "Right")
            store.visibleChatId.value = rightId
            store.appForeground.value = false
            runBlocking {
                // Simulate the wake loop winning the fetch, leaving the worker an empty delta.
                right.sendText(leftId, "background")
                val first = store.refresh().single()
                syncStoreAndNotify(store, ctx, post)
                assertEquals(listOf("Right"), posts)
                assertEquals("$rightId ${first.convSeq}", seen.readText())
                syncStoreAndNotify(store, ctx, post)
                notifyMessagesState(ctx, store, store.messagesFlow.value, post)
                assertEquals(1, posts.size, "neither a repeat poll nor service replay may repost")

                store.appForeground.value = true
                right.sendText(leftId, "already visible")
                val second = store.refresh().single()
                syncStoreAndNotify(store, ctx, post)
                assertEquals("$rightId ${second.convSeq}", seen.readText())
                store.appForeground.value = false
                syncStoreAndNotify(store, ctx, post)
                assertEquals(1, posts.size, "leaving the chat must not re-arm a suppressed row")

                right.sendText(leftId, "service first")
                store.refresh()
                notifyMessagesState(ctx, store, store.messagesFlow.value, post)
                assertEquals(2, posts.size)
                syncStoreAndNotify(store, ctx, post)
                assertEquals(2, posts.size, "worker must honor the service mark")

                right.sendText(leftId, "consumed by wake")
                store.refresh()
                right.sendText(leftId, "consumed by worker")
                syncStoreAndNotify(store, ctx, post)
                assertEquals(4, posts.size, "a nonempty worker delta must not hide the earlier row")
            }
        } finally {
            store.close()
            left.close()
            right.close()
            dir.deleteRecursively()
        }
    }

    private fun requireHome(): String {
        val args = InstrumentationRegistry.getArguments()
        val home = args.getString("nemo.home") ?: "http://10.0.2.2:18787"
        try {
            URI("$home/v1/bundle").toURL().openStream().use { it.readBytes() }
        } catch (e: Exception) {
            fail(
                "nemo-server not reachable at $home/v1/bundle. " +
                    "On an emulator bind the host with NEMO_LISTEN=0.0.0.0:18787. ${e.message}",
            )
        }
        return home
    }
}
