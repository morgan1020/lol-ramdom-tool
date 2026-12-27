//! Only the desktop host handles stored Discord webhook addresses.
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use url::Url;

const INVALID_SETTINGS: &str = "Discord 設定格式錯誤";
const INVALID_WEBHOOK: &str = "請貼上 Discord 文字頻道的完整 Webhook 網址";
const INVALID_RESULT: &str = "分路結果格式錯誤";
const CHANGED: &str = "Discord 目的地已變更，未傳送本次結果。";
const ROLES: [&str; 5] = ["上路", "打野", "中路", "下路", "輔助"];
const NETWORK: &str = "無法確認訊息已送出，請檢查網路與 Discord 頻道";
const TIMEOUT: &str = "傳送逾時，無法確認是否已送出，請先查看 Discord 頻道";

pub fn empty() -> Value {
    json!({"schemaVersion":2,"destinations":[],"activeDestinationId":"","enabled":false})
}

fn webhook(raw: &str) -> Result<(String, String), String> {
    static PATH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^/api/(?:v[0-9]+/)?webhooks/([0-9]+)/[A-Za-z0-9_-]+/?$").unwrap()
    });
    let url = Url::parse(raw.trim()).map_err(|_| INVALID_WEBHOOK)?;
    if url.scheme() != "https"
        || url.host_str() != Some("discord.com")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(INVALID_WEBHOOK.into());
    }
    let captures = PATH.captures(url.path()).ok_or(INVALID_WEBHOOK)?;
    Ok((
        captures[1].to_owned(),
        format!("https://discord.com{}", url.path().trim_end_matches('/')),
    ))
}

fn label_for(row: &Value, id: &str) -> String {
    let Some(name) = row["label"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            row["info"]["webhookName"]
                .as_str()
                .filter(|s| !s.is_empty())
        })
    else {
        return format!("Webhook {id}");
    };
    // Match the existing 80 UTF-16 code unit limit without splitting a character.
    let mut units = 0;
    name.chars()
        .take_while(|ch| {
            units += ch.len_utf16();
            units <= 80
        })
        .collect()
}

pub fn normalize(settings: &Value) -> Result<Value, String> {
    let enabled = settings["enabled"] == true;
    if settings["schemaVersion"].is_null() {
        let (id, url) = webhook(settings["webhookUrl"].as_str().ok_or(INVALID_SETTINGS)?)?;
        return Ok(json!({
            "schemaVersion":2, "enabled":enabled, "activeDestinationId":id,
            "destinations":[{"id":id, "label":format!("Webhook {id}"), "webhookUrl":url}]
        }));
    }
    if settings["schemaVersion"] != 2 {
        return Err(INVALID_SETTINGS.into());
    }
    let mut ids = HashSet::new();
    let mut entries = Vec::new();
    for row in settings["destinations"]
        .as_array()
        .ok_or(INVALID_SETTINGS)?
    {
        let (id, url) = webhook(row["webhookUrl"].as_str().ok_or(INVALID_WEBHOOK)?)?;
        if row["id"] != id || !ids.insert(id.clone()) {
            return Err("Discord 設定重複或格式錯誤".into());
        }
        entries.push(json!({"id":id,"label":label_for(row, &id),"webhookUrl":url}));
    }
    let active = settings["activeDestinationId"]
        .as_str()
        .filter(|id| ids.contains(*id))
        .unwrap_or("");
    Ok(
        json!({"schemaVersion":2,"enabled":enabled && !active.is_empty(),
        "activeDestinationId":active,"destinations":entries}),
    )
}

/// Reconstruct the public shape instead of removing a fixed list of secrets.
pub fn public(settings: &Value) -> Value {
    let rows: Vec<Value> = settings["destinations"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| json!({"id":row["id"],"label":row["label"]}))
        .collect();
    json!({"schemaVersion":2,"enabled":settings["enabled"],"activeDestinationId":settings["activeDestinationId"],"destinations":rows})
}

