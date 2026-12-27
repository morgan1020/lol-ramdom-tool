//! Read-only release discovery. Downloads always go through the user's browser.
use crate::{send, AppHandle};
use chrono::Local;
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const API: &str = "https://api.github.com/repos/morgan1020/lol-ramdom-tool/releases?per_page=100";
const RELEASES: &str = "https://github.com/morgan1020/lol-ramdom-tool/releases";
const MAX_BODY: u64 = 4 * 1024 * 1024;

#[derive(Deserialize)]
struct Record {
    tag_name: String,
    prerelease: bool,
    draft: bool,
    body: Option<String>,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    state: String,
    browser_download_url: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Offer {
    pub tag: String,
    pub notes: String,
    setup: bool,
    portable: bool,
}
fn eligible(current: &Version, tag: &str, pre: bool) -> Option<Version> {
    let v = Version::parse(tag.strip_prefix('v')?).ok()?;
    if v.cmp_precedence(current).is_le() || !v.build.is_empty() {
        return None;
    }
    if !v.pre.is_empty() && !v.pre.as_str().starts_with("beta.") {
        return None;
    }
    if current.pre.is_empty() && (pre || !v.pre.is_empty()) {
        return None;
    }
    Some(v)
}
fn download(tag: &str, portable: bool) -> String {
    let v = &tag[1..];
    let file = if portable {
        format!("LOL-Random-Tool-{v}-Windows-x64.zip")
    } else {
        format!("LOL-Random-Tool-{v}-Windows-Setup.exe")
    };
    format!("{RELEASES}/download/{tag}/{file}")
}
pub fn current_label() -> String {
    version_label(CURRENT)
}
fn version_label(raw: &str) -> String {
    let raw = raw.trim_start_matches('v');
    let (number, beta) = raw
        .split_once("-beta.")
        .map_or((raw, None), |(v, n)| (v, Some(n)));
    let short = number.strip_suffix(".0").unwrap_or(number);
    match beta {
        Some(n) => format!("{short} Beta {n}"),
        None => short.to_owned(),
    }
}
impl Offer {
    pub fn label(&self) -> String {
        version_label(&self.tag)
    }

