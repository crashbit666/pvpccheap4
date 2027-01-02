import java.util.Properties

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.kotlin.serialization)
    alias(libs.plugins.hilt)
    alias(libs.plugins.ksp)
}

android {
    namespace = "com.crashbit.pvpccheap4"
    compileSdk {
        version = release(37) { minorApiLevel = 2 }
    }

    defaultConfig {
        applicationId = "com.crashbit.pvpccheap4"
        minSdk = 34
        targetSdk = 37
        versionCode = 15
        versionName = "1.9.1"

        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"

        // AdMob ids of the published app, from gradle.properties (they are public:
        // they travel inside the app)
        val admobAppId = providers.gradleProperty("admobAppId").get()
        manifestPlaceholders["admobAppId"] = admobAppId
        buildConfigField("String", "ADMOB_APP_ID", "\"$admobAppId\"")
        buildConfigField("String", "ADMOB_BANNER_ID", "\"${providers.gradleProperty("admobBannerId").get()}\"")
    }

    // Release key from android_app/keystore.properties (not in git). Without it,
    // release builds come out unsigned.
    val keystoreFile = rootProject.file("keystore.properties")
    val releaseSigning = if (keystoreFile.exists()) {
        val props = Properties().apply { keystoreFile.inputStream().use { load(it) } }
        signingConfigs.create("release") {
            storeFile = rootProject.file(props.getProperty("storeFile"))
            storePassword = props.getProperty("storePassword")
            keyAlias = props.getProperty("keyAlias")
            keyPassword = props.getProperty("keyPassword")
        }
    } else null

    buildTypes {
        // Installs next to the app from Google Play (other signature)
        debug {
            applicationIdSuffix = ".debug"
            versionNameSuffix = "-debug"
            // Google's sample ids: test builds never show or click real ads
            manifestPlaceholders["admobAppId"] = "ca-app-pub-3940256099942544~3347511713"
            buildConfigField("String", "ADMOB_APP_ID", "\"ca-app-pub-3940256099942544~3347511713\"")
            buildConfigField("String", "ADMOB_BANNER_ID", "\"ca-app-pub-3940256099942544/9214589741\"")
        }
        release {
            signingConfig = releaseSigning
            // R8: smaller and faster code (Google Play warns when it is off)
            isMinifyEnabled = true
            isShrinkResources = true
            // Native debug symbols inside the AAB: Google Play symbolicates native crashes
            // (without them it warns on every upload)
            ndk { debugSymbolLevel = "FULL" }
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildFeatures {
        compose = true
        buildConfig = true
    }

    // The languages the app is written in. Android lists them in the system's
    // "App languages" screen (the locale config is generated from the values-*
    // folders; the default one is named in res/resources.properties), and the
    // libraries' texts in any other language stay out of the app.
    androidResources {
        generateLocaleConfig = true
        localeFilters += listOf("en", "ca", "es")
    }
    // All three languages travel in every install: whoever picks another app
    // language gets it at once, without waiting for Google Play to download it
    bundle {
        language { enableSplit = false }
    }

    flavorDimensions += "environment"
    productFlavors {
        create("dev") {
            dimension = "environment"
            applicationIdSuffix = ".dev"
            versionNameSuffix = "-dev"
            buildConfigField("String", "BASE_URL", "\"http://10.0.2.2:8080/\"")
        }
        create("prod") {
            dimension = "environment"
            buildConfigField("String", "BASE_URL", "\"https://pvpccheap.crashbit.cat/\"")
        }
    }
}

dependencies {
    // Core
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.webkit)
    implementation(libs.androidx.lifecycle.runtime.ktx)
    implementation(libs.androidx.activity.compose)

    // Compose
    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.compose.ui)
    implementation(libs.androidx.compose.ui.graphics)
    implementation(libs.androidx.compose.ui.tooling.preview)
    implementation(libs.androidx.compose.material3)

    // Navigation
    implementation(libs.navigation3.runtime)
    implementation(libs.navigation3.ui)
    implementation(libs.lifecycle.viewmodel.navigation3)

    // ViewModel
    implementation(libs.lifecycle.viewmodel.compose)
    implementation(libs.lifecycle.runtime.compose)

    // Hilt DI
    implementation(libs.hilt.android)
    ksp(libs.hilt.compiler)
    // Hilt 2.61 bundles a kotlin-metadata-jvm that only reads up to Kotlin 2.4 metadata
    ksp(libs.kotlin.metadata.jvm)
    implementation(libs.hilt.lifecycle.viewmodel.compose)

    // Networking
    implementation(libs.retrofit)
    implementation(libs.retrofit.converter.kotlinx.serialization)
    implementation(libs.kotlinx.serialization.json)
    implementation(libs.okhttp)
    implementation(libs.okhttp.logging)

    // DataStore
    implementation(libs.datastore.preferences)
    implementation(libs.work.runtime.ktx)
    implementation(libs.glance.appwidget)
    implementation(libs.glance.material3)
    implementation(libs.billing.ktx)
    implementation(libs.play.services.location)
    implementation(libs.ads.mobile.sdk)

    // Testing
    testImplementation(libs.junit)
    androidTestImplementation(libs.androidx.junit)
    androidTestImplementation(libs.androidx.espresso.core)
    androidTestImplementation(platform(libs.androidx.compose.bom))
    androidTestImplementation(libs.androidx.compose.ui.test.junit4)
    debugImplementation(libs.androidx.compose.ui.tooling)
    debugImplementation(libs.androidx.compose.ui.test.manifest)
}

kotlin {
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
    }
}

// A bundle for Google Play must carry the real AdMob ids, never Google's sample ones.
// Checked while configuring, so it also works with the configuration cache.
if (gradle.startParameter.taskNames.any { "bundle" in it && "Release" in it }) {
    val ids = providers.gradleProperty("admobAppId").get() + " " + providers.gradleProperty("admobBannerId").get()
    check("ca-app-pub-3940256099942544" !in ids) {
        "gradle.properties still has Google's sample AdMob ids: set admobAppId and admobBannerId"
    }
}
