# G4 shepherd 标准化 — 配置仓库（先决：G2、G3 合并）

## 验证纪律（第二层：行为等价）

本阶段是**表示变化**——内嵌 gexp 与外置文件的序列化必然不同，derivation 逐字一致不适用。按 docs/design/STRUCTURE.md 五点五节第二层验证：

```sh
# 变换前基线（在仓库根）
/gnu/store/c6ha2q0cyd0jk4xqpkxqczbikhfs4prp-guix-command time-machine -C source/channel.lock -- home build home.scm -d > /tmp/g4-baseline-home.txt
# 构建基线产物（不只 -d，因为要比对 store 里的 shepherd-<名>.scm 内容）
/gnu/store/c6ha2q0cyd0jk4xqpkxqczbikhfs4prp-guix-command time-machine -C source/channel.lock -- home build home.scm > /tmp/g4-baseline-home-path.txt
# 记录每个 shepherd-* 服务的 store 文件哈希清单（脚本提取的命令与状态提取法）
```
验收四条件（全部满足才算行为等价）：
1. 构建成功。
2. 外置脚本文件的内容与原内嵌逻辑逐字节一致（gexp 插值部分按展开后文本比对）。
3. 服务的 provision/requirement/启动命令行（argv 逐元素）不变。
4. 未触碰部分的 derivation 链不变。

## T1 脚本外置

22 个 shepherd-service 块（清单见 docs/migration/split 的扫描或重新扫）按 S4 形状改造：

- 程序逻辑外置到 `files/scripts/`：多行脚本是自由 shell（启动时 shebang 行首 `(program-file …)` 提供 exec 权限，或用 make-forkexec-constructor 直接 exec `(file-append <shell-or-interpreter> "/bin/…")` 加脚本路径参数——选型由变换者按原语义判定，两者都验证条件 2/3）。
- start 只剩 `(make-forkexec-constructor …)`，stop 只剩 `(make-kill-destructor)`。
- `#:log-file` 字面量 `/home/brokenshine/.local/state/shepherd/<名>.log`。
- **消灭 `#$#~(environ)` 双 gexp 技巧**：用命令行参数或环境变量传值（论证见 STRUCTURE.md 第五节）。等价性按条件 3 逐参数比对。
- 现状形态分类（先做扫描报告再动手）：forkexec-构造函数第一参数是脚本引用 / 是第一元素为 file-append 的列表 / 完全内嵌 lambda——每类的变换规则不同，报告里逐服务列出。

## T2 flatpak-profile-install 等 problem 服务重写

issue.md 记录的 flatpak 编排服务按重写后的干净语义落地，同样走行为等价验证。先写重写方案（两三段话）给协调者过目再动手。

## 交付

- 扫描报告（22 个服务的形态分类）。
- 变换 commit + 四条验收的证据。
- shepherd 字段可编辑数变化的真机回归数字。

## 不做

- 散文迁移（G4c，协调者做）。
- derivation 逐字验证（本阶段不适用，勿强行凑）。
