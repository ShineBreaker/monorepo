# 实施日志

> **历史记录（已被统一令牌单源体系取代）**：现已通过 [`spec/tokens.toml`](../../../apps/linux/nosd/spec/tokens.toml) 与 [`tools/gen-themes.py`](../../../apps/linux/nosd/tools/gen-themes.py) 统一生成 `nosd` GTK3/GTK4 与 `nosd`/`nosdDark` Kvantum 主题，本文保留作为 2026-11 历史实施记录，现实现见 [`packages/nosd-kvantum-theme/README.md`](../../../apps/linux/nosd/packages/nosd-kvantum-theme/README.md) 与 [`packages/nosdshell/DESIGN.md`](../shell/DESIGN.md) §8。

本文件是 `PLAN-app-theme-unification.md` 的逐步实施记录：每步做了什么、验证方式、
遇到的岔路与遗留项。面向使用者的版本变更见 [CHANGELOG.md](../../../apps/linux/nosd/packages/nosd-gtk-theme/CHANGELOG.md)。

记录保留当时的判断与实测数据，不随结论更新而改写；已被推翻的结论就地标注，
便于回溯为什么改道。

## 2026-11-13

### 步骤 1 · 配置切换与接管验证（完成）

- `~/.config/qt6ct/qt6ct.conf`、`qt5ct.conf`：`style=Fusion → kvantum`、`color_scheme_path` 归位 `nosdshell.conf`、`stylesheets` 清空（去除 697 行 rounded.qss）。
- `~/.config/Kvantum/kvantum.kvconfig`：`theme=Orchis → nosd`；`~/.config/Kvantum/nosd` 软链到本仓库 `kvantum/nosd/`。
- Guix 侧：`Guix-configs/source/config.org` 的 home 包列表追加 `"kvantum"`（部署走 `blue home`，未执行；此前 kvantum 只在 store，不在 profile，`lib/qt6/plugins/styles/libkvantum.so` 对普通 Qt 应用不可见）。
- 验证：`QT_PLUGIN_PATH=<kvantum>:<qt6ct>` + `QT_QPA_PLATFORMTHEME=qt6ct` 起 `kvantumpreview`，Kvantum 风格正常渲染（截图证据 `/tmp/kvantum-test.png`，未留档）。**结论：Kvantum 能经 qt6ct 接管 Qt 控件绘制。**
- 已知限制：qt5ct 侧 kvantum 引擎包无 Qt5 插件输出（Guix `kvantum` 只给 `lib/qt6/plugins/styles/`），qt5ct `style=kvantum` 对 Qt5 应用是空操作，仅 Qt6 生效；Qt5 应用暂回落 qt5ct palette。

### 步骤 6 · 仓库骨架（完成）

- `kvantum/nosd/`：`nosd.kvconfig` + `nosd.svg`（基线 KvAdapta）。
- `tokens.toml`：DESIGN.md §1.4 半径（4/5/6/8/10）、边框、控件几何、默认 accent 的机器可读声明。
- `scripts/check-tokens.py`：GTK 硬编码颜色、border-radius 漂移、kvconfig [GeneralColors]、Style.qml 半径一致性检查；基线 3080 处漂移待消。
- Makefile：`install` = `install-gtk` + `install-kvantum`（装到 `share/Kvantum/nosd`）。
- 失效 CI 全删（`backup-to-gitlab`、`call-*`、OBS `workflows.yml`、`program-builder` GXDE reusable）；新增 `.github/workflows/release.yml`：tag → tar.gz + dpkg-buildpackage → softprops/action-gh-release。
- `debian/`：`Source: nosd-theme`、Provides/Replaces/Conflicts `deepin-gtk-theme`；`debian/changelog` 加 `nosd-theme (0.1.0-1)`。
- `rpm/`：`deepin-gtk-theme.spec → nosd-theme.spec`，`%{_datadir}/Kvantum/nosd/` 入包。
- `arch/PKGBUILD`：`nosd-theme-git`，`optdepends` 加 kvantum。
- `git remote add upstream https://github.com/GXDE-OS/deepin-gtk-theme.git`。
- kvconfig：`[GeneralColors]` 全删（继承 QPalette）；focus/press accent 文本色静态 `#0c458e`（palette 无法驱动 text.*.color，且与 SVG 静态 accent 对齐）；`scroll_width` 9→8；author/comment 换 nosd 名。

### 步骤 4 · Kvantum SVG 颜色静态化 + 模板（完成颜色，圆角进行中）

- `nosd.svg` 静态 accent：`#00bcd4/#007e8c/#005a64/#00c867 → #0c458e`（41 处），`#4db6ac → #a9caf1`（8 处）；中性色不动。
- `nosd.svg.tpl`：同文件占位符版（`{{colors.primary.default.hex}}` ×41、`{{colors.primary_container.default.hex}}` ×8），已复制进 `nosDshell/Assets/Templates/kvantum-nosd.svg`。
- `nosDshell/Services/Theming/TemplateRegistry.qml`：新增 `kvantum` entry，输出 `~/.config/Kvantum/nosd/nosd.svg`；`activeTemplates` 默认空 = 不主动写，需要 nosDshell 用户开。
- 遗留：圆角改造（步骤 3）在子任务进行；`b74aff` 菜单阴影紫暂留（视觉验证后定去留）。

### 步骤 5 · GTK 变量化（完成，待视觉验收）

- `deepin/` + `deepin-dark/`：gtk3/gtk4 四变体 + window-controls×2 + gtk4-compat×2 全部收敛到 `@define-color`。
  - 定义块结构：基元字面值 → `/* nosd 颜色默认值 */` 34+ 语义变量（与 `nosd.css` 同名）→ `/* 兼容旧变量名 */` 全量旧名链式别名（0 删除）。
  - 修复存量 typo 引用：`@base_Color → @base_color`、`@hightlight_color → @borders`、`@border → @borders`。
  - 补 `theme_unfocused_selected_bg/fg_color` 别名对齐 nosd.css（deepin/ 4 文件 + deepin-dark/ 4 文件 + gtk4-compat×2）。
- `deepin/cinnamon/cinnamon.css` + `deepin/gnome-shell/gnome-shell.css`：**跳过**。St/Cinnamon 解析器不支持 `@define-color`，要统一走生成时注入（阶段 B 决策项）。
- checker 结果：`check-tokens.py` 非 border-radius 告警 **0**；160 条 border-radius 漂移遗留（DDE 1–3px 微圆角 vs DESIGN 4/5/6/8/10 令牌，待 radius 调和步骤统一处理）。
- 语义近似点（视觉验收时复核）：accent 蓝色谱系摊平为 accent_bg/fg（hover/active 层次消）；`#BAC3CF` 当 borders 也当 disabled 文字底（`alpha(@borders,0.55)`）；`rgba(92,97,108)` → `alpha(@window_fg_color,*)`。
- 残留清理（用户手动）：`git stash` 里 `pre-retransform`、`dark-var-migrate-broken`、`v2` 三个中间版备份，确认成品后可 `git stash drop`；`../_dark_var_migrate.py` 工作区脚本可删。

### 步骤 5 续 · GTK border-radius 调和（完成）

- 152 处 DDE 1–3px 微圆角归位到令牌集合，覆盖 8 个文件（`deepin/`、`deepin-dark/` × `gtk-3.0`、`gtk-4.0` × `gtk.css`、`gtk-dark.css`），每文件 19 处；逐处按选择器块定位替换，不是全局字符串替换。
- 归位依据（DESIGN.md §1.4 语义，非机械就近）：

