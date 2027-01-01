import org.gradle.api.tasks.testing.Test
import org.jetbrains.compose.desktop.application.dsl.TargetFormat
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    alias(libs.plugins.kotlin.multiplatform)
    alias(libs.plugins.compose.multiplatform)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.android.kotlin.multiplatform.library)
    alias(libs.plugins.ktlint)
    alias(libs.plugins.detekt)
}

group = "org.nemo"
version = "0.16.0"

val repoRoot = rootProject.projectDir.parentFile.parentFile
val ffiDebugDir = repoRoot.resolve("target/debug")
val ffiReleaseDir = repoRoot.resolve("target/release")
val engineLibName: String = System.mapLibraryName("nemo_ffi")
val onMac = System.getProperty("os.name").startsWith("Mac")
val minMacVersion = "12.0"
val engineResources = layout.buildDirectory.dir("engine")
val jniLibsDir = project.layout.projectDirectory.dir("src/androidMain/jniLibs")

kotlin {
    jvmToolchain(21)
    android {
        namespace = "org.nemo.shared"
        // API 37 is published as platforms;android-37.0 (not android-37).
        compileSdk {
            version = release(37) {
                minorApiLevel = 0
            }
        }
        minSdk = 35
        androidResources {
            enable = true
        }
        withDeviceTest {
            instrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        }
        compilerOptions {
            jvmTarget.set(JvmTarget.JVM_11)
        }
    }
    jvm("desktop") {
        compilerOptions {
            jvmTarget.set(JvmTarget.JVM_21)
        }
    }

    sourceSets {
        val commonMain by getting {
            dependencies {
                implementation(libs.compose.runtime)
                implementation(libs.compose.foundation)
                implementation(libs.compose.ui)
            }
        }
        val sharedJvm by creating {
            dependsOn(commonMain)
            dependencies {
                implementation(libs.compose.runtime)
                implementation(libs.compose.foundation)
                implementation(libs.compose.animation)
                implementation(libs.compose.material3)
                implementation(libs.compose.ui)
                implementation(libs.compose.material.icons.extended)
                implementation(libs.kotlinx.coroutines.core)
                compileOnly(libs.jna)
                implementation(libs.zxing.core)
            }
            kotlin.srcDir("src/sharedJvm/kotlin")
        }
        val androidMain by getting {
            dependsOn(sharedJvm)
            dependencies {
                implementation("net.java.dev.jna:jna:${libs.versions.jna.get()}@aar")
                implementation(libs.androidx.activity.compose)
                implementation(libs.androidx.camera.camera2)
                implementation(libs.androidx.camera.lifecycle)
                implementation(libs.androidx.camera.view)
                implementation(libs.androidx.core.ktx)
                implementation(libs.androidx.work.runtime)
                implementation(libs.stream.webrtc.android)
            }
        }
        val androidDeviceTest by getting {
            dependencies {
                implementation(kotlin("test"))
                implementation(libs.androidx.compose.ui.test.junit4)
                implementation(libs.androidx.test.ext.junit)
                implementation(libs.androidx.test.runner)
                implementation(libs.androidx.compose.ui.test.manifest)
            }
        }
        val desktopMain by getting {
            dependsOn(sharedJvm)
            dependencies {
                implementation(compose.desktop.currentOs)
                implementation(libs.kotlinx.coroutines.swing)
                implementation(libs.jna)
            }
        }
        val desktopTest by getting {
            dependencies {
                implementation(kotlin("test"))
                implementation(libs.jna)
            }
        }
    }
}

