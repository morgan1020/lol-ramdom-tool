//! Full IPC-to-WebSocket exercise with a synthetic lobby and local service.
use super::*;
use std::{net::TcpListener, thread, time::Duration};
use tungstenite::{accept, Message};

#[test]
fn host_only_counts_matching_ack_and_consumes_authority_once() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("ws://{}/sync", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut ws = accept(socket).unwrap();
        let mut room = json!({"roomId":"012345ABCD","hostId":"a","revision":2,"createdAt":1,"resultVersion":0,
            "members":[{"name":"一號#TW","id":"a","connected":true,"approved":true}],
            "closed":false,"result":null,"lobbySynced":true});
        loop {
            let message = ws.read().unwrap();
            let req: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
            let mut reply = json!({"type":"ack","ok":true,"requestId":req["requestId"]});
            match text(&req["type"]) {
                "device-challenge" => reply["challenge"] = json!("b".repeat(64)),
                "create" => {
                    if req["device"].is_object() {
                        room["members"][0]["deviceId"] = req["device"]["key"].clone();
                    }
                    reply["memberId"] = json!("a");
                    reply["token"] = json!("x".repeat(64));
                    reply["room"] = room.clone();
                }
                "draw" => {
                    assert!(req.get("actorId").is_none() && req.get("results").is_none());
                    assert_eq!(req["revision"], 2);
                    room["revision"] = json!(3);
                    room["resultVersion"] = json!(1);
                    room["result"] = json!({"version":1,"id":"012345ABCD:1","createdAt":3,"results":[
                        {"name":"一號#TW","main":"上路","secondary":"打野"}
                    ]});
                    ws.send(Message::Text(
                        json!({"type":"state","room":room}).to_string().into(),
                    ))
                    .unwrap();
                    reply["room"] = room.clone();
                }
                "leave" => reply["room"] = room.clone(),
                _ => panic!("unexpected command"),
            }
            ws.send(Message::Text(reply.to_string().into())).unwrap();
            if req["type"] == "leave" {
                break;
            }
        }
    });
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let mut room = Room::new(dir.clone(), true);
    let mut lcu = Lcu::new(true);
    let lobby = json!({"localPlayerId":"one","players":[{"id":"one","name":"一號#TW"}]});
    lcu.fixture(lobby.clone());
    let connection = room.handle(
        "sync-room:connect",
        &[json!({"action":"create","url":endpoint,"name":"一號#TW","autoApply":true})],
        &mut lcu,
    );
    assert_eq!(connection["ok"], true, "{connection}");
    let state = &connection["state"];
    assert!(!state.to_string().contains("deviceId"));
    let mut payload =
        json!({"type":"draw","revision":2,"consentContext":0,"actorId":"other","results":[]});
    assert_eq!(
        room.handle("sync-room:command", &[payload.clone()], &mut lcu)["ok"],
        false
    );
    payload["consentContext"] = state["consentContext"].clone();
    let reply = room.handle("sync-room:command", &[payload], &mut lcu);
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(reply["state"]["authorizedResultId"], "012345ABCD:1");
    let draws = room.take_draws();
    assert_eq!(draws.len(), 1);
    assert!(room.take_draws().is_empty());
    let rows = &draws[0]["results"];
    room.refresh_authorization();
    assert!(!room.authorized(
        rows,
        "一號#TW",
        "012345ABCD:1",
        &json!({"localPlayerId":"someone-else"})
    ));
    assert!(!room.authorized(&json!([]), "一號#TW", "012345ABCD:1", &lobby));
    assert!(room.authorized(rows, "一號#TW", "012345ABCD:1", &lobby));
    room.skip_current_result();
    assert!(!room.authorized(rows, "一號#TW", "012345ABCD:1", &lobby));
    room.depart();
    server.join().unwrap();
    let _ = std::fs::remove_file(dir.join("room-trust.bin"));
    let _ = std::fs::remove_dir(dir);
}
