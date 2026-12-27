use super::*;
use uuid::Uuid;

struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        // Only this test's newly created directory is ever held in Fixture.
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn fixture() -> Fixture {
    let root = std::env::temp_dir().join(format!("lol-migration-{}", Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    let dir = root.join(PROFILES[0]).join("data");
    fs::create_dir_all(&dir).unwrap();
    let data = json!({
        "schemaVersion":1, "migration":{}, "stats":{"玩家":{"上路":2}},
        "discord":{"enabled":true, "activeDestinationId":"1", "destinations":[
            {"id":"1","label":"測試","encryptedWebhook":"synthetic"},
            {"id":"2","label":"備用","encryptedWebhook":"synthetic"}
        ]}
    })
    .to_string();
    let trust = b"synthetic-safe-storage";
    fs::write(dir.join("application-data.json"), &data).unwrap();
    fs::write(dir.join("room-trust.bin"), trust).unwrap();
    let storage = root.join(PROFILES[0]).join("Local Storage/leveldb");
    fs::create_dir_all(&storage).unwrap();
    fs::write(storage.join("CURRENT"), b"synthetic").unwrap();
    let handoff = json!({
        "format":"lol-draw-transfer-v1", "profile":PROFILES[0],
        "dataHash":format!("{:x}",Sha256::digest(&data)),
        "trustHash":format!("{:x}",Sha256::digest(trust)),
        "trust":{"version":1,"profiles":[]},
        "hooks":{"2":"synthetic-hook"},
        "storageHashes":{"CURRENT":format!("{:x}", Sha256::digest(b"synthetic"))},
        "flags":{"lolFollowLobby":true,"lolAutoJoin":false}
    });
    fs::create_dir_all(root.join(BRIDGE).parent().unwrap()).unwrap();
    fs::write(
        root.join(BRIDGE),
        encrypt(handoff.to_string().as_bytes()).unwrap(),
    )
    .unwrap();
    Fixture(root)
}

#[test]
fn same_user_copy_preserves_source_and_never_redirects_a_missing_hook() {
    let root = fixture();
    let source = root.0.join(PROFILES[0]).join("data/application-data.json");
    let old = fs::read(&source).unwrap();
    let snapshot = read(&root.0).unwrap().unwrap();
    assert!(snapshot.trust().is_some());
    let (data, notice) = snapshot.into_data().unwrap();
    assert_eq!(data["stats"]["玩家"]["上路"], 2);
    assert_eq!(data["migration"]["flags"]["lolFollowLobby"], true);
    assert_eq!(data["discord"]["enabled"], false);
    assert_eq!(data["discord"]["activeDestinationId"], "");
    assert_eq!(data["discord"]["destinations"][0]["id"], "2");
    assert!(!data.to_string().contains("synthetic-hook"));
    assert!(notice.contains("Discord"));
    assert_eq!(fs::read(source).unwrap(), old);
    assert!(legacy(true).unwrap().is_none());
    assert!(legacy_trust(true).unwrap().is_none());
}

#[test]
fn stale_trust_and_unreadable_handoff_do_not_reenable_automation() {
    let root = fixture();
    let dir = root.0.join(PROFILES[0]).join("data");
    fs::write(dir.join("room-trust.bin"), b"revoked").unwrap();
    assert!(read(&root.0).unwrap().unwrap().trust().is_none());
    fs::write(
        root.0
            .join(PROFILES[0])
            .join("Local Storage/leveldb/000004.log"),
        b"new flags",
    )
    .unwrap();
    let (changed, _) = read(&root.0).unwrap().unwrap().into_data().unwrap();
    assert_eq!(changed["migration"]["flags"]["lolFollowLobby"], false);
    assert_eq!(changed["discord"]["destinations"][0]["id"], "2");
    fs::write(root.0.join(BRIDGE), b"not-dpapi").unwrap();
    let (data, notice) = read(&root.0).unwrap().unwrap().into_data().unwrap();
    assert_eq!(data["migration"]["flags"]["lolFollowLobby"], false);
    assert_eq!(data["discord"]["destinations"], json!([]));
    assert!(notice.contains("重新配對"));
    fs::rename(
        dir.join("application-data.json"),
        dir.join("application-data.json.bak"),
    )
    .unwrap();
    assert!(read(&root.0).is_err());
}

#[test]
#[ignore = "run node scripts/migration-smoke.js --rust to create the disposable Electron fixture"]
fn electron_handoff() {
    let root = PathBuf::from(std::env::var_os("LOL_SYNTHETIC_HANDOFF").unwrap());
    assert_eq!(
        fs::read(root.join("isolated-migration-fixture")).unwrap(),
        b"synthetic"
    );
    let snapshot = read(&root).unwrap().unwrap();
    assert_eq!(
        snapshot.trust().unwrap()["profiles"][0]["localId"],
        "synthetic-id"
    );
    let (doc, _) = snapshot.into_data().unwrap();
    assert_eq!(doc["stats"]["測試#TW"]["上路"], 2);
    assert_eq!(doc["migration"]["flags"]["lolFollowLobby"], true);
    assert_eq!(doc["migration"]["flags"]["lolAutoJoin"], false);
    let protected = doc["discord"]["destinations"][0]["encryptedWebhook"]
        .as_str()
        .unwrap();
    let bytes = STANDARD.decode(protected).unwrap();
    assert!(decrypt(&bytes)
        .unwrap()
        .ends_with(b"synthetic_migration_secret"));
}
