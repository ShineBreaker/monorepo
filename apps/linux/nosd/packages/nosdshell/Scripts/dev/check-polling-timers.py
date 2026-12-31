#!/usr/bin/env python3
"""Ban periodic timers that fork, and always-on timers in the service layer.

两件在空闲时不该发生的事：

1. 重复 Timer 里起子进程。仓库里真实发生过的两例：
   `Services/Media/AudioService.qml` 每 20 秒 fork 一个 `wpctl get-volume`
   （音量回退状态本来有 PipeWire 的 volume/muted 信号可跟），
   `Modules/Bar/Widgets/Trash.qml` 每 5 秒 fork 一个 `ls -A`
   （回收站目录可以用 FolderListModel 的文件系统事件更新）。
   判定：`repeat: true` 的 Timer 块内，直接或经同文件函数（最多展开 3 层）
   出现 `Quickshell.Io` `Process` 的 `.running =` / `.reload(` / `.start(`，
   或者 `execDetached`。只解析同文件函数，跨文件调用不追（那类由
   `verify.sh` 场景和审计看）。

2. 服务层常驻唤醒。`Services/**/*.qml` 里 `repeat: true` 且 `running: true`
   字面量的 Timer：服务层没有可见性可以依附，常驻唤醒只能靠轮询，
   而它等的东西通常都有信号。`Services/Media/MediaService.qml` 原来的 2 秒
   `playerStateMonitor` 属于这一类——`Mpris.players` 的 values 与每个
   播放器的 playbackState/canPlay/identity/trackTitle 都有信号。

Commons/ 与挂件里的常驻 Timer（时钟 tick、重新 GC）不在第 2 条范围内：
那些是显示或维护动作本身需要的节拍，不是等待外部状态。声明写
`running: false`、由代码按需 `start()` 的 Timer 也不算空闲轮询
（例：Commons/SessionActions.qml 锁屏后等待挂起，最长 3 秒就停）。

豁免：
  - EXEMPT_FILES 里登记的文件（附原因）。
  - Timer 块内任意一行写 `// nosd:poll-ok <原因>`，原因必填。

Usage:
  Scripts/dev/check-polling-timers.py [paths...]   # exit 1 on any hit
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
SKIP_DIRS = {"references", "docs", "tools", "node_modules", "__pycache__"}

# 整个文件豁免：登记的每个文件都是"周期动作本身就是用户要的功能"。
EXEMPT_FILES = {
    # 自定义挂件按用户填的 textCommand 与 textIntervalMs 周期取文本，是功能本身。
    Path("Modules/Bar/Widgets/CustomButton.qml"),
}

TIMER = re.compile(r"\bTimer\s*\{")
PROCESS = re.compile(r"\bProcess\s*\{")
ID_LINE = re.compile(r"^\s*id\s*:\s*(\w+)\s*$", re.M)
FUNCTION = re.compile(r"^\s*function\s+(\w+)\s*\(", re.M)
REPEAT_TRUE = re.compile(r"^\s*repeat\s*:\s*true\s*$", re.M)
ALWAYS_ON = re.compile(r"^\s*running\s*:\s*true\s*$", re.M)
ON_DEMAND = re.compile(r"^\s*running\s*:\s*false\s*$", re.M)
POLL_OK = re.compile(r"//\s*nosd:poll-ok\s+\S")
FORK_CALL = re.compile(r"\bexecDetached\b")


def skip_string(text, i):
    """i points at the opening quote; return the index just past the close."""
    quote = text[i]
    i += 1
    while i < len(text):
        c = text[i]
        if c == "\\":
            i += 2
            continue
        if c == quote:
            return i + 1
        i += 1
    return i


def skip_comment(text, i):
    """i points at the first '/'; return the index just past the comment."""
    if text[i + 1:i + 2] == "/":
        end = text.find("\n", i)
        return len(text) if end < 0 else end
    end = text.find("*/", i + 2)
    return len(text) if end < 0 else end + 2


def block_end(text, i):
    """i points at '{'; return the index just past its matching '}'."""
    depth = 0
    while i < len(text):
        c = text[i]
        if c in "\"'`":
            i = skip_string(text, i)
            continue
        if c == "/" and text[i + 1:i + 2] in ("/", "*"):
            i = skip_comment(text, i)
            continue
        if c == "{":
            depth += 1
        elif c == "}":
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    return len(text)


def blocks(text, head_re):
    """Return [(line, body)] for every `head_re` block in `text`.

    `body` is the text between the braces. Matches inside `//` comments are
    dropped so a commented-out Timer is not a hit.
    """
    out = []
    for m in head_re.finditer(text):
        line_start = text.rfind("\n", 0, m.start()) + 1
        if text[line_start:m.start()].lstrip().startswith("//"):
            continue
        end = block_end(text, m.end() - 1)
        line = text.count("\n", 0, m.start()) + 1
        out.append((line, text[m.end():end - 1]))
    return out


def fork_pattern(text):
    """Regex matching any process spawn this file can perform."""
    patterns = [FORK_CALL.pattern]
    for _line, body in blocks(text, PROCESS):
        m = ID_LINE.search(body)
        if not m:
            continue
        pid = re.escape(m.group(1))
        patterns.append(rf"\b{pid}\s*\.\s*(?:running\s*=|reload\s*\(|start\s*\()")
    return re.compile("|".join(patterns))


def forking_functions(text, direct):
    """Names of same-file functions that spawn a process, calls expanded."""
    funcs = {}
    for m in FUNCTION.finditer(text):
        start = text.find("{", m.end())
        if start < 0:
            continue
        funcs[m.group(1)] = text[start:block_end(text, start)]
    forking = {name for name, body in funcs.items() if direct.search(body)}
    # 调用链最多展开 3 层：再深就不是"Timer 顺手刷新一下"的形状了。
    for _ in range(3):
        grew = False
        for name, body in funcs.items():
            if name in forking:
                continue
            if any(re.search(rf"\b{re.escape(f)}\s*\(", body) for f in forking):
                forking.add(name)
                grew = True
        if not grew:
            break
    return forking


def check(path):
    text = path.read_text(encoding="utf-8", errors="replace")
    direct = fork_pattern(text)
    forking = forking_functions(text, direct)
    service_layer = path.relative_to(ROOT).parts[0] == "Services"
    hits = []
    for line, body in blocks(text, TIMER):
        if POLL_OK.search(body) or ON_DEMAND.search(body) or not REPEAT_TRUE.search(body):
            continue
        spawns = direct.search(body) or any(
            re.search(rf"\b{re.escape(f)}\s*\(", body) for f in forking)
        if spawns:
            hits.append(f"{path.relative_to(ROOT)}:{line}: repeat timer spawns "
                        f"a process (drive it from the service signal instead)")
        elif service_layer and ALWAYS_ON.search(body):
            hits.append(f"{path.relative_to(ROOT)}:{line}: always-on repeat "
                        f"timer in Services/ (bind running to state or use events)")
    return hits


def main(argv):
    if argv:
        paths = [Path(p).resolve() for p in argv]
    else:
        paths = [p for p in ROOT.rglob("*.qml")
                 if not SKIP_DIRS & set(p.relative_to(ROOT).parts)]
    paths = [p for p in sorted(paths) if p.suffix == ".qml"
             and p.relative_to(ROOT) not in EXEMPT_FILES]
    hits = [h for p in paths for h in check(p)]
    for h in hits:
        print(h)
    if hits:
        print("polling timers FAIL: no periodic forks, no always-on service "
              "timers (CODING_STANDARDS.md「公共件」与 AGENTS.md「架构边界」)")
        return 1
    print(f"polling timers ok: {len(paths)} files scanned "
          f"({len(EXEMPT_FILES)} exempt)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
