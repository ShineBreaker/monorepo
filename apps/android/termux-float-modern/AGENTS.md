# termux-float-modern

Termux:Float 的现代化分支：Android 浮动终端窗口插件（`com.termux.window`），与 Termux 主应用以 sharedUserId 共用签名。

界面与交互设计遵循仓库 [全局设计准则](../../../docs/DESIGN.md)；与全局准则冲突时以全局准则为准。

## 协作约定

- 面向用户的说明见 `README.md` / `README.zh-CN.md`；发版流程见 [`docs/termux-float-modern/RELEASING.md`](../../../docs/termux-float-modern/RELEASING.md)。
- 构建入口统一走 `justfile`（`build` / `test` / `ci`）；`run` 需要已连接设备。共享 Gradle 根在 `apps/android/`（wrapper、版本目录、`gradle.properties` 共用），项目目录内等价写法是 `../gradlew -p .. :termux-float-modern:app:<task>`。
- 与上游 Termux:Float 的差异保持最小：上游兼容的改动与 fork 专属功能分开，避免无关重排。
- 签名：默认用仓库内的 debug testkey；`local.properties` 里的 `emacs.keystore.path` 存在时改用 Emacs 构建密钥（与重签的 Termux 主应用共用）。
- 翻译检查：`python3 scripts/check-translations.py`。
- 不提交构建产物（`build/`、`dist/`）与本地 `local.properties`。
