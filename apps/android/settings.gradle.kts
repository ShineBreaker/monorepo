// Android 共享 Gradle 根：crossinbox / dakala / termux-float-modern 共用 wrapper、版本目录与仓库配置。
// 阿里云镜像仅供本地构建（国内网络），CI（GitHub Actions 会注入 CI=true）只走官方仓库。
pluginManagement {
    repositories {
        google {
            content {
                includeGroupByRegex("com\\.android.*")
                includeGroupByRegex("com\\.google.*")
                includeGroupByRegex("androidx.*")
            }
        }
        if (System.getenv("CI") != "true") {
            maven { url = uri("https://maven.aliyun.com/repository/gradle-plugin") }
            maven { url = uri("https://maven.aliyun.com/repository/google") }
            maven { url = uri("https://maven.aliyun.com/repository/public") }
        }
        mavenCentral()
        gradlePluginPortal()
    }
}

plugins {
    id("org.gradle.toolchains.foojay-resolver-convention") version "1.0.0"
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        // 本地构建 dl.google.com 不可达：阿里云镜像必须先于 google()，
        // 否则对 google() 的网络错误会直接终止解析而不回退镜像
        if (System.getenv("CI") != "true") {
            maven { url = uri("https://maven.aliyun.com/repository/google") }
            maven { url = uri("https://maven.aliyun.com/repository/public") }
        }
        google()
        mavenCentral()
        // termux-float-modern 的 termux-shared / terminal-view 来自 JitPack
        maven { url = uri("https://jitpack.io") }
    }
}

rootProject.name = "android"
include(":crossinbox:app")
include(":dakala:app")
include(":termux-float-modern:app")
