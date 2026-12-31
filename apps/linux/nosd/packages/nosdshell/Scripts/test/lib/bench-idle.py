#!/usr/bin/env python3
"""bench.sh 的空闲窗口采样器。

每次调用采样一个正在运行的 shell 及其整个进程树，在 stdout 输出十行
key=value 指标（诊断信息写 stderr）。只被动读取 /proc 和 shell 自己的日志，
采样期间从不触碰 shell 进程。

测量口径（采样边界只在本文件维护，bench.sh 头部链接到这里）：

- CPU 时间是 /proc/<pid>/task/<tid>/schedstat 第一字段（真正落在 CPU 上的
  纳秒数），对进程树里每个进程的每个线程求和。/proc/<pid>/schedstat 只有
  主线程，会漏掉 QSGRenderThread 这类渲染/工作线程。
- 进程领导者是 status 中 Tgid 等于自身 pid 的 /proc 条目，避免把线程当成
  子进程重复计入（既算一次进程，又在领导者的任务统计里再算一次）。
- 每个线程的差值以 (pid, 进程启动时间, tid) 为键，pid 被复用时会从自己的
  基线重新开始，不继承旧基线。
- 缺失或读不到的文件一律省略，绝不记成 0 ns。shell 自己的进程读不到、变成
  僵尸或内存文件消失时，整轮失败，而不是报一个偏低的好看数字。
- 内存分两组：主进程读数（idle_rss_mb / idle_pss_mb / idle_swap_mb，语义
  与旧版相同）与整树合计（idle_tree_rss_mb / idle_tree_pss_mb /
  idle_tree_swap_mb，主进程加全部后代进程）。daemon、helper 这类子进程的
  内存只体现在整树一组里，只看主进程会把整机占用读低。两组都在窗口结束时
  各读一次（不是窗口内平均）：每个进程取 status 的 VmRSS/VmSwap 与
  smaps_rollup 的 Pss（共享页按使用方均摊）。
- 整树合计只累加三个读数都齐全的进程：某个子进程读不全（典型情况是扫描与
  读取之间退出）就整条不计入，并把它的 pid 作为诊断写 stderr，绝不拿 0 MB
  顶替它缺失的那一项。僵尸/死亡进程已释放地址空间，直接跳过，不算缺失。
  主进程任一读数缺失或消失则整轮失败。
- 观察边界（所有空闲指标共用）：两次轮询之间启动又退出的线程/进程不可见；
  首次采样之后才被观察到的任务，丢失它启动到首次采样之间的 CPU；两次采样
  之间退出的任务，丢失退出前最后一段区间。child_proc_count 是各采样时刻
  观测到的最大值，是下界而不是 fork 计数：读到 0 不能证明窗口内没有 fork，
  只能说明每次快照都没撞上。内存是窗口结束时的一次瞬时快照，同样不能用来
  断言窗口内没有短命子进程。
- 窗口从基线样本之后开始计时：基线扫描（读取整棵 /proc）的耗时不计入分母，
  而基线样本本身仍参与 samples 与 child_proc_count 的观测。
- qml_warn_count 统计窗口起止字节偏移之间 shell 日志里完整的 WARN 行（先
  去掉 ANSI SGR 序列）；窗口末尾未写完的行不做猜测。
"""

import argparse
import os
import re
import sys
import time

POLL_INTERVAL_S = 0.5
# ANSI CSI 序列：SGR 颜色用 `m` 结尾，但这里匹配任意终止字节，
# 免得非 SGR 序列把 WARN 标签切开。
ANSI_RE = re.compile(rb"\x1b\[[0-9;:?]*[A-Za-z]")
# QML 层的告警：引擎的场景告警、我们的 Logger.w 行、Qt 在图片项内部告警时
# 使用的 `qs:@/qs/...` 形式，以及 QML Process 元素起不来的 helper。
# Quickshell 自己的 C++/portal 告警（qt.qpa.*、quickshell.*、polkit、portal
# 注册）属于环境噪声，不计入。
WARN_RE = re.compile(
    rb"^\s*WARN (?:scene|qml):|^\s*WARN: (?:qs:@/qs/|Process failed to start)"
)


