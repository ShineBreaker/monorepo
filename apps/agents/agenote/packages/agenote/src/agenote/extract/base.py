# SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
#
# SPDX-License-Identifier: LicenseRef-MITNC-1.0
"""agenote.extract.base — cross-agent extraction framework.

框架职责（adapter 无需再实现）：
  - SQLite session/message/part → Turn 的通用解析（iter_turns_sqlite）
  - user→assistant 配对状态机 + ReconciledFact 构造（pair_turns）
  - 打开 DB / 遍历 session / 收集 errors 的通用壳（run_sqlite_extractor）
  - source 注册中心（SOURCES / register）与跨 agent 编排（run_extract）

Hermes 的内置 `MEMORY.md` / `USER.md` 不进入本模块；它由 `scan-memories` 单独只读扫描。

每个 source 的 adapter 只需提供差异部分：
  - db 路径、source 名、weight
  - categorize(session) 启发式（zcode 比 opencode 多一个 "config" 类别）
  - （可选）trace_session

ReconciledFact 定义在 agenote.extract.models（零依赖纯 dataclass 模块），
adapter/framework/reconcile 三方共享；reconcile.py re-export 保持旧路径兼容。
"""

from __future__ import annotations

import json
from collections.abc import Callable, Iterator
from dataclasses import dataclass
from datetime import datetime, timedelta
from pathlib import Path
from typing import Any

from agenote import config
from agenote.core import CONVERSATIONS_ROOT, PublicError, safe_error_message
from agenote.extract.models import ReconciledFact
from agenote.safeio import atomic_write, path_in_kb, restore_text_files

# 索引层截断链与默认 trust（config [extract] / [weights] 覆盖）。
# trunc_user/trunc_assistant 是 dream trace「回查不截断」设计的前提，勿轻易改小。
TRUNC_USER = int(config.get("extract", "trunc_user"))
TRUNC_ASSISTANT = int(config.get("extract", "trunc_assistant"))
TRUNC_REASONING = int(config.get("extract", "trunc_reasoning"))
TRUNC_TOOL_INPUT = int(config.get("extract", "trunc_tool_input"))
TRUNC_TOOL_RESULT = int(config.get("extract", "trunc_tool_result"))
DEFAULT_TRUST = float(config.get("weights", "default_trust"))
FALLBACK_TITLE_MAX = 80  # session 标题兜底截断（展示层，不进配置）
EXTRACT_LIMIT = int(config.get("extract", "limit"))  # 每源抽取上限（0 = 不限）
DATE_OFFSET_DAYS = int(config.get("extract", "date_offset_days"))  # 默认抽取偏移（1 = 昨天）


class UnknownSourceError(PublicError):
    """用户请求了 adapter registry 中不存在的 source。"""


class AdapterMessage(str):
    """adapter 明确标记为可公开展示的消息。"""


class AdapterSkip(AdapterMessage):
    """adapter 标记「源未安装 / 数据不存在」的预期 skip 状态。

    与真实错误（解析失败、DB 损坏）的本质区别：skip 是部分安装机器上的
    正常状态，编排层（run_extract / reconcile）不把它计入失败，
    不阻塞整批发布；报告中以 ``[skip]`` 前缀呈现。
    """


def safe_adapter_error(error: object, *, source: str | None = None) -> str:
    """把 adapter 返回的异常或错误字符串收敛为可公开的诊断摘要。"""
    if isinstance(error, BaseException):
        text = safe_error_message(error)
    elif isinstance(error, PublicError):
        text = str(error)
    elif isinstance(error, AdapterMessage):
        text = str(error)
    elif isinstance(error, str):
        # adapter 自产的 str 是它主动给出的错误描述，原样透传；
        # 编造「Exception」类型字样只会误导诊断。
        text = error
    else:
        # 未知对象类型维持稳定摘要，防泄漏也不虚构类型。
        text = "adapter 内部错误"
    if source and not text.startswith(f"{source}:"):
        return f"{source}: {text}"
    return text


# ═══════════════════════════════════════════════════════════════════════════════
# 数据模型
# ═══════════════════════════════════════════════════════════════════════════════


@dataclass
class Turn:
    """抽取器处理的最小单位 — user 或 assistant 的一回合（见 CONTEXT.md "turn"）。"""

    role: str  # "user" | "assistant"
    text: str  # 合并后的正文（parts 解析 + 格式化）
    timestamp: str  # 原始时间戳（ISO 8601 / epoch），空串 = 未知
    native_id: str  # 源系统 message id
    session: dict[str, Any]  # 当前 session 元数据（id/title/directory）


