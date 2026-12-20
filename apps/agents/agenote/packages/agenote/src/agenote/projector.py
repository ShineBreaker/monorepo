# SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
#
# SPDX-License-Identifier: LicenseRef-MITNC-1.0
"""agenote.projector — N3 export 投影器：SSOT→宿主聚合投影（单向派生物）。

zcode/claude 聚合 Markdown + codex/pi 建议清单 + hermes 待录入清单（§切分，
手动录入）+ reasonix 既有 slug 直写（per-entry，不动 MEMORY.md 索引）。
KB 外写入纪律：走 safeio._atomic_replace_bytes（与 atomic_write 同机制，
tmp+rename，不留半文件）；导出状态与投影读改写由本模块持有 KB 锁，路径只来自
SCHEMA，不接受命令行任意路径。
"""

from __future__ import annotations

import hashlib
import json
import re
import socket
from pathlib import Path

from agenote import config
from agenote.core import today
from agenote.safeio import _atomic_replace_bytes, atomic_write, safe_read_text

AGGREGATE_NAME = "agenote-profile.md"
SUGGEST_NAME = "agenote-suggestions.md"
POINTER_MARK = "x-agenote-pointer"
MARKER_KEY = "x-agenote-projected"
EXPORT_STATE = ".memory-export.json"
# 冲突队列文件名单一来源是 memory_import.CONFLICTS_FILE（写入方），见 conflicts_path

TYPE_SECTIONS = (("U", "user"), ("F", "feedback"), ("P", "project"),
                 ("E", "environment"), ("R", "reference"))


def scan_secrets(text: str) -> list[str]:
    """扫正文命中类别（只回类别名，永不回值）。

    清单单一来源 core.SECRET_PATTERNS（与 import 门禁共用，C7 P2 合一）。
    """
    from agenote.core import scan_secret_categories

    return scan_secret_categories(text)


def content_hash(text: str) -> str:
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def machine_key() -> str:
    """E 类事件驱动重验的机器键：配置 machine_key 为空则取 hostname。"""
    return str(config.get("memories", "machine_key") or socket.gethostname())


def _truthy(val: object) -> bool:
    if isinstance(val, bool):
        return val
    return str(val).strip().lower() not in ("", "0", "false", "no", "off")


def target_dirs() -> dict[str, Path]:
    """非空 [memories.targets] 投影根（空 = 该目标不投影）。"""
    out: dict[str, Path] = {}
    for key, name in (("zcode_dir", "zcode"), ("claude_dir", "claude"),
                      ("codex_suggest_dir", "codex"), ("reasonix_dir", "reasonix"),
                      ("pi_suggest_dir", "pi"), ("hermes_suggest_dir", "hermes")):
        raw = str(config.get("memories.targets", key) or "").strip()
        if raw:
            out[name] = config.get_path("memories.targets", key)
    return out


def export_target_prefixes() -> list[str]:
    """N2 回声排除共用口径：targets 任一非空前缀匹配即跳过（import 侧复用本函数）。

    realpath 归一后比对（C7 P0）：config 里的路径拼写/symlink 与源侧实际
    路径不一致时，裸字符串前缀会静默失配导致自家投影被 ingest。
    """
    return [str(p.resolve()) for p in target_dirs().values()]


def has_projection_marker(text: str) -> bool:
    """内容自识别：命中任一 agenote 投影 marker（聚合 frontmatter / 指针行 / reasonix 尾注）。

    import 侧消费（P0 双保险的第二道）：前缀排除因 targets 重配失灵时，
    投影文件靠自身 marker 仍可被拒收，避免投影被当新事实递归 ingest。
    """
    return MARKER_KEY in text or POINTER_MARK in text


def state_path(ctx) -> Path:
    base = getattr(ctx, "root", None) or ctx.memory_org.parent
    return Path(base) / EXPORT_STATE


def conflicts_path(ctx) -> Path:
    """冲突队列路径（N2 落盘，N4 只读列出；缺失即无冲突）。

    文件名单一来源 memory_import.CONFLICTS_FILE（import 是写入方，C7 合一）。
    """
    from agenote.memory_import import CONFLICTS_FILE  # lazy：memory_import 亦 lazy 引本模块

    base = getattr(ctx, "root", None) or ctx.memory_org.parent
    return Path(base) / CONFLICTS_FILE


