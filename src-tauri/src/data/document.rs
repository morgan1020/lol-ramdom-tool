//! The JSON on disk uses the v1 layout. Only the migration adapter can read
//! Electron ciphertext. Native files contain DPAPI-protected Webhooks.
use super::stats;
use crate::{discord, migration};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

const KEYS: [&str; 5] = [
    "lolDrawStats",
    "lolDiscordSync",
    "lolTheme",
    "lol-theme",
    "lolAutoApplyRoles",
];
const INVALID: &str = "App 資料檔格式或版本異常，未進行覆寫";
const PREFERENCES: &str = "App 偏好設定格式錯誤";

pub(super) fn preferences(mut prefs: Value) -> Result<Value, String> {
    let object = prefs.as_object().ok_or(PREFERENCES)?;
    for (key, value) in object {
        let valid = match key.as_str() {
            "theme" => value.is_null() || matches!(value.as_str(), Some("light" | "dark")),
            "autoApplyRoles" | "groupSync" => value.is_boolean(),
            #[cfg(feature = "gpui")]
            "followLobby" | "autoJoin" | "motion" => value.is_boolean(),
            "drawMode" => matches!(value.as_str(), Some("random" | "client" | "custom")),
            "closeAction" => matches!(value.as_str(), Some("ask" | "tray" | "quit")),
            "syncUrl" => value
                .as_str()
                .is_some_and(|s| s.encode_utf16().count() <= 2048),
            "groupAccount" => value.as_str().is_some_and(|s| {
                s.len() == 64
                    && s.bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            }),
            _ => false,
        };
        if !valid {
            return Err(PREFERENCES.into());
        }
    }
    if !["theme", "autoApplyRoles", "drawMode"]
        .iter()
        .all(|&key| object.contains_key(key))
    {
        return Err(PREFERENCES.into());
    }
    prefs["drawMode"] = json!("random");
    Ok(prefs)
}

#[derive(Clone, PartialEq)]
pub(super) struct Document {
    pub revision: u64,
    pub stats: Value,
    pub preferences: Value,
    pub discord: Value,
    pub migration: Value,
}

impl Document {
    pub fn decode(mut raw: Value) -> Result<Self, String> {
        let revision = raw["revision"]
            .as_u64()
            .filter(|n| (1..=9_007_199_254_740_991).contains(n))
            .ok_or(INVALID)?;
        let migration = raw["migration"].take();
        if raw["schemaVersion"] != 1
            || !migration["sourceHash"].is_string()
            || !migration["keys"].as_array().is_some_and(|keys| {
                keys.iter()
                    .all(|k| k.as_str().is_some_and(|s| KEYS.contains(&s)))
            })
        {
            return Err(INVALID.into());
        }
        let mut settings = raw["discord"].take();
        let destinations = settings
            .get_mut("destinations")
            .and_then(Value::as_array_mut)
            .ok_or("Discord 資料格式異常")?;
        for item in destinations {
            let encrypted = item["encryptedWebhook"]
                .as_str()
                .filter(|s| !s.is_empty() && item.get("webhookUrl").is_none())
                .ok_or("Webhook 加密資料格式異常")?;
            let bytes = STANDARD
                .decode(encrypted)
                .map_err(|_| "Webhook 加密資料格式異常")?;
            let plain = migration::decrypt(&bytes)
                .map_err(|_| "無法解密 Webhook，請使用原 Windows 帳號開啟；原資料已保留")?;
            let url = String::from_utf8(plain).map_err(|_| "Webhook 資料格式異常")?;
            *item = json!({"id": item["id"], "label": item["label"], "webhookUrl": url});
        }
        Ok(Self {
            revision,
            stats: stats::validate(raw["stats"].take())?,
            preferences: preferences(raw["preferences"].take())?,
            discord: discord::normalize(&settings)?,
            migration,
        })
    }

