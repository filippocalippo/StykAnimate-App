// StykAnimate's Android app: the Kotlin interface (Jetpack Compose) over the application core (docs/ANDROID-INTERFACE.md).
// It reads the core's facts and sends it commands through the library (:styk); it computes nothing about a document.
// Debug signing only: no keystore or signing configuration belongs here.
plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.paparazzi)
}

// The ABIs packaged, as in :styk (`-Pstyk.abis=arm64-v8a` for a run on one phone).
val abis = providers.gradleProperty("styk.abis").orNull?.split(",")?.map(String::trim)?.filter(String::isNotEmpty) ?: listOf("arm64-v8a", "x86_64")

android {
    namespace = "com.stykanimate.app"
    compileSdk = libs.versions.compileSdk.get().toInt()
    ndkVersion = libs.versions.ndk.get()

    defaultConfig {
        // Confirmed by the owner (14 November 2026). An application id cannot change after a first store release.
        applicationId = "com.stykanimate.app"
        minSdk = libs.versions.minSdk.get().toInt()
        targetSdk = libs.versions.targetSdk.get().toInt()
        versionCode = 1
        versionName = "0.1.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        ndk { abiFilters += abis }
    }

    // A repeatable CPU baseline for instrumented device comparisons. No runtime override,
    // extra permission or change to the normal (including release) backend policy.
    buildTypes {
        debug {
            buildConfigField("boolean", "RASTER_PROBE", (providers.gradleProperty("styk.rasterProbe").orNull == "true").toString())
        }
        release { buildConfigField("boolean", "RASTER_PROBE", "false") }
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    packaging {
        // 16 KB pages: the engine library is stored uncompressed and page-aligned in the APK, so it maps in place.
        jniLibs.useLegacyPackaging = false
    }

    testOptions {
        animationsDisabled = true
        unitTests.isReturnDefaultValues = true
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
    }
}

dependencies {
    implementation(project(":styk"))
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.ui.graphics)
    implementation(libs.compose.foundation)
    implementation(libs.compose.animation)
    implementation(libs.compose.material3)
    implementation(libs.compose.ui.tooling.preview)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.core.ktx)
    debugImplementation(libs.compose.ui.tooling)
    debugImplementation(libs.compose.ui.test.manifest)

    testImplementation(libs.junit)

    androidTestImplementation(platform(libs.compose.bom))
    androidTestImplementation(libs.compose.ui.test.junit4)
    // Compose's transitive Espresso 3.5.0 reflects on InputManager.getInstance, removed on API 36.
    androidTestImplementation(libs.androidx.test.espresso)
    androidTestImplementation(libs.androidx.test.core)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.test.rules)
    androidTestImplementation(libs.androidx.test.ext.junit)
    androidTestImplementation(libs.junit)
}

val repository = rootProject.file("..")

/** The sample project Home offers until the Home task brings the real list: a repository project, three figures posed on six keys. */
val sample = "engine/tests/edit/motion-path.document.json"

/**
 * Files of the repository the app ships, copied at build time (never kept twice in the repository): the design system's
 * fonts as font resources, and the sample project Home offers.
 */
abstract class CopyRepositoryFiles : DefaultTask() {
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.NAME_ONLY)
    abstract val files: ConfigurableFileCollection

    /** The folder inside [output] they go to ("font", "samples"). */
    @get:Input
    abstract val folder: Property<String>

    /** Each file's name in the app, in the order of [files]. */
    @get:Input
    abstract val names: ListProperty<String>

    @get:OutputDirectory
    abstract val output: DirectoryProperty

    @TaskAction
    fun copy() {
        val target = output.get().asFile.resolve(folder.get())
        target.deleteRecursively()
        target.mkdirs()
        files.files.zip(names.get()).forEach { (file, name) -> file.copyTo(target.resolve(name), overwrite = true) }
    }
}

// The interface's typefaces: Inter and Inter Tight, variable, the files the desktop's text system reads (styk-design).
val copyFonts = tasks.register<CopyRepositoryFiles>("copyStykFonts") {
    files.from(repository.resolve("engine/crates/styk-design/fonts/Inter.ttf"), repository.resolve("engine/crates/styk-design/fonts/InterTight.ttf"))
    folder.set("font")
    names.set(listOf("inter.ttf", "inter_tight.ttf"))
    output.set(layout.buildDirectory.dir("generated/styk/res"))
}

// The sample project Home opens (docs/ANDROID-INTERFACE.md, "Home"): until the Home task brings the real samples.
val copySamples = tasks.register<CopyRepositoryFiles>("copyStykSamples") {
    files.from(repository.resolve(sample))
    folder.set("samples")
    names.set(listOf("sample.json"))
    output.set(layout.buildDirectory.dir("generated/styk/assets"))
}

androidComponents {
    onVariants { variant ->
        variant.sources.res?.addGeneratedSourceDirectory(copyFonts, CopyRepositoryFiles::output)
        variant.sources.assets?.addGeneratedSourceDirectory(copySamples, CopyRepositoryFiles::output)
    }
}

// The JVM tests run the real core through the binding built for this computer (`npm run android:build` makes it), as
// :styk's do, and skip saying so when it is not built. The screenshot tests (Paparazzi) render in the same JVM.
val jvmLibrary = repository.resolve("engine/target/debug/" + System.mapLibraryName("styk_android"))
tasks.withType<Test>().configureEach {
    systemProperty("styk.jvmLibrary", jvmLibrary.absolutePath)
    systemProperty("java.library.path", jvmLibrary.parentFile.absolutePath)
    systemProperty("styk.repository", repository.absolutePath)
    systemProperty("styk.sample", sample)
    // `-Pstyk.shots=record` writes the recorded pictures the comparison reads; `compare` compares with them; otherwise the
    // pictures are only written (android/app/build/shots/).
    systemProperty("styk.shots", providers.gradleProperty("styk.shots").orElse("write").get())
    systemProperty("styk.shotsDir", layout.buildDirectory.dir("shots").get().asFile.absolutePath)
    systemProperty("styk.shotsRecorded", layout.buildDirectory.dir("shots-recorded").get().asFile.absolutePath)
    inputs.files(provider { listOf(jvmLibrary).filter { it.exists() } }).withPropertyName("jvmLibrary")
    // `-Pstyk.tests=flows`: every JVM test but the screenshots (`npm run android:ui-test`); `shots`: the screenshots alone
    // (`npm run android:shots`); neither: all of them (`npm run android:jvm`, CI).
    when (providers.gradleProperty("styk.tests").orNull) {
        "flows" -> filter.excludeTestsMatching("*Shots")
        "shots" -> filter.includeTestsMatching("*Shots")
    }
    // At most 3 GB of heap between Gradle and the tests on a shared machine; the core and layoutlib need about one.
    maxHeapSize = "1g"
    maxParallelForks = 1
}

// The screenshot writer receives Paparazzi's pictures as java.awt images: the JVM tests compile against the JDK as well as
// android.jar (they run on the JDK in any case).
tasks.withType<org.jetbrains.kotlin.gradle.tasks.KotlinCompile>().matching { it.name.endsWith("UnitTestKotlin") }.configureEach {
    compilerOptions.noJdk.set(false)
}
