# W15/W16 迁移执行日志

阶段 1 到阶段 3 的决策与依据。只追加，不改旧条目；每条给出事实、决定、依据、验证方法与所属阶段。裁决日期 2026-12-04（原文 `docs/design/RUNTIME-PATHS.md`，主分支）。

机器可读的同批事实在 `docs/migration/map.json` 的 `path_forms` 与 `local_file_sites`。

## E1 information.scm 的守卫 load（阶段 3，删）

事实：`source/information.scm` 第 14 到 15 行

```scheme
(unless (defined? 'machine-ref)
  (load (string-append (dirname (current-filename)) "/machines.scm")))
```

是“单独 load 本文件时补上档案定义”的防御代码。入口 `tmp/config.scm` 第 1 行先 `(load "../source/machines.scm")`，所以这个分支在正常路径上永不触发。路径由 `(dirname (current-filename))` 加 `/machines.scm` 组成，机器档案搬到 `modules/machines/` 后指向旧位置。

决定：阶段 3 删除整个 `unless` 分支，不在阶段 1 改路径。

依据：

- 分支在正常路径上不触发，改路径等于维护死代码。
- 阶段 2 之后仓库内路径一律经 `(%repo-root)` 绝对拼接，这个分支若留着就是唯一一处词法依赖。
- 该文件目前只被正则解析，不被执行：`tools/rescue-chroot.sh`、`tools/linux-setup/scripts/subvol-setup.sh`、`tools/provision-check.sh`、`tools/emergency-blue.sh` 都按 `source/information.scm` 的字面路径读文本，不 load 它。
- 被放弃的替代方案：把路径改成 `(string-append (dirname (current-filename)) "/../modules/machines.scm")`。它能工作，但保留一个正常路径上永不执行的分支，且与阶段 2 的绝对路径风格冲突。

验证：阶段 3 之后跑

```sh
guile --no-auto-compile -c '(load "modules/repo.scm") (load "modules/machines.scm") (load "source/information.scm") (display (machine-ref (quote host-name)))'
```

输出 `"BrokenShine-Laptop"`；`guix system build --derivations` 与阶段 2 哈希相同。

## E2 channel.lock 的读取（阶段 1 保持原样，阶段 2 改 primitive-load）

事实：`source/information.scm` 第 23 行 `(define guix-channels (include "./channel.lock"))`。`include` 在宏展开期对参数做 `string-prefix?`，参数必须是字面字符串。Guile 3.0.9 实测：

```
$ guile --no-auto-compile -c '(define p "/tmp/gxt/ch.scm") (include (string-append p ""))'
ERROR: In procedure string-prefix?:
In procedure string-prefix?: Wrong type argument in position 2 (expecting string): (string-append p "")
```

同一进程里 `(primitive-load "/tmp/gxt/ch2.scm")` 在当前模块求值并返回最后一个表达式的值，实测返回 `(ch z)`，说明 `(list …)` 形态的 channel.lock 语义不变。

决定：

- 阶段 1 保持 `(include "./channel.lock")` 原样，并保持 `information.scm` 与 `channel.lock` 同在 `source/`，不拆开、不单独搬走任何一个。
- 阶段 2 改成 `(define guix-channels (primitive-load (string-append (%repo-root) "/source/channel.lock")))`。
- 裁决文本原写 `(include (string-append …))`，实测不可执行。`docs/design/RUNTIME-PATHS.md` 第 3 节已改为 `primitive-load`（main 4f1abdd），并注明 W16 实测结论；协调者确认 channel.lock 是纯数据，两种写法语义等价。
- 该文件第 1 节的示例代码块仍写着 `(include (string-append (%repo-root) "/source/channel.lock"))`，第 4 节仍用 `include` 论证 derivation 不变。两处措辞待其所有者顺手改；结论不变，只是理由从“include 是词法包含、与路径无关”改为“求值结果相同”。

依据：`include` 是读时词法包含；`primitive-load` 是运行期在当前模块求值并返回末值。channel.lock 只有一个 `(list (channel …) …)` 表达式，属于纯数据，两者的结果值相同，绑定名不变（`guix-channels` 的消费者是 `modify-services` 里的 `(channels guix-channels)` 与 `(guix-for-channels guix-channels)`）。derivation 不变的理由是“求值结果相同”：进 store 的是频道记录的 commit 与 introduction，不是读取方式。`primitive-load` 不写 auto-compile 缓存，适合这种纯数据文件。

