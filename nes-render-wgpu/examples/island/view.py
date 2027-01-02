"""Tk displays raw frames; all geometry and rendering stay in Rust."""
import subprocess
import sys
import tkinter as tk
import time

exe, width, height, backend, motion, *render_args = sys.argv[1:]
cmd = [exe, *render_args]
root = tk.Tk()
animated = motion == 'animated'
root.title('NES 3D  /  ' + ('Harbor' if animated else 'Beacon Island') + '  /  ' + backend)
canvas = tk.Label(root, borderwidth=0)
canvas.pack()
help_text = 'Drag: orbit   ·   Wheel: zoom   ·   Space: camera   ·   Esc: exit'
if animated:
    help_text += '   ·   P: play/pause   ·   ←/→: seek   ·   R: reset'
tk.Label(root, text=help_text,
         bg='#122141', fg='#b4eeee', pady=10).pack(fill='x')
yaw, pitch, distance = 0.57, 0.49, 13.4
spin = not animated
playing = animated
seconds = 0.0


def timeline(e):
    global playing, seconds
    if e.keysym == 'p':
        playing = not playing
    else:
        playing = False
        seconds = 0.0 if e.keysym == 'r' else max(0.0, seconds + (1 if e.keysym == 'Right' else -1))

last = time.monotonic()
previous = None
settle = 0


def press(e):
    global anchor, spin
    anchor = e.x, e.y, yaw, pitch
    spin = False


def drag(e):
    global yaw, pitch
    x, y, a, p = anchor
    yaw = a + (x - e.x) * 0.01
    pitch = min(1.45, max(0.03, p + (e.y - y) * 0.01))


def zoom(e):
    global distance
    distance = max(6, min(22, distance + (-1 if e.num == 4 or e.delta > 0 else 1)))


def toggle(e):
    global spin
    spin = not spin


def frame():
    global yaw, last, previous, seconds, settle
    now = time.monotonic()
    if spin:
        yaw += (now - last) * 0.32
    if playing:
        seconds += now - last
    last = now
    if previous != (yaw, pitch, distance, seconds):
        settle = 8 if '--taa' in render_args else 1
    if settle:
        settle -= 1
        previous = yaw, pitch, distance, seconds
        proc.stdin.write(f'{yaw} {pitch} {distance} {seconds}\n'.encode())
        proc.stdin.flush()
        n = int(width) * int(height) * 3
        data = proc.stdout.read(n)
        if len(data) != n:
            root.destroy()
            raise RuntimeError('incomplete NES frame')
        canvas.image = tk.PhotoImage(data=f'P6\n{width} {height}\n255\n'.encode() + data, format='PPM')
        canvas.configure(image=canvas.image)
    root.after(16, frame)


if animated:
    for event in ('<p>', '<r>', '<Left>', '<Right>'):
        root.bind(event, timeline)
canvas.bind('<Button-1>', press)
canvas.bind('<B1-Motion>', drag)
for event in ('<MouseWheel>', '<Button-4>', '<Button-5>'):
    canvas.bind(event, zoom)
root.bind('<space>', toggle)
root.bind('<Escape>', lambda e: root.destroy())
with subprocess.Popen(cmd + ['--stream'], stdin=subprocess.PIPE, stdout=subprocess.PIPE) as proc:
    frame()
    root.mainloop()
