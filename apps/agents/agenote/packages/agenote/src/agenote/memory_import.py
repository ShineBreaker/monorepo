# SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
#
# SPDX-License-Identifier: LicenseRef-MITNC-1.0
"""agenote.memory_import — N2 `memory import` 摄取管道（聚合方向）。

七步：read（复用 memscan，已走 S8 safe_read）→ gate（secret 高置信前缀
子集 + is_noise_fact，命中只记类别不记值）→ echo（[memories.targets]
非空路径前缀下跳过）→ normalize（N1 模型映射，type 缺失启发式 + 标需
复核）→ dedupe（ORIGIN_ID 幂等跳过；标题 Jaccard ≥ 阈值 + 同 TYPE+SCOPE
→ suspected_dup）→ conflict（同 TYPE+SCOPE + 主题似 + body 异 → 冲突
队列，不自动写）→ write（atomic_write；锁由 CLI 层持有）。

语义裁决一律交 agent/人：CLI 只出结构化候选。
"""

from __future__ import annotations

import json
import re
from pathlib import Path

from agenote import config
from agenote.core import default_context, is_noise_fact, scan_secret_categories, today
from agenote.safeio import atomic_write, safe_read_text

CONFLICTS_FILE = ".memory-conflicts.json"

# gate：密钥类别单一清单在 core.SECRET_PATTERNS（与 export 门禁共用，C7 P2 合一）

_TYPE_WORDS = {
    "u": "U", "user": "U",
    "f": "F", "feedback": "F",
    "p": "P", "project": "P",
    "e": "E", "environment": "E",
    "r": "R", "reference": "R",
}
TYPE_TO_SECTION = {"U": "user", "F": "feedback", "P": "project", "E": "environment", "R": "reference"}
# SCOPE 口径单一来源 memory.SCOPE_FOR_TYPE（--add 与 import 同构）

# ponytail: 固定 body 相似阈值 0.5，配 SCHEMA 阈值调参若不够再进配置
_BODY_SIM_THRESHOLD = 0.5

_TOKEN_RE = re.compile(r"[A-Za-z0-9_]+|[\u4e00-\u9fff]", re.UNICODE)


def scan_secret(text: str) -> str:
    """返回命中的密钥类别名（首个）；无命中返回 ""（只记类别不记值）。"""
    cats = scan_secret_categories(text)
    return cats[0] if cats else ""


def jaccard(a: str, b: str) -> float:
    """标题/正文相似度：token 集合 Jaccard（CJK 按单字切分）。"""
    sa, sb = set(_TOKEN_RE.findall(a.lower())), set(_TOKEN_RE.findall(b.lower()))
    if not sa or not sb:
        return 0.0
    return len(sa & sb) / len(sa | sb)


def _echo_prefixes() -> list[Path]:
    """非空 [memories.targets] 路径（展开 ~ 与 XDG 占位符）。

    复用 projector.export_target_prefixes（N2 回声排除共用口径），
    不在此手抄键清单，免 targets 加键即漂移。
    """
    from agenote import projector  # lazy：projector 侧同样 lazy，避免成环

    return [Path(p) for p in projector.export_target_prefixes()]


def _is_echo(path: str, prefixes: list[Path]) -> bool:
    """realpath 归一后前缀比对（C7 P0）：symlink/拼写差异不再静默失配。"""
    try:
        p = Path(path).resolve()
    except OSError:
        p = Path(path)
    for t in prefixes:
        try:
            t = t.resolve()
        except OSError:
            pass
        if p == t or t in p.parents:
            return True
    return False


def _heuristic_type(title: str, body: str) -> tuple[str, bool]:
    """源无类型时的关键词启发式；返回 (TYPE, needs_review=True)。"""
    text = f"{title}\n{body}"
    if re.search(r"环境|machine|主机|Guix|guix|系统版本|内核", text):
        return "E", True
    if re.search(r"偏好|回复用|用户要求|习惯", text):
        return "U", True
    if re.search(r"参考|文档|手册|路径|命令速查", text):
        return "R", True
    if re.search(r"项目|project|提交前|构建", text):
        return "P", True
    return "F", True


def normalize(entry: dict) -> dict:
    """字段映射到 N1 模型。type 缺失时启发式 + needs_review。"""
    raw = (entry.get("type") or "").strip().lower()
    if raw in _TYPE_WORDS:
        mem_type, review = _TYPE_WORDS[raw], False
    else:
        mem_type, review = _heuristic_type(entry.get("name", ""), entry.get("body", ""))
    # lazy：memory 薄转发循环依赖，helpers 在调用时导入
    from agenote.memory import origin_id, project_slug_of, scope_for_type

    scope = scope_for_type(mem_type)

    # 幂等键用相对源根路径派生（C7 P1）：源根改名/搬家不再碎裂全部 ID
    rel = entry.get("rel") or entry.get("path", "")
    return {
        "source": entry.get("source", ""),
        "path": entry.get("path", ""),
        "title": entry.get("name", "") or "(untitled)",
        "body": entry.get("body", ""),
        "type": mem_type,
        "scope": scope,
        "needs_review": review,
        # 项目分区保留：memscan 提取的 projects/<slug> 落 :PROJECT:，
        # 否则导入后条目丢失宿主侧的项目隔离（context/export 永不命中）。
        "project": project_slug_of(entry),
        "origin_id": origin_id(entry.get("source", ""), rel, entry.get("name", "")),
    }


