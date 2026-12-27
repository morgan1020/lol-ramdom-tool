use super::{valid_hash, valid_name, Device};
use crate::{migration, transport::validate_url};
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{
    pkcs8::{DecodePrivateKey, EncodePrivateKey},
    SigningKey,
};
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

const INVALID: &str = "裝置信任資料格式錯誤";
const LOAD_ERROR: &str = "無法讀取受信任裝置，已暫停自動加入並保留原檔。";
const SAVE_ERROR: &str = "受信任裝置變更未儲存，已暫停自動加入。請重新開啟後確認。";

// Match the Electron v1 document inside the encrypted envelope. Never send
// these structs to the renderer; list() returns the allowed fields only.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Peer {
    pub id: String,
    pub name: String,
    pub device_id: String,
    pub player_id: String,
    pub can_auto_join: bool,
    pub can_approve: bool,
    // Group pairing never grants access to a legacy invite-only room.
    #[serde(default)]
    pub group_pair: bool,
}

impl Peer {
    pub fn same_player(&self, player: &Value) -> bool {
        player["id"] == self.player_id && player["name"] == self.name
    }

    pub fn same_device(&self, member: &Value) -> bool {
        member["deviceId"] == self.device_id && member["name"] == self.name
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Profile {
    local_id: String,
    local_name: String,
    service_url: String,
    key: String,
    peers: Vec<Peer>,
    #[serde(default)]
    skipped: Vec<String>,
    #[serde(default)]
    revoked_pairs: Vec<String>,
}

impl Profile {
    fn matches(&self, identity: &Value) -> bool {
        identity["localId"] == self.local_id
            && identity["localName"] == self.local_name
            && identity["serviceUrl"] == self.service_url
    }

    fn signing_key(&self) -> Result<SigningKey, String> {
        let der = STANDARD.decode(&self.key).map_err(|_| INVALID)?;
        SigningKey::from_pkcs8_der(&der).map_err(|_| INVALID.into())
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Document {
    version: u32,
    profiles: Vec<Profile>,
}

impl Document {
    fn validate(&self) -> Result<(), String> {
        let mut accounts = HashSet::new();
        let mut ids = HashSet::new();
        if self.version != 1 {
            return Err(INVALID.into());
        }
        for p in &self.profiles {
            if validate_url(&p.service_url)? != p.service_url
                || !valid_name(&p.local_name)
                || p.local_id.is_empty()
                || !accounts.insert((&p.service_url, &p.local_id, &p.local_name))
                || !p
                    .skipped
                    .iter()
                    .chain(&p.revoked_pairs)
                    .all(|key| valid_hash(key))
            {
                return Err(INVALID.into());
            }
            p.signing_key()?;
            for peer in &p.peers {
                if peer.id.is_empty()
                    || !ids.insert(&peer.id)
                    || !valid_hash(&peer.device_id)
                    || peer.player_id.is_empty()
                    || !valid_name(&peer.name)
                {
                    return Err(INVALID.into());
                }
            }
        }
        Ok(())
    }

    fn load(path: &Path, mock: bool) -> Result<Self, String> {
        let (bytes, migrated) = match fs::read(path) {
            Ok(bytes) => (bytes, false),
            Err(e) if e.kind() == ErrorKind::NotFound => {
                let old = if mock || cfg!(feature = "gpui") {
                    None
                } else {
                    migration::legacy_trust(false)?
                };
                match old {
                    Some(bytes) => (bytes, true),
                    None => {
                        return Ok(Self {
                            version: 1,
                            profiles: Vec::new(),
                        })
                    }
                }
            }
            Err(_) => return Err(LOAD_ERROR.into()),
        };
        let data: Self =
            serde_json::from_slice(&migration::decrypt(&bytes)?).map_err(|_| INVALID)?;
        data.validate()?;
        if migrated {
            data.persist(path)?;
        }
        Ok(data)
    }

    fn persist(&self, path: &Path) -> Result<(), String> {
        self.validate()?;
        let bytes = migration::encrypt(&serde_json::to_vec(self).map_err(|_| INVALID)?)?;
        let directory = path.parent().ok_or(SAVE_ERROR)?;
        fs::create_dir_all(directory).map_err(|_| SAVE_ERROR)?;
        let temp = directory.join(format!("room-trust.{}.tmp", Uuid::new_v4()));
        let mut file = File::create_new(&temp).map_err(|_| SAVE_ERROR)?;
        let result = file.write_all(&bytes).and_then(|_| file.sync_all());
        drop(file);
        if result.and_then(|_| fs::rename(&temp, path)).is_err() {
            let _ = fs::remove_file(temp);
            return Err(SAVE_ERROR.into());
        }
        Ok(())
    }
}

pub(super) struct Store {
    file: PathBuf,
    data: Option<Document>,
    pub error: String,
}

impl Store {
    pub fn new(dir: PathBuf, mock: bool) -> Self {
        let file = dir.join("room-trust.bin");
        let data = Document::load(&file, mock).ok();
        let error = if data.is_some() { "" } else { LOAD_ERROR }.to_owned();
        Self { file, data, error }
    }

    pub fn available(&self) -> bool {
        self.data.is_some()
    }

    fn profile(&self, identity: &Value) -> Option<&Profile> {
        self.data
            .as_ref()?
            .profiles
            .iter()
            .find(|p| p.matches(identity))
    }

    pub fn peers(&self, identity: &Value) -> &[Peer] {
        self.profile(identity).map_or(&[], |p| p.peers.as_slice())
    }

    pub fn list(&self) -> Vec<Value> {
        let mut visible = Vec::new();
        if let Some(data) = &self.data {
            for p in &data.profiles {
                for peer in &p.peers {
                    visible.push(json!({
                        "id":peer.id, "name":peer.name, "localName":p.local_name,
                        "serviceUrl":p.service_url, "canAutoJoin":peer.can_auto_join,
                        "canApprove":peer.can_approve, "groupPair":peer.group_pair,
                    }));
                }
            }
        }
        visible
    }

    fn update<F>(&mut self, change: F) -> Result<(), String>
    where
        F: FnOnce(&mut Vec<Profile>) -> Result<(), String>,
    {
        let mut next = self.data.clone().ok_or("無法使用裝置信任")?;
        change(&mut next.profiles)?;
        if next.persist(&self.file).is_err() {
            self.data = None;
            self.error = SAVE_ERROR.into();
            return Err(self.error.clone());
        }
        self.data = Some(next);
        Ok(())
    }

    pub fn device(&mut self, identity: &Value) -> Result<Device, String> {
        if self.profile(identity).is_none() {
            let secret = SigningKey::generate(&mut OsRng);
            let der = secret.to_pkcs8_der().map_err(|_| "無法建立裝置金鑰")?;
            self.update(|profiles| {
                profiles.push(Profile {
                    local_id: identity["localId"].as_str().ok_or(INVALID)?.into(),
                    local_name: identity["localName"].as_str().ok_or(INVALID)?.into(),
                    service_url: identity["serviceUrl"].as_str().ok_or(INVALID)?.into(),
                    key: STANDARD.encode(der.as_bytes()),
                    peers: Vec::new(),
                    skipped: Vec::new(),
                    revoked_pairs: Vec::new(),
                });
                Ok(())
            })?;
        }
        Ok(Device::new(
            self.profile(identity).ok_or(INVALID)?.signing_key()?,
        ))
    }

    pub fn skipped(&self, identity: &Value, key: &str) -> bool {
        self.profile(identity)
            .is_some_and(|p| p.skipped.iter().any(|s| s == key))
    }

    pub fn skip(&mut self, identity: &Value, key: String) {
        if !self.peers(identity).iter().any(|peer| peer.can_auto_join)
            || self.skipped(identity, &key)
        {
            return;
        }
        let _ = self.update(|profiles| {
            let p = profiles
                .iter_mut()
                .find(|p| p.matches(identity))
                .ok_or(INVALID)?;
            p.skipped.insert(0, key);
            p.skipped.truncate(16);
            Ok(())
        });
    }

    pub fn remember(
        &mut self,
        identity: &Value,
        member: &Value,
        player_id: &str,
        as_host: bool,
        group_pair: bool,
    ) -> Result<(), String> {
        self.update(|profiles| {
            let p = profiles
                .iter_mut()
                .find(|p| p.matches(identity))
                .ok_or(INVALID)?;
            // A name change or a replacement device must not inherit previous permissions.
            let old = p
                .peers
                .iter()
                .find(|peer| peer.player_id == player_id && peer.same_device(member));
            let next = Peer {
                id: old.map_or_else(|| Uuid::new_v4().to_string(), |peer| peer.id.clone()),
                player_id: player_id.into(),
                name: member["name"].as_str().ok_or(INVALID)?.into(),
                device_id: member["deviceId"].as_str().ok_or(INVALID)?.into(),
                group_pair: group_pair || old.is_some_and(|peer| peer.group_pair),
                can_auto_join: (!group_pair && !as_host)
                    || old.is_some_and(|peer| peer.can_auto_join),
                can_approve: (!group_pair && as_host) || old.is_some_and(|peer| peer.can_approve),
            };
            p.peers
                .retain(|peer| peer.player_id != player_id && peer.name != next.name);
            if group_pair {
                let key = super::digest(player_id);
                p.revoked_pairs.retain(|v| *v != key);
            }
            p.peers.push(next);
            Ok(())
        })
    }

    pub fn needs_confirmation(&self, identity: &Value, player: &Value, member: &Value) -> bool {
        self.profile(identity).is_none_or(|p| {
            let key = super::digest(player["id"].as_str().unwrap_or_default());
            p.revoked_pairs.contains(&key)
                || p.peers.iter().any(|peer| {
                    (player["id"] == peer.player_id || player["name"] == peer.name)
                        && !(peer.same_player(player) && peer.same_device(member))
                })
        })
    }

    pub fn forget(&mut self, id: &str) -> Result<(), String> {
        self.update(|profiles| {
            for p in profiles {
                if let Some(index) = p.peers.iter().position(|peer| peer.id == id) {
                    let peer = p.peers.remove(index);
                    if cfg!(feature = "gpui") {
                        let key = super::digest(&peer.player_id);
                        if !p.revoked_pairs.contains(&key) {
                            p.revoked_pairs.push(key);
                        }
                    }
                    return Ok(());
                }
            }
            Err("找不到這部受信任的裝置。".into())
        })
    }
}
