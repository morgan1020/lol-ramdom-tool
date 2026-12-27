"""Capture only the disposable GPUI window and verify its isolated statistics."""
from pathlib import Path
import importlib.util
import os
import json
import subprocess
import sys
import tempfile
import time
import ctypes
import win32con as wc
import cv2
from windows_capture import WindowsCapture

spec = importlib.util.spec_from_file_location("bench", Path(__file__).with_name("gpui-benchmark.py"))
b = importlib.util.module_from_spec(spec)
spec.loader.exec_module(b)


def exercise(exe, directory):
    if b'GPUI_SMOKE_BENCH' not in exe.read_bytes():
        raise ValueError('requires --features smoke')
    env = dict(os.environ, GPUI_SMOKE_BENCH="1", GPUI_SMOKE_MENU="1", APPDATA=str(directory),
               LOCALAPPDATA=str(directory), TEMP=str(directory), TMP=str(directory))
    env.pop("LOL_ROOM_SERVICE_URL", None)
    out = b.ROOT / "release/gpui-ui-smoke"
    out.mkdir(parents=True, exist_ok=True)
    proc = subprocess.Popen([exe], env=env, cwd=directory, creationflags=subprocess.CREATE_NO_WINDOW)
    capture = None
    try:
        hwnd = b.wait(proc, lambda: b.find(proc.pid), "GPUI", 20)
        b.interactive(proc, hwnd, directory / "interactive.tick")
        width = b.gui.GetClientRect(hwnd)[2]
        gear_x, stats_x, toolbar_y = width - 181, width - 353, 32
        cap = WindowsCapture(window_hwnd=hwnd, cursor_capture=False)
        snapshots = []
        latest = None
        measure_hero = False
        probe = None
        frames = set()
        face_positions = []
        gear_centers = []
        gear_accents = []

        @cap.event
        def on_frame_arrived(frame, control):
            nonlocal latest
            latest = frame.frame_buffer.copy()
            area = probe
            if area:
                x, y = area
                region = latest[y-14:y+14, x-14:x+14, :3]
                frames.add(region.tobytes())
                if x == gear_x:
                    # Track the silhouette. The production gear must stay monochrome.
                    blue, _, red = cv2.split(region)
                    gear_accents.append(cv2.countNonZero(cv2.threshold(cv2.subtract(red, blue), 45, 255, cv2.THRESH_BINARY)[1]))
                    mask = cv2.inRange(region, (0,0,0), (205,180,180))
                    m = cv2.moments(mask)
                    if m["m00"]:
                        gear_centers.append((m["m10"]/m["m00"], m["m01"]/m["m00"]))
            if measure_hero:
                h, w = latest.shape[:2]
                crop = latest[int(h*.47):int(h*.71), int(w*.18):int(w*.55), :3]
                # Gold dice glyph in the dark theme, BGRA from Windows Graphics Capture.
                box = cv2.inRange(crop, (40, 140, 200), (155, 240, 255))
                contours, _ = cv2.findContours(box, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_SIMPLE)
                x, _, width, height = max((cv2.boundingRect(c) for c in contours),
                                          key=lambda rect: rect[2] * rect[3], default=(0,0,0,0))
                if min(width, height) > 25:
                    face_positions.append(x + width / 2)

        @cap.event
        def on_closed():
            pass

        capture = cap.start_free_threaded()

        def snap(name):
            time.sleep(.4)
            b.wait(proc, lambda: latest is not None, name)
            b.interactive(proc, hwnd, directory / "interactive.tick")
            if not cv2.imwrite(str(out / (name + ".png")), latest):
                raise RuntimeError(name)
            snapshots.append(name)

        def press(vk):
            b.key(proc.pid, hwnd, vk)
            time.sleep(.15)

        def click(x, y):
            point = x | (y << 16)
            for msg, flags in [(wc.WM_MOUSEMOVE, 0), (wc.WM_LBUTTONDOWN, 1), (wc.WM_LBUTTONUP, 0)]:
                b.post(proc.pid, hwnd, msg, flags, point)
                time.sleep(.04)
            time.sleep(.2)

        def delivery():
            saved = next(directory.glob("gpui-smoke-*/application-data.json"))
            return json.loads(saved.read_bytes())["discord"]

        if os.environ.get("GPUI_SMOKE_EMPTY"):
            def hand(name, x, y):
                b.post(proc.pid, hwnd, wc.WM_MOUSEMOVE, 0, x | (y << 16))
                snap(name)
                return latest[260:500, 55:490, :3].copy()

            snap("waiting")
            closed = hand("rest", 475, 115)
            spread = hand("spread", 250, 380)
            returned = hand("returned", 475, 115)
            assert cv2.norm(closed, spread, cv2.NORM_L1) > 100000, "fan did not expand"
            assert cv2.norm(closed, returned, cv2.NORM_L1) < 1000, "fan did not settle"
            press(wc.VK_F10)
            hand("spread-dark", 250, 380)
            press(wc.VK_F9)
            assert proc.wait(timeout=8) == 0
            print(snapshots)
            return

        snap("roster")
        for label, x in [("gear", gear_x), ("stats", stats_x)]:
            frames.clear()
            probe = (x, toolbar_y)
            b.post(proc.pid, hwnd, wc.WM_MOUSEMOVE, 0, x | (toolbar_y << 16))
            time.sleep(1.05 if label == "gear" else .75)
            probe = None
            print(label, "hover frames", len(frames))
            assert len(frames) >= 4, label
            if label == "gear":
                assert len(gear_centers) >= 4
                assert max(gear_accents) == 0, "unexpected gear marker"
                for axis in zip(*gear_centers):
                    assert max(axis) - min(axis) < 1.5, "gear center wobble"
            still = latest[toolbar_y-14:toolbar_y+14, x-14:x+14, :3].copy()
            time.sleep(.28)
            assert cv2.norm(still, latest[toolbar_y-14:toolbar_y+14, x-14:x+14, :3], cv2.NORM_L1) < 300, label
        b.post(proc.pid, hwnd, wc.WM_MOUSEMOVE, 0, 500 | (100 << 16))
        time.sleep(.2)
        def prefs():
            return json.loads(next(directory.glob("gpui-smoke-*/application-data.json")).read_bytes())["preferences"]

        click(gear_x, toolbar_y)
        snap("unified-settings")
        click(694, 242)
        snap("auto-apply-consent")
        press(wc.VK_ESCAPE)
        assert not prefs().get("autoApplyRoles")
        press(wc.VK_ESCAPE)
        press(wc.VK_F6)
        press(wc.VK_F13)
        time.sleep(.65)
        snap("manual-protected")
        press(wc.VK_ESCAPE)
        click(gear_x, toolbar_y)
        snap("paused-settings")
        click(694, 204)
        press(wc.VK_ESCAPE)
        time.sleep(.9)
        snap("automatic")
        assert prefs()["followLobby"]
        press(wc.VK_F17)
        time.sleep(1.1)
        snap("pairing-consent")
        assert not prefs().get("groupSync")
        press(wc.VK_ESCAPE)
        press(wc.VK_F18)
        press(wc.VK_F14)
        snap("paired")
        click(gear_x, toolbar_y)
        snap("team-settings")
        press(wc.VK_ESCAPE)
        press(wc.VK_F15)
        snap("interrupted")
        click(938, 636)
        snap("interrupted-details")
        press(wc.VK_ESCAPE)
        press(wc.VK_F16)
        click(gear_x, toolbar_y)
        click(694, 330)
        snap("sync-setup")
        assert not prefs().get("groupSync")
        press(wc.VK_ESCAPE)
        click(694, 212)
        snap("manual-selected")
        assert not prefs()["followLobby"]
        press(wc.VK_ESCAPE)
        press(wc.VK_RETURN)
        time.sleep(1)
        b.verify_draws(directory, 1)
        snap("roles")
        def hover_probe(x, y, box, description, animated):
            b.post(proc.pid, hwnd, wc.WM_MOUSEMOVE, 0, x | (y << 16))
            samples = set()
            for _ in range(28):
                time.sleep(.018)
                samples.add(latest[box[1]:box[3], box[0]:box[2], :3].tobytes())
            print(description, "distinct frames", len(samples))
            assert (len(samples) >= 4 if animated else len(samples) <= 2), description

        hover_probe(357, toolbar_y, (334, 18, 380, 46), "stationary tab", False)
        hover_probe(815, 637, (810, 619, 839, 647), "copy sheets", True)
        click(810, 637)
        snap("copy-done")
        b.post(proc.pid, hwnd, wc.WM_MOUSEMOVE, 0, 500 | (100 << 16))
        time.sleep(.15)
        hover_probe(815, 637, (810, 619, 839, 647), "stationary check", False)
        click(130, 412)
        snap("role-menu")
        click(125, 354)
        snap("assigned")
        press(wc.VK_RETURN)
        time.sleep(1)
        snap("assigned-result")
        badge = cv2.inRange(latest[320:440, 125:220, :3], (30,150,220), (100,220,255))
        assert cv2.countNonZero(badge) > 120, "missing assigned-role badge"
        assert len(delivery()["destinations"]) == 3 and not delivery()["enabled"]
        click(100, 635)
        snap("picker")
        click(140, 454)
        snap("enabled")
        assert delivery()["enabled"] and delivery()["activeDestinationId"] == delivery()["destinations"][0]["id"]
        press(wc.VK_F3)
        press(wc.VK_UP)
        press(wc.VK_RETURN)
        assert not delivery()["enabled"]
        press(wc.VK_F3)
        press(wc.VK_UP)
        press(wc.VK_RETURN)
        snap("manage")
        click(690, 256)
        snap("webhook-add")
        press(wc.VK_ESCAPE)
        for i, panel in enumerate(["settings", "stats", "discord", "trusted", "advanced", "edit"]):
            frames.clear()
            probe = {"settings": (gear_x, toolbar_y), "stats": (stats_x, toolbar_y)}.get(panel)
            if probe:
                click(probe[0], probe[1])
            elif panel == "trusted":
                press(wc.VK_F4)
                assert not prefs().get("groupSync")
            else:
                press(wc.VK_F1 + i)
            if panel == "settings":
                time.sleep(.5)
            snap(panel)
            if probe:
                probe = None
                print(panel, "unique icon frames", len(frames))
                assert len(frames) >= 5, panel
            if panel == "stats":
                before = latest[295:340, 410:600, :3].copy()
                click(220, 359)
                snap("stats-selected")
                assert cv2.norm(before, latest[295:340, 410:600, :3], cv2.NORM_L1) > 1000
            press(wc.VK_ESCAPE)
        press(wc.VK_F10)
        press(wc.VK_F7)
        time.sleep(.3)
        measure_hero = True
        press(wc.VK_RETURN)
        time.sleep(1)
        measure_hero = False
        assert len(face_positions) >= 5, len(face_positions)
        drift = max(face_positions) - min(face_positions)
        print("hero frames", len(face_positions), "horizontal drift (px)", drift)
        assert drift <= 1
        snap("hero")
        press(wc.VK_F12)
        snap("pool")
        b.verify_draws(directory, 2)
        press(wc.VK_ESCAPE)
        left, top, right, bottom = b.gui.GetWindowRect(hwnd)
        _, _, cw, ch = b.gui.GetClientRect(hwnd)
        b.gui.SetWindowPos(hwnd, 0, 0, 0, right-left-cw+760, bottom-top-ch+640,
                           wc.SWP_NOMOVE | wc.SWP_NOZORDER | wc.SWP_NOACTIVATE)
        snap("compact-dark")
        press(wc.VK_F9)
        if proc.wait(timeout=8):
            raise RuntimeError('GPUI exited abnormally')
        print(snapshots)
    finally:
        if capture:
            capture.stop()
        if proc.poll() is None:
            proc.terminate()
            proc.wait(timeout=5)


if __name__ == "__main__":
    ctypes.windll.user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
    with tempfile.TemporaryDirectory(prefix="gpui-ui-", ignore_cleanup_errors=True) as temp:
        exercise(Path(sys.argv[1]).resolve(), Path(temp))
