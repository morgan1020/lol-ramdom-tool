//! Synchronous LCU bridge. The owner serializes reads and writes off the UI thread.
//! Only the event socket runs separately. Events invalidate data, never authorize a write.
use serde_json::{json, Value};
use std::time::{Duration, Instant};
mod roles;
#[cfg(test)]
mod tests;
mod transport;

use transport::{Endpoint, Live, Transport, Watch};

const INVALID: &str = "客戶端隊伍格式異常，暫時無法匯入";
const CHANGED: &str = "隊伍或偏好在讀取期間變動，請重新讀取";
const BAD_ID: &str = "無法辨識隊伍玩家，請重新讀取";
const BAD_NAME: &str = "無法取得完整 Riot ID，請稍候重新讀取";
const DISCONNECTED: &str = "無法連線至 LoL 客戶端，請確認客戶端仍在執行";
const UNCERTAIN: &str = "套用結果無法確認，請查看客戶端，不會自動重送";
const MOCK_OFFLINE: &str = "此測試環境未連線至 LoL 客戶端";
type Result<T> = std::result::Result<T, &'static str>;

fn failure(message: &str) -> Value {
    json!({ "ok":false, "message":message })
}

fn timestamp() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn number_id(value: &Value) -> Result<String> {
    let id = match value {
        Value::Number(n) if n.is_u64() => n.to_string(),
        Value::String(s) => s.clone(),
        _ => return Err(BAD_ID),
    };
    if id.bytes().all(|c| c.is_ascii_digit()) && id.parse::<u64>().is_ok_and(|n| n > 0) {
        Ok(id)
    } else {
        Err(BAD_ID)
    }
}

fn member_id(m: &Value) -> Option<String> {
    m["puuid"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| number_id(&m["summonerId"]).ok())
}

fn riot_id(summoner: &Value) -> Result<String> {
    let part = |key: &str| {
        summoner[key]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.contains('#') && !s.chars().any(char::is_control))
            .ok_or(BAD_NAME)
    };
    let name = format!("{}#{}", part("gameName")?, part("tagLine")?);
    if name.encode_utf16().count() > 200 {
        return Err(BAD_NAME);
    }
    Ok(name)
}

fn humans(lobby: &Value) -> Result<Vec<&Value>> {
    let members = lobby["members"].as_array().ok_or(INVALID)?;
    if members.iter().any(|m| !m.is_object()) {
        return Err(INVALID);
    }
    let humans: Vec<_> = members
        .iter()
        .filter(|m| m["isBot"] != true && m["isSpectator"] != true)
        .collect();
    match humans.len() {
        0 => Err("目前大廳沒有可匯入的玩家"),
        1..=5 => Ok(humans),
        _ => Err("目前大廳超過 5 位玩家，請先調整隊伍，或使用手動名單"),
    }
}

fn fingerprint(lobby: &Value) -> Result<Value> {
    let mut rows = vec![];
    for m in humans(lobby)? {
        rows.push(json!([
            number_id(&m["summonerId"])?,
            m["puuid"],
            m["firstPositionPreference"],
            m["secondPositionPreference"],
            m["isLeader"] == true
        ]));
    }
    rows.sort_by(|a, b| a[0].as_str().cmp(&b[0].as_str()));
    let config = &lobby["gameConfig"];
    Ok(json!([
        lobby["partyId"],
        lobby["localMember"]["puuid"],
        lobby["localMember"]["summonerId"],
        config["queueId"],
        config["mapId"],
        config["isCustom"] == true,
        rows
    ]))
}

