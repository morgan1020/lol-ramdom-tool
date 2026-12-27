//! Same-user migration. Only Electron interprets its own safeStorage values.
//! The optional exporter leaves an encrypted, snapshot-bound handoff.
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
    ptr,
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    },
};

pub fn encrypt(plain: &[u8]) -> Result<Vec<u8>, String> {
    dpapi(plain, true)
}

pub fn decrypt(cipher: &[u8]) -> Result<Vec<u8>, String> {
    dpapi(cipher, false)
}

fn dpapi(bytes: &[u8], protect: bool) -> Result<Vec<u8>, String> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into().map_err(|_| "加密資料過大")?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: DPAPI reads input only for this call. Successful calls allocate
    // the output with LocalAlloc. No machine scope or interactive prompts.
    unsafe {
        let success = if protect {
            CryptProtectData(
                &input,
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                ptr::null_mut(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if success == 0 || out.pbData.is_null() {
            return Err("Windows 資料保護失敗，請確認使用原 Windows 帳號。".into());
        }
        let buf = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let result = buf.to_vec();
        buf.fill(0);
        LocalFree(out.pbData.cast());
        Ok(result)
    }
}

const PROFILES: [&str; 2] = ["lol-random-tool", "LOL Random Tool"];
const BRIDGE: &str = "tw.lolrandom.desktop.migration/transfer.bin";
const INVALID: &str = "舊版資料格式異常，已保留原檔。請先用 Electron 版確認資料。";

fn root() -> Result<PathBuf, String> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| "無法定位舊版 AppData，未建立空白資料。".into())
}

fn optional(file: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::read(file) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err("無法讀取舊版資料，請先完全結束 Electron 版並確認存取權限。".into()),
    }
}

struct Snapshot {
    document: Value,
    transfer: Value,
    had_trust: bool,
}

// The two Electron switches are stored separately from the settings JSON.
// A later change (especially opting out of auto-join) invalidates only them.
fn storage_matches(dir: &Path, expected: &Value) -> io::Result<bool> {
    if !expected["CURRENT"].is_string() {
        return Ok(false);
    }
    let pattern =
        regex::Regex::new(r"(?i)^(?:CURRENT|MANIFEST-[0-9]+|[0-9]+\.(?:ldb|log|sst))$").unwrap();
    let mut count = 0;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let filename = entry.file_name();
        let name = filename.to_string_lossy();
        if !pattern.is_match(&name) || !entry.file_type()?.is_file() {
            continue;
        }
        let hash = format!("{:x}", Sha256::digest(fs::read(entry.path())?));
        if expected[name.as_ref()] != hash {
            return Ok(false);
        }
        count += 1;
    }
    Ok(expected.as_object().is_some_and(|obj| obj.len() == count))
}

fn read(root: &Path) -> Result<Option<Snapshot>, String> {
    let mut found = None;
    for name in PROFILES {
        let dir = root.join(name).join("data");
        let Some(bytes) = optional(&dir.join("application-data.json"))? else {
            if dir
                .join("application-data.json.bak")
                .try_exists()
                .map_err(|_| INVALID)?
            {
                return Err("舊版主要資料遺失，請先在舊版從 .bak 復原。".into());
            }
            continue;
        };
        if found.is_some() {
            return Err("偵測到兩份舊版資料，請先備份並確認要接手的版本。".into());
        }
        let document: Value = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
        if document["schemaVersion"] != 1
            || !document["migration"].is_object()
            || !document["discord"]["destinations"].is_array()
        {
            return Err(INVALID.into());
        }
        let trust = optional(&dir.join("room-trust.bin"));
        let transfer = optional(&root.join(BRIDGE))
            .ok()
            .flatten()
            .and_then(|v| decrypt(&v).ok())
            .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
            .filter(|v| {
                v["format"] == "lol-draw-transfer-v1"
                    && v["profile"] == name
                    && v["dataHash"] == format!("{:x}", Sha256::digest(&bytes))
            })
            .unwrap_or(Value::Null);
        let mut snapshot = Snapshot {
            document,
            transfer,
            had_trust: !matches!(trust, Ok(None)),
        };
        let storage = root.join(name).join("Local Storage/leveldb");
        if snapshot.transfer.is_object()
            && !storage_matches(&storage, &snapshot.transfer["storageHashes"]).unwrap_or(false)
        {
            snapshot.transfer["flags"] = Value::Null;
        }
        // A revoked friend must never be restored from a stale handoff.
        if !matches!(trust, Ok(Some(ref bytes)) if snapshot.transfer["trustHash"] == format!("{:x}", Sha256::digest(bytes)))
        {
            snapshot.transfer["trust"] = Value::Null;
        }
        found = Some(snapshot);
    }
    Ok(found)
}

