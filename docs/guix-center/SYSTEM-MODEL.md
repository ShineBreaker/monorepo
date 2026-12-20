<!-- SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com> -->
<!-- SPDX-License-Identifier: LicenseRef-MITNC-1.0 -->

# 系统模型：自定义功能的四层结构

本文是对本机 Guix 小系统（配置仓库及其生态）的抽象，是 guix-center 设计功能页的前提。事实来源：配置仓库的 `config.scm`、`modules/`、`dotfiles/`、`blueprint.scm` 与 `source/`。

## 1. 一个自定义功能由四层咬合

以「可信 WiFi 管理」为例：

```mermaid
flowchart LR
    P[provision 声明层] -->|激活时装入| R[runtime 运行层]
    M[material 材料层] -->|运行期解密/渲染| R
    T[tooling 脚本层] -->|运行期操纵| R
    P -.嵌入.-> T
```

- **provision 层**（声明式）：system/home 配置里的服务与激活逻辑。可信 WiFi 的 provision 是 `nftables-service-type`（ruleset 来自仓库内的 `nftables.conf`）加一个 `simple-service` 激活动作：把 dispatcher 脚本复制进 `/etc/NetworkManager/dispatcher.d/`。
- **tooling 层**（脚本）：`nm-dispatcher-trusted-connection`（Guile 脚本，NetworkManager 以 root 调起）解密可信名单，按 SSID 命中与否把接口加进或移出 nftables 的 `trusted_ifaces` 集合；`hotspot`（另一个 Guile 脚本）操纵同一个 `/run/nftables-dynamic` 状态目录拉起 AP。这些脚本做声明式配置做不到的事：运行期状态突变、密钥注入、用户触发的动作。
- **material 层**（材料）：age 私钥（`~/.local/share/keys/age`，gitignore，经 secrets 包 stow 部署）、密文（`wifi-trust.age`、`mihomo-subscriptions.age`，随仓库分发）、配置模板（mihomo 的 `config.yaml` 以环境变量占位）。
- **runtime 层**（运行态）：`/run/nftables-dynamic/`、`/var/lib/mihomo/config.yaml`（`mihomo-run` 渲染后原子写入）。这层不进 git，重生即可。

模式的必然性：Guix 的声明式只表达「系统应该是什么样」，表达不了「连接这个 SSID 时变成什么样」与「把秘密在运行期注进去」。tooling 层是声明式的必要补丁，两者是咬合关系而不是冗余关系。

## 2. dotfiles 的双层与 stow 的本质

- `dotfiles/immutable/`：静态配置文件（fish、kdl、conf），极少变动。这是通用能力：任何用户的 dotfiles 管理都是同一套 stow 语义，guix-center 把它做成内置公用板块是正确抽象。
- `dotfiles/mutable/`：本质是脚本发行机制。`tools/*` 的包结构是 `.local/bin/<tool>` 加 `.local/share/<tool>/*`：一个可执行脚本加它的数据，stow 进 `$HOME` 后脚本经符号链接反查仓库根（`canonicalize-path`），读到仓库内的锁、密文与文档。mutable 的私有性不在文件内容，而在于它发行的是只对这台机器有意义的操作员工具；stow 只是运输工具，脚本调用才是本体。

## 3. 咬合点：provision 如何引用 tooling

系统配置引用脚本的三种方式，全部见于本机配置：

1. **tangle 产物经 `local-file` 入 store**：`(local-file "../dotfiles/mutable/tools/adhoc-services/.local/bin/adhoc-services")` 直接进 home-shepherd 服务的启动命令。脚本的 store 路径固定，stow 部署的那一份是同内容的另一份拷贝，给用户手调用。
2. **激活时拷贝到 /etc**：dispatcher 脚本经 activation `simple-service` 复制进 `dispatcher.d`，因为 NetworkManager 只认文件系统路径，不认 store 参数。
3. **运行期命令行调用**：`hotspot` 这类纯工具不经系统配置拉起，由人调用，自己 `setenv PATH` 补 `/run/current-system/profile/bin`。

