use super::*;

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("lol-store-test-{}", Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn store(&self) -> Store {
        Store::new(self.0.clone(), true)
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn legacy() -> Value {
    json!({
        "lolDrawStats":r#"{"玩家#TW":{"上路":2,"輔助":0.5}}"#,
        "lolTheme":"dark", "lol-theme":null, "lolAutoApplyRoles":"true"
    })
}

#[test]
fn migrates_webview_once_and_only_discards_matching_values() {
    let f = Fixture::new();
    let mut store = f.store();
    let result = store.handle("data:initialize", &[legacy()]);
    assert_eq!(
        result["value"]["cleanupKeys"],
        json!(["lolDrawStats", "lolTheme", "lolAutoApplyRoles"])
    );
    assert_eq!(result["value"]["data"]["stats"]["玩家#TW"]["中路"], 0);
    assert_eq!(store.prefs()["autoApplyRoles"], true);
    assert_eq!(store.handle("data:save-stats", &[json!({})])["ok"], true);
    let mut changed = legacy();
    changed["lolTheme"] = json!("light");
    let restart = f.store().initialize(&changed).unwrap();
    assert_eq!(restart["data"]["stats"], json!({}));
    assert_eq!(restart["data"]["preferences"]["theme"], "dark");
    assert_eq!(
        restart["cleanupKeys"],
        json!(["lolDrawStats", "lolAutoApplyRoles"])
    );
    assert!(restart["notice"].as_str().unwrap().contains("不同的舊資料"));
    let partial = f
        .store()
        .initialize(&json!({"lolAutoApplyRoles":"true"}))
        .unwrap();
    assert_eq!(partial["cleanupKeys"], json!(["lolAutoApplyRoles"]));
}

#[test]
fn old_draw_mode_and_migrated_lobby_flags_survive_restart() {
    let f = Fixture::new();
    f.store().initialize(&legacy()).unwrap();
    let mut raw: Value = serde_json::from_str(&f.read(FILE)).unwrap();
    raw["preferences"]["drawMode"] = json!("client");
    let flags = json!({"lolAutoJoin":true,"lolFollowLobby":false});
    raw["migration"]["flags"] = flags.clone();
    fs::write(f.0.join(FILE), raw.to_string()).unwrap();
    let mut store = f.store();
    assert_eq!(store.initialize(&json!({})).unwrap()["flags"], flags);
    assert_eq!(store.prefs()["drawMode"], "random");
    for patch in [
        json!({"drawMode":"client"}),
        json!({"theme":"blue"}),
        json!({"groupAccount":"invalid"}),
        json!({"closeAction":"hide"}),
    ] {
        assert_eq!(store.handle("data:save-preferences", &[patch])["ok"], false);
    }
    assert_eq!(
        store.handle(
            "data:save-preferences",
            &[json!({"theme":"light","closeAction":"tray"})]
        )["ok"],
        true
    );
    assert!(f.read(BACKUP).contains("client"));
    assert_eq!(f.store().initialize(&json!({})).unwrap()["flags"], flags);
}

#[test]
fn encrypted_destinations_are_private_and_mock_cannot_send() {
    let f = Fixture::new();
    let mut store = f.store();
    let mut input = legacy();
    input["lolDiscordSync"] = json!(
        r#"{"webhookUrl":"https://discord.com/api/webhooks/123456789012345678/synthetic_secret_for_test","enabled":true}"#
    );
    let result = store.initialize(&input).unwrap();
    assert_eq!(result["data"]["discord"]["enabled"], true);
    let id = "123456789012345678";
    let changed = store.handle(
        "data:discord-change",
        &[
            json!("configure"),
            json!({"previousId":id,"webhookUrl":"","label":"改名"}),
        ],
    );
    assert_eq!(
        changed["value"]["discord"]["destinations"][0]["label"],
        "改名"
    );
    let rows = json!([{"name":"玩家#TW","main":"上路","secondary":"輔助"}]);
    assert!(store.send(&rows, "other").unwrap_err().contains("目的地"));
    assert!(store.send(&rows, id).unwrap_err().contains("測試環境"));
    assert!(f.read(FILE).contains("encryptedWebhook"));
    for text in [
        result.to_string(),
        changed.to_string(),
        f.read(FILE),
        f.read(BACKUP),
    ] {
        assert!(
            !text.contains("webhookUrl")
                && !text.contains("synthetic_secret")
                && !text.contains("https://discord")
        );
    }
    let mut corrupted: Value = serde_json::from_str(&f.read(FILE)).unwrap();
    corrupted["discord"]["destinations"][0]["encryptedWebhook"] = json!("QUJD");
    fs::write(f.0.join(FILE), corrupted.to_string()).unwrap();
    assert!(f.store().initialize(&json!({})).is_err());
    assert_eq!(f.read(FILE), corrupted.to_string());
}

#[test]
fn records_half_points_and_roundtrips_stats_only() {
    let f = Fixture::new();
    let mut store = f.store();
    store.initialize(&legacy()).unwrap();
    let counts = store
        .record(&json!([{"name":"玩家#TW","main":"上路","secondary":"輔助"}]))
        .unwrap();
    assert_eq!(counts["玩家#TW"]["上路"], 3);
    assert_eq!(counts["玩家#TW"]["輔助"], 1);
    let response = store.export_task().unwrap()();
    assert_eq!(response["value"]["canceled"], false);
    let path = fs::read_dir(&f.0)
        .unwrap()
        .flatten()
        .find(|f| f.file_name().to_string_lossy().starts_with("lol-stats-"))
        .unwrap()
        .path();
    let backup = fs::read_to_string(path).unwrap();
    assert!(
        !backup.contains("discord")
            && !backup.contains("preferences")
            && !backup.contains("Webhook")
    );
    let merge = store.handle(
        "data:import-stats",
        &[json!("\u{feff}{\"format\":{\"輔助\":0.5}}"), json!("merge")],
    );
    assert_eq!(merge["value"]["stats"]["format"]["輔助"], 0.5);
    assert_eq!(merge["value"]["stats"]["玩家#TW"]["上路"], 3);
    let replace = store.handle("data:import-stats", &[json!(backup), json!("replace")]);
    assert_eq!(replace["value"]["stats"], counts);
}

#[test]
fn rejects_invalid_data_without_replacing_the_file() {
    let f = Fixture::new();
    let mut store = f.store();
    store.initialize(&legacy()).unwrap();
    let original = f.read(FILE);
    for input in [
        json!({"A":{"上路":-1}}),
        json!({"A":{"中路":0.3}}),
        json!({"A":{"中路":1_000_000_001}}),
        json!({"A":{"未知":1}}),
        json!({"constructor":{}}),
        json!({"format":"lol-random-tool.stats","stats":{},"version":2}),
        json!({" A":{}}),
        json!({"A":null}),
        json!({"A":{"輔助":true}}),
    ] {
        assert_eq!(
            store.handle(
                "data:import-stats",
                &[json!(input.to_string()), json!("replace")]
            )["ok"],
            false
        );
    }
    assert!(store.record(&json!([{"name":"A","main":"??"}])).is_err());
    assert!(stats::import(&json!({}), &" ".repeat(stats::MAX_BYTES + 1), "merge").is_err());
    assert_eq!(f.read(FILE), original);
}

#[test]
fn corrupt_or_missing_primary_and_external_changes_are_never_overwritten() {
    let f = Fixture::new();
    let mut store = f.store();
    store.initialize(&legacy()).unwrap();
    store.dispatch("data:save-stats", &[json!({})]).unwrap();
    let backup = f.read(BACKUP);
    fs::write(f.0.join(FILE), "broken").unwrap();
    assert!(f.store().initialize(&legacy()).is_err());
    assert!(store
        .dispatch("data:save-stats", &[json!({"A":{}})])
        .is_err());
    assert_eq!(f.read(FILE), "broken");
    fs::remove_file(f.0.join(FILE)).unwrap();
    assert!(f
        .store()
        .initialize(&legacy())
        .unwrap_err()
        .contains("備份仍存在"));
    assert_eq!(f.read(BACKUP), backup);
    assert!(!f.0.join(FILE).exists());
}

#[test]
fn electron_metadata_does_not_authorize_preview_cleanup() {
    let f = Fixture::new();
    f.store().initialize(&legacy()).unwrap();
    let mut raw: Value = serde_json::from_str(&f.read(FILE)).unwrap();
    raw["migration"]["flags"] = json!({"lolAutoJoin":false,"lolFollowLobby":false});
    fs::write(f.0.join(FILE), raw.to_string()).unwrap();
    let first = f.store().initialize(&legacy()).unwrap();
    assert_eq!(first["cleanupKeys"], json!([]));
    assert!(first["notice"].as_str().unwrap().contains("已保留"));
    raw["discord"] = json!("broken-settings");
    fs::write(f.0.join(FILE), raw.to_string()).unwrap();
    assert!(f.store().initialize(&legacy()).is_err());
    assert_eq!(f.read(FILE), raw.to_string());
}

#[test]
fn interrupted_backup_leaves_primary_intact_and_retry_works() {
    let f = Fixture::new();
    let mut store = f.store();
    store.initialize(&legacy()).unwrap();
    let first = f.read(FILE);
    fs::create_dir(f.0.join(BACKUP)).unwrap();
    assert!(store.dispatch("data:save-stats", &[json!({})]).is_err());
    assert_eq!(f.read(FILE), first);
    assert!(!fs::read_dir(&f.0)
        .unwrap()
        .flatten()
        .any(|p| p.path().extension().is_some_and(|ext| ext == "tmp")));
    fs::remove_dir(f.0.join(BACKUP)).unwrap();
    let data = store.dispatch("data:save-stats", &[json!({})]).unwrap();
    assert_eq!(data["revision"], 2);
    assert_eq!(f.read(BACKUP), first);
}
