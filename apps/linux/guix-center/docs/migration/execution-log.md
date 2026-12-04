# W16 迁移执行记录

对象：`/home/brokenshine/Projects/dotfiles/guix/Guix-configs`
分支：配置仓库 `migration/pure-scheme`；本仓 `ShineBreaker/w16-migration`
基线 derivation：`/gnu/store/gz9xisfh8binaqp1ggwqf0m8cb4niy7z-system.drv`

验证回路（在配置仓库根）：

```sh
/gnu/store/c6ha2q0cyd0jk4xqpkxqczbikhfs4prp-guix-command \
  time-machine -C source/channel.lock -- system build config.scm -d
```

## 0. 基线与快照

`tmp/config.scm` 是 `blue prebuild` 的 tangle 产物，本次执行期间被后台 tangle 改写过一次（2172 行 → 2530 行，mtime 13:32），行号不再稳定。因此切块不读 `tmp/config.scm` 的实时内容，而锚定阶段 1 产出的入口快照：

| 文件 | 作用 | sha256 |
| --- | --- | --- |
| `tmp/w16-base-entry.scm` | 阶段 1 入口（tangle 原文 + 路径重定），切块输入 | `2f5b3e3d8512d26f4d717d1f8b5672dc967ba95157b22a4b74e8e6cebac68959` |
| `tmp/w16-base-machines.scm` | 迁移前 `source/machines.scm`，档案切块输入 | `04015d66b9d5b9b81188ca2eb6970c14f48d10708495401434ad401cd44606ef` |

两者都在 `tmp/`（`.gitignore` 忽略），不入库。

## 1. 阶段 1：骨架就位

- 建 `modules/{system,lib,packages,home,machines}/`。
- 根入口 `config.scm`：tangle 原文，只改相对路径的基准。`load "../source/…"` → `load "source/…"`；`local-file "./x"` → `"tmp/x"`；`"../dotfiles/…"`、`"../source/…"` 各去掉一级 `..`；tuned 目录在该阶段用 `"tmp/"` 前缀。
- 脚本：`docs/migration/split/rebash_stage1.py`（一次性，逐条替换并要求命中次数为 1）。

验证：

```
/gnu/store/gz9xisfh8binaqp1ggwqf0m8cb4niy7z-system.drv
```

与基线一致。提交 `9a0c8c13`。

## 2. 阶段 2：define 切块下搬

工具：`docs/migration/split/main.go`（Go，复用 `internal/sexp`，按 AST 节点字节区间切出，不重排、不重格式化）。入口与全部模块由它生成。

- 16 个原 define 按 §2.1 落到 `modules/system/file-systems.scm`、`modules/lib/helpers.scm`、`modules/packages/custom.scm`。
- 74 个新 define 按 §2.2 落到 25 个模块文件，值取 `%system` / `%home` 对应字段或服务块的字节区间。
- 服务块按 `map.json` 的 `structure` 顺序展开成 41 个 `%system-*` 定义；`(append …)` 的参数顺序即源文件首次出现顺序。
- `%system-guix-configuration` 按 §2.4 提成函数：`modify-services` 里的 `(guix-service-type config => (guix-configuration …))` 换成 `(guix-service-type config => (%system-guix-configuration config))`。
- `(map (lambda …))`、`let`/`let*` 生成的服务块整块搬运，不展开（§6.1）。
- `assume-source-relative-file-name` 两处（tuned 目录、secrets 密文前缀）保留，只按新目录重定前缀（§6.4）。

验证（第一次全量切块后）：

```
Computing Guix derivation for 'x86_64-linux'...
/gnu/store/gz9xisfh8binaqp1ggwqf0m8cb4niy7z-system.drv
```

`unbound variable` 清单：**空**。原因见 §5 的导入策略（每个模块带入口的完整导入块），构建与 `guix repl` 装载冒烟都没有出现未绑定变量。补的 import：无。

## 3. 阶段 3：home 提取与机器板块

- `home.scm`：只有 `(define %home …)`，packages/services 两个 `(append …)` 全部改成对 `%home-*` 定义的引用。入口在 `%system` 之前 `(load "home.scm")`。
- `modules/machines.scm`：`%machine-id` + `(load (string-append (dirname (current-filename)) "/machines/" %machine-id ".scm"))` + `machine-ref`/`machine-required`。
- `modules/machines/redmibook-laptop.scm`：`(define %machine '((key . value) …))`，从原档案的 `(list (cons 'key value) …)` 逐项转换，引号前缀按 datum 展开。
- 入口第 0 步改为 `(load "modules/machines.scm")`（在 `use-modules` 之前）。

验证（入口改完后的最终验收）：

```
Computing Guix derivation for 'x86_64-linux'...
/gnu/store/gz9xisfh8binaqp1ggwqf0m8cb4niy7z-system.drv
```

与基线一致。

## 4. 阶段 4：说明书与加载验证

- `guix-center/modules/software/module.scm`：`attach-to 'config`，7 个包集合。
- `guix-center/modules/services/module.scm`：`attach-to 'config`，6 个服务集合。
- `guix-center/modules/machines/module.scm`：`attach-to 'section`，系统身份字段（主机名/时区/区域）。
- `.gitignore` 增加 `tmp/`：`config.Load` 的 gitignore 检查要求这一行字面形式。

