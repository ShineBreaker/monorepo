# M1 集成里程碑（2026-12-04）

五个并行任务（W1 sexp / W2 exec+priv / W3 catalog+guixstate / W4 config+bundle / W5 deploy / W8 packaging）全部合入 main，app 层已接线，窗口接真机数据运行。

## 已验证（命令与输出）

| 验证              | 命令                                | 结果                                                                                                                                     |
| ----------------- | ----------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------- |
| 全量构建          | `go build ./...`                    | 无输出                                                                                                                                   |
| 静态检查          | `go vet ./...` `go tool mygo vet .` | 无输出                                                                                                                                   |
| 单元测试          | `CGO_ENABLED=0 go test ./...`       | 9 包全 ok（含 race）                                                                                                                     |
| 状态采集          | 探针测试                            | 系统 20 代 / Home 41 代 / 6 频道 / 190.7 GB / 0.72s                                                                                      |
| 端到端写路径      | `go test ./internal/app/`           | 暂存→原子写→重读闭环、外部修改拒绝、pending diff                                                                                         |
| 密码框状态机      | `go test -race -run TestPassword`   | 往返与取消路径通过                                                                                                                       |
| 窗口真机截图      | grim + niri                         | 部署页真数据（第 831 代、Linux-Cachyos 7.3.5-2、三频道哈希）、历史页 20 代、待应用页 diff 对照真机 2173 行配置、软件页集合与已装版本标注 |
| bundle 保真（W4） | derivation 对比                     | load 与 bundle 同为 `/gnu/store/d2hs457n5mpjqfvprw59yc2hirn2xyby-system.drv`                                                             |
| Guix 包构建（W8） | `guix build -f guix.scm`            | 产物含 wrapper/助手/policy/desktop/图标，最小环境可开窗                                                                                  |

## 未验证（需用户人工）

1. **IME**：文件页编辑器与搜索框的 fcitx5 中文输入（mygo 原生 UI 官方称支持 IME，但未经本机确认）。
2. **polkit 真实链路**：点"应用更改"时 nosdshell 的认证代理是否弹出指纹/密码框；sudo 兜底密码框的交互。
3. **真实 reconfigure**：尚未对真机执行过应用（冒烟只到 diff 与 build 白名单校验）。
4. **软件页目录搜索**： toys.whereis.social 在线搜索的界面流程（链路已通，未在窗口里点过）。

## 已知问题（按优先级）

1. 软件页集合卡片的「;; 分类」分组标签与条目渲染拥挤（排版需打磨）。
2. 应用点"应用更改"会先自动写入暂存——写入本身正确，但"应用"与"写入"两个动作在界面上尚未分离（SPEC 要求暂存区有独立的写入按钮）。
3. 世代对比按钮已接线 `GenerationDiff`，但回滚按钮的确认对话框未做。
4. 文件监视（外部修改自动提示）未实现，目前只在写入时检测冲突。
5. 落点对话框已接线但未经点击验证；`Settings` 页各项设置写入未全部接线。
6. Wayland app id 为 `.guix-center-real`（W8 报告，wrapper 形态所致，待裁决）。
7. 测试中有条件轮询用的 wall-clock 超时（违反项目"不写 wall-clock 等待"的精神，是带超时的条件等待，非盲目 sleep）。

## 正在进行

- W7 集成打磨（worker pi）：bootloader 枚举、说明书生成器、gitignore 建议 Issue、修剪独立步骤、herd/locate 裁决记录。
