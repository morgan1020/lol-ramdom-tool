"""Windows GPUI smoke-only benchmark. No global key/mouse input or profile reuse.

Requires psutil + pywin32. --capture also requires windows-capture 2, numpy and
opencv-python-headless. Run against a release build compiled with --features smoke.
"""
import argparse
import ctypes
import json
import math
import os
from pathlib import Path
import statistics
import subprocess
import tempfile
from time import perf_counter as now, sleep

import psutil
import win32api
import win32con as wc
import win32gui as gui
import win32process

ROOT = Path(__file__).resolve().parents[1]
TITLE = "英雄聯盟抽籤工具"
TRAY = "LoL.RandomTool.Tray"
MB = 2 ** 20


def summary(values):
    ordered = sorted(values)
    return {
        "samples": len(values),
        "median": round(statistics.median(ordered), 3),
        "p95": round(ordered[math.ceil(len(ordered) * .95) - 1], 3),
        "max": round(ordered[-1], 3),
    }


def owns(hwnd, pid):
    return gui.IsWindow(hwnd) and win32process.GetWindowThreadProcessId(hwnd)[1] == pid


def find(pid, tray=False):
    matches = []

    def visit(hwnd, _):
        if not owns(hwnd, pid):
            return
        if tray:
            if gui.GetClassName(hwnd) == TRAY:
                matches.append(hwnd)
        elif gui.IsWindowVisible(hwnd) and gui.GetWindowText(hwnd) == TITLE:
            matches.append(hwnd)

    gui.EnumWindows(visit, None)
    if len(matches) > 1:
        raise RuntimeError("duplicate GPUI windows")
    return next(iter(matches), None)


def wait(child, condition, error, timeout=5):
    end = now() + timeout
    while now() < end:
        if child.poll() is not None:
            raise RuntimeError(f"GPUI exited with code {child.returncode} during {error}")
        result = condition()
        if result:
            return result
        sleep(.002)
    raise TimeoutError(error)


def post(pid, hwnd, msg, wp, lp):
    if not owns(hwnd, pid):
        raise RuntimeError("GPUI test window no longer belongs to test process")
    gui.PostMessage(hwnd, msg, wp, lp)


def key(pid, hwnd, vk):
    scan = win32api.MapVirtualKey(vk, 0) << 16 | 1
    stamp = now()
    post(pid, hwnd, wc.WM_KEYDOWN, vk, scan)
    post(pid, hwnd, wc.WM_KEYUP, vk, scan | (3 << 30))
    return stamp


def interactive(child, hwnd, tick):
    tick.unlink(missing_ok=True)
    key(child.pid, hwnd, wc.VK_F11)
    wait(child, lambda: tick.exists() and tick.stat().st_size > 0, "input acknowledgement")


def memory(host):
    tree = [host, *host.children(recursive=True)]
    samples = [p.memory_full_info() for p in tree]
    return {
        "processes": len(tree),
        **{name: round(sum(getattr(m, name) for m in samples) / MB, 3)
           for name in ("uss", "rss", "private")},
        "handles": sum(p.num_handles() for p in tree),
    }


def steady(host, quick):
    sleep(.25 if quick else 6)
    host.cpu_percent()
    rows = []
    for _ in range(3 if quick else 11):
        sleep(.1 if quick else .45)
        rows.append(memory(host))
    return {
        "host_cpu_percent_one_core": host.cpu_percent(),
        "median": {k: statistics.median(row[k] for row in rows) for k in rows[0]},
        "raw": rows,
    }


def verify_draws(work, count):
    files = list(work.glob("gpui-smoke-*/application-data.json"))
    if len(files) != 1:
        raise RuntimeError("expected one isolated GPUI profile")
    stats = json.loads(files[0].read_text(encoding="utf-8"))["stats"]
    if len(stats) != 5 or any(sum(row.values()) != count for row in stats.values()):
        raise RuntimeError(f"expected {count} five-player draws, missing or repeated score")