关键事实：脚本与配置共享同一个仓库，所以脚本能用相对路径自反查到 `channel.lock`、密文与密钥。仓库是唯一的真相源，stow 与 store 只是两个分发通道。

## 4. adhoc-services：用户级扩展的桥

系统配置不知道有哪些 adhoc 服务，只装一个一次性触发器；触发器扫描 `~/.local/share/adhoc-services/*.scm` 交给 shepherd。这是「配置定义机制，数据定义实例」，与 guix-center 的板块扩展机制（说明书声明板块，配置仓库提供实例）同构。

## 5. blue 的命令面

blue 是配置仓库的 Guile 任务运行器，命令分组如下，末列是 guix-center 的对应关系：

| 类别 | 命令 | 对应 |
| --- | --- | --- |
| 部署 | `rebuild` `home` `init` `build-iso` `prebuild` | 命令行原生命令（`build-iso` 未接管）；安装向导（未做） |
| 编辑 | `block-show` `block-replace` | 纯 Scheme 布局下不再需要 |
| 频道 | `pull` `update` | 命令行原生命令；部署页的频道维护 |
| 子模块 | `sub-update` `sub-push` `push` | 插件动作（`guix-center submodules update`）；其余未接管 |
| 维护 | `gc` `format` `reuse` `structor` `resign` `clean-artifacts` | `gc` 是命令行原生命令；其余是仓库文本工具，走插件动作 |
| Stow | `stow` `stow-all` | `mutable-stow` 插件（`guix-center mutable-stow deploy`） |
| 验证 | `secret-scan` | 未接管 |

命令行的完整语义与退出码约定见 SPEC §11.6。

## 6. 对 guix-center 的设计推论

1. **说明书机制契合四层模型**：`collections` / `settings` 是 provision 层，`actions` 是 tooling 层的按钮化，`status` 是 runtime 层的探针，`scripts` 与 `secrets` 声明位分别对应工具脚本编辑跳转与密钥/密文在位状态探测（见 `internal/config/descriptors.go`）。
2. **功能（feature）比板块更贴用户心智**：「可信 WiFi」不是「一个服务」，而是 nftables 服务、dispatcher 脚本、密钥材料与运行态探针的联合体。说明书可按功能组织，把四层的零件收拢到一个页面（`sectionAssetsPanel`）。
3. **mutable 的正确抽象是工具发行而不是 dotfiles**：immutable 部分由 `home-dotfiles-service-type` 这类声明式服务管理，在服务页编辑；`tools/*` 需要「工具」视角，脚本、文档、它操纵的运行态与依赖的材料一起呈现。
4. **密钥材料仅在位探测**：`secrets` 声明位只检查磁盘文件是否存在并在功能板块汇报就绪状态，不读取私钥或密文内容；真实密文加解密与密钥轮转仍交由外部工具处理。

## 7. 已裁决的边界

1. **immutable 与 mutable 是两套范式而不是内容属性**：immutable 由系统自带的声明式服务管理（服务加配置体系，服务本身可替换）；mutable 是外部 stow 加自写脚本组成的脚本配置体系。
2. **工具脚本在 guix-center 里完整编辑**：外部脚本、`files/rules/*` 与 dotfiles 通过 `App.WriteRepoFile` 原子写盘，保留 `+x` 权限位并进入 `refs/guix-center/history` 快照链，由文件工作区承载。
3. **密文操作范围**：说明书目前只声明 `secrets` 做在位检查，不读写密钥内容，不执行加解密或密钥轮转。
4. **blue 的子模块命令群进频道页**（频道子模块的版本与更新推送）。
5. **新建仓库的默认位置是 `~/.local/share/guix-center/configs`**，用户可改；安装向导的深化设计另议。
