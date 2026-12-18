# nosd-kvantum-theme

nosDshell 的 Kvantum Qt 控件主题（`nosd` 浅色 / `nosdDark` 深色）。控件几何、圆角、状态叠加梯与颜色令牌全部由仓根 [`spec/tokens.toml`](../../spec/tokens.toml) 经 [`tools/gen-themes.py`](../../tools/gen-themes.py) 结合 [`tools/theme-src/kvantum/base.svg`](../../tools/theme-src/kvantum/base.svg) 单源生成，在按钮高度（32 px 胶囊）、输入字段（32 px / `r=6` / `1px` 聚焦边框）、复选/单选（`16×16` 圆角方框与正圆）、滑块（`2 px` 槽 / `12 px` 白色旋钮）、进度条（`2 px`）、菜单（`r=8`）与滚动条（`8 px` 槽 / `4 px` 拇指）上与 nosDshell 及 `nosd-gtk-theme`（GTK3/GTK4）严格一致。

## 内容

| 路径 | 内容 |
| --- | --- |
| `nosd/nosd.kvconfig` `nosd/nosd.svg` | 浅色静态主题（由 `tokens.toml` `[color.light]` 生成） |
| `nosd/nosdDark.kvconfig` `nosd/nosdDark.svg` | 深色变体（置于浅色 `nosd/` 目录内，Kvantum 原生明暗契约） |
| `nosd/CREDITS` | 结构基元来源与致谢 |

## 安装与校验

```sh
make install          # 装到 $PREFIX/share/Kvantum/nosd（PREFIX 默认 /usr）
make check            # 运行 tools/check-tokens.py 全量一致性校验
```

Qt 应用侧：安装 `kvantum` 包，`~/.config/qt5ct/qt5ct.conf` 与 `~/.config/qt6ct/qt6ct.conf` 设 `style=kvantum`，
`~/.config/Kvantum/kvantum.kvconfig` 写 `theme=nosd`（深色可用 `theme=nosdDark`，或在同目录内由 Kvantum 按深色环境选择）。

## 与 nosDshell 的关系

nosDshell 运行时会把壁纸调色板与 `--accent-override` 代入同一生成器产出的模板：

- `packages/nosdshell/Assets/Templates/kvantum-nosd.{svg,kvconfig}` → `~/.config/Kvantum/nosd/nosd.{svg,kvconfig}`
- `packages/nosdshell/Assets/Templates/kvantum-nosd-dark.{svg,kvconfig}` → `~/.config/Kvantum/nosd/nosdDark.{svg,kvconfig}`

覆盖这里的静态素材，使 Qt 应用配色、`[GeneralColors]` 全 28 角色、禁用态透明度（38% / `61`）与壳端实时保持一致。

## 许可

`nosd/` 下的主题素材与结构基元遵循 GPL-3.0-only，见仓根 `LICENSES/GPL-3.0-only.txt` 与目录内 `CREDITS`。
