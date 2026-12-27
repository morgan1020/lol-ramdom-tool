//! The desktop actor owns the socket, trust records, scoring and side effects.
//! A room snapshot is display-only. Only explicit actions below start a draw.
use crate::{transport::validate_url, Board};
use gpui_kit::{prelude::*, *};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const TITLE: &str = "英雄聯盟抽籤工具房間邀請";
const STALE: &str = "隊伍或房間狀態已變更，請重新確認。";

fn row() -> Div {
    div().flex().flex_row().items_center().flex_wrap().gap_2()
}
fn stack() -> Div {
    div().flex().flex_col().gap_2().w_full()
}

impl Board {
    pub(crate) fn reset_rooms_panel(&mut self) {
        self.rooms.confirm = None;
    }
    pub(crate) fn sync_settings(&self, cx: &mut Context<Self>) -> Div {
        let waiting = !self.following();
        let enabled = self.prefs["groupSync"] == true;
        let mut body = stack().gap(px(3.));
        if waiting {
            body = body
                .child(
                    row()
                        .child(self.label("自動配對同隊好友").flex_1())
                        .child(self.section(if enabled { "已暫停" } else { "未開啟" })),
                )
                .child(
                    self.label("開啟自動讀取大廳後即可配對")
                        .text_size(px(13.))
                        .text_color(rgb(self.board_colors().muted)),
                );
        } else {
            body = body.child(self.switch_row("自動配對同隊好友", enabled, "rooms:quick", cx));
        }
        body
    }
    pub(crate) fn team_changed(&self) -> bool {
        self.room_host()
            && (!self.rooms.review.is_null() || self.room["room"]["lobbySynced"] != true)
    }
    pub(crate) fn team_review(&self, cx: &mut Context<Self>) -> Div {
        let names = list(&self.rooms.review["names"])
            .iter()
            .map(s)
            .collect::<Vec<_>>()
            .join("、");
        stack()
            .child(self.label(if names.is_empty() {
                "請重新讀取目前的 LoL 大廳。".into()
            } else {
                format!("新名單　{names}")
            }))
            .child(self.btn("更新隊伍", "rooms:refresh", cx))
    }
    pub(crate) fn rooms_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut pane = stack();
        if let Some((title, payload, _)) = &self.rooms.confirm {
            let initial = payload["initial"] == true;
            return pane.child(self.label(title.clone())).child(
                row()
                    .child(self.btn(
                        if initial {
                            "授權並自動配對"
                        } else {
                            "確認"
                        },
                        "rooms:confirm",
                        cx,
                    ))
                    .child(self.btn(
                        if initial {
                            "關閉自動配對"
                        } else {
                            "取消"
                        },
                        "rooms:dismiss",
                        cx,
                    )),
            );
        }
        for msg in [
            &self.room["error"],
            &self.room["trustError"],
            &self.bg["problem"],
        ] {
            if !s(msg).is_empty() {
                pane = pane.child(self.label(s(msg).to_string()));
            }
        }
        if !self.rooms.busy.is_empty() {
            let mut line = row().child(self.label("正在處理房間操作…"));
            if ["rooms:created:", "rooms:joined:", "rooms:found:"]
                .iter()
                .any(|step| self.rooms.busy.starts_with(*step))
            {
                line = line.child(self.btn("取消連線", "rooms:cancel", cx));
            }
            return pane.child(line);
        }
        let c = self.board_colors();
        let hint = |v: &str| {
            div()
                .child(v.to_owned())
                .text_color(rgb(c.muted))
                .text_size(px(13.))
        };
        if self.panel == "advanced" {
            let group = self.prefs["groupSync"] == true;
            pane = pane.child(self.section("同步服務位址"));
            if group {
                pane = pane
                    .child(self.label(s(&self.prefs["syncUrl"])))
                    .child(hint("關閉自動配對後即可編輯。"));
            } else {
                pane = pane
                    .child(self.input("rooms:url", "wss://…/rooms", window, cx))
                    .child(hint(
                        "請使用好友提供的服務位址。配對時會分享 Riot ID 和抽籤結果。",
                    ))
                    .child(self.btn("確認位址並配對", "rooms:enable", cx));
            }
            if !s(&self.room["fingerprint"]).is_empty() {
                pane = pane
                    .child(self.rule())
                    .child(self.section("我的裝置指紋"))
                    .child(self.label(s(&self.room["fingerprint"])));
            }
            if self.prefs["autoJoin"] == true {
                pane = pane.child(self.switch_row("舊版自動加入", true, "rooms:autojoin", cx));
            }
            return pane
                .child(self.rule())
                .child(self.section("程式資訊"))
                .child(hint(&format!(
                    "版本 {}　·　英雄資料 {}",
                    crate::updates::current_label(),
                    crate::rules::champion_version()
                )))
                .child(
                    row()
                        .child(self.btn("立即縮到系統匣", "tray", cx))
                        .child(self.btn("立即結束程式", "quit", cx)),
                );
        }
        if self.panel != "trusted" {
            return pane.child(self.label(self.room_badge()));
        }
        let hosts = list(&self.room["trustedPeers"]);
        let mut devices = stack().min_h(px(301.)).pt_3().child(hint(
            "已配對的好友下次同隊時會自動連線。更換帳號或裝置後需重新確認。",
        ));
        if hosts.is_empty() {
            devices = devices.child(
                stack()
                    .items_center()
                    .justify_center()
                    .h(px(220.))
                    .child(self.sym("shield"))
                    .child(self.label("還沒有已配對的好友"))
                    .child(hint(if self.room["trustAvailable"] == true {
                        "第一次同隊時，隊長核准後就會自動配對。"
                    } else {
                        "目前無法記住好友，仍可手動加入。"
                    })),
            );
        }
        for peer in hosts {
            let id = s(&peer["id"]);
            let actions = if peer["groupPair"] == true {
                "同隊自動配對"
            } else {
                match (peer["canApprove"] == true, peer["canAutoJoin"] == true) {
                    (true, true) => "自動核准、加入",
                    (true, false) => "自動核准",
                    _ => "自動加入",
                }
            };
            devices = devices
                .child(
                    row()
                        .child(
                            stack()
                                .flex_1()
                                .child(self.label(format!("{} · {actions}", s(&peer["name"]))))
                                .child(hint(&format!(
                                    "我的帳號　{}　{}",
                                    s(&peer["localName"]),
                                    s(&peer["serviceUrl"])
                                ))),
                        )
                        .child(self.btn("解除配對", format!("rooms:forget:{id}"), cx)),
                )
                .child(self.rule());
        }
        pane.child(self.enter(devices, "room-devices"))
    }
    pub(crate) fn player_state(&self, m: &Value) -> &'static str {
        if m["manual"] == true {
            return "僅抽籤";
        }
        if self.room["connection"] != "connected" || m["connected"] != true {
            return "離線";
        }
        if list(&self.rooms.board["result"]).is_empty() {
            return "在線";
        }
        let room = &self.room["room"];
        let receipt = &self.bg["receipt"];
        let own = m["id"] == self.room["memberId"]
            && receipt["id"] == room["result"]["id"]
            && receipt["localSession"] == self.room["localSession"];
        let outcome = if own {
            &receipt["status"]
        } else {
            &room["applyStatus"][s(&m["id"])]
        };
        match s(outcome) {
            "applied" => "已套用",
            "manual" => "手動換路",
            "failed" => "套用失敗",
            _ if own && receipt["working"] == true => "套用中",
            _ => "等待回報",
        }
    }
    pub(crate) fn captain_badge(&self) -> Div {
        let c = self.board_colors();
        row()
            .flex_none()
            .flex_nowrap()
            .gap(px(4.))
            .px(px(7.))
            .py(px(3.))
            .rounded(px(6.))
            .bg(rgb(c.gold))
            .text_color(rgb(c.soft))
            .child(self.sym("crown").text_color(rgb(c.soft)))
            .child(
                self.label("隊長")
                    .text_size(px(12.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(c.soft)),
            )
    }
    pub(crate) fn retry_report(&self) -> bool {
        let r = &self.room["room"];
        let receipt = &self.bg["receipt"];
        self.room["connection"] == "connected"
            && r["result"]["id"].is_string()
            && r["result"]["archived"] != true
            && receipt["id"] == r["result"]["id"]
            && receipt["localSession"] == self.room["localSession"]
            && receipt["reportFailed"] == true
            && r["applyStatus"][s(&self.room["memberId"])].is_null()
    }
}

