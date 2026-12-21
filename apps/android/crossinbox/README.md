# CrossInbox

CrossInbox 是 Android 分享目标，用来把文件从当前用户资料保存到该资料自己的公开媒体目录。跨“个人 / 工作”资料的转交由 Android 系统分享面板完成，应用不在资料之间通信。

## 行为

- 接收 `SEND` 和 `SEND_MULTIPLE`。图片存入 `Pictures/CrossInbox`，视频存入 `Movies/CrossInbox`，其他文件存入 `Download/CrossInbox`。
- 混合类型分享逐个读取 URI 的 MIME 类型。缺少展示名时生成带类型扩展名的文件名，外部文件名会过滤路径分隔符。
- 文件使用 8 KB 缓冲流式复制到 MediaStore。写入期间条目标记为 pending，完成后才公开。单个 URI 失败会删除半成品并继续处理其他文件。
- 没有分享 URI 时，纯文本复制到剪贴板。保存结果通过 Toast 汇总。
- 最低支持 Android 10（API 29），不申请 Android 权限。

## 使用

在两个 Android 用户资料中安装同一签名的 APK。在文件来源应用打开系统分享面板，选择 CrossInbox，再通过系统提供的资料切换入口选择目标资料。应用自身不提供历史记录、同步服务或资料间通信。

## 构建与验证

在仓库根运行 `just ci crossinbox`，或在本目录运行 `./gradlew testDebugUnitTest assembleDebug`。自动化验收命令、签名和本机 Android SDK 环境见 [docs/crossinbox/BUILD.md](../../../docs/crossinbox/BUILD.md)。

`./docs/verify.sh` 检查 APK 结构和目录分流单测。它不能替代 Android 设备上的真实分享操作，跨资料流程须使用 Island 等工作资料管理器手动验收。

## 变更记录

参见 [docs/crossinbox/CHANGELOG.md](../../../docs/crossinbox/CHANGELOG.md)。

## 许可证

MITNC-1.0（MIT + NO CLAUDE License），见 [LICENSE](LICENSE)。