# ═══════════════════════════════════════════════════════════════════════════════
# framework 核心：配对状态机 + ReconciledFact 构造
# ═══════════════════════════════════════════════════════════════════════════════


def pair_turns(
    turns: Iterator[Turn],
    *,
    source: str,
    weight: float,
    categorize: Callable[[dict[str, Any], str, str], str],
) -> Iterator[ReconciledFact]:
    """配对状态机：user 回合累积，assistant 回合到达时配对产出一条 ReconciledFact。

    空 text 的回合不参与配对；Hermes 的内置文件由 `scan-memories` 单独处理。
    categorize(session, user_text, assistant_text)：按需用 session 元数据
    （opencode/zcode 的 title 启发式）或对话内容（crush 的关键词启发式）分类。

    配对逻辑 6 个源完全相同，故由 framework 拥有，消除 ~60 处 current_user 重复。
    """
    # lazy：import agenote.extract 会回到本模块（循环），故运行时再取 extract_title
    from agenote.extract import extract_title

    current_user: Turn | None = None
    for turn in turns:
        if turn.role == "user" and turn.text:
            current_user = turn
        elif turn.role == "assistant" and current_user and turn.text:
            sess_title = turn.session.get("title") or "Untitled"
            directory = turn.session.get("directory") or ""
            yield ReconciledFact(
                id=f"{source}:{turn.session['id']}:{turn.native_id}",
                source=source,
                native_id=turn.native_id,
                title=extract_title(current_user.text) or sess_title[:FALLBACK_TITLE_MAX],
                category=categorize(turn.session, current_user.text, turn.text),
                content=f"USER: {current_user.text[:TRUNC_USER]}\n\nASSISTANT: {turn.text[:TRUNC_ASSISTANT]}",
                trust_score=DEFAULT_TRUST,
                weight=weight,
                tags=[Path(directory).name if directory else "unknown"],
                timestamp=current_user.timestamp,
            )
            current_user = None


# ═══════════════════════════════════════════════════════════════════════════════
# framework 核心：SQLite session/message/part → Turn（opencode/zcode 共享）
# ═══════════════════════════════════════════════════════════════════════════════


def iter_turns_sqlite(conn: Any, session_row: dict[str, Any]) -> Iterator[Turn]:
    """通用 SQLite session/message/part → Turn。

    opencode 与 zcode 共享同一套 schema（session/message/part，part.data.type =
    text|reasoning|tool|patch），故此函数在双胞胎之间一字不差共享。
    """
    messages = conn.execute(
        "SELECT id, time_created, data FROM message WHERE session_id = ? ORDER BY time_created",
        (session_row["id"],),
    ).fetchall()
    for msg in messages:
        try:
            md = json.loads(msg["data"])
        except (json.JSONDecodeError, TypeError):
            continue
        role = md.get("role", "")
        parts = conn.execute(
            "SELECT data FROM part WHERE message_id = ? ORDER BY time_created",
            (msg["id"],),
        ).fetchall()
        texts: list[str] = []
        for p in parts:
            try:
                pd = json.loads(p["data"])
            except (json.JSONDecodeError, TypeError):
                continue
            ptype = pd.get("type", "")
            # 与原 opencode/zcode 行为一致：user 消息只取 text 部分，
            # assistant 消息格式化全部 4 种类型（text/reasoning/tool/patch）。
            if ptype == "text":
                texts.append(pd.get("text", ""))
            elif role == "assistant":
                if ptype == "reasoning":
                    texts.append(f"[reasoning] {pd.get('text', '')[:TRUNC_REASONING]}")
                elif ptype == "tool":
                    tool_name = pd.get("tool", "?")
                    texts.append(f"[tool: {tool_name}]")
                elif ptype == "patch":
                    files = pd.get("files", [])
                    texts.append(f"[patch: {len(files)} files]")
        content = "\n\n".join(t for t in texts if t).strip()
        if content:
            yield Turn(
                role=role,
                text=content,
                timestamp=str(msg["time_created"] or ""),
                native_id=msg["id"],
                session={
                    "id": session_row["id"],
                    "title": session_row["title"],
                    "directory": session_row["directory"],
                },
            )


# ═══════════════════════════════════════════════════════════════════════════════
# framework 通用 SQLite 抽取壳：open → iterate → pair → (facts, errors)
# ═══════════════════════════════════════════════════════════════════════════════