impl Snapshot {
    fn trust(&self) -> Option<&Value> {
        let data = &self.transfer["trust"];
        (self.had_trust && data["version"] == 1 && data["profiles"].is_array()).then_some(data)
    }

    fn into_data(mut self) -> Result<(Value, String), String> {
        let mut notices = vec!["已複製舊版統計和偏好設定，原始資料已保留。"];
        if self.had_trust && self.trust().is_none() {
            notices.push("裝置信任未能移轉，請重新配對。");
        }
        let flags = &self.transfer["flags"];
        self.document["migration"]["flags"] = if flags["lolAutoJoin"].is_boolean()
            && flags["lolFollowLobby"].is_boolean()
        {
            json!({"lolAutoJoin":flags["lolAutoJoin"], "lolFollowLobby":flags["lolFollowLobby"]})
        } else {
            notices.push("跟隨大廳與自動加入設定無法確認，已暫時關閉。");
            json!({"lolAutoJoin":false, "lolFollowLobby":false})
        };
        let discord = &mut self.document["discord"];
        let original = discord["destinations"].as_array().ok_or(INVALID)?;
        let mut kept = Vec::new();
        for item in original {
            if item.get("webhookUrl").is_some() || !item["encryptedWebhook"].is_string() {
                return Err(INVALID.into());
            }
            let id = item["id"].as_str().ok_or(INVALID)?;
            if let Some(url) = self.transfer["hooks"][id].as_str() {
                let Ok(cipher) = encrypt(url.as_bytes()) else {
                    continue;
                };
                let encrypted = STANDARD.encode(cipher);
                kept.push(json!({"id":id, "label":item["label"], "encryptedWebhook":encrypted}));
            }
        }
        if kept.len() != original.len() {
            notices.push("部分 Discord 頻道無法移轉，請重新設定缺少的 Webhook。");
        }
        if !kept
            .iter()
            .any(|v| v["id"] == discord["activeDestinationId"])
        {
            discord["activeDestinationId"] = json!("");
            discord["enabled"] = json!(false);
        }
        discord["destinations"] = Value::Array(kept);
        Ok((self.document, notices.join("")))
    }
}

#[cfg(feature = "gpui")]
pub(crate) fn desktop_import(
    base: &Path,
) -> Result<Option<(Value, Option<Vec<u8>>, String)>, String> {
    let Some(snapshot) = read(base)? else {
        return Ok(None);
    };
    let trust = snapshot
        .trust()
        .map(|v| encrypt(v.to_string().as_bytes()))
        .transpose()?;
    let (mut data, notice) = snapshot.into_data()?;
    data["preferences"]["followLobby"] =
        json!(data["migration"]["flags"]["lolFollowLobby"] == true);
    data["preferences"]["autoJoin"] = json!(data["migration"]["flags"]["lolAutoJoin"] == true);
    Ok(Some((data, trust, notice)))
}

pub fn legacy(mock: bool) -> Result<Option<(Value, String)>, String> {
    if mock {
        return Ok(None);
    }
    read(&root()?)?.map(Snapshot::into_data).transpose()
}

pub fn legacy_trust(mock: bool) -> Result<Option<Vec<u8>>, String> {
    if mock || !root()?.join(BRIDGE).is_file() {
        return Ok(None);
    }
    let snapshot = read(&root()?)?;
    snapshot
        .as_ref()
        .and_then(Snapshot::trust)
        .map(|trust| encrypt(trust.to_string().as_bytes()))
        .transpose()
}

#[cfg(test)]
mod tests;
