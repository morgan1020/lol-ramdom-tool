//! The preview owns a hidden top-level window and message pump independently of
//! GPUI. Neither this window nor the background service retains a GPUI view.
use crate::{enqueue, send, AppHandle};
use serde_json::{json, Value};
use std::{
    io,
    mem::size_of,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering::*},
        mpsc, Mutex, OnceLock,
    },
    thread,
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        System::{
            Diagnostics::ToolHelp::*,
            LibraryLoader::GetModuleHandleW,
            Threading::{
                CreateEventW, OpenEventW, SetEvent, INFINITE, SYNCHRONIZATION_SYNCHRONIZE,
            },
        },
        UI::{Shell::*, WindowsAndMessaging::*},
    },
};

const NAME: &str = crate::TITLE;
const CALLBACK: u32 = WM_APP + 5;
static APP: OnceLock<AppHandle> = OnceLock::new();
static EVENT: OnceLock<OwnedHandle> = OnceLock::new();
static WINDOW: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(null_mut());
static RESTART: AtomicU32 = AtomicU32::new(0);
static EXITING: AtomicBool = AtomicBool::new(false);
static PARKED: Mutex<bool> = Mutex::new(false);
static PENDING: AtomicU64 = AtomicU64::new(0);
static SERIAL: AtomicU64 = AtomicU64::new(1);
#[cfg(feature = "smoke")]
pub static NOTICES: AtomicU64 = AtomicU64::new(0);

fn instance_event(key: &str) -> Option<OwnedHandle> {
    let key = key.encode_utf16().chain([0]).collect::<Vec<_>>();
    unsafe {
        let raw = CreateEventW(null(), 0, 0, key.as_ptr());
        if raw.is_null() {
            return None;
        }
        let duplicate = GetLastError() == ERROR_ALREADY_EXISTS;
        let event = OwnedHandle::from_raw_handle(raw);
        if duplicate {
            SetEvent(raw);
            return None;
        }
        Some(event)
    }
}

pub fn claim_instance() -> bool {
    let key = if cfg!(feature = "smoke") && std::env::var("GPUI_DUO").as_deref() == Ok("guest") {
        r"Local\tw.lolrandom.desktop.gpui.preview.smoke.guest"
    } else if cfg!(feature = "smoke") {
        r"Local\tw.lolrandom.desktop.gpui.preview.smoke.open"
    } else {
        r"Local\tw.lolrandom.desktop.gpui.preview.open"
    };
    instance_event(key).is_some_and(|event| EVENT.set(event).is_ok())
}

fn legacy_name(exe: &str) -> bool {
    [
        "LOL Random Tool.exe",
        "LOL-Random-Tool-Preview.exe",
        "LOL-Draw-v2-Preview.exe",
        "lol-draw.exe",
        "LOL-Draw-Tauri.exe",
        "LOL Draw Tauri.exe",
    ]
    .iter()
    .any(|name| exe.eq_ignore_ascii_case(name))
}

/// Also detect renamed Tauri builds through their activation event. Never signal
/// or wait on the old event: that could wake the installed app or steal a click.
pub fn electron_running() -> bool {
    if cfg!(any(test, feature = "smoke")) {
        return false;
    }
    unsafe {
        let tauri = OpenEventW(
            SYNCHRONIZATION_SYNCHRONIZE,
            0,
            w!("Local\\tw.lolrandom.desktop.tauri.open"),
        );
        if !tauri.is_null() {
            CloseHandle(tauri);
            return true;
        }
        if GetLastError() != ERROR_FILE_NOT_FOUND {
            return true;
        }
        let raw = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if raw == INVALID_HANDLE_VALUE {
            return true;
        }
        let snapshot = OwnedHandle::from_raw_handle(raw);
        let mut e = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snapshot.as_raw_handle(), &mut e) == 0 {
            return true;
        }
        loop {
            let n = e
                .szExeFile
                .iter()
                .position(|&v| v == 0)
                .unwrap_or(e.szExeFile.len());
            // The NSIS upgrade retains Electron's executable name and shortcut target.
            if e.th32ProcessID != std::process::id()
                && legacy_name(&String::from_utf16_lossy(&e.szExeFile[..n]))
            {
                return true;
            }
            if Process32NextW(snapshot.as_raw_handle(), &mut e) == 0 {
                return GetLastError() != ERROR_NO_MORE_FILES;
            }
        }
    }
}