def run_sqlite_extractor(
    db_path: Path,
    *,
    source: str,
    weight: float,
    categorize: Callable[[dict[str, Any], str, str], str],
) -> tuple[list[ReconciledFact], list[str]]:
    """通用 SQLite 抽取：打开 DB → 遍历 session → pair_turns → (facts, errors)。

    把 open_sqlite_ro / session 查询 / try-except-finally / 错误收集这些在 4 个
    SQLite 源里重复的壳收敛到一处。
    """
    from agenote.extract import open_sqlite_ro  # lazy：避免包初始化时拉 sqlite 链

    facts: list[ReconciledFact] = []
    errors: list[str] = []
    try:
        conn = open_sqlite_ro(db_path)
    except FileNotFoundError:
        # DB 不存在 = 源未安装（预期状态），降级为 skip 而非 error，
        # 避免部分安装机器上默认 all 编排被单个缺失源打穿。
        return [], [AdapterSkip("数据库不存在")]
    try:
        sessions = conn.execute(
            "SELECT id, title, directory, time_created, time_updated "
            "FROM session ORDER BY time_created"
        ).fetchall()
        for sess in sessions:
            try:
                facts.extend(
                    pair_turns(
                        iter_turns_sqlite(conn, sess),
                        source=source,
                        weight=weight,
                        categorize=categorize,
                    )
                )
            except ValueError:
                # ValueError 表示 adapter/schema 信任边界失效，不能伪装成可恢复的
                # 单 session 错误；让它到统一编排层失败并保护 last-known-good 索引。
                raise
            except Exception as exc:  # 单个 session 失败不中断整源
                errors.append(AdapterMessage(f"session={sess['id']}: {safe_error_message(exc)}"))
    finally:
        conn.close()
    return facts, errors


# ═══════════════════════════════════════════════════════════════════════════════
# source 注册中心 + 跨 agent 编排
# ═══════════════════════════════════════════════════════════════════════════════


@dataclass
class Source:
    """注册到 SOURCES 的一个抽取源。

    extract: () -> (facts, errors)
    trace:   (session_id) -> dict（可选；有 trace_session 能力的源提供）
    """

    name: str
    extract: Callable[[], tuple[list[ReconciledFact], list[str]]]
    trace: Callable[[str], dict] | None = None


SOURCES: dict[str, Source] = {}


def register(name: str, *, trace: Callable[[str], dict] | None = None) -> Callable:
    """装饰器：把 extract_X() 注册到 SOURCES。

    用法::

        @register("opencode")
        def extract_opencode() -> tuple[list[ReconciledFact], list[str]]:
            ...
    """

    def deco(fn: Callable) -> Callable:
        SOURCES[name] = Source(name=name, extract=fn, trace=trace)
        return fn

    return deco


def _resolve_extractors() -> dict[str, Callable]:
    """返回 source → extract callable 的映射（全部来自 SOURCES registry）。

    import 全部 adapter 模块以触发 @register 注册；SOURCES 是三套分发表
    （extract 编排 / reconcile / trace 分发）的唯一真相源。
    """
    from agenote.extract import (  # noqa: F401  (import 即注册)
        claude,
        codex,
        crush,
        omp,
        opencode,
        zcode,
    )

    return {name: src.extract for name, src in SOURCES.items()}


def filter_noise_facts(
    facts: list[ReconciledFact],
) -> tuple[list[ReconciledFact], list[ReconciledFact]]:
    """按 core.is_noise_fact 把 harness 注入的元消息剔除（返回 (保留, 剔除)）。

    extract 输出的 Org 文件是给人/agent 回顾用的，TodoWrite 提醒、task-notification、
    system-reminder 这类模板消息在其中占 40~78%（zcode 单日实测），既稀释检索也
    抬高回顾成本。过滤口径与 reconcile 写入层一致（同一个 is_noise_fact）。
    """
    from agenote.core import is_noise_fact

    kept: list[ReconciledFact] = []
    dropped: list[ReconciledFact] = []
    for f in facts:
        if is_noise_fact({"content": f.content, "title": f.title}):
            dropped.append(f)
        else:
            kept.append(f)
    return kept, dropped


def _publish_write(path: Path, text: str) -> None:
    """发布单文件的写盘原语：KB 内走 atomic_write，KB 外保留直接写。

    KB 内一切落盘必须走 safeio（tmp→rename 原子替换，不留半文件）；
    KB 外仅限用户显式 --output-dir / conversations_root 指向的目录
    （safeio 声明的豁免场景）。不在此处拿 kb_lock：extract/reconcile 都是
    CLI 的写命令，CLI 层已持全局 KB 锁，锁内对同一锁文件再 flock 会自互锁。
    """
    if path_in_kb(path):
        atomic_write(path, text)
    else:
        path.write_text(text, encoding="utf-8")


