// Turzx watch companion: the Usage and Agents tiles and the agent complications.
plugins {
    alias(libs.plugins.android.application)
}

android {
    namespace = "dev.turzx.usage.wear"
    compileSdk {
        version = release(37) { minorApiLevel = 2 }
    }

    defaultConfig {
        applicationId = "dev.turzx.usage"
        minSdk = 30
        targetSdk = 36
        versionCode = 15
        versionName = "0.5.2"
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

dependencies {
    implementation(project(":android:common"))
    implementation(libs.wear)
    implementation(libs.wear.remote.interactions)
    implementation(libs.wear.tiles)
    implementation(libs.wear.protolayout)
    implementation(libs.concurrent.futures)
    implementation(libs.watchface.complications.data.source)
    testImplementation(libs.junit)
    testImplementation(libs.org.json)
}
