use super::*;

fn team(count: usize) -> Value {
    let players: Vec<_> = (0..count)
        .map(|i| {
            json!({
                "id": format!("id-{i}"), "name": format!("玩家{i}#TW"), "isLeader":i==0,
                "firstPosition":"MIDDLE","secondPosition":"UTILITY",
            })
        })
        .collect();
    json!({"players":players, "localPlayerId":"id-0", "partyId":"demo-party-12345",
        "mapId":11,"queueId":420,"isCustom":false})
}

fn draw(count: usize) -> Value {
    let roles = ["上路", "打野", "中路", "下路", "輔助"];
    Value::Array(
        (0..count)
            .map(|i| {
                json!({
                    "name":format!("玩家{i}#TW"),"main":roles[i],"secondary":roles[(i+1)%5],
                })
            })
            .collect(),
    )
}

#[test]
fn isolated_even_on_missing_fixture_and_reset() {
    let mut lcu = Lcu::new(true);
    assert_eq!(lcu.read()["message"], MOCK_OFFLINE);
    assert_eq!(lcu.apply(&draw(1), "玩家0#TW", "id-0")["ok"], false);
    lcu.fixture(team(1));
    assert!(lcu.poll().is_some());
    lcu.reset();
    assert_eq!(lcu.read()["lobby"], team(1));
    assert!(lcu.live.is_none());
}

#[test]
fn follow_ignores_reordering_but_reports_recovery_and_phase_changes() {
    let mut lcu = Lcu::new(true);
    let mut current = team(2);
    lcu.fixture(current.clone());
    assert_eq!(lcu.poll().unwrap().1, "Lobby");
    current["players"].as_array_mut().unwrap().reverse();
    current["fetchedAt"] = json!("later");
    lcu.fixture(current.clone());
    assert!(lcu.poll().is_none());
    for phase in ["Matchmaking", "ChampSelect", "InProgress"] {
        lcu.fixture(json!({"ok":false,"message":"非大廳","phase":phase}));
        assert_eq!(lcu.poll().unwrap().1, phase);
    }
    lcu.fixture(current);
    assert_eq!(lcu.poll().unwrap().1, "Lobby");
}

#[test]
fn full_lobby_read_and_lightweight_follow() {
    let mut client = roles::Fixture::new(&team(3)).unwrap();
    let members = client.lobby["members"].as_array_mut().unwrap();
    members.push(json!({"isBot":true}));
    members.push(json!({"isSpectator":true}));
    let mut phase = String::new();
    let (key, mut data) = snapshot(&mut client, None, &mut phase).unwrap().unwrap();
    data.as_object_mut().unwrap().remove("fetchedAt");
    assert_eq!(data, team(3));
    client.accounts.clear();
    assert!(snapshot(&mut client, Some(&key), &mut phase)
        .unwrap()
        .is_none());
    assert!(snapshot(&mut client, None, &mut phase).is_err());
    client.lobby["gameConfig"]["queueId"] = json!(400);
    assert!(snapshot(&mut client, Some(&key), &mut phase).is_err());
}

#[test]
fn malformed_teams_and_missing_names_fail_closed() {
    for count in [0, 6] {
        let mut client = roles::Fixture::new(&team(count)).unwrap();
        assert!(snapshot(&mut client, None, &mut String::new()).is_err());
    }
    for (field, value) in [("tagLine", ""), ("gameName", "#"), ("puuid", "changed")] {
        let mut client = roles::Fixture::new(&team(2)).unwrap();
        client.accounts[0][field] = json!(value);
        assert!(snapshot(&mut client, None, &mut String::new()).is_err());
    }
    for id in [json!(0), json!("../secret"), json!(null)] {
        let mut client = roles::Fixture::new(&team(2)).unwrap();
        client.lobby["members"][0]["summonerId"] = id;
        assert!(snapshot(&mut client, None, &mut String::new()).is_err());
    }
    let mut client = roles::Fixture::new(&team(2)).unwrap();
    client.lobby["members"][1] = client.lobby["members"][0].clone();
    assert!(snapshot(&mut client, None, &mut String::new()).is_err());
}

#[test]
fn one_through_five_apply_once_then_verify_unchanged() {
    for count in 1..=5 {
        let mut client = roles::Fixture::new(&team(count)).unwrap();
        let result = draw(count);
        let rows = roles::validate(&result, "玩家0#TW", "id-0").unwrap();
        for replay in [false, true] {
            let applied = roles::apply(&mut client, rows, "玩家0#TW", "id-0", |_| true).unwrap();
            assert_eq!(applied["firstPosition"], "TOP");
            assert_eq!(
                applied["secondPosition"],
                if count == 5 { "UNSELECTED" } else { "JUNGLE" }
            );
            assert_eq!(applied["unchanged"], replay);
            assert_eq!(client.writes, 1);
        }
    }
}