# 表示进程已经死掉的任务状态（僵尸/死亡）。
DEAD_STATES = ("Z", "X", "x")


class MeasurementError(RuntimeError):
    """测量不变量被打破；本轮不得输出任何指标。"""


def parse_stat(data: bytes):
    """从 /proc/<pid>/stat 字节里取出 (comm, state, ppid, starttime)。"""
    lparen = data.find(b"(")
    rparen = data.rfind(b")")
    if lparen < 0 or rparen <= lparen:
        raise ValueError("/proc stat 格式错误")
    comm = data[lparen + 1:rparen].decode("utf-8", "replace")
    # comm 之后的字段：state 是第 3 字段（下标 0），ppid 第 4 字段（下标 1），
    # starttime 第 22 字段（下标 19）。
    fields = data[rparen + 1:].split()
    if len(fields) < 20:
        raise ValueError("/proc stat 被截断")
    return comm, fields[0].decode("ascii", "replace"), int(fields[1]), int(fields[19])


def parse_tgid(status: bytes) -> int:
    for line in status.splitlines():
        if line.startswith(b"Tgid:"):
            parts = line.split()
            if len(parts) >= 2:
                return int(parts[1])
    raise ValueError("/proc status 里没有 Tgid")


def scan_processes(proc_root):
    """返回 pid -> {ppid, starttime, comm, state}，只含线程组领导者。

    Linux 的 /proc 只列出线程组领导者，但若某个线程被暴露出来，也不能把它
    当子进程；Tgid 检查就是这道护栏。listdir 与读取之间消失的条目直接跳过，
    不编造。
    """
    try:
        names = sorted(os.listdir(proc_root))
    except OSError as exc:
        raise MeasurementError("无法列出 %s：%s" % (proc_root, exc))
    procs = {}
    for name in names:
        if not name.isdigit():
            continue
        pid = int(name)
        base = os.path.join(proc_root, name)
        try:
            with open(os.path.join(base, "stat"), "rb") as fh:
                stat = fh.read()
            comm, state, ppid, starttime = parse_stat(stat)
        except (OSError, ValueError, IndexError):
            continue
        try:
            with open(os.path.join(base, "status"), "rb") as fh:
                tgid = parse_tgid(fh.read())
        except OSError:
            # 真实的 /proc 条目可能因退出竞态读不到 status：保留 stat 得到的
            # 条目，交给后续 task 读取判断它是否还可测量。
            tgid = pid
        except ValueError:
            continue
        if tgid != pid:
            continue
        procs[pid] = {
            "ppid": ppid,
            "starttime": starttime,
            "comm": comm,
            "state": state,
        }
    return procs


def descendants(procs, root_pid):
    """root_pid 的全部后代进程（不含 root 自己），去重。"""
    kids = {}
    for pid, info in procs.items():
        kids.setdefault(info["ppid"], []).append(pid)
    out = []
    stack = sorted(kids.get(root_pid, ()), reverse=True)
    seen = {root_pid}
    while stack:
        pid = stack.pop()
        if pid in seen:
            continue
        seen.add(pid)
        out.append(pid)
        stack.extend(sorted(kids.get(pid, ()), reverse=True))
    return out


def read_task_schedstat(proc_root, pid, tid):
    """读取 /proc/<pid>/task/<tid>/schedstat 第一字段（CPU 纳秒），失败返回 None。"""
    path = os.path.join(proc_root, str(pid), "task", str(tid), "schedstat")
    try:
        with open(path, "rb") as fh:
            parts = fh.read().split()
        if not parts:
            return None
        return int(parts[0])
    except (OSError, ValueError):
        return None


