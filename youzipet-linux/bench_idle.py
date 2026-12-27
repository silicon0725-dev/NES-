"""Measure isolated X11 pet frame submissions while resting and interacting."""
import argparse
import json
import math
import os
from pathlib import Path
import queue
import re
import socket
import struct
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


def exercise_capture(events, lines):
    """Replay local OpenSeeFace input; require timeout before disabling capture."""
    def expect(active):
        deadline = time.monotonic() + 3
        marker = f'YouZiPet perf: tracking live={str(active).lower()}'
        while True:
            try:
                line = events.get(timeout=max(0, deadline - time.monotonic()))
            except queue.Empty:
                raise RuntimeError(f'missing {marker}: {lines[-8:]}') from None
            if line is None:
                raise RuntimeError(f'pet exited during tracking: {lines[-8:]}')
            lines.append(line)
            if line == marker:
                return

    packet = bytearray(1785)
    struct.pack_into('<4f', packet, 12, 640, 360, 1, 1)
    struct.pack_into('<3f', packet, 49, 180, 0, 90)
    struct.pack_into('<12f', packet, 73 + 36 * 4, *([1] * 12))
    struct.pack_into('<2f', packet, 345 + 30 * 8, 320, 180)
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sender:
        sender.connect(('127.0.0.1', 7901))
        sender.send(packet)
        expect(True)
        # Neutral calibration, then right wink, tilt, open mouth and smile.
        for i in range(125):
            if i == 55:
                struct.pack_into('<f', packet, 20, 0)
                struct.pack_into('<3f', packet, 49, 198, 0, 98)
                struct.pack_into('<f', packet, 1729 + 48, 0.4)
            if i == 90:
                struct.pack_into('<f', packet, 20, 1)
                struct.pack_into('<f', packet, 1729 + 8, 0.8)
            sender.send(packet)
            time.sleep(0.016)
        # Traffic alone must not keep a stale face alive. Keep malformed frames
        # arriving beyond 700 ms, including complete packets without a camera.
        no_camera = bytearray(packet)
        struct.pack_into('<f', no_camera, 12, 0)
        non_finite = bytearray(packet)
        struct.pack_into('<f', non_finite, 345 + 30 * 8, float('nan'))
        invalid_packets = (bytes(packet[:100]), bytes(no_camera), bytes(non_finite))
        for i in range(75):
            sender.send(invalid_packets[i % len(invalid_packets)])
            time.sleep(0.016)
        expect(False)
        required = (
            ('neutral mouth', 'ExpressionLook(Base, TrackedClosed)', 'lids=[false, false]'),
            ('open mouth', 'ExpressionLook(Base, TrackedOpen)', 'lids=[false, false]'),
            ('right wink', 'ExpressionLook(Base, TrackedOpen)', 'lids=[true, false]'),
            ('smile', 'ExpressionLook(Smile, TrackedOpen)', 'lids=[false, false]'),
        )
        for label, look, lids in required:
            if not any(look in line and lids in line for line in lines):
                expressions = [line for line in lines if 'perf: expression ' in line]
                raise RuntimeError(f'missing applied {label}: {expressions}')
        if capture_port_available():
            raise RuntimeError('timeout closed the listener')
        sender.send(packet)
        expect(True)


