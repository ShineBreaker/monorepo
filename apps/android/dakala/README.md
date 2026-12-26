<div align="center">
  <img width="200" alt="ic_launcher" src="https://github.com/user-attachments/assets/8ea81075-0bc4-4faf-b83c-d86c5d640bc6" />
  
  # 📅 打卡啦 (Dakala)
  
  **一款帮助用户日常打卡的 Android 应用**
</div>

## 📖 项目简介

你是否经常因为忙碌而错过游戏的每日签到奖励？

**打卡啦 (Dakala)** 专为解决这一痛点而生。它的核心原理是**监测应用使用时长**：如果您在当天尚未打开目标应用（或打开时长未达标），它会在您设定的时间发出智能提醒，确保您不再错过任何每日奖励。

## 📱 项目截图

<table>
  <tr>
    <td align="center">
      <img src="https://github.com/user-attachments/assets/bacacee8-29e4-4e0a-9c1a-ac538e53ece5" alt="截图1" width="200"/>
      <br/>
      <sub>主界面</sub>
    </td>
    <td align="center">
      <img src="https://github.com/user-attachments/assets/e636bbe6-1d2b-4f9a-8c4e-2b4e66979f87" alt="截图2" width="200"/>
      <br/>
      <sub>主页面 (夜间模式)</sub>
    </td>
  </tr>
</table>

---

## 🛠️ 技术栈与开发流程

本项目采用了高效的 AI 辅助开发流程：

- 🤖 **代码生成**：基于 **GLM-5 (负责初版)** 、 **Claude Sonnet 4.5 (新增功能)** 和 **gpt-5.4 (修复构建)** 等模型生成核心逻辑。
- ✍️ **编辑与验收**：使用 **Zed** 编辑器进行代码审查、微调及最终成果验收。

---

## 📱 功能特点

- **应用打卡与每日节奏**：监测所选应用的每日使用时长，支持单应用自定义重置时刻（如 04:00 / 23:00）与目标时长；顶部展示今日总览、平滑波浪进度条、全清连击与近 7 天节律热力条，每张卡片内嵌 7 天微点阵与连击天数
- **自定义日常习惯打卡**：支持 Emoji 与自定义图片图标，整卡点击编辑、勾选带触感震动与轻弹簧弹跳、底部提供乐观撤销 Snackbar，并独立统计习惯连击与全清时刻庆祝反馈
- **Org-mode 轻量待办**：直连本地 `.org` 文件（SAF 唯一数据源，兼容 Emacs / Syncthing），创建与编辑共用全功能窗口（状态、优先级、已有标签一键复用、计划/截止日期及「今天 / 明天 / 下周」快捷预设），支持紧迫度高亮（已逾期 / 今天截止 / 今日计划）与紧凑横滑筛选搜索
- **高互动桌面小部件**：无需打开主应用即可在桌面完成高频动作——一键勾选完成待办、一键切换自定义打卡、一键启动未达标应用、点击标题直达对应 Tab、点击 `+` 直接弹出对应新建窗口，顶部实时显示今日进度条与各 Tab 剩余数
- **智能定时提醒与流畅性能**：到点推送逐应用精准剩余时长的未完成提醒；内置进程内 4MB 图标 LRU 缓存与 5 秒小部件结果快照缓存，全界面支持下拉刷新、Material You 动态取色与高对比深色模式

## 🏗️ 项目架构

本项目采用 **MVVM + Jetpack** 架构，遵循Android官方推荐的最佳实践。

```
app/src/main/java/com/dakala/app/
├── data/                    # 数据层
│   ├── local/              # 本地数据存储
│   │   ├── dao/            # Room DAO接口
│   │   ├── database/       # 数据库配置
│   │   └── entity/         # 数据实体类
│   └── repository/         # 数据仓库
├── di/                     # 依赖注入模块（Hilt）
├── domain/                 # 领域层
│   ├── model/              # 业务模型
│   └── usecase/            # 用例类
├── receiver/               # 广播接收器
├── ui/                     # UI层
│   ├── components/         # Compose组件
│   ├── theme/              # 主题配置
│   ├── util/               # UI工具类
│   └── viewmodel/          # ViewModel
├── widget/                 # 桌面小部件
└── worker/                 # 后台任务（WorkManager）
```

### 技术栈

| 类别     | 技术                         |
| -------- | ---------------------------- |
| 语言     | Kotlin 2.5.0                 |
| UI       | Jetpack Compose + Material 3 |
| 架构     | MVVM + Clean Architecture    |
| 依赖注入 | Hilt                         |
| 数据库   | Room                         |
| 后台任务 | WorkManager                  |
| 应用统计 | UsageStatsManager            |

## 🔧 环境要求

