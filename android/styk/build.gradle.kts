// The library: the Kotlin API over libstyk_android.so (docs/ANDROID.md). No interface toolkit: the only view type it knows
// is the android.view.Surface a host hands it.
plugins {
    alias(libs.plugins.android.library)
    alias(libs.plugins.kotlin.android)
}

// The ABIs packaged: both by default; `-Pstyk.abis=arm64-v8a` for a run on one phone (scripts/android.mjs test does).
val abis = providers.gradleProperty("styk.abis").orNull?.split(",")?.map(String::trim)?.filter(String::isNotEmpty) ?: listOf("arm64-v8a", "x86_64")

android {
    namespace = "com.stykanimate.engine"
    compileSdk = libs.versions.compileSdk.get().toInt()
    // Used by Gradle only to strip native libraries it packages; scripts/android.mjs links them with the same NDK.
    ndkVersion = libs.versions.ndk.get()

    defaultConfig {
        minSdk = libs.versions.minSdk.get().toInt()
        consumerProguardFiles("consumer-rules.pro")
        ndk { abiFilters += abis }
        // The library's own instrumented tests (src/androidTest): what needs the Android framework but not the engine.
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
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
    androidTestImplementation(libs.androidx.test.core)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.test.ext.junit)
    androidTestImplementation(libs.junit)
}

// The JVM tests of the binding load the library built for this computer (`npm run android:build` makes it, with the
// `jni` feature) and skip, saying so, when it is not there: the JNI boundary is then tested without a device.
val jvmLibrary = rootProject.file("../engine/target/debug/" + System.mapLibraryName("styk_android"))
val repository = rootProject.file("..")
tasks.withType<Test>().configureEach {
    systemProperty("styk.jvmLibrary", jvmLibrary.absolutePath)
    systemProperty("styk.repository", repository.absolutePath)
    // The measurement's documents (`npm run android:jvm` generates them; CoreCostTest skips without them).
    systemProperty("styk.testDocuments", layout.buildDirectory.dir("test-documents").get().asFile.absolutePath)
    systemProperty("java.library.path", jvmLibrary.parentFile.absolutePath)
    inputs.files(provider { listOf(jvmLibrary).filter { it.exists() } }).withPropertyName("jvmLibrary")
}

// Packaging without the engine would give an app that fails at its first call: say what to run instead.
val engineLibraries = abis.map { rootProject.file("../engine/target/android/jniLibs/$it/libstyk_android.so") }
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