def exercise_animation(pet, xid, events, lines):
    """Check clock and submitted frame counters through the real control channel."""
    def command(*commands):
        pet.stdin.write("\n".join(commands) + "\n")
        pet.stdin.flush()

    def snapshot():
        command("perf-animation-state")
        deadline = time.monotonic() + 3
        while True:
            try:
                line = events.get(timeout=max(0, deadline - time.monotonic()))
            except queue.Empty:
                raise RuntimeError(f"animation snapshot timed out: {lines[-8:]}") from None
            if line is None:
                raise RuntimeError(f"pet exited during animation replay: {lines[-8:]}")
            lines.append(line)
            if line.startswith("YouZiPet perf: animation "):
                state = dict(field.split("=", 1) for field in line.split()[3:])
                presented = state.pop("presented_dance", None)
                if presented is None:
                    raise RuntimeError("rebuild the Release pet for presented_dance diagnostics")
                values = {key: value == "true" if key in ("paused", "slow") else float(value)
                          for key, value in state.items()}
                return dict(values, presented_dance=presented)

    def frozen(first, second):
        if not first["paused"] or not second["paused"]:
            raise RuntimeError(f"interaction cleared pause: {first}, {second}")
        for key in ("time", "dance", "squash_age", "frames"):
            if first[key] != second[key]:
                raise RuntimeError(f"paused {key} changed: {first}, {second}")

    bench_wardrobe.press_button(xid, 2)
    time.sleep(0.2)
    command("pause-animation")
    time.sleep(0.25)
    paused = snapshot()
    time.sleep(0.35)
    frozen(paused, snapshot())
    command("slow-animation", "resume-animation")
    before = snapshot()
    started = time.monotonic()
    time.sleep(0.5)
    slow = snapshot()
    elapsed = time.monotonic() - started
    advance = slow["time"] - before["time"]
    if slow["paused"] or not slow["slow"] or not 0.35 < advance / elapsed < 0.65:
        raise RuntimeError(f"slow clock mismatch: {before}, {slow}, elapsed={elapsed}")
    if abs((slow["dance"] - before["dance"]) - advance) > 0.0001:
        raise RuntimeError(f"dance did not follow animation clock: {before}, {slow}")
    if slow["frames"] <= before["frames"]:
        raise RuntimeError("resume did not present new frames")
    command("pause-animation")
    time.sleep(0.15)
    bench_wardrobe.press_button(xid, 1)
    # Hearts use real time. Wait for those to finish before testing frozen squash.
    time.sleep(3.0)
    fed = snapshot()
    if fed["squash_age"] != 0.0:
        raise RuntimeError(f"paused feedback expired or advanced: {fed}")
    time.sleep(0.35)
    frozen(fed, snapshot())
    def switch_frozen(previous, expected):
        # X11 and the control pipe can be serviced in either order. Wait for
        # the sampled pose to reach the renderer, not just the selection change.
        action = 'stand' if expected == 'none' else 'dance'
        bench_wardrobe.press_button(xid, bench_wardrobe.PET_ACTIONS.index(action))
        deadline = time.monotonic() + 3
        while True:
            state = snapshot()
            if not state['paused'] or state['time'] != previous['time']:
                raise RuntimeError(f"pose switch advanced the frozen clock: {state}")
            if state['presented_dance'] == expected and state['frames'] > previous['frames']:
                if state['dance'] != (-1.0 if expected == 'none' else 0.0):
                    raise RuntimeError(f"unexpected frozen pose phase: {state}")
                return state
            if time.monotonic() >= deadline:
                raise RuntimeError(f"expected presented pose {expected}, got {state}")
            time.sleep(0.02)

    stand = switch_frozen(fed, 'none')
    switched = switch_frozen(stand, 'wave')
    time.sleep(0.3)
    frozen(switched, snapshot())
    # The first two dance clicks selected step and wave; stand preserves the index.
    cycle = ("twist swing hop elastic flip sidestep paw disco waltz penguin nod "
             "starjump rocket shuffle groove ribbonstep heeltap heartbounce bowbeat sway step wave").split()
    previous = switched
    for expected in cycle:
        previous = switch_frozen(previous, expected)
    command("normal-speed", "resume-animation")
    time.sleep(0.7)
    resumed = snapshot()
    if (resumed["paused"] or resumed["slow"] or resumed["frames"] <= previous["frames"]
            or resumed["presented_dance"] != previous["presented_dance"]
            or resumed["squash_age"] != -1.0 or resumed["dance"] <= 0.0):
        raise RuntimeError(f"resume did not complete feedback: {resumed}")
    return dict(paused_dance=True, half_speed=True, paused_feed=True,
                paused_stand=True, paused_switch=True, presented_cycle=cycle, resumed=True)


