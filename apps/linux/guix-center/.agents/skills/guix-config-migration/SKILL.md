---
name: guix-config-migration
description: 把用户的 Guix/Guix Home 配置（org/tangle 文学化配置或手写 Scheme）迁移为 guix-center 的程序原生结构，迁移后用户用 guix-center 日常管理。触发：有人要把现有 Guix 配置交给 guix-center 管 / 从 org 配置迁移 / 让 guix-center 接管真实仓库 / 合并细碎 define、整理配置注释契约——任一出现即调用。
---

# Guix 配置迁移到 guix-center 程序原生结构

这份 skill 是一次真实迁移（十六个 define、两千行 tangle 产物、多频道、shepherd 服务群）的全部方法论与事故教训的固化。目标读者是帮用户做同类迁移的 agent。

## 一、迁移的本质与验收红线

迁移是**结构变换**：配置的语义不变，形状变为程序可读写。唯一的验收标准是 derivation 逐字一致：

```sh
# 迁移前在仓库根跑一次，记录基线 drv 路径
guix time-machine -C <channels-lock文件> -- system build <入口.scm> -d
# 之后每完成一个变换阶段再跑，输出必须与基线逐字相同
```

三条纪律，每条都来自真实事故：

1. **time-machine 加 lock 文件是强制的**：不用 lock 时频道版本漂移，同一个配置文件编译出不同的 drv，验证失效。
2. **每个变换阶段独立验证**：不要一次改完再验。实测一次全量 import 修剪让 drv 无声漂移（没有任何编译错误），二分定位花了半小时。阶段拆小后漂移立即暴露在当前这一步。
3. **漂移先修变换器，不手改文件凑数**：手改文件掩盖变换器的系统性错误，下一个文件还会错。

## 二、目标结构：程序原生的序列化格式

先读仓库里的 `docs/design/STRUCTURE.md`（在 guix-center 源码仓库的 docs 下，迁移目标仓库应复制一份）。核心立论：**配置文件从此是 guix-center 的序列化格式**，形状由程序的读写能力决定，不迁就 Guix 社区惯例。用户原来的 org/手写配置是输入，不是范本。

要点（细节以 STRUCTURE.md 为准）：

- 包集合的唯一锚点是 `(specifications->packages '(…))`，define 只用于分组。
- 服务集合扁平：每条 `(service …)` 是独立兄弟节点。
- shepherd 服务只有两种 start/stop 形状（make-forkexec-constructor / make-kill-destructor），程序逻辑外置到 `files/scripts/`。
- 配置体里禁止条件分支与局部计算绑定（let/lambda 工厂）；机器差异进 machines.scm 的纯数据表。
- 每文件词法自足，use-modules 恰好覆盖本文件符号，不多不少。
- 保留 org 配置的散文：define 上方的前导注释块是正式文档位，迁移时把 org 各节的散文搬进去。

## 三、迁移阶段序

按依赖序执行，每阶段末尾验证 derivation：

| 阶段 | 内容 | 主要风险 |
|---|---|---|
| G0 | 摸底盘点：define 清单、加载图、机器维度、local-file 资产 | 漏数跨文件符号依赖 |
| G1 | 目录重组为 lib/system·home·shared + packages/ + files/ | load 路径与 dirname 相对锚点失效 |
| G2 | 词法自足：导入程序生成，展开 use-package-modules | **derivation 无声漂移**（见第五节） |
| G3 | 字段归位：伪集合拆开，包集合收敛锚点 | 语义误分类（firmware 不是包） |
| G4 | shepherd 标准化：脚本外置，start 形状收敛 | gexp 内嵌双引号技巧（#$#~）的等价改写 |
| G5 | 机器维度数据化：配置体条件分支进 machines.scm | 漏掉隐式的机器相关值 |
| G6 | 路径参数化：%repo-file 统一资产引用 | local-file 的展开期解析限制 |
| G7 | 装配根生成化：load 列表拓扑排序由程序维护 | 循环依赖暴露（好事） |
| G8 | define 收敛：细碎单条目 define 折进每文件一份集合 | 条目注释与分组横幅的语法二义（第九节） |

