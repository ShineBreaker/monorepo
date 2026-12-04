# 小系统模型：自定义功能的解剖

本文是对 BrokenShine 的 Guix 小系统（Guix-configs 仓库及其生态）的逆向抽象，作为 guix-center M2 的设计前提。事实来源：`tmp/config.scm`（tangled 产物）、`dotfiles/` 现场、`blueprint.scm`、`source/config.org`。

## 1. 一个自定义功能 = 四层咬合

以「可信 WiFi 管理」为代表，任何自定义功能都拆解为四层：

```mermaid
flowchart LR
    P[provision 声明层] -->|激活时装入| R[runtime 运行层]
    M[material 材料层] -->|运行期解密/渲染| R
    T[tooling 脚本层] -->|运行期操纵| R
    P -.嵌入.-> T
```

- **provision 层**（声明式）：system/home config 里的服务与激活逻辑。可信 WiFi 的 provision 是 `nftables-service-type`（ruleset 来自 `tmp/nftables.conf`）+ 一个 `simple-service` 激活动作：把 dispatcher 脚本复制进 `/etc/NetworkManager/dispatcher.d/`。
- **tooling 层**（脚本）：`nm-dispatcher-trusted-connection`（Guile 脚本，NM 以 root 调起）：解密可信名单 → 按 SSID 命中与否把接口加进/移出 nftables `trusted_ifaces` 集合。`hotspot`（另一个 Guile 脚本）操纵同一个 `/run/nftables-dynamic` 状态目录拉起 AP。这些脚本做声明式配置做不到的事：运行期状态突变、密钥注入、用户触发的动作。
- **material 层**（材料）：age 私钥（`~/.local/share/keys/age`，gitignore，经 secrets 包 stow 部署）、密文（`wifi-trust.age`、`mihomo-subscriptions.age`，随仓库分发）、配置模板（mihomo 的 `config.yaml` 以环境变量占位）。
- **runtime 层**（运行态）：`/run/nftables-dynamic/`、`/var/lib/mihomo/config.yaml`（`mihomo-run` 渲染后原子写入）。这层不进 git，重生即可。

模式的必然性：Guix 的声明式只能表达「系统应该是什么样」，表达不了「连接这个 SSID 时变成什么样」与「把秘密在运行期注进去」。tooling 层是声明式的必要补丁，两者不是冗余关系而是咬合关系。

## 2. dotfiles 双层与 stow 的本质

- `dotfiles/immutable/`：静态配置文件（fish、kdl、conf），极少变动。**这层是通用能力**：任何用户的 dotfiles 管理都是同一套 stow 语义，guix-center 把它做成内置公用板块是正确抽象（M2 已完成）。
- `dotfiles/mutable/`：本质是**脚本发行机制**。`tools/*` 的包结构是 `.local/bin/<tool>` + `.local/share/<tool>/*`：一个可执行脚本加它的数据，stow 进 `$HOME` 后脚本经符号链接反查仓库根（`canonicalize-path`），从而读到仓库内的 lock、密文、文档。所以 mutable 的私有性不在文件内容，在于**它发行的是只对这台机器有意义的操作员工具**；stow 只是运输工具，脚本调用才是本体。

## 3. 咬合点：provision 如何引用 tooling

系统配置引用脚本的三种方式（全部见于真机 config）：

1. **tangle 产物经 `local-file` 入 store**：`(local-file "../dotfiles/mutable/tools/adhoc-services/.local/bin/adhoc-services")` 直接进 home-shepherd 服务的启动命令。脚本的 store 路径固定，stow 部署的那一份其实是同内容的另一份拷贝（给用户手调用）。
2. **激活时拷贝到 /etc**：dispatcher 脚本经 activation `simple-service` 复制进 `dispatcher.d`——因为 NM 只认文件系统路径，不认 store 自变量。
3. **运行期命令行调用**：hotspot 这类纯工具不经系统配置拉起，由人调用，自己 `setenv PATH` 补 `/run/current-system/profile/bin`。

关键洞察：**脚本与配置共享同一个仓库**，所以脚本能用相对路径自反查到 `channel.lock`、密文、键。仓库是唯一的真相源，stow 与 store 只是两个分发通道。

## 4. adhoc-services：用户级扩展的桥

`adhoc-services` 模式值得单独抽象：系统配置**不知道**有哪些服务，只装一个一次性触发器；触发器扫描 `~/.local/share/adhoc-services/*.scm`（数据目录）交给 shepherd。这是「配置定义机制，数据定义实例」——和 guix-center 的板块扩展机制（说明书声明板块，配置仓库提供实例）同构。

## 5. blue 的全貌

blue 是 Guile 任务运行器，六类命令：

| 类别 | 命令 | 接管去向 |
|---|---|---|
| deployment | rebuild/home/init/build-iso/prebuild | guix-center 部署管线 + 安装向导 |
| editing | block-show/block-replace | 随 org 退休消亡 |
| guix | pull/update | guix-center 频道页 |
| submodule | sub-update/sub-push/push | 待定（见开放问题） |
| maintenance | gc/format/reuse/structor/resign/clean-artifacts | gc 已接管；format/reuse/structor 是仓库文本工具，与 guix-center 无关，可独立 |
| stow | stow/stow-all | guix-center dotfiles 板块（已完成） |
| validation | secret-scan | 可留可独立 |

## 6. 对 guix-center 的设计推论

1. **说明书机制已天然吻合四层模型**：`collections`/`settings` 是 provision 层，`actions` 是 tooling 层的按钮化（hotspot start/stop 就该是动作按钮），`status` 是 runtime 层的探针（`nft list set` 正是 SPEC 示例）。缺的是**脚本本身的呈现**：说明书应能声明「本功能的脚本文件」，界面能查看、编辑、解释它。
2. **功能（feature）是比板块更贴用户心智的单位**：「可信 WiFi」不是「一个服务」，而是 nftables 服务 + dispatcher 脚本 + 密钥材料 + 运行态探针的联合体。板块说明书应按功能组织，把分散在四层的零件收拢到一个页面。
3. **mutable 的正确抽象不是 dotfiles 而是工具发行**：dotfiles 板块继续管 immutable 式静态文件；tools/* 需要「工具」视角——脚本、文档、它操纵的运行态、它依赖的材料。
4. **密钥材料要进模型**：age 密钥/密文是功能的合法部件，界面至少要知道「此功能依赖某密钥，密钥在不在位」。

## 裁决（2026-12-04）

1. **immutable/mutable 的边界是两套范式而不是内容属性**：immutable 由 `home-dotfiles-service-type` 这类系统自带的声明式服务管理（服务+配置体系，服务本身可替换）；mutable 是外部 stow + 自写脚本组成的脚本+配置体系。guix-center 的 dotfiles 板块因此分两个视角：immutable 部分展示「服务管理的文件」，mutable 部分展示「工具发行」。
2. 工具脚本在 guix-center 里**完整编辑**（与配置文本同等地位，文件页承载）。
3. 密钥材料**接管操作**：加解密、轮转、在位检查都进 guix-center。
4. blue 的 submodule 命令群进**频道页**（频道子模块的版本与更新推送）。
5. 全新安装的配置默认存放 `~/.local/share/guix-configs`，用户可改存放地点；安装向导的深化设计后续再议。

