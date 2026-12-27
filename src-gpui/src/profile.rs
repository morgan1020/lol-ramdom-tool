//! One-way transfer. Only the GPUI single-instance owner calls prepare(),
//! before starting the desktop worker. Tests pass private temporary roots.
use crate::{data, trust::Trust};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{ErrorKind, Write},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};
use uuid::Uuid;

const PREVIEW: &str = "tw.lolrandom.desktop.gpui-preview";
const TAURI: &str = "tw.lolrandom.desktop.tauri";
const PRIMARY: &str = "application-data.json";
const BACKUP: &str = "application-data.json.bak";
const TRUST: &str = "room-trust.bin";
const VERSION: &str = "preview-version";
const CURRENT: &str = env!("CARGO_PKG_VERSION");
const ACCESS: &str = "無法確認資料目錄或檔案權限，請檢查 AppData。";
const WRITE: &str = "無法完整儲存資料，未覆蓋原檔。";
const CHANGED: &str = "來源檔案在複製期間變動，請完全結束舊版後再試。";
const CLOSE: &str = "請先從系統匣完全結束舊版抽籤工具，再匯入資料。";

fn root() -> Result<PathBuf, String> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| ACCESS.into())
}

/// Reject links/junctions inside the application folders. A redirected
/// AppData itself is fine, but our preview must never resolve to Tauri.
fn exists(path: &Path, directory: bool) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_attributes() & 0x400 == 0 && meta.is_dir() == directory => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        _ => Err(ACCESS.into()),
    }
}

pub fn offer_import() -> bool {
    root().is_ok_and(|base| {
        !base.join(PREVIEW).join("data").try_exists().unwrap_or(true)
            && base.join(TAURI).join("data").try_exists().unwrap_or(true)
    })
}

// An existing GPUI profile always wins. Tauri selection is handled separately.
pub fn import_electron() -> Result<Option<(PathBuf, String)>, String> {
    import_electron_in(&root()?, crate::external_allowed)
}

fn import_electron_in(
    base: &Path,
    allowed: impl Fn() -> bool,
) -> Result<Option<(PathBuf, String)>, String> {
    let app = base.join(PREVIEW);
    let dir = app.join("data");
    if dir.try_exists().map_err(|_| ACCESS)?
        || base
            .join(TAURI)
            .join("data")
            .try_exists()
            .map_err(|_| ACCESS)?
    {
        return Ok(None);
    }
    let mut found = false;
    for old in ["LOL Random Tool", "lol-random-tool"] {
        let old = base.join(old);
        if exists(&old, true)? && exists(&old.join("data"), true)? {
            let source = old.join("data");
            found |= exists(&source.join(PRIMARY), false)? || exists(&source.join(BACKUP), false)?;
        }
    }
    if !found {
        return Ok(None);
    }
    if !allowed() {
        return Err(CLOSE.into());
    }
    let (document, trust, notice) = crate::migration::desktop_import(base)?.ok_or(CHANGED)?;
    let bytes = serde_json::to_vec_pretty(&document).map_err(|_| WRITE)?;
    data::validate_copy(&bytes, false)?;
    if !exists(&app, true)? {
        fs::create_dir(&app).map_err(|_| WRITE)?;
    }
    publish(&dir, |stage| {
        write_new(&stage.join(VERSION), CURRENT.as_bytes())?;
        write_new(&stage.join(PRIMARY), &bytes)?;
        if let Some(blob) = trust {
            write_new(&stage.join(TRUST), &blob)?;
            if Trust::new(stage.to_owned(), true).visible_state(&json!({}), &json!({}))
                ["trustAvailable"]
                != true
            {
                return Err("無法驗證舊版好友資料，已保留原檔。".into());
            }
        }
        if !allowed() {
            return Err(CLOSE.into());
        }
        Ok(())
    })?;
    Ok(Some((dir, notice)))
}