def _legacy_origin_id(entry: dict) -> str:
    """旧版绝对路径派生的幂等键。

    迁移过渡期双算兼容（C7 P1：新算法 miss 回退旧算法一个版本），
    供未跑 `memory --migrate` 的存量 KB 继续幂等；下版本随迁移命令一并移除。
    """
    from agenote.memory import origin_id_legacy

    return origin_id_legacy(entry.get("source", ""), entry.get("path", ""),
                            entry.get("name", ""))


def _existing_state(ctx) -> tuple[set[str], list[dict]]:
    """MEMORY.org 现有 ORIGIN_ID 集 + (TYPE/SCOPE/标题/正文) 候选比对表。

    deprecated 节是终态（已被裁决取代），不参与去重比对——否则终态条目
    永远拦截同主题新事实进 dup/conflict 队列（设计 P2）。
    """
    from agenote.memory import _iter_memory_entries, _read_memory_org_text

    if not ctx.memory_org.exists():
        return set(), []
    text = _read_memory_org_text(ctx)  # S8：MEMORY.org 统一走 safe_read 入口
    entries = [e for e in _iter_memory_entries(text)
               if e["section"].lower() != "deprecated"]
    origins = {e["props"].get("ORIGIN_ID", "") for e in entries} - {""}
    rows = [
        {"id": e["id"], "title": e["title"], "type": e["type"] or "",
         "scope": (e["props"].get("SCOPE") or "").strip().lower(),
         "body": _entry_body(text, e["id"])}
        for e in entries if e["kind"] == "entry"
    ]
    return origins, rows


def _entry_body(text: str, entry_id: str) -> str:
    """取 MEMORY.org 某条目正文（去 props/hook 行，供 conflict 比对）。"""
    from agenote.orgserde import is_memory_boundary

    lines = text.split("\n")
    start = next((i for i, ln in enumerate(lines)
                  if re.match(rf"^\*\*\s+{re.escape(entry_id)}(?:\s|$)", ln)), None)
    if start is None:
        return ""
    buf = []
    for ln in lines[start + 1:]:
        if is_memory_boundary(ln):
            break
        hm = re.match(r"\s*#\s?(.*)", ln)
        if hm and hm.group(1).strip():
            buf.append(hm.group(1).strip())  # 钩子行是条目摘要，纳入比对
            continue
        if re.match(r"\s*:\w+:", ln) or ln.strip() in (":PROPERTIES:", ":END:"):
            continue
        if ln.strip():
            buf.append(ln.strip())
    return "\n".join(buf)


def _conflicts_path(ctx) -> Path:
    return ctx.root / CONFLICTS_FILE


def load_conflicts(ctx) -> list[dict]:
    p = _conflicts_path(ctx)
    if not p.exists():
        return []
    try:
        data = json.loads(safe_read_text(p))
        return data if isinstance(data, list) else data.get("conflicts", [])
    except (OSError, ValueError):
        return []


