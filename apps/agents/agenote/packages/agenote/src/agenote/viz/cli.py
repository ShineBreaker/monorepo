#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
#
# SPDX-License-Identifier: LicenseRef-MITNC-1.0
"""kb_viz — 知识库 Web 可视化生成器（CLI 入口）

负责 argparse 注册、--serve 阻塞服务、xdg-open 调度。
数据预处理在 kb_viz_data.py；HTML/CSS/JS 模板在 kb_viz_html.py。
"""

import argparse
import http.server
import os
import signal
import socketserver
import subprocess
import sys
import time
import urllib.parse
import urllib.request
from pathlib import Path

from agenote import config
from agenote.core import KB_ROOT, agenote_context, default_context, die, safe_error_message
from agenote.index import _load_index

from agenote.viz.data import compute_stats, parse_filter, top_techs
from agenote.viz.html import generate_html

# ═══════════════════════════════════════════════════════════════════════════════
# 常量（默认值见 config.py SCHEMA [viz] / [paths] 节）
# ═══════════════════════════════════════════════════════════════════════════════

_viz_output_cfg = str(config.get("paths", "viz_output"))
DEFAULT_OUTPUT = (
    str(config.get_path("paths", "viz_output"))
    if _viz_output_cfg
    else str(KB_ROOT / "kb-viz.html")
)
DEFAULT_PORT = int(config.get("viz", "port"))
DEFAULT_THEME = str(config.get("viz", "theme"))
TOP_TECHS_LIMIT = int(config.get("viz", "top_techs_limit"))
SERVE_PROBE_TIMEOUT = float(config.get("viz", "serve_probe_timeout"))
SERVE_PROBE_INTERVAL = float(config.get("viz", "serve_probe_interval"))


# ═══════════════════════════════════════════════════════════════════════════════
# 浏览器 / 服务器
# ═══════════════════════════════════════════════════════════════════════════════


