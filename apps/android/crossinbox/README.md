# CrossInbox 实施计划（交给独立会话执行）

> 目标读者：一个新的 agent 会话，对本对话历史零上下文。本文件自包含，按序执行即可。

## 1. 要做什么

一个极简 Android「分享收件盒」app：**任何 app 分享文件/图片/视频给它，它就把内容写入自己所在 profile 的公开媒体目录；分享纯文本则复制到剪贴板。**

使用场景：用户用「炼妖壶」（Island，工作资料隔离国内外 app）隔离两侧软件。系统分享面板自带「切换 个人/工作」跨资料入口，把文件分享到另一侧 profile 里的本 app，即完成跨资料搬运。跨资料那一跳完全交给系统，**本 app 不做任何跨 profile 通信**（无网络、无 localhost、无后台服务、无 paired 双端）。

## 2. 已拍板的决策（不要重新讨论）

| 决策 | 内容 |
|---|---|
| 文件/图片/视频 | 存入本 profile 公开目录（MediaStore 入库） |
| 纯文本 | **直接复制到剪贴板，不存文件**（用户拍板） |
| 存储 | 全走 MediaStore + RELATIVE_PATH，Android 10+ **零权限** |
| 反馈 | Toast 提示（不用通知 → 不申请 POST_NOTIFICATIONS） |
| 目录分流 | 图片→`Pictures/CrossInbox`；视频→`Movies/CrossInbox`；其余一切（含音频/文档/压缩包）→`Download/CrossInbox` |
| 依赖 | 零第三方依赖、零 AndroidX 依赖；Kotlin 或 Java 任选 |
| 范围外 | 不做文件夹选择、不做自动同步、不做历史记录界面 |

## 3. 技术设计

### 3.1 Manifest（唯一组件）

```xml
<manifest package="com.brokenshine.crossinbox">
  <application android:label="CrossInbox"
               android:theme="@android:style/Theme.Translucent.NoTitleBar">
    <activity android:name=".MainActivity" android:excludeFromRecents="true">
      <intent-filter>
        <action android:name="android.intent.action.SEND"/>
        <category android:name="android.intent.category.DEFAULT"/>
        <data android:mimeType="*/*"/>
      </intent-filter>
      <intent-filter>
        <action android:name="android.intent.action.SEND_MULTIPLE"/>
        <category android:name="android.intent.category.DEFAULT"/>
        <data android:mimeType="*/*"/>
      </intent-filter>
    </activity>
  </application>
</manifest>
```

- **permissions：一个都不申请**。
- 主题用半透明框架主题（不用 Theme.NoDisplay：它要求 onResume 前 finish，而我们要先干活）。
- 不需要自定义图标/res（可后补）。

### 3.2 MainActivity 流程

```
onCreate:
  intent 取 type + EXTRA_TEXT + EXTRA_STREAM
  if 有 EXTRA_STREAM（Uri 或 ArrayList<Uri>）:
      后台线程逐个: saveViaMediaStore(uri)
  else if 有 EXTRA_TEXT:
      clipboardManager.setPrimaryClip(newPlainText(EXTRA_TEXT))
      Toast "已复制到剪贴板"; finish(); return
  else:
      Toast "无可保存内容"; finish()

saveViaMediaStore(uri):
  mime   = contentResolver.getType(uri) ?: intent.type
  name   = query(uri, OpenableColumns.DISPLAY_NAME)  // 兜底: 时间戳名 + 按 mime 补扩展名
  name   = name 过滤 '/' 路径穿越字符                // 信任边界，必做
  集合   = image/*→Images(Pictures/CrossInbox)
           video/*→Video(Movies/CrossInbox)
           其他    →Downloads(Download/CrossInbox)
  values = {DISPLAY_NAME:name, MIME_TYPE:mime, IS_PENDING:1, RELATIVE_PATH:集合}
  out    = resolver.insert(集合.CONTENT_URI, values)
  流式拷贝(uri → out)，8KB 缓冲                 // 禁止整文件读进内存
  values.IS_PENDING = 0; resolver.update(out)
```

- SEND_MULTIPLE + `*/*` 时逐个 URI 查真实 mime（可能是混合类型）。
- 重名：MediaStore 自动加 " (1)"，不自己处理。
- 完成后 Toast「已保存 N 个文件 → 目录」再 finish。
- 失败：单个文件失败记 Logcat + 继续，最后 Toast 报「成功 N / 失败 M」。
- `file://` URI（老 app）：直接 FileInputStream 读，其余同上；解析失败就报错，不猜。

### 3.3 构建配置

