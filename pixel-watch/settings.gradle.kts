pluginManagement {
    repositories {
        google()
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

rootProject.name = "pixel-watch"

// Every folder under watchfaces/ or apps/ that has a build.gradle.kts is a module.
// Add a new one by copying an existing folder: no edit needed here.
for (group in listOf("watchfaces", "apps")) {
    rootDir.resolve(group).listFiles()
        ?.filter { it.resolve("build.gradle.kts").isFile }
        ?.sortedBy { it.name }
        ?.forEach { include(":$group:${it.name}") }
}

// The Turzx Usage phone app, its shared code, and its watch companion live in ../android
// (next to the desktop feed they talk to) but build here, as :android:app and so on.
include(":android")
project(":android").projectDir = rootDir.resolve("../android")
for (name in listOf("common", "app", "wear")) {
    include(":android:$name")
}