fn open() {
    if !EXITING.load(Acquire) {
        if let Some(app) = APP.get() {
            send(app, "shell:open", Value::Null);
        }
    }
}

pub fn quit(app: &AppHandle) {
    if !EXITING.swap(true, AcqRel) {
        enqueue(app, "internal:quit", vec![]);
    }
}

fn menu(hwnd: HWND) {
    unsafe {
        let m = CreatePopupMenu();
        if m.is_null() {
            return;
        }
        AppendMenuW(m, MF_STRING, 1, w!("開啟抽籤工具"));
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        AppendMenuW(m, MF_STRING, 2, w!("完全結束程式"));
        let mut pos = POINT::default();
        GetCursorPos(&mut pos);
        SetForegroundWindow(hwnd);
        let choice = TrackPopupMenu(
            m,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            pos.x,
            pos.y,
            0,
            hwnd,
            null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(m);
        match choice {
            1 => open(),
            2 => {
                if let Some(app) = APP.get() {
                    quit(app)
                }
            }
            _ => {}
        }
    }
}

unsafe extern "system" fn dispatch(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        CALLBACK if wp == 1 => {
            match lp as u32 {
                WM_LBUTTONUP | NIN_BALLOONUSERCLICK | NIN_SELECT => open(),
                WM_RBUTTONUP => menu(hwnd),
                NIN_BALLOONTIMEOUT | NIN_BALLOONHIDE => {
                    if let Ok(parked) = PARKED.try_lock() {
                        if !*parked {
                            remove_icon();
                        }
                    }
                }
                _ => {}
            }
            0
        }
        WM_POWERBROADCAST if wp as u32 == PBT_APMRESUMEAUTOMATIC => {
            if let Some(app) = APP.get() {
                enqueue(app, "app:resume", vec![]);
            }
            1
        }
        WM_CLOSE => 0,
        _ if msg != 0 && msg == RESTART.load(Acquire) => {
            // Explorer discarded every icon. Avoid stranding the user if it
            // cannot accept the replacement yet.
            if let Ok(parked) = PARKED.try_lock() {
                if *parked && !show_icon(None) {
                    open();
                }
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

pub fn start(app: &AppHandle) -> io::Result<()> {
    let event = EVENT
        .get()
        .ok_or_else(|| io::Error::other("請先啟動抽籤工具"))?;
    APP.set(app.clone())
        .map_err(|_| io::Error::other("抽籤工具已啟動"))?;
    let (ready, rx) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("gpui-tray".into())
        .spawn(move || unsafe {
            SetCurrentProcessExplicitAppUserModelID(w!("tw.lolrandom.desktop"));
            let class = WNDCLASSW {
                lpfnWndProc: Some(dispatch),
                hInstance: GetModuleHandleW(null()),
                lpszClassName: w!("LoL.RandomTool.Tray"),
                ..Default::default()
            };
            RESTART.store(RegisterWindowMessageW(w!("TaskbarCreated")), Release);
            if RegisterClassW(&class) == 0 {
                let _ = ready.send(Err(io::Error::last_os_error()));
                return;
            }
            // Message-only windows miss broadcast events such as power resume.
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class.lpszClassName,
                null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                class.hInstance,
                null(),
            );
            if hwnd.is_null() {
                let _ = ready.send(Err(io::Error::last_os_error()));
                return;
            }
            WINDOW.store(hwnd, Release);
            let _ = ready.send(Ok(()));
            let handle = event.as_raw_handle();
            let mut msg = MSG::default();
            'pump: loop {
                match MsgWaitForMultipleObjectsEx(
                    1,
                    &handle,
                    INFINITE,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                ) {
                    WAIT_OBJECT_0 => open(),
                    1 => {
                        while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                            if msg.message == WM_QUIT {
                                break 'pump;
                            }
                            TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    }
                    _ => {
                        open();
                        break;
                    }
                }
            }
            WINDOW.store(null_mut(), Release);
            DestroyWindow(hwnd);
        })?;
    rx.recv()
        .map_err(|_| io::Error::other("無法初始化系統匣"))?
}

fn copy_text(dest: &mut [u16], s: &str) {
    let mut n = 0;
    for ch in s.chars() {
        if n + ch.len_utf16() >= dest.len() {
            break;
        }
        n += ch.encode_utf16(&mut dest[n..]).len();
    }
    dest[n] = 0;
}

fn icon_data() -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: WINDOW.load(Acquire),
        uID: 1,
        ..Default::default()
    }
}

