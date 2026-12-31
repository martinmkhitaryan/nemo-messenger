package org.nemo

import android.os.ParcelFileDescriptor
import androidx.test.platform.app.InstrumentationRegistry

/** Runs [command] on the phone and waits for its end. */
internal fun shell(command: String) {
    val out = InstrumentationRegistry.getInstrumentation().uiAutomation.executeShellCommand(command)
    ParcelFileDescriptor.AutoCloseInputStream(out).use { it.readBytes() }
}