| 选择器 | 旧值 | 新值 | 令牌 | 依据 |
| --- | --- | --- | --- | --- |
| `entry.search` | 20px | 5px | radiusItem | 搜索框=5；20px 胶囊违反「不要胶囊形」 |
| `spinbutton:not(.vertical):dir(rtl) button.up` | 4px 0 0 3px | 4px 0 0 4px | radiusRow | 外角已 4，接缝角 3→4 统一 |
| `spinbutton.vertical button.up` | 4px 3px 0 0 | 4px 4px 0 0 | radiusRow | 同上 |
| `.inline-toolbar` | 0 0 3px 3px | 0 0 4px 4px | radiusRow | 附着工具栏底角归行控件档 |
| notebook tab（top/bottom/right/left） | 1px / 0 0 1px 1px / … | 对应角 4px | radiusRow | 附着 tab 取最小非零令牌 |
| `scale trough` / `highlight` / `fill` | 2.5px | 5px | radiusItem | 细轨道按高度钳制，取控件档 5；`scale.fine-tune` 同轮一起归位，两者不是互为依据 |
| `.app-notification` | 0 0 2px 2px | 0 0 8px 8px | radiusWindow | 通知=8，与 CSD 窗口底角一致 |
| `calendar:selected` | 1.5px | 4px | radiusRow | 日格是行式可选单元 |
| `messagedialog…button`（last/first/only-child） | 3px 角 | 8px 角 | radiusWindow | 对话框 `dtk-window-radius`=8，按钮底角随窗口 |
| `.keycap` | 2.5px | 4px | radiusRow | 行内小徽标 |
| `.gedit-search-slider` | 0 0 2px 2px | 0 0 5px 5px | radiusItem | 搜索语义=5 |
| `.nautilus-window .floating-bar` | 4px 2px 0 0 | 4px 4px 0 0 | radiusRow | 统一 4；贴边角由 `.bottom.*` 置 0 |

- 豁免（`tokens.toml` 新增 `[radius.exempt]`，checker 按「选择器 + 值」双匹配跳过，每条必带理由）：
  - `.help_button` 100px ×8（gtk3/gtk4 × 浅/深）：帮助按钮的胶囊形，属 DESIGN §1.4「正圆除外」类，令牌集合无此档。
- checker：160 → 0（`python3 scripts/check-tokens.py .` → `全部一致`）。
- 反证：把 `.help_button` 的值改成 3px、把 100px 挪到 `.overlay-bar`，checker 均照常报错 → 白名单不是按值放行。
- 渲染验证：gtk3/gtk4 widget-factory 在 Xvfb :99 加载浅/深四组，无 GTK CSS 解析告警；截图中心像素 `#f9fcff`（浅，`window_bg_color`）/`#1f2326`（深，`base_color`）命中主题令牌，确认主题实际生效而非回退。
- 遗留：浅/深 widget-factory 截图逐张对照 DESIGN.md 的视觉验收由 Reviewer 出图。

### 步骤 5 续 · checker 盲区修复与长写圆角调和（完成）

前一轮的「0 告警」只覆盖简写 `border-radius:`。本轮把 checker 换成 CSS 块扫描器，补齐盲区后重新归零。

- **checker 扩面**（`scripts/check-tokens.py`）：
  - 覆盖 `border-top-left-radius` / `border-top-right-radius` / `border-bottom-left-radius` / `border-bottom-right-radius` 四条长写，按属性名逐条判定，不与简写正则重复计数。
  - 覆盖 `-gtk-outline-radius`：它是派生值（形状半径 + 焦点环外扩），外扩量取同规则的 `outline-offset`，缺省用 `[radius.outline].offset = 2`；`50%` / `100%` 正圆胶囊不参与判定。派生规则能直接抓出「形状改了、焦点环没跟上」的漂移。
  - 豁免匹配由子串改为「逗号分隔后逐项精确相等」：`.help_buttonx`、`.help_button:hover` 不再被 `.help_button` 前缀放行。
  - 新增 `--stats` 输出分类计数，便于每轮报数。
- **起点统计**（扩面后首次运行）：简写 801 条、长写 304 条、`-gtk-outline-radius` 20 条，**220 处漂移**。
- **归位 260 处**（8 个文件 × 32–33 处），逐条按「选择器首项 + 属性 + 旧值」精确命中，不做全局替换：

| 选择器 | 旧值 | 新值 | 令牌 | 依据 |
| --- | --- | --- | --- | --- |
| `#content_frame` | 上角 2px | 8px | radiusWindow | 关机/重启对话框上半帧；对话框=8 |
| `#buttonbox_frame` | 下角 3px | 8px | radiusWindow | 同一对话框下半帧，上下同半径才成完整圆角卡片 |
| `messagedialog.csd.background` | 下角 3px | 8px | radiusWindow | 与 decoration、动作区按钮统一，按钮不再戳出框底 |
| `messagedialog.csd decoration` | 4px | 8px | radiusWindow | 同上；简写值本是令牌，checker 不报，属语义修正 |
| `colorswatch.{top,bottom,left,right}` | 2.5px | 5px | radiusItem | 色块网格外角按格子档 |
| `colorswatch.* overlay` | 2px | 4px | radiusRow | overlay 自带 1px 描边，内嵌半径 = 外层 − 1，网格不会「一半圆一半方」 |
| `.linked.vertical > *:first/last-child` | 3px / 0px | 4px | radiusRow | 3px 就近归位；0px 见下条 |
| `.linked:not(.vertical) > *:first/last-child` | 0px / 3px | 4px | radiusRow | 同上 |
| `scale trough` 的 `-gtk-outline-radius` | 4.5px | 7px | 派生 | 形状已 5px，焦点环 = 5 + outline-offset 2；4.5 是 2.5px 时代残留 |
| `.help_button` | `border-radius: 100px` | 删除 | — | 死代码，见下 |

- **`.help_button` 死代码确认**：8 个文件里均为两段同特异性声明——前段 `border-radius: 100px`，后段无条件 `border-radius: 0`，后者胜出，渲染值一直是 0。删前段声明、保留同块 `padding: 3px 9px`；`tokens.toml` 的 `[radius.exempt]` 随之清空（机制保留，当前无在册条目）。
- **linked 组 0/3 互换是上游继承的复制错误**：`deepin/gtk-3.0/gtk.css`、`deepin/gtk-4.0/gtk.css` 是「横向 3px / 纵向 0px」，其余 6 个文件正相反；`upstream-dgt` 里同样是这两文件互换。横向 `.linked` 组外角被置 0 会出现突兀直角，故 8 文件统一到 4px。**这是本轮唯一超出「就近令牌」的改动（0 → 4），理由记录于此。**
- **对话框底角决策**：`decoration` / `background` / 动作区按钮三值原为 4 / 3 / 8，统一到 §1.4 的对话框半径 8；动作区 `first-child` 左下、`last-child` 右下、`only-child` 双下角均为 8。
- `docs/nosd/gtk-theme/radius-notes.md`：Researcher 的上游考据（半径历史、DTK 侧 6/8/18、长写盲区）随本轮入库。
- 验证：
  - `python3 scripts/check-tokens.py --stats .` → `简写 801 / 长写 304 / outline 20`，`漂移 0`，`check-tokens: 全部一致`；`make check` 同。
  - 反证（临时夹具）：长写 3px 报错、`-gtk-outline-radius` 4.5px 报错、`.help_buttonx` 与 `.help_button:hover` 均报错、登记过的 `.help_button` 100px 放行、`outline 7px` 与 `50%` 放行。
  - 8 个 GTK3/GTK4 CSS 经 `Gtk.CssProvider` 解析，0 条 parsing-error（`XDG_DATA_DIRS` 需带 `/usr/share`，否则 GSettings schema 缺失会中断）。
  - 12 个 CSS 括号平衡；`python3 -m py_compile scripts/check-tokens.py` 通过。
  - 取色器色块网格渲染：网格外角圆角、内部格保持直角（角像素 `cell1` 抗锯齿混合 vs `cell2` 纯色），嵌套半径生效。
- 遗留：CSD 对话框圆角在无头 Xvfb 里无法可视化——没有合成器时 GTK3 退化为方角实色框（已试 xfwm4，缺 Xfconf 起不来）。本轮以静态层叠核验代替（`messagedialog.csd` 三处半径按源序均为 8，无后续覆盖），最终视觉确认交 Reviewer 在有合成器的桌面出图。

### 步骤 5 续 · checker 收尾（完成）

- `iter_decls` 的 `}` 分支补 flush：规则可写成 `border-radius: Xpx}`（不带分号），旧实现在收块时直接清空缓冲，最后一条声明被整个丢弃。当前 8 个文件无此写法（`grep 'radius:[^;]*}'` 为空），属潜在洞，本轮补掉。
- 声明偏移改为取首个非空白字符，报出的行号与实际行对齐。
- 反证（无分号夹具）：旧版 4 条只抓到 1 条（带分号那条），新版 4 条全抓到，行号 3/4/5/7 与 `grep -n` 一致；真实仓库仍 0 告警，统计数字不变（简写 801 / 长写 304 / outline 20）。

