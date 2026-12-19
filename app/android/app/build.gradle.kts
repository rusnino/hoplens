import java.io.FileInputStream
import java.util.Properties

plugins {
    id("com.android.application")
    // The Flutter Gradle Plugin must be applied after the Android and Kotlin Gradle plugins.
    id("dev.flutter.flutter-gradle-plugin")
}

// Release signing (upload key). Values come from the environment in CI
// (HOPLENS_KEYSTORE_PATH, HOPLENS_KEYSTORE_PASSWORD, HOPLENS_KEY_ALIAS,
// HOPLENS_KEY_PASSWORD) or from android/key.properties locally (gitignored).
// Without them, release builds fall back to the debug key — fine for testing,
// not uploadable to Google Play. See docs/release.md.
val keystoreProperties =
    Properties().apply {
        val f = rootProject.file("key.properties")
        if (f.exists()) FileInputStream(f).use { load(it) }
    }

fun signingValue(env: String, prop: String): String? =
    System.getenv(env)?.takeIf { it.isNotBlank() } ?: keystoreProperties.getProperty(prop)

val releaseStoreFile = signingValue("HOPLENS_KEYSTORE_PATH", "storeFile")?.let { file(it) }
val hasReleaseSigning = releaseStoreFile?.exists() == true

android {
    namespace = "io.github.rusnino.hoplens"
    compileSdk = flutter.compileSdkVersion
    ndkVersion = flutter.ndkVersion

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    defaultConfig {
        applicationId = "io.github.rusnino.hoplens"
        // You can update the following values to match your application needs.
        // For more information, see: https://flutter.dev/to/review-gradle-config.
        minSdk = flutter.minSdkVersion
        targetSdk = flutter.targetSdkVersion
        // Uses the version code from pubspec.yaml. When using split APKs, 1000 * ABI_VERSION
        // is added automatically by Flutter. (https://developer.android.com/studio/build/configure-apk-splits#configure-APK-versions)
        // You can force using the value of versionCode by specifying the `-P force-version-code-ignoring-abi=true`
        // flag during build.
        versionCode = flutter.versionCode
        versionName = flutter.versionName
    }

    signingConfigs {
        if (hasReleaseSigning) {
            create("release") {
                storeFile = releaseStoreFile
                storePassword = signingValue("HOPLENS_KEYSTORE_PASSWORD", "storePassword")
                keyAlias = signingValue("HOPLENS_KEY_ALIAS", "keyAlias")
                keyPassword = signingValue("HOPLENS_KEY_PASSWORD", "keyPassword")
            }
        }
    }

    buildTypes {
        release {
            // R8 code and resource shrinking. Flutter's Gradle plugin turns
            // these on for release builds anyway; explicit here so store
            // checks (Play's technical quality thresholds) can see it.
            isMinifyEnabled = true
            isShrinkResources = true
            // Classes only native code calls (JNI) look unused to R8.
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
            signingConfig =
                if (hasReleaseSigning) {
                    signingConfigs.getByName("release")
                } else {
                    logger.warn("HopLens: no upload key configured, signing release with the debug key")
                    signingConfigs.getByName("debug")
                }
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17
    }
}

flutter {
    source = "../.."
}

// rustls-platform-verifier's Kotlin part must be the version its Rust crate
// expects: the version of `rustls-platform-verifier-android` in the bridge's
// Cargo.lock, read here so a dependency update keeps them together.
fun rustlsPlatformVerifierVersion(): String {
    val lock = rootProject.file("../rust/Cargo.lock").readLines()
    val at = lock.indexOfFirst { it.trim() == "name = \"rustls-platform-verifier-android\"" }
    require(at >= 0) { "rustls-platform-verifier-android is not in app/rust/Cargo.lock" }
    return lock.drop(at + 1)
        .first { it.trimStart().startsWith("version = ") }
        .substringAfter('"')
        .substringBefore('"')
}

dependencies {
    implementation("org.rustls:rustls-platform-verifier:${rustlsPlatformVerifierVersion()}")
}
