# W20 化简 define 展开回 Guix 原貌（desugar）— 配置仓库 migration 分支

## 背景

用户裁决：程序管理时代理是配置的读者，化简 define（`home-daemon-service`/`root-daemon-service`/`root-one-shot-service`）把人脑的简洁性强加给机器解析，应当**展开回 Guix 原貌**——每个调用点变成字面的 `(shepherd-service …)`（root-daemon-service/root-one-shot-service 外层多一层 `(simple-service … shepherd-root-service-type …)`）。仓库：`/home/brokenshine/Projects/dotfiles/guix/Guix-configs`，分支 `migration/pure-scheme`（已切好）。helper 定义在 `modules/lib/helpers.scm`（define* 形式，137-200 行附近）。

**绝对不许动 main 分支；不许推送；不许执行 sudo 或 reconfigure。**

## 验证基线

展开前后各跑一次，输出必须逐字相同：

```
/gnu/store/c6ha2q0cyd0jk4xqpkxqczbikhfs4prp-guix-command time-machine -C source/channel.lock -- system build config.scm -d
→ 期望 /gnu/store/gz9xisfh8binaqp1ggwqf0m8cb4niy7z-system.drv
```

time-machine 产物已缓存，单次几分钟。展开前先跑一遍确认基线仍绿。

## 展开规则（机械化，逐字节锚定）

21 个调用点（home-daemon-service 11、root-daemon-service 4、root-one-shot-service 6）。对每个调用点：

1. 用仓库里的 `docs/migration/split` 同类思路：按 AST 字节区间切出整个调用 form。
2. 参数对应：positional `name command`，key 参数 `#:requirement #:auto-start? #:respawn? #:one-shot? #:environment-variables #:log-file #:documentation`（各 helper 的 key 集不同，以 helpers.scm 的 define* 为准）。
3. 展开为 helper 函数体的字面形状，做了这些替换：
   - `name`/`command`/`requirement` 等形参替换为调用点的实参原文。
   - 未提供的 key 实参用 define* 的默认值原文（`(requirement '())`、`(auto-start? #t)`、`(respawn? #t)`、`(one-shot? #f)`、`(environment-variables #~(environ))`、`(documentation "[No documentation.]")`）。
   - `#:log-file` 的默认是 `#(if log-file log-file #~(string-append …))` 的条件：实参给了就用实参，没给就内联默认 gexp 全文。
   - `root-daemon-service`/`root-one-shot-service` 外层包 `(simple-service name shepherd-root-service-type (list …))`——注意 root-daemon-service 的 `one-shot?`/`log-file` 是无默认 key，没传就是 `#f`，展开成 `(one-shot? #f)`。
   - gexp 内的 `#$`/`#$@` 引用在展开后语义不变（在同一文件同一模块求值）。
4. 展开后 helpers.scm 的三个 define* 本身删除；如果 helpers.scm 删空，删掉文件并去掉对它的 load。

**缩进按展开点现有缩进重排（gofmt 风格没有，保持 scheme 社区两行缩进即可），不要求字节级美观，但必须 parse 干净。**

## 验证（每步必做）

1. `guile` 语法检查每个改过的文件：`guild compile` 或 parse-only（仓库 docs/migration/split 里的 loadcheck 可以复用思路）。
2. derivation 比对逐字相同。
3. `git diff` 逐调用点人工 review 一遍（你自己 review，确认没有参数错位）。

## 交付

- migration 分支一个或数个 commit。
- 结果报告：每处的展开前后对照要点、derivation 输出、遗留问题。

## 不做

- 不改 helpers 之外的化简（machines.scm 的 machine-required 保留——那是机器抽象不是样板化简）。
- 不裁剪 use-modules。
- 不动 `source/config.org`/`tmp/config.scm`。
