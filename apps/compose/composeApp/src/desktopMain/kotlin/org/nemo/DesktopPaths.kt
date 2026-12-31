package org.nemo

import java.io.File

/** File name of the engine on this system: `libnemo_ffi.so`, `libnemo_ffi.dylib` or `nemo_ffi.dll`. */
internal val engineLibName: String = System.mapLibraryName("nemo_ffi")

/** Where vaults and preferences live. */
internal val dataDir: File = File(System.getProperty("user.home")).resolve(
    if (System.getProperty("os.name").startsWith("Mac")) "Library/Application Support/nemo" else ".local/share/nemo",
)

/** Set by the launcher of an installed app, not by `./gradlew run`. */
internal val isInstalled: Boolean = System.getProperty("jpackage.app-path") != null

/**
 * Tell JNA where the engine is. Gradle passes the path itself. An installed app
 * has the engine among its resources; a checkout has it under `target`.
 */
internal fun locateEngine() {
    if (!System.getProperty("jna.library.path").isNullOrBlank()) return
    val target = repoRoot().resolve("target")
    listOfNotNull(
        System.getProperty("compose.application.resources.dir")?.let(::File),
        target.resolve("release"),
        target.resolve("debug"),
    ).firstOrNull { it.resolve(engineLibName).isFile }
        ?.let { System.setProperty("jna.library.path", it.absolutePath) }
}

internal fun repoRoot(): File {
    var dir = File(System.getProperty("user.dir")).absoluteFile
    repeat(8) {
        if (File(dir, "crates/nemo-ffi").isDirectory) return dir
        dir = dir.parentFile ?: return File(".")
    }
    return File(".")
}
