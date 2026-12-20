# SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
#
# SPDX-License-Identifier: LicenseRef-MITNC-1.0

"""agenote lint — 知识库格式与语义校验（纯检查器）。

与 format 的分工：
  - format（agenote.orgfmt）：执行可安全自动化的格式化（属性对齐、block 大小写、
    空行、表格、MD→Org、标记间距），默认直接写盘。
  - lint（本模块）：报告**全部**问题——格式问题（调 format_org 做 diff）+
    语义问题（枚举漂移、缺失字段、fingerprint 字段数、卡片骨架）。
    语义问题需要人工判断或破坏性改动，不自动修。

命令形态：
  - agenote lint            报告格式 + 语义问题
  - agenote lint --fix      只自动修可安全自动化的（= 调 format_org）
  - agenote lint --check    报告 + 退出码 1=有问题 / 0=干净（CI/pre-commit 用）
"""

import argparse
import json
import os
import re
import sys
from pathlib import Path

from agenote.core import (
    VALID_OWNERS,
    VALID_ENTRY_TYPES,
    DEFAULT_CATEGORY,
    DEFAULT_OWNER,
    DEFAULT_TYPE,
    build_fingerprint_line,
    die,
    default_context,
)
from agenote.index import formal_types
from agenote.orgserde import (
    parse_org_prop,
)
from agenote.orgfmt import format_org


# ═══════════════════════════════════════════════════════════════════════════════
# lint 命令 — 格式 + 语义校验
# ═══════════════════════════════════════════════════════════════════════════════


def cmd_lint(args: argparse.Namespace, ctx=None) -> None:
    """检查卡片格式 + 语义问题，可选自动修复格式问题。

    格式问题：调 format_org(text, strict=True) 做 diff，报告所有变更。
    语义问题：枚举漂移、缺失字段、fingerprint 字段数、卡片骨架章节缺失。
    --fix 只修格式问题（= format），语义问题始终只报告。
    --check 有问题退 1、无问题退 0——二值化：问题数走 stdout，退出码只表达
    成败（旧版退问题数，127 与 shell 的 command-not-found 撞码，工具侧误判）。
    --json 输出分类结构化报告（agent 可消费、可差分），与 --fix/--check 可并存。
    """
    ctx = ctx or default_context()
    target_files = args.files
    if not target_files:
        target_files = sorted(
            f for f in ctx.experiences.rglob("*.org") if not f.is_symlink()
        )
        target_files = [str(p) for p in target_files]

    if not target_files:
        die("未找到 .org 文件")

    total_issues = 0
    files_with_issues = 0
    report: dict[str, list[dict]] = {}
    formal = formal_types(ctx)

    for filepath in target_files:
        issues = _lint_file(filepath, do_fix=args.fix, formal_types=formal)
        if issues:
            total_issues += len(issues)
            files_with_issues += 1
            basename = os.path.basename(filepath)
            if not getattr(args, "json", False):
                print(f"\n{basename} ({len(issues)} 项):")
                for issue in issues:
                    print(issue)
            for category, message in issues:
                report.setdefault(category, []).append(
                    {"file": basename, "reason": message.strip()}
                )

    if getattr(args, "json", False):
        category_counts = {k: len(v) for k, v in sorted(report.items())}
        print(
            json.dumps(
                {
                    "summary": {
                        "files_scanned": len(target_files),
                        "files_with_issues": files_with_issues,
                        "issues_found": total_issues,
                        "category_counts": category_counts,
                    },
                    **{k: v for k, v in sorted(report.items())},
                },
                ensure_ascii=False,
                indent=2,
            )
        )
    else:
        action_name = "修复" if args.fix else "检查"
        print(
            f"\n{action_name}完成: {files_with_issues}/{len(target_files)} 个文件"
            f"有问题, 共 {total_issues} 处"
        )

    if args.check:
        sys.exit(1 if total_issues else 0)


def _lint_file(filepath: str, do_fix: bool, formal_types: set[str]) -> list[tuple[str, str]]:
    """检查（并可选修复格式问题）单个文件，返回 (分类, 描述) 列表。

    格式问题：do_fix=True 时调 format_org 写盘修复。
    语义问题：始终只报告（不自动修）。formal_types 由调用方按索引
    实时计算（种子 ∪ 非归档达晋升阈值），本函数不做 IO。
    """
    with open(filepath, "r", encoding="utf-8") as f:
        text = f.read()

    issues: list[tuple[str, str]] = []

    # ── 格式问题：调 format_org 做 diff ──
    new_text, fmt_changes = format_org(text, strict=True)
    if new_text == text:
        # 幂等守卫：format_org 多个 pass 的 changes 与实际文本变更脱钩
        # （省略号每轮重复命中、inline marker 对 CJK 边界反复插入），
        # 文本已收敛时不得再报 format issue，否则 lint --fix 每轮重改同一批文件
        fmt_changes = []
    if fmt_changes:
        # 去重格式变更说明（format_org 可能重复报告同类问题）
        seen = set()
        for ch in fmt_changes:
            key = ch.strip()
            if key not in seen:
                seen.add(key)
                issues.append(("format", ch))
    if do_fix and fmt_changes:
        # 写回校验：路径归一化，且仅写回 .org 文件（lint 的操作对象）
        target = Path(filepath).resolve()
        if target.suffix != ".org":
            issues.append(("format", f"跳过写回：非 .org 文件 ({filepath})"))
        else:
            # 用户显式指定的任意目标文件，保留直接写（atomic_write 仅限 KB 内）
            target.write_text(new_text, encoding="utf-8")

    # ── 语义问题（始终只报告，--fix 不修）──
    # 用原始 text 检查（语义问题不依赖格式化结果）
    issues += _check_semantic(text, formal_types)

    return issues