### 步骤 5 续 · 深色 accent 跟随修复（完成）

阶段 2 视觉验收挖出的真 bug：深色主题换调色板后 accent 不跟随。

- **根因**：`deepin-dark` 把字面值放在 `active_color` 上，`accent_bg_color` 反向引用它（`gtk.css`：`accent_bg_color @active_color`）或同为字面值（`gtk-dark.css`：两者都是 `#14364d`）。覆盖层（`~/.config/gtk-{3,4}/nosd.css`）只重定义 `accent_bg_color`，碰不到 `active_color`，于是 `theme_selected_bg_color`、`selected_bg_color`、`wm_button_active_bg`、`osd_*` 这些挂在 `active_color` 下的全部停在旧蓝。浅色没这问题：`deepin` 里 `active_color @accent_bg_color`，方向是对的。
- **修法**：4 个文件 `active_color` 改为 `@accent_bg_color`；`gtk.css` 两个文件把字面值挪到 `accent_bg_color`（不挪就成自引用环）。深色原有 accent 值不变（`gtk.css` 仍是 `#106daa`，`gtk-dark.css` 仍是 `#14364d`）。
- `osd_hover_color` / `osd_active_color` 同样写死（`#639fe5` / `#4189df`），一并改为 `@accent_bg_color`。
- `theme_selected_bg_color` 在两个 `gtk.css` 里也是字面值 `#106daa`（`gtk-dark.css` 已是 `@active_color`），选中态主色会不跟随，改为 `@accent_bg_color`。
- `nosDshell` 侧双保险：`Assets/Templates/gtk3.css`、`gtk4.css` 补 `active_color` / `osd_hover_color` / `osd_active_color` 三条别名定义。
- 验证：`check-tokens.py` 全部一致；`@define-color` 引用图无环、无未定义引用；两份模板渲染后经 GTK3/GTK4 `Gtk.CssProvider` 解析 0 error；`nosDshell` 的 `Scripts/dev/lint.sh --changed` 通过。
- **运行时验证**（比截图更硬）：加载 `GTK_THEME=deepin-dark` 后在应用层覆盖 `accent_bg_color = #ff00ff`，用 `gtk_style_context_lookup_color` 读实际解析值，`accent_bg_color` / `active_color` / `theme_selected_bg_color` / `selected_bg_color` / `osd_active_color` / `osd_hover_color` / `wm_button_active_bg` 七项在 GTK3 与 GTK4 下全部为 `#ff00ff`（修复前 `theme_selected_bg_color` 仍为 `#106daa`）。
- 遗留：深色独有的 `accent_*` 阴影家族（`accent_hover_color`、`accent_active_color`、`accent_light_*` 等 9 条）仍是字面值。要跟随需要按 accent 派生明暗，GTK3 用 `shade()`、GTK4 没有等价函数，本轮不动，登记待决。

### 步骤 2 · Kvantum 侧取色跟随验收（完成）

- **环境**：容器内原本没有 Kvantum（`/gnu/store` 未挂载为空、pacman 也没有），补装 `kvantum` + `qt6ct`。验收用隔离的 `XDG_CONFIG_HOME`，主题目录取仓库 `kvantum/nosd` 的副本，不写仓库本体。
- **链路**：调色板 `primary` → `nosd.svg.tpl` 的 41 个 `{{colors.primary.default.hex}}` 与 8 个 `{{colors.primary_container.default.hex}}` → `~/.config/Kvantum/nosd/nosd.svg` → Kvantum 绘制控件。
- **A/B**：同一套控件，只改调色板 `primary`。基线 `#0c458e`（与仓库静态 SVG 同值），覆盖 `#ff00ff`。切换态按钮边缘像素 `(12,69,142)` = `#0c458e` → `(255,0,255)` = `#ff00ff`；六个页签（按压式按钮 / 工具按钮 / 单选复选 / 下拉调节输入 / 滑块滚动条进度 / 容器）的整图差异区域均非空，按钮组、单选复选组变化最明显。
- **说明**：模板渲染由脚本按 `TemplateRegistry` 的同名占位符替换完成，没有跑 nosDshell 的 QML 渲染器（容器里没有 shell 会话）。替换的占位符、输出路径与 `TemplateRegistry` 的 kvantum 条目一致，所以验证的是链路本身，不是渲染器实现。
- **截图**（`screenshots/`，未入库，与 Reviewer 的验收图同样处理）：`kvantum-<页签>-light-{baseline,accent-magenta}.png` 共 12 张，并排对比 `kvantum-accent-ab-{buttons,inputs,radios}.png` 3 张。
- **遗留**：容器内新装的 `kvantum`/`qt6ct` 属环境补充，不进仓库依赖；`accent_*` 阴影家族仍字面值（见上一节）。

### 步骤 5 续 · St 回归止血：深色 cinnamon/gnome-shell 回滚为字面值（完成）

- **根因**：`1a7cc23` 把 `deepin-dark/cinnamon/cinnamon.css`（341 行）与 `deepin-dark/gnome-shell/gnome-shell.css`（470 行）也转成了 `@define-color` + `@accent_bg_color` 引用，但 St（Cinnamon / GNOME Shell 的 CSS 引擎）不认 `@define-color`：`background-color: @x` 整条声明被丢弃，`border: 1px solid @x` 保留宽度、丢掉颜色，边框变透明。该提交说明里写的是「cinnamon/gnome-shell 跳过」，实际 diff 里改了，属说明与改动不一致。
- **处理**：两个文件恢复到 `1a7cc23^`（`git checkout 1a7cc23^ -- <两文件>`）。后续没有任何提交动过这两个文件，且该提交对它们几乎全是颜色转换（非颜色改动只有空行和一处 `box-shadow`），整文件恢复不会带回别的回退。
- **现状**：`@define-color` 0 处、`@` 颜色引用 0 处，字面值恢复（cinnamon 145 个 hex、gnome-shell 201 个）。
- **浅色未受影响**：`deepin/cinnamon/cinnamon.css`、`deepin/gnome-shell/gnome-shell.css` 在 `1a7cc23` 里 numstat 为空（没被改），一直是字面值，0 处 `@` 引用。
- **护栏**：回滚后全仓 `@define-color` 只出现在 `gtk-3.0/` 与 `gtk-4.0/` 下（12 个文件），St 消费的 `cinnamon/`、`gnome-shell/` 目录为 0 —— 这条可以直接作为以后改色的检查项。
- **计数口径**：我按每个 `@name` token 数，回滚前是 cinnamon 186 处、gnome-shell 251 处；Researcher 报的是 152 / 217，口径不同（可能只数特定属性），结论一致：改完之后是 0。
- **待阶段 3**：生成时注入方案（St 支持 `@import`，后声明胜出）。

### 阶段 3 · Cinnamon / GNOME Shell 取色注入（实施完成，真机待验）

决策见 `docs/nosd/gtk-theme/shell-accent-decision.md`、依据见 `docs/nosd/gtk-theme/shell-accent-scheme.md`。

- **注入点**：`deepin{,-dark}/{cinnamon,gnome-shell}/*.css` 四个文件末尾各加 `@import url("nosd-accent.css");` 与说明注释；同目录各放一份只含注释的占位 `nosd-accent.css`（随包分发，没有 nosDshell 时主题保持静态 accent）。
- **安装**：`Makefile` 新增 `install-user`（`PREFIX=$(HOME)/.local`）。覆盖文件只有装在用户主题目录才写得进去；`PREFIX=/usr` 时生成器无权限，St 侧退化为静态。
- **checker**：新增规则——`cinnamon/`、`gnome-shell/` 下出现任何 `@xxx`（`@import`/`@keyframes`/`@media` 等 at-rule 白名单之外）即报错，注释里的提及不算。反证：把 `1a7cc23` 的两个文件放进夹具 → **435 处漂移**，正是当时漏网的形态。
- **生成器**：`nosDshell/tools/nosd-theme` 新增 `shell_accent` 模块与 `--shell-accent-out/--theme-css/--accent` 三个参数。扫描主题 css，把含 `#5294E2`/`#5294e2`/`#2679db` 的规则**原样重声明**，值换成当前 accent 与 `L−10%` 派生色；选择器由扫描得出，不手抄。
  - 实测（accent 覆盖为 `#ff00ff`）：gnome-shell 51 条规则、cinnamon 31 条，选择器集合与主题 css 完全一致，输出残留原字面值 0，括号平衡。
