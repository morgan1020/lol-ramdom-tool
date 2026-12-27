use super::*;
use std::{net::TcpListener, thread};

#[test]
fn lookup_only_sends_team_hash_and_filters_response() {
    use std::io::{BufRead, BufReader, Write};
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("ws://{}/rooms/", listener.local_addr().unwrap());
    let players = json!(["隊長#TW", "隊員#TW"]);
    let digest = team_key(&players).unwrap();
    let expected = digest.clone();
    let task = thread::spawn(move || {
        let (mut tcp, _) = listener.accept().unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut reader = BufReader::new(&tcp);
        let mut lines = reader.by_ref().lines();
        assert_eq!(
            lines.next().unwrap().unwrap(),
            "POST /rooms/lookup HTTP/1.1"
        );
        for line in lines {
            if line.unwrap().is_empty() {
                break;
            }
        }
        let mut body = [0; 64];
        reader.read_exact(&mut body).unwrap();
        assert_eq!(&body, expected.as_bytes());
        let response =
            json!({"status":"found","roomId":"ABCDEF1234","hostTag":"bad","extra":"ignored"})
                .to_string();
        write!(
            tcp,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            response.len(),
            response
        )
        .unwrap();
    });
    let found = discover(&base, &players).unwrap();
    assert_eq!(
        found,
        json!({"status":"found","roomId":"ABCDEF1234","teamKey":digest})
    );
    task.join().unwrap();
}

#[test]
fn cloud_resume_header_only_sent_after_admission_and_at_same_route() {
    use tungstenite::handshake::server::{Request, Response};
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("ws://{}/rooms", listener.local_addr().unwrap());
    let task = thread::spawn(move || {
        let mut token = String::new();
        for initial in [true, false] {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut ws =
                tungstenite::accept_hdr(stream, |request: &Request, response: Response| {
                    assert_eq!(request.uri().path(), "/rooms/012345ABCD");
                    let header = request.headers().get("Authorization");
                    if initial {
                        assert!(header.is_none());
                    } else {
                        assert_eq!(
                            header.unwrap().to_str().unwrap(),
                            format!("RoomResume {token}")
                        );
                    }
                    Ok(response)
                })
                .unwrap();
            let req = receive(&mut ws);
            let mut ack = json!({"type":"ack","requestId":req["requestId"],"ok":true,
                "memberId":"a","room":room(),"resumeAdmission":true});
            if initial {
                assert_eq!(req["type"], "join");
                token = req["handshakeToken"].as_str().unwrap().to_string();
                ack["token"] = json!(token);
            } else {
                assert_eq!(req["type"], "resume");
                assert_eq!(req["token"], token);
            }
            reply(&mut ws, ack);
        }
    });
    let mut client = Client::new();
    let initial = client
        .connect(
            &json!({"url":base,"action":"join","roomId":"012345abcd","name":"一號#TW"}),
            None,
        )
        .unwrap();
    assert_eq!(initial["serviceUrl"], base);
    client.lost();
    client.reconnect = Some(Instant::now());
    assert!(client.poll(true));
    assert_eq!(client.state()["connection"], "connected");
    task.join().unwrap();
}

fn room() -> Value {
    json!({"roomId":"012345ABCD","hostId":"a","revision":2,"createdAt":1,"resultVersion":0,
        "members":[{"name":"一號#TW","id":"a","connected":true,"approved":true}],
        "closed":false,"result":null})
}

fn drawn() -> Value {
    let mut value = room();
    value["resultVersion"] = json!(1);
    value["result"] = json!({"version":1,"id":"012345ABCD:1","createdAt":3,"results":[
        {"name":"一號#TW","main":"上路","secondary":"打野"}
    ]});
    value
}

