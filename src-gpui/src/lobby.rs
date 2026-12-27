//! Solo play and LoL lobby hand-off. All LCU and persistence requests run on
//! the background owner. A draw and retry each need a fresh, matching team.
use crate::Board;
use gpui_kit::{div, Context, Div, ParentElement, Styled, Window};
use serde_json::{json, Value};
use std::collections::HashSet;

const BAD_TEAM: &str = "無法確認登入帳號或完整 Riot ID，請重新讀取隊伍。";
const OFFLINE: &str = "暫時讀不到 LoL 大廳，請確認客戶端已開啟。";
const REVIEW: &str = "LoL 隊伍或帳號已變更，請確認新名單再抽籤。";

pub(crate) fn team_key(team: &Value) -> Result<Value, &'static str> {
    let players = team["players"].as_array().ok_or(BAD_TEAM)?;
    let own = team["localPlayerId"].as_str().ok_or(BAD_TEAM)?;
    if !(1..=5).contains(&players.len()) {
        return Err(BAD_TEAM);
    }
    let (mut ids, mut names) = (HashSet::new(), HashSet::new());
    let mut pairs = Vec::new();
    for player in players {
        let id = player["id"].as_str().ok_or(BAD_TEAM)?;
        let name = player["name"].as_str().ok_or(BAD_TEAM)?;
        let (account, tag) = name.split_once('#').ok_or(BAD_TEAM)?;
        if id.trim().is_empty()
            || account.trim().is_empty()
            || tag.trim().is_empty()
            || tag.contains('#')
            || name.trim() != name
            || name.chars().any(char::is_control)
            || name.encode_utf16().count() > 200
            || !ids.insert(id)
            || !names.insert(name)
        {
            return Err(BAD_TEAM);
        }
        pairs.push((id, name));
    }
    if !ids.contains(own) {
        return Err(BAD_TEAM);
    }
    pairs.sort_unstable();
    Ok(json!([
        own,
        pairs,
        team["partyId"],
        team["queueId"],
        team["mapId"],
        team["isCustom"]
    ]))
}

fn describe(reply: &Value) -> Result<Value, String> {
    if reply["ok"] != true {
        return Err(reply["message"].as_str().unwrap_or(OFFLINE).into());
    }
    let mut team = reply["lobby"].clone();
    let key = team_key(&team)?;
    let own = team["players"]
        .as_array()
        .and_then(|players| players.iter().find(|p| p["id"] == team["localPlayerId"]))
        .ok_or(BAD_TEAM)?
        .clone();
    team["key"] = key;
    team["own"] = own;
    Ok(team)
}