- **深色 accent 阴影族**：`scheme.rs` 新增 `derive_accent_family(primary)`（色相偏移 + 饱和比率 + 亮度余量），9 条在 `#106daa` 下逐位复现原值；`inject_accent_family` 在 main 出口统一注入，predefined scheme 与图片取色两条路径共用。单测另覆盖 `#ff00ff`/`#2ca7f8`/`#7fb069` 不塌白。
- **模板与注册表**：`Assets/Templates/gtk{3,4}.css` 补 9 条 `accent_*` 引用；`TemplateRegistry` 新增 `shell-cinnamon`、`shell-gnome` 两条目，`post_hook` 调用生成器写两个主题目录。
- **未验证（环境阻塞，如实记录）**：`TemplateRegistry` 的 QML 条目没有运行时验证（容器无 shell 会话）；`@import` 放文件末尾在真机 St 上的层叠行为是源码推断，非契约。

### 阶段 4 · 打包与发布链路验证（完成，含两处环境替代）

- **deb**：`dpkg-buildpackage` 在 Arch 容器里被 `debhelper` 挡住（`dpkg-checkbuilddeps: unmet build dependencies: debhelper`，Arch 无该包）。改用等价构建：`make install DESTDIR=<stage>`（即 `dh_auto_install` 会做的事）+ `dpkg-deb --build`，control 字段按 `dh_gencontrol` 的规则补齐（`${misc:Depends}` 展开为空、Version 取 changelog、Maintainer 取源段）。产物 270 KB / 1917 文件。
- **rpm**：`rpmbuild -bb`（本地造 `nosd-theme-0.1.0.tar.gz` 源包）出包 567 KB / 1996 文件。
- **arch**：`makepkg -f --nodeps` 出 `nosd-theme-git-0.1.0-1-any.pkg.tar.zst` 652 KB；用 `pacman -U --root /tmp/archroot` 装进干净 root（不是装进当前系统），1917 文件落位 `/usr/share/themes/{deepin,deepin-dark}` 与 `/usr/share/Kvantum/nosd`，pacman DB 有记录。
- **落位与生效验证**：
  - 三个包内都有 4 个 `nosd-accent.css` 占位；包内 `deepin/cinnamon/cinnamon.css` 末尾 `@import url("nosd-accent.css");` 在。
  - 从 deb 解出的树直接当 `XDG_DATA_DIRS` 跑 gtk3-widget-factory：浅色中心像素 `#f9fcff`、深色 `#1f2326`，无 CSS 解析告警。
  - 同一棵树作为 Kvantum 主题跑 kvantumpreview：切换按钮边缘 `#0c458e`，主题真实生效。
- **`make install-user`**：`HOME=/tmp/fakehome` 实跑，落 `~/.local/share/themes/{deepin,deepin-dark}/{cinnamon,gnome-shell,...}` 与 `~/.local/share/Kvantum/nosd/`，4 个占位齐全——这是 St 取色注入唯一可写的安装形态。
- **release.yml 修整**（对照 PLAN §6.5「deb / rpm / tar.gz 三样」）：
  - 补 `build rpm` 步骤（原工作流只产 tar.gz + deb，缺 rpm）。
  - tar 步骤改用 `git archive`：原来 `tar` 整个目录会把 `arch/pkg/` 等本地构建产物打进发布包（本地实测发现），`git archive` 只取受版本控制的文件。
  - 去掉 `dpkg-buildpackage` 后面的 `|| true`：原来构建失败也会继续发布，可能发一个空 dist。
- **release.yml 终审两处必修**（`a5a623e`）：apt 清单补 `debhelper`（debian/control 的 Build-Depends，否则去 `|| true` 后构建直接 unmet）；rpm 版本改为 `sed` 写 spec `Version:` 字面量——`--define "version"` 覆盖不了 spec 内置宏，`VERSION=9.9.9` 本地全链路模拟产出 `nosd-theme-9.9.9-1.noarch.rpm` 验证。
- **未做（如实记录）**：没有推 tag，所以 GitHub Actions 本体未跑；`dpkg-buildpackage` 原命令因缺 debhelper 未执行（用等价构建替代）。

### 阶段 5 · Kvantum 收敛到 deepin GTK（施工中）

依据 `docs/nosd/gtk-theme/kvantum-convergence-map.md`（`437ad42`）。目标是同一张脸，不是只对 accent。

- **SVG 全色板化**：`nosd.svg.tpl` 的 47 个六位硬编码 hex 全部换成 M3 占位符（13 类：`surface` / `surface_container` / `surface_container_low` / `on_surface` / `on_surface_variant` / `outline` / `outline_variant` / `primary` / `primary_container` / `error` / `shadow` / `tertiary` / `secondary`），残留 hex 归零。
- **施工图漏了三位 hex**：tpl 里还有 57 处 `fill:#fff` 与 1 处 `fill:#666`，映射表的统计口径是 `#[0-9a-fA-F]{6}`，三位写法没进表。首次按「字形→`on_surface`」映射时按钮出现黑边（白色高光描边被染成深灰），改为**全部 → `surface`**、`#666` → `on_surface_variant` 后正常。这条已回写进本节，映射表本身未改（属 Researcher 文档，交由下一轮修订）。
- **三条设计差异已落实**：`#222d32` 深色标题栏 → `surface`（DDE 标题栏是窗口色）；`menuitem-toggled` 的浅灰悬停 → `primary`（DDE 菜单悬停是 accent 底）；`#dee0e1` 灰焦点环 → `primary`。
- **静态 `nosd.svg`**：用 deepin 浅色调色板（`@window_bg_color #f9fcff`、`@accent_bg_color #2ca7f8`、`@window_fg_color #303030` 等）经模板渲染生成，随包分发时不再是 KvAdapta 配色。
- **kvconfig 进模板管线**：新增 `nosd.kvconfig.tpl`（39 处颜色占位符），静态版同源渲染；`nosDshell/Assets/Templates/kvantum-nosd.kvconfig` + TemplateRegistry 新增 `kvantum-config` 条目输出 `~/.config/Kvantum/nosd/nosd.kvconfig`——原先 5 处 `text.focus.color=#0c458e` 永远停在旧 accent 的问题消解。
- **文本色**：`#000000xx` / `#ffffffxx` / `black` / `white` 全部改为 `on_surface`（带原 alpha 后缀）或 `on_primary`；`[MenuItem]` 补 `text.toggle.color={{colors.on_primary...}}`，深色下「浅底白字」的崩点消除。
- **几何**（映射表已明确项）：`slider_handle_width` 18→15、`tickless_slider_handle_size` 16→15、`splitter_width` 4→1、`[PanelButtonCommand]` frame 4/4/4/4→2/2/6/6 且 text.margin 上下 2/4→0/0、`[LineEdit]` frame 左右 2→8。
- **未做（如实记录）**：
  - `slider_width` 未改：映射表给的目标 5px 依据是 `scale trough` 的 `border-radius: 5px`，那是圆角不是厚度（Reviewer 指出），并入待标定组。
  - 5 项待标定（`progressbar_thickness`、`layout_margin`、`spin_button_width`、`toolbar_interior_spacing`、`frame.expansion`）未量像素，保持原值。
- **验证**：浅/深两套调色板各渲染一份 SVG+kvconfig，`kvantumpreview` 实测——浅色按钮面 `#e6e8eb`、切换态 `#2ca7f8`、标题栏 `#f9fcff`；深色按钮面 `#2d333a`、切换态 `#106daa`、标题栏 `#1e2329`，深色不再出现浅色控件。`check-tokens` 全部一致、`lint.sh --changed` 通过。

### 阶段 5 续 · 页签栏/菜单栏/工具栏浅色带的根因与修复（完成）

深色截图里页签栏那条浅灰带，先后排除了两个岔路，最后落到 QPalette。