def load_export_state(ctx) -> dict:
    p = state_path(ctx)
    if not p.exists():
        return {}
    try:
        return json.loads(p.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}


def _marker_of(text: str) -> str:
    """提取投影 marker 的 content hash（hex）；缺失返回 ""。"""
    m = re.search(rf"{re.escape(MARKER_KEY)}:\s*([0-9a-f]+)", text)
    return m.group(1) if m else ""


def _read_target(path: Path) -> str | None:
    """S8 受控读目标聚合文件；缺失返回 None。"""
    if not path.exists():
        return None
    return safe_read_text(path)


def _write_if_changed(path: Path, text: str) -> bool:
    """字节相同不重写（幂等）；KB 外路径。返回是否写入。"""
    if path.exists():
        try:
            if path.read_bytes() == text.encode("utf-8"):
                return False
        except OSError:
            pass
    _atomic_replace_bytes(path, text.encode("utf-8"))
    return True


def _stale_days() -> int:
    try:
        return max(0, int(str(config.get("memories", "export_stale_days"))))
    except (TypeError, ValueError):
        return 30


def _entry_stale(entry: dict) -> bool:
    """统一时效口径（VALIDATED_AT → UPDATED → CREATED），见 memory.entry_freshness_tag。"""
    from agenote.memory import entry_freshness_tag  # lazy：memory 侧亦 lazy 引本模块

    return bool(entry_freshness_tag(entry["props"], _stale_days()))


def _select_entries(args, entries: list[dict]) -> list[dict]:
    """默认全量 active（deprecated 节除外）；U 全投，P 无 --project 时排除。

    kind=index 的行（项目索引/PATH 指针）不投影：指针不是事实，
    投出去会被宿主当记忆事实读（设计 P2：索引行当事实投影）。
    :SENSITIVITY: 非空的条目不离开 SSOT（与 context._load_entries 同口径）；
    任意类型带 :PROJECT: 分区键的条目仅在 --project 命中其键时投影——
    分区隔离不按类型豁免（import 会把源侧 projects/<slug> 落到非 P 条目）。
    """
    from agenote.memory import project_key_matches  # lazy：与 memory 互引同因

    want_type = getattr(args, "type", None)
    want_scope = getattr(args, "scope", None)
    want_project = getattr(args, "project", None)
    # --project 传路径时只取末段名比对（CLI 复用 IDENTIFIER 参数）
    if want_project and "/" in str(want_project):
        want_project = Path(str(want_project)).name
    rows = []
    for e in entries:
        if e["section"].lower() == "deprecated":
            continue
        if e["kind"] == "index":
            continue
        if (e["props"].get("SENSITIVITY") or "").strip():
            continue
        if want_type and e["type"] != want_type:
            continue
        scope = (e["props"].get("SCOPE") or "").strip().lower()
        if want_scope and scope != str(want_scope).lower():
            continue
        proj_key = (e["props"].get("PROJECT") or "").strip()
        if e["type"] == "P":
            if not want_project:
                continue
            hit = (project_key_matches(proj_key, want_project)
                   or e["id"] == want_project
                   or str(want_project) in e["title"])
            if not hit:
                continue
        elif proj_key:
            # 非 P 的分区键条目：只在显式命中时投影（无 --project 一律不出）
            if not want_project or not project_key_matches(proj_key, want_project):
                continue
        rows.append(e)
    return rows


def _entry_lines(e: dict) -> list[str]:
    """聚合条目渲染（build_profile 与 reasonix 直写共用）。"""
    line = f"- ** {e['id']} {e['title']}".rstrip()
    if _entry_stale(e):
        line += " (unverified)"
    out = [line]
    if e["hook"]:
        out.append(f"  # {e['hook']}")
    return out


