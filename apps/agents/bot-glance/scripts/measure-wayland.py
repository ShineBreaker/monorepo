#!/usr/bin/env python3
"""在 Linux 私有网络/PID 空间和无头 Sway 内比较 bot-glance Release。

python3 -B measure-wayland.py RELEASE_DIR IDLE.webm NEW_OUTPUT_DIR
依赖 Pillow、unshare、dbus-run-session、sway/swaymsg、grim、wlrctl、wtype、
wl-copy/wl-paste、ffprobe、ldd；旧版另需 GStreamer VP9 alpha 插件。
只传可信的本机构建；输出目录必须不存在。两次测量请串行执行。
results.json 中 Pss/Rss/Private_Dirty 是 KiB，CPU 以一个逻辑核为 100%。
client 为已有实例，cold 为无实例（不清页缓存）；毫秒计至有效状态输出，
不含退出和清理。双进程版本的关窗崩溃、提前退出及超时滞留均返回非零；截图还应人工核对文本内容。
"""

import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import resource
import select
import shutil
from statistics import median
import subprocess as sp
import sys
import tempfile
import time
from xml.sax.saxutils import escape

from PIL import Image, ImageChops


CLOCK = time.monotonic
HZ = os.sysconf('SC_CLK_TCK')
TEXT = '今天下午三点开会，测试桌面助手。Wayland 123'


def save(path, data):
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + '\n')


def run(*args, **kw):
    return sp.check_output(args, timeout=8, text=True, **kw)


def stop(p):
    if p.poll() is None:
        p.terminate()
        try:
            p.wait(2)
        except sp.TimeoutExpired:
            p.kill()
            p.wait()


def isolated(args):
    # 白名单传递工具、字体和插件搜索路径；宿主显示、总线、音频、代理等一律不继承。
    out = args.output
    out.mkdir(mode=0o700)
    with tempfile.TemporaryDirectory(dir=out.parent, prefix='wl-') as tmp:
        root = Path(tmp)
        rt = root / 'r'
        if len(os.fsencode(rt)) > 68:
            raise ValueError('输出父目录过长，请缩短路径以容纳 Unix socket')
        env = {k: os.environ[k] for k in (
            'PATH', 'GUIX_LOCPATH', 'GUIX_PYTHONPATH', 'GUIX_GDK_PIXBUF_MODULE_FILES',
            'GST_PLUGIN_SYSTEM_PATH', 'XKB_CONFIG_ROOT', 'XDG_DATA_DIRS',
        ) if k in os.environ}
        for key, name in {'HOME': 'h', 'XDG_RUNTIME_DIR': 'r', 'TMPDIR': 'tmp',
                          'XDG_DATA_HOME': 'data', 'XDG_CONFIG_HOME': 'cfg',
                          'XDG_CACHE_HOME': 'cache', 'XDG_STATE_HOME': 'state',
                          'XDG_CONFIG_DIRS': 'etc'}.items():
            (root / name).mkdir(mode=0o700)
            env[key] = str(root / name)
        env.update(LANG='C.UTF-8', WLR_BACKENDS='headless', WLR_HEADLESS_OUTPUTS='1',
                   WLR_RENDERER='pixman', LIBGL_ALWAYS_SOFTWARE='1', GDK_BACKEND='wayland',
                   XDG_SESSION_TYPE='wayland', GSETTINGS_BACKEND='memory', GTK_A11Y='none',
                   DBUS_SYSTEM_BUS_ADDRESS=f'unix:path={rt}/no-system-bus',
                   PULSE_SERVER=f'unix:{rt}/no-pulse', PIPEWIRE_REMOTE='no-pipewire',
                   ALSA_CONFIG_PATH='/dev/null', GST_AUDIO_SINK='fakesink',
                   BOT_GLANCE_CONTROL_SOCKET=str(rt / 'control.sock'))
        # 不加载服务激活目录；总线本身也不在 /tmp 或宿主 runtime 建 socket。
        bus = root / 'session.conf'
        bus.write_text(f'''<busconfig><type>session</type><listen>unix:path={escape(str(rt))}/bus</listen>
<policy context="default"><allow send_destination="*"/><allow receive_sender="*"/>
<allow own="*"/></policy></busconfig>''')
        # 强制新 PID 空间；即使异常退出也由内核回收整组进程。禁止降级到宿主执行。
        cmd = ['unshare', '-Ucnpf', '--mount-proc', '--kill-child', 'dbus-run-session',
               f'--config-file={bus}', '--', sys.executable, '-B', str(Path(__file__).resolve()),
               str(args.release), str(args.video), str(out), '--worker',
               '--seconds', str(args.seconds), '--count', str(args.count)]
        sp.run(cmd, check=True, env=env, cwd=root, timeout=180 + 2 * args.seconds + 10 * args.count)