验证：阶段 2 之后

```sh
guix system build --derivations tmp/config.scm   # 与阶段 1 哈希相同
guile -c '(use-modules (guix channels)) (load "source/information.scm") (display (length guix-channels))'
```

## E3 16 处 local-file（阶段 1 不改，阶段 2 绝对拼接）

事实：`tmp/config.scm` 有 16 个 `(local-file …)` 调用点（`grep -c local-file` 得 17，第 17 次是 1548 行注释）。按今天的解析结果分类：11 处指向 `tmp/` 的 tangle 产物，3 处静态指向 `source/` 或 `dotfiles/`，2 处是动态拼接（1551 的 `tuned-dir`、1632 的 secrets 密文）。逐条在 `map.json` 的 `local_file_sites`。

决定：

- 阶段 1 一字不改。`local-file` 的基准是“读入该形式的源文件”，阶段 1 的验收在 `tmp/` 语境下做（入口与产物都在 `tmp/`）。
- 阶段 2 全部改为 `(local-file (string-append (%repo-root) "/<仓库相对路径>"))`；两处动态拼接同时去掉 `assume-source-relative-file-name`，`tuned-dir` 的档案值改为仓库相对 `source/files/tuned`。

依据：`local-file` 支持非字面参数（今天 1551、1632 已经在用），store 名只取 basename 加内容哈希，路径目录不进哈希，所以改绝对路径不改 derivation，只改“解析到哪个文件”。把 `tuned-dir` 留在档案里当相对字符串会在阶段 2 之后再次制造词法依赖，所以档案值改成仓库相对，由消费点拼接。

验证：`map.json` 的 `local_file_sites[].planned` 是逐条目标形式；阶段 2 每条 `repo_rel` 的 `sha256sum` 与迁移前相同；`guix system build --derivations` 哈希不变。

迁移前基线（14 个静态站点，2026-12-05 实测；阶段 2 搬产物前先对一遍）：

| 源行 | 文件（仓库相对） | sha256 |
| --- | --- | --- |
| 697 | `tmp/clipsync.scm` | `1296cae68377de009afce5df6d6fc76174191ee1bb806db772472cfd500cca65` |
| 708 | `dotfiles/immutable/utilities/.local/bin/winapps-watchdog` | `3db58d2d858465fc2103fb4ad99ce3849b2283a84a0ec03ffff5345e2a723f02` |
| 721 | `source/files/flatpak/apps.list` | `a10404e2a78a31bff4db33668739c5f82412d4f1b12ade2f0d0b366a763f2a2a` |
| 780 | `dotfiles/mutable/tools/adhoc-services/.local/bin/adhoc-services` | `dec6cc7d80e599dc98a826bacc4ca7adc73d7c93d7eb5275ee50a6cae866f51e` |
| 858 | `tmp/logind-lock-bridge.scm` | `7ecb68b0b51f6459ed2cbe3367bf395beaaba625dfb88c23764badefd523fc72` |
| 1444 | `tmp/smartd.conf` | `e98020cf025fe54bbb92ccb99207f5070b7eb199cf03b170aad123fa5a3e00d6` |
| 1667 | `tmp/nm-dispatcher-trusted-connection` | `aec06b6cf2f8be520003bf321feea3f226d63a0e46bc1c5a85fc85ce57207507` |
| 1677 | `tmp/nftables-reconcile` | `33aa625c4f154ea6f3bdbfdf6c2df3bf0138db6c67cd110c3a35a52782aa52a8` |
| 1684 | `tmp/mihomo-run` | `ec608c4f7c7a2a7a8062779b82576d2d0d6bd95ad483021ae2aa3a322bc45917` |
| 1707 | `tmp/nftables.conf` | `40d78dc8c7935e47b5e1a919fa390d9328d932780fb23139c60d09138cb131ef` |
| 1811 | `tmp/v4l2loopback.conf` | `813ff5016769a468098461050427a34e29ad0339d8803da01784562baff0c3ef` |
| 2012 | `tmp/kanata-laptop.kbd` | `d89ffa42579bf0cb52c8e25bbd956f0ad7a5147acb11028da79fc2a1b6a155b6` |
| 2146 | `tmp/50-hibernate.rules` | `acffb011fb12e9215b919814d65dd483cfb74da0e72576c9ef58d81a964760d2` |
| 2166 | `tmp/mount_options.conf` | `77b7e0eb90be4a3aa27cd9d261a66cd4c95f562e16135a55437967c990ebd112` |


