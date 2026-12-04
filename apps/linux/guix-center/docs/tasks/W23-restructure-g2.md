# W23 G2 词法自足：导入程序生成 — 配置仓库

## 背景

接 W22（目录重组）。按 `docs/design/STRUCTURE.md` S9：每文件 use-modules 恰好覆盖本文件符号，不多不少；use-package-modules/use-service-modules 全部展开；home.scm/linux-cachyos.scm 等被 load 的文件同样自足。配置仓库 `/home/brokenshine/Projects/dotfiles/guix/Guix-configs` 的 migration/pure-scheme 分支。

**先决条件：W22 已完成**（db274d61，lib/ 新布局已就位，derivation 已验证一致）。

顺手先做一件小事并单独提交：`source/files/kernel/AGENTS.md` 搬到 `files/kernel/AGENTS.md`，正文里的路径引用改写为新布局（linux-cachyos.scm 在 lib/shared/、机器档案与 trim/defconfig/patches 在 files/kernel/）。提交信息 `docs(kernel): AGENTS 随文件树搬迁并更新路径`。

## 已有资产

- `/tmp/exports2.txt`：80 个模块的导出表（`idx|symbol`），含 `(guile)` 核心 1766 个绑定。若丢失需重转储，方法见 `/tmp/gen_dump2.py` 与 `/tmp/dumpexports2.scm`（用 `/gnu/store/c6ha2q0cyd0jk4xqpkxqczbikhfs4prp-guix-command time-machine -C source/channel.lock -- repl < 文件` 输入脚本，输出过滤 `^[0-9]+\|`）。
- `/tmp/gen_imports.py`：初版分析器，已能跑但有两个已知缺陷（见下）。
- `/tmp/specs2.txt`：spec 清单（索引对齐导出表）。

## 必须处理的三个微妙点（事故实证）

1. **derivation 耦合**：导入环境影响 gexp 编译输出。实证：上一轮全量修剪后 system.drv 从 `gz9xisfh8…` 漂走（udev rules 的 builder 哈希变了），而当时没有未绑定错误。因此验证标准是**逐字等价**，不是「能编译」。每改一个文件就跑一次验证，漂移立即二分定位，不许先改完全部再验。
2. **遮蔽全局序**：同一符号被多个模块导出时（31 个重复导出符号，如 `delete`/`for-home?`/`alist-delete`），Guile 后导入者胜出，且是跨文件全局模块共享的。规则：文件用到多提供者符号时，保留原文件里该符号的全部提供者并保持原有相对顺序；原文件没有任一提供者时，选第一个字典序并记入 `review-needed` 清单交付审查。
3. **记录字段关键字噪声**：`(operating-system (firmware …))` 里 `firmware` 是位置关键字，不是符号引用，不需要导入。初版分析器产生 1768 个未解析符号，绝大多数是这类噪声与字符串内容（路径/ mime 串/数据）。处理：字符串保持计入（specifications 运行时需要），但记录字段关键字要能豁免——可用方法：对形如 `(xxx-configuration …)`/`operating-system`/`home-environment`/`shepherd-service`/`package`/`origin` 等已知记录头，其直接子位上的裸符号视为关键字豁免；宁多勿少，豁免错了的代价只是保留一个多余导入，归因错了的代价是 derivation 漂移。

## 范围

对 lib/、packages/、machines*.scm、config.scm、home.scm、source/information.scm 全部文件：

1. 展开 use-package-modules/use-service-modules 为显式 use-modules。
2. 重写 use-modules 为覆盖清单（含被 load 文件的符号需求——加载图归因，被 load 者也要自足时它的导入写在它自己文件里，不再靠加载者）。
3. home.scm 获得自己的导入（不再靠入口共享，结构文档 S9 明确要求）。
4. `(gnu)`、`(srfi …)`、`(ice-9 …)` 的处理：能用导出表归因就按归因（guile 核心表已有）；宏面符号不在导出表的可能漏判——遇到编译错误优先怀疑这里，补回对应模块。

## 验证纪律（红线）

```sh
/gnu/store/c6ha2q0cyd0jk4xqpkxqczbikhfs4prp-guix-command time-machine \
  -C source/channel.lock -- system build config.scm -d
# 必须输出 /gnu/store/gz9xisfh8binaqp1ggwqf0m8cb4niy7z-system.drv
```

在仓库根执行。每个文件改完跑一次（有缓存时每次两三分钟）。漂移时的排查方法：diff 两个 drv 的输入集，沿 etc→udev→builder 链下钻到具体 builder 文本差异，定位到是哪个符号的解析变了，修分析器而不是手改文件。

## 交付

- 仓库内 commit：`refactor(migration): G2 导入词法自足与宏展开`。
- 分析器脚本定稿放 `docs/migration/split/gen_imports.py`（配置仓库内）。
- 报告：每文件导入数前后对比表、未解析符号残留清单及解释、review-needed 清单、derivation 验证输出。