def seed(mode):
    cfg = Path(os.environ['XDG_CONFIG_HOME']) / 'bot-glance/config.toml'
    cfg.parent.mkdir(exist_ok=True)
    cfg.write_text(f'''[backends.alma]
enabled = false
[backends.dsh]
enabled = false
[dsh]
open_on_startup = false
[widget]
pos_x = 200
pos_y = 150
[pet]
enabled = true
mode = "{mode}"
assets_dir = {json.dumps(str(Path.cwd() / 'assets'))}
balance_enabled = false
ds_bot_enabled = false
[pet.quota]
thresholds = []
any_empty = false
all_empty = false
full = false
[pet.positions.main]
x = 200
y = 150
''')
    return cfg


def video_fixture(video, out):
    # 只复制单个 WebM；不解析用户的设置、插件清单或会话数据。
    assets = Path('assets')
    (assets / 'webm').mkdir(parents=True)
    clip = assets / 'webm/idle.webm'
    shutil.copyfile(video, clip)
    info = json.loads(run('ffprobe', '-v', 'error', '-of', 'json', '-show_entries',
                          'stream=codec_name,width,height,r_frame_rate:stream_tags=alpha_mode:format=duration', clip))
    stream, = info['streams']
    if (stream['codec_name'], stream['width'], stream['height']) != ('vp9', 640, 360) or not any(
            k.lower() == 'alpha_mode' and v == '1' for k, v in stream.get('tags', {}).items()):
        raise ValueError(info)
    info['sha256'] = hashlib.sha256(clip.read_bytes()).hexdigest()
    manifest = {'clickSoundEnabled': False, 'animationWeights': {'idle': 1, 'turn': 0, 'move': 0},
                'pets': [{'id': 'main', 'name': '基准', 'display': 'desktop', 'size': 462,
                          'fixedEnabled': True, 'balanceEnabled': False, 'whisperEnabled': False,
                          'position': {'corner': 'top-left', 'marginX': 200, 'marginY': 150}}],
                'animations': {'idle': ['idle'], 'turn': [], 'drag': [], 'clicks': [],
                               'moves': {'default': {}, 'actions': []}, 'categories': [], 'events': {}}}
    save(assets / 'config.jsonc', manifest)
    save(out / 'manifest.json', manifest)
    return info


def compositor(log):
    Path('sway.conf').write_text('xwayland disable\noutput * mode 1440x900\nfocus_follows_mouse no\n')
    sway = sp.Popen(['sway', '-c', str(Path('sway.conf').absolute())], stdout=log, stderr=log)
    rt = Path(os.environ['XDG_RUNTIME_DIR'])
    for _ in range(100):
        wl = [s for s in rt.glob('wayland-*') if s.is_socket()]
        ipc = list(rt.glob('sway-ipc.*.sock'))
        if wl and ipc:
            os.environ.update(WAYLAND_DISPLAY=wl[0].name, SWAYSOCK=str(ipc[0]))
            return sway
        if sway.poll() is not None:
            break
        time.sleep(.05)
    stop(sway)
    raise RuntimeError('Sway 未启动，检查 run.log')


def screenshot(path):
    run('grim', '-o', 'HEADLESS-1', path)
    with Image.open(path) as image:
        return image.convert('RGB')


