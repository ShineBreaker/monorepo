#!/usr/bin/env python3
"""bench.sh 空闲窗口采样器的确定性测试。

每个用例都在临时目录里搭一棵假的 /proc 树：不读取任何真实进程或真实会话，
所以期望值是精确的。
"""

from __future__ import annotations

import importlib.util
import shutil
import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True

SCRIPT_DIR = Path(__file__).resolve().parent
MODULE_PATH = SCRIPT_DIR / "lib" / "bench-idle.py"
MS = 1_000_000


def load_bench_idle():
    spec = importlib.util.spec_from_file_location("bench_idle", MODULE_PATH)
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


BENCH = load_bench_idle()


def write_stat(path: Path, pid: int, comm: str, state: str, ppid: int, starttime: int, num_threads: int) -> None:
    # comm 之后的第 3..24 字段；第 4 字段是 ppid，第 22 字段是 starttime。
    fields = [
        state, str(ppid), "1", "1", "0", "-1", "4194304",
        "0", "0", "0", "0", "0", "0", "0", "0", "20", "0",
        str(num_threads), "0", str(starttime), "0", "0",
    ]
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(("%d (%s) %s\n" % (pid, comm, " ".join(fields))).encode())


def write_process(
    root: Path,
    pid: int,
    ppid: int,
    comm: str,
    starttime: int,
    threads: dict[int, int],
    *,
    tgid: int | None = None,
    state: str = "S",
    rss_kb: int | None = None,
    pss_kb: int | None = None,
    swap_kb: int = 0,
) -> None:
    proc = root / str(pid)
    write_stat(proc / "stat", pid, comm, state, ppid, starttime, len(threads))
    status = "Name:\t%s\nTgid:\t%d\n" % (comm, pid if tgid is None else tgid)
    if rss_kb is not None:
        status += "VmRSS:\t%d kB\nVmSwap:\t%d kB\n" % (rss_kb, swap_kb)
    (proc / "status").write_text(status, encoding="utf-8")
    (proc / "comm").write_text(comm + "\n", encoding="utf-8")
    for tid, ns in threads.items():
        task = proc / "task" / str(tid)
        task.mkdir(parents=True, exist_ok=True)
        (task / "schedstat").write_text("%d 0 0\n" % ns, encoding="utf-8")
        if tid == pid:
            # Linux 还会把主线程暴露在 /proc/<pid>/schedstat。
            (proc / "schedstat").write_text("%d 0 0\n" % ns, encoding="utf-8")
    if pss_kb is not None:
        (proc / "smaps_rollup").write_text("Pss:\t%d kB\n" % pss_kb, encoding="utf-8")


class FakeProcTree:
    def __init__(self, directory: str):
        self.root = Path(directory) / "proc"
        self.root.mkdir()

    def add(self, pid: int, ppid: int, comm: str, starttime: int, threads: dict[int, int], **kwargs) -> None:
        write_process(self.root, pid, ppid, comm, starttime, threads, **kwargs)

    def set_thread_ns(self, pid: int, tid: int, ns: int) -> None:
        task = self.root / str(pid) / "task" / str(tid)
        task.mkdir(parents=True, exist_ok=True)
        (task / "schedstat").write_text("%d 0 0\n" % ns, encoding="utf-8")
        if tid == pid:
            (self.root / str(pid) / "schedstat").write_text("%d 0 0\n" % ns, encoding="utf-8")

    def drop_process(self, pid: int) -> None:
        proc = self.root / str(pid)
        if proc.exists():
            shutil.rmtree(proc)


