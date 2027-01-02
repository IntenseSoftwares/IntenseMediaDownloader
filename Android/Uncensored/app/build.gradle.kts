import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

val localProps = Properties().apply {
    val file = rootProject.file("local.properties")
    if (file.exists()) file.inputStream().use { load(it) }
}

val keystorePath: String? = System.getenv("IMD_ANDROID_KEYSTORE_PATH")
    ?: localProps.getProperty("storeFile")
val keystorePassword: String? = System.getenv("IMD_ANDROID_KEYSTORE_PASSWORD")
    ?: localProps.getProperty("storePassword")
val signingKeyAlias: String? = System.getenv("IMD_ANDROID_KEY_ALIAS")
    ?: localProps.getProperty("keyAlias")
val signingKeyPassword: String? = System.getenv("IMD_ANDROID_KEY_PASSWORD")
    ?: localProps.getProperty("keyPassword")
val requireReleaseSigning = System.getenv("IMD_REQUIRE_RELEASE_SIGNING")
    ?.equals("true", ignoreCase = true) == true
val hasReleaseSigning = !keystorePath.isNullOrBlank() &&
    !keystorePassword.isNullOrBlank() &&
    !signingKeyAlias.isNullOrBlank() &&
    !signingKeyPassword.isNullOrBlank() &&
    file(keystorePath).isFile
if (requireReleaseSigning && !hasReleaseSigning) {
    throw GradleException(
        "IMD_REQUIRE_RELEASE_SIGNING=true but release keystore environment variables are missing or invalid. Refusing to fall back to debug signing.",
    )
}

android {
    namespace = "com.intensesoftwares.intensemediadownloader"
    compileSdk = 35

    defaultConfig {
        applicationId = "com.intensesoftwares.intensemediadownloader.uncensored"
        minSdk = 26
        targetSdk = 35
        versionCode = 70002
        versionName = "7.0.2"

        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        vectorDrawables {
            useSupportLibrary = true
        }
    }

    signingConfigs {
        getByName("debug") {
            enableV1Signing = true
            enableV2Signing = true
            enableV3Signing = true
        }
        if (hasReleaseSigning) {
            create("release") {
                storeFile = file(keystorePath!!)
                storePassword = keystorePassword
                keyAlias = signingKeyAlias
                keyPassword = signingKeyPassword
                enableV1Signing = true
                enableV2Signing = true
                enableV3Signing = true
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            isShrinkResources = false
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
            signingConfig = if (hasReleaseSigning) {
                signingConfigs.getByName("release")
            } else {
                signingConfigs.getByName("debug")
            }
        }
        debug {
            applicationIdSuffix = ".debug"
            versionNameSuffix = "-debug"
        }
    }

    splits {
        abi {
            isEnable = true
            reset()
            include("arm64-v8a", "armeabi-v7a", "x86_64")
            isUniversalApk = true
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    packaging {
        resources {
            excludes += listOf(
                "/META-INF/{AL2.0,LGPL2.1}",
                "META-INF/BCKEY.DSA",
                "META-INF/BCKEY.SF",
                "META-INF/versions/9/OSGI-INF/MANIFEST.MF"
            )
        }
        jniLibs {
            useLegacyPackaging = true
            // Exclude unused 32-bit x86 native binaries from the universal APK without conflicting with splits.abi.
            excludes += listOf("lib/x86/**")
        }
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2024.12.01")
    implementation(composeBom)
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.8.7")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.8.7")
    implementation("androidx.activity:activity-compose:1.9.3")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-graphics")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")
    implementation("androidx.navigation:navigation-compose:2.8.5")
    implementation("androidx.work:work-runtime-ktx:2.10.0")
    implementation("androidx.security:security-crypto:1.1.0-alpha06")

    // Coroutines & networking
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
    implementation("com.squareup.okhttp3:okhttp:4.12.0")

    // Cryptography matching Windows IMD-DC-v1 (Ed25519, X25519, HKDF, ChaCha20-Poly1305, Argon2id)
    implementation("org.bouncycastle:bcprov-jdk18on:1.87")

    // Real yt-dlp + FFmpeg engine for Android Uncensored
    val youtubedlAndroid = "0.18.1"
    implementation("io.github.junkfood02.youtubedl-android:library:$youtubedlAndroid")
    implementation("io.github.junkfood02.youtubedl-android:ffmpeg:$youtubedlAndroid")

    // Local archive conversion (ZIP/TAR/GZIP)
    implementation("org.apache.commons:commons-compress:1.27.1")

    // Unit testing
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20240303")
}