def diff(a, b):
    # grim 默认不截鼠标。任一通道发生变化即计入，避免灰度舍入漏计。
    r, g, blue = ImageChops.difference(a, b).split()
    delta = ImageChops.lighter(ImageChops.lighter(r, g), blue)
    return {'pixels': a.width * a.height - delta.histogram()[0], 'box': delta.getbbox()}


def proc(pid):
    root = Path(f'/proc/{pid}')
    stat = (root / 'stat').read_text().rsplit(')', 1)[1].split()
    # stat 从第三列起；只取该线程组的 utime+stime，不计已退出的 CLI、UI 子进程。
    data = dict(pid=pid, t=CLOCK(), ticks=int(stat[11]) + int(stat[12]), threads=int(stat[17]),
                fds=len(list((root / 'fd').iterdir())))
    for line in (root / 'smaps_rollup').read_text().splitlines():
        key, _, val = line.partition(':')
        if key in ('Pss', 'Rss', 'Private_Dirty'):
            data[key] = int(val.split()[0])
    return data


def snapshot(daemon):
    # 私有 /proc 内枚举所有前端，避免只看连接标志漏掉断线残留或重复进程。
    ui = []
    for comm in Path('/proc').glob('[0-9]*/comm'):
        try:
            if comm.read_text().strip() == 'bot-glance-ui':
                ui.append(proc(int(comm.parent.name)))
        except (FileNotFoundError, ProcessLookupError):
            continue
    return {'daemon': proc(daemon.pid), 'ui': ui}


def resources(daemon, seconds):
    samples = [proc(daemon.pid)]
    for i in range(1, seconds + 1):
        time.sleep(max(0, samples[0]['t'] + i - CLOCK()))
        samples.append(proc(daemon.pid))
    elapsed = samples[-1]['t'] - samples[0]['t']
    cpu = 100 * (samples[-1]['ticks'] - samples[0]['ticks']) / HZ / elapsed
    return {'samples': samples, 'cpu_percent': cpu, 'elapsed': elapsed,
            'median': {key: median(s[key] for s in samples)
                       for key in ('Pss', 'Rss', 'Private_Dirty', 'threads', 'fds')}}


def status(binary, mode, cold, log):
    # 无实例时 --status 会成为常驻实例，不能把超时/退出当作输出延迟。
    start = CLOCK()
    p = sp.Popen([binary, '--status'], stdout=sp.PIPE, stderr=log)
    try:
        buf = b''
        while CLOCK() - start < 6:
            if not select.select([p.stdout], [], [], .25)[0]:
                continue
            block = os.read(p.stdout.fileno(), 65536)
            if not block:
                break
            buf += block
            if b'\ncompanion: ' in buf and buf.endswith(b'\n'):
                break
        elapsed = (CLOCK() - start) * 1000
        text = buf.decode()
        if not (text.startswith('bridge: ') and '\ndsh frontend: ' in text
                and f'\ncompanion: {mode};' in text and text.endswith('\n')):
            raise RuntimeError(f'无效 status: {text!r}')
        if cold:
            if p.poll() is None:
                run(binary, '--quit', stderr=log)
        if p.wait(4) != 0:
            raise RuntimeError('status 非零退出')
        return elapsed, text
    finally:
        stop(p)


def latency(binary, mode, cold, log, count):
    ms = []
    for _ in range(count):
        elapsed, text = status(binary, mode, cold, log)
        ms.append(elapsed)
    return {'ms': ms, 'median': median(ms), 'p95': sorted(ms)[math.ceil(.95 * count) - 1],
            'example': text}


def windows():
    def walk(node):
        if node.get('pid'):
            yield {k: node.get(k) for k in ('id', 'pid', 'app_id', 'name', 'rect')}
        for child in node['nodes'] + node['floating_nodes']:
            yield from walk(child)
    return list(walk(json.loads(run('swaymsg', '-rt', 'get_tree'))))


