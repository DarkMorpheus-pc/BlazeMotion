#!/usr/bin/env python3
"""Find a pipewiresrc caps/pipeline combination that negotiates with Niri's screencast node."""
import dbus, dbus.mainloop.glib, subprocess, sys, time, json
from gi.repository import GLib
dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
bus = dbus.SessionBus(); NS = 'org.gnome.Mutter.ScreenCast'
sc = dbus.Interface(bus.get_object(NS, '/org/gnome/Mutter/ScreenCast'), NS)
sess = dbus.Interface(bus.get_object(NS, sc.CreateSession({})), NS + '.Session')
stream = bus.get_object(NS, sess.RecordMonitor(sys.argv[1], {'cursor-mode': dbus.UInt32(1)}))
loop = GLib.MainLoop(); out = {}
CH = 'video/x-raw(memory:DMABuf) ! glupload ! glcolorconvert ! video/x-raw(memory:GLMemory),format=NV12 ! gldownload'
MESA = '__EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json'
TRIES = {
 'gl-default': 'pipewiresrc path={n} ! ' + CH + ' ! fpsdisplaysink video-sink=fakesink text-overlay=false signal-fps-measurements=true sync=false',
 'gl-mesa-egl': MESA + ' pipewiresrc path={n} ! ' + CH + ' ! fpsdisplaysink video-sink=fakesink text-overlay=false signal-fps-measurements=true sync=false',
}
def on_added(node):
    for name, tpl in TRIES.items():
        body = tpl.format(n=int(node)); env = dict(__import__('os').environ)
        while body.startswith(('__','GST_')):
            kv, body = body.split(' ',1); k,v = kv.split('=',1); env[k]=v
        cmd = 'stdbuf -oL gst-launch-1.0 -v ' + body
        p = subprocess.Popen(cmd.split(), stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env)
        time.sleep(6)
        if p.poll() is None:
            p.terminate(); so = p.communicate()[0].decode(); out[name] = 'running; fps msgs: ' + str([l.strip()[-110:] for l in so.splitlines() if 'rendered' in l][-2:]) + ' lines=' + str(len(so.splitlines()))
        else:
            err = p.communicate()[1].decode().strip().splitlines()
            out[name] = 'FAIL: ' + ' | '.join(l for l in err if 'rror' in l or 'negotiated' in l or 'HATA' in l)[:160]
    loop.quit()
stream.connect_to_signal('PipeWireStreamAdded', on_added, dbus_interface=NS + '.Stream')
sess.Start(); GLib.timeout_add_seconds(60, loop.quit); loop.run()
try: sess.Stop()
except Exception: pass
print(json.dumps(out, indent=1, ensure_ascii=False))
