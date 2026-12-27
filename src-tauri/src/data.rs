//! The desktop worker serializes updates. Only redacted settings leave Rust.
mod document;
pub(crate) mod stats;
#[cfg(feature = "gpui")]
pub(crate) use stats::{import, validate};
#[cfg(test)]
mod tests;

use crate::{discord, migration};
use document::{Document, Legacy};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
};
use uuid::Uuid;

const FILE: &str = "application-data.json";
const BACKUP: &str = "application-data.json.bak";
const UNCERTAIN: &str = "資料寫入結果無法確認，請重新開啟 App；不會覆蓋原資料";
const WRITE_ERROR: &str = "無法寫入 AppData 資料檔，原資料未變更";
const CHANGED: &str = "資料檔已在其他地方變更，請重新開啟 App。";

/// Check the entire native document (including DPAPI decryption) without
/// changing the source or sending private settings to the UI.
#[cfg(feature = "gpui")]
pub(crate) fn validate_copy(bytes: &[u8], tauri: bool) -> Result<(), String> {
    let raw: Value = serde_json::from_slice(bytes).map_err(|_| "App 資料檔損壞，未匯入")?;
    let doc = Document::decode(raw.clone())?;
    if doc.discord["enabled"] != raw["discord"]["enabled"]
        || doc.discord["activeDestinationId"] != raw["discord"]["activeDestinationId"]
        || (tauri
            && (raw["preferences"].get("followLobby").is_some()
                || raw["preferences"].get("autoJoin").is_some()))
    {
        return Err("無法確認來源的 Discord 或連線設定，未匯入".into());
    }
    Ok(())
}

pub struct Store {
    dir: PathBuf,
    mock: bool,
    current: Option<Document>,
    last_hash: Option<[u8; 32]>,
    uncertain: bool,
    encryption_available: bool,
}

fn atomic_write(path: &Path, data: &[u8]) -> io::Result<()> {
    let temporary = path.with_file_name(format!(".lol-{}.tmp", Uuid::new_v4()));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temporary)?;
    let result = file.write_all(data).and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

fn reply(result: Result<Value, String>) -> Value {
    match result {
        Ok(value) => json!({"ok":true,"value":value}),
        Err(message) => {
            let safe = if message.contains("://") {
                "資料操作失敗，請稍後再試"
            } else {
                &message
            };
            json!({"ok":false,"message":safe})
        }
    }
}

impl Store {
    pub fn new(dir: PathBuf, mock: bool) -> Self {
        Self {
            dir,
            mock,
            current: None,
            last_hash: None,
            uncertain: false,
            encryption_available: false,
        }
    }

    fn state(&self) -> Result<&Document, String> {
        if self.uncertain {
            return Err(UNCERTAIN.into());
        }
        self.current
            .as_ref()
            .ok_or_else(|| "App 資料尚未初始化".into())
    }

    pub fn prefs(&self) -> Value {
        self.state()
            .map(|s| s.preferences.clone())
            .unwrap_or_else(|_| json!({}))
    }

    pub fn discord(&self) -> Value {
        self.state()
            .map(|s| discord::public(&s.discord))
            .unwrap_or_else(|_| discord::empty())
    }

    /// Private settings for the native delivery worker. Never return through IPC.
    pub fn delivery_settings(&self) -> Value {
        self.state()
            .map(|s| s.discord.clone())
            .unwrap_or_else(|_| discord::empty())
    }

    pub fn send(&self, results: &Value, destination: &str) -> Result<(), String> {
        discord::send(&self.state()?.discord, results, destination, self.mock)
    }

    pub fn record(&mut self, results: &Value) -> Result<Value, String> {
        let mut next = self.state()?.clone();
        next.stats = stats::record(next.stats, results)?;
        self.update(next)?;
        Ok(self.state()?.stats.clone())
    }

    fn public(&self) -> Result<Value, String> {
        let doc = self.state()?;
        Ok(json!({
            "revision":doc.revision,"stats":doc.stats,"preferences":doc.preferences,
            "discord":self.discord(),
            "info":{"directory":self.dir,"encryptedWebhook":true,"encryptionAvailable":self.encryption_available}
        }))
    }

