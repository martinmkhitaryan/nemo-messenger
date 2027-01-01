plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.compose.multiplatform)
}

android {
    namespace = "org.nemo"
    // API 37 is published as platforms;android-37.0 (not android-37).
    compileSdk {
        version = release(37) {
            minorApiLevel = 0
        }
    }
    ndkVersion = "27.2.12479018"
    defaultConfig {
        applicationId = "org.nemo"
        minSdk = 35
        targetSdk = 36
        versionCode = 32
        versionName = "0.16.1"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }
    // Android installs an update only when it is signed with the same key. The
    // debug key is different on every machine, so published builds need their
    // own: see docs/testing.md. Local builds fall back to the debug key.
    val keystore = System.getenv("NEMO_ANDROID_KEYSTORE").orEmpty()
    if (keystore.isNotEmpty()) {
        signingConfigs.create("release") {
            storeFile = file(keystore)
            storePassword = System.getenv("NEMO_ANDROID_KEYSTORE_PASSWORD")
            keyAlias = System.getenv("NEMO_ANDROID_KEY_ALIAS")
            keyPassword = System.getenv("NEMO_ANDROID_KEY_PASSWORD")
        }
    }
    buildTypes {
        release {
            signingConfig = signingConfigs.getByName(if (keystore.isEmpty()) "debug" else "release")
        }
    }
    // One APK per CPU ABI so phones don't ship the emulator .so (and vice versa).
    splits {
        abi {
            isEnable = true
            reset()
            include("arm64-v8a", "x86_64")
            isUniversalApk = false
        }
    }
    packaging {
        jniLibs {
            keepDebugSymbols += setOf("**/libnemo_ffi.so")
        }
    }
}

dependencies {
    implementation(project(":composeApp"))
}

tasks.named("preBuild").configure {
    dependsOn(":composeApp:cargoNdkFfi")
}
