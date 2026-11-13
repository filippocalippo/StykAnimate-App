// The library: the Kotlin API over libstyk_android.so (docs/ANDROID.md). No interface toolkit: the only view type it knows
// is the android.view.Surface a host hands it.
plugins {
    alias(libs.plugins.android.library)
    alias(libs.plugins.kotlin.android)
}

android {
    namespace = "com.stykanimate.engine"
    compileSdk = libs.versions.compileSdk.get().toInt()
    // Used by Gradle only to strip native libraries it packages; scripts/android.mjs links them with the same NDK.
    ndkVersion = libs.versions.ndk.get()

    defaultConfig {
        minSdk = libs.versions.minSdk.get().toInt()
        consumerProguardFiles("consumer-rules.pro")
    }

    // libstyk_android.so for each ABI, built by `npm run android:engine` (git-ignored, under engine/target).
    sourceSets["main"].jniLibs.srcDir(rootProject.file("../engine/target/android/jniLibs"))

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
    }
}

dependencies {
    testImplementation(libs.junit)
}

// Packaging without the engine would give an app that fails at its first call: say what to run instead.
val engineLibraries = listOf("arm64-v8a", "x86_64").map { rootProject.file("../engine/target/android/jniLibs/$it/libstyk_android.so") }
val checkEngineLibraries by tasks.registering {
    val libraries = engineLibraries
    inputs.files(libraries.filter { it.exists() })
    doLast {
        val missing = libraries.filterNot { it.exists() }
        if (missing.isNotEmpty()) {
            throw GradleException("The engine library is not built (${missing.joinToString { it.parentFile.name }}): run `npm run android:engine` from the repository root first.")
        }
    }
}
tasks.matching { it.name.startsWith("merge") && it.name.endsWith("JniLibFolders") }.configureEach { dependsOn(checkEngineLibraries) }
