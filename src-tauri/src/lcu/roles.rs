use super::{
    humans, json, member_id, riot_id, snapshot, timestamp, Endpoint, Result, Transport, Value,
    INVALID, MOCK_OFFLINE, UNCERTAIN,
};

const BAD_DRAW: &str = "抽籤結果格式錯誤，未更改客戶端";
const ACCOUNT: &str = "無法確認目前登入帳號，未更改客戶端";
const ROSTER: &str = "目前隊伍與抽籤名單不同，未更改客戶端，請重新讀取隊伍並抽籤";

fn position(role: &Value) -> Result<&'static str> {
    match role.as_str() {
        Some("上路") => Ok("TOP"),
        Some("打野") => Ok("JUNGLE"),
        Some("中路") => Ok("MIDDLE"),
        Some("下路") => Ok("BOTTOM"),
        Some("輔助") => Ok("UTILITY"),
        _ => Err(BAD_DRAW),
    }
}
pub(super) fn valid_position(value: &str) -> bool {
    matches!(
        value,
        "TOP" | "JUNGLE" | "MIDDLE" | "BOTTOM" | "UTILITY" | "FILL" | "UNSELECTED"
    )
}

pub(super) fn validate<'a>(results: &'a Value, name: &str, player_id: &str) -> Result<&'a [Value]> {
    if name.trim().is_empty() || player_id.trim().is_empty() {
        return Err(ACCOUNT);
    }
    let rows = results
        .as_array()
        .filter(|rows| (1..=5).contains(&rows.len()))
        .ok_or(BAD_DRAW)?;
    for (i, row) in rows.iter().enumerate() {
        let player = row["name"].as_str().ok_or(BAD_DRAW)?;
        if player.trim().is_empty() || player.encode_utf16().count() > 200 {
            return Err(BAD_DRAW);
        }
        let main = position(&row["main"])?;
        let alt = &row["secondary"];
        if !alt.is_null() && alt != "" && main == position(alt)? {
            return Err(BAD_DRAW);
        }
        if rows[..i]
            .iter()
            .any(|r| r["name"] == player || r["main"] == row["main"])
        {
            return Err("抽籤結果包含重複玩家或主位，未更改客戶端");
        }
    }
    Ok(rows)
}

fn matches_team(team: &Value, lobby: &Value) -> bool {
    let Ok(members) = humans(lobby) else {
        return false;
    };
    let Some(players) = team["players"].as_array() else {
        return false;
    };
    let cfg = &lobby["gameConfig"];
    let Some(own) = member_id(&lobby["localMember"]) else {
        return false;
    };
    team["partyId"] == lobby["partyId"]
        && team["localPlayerId"] == own
        && team["mapId"] == cfg["mapId"]
        && team["queueId"] == cfg["queueId"]
        && cfg["isCustom"] != true
        && players.len() == members.len()
        && players.iter().all(|p| {
            members
                .iter()
                .any(|m| member_id(m).is_some_and(|id| id == p["id"]))
        })
}

pub(super) fn apply(
    client: &mut impl Transport,
    rows: &[Value],
    name: &str,
    player_id: &str,
    guard: impl FnOnce(&Value) -> bool,
) -> Result<Value> {
    let (_, team) = snapshot(client, None, &mut String::new())?.ok_or(INVALID)?;
    if team["isCustom"] == true {
        return Err("自訂房間不支援排隊分路偏好，未更改客戶端");
    }
    let players = team["players"].as_array().ok_or(INVALID)?;
    let account = client.get(Endpoint::Account)?;
    let own = riot_id(&account)?;
    if member_id(&account).as_deref() != Some(player_id)
        || team["localPlayerId"] != player_id
        || !players
            .iter()
            .any(|p| p["id"] == player_id && p["name"] == own)
    {
        return Err(ACCOUNT);
    }
    if own != name {
        return Err("房間中的 Riot ID 與目前登入帳號不同，未更改客戶端");
    }
    if rows.len() != players.len()
        || rows
            .iter()
            .any(|r| !players.iter().any(|p| p["name"] == r["name"]))
    {
        return Err(ROSTER);
    }
    let row = rows.iter().find(|r| r["name"] == name).ok_or(ROSTER)?;
    let lobby = client.get(Endpoint::Lobby)?;
    if !matches_team(&team, &lobby) {
        return Err("隊伍或登入帳號已變更，未更改客戶端");
    }
    if team["mapId"] != 11 {
        return Err("目前模式不支援召喚峽谷分路偏好，未更改客戶端");
    }
    let first = position(&row["main"])?;
    let second = if players.len() == 5 {
        "UNSELECTED"
    } else if row["secondary"].is_null() || row["secondary"] == "" {
        lobby["localMember"]["secondPositionPreference"]
            .as_str()
            .filter(|s| valid_position(s) && *s != first)
            .ok_or("本次沒有副位，既有第二偏好無法沿用，請手動調整客戶端，未更改客戶端")?
    } else {
        position(&row["secondary"])?
    };
    if client.get(Endpoint::Phase)? != "Lobby" {
        return Err("已離開組隊大廳，未更改客戶端");
    }
    // A consent check must still pass after the last potentially blocking request.
    if !guard(&team) {
        return Err("房間結果已更新或連線已中斷，未更改客戶端");
    }
    let matches = |m: &Value| {
        m["firstPositionPreference"] == first && m["secondPositionPreference"] == second
    };
    let unchanged = matches(&lobby["localMember"]);
    if !unchanged {
        client.put(first, second)?;
    }
    let verified = client.get(Endpoint::Lobby).map_err(|_| UNCERTAIN)?;
    if !matches_team(&team, &verified) || !matches(&verified["localMember"]) {
        return Err("客戶端分路與預期不符，請查看客戶端，不會自動重送");
    }
    Ok(
        json!({"name":name,"firstPosition":first,"secondPosition":second,"unchanged":unchanged,"fetchedAt":timestamp()}),
    )
}

