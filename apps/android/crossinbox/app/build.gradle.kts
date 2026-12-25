import java.io.FileInputStream
import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
}

// 签名配置：CI 通过 secrets 写入 keystore.properties，本地可手动放置。
// 文件不存在时 release 退化为 debug 签名（详见 docs/BUILD.md）。
val keystorePropertiesFile = rootProject.file("keystore.properties")
val keystoreProperties = Properties()
if (keystorePropertiesFile.exists()) {
    keystoreProperties.load(FileInputStream(keystorePropertiesFile))
}

android {
    namespace = "com.brokenshine.crossinbox"
    compileSdk = 36
    // AGP 9.5 默认 Build Tools 36.0.0；本机与 CI 已安装
    buildToolsVersion = "36.0.0"

    signingConfigs {
        create("release") {
            keyAlias = keystoreProperties.getProperty("keyAlias") ?: ""
            keyPassword = keystoreProperties.getProperty("keyPassword") ?: ""
            storeFile = rootProject.file(keystoreProperties.getProperty("storeFile") ?: "crossinbox.keystore")
            storePassword = keystoreProperties.getProperty("storePassword") ?: ""
        }
    }

    defaultConfig {
        applicationId = "com.brokenshine.crossinbox"
        minSdk = 29
        targetSdk = 36
        versionCode = 1
        versionName = "1.0.0"
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            signingConfig = signingConfigs.getByName("release")
        }
        debug {
            // 本机 SDK/家目录在沙箱下不可写，debug keystore 复用系统已有的那份；
            // CI 上不写这个路径，用 Gradle 默认的 debug keystore。
            if (keystorePropertiesFile.exists()) {
                signingConfig = signingConfigs.getByName("release")
            } else {
                signingConfig = signingConfigs.getByName("debug") {
                    val localKeystore = file("/home/brokenshine/.config/.android/debug.keystore")
                    if (localKeystore.exists()) {
                        storeFile = localKeystore
                        storePassword = "android"
                        keyAlias = "androiddebugkey"
                        keyPassword = "android"
                    }
                }
            }
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    testOptions {
        unitTests.isReturnDefaultValues = true
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_17
    }
}

dependencies {
    testImplementation("junit:junit:4.13.2")
}