验证工具：`docs/migration/split/loadcheck/main.go`（`config.Open` + `config.Load`，有 Issue 即非零退出）。

```
$ go run ./docs/migration/split/loadcheck /home/brokenshine/Projects/dotfiles/guix/Guix-configs
entry=config.scm home="home.scm" channels="" lock="" modules="modules" descriptors="guix-center/modules"
load-order=30 files=30 collections=51 fields=45 modules=3 issues=0
```

## 5. 对 plan.md 的偏差与原因

1. **导入未按 §2.3 裁剪**：每个模块文件都原样复制入口的三块导入（`use-modules` / `use-package-modules` / `use-service-modules`）。理由：R3 要求 `((gnu packages power) #:hide (tuned))` 等四条修饰导入保持相对顺序，任何裁剪都可能把 `tuned` 解析到别的绑定、改变 derivation。整块复制保证每个模块装载后绑定状态与单文件版本一致，同时满足 R8（模块不靠入口的导入搭便车）。裁剪留作后续：需要逐文件 R8 冒烟，风险与收益不匹配本次验收。
2. **切块边界以 AST 为准，不以行区间为准**。`map.json` 的有些区间把外层 `(append ` 也算进去（如 `%system-desktop-modifications` 2013–2058 起始行是 `(append (modify-services …`），有的把相邻的两个 append 参数合成一段（如 home 的 `%home-file-extras` 1101–1110）。生成器直接取 `modify-services` 节点、取 list 的各元素节点，语义与顺序仍与源文件逐项对应。`%home-file-extras = (append (list prism-jdks) <下一个 append 参数>)` 保留了源顺序。
3. **`source/machines.scm` 保留为装载器，不删除**。plan §4.5 写“搬走后改 README”，但直接删除会同时打断 `source/information.scm` 的兜底 `(load …/machines.scm)` 与 `blue prebuild` 的旧 tangle。改为三行装载器 `(load … "/../modules/machines.scm")`，单一实现仍在 `modules/`。README、`source/AGENTS.md`、`docs/operations/machine-provision.md` 已改指向 `modules/machines/`。
4. **`tuned-dir` 保持“相对 tmp/”语义**。值仍是 `"../source/files/tuned"`，`modules/system/hardware.scm` 比 `tmp/` 深一级，前缀由 `"tmp/"` 改成 `"../"`。这样旧 tangle 与新布局解析到同一个目录。
5. **`%home` 不建独立可跑的入口**。`home.scm` 不含导入块，靠入口的 `(use-modules …)` 求值（plan §3.4 已列为代价）。本次验收只要求 `guix system build config.scm`，没有跑独立的 `guix home build home.scm`。
6. **机器键值表说明书暂不挂集合**。`internal/config` 的 alist 模型只接受 `("k" . "v")` 字符串对（`sexp.Pairs`、`config.allPairs` 都这么要求），而机器档案是符号键、混合数字/符号/布尔/列表的值。机器板块因此先挂系统身份字段；键值表集合等模型支持“非字符串值只读展示”（SPEC §5.1 已这样写）后再加一行 `alist` 即可。`%machine` 本身已是 §4.1 的目标形状。
7. **本仓 `internal/config/load.go` 增加按说明书装载文件**。入口用计算路径装载机器档案，`loadChildren` 只跟字面量 `(load "x")`，模型里就看不到 `%machine`。改动：解析说明书后，把说明书引用、但入口没装载的文件补进模型（新增 `loadDescriptorReferencedFiles`）。配套测试 `TestLoadDescriptorReferencedFile`。`go test ./...`、`go vet ./...`、`gofmt -l .` 全绿。

## 6. 现场遗留

- `tmp/config.scm` 已不再是真相源；`source/config.org` 未改（任务要求）。`blue prebuild` 仍会 tangle 旧单文件布局，它经 `source/machines.scm` 装载器仍能拿到机器档案，但 `tuned-dir` 会按 tmp/ 解析到 `source/files/tuned`，与新布局一致；旧 tangle 的 `local-file` 仍以 `tmp/` 为基准，未受影响。
- `%(sudoers-file)`、`%luks-uuid` 等敏感 define 按原文搬运，本记录不引用其值。
- `dotfiles/mutable/emacs/.config/emacs` 的改动是执行前就存在的 submodule 状态，未纳入提交。

## 7. 交付文件

配置仓库（`migration/pure-scheme`）：

- `config.scm`、`home.scm`
- `modules/system/{file-systems,base,kernel,boot,users,substitutes,networking,virtualization,hardware,base-services,fs-services,desktop-services}.scm`
- `modules/lib/helpers.scm`
- `modules/packages/{system,custom,home-desktop,home-terminal,home-devtools,home-user}.scm`
- `modules/home/{default-apps,desktop-services,services,environment,fonts,dotfiles}.scm`
- `modules/machines.scm`、`modules/machines/redmibook-laptop.scm`
- `source/machines.scm`（装载器）、`.gitignore`、`README.org`、`source/AGENTS.md`、`docs/operations/machine-provision.md`
- `guix-center/modules/{software,services,machines}/module.scm`

本仓（`ShineBreaker/w16-migration`）：

- `docs/migration/split/main.go`、`docs/migration/split/rebash_stage1.py`、`docs/migration/split/loadcheck/main.go`
- `internal/config/load.go`、`internal/config/load_test.go`
- `docs/migration/execution-log.md`
