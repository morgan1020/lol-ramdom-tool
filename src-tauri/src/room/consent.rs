//! Consent lives in the actor, not in WebView state. A new context (including
//! a reconnect to the same room) never authorizes the already displayed draw.
use serde_json::{json, Value};

pub(super) fn version(room: &Value) -> u64 {
    room["resultVersion"].as_u64().unwrap_or_default()
}

pub(super) fn member<'a>(room: &'a Value, id: &Value) -> Option<&'a Value> {
    room["members"].as_array()?.iter().find(|m| m["id"] == *id)
}

fn context(session: &Value, state: &Value, host_verified: bool) -> Option<Value> {
    let room = &state["room"];
    let me = member(room, &state["memberId"])?;
    let host = member(room, &room["hostId"])?;
    let automatic = &session["automatic"];
    if !host_verified
        || state["connection"] != "connected"
        || session["memberId"] != state["memberId"]
        || session["roomId"] != room["roomId"]
        || session["serviceUrl"] != state["serviceUrl"]
        || room["lobbySynced"] != true
        || room["closed"] == true
        || me["approved"] != true
        || me["connected"] != true
        || me["name"] != session["name"]
        || (me["id"] == room["hostId"]) != (session["action"] == "create")
        || (!session["deviceId"].is_null() && me["deviceId"] != session["deviceId"])
        || (!automatic.is_null()
            && (automatic["name"] != host["name"] || automatic["deviceId"] != host["deviceId"]))
    {
        return None;
    }
    let mut members: Vec<_> = room["members"]
        .as_array()?
        .iter()
        .map(|m| {
            json!([
                m["id"],
                m["name"],
                m["manual"] == true,
                m["approved"],
                m["connected"]
            ])
        })
        .collect();
    members.sort_by(|a, b| a[0].as_str().cmp(&b[0].as_str()));
    Some(json!([
        room["hostId"],
        members,
        room["drawMode"],
        room["preferences"]
    ]))
}

#[derive(Default)]
pub(super) struct Consent {
    key: Option<Value>,
    epoch: u64,
    after: u64,
    confirmed: Option<Value>,
}

impl Consent {
    pub fn id(&self) -> Option<u64> {
        self.key.as_ref().map(|_| self.epoch)
    }

    pub fn reset(&mut self, room: &Value) {
        self.key = None;
        self.after = version(room);
        self.confirmed = None;
    }

    pub fn consume(&mut self, room: &Value) {
        self.after = self.after.max(version(room));
        self.confirmed = None;
    }

    pub fn observe(&mut self, session: &Value, state: &Value, host_verified: bool) {
        let key = context(session, state, host_verified);
        if key != self.key {
            self.epoch += 1;
            self.key = key;
            self.consume(&state["room"]);
        } else if self.confirmed.as_ref() != Some(&state["room"]["result"]) {
            self.confirmed = None;
        }
    }

    pub fn fresh(&self, room: &Value) -> bool {
        self.key.is_some() && version(room) > self.after
    }

    // A draw acknowledged by the server must match the freshly observed
    // context and exact result before it can count or enable a local write.
    pub fn confirm(
        &mut self,
        session: &Value,
        state: &Value,
        ack: &Value,
        epoch: u64,
        previous: u64,
    ) -> Option<Value> {
        let result = &ack["result"];
        if self.id() != Some(epoch)
            || session["action"] != "create"
            || result.is_null()
            || result["archived"] == true
            || result["version"].as_u64() != previous.checked_add(1)
            || result != &state["room"]["result"]
            || !self.fresh(&state["room"])
        {
            return None;
        }
        let mut acknowledged = state.clone();
        acknowledged["room"] = ack.clone();
        if context(session, &acknowledged, true) != self.key {
            return None;
        }
        self.confirmed = Some(result.clone());
        self.confirmed.clone()
    }

