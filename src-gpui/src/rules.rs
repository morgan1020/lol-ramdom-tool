//! Native equivalents of draw.js, championPositions.js and the offline board.
//! Keep Riot IDs as keys throughout. Only labels and grouped totals may omit tags.
use rand::Rng;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

pub const ROLES: [&str; 5] = ["上路", "打野", "中路", "下路", "輔助"];
const KEYS: [&str; 5] = ["TOP", "JUNGLE", "MIDDLE", "BOTTOM", "SUPPORT"];

fn clean(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

fn name_of(player: &Value) -> Option<&str> {
    player.as_str().or_else(|| player["name"].as_str())
}

pub fn add(board: &mut Value, name: &str) -> Result<(), String> {
    let name = clean(name);
    if name.is_empty()
        || name.encode_utf16().count() > 200
        || matches!(name, "__proto__" | "constructor" | "prototype")
        || name.bytes().any(|c| c <= 31 || c == 127)
    {
        return Err("請輸入有效的玩家名稱，最多 200 字。".into());
    }
    if board.is_null() {
        *board = json!({});
    }
    let fields = board.as_object_mut().ok_or("玩家名單格式錯誤")?;
    let players = fields
        .entry("players")
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or("玩家名單格式錯誤")?;
    if players.iter().any(|p| name_of(p) == Some(name)) {
        return Err("這位玩家已在隊伍中。".into());
    }
    if players.len() >= ROLES.len() {
        return Err("抽籤人數已超過上限 5 人".into());
    }
    players.push(json!({"name":name}));
    fields.entry("preferences").or_insert_with(|| json!({}));
    board["result"] = Value::Null;
    Ok(())
}

pub fn remove(board: &mut Value, name: &str) {
    if let Some(players) = board.get_mut("players").and_then(Value::as_array_mut) {
        players.retain(|p| name_of(p) != Some(name));
        if let Some(prefs) = board.get_mut("preferences").and_then(Value::as_object_mut) {
            prefs.remove(name);
        }
        board["result"] = Value::Null;
    }
}

pub fn designate(board: &mut Value, name: &str, role: &str) -> Result<(), String> {
    if !board["players"]
        .as_array()
        .is_some_and(|ps| ps.iter().any(|p| name_of(p) == Some(name)))
    {
        return Err("玩家不在隊伍中".into());
    }
    if !role.is_empty() && !ROLES.contains(&role) {
        return Err(format!("指定位置不存在：{role}"));
    }
    if board["preferences"].is_null() {
        board["preferences"] = json!({});
    }
    let prefs = board["preferences"]
        .as_object_mut()
        .ok_or("指定位置格式錯誤")?;
    if role.is_empty() {
        prefs.remove(name);
    } else {
        prefs.insert(name.to_owned(), json!(role));
    }
    board["result"] = Value::Null;
    Ok(())
}

// Indices below n are players' mains. Higher indices are unused lanes.
// Keep enumeration order identical to draw.js so every ticket is reproducible.
fn layouts(n: usize) -> &'static [[usize; 4]] {
    fn visit(out: &mut Vec<[usize; 4]>, picks: &mut [usize; 4], i: usize, n: usize) {
        if i == n {
            if picks[..n].iter().any(|&r| r >= n) {
                out.push(*picks);
            }
            return;
        }
        for r in 0..ROLES.len() {
            if r == i || (r < i && picks[r] == i) {
                continue;
            }
            picks[i] = r;
            visit(out, picks, i + 1, n);
        }
    }
    static CACHE: [OnceLock<Vec<[usize; 4]>>; 4] = [const { OnceLock::new() }; 4];
    CACHE[n - 1].get_or_init(|| {
        let mut out = vec![];
        visit(&mut out, &mut [0; 4], 0, n);
        out
    })
}

fn draw_with(
    players: &Value,
    preferences: &Value,
    mut pick: impl FnMut(usize) -> usize,
) -> Result<Value, String> {
    let mut names = Vec::new();
    for player in players.as_array().ok_or("玩家名單格式錯誤")? {
        let name = clean(name_of(player).ok_or("玩家名單格式錯誤")?);
        if !name.is_empty() {
            names.push(name);
        }
    }
    let n = names.len();
    if n == 0 {
        return Err("請先加入玩家".into());
    }
    if n > ROLES.len() {
        return Err("抽籤人數已超過上限 5 人".into());
    }
    if names.iter().collect::<HashSet<_>>().len() != n {
        return Err("抽籤名單包含重複玩家".into());
    }
    let prefs = preferences.as_object().ok_or("指定位置格式錯誤")?;
    let mut available = ROLES.to_vec();
    let mut lanes = Vec::with_capacity(ROLES.len());
    for name in &names {
        let role = match prefs.get(*name) {
            None | Some(Value::Null) => "",
            Some(r) => r.as_str().ok_or("指定位置格式錯誤")?,
        };
        if !role.is_empty() {
            if !ROLES.contains(&role) {
                return Err(format!("指定位置不存在：{role}"));
            }
            let index = available
                .iter()
                .position(|&r| r == role)
                .ok_or_else(|| format!("指定位置重複：{role}"))?;
            available.remove(index);
        }
        lanes.push(role);
    }
    for role in &mut lanes {
        if role.is_empty() {
            *role = available.remove(pick(available.len()));
        }
    }
    lanes.extend(available);
    let secondary = (n < ROLES.len()).then(|| {
        let options = layouts(n);
        options[pick(options.len())]
    });
    Ok(Value::Array(
        names
            .into_iter()
            .enumerate()
            .map(|(i, name)| {
                let second = secondary.map_or("", |layout| lanes[layout[i]]);
                json!({"name":name,"main":lanes[i],"secondary":second})
            })
            .collect(),
    ))
}

