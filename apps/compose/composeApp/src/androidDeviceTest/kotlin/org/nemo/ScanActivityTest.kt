package org.nemo

import android.Manifest
import android.app.Activity
import androidx.camera.view.PreviewView
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performClick
import androidx.core.view.allViews
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import kotlin.test.assertEquals

@RunWith(AndroidJUnit4::class)
class ScanActivityTest {
    @get:Rule
    val compose = createEmptyComposeRule()

    @Test
    fun theCameraRunsAndBackLeavesWithoutALink() {
        val phone = InstrumentationRegistry.getInstrumentation()
        phone.uiAutomation.grantRuntimePermission(phone.targetContext.packageName, Manifest.permission.CAMERA)
        ActivityScenario.launchActivityForResult(ScanActivity::class.java).use { scan ->
            compose.waitUntil(40_000) { scan.showsTheCamera() }
            compose.onNodeWithContentDescription("Back").performClick()
            assertEquals(Activity.RESULT_CANCELED, scan.result.resultCode)
        }
    }

    private fun ActivityScenario<ScanActivity>.showsTheCamera(): Boolean {
        var running = false
        onActivity { page ->
            val picture = page.window.decorView.allViews.filterIsInstance<PreviewView>().firstOrNull()
            running = picture?.previewStreamState?.value == PreviewView.StreamState.STREAMING
        }
        return running
    }
}
