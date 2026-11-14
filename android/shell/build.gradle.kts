// The test host: one activity with a SurfaceView, for the instrumented tests and for looking at the engine on a device. It is
// not the product's interface (README.md). Debug signing only: no keystore or signing configuration belongs here.
plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
}

// The ABIs packaged, as in :styk (`-Pstyk.abis`).
val abis = providers.gradleProperty("styk.abis").orNull?.split(",")?.map(String::trim)?.filter(String::isNotEmpty) ?: listOf("arm64-v8a", "x86_64")

android {
    namespace = "com.stykanimate.shell"
    compileSdk = libs.versions.compileSdk.get().toInt()
    ndkVersion = libs.versions.ndk.get()

    defaultConfig {
        // The test host's own id: it is never released. The product app chooses its id when it is made (docs/ANDROID.md).
        applicationId = "com.stykanimate.shell"
        minSdk = libs.versions.minSdk.get().toInt()
        targetSdk = libs.versions.targetSdk.get().toInt()
        versionCode = 1
        versionName = "0.1.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        ndk { abiFilters += abis }
    }

    // The documents the measurement draws (perf/workloads.mjs), written by scripts/android.mjs; the test skips without them.
    sourceSets["androidTest"].assets.srcDir(layout.buildDirectory.dir("test-documents"))

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    testOptions {
        animationsDisabled = true
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
    }
}

dependencies {
    implementation(project(":styk"))
    androidTestImplementation(libs.androidx.test.core)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.test.rules)
    androidTestImplementation(libs.androidx.test.ext.junit)
    androidTestImplementation(libs.junit)
}

/** The repository's fixtures the instrumented tests open, copied into their assets as `fixtures/<name>`. */
abstract class CopyFixtures : DefaultTask() {
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.NAME_ONLY)
    abstract val fixtures: ConfigurableFileCollection

    @get:OutputDirectory
    abstract val output: DirectoryProperty

    @TaskAction
    fun copy() {
        val folder = output.get().asFile.resolve("fixtures")
        folder.deleteRecursively()
        folder.mkdirs()
        fixtures.files.forEach { it.copyTo(folder.resolve(it.name), overwrite = true) }
    }
}

val repository = rootProject.file("..")
val copyFixtures = tasks.register<CopyFixtures>("copyTestFixtures") {
    fixtures.from(
        listOf(
            "engine/tests/containers/project-images.styk",
            "engine/crates/styk-piv/tests/fixtures/modern-media.piv",
            "engine/crates/styk-eval/tests/fixtures/drawlist/outlined-text.json",
            "engine/crates/styk-eval/tests/fixtures/drawlist/drawing-cel.json",
            "engine/crates/styk-eval/tests/fixtures/spatial/mesh-instances.json",
            "engine/crates/styk-eval/tests/fixtures/generators/smoke.json",
            "engine/crates/styk-eval/tests/fixtures/generators/explosions.json",
            "engine/crates/styk-eval/tests/fixtures/vfx/pose-native.json",
        ).map { repository.resolve(it) },
    )
    output.set(layout.buildDirectory.dir("generated/test-fixtures"))
}

androidComponents {
    onVariants { variant ->
        variant.androidTest?.sources?.assets?.addGeneratedSourceDirectory(copyFixtures, CopyFixtures::output)
    }
}