## 四、G2 导入生成的技术核心（最难的一步）

### 为什么不能手工做

79 个模块、4454 个导出符号、31 个重复导出（遮蔽）符号——人脑追踪不了。而且 gexp 序列化是**逐字引用**：builder 文本是 `(write (quote …))`，quote 内不做宏展开，源码里写什么 builder 里就是什么。所以 gexp 体内的任何文本改动都直接改变 derivation——**导入工作必须完全不碰 gexp 体内的任何形式**。

实证（同一仓库两次独立漂移，下钻链路都是 etc.drv → udev.drv → udev-rules.d.drv → 具体规则的 builder 文本）：

1. **重写器吃掉嵌套导入**：按行扫描 `(use-modules` 不区分缩进时，会把 gexp 体内缩进的 `(use-modules (ice-9 ftw))` 当成顶层导入块整段删掉。builder 少一句、derivation 漂移。铁律：导入重写只认**第 0 列起始**的顶层 form；重写前后对全部文件统计缩进 use-modules 的数量，必须逐文件一致。
2. **分析器误算引号内符号**：用正则不分上下文地数符号时，gexp/quote 体内的符号（scandir、ftw）会被当成文件级需求多加导入。铁律：分析器必须用真正的 sexp 读取器做引号深度遍历——quote/quasiquote/`#~` 处深度+1，ungexp `#$` 处深度-1；深度>0 的符号只有 ungexp 片段内的才算文件级引用。唯一例外是 specifications->packages 的规格字符串（运行时解析）。

注意推翻过的错误理论：曾猜测「文件头多导入会让 gexp 体内的 use-modules 在编译时被宏展开省略」——不成立，quote 内文本逐字序列化，编译器不碰它。遇到漂移以文本 diff 为准，不要发明编译器行为。

实证战果（30 个文件、3073→157 个导入、35 次逐文件构建全绿、derivation 逐字一致）逼出的另外三个分析器陷阱：

1. **`match`/`match-lambda` 的语法结构**：子句头不是特殊形式引用，按函数调用处理会整段跳过导致符号漏算。
2. **`modify-services` 的 `(delete TYPE)` 子句**：TYPE 是服务类型符号引用，必须归因；当普通数据跳过会少导入。
3. **准引用 alist 的 `(k . ,v)`**：打印形态是 `(k unquote v)`,v 里的符号在 unquote 语义下是真引用不是数据——unquote 处引号深度-1 的规则覆盖它，但分析器若把点对当原子处理会漏。
4. **`include` 进来的文件**（如 channel.lock）：它的符号需求算进 include 发生的文件。

正面归属清单（原先靠 `(gnu)` 的 %public-modules 或前序文件施舍，词法自足后必须显式导入）：`(gnu services base)`、`(gnu packages)`（specifications->packages）、`(gnu system file-systems)`、`(gnu system mapped-devices)`、`(gnu bootloader)`、`(gnu home)`。多提供者符号按**变量同一性**（eq? 分组）取原提供者，服务/包的重导出等价——这条规则消除了全部 review-needed。

### 方法

1. 用 `tools/dump_exports.scm` 模板转储目标仓库用到的全部模块的导出表：`guix time-machine -C <lock> -- repl < dump_exports.scm`，过滤 `^[0-9]+\|` 行。必须包含 `(guile)` 核心（约 1766 个绑定），否则内建符号全部被误判为需要导入。
2. 用 `tools/gen_imports.py` 做符号归因：每文件的自由符号减去本文件 define、仓库 define、guile 核心、lambda 形参，剩下的在导出表找提供者。
3. 三个必须处理的微妙点（都是事故实证）：
   - **遮蔽全局序**：多提供者符号保留原文件里的全部提供者并保持原相对顺序；原文件没有时选字典序第一个并记入人工审查清单。Guile 后导入者胜出，跨文件共享模块，顺序就是语义。
   - **记录字段关键字噪声**：`(operating-system (firmware …))` 的 firmware 不是符号引用。对已知记录头（xxx-configuration、operating-system、home-environment、shepherd-service、package、origin）直接子位的裸符号豁免归因。宁多勿少：豁免错的代价只是一个多余导入，归因错的代价是 derivation 漂移。
   - **字符串计入符号**：`specifications->packages` 的包名是字符串，运行时查符号，掩码掉字符串会误删必需导入。代价是路径字符串也计入（无害噪声）。
