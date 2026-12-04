# C 系列验证记录：部署安全链

## C1 build-verify-gate（已验证机制，2026-12-04）

管线顺序：`check → dry-run → build → home → system`，由 `internal/deploy/pipeline.go` 强制；build 不过则 system 不执行。timemachine 包装：`Plan.Lock` 非空时所有 guix 调用前缀 `guix time-machine -C <lock> --`（`plan.go`），锁定与 blue 一致。

实测（真机 channel.lock = master `ee51a3fd`）：

```sh
$GUIX time-machine -C channel.lock -- system build config.scm --dry-run
# → 列出待构建 derivation，成功
$GUIX time-machine -C channel.lock -- system build /tmp/gc-minimal/config.scm
# → 真实构建开始，substitute 拉 linux-libre 等，exit 0
```

观察：

1. `;;; incompatible bytecode version` 警告：time-machine 拉起的 guix 编译缓存与运行 guile 版本错位时出，无害但刷屏。真机 blue rebuild 应该也有同样现象（待确认）。
2. 构建大量依赖 substitute 可用性；全部本地构建时长达分钟级到小时级。管线的 Build 步骤在 UI 需要长时间运行与取消支持（已有）。

## 关键发现：模块文件的 use-modules 自包含问题

真机形状的模块拆分必须每个文件自带 `use-modules`：demo 仓库 `modules/services/guix/base.scm` 用 `openssh-service-type` 而没有 import，`(load)` 进 config.scm 后虽然顶层 `(use-modules (gnu))` 在 REPL 语义下能解析，但 `guix system build` 以独立编译单元处理时报「未绑定变量」。**这是迁移工程的核心约束**：每个拆分出的模块文件必须自包含 import，且 `(load)` 链的求值顺序要保证被引用者先定义。testdata/repo 需要修正以反映真实约束。

## 待验证

- C2 polkit/sudo 真实链路（需要真机点一次）
- C3 回滚/GC/删除世代实测
- C5 世代对比 UI