def cycle(binary, daemon, base, out, name, log):
    settings = name.startswith('settings')
    offset = os.fstat(log.fileno()).st_size
    run(binary, '--open-settings' if settings else '--big-bang', stderr=log)
    # 前端按需启动；慢启动不能误判为没打开，更不能放任它污染下一轮。
    deadline = CLOCK() + 8
    time.sleep(1.6)
    while True:
        change = diff(base, screenshot(out / f'{name}-open.png'))
        if change['pixels'] >= 5000 or CLOCK() >= deadline:
            break
        time.sleep(.25)
    tree = windows()
    data = {'diff': change, 'tree': tree, 'open': snapshot(daemon)}
    if change['pixels'] < 5000:
        data['error'] = '未见窗口'
    elif tree:
        run('swaymsg', f"[con_id={tree[0]['id']}] kill")
    else:
        # layer-shell 不进普通窗口树；直接点标题栏的关闭按钮，避免无焦点时丢 Esc。
        x, y, right, _ = change['box']
        run('swaymsg', f'seat seat0 cursor set {right - 38} {y + 43}')
        time.sleep(.2)
        run('wlrctl', 'pointer', 'click')
        time.sleep(.3)
        if diff(base, screenshot(out / f'{name}-click.png'))['pixels'] >= 5000:
            data['fallback'] = 'Escape'
            # 无头 seat 最初没有键盘；等 GDK 收到新增设备和焦点再投递按键。
            run('wtype', '-s', '500', '-k', 'Escape', '-s', '250')
    start = CLOCK()
    time.sleep(.4)
    data['early'] = snapshot(daemon)
    data['closed_diff'] = diff(base, screenshot(out / f'{name}-closed.png'))
    time.sleep(max(0, start + 4.5 - CLOCK()))
    data['before_timeout'] = snapshot(daemon)
    time.sleep(max(0, start + 6 - CLOCK()))
    data['after'] = snapshot(daemon)
    data['after_s'] = CLOCK() - start
    data['after_diff'] = diff(base, screenshot(out / f'{name}-after.png'))
    data['after_tree'] = windows()
    data['status'] = run(binary, '--status', stderr=log)
    # 进程消失不等于正常释放，按每次开关窗划分 panic 的证据。
    with open(log.name, 'rb') as stream:
        stream.seek(offset)
        data['panics'] = [s for s in stream.read().decode(errors='replace').splitlines()
                          if any(marker in s for marker in ('panicked at', 'already mutably borrowed', 'frontend exited abnormally'))]
    return data


