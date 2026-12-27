//! Service replies are untrusted. Build a fresh public snapshot instead of
//! passing through fields such as credentials or an unapproved roster.
use super::{hex_key, is_id, is_name, select};
use serde_json::{json, Value};
use std::collections::HashSet;

const ROLES: [&str; 5] = ["上路", "打野", "中路", "下路", "輔助"];
const STATUSES: [&str; 3] = ["applied", "failed", "manual"];

fn count(n: &Value) -> Option<u64> {
    n.as_u64().filter(|n| *n <= 9_007_199_254_740_991)
}

fn preferences(value: Option<&Value>, roster: &[Value]) -> Option<Value> {
    let Some(value) = value else {
        return Some(json!({}));
    };
    let mut used = HashSet::new();
    for (name, role) in value.as_object()? {
        if !roster.iter().any(|m| m["name"] == *name)
            || !ROLES.contains(&role.as_str()?)
            || !used.insert(role.as_str()?)
        {
            return None;
        }
    }
    Some(value.clone())
}

fn members(raw: &[Value], pending: bool) -> Option<Vec<Value>> {
    let mut names = HashSet::new();
    let mut ids = HashSet::new();
    raw.iter()
        .map(|m| {
            let name = m["name"].as_str()?;
            let id = m["id"].as_str()?;
            if !is_name(name)
                || !is_id(id)
                || !ids.insert(id)
                || !names.insert(name.to_lowercase())
                || !m["connected"].is_boolean()
            {
                return None;
            }
            if m.get("deviceId").is_some_and(|v| !hex_key(v)) {
                return None;
            }
            let mut clean = select(m, &["name", "id", "connected", "deviceId"]);
            clean["approved"] = json!(!pending);
            if pending {
                if let Some(team) = m.get("joinedTeam") {
                    if !hex_key(team) {
                        return None;
                    }
                    clean["joinedTeam"] = team.clone();
                }
            } else {
                if m["approved"] != true {
                    return None;
                }
                if let Some(manual) = m.get("manual") {
                    if manual != true || m["connected"] != false || m.get("deviceId").is_some() {
                        return None;
                    }
                    clean["manual"] = json!(true);
                }
            }
            Some(clean)
        })
        .collect()
}

fn draw(room: &Value, roster: &[Value], prefs: &Value) -> Option<Value> {
    let result = room.get("result")?;
    if result.is_null() {
        return Some(Value::Null);
    }
    let archived = result["archived"] == true;
    let version = count(&result["version"])?;
    let created = count(&room["createdAt"])?;
    let code = room["roomId"].as_str()?;
    let expected = if room["protocol"] == 2 {
        format!("{code}:{created}:{version}")
    } else {
        format!("{code}:{version}")
    };
    if room["closed"] == true
        || version == 0
        || room["resultVersion"] != version
        || result["id"] != expected
        || result.get("archived").is_some() && !archived
    {
        return None;
    }
    count(&result["createdAt"])?;
    let rows = result["results"].as_array()?;
    if !(1..=5).contains(&rows.len())
        || (!archived
            && (rows.len() != roster.len()
                || roster
                    .iter()
                    .any(|m| m["manual"] != true && m["connected"] != true)))
    {
        return None;
    }
    let mut names = HashSet::new();
    let mut mains = HashSet::new();
    let mut routes = HashSet::new();
    let mut coverage = HashSet::new();
    let mut results = Vec::new();
    for row in rows {
        let name = row["name"].as_str()?;
        let main = row["main"].as_str()?;
        let secondary = row["secondary"].as_str()?;
        if !is_name(name)
            || !names.insert(name)
            || !ROLES.contains(&main)
            || !mains.insert(main)
            || !archived && !roster.iter().any(|m| m["name"] == name)
        {
            return None;
        }
        if rows.len() == 5 {
            if !secondary.is_empty() {
                return None;
            }
        } else {
            if main == secondary
                || !ROLES.contains(&secondary)
                || !routes.insert((main.min(secondary), main.max(secondary)))
            {
                return None;
            }
            coverage.extend([main, secondary]);
        }
        results.push(select(row, &["name", "main", "secondary"]));
    }
    if rows.len() < 5 && coverage.len() <= rows.len() {
        return None;
    }
    let selected = preferences(result.get("preferences"), &results)?;
    if (!archived && &selected != prefs)
        || results.iter().any(|row| {
            let fixed = &selected[row["name"].as_str().unwrap()];
            !fixed.is_null() && fixed != &row["main"]
        })
    {
        return None;
    }
    let mut clean = select(result, &["id", "version", "createdAt", "archived"]);
    if result["captain"].as_str().is_some_and(is_id) {
        clean["captain"] = result["captain"].clone()
    }
    clean["preferences"] = selected;
    clean["results"] = Value::Array(results);
    Some(clean)
}

pub(super) fn validate(room: &Value) -> Option<Value> {
    if !is_id(room["roomId"].as_str()?) {
        return None;
    }
    count(&room["revision"])?;
    let mut clean = select(room, &["roomId", "revision"]);
    if room["protocol"] == 2 {
        clean["protocol"] = json!(2)
    }
    if room["pendingApproval"] == true {
        clean["pendingApproval"] = json!(true);
        return Some(clean);
    }
    let host = room["hostId"].as_str()?;
    let closed = room["closed"].as_bool()?;
    count(&room["createdAt"])?;
    count(&room["resultVersion"])?;
    if !is_id(host) || room.get("lobbySynced").is_some_and(|v| v != true) {
        return None;
    }
    let raw = room["members"].as_array()?;
    if raw.len() > 5 {
        return None;
    }
    let roster = members(raw, false)?;
    if !closed
        && !roster
            .iter()
            .any(|m| m["id"] == host && m["manual"] != true)
    {
        return None;
    }
    if let Some(p) = room.get("pendingMembers") {
        let list = p.as_array()?;
        if list.len() > 4 {
            return None;
        }
        let waiting = members(list, true)?;
        if waiting
            .iter()
            .any(|m| roster.iter().any(|r| r["id"] == m["id"]))
        {
            return None;
        }
        if !waiting.is_empty() {
            clean["pendingMembers"] = Value::Array(waiting)
        }
    }
    let prefs = preferences(room.get("preferences"), &roster)?;
    let mode = room.get("drawMode").map_or(Some("random"), Value::as_str)?;
    if mode != "custom" && (mode != "random" || prefs != json!({})) {
        return None;
    }
    let result = draw(room, &roster, &prefs)?;
    if room.get("applyRevision").is_some() || room.get("applyStatus").is_some() {
        let statuses = room["applyStatus"].as_object()?;
        if statuses.is_empty()
            || result.is_null()
            || result["archived"] == true
            || count(&room["applyRevision"])? == 0
        {
            return None;
        }
        for (id, status) in statuses {
            if !STATUSES.contains(&status.as_str()?)
                || !roster
                    .iter()
                    .any(|m| m["id"] == *id && m["connected"] == true && m["manual"] != true)
            {
                return None;
            }
        }
        clean["applyRevision"] = room["applyRevision"].clone();
        clean["applyStatus"] = room["applyStatus"].clone();
    }
    for key in [
        "hostId",
        "closed",
        "createdAt",
        "resultVersion",
        "lobbySynced",
    ] {
        if let Some(v) = room.get(key) {
            clean[key] = v.clone()
        }
    }
    clean["drawMode"] = json!(mode);
    clean["preferences"] = prefs;
    clean["members"] = Value::Array(roster);
    clean["result"] = result;
    Some(clean)
}
