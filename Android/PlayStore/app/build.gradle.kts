import org.jetbrains.kotlin.gradle.dsl.JvmTarget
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
val keystoreProps = Properties().apply {
    val file = rootProject.file("keystore.properties")
    if (file.exists()) file.inputStream().use { load(it) }
}

val keystorePath: String? = System.getenv("IMD_PLAYSTORE_KEYSTORE_PATH")
    ?: keystoreProps.getProperty("storeFile")
    ?: localProps.getProperty("storeFile")
val keystorePassword: String? = System.getenv("IMD_PLAYSTORE_KEYSTORE_PASSWORD")
    ?: keystoreProps.getProperty("storePassword")
    ?: localProps.getProperty("storePassword")
val signingKeyAlias: String? = System.getenv("IMD_PLAYSTORE_KEY_ALIAS")
    ?: keystoreProps.getProperty("keyAlias")
    ?: localProps.getProperty("keyAlias")
val signingKeyPassword: String? = System.getenv("IMD_PLAYSTORE_KEY_PASSWORD")
    ?: keystoreProps.getProperty("keyPassword")
    ?: localProps.getProperty("keyPassword")
val hasReleaseSigning = !keystorePath.isNullOrBlank() &&
    !keystorePassword.isNullOrBlank() &&
    !signingKeyAlias.isNullOrBlank() &&
    !signingKeyPassword.isNullOrBlank() &&
    file(keystorePath).isFile

android {
    namespace = "com.intensesoftwares.intensemediadownloader.playstore"
    compileSdk = 36

    defaultConfig {
        applicationId = "com.intensesoftwares.intensemediadownloader"
        minSdk = 26
        targetSdk = 36
        versionCode = 70002
        versionName = "7.0.2"

        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    signingConfigs {
        if (hasReleaseSigning) {
            create("release") {
                storeFile = file(keystorePath!!)
                storePassword = keystorePassword
                keyAlias = signingKeyAlias
                keyPassword = signingKeyPassword
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
            if (hasReleaseSigning) {
                signingConfig = signingConfigs.getByName("release")
            }
        }
        debug {
            applicationIdSuffix = ".debug"
            versionNameSuffix = "-debug"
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
            excludes += listOf("lib/x86/**")
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
    }
}

composeCompiler {
    // bcprov-jdk18on:1.87 is a multi-release JAR containing META-INF/versions/25 (major 69)
    // classes, which causes ProduceMappingFileTask in Kotlin 2.3.0 to fail with ASM version error.
    includeComposeMappingFile.set(false)
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2026.05.01")
    implementation(composeBom)
    implementation("androidx.core:core-ktx:1.18.0")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.10.0")
    implementation("androidx.activity:activity-compose:1.13.1")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-graphics")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")
    implementation("androidx.security:security-crypto:1.1.0")

    // Minimal networking & standard RFC crypto for Device Connect (IMD-DC-v1)
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
    implementation("com.squareup.okhttp3:okhttp:4.12.1")
    implementation("org.bouncycastle:bcprov-jdk18on:1.87")

    // yt-dlp + bundled FFmpeg engine (feature parity with Uncensored edition)
    val youtubedlAndroid = "0.18.1"
    implementation("io.github.junkfood02.youtubedl-android:library:$youtubedlAndroid")
    implementation("io.github.junkfood02.youtubedl-android:ffmpeg:$youtubedlAndroid")

    // Pure-Java local archive support (ZIP / TAR.GZ / TGZ)
    implementation("org.apache.commons:commons-compress:1.27.1")

    // Google Play In-App Review API for occasional Play Store rating prompts
    implementation("com.google.android.play:review-ktx:2.0.2")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20240303")
}