pub fn draw(players: &Value, preferences: &Value) -> Result<Value, String> {
    let mut rng = rand::thread_rng();
    draw_with(players, preferences, |len| rng.gen_range(0..len))
}

pub fn remember(stats: &Value, name: &str) -> Result<Value, String> {
    let mut next = stats.clone();
    next.as_object_mut()
        .ok_or("統計資料格式錯誤")?
        .entry(name)
        .or_insert_with(|| json!({}));
    crate::data::validate(next)
}

pub fn display_name(name: &str) -> &str {
    match name.rsplit_once('#') {
        Some((base, tag)) if !base.is_empty() && !tag.is_empty() => base,
        _ => name,
    }
}

pub fn labels(players: &Value) -> Value {
    let names: Vec<_> = players
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(name_of)
        .collect();
    let mut counts = HashMap::new();
    for name in &names {
        *counts.entry(display_name(name)).or_insert(0) += 1;
    }
    let mut seen = HashMap::new();
    let mut out = json!({});
    for &name in &names {
        let base = display_name(name);
        if counts[base] == 1 {
            out[name] = json!(base);
        } else {
            let i = seen.entry(base).or_insert(0);
            loop {
                *i += 1;
                let label = format!("{base} · {i}");
                if !counts.contains_key(label.as_str()) {
                    out[name] = json!(label);
                    break;
                }
            }
        }
    }
    out
}

pub fn grouped(stats: &Value) -> Value {
    let mut out = json!({});
    if let Some(players) = stats.as_object() {
        for (id, counts) in players {
            let row = &mut out[display_name(id)];
            for role in ROLES {
                row[role] = json!(
                    row[role].as_f64().unwrap_or_default()
                        + counts[role].as_f64().unwrap_or_default()
                );
            }
        }
    }
    out
}

pub fn sorted_names(stats: &Value) -> Vec<String> {
    use windows_sys::Win32::Globalization::{
        CompareStringEx, CSTR_EQUAL, CSTR_GREATER_THAN, CSTR_LESS_THAN,
    };
    let mut rows = Vec::new();
    if let Some(players) = stats.as_object() {
        for (name, counts) in players {
            let total = ROLES
                .iter()
                .filter_map(|&role| counts[role].as_f64())
                .sum::<f64>();
            rows.push((name.clone(), total, name.encode_utf16().collect::<Vec<_>>()));
        }
    }
    rows.sort_by(|(a, x, left), (b, y, right)| {
        y.total_cmp(x).then_with(|| {
            // SAFETY: both UTF-16 buffers remain alive for this call. Counts are
            // code units, bounded by the 200-unit player name limit.
            let cmp = unsafe {
                CompareStringEx(
                    windows_sys::w!("zh-TW"),
                    0,
                    left.as_ptr(),
                    left.len() as i32,
                    right.as_ptr(),
                    right.len() as i32,
                    std::ptr::null(),
                    std::ptr::null(),
                    0,
                )
            };
            match cmp {
                CSTR_LESS_THAN => std::cmp::Ordering::Less,
                CSTR_GREATER_THAN => std::cmp::Ordering::Greater,
                CSTR_EQUAL => std::cmp::Ordering::Equal,
                _ => a.cmp(b),
            }
        })
    });
    rows.into_iter().map(|(name, _, _)| name).collect()
}

struct Catalog {
    version: String,
    all: Vec<Value>,
    by_lane: [Vec<usize>; 5],
}

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut data: Value = serde_json::from_str(include_str!("../../src/data/champions.json"))
            .expect("英雄資料格式錯誤");
        let positions: Value =
            serde_json::from_str(include_str!("../../src/data/champion-positions.json"))
                .expect("分路資料格式錯誤");
        assert_eq!(data["version"], positions["dataDragonVersion"]);
        let all = std::mem::take(data["champions"].as_array_mut().expect("英雄資料不可為空"));
        let index: HashMap<_, _> = all
            .iter()
            .enumerate()
            .map(|(i, c)| (c["id"].as_str().unwrap(), i))
            .collect();
        let by_lane = KEYS.map(|key| {
            positions["positions"][key]
                .as_array()
                .expect("分路資料不完整")
                .iter()
                .map(|id| index[id.as_str().unwrap()])
                .collect()
        });
        Catalog {
            all,
            by_lane,
            version: positions["version"].as_str().unwrap().to_owned(),
        }
    })
}

pub fn champion_version() -> &'static str {
    &catalog().version
}

pub fn champions(position: &str, query: &str) -> Vec<&'static Value> {
    let pool = catalog();
    let key = clean(position).to_ascii_uppercase();
    let mut options: Vec<_> = match key.as_str() {
        "全部" | "不限路線" | "ALL" => pool.all.iter().collect(),
        other => {
            let role = if other == "UTILITY" { "SUPPORT" } else { other };
            let Some(i) = (0..5).find(|&i| role == ROLES[i] || role == KEYS[i]) else {
                return vec![];
            };
            pool.by_lane[i].iter().map(|&n| &pool.all[n]).collect()
        }
    };
    let query = clean(query).to_lowercase();
    if !query.is_empty() {
        options.retain(|c| {
            let name = c["name"].as_str().unwrap_or_default();
            let id = c["id"].as_str().unwrap_or_default();
            format!("{name}{id}").to_lowercase().contains(&query)
        });
    }
    options
}

pub fn draw_champion(position: &str) -> Result<Value, String> {
    // Browsing filters never narrow the actual random pool.
    let pool = champions(position, "");
    if pool.is_empty() {
        return Err("英雄池不可為空".into());
    }
    Ok(pool[rand::thread_rng().gen_range(0..pool.len())].clone())
}

#[cfg(test)]
mod tests;