    pub fn has(&self, portable: bool) -> bool {
        if portable {
            self.portable
        } else {
            self.setup
        }
    }
    pub fn url(&self, portable: Option<bool>) -> String {
        match portable {
            Some(kind) if self.has(kind) => download(&self.tag, kind),
            _ => format!("{RELEASES}/tag/{}", self.tag),
        }
    }
}
fn select(current: &Version, items: Vec<Record>) -> Option<Offer> {
    items
        .into_iter()
        .filter(|r| !r.draft)
        .filter_map(|r| Some((eligible(current, &r.tag_name, r.prerelease)?, r)))
        .max_by(|a, b| a.0.cmp_precedence(&b.0))
        .map(|(_, r)| {
            let has = |kind| {
                let url = download(&r.tag_name, kind);
                r.assets.iter().any(|a| {
                    a.state == "uploaded"
                        && a.browser_download_url == url
                        && url.rsplit('/').next() == Some(a.name.as_str())
                })
            };
            let notes = r
                .body
                .as_deref()
                .unwrap_or_default()
                .lines()
                .map(|line| line.trim().trim_start_matches('#').trim())
                .filter(|line| !line.is_empty() && !line.starts_with("英雄聯盟抽籤工具 v"))
                .take(12)
                .collect::<Vec<_>>()
                .join("\n");
            Offer {
                setup: has(false),
                portable: has(true),
                tag: r.tag_name,
                notes: notes.chars().take(650).collect(),
            }
        })
}
fn fetch() -> Result<Option<Offer>, ()> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("LOL-Random-Tool/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|_| ())?;
    let response = client
        .get(API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|_| ())?;
    if !response.status().is_success() {
        return Err(());
    }
    let mut bytes = vec![];
    response
        .take(MAX_BODY + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ())?;
    if bytes.len() as u64 > MAX_BODY {
        return Err(());
    }
    let items = serde_json::from_slice(&bytes).map_err(|_| ())?;
    Ok(select(&Version::parse(CURRENT).unwrap(), items))
}

#[derive(Default, Serialize, Deserialize)]
struct Cache {
    version: String,
    day: String,
    failed: bool,
    offer: Option<Offer>,
}
impl Cache {
    fn load(path: &Path) -> Self {
        let Ok(bytes) = fs::read(path) else {
            return Self::default();
        };
        let Ok(cache) = serde_json::from_slice::<Self>(&bytes) else {
            return Self::default();
        };
        if cache.version != CURRENT
            || cache.offer.as_ref().is_some_and(|o| {
                eligible(&Version::parse(CURRENT).unwrap(), &o.tag, false).is_none()
            })
        {
            return Self::default();
        }
        cache
    }
    fn save(&self, path: &Path) {
        let tmp = path.with_file_name(format!(".update-{}", uuid::Uuid::new_v4()));
        if let Ok(bytes) = serde_json::to_vec(self) {
            if fs::write(&tmp, bytes)
                .and_then(|_| fs::rename(&tmp, path))
                .is_err()
            {
                let _ = fs::remove_file(tmp);
            }
        }
    }
}
pub struct Updates {
    path: PathBuf,
    cache: Cache,
    pub busy: bool,
    next: Instant,
}
impl Updates {
    pub fn new(path: PathBuf) -> Self {
        Self {
            cache: Cache::load(&path),
            path,
            busy: false,
            next: Instant::now(),
        }
    }
    pub fn offer(&self) -> Option<&Offer> {
        self.cache.offer.as_ref()
    }
    pub fn status(&self) -> String {
        if self.busy {
            return "正在檢查更新…".into();
        }
        if self.cache.failed {
            return if self.offer().is_some() {
                "檢查失敗，以下是上次找到的版本。"
            } else {
                "暫時無法檢查，請稍後再試。"
            }
            .into();
        }
        if let Some(o) = self.offer() {
            return format!("有新版本 {}", o.label());
        }
        if self.cache.day.is_empty() {
            return "尚未檢查更新".into();
        }
        format!("{} 檢查時已是最新版本", self.cache.day)
    }
    pub fn auto(&mut self, app: &AppHandle) {
        if cfg!(any(test, feature = "smoke")) || Instant::now() < self.next {
            return;
        }
        self.next = Instant::now() + Duration::from_secs(60);
        self.start(app, false)
    }
    pub fn start(&mut self, app: &AppHandle, manual: bool) {
        let day = Local::now().format("%Y-%m-%d").to_string();
        if self.busy || (!manual && self.cache.day == day) {
            return;
        }
        self.busy = true;
        self.cache.version = CURRENT.into();
        self.cache.day = day;
        // Count even an interrupted/offline startup, so repeated launches do not poll.
        self.cache.failed = true;
        self.cache.save(&self.path);
        let app = app.clone();
        std::thread::spawn(move || {
            let result = if cfg!(any(test, feature = "smoke")) {
                Err(())
            } else {
                fetch()
            };
            send(
                &app,
                "update:result",
                match result {
                    Ok(offer) => json!({"ok":true,"offer":offer}),
                    Err(_) => json!({"ok":false}),
                },
            );
        });
    }
    pub fn finish(&mut self, v: &Value) {
        self.busy = false;
        self.cache.failed = v["ok"] != true;
        if !self.cache.failed {
            self.cache.offer = serde_json::from_value(v["offer"].clone()).ok();
        }
        self.cache.save(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn item(tag: &str, pre: bool) -> Record {
        Record {
            tag_name: tag.into(),
            draft: false,
            prerelease: pre,
            body: Some("## 修正項目\n卡片更新".into()),
            assets: vec![],
        }
    }
    fn releases() -> Vec<Record> {
        let mut draft = item("v3.0.0", false);
        draft.draft = true;
        vec![
            draft,
            item("v1.6.0-beta.10", true),
            item("v1.6.0-beta.3", true),
            item("v1.5.9", false),
            item("v1.6.1", true),
            item("v2.0.0-alpha.1", true),
            item("invalid", false),
        ]
    }
    #[test]
    fn display_version_keeps_patches_and_beta_numbers() {
        assert_eq!(version_label("v1.6.0-beta.2"), "1.6 Beta 2");
        assert_eq!(version_label("1.6.1-beta.10"), "1.6.1 Beta 10");
        assert_eq!(version_label("v2.0.0"), "2.0");
        assert_eq!(version_label("1.6.1"), "1.6.1");
    }
    #[test]
    fn channel_and_semver() {
        let beta = Version::parse("1.6.0-beta.2").unwrap();
        let stable = Version::parse("1.5.8").unwrap();
        assert_eq!(select(&stable, releases()).unwrap().tag, "v1.5.9");
        assert_eq!(
            select(
                &beta,
                vec![item("v1.6.0-beta.3", true), item("v1.6.0-beta.10", true)]
            )
            .unwrap()
            .tag,
            "v1.6.0-beta.10"
        );
        assert_eq!(
            select(&beta, vec![item("v1.6.0", false)]).unwrap().tag,
            "v1.6.0"
        );
        assert!(select(
            &beta,
            vec![item("v1.6.0-beta.2", true), item("v1.6.0-beta.1", true)]
        )
        .is_none());
        assert!(select(&stable, vec![item("v1.6.0-beta.3", false)]).is_none());
    }
    #[test]
    fn download_is_only_a_published_asset_from_our_repository() {
        let tag = "v1.7.0-beta.1";
        let mut r = item(tag, true);
        for kind in [true, false] {
            let url = download(tag, kind);
            r.assets.push(Asset {
                name: url.rsplit('/').next().unwrap().into(),
                state: "uploaded".into(),
                browser_download_url: url,
            });
        }
        r.assets[1].browser_download_url = "https://example.invalid/setup".into();
        let o = select(&Version::parse("1.6.0-beta.2").unwrap(), vec![r]).unwrap();
        assert!(!o.has(false));
        assert!(o.has(true));
        assert!(o.notes.contains("卡片更新"));
        assert_eq!(o.url(Some(false)), format!("{RELEASES}/tag/{tag}"));
        assert_eq!(
            o.url(Some(true)),
            format!("{RELEASES}/download/{tag}/LOL-Random-Tool-1.7.0-beta.1-Windows-x64.zip")
        );
    }
    #[test]
    fn daily_retry_and_offline_cache() {
        let path = std::env::temp_dir().join(format!("gpui-update-{}", uuid::Uuid::new_v4()));
        let (events, inbox) = async_channel::unbounded();
        let (tx, _rx) = std::sync::mpsc::channel();
        let app = AppHandle { events, tx };
        let mut u = Updates::new(path.clone());
        u.start(&app, false);
        u.start(&app, true);
        assert!(u.busy);
        let (_, offline) = inbox.recv_blocking().unwrap();
        assert!(inbox.is_empty());
        u.finish(&offline);
        assert!(u.status().contains("無法檢查"));
        let mut u = Updates::new(path.clone());
        u.start(&app, false);
        assert!(!u.busy);
        u.start(&app, true);
        assert!(u.busy);
        let _ = inbox.recv_blocking().unwrap();
        u.finish(&json!({"ok":true,"offer":{"tag":"v99.0.0","notes":"測試","setup":true,"portable":false}}));
        let mut u = Updates::new(path.clone());
        assert!(u.offer().unwrap().has(false));
        u.cache.day = "2000-01-01".into();
        u.start(&app, false);
        assert!(u.busy);
        u.finish(&inbox.recv_blocking().unwrap().1);
        assert!(u.offer().is_some());
        u.finish(&json!({"ok":true,"offer":null}));
        assert!(u.offer().is_none());
        fs::write(&path, b"corrupt").unwrap();
        assert_eq!(Updates::new(path.clone()).cache.day, "");
        fs::remove_file(path).unwrap();
    }
    #[test]
    #[ignore = "explicit public GitHub API check"]
    fn public_releases() {
        let offer = fetch().expect("read GitHub releases");
        println!("Current {CURRENT}, available {:?}", offer.map(|v| v.tag));
    }
}