4. 被 load 的文件同样自足；load 图归因（loader 吸收 loaded 的符号需求）只是分析期的保底，目标态里不存在靠加载者施舍的文件。

### 验证循环

每改一个文件跑一次第三节的验证命令。漂移时的排查法：

```sh
# diff 两个 drv 的输入集，沿链下钻
python3 -c "
import re
def inputs(p): return set(re.findall(r'/gnu/store/[a-z0-9]{32}-[^\"\s\),]+', open(p).read()))
# 逐层对比 inputs(A)-inputs(B)，文件名相同哈希不同的就是语义分叉点"
```

实测分叉链：system.drv → etc.drv → udev.drv → udev-rules.d.drv → builder 文本。builder 是纯文本可直接 diff，差异处会指到具体哪个符号的解析变了。

## 五、gexp/desugar 的两个实证陷阱

1. **`#$#~(environ)` 的正确处置（G4 实战推翻两版假设）**：最终答案是**消除双 gexp、在纯 make-forkexec-constructor 里保留 `#:environment-variables (environ)`**——`(environ)` 直接写在构造函数的 gexp 里。两个被推翻的假设必须警惕：(a)「不传关键字即继承环境」是错的，shepherd 1.0.9 的 default-environment-variables 是**空表参数**，不传等于清空服务环境（HOME/DBUS/DISPLAY 全丢）——取证方法：读锁定版本 shepherd/service.scm 源码加本机 guile 实测 `(environ '())`；(b)「双 gexp 是展开机制必需的语法技巧」也是错的，单 gexp 里直接写 `(environ)` 求值时机在同一 shepherd 会话内等价。教训：**凡涉及运行时行为假设，先读锁定版本的实际源码再写规则**，不要从 API 名字或惯例推测。
2. **G4 三批次作业法**：(a) 全量扫描先行（22 个 shepherd-service 按 start 形状 × 程序来源两轴分类），smartd 这类已达标的做验证锚点（它的 shepherd-smartd.scm 全程 sha256 不变即证据）；(b) 机械 lambda 包装 `#~(lambda args ((make-forkexec-constructor …) args))` 直接拆；(c) 进程内 lambda（with-imported-modules 闭包）外置为 files/scripts/ 的 guile 脚本，argv 传插值，闭包消失脚本自带 use-modules；(d) 调外部程序的 lambda 提成 argv，退出码语义写不进 argv 就包薄脚本；(e) sed 模板渲染改成 program-file 薄包装 setenv 后 execl 外置脚本，环境变量逐项与旧展开值比对。**验收不比 system drv 哈希**（home 经 guix-home-service-type 编进 system，home 改动必传播），比生成物：shepherd.conf 的服务文件未触碰的逐字节相同、唯一变化经 guix-home 入口。
2. **helper 宏的展开**：仓库自定义的服务构造 helper（如 home-daemon-service 这类 define*）展开为字面 `(shepherd-service …)` 后 UI 才能逐字段编辑。desugar 是正确的方向：字面 Guix 形式是机器的原生语言，人类简写是程序管理的敌人。展开后用 derivation 验证等价。

## 五点五、验证工具箱增补（G4c 实证）