# ═══════════════════════════════════════════════════════════════════════════════
# 语义检查
# ═══════════════════════════════════════════════════════════════════════════════

# fingerprint 行字段数应为 5：:cat:type:owner:tech:entry::
# 即 :END: 后的 :...:: 行，去掉首尾 : 和 :: 后按 : 拆分应得 5 段
_FINGERPRINT_LINE = re.compile(r"^:([^:\s][^:]*(:[^:]+)*?)::\s*$")

# 标准卡片骨架章节（** 二级标题），缺失时提示（信息性，非错误）
_STANDARD_SECTIONS = [
    "** 难点与坑点 :difficulties:",
    "** 经验教训 :lessons:",
    "** AI 建议 :ai_notes:",
]


def _check_semantic(text: str, formal_types: set[str]) -> list[tuple[str, str]]:
    """检查 agenote 卡片语义问题（不自动修，只报告），返回 (分类, 描述) 列表。

    分类：missing_entry_type / enum_drift / fingerprint / missing_sections
    formal_types：正式 type 集合（调用方按索引实时计算）
    """
    issues: list[tuple[str, str]] = []

    # 1. ENTRY_TYPE 缺失
    entry_type = parse_org_prop(text, "ENTRY_TYPE")
    if not entry_type:
        issues.append(
            ("missing_entry_type", "语义: 缺失 :ENTRY_TYPE: 字段（建议补 note/mistake/ascended）")
        )

    # 2. TYPE 枚举（正式集动态：种子 ∪ 索引非归档达晋升阈值）
    card_type = parse_org_prop(text, "TYPE")
    if card_type and card_type not in formal_types:
        issues.append(
            (
                "enum_drift",
                f"语义: :TYPE: {card_type} 不是正式 type"
                f"（正式: {sorted(formal_types)}；观察期 type 待聚拢，延续需 --force）",
            )
        )

    # 3. OWNER 枚举
    owner = parse_org_prop(text, "OWNER")
    if owner and owner not in VALID_OWNERS:
        issues.append(
            (
                "enum_drift",
                f"语义: :OWNER: {owner} 不在 VALID_OWNERS（{sorted(VALID_OWNERS)}）",
            )
        )

    # 4. ENTRY_TYPE 枚举（有值时校验）
    if entry_type and entry_type not in VALID_ENTRY_TYPES:
        issues.append(
            (
                "enum_drift",
                f"语义: :ENTRY_TYPE: {entry_type} 不在 VALID_ENTRY_TYPES"
                f"（{sorted(VALID_ENTRY_TYPES)}）",
            )
        )

    # 5. fingerprint 字段数
    fp_issue = _check_fingerprint_fields(text)
    if fp_issue:
        issues.append(("fingerprint", fp_issue))

    # 6. 标准骨架章节（信息性，只在卡片有正文时检查）
    if "** " in text:
        missing_sections = [s for s in _STANDARD_SECTIONS if s not in text]
        if missing_sections:
            issues.append(
                (
                    "missing_sections",
                    f"信息: 缺失标准章节 {missing_sections}（信息性，非必须）",
                )
            )

    return issues


def _check_fingerprint_fields(text: str) -> str | None:
    """校验 fingerprint 行与卡片属性推导出的一致（构建器为单一真相源）。

    格式由 `core.build_fingerprint_line` 定义：`:category:type:owner:tech:entry_type::`，
    其中 tech 与 category 相同、entry_type 为空时**按设计省略**——按固定 5 段校验会把
    这类合规卡片全部误报。这里改为按同一函数推导期望值再逐字比对。
    """
    lines = text.split("\n")
    # 找 :END: 后第一行
    end_idx = None
    for i, ln in enumerate(lines):
        if ln.strip() == ":END:":
            end_idx = i
            break
    if end_idx is None or end_idx + 1 >= len(lines):
        return None

    fp_line = lines[end_idx + 1]
    m = _FINGERPRINT_LINE.match(fp_line)
    if not m:
        return None  # 无 fingerprint 行（旧卡片），不报

    expected = build_fingerprint_line(
        parse_org_prop(text, "CATEGORY") or DEFAULT_CATEGORY,
        parse_org_prop(text, "TYPE") or DEFAULT_TYPE,
        parse_org_prop(text, "OWNER") or DEFAULT_OWNER,
        parse_org_prop(text, "TECH") or "",
        parse_org_prop(text, "ENTRY_TYPE") or "",
    )
    if fp_line.strip() != expected:
        return (
            f"  语义: fingerprint 行与卡片属性不一致（应为 {expected}）— {fp_line.strip()}"
        )
    return None


# ═══════════════════════════════════════════════════════════════════════════════
# 子命令: inbox — 快速捕获
# ═══════════════════════════════════════════════════════════════════════════════
