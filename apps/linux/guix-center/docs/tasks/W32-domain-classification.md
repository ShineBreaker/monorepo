# W32 领域分类重做：事实优先 + 用户分类动作 — internal/channeldb + config + app + gui

## 架构裁决（协调者已定，背景读 SPEC §5 与本卡）

用户的裁决：
1. **schema 模块路径是事实不是推断**：`(gnu services networking)` 是 Guix 模块机制本身，频道索引里的服务类型 schema 自带模块归属。这条路永不废除。
2. **关键词猜测表废除**：DomainKeywords 整体删除。自定义服务类型（shepherd-service 等）关键词认不出来才是常态，猜是程序的越权。
3. **分类的真相源是配置文件本身**：用户多选分类时，程序把条目**物理移动**进目标集合 define（没有就在对应文件新建），`guix-center/modules` 说明书只做呈现层标注。配置文件即程序序列化格式。
4. **领域判定的优先级**（高到低）：
   - a. 说明书显式标注（descriptor 扩展，本卡 T4）
   - b. schema 模块事实（频道索引，Guix 原生服务全覆盖）
   - c. 文件领域（`networking.scm`/`desktop.scm` 文件名含领域词 → 文件内自定义类型条目归该领域；这是「目录即领域树」，用户手动分类的结果）
   - d. 不分类：留在服务总览，不参与领域页

## 范围

### T1 废除关键词表 + 重排优先级

- `internal/channeldb/domain.go`：删 DomainKeywords 表与 domainOfKeyword 回退（保留表类型定义以免 API 破坏？——不，api.go 是协调者管的，本任务允许删，注释同步）。DomainOfServiceType 只剩 schema 模块路径判定。
- GUI 的 domainOf（source.go 我加的那个）：实现 a>b>c>d 优先级。c 的文件领域判定逻辑保持现状（文件名含 network/desktop）。descriptor 标注等 T4 做好后接入。

### T2 服务总览的多选与分类动作

- 服务总览的条目行加多选模式：「选择」按钮进入选择态，行首出现 checkbox；选择态下底部浮出动作条「分类到领域 ▸」。
- 分类动作：选网络/桌面后，对选中条目执行 T3 的移动。完成后退出选择态，重载模型。
- 已在领域页的条目在选择态里不可选（标注其领域）；无 define 来源的条目（simple-service 内联等无法移动的）不可选并在报告里说明判定规则。

### T3 MoveServices 模型操作（核心，config 层）

- `MoveServices(items []ServiceRef, targetFile, targetDefine string) ([]Change, error)`：
  - ServiceRef 定位源集合与条目（用现有集合/条目索引机制）。
  - 目标 define 不存在：在 targetFile 末尾按 G 计划形状新建 `(define %system-network-services (append (list)))` 风格的空集合（命名按文件领域推导：networking.scm → %system-network-services 若已存在必须复用，重名冲突报错）。
  - 移动 = 源位置删除条目字节 + 目标集合插入字节（同一批字节文本，保持条目内部格式逐字）。多条目移动按逆序删、顺序插，避免区间移位。
  - 写入后必须 round-trip：重载模型验证条目出现在目标集合、源集合不再含它。
  - 环境级 `(services …)` 若引用的是源集合 define 而不是目标，移动后条目从环境消失——这是语义变化！**必须同时把目标 define 加进环境的引用列表**（若不在）。若目标 define 已在引用链则不动。这点最容易漏，测试必须覆盖。
- testdata：跨文件移动、同文件移动、新建集合、环境引用补全四种场景。

### T4 说明书的领域标注（descriptor 扩展）

- `guix-center/modules/*/module.scm` 的集合注解扩展一个可选 `(domain 'network)` 字段：说明书解析、Collection 模型挂载、优先级 a 的接入点。
- 用户的配置仓库不用动（暂无标注需求），本任务只交付机制。

### T5 测试与真机验证

- 单测：T3 四种场景 + round-trip；T1 后 dnsmasq/openssh 仍归 network（schema 事实）、shepherd-root 自定义类型在 networking.scm 归 network（文件领域）、在 services.scm 的自定义类型不分类。
- 真机探针：网络页条目清单与迁移前一致（7+2 条），服务总览折叠组条数变化符合预期。

## 验收

同前命令组 + `go test -race`。分支 ShineBreaker/w32-domain-classification，child worktree。**T3 是最危险的操作**，写测试时把环境引用缺失的场景做成必失败再修的 RED-GREEN。

## 不做

- 领域的增删改（网络/桌面/系统三个内置领域不开放自定义）。
- 包的分类（包集合的 channel/category 是另一套机制）。
- 跨机器/多定义的复杂引用链重排。