def read_pid_threads(proc_root, pid):
    """返回 pid 每个可读线程的 tid -> schedstat 纳秒映射。

    任务目录本身不存在时返回 None（进程在扫描期间退出了）；读不到的单个
    线程直接省略，不记成 0。
    """
    task_dir = os.path.join(proc_root, str(pid), "task")
    try:
        tids = sorted(int(name) for name in os.listdir(task_dir) if name.isdigit())
    except OSError:
        return None
    threads = {}
    for tid in tids:
        value = read_task_schedstat(proc_root, pid, tid)
        if value is not None:
            threads[tid] = value
    return threads


def take_snapshot(proc_root, root_pid):
    """对 shell 进程树做一次被动采样。"""
    procs = scan_processes(proc_root)
    root = procs.get(root_pid)
    if root is None:
        raise MeasurementError("在 %s 下读不到 shell pid %d" % (proc_root, root_pid))
    if root["state"] in DEAD_STATES:
        raise MeasurementError("shell pid %d 在空闲窗口内退出了" % root_pid)
    cpu = {}
    children = []
    for pid in [root_pid] + descendants(procs, root_pid):
        info = procs.get(pid)
        if info is None:
            continue
        threads = read_pid_threads(proc_root, pid)
        if threads is None:
            if pid == root_pid:
                raise MeasurementError("shell pid %d 的 task 目录消失了" % root_pid)
            # 子进程在扫描期间退出（task 目录随退出消失）：跳过它，
            # 既不计入 child_proc_count，也不留下 CPU 基线。
            continue
        if pid == root_pid and not threads:
            raise MeasurementError("shell pid %d 没有任何可读的线程 schedstat" % root_pid)
        for tid, value in threads.items():
            cpu[(pid, info["starttime"], tid)] = value
        if pid != root_pid and info["state"] not in DEAD_STATES:
            children.append({"pid": pid, "comm": info["comm"], "starttime": info["starttime"]})
    return {"cpu": cpu, "children": children}


class CpuAccumulator:
    """跨多次采样按线程累计 CPU 差值。"""

    def __init__(self, root_pid):
        self.root_pid = root_pid
        self.last = {}
        self.main_ns = 0
        self.tree_ns = 0

    def feed(self, snapshot):
        for key, current in snapshot["cpu"].items():
            previous = self.last.get(key)
            if previous is not None and current > previous:
                delta = current - previous
                self.tree_ns += delta
                if key[0] == self.root_pid:
                    self.main_ns += delta
            # 读到值就更新基线；计数器倒退（同一身份对活线程不可能发生）时
            # 只重设基线、不做减法。本次采样里缺失的键保留旧基线：偶发读取
            # 失败会在下一次采样补回，真正退出的任务则不会再前进。
            self.last[key] = current


def read_kb(path, key):
    try:
        with open(path, "r", encoding="utf-8") as fh:
            for line in fh:
                if line.startswith(key):
                    return float(line.split()[1]) / 1024.0
    except (OSError, ValueError, IndexError):
        return None
    return None


def read_pid_mem(proc_root, pid):
    """读取单个进程的 (rss_mb, pss_mb, swap_mb)；三项里有任何一项读不到返回 None。

    三项要么齐、要么整条作废：RSS 读到而 PSS 读不全时只把 RSS 记进合计，
    会把整树 PSS 悄悄读低（缺的那项既不是 0 也不该被忽略）。
    """
    base = os.path.join(proc_root, str(pid))
    status = os.path.join(base, "status")
    rss = read_kb(status, "VmRSS:")
    swap = read_kb(status, "VmSwap:")
    pss = read_kb(os.path.join(base, "smaps_rollup"), "Pss:")
    if rss is None or swap is None or pss is None:
        return None
    return rss, pss, swap