def run_extract(
    source: str = "all",
    date: str = "",
    output_dir: str = "",
    dry_run: bool = False,
    limit: int = EXTRACT_LIMIT,
) -> dict:
    """跨 agent 对话抽取编排：把多个 AI 工具的原始对话抽取为 Org-mode 文件。

    与 reconcile_source 的区别：
      - reconcile_source：抽取已沉淀的跨源记忆索引，写 .reconcile/index.json
      - run_extract：抽取原始对话（DB/JSONL），输出 Org 文件供人/agent 提炼新经验
    """
    extractors = _resolve_extractors()

    if source == "all":
        selected = list(extractors.keys())
    elif source in extractors:
        selected = [source]
    else:
        raise UnknownSourceError(
            f"未知 source: {source}；可选: {sorted(extractors)}"
        )

    # 输出目录（config paths.conversations_root 收敛；此前独立硬编码 ~/Documents/Org）
    if not output_dir:
        target_date = date or (
            datetime.now() - timedelta(days=DATE_OFFSET_DAYS)
        ).strftime("%Y-%m-%d")
        output_dir = str(CONVERSATIONS_ROOT / target_date)
    out_path = Path(output_dir).expanduser()

    # 日期过滤：把 ISO 时间戳归一到 YYYY-MM-DD 比对。
    # extractor 未填 timestamp 的事实（timestamp=""）不过滤，避免静默丢数据。
    def _date_of(ts: str) -> str:
        """把 ISO 8601 / epoch ms 时间戳归一成 YYYY-MM-DD；无法解析返回空串。"""
        if not ts:
            return ""
        s = ts.strip()
        if "T" in s or " " in s and any(c.isdigit() for c in s[:4]):
            return s[:10]
        if s.isdigit():
            n = int(s)
            if n > 1e12:  # ms
                n //= 1000
            try:
                return datetime.utcfromtimestamp(n).strftime("%Y-%m-%d")
            except (OSError, ValueError, OverflowError):
                return ""
        return ""

    files: list[str] = []
    rendered: list[tuple[Path, str]] = []
    errors: list[str] = []
    failed = False
    total = 0
    filtered_total = 0
    noise_total = 0
    effective_limit = limit if limit and limit > 0 else None
    for src in selected:
        try:
            facts, errs = extractors[src]()
            total += len(facts)
            # skip（源未安装）不计入 failed；真实错误仍 fail-closed 整批不发布。
            skips = [error for error in errs if isinstance(error, AdapterSkip)]
            hard = [error for error in errs if not isinstance(error, AdapterSkip)]
            if hard:
                failed = True
            errors.extend(f"[skip] {safe_adapter_error(error, source=src)}" for error in skips)
            errors.extend(safe_adapter_error(error, source=src) for error in hard)
            facts, dropped = filter_noise_facts(facts)
            if dropped:
                noise_total += len(dropped)
                errors.append(f"[info] {src} 过滤 {len(dropped)} 条元消息噪声")
            if date:
                facts = [f for f in facts if not f.timestamp or _date_of(f.timestamp) == date]
            filtered_total += len(facts)
            if dry_run:
                continue
            shown = facts if effective_limit is None else facts[:effective_limit]
            truncated = len(facts) - len(shown) if effective_limit else 0
            src_file = out_path / f"{src}.org"
            from agenote.orgserde import render_facts_org  # lazy：避免包初始化链拉 orgserde

            # --output-dir 用户显式指定（可配 KB 外目录），保留直接写
            rendered.append(
                (
                    src_file,
                    render_facts_org(
                        shown, source=src, date=date, limit=effective_limit
                    ),
                )
            )
            if truncated:
                errors.append(f"{src}: 截断 {truncated} 条（达 limit={effective_limit}）")
        except ValueError:
            raise
        except Exception as exc:
            failed = True
            errors.append(f"{src}: {safe_error_message(exc)}")

    if not dry_run and not failed:
        out_path.mkdir(parents=True, exist_ok=True)
        previous = {
            path: path.read_bytes() if path.exists() else None
            for path, _ in rendered
        }
        try:
            for path, text in rendered:
                _publish_write(path, text)
        except BaseException as exc:
            failures = restore_text_files(previous, allow_outside=True)
            if failures:
                raise RuntimeError(
                    f"extract 发布回滚失败（{', '.join(failures)}）"
                ) from exc
            raise
        files = [str(path) for path, _ in rendered]

    return {
        "source": source,
        "total_facts": total,
        "noise_filtered": noise_total,
        "filtered_by_date": filtered_total,
        "output_dir": str(out_path),
        "files": files,
        "errors": errors,
        "failed": failed,
        "dry_run": dry_run,
        "limit": effective_limit,
    }
