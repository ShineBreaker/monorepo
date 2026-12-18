# 社区模板（vendored）

本目录是上游 [noctalia-dev/community-templates](https://github.com/noctalia-dev/community-templates)
的 vendored 快照，外加 noctalia v5 内置模板里 v4 fork 没有的两个应用
`luciole`、`umbriel`（其余 v5 内置应用我们已有 v4 继承版本，不重复引入）。
`_provenance.json` 记录两条来源各自同步时的上游 commit。

## 布局

- `<app>/`：一个应用的全部模板文件（模板体、hook 脚本、上游 README），
  截图与 VCS 文件不复制；README 的相对截图链接改写为指向 provenance 中
  固定上游提交的 raw URL，避免复制大图。
- `catalog-community.json`：**生成文件，不要手改**。shell 运行时
  （`Services/Theming/TemplateRegistry.qml`）读它拿到应用清单。
- `_overrides.toml`：本地的排除与探测规则，见下。
- `_provenance.json`：生成文件，记录上游 commit。

## 更新

1. 把上游克隆 checkout 到要钉的 commit：
   `community-templates` 和 `noctalia-shell`（v5）各一份。
2. 跑 `python3 Scripts/dev/sync-community-templates.py --community-src <克隆路径> --v5-src <克隆路径>`。
3. 校验：`python3 Scripts/dev/sync-community-templates.py --check`（lint.sh 已挂这条），
   然后把整个目录连同 catalog、provenance 一起提交。

## `_overrides.toml` 三段语义

- `[overlap]`：与精选内置模板覆盖同一应用的社区模板——内置版本已做
  nosd/DDE 适配，优先于社区版，社区版不进 catalog、不复制文件。
- `[skip]`：渲染器/机制不支持的应用（动态输出路径、`post_action`、
  `gtk_extension` 等），不进 catalog、不复制文件；排除理由写在值里，
  供以后适配时查阅。
- `[apps.<id>]`：每个应用的元数据与安装探测规则——`name`/`category`
  进 catalog，`bins`（PATH 里的可执行文件）与 `paths`（home 相对路径）
  供设置页的「已安装/未安装」分区探测。

## 输出路径保留 `noctalia` 命名是有意决策

模板的输出文件名是应用配置里的主题选择行与 hook 脚本之间的一根线：
例如 bat 写到 `bat/themes/noctalia.tmTheme`，它的 `apply.sh` 再把
`--theme=noctalia` 写进 bat 的 config 并重建缓存。选择行、include 行和
undo 脚本都按上游的文件名写死了，改名等于把线剪断。这些文件只与目标
应用对话、用户不直接看到，所以保留 `noctalia` 命名，不做 nosd 重命名。

## 当前 skip 的应用及理由

- `chromium-based`：动态输出路径（由 hook 脚本决定），渲染器不支持，待单独适配
- `claude-code`：动态输出路径（`CLAUDE_CONFIG_DIR` 环境变量），渲染器不支持
- `hermes`：动态输出路径（`HERMES_HOME` 环境变量），渲染器不支持
- `ibus`：模板体引用 `config.shell.*`（noctalia shell 自身配置），v4 渲染器没有该变量
- `obsidian`：动态输出路径（vault 发现逻辑在 hook 脚本里），渲染器不支持
- `pywalfox`：`post_action` 未实现；pywalfox 已由内置模板覆盖
- `spicetify-noctalia`：动态输出路径，渲染器不支持；spicetify 本体已由内置模板覆盖
- `thunar`：`gtk_extension` 合并机制未实现