def measure(args, log):
    out = args.output
    binary = args.release / 'bot-glance'
    report = {'started': time.strftime('%FT%T%z'), 'hz': HZ, 'video': video_fixture(args.video, out),
              'binaries': {}, 'sway': run('sway', '--version').strip()}
    for exe in (binary, args.release / 'bot-glance-ui'):
        if exe.is_file():
            (out / f'{exe.name}.ldd').write_text(run('ldd', exe))
            report['binaries'][exe.name] = {'sha256': hashlib.sha256(exe.read_bytes()).hexdigest(),
                                            'bytes': exe.stat().st_size}
    save(out / 'results.json', report)
    sway = compositor(log)
    try:
        # 私有 HOME 首次生成字体缓存时 IPC socket 可能已存在，事件循环却尚未就绪。
        for attempt in range(5):
            try:
                report['outputs'] = json.loads(run('swaymsg', '-rt', 'get_outputs', stderr=log))
                break
            except sp.CalledProcessError:
                if attempt == 4 or sway.poll() is not None:
                    raise
        base = screenshot(out / 'empty.png')
        for mode in ('badge', 'pet'):
            cfg = seed(mode)
            result = report[mode] = {}
            daemon = sp.Popen([binary], stderr=log, stdout=log)
            try:
                time.sleep(4)
                if daemon.poll() is not None:
                    raise RuntimeError('守护进程启动失败')
                result['status'] = run(binary, '--status', stderr=log)
                frames = []
                for i in range(3):
                    frames.append(screenshot(out / f'{mode}-{i}.png'))
                    time.sleep(.35)
                result['visible'] = diff(base, frames[0])
                result['motion'] = [diff(x, y) for x, y in zip(frames, frames[1:])]
                save(out / 'results.json', report)
                if (f'companion: {mode};' not in result['status'] or result['visible']['pixels'] < 100
                        or (mode == 'pet' and not all(s['pixels'] > 100 for s in result['motion']))):
                    raise RuntimeError(f'{mode} 未通过像素或状态校验')
                result['resources'] = resources(daemon, args.seconds)
                save(out / 'results.json', report)
                if mode == 'pet':
                    # 在 CPU 采样窗外再次取帧，避免把中途停播计成节省。
                    end = screenshot(out / 'pet-end.png')
                    time.sleep(.35)
                    result['end_motion'] = diff(end, screenshot(out / 'pet-end2.png'))
                    save(out / 'results.json', report)
                    if result['end_motion']['pixels'] <= 100:
                        raise RuntimeError('采样结束后未确认桌宠仍在播放')
                result['client'] = latency(binary, mode, False, log, args.count)
                print(mode, result['resources']['median'], result['resources']['cpu_percent'], flush=True)
                save(out / 'results.json', report)
                if mode == 'badge':
                    cycles = result['cycles'] = {}
                    run('wl-copy', TEXT)
                    if run('wl-paste', '-n') != TEXT:
                        raise RuntimeError('私有剪贴板写入失败')
                    for name in ('settings1', 'settings2', 'bang1', 'bang2'):
                        row = cycles[name] = cycle(binary, daemon, frames[-1], out, name, log)
                        save(out / 'results.json', report)
                        print(name, row['diff'], row['after_diff'], flush=True)
                        if row['after_diff']['pixels'] > 4000 or row['after_tree']:
                            row['error'] = '关窗失败，跳过同一实例的后续窗口测试'
                            save(out / 'results.json', report)
                            break
            finally:
                shutil.copyfile(cfg, out / f'{mode}.toml')
                if daemon.poll() is None:
                    stop(daemon)
            result['cold'] = latency(binary, mode, True, log, args.count)
            save(out / 'results.json', report)
    finally:
        stop(sway)
    report['finished'] = time.strftime('%FT%T%z')
    save(out / 'results.json', report)
    errors = []
    cycles = report['badge']['cycles']
    if len(cycles) != 4:
        errors.append('未完成全部开关窗场景')
    for name, row in cycles.items():
        if row.get('error') or row['panics'] or row['after']['ui']:
            errors.append(f"{name} 异常: {row.get('error')} {row['panics']} {row['after']['ui']}")
        if 'bot-glance-ui' in report['binaries']:
            identities = [[p['pid'] for p in row[step]['ui']] for step in ('open', 'early', 'before_timeout')]
            if len(identities[0]) != 1 or any(pids != identities[0] for pids in identities[1:]):
                errors.append(f'{name} 前端提前退出或重复启动: {identities}')
    report['errors'] = errors
    save(out / 'results.json', report)
    if errors:
        raise RuntimeError('; '.join(errors))
    print('完成', out)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ('release', 'video', 'output'):
        parser.add_argument(arg, type=lambda s: Path(s).resolve())
    parser.add_argument('--seconds', type=int, default=15)
    parser.add_argument('--count', type=int, default=20)
    parser.add_argument('--worker', action='store_true', help=argparse.SUPPRESS)
    args = parser.parse_args()
    if min(args.seconds, args.count) < 1:
        parser.error('采样时长与次数必须为正')
    if not args.worker:
        isolated(args)
        return
    if (Path(os.environ['XDG_RUNTIME_DIR']) != Path.cwd() / 'r'
            or not os.environ['DBUS_SESSION_BUS_ADDRESS'].startswith(f'unix:path={Path.cwd()}/r/bus')
            or any(k in os.environ for k in ('DISPLAY', 'WAYLAND_DISPLAY', 'SWAYSOCK'))):
        raise RuntimeError('隔离环境无效')
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    with (args.output / 'run.log').open('w') as log:
        measure(args, log)


if __name__ == '__main__':
    main()
