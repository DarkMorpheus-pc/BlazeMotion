#!/usr/bin/env python3
"""Spike: Niri's org.gnome.Mutter.ScreenCast (no consent dialog) -> pipewiresrc -> encoder -> TS ring.
Usage: screencast_spike.py <connector> <seconds> <encoder: nvh265|nvh264|x264>
Prints JSON stats. Output segments are deleted afterwards (screen content is not kept)."""
import dbus, dbus.mainloop.glib, json, os, shutil, signal, subprocess, sys, time
from gi.repository import GLib

connector, secs, enc = sys.argv[1], int(sys.argv[2]), sys.argv[3]
load = subprocess.Popen(['vkcube','--c','100000']) if os.environ.get('LOAD') else None
time.sleep(2 if load else 0)
dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
bus = dbus.SessionBus()
NS = 'org.gnome.Mutter.ScreenCast'
sc = dbus.Interface(bus.get_object(NS, '/org/gnome/Mutter/ScreenCast'), NS)
sess_path = sc.CreateSession({})
sess = dbus.Interface(bus.get_object(NS, sess_path), NS + '.Session')
stream_path = sess.RecordMonitor(connector, {'cursor-mode': dbus.UInt32(1)})
stream = bus.get_object(NS, stream_path)
loop = GLib.MainLoop()
out = '/dev/shm/bm-spike'
shutil.rmtree(out, ignore_errors=True); os.makedirs(out)
ENC = {
 'nvh265': 'video/x-raw(memory:DMABuf) ! glupload ! glcolorconvert ! video/x-raw(memory:GLMemory),format=NV12 ! gldownload ! nvh265enc bitrate=20000 preset=p4 tune=ultra-low-latency gop-size=120 ! h265parse',
 'nvh264': 'video/x-raw(memory:DMABuf) ! glupload ! glcolorconvert ! video/x-raw(memory:GLMemory),format=NV12 ! gldownload ! nvh264enc bitrate=20000 preset=p4 tune=ultra-low-latency gop-size=120 ! h264parse',
 'x264':   'video/x-raw(memory:DMABuf) ! glupload ! glcolorconvert ! video/x-raw(memory:GLMemory),format=NV12 ! gldownload ! videoconvert ! x264enc bitrate=20000 speed-preset=ultrafast tune=zerolatency key-int-max=120 ! h264parse',
}
res = {}
def cpu_ticks(pid):
    f = open(f'/proc/{pid}/stat').read().rsplit(')', 1)[1].split()
    return int(f[11]) + int(f[12])
def rss_mb(pid):
    for l in open(f'/proc/{pid}/status'):
        if l.startswith('VmRSS'): return int(l.split()[1]) / 1024
def on_added(node):
    pipeline = (f'gst-launch-1.0 -e pipewiresrc path={node} do-timestamp=true ! {ENC[enc]} ! '
                f'splitmuxsink muxer-factory=mpegtsmux max-size-time=2000000000 max-files=8 location={out}/seg%05d.ts')
    p = subprocess.Popen(pipeline.split(), stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
    res['node'] = int(node)
    time.sleep(2)  # warm-up
    if p.poll() is not None:
        res['gst_died_early'] = p.communicate()[1].decode().strip().splitlines()[-6:]
        loop.quit(); return
    t0, c0 = time.time(), cpu_ticks(p.pid)
    def finish():
        t1, c1 = time.time(), cpu_ticks(p.pid)
        res['cpu_pct_of_one_core'] = round(100 * (c1 - c0) / os.sysconf('SC_CLK_TCK') / (t1 - t0), 2)
        res['rss_mb'] = round(rss_mb(p.pid), 1)
        p.send_signal(signal.SIGINT)
        try: err = p.communicate(timeout=10)[1].decode()
        except subprocess.TimeoutExpired: p.kill(); err = 'timeout'
        res['gst_exit'] = p.returncode
        res['stderr_tail'] = err.strip().splitlines()[-3:]
        segs = sorted(os.listdir(out))
        res['segments'] = len(segs)
        res['ring_bytes'] = sum(os.path.getsize(f'{out}/{s}') for s in segs)
        loop.quit()
        return False
    GLib.timeout_add_seconds(secs, finish)
stream.connect_to_signal('PipeWireStreamAdded', on_added, dbus_interface=NS + '.Stream')
sess.Start()
GLib.timeout_add_seconds(secs + 25, loop.quit)
loop.run()
try: sess.Stop()
except Exception: pass
shutil.rmtree(out, ignore_errors=True)
if load: load.terminate()
print(json.dumps(res, indent=1))