    fn update(&mut self, mut next: Document) -> Result<(), String> {
        if next.revision >= 9_007_199_254_740_991 {
            return Err("資料版本已超出可支援範圍，未進行覆寫".into());
        }
        next.revision += 1;
        self.persist(next)
    }

    fn persist(&mut self, next: Document) -> Result<(), String> {
        if self.uncertain {
            return Err(UNCERTAIN.into());
        }
        let bytes = next.encode()?;
        let path = self.dir.join(FILE);
        fs::create_dir_all(&self.dir).map_err(|_| WRITE_ERROR)?;
        if let Some(expected_hash) = self.last_hash {
            let old = fs::read(&path).map_err(|_| CHANGED)?;
            let actual: [u8; 32] = Sha256::digest(&old).into();
            if actual != expected_hash {
                return Err(CHANGED.into());
            }
            atomic_write(&self.dir.join(BACKUP), &old).map_err(|_| WRITE_ERROR)?;
        } else if path.try_exists().map_err(|_| WRITE_ERROR)? {
            return Err(CHANGED.into());
        }
        atomic_write(&path, &bytes).map_err(|_| WRITE_ERROR)?;
        // Any error past this point requires reopening before another write.
        self.uncertain = true;
        let readback = fs::read(path).map_err(|_| UNCERTAIN)?;
        if readback != bytes
            || Document::decode(serde_json::from_slice(&readback).map_err(|_| UNCERTAIN)?)
                .map_err(|_| UNCERTAIN)?
                != next
        {
            return Err(UNCERTAIN.into());
        }
        self.current = Some(next);
        self.last_hash = Some(Sha256::digest(&bytes).into());
        self.uncertain = false;
        Ok(())
    }

    fn initialize(&mut self, input: &Value) -> Result<Value, String> {
        if self.uncertain {
            return Err(UNCERTAIN.into());
        }
        let legacy = Legacy::new(input)?;
        let mut notices = Vec::new();
        if self.current.is_none() {
            self.encryption_available = migration::encrypt(b"probe")
                .and_then(|bytes| migration::decrypt(&bytes))
                .is_ok_and(|plain| plain == b"probe");
            match fs::read(self.dir.join(FILE)) {
                Ok(bytes) => {
                    let raw = serde_json::from_slice(&bytes)
                        .map_err(|_| "App 資料檔損壞，未覆寫；可從同目錄的 .bak 備份復原")?;
                    self.current = Some(Document::decode(raw)?);
                    self.last_hash = Some(Sha256::digest(&bytes).into());
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    if self
                        .dir
                        .join(BACKUP)
                        .try_exists()
                        .map_err(|_| "無法確認 AppData 備份，未建立新資料")?
                    {
                        return Err(
                            "主要資料檔遺失，但備份仍存在；請先從 .bak 復原，未建立空白資料".into(),
                        );
                    }
                    // An empty preview must never fall back to Electron's live profile.
                    let document = match migration::legacy(self.mock || cfg!(feature = "gpui"))? {
                        Some((raw, notice)) => {
                            notices.push(notice);
                            Document::decode(raw)?
                        }
                        None => legacy.document()?,
                    };
                    self.persist(document)?;
                }
                Err(_) => return Err("無法讀取 AppData 資料檔，原資料已保留".into()),
            }
        }
        let doc = self.state()?;
        let (cleanup, notice) = legacy.cleanup(doc);
        notices.push(notice.into());
        let flags = if cfg!(feature = "gpui") && self.dir.join("imported-tauri").is_file() {
            // Electron's handoff cannot establish the latest Tauri WebView choices.
            json!({"lolFollowLobby":doc.preferences["followLobby"] == true,
                "lolAutoJoin":doc.preferences["autoJoin"] == true})
        } else {
            doc.flags()
        };
        Ok(
            json!({"data":self.public()?, "cleanupKeys":cleanup, "notice":notices.join(""), "flags":flags}),
        )
    }

