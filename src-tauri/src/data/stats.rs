//! Keep the shared web/Electron backup format and half-point scoring.
use chrono::{FixedOffset, SecondsFormat, Utc};
use serde_json::{json, Map, Value};

const POSITIONS: [&str; 5] = ["上路", "打野", "中路", "下路", "輔助"];
const FORMAT: &str = "lol-random-tool.stats";
pub(super) const MAX_BYTES: usize = 5 * 1024 * 1024;

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.encode_utf16().count() <= 200
        && name.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}') == name
        && !matches!(name, "__proto__" | "constructor" | "prototype")
        && !name.bytes().any(|b| b <= 31 || b == 127)
}

pub(crate) fn validate(mut stats: Value) -> Result<Value, String> {
    let players = stats.as_object_mut().ok_or("統計資料格式錯誤")?;
    if players.len() > 5000 {
        return Err("統計檔最多可包含 5000 位玩家".into());
    }
    for (name, counts) in players {
        if !valid_name(name) {
            return Err("統計檔包含無效玩家名稱".into());
        }
        let roles = counts.as_object_mut().ok_or("統計檔包含不支援的資料")?;
        if roles.keys().any(|r| !POSITIONS.contains(&r.as_str())) {
            return Err("統計檔包含未知路線或不支援的資料".into());
        }
        for key in POSITIONS {
            let count = roles.entry(key).or_insert(json!(0));
            let value = count
                .as_f64()
                .filter(|v| (0.0..=1_000_000_000.0).contains(v) && (*v * 2.0).fract() == 0.0)
                .ok_or("統計次數必須是非負的整數或 0.5 倍數")?;
            if value.fract() == 0.0 {
                *count = json!(value as u64);
            }
        }
    }
    Ok(stats)
}

pub(crate) fn record(mut stats: Value, results: &Value) -> Result<Value, String> {
    let players = stats.as_object_mut().ok_or("統計資料格式錯誤")?;
    let rows = results
        .as_array()
        .filter(|rows| (1..=5).contains(&rows.len()))
        .ok_or("抽籤結果格式錯誤")?;
    for row in rows {
        let name = row["name"]
            .as_str()
            .filter(|name| valid_name(name))
            .ok_or("統計資料包含無效玩家名稱")?;
        let counts = players.entry(name).or_insert_with(|| json!({}));
        for (field, points) in [("main", 1.0), ("secondary", 0.5)] {
            if field == "secondary" && (row[field].is_null() || row[field] == "") {
                continue;
            }
            let role = row[field]
                .as_str()
                .filter(|name| POSITIONS.contains(name))
                .ok_or("抽籤結果包含未知分路")?;
            counts[role] = json!(counts[role].as_f64().unwrap_or_default() + points);
        }
    }
    validate(stats)
}

pub(crate) fn import(current: &Value, text: &str, mode: &str) -> Result<Value, String> {
    if text.len() > MAX_BYTES {
        return Err("統計檔不可超過 5 MB".into());
    }
    let mut raw: Value = serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(text))
        .map_err(|_| "無法解析 JSON 統計檔")?;
    // A v0 player may be named "format". Only a string identifies an envelope.
    if raw["format"].is_string() {
        if raw["format"] != FORMAT
            || raw["version"] != 1
            || raw.as_object().is_none_or(|o| {
                o.keys()
                    .any(|k| !matches!(k.as_str(), "format" | "version" | "exportedAt" | "stats"))
            })
        {
            return Err("不支援的統計備份格式或版本".into());
        }
        raw = raw["stats"].take();
    }
    let incoming = validate(raw)?;
    match mode {
        "replace" => Ok(incoming),
        "merge" => {
            let mut combined: Map<String, Value> =
                current.as_object().ok_or("統計資料格式錯誤")?.clone();
            if let Value::Object(entries) = incoming {
                combined.extend(entries);
            }
            validate(Value::Object(combined))
        }
        _ => Err("不支援的統計匯入方式".into()),
    }
}

pub(super) fn export(stats: &Value) -> Result<(String, Vec<u8>), String> {
    let now = Utc::now();
    let day = now
        .with_timezone(&FixedOffset::east_opt(8 * 3600).unwrap())
        .format("%Y-%m-%d");
    let document = json!({
        "format": FORMAT, "version": 1,
        "exportedAt": now.to_rfc3339_opts(SecondsFormat::Millis, true),
        "stats": stats
    });
    let bytes = serde_json::to_vec_pretty(&document).map_err(|_| "無法匯出統計")?;
    Ok((format!("lol-stats-{day}.json"), bytes))
}