def build_profile(entries: list[dict]) -> str:
    """聚合投影：frontmatter（含 marker）+ 按类型分节（标题+钩子索引级投影，正文留 SSOT）。"""
    first = entries[0] if entries else None
    desc = (first["hook"] or first["title"]) if first else "agenote SSOT 投影"
    by_type: dict[str, list[dict]] = {}
    for e in entries:
        by_type.setdefault(e["type"] or "?", []).append(e)
    parts = []
    for short, sec in TYPE_SECTIONS:
        rows = by_type.get(short, [])
        if not rows:
            continue
        parts.append(f"\n## {sec}\n")
        for e in rows:
            parts.extend(_entry_lines(e))
    # 未知类型兜底一节（不静默丢条目）
    rest = [e for t, es in by_type.items()
            for e in es if t not in {s for s, _ in TYPE_SECTIONS}]
    if rest:
        parts.append("\n## misc\n")
        for e in rest:
            parts.extend(_entry_lines(e))
    body = "\n".join(parts).rstrip() + "\n" if parts else "(空)\n"
    # 无生成日期戳（C7 P2）：带日期则跨天必重写，对有 git baseline 的宿主目录
    # 产生每日噪声 diff，与「幂等重生成」不符；投影新鲜度看条目自身时效标记
    marker = content_hash(body)
    head = (f"---\nname: agenote-profile\ndescription: {desc[:120]}\n"
            f"type: project\n{MARKER_KEY}: {marker}\n---\n"
            f"# agenote memories（SSOT 派生物：宿主请勿直接改，下轮 export 覆盖）\n")
    return head + body


def build_suggestions(entries: list[dict]) -> str:
    """codex 建议清单：只出清单不直写其记忆树（git baseline + 整合代理归宿主）。"""
    lines = [f"# agenote 记忆建议清单（{today()} 生成，需人工应用）\n"]
    for short, sec in TYPE_SECTIONS:
        rows = [e for e in entries if e["type"] == short]
        if not rows:
            continue
        lines.append(f"\n## {sec}\n")
        for e in rows:
            lines.append(f"- ** {e['id']} {e['title']}".rstrip()
                         + (f" — {e['hook']}" if e["hook"] else ""))
    return "\n".join(lines).rstrip() + "\n"


def build_hermes_suggest(entries: list[dict]) -> str:
    """hermes 待录入清单：禁直写 memories/*.md，只出 §切分文本手动录入。

    每条一节（§ 行分隔），首句为 40 字内摘要，正文禁 § 字符。
    """
    head = (f"# agenote hermes 待录入清单（{today()} 生成，需经 memory 工具手动录入）\n"
            f"# 路由：U→USER.md（user memory），F/P/E/R→MEMORY.md（memory）；"
            f"正文已剔除切分符\n")
    blocks = []
    for e in entries:
        first = (e["hook"] or e["title"])[:40].replace("§", "")
        body = "\n".join([f"- ** {e['id']} {e['title']}".rstrip()]
                         + ([f"  # {e['hook']}"] if e["hook"] else [])).replace("§", "")
        blocks.append(f"{first}\n{body}")
    return head + "\n§\n".join(blocks).rstrip() + "\n" if blocks else head + "(空)\n"


REASONIX_TYPE_WORDS = {"U": "user", "F": "feedback", "P": "project",
                       "E": "environment", "R": "reference"}


def build_reasonix_entry(e: dict) -> str:
    """reasonix per-entry 直写文件：frontmatter 贴近原生键名，id/revision 留空注来源。"""
    body = "\n".join(_entry_lines(e))
    # 正文禁首行超长（读侧标题启发式截断）：首行兜底截断
    lines = body.split("\n")
    lines[0] = lines[0][:120]
    body = "\n".join(lines)
    marker = content_hash(e["id"] + body)
    head = (f"---\nname: agenote-{e['id']}\ntitle: {e['title'][:120]}\n"
            f"description: {(e['hook'] or e['title'])[:120]}\n"
            f"id: \"\"  # SSOT id 见正文（agenote 投影，宿主请勿直接改）\n"
            f"revision: \"\"  # 同上\n"
            f"metadata:\n  type: {REASONIX_TYPE_WORDS.get(e['type'], 'reference')}\n---\n")
    tail = f"\n<!-- {MARKER_KEY}: {marker}（agenote SSOT 投影） -->\n"
    return head + body + tail


