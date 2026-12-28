// dakala 专属根配置：ktlint 只作用于本项目的子项目（共享插件在 apps/android 根声明）。
subprojects {
    apply(plugin = "org.jlleitschuh.gradle.ktlint")

    configure<org.jlleitschuh.gradle.ktlint.KtlintExtension> {
        android.set(true)
        outputColorName.set("RED")
    }
}