pub fn prepare(import_tauri: bool) -> Result<PathBuf, String> {
    prepare_in(&root()?, import_tauri, crate::external_allowed)
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut out = File::create_new(path).map_err(|_| WRITE)?;
    out.write_all(bytes)
        .and_then(|_| out.sync_all())
        .map_err(|_| WRITE)?;
    drop(out);
    if fs::read(path).map_err(|_| WRITE)? != bytes {
        return Err(WRITE.into());
    }
    Ok(())
}

fn read(dir: &Path, name: &str) -> Result<Option<Vec<u8>>, String> {
    let path = dir.join(name);
    if exists(&path, false)? {
        Ok(Some(fs::read(path).map_err(|_| ACCESS)?))
    } else if name == PRIMARY {
        Err("找不到主要資料檔，請先從備份復原，不會建立空白資料。".into())
    } else {
        Ok(None)
    }
}

fn copy_verified(
    source: &Path,
    stage: &Path,
    tauri: bool,
    allowed: &impl Fn() -> bool,
) -> Result<(), String> {
    if tauri && !allowed() {
        return Err(CLOSE.into());
    }
    let mut hashes = Vec::new();
    for name in [PRIMARY, BACKUP, TRUST] {
        let bytes = read(source, name)?;
        if let Some(bytes) = &bytes {
            if name != TRUST {
                data::validate_copy(bytes, tauri)?;
            }
            write_new(&stage.join(name), bytes)?;
        }
        hashes.push((name, bytes.as_ref().map(Sha256::digest)));
    }
    // The existing loader checks DPAPI, every device key and all peer identities.
    // mock=true disables legacy fallbacks and never opens a connection.
    let trust = Trust::new(stage.to_owned(), true);
    if trust.visible_state(&json!({}), &json!({}))["trustAvailable"] != true {
        return Err("裝置信任資料無法驗證，請使用原 Windows 帳號並檢查原檔。".into());
    }
    if tauri && !allowed() {
        return Err(CLOSE.into());
    }
    for (name, hash) in hashes {
        if read(source, name)?.as_ref().map(Sha256::digest) != hash {
            return Err(CHANGED.into());
        }
    }
    Ok(())
}

/// Write the full tree under a unique sibling first. Even an interrupted
/// import can only leave an unused staging folder, never a partial profile.
fn publish(dir: &Path, build: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
    let stage = dir.with_file_name(format!(".stage-{}", Uuid::new_v4()));
    fs::create_dir(&stage).map_err(|_| WRITE)?;
    let result = build(&stage).and_then(|()| fs::rename(&stage, dir).map_err(|_| WRITE.into()));
    if result.is_err() {
        let _ = fs::remove_dir_all(&stage);
    }
    result
}