- **根因**（Researcher 源码 + PyQt6 实证）：`Style::polish(QPalette&)` 只有一行 `palette = standardPalette()`，而 `standardPalette()` 只填 `[GeneralColors]` 里出现过的角色。我们的 kvconfig 与 tpl 里 `GeneralColors` 计数是 0，于是 `Window` 停在 QPalette 默认构造值 `#efefef`——正好是量到的那条带子。`PE_PanelMenuBar` 在 Kvantum 里是 `break;`、`PE_PanelToolBar` 是 `return;`，两者根本不画底，露出的就是 `QPalette::Window`。
- **排除的两个岔路**：`respect_DE` 在 1.1.9 里只影响图标尺寸、`iconless_*`、`blurring` 与 KDE 滚轮翻页，不碰颜色；补 SVG `tabBarFrame-*` 切片只影响基线，背景仍无人画，且缺元素会回落 Kvantum 内置默认主题。
- **修复**：`nosd.kvconfig.tpl` 新增 `[GeneralColors]` 全套 27 个角色（`window`/`base`/`alt.base`/`button`/`light`/`mid.light`/`dark`/`mid`/`highlight`/`highlight.text`/`text`/`window.text`/`button.text`/`disabled.text`/`shadow`/`link`/`link.visited`/`tooltip.*`/`progress.*`/`inactive.*`），全部走占位符。四个斜面色 `light`/`mid.light`/`dark`/`mid` 拉平成 `surface`——KvAdapta 靠它们画浮雕，DDE 是平面设计，不拉平颜色对了看起来仍是另一套。
- **旧假设作废**：`tokens.toml` 里「kvconfig 省略 `[GeneralColors]` 走 QPalette」不成立——省略得到的是 Qt 默认调色板，不是 DE 的。给了 `[GeneralColors]` 之后 Kvantum 完全接管 Qt 配色，这正是统一风格要的。
- **验证**（同一份 SVG、同一个 style，只差 kvconfig）：深色 `页签栏/菜单栏/工具栏/内容底` 全部 `(30,35,41)`、按钮 `(45,51,58)`、切换态 `(16,109,170)`；浅色对应 `(249,252,255)` / `(230,232,235)` / `(44,167,248)`。修复前深色页签栏是 `(239,239,239)`。

### 阶段 6 · 复选/单选/开关指示器去烘焙色、与 Kvantum 收敛（完成）

真机实测（Kanagawa 调色板，`pcmanfm-qt` + `gtk4/3-widget-factory`）暴露的最大问题：
GTK 的 `checkbox-*`/`radio-*`/`switch-*` PNG 把旧默认蓝 `#2ca7f8` 烘死在像素里，
无法跟随 `nosd.css` 注入的 accent。

- **根因**：指示器整枚是 `-gtk-icon-source` / `background-image` 的 PNG，颜色是
  素材自身像素，CSS 变量管不到。与 Qt 侧（Kvantum SVG 占位符随模板渲染）形成
  结构性落差——同一 accent 下 GTK 出蓝、Qt 出绿。
- **方案**：盒体几何回 CSS（`background-color`/`border`/`border-radius`），字形走
  `-gtk-recolor` + 黑色 SVG（`check-symbolic`/`dash-symbolic`/`radio-dot-symbolic`，
  自制素材，对齐 Kvantum `path5083` 同形对勾）。GTK 4.22 / 3.24 实测 `-gtk-recolor`
  正常吃 `color`。`switch` 改 `background-color` 轨道 + `slider` 圆钮，
  `switch_trough_color`/`switch_knob_color` 进默认值块可覆盖。
- **状态面**：选中/悬停上下文（`menuitem:hover`、`modelbutton:hover`、
  `row:selected`、`.view:selected`、`infobar`）盒体转透明、`accent_fg` 描边与字形，
  对齐 deepin `-selected` 素材的「accent 底上裸字形」；禁用态盒体走
  `insensitive_base_color`、字形 `alpha(accent,0.45)`。`modelbutton` 是 GTK4
  popover 菜单的实际节点名，不在原主题的选择器里，已补。
- **误报一条**：选中行上的深色对勾一度以为 `color` 没生效，实测是本调色板
  `accent_fg_color=#1f1f28`（深底字）按设计落在 accent 行上——对照
  `~/.config/gtk-4.0/nosd.css` 后确认行为正确。
- **Kvantum 侧**：`checkbox-checked-normal`、`checkbox-tristate-{normal,focused}`、
  `radio-checked-normal` 从「accent 实心底 + 反白字形」改为「`on_surface_variant`
  描边框 + `primary` 字形」，与 GTK 新形态及 deepin 深色原素材一致；
  `radio-checked` 顺带删掉只起蒙版作用的 `surface` 中层圆。tpl 与静态 svg 同步改。
- **验证**：`gtk4-widget-factory`/`gtk3-widget-factory`（deepin-dark、
  `XDG_DATA_DIRS=/tmp/gtktest` 隔离测仓版）——对勾/圆点/横线取到 `#76946a`；
  开关 OFF `#4d5364` 轨 + `#0e0e0e` 钮、ON `#76946a` 轨；选中行深色字形可读。
  `kvantumpreview` 复选/单选页签渲染描边框 + accent 字形与 GTK 一致；
  `pcmanfm-qt` 菜单勾选/单选正常。`make check`（check-tokens）全部一致；
  `border-radius` 用 `50%` 过令牌校验。
- **遗留（如实记录）**：GTK2 的 `gtk-2.0/assets` 仍是 PNG 主题，无 recolor 机制，
  旧蓝无法跟随，属平台限制；gtk-3.0/4.0 资产目录里旧 PNG 已无 CSS 引用，暂留
  文件未删（包内 1.2M，去留另行决定）。

### 阶段 7 · 语义变量别名方向翻转 + 弹层/标题栏契约化（完成）

阶段 6 之后的真机复验（niri + nosDshell 实层、`pcmanfm-qt`、gtk3/4-widget-factory、
全屏截图 + 像素采样）又暴露了三类模板契约漂移，本阶段一并收口：

- **根因一（别名方向反了）**：深色皮肤默认值块里旧变量名先持字面值、语义名反向
  引用旧名（`base_color #0c0e0f` → `view_bg_color @base_color`）。`nosd.css` 注入
  语义名后，消费方仍走旧名字面量，取色覆盖被旁路。修复：`deepin-dark/` 四文件的
  默认值块重写为「语义名持字面值 → 旧名（`fg_color`/`bg_color`/`base_color`/
  `active_color`/`theme_*`/`wm_*`/`text_color`/`selected_*`）全部别名到语义名」，
  外部按旧名覆盖的行为不变（别名是引用不是拷贝，GTK `@define-color` 链在定义时
  解析为最终值，方向反了才有效——已用部署副本实测验证）。
- **根因二（选择器用了契约外的旧变量）**：`headerbar`/`titlebar` 走
  `@toolbar_color`（旧名、且有一条 `border-color: blue` 字面量），`popover.background`
  走 `shade(@base_color,0.8)`。修复：标题栏改 `@headerbar_bg_color` /
  `@headerbar_backdrop_color`，边框改 `@borders`；popover 底改
  `@popover_bg_color`。deepin/ 与 deepin-dark/ 的 gtk-3.0、gtk-4.0 各两份文件统一应用。
- **根因三（Qt 弹层面与 shell 语义不同级）**：`menu-normal` 用 `surface`，而 shell
  弹出层与 GTK `popover_bg_color` 都取 `surface_container`。`nosd.svg.tpl` 与静态
  `nosd.svg` 改为 `{{colors.surface_container.default.hex}}`；部署文件实测菜单底
  `#2a2a37`，与 GTK4 `GtkPopover`（自编译探针 `.popup()` 截屏采样）完全相同。
- **顺修（静态回退缺陷）**：`deepin-dark/` 的 `card_bg_color #fbfbfc`/
  `card_fg_color #303030` 是从浅色文件带下来的白底卡——`nosd.css` 不在场时深色
  主题会出现白卡。改为 `@view_bg_color`/`@view_fg_color`（对齐
  `deepin/gtk-3.0/gtk-dark.css` 同位定义）。
- **模板同步**：`nosd-app-themes` 的 `nosd.svg.tpl`（含阶段 6 的指示器收敛与本次
  `menu-normal`）回灌 `nosDshell/Assets/Templates/kvantum-nosd.svg`，两份模板现
  逐字节一致（diff rc=0）；`kvantum-nosd.kvconfig` 本就一致。
