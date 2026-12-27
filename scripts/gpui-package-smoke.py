"""Verify the portable Windows app with disposable directories and offline fixtures."""
import ctypes
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import win32con as wc
import psutil

spec = importlib.util.spec_from_file_location("bench", Path(__file__).with_name("gpui-benchmark.py"))
b = importlib.util.module_from_spec(spec)
spec.loader.exec_module(b)
binary = b.ROOT / "release/gpui-preview/LOL-Random-Tool.exe"
if sys.argv[1:] == ["--versioned-preview"]:
    import tomllib
    version = tomllib.loads((b.ROOT / "src-gpui/Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    binary = b.ROOT / f"release/gpui-{version}/LOL-Random-Tool-{version}-Windows-x64.exe"
filename = "application-data.json"


def state(count, *, gpui=False):
    return json.dumps({
        "schemaVersion": 1, "revision": 1,
        "preferences": {"theme": "dark", "autoApplyRoles": False, "groupSync": False, **({"followLobby": False} if gpui else {}), "drawMode": "random", "closeAction": "quit"},
        "stats": {"測試玩家": {"上路": count, "中路": 0, "打野": 0, "下路": 0, "輔助": 0}},
        "migration": {"sourceHash": "fixture", "keys": []},
        "discord": {"schemaVersion": 2, "destinations": [], "activeDestinationId": "", "enabled": False}
    }, ensure_ascii=False).encode()


def electron_upgrade(work):
    # Use the NSIS filename to catch accidental self-detection as Electron.
    installed = work / "LOL Random Tool.exe"
    shutil.copyfile(binary, installed)
    original = work / "lol-random-tool/data" / filename
    original.parent.mkdir(parents=True)
    original.write_bytes(state(37))
    dest = work / "tw.lolrandom.desktop.gpui-preview/data" / filename
    env = dict(os.environ, APPDATA=str(work), LOCALAPPDATA=str(work), TMP=str(work), TEMP=str(work))
    proc = subprocess.Popen([installed], cwd=work, env=env)
    try:
        b.wait(proc, dest.exists, "Electron import", 12)
        data = json.loads(dest.read_bytes())
        assert data["stats"]["測試玩家"]["上路"] == 37
        assert data["preferences"]["theme"] == "dark"
        assert not data["preferences"]["followLobby"]
        assert not data["discord"]["enabled"]
        assert original.read_bytes() == state(37)
        print("NSIS filename, Electron stats, settings, safe fallback and original bytes OK")
    finally:
        if proc.poll() is None:
            proc.terminate()
            proc.wait(timeout=4)


def exercise(work):
    old = work / "tw.lolrandom.desktop.tauri/data"
    new = work / "tw.lolrandom.desktop.gpui-preview/data"
    old.mkdir(parents=True)
    source = old / filename
    dest = new / filename
    source.write_bytes(state(100))
    (old / (filename + ".bak")).write_bytes(state(99))
    env = dict(os.environ, APPDATA=str(work), LOCALAPPDATA=str(work), TMP=str(work), TEMP=str(work))
    env.pop("LOL_ROOM_SERVICE_URL", None)
    for first in [True, False]:
        if not first:
            source.write_bytes(state(110))
            dest.write_bytes(state(120, gpui=True))
            (new / "preview-version").write_text("0.0.1")
        hashes = {p: hashlib.sha256(p.read_bytes()).digest() for p in old.iterdir()}
        args = [binary, "--import-tauri"] if first else [binary]
        proc = subprocess.Popen(args, cwd=work, env=env)
        try:
            hwnd = b.wait(proc, lambda: b.find(proc.pid), "package startup", 15)
            time.sleep(.8)
            if not dest.exists():
                messages = []
                b.gui.EnumChildWindows(hwnd, lambda child, _: messages.append(b.gui.GetWindowText(child)), None)
                raise RuntimeError(messages)
            assert dest.read_bytes() == state(100 if first else 120, gpui=not first)
            if not first:
                copies = list(new.parent.glob("before-*/application-data.json"))
                assert len(copies) == 1 and copies[0].read_bytes() == state(120, gpui=True)
                def press(vk):
                    b.key(proc.pid, hwnd, vk)
                    time.sleep(.25)
                press(wc.VK_RETURN)
                for letter in 'ABCDE':
                    press(ord(letter))
                    press(wc.VK_RETURN)
                def totals():
                    stats = json.loads(dest.read_bytes())["stats"]
                    return {k: sum(v.values()) for k, v in stats.items()}
                before = totals()
                assert len(before) == 6 and sum(before.values()) == 120, before
                press(wc.VK_RETURN)
                time.sleep(1)
                after = totals()
                assert sorted(after.values()) == [1, 1, 1, 1, 1, 120], after
                print("Five keyboard entries and one offline draw OK")
            print('import' if first else 'upgrade', b.memory(psutil.Process(proc.pid)), flush=True)
            b.post(proc.pid, hwnd, wc.WM_CLOSE, 0, 0)
            assert proc.wait(timeout=8) == 0
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=4)
        assert {p: hashlib.sha256(p.read_bytes()).digest() for p in old.iterdir()} == hashes
        if first:
            assert dest.read_bytes() == state(100)
        else:
            assert totals() == after
    print("Portable profile import, upgrade backup, clean close and original hashes OK")


if __name__ == "__main__":
    ctypes.windll.user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
    assert b"GPUI_SMOKE_BENCH" not in binary.read_bytes()
    with tempfile.TemporaryDirectory(prefix="gpui-package-", ignore_cleanup_errors=True) as temp:
        exercise(Path(temp))
    with tempfile.TemporaryDirectory(prefix="gpui-electron-", ignore_cleanup_errors=True) as temp:
        electron_upgrade(Path(temp))