def read_tree_memory(proc_root, root_pid):
    """窗口结束时读一次主进程与整棵进程树的内存（MB）。

    返回的 root_* 是主进程自己的读数（与旧版 idle_*_mb 同义），rss/pss/swap
    是主进程加全部后代进程的合计。主进程读不到直接抛 MeasurementError；
    子进程读不全则不计入合计，并记进 unmeasured 供 stderr 诊断——缺失读数
    不会被当成 0 MB。
    """
    procs = scan_processes(proc_root)
    root = procs.get(root_pid)
    if root is None:
        raise MeasurementError("在 %s 下读不到 shell pid %d" % (proc_root, root_pid))
    if root["state"] in DEAD_STATES:
        raise MeasurementError("shell pid %d 在空闲窗口内退出了" % root_pid)
    root_mem = read_pid_mem(proc_root, root_pid)
    if root_mem is None:
        raise MeasurementError(
            "shell pid %d 内存读回失败（VmRSS/VmSwap/Pss 读不全）" % root_pid
        )
    rss, pss, swap = root_mem
    children = []
    unmeasured = []
    for pid in descendants(procs, root_pid):
        info = procs.get(pid)
        if info is None:
            continue
        if info["state"] in DEAD_STATES:
            # 僵尸/死亡进程已经释放地址空间：它的贡献确实是 0，不算缺失读数。
            continue
        mem = read_pid_mem(proc_root, pid)
        if mem is None:
            unmeasured.append(pid)
            continue
        children.append(info["comm"])
        rss += mem[0]
        pss += mem[1]
        swap += mem[2]
    return {
        "root_rss": root_mem[0],
        "root_pss": root_mem[1],
        "root_swap": root_mem[2],
        "rss": rss,
        "pss": pss,
        "swap": swap,
        "children": sorted(children),
        "unmeasured": unmeasured,
    }


def count_warnings(log_path, start_offset, end_offset):
    """统计日志字节区间 [start, end) 内完整的 QML WARN 行数。"""
    if end_offset < start_offset:
        raise MeasurementError("shell 日志在空闲窗口内变短了")
    if end_offset == start_offset:
        return 0
    with open(log_path, "rb") as fh:
        skip_partial = False
        if start_offset > 0:
            fh.seek(start_offset - 1)
            skip_partial = fh.read(1) != b"\n"
        fh.seek(start_offset)
        chunk = fh.read(end_offset - start_offset)
    if skip_partial:
        newline = chunk.find(b"\n")
        if newline < 0:
            return 0
        chunk = chunk[newline + 1:]
    last_newline = chunk.rfind(b"\n")
    if last_newline < 0:
        return 0
    warns = 0
    for line in chunk[:last_newline + 1].split(b"\n"):
        if WARN_RE.search(ANSI_RE.sub(b"", line)):
            warns += 1
    return warns


