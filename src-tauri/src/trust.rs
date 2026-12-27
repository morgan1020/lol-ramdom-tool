//! Device identity, explicit pairing and lobby-scoped automatic approvals.
//! The room worker serializes all mutations and supplies fresh LCU snapshots.
mod store;
#[cfg(test)]
mod tests;

use crate::transport::{discover, is_name as valid_name, team_key, validate_url};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashSet, VecDeque},
    path::PathBuf,
};
use store::Store;

fn digest(data: &str) -> String {
    format!("{:x}", Sha256::digest(data.as_bytes()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|v| format!("{v:02x}")).collect()
}

fn valid_hash(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

pub fn group_key(lobby: &Value) -> Option<String> {
    let party = lobby["partyId"].as_str()?;
    if !(16..=128).contains(&party.len())
        || !party
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        || party.bytes().all(|b| matches!(b, b'0' | b'-'))
    {
        return None;
    }
    Some(digest(
        &json!([
            "group-v2",
            party,
            lobby["queueId"],
            lobby["mapId"],
            lobby["isCustom"]
        ])
        .to_string(),
    ))
}

fn host_tag(room_id: &str, device_id: &str) -> String {
    digest(&json!(["lol-draw/host-v2", room_id, device_id]).to_string())
}

#[derive(Clone)]
pub struct Device {
    pub key: String,
    secret: SigningKey,
}

impl Device {
    fn new(secret: SigningKey) -> Self {
        Self {
            key: hex(secret.verifying_key().as_bytes()),
            secret,
        }
    }

    pub fn sign(&self, challenge: &str, request: &Value) -> Result<Value, String> {
        if !valid_hash(challenge) {
            return Err("裝置驗證資料不完整".into());
        }
        // See deviceMessage in roomIdentity.js. Missing array elements are null in JS;
        // only group is omitted entirely for a manual room.
        let token = request
            .get("handshakeToken")
            .filter(|v| !v.is_null())
            .unwrap_or(&request["token"]);
        let mut fields = vec![
            json!("lol-draw/device-v2"),
            json!(challenge),
            request["type"].clone(),
            request["roomId"].clone(),
            request["name"].clone(),
            request["teamKey"].clone(),
            request["expectedHost"].clone(),
            token.clone(),
        ];
        if request["group"].as_str().is_some_and(|s| !s.is_empty()) {
            fields.push(request["group"].clone());
        }
        let message = Value::Array(fields).to_string();
        let signature = self.secret.sign(message.as_bytes());
        Ok(json!({"key":self.key, "signature":hex(&signature.to_bytes())}))
    }
}

fn array(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn names(players: &Value) -> Value {
    Value::Array(array(players).iter().map(|p| p["name"].clone()).collect())
}

fn same_names(players: &Value, expected: &Value) -> bool {
    let expected = array(expected);
    array(players).len() == expected.len()
        && array(players).iter().all(|p| expected.contains(&p["name"]))
}

fn matches_key(provided: &Value, computed: Option<String>) -> bool {
    provided.is_null() || computed.is_some_and(|key| provided.as_str() == Some(key.as_str()))
}

fn local_player(lobby: &Value) -> Result<&Value, String> {
    const ERROR: &str = "無法確認目前隊伍或登入帳號，請重新讀取大廳。";
    let players = array(&lobby["players"]);
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    if players.len() > 5
        || players.iter().any(|p| {
            !p["id"]
                .as_str()
                .is_some_and(|id| !id.is_empty() && ids.insert(id))
                || !p["name"]
                    .as_str()
                    .is_some_and(|s| valid_name(s) && names.insert(s.to_lowercase()))
        })
    {
        return Err(ERROR.into());
    }
    players
        .iter()
        .find(|p| p["id"] == lobby["localPlayerId"])
        .ok_or_else(|| ERROR.into())
}

fn current(session: &Value, lobby: &Value, room: &Value) -> bool {
    let Ok(player) = local_player(lobby) else {
        return false;
    };
    session["leaving"] != true
        && session["identity"]["localId"] == player["id"]
        && session["name"] == player["name"]
        && matches_key(&session["group"], group_key(lobby))
        && (room["members"].is_null() || same_names(&lobby["players"], &names(&room["members"])))
}

fn approved(member: &Value) -> bool {
    member["approved"] == true
        && member["connected"] == true
        && member["deviceId"].as_str().is_some_and(valid_hash)
}

pub struct Trust {
    store: Store,
    paused: VecDeque<String>,
    error: String,
}

fn group_pair(session: &Value) -> bool {
    cfg!(feature = "gpui") && session["group"].is_string()
}

impl Trust {
    pub fn new(dir: PathBuf, mock: bool) -> Self {
        Self {
            store: Store::new(dir, mock),
            paused: VecDeque::new(),
            error: String::new(),
        }
    }

    pub fn visible_state(&self, session: &Value, state: &Value) -> Value {
        let mut view = state.clone();
        let room = &state["room"];
        let peers = self.store.peers(&session["identity"]);
        let host = session["action"] == "create";
        let members = array(&room["members"]);
        let trusted = members
            .iter()
            .filter(|member| {
                peers.iter().any(|peer| {
                    peer.same_device(member)
                        && if group_pair(session) && peer.group_pair {
                            true
                        } else if host {
                            peer.can_approve
                        } else {
                            member["id"] == room["hostId"] && peer.can_auto_join
                        }
                })
            })
            .map(|member| &member["id"])
            .collect::<Vec<_>>();
        let pairable = members
            .iter()
            .chain(array(&room["pendingMembers"]))
            .filter(|m| {
                self.store.available()
                    && session["deviceId"].is_string()
                    && m["deviceId"].is_string()
                    && m["id"] != session["memberId"]
                    && (host || m["id"] == room["hostId"])
            })
            .map(|member| &member["id"])
            .collect::<Vec<_>>();
        view["trustAvailable"] = json!(self.store.available());
        view["trustedPeers"] = json!(self.store.list());
        view["trustedMemberIds"] = json!(trusted);
        view["pairableMemberIds"] = json!(pairable);
        view["trustError"] = if self.store.error.is_empty() {
            json!(self.error)
        } else {
            json!(self.store.error)
        };
        // Only ephemeral member IDs and truncated v2 fingerprints belong in the WebView.
        if let Some(room) = view.get_mut("room") {
            let show_fingerprint = room["protocol"] == 2;
            for field in ["members", "pendingMembers"] {
                if let Some(entries) = room.get_mut(field).and_then(Value::as_array_mut) {
                    for member in entries.iter_mut().filter_map(Value::as_object_mut) {
                        member.remove("joinedTeam");
                        if let Some(Value::String(id)) = member.remove("deviceId") {
                            if show_fingerprint {
                                member.insert("fingerprint".into(), json!(&digest(&id)[..12]));
                            }
                        }
                    }
                }
            }
        }
        view
    }

    pub fn prepare(
        &mut self,
        payload: &Value,
        automatic: &Value,
        lobby: &Value,
    ) -> Result<(Value, Option<Device>), String> {
        self.error.clear();
        let service = validate_url(payload["url"].as_str().unwrap_or_default())?;
        let own = local_player(lobby)?;
        if !matches_key(&payload["group"], group_key(lobby)) {
            return Err("同步大廳已變更".into());
        }
        if own["name"] != payload["name"] {
            return Err("登入帳號已變更，請重新確認。".into());
        }
        if !matches_key(&payload["teamKey"], team_key(&names(&lobby["players"]))) {
            return Err("隊伍已變更，請重新找房。".into());
        }
        let identity = json!({"serviceUrl":service, "localId":own["id"], "localName":own["name"]});
        if !self.store.available() {
            if !automatic.is_null() {
                return Err("無法使用裝置信任".into());
            }
            return Ok((identity, None));
        }
        if !automatic.is_null() && !self.automatic_allowed(&identity, automatic, lobby) {
            return Err("隊伍或信任設定已變更，已暫停自動加入。".into());
        }
        match self.store.device(&identity) {
            Ok(device) => Ok((identity, Some(device))),
            Err(e) if !automatic.is_null() => Err(e),
            Err(_) => {
                self.error = "系統加密無法使用，這次只會手動加入。".into();
                Ok((identity, None))
            }
        }
    }

    fn automatic_allowed(&self, identity: &Value, automatic: &Value, lobby: &Value) -> bool {
        self.store.peers(identity).iter().any(|p| {
            p.can_auto_join
                && automatic["id"] == p.id
                && p.same_device(automatic)
                && array(&lobby["players"])
                    .iter()
                    .any(|player| p.same_player(player))
        })
    }

    pub fn find(&self, payload: &Value, lobby: &Value) -> Result<Value, String> {
        let paused = json!({"status":"paused"});
        let untrusted = json!({"status":"untrusted"});
        if !self.store.available() {
            return Ok(paused);
        }
        let service = validate_url(payload["url"].as_str().unwrap_or_default())?;
        let list = self.store.list();
        if !list
            .iter()
            .any(|p| p["canAutoJoin"] == true && p["serviceUrl"] == service)
        {
            return Ok(untrusted);
        }
        let own = local_player(lobby)?;
        let players = &lobby["players"];
        if !same_names(players, &payload["names"]) {
            return Ok(paused);
        }
        let services: HashSet<_> = list
            .iter()
            .filter(|p| {
                p["canAutoJoin"] == true
                    && p["localName"] == own["name"]
                    && array(&payload["names"]).contains(&p["name"])
            })
            .filter_map(|p| p["serviceUrl"].as_str())
            .collect();
        if services.len() > 1 {
            return Ok(json!({"status":"ambiguous"}));
        }
        let identity = json!({"serviceUrl":service, "localId":own["id"], "localName":own["name"]});
        let peers = self
            .store
            .peers(&identity)
            .iter()
            .filter(|p| {
                p.can_auto_join && array(players).iter().any(|player| p.same_player(player))
            })
            .collect::<Vec<_>>();
        if peers.is_empty() {
            return Ok(untrusted);
        }
        let mut result = discover(&service, &names(players))?;
        if result["status"] != "found" {
            return Ok(json!({"status":result["status"]}));
        }
        let room_id = result["roomId"].as_str().ok_or("無法確認房間")?;
        let key = digest(&json!([service, room_id]).to_string());
        if self.paused.contains(&key) || self.store.skipped(&identity, &key) {
            return Ok(paused);
        }
        let Some(peer) = peers
            .iter()
            .find(|p| result["hostTag"] == host_tag(room_id, &p.device_id))
        else {
            return Ok(untrusted);
        };
        result["peer"] = json!(peer);
        result["name"] = own["name"].clone();
        Ok(result)
    }

    pub fn remember(
        &mut self,
        session: &Value,
        member_id: &str,
        lobby: &Value,
        state: &Value,
    ) -> Result<(), String> {
        const ERROR: &str = "無法確認雙方裝置與隊伍，未記住這位隊友。";
        if !self.store.available() || !session["identity"].is_object() {
            return Err("這次連線無法使用裝置信任。".into());
        }
        let room = &state["room"];
        let members = array(&room["members"]);
        let own = members
            .iter()
            .find(|m| m["id"] == session["memberId"])
            .ok_or(ERROR)?;
        let member = members.iter().find(|m| m["id"] == member_id).ok_or(ERROR)?;
        let host = session["action"] == "create";
        if !current(session, lobby, room)
            || state["connection"] != "connected"
            || room["lobbySynced"] != true
            || !approved(own)
            || own["deviceId"] != session["deviceId"]
            || own["name"] != session["name"]
            || !approved(member)
            || own["id"] == member["id"]
            || (if host { &own["id"] } else { &member["id"] }) != &room["hostId"]
        {
            return Err(ERROR.into());
        }
        let player_id = array(&lobby["players"])
            .iter()
            .find(|p| p["name"] == member["name"])
            .and_then(|p| p["id"].as_str())
            .ok_or(ERROR)?;
        self.store.remember(
            &session["identity"],
            member,
            player_id,
            host,
            group_pair(session),
        )?;
        self.error.clear();
        Ok(())
    }

    pub fn remember_approved(
        &mut self,
        session: &Value,
        member_id: &str,
        lobby: &Value,
        state: &Value,
    ) {
        if self.remember(session, member_id, lobby, state).is_err() {
            self.error =
                "已加入房間，但無法記住對方的裝置。請確認雙方皆使用新版 App 且在同一大廳。".into();
        }
    }

    fn candidate(&self, session: &Value, target: &Value) -> bool {
        target["connected"] == true
            && (session["group"].is_string() || target["joinedTeam"].is_string())
            && !array(&session["checked"]).contains(&target["id"])
            && !array(&session["blocked"]).contains(&target["deviceId"])
            && self.store.peers(&session["identity"]).iter().any(|p| {
                (p.can_approve || (group_pair(session) && p.group_pair)) && p.same_device(target)
            })
    }

    pub fn needs_lobby(&self, session: &Value, state: &Value) -> bool {
        let room = &state["room"];
        if !self.store.available()
            || !session["identity"].is_object()
            || session["leaving"] == true
            || state["connection"] != "connected"
            || room["lobbySynced"] != true
        {
            return false;
        }
        if session["action"] == "join" {
            return session["rememberHost"] == true
                && array(&room["members"])
                    .iter()
                    .any(|m| m["id"] == session["memberId"] && m["approved"] == true);
        }
        session["memberId"] == room["hostId"]
            && array(&room["pendingMembers"])
                .iter()
                .any(|target| self.candidate(session, target))
    }

    pub fn observe(&mut self, session: &mut Value, state: &Value, lobby: &Value) -> Option<Value> {
        if !self.needs_lobby(session, state) {
            return None;
        }
        let room = &state["room"];
        if session["action"] == "join" {
            session["rememberHost"] = json!(false);
            if group_pair(session) {
                // Bind the first approval to this join only. A later captain
                // transfer must never create a new peer automatically.
                let host = array(&room["members"])
                    .iter()
                    .find(|m| m["id"] == room["hostId"])?;
                let player = array(&lobby["players"])
                    .iter()
                    .find(|p| p["name"] == host["name"])?;
                if room["protocol"] != 2
                    || session["firstCaptain"] != room["hostId"]
                    || !current(session, lobby, room)
                    || state["memberId"] != session["memberId"]
                    || self
                        .store
                        .needs_confirmation(&session["identity"], player, host)
                {
                    self.error = "配對已解除或裝置變更，請在隊長卡片重新確認。".into();
                    return None;
                }
                if self
                    .store
                    .peers(&session["identity"])
                    .iter()
                    .any(|p| p.group_pair && p.same_device(host) && p.same_player(player))
                {
                    return None;
                }
            }
            self.remember_approved(session, room["hostId"].as_str()?, lobby, state);
            return None;
        }
        for target in array(&room["pendingMembers"]) {
            if !self.candidate(session, target) {
                continue;
            }
            // Only attempt automatic approval once per application. On failure the
            // host can still use the manual controls after checking the fingerprint.
            session["checked"]
                .as_array_mut()?
                .push(target["id"].clone());
            if !current(session, lobby, room) {
                continue;
            }
            if session["group"].is_null()
                && team_key(&names(&lobby["players"])).as_deref() != target["joinedTeam"].as_str()
            {
                continue;
            }
            if self.store.peers(&session["identity"]).iter().any(|p| {
                (p.can_approve || (group_pair(session) && p.group_pair))
                    && p.same_device(target)
                    && array(&lobby["players"])
                        .iter()
                        .any(|player| p.same_player(player))
            }) {
                return Some(
                    json!({"type":"approve", "memberId":target["id"], "revision":room["revision"]}),
                );
            }
        }
        None
    }

    pub fn can_resume(&self, session: &Value, state: &Value, lobby: &Value) -> bool {
        session["identity"].is_object()
            && current(session, lobby, &state["room"])
            && (session["automatic"].is_null()
                || self.automatic_allowed(&session["identity"], &session["automatic"], lobby))
    }

    pub fn trusted_host(&self, session: &Value, host: &Value) -> bool {
        self.store.peers(&session["identity"]).iter().any(|peer| {
            (peer.can_auto_join || (group_pair(session) && peer.group_pair))
                && peer.same_device(host)
                && array(&session["players"])
                    .iter()
                    .any(|player| peer.same_player(player))
        })
    }

    pub fn pause(&mut self, session: &Value, persist: bool) {
        if !session["group"].is_null() || session["action"] != "join" {
            return;
        }
        let key = digest(&json!([session["serviceUrl"], session["roomId"]]).to_string());
        if !self.paused.contains(&key) {
            self.paused.push_front(key.clone());
            self.paused.truncate(128);
        }
        if persist {
            self.store.skip(&session["identity"], key);
        }
    }

    pub fn forget(&mut self, id: &str) -> Result<(), String> {
        self.store.forget(id)
    }
}