## E4 `(%repo-root)` 的落点（阶段 2）

决定：独立 `modules/repo.scm`，入口第 0 步 load，先于 `modules/machines.scm`。

```scheme
(define (%repo-root)
  (or (getenv "GUIX_CONFIG_ROOT")
      (dirname (dirname (current-filename)))))
```

依据：

- 机器档案是数据（SPEC §5.1 的键值表），路径解析是运行基础设施，混在 `modules/machines.scm` 会让机器板块的键值表编辑碰到过程定义。
- `machines.scm` 必须在任何 `use-modules` 之前被 load，`repo.scm` 同样是纯 Guile，两者都满足这条约束。
- 实测 `(current-filename)` 在过程体内返回定义该过程的文件（Guile 3.0.9：`a.scm` 定义、`b.scm` 调用的过程返回 `a.scm`），所以未内联时每个模块调用都能拿到 `modules/repo.scm` 的目录。
- 内联后回退值退一级，靠 `GUIX_CONFIG_ROOT`；两者都缺时 `(dirname #f)` 报错，fail-closed。

验证：见 plan.md §7.5。

## E5 `GUIX_CONFIG_ROOT` 的注入（配置仓库外）

事实与决定：注入点在部署管线（`internal/deploy` 的 Runner 在跑 guix 前设置 `GUIX_CONFIG_ROOT=plan.Dir`），不在配置仓库内。本仓库只负责读取。

行为矩阵：

| 场景 | 环境变量 | 结果 |
| --- | --- | --- |
| 未内联入口 + 未设变量 | 无 | 回退到 `modules/repo.scm` 的目录，正确 |
| 内联产物 + 已设变量 | 有 | 正确 |
| 内联产物 + 未设变量 | 无 | 回退值退一级，路径解析错误，`local-file` 报文件不存在（fail-closed） |

验证：阶段 2 用 `GUIX_CONFIG_ROOT=$PWD` 与不设变量各跑一次两条 build。

## E6 11 个 tangle 产物进 git（阶段 2）

事实：`tmp/` 下 11 个文件来自 `source/config.org` 的 `:tangle` 块，全部被 `.gitignore` 第 18 行忽略：

| 文件 | config.org 行 |
| --- | --- |
| `v4l2loopback.conf` | 652 |
| `mihomo-run` | 1135 |
| `nm-dispatcher-trusted-connection` | 1239 |
| `nftables-reconcile` | 1346 |
| `nftables.conf` | 1424 |
| `smartd.conf` | 1713 |
| `mount_options.conf` | 1978 |
| `50-hibernate.rules` | 2155 |
| `kanata-laptop.kbd` | 2581 |
| `clipsync.scm` | 2801 |
| `logind-lock-bridge.scm` | 3213 |

决定：阶段 2 把这 11 个文件按字节相同的拷贝放进 `modules/<area>/assets/`，`local-file` 前缀从 `/tmp/…` 换成新位置；阶段 1 不动。

依据：org tangle 退休后这些文件没有生成者，必须进 git；`local-file` 的 store 名与内容哈希不涉及目录，搬动不改 derivation。

验证：搬动前后每个文件 `sha256sum` 相同；`guix system build --derivations` 哈希不变。

## 待办

- [ ] 阶段 1：纯搬运，路径字符串不动（W16）。
- [ ] 阶段 2：`modules/repo.scm`、16 处 `local-file`、`primitive-load` 读 channel.lock、11 个产物进 git。
- [ ] 阶段 3：删 E1 的守卫分支。
- [ ] 部署管线注入 `GUIX_CONFIG_ROOT`（app 层）。
- [x] `docs/design/RUNTIME-PATHS.md` 第 3 节的 `include` 改写按 E2 修正（main 4f1abdd）。残留两处措辞：第 1 节示例块与第 4 节的 include 论证，待其所有者顺手改。
- [x] plan.md §5 风险清单同步裁决（R1、R2 与 §7 已改）。
