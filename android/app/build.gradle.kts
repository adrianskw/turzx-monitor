// Turzx Usage phone app and home-screen widget. Shares the package ID with the watch
// companion (and so the signing key) so the Data Layer pairs them.
plugins {
    alias(libs.plugins.android.application)
}

android {
    namespace = "dev.turzx.usage"
    compileSdk {
        version = release(37) { minorApiLevel = 2 }
    }

    defaultConfig {
        applicationId = "dev.turzx.usage"
        minSdk = 26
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
    testImplementation(libs.junit)
    testImplementation(libs.org.json)
}
