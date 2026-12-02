#!/usr/bin/env python3
"""Drive a plugin's test window (see start.sh) with synthetic X events.
usage: ui.py <plugin> <cmd> [args] [; <cmd> ...]   cmds: move x y | down x y | up x y | click x y | rclick x y | dclick x y |
       drag x1 y1 x2 y2 [button] | key <keysym> [shift|ctrl] | scroll x y n | shot name | sleep s"""
import sys, time, os, subprocess
from Xlib import X, display, protocol, XK
if len(sys.argv) < 3: sys.exit(__doc__)
PLUGIN = sys.argv[1]
S = os.environ.get('UITEST_DIR', '/tmp/jupiter-uitest/' + PLUGIN)
# Editor sizes (WIDTH, HEIGHT in each plugin's GUI module), for when the window has no name.
SIZES = {'ananke': (1120, 744), 'chaldene': (1240, 800), 'isonoe': (1060, 726), 'kspace': (1240, 800), 'taygete': (1556, 940)}
SIZE = SIZES.get(PLUGIN)
d = display.Display(open(S + '/display.txt').read().strip())
root = d.screen().root
def find(w, depth=0):
    best = None
    try:
        for c in w.query_tree().children:
            g = c.get_geometry()
            name = c.get_wm_name()
            if name == 'egui window' or ((g.width, g.height) == SIZE and best is None):
                best = c
                if name == 'egui window': return c
            r = find(c, depth + 1)
            if r is not None and (best is None or r.get_wm_name() == 'egui window'): best = r
    except Exception: pass
    return best
win = find(root)
state = 0
def ev(cls, x, y, detail, st):
    e = cls(time=X.CurrentTime, root=root, window=win, same_screen=1, child=X.NONE,
            root_x=x, root_y=y, event_x=x, event_y=y, state=st, detail=detail)
    win.send_event(e, propagate=False, event_mask=0); d.flush(); time.sleep(0.06)
def move(x, y, st=0): ev(protocol.event.MotionNotify, x, y, 0, st)
def press(x, y, b, st=0): ev(protocol.event.ButtonPress, x, y, b, st)
def release(x, y, b, st=0): ev(protocol.event.ButtonRelease, x, y, b, st)
BM = {1: X.Button1Mask, 2: X.Button2Mask, 3: X.Button3Mask}
def click(x, y, b=1, st=0):
    move(x, y, st); press(x, y, b, st); release(x, y, b, st | BM.get(b, 0)); time.sleep(0.12)
args = sys.argv[2:]
cmds, cur = [], []
for a in args:
    if a == ';': cmds.append(cur); cur = []
    else: cur.append(a)
if cur: cmds.append(cur)
for c in cmds:
    n = c[0]; a = c[1:]
    if n == 'move': move(int(a[0]), int(a[1])); time.sleep(0.15)
    elif n == 'click': click(int(a[0]), int(a[1]))
    elif n == 'sclick': click(int(a[0]), int(a[1]), 1, X.ShiftMask)
    elif n == 'rclick': click(int(a[0]), int(a[1]), 3)
    elif n == 'dclick': click(int(a[0]), int(a[1])); click(int(a[0]), int(a[1]))
    elif n == 'drag':
        x1, y1, x2, y2 = map(int, a[:4]); b = int(a[4]) if len(a) > 4 else 1
        move(x1, y1); press(x1, y1, b)
        for i in range(1, 9):
            move(x1 + (x2 - x1) * i // 8, y1 + (y2 - y1) * i // 8, BM[b])
        release(x2, y2, b, BM[b]); time.sleep(0.12)
    elif n == 'scroll':
        x, y, k = int(a[0]), int(a[1]), int(a[2]); move(x, y)
        for _ in range(abs(k)): click(x, y, 4 if k > 0 else 5)
    elif n == 'key':
        st = 0
        for m in a[1:]: st |= {'shift': X.ShiftMask, 'ctrl': X.ControlMask}[m]
        kc = d.keysym_to_keycode(XK.string_to_keysym(a[0]))
        ev(protocol.event.KeyPress, 5, 5, kc, st); ev(protocol.event.KeyRelease, 5, 5, kc, st); time.sleep(0.12)
    elif n == 'type':
        for ch in a[0]:
            ks = XK.string_to_keysym({' ': 'space'}.get(ch, ch)); kc = d.keysym_to_keycode(ks)
            ev(protocol.event.KeyPress, 5, 5, kc, 0); ev(protocol.event.KeyRelease, 5, 5, kc, 0)
        time.sleep(0.2)
    elif n == 'down': move(int(a[0]), int(a[1])); press(int(a[0]), int(a[1]), 1)
    elif n == 'up': release(int(a[0]), int(a[1]), 1, BM[1])
    elif n == 'sleep': time.sleep(float(a[0]))
    elif n == 'shot':
        time.sleep(0.25)
        subprocess.run(['import', '-display', d.get_display_name(), '-window', hex(win.id), f'{S}/{a[0]}.png'])