fn remove_icon() {
    let data = icon_data();
    if !data.hWnd.is_null() {
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &data);
        }
    }
}

fn show_icon(body: Option<&str>) -> bool {
    let mut data = icon_data();
    if data.hWnd.is_null() {
        return false;
    }
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = CALLBACK;
    copy_text(&mut data.szTip, NAME);
    if let Some(text) = body {
        data.uFlags |= NIF_INFO;
        data.dwInfoFlags = NIIF_INFO | NIIF_RESPECT_QUIET_TIME;
        copy_text(&mut data.szInfoTitle, NAME);
        copy_text(&mut data.szInfo, text);
    }
    let ico = include_bytes!("../../src-tauri/icon.ico");
    let offset = u32::from_le_bytes(ico[18..22].try_into().unwrap()) as usize;
    let size = u32::from_le_bytes(ico[14..18].try_into().unwrap()) as usize;
    let Some(bytes) = ico.get(offset..offset.saturating_add(size)) else {
        return false;
    };
    unsafe {
        data.hIcon = CreateIconFromResourceEx(
            bytes.as_ptr(),
            bytes.len() as u32,
            1,
            0x30000,
            0,
            0,
            LR_DEFAULTSIZE,
        );
        if data.hIcon.is_null() {
            return false;
        }
        let ok =
            Shell_NotifyIconW(NIM_MODIFY, &data) != 0 || Shell_NotifyIconW(NIM_ADD, &data) != 0;
        DestroyIcon(data.hIcon);
        ok
    }
}

pub fn restored() {
    let mut parked = PARKED.lock().unwrap();
    *parked = false;
    remove_icon();
}

pub fn stop() {
    EXITING.store(true, Release);
    restored();
    let hwnd = WINDOW.load(Acquire);
    if !hwnd.is_null() {
        unsafe {
            PostMessageW(hwnd, WM_QUIT, 0, 0);
        }
    }
}

pub fn notify(_app: &AppHandle, body: &str) {
    if EXITING.load(Acquire) {
        return;
    }
    let parked = PARKED.lock().unwrap();
    if !*parked {
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        }
        if pid == std::process::id() {
            return;
        }
    }
    #[cfg(feature = "smoke")]
    NOTICES.fetch_add(1, Relaxed);
    if !cfg!(any(test, feature = "smoke")) && !show_icon(Some(body)) {
        eprintln!("無法顯示分路通知");
    }
}

// The prompt runs off both the GPUI and service threads. DialogBox uses
// Windows dialog units, native focus traversal and the user's display scale.
mod prompt {
    use super::*;

    const REMEMBER: i32 = 100;
    const CHECKED: isize = 0x100;

    fn template() -> Vec<u32> {
        let style = WS_POPUP
            | WS_CAPTION
            | WS_SYSMENU
            | (DS_CENTER | DS_MODALFRAME | DS_SETFONT | DS_SETFOREGROUND) as u32;
        let mut words = vec![
            style as u16,
            (style >> 16) as u16,
            0,
            0,
            5,
            0,
            0,
            255,
            88,
            0,
            0,
        ];
        words.extend(NAME.encode_utf16().chain([0, 10]));
        words.extend("Microsoft JhengHei UI".encode_utf16().chain([0]));

        let mut item = |class: u16, id: i32, extra: u32, bounds: [u16; 4], text: &str| {
            if words.len() % 2 != 0 {
                words.push(0);
            }
            let style = WS_CHILD | WS_VISIBLE | extra;
            words.extend([style as u16, (style >> 16) as u16, 0, 0]);
            words.extend(bounds);
            words.extend([id as u16, 0xffff, class]);
            words.extend(text.encode_utf16().chain([0, 0]));
        };
        item(
            0x82,
            -1,
            0,
            [10, 10, 235, 22],
            "要如何關閉抽籤工具？縮到系統匣後仍可接收好友的抽籤結果。",
        );
        item(
            0x80,
            REMEMBER,
            WS_TABSTOP | BS_AUTOCHECKBOX as u32,
            [10, 34, 235, 14],
            "記住選擇（可在設定中更改）",
        );
        item(0x80, IDYES, WS_TABSTOP, [10, 58, 85, 20], "縮到系統匣");
        item(0x80, IDNO, WS_TABSTOP, [100, 58, 78, 20], "完全結束");
        item(
            0x80,
            IDCANCEL,
            WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
            [183, 58, 62, 20],
            "取消",
        );
        // Both DLGTEMPLATE and every DLGITEMTEMPLATE require DWORD alignment.
        words.push(0);
        words
            .chunks_exact(2)
            .map(|v| v[0] as u32 | ((v[1] as u32) << 16))
            .collect()
    }

