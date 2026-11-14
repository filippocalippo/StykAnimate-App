// The Android project of StykAnimate (docs/ANDROID.md): the library Kotlin code uses (:styk), a test host (:shell) and the app
// (:app, its interface: docs/ANDROID-INTERFACE.md).
pluginManagement {
    repositories {
        google {
            content {
                includeGroupByRegex("com\\.android.*")
                includeGroupByRegex("com\\.google.*")
                includeGroupByRegex("androidx.*")
            }
        }
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}

rootProject.name = "StykAnimate"
include(":styk", ":shell", ":app")
