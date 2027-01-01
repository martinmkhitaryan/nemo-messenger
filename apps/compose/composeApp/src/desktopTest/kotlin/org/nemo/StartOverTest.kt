package org.nemo

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.ImageComposeScene
import androidx.compose.ui.InternalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.pointer.PointerEventType
import uniffi.nemo.NemoClient
import java.awt.Canvas
import java.io.File
import kotlin.io.path.createTempDirectory
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** Taps on the page that unlocks an account, where a new one can be created as well. */
class StartOverTest {
    private val dir = createTempDirectory("nemo-start-over").toFile()
    private val files get() = dir.list().orEmpty().toSet()

    init {
        System.setProperty("jna.library.path", File(repoRoot(), "target/debug").absolutePath)
        NemoClient.createAt(dir.absolutePath, PASS, ByteArray(0)).close()
    }

    private val scene = ImageComposeScene(390, 800) {
        NemoTheme(NemoThemeMode.Light, onModeChange = {}) { SessionPane("Nemo", dir, Modifier.fillMaxSize()) }
    }

    @AfterTest
    fun close() {
        scene.close()
        VaultStores.remove(dir)
        dir.deleteRecursively()
    }

    /** It took a second to unlock. Whoever asked for a new account in that time could never create one again. */
    @Test
    fun nothingIsDeletedWhileTheAccountUnlocks() {
        rest(300)
        click(FIRST_FIELD)
        type(PASS)
        click(UNLOCK)
        rest(100)
        click(NEW_ACCOUNT)
        rest(300)
        click(DELETE)
        until { VaultStores.findByPath(dir)?.started?.value == true }
        click(DELETE)
        rest(300)
        assertTrue(files.containsAll(listOf("kdf.cbor", "store.db")), "$files")
        NemoClient.openAt(dir.absolutePath, PASS, ByteArray(0)).close()
    }

    @Test
    fun aNewAccountTakesThePlaceOfTheOldOne() {
        rest(300)
        click(NEW_ACCOUNT)
        rest(300)
        click(DELETE)
        until { "kdf.cbor" !in files }
        rest(600)
        assertNull(VaultStores.findByPath(dir))
        click(FIRST_FIELD)
        type(NEW_PASS)
        click(SECOND_FIELD)
        type(NEW_PASS)
        click(CREATE)
        until { VaultStores.findByPath(dir) != null }
        assertEquals(setOf("kdf.cbor", "store.db"), files - CARD_MARKS_FILE)
        assertNotNull(NemoClient.openAt(dir.absolutePath, NEW_PASS, ByteArray(0))).close()
    }

    private fun until(done: () -> Boolean) {
        val end = System.nanoTime() + 30_000_000_000L
        while (!done()) {
            check(System.nanoTime() < end) { "Still waiting, with $files" }
            rest(20)
        }
    }

    private fun rest(millis: Int) {
        val end = System.nanoTime() + millis * 1_000_000L
        do {
            scene.render(System.nanoTime())
            Thread.sleep(4)
        } while (System.nanoTime() < end)
    }

    private fun click(at: Offset) {
        for (type in listOf(PointerEventType.Move, PointerEventType.Press, PointerEventType.Release)) {
            scene.sendPointerEvent(type, at)
            rest(8)
        }
    }

    @OptIn(InternalComposeUiApi::class, ExperimentalComposeUiApi::class)
    private fun type(text: String) {
        rest(100)
        for (char in text) {
            val event = java.awt.event.KeyEvent(Canvas(), java.awt.event.KeyEvent.KEY_TYPED, 0, 0, 0, char)
            scene.sendKeyEvent(KeyEvent(Key.Unknown, KeyEventType.Unknown, codePoint = char.code, nativeEvent = event))
        }
        rest(50)
    }

    private companion object {
        const val PASS = "correct horse"
        const val NEW_PASS = "battery staple"
        val FIRST_FIELD = Offset(195f, 330f)
        val UNLOCK = Offset(195f, 405f)
        val SECOND_FIELD = Offset(195f, 404f)
        val CREATE = Offset(195f, 478f)
        val NEW_ACCOUNT = Offset(195f, 748f)
        val DELETE = Offset(250f, 480f)
    }
}
