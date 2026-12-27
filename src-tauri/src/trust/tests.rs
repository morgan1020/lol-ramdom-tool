use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::pkcs8::DecodePrivateKey;
use std::fs;
use uuid::Uuid;

const URL: &str = "ws://127.0.0.1:12345/";
const NAME: &str = "測試#TW";
const FRIEND: &str = "好友#TW";

#[test]
fn electron_signatures_match_for_group_join_and_resume() {
    // Synthetic fixture from node:crypto and src/domain/roomIdentity.js.
    let der = STANDARD
        .decode("MC4CAQAwBQYDK2VwBCIEILwQlKAW6Ek1p8jKR6s4ofWlmeipFu9nfN6yiah2XhlX")
        .unwrap();
    let device = Device::new(SigningKey::from_pkcs8_der(&der).unwrap());
    assert_eq!(
        device.key,
        "7ec3f9ee8434aa9529ea24ae6bb8d5c202f809c22f6113a1f1ccfbe38d3e0c91"
    );
    assert_eq!(
        host_tag("ABCD123456", &device.key),
        "1af1c7ab82eb14f920b91429907dbadefc24c35a7a4b539953a6df78f4410023"
    );
    let group = group_key(&lobby()).unwrap();
    assert_eq!(
        group,
        "75724a7282d66fc68d6c136dcc048f64d3a722a3f1f13efdedd188e72f51b7f9"
    );
    assert_eq!(group_key(&json!({"partyId":"0000-0000-0000-0000"})), None);
    let join = json!({"type":"join","roomId":"ABCD123456","name":NAME,"handshakeToken":"test","group":group});
    let resume = json!({"type":"resume","token":"resume"});
    let challenge = "a".repeat(64);
    assert_eq!(device.sign(&challenge,&join).unwrap()["signature"],
        "1c48e417b02fbdeee635c0be29e2dc6651f629559637b7417f61f6ba29c69d458ccb4a7cd07837a1d242c32375731fe82ad122e99da9674766d06e15bed96b07");
    assert_eq!(device.sign(&challenge,&resume).unwrap()["signature"],
        "7b2126d032b2bcd7448d43198f9805f099047c86ea77873849ba306fe89741db1cf6a1fcbd226089446d37908a0ff3ee60cd16fba36db4798c0afb8f3884f00a");
    assert!(device.sign("invalid", &join).is_err());
}

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!("lol-trust-{}", Uuid::new_v4())))
    }
    fn trust(&self) -> Trust {
        Trust::new(self.0.clone(), true)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn lobby() -> Value {
    json!({"partyId":"0123456789abcdef","queueId":420,"mapId":11,"isCustom":false,
        "localPlayerId":"acct","players":[{"name":NAME,"id":"acct"},{"name":FRIEND,"id":"peer"}]})
}

fn fixture(trust: &mut Trust) -> (Value, Value) {
    let (identity, device) = trust
        .prepare(&json!({"name":NAME,"url":URL}), &Value::Null, &lobby())
        .unwrap();
    let key = device.unwrap().key;
    let session = json!({"identity":identity,"memberId":"one","action":"create","serviceUrl":URL,"roomId":"ABCD123456",
        "name":NAME,"players":lobby()["players"],"deviceId":key,"checked":[],"blocked":[]});
    let state = json!({"connection":"connected","room":{"hostId":"one","protocol":2,"revision":4,"lobbySynced":true,
        "members":[{"id":"one","name":NAME,"deviceId":key,"connected":true,"approved":true},
                   {"id":"two","name":FRIEND,"deviceId":"b".repeat(64),"connected":true,"approved":true}]}});
    (session, state)
}

#[test]
fn device_pairing_is_scoped_persistent_and_private() {
    let temp = Temp::new();
    let mut trust = temp.trust();
    let (mut session, mut state) = fixture(&mut trust);
    trust.remember(&session, "two", &lobby(), &state).unwrap();
    let mut restored = temp.trust();
    let (other, _) = fixture(&mut restored);
    assert_eq!(other["deviceId"], session["deviceId"]);
    let view = restored.visible_state(&session, &state);
    assert_eq!(view["trustedMemberIds"], json!(["two"]));
    assert_eq!(view["trustedPeers"][0]["canApprove"], true);
    assert_eq!(view["trustedPeers"][0]["canAutoJoin"], false);
    assert!(!view.to_string().contains("deviceId"));
    assert!(!view.to_string().contains("acct"));
    assert_eq!(
        view["room"]["members"][0]["fingerprint"]
            .as_str()
            .unwrap()
            .len(),
        12
    );
    session["identity"]["localId"] = json!("someone-else");
    assert_eq!(
        restored.visible_state(&session, &state)["trustedMemberIds"],
        json!([])
    );
    session["identity"]["localId"] = json!("acct");
    session["action"] = json!("join");
    state["room"]["hostId"] = json!("two");
    assert!(!restored.trusted_host(&session, &state["room"]["members"][1]));
    restored
        .remember(&session, "two", &lobby(), &state)
        .unwrap();
    assert!(restored.trusted_host(&session, &state["room"]["members"][1]));
    let old_id = view["trustedPeers"][0]["id"].clone();
    state["room"]["members"][1]["deviceId"] = json!("c".repeat(64));
    assert!(!restored.trusted_host(&session, &state["room"]["members"][1]));
    restored
        .remember(&session, "two", &lobby(), &state)
        .unwrap();
    let peer = &restored.visible_state(&session, &state)["trustedPeers"][0];
    assert_ne!(old_id, peer["id"]);
    assert_eq!(peer["canApprove"], false);
    restored.pause(&session, true);
    let mut reopened = temp.trust();
    assert!(reopened.store.skipped(
        &session["identity"],
        &digest(&json!([URL, "ABCD123456"]).to_string())
    ));
    reopened.forget(peer["id"].as_str().unwrap()).unwrap();
    assert!(!temp
        .trust()
        .trusted_host(&session, &state["room"]["members"][1]));
}

#[test]
fn auto_approve_verifies_team_account_and_pending_device_once() {
    let temp = Temp::new();
    let mut trust = temp.trust();
    let (mut session, mut state) = fixture(&mut trust);
    trust.remember(&session, "two", &lobby(), &state).unwrap();
    state["room"]["members"][1] = json!({"id":"manual","name":FRIEND,"manual":true});
    state["room"]["pendingMembers"] = json!([{"id":"candidate","name":FRIEND,"connected":true,
        "deviceId":"b".repeat(64),"joinedTeam":team_key(&names(&lobby()["players"]))}]);
    let view = trust.visible_state(&session, &state);
    assert!(!view.to_string().contains("joinedTeam"));
    assert!(!view.to_string().contains("deviceId"));
    let mut changed = lobby();
    changed["players"][1]["id"] = json!("different-player");
    assert!(trust
        .observe(&mut session.clone(), &state, &changed)
        .is_none());
    changed["localPlayerId"] = json!("different-player");
    assert!(!trust.can_resume(&session, &state, &changed));
    let mut wrong_team = state.clone();
    wrong_team["room"]["pendingMembers"][0]["joinedTeam"] = json!("d".repeat(64));
    assert!(trust
        .observe(&mut session.clone(), &wrong_team, &lobby())
        .is_none());
    let mut blocked = session.clone();
    blocked["blocked"] = json!(["b".repeat(64)]);
    assert!(!trust.needs_lobby(&blocked, &state));
    assert_eq!(
        trust.observe(&mut session, &state, &lobby()),
        Some(json!({"type":"approve","memberId":"candidate","revision":4}))
    );
    assert!(!trust.needs_lobby(&session, &state));
}

#[test]
fn allow_resume_only_for_the_original_group_and_account() {
    let temp = Temp::new();
    let mut trust = temp.trust();
    let (mut session, state) = fixture(&mut trust);
    session["group"] = json!(group_key(&lobby()));
    assert!(trust.can_resume(&session, &state, &lobby()));
    let mut changed = lobby();
    changed["queueId"] = json!(440);
    assert!(!trust.can_resume(&session, &state, &changed));
    assert!(trust.remember(&session, "two", &changed, &state).is_err());
    let payload = json!({"url":URL,"name":NAME,"group":session["group"]});
    assert!(trust.prepare(&payload, &Value::Null, &changed).is_err());
    let mut swapped = lobby();
    swapped["localPlayerId"] = json!("peer");
    assert!(trust.prepare(&payload, &Value::Null, &swapped).is_err());
    let wrong_team = json!({"url":URL,"name":NAME,"teamKey":"c".repeat(64)});
    assert!(trust.prepare(&wrong_team, &Value::Null, &lobby()).is_err());
    assert_eq!(
        trust.visible_state(&session, &state)["trustedPeers"],
        json!([])
    );
}

#[test]
fn preserve_unreadable_file_and_allow_only_manual_access() {
    let temp = Temp::new();
    let mut trust = temp.trust();
    let (session, state) = fixture(&mut trust);
    trust.remember(&session, "two", &lobby(), &state).unwrap();
    let file = temp.0.join("room-trust.bin");
    let bytes = fs::read(&file).unwrap();
    for word in [FRIEND, NAME, "deviceId", "profiles"] {
        assert!(!bytes.windows(word.len()).any(|s| s == word.as_bytes()));
    }
    fs::write(&file, b"invalid").unwrap();
    let mut restored = temp.trust();
    let payload = json!({"url":URL,"name":NAME});
    assert_eq!(
        restored.visible_state(&Value::Null, &json!({}))["trustAvailable"],
        false
    );
    assert!(restored
        .prepare(&payload, &Value::Null, &lobby())
        .unwrap()
        .1
        .is_none());
    assert!(restored
        .prepare(&payload, &json!({"id":"peer"}), &lobby())
        .is_err());
    assert_eq!(fs::read(&file).unwrap(), b"invalid");
}

#[cfg(feature = "gpui")]
#[test]
fn mutual_pair_survives_reload_but_does_not_authorize_a_replacement_or_legacy_room() {
    let temp = Temp::new();
    let mut trust = temp.trust();
    let (mut session, mut state) = fixture(&mut trust);
    session["group"] = json!(group_key(&lobby()));
    state["memberId"] = json!("one");
    session["action"] = json!("join");
    session["rememberHost"] = json!(true);
    session["firstCaptain"] = json!("two");
    state["room"]["hostId"] = json!("two");
    let mut stale = session.clone();
    stale["firstCaptain"] = json!("third");
    trust.observe(&mut stale, &state, &lobby());
    assert!(trust.store.peers(&session["identity"]).is_empty());
    trust.observe(&mut session, &state, &lobby());
    drop(trust);
    let mut restored = temp.trust();
    let host = &state["room"]["members"][1];
    assert!(restored.trusted_host(&session, host));
    let mut manual = session.clone();
    manual["group"] = Value::Null;
    assert!(!restored.trusted_host(&manual, host));
    let mut swapped = state.clone();
    swapped["room"]["members"][1]["deviceId"] = json!("c".repeat(64));
    session["rememberHost"] = json!(true);
    restored.observe(&mut session, &swapped, &lobby());
    assert!(!restored.trusted_host(&session, &swapped["room"]["members"][1]));
    assert!(restored.trusted_host(&session, host));
    let id = restored.store.peers(&session["identity"])[0].id.clone();
    restored.forget(&id).unwrap();
    let mut revoked = temp.trust();
    session["rememberHost"] = json!(true);
    revoked.observe(&mut session, &state, &lobby());
    assert!(!revoked.trusted_host(&session, host));
    revoked.remember(&session, "two", &lobby(), &state).unwrap();
    assert!(temp.trust().trusted_host(&session, host));
}
