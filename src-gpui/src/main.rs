#![cfg_attr(not(test), windows_subsystem = "windows")]
#[path = "../../src-tauri/src/shared.rs"]
mod shared;
use shared::*;
mod controls;
#[cfg(test)]
mod integration;
mod lobby;
mod profile;
mod rooms;
mod rules;
mod shell;
mod statistics;
mod ui;
mod updates;
mod webhooks;
use gpui_kit::component::input::AnyInputState;
use gpui_kit::{prelude::*, *};
use serde_json::{json, Value};
use std::{collections::HashMap, sync::mpsc, time::Duration};
type Reply = mpsc::Sender<Value>;
struct Request {
    channel: String,
    args: Vec<Value>,
    reply: Option<Reply>,
}
#[derive(Clone)]
struct AppHandle {
    tx: mpsc::Sender<Request>,
    events: async_channel::Sender<(String, Value)>,
}
fn send(app: &AppHandle, channel: &str, value: Value) {
    let _ = app.events.try_send((channel.into(), value));
}
fn enqueue(app: &AppHandle, channel: &str, args: Vec<Value>) {
    let _ = app.tx.send(Request {
        channel: channel.into(),
        args,
        reply: None,
    });
}
impl AppHandle {
    fn exit(&self, _code: i32) {
        send(self, "shell:exit", Value::Null)
    }
}
fn external_allowed() -> bool {
    !shell::electron_running()
}
const TITLE: &str = "英雄聯盟抽籤工具";
struct Board {
    app: AppHandle,
    focus: FocusHandle,
    ui: ui::Ui,
    updates: updates::Updates,
    lobby: lobby::Lobby,
    rooms: rooms::Rooms,
    discord: webhooks::Discord,
    statistics: statistics::Statistics,
    manual: Value,
    data: Value,
    prefs: Value,
    room: Value,
    bg: Value,
    latest: Value,
    notice: String,
    dark: bool,
    motion: bool,
    hero: bool,
    panel: String,
    panel_history: Vec<String>,
    fields: HashMap<String, AnyInputState>,
    values: HashMap<String, String>,
    ready: bool,
}
impl Board {
    fn new(app: AppHandle, cache: std::path::PathBuf, cx: &mut Context<Self>) -> Self {
        let board = Self {
            app,
            focus: cx.focus_handle(),
            ui: Default::default(),
            updates: updates::Updates::new(cache),
            lobby: Default::default(),
            rooms: Default::default(),
            discord: Default::default(),
            statistics: Default::default(),
            manual: json!({"players":[],"preferences":{},"result":[]}),
            data: json!({}),
            prefs: json!({}),
            room: Value::Null,
            bg: Value::Null,
            latest: Value::Null,
            notice: String::new(),
            dark: false,
            motion: true,
            hero: false,
            panel: String::new(),
            panel_history: Vec::new(),
            fields: Default::default(),
            values: Default::default(),
            ready: false,
        };
        board.request("data:initialize", vec![], "init");
        board
    }
    fn request(&self, channel: &str, args: Vec<Value>, tag: &str) {
        if matches!(channel, "sync-room:connect" | "sync-room:disconnect")
            || (channel == "sync-room:command"
                && matches!(
                    args.first().and_then(|v| v["type"].as_str()),
                    Some("cancel-discovery" | "forget")
                ))
        {
            room::cancel_discovery();
        }
        let (tx, rx) = mpsc::channel();
        let app = self.app.clone();
        let tag = tag.to_owned();
        let _ = app.tx.send(Request {
            channel: channel.into(),
            args,
            reply: Some(tx),
        });
        std::thread::spawn(move || {
            let v = rx
                .recv()
                .unwrap_or_else(|_| json!({"ok":false,"message":"背景服務已停止，請重新啟動"}));
            send(&app, &tag, v);
        });
    }
    fn save_prefs(&self) {
        let mut patch = json!({});
        for k in [
            "theme",
            "autoApplyRoles",
            "followLobby",
            "autoJoin",
            "motion",
            "closeAction",
        ] {
            if let Some(v) = self.prefs.get(k) {
                patch[k] = v.clone()
            }
        }
        self.request("data:save-preferences", vec![patch], "saved")
    }
    fn event(&mut self, tag: &str, v: &Value, cx: &mut Context<Self>) {
        let mut tag = tag;
        match tag {
            "init" => {
                if v["ok"] != true {
                    self.notice = v["message"].as_str().unwrap_or("讀取失敗").into();
                    cx.notify();
                    return;
                }
                self.data = v["value"]["data"].clone();
                self.prefs = self.data["preferences"].clone();
                self.dark = self.prefs["theme"] == "dark";
                self.sync_theme(cx);
                self.motion = self.prefs["motion"] != false;
                self.notice = v["value"]["notice"].as_str().unwrap_or_default().into();
                self.ready = true;
                #[cfg(feature = "smoke")]
                if std::env::var_os("GPUI_SMOKE_BENCH").is_some() {
                    if std::env::var_os("GPUI_SMOKE_MENU").is_some() {
                        for (idx, label) in
                            ["週末五排", "測試頻道", "朋友的伺服器"].iter().enumerate()
                        {
                            self.request("data:discord-change",vec![json!("configure"),json!({"label":label,"webhookUrl":format!("https://discord.com/api/webhooks/12345678901234567{idx}/synthetic_secret_for_test")})],"fixture");
                        }
                        self.request(
                            "data:discord-change",
                            vec![json!("set-delivery"), Value::Null],
                            "fixture",
                        );
                    }
                    if std::env::var_os("GPUI_SMOKE_EMPTY").is_none() {
                        for name in ["小麥", "小明", "小花", "蘋果", "阿強"] {
                            let _ = rules::add(&mut self.manual, name);
                        }
                    }
                }
                #[cfg(feature = "smoke")]
                if let Ok(role) = std::env::var("GPUI_DUO") {
                    let id = if role == "host" {
                        "fixture-0"
                    } else {
                        "fixture-1"
                    };
                    enqueue(
                        &self.app,
                        "test:fixture",
                        vec![json!({
                            "partyId":"abcd1234-1234-4444-aaaa-111111111111","mapId":11,"queueId":420,
                            "isCustom":false,"localPlayerId":id,"players":[
                                {"id":"fixture-0","name":"小麥#TW1","isLeader":true},
                                {"id":"fixture-1","name":"小花#TW2","isLeader":false}]
                        })],
                    );
                    self.dark = true;
                    self.sync_theme(cx);
                    self.start_duo();
                }
                self.request("sync-room:get-state", vec![], "initial-room");
                self.request("app:background", vec![], "initial-bg");
                tag = "ready";
            }
            "initial-room" => {
                if self.room.is_null() && v["state"].is_object() {
                    self.room = v["state"].clone();
                }
            }
            "update:result" => self.updates.finish(v),
            "sync-room:state" => self.room = v.clone(),
            "initial-bg" if self.bg.is_null() => self.bg = v.clone(),
            "app:background" => self.bg = v.clone(),
            "lol:lobby-changed" => self.latest = v.clone(),
            "shell:remember" => self.prefs["closeAction"] = v.clone(),
            "app:stats" => {
                self.data["stats"] = v.clone();
                self.request("data:initialize", vec![], "refresh");
            }
            "saved" | "folder" => {
                if v["ok"] == false {
                    self.notice = v["message"].as_str().unwrap_or_default().into()
                }
            }
            _ => {}
        }
        let fresh = if tag == "refresh" {
            &v["value"]["data"]
        } else {
            &v["value"]
        };
        if fresh["revision"]
            .as_u64()
            .is_some_and(|r| r >= self.data["revision"].as_u64().unwrap_or(0))
            && fresh["stats"].is_object()
        {
            self.data = fresh.clone();
        }
        self.lobby_event(tag, v, cx);
        self.rooms_event(tag, v, cx);
        self.discord_event(tag, v, cx);
        self.ui_event(tag, v, cx);
        self.statistics_event(tag, v, cx);
        cx.notify();
    }
}
fn open(board: Entity<Board>, bounds: Option<WindowBounds>, cx: &mut App) {
    let bounds = bounds
        .filter(|value| {
            let mut title = value.get_bounds().origin;
            title.x += px(60.);
            title.y += px(15.);
            cx.displays()
                .iter()
                .any(|display| display.bounds().contains(&title))
        })
        .unwrap_or_else(|| {
            WindowBounds::Windowed(Bounds::centered(None, size(px(1040.), px(760.)), cx))
        });
    let opts = WindowOptions {
        window_bounds: Some(bounds),
        window_min_size: Some(size(px(760.), px(640.))),
        titlebar: Some(TitlebarOptions {
            appears_transparent: true,
            title: Some(
                if cfg!(feature = "smoke") {
                    match std::env::var("GPUI_DUO").as_deref() {
                        Ok("host") => "雙人模擬大廳 · 小麥",
                        Ok("guest") => "雙人模擬大廳 · 小花",
                        _ => TITLE,
                    }
                } else {
                    TITLE
                }
                .into(),
            ),
            ..Default::default()
        }),
        ..Default::default()
    };
    gpui_kit::open_window(opts, cx, move |w, cx| {
        let app = board.read(cx).app.clone();
        w.on_window_should_close(cx, move |_, _| {
            enqueue(&app, "app:close", vec![]);
            false
        });
        w.focus(&board.read(cx).focus.clone(), cx);
        shell::restored();
        board
    })
    .detach_and_log_err(cx);
}
fn launch() -> Result<(), String> {
    if !shell::claim_instance() {
        return Ok(());
    }
    #[cfg(feature = "smoke")]
    let dir = std::env::temp_dir().join(format!("gpui-smoke-{}", uuid::Uuid::new_v4()));
    #[cfg(not(feature = "smoke"))]
    let dir = {
        let mut import = std::env::args().any(|a| a == "--import-tauri");
        if !import && profile::offer_import() {
            use rfd::{MessageButtons, MessageDialog, MessageDialogResult};
            import = match MessageDialog::new()
                .set_title(TITLE)
                .set_description(concat!(
                    "要複製 Tauri 版設定與統計嗎？請先完全結束舊版。\n",
                    "選「是」會沿用 Discord 自動傳送設定。跟隨大廳與自動加入請重新確認。\n",
                    "選「否」會建立獨立空白資料，之後不再匯入。選「取消」可稍後再決定。"
                ))
                .set_buttons(MessageButtons::YesNoCancel)
                .show()
            {
                MessageDialogResult::Yes => true,
                MessageDialogResult::No => false,
                _ => return Ok(()),
            };
        }
        if !import && !profile::offer_import() {
            if let Some((dir, notice)) = profile::import_electron()? {
                rfd::MessageDialog::new()
                    .set_title(TITLE)
                    .set_description(notice)
                    .show();
                dir
            } else {
                profile::prepare(false)?
            }
        } else {
            profile::prepare(import)?
        }
    };
    let (tx, rx) = mpsc::channel();
    let (events, inbox) = async_channel::unbounded();
    let app = AppHandle { tx, events };
    shell::start(&app).map_err(|e| e.to_string())?;
    let cache = dir.join("update-check.json");
    let worker = app.clone();
    let thread = std::thread::Builder::new()
        .name("desktop".into())
        .spawn(move || background::run(worker, dir, rx))
        .map_err(|e| e.to_string())?;
    let host = app.clone();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            gpui_kit::init(cx);
            let board = cx.new(|cx| Board::new(host, cache, cx));
            open(board.clone(), None, cx);
            let weak = board.downgrade();
            cx.spawn(async move |cx| loop {
                cx.background_executor()
                    .timer(Duration::from_millis(800))
                    .await;
                if weak
                    .update(cx, |b, cx| {
                        if b.ready {
                            b.updates.auto(&b.app);
                            b.offer_pairing(cx);
                            b.room_tick()
                        }
                    })
                    .is_err()
                {
                    break;
                }
            })
            .detach();
            cx.spawn(async move |cx| {
                let mut bounds = None;
                while let Ok((tag, v)) = inbox.recv().await {
                    cx.update(|cx| match tag.as_str() {
                        "shell:exit" => cx.quit(),
                        "shell:park" => {
                            board.update(cx, |b, _| {
                                b.discord_clear();
                                b.statistics.reset();
                                b.fields.clear();
                                b.panel_history.clear();
                                b.panel.clear()
                            });
                            for handle in cx.windows() {
                                let _ = handle.update(cx, |_, w, _| {
                                    bounds = Some(w.window_bounds());
                                    w.remove_window();
                                });
                            }
                        }
                        "shell:open" => {
                            if let Some(handle) = cx.windows().first() {
                                let _ = handle.update(cx, |_, w, _| w.activate_window());
                                shell::restored()
                            } else {
                                open(board.clone(), bounds.take(), cx)
                            }
                        }
                        _ => board.update(cx, |b, cx| b.event(&tag, &v, cx)),
                    });
                }
            })
            .detach();
        });
    enqueue(&app, "internal:stop", vec![]);
    shell::stop();
    thread.join().map_err(|_| "背景服務異常結束".to_string())
}
fn main() {
    if let Err(e) = launch() {
        rfd::MessageDialog::new()
            .set_title(TITLE)
            .set_description(e)
            .show();
    }
}