def _reasonix_drift(path: Path, entry_id: str) -> str:
    """reasonix 投影自证漂移检测（§4.2 T6：宿主对投影的修改只触发漂移报告）。

    marker 记录投影时的 content_hash(id+body)：现存文件正文与自身 marker
    不符即宿主动过（设计 P2：此前 marker 只当布尔用，宿主改写被静默覆写）。
    返回 ""（自洽，可安全覆写/清理）、「非投影文件」或漂移说明。
    """
    cur = _read_target(path)
    if cur is None:
        return ""
    stored = _marker_of(cur)
    if not stored:
        return "非投影文件"
    m = re.search(r"\n---\n", cur)
    body = cur[m.end():] if m else cur
    body = re.sub(rf"<!-- {re.escape(MARKER_KEY)}:.*?-->\s*$", "", body, flags=re.DOTALL)
    return "" if content_hash(entry_id + body.rstrip("\n")) == stored else "宿主已修改投影内容"


def _reasonix_slugs(root: Path) -> list[str]:
    """枚举 reasonix 根下既有 project slug（只读既有目录，绝不新建）。"""
    proot = root / "projects"
    if not proot.is_dir():
        return []
    return sorted(p.parent.name for p in proot.glob("*/memory") if p.is_dir())


def _sync_pointer(index_path: Path, aggregate: str = AGGREGATE_NAME) -> bool:
    """宿主索引单行指针追加/更新（幂等；只动 marker 行，不碰宿主正文）。"""
    line = f"- [agenote-profile]({aggregate}) <!-- {POINTER_MARK} -->"
    if not index_path.exists():
        _atomic_replace_bytes(index_path, (line + "\n").encode("utf-8"))
        return True
    try:
        cur = safe_read_text(index_path)
    except OSError:
        return False
    lines = cur.split("\n")
    for i, ln in enumerate(lines):
        if POINTER_MARK in ln:
            if ln.strip() == line:
                return False
            lines[i] = line
            break
    else:
        lines.append(line)
    _atomic_replace_bytes(index_path, "\n".join(lines).encode("utf-8"))
    return True


def cmd_export(args, ctx=None) -> None:
    """`memory --export`：幂等投影 + 漂移检测 + 双道闸。

    不持 CLI 外层全局锁，避免 dispatch 与 projector 重复加锁；状态文件
    `.memory-export.json` 的读改写由本函数持有 KB 独占锁。
    """
    from agenote import memory as _mem  # lazy：memory 侧同样 lazy，避免成环
    from agenote.safeio import kb_lock

    ctx = ctx or _mem.default_context()
    with kb_lock(state_path(ctx).parent / ".agenote.lock"):
        if not ctx.memory_org.exists():
            print("(记忆文件不存在)")
            return
        # CLI 负责完整 KBContext 的骨架自愈；这里允许测试/宿主传入只含
        # memory_org/root 的轻量 context，因此只创建投影所需的根目录。
        state_path(ctx).parent.mkdir(parents=True, exist_ok=True)
        _export_locked(args, ctx, _mem)


