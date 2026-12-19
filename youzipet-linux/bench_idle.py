"""Measure isolated X11 pet frame submissions while resting and interacting."""
import argparse
import json
import math
import os
from pathlib import Path
import queue
import re
import socket
import subprocess
from tempfile import TemporaryDirectory
import threading
import time

import bench_wardrobe
import wardrobe


def cpu_seconds(pid):
    # Fields after the final ')' begin with stat field 3 (state).
    fields = Path(f'/proc/{pid}/stat').read_text().rsplit(')', 1)[1].split()
    return (int(fields[11]) + int(fields[12])) / os.sysconf('SC_CLK_TCK')


def capture_port_available():
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as probe:
        try:
            probe.bind(('0.0.0.0', 7901))
        except OSError:
            return False
    return True


def measure(root, seconds):
    catalog = json.loads((root / 'data/character_catalog.json').read_bytes())
    binary = Path(__file__).resolve().parent / 'target/release/youzipet-linux'
    cases = (
        ('breathing', {}, None),
        ('no-sway', {'YOUZIPET_NO_SWAY': '1'}, None),
        ('no-sway-no-blink', {'YOUZIPET_NO_SWAY': '1', 'YOUZIPET_NO_BLINK': '1'}, None),
        ('no-sway-feed', {'YOUZIPET_NO_SWAY': '1'}, 1),
        ('no-sway-dance', {'YOUZIPET_NO_SWAY': '1'}, 2),
        ('no-sway-feed-power-saver',
         {'YOUZIPET_NO_SWAY': '1', 'YOUZIPET_POWER_SAVER': '1'}, 1),
        ('no-sway-face-toggle', {'YOUZIPET_NO_SWAY': '1'}, 4),
    )
    results = {}
    with TemporaryDirectory(prefix='nes-idle-bench-') as temporary:
        parent = Path(temporary)
        layers = parent / 'layers'
        layers.mkdir()
        wardrobe.write_outfit_bundle(root, catalog, catalog['presets'][0], layers)
        for name, flags, action in cases:
            if action == 4 and not capture_port_available():
                print(json.dumps({name: {'skipped': 'UDP 7901 is already in use'}}), flush=True)
                continue
            folder = parent / name
            folder.mkdir(mode=0o700)
            env = {key: value for key, value in os.environ.items()
                   if not key.startswith('YOUZIPET_')}
            env.update(XDG_RUNTIME_DIR=str(folder), XDG_CONFIG_HOME=str(folder / 'config'),
                       TMPDIR=str(folder), YOUZIPET_PERF='1',
                       YOUZIPET_TRAY_PIPE=str(folder / 'control'),
                       YOUZIPET_NO_WARDROBE_PREWARM='1', **flags)
            events = queue.Queue()
            with subprocess.Popen([binary, layers], env=env, stdin=subprocess.PIPE,
                                  stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                  text=True) as pet:
                def drain(stream=pet.stdout, output=events):
                    for line in stream:
                        output.put(line.strip())
                    output.put(None)

                reader = threading.Thread(target=drain, daemon=True)
                reader.start()
                lines = []
                try:
                    deadline = time.monotonic() + 45
                    while True:
                        line = events.get(timeout=max(0, deadline - time.monotonic()))
                        if line is None:
                            raise RuntimeError(f'{name} exited before its first frame: {lines}')
                        lines.append(line)
                        match = re.search(r'X11 window (0x[\da-f]+)\)', line)
                        if match:
                            xid = int(match[1], 16)
                            break
                    cpu_started = cpu_seconds(pet.pid)
                    started = time.monotonic()
                    if action is not None:
                        bench_wardrobe.press_button(xid, action)
                    if action == 4:
                        # No camera helper is configured. Exercise only the local UDP listener.
                        try:
                            pet.wait(timeout=seconds / 2)
                        except subprocess.TimeoutExpired:
                            if capture_port_available():
                                raise RuntimeError('face button did not enable the UDP listener')
                            bench_wardrobe.press_button(xid, 4)
                            release_deadline = time.monotonic() + 2
                            while not capture_port_available():
                                if time.monotonic() >= release_deadline:
                                    raise RuntimeError('face button did not release UDP 7901')
                                time.sleep(0.01)
                        else:
                            raise RuntimeError(f'{name} quit while capture was active')
                    try:
                        pet.wait(timeout=seconds / 2 if action == 4 else seconds)
                    except subprocess.TimeoutExpired:
                        pass
                    else:
                        raise RuntimeError(f'{name} quit during measurement')
                    elapsed = time.monotonic() - started
                    cpu = cpu_seconds(pet.pid) - cpu_started
                    bench_wardrobe.press_button(xid, 5)
                    if pet.wait(timeout=10):
                        raise RuntimeError(f'{name} failed on exit')
                    reader.join(timeout=5)
                    if reader.is_alive():
                        raise RuntimeError('pet log reader did not finish')
                    while not events.empty():
                        if (line := events.get()) is not None:
                            lines.append(line)
                    match = re.search(r'exit submitted frames (\d+)', '\n'.join(lines))
                    if match is None:
                        raise RuntimeError(f'frame counter missing: {lines}')
                    result = dict(submitted_frames=int(match[1]), observed_ms=round(elapsed * 1000, 1),
                                  process_cpu_ms=round(cpu * 1000, 1), exit_code=pet.returncode)
                    # Count includes startup frames, excludes the early-return exit press.
                    results[name] = result
                    print(json.dumps({name: result}), flush=True)
                    progress = folder / 'config/nes-youzipet/progress.json'
                    if action == 1 and json.loads(progress.read_bytes()).get('affinity') != 3:
                        raise RuntimeError('feed action did not persist the expected affinity')
                    if (folder / 'config/nes-youzipet/appearance.json').exists():
                        raise RuntimeError('idle measurement unexpectedly saved an outfit')
                finally:
                    if pet.poll() is None:
                        pet.kill()
                        pet.wait()
    return results


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('checkout', type=Path)
    parser.add_argument('--seconds', type=float, default=5.0)
    args = parser.parse_args()
    if not math.isfinite(args.seconds) or args.seconds <= 0:
        parser.error('seconds must be positive and finite')
    measure(args.checkout.resolve(), args.seconds)