def measure(root, seconds, *, replay_face=False, replay_animation=False):
    actions = bench_wardrobe.PET_ACTIONS
    face = actions.index('face') if 'face' in actions else None
    if replay_face and face is None:
        raise ValueError('Face replay unavailable: the face button is hidden in this build')
    catalog = wardrobe.load_catalog(root)
    catalog['presets'] = wardrobe.wardrobe_defaults(catalog)
    binary = Path(__file__).resolve().parent / 'target/release/youzipet-linux'
    cases = (
        ('breathing', {}, None),
        ('home-greeting', {'YOUZIPET_IDLE': 'home'}, None),
        ('no-sway', {'YOUZIPET_NO_SWAY': '1'}, None),
        ('no-sway-no-blink', {'YOUZIPET_NO_SWAY': '1', 'YOUZIPET_NO_BLINK': '1'}, None),
        ('no-sway-feed', {'YOUZIPET_NO_SWAY': '1'}, 1),
        ('no-sway-dance', {'YOUZIPET_NO_SWAY': '1'}, 2),
        ('no-sway-feed-power-saver',
         {'YOUZIPET_NO_SWAY': '1', 'YOUZIPET_POWER_SAVER': '1'}, 1),
    )
    if face is not None:
        cases += (('no-sway-face-toggle', {'YOUZIPET_NO_SWAY': '1'}, face),)
    if replay_face:
        cases = (('no-sway-face-replay', {'YOUZIPET_NO_SWAY': '1'}, face),)
    if replay_animation:
        cases = (("animation-replay", {"YOUZIPET_NO_SWAY": "1",
                  "YOUZIPET_NO_BLINK": "1", "YOUZIPET_HIDE_BUBBLE": "1"}, None),)
    results = {}
    with TemporaryDirectory(prefix='nes-idle-bench-') as temporary:
        parent = Path(temporary)
        layers = parent / 'layers'
        layers.mkdir()
        wardrobe.write_outfit_bundle(root, catalog, catalog['presets'][0], layers, animate_ears=True, tracked_mouth=True)
        for name, flags, action in cases:
            if face is not None and action == face and not capture_port_available():
                if replay_face:
                    raise RuntimeError('replay requires unused UDP 7901')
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
                    animation_checks = (exercise_animation(pet, xid, events, lines)
                                        if replay_animation else None)
                    if action is not None:
                        bench_wardrobe.press_button(xid, action)
                    if face is not None and action == face:
                        # No camera helper is configured. Exercise only the local UDP listener.
                        try:
                            pet.wait(timeout=seconds / 2)
                        except subprocess.TimeoutExpired:
                            if capture_port_available():
                                raise RuntimeError('face button did not enable the UDP listener')
                            if replay_face:
                                exercise_capture(events, lines)
                            bench_wardrobe.press_button(xid, face)
                            release_deadline = time.monotonic() + 2
                            while not capture_port_available():
                                if time.monotonic() >= release_deadline:
                                    raise RuntimeError('face button did not release UDP 7901')
                                time.sleep(0.01)
                        else:
                            raise RuntimeError(f'{name} quit while capture was active')
                    try:
                        pet.wait(timeout=seconds / 2 if face is not None and action == face else seconds)
                    except subprocess.TimeoutExpired:
                        pass
                    else:
                        raise RuntimeError(f'{name} quit during measurement')
                    elapsed = time.monotonic() - started
                    cpu = cpu_seconds(pet.pid) - cpu_started
                    bench_wardrobe.press_button(xid, bench_wardrobe.QUIT_BUTTON)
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
                    frames = int(match[1])
                    if not frames:
                        raise RuntimeError(f'{name} exited without submitting a frame')
                    result = dict(submitted_frames=frames, observed_ms=round(elapsed * 1000, 1),
                                  process_cpu_ms=round(cpu * 1000, 1), exit_code=pet.returncode)
                    result['dialogue_font'] = next((line.removeprefix('Loaded dialogue font: ')
                                                    for line in lines if line.startswith('Loaded dialogue font: ')),
                                                   'bitmap')
                    # Count includes startup frames, excludes the early-return exit press.
                    if replay_face:
                        states = [line.split('live=')[-1] for line in lines
                                  if line.startswith('YouZiPet perf: tracking live=')]
                        if states != ['true', 'false', 'true', 'false']:
                            raise RuntimeError(f'unexpected tracking transitions: {states}')
                        result['tracking'] = states
                    if animation_checks is not None:
                        result["animation"] = animation_checks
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
    replay = parser.add_mutually_exclusive_group()
    replay.add_argument('--replay-animation', action='store_true',
                        help='test Release pause, half-speed dance, frozen feed, switch and resume')
    replay.add_argument('--replay-face', action='store_true',
                        help='test synthetic capture, malformed traffic timeout, reconnect and toggle off')
    args = parser.parse_args()
    if args.replay_face and 'face' not in bench_wardrobe.PET_ACTIONS:
        parser.error('Face replay unavailable: the face button is hidden in this build')
    if not math.isfinite(args.seconds) or args.seconds <= 0:
        parser.error('seconds must be positive and finite')
    measure(args.checkout.resolve(), args.seconds, replay_face=args.replay_face,
            replay_animation=args.replay_animation)
