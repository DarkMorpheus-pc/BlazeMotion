#!/usr/bin/env python3
"""A/B/A FPS benchmark: GPU-bound vkcube (MangoHud log) with and without the replay buffer recording.

Usage: bench_fps.py [seconds_per_phase=20] [--game-gpu N]
Needs: mangohud, vkcube, target/release/{blaze-motiond,blaze-capture,blazectl}.
Phases: A baseline -> B recording (daemon, buffer_mode=always) -> C baseline.
Prints avg FPS, 1% low and frametime p99 per phase.
"""
import csv, glob, os, shutil, signal, subprocess, sys, time

secs = int(sys.argv[1]) if len(sys.argv) > 1 and sys.argv[1].isdigit() else 20
gpu = sys.argv[sys.argv.index('--game-gpu') + 1] if '--game-gpu' in sys.argv else '1'
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
rel = os.path.join(root, 'target/release')
logdir = '/tmp/bm-mangologs'


def run_game(tag):
    shutil.rmtree(logdir, ignore_errors=True); os.makedirs(logdir)
    env = dict(os.environ, MANGOHUD='1',
               MANGOHUD_CONFIG=f'output_folder={logdir},autostart_log=3,log_duration={secs - 6}')
    p = subprocess.Popen(['vkcube', '--wsi', 'wayland', '--width', '1920', '--height', '1080',
                          '--present_mode', '1', '--gpu_number', gpu, '--c', '100000000'],
                         env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(secs)
    p.send_signal(signal.SIGTERM); p.wait(timeout=10)
    logs = [f for f in glob.glob(f'{logdir}/*.csv') if 'summary' not in f]
    if not logs:
        return None
    fps = []; ft = []
    with open(logs[0]) as f:
        rows = list(csv.reader(f))
    hdr = next(i for i, r in enumerate(rows) if r and r[0] == 'fps')
    for r in rows[hdr + 1:]:
        try:
            fps.append(float(r[0])); ft.append(float(r[1]))
        except (ValueError, IndexError):
            pass
    if not fps:
        return None
    ft.sort()
    p99 = ft[max(0, int(len(ft) * 0.99) - 1)]
    res = dict(tag=tag, frames=len(ft), avg_fps=round(1000 * len(ft) / sum(ft), 1),
               low1_fps=round(1000 / p99, 1), frametime_p99_ms=round(p99, 2))
    print(res, flush=True)
    return res


def main():
    a = run_game('A baseline')
    env = dict(os.environ, XDG_CONFIG_HOME='/tmp/bm-bench-cfg', XDG_STATE_HOME='/tmp/bm-bench-state')
    shutil.rmtree('/tmp/bm-bench-cfg', ignore_errors=True)
    daemon = subprocess.Popen([f'{rel}/blaze-motiond'], env=env, stdout=subprocess.DEVNULL,
                              stderr=subprocess.DEVNULL, start_new_session=True)
    time.sleep(6)
    try:
        st = subprocess.run([f'{rel}/blazectl', 'status'], capture_output=True, text=True, env=env).stdout
        recording = '"recording"' in st
        print('recording:', recording, flush=True)
        # CPU/RSS of the helper during phase B
        b = run_game('B recording')
        pid = subprocess.run(['pgrep', '-x', 'blaze-capture'], capture_output=True, text=True).stdout.split()
        if pid:
            for line in open(f'/proc/{pid[0]}/status'):
                if line.startswith(('VmRSS', 'RssAnon', 'RssFile', 'RssShmem')):
                    print(line.strip())
    finally:
        daemon.terminate(); daemon.wait(timeout=10)
    c = run_game('C baseline')
    if a and b and c:
        base = (a['avg_fps'] + c['avg_fps']) / 2
        print(f"avg FPS delta while recording: {100 * (b['avg_fps'] - base) / base:+.1f}% (baseline {base:.1f})")
        base_low = (a['low1_fps'] + c['low1_fps']) / 2
        print(f"1% low delta: {100 * (b['low1_fps'] - base_low) / base_low:+.1f}% (baseline {base_low:.1f})")


main()
