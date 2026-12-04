# G6 路径参数化 — 配置仓库（migration/pure-scheme）

## 背景与边界

实证（G4c 差分构建）：git archive 副本与原地构建的 drv 不同，证明仓库绝对路径泄漏进了生成物。G6 目标：配置里所有路径要么词法相对（`dirname (current-filename)` 家族）、要么机器档案数据、要么 XDG/运行时相对，**消除对仓库物理位置与 /data 布局的硬编码依赖**。

**明确不做**：`/home/brokenshine/.local/state/shepherd/*.log` 的用户名硬编码不在本阶段（裁决 3：机器档案共享同一用户，用户名不属于机器维度差异；多用户泛化是未来产品化的事）。age 私钥路径 `/home/brokenshine/.local/share/keys/` 同理——但若它们其实该进机器档案（密钥位置是机器事实），在报告里提出不要动手。

## 盘点基线（开工时复核）

- `%repo-in-data`（information.scm，G5 后可能已变）：仓库物理路径的直接硬编码，消费点 grep 出来后逐一裁决：能词法相对的改词法相对，不能的进机器档案 `repo-path` 键。
- `/data/` 布局引用（file-systems.scm、hardware.scm、fs-services.scm）：`/data` 是本机挂载布局，属机器事实 → 机器档案 `data-dirs` 已有雏形，消费点改 machine-required。
- files/scripts/ 外置脚本内部若有绝对路径：脚本运行时拿 argv/env 注入，不在脚本里写死。

## 验证

第一层硬判断：词法相对化不换值（同一台机器上展开结果相同），drv 应逐字一致。若某处搬家导致展开值变化（如相对路径解析差异），按第二层口径验证生成物内容，并在报告里说明。**这是本任务最大的陷阱**：`(dirname (current-filename))` 的解析依赖 load 链顺序与文件位置，展开值可能与原硬编码不同——每一处都要用展开后对比验证。

## 交付

commit + 每处路径的裁决表（原值/新形式/展开后是否同值）+ derivation 证据 + 不能参数化的剩余清单（附理由）。