// User-initiated reads, room checks and preference writes never pass a cached key.
fn snapshot(
    client: &mut impl Transport,
    known: Option<&Value>,
    phase: &mut String,
) -> Result<Option<(Value, Value)>> {
    *phase = client.get(Endpoint::Phase)?.as_str().ok_or(INVALID)?.into();
    if phase != "Lobby" {
        return Err("請先回到組隊大廳，選角、排隊或遊戲中暫不匯入");
    }
    let lobby = client.get(Endpoint::Lobby)?;
    let key = fingerprint(&lobby)?;
    if known == Some(&key) {
        return Ok(None);
    }
    let mut players: Vec<Value> = Vec::new();
    for m in humans(&lobby)? {
        let sid = number_id(&m["summonerId"])?;
        let summoner = client.get(Endpoint::Summoner(&sid))?;
        let id = member_id(m).ok_or(BAD_ID)?;
        if let (Some(a), Some(b)) = (m["puuid"].as_str(), summoner["puuid"].as_str()) {
            if !a.is_empty() && !b.is_empty() && a != b {
                return Err(CHANGED);
            }
        }
        if !summoner["summonerId"].is_null() && number_id(&summoner["summonerId"])? != sid {
            return Err(CHANGED);
        }
        let name = riot_id(&summoner)?;
        if players.iter().any(|p| p["id"] == id || p["name"] == name) {
            return Err("客戶端回傳重複玩家，請重新讀取");
        }
        let preference = |key: &str| {
            m[key]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("UNSELECTED")
        };
        players.push(json!({"id":id,"name":name,"isLeader":m["isLeader"] == true,
            "firstPosition":preference("firstPositionPreference"),"secondPosition":preference("secondPositionPreference")}));
    }
    if fingerprint(&client.get(Endpoint::Lobby)?)? != key {
        return Err(CHANGED);
    }
    *phase = client.get(Endpoint::Phase)?.as_str().ok_or(INVALID)?.into();
    if phase != "Lobby" {
        return Err(CHANGED);
    }
    let config = &lobby["gameConfig"];
    let mut data = json!({"players":players, "localPlayerId":member_id(&lobby["localMember"]),
        "queueId":config["queueId"], "mapId":config["mapId"], "isCustom":config["isCustom"] == true, "fetchedAt":timestamp()});
    if let Some(party) = lobby["partyId"].as_str().filter(|s| !s.is_empty()) {
        data["partyId"] = json!(party);
    }
    Ok(Some((key, data)))
}

fn state_key(reply: &Value, phase: &str) -> Value {
    let mut stable = reply.clone();
    if let Some(lobby) = stable["lobby"].as_object_mut() {
        lobby.remove("fetchedAt");
        if let Some(players) = lobby.get_mut("players").and_then(Value::as_array_mut) {
            players.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
        }
    }
    json!([stable, phase])
}

pub struct Lcu {
    // Some always selects the isolated source, even for an empty/error fixture.
    mock: Option<Value>,
    live: Option<Live>,
    watch: Watch,
    last_key: Option<Value>,
    previous: Option<Value>,
    next: Instant,
    full_at: Instant,
    failures: u32,
}

impl Lcu {
    pub fn new(mock: bool) -> Self {
        let now = Instant::now();
        Self {
            mock: (mock || cfg!(any(test, feature = "smoke"))).then(|| failure(MOCK_OFFLINE)),
            live: None,
            watch: Watch::new(),
            last_key: None,
            previous: None,
            next: now,
            full_at: now,
            failures: 0,
        }
    }

    #[cfg(any(test, feature = "smoke"))]
    pub fn fixture(&mut self, lobby: Value) {
        if self.mock.is_none() {
            return;
        }
        self.mock = Some(if lobby["ok"].is_boolean() {
            lobby
        } else if lobby["players"].is_array() {
            json!({"ok":true,"lobby":lobby})
        } else {
            failure(MOCK_OFFLINE)
        });
        self.next = Instant::now();
    }

    pub fn reset(&mut self) {
        let mock = self.mock.take();
        *self = Self::new(mock.is_some());
        if mock.is_some() {
            self.mock = mock;
        }
    }