- `minSdk 29`（RELATIVE_PATH 是 API 29 起步；不做 28- 兼容分支）
- `compileSdk/targetSdk 36`
- Kotlin（`org.jetbrains.kotlin.android`）或纯 Java 均可；**不加任何 implementation 依赖**
- debug 签名即可个人侧载；要长期更新再生成 keystore 做 release（可选，非必须）

## 4. 环境事实（本机）

- Android SDK：`~/Programs/Android/SDK`（platforms 35/36/36.1 均在）
- 工程位置：`~/Projects/Android/crossinbox`
- 构建命令见 `docs/BUILD.md`。本机在沙箱下有四个硬约束，与原始设想不同：
  - `guix shell openjdk@17 gradle -- ...` **会失败**：`symlink：只读文件系统`
    （沙箱禁止写 `/var/guix/profiles`）。改为直接用 store 里已构建的
    openjdk@17 绝对路径
  - `~/.gradle` 与 Android SDK 只读：`GRADLE_USER_HOME` 须指到工作区；
    `buildToolsVersion` 显式写 `35.0.1`（本机没装 AGP 默认的 35.0.0）
  - `dl.google.com` 直连不通（301 后 SSL 失败）：仓库走阿里云镜像
  - debug keystore 默认落在 `~/.config/.android`（只读）：复用该目录下已有那份
- 首次构建需从镜像拉 AGP + Kotlin 插件

## 5. 执行步骤

1. ~~建工程~~ **已完成**（`settings.gradle.kts` / `build.gradle.kts` /
   `app/build.gradle.kts` / `AndroidManifest.xml` / `MainActivity.kt` /
   `MediaStoreSaver.kt`）
2. ~~`gradle assembleDebug` → 出 APK~~ **已完成**，
   见 `docs/BUILD.md`；自动化验收 `./docs/verify.sh`
3. 安装：`adb install -r app/build/outputs/apk/debug/app-debug.apk`（主 profile）
4. 装进炼妖壶：Island app → 应用安装/「Install user app」选同一 APK（同签名，两 profile 各一份）
5. 按第 6 节矩阵逐项验收

## 6. 验收清单（全过才算完成）

| # | 用例 | 期望 | 状态 |
|---|---|---|---|
| 1 | 主 profile 图库分享 1 张图 → 分享面板切「工作」→ CrossInbox | Toast 提示；工作侧 `Pictures/CrossInbox` 出现原图名；工作侧图库可见 | **待真机** |
| 2 | 岛内 app 分享视频 → 切「个人」→ CrossInbox | 个人侧 `Movies/CrossInbox` 落盘 | **待真机** |
| 3 | 多选 3 张图 SEND_MULTIPLE | 3 个全落，Toast「已保存 3」 | **待真机** |
| 4 | 分享一个 .zip / .pdf | `Download/CrossInbox` 落盘 | **待真机** |
| 5 | 分享纯文本（浏览器网址等） | 剪贴板可粘贴出原文，**无文件产生** | **待真机** |
| 6 | 重名文件再传一次 | MediaStore 自动 " (1)"，不报错 | **待真机** |
| A1 | APK 结构：包名 / minSdk 29 / targetSdk 36 / 零权限声明 | aapt2 核对一致 | ✅ 自动通过 |
| A2 | 两个 intent-filter（SEND + SEND_MULTIPLE，`*/*`）正确注册 | aapt2 xmltree 核对 | ✅ 自动通过 |
| A3 | 目录分流与文件名净化逻辑 | 7 项单测通过 | ✅ 自动通过 |

自动化验收：`./docs/verify.sh`。用例 1–6 需要实体设备与 Island，当前环境
无连接设备、无模拟器、无系统镜像，**尚未真机验证**。

**False-success 条件（任一命中即未完成）：**
- APK 构建成功但没有两侧真机各走过至少用例 1+2（双向都要）
- 只测了图片，没测 zip/pdf（Downloads 路径）和文本（剪贴板）
- 用例靠 adb 模拟 intent 而非真实 app 分享面板操作

## 7. 已知边界与风险

- 某些 app 的分享面板若不出现「切换 个人/工作」入口，是炼妖壶的跨资料 intent filter 被关了（Island 设置里确认），不是本 app 的问题，也不在本 app 修复范围内。
- 分享大视频：流式拷贝已防 OOM；跨资料 URI 授权（FLAG_GRANT_READ）由系统分享链路自带，无需处理。
- 若后续想换目标子目录，改一个常量即可。

## 8. 会话约束（继承自本机惯例）

- commit 遵循 gitmessage 规范；AI 辅助署名用 `Assisted-by: Hermes (<实际模型名>)`
- 不自动 `git push`，推送时机由用户掌控
- 不可逆删除走 trash-put，不 rm