#[derive(Default)]
pub(crate) struct Rooms {
    from_card: bool,
    board: Value,
    generation: u64,
    busy: String,
    plan: Value,
    confirm: Option<(String, Value, Value)>,
    review: Value,
    auto: Value,
    next_search: Option<Instant>,
    shown: Value,
    initialized_url: bool,
    sync_offered: bool,
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn find<'a>(v: &'a Value, id: &Value) -> Option<&'a Value> {
    list(v).iter().find(|m| m["id"] == *id && !id.is_null())
}

fn invite(input: &str, fallback: &str) -> Result<(String, String), String> {
    if input.encode_utf16().count() > 4096 {
        return Err("邀請內容過長".into());
    }
    let lines: Vec<_> = input.trim().lines().map(str::trim).collect();
    let (url, code) = match lines.as_slice() {
        [code] => (fallback, *code),
        [title, address, number] if *title == TITLE => (
            address
                .strip_prefix("服務：")
                .ok_or("請貼上完整邀請")?
                .trim(),
            number
                .strip_prefix("房碼：")
                .ok_or("請貼上完整邀請")?
                .trim(),
        ),
        _ => return Err("請貼上完整邀請或輸入房碼。".into()),
    };
    let service = validate_url(url.trim())?;
    if !(6..=16).contains(&code.len()) || !code.bytes().all(|c| c.is_ascii_alphanumeric()) {
        return Err("房間代碼格式錯誤".into());
    }
    if url::Url::parse(&service).is_ok_and(|u| u.path() == "/rooms")
        && (code.len() != 10 || !code.bytes().all(|c| c.is_ascii_hexdigit()))
    {
        return Err("雲端房間代碼需為 10 位十六進位字元".into());
    }
    Ok((service, code.to_ascii_uppercase()))
}

fn approved(state: &Value) -> bool {
    let r = &state["room"];
    r["closed"] != true
        && r["pendingApproval"] != true
        && find(&r["members"], &state["memberId"]).is_some_and(|m| m["approved"] == true)
}

fn live_members(state: &Value) -> usize {
    if !approved(state)
        || state["connection"] != "connected"
        || state["room"]["lobbySynced"] != true
    {
        return 0;
    }
    let members = list(&state["room"]["members"]);
    let online =
        |m: &&Value| m["manual"] != true && m["connected"] == true && m["approved"] == true;
    if !members
        .iter()
        .filter(online)
        .any(|m| m["id"] == state["memberId"])
    {
        return 0;
    }
    members.iter().filter(online).count()
}
fn view(state: &Value) -> Value {
    let r = &state["room"];
    if !approved(state) {
        return json!({"players":[],"preferences":{},"result":[]});
    }
    let mut snapshot = json!({"players":r["members"],"preferences":r["preferences"],"result":[]});
    if r["lobbySynced"] == true
        && r["result"]["archived"] != true
        && r["result"]["results"].is_array()
    {
        snapshot["result"] = r["result"]["results"].clone();
    }
    snapshot
}