// Adapt an isolated lobby snapshot to the exact same validation and read-back workflow.
pub(super) struct Fixture {
    pub(super) lobby: Value,
    pub(super) accounts: Vec<Value>,
    pub(super) writes: usize,
}
impl Fixture {
    pub(super) fn new(team: &Value) -> Result<Self> {
        let mut members = vec![];
        let mut accounts = vec![];
        let mut local = Value::Null;
        for (i, p) in team["players"]
            .as_array()
            .ok_or(MOCK_OFFLINE)?
            .iter()
            .enumerate()
        {
            let (name, tag) = p["name"]
                .as_str()
                .and_then(|s| s.split_once('#'))
                .ok_or(INVALID)?;
            let member = json!({"summonerId":i+1,"puuid":p["id"],"isLeader":p["isLeader"],
                "firstPositionPreference":p["firstPosition"],"secondPositionPreference":p["secondPosition"]});
            if p["id"] == team["localPlayerId"] {
                local = member.clone();
            }
            members.push(member);
            accounts.push(json!({"summonerId":i+1,"puuid":p["id"],"gameName":name,"tagLine":tag}));
        }
        let lobby = json!({"members":members,"localMember":local,"partyId":team["partyId"],
            "gameConfig":{"queueId":team["queueId"],"mapId":team["mapId"],"isCustom":team["isCustom"]}});
        Ok(Self {
            lobby,
            accounts,
            writes: 0,
        })
    }
}
impl Transport for Fixture {
    fn get(&mut self, endpoint: Endpoint<'_>) -> Result<Value> {
        match endpoint {
            Endpoint::Lobby => Ok(self.lobby.clone()),
            Endpoint::Phase => Ok(json!("Lobby")),
            Endpoint::Summoner(id) => self
                .accounts
                .iter()
                .find(|a| a["summonerId"].as_u64() == id.parse::<u64>().ok())
                .cloned()
                .ok_or(INVALID),
            Endpoint::Account => self
                .accounts
                .iter()
                .find(|a| a["puuid"] == self.lobby["localMember"]["puuid"])
                .cloned()
                .ok_or(ACCOUNT),
        }
    }
    fn put(&mut self, first: &str, second: &str) -> Result<()> {
        self.writes += 1;
        let local = &mut self.lobby["localMember"];
        local["firstPositionPreference"] = json!(first);
        local["secondPositionPreference"] = json!(second);
        let updated = local.clone();
        for m in self.lobby["members"].as_array_mut().ok_or(INVALID)? {
            if m["puuid"] == updated["puuid"] {
                *m = updated.clone();
            }
        }
        Ok(())
    }
}
pub(super) fn apply_fixture(
    reply: &mut Value,
    rows: &[Value],
    name: &str,
    player_id: &str,
    guard: impl FnOnce(&Value) -> bool,
) -> Result<Value> {
    if reply["ok"] != true {
        return Err(MOCK_OFFLINE);
    }
    let mut client = Fixture::new(&reply["lobby"])?;
    let applied = apply(&mut client, rows, name, player_id, guard)?;
    if let Some(players) = reply["lobby"]["players"].as_array_mut() {
        if let Some(p) = players.iter_mut().find(|p| p["id"] == player_id) {
            p["firstPosition"] = applied["firstPosition"].clone();
            p["secondPosition"] = applied["secondPosition"].clone();
        }
    }
    Ok(applied)
}