- **验证（r4 轮，全屏截图）**：
  - GTK4/GTK3 factory：暗底 `#1f1f28`、accent `#76946a` 全控件落位、headerbar 与
    窗口同色无边线；对勾/圆点 = 描边框 + accent 字形。
  - `pcmanfm-qt`：主窗 `#1f1f28`、视图底 `#21212b`、菜单底 `#2a2a37`、悬停
    `#76946a`；偏好设置对话框复选框 = 描边框 + accent 对勾（与 GTK 同形态）。
  - GTK4 `GtkPopover` 探针：底 `#2a2a37` = `popover_bg_color` = Kvantum 菜单底。
  - `GTK_THEME=deepin`（浅色变体）同程序实测同样服从 `nosd.css` 注入——契约对
    两个变体同时成立。
  - `make`（无需构建）+ `python3 scripts/check-tokens.py .`：全部一致。
- **误报两条（如实记录）**：gtk4/gtk3 factory「Sans Regular 12」下方的蓝条是
  `GtkColorButton` 的应用数据（`红 19%，绿 41%，蓝 63%`），非主题；`link button`
  的静态蓝是两侧一致的约定——`nosd.css` 契约不含 `link_color`，qt6ct 调色板同为
  静态蓝。
- **遗留（如实记录）**：`gtk-4.0/assets/window-menu-press*.svg` 按压态图标烘了
  `#2ca7f8`，以 `background-image: url()` 引用，CSS 变量与 symbolic recolor 均
  管不到（静态 deepin 蓝，忠实上游，仅按压瞬间出现）；`metacity-1/`、`xfwm4/`、
  `cinnamon/`、`gnome-shell/` 内若干 `#2ca7f8`/`#fbfbfc` 为其他桌面环境的静态
  皮肤资产，不在本契约范围。

### 待办 / 开放项

- 步骤 7：`build-deb` 真机验证；`icons/` 并入（deepin-icon-theme 尚未入仓，用户拍板不做）。
- 步骤 8：上游 PR 暂缓（用户拍板不做）。
- 图标主题：`icon_theme=Papirus-Dark` 未动。
- 真机待验：Cinnamon/GNOME Shell `@import` 末尾层叠与换色渲染截图、CSD messagedialog 底角 8px 合成器截图、`TemplateRegistry` QML 条目运行时验证、`install-user` 真机全链路——均为容器无桌面会话的环境阻塞项，到真机窗口补。
- PKGBUILD 建议加 `pkgver()`（`git describe`），版本号三处（debian/spec/PKGBUILD）现靠人工同步。

## 2026-XX 控件级圆角收敛（Kvantum 几何重构 + GTK 字段令牌对齐）

接「控件级审计管线」建设之后的几何收敛轮。审计断言把半径锚到令牌
（按钮=radiusRow=4、文本字段=radiusItem=5，DESIGN.md §令牌表 /
`Commons/Style.qml` settingsFieldRadius），暴露两处真偏差并修复。

### Kvantum 几何模型（实测定论，防止后续再踩坑）

- 角块尺寸 = `frame.left × frame.top`（角元素被缩放/裁切到角块框，不是按
  自身元素大小锚定）。frame.left=1 时 6×6 的角元素压成 1×1 不可见；
  frame.left=5 时同元素显示为 5×5 → r5 弧。
- widget 矩形无 alpha：Kvantum 把控件整框画满，"圆角"只能是**画出来的
  描边/面色弧**，角部"透明"实为透出窗口色（offscreen 截图 alpha 全 255）。
- 帧边条（top/left/right/bottom 元素）按其 frame 度量拉伸/平铺，角元素
  占据帧边交叉的角块区域。
- 原 KvAdapta 字段族（lineedit/combo）所有 frame 元素是 `opacity:0` 的
  2×2 占位 → 渲染为平面 field + 底部 `*-bottom` 下划线（Adwaita 风格），
  与契约的圆角描边字段不符。

### 修复一：按钮角弧 2px → radiusRow=4

- 10 个角组（normal/pressed/toggled 的 topleft、bottomleft，focused 四角，
  其余角为 `<use>` 镜像）原 `A 2,2` 弧 + 全盒辉光 → 剪影近方形。
- 重写为单一楔形路径（盒扣除角弧外区域），三份文件同步：按钮剪影现为
  可见 r4 圆角，辉光渐变随楔形裁剪（顺带去掉按钮下投影，与 GTK 扁平
  按钮一致）。

### 修复二：字段族重构（lineedit/combo 及继承它们的 spin/toolbar 字段）

- kvconfig：`frame.top/bottom/left/right = 5`（角块 5×5 才能容纳 r5）；
  `text.margin.left/right = 4`（内边距保持 ~9px 与 GTK `padding 2px 8px` 相当）。
- 新增可见边框元素（每族 × normal/focused 两态）：
  - 4 个角组 = 描边环（外 r5 弧→内 r4 弧）+ 面色扇形；
  - top/left/right 边 = 1px 描边 + 4px 面色条（补满 frame 带避免窗色缝隙）；
  - `*-bottom` 元素改为 `<g>`：4px 面色带 + 1px 描边条（原 2-3px 下划线
    与角块几何不兼容）。
- normal 描边 `outline_variant`，focused 全框 `primary`——对齐 GTK
  `entry:focus { border-color: @active_color }` 的 accent 描边焦点态。

### GTK 侧

- `entry { border-radius: 4px→5px }` 四份文件统一（契约 radiusItem=5；
  `entry.search` 本就是 5px）。

### 审计/度量教训（写进探针，防误报）

- GTK 快照有真实 alpha；Qt offscreen 无 alpha，"透明角"渲染为窗口色。
- Qt 掩码测量需把"与字面角像素同色"的像素判为控件外（紧容差 ≤3），
  且面色=窗口色时掩码只剩描边环是**合法稀疏**，回退阈值要 <5 像素。
- 半径读数有系统性偏差（描边内缩+AA），探针报 `radius_est`
  （角均值+GTK 2/Qt 1 修正），断言容差 ±2。

### 验证

- `theme-audit.py audit --scheme Kanagawa --mode both`：暗色 25 OK /
  亮色 25 OK / 0 WARN / 0 FAIL（按钮、entry、combo、spin、progressbar、
  slider、check/radio、link、scrollbar、header 面、焦点态全断言通过）。
- `check-tokens.py`：全部一致（SVG 良构 + tpl↔shell 模板逐字节护栏仍绿）。
- GTK3 探针本轮未跑（历史超时，环境项），GTK3 CSS 与 GTK4 同步修改。

### 遗留

- GTK 亮色 entry 描边近不可见（`@borders` 极淡）vs Qt `outline_variant`
  偏明显——结构一致、描边令牌选择差异，若需完全隐形可把 Qt normal 描边
  换成更弱的语义键。
- 其余控件族（tab、menu、header、scrollbar groove、树/列表行悬停）的
  圆角与面语义尚未纳入审计断言，后续按需扩展 `exp_radius` 表。

## 2026-XX 叠加梯契约面收敛（nosd-theme overlay 派生键）

全方案矩阵复跑（11 套配色 × 亮暗）暴露两类暗色偏差，根因是「控件面
没有壳语义」：GTK 字段用 `shade(base,0.8)` 变暗、Qt 字段=surface，
而 DESIGN §1.3 的契约是 `overlay("field")` = onSurface×0.15 叠在表面
——暗态是**亮洗**、亮态是**暗洗**。Nord 暗色下三端三个方向：
GTK #262a31（暗洗）/ Qt #2e3440（平）/ shell ≈ #4a505b（亮洗）。

### 根因与收口

模板引擎没有 RGB 混合能力（`blend` 是 HCT 色相，`lighten/darken` 是
HSL 亮度，`{% if %}` 条件块部署版不支持）——单键无法表达
「暗态亮洗、亮态暗洗」的同一语义。收口在渲染器：`scheme.rs` 新增
`inject_overlay_ladder()`，与 `inject_accent_family` 同在出口统一派生
（predefined scheme 与图片取色两条路径共用），把 §1.3 的 8 档
`overlayLevels` 烘焙为 `mix(surface, on_surface, α)` 实色键
`overlay_{idle,subtle,hover,field,strong,checked,press,indicator}`。
键缺失时渲染为 `{{UNKNOWN:..}}` 字面（显眼失败、不静默）；模板与
工具同包发版，运行时一致。