def build_example_tree(root: Path) -> FakeProcTree:
    """根进程 100（主线程 11 ms，工作线程 29 ms）-> 子进程 200（7 ms）
    -> 孙进程 300（线程 301 13 ms）：进程树合计 60 ms，主进程 40 ms。

    内存：主进程 RSS 2048 kB / PSS 1024 kB / Swap 0，子进程 200 为
    512/256/1024 kB，孙进程 300 为 3072/1536/0 kB——整树合计
    5632/2816/1024 kB = 5.5/2.75/1.0 MB，只看主进程会漏掉 3.5 MB RSS。"""
    tree = FakeProcTree(str(root))
    tree.add(
        100, 1, "quickshell", 5000,
        {100: 11 * MS, 101: 29 * MS},
        rss_kb=2048, pss_kb=1024,
    )
    tree.add(200, 100, "helper", 5001, {200: 7 * MS}, rss_kb=512, pss_kb=256, swap_kb=1024)
    tree.add(
        300, 200, "grand", 5002, {300: 0, 301: 13 * MS},
        rss_kb=3072, pss_kb=1536,
    )
    return tree


class SnapshotTests(unittest.TestCase):
    def test_snapshot_sums_every_thread_once(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tree = build_example_tree(Path(tmp))
            # 暴露在顶层的线程（Tgid != pid）既不能当成第二个进程，
            # 也不能在领导者的任务统计里被重复计入。
            tree.add(101, 1, "quickshell", 5010, {101: 29 * MS}, tgid=100)
            snapshot = BENCH.take_snapshot(str(tree.root), 100)

            self.assertEqual(sum(snapshot["cpu"].values()), 60 * MS)
            main_ns = sum(v for key, v in snapshot["cpu"].items() if key[0] == 100)
            self.assertEqual(main_ns, 40 * MS)
            self.assertEqual(sorted(c["pid"] for c in snapshot["children"]), [200, 300])
            keys = list(snapshot["cpu"])
            self.assertEqual(len(keys), len(set(keys)))
            self.assertEqual(len([k for k in keys if k[0] == 100]), 2)

    def test_unreadable_files_never_become_zero(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tree = build_example_tree(Path(tmp))
            (tree.root / "100" / "task" / "101" / "schedstat").write_text("garbage\n", encoding="utf-8")
            snapshot = BENCH.take_snapshot(str(tree.root), 100)
            root_tids = {k[2] for k in snapshot["cpu"] if k[0] == 100}
            self.assertEqual(root_tids, {100})
            self.assertEqual(sum(snapshot["cpu"].values()), 11 * MS + 7 * MS + 13 * MS)

    def test_exit_race_child_is_not_counted(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tree = build_example_tree(Path(tmp))
            # 子进程的 stat/status 还能读到，但 task 目录已随退出消失：
            # read_pid_threads 返回 None 表示该进程已经退出，不能计入
            # child_proc_count，也不能留下 CPU 基线。
            tree.add(201, 100, "race", 5003, {})
            snapshot = BENCH.take_snapshot(str(tree.root), 100)
            self.assertEqual(sorted(c["pid"] for c in snapshot["children"]), [200, 300])
            self.assertNotIn(201, {key[0] for key in snapshot["cpu"]})

    def test_root_must_be_readable_and_alive(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tree = build_example_tree(Path(tmp))
            tree.drop_process(100)
            with self.assertRaises(BENCH.MeasurementError):
                BENCH.take_snapshot(str(tree.root), 100)

        with tempfile.TemporaryDirectory() as tmp:
            tree = build_example_tree(Path(tmp))
            write_stat(tree.root / "100" / "stat", 100, "quickshell", "Z", 1, 5000, 2)
            with self.assertRaises(BENCH.MeasurementError):
                BENCH.take_snapshot(str(tree.root), 100)


class AccumulatorTests(unittest.TestCase):
    def test_deltas_sum_to_60ms_and_survive_races(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tree = build_example_tree(Path(tmp))
            # 基线全为 0，随后烧掉 11 + 29 + 7 + 13 = 60 ms。
            for pid, tids in ((100, (100, 101)), (200, (200,)), (300, (300, 301))):
                for tid in tids:
                    tree.set_thread_ns(pid, tid, 0)
            acc = BENCH.CpuAccumulator(100)
            acc.feed(BENCH.take_snapshot(str(tree.root), 100))

            for pid, tids, add in ((100, (100, 101), (11, 29)), (200, (200,), (7,)), (300, (300, 301), (0, 13))):
                for tid, ns_ms in zip(tids, add):
                    tree.set_thread_ns(pid, tid, ns_ms * MS)
            acc.feed(BENCH.take_snapshot(str(tree.root), 100))
            self.assertEqual(acc.tree_ns, 60 * MS)
            self.assertEqual(acc.main_ns, 40 * MS)

            # 工作线程的 schedstat 变得不可读，同时主线程增加 2 ms：
            # 不可读的任务不记成 0、保留原基线，其余线程继续累计。
            (tree.root / "100" / "task" / "101" / "schedstat").write_text("?\n", encoding="utf-8")
            tree.set_thread_ns(100, 100, 13 * MS)
            tree.set_thread_ns(200, 200, 10 * MS)
            acc.feed(BENCH.take_snapshot(str(tree.root), 100))
            self.assertEqual(acc.tree_ns, 65 * MS)
            self.assertEqual(acc.main_ns, 42 * MS)

            # 工作线程恢复可读：漏掉的那段区间要整体计入。
            tree.set_thread_ns(100, 101, 33 * MS)
            acc.feed(BENCH.take_snapshot(str(tree.root), 100))
            self.assertEqual(acc.tree_ns, 69 * MS)
            self.assertEqual(acc.main_ns, 46 * MS)

            # 已退出的进程不再贡献任何 CPU（它在两次采样之间的最后一段
            # 区间无从得知，不编造）。
            tree.drop_process(300)
            acc.feed(BENCH.take_snapshot(str(tree.root), 100))
            self.assertEqual(acc.tree_ns, 69 * MS)
            self.assertEqual(acc.main_ns, 46 * MS)

            # 启动时间变了（pid 被复用）时从自己的基线重新开始。
            write_stat(tree.root / "200" / "stat", 200, "helper", "S", 100, 9999, 1)
            tree.set_thread_ns(200, 200, 100 * MS)
            acc.feed(BENCH.take_snapshot(str(tree.root), 100))
            self.assertEqual(acc.tree_ns, 69 * MS)

    def test_process_seen_once_has_no_fabricated_cpu(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tree = FakeProcTree(tmp)
            tree.add(100, 1, "quickshell", 5000, {100: 0})
            acc = BENCH.CpuAccumulator(100)
            acc.feed(BENCH.take_snapshot(str(tree.root), 100))
            tree.add(400, 100, "short", 6000, {400: 50 * MS})
            acc.feed(BENCH.take_snapshot(str(tree.root), 100))
            self.assertEqual(acc.tree_ns, 0)
            tree.set_thread_ns(400, 400, 55 * MS)
            acc.feed(BENCH.take_snapshot(str(tree.root), 100))
            self.assertEqual(acc.tree_ns, 5 * MS)


class TreeMemoryTests(unittest.TestCase):
    """整树内存：只读主进程会漏算 daemon/helper，缺失读数不得当成 0 MB。"""

    def test_tree_memory_sums_root_and_descendants(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tree = build_example_tree(Path(tmp))
            mem = BENCH.read_tree_memory(str(tree.root), 100)
            # 主进程单独的值不变，整树合计把子进程 200 与孙进程 300 算进去。
            self.assertEqual((mem["root_rss"], mem["root_pss"], mem["root_swap"]), (2.0, 1.0, 0.0))
            self.assertEqual((mem["rss"], mem["pss"], mem["swap"]), (5.5, 2.75, 1.0))
            self.assertEqual(sorted(mem["children"]), ["grand", "helper"])
            self.assertEqual(mem["unmeasured"], [])

    def test_missing_child_reading_is_not_counted_as_zero(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tree = build_example_tree(Path(tmp))
            # 只缺 smaps_rollup（PSS 读不到）：整个进程都不计入合计，
            # 不能拿它的 RSS 顶进去，也不能把 PSS 补成 0。
            (tree.root / "300" / "smaps_rollup").unlink()
            mem = BENCH.read_tree_memory(str(tree.root), 100)
            self.assertEqual((mem["rss"], mem["pss"], mem["swap"]), (2.5, 1.25, 1.0))
            self.assertEqual(mem["unmeasured"], [300])
            self.assertEqual(mem["children"], ["helper"])

            # 整个 status 读不到（进程在扫描与读取之间退出）：同样不计入。
            (tree.root / "200" / "status").unlink()
            mem = BENCH.read_tree_memory(str(tree.root), 100)
            self.assertEqual((mem["rss"], mem["pss"], mem["swap"]), (2.0, 1.0, 0.0))
            self.assertEqual(mem["unmeasured"], [200, 300])
            self.assertEqual(mem["children"], [])

    def test_zombie_child_contributes_nothing_and_is_not_unmeasured(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tree = FakeProcTree(tmp)
            tree.add(100, 1, "quickshell", 5000, {100: 0}, rss_kb=2048, pss_kb=1024)
            # 僵尸已经释放地址空间：贡献确实是 0，不是缺失读数。
            tree.add(200, 100, "defunct", 5001, {200: 0}, state="Z")
            mem = BENCH.read_tree_memory(str(tree.root), 100)
            self.assertEqual((mem["rss"], mem["pss"], mem["swap"]), (2.0, 1.0, 0.0))
            self.assertEqual(mem["unmeasured"], [])
            self.assertEqual(mem["children"], [])

    def test_root_memory_must_be_readable(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tree = build_example_tree(Path(tmp))
            (tree.root / "100" / "smaps_rollup").unlink()
            with self.assertRaises(BENCH.MeasurementError):
                BENCH.read_tree_memory(str(tree.root), 100)

        with tempfile.TemporaryDirectory() as tmp:
            tree = build_example_tree(Path(tmp))
            tree.drop_process(100)
            with self.assertRaises(BENCH.MeasurementError):
                BENCH.read_tree_memory(str(tree.root), 100)


class WarningCountTests(unittest.TestCase):
    def test_sgr_normalization_and_window_edges(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            log = Path(tmp) / "bench.log"
            pre = b"\x1b[33m  WARN\x1b[97m scene\x1b[0m: before window\n"
            log.write_bytes(pre)
            start = log.stat().st_size
            lines = [
                b"\x1b[33m  WARN\x1b[97m scene\x1b[0m: QML FileView failed\n",
                b"\x1b[33m  WARN\x1b[97m qml\x1b[0m: \x1b[36m[20261230-000000]\x1b[0m \x1b[35mLogger\x1b[0m x\n",
                b"\x1b[38:2::255:0:0m  WARN\x1b[97m scene\x1b[0m: colon csi\n",
                b"  WARN scene: plain\n",
                b"  WARN qml: plain\n",
                b"  WARN: qs:@/qs/QtQuick/Item.qml:12: boom\n",
                b"  WARN: Process failed to start: cava\n",
                b"  WARN qt.qpa.services: Failed to register\n",
                b"  WARN: something else\n",
                b"  WARNING: not a warn\n",
            ]
            log.write_bytes(pre + b"".join(lines))
            end = log.stat().st_size
            self.assertEqual(BENCH.count_warnings(str(log), start, end), 7)
            # 起始位置落在行中间时，窗口之前的那行不计入。
            self.assertEqual(BENCH.count_warnings(str(log), len(pre) - 5, end), 7)

            # 末尾没写完的行在补齐之前不计入。
            log.write_bytes(pre + b"".join(lines) + b"  WARN scene: cut")
            end_partial = log.stat().st_size
            self.assertEqual(BENCH.count_warnings(str(log), start, end_partial), 7)
            # 窗口结束之后才补完的告警不属于本窗口。
            log.write_bytes(pre + b"".join(lines) + b"  WARN scene: cut off\n  WARN scene: after\n")
            self.assertEqual(BENCH.count_warnings(str(log), start, end_partial), 7)
            self.assertEqual(BENCH.count_warnings(str(log), start, log.stat().st_size), 9)
            with self.assertRaises(BENCH.MeasurementError):
                BENCH.count_warnings(str(log), log.stat().st_size, start)


class MeasureTests(unittest.TestCase):
    def test_idle_window_end_to_end_and_metric_format(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            tree = build_example_tree(work)
            for pid, tids in ((100, (100, 101)), (200, (200,)), (300, (300, 301))):
                for tid in tids:
                    tree.set_thread_ns(pid, tid, 0)
            log = work / "bench.log"
            log.write_bytes(b"pre\n")

            state = {"t": 0.0, "step": 0}

            def clock() -> float:
                return state["t"]

            def sleep(seconds: float) -> None:
                state["step"] += 1
                state["t"] += seconds
                if state["step"] == 1:
                    for pid, tid, ns in (
                        (100, 100, 11 * MS),
                        (100, 101, 29 * MS),
                        (200, 200, 7 * MS),
                        (300, 301, 13 * MS),
                    ):
                        tree.set_thread_ns(pid, tid, ns)
                    with open(log, "ab") as fh:
                        fh.write(b"\x1b[33m  WARN\x1b[97m scene\x1b[0m: first\n")
                elif state["step"] == 2:
                    with open(log, "ab") as fh:
                        fh.write(b"  WARN qml: second\n")

            result = BENCH.measure_idle_window(
                100, 1.0, str(log), proc_root=str(tree.root),
                poll_interval=0.5, clock=clock, sleep=sleep,
            )
            self.assertAlmostEqual(result["idle_tree_cpu_pct"], 6.0, places=6)
            self.assertAlmostEqual(result["idle_cpu_pct"], 4.0, places=6)
            self.assertEqual(result["idle_rss_mb"], 2.0)
            self.assertEqual(result["idle_pss_mb"], 1.0)
            self.assertEqual(result["idle_swap_mb"], 0.0)
            self.assertEqual(result["idle_tree_rss_mb"], 5.5)
            self.assertEqual(result["idle_tree_pss_mb"], 2.75)
            self.assertEqual(result["idle_tree_swap_mb"], 1.0)
            self.assertEqual(result["child_proc_count"], 2)
            self.assertEqual(result["qml_warn_count"], 2)
            self.assertEqual(result["samples"], 3)
            self.assertEqual(
                BENCH.format_metrics(result),
                [
                    "idle_cpu_pct=4.00",
                    "idle_tree_cpu_pct=6.00",
                    "idle_rss_mb=2.0",
                    "idle_tree_rss_mb=5.5",
                    "idle_pss_mb=1.0",
                    "idle_tree_pss_mb=2.8",
                    "idle_swap_mb=0.0",
                    "idle_tree_swap_mb=1.0",
                    "child_proc_count=2",
                    "qml_warn_count=2",
                ],
            )

    def test_window_starts_after_baseline_snapshot(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            tree = build_example_tree(work)
            for pid, tids in ((100, (100, 101)), (200, (200,)), (300, (300, 301))):
                for tid in tids:
                    tree.set_thread_ns(pid, tid, 0)
            log = work / "bench.log"
            log.write_bytes(b"")

            state = {"t": 0.0}
            snap_times = []
            real_snapshot = BENCH.take_snapshot

            def snapshot(proc_root, root_pid):
                result = real_snapshot(proc_root, root_pid)
                snap_times.append(round(state["t"], 3))
                if len(snap_times) == 1:
                    # 基线期间写入的警告不属于空闲窗口。
                    with open(log, "ab") as fh:
                        fh.write(b" WARN scene: baseline-only\n")
                    # 基线扫描本身耗时 30ms：它发生在窗口开始之前，不计入分母。
                    state["t"] += 0.03
                return result

            def clock() -> float:
                return state["t"]

            def sleep(seconds: float) -> None:
                state["t"] += seconds
                if len(snap_times) == 1:
                    for pid, tid, ns in (
                        (100, 100, 11 * MS),
                        (100, 101, 29 * MS),
                        (200, 200, 7 * MS),
                        (300, 301, 13 * MS),
                    ):
                        tree.set_thread_ns(pid, tid, ns)

            BENCH.take_snapshot = snapshot
            try:
                result = BENCH.measure_idle_window(
                    100, 1.0, str(log), proc_root=str(tree.root),
                    poll_interval=0.5, clock=clock, sleep=sleep,
                )
            finally:
                BENCH.take_snapshot = real_snapshot

            # 窗口从基线样本之后开始：elapsed 恰为 1.0s，CPU 百分比不被
            # 基线扫描时间稀释。
            self.assertEqual(snap_times, [0.0, 0.53, 1.03])
            self.assertAlmostEqual(result["idle_tree_cpu_pct"], 6.0, places=6)
            self.assertAlmostEqual(result["idle_cpu_pct"], 4.0, places=6)
            self.assertEqual(result["samples"], 3)
            self.assertEqual(result["qml_warn_count"], 0)
            # 基线样本仍然为 child_proc_count 提供观测。
            self.assertEqual(result["child_proc_count"], 2)

    def test_tail_window_boundary_is_sampled_at_deadline(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            tree = build_example_tree(work)
            for pid, tids in ((100, (100, 101)), (200, (200,)), (300, (300, 301))):
                for tid in tids:
                    tree.set_thread_ns(pid, tid, 0)
            log = work / "bench.log"
            log.write_bytes(b"")

            state = {"t": 0.0}
            snap_times = []
            real_snapshot = BENCH.take_snapshot
            # 窗口 1.2s、轮询 0.5s：尾段剩 0.2s，必须在 deadline 上补一次
            # 采样，否则最后 0.2s 的 CPU 会被丢掉。
            schedule = {
                0.5: {100: {100: 11 * MS, 101: 29 * MS}, 200: {200: 7 * MS}, 300: {301: 13 * MS}},
                1.0: {100: {100: 11 * MS, 101: 29 * MS}, 200: {200: 7 * MS}, 300: {301: 13 * MS}},
                1.2: {100: {100: 16 * MS, 101: 29 * MS}, 200: {200: 7 * MS}, 300: {301: 13 * MS}},
            }

            def snapshot(proc_root, root_pid):
                result = real_snapshot(proc_root, root_pid)
                snap_times.append(round(state["t"], 3))
                return result

            def clock() -> float:
                return state["t"]

            def sleep(seconds: float) -> None:
                state["t"] = round(state["t"] + seconds, 3)
                for pid, threads in schedule.get(state["t"], {}).items():
                    for tid, ns in threads.items():
                        tree.set_thread_ns(pid, tid, ns)

            BENCH.take_snapshot = snapshot
            try:
                result = BENCH.measure_idle_window(
                    100, 1.2, str(log), proc_root=str(tree.root),
                    poll_interval=0.5, clock=clock, sleep=sleep,
                )
            finally:
                BENCH.take_snapshot = real_snapshot

            self.assertEqual(snap_times, [0.0, 0.5, 1.0, 1.2])
            self.assertEqual(result["samples"], 4)
            # 尾段新增的 5ms 主线程 CPU 也要计入：总 65ms / 1.2s。
            self.assertAlmostEqual(result["idle_tree_cpu_pct"], 65.0 / 12.0, places=6)
            self.assertAlmostEqual(result["idle_cpu_pct"], 45.0 / 12.0, places=6)

    def test_root_exit_mid_window_fails_instead_of_zero(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            tree = build_example_tree(work)
            log = work / "bench.log"
            log.write_bytes(b"")
            state = {"t": 0.0}

            def clock() -> float:
                return state["t"]

            def sleep(seconds: float) -> None:
                state["t"] += seconds
                tree.drop_process(100)

            with self.assertRaises(BENCH.MeasurementError):
                BENCH.measure_idle_window(
                    100, 1.0, str(log), proc_root=str(tree.root),
                    poll_interval=0.5, clock=clock, sleep=sleep,
                )


if __name__ == "__main__":
    unittest.main()