def _open_in_browser(path: str, *, fatal: bool = True) -> None:
    """用 xdg-open 打开本地文件或 URL；启动失败不伪装成成功。

    fatal=True（默认）失败即 die；serve 场景传 fatal=False——
    无头/SSH 环境 xdg-open 缺失很常见，服务器必须继续运行。
    """
    try:
        subprocess.Popen(
            ["xdg-open", path],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
    except (KeyboardInterrupt, GeneratorExit, SystemExit):
        raise
    except BaseException as exc:
        if not fatal:
            print(f"⚠ xdg-open 失败（{type(exc).__name__}），请手动访问。", file=sys.stderr)
            return
        die(f"xdg-open 失败（{type(exc).__name__}）")
    print("🌐 已请求浏览器打开。")


def _serve(
    path: Path,
    port: int,
    should_open: bool,
    *,
    success: str | None = None,
) -> None:
    """阻塞式 HTTP 服务器，Ctrl-C 退出。"""
    workdir = path.parent
    workdir.mkdir(parents=True, exist_ok=True)
    filename = path.name
    url = f"http://localhost:{port}/{filename}"

    class QuietHandler(http.server.SimpleHTTPRequestHandler):
        def log_message(self, format, *args):  # noqa: A002 — 基类签名
            pass

        def do_GET(self):  # noqa: N802 — 基类签名
            try:
                super().do_GET()
            except (BrokenPipeError, ConnectionResetError):
                pass

    saved_cwd = os.getcwd()
    os.chdir(str(workdir))
    try:

        class ReuseTCPServer(socketserver.TCPServer):
            allow_reuse_address = True

        httpd = ReuseTCPServer(("", port), QuietHandler)
        # 端口探测：等服务就绪后再打开。探测 URL 由本地构造，
        # 仍校验只允许 localhost（防未来改动引入外源 URL 探测）
        parsed = urllib.parse.urlparse(url)
        deadline = time.time() + SERVE_PROBE_TIMEOUT
        ready = False
        if parsed.scheme == "http" and parsed.hostname in ("localhost", "127.0.0.1", "::1"):
            while time.time() < deadline:
                try:
                    with urllib.request.urlopen(url, timeout=0.2) as r:
                        if r.status == 200:
                            ready = True
                            break
                except Exception:
                    time.sleep(SERVE_PROBE_INTERVAL)
        else:
            print(f"⚠ 跳过端口探测：探测地址非本地 ({url})")
        if not ready:
            print(f"⚠ 端口 {port} 在 {SERVE_PROBE_TIMEOUT}s 内未就绪，仍尝试打开。")
        if should_open:
            # serve 模式下浏览器打开失败不致命：URL 始终打印，服务器继续运行。
            try:
                _open_in_browser(url, fatal=False)
            except (KeyboardInterrupt, GeneratorExit, SystemExit):
                raise
            except BaseException as exc:
                print(
                    f"⚠ 浏览器打开失败（{type(exc).__name__}），服务器继续运行。",
                    file=sys.stderr,
                )
        if success:
            print(success)
        print(f"🌐 浏览器已请求: {url}")
        print("按 Ctrl-C 停止服务器。")

        def _stop(_signum, _frame):
            raise KeyboardInterrupt

        signal.signal(signal.SIGINT, _stop)
        signal.signal(signal.SIGTERM, _stop)
        # SIGPIPE 仅 POSIX 存在；Windows 无此信号，无需忽略
        if hasattr(signal, "SIGPIPE"):
            signal.signal(signal.SIGPIPE, signal.SIG_IGN)
        try:
            httpd.serve_forever()
        except KeyboardInterrupt:
            print("\n服务器已停止")
        finally:
            httpd.server_close()
    finally:
        os.chdir(saved_cwd)


# ═══════════════════════════════════════════════════════════════════════════════
# cmd_viz
# ═══════════════════════════════════════════════════════════════════════════════


def _load_domain_cards(domain: str) -> tuple[list[dict], str]:
    """加载单个域的卡片，打 domain 标签。返回 (cards, updated)。

    域不存在或索引为空时返回 ([], "")。
    """
    ctx = default_context() if domain == "human" else agenote_context()
    if not ctx.index.exists():
        return ([], "")
    index = _load_index(ctx)
    cards = index.get("cards", [])
    for c in cards:
        c["domain"] = domain
    return (cards, index.get("updated", ""))


def _load_cards_for_viz(domain_arg: str) -> tuple[list[dict], str]:
    """按 --domain 开关合并多域卡片。

    domain_arg: human | agenote | all
    返回 (合并后的 cards, 最新 updated 时间戳)。
    """
    domains = ["human", "agenote"] if domain_arg == "all" else [domain_arg]
    all_cards: list[dict] = []
    latest = ""
    for d in domains:
        cards, updated = _load_domain_cards(d)
        all_cards.extend(cards)
        if updated > latest:
            latest = updated
    return (all_cards, latest)


def _viz_domain(args: argparse.Namespace) -> str:
    """返回 viz 自己的域选项；未指定时沿用全局默认的跨域语义。"""
    domain = getattr(args, "viz_domain", None)
    if domain is None:
        domain = getattr(args, "domain", "all")
    return "all" if domain == "__auto__" else domain


def cmd_viz(args: argparse.Namespace, ctx=None) -> None:
    """生成知识库可视化 HTML 页面。

    默认合并人类域（~/Documents/Org/）与 agenote 域（~/Documents/Org/agenote/），
    每张卡打 domain 字段（human/agenote）供前端区分着色。
    --domain 可限定单域。

    ctx 形参为对齐 agenote 调度器签名（``cmd_xxx(args, ctx)``）保留——
    viz 自身按 ``args.domain``（human|agenote|all）独立解析目标域，
    不使用全局 ctx（ctx 对应的根可能不是这里要可视化的域）。
    """
    domain = _viz_domain(args)
    cards, updated = _load_cards_for_viz(domain)
    if not cards:
        print("❌ 知识库索引为空。请先运行 'kb reindex' 重建索引。")
        return

    stats = compute_stats(cards)
    techs = top_techs(cards, limit=TOP_TECHS_LIMIT)
    init_filter = parse_filter(args.filter or "")
    init_search = args.search or ""

    html = generate_html(
        updated=updated,
        cards=cards,
        stats=stats,
        top_techs=techs,
        theme=args.theme,
        init_filter=init_filter,
        init_search=init_search,
    )

    out = Path(args.output)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(html, encoding="utf-8")  # --output 用户显式指定，保留直接写
    domains_desc = domain if domain != "all" else "human+agenote"
    success = f"✅ 可视化页面已生成: {out}（{len(cards)} 张卡片，域: {domains_desc}）"

    if args.serve:
        _serve(out, args.port, args.open_browser, success=success)
        return
    if getattr(args, "open_browser", True):
        _open_in_browser(str(out))
    print(success)


# ═══════════════════════════════════════════════════════════════════════════════
# argparse（kb 脚本会注册到自己的子命令解析器）
# ═══════════════════════════════════════════════════════════════════════════════


def add_viz_parser(subparsers) -> argparse.ArgumentParser:
    """向外部 argparse 子解析器注册 viz 子命令。"""
    p = subparsers.add_parser("viz", help="生成知识库可视化 Web 页面")
    p.add_argument(
        "--output",
        "-o",
        default=DEFAULT_OUTPUT,
        help=f"输出文件路径（默认 {DEFAULT_OUTPUT}）",
    )
    p.add_argument(
        "--open",
        dest="open_browser",
        action="store_true",
        default=True,
        help="生成后用 xdg-open 打开（默认）",
    )
    p.add_argument(
        "--no-open",
        dest="open_browser",
        action="store_false",
        help="不打开浏览器",
    )
    p.add_argument(
        "--serve",
        action="store_true",
        help="启动本地 HTTP 服务器阻塞运行，Ctrl-C 退出",
    )
    p.add_argument(
        "--port",
        type=int,
        default=DEFAULT_PORT,
        help=f"--serve 监听端口（默认 {DEFAULT_PORT}）",
    )
    p.add_argument(
        "--theme",
        choices=["light", "dark", "auto"],
        default=DEFAULT_THEME,
        help=f"初始主题（默认 {DEFAULT_THEME}，跟随系统）",
    )
    p.add_argument(
        "--filter",
        dest="filter",
        default="",
        help="初始过滤，语法: category=guix,status=stable",
    )
    p.add_argument(
        "--search",
        default="",
        help="初始搜索关键词",
    )
    p.add_argument(
        "--domain",
        dest="viz_domain",
        choices=["human", "agenote", "all"],
        default=None,
        help="可视化域：human（~/Documents/Org/）、agenote（agenote/子目录）、all（合并，默认）",
    )
    return p


# ═══════════════════════════════════════════════════════════════════════════════
# 独立运行（仅调试 / 手动）
# ═══════════════════════════════════════════════════════════════════════════════


def main(argv: list[str] | None = None) -> int:
    try:
        return _main(argv)
    except SystemExit as exc:
        if exc.code is None or isinstance(exc.code, int):
            raise
        print("错误: 操作失败（SystemExit）", file=sys.stderr)
        raise SystemExit(1) from None
    except KeyboardInterrupt:
        raise SystemExit(130) from None
    except GeneratorExit:
        raise
    except BaseException as exc:
        print(f"错误: {safe_error_message(exc)}", file=sys.stderr)
        raise SystemExit(1) from None


def _main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="kb_viz", description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    add_viz_parser(sub)
    args = parser.parse_args(argv)
    if args.command == "viz":
        cmd_viz(args)
    return 0


if __name__ == "__main__":
    sys.exit(main())