#[test]
fn endpoint_and_command_allowlists() {
    for url in [
        "ws://localhost:123/sync",
        "ws://[::1]/sync",
        "wss://room.example/sync",
    ] {
        assert_eq!(validate_url(url).unwrap(), url);
    }
    assert_eq!(
        validate_url("wss://room.example/rooms/").unwrap(),
        "wss://room.example/rooms"
    );
    for url in [
        "http://localhost",
        "ws://192.168.1.1/sync",
        "ws://example.com",
        "wss://a:b@room.example",
        "wss://room.example?secret=x",
        "wss://room.example#x",
        "bad",
        "wss://room.example/\n",
    ] {
        assert!(validate_url(url).is_err());
    }
    for kind in ["connection", "join", "resume", "create", "device-challenge"] {
        assert!(command_fields(&json!({"type":kind})).is_err())
    }
    assert_eq!(
        command_fields(&json!({"type":"draw","revision":2,"token":"secret","requestId":55}))
            .unwrap(),
        json!({"type":"draw","revision":2})
    );
}

#[test]
fn team_hash_matches_electron_for_utf16_names() {
    assert_eq!(
        team_key(&json!(["測試#TW1", "A#TW", "😀#TW", "豈#TW"])).unwrap(),
        "7485e27ab84f9d03cdf53f7a1dae6aec88c705ad9212ad7f1c8b077ab3c02b65"
    );
    assert_eq!(team_key(&json!(["a#TW", " A#Tw "])), None);
    assert_eq!(team_key(&json!(["solo#TW"])), None);
}

#[test]
fn pending_replies_and_public_snapshots_are_filtered() {
    let mut v = room();
    v["token"] = json!("secret");
    v["members"][0]["profile"] = json!("secret");
    assert!(!snapshot::validate(&v)
        .unwrap()
        .to_string()
        .contains("secret"));
    v["pendingApproval"] = json!(true);
    v["protocol"] = json!(2);
    assert_eq!(
        snapshot::validate(&v).unwrap(),
        json!({"roomId":"012345ABCD","revision":2,"protocol":2,"pendingApproval":true})
    );
}

