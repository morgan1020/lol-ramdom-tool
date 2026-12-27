//! Desktop-owned room session. Only the actor can initiate a trusted group
//! handshake or turn an acknowledged draw into authority to modify the LCU.
mod consent;
use crate::{
    lcu::Lcu,
    transport::{discover, validate_url, Client},
    trust::{group_key, Trust},
};
use consent::{member, version, Consent};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

const INVALID: &str = "不支援的房間操作";
const STALE: &str = "房間狀態已變更，請重新確認";
const LOBBY: &str = "大廳已變更，請重新確認名單";
const NETWORK: &str = "房間操作失敗，請確認連線與房間狀態";
static SEARCH: AtomicU64 = AtomicU64::new(0);

// Invoked at the IPC boundary too, so a queued cancellation can interrupt an
// automatic search while the actor is blocked on the discovery endpoint.
pub fn cancel_discovery() {
    SEARCH.fetch_add(1, Ordering::SeqCst);
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or("")
}

fn local_endpoint(url: &str) -> bool {
    url::Url::parse(url)
        .is_ok_and(|url| matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")))
}

fn default_service(mock: bool) -> String {
    let runtime = std::env::var("LOL_ROOM_SERVICE_URL").ok();
    let supplied = if mock {
        runtime.filter(|s| local_endpoint(s))
    } else {
        option_env!("LOL_ROOM_SERVICE_URL")
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or(runtime)
            .or_else(|| {
                let file = std::env::current_exe()
                    .ok()?
                    .with_file_name("room-service.json");
                let raw = std::fs::read_to_string(file).ok()?;
                let config: Value = serde_json::from_str(&raw).ok()?;
                Some(config["url"].as_str()?.to_owned())
            })
    };
    supplied
        .and_then(|s| validate_url(&s).ok())
        .unwrap_or_default()
}

fn read(lcu: &mut Lcu) -> Value {
    let mut reply = lcu.read();
    if reply["ok"] == true {
        reply["lobby"].take()
    } else {
        Value::Null
    }
}

fn names(lobby: &Value) -> Value {
    Value::Array(
        lobby["players"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| p["name"].clone())
            .collect(),
    )
}

pub struct Room {
    client: Client,
    trust: Trust,
    session: Value,
    consent: Consent,
    attempt: u64,
    blocked: Option<String>,
    retry_at: Option<std::time::Instant>,
    draws: Vec<Value>,
    configured: String,
    mock: bool,
    needs_trust: bool,
}

impl Room {
    pub fn new(dir: PathBuf, mock: bool) -> Self {
        Self {
            client: Client::new(),
            trust: Trust::new(dir, mock),
            session: Value::Null,
            consent: Consent::default(),
            attempt: 0,
            blocked: None,
            retry_at: None,
            draws: vec![],
            configured: default_service(mock),
            mock,
            needs_trust: false,
        }
    }

    pub fn configured_url(&self) -> &str {
        &self.configured
    }
    pub fn player_id(&self) -> String {
        text(&self.session["identity"]["localId"]).to_owned()
    }
    pub fn group(&self) -> Option<String> {
        self.session["group"].as_str().map(str::to_owned)
    }
    pub fn clear_blocked_group(&mut self) {
        self.blocked = None;
        self.retry_at = None;
    }
    fn pause_group(&mut self, group: String) {
        self.blocked = Some(group);
        self.retry_at = Some(std::time::Instant::now() + std::time::Duration::from_secs(5));
    }
    #[cfg(feature = "gpui")]
    pub fn retry_status(&self, team: &Value) -> Option<bool> {
        let until = self.retry_at?;
        (self.session.is_null() && self.blocked == group_key(team) && self.blocked.is_some())
            .then(|| std::time::Instant::now() >= until)
    }
    pub fn take_draws(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.draws)
    }
    pub fn skip_current_result(&mut self) {
        self.consent.consume(&self.client.state()["room"]);
    }
    pub fn fresh_result(&self) -> bool {
        self.consent.fresh(&self.client.state()["room"])
    }

    fn observe(&mut self, state: &Value) {
        let room = &state["room"];
        let group = self.session["group"].is_string();
        if group
            && room["protocol"] == 2
            && member(room, &state["memberId"]).is_some_and(|m| m["approved"] == true)
        {
            if cfg!(feature = "gpui") && self.session["rememberHost"] == true {
                if self.session["firstCaptain"].is_null() {
                    self.session["firstCaptain"] = room["hostId"].clone();
                }
                if self.session["firstCaptain"] != room["hostId"]
                    || state["memberId"] == room["hostId"]
                {
                    self.session["rememberHost"] = json!(false);
                }
            }
            self.session["action"] = json!(if state["memberId"] == room["hostId"] {
                "create"
            } else {
                "join"
            });
        }
        let verified = !group
            || self.session["action"] == "create"
            || member(room, &room["hostId"])
                .is_some_and(|host| self.trust.trusted_host(&self.session, host));
        self.consent.observe(&self.session, state, verified);
    }

    fn update(&mut self) {
        if self.client.take_removed() {
            if let Some(group) = self.group() {
                self.pause_group(group);
            }
            self.trust.pause(&self.session, true);
        }
        for state in self.client.take_states() {
            self.observe(&state);
        }
        let state = self.client.state();
        if !self.session.is_null()
            && state["connection"] == "disconnected"
            && state["room"].is_null()
        {
            self.trust.pause(&self.session, false);
            self.session = Value::Null;
        }
        self.observe(&state);
        self.needs_trust = !self.session.is_null();
    }

    pub fn state(&self) -> Value {
        let state = self.client.state();
        let mut out = self.trust.visible_state(&self.session, &state);
        if !self.configured.is_empty() {
            out["defaultServiceUrl"] = json!(self.configured);
        }
        if self.session.is_null() {
            return out;
        }
        if self.session["group"].is_string() {
            let digest = format!(
                "{:x}",
                Sha256::digest(text(&self.session["deviceId"]).as_bytes())
            );
            out["fingerprint"] = json!(&digest[..12]);
            out["groupVerified"] = json!(self.consent.id().is_some());
            out["groupMode"] = json!(true);
            #[cfg(feature = "gpui")]
            if self.session["action"] == "join"
                && self.session["rememberHost"] != true
                && state["room"]["pendingApproval"] != true
                && self.consent.id().is_none()
                && !out["trustedMemberIds"]
                    .as_array()
                    .is_some_and(|ids| ids.contains(&state["room"]["hostId"]))
            {
                out["confirmCaptain"] = json!(true);
            }
        }
        if self.session["action"] == "create" {
            out["localIsHost"] = json!(true);
        }
        if let Some(id) = self.consent.id() {
            out["consentContext"] = json!(id);
        }
        out["autoApply"] = self.session["autoApply"].clone();
        out["localSession"] = json!(self.attempt);
        if let Some(result) = self.consent.authorized(&self.session, &state["room"]) {
            out["authorizedResultId"] = result["id"].clone();
        }
        out
    }

    pub fn authorized(&self, results: &Value, name: &str, id: &str, lobby: &Value) -> bool {
        let state = self.client.state();
        let Some(result) = self.consent.authorized(&self.session, &state["room"]) else {
            return false;
        };
        !id.is_empty()
            && result["id"] == id
            && result["results"] == *results
            && self.session["name"] == name
            && lobby["localPlayerId"] == self.session["identity"]["localId"]
            && lobby["localPlayerId"].is_string()
            && self
                .group()
                .is_none_or(|group| group_key(lobby).as_ref() == Some(&group))
    }

    /// Recheck any intervening roster, result or connection updates after
    /// reading the LCU. Never resume or run trust/LCU callbacks inside a write.
    pub fn refresh_authorization(&mut self) {
        if self.client.state()["connection"] == "connected" && self.client.poll(false) {
            self.update();
        }
    }

    pub fn poll(&mut self, lcu: &mut Lcu) {
        let resume = self.client.resume_due()
            && self
                .trust
                .can_resume(&self.session, &self.client.state(), &read(lcu));
        if self.client.poll(resume) {
            self.update();
        }
        if !self.needs_trust {
            return;
        }
        self.needs_trust = false;
        let state = self.client.state();
        if !self.trust.needs_lobby(&self.session, &state) {
            return;
        }
        let lobby = read(lcu);
        let cmd = self.trust.observe(&mut self.session, &state, &lobby);
        self.observe(&state);
        if let Some(cmd) = cmd {
            let _ = self.command(cmd);
        }
    }

    fn check_url(&self, payload: &Value) -> Result<String, String> {
        let url = validate_url(text(&payload["url"]))?;
        if self.mock && !local_endpoint(&url) {
            return Err("測試環境僅允許本機同步服務".into());
        }
        Ok(url)
    }

    fn connect(
        &mut self,
        payload: &Value,
        lobby: &Value,
        automatic: &Value,
        expected: &Value,
    ) -> Result<(), String> {
        let action = text(&payload["action"]);
        if !matches!(action, "join" | "create")
            || ["remember", "autoApply"]
                .iter()
                .any(|k| payload.get(*k).is_some_and(|v| !v.is_boolean()))
        {
            return Err(INVALID.into());
        }
        let url = self.check_url(payload)?;
        let (identity, device) = self.trust.prepare(payload, automatic, lobby)?;
        if payload["group"].is_string() && device.is_none() {
            return Err("無法驗證裝置".into());
        }
        let device_id = device.as_ref().map(|d| d.key.clone());
        let mut options = json!({"action":action,"url":url,"name":payload["name"]});
        for k in ["roomId", "teamKey", "group"] {
            if !payload[k].is_null() {
                options[k] = payload[k].clone();
            }
        }
        if device.is_some() && !expected.is_null() {
            options["expectedHost"] = expected.clone();
        }
        self.attempt += 1;
        self.session = Value::Null;
        self.consent.reset(&Value::Null);
        let connected = self.client.connect(&options, device);
        let state = self.client.state();
        if connected.is_err() || state["connection"] != "connected" || !state["room"].is_object() {
            self.update();
            return Err(self.client_error());
        }
        self.session = json!({"action":action,"group":payload["group"],"players":lobby["players"],
            "name":text(&payload["name"]).trim(),"roomId":state["room"]["roomId"],
            "memberId":state["memberId"],"serviceUrl":state["serviceUrl"],"autoApply":payload["autoApply"]==true,
            "identity":identity,"deviceId":device_id,"automatic":automatic,"checked":[],"blocked":[],
            "rememberHost":payload["remember"]==true || (cfg!(feature="gpui") && action=="join" && payload["group"].is_string())});
        self.consent.reset(&state["room"]);
        self.update();
        Ok(())
    }
    fn client_error(&self) -> String {
        let state = self.client.state();
        let msg = text(&state["error"]);
        if msg.is_empty() || msg.contains("://") {
            NETWORK.into()
        } else {
            msg.to_owned()
        }
    }

    fn discover(&mut self, payload: &Value, lcu: &mut Lcu) -> Result<Value, String> {
        let token = SEARCH.load(Ordering::SeqCst);
        let url = self.check_url(payload)?;
        if payload["autoJoin"] != true {
            let mut result = discover(&url, &payload["names"])?;
            if let Some(obj) = result.as_object_mut() {
                obj.remove("hostTag");
            }
            return Ok(result);
        }
        let paused = json!({"status":"paused"});
        if !self.session.is_null() || self.client.state()["connection"] != "disconnected" {
            return Ok(paused);
        }
        let found = self.trust.find(payload, &read(lcu))?;
        if found["status"] != "found" {
            return Ok(json!({"status":found["status"]}));
        }
        let mut options = json!({"action":"join","url":url,"roomId":found["roomId"],"name":found["name"],"teamKey":found["teamKey"]});
        if let Some(auto) = payload.get("autoApply") {
            options["autoApply"] = auto.clone();
        }
        let lobby = read(lcu);
        if SEARCH.load(Ordering::SeqCst) != token {
            return Ok(paused);
        }
        self.connect(&options, &lobby, &found["peer"], &found["hostTag"])?;
        if SEARCH.load(Ordering::SeqCst) != token {
            self.depart();
            return Ok(paused);
        }
        Ok(json!({"status":"joined"}))
    }

    fn verify_group(&mut self, lcu: &mut Lcu, same: bool) -> Result<Value, String> {
        let lobby = read(lcu);
        let state = self.client.state();
        let players = lobby["players"].as_array().ok_or(LOBBY)?;
        if self.group().is_none()
            || self.group() != group_key(&lobby)
            || self.session["identity"]["localId"] != lobby["localPlayerId"]
            || !players
                .iter()
                .any(|p| p["id"] == lobby["localPlayerId"] && p["name"] == self.session["name"])
            || (same
                && !state["room"]["members"].as_array().is_some_and(|members| {
                    members.len() == players.len()
                        && players
                            .iter()
                            .all(|p| members.iter().any(|m| p["name"] == m["name"]))
                }))
        {
            return Err(LOBBY.into());
        }
        self.session["players"] = lobby["players"].clone();
        self.observe(&state);
        Ok(names(&lobby))
    }

    pub fn group_connect(
        &mut self,
        url: &str,
        lobby: &Value,
        auto: bool,
        lcu: &mut Lcu,
    ) -> Result<(), String> {
        let group = group_key(lobby).ok_or(LOBBY)?;
        if self.blocked.as_ref() == Some(&group) || !self.session.is_null() {
            return Ok(());
        }
        let own = lobby["players"]
            .as_array()
            .and_then(|ps| ps.iter().find(|p| p["id"] == lobby["localPlayerId"]))
            .ok_or(LOBBY)?;
        let mut payload = json!({"group":group,"roomId":group[..10].to_uppercase(),"url":url,
            "name":own["name"],"autoApply":auto,"action":"create"});
        if self
            .connect(&payload, lobby, &Value::Null, &Value::Null)
            .is_err()
        {
            if !self.session.is_null() || self.blocked.as_ref() == Some(&group) {
                return Err(STALE.into());
            }
            payload["action"] = json!("join");
            return self.connect(&payload, &read(lcu), &Value::Null, &Value::Null);
        }
        let verified = self.verify_group(lcu, false);
        match verified {
            Ok(players) => self
                .command(json!({"type":"sync-lobby","names":players}))
                .map(|_| ()),
            Err(error) => {
                self.depart();
                Err(error)
            }
        }
    }

    fn disconnect(&mut self, persist: bool) {
        self.attempt += 1;
        if persist {
            self.trust.pause(&self.session, true);
        }
        self.client.disconnect();
        self.session = Value::Null;
        self.consent.reset(&Value::Null);
        self.update();
    }
    pub fn depart(&mut self) {
        if self.client.state()["connection"] == "connected" {
            let _ = self.command(json!({"type":"leave"}));
        }
        self.disconnect(false);
    }

    #[cfg(all(test, feature = "gpui"))]
    pub(crate) fn simulate_loss(&mut self) {
        self.client.lost();
        self.update();
    }

    pub fn command(&mut self, cmd: Value) -> Result<Value, String> {
        if cmd["type"] == "report-apply"
            && matches!(text(&cmd["status"]), "applied" | "manual" | "failed")
            && cmd["resultId"] == self.client.state()["room"]["result"]["id"]
        {
            self.skip_current_result();
        }
        let ack = self.client.command(&cmd);
        self.update();
        ack.map_err(|_| self.client_error())
    }
    fn draw(&mut self, payload: &Value, lcu: &mut Lcu) -> Result<(), String> {
        let epoch = self.consent.id().ok_or(STALE)?;
        if self.session["action"] != "create" || payload["consentContext"] != epoch {
            return Err(STALE.into());
        }
        if self.group().is_some() {
            self.verify_group(lcu, true)?;
            if self.consent.id() != Some(epoch) {
                return Err(STALE.into());
            }
        }
        let previous = version(&self.client.state()["room"]);
        self.skip_current_result();
        let ack = self.command(json!({"type":"draw","revision":payload["revision"]}))?;
        if let Some(result) =
            self.consent
                .confirm(&self.session, &self.client.state(), &ack, epoch, previous)
        {
            self.draws.push(result);
        }
        Ok(())
    }

    fn renderer_command(&mut self, payload: &Value, lcu: &mut Lcu) -> Result<(), String> {
        let action = text(&payload["type"]);
        let id = text(&payload["memberId"]);
        let verified = if self.group().is_some()
            && matches!(
                action,
                "transfer" | "approve" | "draw-settings" | "trust" | "sync-lobby"
            ) {
            Some(self.verify_group(lcu, action != "sync-lobby")?)
        } else {
            None
        };
        let cmd = match action {
            "draw" => return self.draw(payload, lcu),
            "transfer" => json!({"type":action,"memberId":id,"revision":payload["revision"]}),
            "approve" => {
                if cfg!(feature = "gpui") && self.group().is_some() {
                    let before = self.client.state();
                    if self.session["action"] != "create"
                        || !before["room"]["pendingMembers"]
                            .as_array()
                            .is_some_and(|pending| {
                                pending.iter().any(|m| {
                                    m["id"] == id
                                        && m["connected"] == true
                                        && m["deviceId"].is_string()
                                })
                            })
                    {
                        return Err(STALE.into());
                    }
                }
                self.command(json!({"type":action,"memberId":id}))?;
                if (payload["remember"] == true
                    || (cfg!(feature = "gpui") && self.group().is_some()))
                    && !self.session.is_null()
                {
                    self.trust.remember_approved(
                        &self.session,
                        id,
                        &read(lcu),
                        &self.client.state(),
                    );
                    self.observe(&self.client.state());
                }
                return Ok(());
            }
            "remove" => {
                let state = self.client.state();
                let room = &state["room"];
                let target = ["members", "pendingMembers"]
                    .into_iter()
                    .flat_map(|k| room[k].as_array().into_iter().flatten())
                    .find(|m| m["id"] == id);
                if self.session["action"] == "create" {
                    if let Some(device) = target.and_then(|m| m["deviceId"].as_str()) {
                        if let Some(list) = self.session["blocked"].as_array_mut() {
                            if !list.iter().any(|item| item == device) {
                                list.push(json!(device));
                            }
                        }
                    }
                }
                json!({"type":action,"memberId":id})
            }
            "report-apply" => {
                json!({"type":action,"status":payload["status"],"resultId":payload["resultId"]})
            }
            "trust" => {
                self.trust
                    .remember(&self.session, id, &read(lcu), &self.client.state())?;
                self.update();
                return Ok(());
            }
            "cancel-discovery" => return Ok(()),
            "forget" => {
                let peer = payload["id"]
                    .as_str()
                    .filter(|id| !id.is_empty())
                    .ok_or("找不到這部受信任的裝置。")?;
                let leave = self.group().is_some() || self.session["automatic"]["id"] == peer;
                if leave {
                    self.session["autoApply"] = json!(false);
                    self.skip_current_result();
                    self.trust.pause(&self.session, false);
                }
                let result = self.trust.forget(peer);
                if leave {
                    self.depart();
                }
                return result;
            }
            "auto-apply" => {
                if self.session.is_null()
                    || payload["localSession"] != self.attempt
                    || !payload["enabled"].is_boolean()
                {
                    return Err(STALE.into());
                }
                if self.session["autoApply"] != payload["enabled"] {
                    self.skip_current_result();
                    self.session["autoApply"] = payload["enabled"].clone();
                }
                return Ok(());
            }
            "sync-lobby" => {
                json!({"type":action,"names":verified.as_ref().unwrap_or(&payload["names"])})
            }
            "draw-settings" => json!({"type":action,"revision":payload["revision"],
                "drawMode":payload["drawMode"],"preferences":payload["preferences"]}),
            #[cfg(feature = "gpui")]
            "withdraw" => {
                let group = self.group().ok_or(STALE)?;
                if self.client.state()["room"]["pendingApproval"] != true
                    || payload["localSession"] != self.attempt
                {
                    return Err(STALE.into());
                }
                self.pause_group(group);
                return self.command(json!({"type":"leave"})).map(|_| ());
            }
            "leave" | "close" => {
                self.trust.pause(&self.session, true);
                self.skip_current_result();
                let result = self.command(json!({"type":action}));
                self.skip_current_result();
                return result.map(|_| ());
            }
            _ => return Err(INVALID.into()),
        };
        self.command(cmd).map(|_| ())
    }

    pub fn handle(&mut self, channel: &str, args: &[Value], lcu: &mut Lcu) -> Value {
        let payload = args.first().unwrap_or(&Value::Null);
        let result = match channel {
            "sync-room:get-state" => Ok(()),
            "sync-room:connect" if payload.get("group").is_none() && self.session.is_null() => {
                self.connect(payload, &read(lcu), &Value::Null, &Value::Null)
            }
            "sync-room:discover" => {
                return match self.discover(payload, lcu) {
                    Ok(found) => json!({"ok":true,"match":found}),
                    Err(_) => json!({"ok":false,"message":"無法查詢目前隊伍，請使用邀請加入。"}),
                }
            }
            "sync-room:disconnect" => {
                self.disconnect(true);
                Ok(())
            }
            "sync-room:command" => self.renderer_command(payload, lcu),
            _ => Err(INVALID.into()),
        };
        match result {
            Ok(()) => json!({"ok":true,"state":self.state()}),
            Err(message) => {
                json!({"ok":false,"message":if message.contains("://"){NETWORK}else{&message}})
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mock_rejects_nonlocal_services() {
        assert!(local_endpoint("ws://127.0.0.1:8787/rooms"));
        assert!(local_endpoint("ws://[::1]/"));
        assert!(!local_endpoint("wss://localhost.example.com/"));
        assert!(!local_endpoint("ws://127.0.0.1@example.com/"));
    }

    #[test]
    fn rejects_transport_messages_and_stale_session() {
        let mut lcu = Lcu::new(true);
        let directory = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let mut room = Room::new(directory.clone(), true);
        for command in [
            "join",
            "resume",
            "ready",
            "connection",
            "add-manual",
            "device-challenge",
            "__proto__",
            "auto-apply",
            "draw",
        ] {
            let payload =
                json!({"type":command,"enabled":true,"memberId":"victim","localSession":0});
            assert_eq!(
                room.handle("sync-room:command", &[payload], &mut lcu)["ok"],
                false
            );
        }
        let injected = json!({"action":"create","group":"untrusted","url":"ws://localhost/"});
        assert_eq!(
            room.handle("sync-room:connect", &[injected], &mut lcu)["ok"],
            false
        );
        let _ = std::fs::remove_dir(directory);
    }
}
#[cfg(test)]
mod loopback;