def _export_locked(args, ctx, _mem) -> None:
    entries = _select_entries(args, _mem._iter_memory_entries(
        _mem._read_memory_org_text(ctx)))
    profile = build_profile(entries)
    if _truthy(config.get("memories", "secret_scan_enabled")):
        hits = scan_secrets(profile)
        if hits:
            _mem.die(f"export 被 secret 门禁拦截: {', '.join(hits)}（只记类别不记值）")

    state = load_export_state(ctx)
    rec_targets: dict = state.get("targets", {})
    mk = machine_key()
    if state.get("machine_key") and state["machine_key"] != mk:
        print(f"[!] machine_key 变更 {state['machine_key']} → {mk}："
              f"SCOPE=machine 的 E 条目待重验（N5 --revalidate 接管）")
    targets = target_dirs()
    if not targets:
        print("(未配置 [memories.targets]，无投影目标)")
    for name, root in targets.items():
        if name in ("codex", "pi"):
            path = root / SUGGEST_NAME
            text = build_suggestions(entries)
            wrote = _write_if_changed(path, text)
            print(f"{name} 建议清单 → {path}（{'已更新' if wrote else '无变化跳过'}）")
            if wrote:
                rec_targets[name] = {"path": str(path),
                                     "content_hash": content_hash(text)}
            continue
        if name == "hermes":
            path = root / SUGGEST_NAME
            text = build_hermes_suggest(entries)
            wrote = _write_if_changed(path, text)
            print(f"hermes 待录入清单 → {path}（{'已更新' if wrote else '无变化跳过'}）")
            if wrote:
                rec_targets[name] = {"path": str(path),
                                     "content_hash": content_hash(text)}
            continue
        if name == "reasonix":
            slug = getattr(args, "project", None)
            if slug and "/" in str(slug):
                slug = Path(str(slug)).name
            slugs = _reasonix_slugs(root)
            if not slug or slug not in slugs:
                _mem.die(f"reasonix 直写需 --project 指定既有 slug"
                         f"（既有：{', '.join(slugs) if slugs else '无'}）")
            memdir = root / "projects" / slug / "memory"
            n = removed = 0
            current: set[str] = set()
            for e in entries:
                path = memdir / f"agenote-{e['id']}.md"
                current.add(path.name)
                text = build_reasonix_entry(e)
                if path.exists():
                    drift = _reasonix_drift(path, e["id"])
                    if drift == "非投影文件":
                        print(f"[!] reasonix → {path} 存在非投影文件，本次不覆盖")
                        continue
                    if drift:
                        print(f"[!] reasonix → {path} 漂移：{drift}，"
                              f"本次不覆盖（走 import 重新裁决）")
                        continue
                if _write_if_changed(path, text):
                    n += 1
            # 陈旧投影清理：条目已离开投影集的自洽投影从宿主目录移除，
            # 不再让宿主继续读到已被裁决取代的事实；宿主动过的不自动删。
            for path in sorted(memdir.glob("agenote-*.md")):
                if path.name in current:
                    continue
                drift = _reasonix_drift(path, path.stem[len("agenote-"):])
                if drift == "":
                    path.unlink()
                    removed += 1
                    print(f"[clean] 移除陈旧投影 {path.name}（条目已不在投影集）")
                elif drift != "非投影文件":
                    print(f"[!] reasonix → {path} 漂移，不自动清理（走 import 重新裁决）")
            print(f"reasonix → {memdir}（{n} 个条目更新，{removed} 个陈旧投影清理）")
            rec_targets[name] = {"path": str(memdir), "content_hash": content_hash(profile)}
            continue
        path = root / AGGREGATE_NAME
        cur = _read_target(path)
        if cur is not None and cur == profile:
            print(f"{name} → {path}（无变化跳过）")
        elif cur is None:
            _atomic_replace_bytes(path, profile.encode("utf-8"))
            _sync_pointer(root / "MEMORY.md")
            print(f"{name} → {path}（新建）")
            rec_targets[name] = {"path": str(path), "content_hash": content_hash(profile)}
        else:
            # 漂移检测：文件整体 hash ≠ 上次投影记录 → 宿主改过，不覆盖
            rec_hash = rec_targets.get(name, {}).get("content_hash", "")
            if rec_hash and content_hash(cur) != rec_hash:
                print(f"[!] {name} → {path} 漂移：宿主已改聚合文件，"
                      f"本次不覆盖（走 import 重新裁决）")
            elif not rec_hash and not _marker_of(cur):
                print(f"[!] {name} → {path} 漂移：目标存在非投影文件，"
                      f"本次不覆盖（走 import 重新裁决）")
            else:  # 记录丢失但 marker 自证是旧投影，或 hash 一致 → 宿主未动
                _atomic_replace_bytes(path, profile.encode("utf-8"))
                _sync_pointer(root / "MEMORY.md")
                print(f"{name} → {path}（已更新）")
                rec_targets[name] = {"path": str(path), "content_hash": content_hash(profile)}
    state["targets"] = rec_targets
    state["machine_key"] = mk
    state["exported_at"] = today()
    atomic_write(state_path(ctx), json.dumps(state, ensure_ascii=False, indent=1) + "\n")
