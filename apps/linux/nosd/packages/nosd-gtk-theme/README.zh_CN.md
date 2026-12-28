<div align="center">

![header](../../../../../docs/nosd/gtk-theme/img/header.png)

# nosd-gtk-theme
### 基于统一令牌构建的 DDE 15 视觉 GTK 2/3/4（含 libadwaita）主题，与 nosDshell 完全同源

[English](README.md) · [更新日志](CHANGELOG.md) · [设计规范](../../../../../docs/nosd/shell/DESIGN.md)


[![License](https://img.shields.io/badge/license-GPL--3.0-red?style=for-the-badge)](LICENSE)

[![GTK](https://img.shields.io/badge/GTK-2%20%7C%203%20%7C%204-blue?style=for-the-badge)](https://www.gtk.org)

[![Kvantum](https://img.shields.io/badge/Qt-Kvantum-purple?style=for-the-badge)](https://github.com/tsujan/Kvantum)

</div>

---

## 简介

 *nosd-gtk-theme* 是 [nosDshell](../../README.md) 生态的外观包，提供统一设计的 `nosd`（浅色）与 `nosd-dark`（深色）两套 GTK 2/3/4 主题，全面兼容 GTK3 与 GTK4 / libadwaita 应用。Qt 端由兄弟组件 [`nosd-kvantum-theme`](../nosd-kvantum-theme) 提供。

GTK 3 与 GTK 4 样式表由仓根 [`spec/tokens.toml`](../../spec/tokens.toml) 与 [`tools/theme-src/gtk/`](../../tools/theme-src/gtk) 经 [`tools/gen-themes.py`](../../tools/gen-themes.py) 单源生成：全部色彩通过 `@define-color` 与 GTK4 `:root` CSS 自定义属性注入；4 px 格式塔间距阶梯、圆角、`32 px` 胶囊按钮/输入字段、`40×20` 开关、`2 px` 滑槽与进度条、叠加面透明度均与 nosDshell 本体及 Kvantum 主题严格对齐。

包本身不含取色逻辑。明暗切换与壁纸取色由 nosDshell 完成：它把当前调色板渲染进覆盖层与模板产物，主题负责把颜色用在正确的位置。

---

## 包含内容

| 路径            | 内容                                                                      | 消费方                             |
| ---             | ---                                                                       | ---                                |
| `nosd/`         | GTK 2/3/4 浅色主题，附 Cinnamon、GNOME Shell、Metacity、Unity、Xfwm4 皮肤 | GTK 应用、Cinnamon、GNOME Shell    |
| `nosd-dark/`    | 同上，深色变体                                                            | 同上                               |

---

## 安装
### 发行版软件包

Debian/Ubuntu：

```bash
sudo apt install ./nosd-gtk-theme_0.2.0-2_all.deb
```

Fedora/RHEL：

```bash
sudo rpm -i nosd-gtk-theme-0.2.0-1.noarch.rpm
```

Arch：

```bash
makepkg -si   # 在 arch/ 目录中执行
```

三个包以各自包名提供 `nosd-app-themes`。落位：`/usr/share/themes/{nosd,nosd-dark}`。

### 从源码安装

```bash
git clone https://github.com/ShineBreaker/monorepo
cd monorepo/apps/linux/nosd/packages/nosd-gtk-theme
sudo make install        # 装到 /usr
```

装到用户目录（无需 root）：

```bash
make install-user        # 装到 ~/.local
```

 *`install-user` 不是 `install` 的省事替代，而是 Cinnamon 与 GNOME Shell 取色生效的唯一途径。* 覆盖文件必须写在用户主题目录内，生成器才有权限；系统级安装时这两个桌面环境退化为静态 accent，其余 GTK 应用不受影响。

### 启用

GTK 应用读取 `gtk-theme-name`。在 `~/.config/gtk-3.0/settings.ini` 与 `~/.config/gtk-4.0/settings.ini` 中写入：

```ini
[Settings]
gtk-theme-name=nosd
```

深色把值改成 `nosd-dark`，或保留 `gtk-application-prefer-dark-theme=1` 让应用自行选择变体。

Qt 应用用兄弟组件 [`nosd-kvantum-theme`](../nosd-kvantum-theme)：安装后在 `~/.config/qt5ct/qt5ct.conf` 与 `~/.config/qt6ct/qt6ct.conf` 设 `style=kvantum`，并在 `~/.config/Kvantum/kvantum.kvconfig` 写 `theme=nosd`（深色可写 `theme=nosdDark`）。

```ini
[General]
theme=nosdDark
```

Qt 5 需要发行版额外提供 Kvantum 的 Qt5 插件（见兄弟组件说明）。

### 依赖

| 组件                 | 必需性 | 说明                    |
| ---                  | ---    | ---                     |
| GTK 3 / GTK 4        | 必需   | 主题主体                |
| `gtk-engine-murrine` | 可选   | GTK 2 主题的绘制引擎    |
| `kvantum`            | 可选   | 启用 Kvantum 主题时必需 |

---

## 取色跟随

主题的配色分两条路径注入，都不需要改本仓库的文件。

 *GTK 覆盖层。* nosDshell 使用 [`gtk3.css`](../nosdshell/Assets/Templates/gtk3.css) 与 [`gtk4.css`](../nosdshell/Assets/Templates/gtk4.css) 模板渲染 `~/.config/gtk-3.0/nosd.css` 与 `~/.config/gtk-4.0/nosd.css`，以 `@define-color` 和 GTK4/libadwaita `:root` `--*-color` 自定义属性重定义语义色与自定义强调色（`--accent-override`）。GTK 的层叠规则使后定义覆盖主题默认色值，因此浅/深两套主题与 libadwaita 应用会整套跟随。

主题侧承诺的契约是：所有颜色都通过 `@define-color` / `:root` 变量引用，字面值只出现在文件头的默认值块中。

 *Kvantum 模板。* 见兄弟组件 [`nosd-kvantum-theme`](../nosd-kvantum-theme)：nosDshell 把当前调色板填入 `kvantum-nosd.{svg,kvconfig}` 与 `kvantum-nosd-dark.{svg,kvconfig}`，输出 `nosd` 与 `nosdDark` 到 `~/.config/Kvantum/nosd/`。

 *Cinnamon 与 GNOME Shell。* 这两个桌面环境的 CSS 引擎（St）不认识 `@define-color`，用变量会让整条声明被丢弃。因此它们的皮肤文件末尾以 `@import url("nosd-accent.css");` 引入一个覆盖文件，由 nosDshell 写入当前 accent；没有 nosDshell 时该文件只有注释，主题保持静态配色。

---

## 形状令牌与校验

间距、圆角、描边、叠加梯与控件几何的权威来源是 nosDshell 的 [`docs/nosd/shell/DESIGN.md`](../../../../../docs/nosd/shell/DESIGN.md) §1 与 §8。仓根 [`spec/tokens.toml`](../../spec/tokens.toml) 是机器可读声明，[`tools/gen-themes.py`](../../tools/gen-themes.py) 单源生成 GTK3/GTK4 与 Kvantum 产物，[`tools/check-tokens.py`](../../tools/check-tokens.py) 检查全部实现间的漂移：

```bash
make check
# 等价于 python3 ../../tools/check-tokens.py ../..
```

检查项：

- GTK3 与 GTK4 CSS 中的 `border-radius` 是否落在标准令牌集合 `{0, 2, 4, 6, 8, 12}`（含 `16 px` 胶囊按钮与 `10 px` 开关精确豁免），并校验控件高度与间距；
- GTK CSS 是否存在 `@define-color` 之外的硬编码颜色，`gtk-4.0/*.css` 是否混入已废弃的 GTK3 属性；
- Kvantum 的 4 套 `kvconfig`/`svg` 是否完备声明 `[GeneralColors]` 全 28 角色、对齐 `[%General]` 几何且 XML 良构；
- Cinnamon / GNOME Shell 皮肤是否零 `@` 颜色引用，以及派生产物是否通过 `tools/gen-themes.py --check`。

当前基线为零告警。修改令牌的顺序是：先改 `docs/nosd/shell/DESIGN.md`，再改 `spec/tokens.toml`，运行 `python3 tools/gen-themes.py`（并同步 shell 侧 `Style.qml`/`Colors.qml`），再跑 `make check` 验证。

---

## 已知限制

-  *GTK 2 是静态配色。* `gtkrc` 语法没有颜色变量，深色与取色都不生效。GTK 2 主题仅作兼容保留。
-  *Qt 5 取决于发行版打包。* 若发行版未提供 Kvantum 的 Qt5 插件，Qt5 应用无法使用本主题。
-  *Cinnamon / GNOME Shell 的系统级安装是静态的。* 需要取色请用 `make install-user`。
-  *CSD 窗口圆角依赖合成器。* 无合成器环境下 GTK 会退化为方角实色框，这是 GTK 侧行为，与主题无关。

---

## 开发

```bash
make install-user        # 装到 ~/.local，便于反复试
make check               # 令牌一致性检查
./build-deb -d           # 构建 deb（-c 清理）
```

仓库内的 `screenshots/` 保存验收截图，`docs/nosd/gtk-theme/` 保存设计决策与施工图：

| 文档                                                                         | 内容                                  |
| ---                                                                          | ---                                   |
| [`docs/nosd/gtk-theme/kvantum-convergence-map.md`](../../../../../docs/nosd/gtk-theme/kvantum-convergence-map.md)         | Kvantum 到 nosd GTK 的逐项收敛映射  |
| [`docs/nosd/gtk-theme/shell-accent-scheme.md`](../../../../../docs/nosd/gtk-theme/shell-accent-scheme.md)                 | Cinnamon / GNOME Shell 取色方案与实测 |
| [`docs/nosd/gtk-theme/shell-accent-decision.md`](../../../../../docs/nosd/gtk-theme/shell-accent-decision.md)             | 上述方案的取舍记录                    |
| [`docs/nosd/gtk-theme/radius-notes.md`](../../../../../docs/nosd/gtk-theme/radius-notes.md)                               | 圆角令牌的上游考据                    |
| [`docs/nosd/gtk-theme/packaging-release-checklist.md`](../../../../../docs/nosd/gtk-theme/packaging-release-checklist.md) | 打包与发版核对清单                    |

---

## 许可证

本项目以 [GPL-3.0-or-later](LICENSE) 分发。

## 致谢

-  *[GXDE-OS](https://github.com/GXDE-OS)* ：历史基座素材（GTK 2 / 窗口管理器皮肤）与 DDE 15 数值考据来源。
-  *[deepin / DDE 15](https://www.deepin.org)* ：这套视觉语言的原作者。
-  *[Kvantum](https://github.com/tsujan/Kvantum)* ：Qt 控件主题引擎（见兄弟组件 `nosd-kvantum-theme`）。
