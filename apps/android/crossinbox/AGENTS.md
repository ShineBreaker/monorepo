# CrossInbox Agent 入口

CrossInbox 处理当前 Android 用户资料收到的系统分享。面向使用者的功能概述见 [README.md](README.md)，构建环境和真机验收见 [docs/crossinbox/BUILD.md](../../../docs/crossinbox/BUILD.md)。

界面与交互设计遵循 [全局设计准则](../../../docs/DESIGN.md)；与全局准则冲突时以全局准则为准。

## 职责边界

- `MainActivity.kt` 读取 `SEND`、`SEND_MULTIPLE` 和 `ClipData`，选择文件保存或文本剪贴板流程，并汇总 Toast 结果。
- `MediaStoreSaver.kt` 负责 MIME 解析、文件名净化、目录分类、流式复制和 pending 条目清理。
- `AndroidManifest.xml` 只注册系统分享入口，不申请权限。最低系统版本为 Android 10。
- 个人与工作资料之间的路由由系统分享面板完成。应用不增加网络、本地服务或跨资料通信。

## 本地门禁

仓库根任务 `just ci crossinbox` 调用项目 `ci` 配方，执行单元测试和 debug APK 构建。共享 Gradle 根在 `apps/android/`（wrapper 与版本目录共用），在 `apps/android/` 下运行：

    ./gradlew :crossinbox:app:testDebugUnitTest :crossinbox:app:assembleDebug
    ./docs/verify.sh

`docs/verify.sh` 还会核对 APK 的包名、SDK、权限和 intent filter。自动检查不覆盖真实 Android 分享面板与 Island 资料切换。

修改 MIME 分流或文件名规则时同步更新 `SavePlanTest.kt`。修改用户资料路由时保持系统分享链路作为唯一跨资料入口，并在真实设备上分别验证双向文件分享。