compose.desktop {
    application {
        mainClass = "org.nemo.MainKt"
        // JNA path is set per-task (debug vs release) in afterEvaluate.
        // UniFFI/JNA use reflection heavily; default release ProGuard breaks
        // com.sun.jna.Native static init ("Could not initialize class …Native").
        buildTypes.release.proguard {
            isEnabled.set(false)
        }
        nativeDistributions {
            targetFormats(TargetFormat.Deb)
            // The engine travels inside the app; locateEngine() finds it there.
            appResourcesRootDir.set(engineResources)
            // From `./gradlew suggestRuntimeModules`.
            modules("java.instrument", "jdk.unsupported")
            packageName = if (onMac) "Nemo" else "nemo-messenger"
            packageVersion = "0.16.0"
            description = "Nemo Messenger"
            vendor = "Nemo"
            copyright = "Copyright (c) 2026 Martin Mkhitaryan. AGPL-3.0-only."
            linux {
                debMaintainer = "nemo"
                menuGroup = "Network"
                iconFile.set(project.file("src/desktopMain/resources/nemo_logo_512.png"))
            }
            macOS {
                bundleID = "org.nemo.messenger"
                // macOS does not accept a version that starts with 0: 0.16.0 becomes 1.16.0.
                packageVersion = version.toString().replaceFirst(Regex("^0\\."), "1.")
                minimumSystemVersion = minMacVersion
                appCategory = "public.app-category.social-networking"
                iconFile.set(project.file("packaging/nemo.icns"))
                entitlementsFile.set(project.file("packaging/entitlements.plist"))
                infoPlist {
                    extraKeysRawXml = """
                        <key>NSMicrophoneUsageDescription</key>
                        <string>Nemo uses the microphone for calls.</string>
                        <key>NSCameraUsageDescription</key>
                        <string>Nemo uses the camera for video calls and to scan codes.</string>
                    """.trimIndent()
                }
            }
        }
    }
}

ktlint {
    filter {
        exclude("**/uniffi/**")
        exclude("**/build/**")
    }
}

detekt {
    buildUponDefaultConfig = true
    parallel = true
    config.setFrom(files("$projectDir/config/detekt/detekt.yml"))
    source.setFrom(
        files(
            "src/commonMain/kotlin",
            "src/sharedJvm/kotlin",
            "src/androidMain/kotlin",
            "src/desktopMain/kotlin",
            "src/desktopTest/kotlin",
            "src/androidDeviceTest/kotlin",
        ),
    )
}

tasks.withType<io.gitlab.arturbosch.detekt.Detekt>().configureEach {
    exclude("**/uniffi/**")
    exclude("**/build/**")
}

tasks.register<Exec>("cargoBuildFfi") {
    group = "nemo"
    workingDir = repoRoot
    environment("CARGO_TARGET_DIR", repoRoot.resolve("target").absolutePath)
    commandLine("cargo", "build", "-p", "nemo-ffi", "-p", "nemo-server")
}

tasks.register<Exec>("cargoBuildFfiRelease") {
    group = "nemo"
    workingDir = repoRoot
    environment("CARGO_TARGET_DIR", repoRoot.resolve("target").absolutePath)
    if (onMac) {
        environment("MACOSX_DEPLOYMENT_TARGET", minMacVersion)
        // Hide Homebrew's libraries. An engine linked to them would only start
        // on Macs that have them too.
        environment("PKG_CONFIG_LIBDIR", layout.buildDirectory.dir("no-pkg-config").get().asFile.absolutePath)
    }
    commandLine("cargo", "build", "--release", "-p", "nemo-ffi", "-p", "nemo-server")
}

tasks.register<Exec>("cargoNdkFfi") {
    group = "nemo"
    workingDir = repoRoot
    environment("CARGO_TARGET_DIR", repoRoot.resolve("target").absolutePath)
    val ndk = System.getenv("ANDROID_NDK_HOME")
        ?: System.getenv("ANDROID_NDK_ROOT")
        ?: ""
    if (ndk.isNotEmpty()) {
        environment("ANDROID_NDK_HOME", ndk)
        environment("ANDROID_NDK_ROOT", ndk)
    }
    // Android 16 requires 16 KiB ELF segments; NDK r27 does not default them.
    environment(
        "CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS",
        "-C link-arg=-Wl,-z,max-page-size=16384",
    )
    environment(
        "CARGO_TARGET_X86_64_LINUX_ANDROID_RUSTFLAGS",
        "-C link-arg=-Wl,-z,max-page-size=16384",
    )
    commandLine(
        "cargo",
        "ndk",
        "-t",
        "arm64-v8a",
        "-t",
        "x86_64",
        "-P",
        "35",
        "-o",
        jniLibsDir.asFile.absolutePath,
        "build",
        "-p",
        "nemo-ffi",
        "--release",
    )
}

tasks.register<Exec>("generateUniffi") {
    group = "nemo"
    dependsOn("cargoBuildFfi")
    workingDir = repoRoot
    environment("CARGO_TARGET_DIR", repoRoot.resolve("target").absolutePath)
    commandLine(
        "cargo",
        "run",
        "-p",
        "nemo-ffi",
        "--features",
        "bindgen",
        "--bin",
        "uniffi-bindgen",
        "--",
        "generate",
        "--library",
        "target/debug/$engineLibName",
        "--language",
        "kotlin",
        "--out-dir",
        "apps/compose/composeApp/src/sharedJvm/kotlin",
        "--no-format",
    )
}

