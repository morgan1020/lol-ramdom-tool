//! Headless exercise of the GPUI application's actual background worker.
//! All clients use mock LCU, stub Discord and temporary private profiles.
use crate::{background, AppHandle, Request};
use serde_json::{json, Value};
use std::{
    fs,
    io::{self, BufRead, Write},
    path::PathBuf,
    sync::mpsc,
    thread::{self, JoinHandle},
    time::Duration,
};

struct Actor {
    tx: mpsc::Sender<Request>,
    events: async_channel::Receiver<(String, Value)>,
    worker: Option<JoinHandle<()>>,
    path: PathBuf,
}

impl Actor {
    fn start() -> Self {
        let path = std::env::temp_dir().join(format!("gpui-actor-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self::open(path)
    }

    fn open(path: PathBuf) -> Self {
        let dir = path.clone();
        let (tx, rx) = mpsc::channel();
        let (events, inbox) = async_channel::unbounded();
        let app = AppHandle {
            tx: tx.clone(),
            events,
        };
        let worker = thread::spawn(move || background::run(app, dir, rx));
        Self {
            tx,
            events: inbox,
            worker: Some(worker),
            path,
        }
    }

    fn call(&self, channel: &str, args: Vec<Value>) -> Value {
        let (reply, rx) = mpsc::channel();
        self.tx
            .send(Request {
                channel: channel.into(),
                args,
                reply: Some(reply),
            })
            .unwrap();
        rx.recv_timeout(Duration::from_secs(20))
            .expect("worker response")
    }

    fn events(&self) -> Vec<(String, Value)> {
        std::iter::from_fn(|| self.events.try_recv().ok()).collect()
    }
}

impl Drop for Actor {
    fn drop(&mut self) {
        let _ = self.tx.send(Request {
            channel: "internal:stop".into(),
            args: vec![],
            reply: None,
        });
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn fresh_profile_and_saved_lobby_preferences_survive_restart() {
    let mut app = Actor::start();
    let initial = app.call("data:initialize", vec![]);
    let prefs = &initial["value"]["data"]["preferences"];
    assert!(prefs.is_object());
    assert_ne!(prefs["followLobby"], false);
    assert_ne!(prefs["groupSync"], true);
    assert_eq!(prefs["autoApplyRoles"], false);
    app.call(
        "test:fixture",
        vec![json!({"localPlayerId":"one","players":[{"id":"one","name":"玩家#TW"}]})],
    );
    let patch = json!({"followLobby":true,"groupSync":true,"autoApplyRoles":true,"syncUrl":"ws://127.0.0.1:8787/rooms"});
    assert_eq!(app.call("data:save-preferences", vec![patch])["ok"], true);
    app.tx
        .send(Request {
            channel: "internal:stop".into(),
            args: vec![],
            reply: None,
        })
        .unwrap();
    app.worker.take().unwrap().join().unwrap();
    let reopened = Actor::open(app.path.clone());
    let data = reopened.call("data:initialize", vec![]);
    let saved = &data["value"]["data"]["preferences"];
    for k in ["followLobby", "groupSync", "autoApplyRoles"] {
        assert_eq!(saved[k], true, "{k}");
    }
    assert!(saved["groupAccount"].is_string());
}

#[test]
fn sync_shortcut_preserves_prior_consent_scope() {
    let app = Actor::start();
    assert_eq!(app.call("data:initialize", vec![])["ok"], true);
    let set_user = |id: &str| {
        app.call(
            "test:fixture",
            vec![json!({"localPlayerId":id,"players":[{"id":id,"name":"甲#TW"}]})],
        )
    };
    let patch = json!({"followLobby":true,"groupSync":true,"syncUrl":"ws://127.0.0.1:8787/rooms"});
    let resume = || {
        app.call(
            "data:save-preferences",
            vec![patch.clone(), json!("resume-group")],
        )
    };
    let disable = || app.call("data:save-preferences", vec![json!({"groupSync":false})]);
    set_user("one");
    assert_eq!(resume()["ok"], false);
    assert_eq!(
        app.call("data:save-preferences", vec![patch.clone()])["ok"],
        true
    );
    assert_eq!(disable()["value"]["preferences"]["groupSync"], false);
    assert_eq!(resume()["value"]["preferences"]["groupSync"], true);
    disable();
    app.call("test:fixture", vec![Value::Null]);
    assert_eq!(
        app.call("data:save-preferences", vec![patch.clone()])["ok"],
        false
    );
    let mut changed = patch.clone();
    changed["syncUrl"] = json!("ws://127.0.0.1:8788/rooms");
    assert_eq!(
        app.call(
            "data:save-preferences",
            vec![changed, json!("resume-group")]
        )["ok"],
        false
    );
    assert_eq!(resume()["value"]["preferences"]["groupSync"], true);
    disable();
    set_user("two");
    assert_eq!(resume()["ok"], false);
    assert_eq!(
        app.call("data:initialize", vec![])["value"]["data"]["preferences"]["groupSync"],
        false
    );
}

#[test]
fn solo_restore_does_not_redispatch_and_lobby_change_cancels_apply() {
    let app = Actor::start();
    assert_eq!(app.call("data:initialize", vec![])["ok"], true);
    let mut team = json!({
        "partyId":"abc123456789abcdef", "queueId":420, "isCustom":false, "mapId":11,
        "localPlayerId":"one", "players":[{"id":"one","name":"甲#TW","isLeader":true,
            "firstPosition":"FILL","secondPosition":"UNSELECTED"}]
    });
    let rows = json!([{"name":"甲#TW","main":"上路","secondary":"打野"}]);
    let draw = json!({"id":"test-1","results":rows});
    let board = json!({"manual":draw,"tool":"roles"});
    app.call("app:board", vec![board.clone()]);
    assert_eq!(app.call("gpui:solo", vec![draw.clone()])["ok"], true);
    for _ in 0..3 {
        app.call("app:resume", vec![]);
        let snapshot = app.call("data:initialize", vec![]);
        let data = &snapshot["value"]["data"];
        assert_eq!(data["board"], board);
        assert_eq!(data["stats"]["甲#TW"]["上路"], 1);
        assert_eq!(data["stats"]["甲#TW"]["打野"], 0.5);
        assert_eq!(app.call("gpui:solo", vec![draw.clone()])["ok"], false);
    }
    assert_eq!(
        app.events()
            .iter()
            .filter(|(k, _)| k == "app:stats")
            .count(),
        1
    );
    let apply = |t: &Value| {
        app.call(
            "lol:apply-roles",
            vec![
                rows.clone(),
                json!("甲#TW"),
                crate::lobby::team_key(t).unwrap(),
                json!("one"),
            ],
        )
    };
    let stale = team.clone();
    team["partyId"] = json!("another-lobby-456");
    app.call("test:fixture", vec![team.clone()]);
    assert_eq!(apply(&stale)["ok"], false);
    let read = || app.call("lol:read-lobby", vec![])["lobby"]["players"][0].clone();
    assert_eq!(read()["firstPosition"], "FILL");
    let reply = apply(&team);
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(read()["firstPosition"], "TOP");
    assert_eq!(read()["secondPosition"], "JUNGLE");
}

#[test]
fn running_legacy_app_pauses_external_work_and_never_backfills_offline_draws() {
    let app = Actor::start();
    let fixture = json!({
        "lolDiscordSync":r#"{"webhookUrl":"https://discord.com/api/webhooks/123456789012345678/synthetic_secret_for_test","enabled":true}"#
    });
    let draw = json!({"id":"offline", "destination":"123456789012345678", "results":[{"name":"甲#TW","main":"上路","secondary":"打野"}]});
    let conflict = |flag| app.call("test:conflict", vec![json!(flag)]);
    assert_eq!(conflict(true)["offline"], true);
    let init = app.call("data:initialize", vec![fixture]);
    assert_eq!(init["value"]["data"]["discord"]["enabled"], true);
    app.call(
        "test:fixture",
        vec![json!({"players":[{"id":"one","name":"甲#TW"}],"localPlayerId":"one"})],
    );
    assert_eq!(app.call("lol:read-lobby", vec![])["ok"], false);
    assert_eq!(
        app.call("sync-room:get-state", vec![])["state"]["connection"],
        "disconnected"
    );
    assert_eq!(
        app.call(
            "data:discord-send",
            vec![draw["results"].clone(), json!("123456789012345678")]
        )["ok"],
        false
    );
    let result = app.call("gpui:solo", vec![draw.clone()]);
    assert_eq!(result["ok"], true);
    assert!(result["delivery"].is_null());
    assert_eq!(result["deliverySkipped"], true);
    assert_eq!(conflict(false)["offline"], false);
    assert_eq!(app.call("lol:read-lobby", vec![])["ok"], true);
    assert_eq!(app.call("gpui:solo", vec![draw])["ok"], false);
    assert!(
        app.call("app:background", vec![json!("discord"), json!("offline")])["delivery"].is_null()
    );
    let data = app.call("data:initialize", vec![]);
    assert_eq!(data["value"]["data"]["stats"]["甲#TW"]["上路"], 1);
    assert!(app
        .events()
        .iter()
        .all(|(key, event)| key != "app:background" || event["delivery"].is_null()));
}

// Invoked only by the local Node mixed-client controller. Allow only the
// subset it needs. The room worker also enforces loopback-only endpoints.
#[test]
#[ignore = "requires scripts/gpui-mixed.mjs and its local room service"]
fn mixed_peer() {
    let actor = Actor::start();
    for line in io::stdin().lock().lines() {
        let query: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let channel = query["channel"].as_str().unwrap();
        let response = match channel {
            "test:events" => json!(actor.events()),
            "test:fixture"
            | "test:disconnect"
            | "data:initialize"
            | "data:save-preferences"
            | "lol:read-lobby"
            | "lol:set-follow"
            | "sync-room:get-state"
            | "sync-room:connect"
            | "sync-room:command"
            | "app:background"
            | "app:resume"
            | "gpui:solo" => {
                let args = query["args"].as_array().unwrap().clone();
                actor.call(channel, args)
            }
            _ => panic!("unexpected mixed-client command"),
        };
        println!("\nGPUI_REPLY {response}");
        io::stdout().flush().unwrap();
    }
}
