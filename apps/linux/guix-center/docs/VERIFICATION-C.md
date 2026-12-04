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

## C1.5 真机配置构建比对（2026-12-04，关键结论）

对象：真机 `tmp/config.scm`（2172 行）+ `source/channel.lock`。

### 结果

| 路径 | 结果 |
|---|---|
| `time-machine -C channel.lock -- system build --dry-run` | **成功**，产出 `/gnu/store/gz9xisfh8binaqp1ggwqf0m8cb4niy7z-system.drv` |
| 同一 guix 不带 lock 直接 build | **失败**：`font-maple-font-nf-cn: 未知软件包` |

### 根因

`guix describe` 显示当前 `~/.config/guix/current` **只注册了 guix 主频道**（commit `5cea8de`），bluebox/jeans/nonguix/rosenthal/nosd 等频道虽然模块文件物理存在于 load path，但版本与 lock 不一致，导致 `jeans` 频道里的 `font-maple-font-nf-cn` 依赖解析失败。**结论：`time-machine -C channel.lock` 不是可选优化而是唯一正确的部署路径**——这与 blue rebuild 的实际行为一致，SPEC §7.3 的频道锁设计是硬约束。管线的 `Plan.Lock` 为空时应该拒绝执行 system 步骤而不是裸跑（待落地为 fail-closed）。

### 首次 time-machine 成本

首次跑锁定频道的 time-machine 需要：拉取/更新全部频道 checkout + 编译频道模块（CPU 密集）+ substitute 查询。实测总计约 25 分钟（7 个频道）。之后有缓存，增量很快。**UI 必须在首次部署时给出明确的进度预期**，否则用户会以为卡死。

### 配置漂移检测（deployment drift）

当前运行系统（gen 831）的 `configuration.scm` 与 `tmp/config.scm` 的 diff：

```
54a55:   + (jeans packages emacs-xyz)          ;; 新增 import 未部署
963a965:  + (neomacs neomacs-next)            ;; 包替换未部署
1222:    kernel-loadable-modules 形状变化      ;; sriov 条件化改造未部署
```

说明 config.org 在上次 reconfigure（12-02）之后有三处未部署修改。**这正是 guix-center「待应用」页要呈现的东西**——diff 机制已实现（GenerationDiff 对比 configuration.scm），此例可作为真实验证样本。

## 待验证

- C2 polkit/sudo 真实链路（需要真机点一次）
- C3 回滚/GC/删除世代实测
- C5 世代对比 UI
