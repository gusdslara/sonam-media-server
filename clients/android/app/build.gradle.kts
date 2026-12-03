import java.util.Properties

plugins { id("com.android.application") }

android {
    // Release: chave estável fora do repo (SONAM_SIGNING_PROPERTIES ou ~/dev/keystores/sonam-android/release.properties),
    // exigida pela atualização automática (apps.gustavolara.pro só aceita a mesma assinatura).
    val sonamSigning = Properties().apply {
        val f = file(System.getenv("SONAM_SIGNING_PROPERTIES") ?: "${System.getProperty("user.home")}/dev/keystores/sonam-android/release.properties")
        if (f.isFile) f.inputStream().use { load(it) }
    }
    signingConfigs {
        if (sonamSigning.getProperty("storeFile") != null) create("release") {
            storeFile = file(sonamSigning.getProperty("storeFile"))
            storePassword = sonamSigning.getProperty("storePassword")
            keyAlias = sonamSigning.getProperty("keyAlias")
            keyPassword = sonamSigning.getProperty("keyPassword")
        }
    }
    buildTypes {
        getByName("release") { signingConfig = signingConfigs.findByName("release") ?: signingConfigs.getByName("debug") }
    }

    namespace = "org.sonam.server"
    compileSdk = 36
    defaultConfig {
        applicationId = "org.sonam.server"
        minSdk = 24 // network interface APIs used by the Rust server
        targetSdk = 35
        versionCode = 2
        versionName = "0.1.1"
    }
    compileOptions { sourceCompatibility = JavaVersion.VERSION_17; targetCompatibility = JavaVersion.VERSION_17 }
    buildTypes {
        release { isMinifyEnabled = false }
    }
    packaging { jniLibs { useLegacyPackaging = false } }
}

// The server itself is Rust (../../server). Build it first with:
//   python scripts/android-rust.py            (arm64-v8a + armeabi-v7a)
// or pass -PbuildRust to let Gradle run that script.
val jniDir = file("src/main/jniLibs")
val buildRust by tasks.registering(Exec::class) {
    onlyIf { providers.gradleProperty("buildRust").isPresent }
    workingDir = rootDir.resolve("../..")
    commandLine("python", "-X", "utf8", "scripts/android-rust.py")
}
val checkRust by tasks.registering {
    dependsOn(buildRust)
    doLast {
        val libs = jniDir.walkTopDown().filter { it.name == "libsonam_android.so" }.toList()
        if (libs.isEmpty()) throw GradleException(
            "Servidor Rust não compilado. Rode: python scripts/android-rust.py (ou gradlew -PbuildRust assembleDebug)"
        )
    }
}
tasks.named("preBuild") { dependsOn(checkRust) }

// Atualização automática por apps.gustavolara.pro (módulo vendorizado ../gl-updater)
dependencies { implementation(project(":gl-updater")) }
