# SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
#
# SPDX-License-Identifier: LicenseRef-MITNC-1.0
"""opencode conversation extractor (SQLite, opencode-stable.db).

Schema (verified ~/.local/share/opencode/opencode-stable.db, 476MB):
  session(id, title, directory, time_created, time_updated, project_id, ...)
  message(id, session_id, time_created, data JSON)
    data.role = 'user' | 'assistant'
    data.modelID = model identifier
    data.agent = agent name
  part(id, message_id, session_id, time_created, data JSON)
    data.type = 'text' | 'reasoning' | 'tool' | 'patch'

通过 agenote.extract.base.run_sqlite_extractor 共享通用 SQLite 抽取壳；
adapter 只提供差异：db 路径、source 名、categorize 启发式。
"""

from __future__ import annotations

import json
import os
from pathlib import Path

from agenote.extract import resolve_xdg_path
from agenote.extract.base import SOURCES, AdapterMessage, register, run_sqlite_extractor
from agenote.extract.models import RECONCILE_DEFAULT_WEIGHT

# Path resolution: env override → XDG default → ~/local/share/opencode/opencode-stable.db
OPENCODE_DB = Path(
    os.environ.get(
        "OPENCODE_DB",
        str(resolve_xdg_path("OPENCODE_DB", "~/.local/share/opencode/opencode-stable.db")),
    )
).expanduser()


def _categorize(session_row: dict, user_text: str = "", assistant_text: str = "") -> str:
    """Derive category from session.title heuristics."""
    title = (session_row.get("title") or "").lower()
    if any(k in title for k in ("chat", "对话")):
        return "chat"
    if any(k in title for k in ("tool", "工具", "tooling")):
        return "tool"
    if any(k in title for k in ("fix", "bug", "修复", "错误")):
        return "fix"
    return "general"


@register("opencode")
def extract_opencode() -> tuple[list, list[str]]:
    """Extract all conversation turns from opencode-stable.db (read-only)."""
    return run_sqlite_extractor(
        OPENCODE_DB,
        source="opencode",
        weight=RECONCILE_DEFAULT_WEIGHT,
        categorize=_categorize,
    )


def trace_session(session_id: str) -> dict:
    """回查一个 session 的完整原始对话（dream trace 溯源用，不截断）。

    与 extract_opencode 的区别：
    - 不截断（[:1000]/[:2000] 全去掉），reasoning/tool/patch 取全文
    - 返回结构化 {source, session, messages: [{role, ts, parts: [{type, text}]}]}，
      而非拼成单条 content

    三重只读保护复用 open_sqlite_ro（与 extract 一致）。
    """
    from agenote.extract import open_sqlite_ro

    try:
        conn = open_sqlite_ro(OPENCODE_DB)
    except FileNotFoundError as exc:
        return {
            "error": AdapterMessage(f"数据库不存在（{type(exc).__name__}）"),
            "session_id": session_id,
        }
    try:
        sess = conn.execute(
            "SELECT id, title, directory, time_created FROM session WHERE id = ?",
            (session_id,),
        ).fetchone()
        if sess is None:
            return {
                "error": AdapterMessage(f"session {session_id} 不存在"),
                "session_id": session_id,
            }
        messages_raw = conn.execute(
            "SELECT id, time_created, data FROM message " "WHERE session_id = ? ORDER BY time_created",
            (session_id,),
        ).fetchall()
        msgs: list[dict] = []
        for m in messages_raw:
            try:
                md = json.loads(m["data"])
            except (json.JSONDecodeError, TypeError):
                continue
            parts_out: list[dict] = []
            parts = conn.execute(
                "SELECT data FROM part WHERE message_id = ? ORDER BY time_created",
                (m["id"],),
            ).fetchall()
            for p in parts:
                try:
                    pd = json.loads(p["data"])
                except (json.JSONDecodeError, TypeError):
                    continue
                ptype = pd.get("type", "")
                entry: dict = {"type": ptype}
                if ptype == "text":
                    entry["text"] = pd.get("text", "")
                elif ptype == "reasoning":
                    entry["text"] = pd.get("text", "")  # 不截断
                elif ptype == "tool":
                    entry["tool"] = pd.get("tool", "?")
                    entry["input"] = pd.get("input", {})
                elif ptype == "patch":
                    entry["files"] = pd.get("files", [])
                parts_out.append(entry)
            msgs.append(
                {
                    "role": md.get("role", ""),
                    "ts": str(m["time_created"] or ""),
                    "parts": parts_out,
                }
            )
        return {
            "source": "opencode",
            "session_id": session_id,
            "session": {
                "title": sess["title"],
                "directory": sess["directory"],
                "time_created": str(sess["time_created"] or ""),
            },
            "messages": msgs,
        }
    finally:
        conn.close()


# 注册 trace 能力（trace_session 定义在 @register 之后，此处补挂到 Source 上）
SOURCES["opencode"].trace = trace_session
