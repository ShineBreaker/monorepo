# 迁移工具清单

按 SKILL.md 的章节索引使用，本表只做调用形速查。

| 工具 | 用途 | 调用 |
|---|---|---|
| `dump_exports_gen.py` | 生成 dump_exports.scm（G2 导出表转储） | `python3 dump_exports_gen.py <仓库根>`，然后 `guix time-machine -C <lock> -- repl < dump_exports.scm` |
| `gen_imports.py` | G2 符号归因生成导入 | 见 SKILL.md 第四节 |
| `normalize-doc-comments.py` | 多行 define 注释收敛为两行契约 | `--check` 干跑，不带则写入（第八节） |
| `record.scm` | 入口求值验收 | `guix time-machine -C <lock> -- repl -q -- record.scm system <config.scm>`（kind 为 system/home） |
| `svc-list.scm` | 服务多重集与序列验收 | `guix time-machine -C <lock> -- repl -q -- svc-list.scm system <config.scm>` 排序输出对比多重集；追加 `raw` 参数输出装配顺序对比序列（第九节验收第 3 条） |

`mergedefines` 不在此目录：它是 Go 程序、依赖 guix-center 的 sexp 解析器，在 guix-center 仓库 `go build ./cmd/mergedefines` 使用，`-sample` 打印规格样本。