pub fn change(settings: &Value, action: &str, payload: &Value) -> Result<Value, String> {
    if action == "clear" {
        return Ok(empty());
    }
    let mut next = normalize(settings)?;
    let active = next["activeDestinationId"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let enabled = next["enabled"] == true;
    let rows = next["destinations"]
        .as_array_mut()
        .ok_or(INVALID_SETTINGS)?;
    match action {
        "configure" => {
            let label = payload["label"].as_str().ok_or(INVALID_SETTINGS)?.trim();
            if label.is_empty() {
                return Err("請填寫自訂名稱".into());
            }
            let previous = payload["previousId"]
                .as_str()
                .filter(|id| !id.is_empty())
                .map(|id| {
                    rows.iter()
                        .position(|r| r["id"] == id)
                        .ok_or("找不到要編輯的設定")
                })
                .transpose()?;
            let raw = match &payload["webhookUrl"] {
                Value::Null => "",
                Value::String(s) if s.encode_utf16().count() <= 4096 => s.trim(),
                _ => return Err(INVALID_SETTINGS.into()),
            };
            let raw = if raw.is_empty() {
                previous
                    .and_then(|i| rows[i]["webhookUrl"].as_str())
                    .unwrap_or_default()
            } else {
                raw
            };
            let (id, url) = webhook(raw)?;
            let existing = rows.iter().position(|r| r["id"] == id);
            if matches!((previous, existing), (Some(a), Some(b)) if a != b) {
                return Err("這個 Webhook 已存在，請編輯原本的設定".into());
            }
            let activate = active.is_empty() || previous.is_some_and(|i| rows[i]["id"] == active);
            let row = json!({"id":id, "label":label, "webhookUrl":url});
            if let Some(i) = previous.or(existing) {
                rows[i] = row;
            } else {
                rows.push(row);
            }
            if activate {
                next["activeDestinationId"] = json!(id);
            }
        }
        "set-delivery" if payload.is_null() => next["enabled"] = json!(false),
        "set-delivery" | "select" => {
            if !rows.iter().any(|r| &r["id"] == payload) {
                return Err("找不到這組 Discord 設定".into());
            }
            next["activeDestinationId"] = payload.clone();
            if action == "set-delivery" {
                next["enabled"] = json!(true);
            }
        }
        "remove" => {
            rows.retain(|r| &r["id"] != payload);
            if payload.as_str() == Some(&active) {
                let first = rows.first().map(|r| r["id"].clone()).unwrap_or(json!(""));
                next["activeDestinationId"] = first;
                next["enabled"] = json!(false);
            }
        }
        "toggle" => next["enabled"] = json!(!enabled),
        _ => return Err("不支援的 Discord 設定操作".into()),
    }
    normalize(&next)
}

fn escaped_name(name: &str) -> String {
    let mut text = String::new();
    for c in name.chars() {
        if "\\`*_{}[]()<>~|".contains(c) {
            text.push('\\');
        }
        text.push(if c.is_ascii_control() { ' ' } else { c });
    }
    if let Some((display, tag)) = text.rsplit_once('#') {
        if !display.is_empty() && !tag.is_empty() {
            return display.to_owned();
        }
    }
    text
}

fn message(results: &Value) -> Result<Value, String> {
    let players = results
        .as_array()
        .filter(|r| (1..=5).contains(&r.len()))
        .ok_or("Discord 同步需要 1～5 位玩家的分路結果")?;
    let mut rows = Vec::new();
    let mut counts = HashMap::new();
    for row in players {
        let name = row["name"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or(INVALID_RESULT)?;
        let main = row["main"].as_str().ok_or(INVALID_RESULT)?;
        let order = ROLES
            .iter()
            .position(|&role| role == main)
            .ok_or(INVALID_RESULT)?;
        let roles = match &row["secondary"] {
            Value::Null => main.to_owned(),
            Value::String(s) if s.is_empty() => main.to_owned(),
            Value::String(s) if ROLES.contains(&s.as_str()) => format!("{main}／{s}"),
            _ => return Err(INVALID_RESULT.into()),
        };
        let name = escaped_name(name);
        *counts.entry(name.clone()).or_insert(0) += 1;
        rows.push((order, name, roles));
    }
    // Disambiguate before sorting, as in createPlayerLabels/formatCopyText.
    let mut seen = HashMap::new();
    for (_, name, _) in &mut rows {
        if counts[name] > 1 {
            let number = seen.entry(name.clone()).or_insert(0);
            loop {
                *number += 1;
                let candidate = format!("{name} · {number}");
                if !counts.contains_key(&candidate) {
                    *name = candidate;
                    break;
                }
            }
        }
    }
    rows.sort_by_key(|row| row.0);
    let mut content = String::from("### 英雄聯盟分路結果");
    for (_, name, roles) in rows {
        content.push_str(&format!("\n> **{name}**　{roles}"));
    }
    if content.encode_utf16().count() > 2000 {
        return Err("結果超過 Discord 訊息長度限制，請縮短玩家名稱".into());
    }
    Ok(json!({"content":content,"allowed_mentions":{"parse":[]}}))
}

fn check_status(status: u16) -> Result<(), String> {
    match status {
        200..=299 => Ok(()),
        429 => Err("Discord 傳送過於頻繁，請稍後再試".into()),
        401 | 403 | 404 => Err("Webhook 已失效或無法存取，請重新設定".into()),
        _ => Err("Discord 未接受訊息，請先確認頻道後再試".into()),
    }
}

fn check_receipt(reply: &Value) -> Result<(), String> {
    if reply["id"]
        .as_str()
        .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
    {
        Ok(())
    } else {
        Err("無法確認訊息已送出，請先查看 Discord 頻道".into())
    }
}

fn network_error(error: reqwest::Error) -> String {
    // reqwest errors can contain the full request URL.
    if error.is_timeout() { TIMEOUT } else { NETWORK }.into()
}

fn post(url: &str, payload: &Value) -> Result<(), String> {
    let client = reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .referer(false)
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(network_error)?;
    // An older desktop client may have started while this draw was queued.
    #[cfg(feature = "gpui")]
    if !crate::external_allowed() {
        return Err("無法確認舊版已結束，已暫停傳送 Discord。".into());
    }
    let response = client
        .post(url)
        .json(payload)
        .send()
        .map_err(network_error)?;
    check_status(response.status().as_u16())?;
    check_receipt(&response.json::<Value>().map_err(network_error)?)
}

fn deliver(
    settings: &Value,
    results: &Value,
    destination: &str,
    transport: impl FnOnce(&str, &Value) -> Result<(), String>,
) -> Result<(), String> {
    let settings = normalize(settings)?;
    let active = settings["activeDestinationId"].as_str().unwrap_or_default();
    if !destination.is_empty() && (settings["enabled"] != true || active != destination) {
        return Err(CHANGED.into());
    }
    if settings["enabled"] != true {
        return Ok(());
    }
    let entry = settings["destinations"]
        .as_array()
        .and_then(|rows| rows.iter().find(|r| r["id"] == active))
        .ok_or(CHANGED)?;
    let url = entry["webhookUrl"].as_str().ok_or(INVALID_WEBHOOK)?;
    transport(&format!("{url}?wait=true"), &message(results)?)
}

pub fn send(
    settings: &Value,
    results: &Value,
    destination: &str,
    mock: bool,
) -> Result<(), String> {
    deliver(settings, results, destination, |url, payload| {
        if mock || cfg!(any(test, feature = "smoke")) {
            return Err("測試環境不傳送 Discord 訊息".into());
        }
        post(url, payload)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADDRESS: &str = "https://discord.com/api/webhooks/123/test-token";

    fn settings() -> Value {
        normalize(&json!({"webhookUrl":ADDRESS, "enabled":true})).unwrap()
    }

    fn draw() -> Value {
        json!([{"name":"小明","main":"中路","secondary":"輔助"},
            {"name":"阿哲","main":"上路","secondary":"打野"}])
    }

    #[test]
    fn validates_destination_before_post() {
        assert_eq!(webhook(&format!(" {ADDRESS}/ ")).unwrap().1, ADDRESS);
        assert_eq!(
            webhook(&ADDRESS.replace("api/", "api/v10/")).unwrap().0,
            "123"
        );
        for address in [
            ADDRESS.replace("https:", "http:"),
            ADDRESS.replace("discord.com", "discord.com.evil.test"),
            ADDRESS.replace("discord.com", "user@discord.com"),
            ADDRESS.replace("discord.com", "discord.com:8443"),
            ADDRESS.replace("123", "１２３"),
            format!("{ADDRESS}/extra"),
            format!("{ADDRESS}?thread_id=123"),
            format!("{ADDRESS}#secret"),
        ] {
            assert_eq!(webhook(&address).unwrap_err(), INVALID_WEBHOOK);
        }
        let mut bad = settings();
        bad["destinations"][0]["id"] = json!("456");
        assert!(normalize(&bad).is_err());
        let mut duplicate = settings();
        duplicate["destinations"]
            .as_array_mut()
            .unwrap()
            .push(settings()["destinations"][0].clone());
        assert!(normalize(&duplicate).is_err());
    }

    #[test]
    fn accepts_legacy_webhook_and_redacts_renderer_data() {
        let mut s = settings();
        assert_eq!(s["schemaVersion"], 2);
        assert_eq!(s["activeDestinationId"], "123");
        s["destinations"][0]["label"] = json!("");
        s["destinations"][0]["info"] = json!({"webhookName":"朋友群"});
        assert_eq!(
            public(&normalize(&s).unwrap()),
            json!({
                "schemaVersion":2, "enabled":true, "activeDestinationId":"123",
                "destinations":[{"id":"123","label":"朋友群"}]
            })
        );
    }

    #[test]
    fn edits_without_exposing_webhook_and_does_not_enable_a_fallback() {
        let first = change(
            &empty(),
            "configure",
            &json!({"label":"原頻道", "webhookUrl":ADDRESS}),
        )
        .unwrap();
        assert_eq!(first["enabled"], false);
        let second = change(
            &first,
            "configure",
            &json!({"label":"新頻道", "webhookUrl":ADDRESS.replace("123","456")}),
        )
        .unwrap();
        assert_eq!(second["activeDestinationId"], "123");
        let enabled = change(&second, "set-delivery", &json!("456")).unwrap();
        let renamed = change(
            &enabled,
            "configure",
            &json!({"previousId":"123", "label":"改名", "webhookUrl":" "}),
        )
        .unwrap();
        assert_eq!(renamed["destinations"][0]["webhookUrl"], ADDRESS);
        assert_eq!(renamed["activeDestinationId"], "456");
        assert!(change(
            &renamed,
            "configure",
            &json!({"previousId":"456", "label":"舊", "webhookUrl":ADDRESS})
        )
        .is_err());
        let removed = change(&renamed, "remove", &json!("456")).unwrap();
        assert_eq!(removed["activeDestinationId"], "123");
        assert_eq!(removed["enabled"], false);
        assert_eq!(change(&removed, "clear", &Value::Null).unwrap(), empty());
    }

    #[test]
    fn formats_routed_draw_without_mentions_or_riot_tags() {
        let result = message(&json!([
            {"name":"同名#TW1","main":"輔助","secondary":""},
            {"name":"同名#TW2","main":"上路"},
            {"name":"同名 · 1","main":"中路"},
            {"name":"*玩家*\n@everyone <@123>","main":"打野"},
            {"name":"下路玩家#AB","main":"下路"}
        ]))
        .unwrap();
        assert_eq!(result["content"], "### 英雄聯盟分路結果\n> **同名 · 3**　上路\n> **\\*玩家\\* @everyone \\<@123\\>**　打野\n> **同名 · 1**　中路\n> **下路玩家**　下路\n> **同名 · 2**　輔助");
        assert_eq!(result["allowed_mentions"], json!({"parse":[]}));
        for invalid in [
            json!([]),
            json!([{"name":"X","main":"錯誤"}]),
            json!([{"name":"🐱".repeat(1000),"main":"中路"}]),
        ] {
            assert!(message(&invalid).is_err());
        }
    }

    #[test]
    fn sends_once_with_receipt_requested_and_rejects_stale_choice() {
        let mut count = 0;
        let failure = deliver(&settings(), &draw(), "123", |url, body| {
            count += 1;
            assert_eq!(url, format!("{ADDRESS}?wait=true"));
            assert_eq!(
                body["content"],
                "### 英雄聯盟分路結果\n> **阿哲**　上路／打野\n> **小明**　中路／輔助"
            );
            check_status(429)
        })
        .unwrap_err();
        assert!(failure.contains("過於頻繁"));
        assert_eq!(count, 1);
        let disabled = change(&settings(), "set-delivery", &Value::Null).unwrap();
        deliver(&disabled, &draw(), "", |_, _| panic!()).unwrap();
        assert_eq!(
            deliver(&disabled, &draw(), "123", |_, _| panic!()).unwrap_err(),
            CHANGED
        );
        assert_eq!(
            deliver(&settings(), &draw(), "999", |_, _| panic!()).unwrap_err(),
            CHANGED
        );
        assert!(send(&settings(), &draw(), "123", true).is_err());
    }

    #[test]
    fn ambiguous_errors_and_missing_receipts_are_not_successes() {
        check_status(200).unwrap();
        check_receipt(&json!({"id":"123"})).unwrap();
        assert!(check_receipt(&json!({})).is_err());
        assert!(check_receipt(&json!({"id":"invalid"})).is_err());
        for code in [301, 401, 403, 404, 429, 500] {
            assert!(!check_status(code).unwrap_err().contains(ADDRESS));
        }
    }
}
