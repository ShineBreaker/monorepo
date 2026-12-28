# 更新日志 (Changelog)

本项目的所有重要更改都将记录在此文件中。

格式基于 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.0.0/)，
并且本项目遵循 [语义化版本](https://semver.org/lang/zh-CN/)。

## [1.0.0] - 2026-10-22

首个正式版本。

### 新增

- **分享文件入库**：任何 app 分享图片/视频/文档给它，内容写入本 profile 的公开媒体目录（MediaStore + RELATIVE_PATH）
- **目录自动分流**：图片进 `Pictures/CrossInbox`，视频进 `Movies/CrossInbox`，其余一切（音频/文档/压缩包）进 `Download/CrossInbox`
- **纯文本进剪贴板**：分享纯文本（浏览器网址等）时复制到剪贴板，不产生任何文件
- **多选分享**：支持一次分享多个文件，逐个落盘并汇总反馈
- **跨资料搬运**：配合「炼妖壶」（Island）隔离两侧 app，系统分享面板的「切换 个人/工作」入口即可把文件搬到另一侧 profile

### 技术细节

- 零权限：不申请任何 Android 权限，Android 10+（minSdk 29）靠 MediaStore 的 `RELATIVE_PATH` 写入公开目录
- 零第三方依赖：不引入 AndroidX，也不引入任何 implementation 依赖
- 流式拷贝：8KB 缓冲逐块读写，分享大视频不会 OOM
- 可见性时序：`IS_PENDING` 先置 1、拷完归 0，失败时删除半成品条目，不留 MediaStore 孤儿
- 文件名净化：外部 app 传来的展示名过滤路径分隔符与空字符，防目录穿越
- 反馈用 Toast：不申请 `POST_NOTIFICATIONS` 权限
