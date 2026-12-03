// Resource-only Watch Face Format (WFF) bundle: no code, just XML + assets.
plugins {
    alias(libs.plugins.android.application)
}

android {
    namespace = "com.adrianskw.watch.face.still"
    compileSdk {
        version = release(37) { minorApiLevel = 2 }
    }

    defaultConfig {
        applicationId = "com.adrianskw.watch.face.still"
        // WFF v4 needs Wear OS 6 (API 36). Keep this in step with the
        // com.google.wear.watchface.format.version property in the manifest.
        minSdk = 36
        targetSdk = 36
        versionCode = 1
        versionName = "1.0"
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            // Sideload-only: sign release with the debug key.
            signingConfig = signingConfigs.getByName("debug")
        }
    }

    // watchface.xml and watch_face_info.xml name the strings and drawables, which lint
    // can't follow, so every resource here would read as unused.
    lint {
        disable += "UnusedResources"
    }
}
