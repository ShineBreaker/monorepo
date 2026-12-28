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
| `dl.google.com` 直连不通 | curl 返回 301 后 SSL 握手失败 | 仓库全部走阿里云镜像（共享根 `apps/android/settings.gradle.kts`） |
| Android SDK 只读 | 缺 Build Tools 36.0.0 时试图联网下载失败 | `buildToolsVersion = "36.0.0"`（本机已装） |
| debug keystore 不可写 | `Unable to create debug keystore in ~/.config/.android` | 复用系统已有的 `~/.config/.android/debug.keystore` |

> 换到不受沙箱限制的环境时，`GRADLE_USER_HOME` 与 keystore 两项可以改回默认值，
> 仓库镜像也可换回 `google()` / `mavenCentral()`。

## 常用命令

```bash
# 构建（CI 用的是 wrapper，与本机 gradle 等价）
./gradlew --no-daemon :crossinbox:app:assembleDebug
./gradlew --no-daemon :crossinbox:app:assembleRelease

# 单测（7 项，覆盖目录分流与文件名净化）
./gradlew --no-daemon :crossinbox:app:testDebugUnitTest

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

推 `crossinbox-v*` tag 后由仓库根唯一 `.github/workflows/release.yml` 路由：CI 构建 APK → 从
`apps/android/crossinbox/CHANGELOG.md` 提取该版本段落作 release notes → 创建 GitHub Release。

```bash
git tag crossinbox-v1.0.0 && git push origin crossinbox-v1.0.0
```

仓库需配 4 个 secrets：`CROSSINBOX_KEYSTORE_BASE64`（密钥库的 base64）、
`CROSSINBOX_KEY_ALIAS`、`CROSSINBOX_KEY_PASSWORD`、`CROSSINBOX_STORE_PASSWORD`。缺 `CROSSINBOX_KEYSTORE_BASE64` 时
workflow 降级为 debug 构建。

**版本号有两处要同步**：`app/build.gradle.kts` 的 `versionName`/`versionCode`，
以及 `apps/android/crossinbox/CHANGELOG.md` 的 `## [x.y.z] - 日期` 段落。

## 安装

```bash
adb install -r app/build/outputs/apk/debug/app-debug.apk
```

装进炼妖壶（Island）：Island app → 应用安装 → Install user app → 选同一 APK。
两侧必须是**同一个签名**，否则 Island 侧装不上。

## 验证脚本

`apps/android/crossinbox/docs/verify.sh` 覆盖能自动化的那部分验收（APK 结构检查 + 目录分流单测）。
跨 profile 真机用例需要实体设备与 Island，不能脚本化。

## 真机验收

此节适用于在 Android 设备上验证真实分享面板和工作资料切换。先在个人资料与 Island 工作资料中安装同一签名的 APK，然后分别完成以下用例。

如果系统分享面板没有显示资料切换入口，先检查 Island 的跨资料分享设置。资料间 URI 读取授权由系统分享链路提供，CrossInbox 不实现资料间通信。

| 输入 | 操作 | 预期结果 |
|---|---|---|
| 图片 | 在个人资料分享，选择工作资料中的 CrossInbox | 工作资料 `Pictures/CrossInbox` 出现原图名，图库可见 |
| 视频 | 在工作资料分享，选择个人资料中的 CrossInbox | 个人资料 `Movies/CrossInbox` 出现视频 |
| 多张图片 | 一次选择多张图片后分享 | 每张图片保存，Toast 汇总数量 |
| ZIP 或 PDF | 分享到 CrossInbox | 文件保存到 `Download/CrossInbox` |
| 纯文本 | 分享网址或文本 | 内容可从剪贴板粘贴，MediaStore 不增加文件 |
| 同名文件 | 重复分享同一文件 | MediaStore 自动区分名称，已有内容不被覆盖 |

双向个人 / 工作资料搬运都需验证。用 adb 直接构造 intent 不能替代应用分享面板的验收。
