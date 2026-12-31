package org.nemo

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.Button
import androidx.compose.material3.Text
import androidx.compose.ui.ImageComposeScene
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asComposeImageBitmap
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.unit.Density
import org.jetbrains.skia.Bitmap
import uniffi.nemo.GroupMember
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

class SettingsPanelTest {
    // As long as the longest contact link: a 401-byte card plus the delivery token.
    private val link = "nemo:1:" + "aZ09-_".repeat(90) + "#" + "0f".repeat(32)

    @Test
    fun callsAreOffWhereTheyWouldBypassTor() {
        assertEquals(listOf("normal", "private"), listOf("normal", "private", "high", "maximum").filter(::callsAllowed))
    }

    /** The logo covers a part of the code, so it must be readable as drawn. */
    @Test
    fun codeOnTheCardCanBeScannedInEveryTheme() {
        for (mode in NemoThemeMode.entries) {
            assertEquals(link, scan(width = 390, height = 844, mode = mode, beside = false), "phone, $mode")
            assertEquals(link, scan(width = 340, height = 800, mode = mode, beside = true), "computer, $mode")
            assertEquals(link, scan(width = 390, height = 844, mode = mode, beside = false, add = true), "add, $mode")
        }
    }

    @Test
    fun timersReadAsWords() {
        assertEquals("off", timerLabel(0UL))
        assertEquals("30 seconds", timerLabel(30UL))
        assertEquals("1 hour", timerLabel(3_600UL))
        assertEquals("90 minutes", timerLabel(5_400UL))
        assertEquals("1 day", timerLabel(86_400UL))
        assertEquals("7 days", timerLabel(604_800UL))
    }

    @Test
    fun timerChoicesReadAsWords() {
        assertEquals("Never", timerChoice(0UL))
        assertEquals("After 1 week", timerChoice(604_800UL))
        assertEquals("After 90 minutes", timerChoice(5_400UL))
    }

    /** White letters must be readable on every circle, and the circle must show on every dark surface. */
    @Test
    fun picturesStandOutInMonoDark() {
        val surfaces = listOf(Color(0xFF141414), Color(0xFF232323), Color(0xFF2E2E2E))
        for (circle in listOf("Alice", "Dora", "Weekend", "Trip", "9", "Bob", "Zoe").map { avatarColor(it, MonoAvatarsDark) }) {
            assertTrue(contrast(Color.White, circle) >= 4.5f, "letters on $circle")
            surfaces.forEach { assertTrue(contrast(circle, it) >= 1.5f, "$circle on $it") }
        }
    }

    private fun contrast(a: Color, b: Color): Float {
        val (dark, light) = listOf(a.luminance(), b.luminance()).sorted()
        return (light + 0.05f) / (dark + 0.05f)
    }

    @Test
    fun fingerprintsLookTheSameInSettingsAndInTheChat() {
        val id = "0123456789abcdef".repeat(4)
        val groups = fingerprintGroups(id)
        assertEquals(8, groups.size)
        assertEquals("01234567", groups.first())
        // The engine's own fingerprint has spaces already.
        assertEquals(groups, fingerprintGroups(groups.joinToString(" ")))
    }

    @Test
    fun membersWithoutANameShowTheirId() {
        val id = "ab".repeat(32)
        assertEquals("You", memberName(GroupMember(id, "c", "", true)))
        assertEquals("Bob", memberName(GroupMember(id, "c", "Bob", false)))
        assertEquals("ababab…", memberName(GroupMember(id, "c", "", false)))
    }

    @Test
    fun buttonsGoBelowEachOtherBeforeTheirWordsBreak() {
        val (link, number) = buttonsIn(400)
        assertEquals(link.top, number.top)
        assertTrue(link.right < number.left)

        val (above, below) = buttonsIn(280)
        assertTrue(above.bottom < below.top)
        assertEquals(above.width, below.width)
        assertEquals(link.height, below.height)
    }

    private fun buttonsIn(width: Int): List<Rect> {
        val bounds = arrayOf(Rect.Zero, Rect.Zero)
        val scene = ImageComposeScene(width, 300) {
            CardButtons {
                listOf("Copy one-time link", "Fingerprint").forEachIndexed { i, words ->
                    Button({}, Modifier.onGloballyPositioned { bounds[i] = it.boundsInRoot() }) { Text(words) }
                }
            }
        }
        scene.render()
        scene.close()
        return bounds.toList()
    }

    @Test
    fun serverIsShownByName() {
        assertEquals("chat.example.org", hostOf("https://chat.example.org/"))
        assertEquals("localhost:8443", hostOf("https://localhost:8443"))
    }

    private fun scan(width: Int, height: Int, mode: NemoThemeMode, beside: Boolean, add: Boolean = false): String? {
        val scale = 2
        val scene = ImageComposeScene(width * scale, height * scale, Density(scale.toFloat())) {
            NemoTheme(mode, onModeChange = {}) {
                if (add) {
                    val actions = NewChatActions({}, {}, {}, { NemoLink.Unusable("") }, {}, { _, _ -> }, {}, {}, {})
                    val state = AddState(link, shareFailed = false, contacts = emptyMap(), invite = "", busy = false)
                    NewChatPanel(state, actions, beside, Modifier.fillMaxSize())
                } else {
                    SettingsPanel(connected(link), noActions(), beside, Modifier.fillMaxSize())
                }
            }
        }
        return try {
            val image = scene.render()
            val pixels = Bitmap.makeFromImage(image).asComposeImageBitmap().toPixelMap().buffer
            decodeQrArgb(pixels, image.width, image.height)
        } finally {
            scene.close()
        }
    }
}

internal fun connected(link: String) = SettingsState(
    registered = true,
    homeUrl = "https://chat.example.org",
    shareUri = link,
    shareFailed = false,
    fingerprint = "d428cda8 346f38e2 6d28b2af 06b0b859 f5fd525f 3fef6e13 263dbb90 e10ad747",
    privacyMode = "normal",
    readReceipts = true,
    notifyMode = NemoNotifyMode.Foreground,
    notificationsAllowed = true,
    busy = false,
)

internal fun noActions() = SettingsActions({}, {}, {}, {}, {}, {}, {}, {}, {})