fn blank() -> Value {
    json!({"players":[],"preferences":{},"result":[]})
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Application {
    #[default]
    None,
    Applying,
    Applied,
    Failed,
    Manual,
}

pub(crate) struct Lobby {
    client: Value,
    team: Value,
    pending: String,
    destination: Value,
    error: String,
    application: Application,
    failure: String,
    confirm_apply: bool,
    reviewed: Value,
    held: bool,
}

impl Default for Lobby {
    fn default() -> Self {
        Self {
            client: blank(),
            team: Value::Null,
            pending: String::new(),
            destination: Value::Null,
            error: String::new(),
            application: Application::None,
            failure: String::new(),
            confirm_apply: false,
            reviewed: Value::Null,
            held: false,
        }
    }
}

impl Lobby {
    fn changed(&self) -> bool {
        !self.team.is_null() && self.client["team"]["key"] != self.team["key"]
    }

    fn adopt(&mut self) {
        let mut preferences = json!({});
        if self.client["team"]["own"]["id"] == self.team["own"]["id"] {
            for player in self.team["players"].as_array().into_iter().flatten() {
                let name = player["name"].as_str().unwrap_or_default();
                if let Some(role) = self.client["preferences"].get(name) {
                    preferences[name] = role.clone();
                }
            }
        }
        self.client = json!({"team":self.team, "players":self.team["players"],
            "preferences":preferences,"result":[]});
        self.application = Application::None;
        self.failure.clear();
    }

    fn receive(&mut self, reply: &Value) -> bool {
        match describe(reply) {
            Ok(team) => {
                self.error.clear();
                self.team = team;
                if self.client["team"].is_null() {
                    self.adopt();
                }
                true
            }
            Err(message) => {
                self.error = message;
                false
            }
        }
    }

    fn has_result(&self) -> bool {
        self.client["result"]
            .as_array()
            .is_some_and(|r| !r.is_empty())
    }

    fn receive_push(&mut self, reply: &Value) -> bool {
        // A fresh lobby event can overtake a read reply on the UI queue.
        // Retire that token so the older reply cannot authorize a draw.
        let stale = matches!(
            self.pending.split(':').nth(1),
            Some("draw" | "retry" | "refresh" | "confirm")
        );
        if stale {
            self.pending.clear();
            self.reviewed = Value::Null;
        }
        self.receive(reply);
        stale
    }
}

fn auto_read(prefs: &Value) -> bool {
    prefs["followLobby"] != false
}
impl Board {
    pub(crate) fn using_lobby(&self) -> bool {
        self.following()
            && !self.lobby.client["team"].is_null()
            && (self.lobby.has_result()
                || (self.bg["offline"] != true
                    && self.lobby.error.is_empty()
                    && self.latest["ok"] == true))
    }
    pub(crate) fn hold_manual(&mut self) {
        if self.following() && !self.using_lobby() && !self.room_active() {
            self.lobby.held = true;
            self.latest = Value::Null;
            crate::enqueue(&self.app, "lol:set-follow", vec![json!(false)]);
        }
    }
    pub(crate) fn resume_empty(&mut self) {
        if self.lobby.held
            && self.manual["players"].as_array().is_some_and(Vec::is_empty)
            && self.lobby.pending.is_empty()
        {
            self.lobby_follow();
        }
    }
    pub(crate) fn following(&self) -> bool {
        auto_read(&self.prefs) && !self.lobby.held
    }

    pub(crate) fn solo(&self) -> &Value {
        if self.using_lobby() {
            &self.lobby.client
        } else {
            &self.manual
        }
    }

    pub(crate) fn solo_mut(&mut self) -> &mut Value {
        if self.using_lobby() {
            &mut self.lobby.client
        } else {
            &mut self.manual
        }
    }

    pub(crate) fn solo_locked(&self) -> bool {
        !self.lobby.pending.is_empty()
            || self.room_busy()
            || self.room_active()
            || (self.using_lobby() && (self.lobby.changed() || self.bg["offline"] == true))
    }

    fn lobby_request(&mut self, channel: &str, args: Vec<Value>, task: &str) {
        let tag = format!("lobby:{task}:{}", uuid::Uuid::new_v4());
        self.lobby.pending = tag.clone();
        self.request(channel, args, &tag);
    }

    pub(crate) fn lobby_follow(&mut self) {
        self.lobby.held = false;
        let follow = self.following();
        if !follow && self.manual["players"].as_array().is_some_and(Vec::is_empty) {
            let players: Vec<_> = self.lobby.client["players"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|p| json!({"name":p["name"]}))
                .collect();
            self.manual = json!({"players":players,"preferences":self.lobby.client["preferences"],"result":[]});
        }
        self.latest = Value::Null;
        self.lobby.error.clear();
        self.lobby_request("lol:set-follow", vec![json!(follow)], "follow");
    }

    fn solo_draw(&mut self) {
        if self.solo_locked() || self.discord_pending() {
            self.notice = "請等目前操作完成後再抽籤。".into();
            return;
        }
        let board = self.solo();
        let rows = match crate::rules::draw(&board["players"], &board["preferences"]) {
            Ok(rows) => rows,
            Err(e) => {
                self.notice = e.to_string();
                return;
            }
        };
        let round = uuid::Uuid::new_v4().to_string();
        let command =
            json!({"id":round,"results":rows,"destination":self.lobby.destination.take()});
        let board = self.solo_mut();
        board["round"] = json!(round);
        board["result"] = rows;
        if self.using_lobby() {
            self.lobby.application = Application::None;
            self.lobby.failure.clear();
        }
        self.ui.reveal();
        self.lobby_request("gpui:solo", vec![command], "score");
    }

    fn apply_current(&mut self) {
        if !self.following() || !self.lobby.has_result() || self.prefs["autoApplyRoles"] != true {
            return;
        }
        if self.solo_locked() || !self.lobby.error.is_empty() {
            self.lobby.application = Application::Failed;
            self.lobby.failure = "大廳已更新，未更改客戶端，請重新確認。".into();
            self.notice = self.lobby.failure.clone();
            return;
        }
        let client = &self.lobby.client;
        let team = &client["team"];
        let args = vec![
            client["result"].clone(),
            team["own"]["name"].clone(),
            team["key"].clone(),
            team["own"]["id"].clone(),
        ];
        self.lobby.application = Application::Applying;
        self.lobby_request("lol:apply-roles", args, "apply");
    }

    pub(crate) fn lobby_event(&mut self, tag: &str, v: &Value, _cx: &mut Context<Self>) {
        match tag {
            "ready" if self.following() => self.lobby_follow(),
            "app:account" => {
                if self.following() {
                    self.lobby = Lobby::default();
                    self.notice = "已切換 LoL 帳號，請重新確認隊伍。".into();
                }
            }
            "lol:lobby-changed" if self.following() => {
                if self.lobby.receive_push(v) {
                    self.notice = "大廳已更新，請確認名單後再試。".into();
                }
            }
            _ if !tag.is_empty() && tag == self.lobby.pending => {
                self.lobby.pending.clear();
                let message = |fallback: &str| v["message"].as_str().unwrap_or(fallback).to_owned();
                match tag.split(':').nth(1).unwrap_or_default() {
                    "follow" => {
                        if v["ok"] != true {
                            self.notice = message(OFFLINE);
                        } else if self.following()
                            && !v["latest"].is_null()
                            && self.latest.is_null()
                        {
                            self.latest = v["latest"].clone();
                            self.lobby.receive(&v["latest"]);
                        }
                    }
                    "score" => {
                        if v["ok"] != true {
                            self.notice = message("統計紀錄失敗，已保留抽籤結果。");
                            return;
                        }
                        if v["deliverySkipped"] == true {
                            self.notice = "Discord 設定或連線已變更，本輪未傳送。".into();
                        }
                        if self.using_lobby() {
                            if self.prefs["autoApplyRoles"] == true {
                                self.apply_current();
                            } else {
                                self.lobby.application = Application::Manual;
                            }
                        }
                    }
                    "apply" => {
                        if v["ok"] == true {
                            self.lobby.application = Application::Applied;
                            self.lobby.failure.clear();
                            self.notice = "已套用自己的 LoL 分路。".into();
                        } else {
                            self.lobby.application = Application::Failed;
                            self.lobby.failure = message("套用分路失敗，請查看客戶端。");
                            self.notice = self.lobby.failure.clone();
                        }
                    }
                    task @ ("confirm" | "refresh" | "draw" | "retry") if self.following() => {
                        let reviewed = self.lobby.reviewed.take();
                        self.latest = v.clone();
                        if !self.lobby.receive(v) {
                            self.notice = self.lobby.error.clone();
                        } else if self.lobby.changed() {
                            if task == "confirm" && reviewed == self.lobby.team["key"] {
                                self.lobby.adopt();
                                self.notice = "已更新隊伍，請確認指定位置。".into();
                                self.panel.clear();
                            } else {
                                self.notice = REVIEW.into();
                                self.panel = "lobby".into();
                            }
                        } else if task == "draw" {
                            self.solo_draw();
                        } else if task == "retry" {
                            self.apply_current();
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    pub(crate) fn lobby_action(
        &mut self,
        action: &str,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        if !self.lobby.pending.is_empty() {
            return;
        }
        if self.room_busy()
            || (self.room_active() && !(action == "lobby:follow" && self.room["groupMode"] == true))
        {
            self.notice = "正在同步，請稍候。".into();
            return;
        }
        self.notice.clear();
        if action == "lobby:draw" {
            // Pin the visible destination before the asynchronous lobby refresh.
            // Never auto-send a draw made while offline or with delivery off.
            if self.discord_pending() {
                self.notice = "請等 Discord 設定完成後再抽籤。".into();
                return;
            }
            let discord = &self.data["discord"];
            self.lobby.destination = if self.bg["offline"] == false && discord["enabled"] == true {
                discord["activeDestinationId"].clone()
            } else {
                Value::Null
            };
        }
        match action {
            "lobby:follow" | "lobby:auto" | "lobby:manual" => {
                let follow = match action {
                    "lobby:auto" => true,
                    "lobby:manual" => false,
                    _ => !self.following(),
                };
                if self.following() == follow && !self.lobby.held {
                    return;
                }
                self.prefs["followLobby"] = json!(follow);
                self.save_prefs();
                self.lobby_follow();
                if follow && self.prefs["groupSync"] == true {
                    self.notice = "已依設定啟用好友同步。".into();
                }
            }
            "lobby:refresh" | "lobby:confirm" if self.following() => {
                self.lobby.reviewed = self.lobby.team["key"].clone();
                self.lobby_request(
                    "lol:read-lobby",
                    vec![json!(action.trim_start_matches("lobby:"))],
                    action.trim_start_matches("lobby:"),
                );
            }
            "lobby:draw" if !self.using_lobby() => {
                self.hold_manual();
                self.solo_draw();
            }
            "lobby:draw" | "lobby:retry" => {
                if self.lobby.changed() {
                    self.notice = REVIEW.into();
                    self.panel = "lobby".into();
                } else if self.lobby.client["team"].is_null() || self.bg["offline"] == true {
                    self.notice = "請先確認 LoL 大廳，或切換至手動名單。".into();
                    self.panel = "lobby".into();
                } else if action == "lobby:draw" {
                    self.lobby_request("lol:read-lobby", vec![], "draw");
                } else if self.following()
                    && self.lobby.application == Application::Failed
                    && self.lobby.has_result()
                    && self.prefs["autoApplyRoles"] == true
                {
                    self.lobby_request("lol:read-lobby", vec![], "retry");
                }
            }
            "lobby:apply" if self.prefs["autoApplyRoles"] != true => {
                self.lobby.confirm_apply = true;
                self.panel = "lobby".into();
            }
            "lobby:apply" | "lobby:allow"
                if action == "lobby:apply" || self.lobby.confirm_apply =>
            {
                self.lobby.confirm_apply = false;
                if action == "lobby:allow" {
                    self.panel = self.panel_history.pop().unwrap_or_default();
                }
                self.prefs["autoApplyRoles"] = json!(action == "lobby:allow");
                self.save_prefs();
            }
            "lobby:cancel" => {
                self.lobby.confirm_apply = false;
                self.panel = self.panel_history.pop().unwrap_or_default();
            }
            _ => {}
        }
    }

    pub(crate) fn lobby_attention(&self) -> bool {
        self.lobby.changed()
            || !self.lobby.error.is_empty()
            || self.lobby.has_result()
                && matches!(
                    self.lobby.application,
                    Application::Failed | Application::Applying | Application::Applied
                )
    }
    pub(crate) fn lobby_status(&self) -> &'static str {
        if !self.following() {
            return "手動名單";
        }
        if self.bg["offline"] == true {
            "已暫停"
        } else if self.lobby.changed() {
            "確認新隊伍"
        } else if !self.lobby.error.is_empty() {
            "讀取失敗"
        } else if !self.lobby.pending.is_empty() {
            "處理中…"
        } else if self.lobby.client["team"].is_null() {
            "等待大廳"
        } else if self.lobby.has_result() {
            match self.lobby.application {
                Application::Applied => "分路已套用",
                Application::Failed => "套用失敗",
                Application::Applying => "套用中…",
                _ => "手動套用分路",
            }
        } else if self.prefs["autoApplyRoles"] == true {
            "抽籤後自動套用"
        } else {
            "抽籤後手動套用"
        }
    }

    pub(crate) fn lobby_title(&self) -> &'static str {
        if self.lobby.confirm_apply {
            "自動套用分路"
        } else if self.lobby.changed() {
            "確認新隊伍"
        } else {
            "大廳狀態"
        }
    }
    pub(crate) fn reset_lobby_prompt(&mut self) {
        self.lobby.confirm_apply = false;
    }
    pub(crate) fn lobby_panel(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut body = div().flex().flex_col().gap_2();
        if self.lobby.confirm_apply {
            return body
                .child(self.label("抽籤後會更新你在 LoL 的主副位。五人隊伍會清除副位。"))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(self.btn("取消", "lobby:cancel", cx))
                        .child(self.btn("同意自動套用", "lobby:allow", cx)),
                );
        }
        if self.lobby.changed() {
            body = body.child(self.label("隊伍已變更，確認後會取代上一輪名單及結果。"));
            for p in self.lobby.team["players"].as_array().into_iter().flatten() {
                body = body.child(self.label(p["name"].as_str().unwrap_or_default()));
            }
            return body.child(self.btn("確認使用新隊伍", "lobby:confirm", cx));
        }
        body.child(self.label(self.lobby_status()))
    }
}

#[cfg(test)]
mod tests {
    use super::{auto_read, describe, team_key, Lobby};
    use serde_json::{json, Value};

    #[::core::prelude::v1::test]
    fn detection_defaults_to_auto_but_respects_manual() {
        assert!(auto_read(&json!({})));
        assert!(!auto_read(&json!({"followLobby":false})));
    }
    fn fixture() -> Value {
        json!({"ok":true,"lobby":{"localPlayerId":"me","players":[
            {"name":"小米#TW1","id":"me"},{"name":"小米#TW2","id":"pal"}
        ],"partyId":"a","mapId":11,"queueId":420,"isCustom":false}})
    }

    #[::core::prelude::v1::test]
    fn team_key_is_stable_only_for_same_accounts_and_lobby() {
        let mut a = fixture()["lobby"].clone();
        let key = team_key(&a).unwrap();
        a["players"].as_array_mut().unwrap().reverse();
        a["players"][0]["firstPosition"] = json!("TOP");
        a["fetchedAt"] = json!(1);
        assert_eq!(team_key(&a).unwrap(), key);
        for (field, value) in [
            ("queueId", json!(400)),
            ("partyId", json!("b")),
            ("mapId", json!(12)),
            ("isCustom", json!(true)),
            ("localPlayerId", json!("pal")),
        ] {
            let mut b = a.clone();
            b[field] = value;
            assert_ne!(team_key(&b).unwrap(), key);
        }
        a["players"][0]["name"] = json!("小米#TW3");
        assert_ne!(team_key(&a).unwrap(), key);
    }

    #[::core::prelude::v1::test]
    fn invalid_identity_fails_closed() {
        for (field, value) in [
            ("name", "玩家"),
            ("name", "玩家#"),
            ("name", "玩家#TW#"),
            ("name", "小米#TW1"),
            ("id", ""),
            ("id", "me"),
        ] {
            let mut bad = fixture();
            bad["lobby"]["players"][1][field] = json!(value);
            assert!(describe(&bad).is_err());
        }
    }

    #[::core::prelude::v1::test]
    fn gpui_draw_rechecks_party_before_lcu_write_and_retries_same_round() {
        let mut lcu = crate::lcu::Lcu::new(true);
        for count in 1..=5 {
            let mut lobby = fixture()["lobby"].clone();
            lobby["players"] = Value::Array(
                (0..count)
                    .map(|i| {
                        json!({
                            "id":format!("id{i}"), "name":format!("玩家{i}#TW"),
                            "firstPosition":"MIDDLE", "secondPosition":"UTILITY"
                        })
                    })
                    .collect(),
            );
            lobby["localPlayerId"] = json!("id0");
            let key = team_key(&lobby).unwrap();
            let draw = crate::rules::draw(&lobby["players"], &json!({"玩家0#TW":"上路"})).unwrap();
            let guarded = |live: &Value| team_key(live).is_ok_and(|live_key| live_key == key);
            let mut stale = lobby.clone();
            stale["partyId"] = json!("changed");
            lcu.fixture(stale.clone());
            assert_eq!(
                lcu.apply_guarded(&draw, "玩家0#TW", "id0", guarded)["ok"],
                false
            );
            assert_eq!(lcu.read()["lobby"], stale);
            lcu.fixture(lobby.clone());
            for replay in [false, true] {
                let applied = lcu.apply_guarded(&draw, "玩家0#TW", "id0", guarded);
                assert_eq!(applied["ok"], true, "{applied}");
                assert_eq!(applied["applied"]["unchanged"], replay);
                assert_eq!(applied["applied"]["firstPosition"], "TOP");
                assert_eq!(
                    applied["applied"]["secondPosition"] == "UNSELECTED",
                    count == 5
                );
                assert_eq!(lcu.read()["lobby"]["players"][1], lobby["players"][1]);
            }
        }
    }

    #[::core::prelude::v1::test]
    fn new_lobby_event_invalidates_only_preflight_reads() {
        for task in [
            "confirm", "draw", "retry", "refresh", "apply", "score", "follow",
        ] {
            let mut state = Lobby {
                pending: format!("lobby:{task}:token"),
                ..Lobby::default()
            };
            let stale = matches!(task, "confirm" | "draw" | "retry" | "refresh");
            assert_eq!(state.receive_push(&fixture()), stale);
            assert_eq!(state.pending.is_empty(), stale);
        }
    }

    #[::core::prelude::v1::test]
    fn stale_or_failed_refresh_preserves_result_until_review() {
        let mut state = Lobby::default();
        assert!(state.receive(&fixture()));
        state.client["preferences"] = json!({"小米#TW1":"上路","小米#TW2":"中路"});
        state.client["result"] = json!([{"name":"小米#TW1","main":"上路"}]);
        let old = state.client.clone();
        let mut next = fixture();
        next["lobby"]["players"].as_array_mut().unwrap().pop();
        assert!(state.receive(&next));
        assert!(state.changed());
        assert!(!state.receive(&json!({"ok":false})));
        assert_eq!(state.client, old);
        assert!(state.receive(&next));
        state.adopt();
        assert!(!state.has_result());
        assert!(!state.changed());
        assert_eq!(state.client["preferences"], json!({"小米#TW1":"上路"}));
    }
}