#[test]
fn explicit_five_player_clear_and_smaller_team_fallback() {
    let mut lcu = Lcu::new(true);
    for size in 1..=5 {
        let mut results = draw(size);
        results[0]["secondary"] = Value::Null;
        let mut snapshot = team(size);
        snapshot["players"][0]["firstPosition"] = json!("TOP");
        snapshot["players"][0]["secondPosition"] = json!("MIDDLE");
        lcu.fixture(snapshot.clone());
        let reply = lcu.apply(&results, "玩家0#TW", "id-0");
        assert_eq!(reply["ok"], true);
        assert_eq!(reply["applied"]["unchanged"], size < 5);
        let expected = if size == 5 { "UNSELECTED" } else { "MIDDLE" };
        assert_eq!(
            lcu.read()["lobby"]["players"][0]["secondPosition"],
            expected
        );
        for invalid in [Value::Null, json!("TOP"), json!("bad")] {
            snapshot["players"][0]["secondPosition"] = invalid;
            lcu.fixture(snapshot.clone());
            let reply = lcu.apply(&results, "玩家0#TW", "id-0");
            assert_eq!(reply["ok"], size == 5);
        }
    }
}

#[test]
fn local_account_and_room_consent_must_still_match() {
    let mut lcu = Lcu::new(true);
    lcu.fixture(team(2));
    let result = draw(2);
    for (name, id) in [
        ("玩家1#TW", "id-0"),
        ("玩家0#TW", "id-1"),
        ("", "id-0"),
        ("玩家0#TW", ""),
    ] {
        assert_eq!(lcu.apply(&result, name, id)["ok"], false);
    }
    assert_eq!(
        lcu.apply_guarded(&result, "玩家0#TW", "id-0", |snapshot| snapshot
            ["partyId"]
            == "different")["ok"],
        false
    );
    assert_eq!(lcu.read()["lobby"], team(2));
    let mut stale = draw(2);
    stale[1]["name"] = json!("別人#TW");
    assert_eq!(lcu.apply(&stale, "玩家0#TW", "id-0")["ok"], false);
    stale[1]["name"] = json!("玩家1#TW");
    stale[1]["main"] = json!("上路");
    assert_eq!(lcu.apply(&stale, "玩家0#TW", "id-0")["ok"], false);
    assert_eq!(lcu.read()["lobby"], team(2));
    for (key, value) in [("mapId", json!(12)), ("isCustom", json!(true))] {
        let mut changed = team(2);
        changed[key] = value;
        lcu.fixture(changed);
        assert_eq!(lcu.apply(&result, "玩家0#TW", "id-0")["ok"], false);
    }
}

struct Race {
    client: roles::Fixture,
    lobbies: usize,
    mutation: usize,
    change: fn(&mut Value),
    phases: usize,
    leave: usize,
}
impl Transport for Race {
    fn get(&mut self, endpoint: Endpoint<'_>) -> Result<Value> {
        match endpoint {
            Endpoint::Lobby => {
                self.lobbies += 1;
                if self.lobbies == self.mutation {
                    (self.change)(&mut self.client.lobby);
                }
            }
            Endpoint::Phase => {
                self.phases += 1;
                if self.phases == self.leave {
                    return Ok(json!("Matchmaking"));
                }
            }
            _ => (),
        }
        self.client.get(endpoint)
    }
    fn put(&mut self, first: &str, second: &str) -> Result<()> {
        self.client.put(first, second)
    }
}

#[test]
fn block_team_changes_and_never_retry_an_uncertain_write() {
    let result = draw(2);
    let rows = roles::validate(&result, "玩家0#TW", "id-0").unwrap();
    let race = || Race {
        client: roles::Fixture::new(&team(2)).unwrap(),
        lobbies: 0,
        mutation: 0,
        change: |_| (),
        phases: 0,
        leave: 0,
    };
    for leave in 1..=3 {
        let mut client = Race { leave, ..race() };
        assert!(roles::apply(&mut client, rows, "玩家0#TW", "id-0", |_| true).is_err());
        assert_eq!(client.client.writes, 0);
        if leave == 1 {
            assert_eq!(client.lobbies, 0);
        }
    }
    let changes: [fn(&mut Value); 6] = [
        |l| l["members"][1] = l["members"][0].clone(),
        |l| l["gameConfig"]["queueId"] = json!(4),
        |l| l["gameConfig"]["mapId"] = json!(12),
        |l| l["gameConfig"]["isCustom"] = json!(true),
        |l| l["partyId"] = json!("other"),
        |l| l["localMember"] = l["members"][1].clone(),
    ];
    for change in changes {
        for mutation in 2..=4 {
            let mut client = Race {
                change,
                mutation,
                ..race()
            };
            assert!(roles::apply(&mut client, rows, "玩家0#TW", "id-0", |_| true).is_err());
            assert_eq!(client.client.writes, usize::from(mutation == 4));
        }
    }
    let mut client = Race {
        change: |l| l["localMember"]["secondPositionPreference"] = json!("UTILITY"),
        mutation: 4,
        ..race()
    };
    assert!(roles::apply(&mut client, rows, "玩家0#TW", "id-0", |_| true).is_err());
    assert_eq!(client.client.writes, 1);
}