val stageEngine = tasks.register<Copy>("stageEngine") {
    group = "nemo"
    dependsOn("cargoBuildFfiRelease")
    from(ffiReleaseDir) { include(engineLibName) }
    into(engineResources.map { it.dir("common") })
}

// Not TargetFormat.Dmg: jpackage signs the app again without our entitlements,
// and leaves out the Applications shortcut when it cannot script the Finder.
tasks.register<Exec>("packageDmg") {
    group = "nemo"
    dependsOn("createDistributable")
    val binaries = layout.buildDirectory.dir("compose/binaries/main").get().asFile
    commandLine(
        repoRoot.resolve("scripts/package-mac-dmg.sh").absolutePath,
        binaries.resolve("app/Nemo.app").absolutePath,
        binaries.resolve("dmg/Nemo-$version.dmg").absolutePath,
    )
}

afterEvaluate {
    tasks.named<Test>("desktopTest") {
        dependsOn("cargoBuildFfi")
        inputs.file(ffiDebugDir.resolve(engineLibName)).withPropertyName("nemoEngine")
        systemProperty("jna.library.path", ffiDebugDir.absolutePath)
        environment("jna.library.path", ffiDebugDir.absolutePath)
        environment("NEMO_BIND_DIR", layout.buildDirectory.dir("test-binds").get().asFile.absolutePath)
    }
    fun org.gradle.api.tasks.JavaExec.withFfi(dir: java.io.File, cargoTask: String) {
        dependsOn(cargoTask)
        systemProperty("jna.library.path", dir.absolutePath)
        environment("jna.library.path", dir.absolutePath)
        jvmArgs = (jvmArgs ?: emptyList()).filterNot { it.startsWith("-Djna.library.path=") } +
            "-Djna.library.path=${dir.absolutePath}"
        // Run a copy: the app loads its classes as it needs them, and crashed when
        // a build replaced them under the open window.
        val copies = temporaryDir
        val built = layout.buildDirectory.get().asFile
        doFirst {
            copies.listFiles()?.forEach { it.deleteRecursively() }
            val copy = copies.resolve(System.nanoTime().toString())
            classpath = files(classpath.map { if (it.startsWith(built)) it.copyTo(copy.resolve(it.name)) else it })
        }
    }
    tasks.findByName("run")?.let { (it as org.gradle.api.tasks.JavaExec).withFfi(ffiDebugDir, "cargoBuildFfi") }
    tasks.findByName("runRelease")?.let {
        (it as org.gradle.api.tasks.JavaExec).withFfi(ffiReleaseDir, "cargoBuildFfiRelease")
    }
    // Desktop installers only. Android packaging must not build host nemo-ffi
    // (that pulls webrtc-audio-processing and needs Meson).
    tasks.matching {
        it.name.startsWith("packageDeb") ||
            it.name.startsWith("packageMsi") ||
            it.name.startsWith("packageDmg") ||
            it.name.startsWith("packageExe") ||
            it.name.startsWith("packageUber") ||
            it.name.startsWith("packageDistribution") ||
            it.name.startsWith("packageRelease") ||
            it.name == "createDistributable" ||
            it.name == "createReleaseDistributable"
    }.configureEach {
        dependsOn(stageEngine)
        // Without this, a change to the engine alone packages the old one again.
        inputs.dir(engineResources).withPropertyName("nemoEngine")
    }
    // `pactl` lists the wireless devices and moves the sound of a call to them.
    tasks.withType<org.jetbrains.compose.desktop.application.tasks.AbstractJPackageTask>()
        .matching { it.name == "packageDeb" || it.name == "packageReleaseDeb" }
        .configureEach { freeArgs.addAll("--linux-package-deps", "pulseaudio-utils") }
    // `run` needs this task too, but not a release build of the engine.
    tasks.named("prepareAppResources") { mustRunAfter(stageEngine) }
    tasks.matching { it.name.contains("AndroidTest") && it.name.startsWith("connected") }.configureEach {
        dependsOn("cargoNdkFfi")
    }
    tasks.matching { it.name.startsWith("connected") && it.name.contains("DeviceTest") }.configureEach {
        dependsOn("cargoNdkFfi")
    }
}
