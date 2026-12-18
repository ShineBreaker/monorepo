# 构建说明

## 一句话

```bash
JAVA_HOME=/gnu/store/bd3pbq13ai8rhy67n7156q8c98nf4awr-openjdk-17.0.10-jdk \
ANDROID_HOME=$HOME/Programs/Android/SDK \
GRADLE_USER_HOME=$PWD/gradle-home \
gradle --no-daemon assembleDebug
```

产物：`app/build/outputs/apk/debug/app-debug.apk`

## 环境变量为什么是这么一串

本机（沙箱内）的三个硬约束，README 里的原始方案在沙箱下走不通：

| 约束 | 现象 | 本工程的应对 |
|---|---|---|
| `guix shell` 不可用 | `symlink：只读文件系统`（EROFS）——沙箱禁止写 `/var/guix/profiles` | 直接用 store 里已构建的 openjdk@17 绝对路径 |
| `~/.gradle` 只读 | `Gradle could not start... Failed to load native library` | `GRADLE_USER_HOME` 指到工作区 `gradle-home/` |
| `dl.google.com` 直连不通 | curl 返回 301 后 SSL 握手失败 | 仓库全部走阿里云镜像（`settings.gradle.kts`） |
| Android SDK 只读 | 缺 Build Tools 35.0.0 时试图联网下载失败 | `buildToolsVersion = "35.0.1"`（本机已装） |
| debug keystore 不可写 | `Unable to create debug keystore in ~/.config/.android` | 复用系统已有的 `~/.config/.android/debug.keystore` |

> 换到不受沙箱限制的环境时，`GRADLE_USER_HOME` 与 keystore 两项可以改回默认值，
> 仓库镜像也可换回 `google()` / `mavenCentral()`。

## 常用命令

```bash
# 构建（CI 用的是 wrapper，与本机 gradle 等价）
./gradlew --no-daemon assembleDebug
./gradlew --no-daemon assembleRelease

# 单测（7 项，覆盖目录分流与文件名净化）
./gradlew --no-daemon testDebugUnitTest

# 查看产物注册情况
~/Programs/Android/SDK/build-tools/36.0.0/aapt2 dump badging \
  app/build/outputs/apk/debug/app-debug.apk
```

## 签名

签名材料走 `keystore.properties`（该文件与 `*.keystore` 均已 gitignore）：

```properties
storeFile=/path/to/crossinbox.keystore
keyAlias=<别名>
keyPassword=<口令>
storePassword=<口令>
```

- 文件存在时：debug 与 release **都**用这份签名（这样本地构建的 APK 与 CI 发布版同签名，
  可互相覆盖安装）
- 文件不存在时：release 退化为 debug 签名，CI 也会降级为发布 debug APK
- 本机用的是与 dakala 相同的密钥（`CN=BrokenShine`，SHA-256 `8485626e…b331f985b`），
  因为跨 profile 安装要求两侧同签名

## 发版

推 `crossinbox-v*` tag 触发仓库根的 `.github/workflows/crossinbox-release.yml`：CI 构建 APK → 从
`docs/CHANGELOG.md` 提取该版本段落作 release notes → 创建 GitHub Release。

```bash
git tag crossinbox-v1.0.0 && git push origin crossinbox-v1.0.0
```

仓库需配 4 个 secrets：`KEYSTORE_BASE64`（密钥库的 base64）、
`KEY_ALIAS`、`KEY_PASSWORD`、`STORE_PASSWORD`。缺 `KEYSTORE_BASE64` 时
workflow 降级为 debug 构建。

**版本号有两处要同步**：`app/build.gradle.kts` 的 `versionName`/`versionCode`，
以及 `docs/CHANGELOG.md` 的 `## [x.y.z] - 日期` 段落。

## 安装

```bash
adb install -r app/build/outputs/apk/debug/app-debug.apk
```

装进炼妖壶（Island）：Island app → 应用安装 → Install user app → 选同一 APK。
两侧必须是**同一个签名**，否则 Island 侧装不上。

## 验证脚本

`docs/verify.sh` 覆盖能自动化的那部分验收（APK 结构检查 + 目录分流单测）。
README 第 6 节里的跨 profile 真机用例需要实体设备与 Island，不能脚本化。