### 映射（写入 DESIGN §1.3 的梯档语义）

| 控件态 | 梯档 | 依据 |
|---|---|---|
| 字段面（entry/combo/spin interior） | `field` 0.15 | §3.5.4 文本输入底色 field |
| 按钮面 | `strong` 0.20 | NButton `overlay("strong")` |
| 按钮悬停 | `checked` 0.30 | RoundedButton hover 用 press(0.50) 是玻璃辉光语义，app 实心面取次一档 |
| 禁用面 | `idle` 0.03 | NButton disabled `overlay("idle")` |
| pressed/toggled | accent | 已有 |

### 落地

- **GTK 主题四份 css**：新增 `field/strong/checked/idle_color` define，
  静态回退按原观感烘焙（dark: shade(.8/.85/1.15/.88)，light: @view_bg），
  entry/focus/disabled、button/hover/disabled 规则重指；nosd.css 覆盖层
  提供同名 define 实现动态接管（GTK define-color 后定义生效）。
- **GTK 覆盖层模板 gtk3/gtk4.css**：新增四条梯档 define，渲染为
  `{{colors.overlay_*.default.hex}}`。
- **Kvantum svg.tpl**：button-normal/focused 族面色→`overlay_strong`
  （15 处），button-pressed 族→`primary`（6 处，对齐契约 pressed=accent），
  lineedit/combo/spin 族面色→`overlay_field`（36 处）；`nosd.kvconfig`
  palette `base.color`→`overlay_field`、`button.color`→`overlay_strong`。
- **qtct.conf**：QPalette `button`→`overlay_strong`、`base`→`overlay_field`。
- **静态产物**：nosd.svg/kvconfig 以 Deepin 浅色重烘
  （field=#dadada、strong=#d0d0d0）。

### 审计升级

- 断言从「GTK↔Qt 相等」升级为「两端各自 ≈ 契约梯档色」（容差 14），
  等式成立不再掩盖共同偏离契约。
- `button_toggled` accent 断言改 `dominant`（`center` 落在文字 AA
  像素上的误报，Catppuccin/Tokyo-Night 曾触发）。
- Qt 剪影掩码改「非窗口透出像素」：field 面亮于窗口时旧的面色掩码
  只含描边环内侧矩形 → 圆角误报 0。

### 验证

- `theme-audit audit` **11/11 方案 × 亮暗双态全绿**（31 OK/0 FAIL ×22），
  含上轮失败的 Nord/Catppuccin/Tokyo-Night/nosDshell-default。
- `cargo test`（guix shell rust）：62 passed；`check-tokens` 全部一致；
  `lint.sh --changed` 无新错。
- 目视：Nord 暗色按钮/字段为亮洗浮起面，亮色为暗洗沉降面，
  与 shell 梯档观感一致。

### 遗留

- 按钮 hover → checked 是取舍（契约 RoundedButton 用 press 0.50）；
  Kvantum 无 pushbutton hover 态元素，Qt 侧 hover 与 normal 同面。
- tab/menu/scrollbar、switch 轨道等其余控件族尚未映射梯档。

## GTK3 探针复活 + spinbutton 节点代际差修复（2025-XX）

### 根因（gtk3 超时）

`probe_gtk3` 用 `for _ in range(30): ctx.iteration(True)` 泵主循环——
`iteration(True)` 是**阻塞**语义，X 事件队列排空后第一次调用就
永久等待，表现为 Xvfb 下无输出超时。GTK4 路径无此问题是因为它用
deadline 有界等待 + `iteration(False)` 排空。修复：与 GTK4 同型，
映射等待设 3s 上限 + 非阻塞迭代 + `usleep` 退避。

### 根因（GTK4 spinbutton 面色）

GTK4 `GtkSpinButton` 的文本节点名是 `text`（GTK3 里是实体 `entry`
子控件）。deepin 系 gtk-4.0 里 22 条 `spinbutton … entry` 选择器
全部落空：min-width/radius/边距失效，文本区只吃 GTK 内置默认样式
（#19191f 而非 field #383738）。审计报出的 `gtk3↔gtk4 spin面`
差异实为两处叠加：文本区缺字段面（真缺口）+ down 钮因 value=0
合法禁用呈 idle（探针取值巧合）。

修复：gtk-4.0 两份主题的 `spinbutton…entry` 选择器全改 `text`；
`entry`/`entry:focus`/`entry:disabled` 基础规则组并入
`spinbutton > text`（字段面/焦点描边/禁用梯档随动）。
GTK3 文件不改——其子节点本就叫 `entry`。

### 审计升级（gtk3 并入断言面）

- 探针补 `saturated`/`strip` 指标、spin 取值 0→50（避开 down 钮
  合法禁用造成的度量巧合）。
- `evaluate()` 新增：gtk3 变量契约（theme_bg/selected）、面色≈梯档
  （button/combo=strong，entry/spin=field——GTK3 下拉是按钮形态）、
  accent 跟随（switch/check/radio/进度/toggled）、gtk3↔gtk4 同脸
  （button/entry/spin）、按钮/entry 圆角。单态断言 31→47 项。
- `--skip-gtk3` 或无数据时出 WARN 而非静默跳过。

### 验证

- `theme-audit audit` Kanagawa 亮暗 47 OK/0 FAIL ×2。
- 全矩阵（11 方案 × 双态）gtk3+gtk4+qt 三探针复检见提交正文。

## 滚动条滑块接叠加梯（2026-11-15）

### 根因

GTK 滚动条滑块是方案无关的烘焙值：暗色 `rgba(255,255,255,.3/.5/.4)`、
亮色 `alpha(@_static_black,.4/.6/.8)`、OID 实底 `#8a8e96`——不随配色
方案变；Qt/Kvantum 用 `outline_variant` 等离散键，三态间也无梯档
递进语义。shell 的梯档里 `indicator`(0.25) 正是"指示性控件"档。

### 收敛方案

- **GTK（4 份 css）持久滑块**：`mix(@base_color, @text_color, W)`
  不透明梯档——normal 0.25/hover 0.30/press 0.50。
  选用 mix() 而非 alpha()：半透明色在深色 trough 上二次合成会偏离
  梯档（实测偏亮 ~30）；mix() 直接产出与烘焙 overlay_* 同值的不透明
  色，静态主题与覆盖层下都正确。注意 GTK `mix(c1,c2,f)` 的 f 是
  **第二参数**权重（曾传反实测验证）。
- **GTK OID/侧栏滑块**：保留 `alpha(@text_color, …)` 半透明——
  瞬态指示器需要透出内容；`.category-label` 等借用
  `@scrollbar_slider_color` 做弱化文字色的调用点保持原值不动。
- **Kvantum**：`scrollbarslider-normal/focused/pressed` 填色
  `outline_variant/outline/on_surface_variant` →
  `overlay_indicator/overlay_checked/overlay_press`，与 GTK 同梯档。
- 静态 nosd.svg 重烘（Deepin light：#c6c6c6/#bcbcbc/#949494）。

### 审计升级

- 探针滚动条改为真实 `ScrolledWindow`+`ListBox`（40 行）：
  裸 `Gtk.Scrollbar` 无滚动上下文画不出滑块；
  `gtk-overlay-scrolling=False` + `POLICY.ALWAYS` 拿持久滑条
  （OID 瞬态滑条仅 0.4 透明度，快照近似不可见）。
- 新指标 `edge`：右上缘主色，半透明滑块按窗口底色合成。
- 新断言：滚动条滑块 ≈ overlay_indicator（三端）；
  `qt palette link == primary`；`gtk4/gtk3 link ≈ accent_standalone`；
  `qt menubar/toolbar/notebook ≈ surface`。单态断言 47→56 项。

## 设置控件族对齐 shell §3.5.4（2026-11-15）

### 根因

GTK/Kvantum 的设置控件沿用 KvAdapta/deepin 旧造型：开关 36×20，
滑块 15px accent 色钮，字段 22px，建议按钮 accent 实底白字，
boxed-list 无边框容器语义缺失，Kvantum 按钮四角残留径向渐变叠层
（截图四角黑斑），滑块槽/进度槽取 `surface_dim`/`shade(base,0.8)`
近黑——全部偏离 DESIGN §3.5.4 的壳内控件契约。

