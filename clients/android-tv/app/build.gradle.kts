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

    compileOptions { sourceCompatibility = JavaVersion.VERSION_17; targetCompatibility = JavaVersion.VERSION_17 }
    namespace = "org.sonam.tv"
    compileSdk = 36
    defaultConfig { applicationId = "org.sonam.tv"; minSdk = 23; targetSdk = 35; versionCode = 2; versionName = "0.1.1" }
}

// Atualização automática por apps.gustavolara.pro (módulo vendorizado ../gl-updater)
dependencies { implementation(project(":gl-updater")) }