def run_import(source: str = "all", dry_run: bool = False, ctx=None) -> dict:
    """执行七步摄取管道，返回五类清单报告。写盘经 atomic_write；锁由 CLI 持有。"""
    from agenote.memscan import scan_memories

    ctx = ctx or default_context()
    threshold = float(str(config.get("memories", "import_dedup_threshold")))
    _raw_secret = config.get("memories", "secret_scan_enabled")
    secret_on = _raw_secret if isinstance(_raw_secret, bool) else str(_raw_secret).lower() in ("1", "true", "yes")
    prefixes = _echo_prefixes()
    origins, existing = _existing_state(ctx)

    report: dict = {
        "source": source, "dry_run": dry_run,
        "imported": [], "skipped": [], "suspected_dup": [],
        "conflicted": [], "secret_blocked": [],
    }
    pending: list[dict] = []  # 待写候选
    queued: list[dict] = []  # 待写冲突队列项

    for entry in scan_memories(source).get("entries", []):
        title = entry.get("name", "") or "(untitled)"
        blob = f"{title}\n{entry.get('body', '')}"
        if secret_on and (cat := scan_secret(blob)):
            report["secret_blocked"].append({"title": title, "category": cat,
                                             "source": entry.get("source", "")})
            continue
        if is_noise_fact({"content": entry.get("body", ""), "title": title}):
            report["skipped"].append({"title": title, "reason": "noise"})
            continue
        # 回声双保险（P0）：路径前缀之外，内容自识别投影 marker 也拒收——
        # targets 重配/前缀失灵时，防止自家投影被 ingest 进 SSOT 后递归再投影。
        if entry.get("projected") or (prefixes and _is_echo(entry.get("path", ""), prefixes)):
            report["skipped"].append({"title": title, "reason": "echo"})
            continue
        cand = normalize(entry)
        legacy_id = _legacy_origin_id(entry)
        if cand["origin_id"] in origins or (legacy_id and legacy_id in origins):
            report["skipped"].append({"title": title, "reason": "origin_id"})
            continue
        # ⑤⑥：同 TYPE+SCOPE 下标题 Jaccard ≥ 阈值 → body 似为 dup，异为 conflict
        match = next((e for e in existing
                      if e["type"] == cand["type"] and e["scope"] == cand["scope"]
                      and jaccard(cand["title"], e["title"]) >= threshold), None)
        if match is None:
            match = next((e for e in pending
                          if e["type"] == cand["type"] and e["scope"] == cand["scope"]
                          and jaccard(cand["title"], e["title"]) >= threshold), None)
            if match is not None:
                match = {**match, "id": "(pending)"}
        if match is not None:
            item = {"title": title, "existing": match["id"], "source": cand["source"]}
            if jaccard(cand["body"], match.get("body", "")) >= _BODY_SIM_THRESHOLD:
                report["suspected_dup"].append(item)
            else:
                report["conflicted"].append(item)
                queued.append({"candidate": {k: cand[k] for k in
                                             ("source", "path", "title", "type", "scope", "origin_id")},
                               "existing": {"id": match["id"], "title": match["title"]},
                               "reason": "same type+scope, similar topic, different body",
                               "at": today()})
            continue
        pending.append(cand)
        origins.add(cand["origin_id"])
        existing.append({"id": "(new)", "title": cand["title"], "type": cand["type"],
                         "scope": cand["scope"], "body": cand["body"]})
        report["imported"].append({"title": title, "type": cand["type"],
                                   "scope": cand["scope"], "origin_id": cand["origin_id"],
                                   "project": cand["project"],
                                   "needs_review": cand["needs_review"]})

    if not dry_run:
        _write_entries(pending, ctx)
        if queued:
            all_q = load_conflicts(ctx) + queued
            atomic_write(_conflicts_path(ctx), json.dumps(all_q, ensure_ascii=False, indent=2) + "\n")
    return report


def _write_entries(cands: list[dict], ctx) -> None:
    """候选追加进 MEMORY.org 对应节（复用 N1 id/节定位逻辑）。

    属性契约（C7 P1）：ORIGIN_PATH 落盘供 N4 孤儿检测；E 条目补 MACHINE
    供 N5 切机批量重验——缺了这两项，import 产物在重验面上是盲区。
    """
    if not cands:
        return
    from agenote.core import _init_memory_template_for_ctx
    from agenote.memory import (
        _find_section_end, _next_memory_id, _parse_memory_sections,
        _read_memory_org_text, resolve_machine_key,
    )

    if not ctx.memory_org.exists():
        _init_memory_template_for_ctx(ctx)
    text = _read_memory_org_text(ctx)
    lines = text.split("\n")
    for cand in cands:
        sections = _parse_memory_sections("\n".join(lines))
        want = TYPE_TO_SECTION[cand["type"]]
        target = next((e for n, es in sections.items() if want in n.lower() for e in es), None)
        if target is not None:
            new_id = _next_memory_id(target[2], cand["type"])
            at = _find_section_end(lines, target[0])
        else:
            new_id, secs = f"{cand['type']}001", "\n".join(lines)
            lines = (secs + f"\n* {want}\n").split("\n")
            at = len(lines)
        extra = ""
        if cand["path"]:
            extra += f"   :ORIGIN_PATH: {cand['path']}\n"
        if cand["project"]:
            extra += f"   :PROJECT:  {cand['project']}\n"
        if cand["type"] == "E":
            extra += f"   :MACHINE:  {resolve_machine_key()}\n"
        if cand["needs_review"]:
            # 启发式判型落盘（C7 P2）：报告丢失后条目仍可与确认判型区分
            extra += "   :NEEDS_REVIEW: true\n"
        block = (f"\n** {new_id} {cand['title']}\n   :PROPERTIES:\n"
                 f"   :CREATED:  [{today()}]\n   :UPDATED:  [{today()}]\n"
                 f"   :TYPE:     {cand['type']}\n   :SCOPE:    {cand['scope']}\n"
                 f"   :ORIGIN_ID: {cand['origin_id']}\n"
                 f"   :ORIGIN_AGENT: {cand['source']}\n{extra}   :END:\n")
        if cand["body"].strip():
            # 逐行缩进：body 只缩进首行时，源侧 markdown 的 `* `/`** ` 行
            # 裸写进 org 会被解析成伪顶级节/伪条目，污染 SSOT 并经 export 外流
            block += "\n".join(
                (f"   {ln}" if ln.strip() else "") for ln in cand["body"].strip().splitlines()
            ) + "\n"
        # block 必须按行展开插入：_parse_memory_sections 返回的 target 行号
        # 是 join 后文本行坐标，只有列表元素与文本行一一对应时 _find_section_end
        # 的扫描才不错位——整块作为单元素 insert 会让同节第 2 条起全部尾插
        # 到错误节（并因节文本不含已插条目而 ID 重复）。
        lines[at:at] = block.rstrip("\n").split("\n")
    atomic_write(ctx.memory_org, "\n".join(lines))