- **操作系统**：Linux（推荐 Ubuntu 22.04+ 或 Arch Linux）
- **JDK**：OpenJDK 25
- **Android SDK**：API 29 (Android 10) ~ API 36.1 (Android 16)
- **Android Studio**：Ladybug (2024.2.1) 或更高版本（可选，用于调试）
- **构建环境**：支持直接在 Linux 宿主机构建；如需隔离环境，也可以继续使用 `distrobox` 容器

## 📚 文档索引

- `README.md`：项目简介、常规开发与构建说明
- [ARCHITECTURE.md](../../../docs/dakala/ARCHITECTURE.md)：系统架构全景、数据流图、连击算法、小部件交互契约与缓存矩阵
- [DESIGN.md](../../../docs/dakala/DESIGN.md)：视觉与交互设计原则（Material 3 Expressive、每日仪式感、小部件与 Org 待办）
- [BUILD.md](../../../docs/dakala/BUILD.md)：编译相关的教程
- [GUIX_ANDROID_BUILD.md](../../../docs/dakala/GUIX_ANDROID_BUILD.md)：在 Guix 上从零准备 Android 构建环境的完整教程
- [CONTRIBUTING.md](../../../docs/dakala/CONTRIBUTING.md)：改进循环、候选卡、门禁与提交规范
- [CHANGELOG.md](../../../docs/dakala/CHANGELOG.md)：版本变更日志

## 🚀 运行指南

### 首次运行

1. **安装应用**：按照上述步骤安装APK

2. **授权使用统计权限**（重要）：
   - 打开应用后，会提示需要授权
   - 前往：**设置 > 应用 > 打卡啦 > 权限 > 最近使用的应用**
   - 开启权限开关

3. **选择监控应用**：
   - 点击主界面右下角的"设置监控应用"按钮
   - 勾选需要监控的应用
   - 点击"保存"

4. **设置通知时间**（可选）：
   - 点击右上角的通知图标
   - 选择提醒时间（默认22:00）

### 使用桌面小部件

1. 长按桌面空白处
2. 选择"小部件"或"Widgets"
3. 找到"打卡状态"小部件
4. 拖动到桌面合适位置

## ⚠️ 重要说明

### 权限处理

本应用需要 `PACKAGE_USAGE_STATS` 权限来获取应用使用统计数据。这是一个特殊权限，**无法通过代码直接请求**，必须引导用户到系统设置中手动开启。

权限路径：

```
设置 > 应用 > 打卡啦 > 权限 > 最近使用的应用 > 开启
```

### 兼容性

- **最低支持**：Android 10 (API 29)
- **目标版本**：Android 16 (API 36.1)
- **最高测试**：Android 16 (API 36.1)
- **推荐设备**：Android 12 及以上

### 隐私声明

- 本应用**不收集任何用户数据**
- 所有数据存储在本地设备
- 不使用网络权限，不上传任何信息
- 不使用AccessibilityService（Google Play禁止）

## 📖 代码结构说明

### 数据层 (Data Layer)

| 文件                    | 说明                       |
| ----------------------- | -------------------------- |
| `AppItem.kt`            | 应用监控项实体类           |
| `UsageRecord.kt`        | 使用记录实体类             |
| `AppUsageDatabase.kt`   | Room数据库配置             |
| `AppDao.kt`             | 数据访问对象接口           |
| `AppUsageRepository.kt` | 数据仓库，封装数据访问逻辑 |

### 业务逻辑层 (Domain Layer)

| 文件                   | 说明                      |
| ---------------------- | ------------------------- |
| `UsageStatsUseCase.kt` | 封装UsageStatsManager调用 |
| `AppMonitorStatus.kt`  | 应用监控状态UI模型        |

### UI层 (UI Layer)

| 文件                      | 说明                 |
| ------------------------- | -------------------- |
| `MainActivity.kt`         | 主界面，显示监控状态 |
| `AppSelectionActivity.kt` | 应用选择界面         |
| `MainViewModel.kt`        | 主界面ViewModel      |
| `PermissionHelper.kt`     | 权限检查和引导工具   |

### 后台服务 (Background Services)

| 文件                     | 说明           |
| ------------------------ | -------------- |
| `NotificationWorker.kt`  | 定时通知任务   |
| `UsageWidgetProvider.kt` | 桌面小部件     |
| `BootReceiver.kt`        | 开机启动接收器 |

## 🛠️ 开发指南

### 运行测试

```bash
# 运行单元测试
./gradlew test

# 运行Android测试（需要连接设备）
./gradlew connectedAndroidTest
```

### 代码检查

```bash
# Lint检查
./gradlew lint

# Kotlin代码风格检查
./gradlew ktlintCheck
```

### 清理项目

```bash
./gradlew clean
```

---

## 📄 许可证

MITNC-1.0（MIT + NO CLAUDE License）