    #[test]
    fn dialog_template_matches_the_win32_control_layout() {
        // Parse the exact variable-length memory supplied to DialogBox.
        let words: Vec<u16> = template()
            .into_iter()
            .flat_map(|pair| [pair as u16, (pair >> 16) as u16])
            .collect();
        assert_eq!(words[4], 5);
        let end = |start: usize| start + words[start..].iter().position(|&w| w == 0).unwrap() + 1;
        let mut i = end(end(11) + 1);
        for id in [-1, REMEMBER, IDYES, IDNO, IDCANCEL] {
            i = (i + 1) & !1;
            assert_eq!(words[i + 8], id as u16);
            assert_eq!(words[i + 9], 0xffff);
            assert_eq!(words[i + 10], if id == -1 { 0x82 } else { 0x80 });
            i = end(i + 11);
            assert_eq!(words[i], 0);
            i += 1;
        }
        assert_eq!((i + 1) & !1, words.len());
    }

    unsafe extern "system" fn dialog(hwnd: HWND, msg: u32, wp: WPARAM, _: LPARAM) -> isize {
        let id = (wp & 0xffff) as i32;
        if msg == WM_COMMAND && matches!(id, IDYES | IDNO | IDCANCEL) {
            let remember = SendDlgItemMessageW(hwnd, REMEMBER, BM_GETCHECK, 0, 0) == 1;
            EndDialog(hwnd, id as isize | if remember { CHECKED } else { 0 });
            return 1;
        }
        0
    }

    pub fn ask() -> (&'static str, bool) {
        let layout = template();
        let result = unsafe {
            let mut owner = GetForegroundWindow();
            let mut pid = 0;
            GetWindowThreadProcessId(owner, &mut pid);
            if pid != std::process::id() {
                owner = null_mut();
            }
            DialogBoxIndirectParamW(
                GetModuleHandleW(null()),
                layout.as_ptr().cast(),
                owner,
                Some(dialog),
                0,
            )
        };
        if result < 0 {
            let action = unsafe {
                MessageBoxW(
                    null_mut(),
                    w!("要縮到系統匣嗎？選「否」會完全結束程式。"),
                    w!("英雄聯盟抽籤工具"),
                    MB_YESNOCANCEL | MB_DEFBUTTON3 | MB_ICONQUESTION | MB_SETFOREGROUND,
                )
            };
            return (
                match action {
                    IDYES => "tray",
                    IDNO => "quit",
                    _ => "cancel",
                },
                false,
            );
        }
        match (result & !CHECKED) as i32 {
            IDYES => ("tray", result & CHECKED != 0),
            IDNO => ("quit", result & CHECKED != 0),
            _ => ("cancel", false),
        }
    }
}

fn accept_answer(pending: &AtomicU64, id: u64, action: &str) -> bool {
    id != 0
        && matches!(action, "tray" | "quit" | "cancel")
        && pending.compare_exchange(id, 0, AcqRel, Acquire).is_ok()
}