    fn refresh(&mut self, full: bool, phase: &mut String) -> Result<Option<Value>> {
        if let Some(reply) = &self.mock {
            *phase = reply["phase"]
                .as_str()
                .unwrap_or(if reply["ok"] == true { "Lobby" } else { "" })
                .to_owned();
            return Ok(Some(reply.clone()));
        }
        if self.live.is_none() {
            self.live = Some(Live::discover()?);
        }
        let client = self.live.as_mut().ok_or(DISCONNECTED)?;
        let known = if full || Instant::now() >= self.full_at {
            None
        } else {
            self.last_key.as_ref()
        };
        let result = snapshot(client, known, phase);
        if let Err(message) = result {
            self.last_key = None;
            if message == DISCONNECTED {
                self.live = None;
                self.watch = Watch::new();
            }
            return Err(message);
        }
        Ok(result?.map(|(key, lobby)| {
            self.last_key = Some(key);
            self.full_at = Instant::now() + Duration::from_secs(30);
            json!({"ok":true, "lobby":lobby})
        }))
    }

    pub fn read(&mut self) -> Value {
        let reused = self.live.is_some();
        let mut phase = String::new();
        let mut result = self.refresh(true, &mut phase);
        if reused && matches!(result, Err(DISCONNECTED)) {
            result = self.refresh(true, &mut phase);
        }
        // Cache credentials only while polling. A standalone read has no watcher to own them.
        if !reused {
            self.live = None;
        }
        // A foreground read can race a pending follow; never let it suppress a changed roster.
        self.last_key = None;
        if result.is_err() {
            self.previous = None;
        }
        to_reply(result)
    }

    pub fn poll(&mut self) -> Option<(Value, String)> {
        let dirty = self.watch.changed();
        if !dirty && Instant::now() < self.next {
            return None;
        }
        let mut phase = String::new();
        let result = self.refresh(dirty || self.watch.ready(), &mut phase);
        if let Some(client) = &self.live {
            self.watch.start(client);
        }
        if self.watch.changed() {
            self.last_key = None;
            self.next = Instant::now() + Duration::from_millis(40);
            return None;
        }
        let failed = result.is_err() || matches!(&result,Ok(Some(reply)) if reply["ok"]!=true);
        self.failures = if failed {
            (self.failures + 1).min(4)
        } else {
            0
        };
        let delay = if self.watch.ready() {
            30100
        } else if failed {
            (2000 << self.failures).min(30000)
        } else {
            3000
        };
        self.next = Instant::now() + Duration::from_millis(delay);
        if let Ok(None) = result {
            return None;
        }
        let reply = to_reply(result);
        let key = state_key(&reply, &phase);
        if self.previous.as_ref() == Some(&key) {
            return None;
        }
        self.previous = Some(key);
        Some((reply, phase))
    }

    pub fn apply(
        &mut self,
        results: &Value,
        expected_name: &str,
        expected_player_id: &str,
    ) -> Value {
        self.apply_guarded(results, expected_name, expected_player_id, |_| true)
    }

    pub fn apply_guarded(
        &mut self,
        results: &Value,
        expected_name: &str,
        expected_player_id: &str,
        guard: impl FnOnce(&Value) -> bool,
    ) -> Value {
        let rows = match roles::validate(results, expected_name, expected_player_id) {
            Ok(rows) => rows,
            Err(e) => return failure(e),
        };
        let result = match &mut self.mock {
            Some(reply) => {
                roles::apply_fixture(reply, rows, expected_name, expected_player_id, guard)
            }
            None => Live::discover().and_then(|mut client| {
                roles::apply(&mut client, rows, expected_name, expected_player_id, guard)
            }),
        };
        self.last_key = None;
        self.next = Instant::now();
        match result {
            Ok(applied) => json!({"ok":true,"applied":applied}),
            Err(e) => failure(e),
        }
    }
}

fn to_reply(result: Result<Option<Value>>) -> Value {
    match result {
        Ok(Some(reply)) => reply,
        Ok(None) => failure(INVALID),
        Err(message) => failure(message),
    }
}
