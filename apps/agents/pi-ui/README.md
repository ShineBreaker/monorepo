# pi-ui

pi 编码 agent TUI 装饰扩展。v2：全屏布局 + editor 定制 + 现代化打磨。

## 组件

- **Custom Editor（v2 新增）** — 圆角边框 + 状态色呼吸 + 占位符 + **status bar 融入上边框**（path·git·time）+ 工作态 spinner
- **Welcome Header** — 启动时**垂直居中全屏**显示（彩虹渐变 pi logo / 模型 / 树形 Tips / Loaded / Agenote mini bar / Recent），agent_start 后收起
- **Pet Widget** — ASCII 猫猫 + 侧栏信息（belowEditor）。6 种 mood + **眨眼动画** + **完成庆祝** + 精细 context bar

## 结构

```
pi-ui/
├── index.ts              # 入口：注册 editor/header/pet + 事件监听 + 工作状态机
├── widgets/
│   ├── editor.ts         # PiEditor（CustomEditor 子类，v2）
│   ├── welcome-box.ts    # WelcomeHeader（垂直居中全屏）
│   ├── status-bar.ts     # GitStatusPoller + 兼容回退 widget
│   └── pet.ts            # 桌面宠物 + 侧栏信息
├── shared/
│   ├── types.ts          # FooterState / PetMood / WorkState 类型
│   ├── animations.ts     # 单例 tick 循环（启动动画+眨眼+提交闪烁）
│   ├── format.ts         # 纯格式化 helper（含 makeFineBar/makeMiniBar）
│   ├── icons.ts          # Nerd Font 图标唯一真相源
│   └── nerd-font.ts      # Nerd Font 检测
├── data/
│   ├── settings.ts       # settings.json 读取（XDG 兼容）
│   └── plugin-bridge.ts  # pi API / 文件系统交互（含异步 agenote health）
├── package.json
├── README.md
└── LICENSE
```

## 集成

`package.json` 声明为 pi 扩展，入口 `index.ts` 默认导出 `piUiExtension(pi)`。

## 设计要点（v2）

### 全屏布局
- 启动时 welcome 垂直居中，上下留白撑满屏幕把输入框压到底部
- agent_start 后 welcome 收起，屏幕空间还给聊天区
- resize 自适应：留白随终端高度实时重算

### Custom Editor（核心 v2 特性）
- `ctx.ui.setEditorComponent()` + 子类化官方 `CustomEditor`
- **status bar 融入上边框**：`╭─ path · git ●2 ↑1 · 23:48 ─╮`，省一行屏幕空间
- 工作态：上边框左侧切为 `⠹ 12s`（spinner + 用时）
- 边框色随状态：idle=dim / typing=accent / working=脉冲 / 提交=高亮闪
- 空输入时占位符：`Ask pi anything… ( / commands · ! bash · Tab thinking )`

### 彩蛋（生活质量细节）
- 🐱 **眨眼**：idle 猫猫每 ~6s 随机眨眼（复用全局 tick，零额外定时器）
- 🎉 **完成庆祝**：长任务（≥15s）结束时通知 `✓ Done in 42s`
- 🌱 **Tips 轮换**：10 条 tips 池，每次启动随机抽 3 条
- 🏷 **终端标题**：OSC 序列设置标签页为 `pi · 项目名`
- 📐 **精细进度条**：context bar 用 1/8 子格精度 `██▌░░░░░`（lazygit 风格）

### 宽度自适应
- Editor status bar：宽度不足时优先截右侧（time），再截左侧
- Pet Widget：`<28 列` 隐藏 info 列；`<13 列` 隐藏整个 widget
- Welcome Box：`<44 列` 跳过

### 动画开关
- 环境变量 `PI_UI_ANIMATIONS=0` 关闭
- SSH/CI/非交互终端自动关闭

## v2 修复的问题

| 问题 | 修复 |
|------|------|
| mood 卡死：context 降回 <70% 猫猫永远 worried/error | tool_call 加 mood 回落分支 |
| `inputFlash` 死代码（赋值无人消费） | 接线到 editor 提交闪烁 |
| `triggerModelFlash` 快速切换叠加泄漏 | 单例化，重置 modelFlash=3 |
| 猫帧 `△`/`ω` ambig-width 字符 CJK 错位 | 换纯 ASCII 等价物 |
| `runAgenoteHealth` execSync 阻塞 15s | 异步 spawn 版本，首屏先渲染 |

## v2 性能优化

| 优化 | 收益 |
|------|------|
| agenote health 异步化 | 启动提速最明显的一项 |
| GitStatusPoller 后台轮询 | render 零阻塞、零 fork |
| `git status \| wc -l` → JS 数行数 | 每次少 2 个进程 |
| 单例 tick 循环 | 启动动画+眨眼+提交闪烁共用一个 setInterval |

## 行为

- `model_select` → model 名闪烁 + footer 刷新
- `tool_call` → context 用量刷新，pet mood 按用量切换（≥70% worried, ≥90% error，<70% 回落 idle）
- `input` → pet 变 listening + editor 提交闪烁
- `agent_start` → 收起 welcome + pet thinking + editor 边框脉冲 + spinner 启动
- `agent_settled` → pet happy（3s 后 idle）+ 完成通知 + spinner 停