#[test]
fn draws_validate_preferences_routes_and_protocol() {
    let mut v = drawn();
    assert!(snapshot::validate(&v).is_some());
    v["protocol"] = json!(2);
    assert!(snapshot::validate(&v).is_none());
    v["result"]["id"] = json!("012345ABCD:1:1");
    v["drawMode"] = json!("custom");
    v["preferences"] = json!({"一號#TW":"上路"});
    assert!(snapshot::validate(&v).is_none());
    v["result"]["preferences"] = v["preferences"].clone();
    assert!(snapshot::validate(&v).is_some());
    v["members"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name":"二號#TW","id":"b","connected":true,"approved":true}));
    v["result"]["results"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name":"二號#TW","main":"打野","secondary":"上路"}));
    assert!(snapshot::validate(&v).is_none());
    v["result"]["results"][1]["secondary"] = json!("中路");
    assert!(snapshot::validate(&v).is_some());
}

#[test]
fn same_revision_only_advances_receipts() {
    let mut c = Client::new();
    let mut v = drawn();
    c.accept(&v).unwrap();
    v["applyStatus"] = json!({"a":"failed"});
    v["applyRevision"] = json!(1);
    c.accept(&v).unwrap();
    let first = v.clone();
    v["applyRevision"] = json!(2);
    v["applyStatus"] = json!({"a":"applied"});
    v["result"]["results"][0]["secondary"] = json!("中路");
    c.accept(&v).unwrap();
    c.accept(&first).unwrap();
    assert_eq!(c.state()["room"]["applyStatus"]["a"], "applied");
    assert_eq!(
        c.state()["room"]["result"]["results"][0]["secondary"],
        "打野"
    );
    v["applyStatus"] = json!({"unknown":"applied"});
    assert!(c.accept(&v).is_err());
    v["applyStatus"] = json!({"a":"pending"});
    assert!(c.accept(&v).is_err());
    v["applyStatus"] = json!({"a":"manual"});
    v["result"]["archived"] = json!(true);
    assert!(c.accept(&v).is_err());
}

fn accept(listener: &TcpListener) -> WebSocket<TcpStream> {
    let (stream, _) = listener.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    tungstenite::accept(stream).unwrap()
}

fn receive(ws: &mut WebSocket<TcpStream>) -> Value {
    serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap()
}

fn reply(ws: &mut WebSocket<TcpStream>, value: Value) {
    ws.send(Message::Text(value.to_string().into())).unwrap();
}

#[test]
fn handshake_retry_reuses_token_while_draw_is_never_replayed() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("ws://{}/sync", listener.local_addr().unwrap());
    let task = thread::spawn(move || {
        let mut ws = accept(&listener);
        let first = receive(&mut ws);
        drop(ws);
        let mut ws = accept(&listener);
        let second = receive(&mut ws);
        assert!(hex_key(&first["handshakeToken"]));
        assert_eq!(first["handshakeToken"], second["handshakeToken"]);
        assert!(second.get("roomId").is_none());
        reply(
            &mut ws,
            json!({"type":"ack","ok":true,"requestId":second["requestId"],"memberId":"a","token":second["handshakeToken"],"room":room()}),
        );
        let draw = receive(&mut ws);
        assert_eq!(draw["type"], "draw");
        drop(ws);
        let mut ws = accept(&listener);
        let resume = receive(&mut ws);
        assert_eq!(resume["type"], "resume");
        assert_eq!(resume["token"], second["handshakeToken"]);
        assert!(resume.get("roomId").is_none());
        let mut value = room();
        value["revision"] = json!(3);
        reply(
            &mut ws,
            json!({"type":"ack","ok":true,"requestId":resume["requestId"],"memberId":"a","room":value}),
        );
        let ping = receive(&mut ws);
        assert_eq!(ping, json!({"type":"ping"}));
        reply(&mut ws, json!({"type":"pong"}));
        reply(
            &mut ws,
            json!({"type":"ended","removed":true,"message":"已移出"}),
        );
    });
    let mut c = Client::new();
    let state = c
        .connect(
            &json!({"url":base,"action":"create","name":"一號#TW"}),
            None,
        )
        .unwrap();
    assert!(!state.to_string().contains("token"));
    assert!(c.command(&json!({"type":"draw","revision":2})).is_err());
    assert_eq!(c.state()["connection"], "reconnecting");
    c.reconnect = Some(Instant::now());
    assert!(c.poll(false));
    assert_eq!(c.state()["connection"], "reconnecting");
    c.reconnect = Some(Instant::now());
    assert!(c.poll(true));
    assert_eq!(c.state()["connection"], "connected");
    c.ping = Instant::now();
    c.poll(true);
    task.join().unwrap();
    for _ in 0..100 {
        if c.poll(true) {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(c.state()["connection"], "disconnected");
    assert!(c.take_removed());
    assert!(!c.take_removed());
    assert!(c.reconnect.is_none());
}

#[test]
fn explicit_refusal_is_not_a_network_retry() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("ws://{}/sync", listener.local_addr().unwrap());
    let task = thread::spawn(move || {
        let mut ws = accept(&listener);
        let req = receive(&mut ws);
        reply(
            &mut ws,
            json!({"type":"ack","ok":false,"requestId":req["requestId"],"message":TIMEOUT}),
        );
    });
    let mut c = Client::new();
    assert_eq!(
        c.connect(
            &json!({"url":base,"action":"create","name":"一號#TW"}),
            None
        )
        .unwrap_err(),
        TIMEOUT
    );
    assert_eq!(c.state()["connection"], "disconnected");
    task.join().unwrap();
}

#[test]
fn admission_uses_fixed_cloud_route_and_rejects_wrong_snapshots() {
    let options = json!({"url":"wss://sync.example/rooms","action":"create","name":"測試#TW"});
    let route = Admission::prepare(&options, None).unwrap();
    let code = route.handshake["roomId"].as_str().unwrap();
    assert!(cloud_id(code));
    assert_eq!(route.endpoint.path(), format!("/rooms/{code}"));
    let mut c = Client::new();
    c.expected = Some("F000000000".into());
    assert!(c.accept(&room()).is_err());
    c.expected = None;
    c.protocol2 = true;
    assert!(c.accept(&room()).is_err());
}