    pub fn encode(&self) -> Result<Vec<u8>, String> {
        // Construct the encrypted destinations explicitly, never serialize a
        // private in-memory Webhook object into the native document.
        let mut destinations = Vec::new();
        for item in self.discord["destinations"]
            .as_array()
            .ok_or("Discord 資料格式異常")?
        {
            let url = item["webhookUrl"].as_str().ok_or("Webhook 資料格式異常")?;
            let encrypted =
                migration::encrypt(url.as_bytes()).map_err(|_| "Webhook 加密失敗，未變更設定")?;
            destinations.push(json!({"id":item["id"], "label":item["label"], "encryptedWebhook":STANDARD.encode(encrypted)}));
        }
        let doc = json!({
            "schemaVersion":1, "revision":self.revision, "stats":self.stats,
            "preferences":self.preferences, "migration":self.migration,
            "discord":{"schemaVersion":2, "enabled":self.discord["enabled"],
                "activeDestinationId":self.discord["activeDestinationId"], "destinations":destinations}
        });
        serde_json::to_vec_pretty(&doc).map_err(|_| INVALID.into())
    }

    pub fn flags(&self) -> Value {
        let flags = &self.migration["flags"];
        if !flags.is_object() {
            return Value::Null;
        }
        json!({"lolFollowLobby":flags["lolFollowLobby"] == true, "lolAutoJoin":flags["lolAutoJoin"] == true})
    }
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Keep a fingerprint per key so a restart can finish partial WebView cleanup.
pub(super) struct Legacy<'a> {
    values: &'a Value,
    migration: Value,
}

impl<'a> Legacy<'a> {
    pub fn new(values: &'a Value) -> Result<Self, String> {
        const ERROR: &str = "舊資料格式錯誤，未進行移轉";
        if values
            .as_object()
            .ok_or(ERROR)?
            .keys()
            .any(|k| !KEYS.contains(&k.as_str()))
        {
            return Err(ERROR.into());
        }
        let mut keys = Vec::new();
        let mut hashes = Map::new();
        for key in KEYS {
            if !values[key].is_null() {
                let text = values[key]
                    .as_str()
                    .filter(|t| t.len() <= stats::MAX_BYTES)
                    .ok_or(ERROR)?;
                keys.push(key);
                hashes.insert(key.into(), json!(digest(text.as_bytes())));
            }
        }
        let ordered = KEYS.map(|k| &values[k]);
        let hash = digest(&serde_json::to_vec(&ordered).map_err(|_| ERROR)?);
        Ok(Self {
            values,
            migration: json!({"sourceHash":hash, "keys":keys, "valueHashes":hashes}),
        })
    }

    pub fn document(&self) -> Result<Document, String> {
        let parse = |k: &str| -> Result<Option<Value>, String> {
            self.values[k]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(|s| {
                    serde_json::from_str(s).map_err(|_| {
                        "舊統計或 Discord 資料格式異常，原資料已保留，未進行移轉".into()
                    })
                })
                .transpose()
        };
        let stats = stats::validate(parse("lolDrawStats")?.unwrap_or_else(|| json!({})))?;
        let discord = match parse("lolDiscordSync")? {
            Some(value) => discord::normalize(&value)?,
            None => discord::empty(),
        };
        let theme = self.values["lolTheme"]
            .as_str()
            .filter(|v| !v.is_empty())
            .or_else(|| self.values["lol-theme"].as_str())
            .filter(|v| !v.is_empty());
        let auto = match self.values["lolAutoApplyRoles"].as_str() {
            Some("true") => true,
            Some("false") | None => false,
            _ => return Err("舊客戶端設定格式異常，未進行移轉".into()),
        };
        Ok(Document {
            revision: 1,
            stats,
            discord,
            migration: self.migration.clone(),
            preferences: preferences(
                json!({"theme":theme,"autoApplyRoles":auto,"drawMode":"random"}),
            )?,
        })
    }

    pub fn cleanup(&self, doc: &Document) -> (Vec<&'static str>, &'static str) {
        let same = self.migration["sourceHash"] == doc.migration["sourceHash"];
        let mut cleanup = Vec::new();
        let mut changed = false;
        for key in KEYS {
            if self.values[key].is_null() {
                continue;
            }
            // Electron metadata describes a different WebView/profile. A hash
            // match there cannot authorize deletion from this preview profile.
            let known = !doc.migration["flags"].is_object()
                && doc.migration["keys"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|entry| entry == key));
            if known
                && (same || self.migration["valueHashes"][key] == doc.migration["valueHashes"][key])
            {
                cleanup.push(key);
            } else {
                changed = true;
            }
        }
        let notice = if changed {
            "AppData 資料已載入；偵測到不同的舊資料，已保留且未覆蓋。"
        } else if !cleanup.is_empty() {
            "舊資料已移轉並驗證完成。"
        } else {
            ""
        };
        (cleanup, notice)
    }
}
