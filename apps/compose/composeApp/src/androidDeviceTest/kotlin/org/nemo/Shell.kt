package org.nemo

import android.os.ParcelFileDescriptor
import androidx.test.platform.app.InstrumentationRegistry

/** Runs [command] on the phone, waits for its end and returns what it says. */
internal fun shell(command: String): String {
    val out = InstrumentationRegistry.getInstrumentation().uiAutomation.executeShellCommand(command)
    return ParcelFileDescriptor.AutoCloseInputStream(out).use { it.readBytes().decodeToString().trim() }
}