fn context(state: &Value) -> Value {
    let r = &state["room"];
    json!([
        state["localSession"],
        state["consentContext"],
        r["roomId"],
        r["createdAt"],
        r["revision"],
        r["hostId"]
    ])
}

// A later server snapshot may already contain a different draw. A visual
// acknowledgement, just like the worker, must refer to this exact round.
fn expected_round(state: &Value, plan: &Value) -> bool {
    let room = &state["room"];
    let result = &room["result"];
    let Some(version) = plan["version"].as_u64() else {
        return false;
    };
    let code = s(&room["roomId"]);
    let expected = if room["protocol"] == 2 {
        let Some(created) = room["createdAt"].as_u64() else {
            return false;
        };
        format!("{code}:{created}:{version}")
    } else {
        format!("{code}:{version}")
    };
    !code.is_empty()
        && state["localSession"] == plan["context"][0]
        && state["consentContext"] == plan["context"][1]
        && room["roomId"] == plan["context"][2]
        && room["createdAt"] == plan["context"][3]
        && result["archived"] != true
        && result["version"] == version
        && result["id"] == expected
}

fn team(lobby: &Value) -> Result<Value, String> {
    let key = crate::lobby::team_key(lobby)?;
    let names = list(&lobby["players"])
        .iter()
        .map(|p| &p["name"])
        .collect::<Vec<_>>();
    let own = find(&lobby["players"], &lobby["localPlayerId"]).ok_or(STALE)?;
    Ok(json!({"names":names,"name":own["name"],"key":key}))
}

fn same(roster: &Value, room: &Value) -> bool {
    let players = list(&room["members"]);
    let names = list(&roster["names"]);
    room["lobbySynced"] == true
        && !names.is_empty()
        && names.len() == players.len()
        && players.iter().all(|p| names.contains(&p["name"]))
}

fn auto_search(state: &Value, prefs: &Value, lobby: &Value) -> Option<Value> {
    if prefs["groupSync"] == true
        || prefs["followLobby"] != true
        || prefs["autoJoin"] != true
        || state["trustAvailable"] != true
        || state["connection"] != "disconnected"
        || !state["room"].is_null()
        || lobby["ok"] != true
    {
        return None;
    }
    let roster = team(&lobby["lobby"]).ok()?;
    let mut urls = list(&state["trustedPeers"])
        .iter()
        .filter(|p| {
            p["canAutoJoin"] == true
                && p["localName"] == roster["name"]
                && list(&roster["names"]).contains(&p["name"])
        })
        .map(|p| s(&p["serviceUrl"]));
    let url = urls.next()?;
    if url.is_empty() || urls.any(|u| u != url) {
        return None;
    }
    Some(
        json!({"url":url,"names":roster["names"],"autoJoin":true,"autoApply":prefs["autoApplyRoles"]==true}),
    )
}

