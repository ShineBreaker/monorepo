# W16 真机配置迁移执行（derivation 哈希一致验收）

## 对象与铁律

操作对象：`/home/brokenshine/Projects/dotfiles/guix/Guix-configs`（**真实配置仓库，含私钥与密文，绝不外传、绝不推到任何远端**）。

铁律：

1. 全程在**新分支** `migration/pure-scheme` 上工作，main 一寸不动。
2. 每完成一个阶段跑验证回路：`guix time-machine -C /home/brokenshine/Projects/dotfiles/guix/Guix-configs/source/channel.lock -- system build <入口> -d`，输出必须是 `/gnu/store/gz9xisfh8binaqp1ggwqf0m8cb4niy7z-system.drv`（基线，已与未迁移 tmp/config.scm 锚定一致）。derivation 一致才算阶段完成；不一致就修到一致，不许绕过。
3. 命令直接用绝对路径 `/gnu/store/c6ha2q0cyd0jk4xqpkxqczbikhfs4prp-guix-command`（profile 里没注册的符号用它没问题）。首次 time-machine 编译已完成有缓存，增量只要一两分钟。
4. tmp/config.scm 是 org tangle 产物，**迁移后它不再是真相源**；你在 modules/ 与 config.scm 里写的才是。不要回改 config.org。
5. 出错先 `git stash` 或逐文件 `git checkout -- <file>` 恢复，禁止任何全量回滚命令。

分支：`ShineBreaker/w16-migration`（在 guix-center 仓放工具与记录；**配置仓库里另开 `migration/pure-scheme`**）。完成后两边都 git commit，报告附两边 `git log --oneline -1`。

## 方案依据

`docs/migration/plan.md`（W15 产物）是完整施工图：27 个目标文件、74 个新增 define 的源行区间、load 顺序（§2.4）、导入裁剪规程（§2.3）、风险清单（§5，R1-R12 逐条读）、home 提取（§3）、machines 迁移（§4）。**先通读 plan.md 全文与 docs/migration/map.json，再动手。**

工具：切块机械活建议写 Go 程序（`docs/migration/split/`，复用 analyze 的 sexp 解析基础设施），按 map.json 的行区间切出 define 文本原样搬运——**不重排、不重格式化、逐字节搬运**，这是 derivation 一致的第一保障。

## 阶段划分（每阶段独立验证）

### 阶段 1：骨架就位（不动语义）

- 在配置仓库分支上建 `modules/` 骨架；`config.scm`（仓库根，新入口）= 原 tmp/config.scm 的**逐字节拷贝**，仅 `(load "../source/machines.scm")` 类相对路径按新位置修正（machines.scm 与 information.scm 先复制到 modules/ 下，原文件保留不动）。
- 验证：新入口 config.scm 的 derivation == 基线。
- 注意 `local-file` 的相对路径解析：凡引用 `../dotfiles/`、`./nftables.conf` 之类的，保证从新位置解析到**同一文件**（store 路径按内容+基名哈希，内容同即同）。

### 阶段 2：define 切块下搬

- 按 plan.md §2.1/§2.2 把 16 个现有 define 与 74 个新 define 切到 26 个模块文件，入口改为引用（§2.4 的形状），load 顺序按 §2.4。
- 每切 3-5 个文件就跑一次验证回路，不要一口气切完才验证。
- `unbound variable` 错误按 §2.3 裁剪规程补 import 到对应模块文件头。
- 特殊形状按 plan.md §6 处理。

### 阶段 3：home 提取与机器板块

- home 提取按 plan.md §3（D3）：%home 独立成 home.scm。
- machines 迁移按 §4（D4）：`modules/machines.scm` 访问器 + `modules/machines/redmi.scm` 每机文件。
- 这两个动语义边缘，验证回路必须过。

### 阶段 4：说明书落地

- 写 `guix-center/modules/` 说明书：软件、服务、机器板块（attach-to section）的最小集合，让 guix-center 打开迁移后的仓库能看到正确结构。
- 用 guix-center 本仓 `internal/app` 的测试风格验证 `config.Open` + `config.Load` 能无 Issue 加载新仓库（写个一次性 Go 程序或加测试）。

## 交付物

1. 配置仓库 `migration/pure-scheme` 分支：完整新布局，derivation 与基线一致。
2. 本仓 `docs/migration/execution-log.md`：每阶段的验证命令与 derivation 输出、遇到的 unbound variable 清单与补的 import、对 plan.md 的偏差与原因。
3. `docs/migration/split/`（如果写了工具）。
4. 报告：基线对比的最终证据（两边 drv 路径相同的命令输出）、guix-center 加载验证结果。

## 特别注意

- **`sudoers-file`、`%luks-uuid` 这类含私密信息的 define 照常搬运**（它们本就在仓库里），但报告与日志里不要引用其内容。
- `#:select`/`#:hide` 的 use-modules 必须保持原样与相对顺序（plan.md R3）。
- `(map (lambda …))` 服务生成器原样搬运，不展开。
- simple-service 激活脚本里的绝对路径不动。
- 若发现 plan.md 的切块建议有事实错误（行区间对不上内容），以实际内容为准并在 execution-log 记录偏差。

## 验收

```sh
# 最终验收（在配置仓库根）
/gnu/store/c6ha2q0cyd0jk4xqpkxqczbikhfs4prp-guix-command time-machine -C source/channel.lock -- system build config.scm -d
# 输出必须是 /gnu/store/gz9xisfh8binaqp1ggwqf0m8cb4niy7z-system.drv
```