def graphics(child, hwnd, count):
    from windows_capture import WindowsCapture

    frames = []
    capture = WindowsCapture(window_hwnd=hwnd, cursor_capture=False, minimum_update_interval=0)

    @capture.event
    def on_frame_arrived(frame, control):
        # Only keep timestamps and transient hashes, never capture other windows.
        pixels = frame.frame_buffer[frame.height // 4:frame.height * 3 // 4:4, ::4, 1]
        frames.append((frame.timespan / 1e7, hash(pixels.tobytes())))

    @capture.event
    def on_closed():
        pass

    control = capture.start_free_threaded()
    try:
        wait(child, lambda: frames, "Windows Graphics Capture first frame")
        if abs(now() - frames[-1][0]) > 2:
            raise RuntimeError("WGC and perf_counter clocks are not comparable")
        sleep(.5)
        result = {}
        for name, vk, duration in (("theme", wc.VK_F10, .4), ("draw", wc.VK_RETURN, 1.2)):
            times = []
            gaps = []
            counts = []
            for _ in range(count):
                start = key(child.pid, hwnd, vk)
                sleep(duration)
                snapshot = frames.copy()
                before = [fingerprint for t, fingerprint in snapshot if t < start][-1]
                changes = []
                for t, fingerprint in snapshot:
                    if start <= t < start + duration and fingerprint != before:
                        changes.append(t)
                        before = fingerprint
                if not changes:
                    raise RuntimeError(f"{name}: no central pixel change following input")
                times.append(round((changes[0] - start) * 1000, 3))
                counts.append(len(changes))
                gaps += [round((b - a) * 1000, 3) for a, b in zip(changes, changes[1:])]
            result[name] = {"first_change_ms": summary(times), "raw_ms": times,
                            "changed_frames": counts, "change_interval_ms": summary(gaps) if gaps else None}
        return result
    finally:
        control.stop()


def run(args, work):
    env = os.environ.copy()
    for name in ("LOL_ROOM_SERVICE_URL", "TAURI_SMOKE_CONFIG", "ELECTRON_RUN_AS_NODE"):
        env.pop(name, None)
    env.update(APPDATA=str(work), LOCALAPPDATA=str(work), TMP=str(work), TEMP=str(work),
               GPUI_SMOKE_BENCH="1")
    options = dict(cwd=work, env=env, creationflags=subprocess.CREATE_NO_WINDOW)
    tick = work / "interactive.tick"
    started = now()
    child = subprocess.Popen([args.exe], **options)
    try:
        pid = child.pid
        host = psutil.Process(pid)
        hwnd = wait(child, lambda: find(pid), "first GPUI window", 25)
        tray = wait(child, lambda: find(pid, tray=True), "tray window")
        sleep(.25)
        interactive(child, hwnd, tick)
        report = {"client": gui.GetClientRect(hwnd),
                  "dpi": ctypes.windll.user32.GetDpiForWindow(hwnd),
                  "cycles": [], "quick": args.quick}
        print("GPUI ready", report["client"], report["dpi"], flush=True)
        report["open"] = steady(host, args.quick)
        key(pid, hwnd, wc.VK_RETURN)
        sleep(1.15)
        verify_draws(work, 1)
        report["drawn"] = steady(host, args.quick)
        for i in range(args.cycles):
            key(pid, hwnd, wc.VK_F8)
            wait(child, lambda: not gui.IsWindow(hwnd), "destroy GPUI window")
            if find(pid):
                raise RuntimeError("window still active in tray")
            if i == 0:
                report["tray"] = steady(host, args.quick)
            elif i == args.cycles - 1:
                report["tray_final"] = steady(host, args.quick)
            sleep(.08)
            parked = memory(host)
            start = now()
            # Same callback as the left-click tray path. No system-wide input.
            post(pid, tray, wc.WM_APP + 5, 1, wc.WM_LBUTTONUP)
            hwnd = wait(child, lambda: find(pid), "restore GPUI window")
            visible = now()
            interactive(child, hwnd, tick)
            ready = now()
            sleep(.1)
            report["cycles"].append({
                "visible_ms": round((visible - start) * 1000, 3),
                "input_ack_ms": round((ready - start) * 1000, 3),
                "parked": parked, "restored": memory(host),
            })
            if (i + 1) % 10 == 0:
                print("cycles", i + 1, flush=True)
        report["restore"] = {k: summary([r[k] for r in report["cycles"]])
                             for k in ("visible_ms", "input_ack_ms")}
        report["open_final"] = steady(host, args.quick)
        # Verify that launching a second instance wakes the one already running.
        key(pid, hwnd, wc.VK_F8)
        wait(child, lambda: not gui.IsWindow(hwnd), "second launch preparation")
        subprocess.run([args.exe], **options, timeout=8, check=True)
        hwnd = wait(child, lambda: find(pid), "second launch restore")
        interactive(child, hwnd, tick)
        report["secondary_activation"] = True
        verify_draws(work, 1)
        if args.capture:
            # Preserve completed lifecycle data even if WGC is unavailable.
            args.output.parent.mkdir(parents=True, exist_ok=True)
            args.output.write_text(json.dumps(report, indent=2), encoding="utf-8")
            report["capture"] = graphics(child, hwnd, args.capture)
            verify_draws(work, 1 + args.capture)
        key(pid, hwnd, wc.VK_F9)
        if child.wait(timeout=8):
            raise RuntimeError("GPUI did not exit cleanly")
        report["elapsed_seconds"] = round(now() - started, 2)
        return report
    finally:
        if child.poll() is None:
            child.terminate()
            child.wait(timeout=5)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--exe", type=Path, default=ROOT / "src-gpui/target/release/lol-draw-gpui-preview.exe")
    p.add_argument("--output", type=Path, default=ROOT / "release/gpui-benchmark.json")
    p.add_argument("--cycles", type=int, default=50)
    p.add_argument("--capture", type=int, default=0, help="WGC samples per interaction after memory checks")
    p.add_argument("--quick", action="store_true", help="shorter settling time for smoke runs only")
    args = p.parse_args()
    if args.cycles < 1 or args.capture < 0:
        p.error("positive cycle count and nonnegative capture count required")
    args.exe = args.exe.resolve()
    binary = args.exe.read_bytes()
    if not binary.startswith(b"MZ") or b"GPUI_SMOKE_BENCH" not in binary:
        p.error("expected isolated GPUI --features smoke binary")
    del binary
    ctypes.windll.user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
    with tempfile.TemporaryDirectory(prefix="lol-gpui-", ignore_cleanup_errors=True) as tmp:
        report = run(args, Path(tmp))
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(report, indent=2), encoding="utf-8")
    for name in ("open", "drawn", "tray", "tray_final", "open_final"):
        if name in report:
            print(name, report[name]["median"])
    print("restore", report["restore"])
    print("results", args.output)


if __name__ == "__main__":
    main()