impl Board {
    pub(crate) fn room_busy(&self) -> bool {
        !self.rooms.busy.is_empty() || self.room["connection"] == "connecting"
    }
    pub(crate) fn room_active(&self) -> bool {
        let r = &self.room["room"];
        r.is_object()
            && r["closed"] != true
            && (r["pendingApproval"] == true || approved(&self.room))
    }
    pub(crate) fn room_host(&self) -> bool {
        approved(&self.room)
            && self.room["localIsHost"] == true
            && self.room["memberId"] == self.room["room"]["hostId"]
    }
    pub(crate) fn room_board(&self) -> &Value {
        &self.rooms.board
    }
    pub(crate) fn room_can_pick(&self, i: usize) -> bool {
        let room = &self.room["room"];
        let m = &room["members"][i];
        m.is_object()
            && self.rooms.busy.is_empty()
            && self.room["connection"] == "connected"
            && approved(&self.room)
            && room["lobbySynced"] == true
            && self.rooms.review.is_null()
            && (self.room_host() || (room["protocol"] == 2 && m["id"] == self.room["memberId"]))
    }
    pub(crate) fn sync_count(&self) -> usize {
        live_members(&self.room)
    }
    pub(crate) fn sync_interrupted(&self) -> bool {
        self.room["connection"] == "reconnecting"
            || (self.room_active() && self.room["connection"] == "disconnected")
    }
    pub(crate) fn source_notice(&self) -> Option<(String, bool)> {
        let r = &self.room["room"];
        if self.sync_interrupted() {
            return Some(("同步中斷".into(), false));
        }
        if r["pendingApproval"] == true
            || (self.room_host() && !list(&r["pendingMembers"]).is_empty())
        {
            return Some((self.room_badge(), false));
        }
        if self.prefs["groupSync"] == true
            && self.following()
            && (!s(&self.bg["problem"]).is_empty() || !s(&self.room["error"]).is_empty())
        {
            return Some(("同步暫停".into(), false));
        }
        let count = self.sync_count();
        (count > 1).then(|| (format!("同步 {count} 人（含你）"), true))
    }
    pub(crate) fn room_badge(&self) -> String {
        let r = &self.room["room"];
        let pending = list(&r["pendingMembers"]).len();
        if self.sync_interrupted() {
            "同步中斷，等待重新連線".into()
        } else if self.room_host() && pending > 0 {
            format!("待核准 {pending}")
        } else if r["pendingApproval"] == true {
            "等待核准".into()
        } else if self.room_active() && self.room["groupMode"] != true {
            "手動房間".into()
        } else if self.room_busy() {
            "處理中…".into()
        } else if self.prefs["groupSync"].is_null() {
            "首次使用需授權".into()
        } else if self.prefs["groupSync"] != true {
            "同步關閉".into()
        } else if !self.following()
            || self.bg["offline"] == true
            || !s(&self.bg["problem"]).is_empty()
        {
            "同步暫停".into()
        } else if self.sync_count() > 1 {
            format!("{} 人同步中", self.sync_count())
        } else if self.latest["ok"] == true {
            "等待隊友".into()
        } else {
            "等待大廳".into()
        }
    }
    pub(crate) fn offer_pairing(&mut self, cx: &mut Context<Self>) {
        // Never create a server identity until the first account/service consent.
        if self.rooms.sync_offered
            || !self.prefs["groupSync"].is_null()
            || self.prefs["autoJoin"] == true
            || !self.using_lobby()
            || self.latest["ok"] != true
            || self.hero
            || !self.panel.is_empty()
            || self.solo_locked()
            || self.bg["offline"] == true
            || self.bg.is_null()
        {
            return;
        }
        let Ok(url) = validate_url(self.get("rooms:url").trim()) else {
            return;
        };
        self.rooms.sync_offered = true;
        let patch = json!({"groupSync":true,"syncUrl":url,"followLobby":true});
        if self.prefs["groupAccount"].is_string() && self.prefs["syncUrl"] == url {
            self.room_send("data:save-preferences", patch, "resume");
        } else {
            self.room_ask(format!("要自動與同一個 LoL 大廳的好友配對嗎？授權後會透過 {url} 分享 Riot ID 和抽籤結果。首次核准後會記住配對。"),json!({"type":"group","initial":true,"patch":patch}));
        }
        cx.notify();
    }
    pub(crate) fn room_tick(&mut self) {
        let search = if self.following()
            && self.panel.is_empty()
            && !self.solo_locked()
            && !self.room_busy()
        {
            auto_search(&self.room, &self.prefs, &self.latest).unwrap_or_default()
        } else {
            Value::Null
        };
        if search != self.rooms.auto {
            if !self.rooms.auto.is_null() && self.room["connection"] == "disconnected" {
                self.request(
                    "sync-room:command",
                    vec![json!({"type":"cancel-discovery"})],
                    "rooms:cancel-search",
                );
            }
            self.rooms.auto = search;
            self.rooms.next_search = None;
        }
        if !self.rooms.auto.is_null()
            && self.rooms.next_search.is_none_or(|at| Instant::now() >= at)
        {
            self.rooms.next_search = Some(Instant::now() + Duration::from_secs(15));
            self.request(
                "sync-room:discover",
                vec![self.rooms.auto.clone()],
                "rooms:search",
            );
        }
    }
    #[cfg(feature = "smoke")]
    pub(crate) fn start_duo(&mut self) {
        let url = std::env::var("LOL_ROOM_SERVICE_URL").unwrap_or_default();
        if url.starts_with("ws://127.0.0.1:") {
            self.room_send("data:save-preferences", json!({"theme":"dark","followLobby":true,"syncUrl":url,"groupSync":true,"closeAction":"quit"}), "group");
        }
    }
    fn room_send(&mut self, channel: &str, payload: Value, step: &str) {
        self.rooms.generation += 1;
        self.rooms.busy = format!("rooms:{step}:{}", self.rooms.generation);
        let args = if step == "resume" {
            vec![payload, json!("resume-group")]
        } else if payload.is_null() {
            vec![]
        } else {
            vec![payload]
        };
        self.request(channel, args, &self.rooms.busy);
    }
    fn room_cmd(&mut self, cmd: Value, step: &str) {
        self.room_send("sync-room:command", cmd, step);
    }
    fn room_state_changed(&mut self) {
        self.rooms.board = view(&self.room);
        let room = &self.room["room"];
        let id = json!([self.room["localSession"], room["result"]["id"]]);
        if !list(&self.rooms.board["result"]).is_empty() && self.rooms.shown != id && !self.hero {
            self.ui.reveal();
        }
        self.rooms.shown = id;
        if !self.room_host() || same(&self.rooms.review, room) {
            self.rooms.review = Value::Null
        }
        if self
            .rooms
            .confirm
            .as_ref()
            .is_some_and(|(_, _, key)| *key != context(&self.room))
        {
            self.rooms.confirm = None;
        }
        if !self.rooms.initialized_url {
            let url = [
                &self.prefs["syncUrl"],
                &self.room["serviceUrl"],
                &self.room["defaultServiceUrl"],
            ]
            .into_iter()
            .map(s)
            .find(|v| !v.is_empty())
            .unwrap_or("")
            .to_owned();
            if !url.is_empty() && self.get("rooms:url").is_empty() {
                self.set("rooms:url", url);
                self.rooms.initialized_url = true;
            }
        }
    }
    pub(crate) fn rooms_event(&mut self, tag: &str, v: &Value, _cx: &mut Context<Self>) {
        match tag {
            "sync-room:state" | "ready" | "initial-room" => self.room_state_changed(),
            "app:account" => {
                self.rooms = Rooms {
                    generation: self.rooms.generation,
                    ..Default::default()
                };
                // Keep public trust metadata when the worker has no changed
                // room state to publish after an account switch.
                self.room["room"] = Value::Null;
                self.room["memberId"] = Value::Null;
                self.room["connection"] = json!("disconnected");
            }
            "lol:lobby-changed" if self.room_host() && v["ok"] == true => {
                if let Ok(now) = team(&v["lobby"]) {
                    self.rooms.review = if same(&now, &self.room["room"]) {
                        Value::Null
                    } else {
                        now
                    };
                }
            }
            _ if !tag.is_empty() && self.rooms.busy == tag => {
                self.rooms.busy.clear();
                if let Err(err) = self.room_reply(tag.split(':').nth(1).unwrap_or(""), v) {
                    self.notice = err;
                }
            }
            _ => {}
        }
    }
    fn room_reply(&mut self, step: &str, v: &Value) -> Result<(), String> {
        if step == "retry" {
            self.notice = if v["receipt"]["reportFailed"] == true {
                "仍無法回報套用狀態"
            } else {
                "已重新回報套用狀態"
            }
            .into();
            return Ok(());
        }
        if v["ok"] != true {
            return Err(v["message"]
                .as_str()
                .unwrap_or("房間操作失敗，請稍後再試。")
                .to_owned());
        }
        let p = self.rooms.plan.clone();
        let st = &v["state"];
        match step {
            "read" => {
                let roster = team(&v["lobby"])?;
                self.rooms.plan["team"] = roster.clone();
                match s(&p["action"]) {
                    "draw" | "refresh" => {
                        let r = &self.room["room"];
                        if !self.room_host()
                            || p["context"] != context(&self.room)
                            || find(&r["members"], &self.room["memberId"])
                                .is_none_or(|m| m["name"] != roster["name"])
                        {
                            return Err(STALE.into());
                        }
                        if !same(&roster, r)
                            && r["lobbySynced"] == true
                            && (p["action"] == "draw" || p["review"]["key"] != roster["key"])
                        {
                            self.rooms.review = roster;
                            self.panel = "review".into();
                            return Err("大廳已變更。請核對新名單後按「更新隊伍」。".into());
                        }
                        if p["action"] == "draw" {
                            if self.discord_pending() || !same(&roster, r) {
                                return Err(STALE.into());
                            }
                            self.rooms.plan["version"] = json!(r["resultVersion"]
                                .as_u64()
                                .unwrap_or(0)
                                .checked_add(1)
                                .ok_or(STALE)?);
                            self.room_cmd(json!({"type":"draw","revision":r["revision"],"consentContext":self.room["consentContext"]}),"draw");
                        } else {
                            self.room_cmd(
                                json!({"type":"sync-lobby","names":roster["names"]}),
                                "refresh",
                            );
                        }
                    }
                    "find" => self.room_send(
                        "sync-room:discover",
                        json!({"url":p["url"],"names":roster["names"]}),
                        "found",
                    ),
                    _ => self.room_connect(&Value::Null),
                }
            }
            "found" => match s(&v["match"]["status"]) {
                "found" => self.room_connect(&v["match"]),
                "ambiguous" => return Err("同隊有多個房間，請貼上主持人的邀請。".into()),
                _ => return Err("找不到隊伍的房間，請貼上主持人的邀請。".into()),
            },
            "created" => {
                if st["localIsHost"] != true {
                    return Err(STALE.into());
                }
                self.room_cmd(
                    json!({"type":"sync-lobby","names":p["team"]["names"]}),
                    "linked",
                );
            }
            "linked" => {
                let names = list(&p["team"]["names"]);
                if self.solo()["team"]["key"] == p["team"]["key"]
                    && self.solo()["preferences"]
                        .as_object()
                        .is_some_and(|v| !v.is_empty())
                {
                    let mut prefs = self.solo()["preferences"].clone();
                    if let Some(o) = prefs.as_object_mut() {
                        o.retain(|name, _| names.iter().any(|n| n == name.as_str()));
                    }
                    if prefs.as_object().is_some_and(|o| !o.is_empty()) {
                        self.room_cmd(json!({"type":"draw-settings","revision":st["room"]["revision"],"preferences":prefs,"drawMode":"custom"}),"done");
                    }
                }
            }
            "refresh" => {
                self.rooms.review = Value::Null;
                if self.panel == "review" {
                    self.panel.clear();
                }
                self.notice = "已同步大廳名單，請確認後再抽籤。".into();
            }
            "draw" => {
                if !expected_round(st, &p) {
                    return Err("房間已更新，無法確認本輪抽籤。".into());
                }
                if self.panel == "rooms" {
                    self.panel.clear()
                }
            }
            "auto" => {
                self.prefs["autoApplyRoles"] = st["autoApply"].clone();
                self.save_prefs();
            }
            "group" | "resume" => {
                let was_following = self.following();
                for key in [
                    "groupSync",
                    "groupAccount",
                    "syncUrl",
                    "autoJoin",
                    "followLobby",
                ] {
                    if let Some(value) = v["value"]["preferences"].get(key) {
                        self.prefs[key] = value.clone();
                    }
                }
                if !was_following
                    && self.prefs["groupSync"] == true
                    && self.prefs["followLobby"] == true
                {
                    self.lobby_follow();
                }
                if self.panel == "advanced" && self.prefs["groupSync"] == true {
                    self.panel = self.panel_history.pop().unwrap_or_default();
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn room_connect(&mut self, found: &Value) {
        let p = &self.rooms.plan;
        let create = p["action"] == "create";
        let mut options = json!({"url":p["url"],"name":p["team"]["name"],
            "autoApply":self.prefs["autoApplyRoles"]==true,"action":if create {"create"}else{"join"}});
        if !create {
            options["roomId"] = if found.is_null() {
                p["code"].clone()
            } else {
                found["roomId"].clone()
            };
            if !found.is_null() {
                options["teamKey"] = found["teamKey"].clone()
            }
        }
        self.room_send(
            "sync-room:connect",
            options,
            if create { "created" } else { "joined" },
        );
    }
    fn room_ask(&mut self, title: impl Into<String>, payload: Value) {
        self.rooms.from_card = self.panel.is_empty()
            && matches!(
                s(&payload["type"]),
                "approve" | "transfer" | "remove" | "trust"
            );
        self.rooms.confirm = Some((title.into(), payload, context(&self.room)));
        self.panel = "rooms".into();
    }
    fn room_execute(&mut self, payload: Value) {
        match s(&payload["type"]) {
            "group" => self.room_send("data:save-preferences", payload["patch"].clone(), "group"),
            "disconnect" => self.room_send("sync-room:disconnect", Value::Null, "done"),
            "auto-apply" => self.room_cmd(payload, "auto"),
            "code" => {
                self.rooms.plan = payload;
                self.room_send("lol:read-lobby", Value::Null, "read");
            }
            _ => self.room_cmd(payload, "done"),
        }
    }
    pub(crate) fn rooms_action(
        &mut self,
        action: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(err) = self.room_action_inner(action, cx) {
            self.notice = err;
        }
    }
    fn room_action_inner(&mut self, action: &str, cx: &mut Context<Self>) -> Result<(), String> {
        let action = action.strip_prefix("rooms:").ok_or(STALE)?;
        if action == "cancel" {
            self.room_send("sync-room:disconnect", Value::Null, "done");
            return Ok(());
        }
        if !self.rooms.busy.is_empty() {
            return Err("請稍候，正在處理房間操作。".into());
        }
        self.notice.clear();
        let r = &self.room["room"];
        let connected = self.room["connection"] == "connected";
        match action {
            "withdraw"
                if connected && r["pendingApproval"] == true && self.room["groupMode"] == true =>
            {
                self.room_cmd(
                    json!({"type":"withdraw","localSession":self.room["localSession"]}),
                    "done",
                );
            }
            "reapply"
                if !self.room_active()
                    && self.bg["reapplyReady"] == true
                    && self.following()
                    && self.prefs["groupSync"] == true =>
            {
                self.room_send("lol:read-lobby", json!("reapply"), "reapply");
            }
            "dismiss" => {
                if self.panel == "rooms" && !self.rooms.from_card {
                    self.panel = self.panel_history.pop().unwrap_or_default();
                }
                if self.rooms.from_card {
                    self.panel.clear();
                }
                if self
                    .rooms
                    .confirm
                    .take()
                    .is_some_and(|(_, payload, _)| payload["initial"] == true)
                {
                    self.room_send("data:save-preferences", json!({"groupSync":false}), "group");
                    self.panel.clear();
                }
            }
            "confirm" => {
                let (_, payload, key) = self.rooms.confirm.take().ok_or(STALE)?;
                if key != context(&self.room) {
                    return Err(STALE.into());
                }
                if payload["initial"] == true || self.rooms.from_card {
                    self.panel.clear();
                }
                if self.panel == "rooms" {
                    self.panel = self.panel_history.pop().unwrap_or_default();
                }
                self.room_execute(payload);
            }
            "create" | "find" | "multi"
                if !self.room_active() && self.prefs["groupSync"] != true =>
            {
                let entry = self.get("rooms:url");
                if validate_url(entry.trim()).is_err()
                    && (action != "multi" || self.get("rooms:multi").trim().lines().count() == 1)
                {
                    return Err("請先設定同步服務位址，或貼上完整邀請。".into());
                }
                if action == "multi" {
                    let (url, room_id) = invite(&self.get("rooms:multi"), &entry)?;
                    self.room_ask(
                        format!("向 {url} 申請加入房間 {room_id}？服務會暫存 Riot ID 和結果。"),
                        json!({"type":"code","action":"code","url":url,"code":room_id}),
                    );
                } else {
                    let url = validate_url(entry.trim())?;
                    self.rooms.plan = json!({"action":action,"url":url});
                    self.room_send("lol:read-lobby", Value::Null, "read");
                }
            }
            "url" => {}
            "quick" | "group" | "leave"
                if self.prefs["groupSync"] == true || self.room["groupMode"] == true =>
            {
                let patch = json!({"groupSync":false,"autoJoin":false});
                if self.room_active() || self.room["connection"] == "reconnecting" {
                    self.room_ask(
                        "停用好友同步並退出群組？若你是隊長，將由其他在線成員接任。",
                        json!({"type":"group","patch":patch}),
                    );
                } else {
                    self.room_send("data:save-preferences", patch, "group");
                }
            }
            "quick" | "group" | "enable" if !self.room_active() => {
                self.rooms.sync_offered = true;
                if self.solo_locked() {
                    return Err("請先確認大廳或等目前操作完成。".into());
                }
                let url = match validate_url(self.get("rooms:url").trim()) {
                    Ok(url) => url,
                    Err(_) => {
                        self.panel = "advanced".into();
                        return Err("請先填寫有效的同步服務位址。".into());
                    }
                };
                let patch = json!({"groupSync":true,"syncUrl":url,"followLobby":true});
                if action == "quick"
                    && self.following()
                    && self.prefs["groupAccount"].is_string()
                    && self.prefs["syncUrl"] == url
                {
                    self.room_send("data:save-preferences", patch, "resume");
                } else {
                    let follow = if self.following() {
                        ""
                    } else {
                        "同時開啟大廳自動讀取。"
                    };
                    self.room_ask(format!("開啟好友同步？{follow}進入同一大廳時會連線到 {url} 並分享 Riot ID 和結果。首次核准後，下次同隊會自動配對。"),json!({"type":"group","patch":patch}));
                }
            }
            "autojoin" => {
                self.prefs["autoJoin"] = json!(self.prefs["autoJoin"] != true);
                self.save_prefs();
                self.room_tick();
            }
            "leave" => {
                let title = if self.room_host() && connected {
                    "關閉房間？所有隊友都會離開。"
                } else {
                    "退出房間並停止接收新結果？"
                };
                self.room_ask(
                    title,
                    json!({"type":if connected {"leave"}else{"disconnect"}}),
                );
            }
            "invite" if self.room_host() && self.room["groupMode"] != true => {
                let (url, code) = invite(s(&r["roomId"]), s(&self.room["serviceUrl"]))?;
                cx.write_to_clipboard(ClipboardItem::new_string(format!(
                    "{TITLE}\n服務：{url}\n房碼：{code}"
                )));
                self.notice = "已複製房間邀請".into();
            }
            "retry" => self.room_send("app:background", json!("retry"), "retry"),
            "auto" if self.room_active() => {
                let cmd = json!({"type":"auto-apply","enabled":self.room["autoApply"]!=true,"localSession":self.room["localSession"]});
                if cmd["enabled"] == true {
                    self.room_ask(
                        "啟用自動套用？之後每次抽籤都會更新你在 LoL 大廳的分路偏好。",
                        cmd,
                    )
                } else {
                    self.room_execute(cmd)
                }
            }
            "draw" | "refresh" if self.room_host() && connected => {
                if action == "draw" {
                    if self.discord_pending() || self.bg["receipt"]["working"] == true {
                        return Err("請等目前操作完成後再抽籤。".into());
                    }
                    if !self.rooms.review.is_null()
                        || r["lobbySynced"] != true
                        || self.room["consentContext"].is_null()
                        || list(&r["members"])
                            .iter()
                            .any(|m| m["manual"] != true && m["connected"] != true)
                    {
                        if self.team_changed() {
                            self.panel = "review".into();
                        }
                        return Err("請先確認隊友連線和大廳名單。".into());
                    }
                }
                self.rooms.plan = json!({"action":action,"context":context(&self.room),"review":self.rooms.review});
                self.room_send("lol:read-lobby", Value::Null, "read");
            }
            _ => {
                let (op, arg) = action.split_once(':').ok_or(STALE)?;
                if op == "role" {
                    let (index, role) = arg.split_once(':').ok_or(STALE)?;
                    let i = index.parse::<usize>().map_err(|_| STALE)?;
                    if !self.room_can_pick(i) {
                        return Err(STALE.into());
                    }
                    let name = s(&r["members"][i]["name"]);
                    let mut prefs = r["preferences"].clone();
                    if !prefs.is_object() {
                        prefs = json!({})
                    }
                    if role.is_empty() {
                        if let Some(obj) = prefs.as_object_mut() {
                            obj.remove(name);
                        }
                    } else if crate::rules::ROLES.contains(&role) {
                        prefs[name] = json!(role);
                    } else {
                        return Err(STALE.into());
                    }
                    let mode = if prefs.as_object().is_some_and(|o| !o.is_empty()) {
                        "custom"
                    } else {
                        "random"
                    };
                    self.room_cmd(json!({"type":"draw-settings","drawMode":mode,"preferences":prefs,"revision":r["revision"]}),"done");
                    return Ok(());
                }
                let id = json!(arg);
                if op == "forget" {
                    let peer = find(&self.room["trustedPeers"], &id).ok_or(STALE)?;
                    self.room_ask(
                        format!(
                            "解除與 {} 的配對？之後不再自動加入或核准，也會退出相關的自動連線。",
                            s(&peer["name"])
                        ),
                        json!({"type":"forget","id":id}),
                    );
                    return Ok(());
                }
                if !connected || !approved(&self.room) {
                    return Err(STALE.into());
                }
                let m = find(&r["members"], &id)
                    .or_else(|| find(&r["pendingMembers"], &id))
                    .ok_or(STALE)?;
                let name = s(&m["name"]);
                let fp = s(&m["fingerprint"]);
                let pair = list(&self.room["pairableMemberIds"]).contains(&id);
                match op {
                    "approve" if self.room_host() && m["connected"] == true && find(&r["pendingMembers"],&id).is_some() => {
                        self.room_execute(json!({"type":"approve","memberId":id}));
                    }
                    "remove" if self.room_host() => self.room_ask(
                        if find(&r["pendingMembers"], &id).is_some() {
                            format!("拒絕 {name} 的加入申請？")
                        } else {
                            format!("從同步房間移除 {name}？對方仍會留在 LoL 大廳。")
                        },
                        json!({"type":"remove","memberId":id}),
                    ),
                    "transfer" if self.room_host() && self.room["groupMode"] == true => self
                        .room_ask(
                            format!("轉交抽籤隊長給 {name}？LoL 大廳隊長不會改變。"),
                            json!({"type":"transfer","memberId":id,"revision":r["revision"]}),
                        ),
                    "trust" if pair && m["connected"] == true => self.room_ask(
                        format!(
                            "確認 {name} 的裝置？請先和對方核對「設定 → 進階設定」中的裝置指紋 {fp}。確認後，下次同隊會自動連線。"
                        ),
                        json!({"type":"trust","memberId":id}),
                    ),
                    _ => return Err(STALE.into()),
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{auto_search, context, expected_round, invite, same, team, view, TITLE};
    use serde_json::json;

    #[::core::prelude::v1::test]
    fn draw_confirmation_requires_exact_session_consent_and_round() {
        let mut state = json!({"localSession":7,"consentContext":8,"room":{"roomId":"ABC123",
            "createdAt":100,"result":{"version":3,"id":"ABC123:3"}}});
        let plan = json!({"context":context(&state),"version":3});
        assert!(expected_round(&state, &plan));
        state["room"]["protocol"] = json!(2);
        assert!(!expected_round(&state, &plan));
        state["room"]["result"]["id"] = json!("ABC123:100:3");
        assert!(expected_round(&state, &plan));
        state["localSession"] = json!(9);
        assert!(!expected_round(&state, &plan));
        state["localSession"] = json!(7);
        state["consentContext"] = json!(12);
        assert!(!expected_round(&state, &plan));
    }

    #[::core::prelude::v1::test]
    fn count_only_approved_connected_app_members_in_current_lobby() {
        let mut st = json!({"connection":"connected","memberId":"a","room":{"lobbySynced":true,"members":[
            {"id":"a","approved":true,"connected":true},{"id":"b","approved":true,"connected":true},
            {"id":"c","approved":true,"connected":false},{"id":"d","approved":false,"connected":true},
            {"id":"e","approved":true,"connected":true,"manual":true}]}});
        assert_eq!(super::live_members(&st), 2);
        st["room"]["members"][1]["connected"] = json!(false);
        assert_eq!(super::live_members(&st), 1);
        st["connection"] = json!("reconnecting");
        assert_eq!(super::live_members(&st), 0);
        st["connection"] = json!("connected");
        st["room"]["pendingApproval"] = json!(true);
        assert_eq!(super::live_members(&st), 0);
    }
    #[::core::prelude::v1::test]
    fn invitation_accepts_beta_format_and_rejects_unsafe_endpoints() {
        let text = format!("{TITLE}\r\n服務：wss://example.invalid/rooms/\r\n房碼：b2a299dd98");
        assert_eq!(
            invite(&text, "").unwrap(),
            ("wss://example.invalid/rooms".into(), "B2A299DD98".into())
        );
        assert_eq!(
            invite(" a1234b ", "ws://localhost:8787").unwrap().1,
            "A1234B"
        );
        for bad in [
            "ws://example.invalid/",
            "wss://a:b@example.invalid",
            "wss://example.invalid/#test",
            "wss://example.invalid/rooms",
        ] {
            assert!(invite("ABC543", bad).is_err());
        }
        assert!(invite(&format!("{text}\n多餘"), "").is_err());
    }
    #[::core::prelude::v1::test]
    fn pending_foreign_closed_and_archived_snapshots_cannot_reveal_a_draw() {
        let mut st = json!({"memberId":"b","room":{"lobbySynced":true,"pendingApproval":true,
           "preferences":{"A#TW":"上路"},"members":[{"id":"b","name":"B#TW","approved":true}],
           "result":{"results":[{"name":"B#TW","main":"下路"}]}}});
        assert_eq!(
            view(&st),
            json!({"players":[],"preferences":{},"result":[]})
        );
        st["room"]["pendingApproval"] = json!(false);
        assert_eq!(view(&st)["result"][0]["main"], "下路");
        st["room"]["result"]["archived"] = json!(true);
        assert_eq!(view(&st)["result"], json!([]));
        st["room"]["closed"] = json!(true);
        assert_eq!(view(&st)["players"], json!([]));
        st["room"]["closed"] = json!(false);
        st["memberId"] = json!("c");
        assert_eq!(view(&st)["players"], json!([]));
    }
    #[::core::prelude::v1::test]
    fn legacy_discovery_requires_one_account_scoped_endpoint_and_both_flags() {
        let mut prefs = json!({"followLobby":true,"autoJoin":true});
        let lobby = json!({"ok":true,"lobby":{"localPlayerId":"a","players":[{"id":"a","name":"A#TW"},{"id":"b","name":"B#TW"}]}});
        let mut st = json!({"connection":"disconnected","trustAvailable":true,
            "trustedPeers":[{"canAutoJoin":true,"localName":"A#TW","name":"B#TW","serviceUrl":"ws://localhost:8787/"}]});
        assert_eq!(
            auto_search(&st, &prefs, &lobby).unwrap()["names"],
            json!(["A#TW", "B#TW"])
        );
        for flag in ["followLobby", "autoJoin", "groupSync"] {
            let saved = prefs[flag].take();
            prefs[flag] = json!(flag == "groupSync");
            assert!(auto_search(&st, &prefs, &lobby).is_none());
            prefs[flag] = saved;
        }
        let mut peer = st["trustedPeers"][0].clone();
        peer["serviceUrl"] = json!("ws://localhost:8080/");
        st["trustedPeers"].as_array_mut().unwrap().push(peer);
        assert!(auto_search(&st, &prefs, &lobby).is_none());
        for peer in st["trustedPeers"].as_array_mut().unwrap() {
            peer["localName"] = json!("C#TW");
        }
        assert!(auto_search(&st, &prefs, &lobby).is_none());
    }
    #[::core::prelude::v1::test]
    fn review_detects_identity_or_party_change_across_confirmations() {
        let mut lobby = json!({"localPlayerId":"a","partyId":"party","players":[{"id":"a","name":"A#TW"},{"id":"b","name":"B#TW"}]});
        let before = team(&lobby).unwrap();
        let room = json!({"lobbySynced":true,"members":[{"name":"B#TW"},{"name":"A#TW"}]});
        assert!(same(&before, &room));
        lobby["partyId"] = json!("party2");
        assert_ne!(team(&lobby).unwrap()["key"], before["key"]);
        lobby["players"][1]["name"] = json!("B#NEW");
        assert!(!same(&team(&lobby).unwrap(), &room));
    }
}