    pub fn authorized<'a>(&self, session: &Value, room: &'a Value) -> Option<&'a Value> {
        let result = &room["result"];
        if session["autoApply"] != true
            || session["leaving"] == true
            || !self.fresh(room)
            || result["archived"] == true
            || result["version"].as_u64()? != version(room)
            || (session["action"] == "create" && self.confirmed.as_ref() != Some(result))
        {
            return None;
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(host: bool) -> (Value, Value) {
        let session = json!({"memberId":"a","name":"甲#TW","action":if host {"create"} else {"join"},
            "autoApply":true,"roomId":"ABCDEF","serviceUrl":"ws://localhost/","deviceId":"key"});
        let state = json!({"connection":"connected","serviceUrl":"ws://localhost/","memberId":"a","room":{
            "roomId":"ABCDEF","hostId": if host {"a"} else {"b"},"lobbySynced":true,
            "members":[{"id":"a","name":"甲#TW","approved":true,"connected":true,"deviceId":"key"},
                       {"id":"b","name":"乙#TW","approved":true,"connected":true,"deviceId":"peer"}],
            "resultVersion":0,"drawMode":"random","preferences":{}
        }});
        (session, state)
    }
    fn next(s: &mut Value) {
        let n = version(&s["room"]) + 1;
        s["room"]["resultVersion"] = json!(n);
        s["room"]["result"] = json!({"id":format!("ABCDEF:{n}"),"version":n});
    }
    #[test]
    fn join_never_reapplies_old_draws_after_reconnect_or_consent_change() {
        let (session, mut state) = fixture(false);
        let mut auth = Consent::default();
        auth.observe(&session, &state, true);
        next(&mut state);
        auth.observe(&session, &state, true);
        assert!(auth.authorized(&session, &state["room"]).is_some());
        auth.consume(&state["room"]);
        assert!(auth.authorized(&session, &state["room"]).is_none());
        state["connection"] = json!("reconnecting");
        auth.observe(&session, &state, true);
        next(&mut state);
        state["connection"] = json!("connected");
        auth.observe(&session, &state, true);
        assert!(auth.authorized(&session, &state["room"]).is_none());
        next(&mut state);
        auth.observe(&session, &state, true);
        assert!(auth.authorized(&session, &state["room"]).is_some());
        state["room"]["preferences"] = json!({"甲#TW":"上路"});
        auth.observe(&session, &state, true);
        assert!(auth.authorized(&session, &state["room"]).is_none());
    }
    #[test]
    fn host_needs_exact_ack_and_roster_even_after_ui_restore() {
        let (session, mut state) = fixture(true);
        let mut auth = Consent::default();
        auth.observe(&session, &state, true);
        let epoch = auth.id().unwrap();
        next(&mut state);
        auth.observe(&session, &state, true);
        assert!(auth.authorized(&session, &state["room"]).is_none());
        let mut mismatch = state["room"].clone();
        mismatch["members"][1]["connected"] = json!(false);
        assert!(auth
            .confirm(&session, &state, &mismatch, epoch, 0)
            .is_none());
        assert!(auth
            .confirm(&session, &state, &state["room"], epoch, 0)
            .is_some());
        auth.observe(&session, &state, true);
        assert!(auth.authorized(&session, &state["room"]).is_some());
        next(&mut state);
        auth.observe(&session, &state, true);
        assert!(auth.authorized(&session, &state["room"]).is_none());
    }
    #[test]
    fn manual_join_cannot_be_promoted_by_remote_room_or_swap_devices() {
        let (session, mut state) = fixture(false);
        let mut auth = Consent::default();
        auth.observe(&session, &state, false);
        assert!(auth.id().is_none());
        state["room"]["hostId"] = json!("a");
        auth.observe(&session, &state, true);
        assert!(auth.id().is_none());
        state["room"]["hostId"] = json!("b");
        state["room"]["members"][0]["deviceId"] = json!("different");
        auth.observe(&session, &state, true);
        assert!(auth.id().is_none());
    }
}