### 收敛方案

- **开关（GTK3+4）**：40×22 胶囊、18px 白钮（off=@strong_color 轨+
  白钮；on=@accent_bg_color 轨+@accent_fg_color 钮——对应 shell
  NToggle 的 onAccent/onWallpaper 双态），禁用透明度 0.6。
- **滑块/进度条（GTK3+4+Kvantum）**：2px 槽 @strong_color/overlay_strong，
  accent 填充，12px 白钮 1px rgba(0,0,0,.1) 描边（Colors.knobBorder/
  knobFill 常量直译）；进度槽同步换 @strong_color，填充等高满槽。
- **字段**：entry/spinbutton/combobox-entry/dropdown 30px 高、
  @field_color 面、r5、idle 无边框（border-color transparent，
  保留 1px 宽防布局跳动）、focus 1px accent（GTK4 `entry:focus-within`）；
  placeholder = alpha(@text_color,0.6)。
- **GTK4 DropDown**：arrow 恢复 `pan-down-symbolic` 16px（一度置空，
  与 shell 下拉框右侧 ▾ 对齐后恢复）；GTK3 combobox 小三角保留。
- **SpinButton**：整控 30px 字段面+r5 描边，内部 text/±钮透明无分隔，
  钮 hover 仅 @checked_color 淡染。
- **行组**：`list.boxed-list`+`list.content` 透明底无边框，行
  @strong_color、min-height 36px、padding 0/10/0/20、行间 1px 透明缝、
  首尾行 r5、`activatable:hover` @checked_color；QGroupBox
  （Kvantum `[GroupBox]`）改 overlay_strong r5 面板（新增 gbox-*
  几何元）。
- **建议按钮**：`button.suggested-action` 面 @strong_color +
  文字 @accent_standalone_color，:active/:checked 才 accent 实底；
  flat/sidebar 变体不动。
- **Kvantum 按钮四角**：删 normal/focused/pressed/toggled 各态
  corner 元素内嵌 `color:#000` 径向渐变叠层，留净 r4 角。
- **模板与静态产物**：svg.tpl/kvconfig.tpl 与
  `nosdshell/Assets/Templates/kvantum-*` 副本保持逐字节一致；
  静态 nosd.svg/kvconfig 用 Deepin light 重烘（release 构建的
  nosd-theme，1.x 旧线不识 overlay_* 键）。

### 审计/护栏

- `spec/tokens.toml` [radius.exempt] 登记 `switch`=11px
  （40×22 胶囊=高度一半）；其余槽/钮/进度节点用令牌内 5px
  （GTK 按短边钳制即半圆端）或 50%（仅 18×18 正圆钮）——
  `border-radius:50%` 对长条会收成椭圆尖角，进度填充采样曾
  因此落空，是本轮实测踩出的坑。
- GTK4 `trough>progress` 无固有高度，需显式 min-height 才会渲染，
  且须等于槽高（6px）——矮于槽则底缘行全落槽色，审计 strip 采样
  取到的是槽而非填充。

### 验证

- `theme-audit audit` 全矩阵（11 方案×双态）0 FAIL。
- `check-tokens.py` 全一致；`nosd-kvantum-theme make check` 通过。
- showcase 三组合（Deepin dark/light、Kanagawa dark）四列复核：
  开关 40×22 accent+白钮、行缝 1px、字段焦点框、DropDown ▾ 箭头。
- 附注：verify.sh 隔离会话里 NToggle on 钮一度渲染为 #000000——
  根因是 `Colors.qml` 的 `onAccent` 别名与 `accent` 属性构成
  `onX`/`X` 信号处理器命名碰撞，绑定从不安装（已最小复现）。
  fbd15a8d5 改名 `onPrimary` 修复，51041c339 加了 lint 护栏；
  旋钮白点与主题侧 accent_fg 语义一致。

## 控件几何令牌化 + gtk-dark 变体补齐（2026-11-16）

### 根因

第一轮对齐只覆盖每个变体目录的 `gtk.css`：4 个 `gtk-dark.css`
（prefer-dark 样式表，8 文件矩阵的另一半）仍是旧几何——字段 22px、
开关 36×20/14px 钮、滑块 15px，且没有叠加面 define。`tools/check-tokens.py`
当时也只检查圆角，抓不到这类几何/梯级漂移。

### 收敛方案

- `spec/tokens.toml` 新增 `[overlay]`（8 级梯 α）与 `[controls]`
  控件几何（field 30×170、row 36、switch 40×22/18、slider 2/12）；
  DESIGN.md 新增 §8 应用主题契约（shell 令牌 ↔ GTK/Kvantum 映射表）。
- `check-tokens.py` 第 8 项检查：`@define-color <level>_color alpha()`
  的 α ↔ `[overlay]`；完整样式表必须声明 idle/field/strong/checked
  四面；GTK `entry`/`combobox`/`spinbutton`/`dropdown`/`switch`/
  `scale` 的 `min-*` 几何 ↔ `[controls]`；kvconfig `slider_handle_*`/
  `scroll_width`/`check_size`；`Style.qml` `switchWidth`/`switchHeight`/
  `settingsFieldHeight`/`settingsFieldWidth`/`detailRowHeight`。
- 4 个 `gtk-dark.css` 逐块移植 gtk.css 的控件契约（保留各自
  调色 defines），补齐叠加面 define。
- Kvantum 通用 `focus-*` 元素由 2×2 角标+虚线改为实心 1px accent
  框（四边实线 + 四角方块），与 `lineedit-focused-*`/`combo-focused-*`
  同一形态；`[Focus]` frame 仍是 1px。

### 验证

- `check-tokens.py`：gtk.css 四文件 0 漂移；gtk-dark.css 补齐后 0。
- showcase 截图复核字段/开关/滑块/下拉四族。

## 菜单/弹层/提示框对齐（§3.3、§1.2、§1.6）

- GTK 菜单面：`menu`/`.menu` 底色 `view_bg/shade(base,0.8)` →
  `@popover_bg_color`（运行时 = `surface_container` ≈ `mSurfaceVariant`），
  圆角按 §1.5 分模式：浅色 8（`radiusWindow`）、深色 4（`radiusRow`）。
  `.csd menu` 补上契约发丝边 `alpha(@window_fg_color,0.10)`（≈
  `borderDark`=`mOutline`×0.10），深色文件再叠 §1.6 的白×0.10
  顶边内高光 `inset 0 1px alpha(@_static_white,0.10)`。
- 菜单/popover 分隔线：与底色同色的不可见分隔 → 发丝线
  `alpha(@window_fg_color,0.10)`；deepin-dark 原本就是「暗线+亮线」
  分隔槽一对刻线（§1.2 固定元素），保留。
- `popover.background`：圆角 4→6（`radiusPopup`），投影改契约值
  （浅 `0 2px 6 .08` / 深 `0 2px 8 .27`），边 `@borders` → 发丝线。
- `tooltip`：硬编码蓝灰 `rgba(75,81,98,0.95)` + 文字 `@borders`
  （深色下不可见）→ 契约黑×0.8 底 + 恒白文字（§3.2 提示框），
  圆角 4→6。
- 修复 `deepin/gtk-*.css` 使用未定义 `@hightlight_line`（suggested-action
  移植带入，只有深色文件定义过）→ 补 define `alpha(@_static_white,0.15)`。
- Kvantum：补 `menuitem-focused-*` 九切片（`use` 引用 primary 填充的
  `menuitem-toggled-*`）——此前 Qt 菜单无悬停底色；`[MenuItem]`
  `text.focus.color` → `on_primary`（悬停行文字落在 accent 上）；
  `tooltip.*` → shadow 底 + 恒白文字（原 `on_surface` 浅色方案下
  是深文字压黑底）。Kvantum menu frame 切片保留 surface 填充：
  边缘分离已由 shadow-hint 条提供，整圈改 outline 会得到 5px 粗边
  而非契约发丝线。
- 验证：GTK4 实弹菜单截图（Deepin light）——表面 #EBEBEB=方案
  `mSurfaceVariant`、accent 圆角悬停行、发丝分隔线可见；
  Qt offscreen QMenu.grab——表面同为 #EBEBEB、分隔线可见；
  GTK3 gtk-dark.css 实载解析零新错（仅既有 linear-gradient 弃用警告）。