fn prepare_in(base: &Path, import: bool, allowed: impl Fn() -> bool) -> Result<PathBuf, String> {
    let app = base.join(PREVIEW);
    if !exists(&app, true)? {
        fs::create_dir(&app).map_err(|_| WRITE)?;
    }
    let dir = app.join("data");
    if exists(&dir, true)? {
        if import {
            return Err("已有設定與統計，未重複匯入或合併舊版資料。".into());
        }
        if !exists(&dir.join(PRIMARY), false)? {
            return Err("主要資料檔遺失，請先從備份復原。".into());
        }
        for file in [BACKUP, TRUST, VERSION, "imported-tauri"] {
            exists(&dir.join(file), false)?;
        }
        // Preserve the complete prior profile before a version change.
        let version = read(&dir, VERSION)?.unwrap_or_default();
        if version != CURRENT.as_bytes() {
            let backup = app.join(format!("before-{CURRENT}-{}", Uuid::new_v4()));
            publish(&backup, |stage| {
                copy_verified(&dir, stage, false, &allowed)?;
                if let Some(marker) = read(&dir, "imported-tauri")? {
                    write_new(&stage.join("imported-tauri"), &marker)?;
                }
                write_new(&stage.join(VERSION), &version)
            })?;
            let next = dir.join(format!(".version-{}", Uuid::new_v4()));
            write_new(&next, CURRENT.as_bytes())?;
            fs::rename(next, dir.join(VERSION)).map_err(|_| WRITE)?;
        }
        return Ok(dir);
    }
    publish(&dir, |stage| {
        write_new(&stage.join(VERSION), CURRENT.as_bytes())?;
        if import {
            let old = base.join(TAURI);
            let source = old.join("data");
            if !exists(&old, true)? || !exists(&source, true)? {
                return Err("找不到舊版資料，未建立空白資料。".into());
            }
            copy_verified(&source, stage, true, &allowed)?;
            write_new(&stage.join("imported-tauri"), b"1")?;
        } else {
            let result = data::Store::new(stage.to_owned(), true).handle("data:initialize", &[]);
            if result["ok"] != true {
                return Err(WRITE.into());
            }
        }
        Ok(())
    })?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::migration;
    use serde_json::Value;
    use std::cell::Cell;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let f = Self(std::env::temp_dir().join(format!("gpui-transfer-{}", Uuid::new_v4())));
            let dir = f.source();
            fs::create_dir_all(&dir).unwrap();
            let mut store = data::Store::new(dir.clone(), true);
            let input = json!({
                "lolDrawStats":r#"{"玩家#TW":{"上路":100,"輔助":0.5}}"#,
                "lolTheme":"dark",
                "lolDiscordSync":r#"{"webhookUrl":"https://discord.com/api/webhooks/123456789012345678/synthetic_secret_for_test","enabled":true}"#
            });
            assert_eq!(store.handle("data:initialize", &[input])["ok"], true);
            assert_eq!(
                store.handle("data:save-preferences", &[json!({"closeAction":"tray"})])["ok"],
                true
            );
            let mut raw: Value =
                serde_json::from_slice(&fs::read(dir.join(PRIMARY)).unwrap()).unwrap();
            raw["migration"]["flags"] = json!({"lolFollowLobby":true,"lolAutoJoin":true});
            fs::write(dir.join(PRIMARY), raw.to_string()).unwrap();
            let trust = migration::encrypt(br#"{"version":1,"profiles":[]}"#).unwrap();
            fs::write(dir.join(TRUST), trust).unwrap();
            f
        }

        fn source(&self) -> PathBuf {
            self.0.join(TAURI).join("data")
        }

        fn target(&self) -> PathBuf {
            self.0.join(PREVIEW).join("data")
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn electron_upgrade_is_one_way_and_does_not_reuse_unreadable_secrets() {
        let f = Fixture::new();
        assert!(import_electron_in(&f.0, || true).unwrap().is_none());
        let old = f.0.join("LOL Random Tool");
        fs::rename(f.0.join(TAURI), &old).unwrap();
        let file = old.join("data").join(PRIMARY);
        let original = fs::read(&file).unwrap();
        assert!(import_electron_in(&f.0, || false).is_err());
        let (dir, notice) = import_electron_in(&f.0, || true).unwrap().unwrap();
        assert!(notice.contains("Webhook"));
        let loaded = data::Store::new(dir.clone(), true).handle("data:initialize", &[]);
        let d = &loaded["value"]["data"];
        assert_eq!(d["stats"]["玩家#TW"]["上路"], 100);
        assert_eq!(d["preferences"]["theme"], "dark");
        assert_eq!(d["preferences"]["followLobby"], false);
        assert_eq!(d["discord"]["enabled"], false);
        assert!(import_electron_in(&f.0, || true).unwrap().is_none());
        assert_eq!(fs::read(file).unwrap(), original);
    }

    #[test]
    fn one_time_import_preserves_encrypted_bytes_and_preview_owns_future_stats() {
        let f = Fixture::new();
        let snapshot =
            [PRIMARY, BACKUP, TRUST].map(|name| (name, fs::read(f.source().join(name)).unwrap()));
        let dir = prepare_in(&f.0, true, || true).unwrap();
        for (name, bytes) in snapshot {
            assert_eq!(fs::read(f.source().join(name)).unwrap(), bytes);
            assert_eq!(fs::read(dir.join(name)).unwrap(), bytes);
        }
        let mut store = data::Store::new(dir.clone(), true);
        let loaded = store.handle("data:initialize", &[]);
        assert_eq!(
            loaded["value"]["data"]["preferences"]["closeAction"],
            "tray"
        );
        assert_eq!(loaded["value"]["data"]["stats"]["玩家#TW"]["輔助"], 0.5);
        assert_eq!(loaded["value"]["data"]["discord"]["enabled"], true);
        assert!(!loaded.to_string().contains("synthetic_secret"));
        assert_eq!(
            loaded["value"]["flags"],
            json!({"lolFollowLobby":false,"lolAutoJoin":false})
        );
        assert_eq!(
            store.handle(
                "data:save-preferences",
                &[json!({"autoJoin":true,"followLobby":true,"motion":false})]
            )["ok"],
            true
        );
        let mut old = data::Store::new(f.source(), true);
        assert_eq!(old.handle("data:initialize", &[])["ok"], true);
        for (s, count) in [(&mut old, 110), (&mut store, 120)] {
            assert_eq!(
                s.handle("data:save-stats", &[json!({"玩家#TW":{"上路":count}})])["ok"],
                true
            );
        }
        assert!(prepare_in(&f.0, true, || true).is_err());
        let reopened = prepare_in(&f.0, false, || panic!("should not check old app")).unwrap();
        let loaded = data::Store::new(reopened, true).handle("data:initialize", &[]);
        assert_eq!(loaded["value"]["data"]["stats"]["玩家#TW"]["上路"], 120);
        assert_eq!(loaded["value"]["flags"]["lolAutoJoin"], true);
        assert_eq!(loaded["value"]["data"]["preferences"]["motion"], false);
    }

    #[test]
    fn paired_device_keeps_identity_and_friend_scope() {
        let f = Fixture::new();
        let payload = json!({"name":"玩家#TW","url":"ws://127.0.0.1:12345/"});
        let lobby = json!({"localPlayerId":"local","players":[
            {"name":"玩家#TW","id":"local"},{"name":"朋友#TW","id":"guest"}
        ]});
        let mut old = Trust::new(f.source(), true);
        let (identity, device) = old.prepare(&payload, &Value::Null, &lobby).unwrap();
        let key = device.unwrap().key;
        let session = json!({"identity":identity,"memberId":"one","action":"create",
            "name":"玩家#TW","deviceId":key});
        let state = json!({"connection":"connected","room":{"hostId":"one","protocol":2,"lobbySynced":true,
            "members":[{"id":"one","name":"玩家#TW","deviceId":key,"connected":true,"approved":true},
                       {"id":"two","name":"朋友#TW","deviceId":"b".repeat(64),"connected":true,"approved":true}]}});
        old.remember(&session, "two", &lobby, &state).unwrap();
        let dir = prepare_in(&f.0, true, || true).unwrap();
        let mut migrated = Trust::new(dir, true);
        let (_, device) = migrated.prepare(&payload, &Value::Null, &lobby).unwrap();
        assert_eq!(device.unwrap().key, key);
        let view = migrated.visible_state(&session, &state);
        assert_eq!(view["trustedMemberIds"], json!(["two"]));
        assert_eq!(view["trustedPeers"][0]["canAutoJoin"], false);
        assert!(!view.to_string().contains(&key));
    }

    #[test]
    fn fresh_profile_does_not_touch_old_data_and_missing_primary_is_never_reset() {
        let f = Fixture::new();
        let dir = prepare_in(&f.0, false, || false).unwrap();
        let mut store = data::Store::new(dir.clone(), false);
        let loaded = store.handle("data:initialize", &[]);
        assert_eq!(loaded["value"]["data"]["stats"], json!({}));
        assert_eq!(loaded["value"]["data"]["discord"]["enabled"], false);
        assert!(!dir.join(TRUST).exists());
        fs::remove_file(dir.join(PRIMARY)).unwrap();
        assert!(prepare_in(&f.0, false, || true).is_err());
        assert!(prepare_in(&f.0, true, || true).is_err());
        assert!(!dir.join(PRIMARY).exists());
    }

    #[test]
    fn stale_statistics_confirmation_cannot_drop_a_background_draw() {
        let f = Fixture::new();
        let dir = prepare_in(&f.0, false, || false).unwrap();
        let mut store = data::Store::new(dir, true);
        assert_eq!(store.handle("data:initialize", &[])["ok"], true);
        store
            .record(&json!([{"name":"玩家#TW","main":"上路"}]))
            .unwrap();
        for (command, value) in [
            ("data:save-stats", json!({})),
            ("data:import-stats", json!("{}")),
        ] {
            let response = store.handle(command, &[value, json!("replace"), json!({})]);
            assert_eq!(response["ok"], false);
        }
        let added = store.handle("data:remember-player", &[json!("隊友#TW")]);
        assert_eq!(added["value"]["stats"]["玩家#TW"]["上路"], 1);
        assert_eq!(added["value"]["stats"]["隊友#TW"]["上路"], 0);
    }

    #[test]
    fn corrupt_document_credentials_and_invalid_trust_leave_no_partial_profile() {
        let f = Fixture::new();
        for name in [PRIMARY, BACKUP, TRUST] {
            let file = f.source().join(name);
            let good = fs::read(&file).unwrap();
            fs::write(&file, b"broken").unwrap();
            assert!(prepare_in(&f.0, true, || true).is_err());
            assert!(!f.target().exists());
            assert_eq!(fs::read(&file).unwrap(), b"broken");
            fs::write(&file, good).unwrap();
        }
        let path = f.source().join(PRIMARY);
        let mut doc: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        doc["discord"]["destinations"][0]["encryptedWebhook"] = json!("AQID");
        fs::write(&path, doc.to_string()).unwrap();
        assert!(prepare_in(&f.0, true, || true).is_err());
        assert!(!f.target().exists());
    }

    #[test]
    fn old_process_source_change_and_failed_write_abort_before_activation() {
        let f = Fixture::new();
        assert_eq!(prepare_in(&f.0, true, || false).unwrap_err(), CLOSE);
        let checked = Cell::new(false);
        let changed = prepare_in(&f.0, true, || {
            if checked.replace(true) {
                fs::remove_file(f.source().join(TRUST)).unwrap();
            }
            true
        });
        assert_eq!(changed.unwrap_err(), CHANGED);
        assert!(publish(&f.target(), |stage| {
            write_new(&stage.join(PRIMARY), b"partial")?;
            write_new(&stage.join(PRIMARY), b"refuse overwrite")
        })
        .is_err());
        assert!(!f.target().exists());
        assert!(prepare_in(&f.0, true, || true).is_ok());
    }

    #[test]
    fn upgrade_saves_one_recoverable_snapshot_and_keeps_running_profile_independent() {
        let f = Fixture::new();
        let dir = prepare_in(&f.0, true, || true).unwrap();
        fs::write(dir.join(VERSION), b"previous").unwrap();
        for _ in 0..2 {
            assert_eq!(prepare_in(&f.0, false, || false).unwrap(), dir);
        }
        let backups: Vec<_> = fs::read_dir(f.0.join(PREVIEW))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p != &dir)
            .collect();
        assert_eq!(backups.len(), 1);
        for name in [PRIMARY, BACKUP, TRUST, "imported-tauri"] {
            assert_eq!(
                fs::read(backups[0].join(name)).unwrap(),
                fs::read(dir.join(name)).unwrap()
            );
        }
        assert_eq!(fs::read(backups[0].join(VERSION)).unwrap(), b"previous");
        let restored = data::Store::new(backups[0].clone(), true).handle("data:initialize", &[]);
        assert_eq!(restored["value"]["data"]["stats"]["玩家#TW"]["上路"], 100);
    }
}
