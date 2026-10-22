plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "com.brokenshine.crossinbox"
    compileSdk = 36
    // 本机 SDK 没有 AGP 默认的 35.0.0，显式指定已装的 35.0.1
    buildToolsVersion = "35.0.1"

    defaultConfig {
        applicationId = "com.brokenshine.crossinbox"
        minSdk = 29
        targetSdk = 36
        versionCode = 1
        versionName = "1.0"
    }

    buildTypes {
        release {
            isMinifyEnabled = false
        }
        debug {
            // 本机 SDK/家目录在沙箱下不可写，debug keystore 复用系统已有的那份
            signingConfig = signingConfigs.getByName("debug") {
                storeFile = file("/home/brokenshine/.config/.android/debug.keystore")
                storePassword = "android"
                keyAlias = "androiddebugkey"
                keyPassword = "android"
            }
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    testOptions {
        unitTests.isReturnDefaultValues = true
    }
}

dependencies {
    testImplementation("junit:junit:4.13.2")
}