1. **datum 等价验证**：注释/空白类改动不必跑 5 分钟构建——用 Guile 读取器把改动前后的顶层 form 规范化（读入再打印）逐字比对，SAME 即证求值输入未变。比构建快两个数量级，适合批量文件。
2. **差分构建**：当工作树混有他人的未提交改动时，用 `git archive` 建隔离副本，同一副本同一路径下「有改动 vs 无改动」各构建一次，两 drv 相同即证改动零影响——不需要等工作树干净。
3. **绝对路径泄漏**：`git archive` 副本的 drv 与原地 drv 不同，因为仓库绝对路径进了生成物。这证明配置里存在路径硬编码（G6 要消除的），也是「副本验证」与「原地验证」不能混用的原因。

## 五点六、gexp 内机器查询的两个序列化陷阱（G6 实战）

1. **gexp 里的普通调用不会求值**：`(mkdir-p (machine-required 'data-root))` 写在 gexp 里，序列化后激活脚本留下的是 `(machine-required (quote data-root))` 调用本身——运行期未绑定。必须 `#$(machine-required 'data-root)` 在配置期取值插进去。
2. **第一层验证粒度到 builder 文本**：`(string-append #$(machine-required 'data-root) "/" dir)` 序列化成 `(string-append "/data" "/" dir)`，与原 `(string-append "/data/" dir)` 运行等价但不逐字相同——按第一层口径就是漂移。要么折成配置期拼接 `#$(string-append (machine-required 'data-root) "/")`，要么承认这类差异走第二层。drv 二分下钻路径：system → activate.scm.drv → builder 文本 diff。

## 六、org 散文的迁移

org 文学化配置的真正资产是**散文**：每个块上方写的为什么、失败模式、操作命令（如何轮转密钥、如何重启生效）。迁移时：

- 每节散文压缩为 define 上方的前导注释块（`;;` 行，紧贴 define 无空行）。
- 操作命令保留原文（用户照它操作）；推理性散文保留结论，删掉演进史。
- 表格化的导航索引不迁移——guix-center 的侧栏就是导航。
- noweb 的逐模块开关（注释掉一行 <<ref>> 停用功能）不迁移文本形态，迁移后在 UI 里是服务条目的 toggle。

## 八、注释契约：迁移后文档住在哪

guix-center 的注释解析规则即程序的读写口径，写注释前对照这份：

1. **define 文档**：define 正上方连续的 `;;` 块，最多两行——首行短标题，次行单段正文（不换行）。文件头用 `;;;`（许可证与文件说明），不算 define 文档。单 `;` 行尾注是杂音，不参与解析。
2. **条目文档**：集合条目（服务、包规格、键值对）正上方连续的 `;;` 块。GUI 行尾 ? 悬停可见、双击可编辑。程序不强限行数，写作时照 define 的两行风格：首行短标题、次行单段正文——组标签规则（第 3 条）不碰普通注释，但短标题让 tooltip 的第一眼可用。
3. **分组横幅**：带装饰的单行注释（`;; —— 标题 ——` 或 `;; --- 标题 ---`）是组内分节标签，排序与分组的边界由它钉住，不属于条目文档。普通文字注释一律是条目文档。想要分节效果就写装饰横幅，这是唯一判别规则——写过一次裸标题当节名，它会变成所属条目的文档而不是分节。
4. **空行终结归属**：注释块与条目之间有空行就互不相干。

迁移时的处置：org 散文压缩进 define 文档（第六节）；define 合并后原 define 的散文迁为条目文档（第九节）。已有配置的多行散文用 `tools/normalize-doc-comments.py` 收敛为两行契约：`python3 tools/normalize-doc-comments.py --check` 干跑报告，不带 --check 写入。两个实证教训：合并溢出行时**保留用户已写好的短标题**，脚本取的标题只是占位；改写文件用**行级重建**，字节位置补丁在注释边界上偏一位就把相邻 define 撞碎（实战撞碎过 hardware.scm）。

## 九、G8 define 收敛：细碎 define 折进每文件一份集合

tangle 切出的配置常见几十个单条目 services define（每个只包一层 `(list (service …))`）。它们存在的唯一理由是 org 的块边界；迁移后这个理由消失，留下的是装配行与管理噪声。合并原则：**一个模块文件一份服务集合**——文件本身就是域的分界，分类为方便管理而存在，粒度过细本身就是不方便。