    /// Capture the validated statistics before opening a potentially long-running dialog.
    pub fn export_task(&self) -> Result<impl FnOnce() -> Value + Send + 'static, String> {
        let (name, bytes) = stats::export(&self.state()?.stats)?;
        let dir = self.dir.clone();
        let mock = self.mock;
        Ok(move || {
            let path = if mock {
                Some(dir.join(name))
            } else {
                rfd::FileDialog::new()
                    .set_title("匯出統計")
                    .set_file_name(&name)
                    .add_filter("JSON 統計", &["json"])
                    .save_file()
            };
            let Some(path) = path else {
                return reply(Ok(json!({"canceled":true})));
            };
            // Never let a backup replace the application's own settings.
            if path.file_name().and_then(|s| s.to_str()).is_some_and(|s| {
                [FILE, BACKUP, "room-trust.bin"]
                    .iter()
                    .any(|name| s.eq_ignore_ascii_case(name))
            }) {
                return reply(Err("請選擇其他檔名，以免覆蓋 App 資料。".into()));
            }
            reply(
                atomic_write(&path, &bytes)
                    .map(|_| json!({"canceled":false}))
                    .map_err(|_| "匯出失敗，請確認目標資料夾可寫入".into()),
            )
        })
    }

    pub fn handle(&mut self, channel: &str, args: &[Value]) -> Value {
        reply(self.dispatch(channel, args))
    }

    fn dispatch(&mut self, channel: &str, args: &[Value]) -> Result<Value, String> {
        let a = args.first().unwrap_or(&Value::Null);
        let b = args.get(1).unwrap_or(&Value::Null);
        if channel == "data:initialize" {
            return self.initialize(args.first().unwrap_or(&json!({})));
        }
        match channel {
            "data:export-stats" => {
                let response = self.export_task()?();
                if response["ok"] == true {
                    return Ok(response["value"].clone());
                }
                return Err(response["message"].as_str().unwrap_or("匯出失敗").into());
            }
            "data:open-folder" => {
                self.state()?;
                if !self.mock {
                    Command::new("explorer.exe")
                        .arg(&self.dir)
                        .spawn()
                        .map_err(|_| "無法開啟資料夾，請確認 AppData 存取權限")?;
                }
                return Ok(json!(true));
            }
            "data:discord-send" => {
                let destination = if b.is_null() {
                    ""
                } else {
                    b.as_str().ok_or("Discord 設定格式錯誤")?
                };
                self.send(a, destination)?;
                return Ok(Value::Null);
            }
            _ => {}
        }
        let mut next = self.state()?.clone();
        match channel {
            #[cfg(feature = "gpui")]
            "data:save-stats" | "data:import-stats"
                if args.get(2).is_some_and(|expected| expected != &next.stats) =>
            {
                return Err("統計已變更，請重新確認。".into());
            }
            "data:save-stats" => next.stats = stats::validate(a.clone())?,
            #[cfg(feature = "gpui")]
            "data:remember-player" => {
                next.stats =
                    crate::rules::remember(&next.stats, a.as_str().ok_or("玩家名稱格式錯誤")?)?;
            }
            "data:save-preferences" => {
                let patch = a
                    .as_object()
                    .filter(|o| !o.contains_key("drawMode"))
                    .ok_or("App 偏好設定格式錯誤")?;
                for (key, val) in patch {
                    next.preferences[key] = val.clone();
                }
                next.preferences = document::preferences(next.preferences)?;
            }
            "data:discord-change" => {
                next.discord =
                    discord::change(&next.discord, a.as_str().ok_or("Discord 設定格式錯誤")?, b)?;
            }
            "data:import-stats" => {
                let mode = if args.len() < 2 {
                    "merge"
                } else {
                    b.as_str().ok_or("不支援的統計匯入方式")?
                };
                next.stats =
                    stats::import(&next.stats, a.as_str().ok_or("無法解析 JSON 統計檔")?, mode)?;
            }
            _ => return Err("不支援的資料操作".into()),
        }
        self.update(next)?;
        self.public()
    }
}
