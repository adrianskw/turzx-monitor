// Code and resources shared by the phone app and the watch companion: the snapshot model,
// refresh cadence, Data Layer paths, the event log, and the brand logos.
plugins {
    alias(libs.plugins.android.library)
}

android {
    namespace = "dev.turzx.usage.common"
    compileSdk {
        version = release(37) { minorApiLevel = 2 }
    }

    defaultConfig {
        minSdk = 26
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

dependencies {
    api(libs.play.services.wearable)
    testImplementation(libs.junit)
    testImplementation(libs.org.json)
}