### 判据：什么能折，什么保持原样

- 字面 `(define %x (list (service …)))` 是包装，折进目标集合。
- 计算块 `(let* …)`/`(map …)`/`(append …)` 是逻辑单元，保持为自己的集合。拆计算块等于改写程序的语义形状，折它是为了管理方便，不值得付出语义形状的代价。

### 方法

1. `mergedefines -sample` 打印规格样本（工具在 guix-center 仓库 `cmd/mergedefines`，`go build ./cmd/mergedefines`），按目标仓库实际改写 JSON：每个文件一条，`target` 是合并后集合名，`renameFrom` 是被改名的既有集合（没有就省略，工具在原第一个被吸收 define 的位置新建），`absorb` 是被折入的 define 清单。
2. **absorb 的顺序照 config.scm/home.scm 装配行的出现顺序**，不照文件内的定义顺序——工具按这个顺序追加插入，顺序错了序列变（multiset 不变，语义影响见验收第 3 条）。
3. `mergedefines -repo <根> -spec <json>` 试跑，确认文件清单后 `-apply` 写入。工具对每条吸收目标失败关闭：define 不存在、体不是字面 list、合并后解析失败、目标集合缺失，任一发生即整体报错不动文件。
4. 装配改写规则：有 renameFrom 的文件只删被吸收行并给原名行改名；新建集合的文件第一个被吸收行变成目标行。
5. 说明书定点（`guix-center/modules/*.scm`）逐个处理：define 仍是集合的改指新名；define 已降级为集合内条目的删掉那条说明书条目——再指向同一集合会渲染重复卡片。

### 验收（按序全部通过才算完成）

1. datum 等价：Guile 读取器逐文件读通（注意 `#~` 需要 guix 的 reader，用 `(guix gexp)` 或 time-machine repl 加载）。
2. 入口求值：`tools/record.scm` 在 time-machine 下对 config.scm 与 home.scm 都打出「入口返回正确的配置记录。」。
3. 服务多重集逐名一致：`tools/svc-list.scm` 的排序输出在合并前后 diff 为空（COUNT 相同）。序列顺序允许变：文件内相对顺序保持，跨文件交错消失是合并的固有代价；用未排序输出 diff 核对变化量符合预期（实证量级：system 约 20 处换位、home 个位数）。
4. 条目注释在位：用 guix-center 打开仓库，原 define 的散文在各行尾 ? 里，数量级参考：真实迁移合并后 81/728 个条目带注释。

### 实证的坑

1. 括号读取按 data children（跳过空白与注释节点）取子节点：`(define` 与名字之间的 whitespace 节点让裸索引取错，工具内已修，手写脚本同样适用。
2. 条目注释与分组横幅曾共用语法导致二义：普通注释被渲染成组标签糊满卡片。规则定为第八节第 3 条后，合并产生的注释不会误当分节；想要分节效果主动写装饰横幅。
3. 重缩进按列差平移：条目从原列搬到目标列时后续行按 delta 加减空格，column 对齐的手排版会破相但语义无关。接受这个噪音，逐行手修对齐的收益配不上审阅成本。
4. append 目标的插入位置：append 末参数本身是 `(list …)` 时扩它，否则在 append 末尾新起一个 `(list …)` 包裹——后者保持原装配序列逐字不变，扩既有 list 会把条目插到该参数原有内容之后、append 后续参数之前。
5. blame 行龄是引入时间的近似不是事实：行被编辑过就记成编辑时间。按引入时间排序的口径照此理解，行龄相同的条目保持原相对顺序。

## 七、迁移后的交接

- 告诉用户停止使用 tangle/blue 工作流：真源已是 modules 拆分后的 Scheme 文件，org 只作历史档案。
- 用 guix-center 打开仓库验证：包集合数量、服务字段数、toggles 数应该符合预期（内核参数不再算包、shepherd 字段可编辑）。
- 仓库里留 `docs/design/STRUCTURE.md` 的副本作为结构契约，后续新增实体按它归位。
