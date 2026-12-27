//! Single owner of the lobby, room and durable data. Views only subscribe and issue requests.
#[cfg(feature = "gpui")]
use crate::AppHandle;
use crate::{
    data::Store, delivery::Delivery, lcu::Lcu, room::Room, send, shell, trust::group_key, Request,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    fs,
    io::Write,
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};
#[cfg(not(feature = "gpui"))]
use tauri::AppHandle;

const MOCK: bool = cfg!(any(test, feature = "smoke"));
#[cfg(feature = "gpui")]
const CONFLICT: &str = "無法確認舊版已結束。目前可離線抽籤，已暫停 LoL、房間和 Discord。";
#[cfg(not(feature = "gpui"))]
const CONFLICT: &str = "Electron 版正在執行，已暫停自動操作。請完全結束舊版。";

fn conflict() -> bool {
    #[cfg(feature = "gpui")]
    return !MOCK && !crate::external_allowed();
    #[cfg(not(feature = "gpui"))]
    return !MOCK && shell::electron_running();
}
fn failure(message: &str) -> Value {
    json!({"ok":false,"message":message})
}
#[cfg(feature = "gpui")]
fn can_resume_group(prefs: &Value, id: &str, url: &str) -> bool {
    !id.is_empty()
        && !url.is_empty()
        && prefs["groupAccount"] == account_key(id)
        && prefs["syncUrl"] == url
}
fn account_key(id: &str) -> String {
    format!("{:x}", Sha256::digest(format!("group-account/{id}")))
}
fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}
fn players(lobby: &Value) -> &[Value] {
    lobby["players"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
}
fn active(phase: &str) -> bool {
    matches!(
        phase,
        "Matchmaking"
            | "ReadyCheck"
            | "ChampSelect"
            | "GameStart"
            | "InProgress"
            | "Reconnect"
            | "WaitingForStats"
            | "PreEndOfGame"
            | "EndOfGame"
    )
}

#[derive(Default)]
struct Recent(VecDeque<String>);
impl Recent {
    fn first(&mut self, key: String) -> bool {
        if key.is_empty() || self.0.contains(&key) {
            return false;
        }
        if self.0.len() == 256 {
            self.0.pop_front();
        }
        self.0.push_back(key);
        true
    }
}

/// Score before queueing a delivery. A failed write may be retried, but
/// replaying a completed request must not increment stats or send again.
#[cfg(feature = "gpui")]
fn record_solo(
    recorded: &mut Recent,
    store: &mut Store,
    delivery: &mut Delivery,
    draw: &Value,
    offline: bool,
) -> Result<Value, String> {
    let id = text(&draw["id"]);
    if id.is_empty() || id.len() > 128 {
        return Err("缺少有效的抽籤編號。".into());
    }
    let key = format!("solo/{id}");
    if recorded.0.contains(&key) {
        return Err("本輪已記錄，未重複計分或傳送。".into());
    }
    let stats = store.record(&draw["results"])?;
    recorded.first(key);
    let settings = store.discord();
    if draw["destination"].is_string()
        && draw["destination"] == settings["activeDestinationId"]
        && !offline
        && !conflict()
    {
        delivery.submit(&settings, draw);
    }
    Ok(stats)
}

struct Background {
    app: AppHandle,
    dir: PathBuf,
    store: Store,
    lcu: Lcu,
    room: Room,
    delivery: Delivery,
    board: Value,
    latest: Value,
    account: String,
    following: bool,
    initialized: bool,
    last_room: Value,
    last_bg: Value,
    receipt: Value,
    problem: String,
    warning: String,
    applied: Recent,
    recorded: Recent,
    join_at: Option<Instant>,
    legacy: bool,
    check_at: Instant,
}

pub fn run(app: AppHandle, dir: PathBuf, rx: mpsc::Receiver<Request>) {
    let mut bg: Option<Background> = None;
    let mut quit = false;
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Ok(request) if request.channel == "internal:stop" && request.reply.is_none() => break,
            Ok(request) if request.channel == "internal:quit" && request.reply.is_none() => {
                quit = true;
                break;
            }
            Ok(request) => {
                // Only the Tauri host can open the old profile during an upgrade.
                #[cfg(not(feature = "gpui"))]
                if bg.is_none() && conflict() {
                    if request.channel == "app:close" {
                        shell::handle(&app, "app:close", &request.args, "quit");
                    }
                    if let Some(reply) = request.reply {
                        let _ = reply.send(failure("請先從系統匣完全結束 Electron 版，再按重試。"));
                    }
                    continue;
                }
                let host = bg.get_or_insert_with(|| Background {
                    app: app.clone(),
                    dir: dir.clone(),
                    store: Store::new(dir.clone(), MOCK),
                    lcu: Lcu::new(MOCK),
                    room: Room::new(dir.clone(), MOCK),
                    delivery: Delivery::default(),
                    board: json!({}),
                    latest: Value::Null,
                    account: String::new(),
                    following: false,
                    initialized: false,
                    last_room: Value::Null,
                    last_bg: Value::Null,
                    receipt: Value::Null,
                    problem: String::new(),
                    warning: String::new(),
                    applied: Recent::default(),
                    recorded: Recent::default(),
                    join_at: None,
                    legacy: false,
                    check_at: Instant::now(),
                });
                // Recheck before a resume, new connection or external action,
                // even if the periodic process check has not run yet.
                #[cfg(feature = "gpui")]
                if !matches!(request.channel.as_str(), "app:board" | "app:version") {
                    host.check_at = Instant::now();
                }
                host.check_legacy();
                host.handle(request);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if let Some(host) = &mut bg {
            host.tick();
        }
    }
    if let Some(mut host) = bg {
        host.lcu.reset();
        host.room.depart();
        let deadline = Instant::now() + Duration::from_secs(4);
        while quit && host.delivery.busy() && Instant::now() < deadline {
            #[cfg(feature = "gpui")]
            if conflict() {
                break;
            }
            host.delivery.tick(|| host.store.delivery_settings(), MOCK);
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    if quit {
        app.exit(0);
    }
}

impl Background {
    fn diagnose(&self, event: &'static str, outcome: &'static str, started: Instant) {
        let path = self.dir.join("diagnostics.jsonl");
        let record=json!({"at":chrono::Utc::now().to_rfc3339(),"event":event,"outcome":outcome,"ms":started.elapsed().as_millis().min(3600000)}).to_string();
        if path
            .metadata()
            .is_ok_and(|m| m.len() + record.len() as u64 + 1 > 128 * 1024)
        {
            let _ = fs::rename(&path, self.dir.join("diagnostics.previous.jsonl"));
        }
        if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{record}");
        }
    }

    fn check_legacy(&mut self) {
        if MOCK || Instant::now() < self.check_at {
            return;
        }
        self.check_at =
            Instant::now() + Duration::from_secs(if cfg!(feature = "gpui") { 1 } else { 3 });
        self.set_legacy(conflict());
    }

    fn set_legacy(&mut self, legacy: bool) {
        if legacy == self.legacy {
            return;
        }
        self.legacy = legacy;
        if legacy {
            #[cfg(feature = "gpui")]
            {
                crate::room::cancel_discovery();
                self.room.take_draws();
                self.join_at = None;
                self.receipt = Value::Null;
                if self.delivery.busy() {
                    self.warning = "已停止傳送佇列。若已有訊息送出，請查看 Discord 頻道。".into();
                }
                send(&self.app, "lol:lobby-changed", failure(CONFLICT));
            }
            self.room.depart();
            self.delivery.reset();
            self.lcu.reset();
            self.latest = Value::Null;
            self.problem = CONFLICT.into();
        } else {
            self.problem.clear();
            self.lcu.reset();
        }
    }

    fn snapshot(&self) -> Value {
        let warning = if self.delivery.warning.is_empty() {
            &self.warning
        } else {
            &self.delivery.warning
        };
        let snapshot = json!({"problem":self.problem,"receipt":self.receipt,"delivery":self.delivery.status,"warning":warning});
        #[cfg(feature = "gpui")]
        let snapshot = {
            let mut state = snapshot;
            state["offline"] = json!(self.legacy);
            if self.following && !self.legacy && self.latest["ok"] == true {
                if let Some(ready) = self.room.retry_status(&self.latest["lobby"]) {
                    state["reapplyReady"] = json!(ready);
                }
            }
            state
        };
        snapshot
    }
    fn publish(&mut self) {
        let state = self.room.state();
        if state != self.last_room {
            self.last_room = state.clone();
            send(&self.app, "sync-room:state", state);
        }
        let bg = self.snapshot();
        if bg != self.last_bg {
            self.last_bg = bg.clone();
            send(&self.app, "app:background", bg);
        }
    }
    fn handle(&mut self, req: Request) {
        let Request {
            channel,
            args,
            reply,
        } = req;
        if let Some(tx) = reply {
            if self.initialized && (!self.legacy || cfg!(feature = "gpui")) {
                if channel == "data:export-stats" {
                    match self.store.export_task() {
                        Ok(task) => {
                            std::thread::spawn(move || {
                                let _ = tx.send(task());
                            });
                        }
                        Err(message) => {
                            let _ = tx.send(failure(&message));
                        }
                    }
                    return;
                }
                if !self.legacy && channel == "data:discord-send" && args.len() == 2 {
                    self.delivery
                        .manual(args[0].clone(), text(&args[1]).into(), tx);
                    return;
                }
            }
            let value = self.request(&channel, args);
            let _ = tx.send(value);
        } else {
            self.request(&channel, args);
        }
    }

    fn request(&mut self, channel: &str, mut args: Vec<Value>) -> Value {
        let arg = args.first().unwrap_or(&Value::Null);
        match channel {
            #[cfg(feature = "smoke")]
            "test:config" => std::env::var("TAURI_SMOKE_CONFIG")
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default(),
            #[cfg(feature = "smoke")]
            "test:signal" if arg == "created" => {
                println!("created");
                Value::Null
            }
            #[cfg(any(test, feature = "smoke"))]
            "test:fixture" => {
                self.lcu.fixture(arg.clone());
                json!({"ok":true})
            }
            #[cfg(all(test, feature = "gpui"))]
            "test:disconnect" => {
                self.room.simulate_loss();
                json!({"ok":true, "state": self.room.state()})
            }
            #[cfg(all(test, feature = "gpui"))]
            "test:conflict" if arg.is_boolean() => {
                self.set_legacy(arg == true);
                self.snapshot()
            }
            "app:version" => json!(env!("CARGO_PKG_VERSION")),
            "app:close-ready" | "app:answer-close" | "app:minimize-to-tray" | "app:close" => {
                let prefs = self.store.prefs();
                shell::handle(
                    &self.app,
                    channel,
                    &args,
                    prefs["closeAction"].as_str().unwrap_or("ask"),
                )
            }
            #[cfg(feature = "smoke")]
            "test:notifications" => {
                json!(shell::NOTICES.load(std::sync::atomic::Ordering::Relaxed))
            }
            #[cfg(feature = "smoke")]
            "test:resume" => self.request("app:resume", vec![]),
            "app:resume" => {
                self.lcu.reset();
                self.latest = Value::Null;
                Value::Null
            }
            "data:initialize" => {
                let mut reply = self.store.handle(channel, &args);
                if reply["ok"] == true {
                    self.initialized = true;
                    reply["value"]["data"]["board"] = self.board.clone();
                }
                reply
            }
            _ if !self.initialized => failure("尚未載入資料，請重新開啟。"),
            #[cfg(feature = "gpui")]
            "gpui:solo" => {
                let state = self.room.state();
                if state["connection"] != "disconnected"
                    || (!state["room"].is_null() && state["room"]["closed"] != true)
                {
                    return failure("共享房間使用中，未記錄本機抽籤結果");
                }
                let offline = self.legacy || conflict();
                match record_solo(
                    &mut self.recorded,
                    &mut self.store,
                    &mut self.delivery,
                    arg,
                    offline,
                ) {
                    Ok(stats) => {
                        send(&self.app, "app:stats", stats);
                        let status = &self.delivery.status;
                        let delivery = (status["round"] == arg["id"]).then_some(status);
                        json!({"ok":true,"delivery":delivery,
                            "deliverySkipped":arg["destination"].is_string() && delivery.is_none()})
                    }
                    Err(message) => failure(&message),
                }
            }
            #[cfg(feature = "gpui")]
            "sync-room:get-state" if self.legacy => json!({"ok":true,"state":self.room.state()}),
            #[cfg(feature = "gpui")]
            "data:remember-player" => self.store.handle(channel, &args),
            "app:board" => {
                if let (Some(board), Some(patch)) = (self.board.as_object_mut(), arg.as_object()) {
                    for (key, value) in patch {
                        if matches!(
                            key.as_str(),
                            "tool" | "manual" | "client" | "applied" | "review" | "error" | "hero"
                        ) {
                            board.insert(key.to_owned(), value.clone());
                        }
                    }
                }
                Value::Null
            }
            "app:background" => {
                if !self.legacy {
                    match arg.as_str() {
                        Some("retry") if self.receipt["reportFailed"] == true => self.report(),
                        Some("discord") => {
                            self.delivery.retry(args.get(1).unwrap_or(&Value::Null));
                        }
                        _ => {}
                    }
                }
                self.snapshot()
            }
            "lol:set-follow" if arg.is_boolean() => {
                let enabled = arg == true;
                if self.following != enabled {
                    self.following = enabled;
                    self.lcu.reset();
                    self.latest = Value::Null;
                    if !enabled && self.room.group().is_some() {
                        self.room.depart();
                    }
                }
                json!({"ok":true,"latest":self.latest})
            }
            _ if self.legacy
                && (channel.starts_with("lol:")
                    || channel.starts_with("sync-room:")
                    || channel == "data:discord-send") =>
            {
                failure(&self.problem)
            }
            "lol:read-lobby" => {
                let start = Instant::now();
                let value = self.lcu.read();
                self.diagnose(
                    "lobby",
                    if value["ok"] == true { "ok" } else { "failed" },
                    start,
                );
                let id = self.room.player_id();
                if value["ok"] == true && !id.is_empty() && value["lobby"]["localPlayerId"] != id {
                    return failure("目前登入的帳號已變更，請離開好友同步後再重新加入。");
                }
                #[cfg(feature = "gpui")]
                if self.following && value["ok"] == true && (arg == "refresh" || arg == "reapply") {
                    let team = &value["lobby"];
                    if arg == "reapply" {
                        let prefs = self.store.prefs();
                        if self.room.retry_status(team) != Some(true)
                            || prefs["groupSync"] != true
                            || players(team).len() < 2
                            || prefs["groupAccount"] != account_key(text(&team["localPlayerId"]))
                        {
                            return failure("目前無法重新申請，請確認大廳與同步狀態。");
                        }
                        self.room.clear_blocked_group();
                    }
                    self.changed(value.clone(), "");
                }
                value
            }
            "lol:apply-roles"
                if args.len() == 4
                    && if cfg!(feature = "gpui") {
                        args[2].is_array()
                    } else {
                        args[2].is_null()
                    } =>
            {
                let state = self.room.state();
                if state["connection"] != "disconnected"
                    || (!state["room"].is_null() && state["room"]["closed"] != true)
                {
                    return failure("共享房間使用中，未套用本機抽籤結果");
                }
                if text(&args[3]).is_empty() || text(&args[1]).is_empty() {
                    return failure("無法確認登入帳號");
                }
                let start = Instant::now();
                #[cfg(not(feature = "gpui"))]
                let result = self.lcu.apply(arg, text(&args[1]), text(&args[3]));
                #[cfg(feature = "gpui")]
                let result = self
                    .lcu
                    .apply_guarded(arg, text(&args[1]), text(&args[3]), |team| {
                        !conflict() && crate::lobby::team_key(team).is_ok_and(|key| key == args[2])
                    });
                self.diagnose(
                    "apply",
                    if result["ok"] == true {
                        "applied"
                    } else {
                        "failed"
                    },
                    start,
                );
                result
            }
            "data:save-preferences" => {
                if arg.get("groupAccount").is_some()
                    || (arg.get("syncUrl").is_some() && arg["groupSync"] != true)
                {
                    return failure("請重新啟用好友同步");
                }
                let change = arg.get("groupSync").is_some();
                if arg["groupSync"] == true {
                    if self.legacy {
                        return failure(&self.problem);
                    }
                    let url = match crate::transport::validate_url(text(&arg["syncUrl"])) {
                        Ok(url) => url,
                        Err(message) => return failure(&message),
                    };
                    let current = self.lcu.read();
                    let id = text(&current["lobby"]["localPlayerId"]);
                    #[cfg(feature = "gpui")]
                    let resume = args.get(1).and_then(Value::as_str) == Some("resume-group");
                    #[cfg(not(feature = "gpui"))]
                    let resume = false;
                    if current["ok"] != true || id.is_empty() {
                        // Only restore an existing consent. Reconcile checks the live
                        // account again before the first remote connection.
                        let saved = self.store.prefs();
                        if !resume || saved["syncUrl"] != url || !saved["groupAccount"].is_string()
                        {
                            return failure("請先進入 LoL 大廳，確認本機帳號後再啟用。");
                        }
                    } else {
                        #[cfg(feature = "gpui")]
                        if resume && !can_resume_group(&self.store.prefs(), id, &url) {
                            return failure("帳號或服務已變更，請從好友同步設定重新確認。");
                        }
                        args[0]["groupAccount"] = json!(account_key(id));
                    }
                    args[0]["syncUrl"] = json!(url);
                }
                let result = self.store.handle(channel, &args);
                if change && result["ok"] == true {
                    if !self.legacy || !cfg!(feature = "gpui") {
                        self.problem.clear();
                    }
                    self.room.clear_blocked_group();
                    if self.room.group().is_some() {
                        self.room.depart();
                    }
                    self.schedule();
                }
                result
            }
            "data:discord-change" if self.delivery.busy() => {
                failure("Discord 正在傳送，請稍後再變更目的地。")
            }
            "data:discord-change" => {
                let result = self.store.handle(channel, &args);
                if result["ok"] == true {
                    self.delivery.reset();
                }
                result
            }
            "data:save-stats" | "data:import-stats" | "data:open-folder" => {
                self.store.handle(channel, &args)
            }
            "sync-room:discover"
            | "sync-room:connect"
            | "sync-room:disconnect"
            | "sync-room:get-state"
            | "sync-room:command" => self.room.handle(channel, &args, &mut self.lcu),
            _ => failure("不支援的桌面操作"),
        }
    }

    fn schedule(&mut self) {
        let team = &self.latest["lobby"];
        let leader = players(team)
            .iter()
            .any(|p| p["id"] == team["localPlayerId"] && p["isLeader"] == true);
        self.join_at = Some(Instant::now() + Duration::from_millis(if leader { 80 } else { 850 }));
    }

    fn changed(&mut self, reply: Value, phase: &str) {
        self.latest = reply;
        let team = &self.latest["lobby"];
        if self.latest["ok"] != true {
            self.join_at = None;
            if self.room.group().is_some() {
                self.room.skip_current_result();
                if !active(phase) {
                    self.room.depart();
                }
            }
        } else {
            let id = text(&team["localPlayerId"]);
            if !self.account.is_empty() && self.account != id {
                self.room.depart();
                self.delivery.reset();
                self.receipt = Value::Null;
                self.board = json!({});
                self.recorded = Recent::default();
                self.applied = Recent::default();
                self.warning.clear();
                send(&self.app, "app:account", Value::Null);
            }
            self.account = id.to_owned();
            if self.room.group().is_some()
                && (self.room.group() != group_key(team) || self.room.player_id() != id)
            {
                self.room.skip_current_result();
            }
            self.schedule();
        }
        send(&self.app, "lol:lobby-changed", self.latest.clone());
    }

    fn reconcile(&mut self) -> Result<(), String> {
        self.join_at = None;
        let prefs = self.store.prefs();
        if !self.following || prefs["groupSync"] != true || self.latest["ok"] != true {
            return Ok(());
        }
        let team = &self.latest["lobby"];
        let group = group_key(team);
        let own = text(&team["localPlayerId"]);
        if self.room.group().is_some()
            && (self.room.group() != group
                || self.room.player_id() != own
                || self.room.state()["connection"] == "disconnected")
        {
            self.room.depart();
        }
        if own.is_empty() || prefs["groupAccount"] != account_key(own) {
            return Err("登入帳號不同，已暫停好友同步。請由設定停用後再重新授權。".into());
        }
        if group.is_none() {
            return Err("無法核對大廳識別，已暫停自動同步。".into());
        }
        let url = prefs["syncUrl"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(self.room.configured_url())
            .to_owned();
        if url.is_empty() {
            return Err("請在設定的好友同步頁填入服務網址。".into());
        }
        let state = self.room.state();
        let room = &state["room"];
        if self.room.group().is_some()
            && state["localIsHost"] == true
            && state["connection"] == "connected"
        {
            let names: Vec<_> = players(team).iter().map(|p| p["name"].clone()).collect();
            let members = room["members"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            for m in members
                .iter()
                .chain(room["pendingMembers"].as_array().into_iter().flatten())
            {
                if m["manual"] != true
                    && m["id"] != state["memberId"]
                    && !names.contains(&m["name"])
                {
                    self.room
                        .command(json!({"type":"remove","memberId":m["id"]}))?;
                }
            }
            if room["result"].is_null()
                && room["preferences"].as_object().is_none_or(|p| p.is_empty())
                && (room["lobbySynced"] != true
                    || names.len() != members.len()
                    || members.iter().any(|m| !names.contains(&m["name"])))
            {
                self.room
                    .command(json!({"type":"sync-lobby","names":names}))?;
            }
        } else if room.is_null() && state["connection"] == "disconnected" && players(team).len() > 1
        {
            self.room
                .group_connect(&url, team, prefs["autoApplyRoles"] == true, &mut self.lcu)?;
        }
        Ok(())
    }

    fn report(&mut self) {
        let state = self.room.state();
        let result = &state["room"]["result"];
        if !current(&state, &self.receipt) {
            return;
        }
        let cmd =
            json!({"type":"report-apply","resultId":result["id"],"status":self.receipt["status"]});
        self.receipt["reportFailed"] = json!(self.room.command(cmd).is_err());
    }

    fn results(&mut self) {
        for result in self.room.take_draws() {
            #[cfg(feature = "gpui")]
            if conflict() {
                self.check_at = Instant::now();
                self.check_legacy();
                return;
            }
            if !self.recorded.first(text(&result["id"]).to_owned()) {
                continue;
            }
            match self.store.record(&result["results"]) {
                Ok(stats) => send(&self.app, "app:stats", stats),
                Err(_) => self.warning = "統計未儲存，請檢查資料檔。".into(),
            }
            self.delivery.submit(&self.store.discord(), &result);
        }
        if !self.room.fresh_result() {
            return;
        }
        let state = self.room.state();
        if state["groupMode"] == true
            && (!self.following
                || self.store.prefs()["groupSync"] != true
                || self.latest["ok"] != true
                || self.room.group() != group_key(&self.latest["lobby"])
                || self.room.player_id() != self.account)
        {
            return;
        }
        let Some((key, name, roles)) = pending(&state) else {
            return;
        };
        #[cfg(feature = "gpui")]
        if conflict() {
            self.check_at = Instant::now();
            self.check_legacy();
            return;
        }
        if !self.applied.first(key) {
            return;
        }
        let result = &state["room"]["result"];
        self.receipt =
            json!({"id":result["id"],"localSession":state["localSession"],"working":true});
        self.publish();
        let start = Instant::now();
        let (status, label) = if state["autoApply"] == true {
            let room = &mut self.room;
            let rows = &result["results"];
            let value = self
                .lcu
                .apply_guarded(rows, &name, &room.player_id(), |lobby| {
                    #[cfg(feature = "gpui")]
                    if conflict() {
                        return false;
                    }
                    room.refresh_authorization();
                    room.authorized(rows, &name, text(&result["id"]), lobby)
                });
            if current(&self.room.state(), &self.receipt) {
                self.room.skip_current_result();
            }
            if value["ok"] == true {
                ("applied", "已成功套用至 LoL 客戶端")
            } else {
                self.receipt["error"] = value["message"].clone();
                ("failed", "套用失敗，請查看 LoL 客戶端")
            }
        } else {
            ("manual", "未啟用自動套用，請手動設定")
        };
        self.diagnose("apply", status, start);
        self.receipt["status"] = json!(status);
        self.receipt["working"] = json!(false);
        #[cfg(feature = "gpui")]
        if conflict() {
            self.check_at = Instant::now();
            self.check_legacy();
            return;
        }
        self.room.poll(&mut self.lcu);
        if current(&self.room.state(), &self.receipt) {
            shell::notify(&self.app, &format!("你的分路為 {roles}\n{label}"));
            #[cfg(all(test, feature = "gpui"))]
            send(&self.app, "test:notification", self.receipt["id"].clone());
            self.report();
        }
    }

    fn tick(&mut self) {
        if !self.initialized {
            return;
        }
        self.check_legacy();
        self.delivery.tick(|| self.store.delivery_settings(), MOCK);
        if !self.legacy {
            if self.following {
                let start = Instant::now();
                if let Some((reply, phase)) = self.lcu.poll() {
                    self.diagnose(
                        "follow",
                        if reply["ok"] == true { "ok" } else { "failed" },
                        start,
                    );
                    self.changed(reply, &phase);
                }
            }
            self.room.poll(&mut self.lcu);
            if self.join_at.is_some_and(|at| Instant::now() >= at) {
                match self.reconcile() {
                    Ok(()) => self.problem.clear(),
                    Err(message) => {
                        self.problem = message;
                        self.join_at = Some(Instant::now() + Duration::from_secs(15));
                    }
                }
            }
            if matches!(
                self.last_room["connection"].as_str(),
                Some("connected" | "reconnecting")
            ) && self.room.state()["connection"] == "disconnected"
                && self.join_at.is_none()
            {
                self.join_at = Some(Instant::now() + Duration::from_secs(4));
            }
            self.results();
        }
        self.publish();
    }
}

fn current(state: &Value, receipt: &Value) -> bool {
    let result = &state["room"]["result"];
    state["connection"] == "connected"
        && receipt["id"].is_string()
        && state["localSession"] == receipt["localSession"]
        && result["id"] == receipt["id"]
        && result["archived"] != true
}

fn pending(state: &Value) -> Option<(String, String, String)> {
    let room = &state["room"];
    let result = &room["result"];
    let member = state["memberId"].as_str()?;
    if state["connection"] != "connected"
        || state["localSession"].is_null()
        || state["consentContext"].is_null()
        || result["archived"] == true
        || !room["applyStatus"][member].is_null()
        || (state["autoApply"] == true && state["authorizedResultId"] != result["id"])
    {
        return None;
    }
    let own = room["members"]
        .as_array()?
        .iter()
        .find(|m| m["id"] == member)?;
    let row = result["results"]
        .as_array()?
        .iter()
        .find(|r| r["name"] == own["name"])?;
    let roles = [&row["main"], &row["secondary"]]
        .into_iter()
        .filter_map(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" / ");
    let key = format!(
        "{}/{}/{}",
        state["localSession"],
        room["createdAt"],
        result["id"].as_str()?
    );
    Some((key, own["name"].as_str()?.to_owned(), roles))
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "gpui")]
    #[test]
    fn quick_resume_requires_previous_account_and_service() {
        let prefs = json!({"groupAccount":account_key("a"),"syncUrl":"wss://example.org/rooms"});
        assert!(can_resume_group(&prefs, "a", "wss://example.org/rooms"));
        assert!(!can_resume_group(&prefs, "b", "wss://example.org/rooms"));
        assert!(!can_resume_group(
            &prefs,
            "a",
            "wss://other.example.org/rooms"
        ));
        assert!(!can_resume_group(
            &Value::Null,
            "a",
            "wss://example.org/rooms"
        ));
    }
    use super::*;
    #[cfg(feature = "gpui")]
    #[test]
    fn offline_draw_is_never_replayed_when_delivery_becomes_available() {
        let dir = std::env::temp_dir().join(format!("gpui-solo-{}", uuid::Uuid::new_v4()));
        let mut store = Store::new(dir.clone(), true);
        let legacy = json!({
            "lolDiscordSync":r#"{"webhookUrl":"https://discord.com/api/webhooks/123456789012345678/synthetic_secret_for_test","enabled":true}"#
        });
        assert_eq!(store.handle("data:initialize", &[legacy])["ok"], true);
        assert_eq!(store.discord()["enabled"], true);
        let mut recorded = Recent::default();
        let mut delivery = Delivery::default();
        let mut draw = json!({"id":"first","destination":"123456789012345678","results":[{"name":"甲#TW","main":"上路","secondary":"打野"}]});
        let stats = record_solo(&mut recorded, &mut store, &mut delivery, &draw, true).unwrap();
        assert_eq!(stats["甲#TW"]["上路"], 1);
        assert_eq!(stats["甲#TW"]["打野"], 0.5);
        assert!(record_solo(&mut recorded, &mut store, &mut delivery, &draw, false).is_err());
        assert!(!delivery.busy());

        draw["id"] = json!("next");
        draw["results"][0]["main"] = json!("無效");
        assert!(record_solo(&mut recorded, &mut store, &mut delivery, &draw, false).is_err());
        assert!(!delivery.busy());
        draw["results"][0]["main"] = json!("上路");
        let stats = record_solo(&mut recorded, &mut store, &mut delivery, &draw, false).unwrap();
        assert_eq!(stats["甲#TW"]["上路"], 2);
        assert!(delivery.busy());
        assert_eq!(delivery.status["round"], "next");
        delivery.reset();
        assert!(record_solo(&mut recorded, &mut store, &mut delivery, &draw, false).is_err());
        assert!(!delivery.busy());
        let mut stats = stats;
        for destination in [Value::Null, json!("changed")] {
            draw["id"] = json!(format!("held-{destination}"));
            draw["destination"] = destination;
            stats = record_solo(&mut recorded, &mut store, &mut delivery, &draw, false).unwrap();
            assert!(!delivery.busy());
        }
        assert_eq!(stats["甲#TW"]["上路"], 4);
        let mut reopened = Store::new(dir.clone(), true);
        assert_eq!(
            reopened.handle("data:initialize", &[])["value"]["data"]["stats"],
            stats
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn restore_reports_only_the_current_local_result() {
        let mut state = json!({"connection":"connected","memberId":"2","localSession":81,
            "consentContext":4, "autoApply":true, "authorizedResultId":"draw",
            "room":{"createdAt":50, "members":[{"id":"1","name":"甲#TW"},{"id":"2","name":"乙#TW"}],
                "result":{"id":"draw","results":[{"name":"甲#TW","main":"下路"},{"name":"乙#TW","main":"上路","secondary":"中路"}]}}});
        let mut applied = Recent::default();
        let (key, name, roles) = pending(&state).unwrap();
        assert_eq!(name, "乙#TW");
        assert_eq!(roles, "上路 / 中路");
        assert!(applied.first(key));
        let receipt = json!({"id":"draw","localSession":81});
        assert!(current(&state, &receipt));
        state["connection"] = json!("reconnecting");
        assert!(!current(&state, &receipt));
        assert!(pending(&state).is_none());
        state["connection"] = json!("connected");
        assert!(!applied.first(pending(&state).unwrap().0));
        state["localSession"] = json!(82);
        assert!(!current(&state, &receipt));
        state["authorizedResultId"] = Value::Null;
        assert!(pending(&state).is_none());
    }

    #[test]
    fn replay_and_consent() {
        let mut state = json!({"connection":"connected","memberId":"1","localSession":4,"consentContext":3,
          "room":{"createdAt":10,"members":[{"id":"1","name":"A#TW"}],"result":{"id":"round","results":[{"name":"A#TW","main":"上路"}]}}});
        let mut keys = Recent::default();
        let (key, _, roles) = pending(&state).unwrap();
        assert_eq!(roles, "上路");
        assert!(keys.first(key));
        assert!(!keys.first(pending(&state).unwrap().0));
        state["autoApply"] = json!(true);
        assert!(pending(&state).is_none());
        state["authorizedResultId"] = json!("round");
        assert!(pending(&state).is_some());
        state["room"]["applyStatus"] = json!({"1":"manual"});
        assert!(pending(&state).is_none());
        state["room"]["applyStatus"] = json!({});
        state["room"]["result"]["archived"] = json!(true);
        assert!(pending(&state).is_none());
        assert!(!current(&state, &json!({"id":"round","localSession":4})));
    }
}