def measure_idle_window(
    root_pid,
    window,
    log_path,
    *,
    proc_root="/proc",
    poll_interval=POLL_INTERVAL_S,
    clock=time.monotonic,
    sleep=time.sleep,
):
    if window <= 0:
        raise MeasurementError("空闲窗口必须为正数")
    if poll_interval <= 0:
        raise MeasurementError("轮询间隔必须为正数")
    accumulator = CpuAccumulator(root_pid)
    samples = 0
    max_children = 0
    child_names = []

    def observe(snapshot):
        nonlocal samples, max_children, child_names
        samples += 1
        accumulator.feed(snapshot)
        kids = snapshot["children"]
        if len(kids) > max_children:
            max_children = len(kids)
            child_names = sorted(kid["comm"] for kid in kids)

    # 先取基线样本，再在它之后定义 t0：窗口分母只覆盖 CPU 差值真正累计的
    # 时间段，基线扫描 /proc 的耗时不计入；基线样本本身仍计入 samples 与
    # child_proc_count 的观测。
    baseline = take_snapshot(proc_root, root_pid)
    try:
        log_off = os.path.getsize(log_path)
    except OSError as exc:
        raise MeasurementError("无法读取 shell 日志 %s：%s" % (log_path, exc))
    t0 = clock()
    observe(baseline)
    deadline = t0 + window
    while True:
        now = clock()
        if now >= deadline:
            break
        sleep(min(poll_interval, deadline - now))
        observe(take_snapshot(proc_root, root_pid))
    elapsed = clock() - t0
    if elapsed <= 0:
        raise MeasurementError("空闲窗口的 elapsed 不为正数")

    try:
        log_end = os.path.getsize(log_path)
    except OSError as exc:
        raise MeasurementError("无法获取 shell 日志 %s 的大小：%s" % (log_path, exc))
    warns = count_warnings(log_path, log_off, log_end)

    mem = read_tree_memory(proc_root, root_pid)

    pct = lambda ns: ns / (elapsed * 1e9) * 100.0
    return {
        "idle_cpu_pct": pct(accumulator.main_ns),
        "idle_tree_cpu_pct": pct(accumulator.tree_ns),
        "idle_rss_mb": mem["root_rss"],
        "idle_pss_mb": mem["root_pss"],
        "idle_swap_mb": mem["root_swap"],
        "idle_tree_rss_mb": mem["rss"],
        "idle_tree_pss_mb": mem["pss"],
        "idle_tree_swap_mb": mem["swap"],
        "child_proc_count": max_children,
        "qml_warn_count": warns,
        "samples": samples,
        "poll_interval_s": poll_interval,
        "child_names": child_names,
        "mem_child_names": mem["children"],
        "mem_unmeasured_pids": mem["unmeasured"],
    }


def format_metrics(result):
    return [
        "idle_cpu_pct=%.2f" % result["idle_cpu_pct"],
        "idle_tree_cpu_pct=%.2f" % result["idle_tree_cpu_pct"],
        "idle_rss_mb=%.1f" % result["idle_rss_mb"],
        "idle_tree_rss_mb=%.1f" % result["idle_tree_rss_mb"],
        "idle_pss_mb=%.1f" % result["idle_pss_mb"],
        "idle_tree_pss_mb=%.1f" % result["idle_tree_pss_mb"],
        "idle_swap_mb=%.1f" % result["idle_swap_mb"],
        "idle_tree_swap_mb=%.1f" % result["idle_tree_swap_mb"],
        "child_proc_count=%d" % result["child_proc_count"],
        "qml_warn_count=%d" % result["qml_warn_count"],
    ]


def main(argv=None):
    parser = argparse.ArgumentParser(description="采样 nosDshell 空闲指标")
    parser.add_argument("root_pid", type=int)
    parser.add_argument("window", type=float)
    parser.add_argument("log_path")
    args = parser.parse_args(argv)
    try:
        result = measure_idle_window(args.root_pid, args.window, args.log_path)
    except (MeasurementError, OSError, ValueError) as exc:
        print("空闲采样失败：%s" % exc, file=sys.stderr)
        return 1
    print(
        "空闲窗口内子进程数最大值：%d %s（子进程名是取到最大值那次采样的快照；"
        "这是采样下界，0 不代表窗口内没有 fork）"
        % (result["child_proc_count"], " ".join(result["child_names"])),
        file=sys.stderr,
    )
    print(
        "窗口结束时整树内存计入的子进程：%s；读数不全未计入：%s"
        % (
            " ".join(result["mem_child_names"]) or "<无>",
            " ".join(str(pid) for pid in result["mem_unmeasured_pids"]) or "<无>",
        ),
        file=sys.stderr,
    )
    print(
        "空闲采样：poll=%.2fs samples=%d "
        "(观察边界见 Scripts/test/lib/bench-idle.py 模块文档；"
        "child_proc_count 是采样到的下界)"
        % (result["poll_interval_s"], result["samples"]),
        file=sys.stderr,
    )
    if result["mem_unmeasured_pids"]:
        print("整树内存采样不完整，本轮作废", file=sys.stderr)
        return 1
    for line in format_metrics(result):
        print(line)
    return 0


if __name__ == "__main__":
    sys.exit(main())
