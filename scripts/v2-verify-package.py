import json, sys, subprocess, tempfile, time, psutil, win32gui, win32process, win32con
from pathlib import Path
root = Path('release/v2').resolve()
root.mkdir(parents=True, exist_ok=True)
folder = Path(tempfile.mkdtemp(dir=root, prefix='package-check-'))
version = json.loads(Path('package.json').read_text(encoding='utf8'))['version']
preview = '--preview' in sys.argv
output = root.parent / (version + ('-configured' if '--configured' in sys.argv else ''))
subprocess.run(['node','scripts/v2-verify-package.mjs',str(folder), *sys.argv[1:]], check=True)
exe = (root / 'preview' / 'LOL-Draw-v2-Preview-x64.exe' if preview else
       output / f'LOL-Random-Tool-{version}-Windows.exe')
if '--installer-payload' in sys.argv:
    exe = output / 'verify-installer' / 'LOL Random Tool.exe'
child = subprocess.Popen([exe, '--no-lcu', '--user-data-dir='+str(folder)])
proc = psutil.Process(child.pid)
try:
    for _ in range(240):
        ids = {p.pid for p in proc.children(recursive=True)} | {proc.pid}
        windows = []
        def collect(handle, _):
            if win32process.GetWindowThreadProcessId(handle)[1] in ids and win32gui.IsWindowVisible(handle) and win32gui.GetClassName(handle)=='Chrome_WidgetWin_1':
                windows.append(handle)
        win32gui.EnumWindows(collect, None)
        if windows and (folder/'Local State').exists():break
        time.sleep(.125)
    assert windows and (folder/'Local State').exists(), 'App failed to initialize in isolated directory'
    time.sleep(1)
    win32gui.PostMessage(windows[0],win32con.WM_CLOSE,0,0)
    assert child.wait(timeout=12)==0
    print(exe.name, 'launched and exited in isolated profile')
finally:
    if child.poll() is None:
        for p in reversed(proc.children(recursive=True)):
            try:p.terminate()
            except psutil.NoSuchProcess:pass
        child.terminate()