pub fn handle(app: &AppHandle, channel: &str, args: &[Value], close_action: &str) -> Value {
    let ok = json!({"ok": true});
    let invalid = json!({"ok": false, "message": "視窗已變更，請重新確認。"});
    if EXITING.load(Acquire) {
        return ok;
    }
    let action = match channel {
        "app:close-ready" => return ok,
        "app:close" if PENDING.load(Acquire) != 0 => return ok,
        "app:close" if matches!(close_action, "tray" | "quit") => close_action,
        "app:close" => {
            let serial = SERIAL.fetch_add(1, AcqRel);
            if PENDING
                .compare_exchange(0, serial, AcqRel, Acquire)
                .is_err()
            {
                return ok;
            }
            let app = app.clone();
            thread::spawn(move || {
                let (action, remember) = prompt::ask();
                if PENDING.load(Acquire) == serial && !EXITING.load(Acquire) {
                    if remember {
                        // Wait here, never on the GPUI or service threads. Keep
                        // the live preferences in sync before parking the view.
                        let (tx, rx) = mpsc::channel();
                        let _ = app.tx.send(crate::Request {
                            channel: "data:save-preferences".into(),
                            args: vec![json!({"closeAction":action})],
                            reply: Some(tx),
                        });
                        if let Ok(result) = rx.recv() {
                            if result["ok"] == true {
                                send(&app, "shell:remember", json!(action));
                            } else {
                                send(&app, "saved", result);
                            }
                        }
                    }
                    enqueue(&app, "app:answer-close", vec![json!(action), json!(serial)]);
                }
            });
            return ok;
        }
        "app:answer-close" => {
            let action = args.first().and_then(Value::as_str).unwrap_or_default();
            let serial = args.get(1).and_then(Value::as_u64).unwrap_or(0);
            if !accept_answer(&PENDING, serial, action) {
                return invalid;
            }
            action
        }
        "app:minimize-to-tray" => "tray",
        _ => return invalid,
    };
    match action {
        "quit" => quit(app),
        "tray" => {
            let mut parked = PARKED.lock().unwrap();
            if !*parked {
                if !show_icon(None) {
                    drop(parked);
                    thread::spawn(|| unsafe {
                        MessageBoxW(
                            null_mut(),
                            w!("無法縮至系統匣，視窗仍保持開啟。"),
                            w!("英雄聯盟抽籤工具"),
                            MB_ICONWARNING | MB_SETFOREGROUND,
                        );
                    });
                    return json!({"ok":false, "message":"無法縮至系統匣，視窗仍保持開啟。"});
                }
                *parked = true;
                send(app, "shell:park", Value::Null);
            }
        }
        _ => {}
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Threading::WaitForSingleObject;

    #[test]
    fn duplicate_signal_is_consumed_once() {
        let name = format!(r"Local\gpui.test.{}", uuid::Uuid::new_v4());
        let event = instance_event(&name).unwrap();
        assert!(instance_event(&name).is_none());
        let wait = || unsafe { WaitForSingleObject(event.as_raw_handle(), 0) };
        assert_eq!(wait(), WAIT_OBJECT_0);
        assert_eq!(wait(), WAIT_TIMEOUT);
        drop(event);
        assert!(instance_event(&name).is_some());
    }

    #[test]
    fn matching_legacy_names_does_not_block_preview_itself() {
        for name in ["LOL RANDOM TOOL.EXE", "LOL-DRAW.exe", "LOL-Draw-Tauri.exe"] {
            assert!(legacy_name(name));
        }
        assert!(!legacy_name("LOL-Random-Tool-1.6.0-beta.2-Windows-x64.exe"));
        assert!(!legacy_name("electron.exe"));
    }

    #[test]
    fn notification_truncation_preserves_unicode() {
        let mut text = [0; 4];
        copy_text(&mut text, "打野🎲");
        assert_eq!(&text[..3], &[0x6253, 0x91ce, 0]);
        copy_text(&mut text, "🎲！備用");
        assert_eq!(String::from_utf16(&text[..3]).unwrap(), "🎲！");
        assert_eq!(text[3], 0);
    }

    #[test]
    fn duplicate_invalid_or_stale_answers_have_no_effect() {
        let pending = AtomicU64::new(3);
        assert!(!accept_answer(&pending, 2, "tray"));
        assert!(!accept_answer(&pending, 3, "anything"));
        assert!(accept_answer(&pending, 3, "cancel"));
        assert!(!accept_answer(&pending, 3, "quit"));
        assert!(!accept_answer(&pending, 0, "quit"));
    }
}
