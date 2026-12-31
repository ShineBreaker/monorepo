# dsh-glance

**DeepSeek Harness 的原生 GTK4 + WebKit6 前端外壳**，从 `bot-glance` 拆分出的独立顶层项目。

- 原生窗口承载 DSH WebUI，支持 Wayland 毛玻璃与主题注入；
- 注册 `dsh://` 深链（`dsh://open`、`dsh://session/<id>`），由 `bot-glance` 等入口调用；
- 随包附带纯 JS 的 DSH 设置插件 `dsh-glance-plugin`（并入 DSH/DS Bot 外观设置的外观项、`config.toml` 读写、`launch-url` 同步）；
- 独立配置命名空间 `~/.config/dsh-glance/`。

## 文档

- [工程规格](../../../docs/dsh-glance/SPEC.md)
- [使用指南](../../../docs/dsh-glance/GUIDE.md)
- [开发与验证](../../../docs/dsh-glance/DEVELOPMENT.md)
- [发布流程](../../../docs/dsh-glance/RELEASE.md)

## 许可

MITNC-1.0（见 `LICENSE`）。
