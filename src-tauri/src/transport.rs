//! One socket per room actor. The actor serializes commands, so there is at
//! most one in-flight request. Only the initial handshake may be replayed.
mod snapshot;
#[cfg(test)]
mod tests;

use crate::trust::Device;
use rand::{rngs::OsRng, RngCore};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    io::{ErrorKind, Read},
    net::TcpStream,
    time::{Duration, Instant},
};
use tungstenite::{
    client::IntoClientRequest, client_tls_with_config, protocol::WebSocketConfig,
    stream::MaybeTlsStream, Message, WebSocket,
};
use url::Url;

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;
type Reply = Result<Value, String>;
const REQUEST: Duration = Duration::from_secs(8);
const PING: Duration = Duration::from_secs(25);
const PONG: Duration = Duration::from_secs(10);
const NO_LINK: &str = "房間尚未連線，請稍後再試";
const INVALID: &str = "房間狀態格式錯誤";
const DROPPED: &str = "房間連線中斷，操作不會自動重送，請確認結果";
const TIMEOUT: &str = "操作逾時，結果可能已生效，請確認房間狀態；不會自動重送";
const UNREACHABLE: &str = "無法連線同步服務，請確認服務已啟動";

// A reconnect or a handshake may run long after the actor accepted a
// request. Check again at the network boundary before acting on its behalf.
#[cfg(feature = "gpui")]
fn check_owner() -> Result<(), String> {
    if cfg!(any(test, feature = "smoke")) || crate::external_allowed() {
        Ok(())
    } else {
        Err("無法確認舊版已結束，已暫停房間連線。".into())
    }
}

fn select(input: &Value, keys: &[&str]) -> Value {
    let mut out = json!({});
    for &key in keys {
        if let Some(value) = input.get(key) {
            out[key] = value.clone()
        }
    }
    out
}

fn is_id(s: &str) -> bool {
    (1..=128).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub(crate) fn is_name(s: &str) -> bool {
    s.encode_utf16().count() <= 200
        && !s.bytes().any(|b| b < 32 || b == 127)
        && s.split_once('#').is_some_and(|(name, tag)| {
            !tag.contains('#') && [name, tag].iter().all(|&p| !p.is_empty() && p.trim() == p)
        })
}

fn hex_key(v: &Value) -> bool {
    v.as_str().is_some_and(|s| {
        s.len() == 64
            && s.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    })
}

fn cloud_id(code: &str) -> bool {
    code.len() == 10
        && code
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_lowercase())
}

fn random_hex<const N: usize>() -> String {
    let mut bytes = [0u8; N];
    OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn public_error(message: &Value) -> String {
    match message.as_str() {
        Some(s) if s.encode_utf16().count() <= 200 => {
            s.chars().filter(|c| !c.is_ascii_control()).collect()
        }
        _ => "房間操作失敗，請確認連線與房間狀態".into(),
    }
}

pub fn validate_url(url: &str) -> Result<String, String> {
    let invalid = "請輸入有效的同步服務網址";
    if url.encode_utf16().count() > 2048 || url.bytes().any(|b| b < 32 || b == 127) {
        return Err(invalid.into());
    }
    let mut parsed = Url::parse(url).map_err(|_| invalid)?;
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || !(parsed.scheme() == "wss"
            || parsed.scheme() == "ws"
                && matches!(parsed.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")))
    {
        return Err(
            "同步服務需使用 wss；只有本機 localhost 可使用 ws，網址不可包含帳密、查詢或片段".into(),
        );
    }
    if parsed.path() == "/rooms/" {
        parsed.set_path("/rooms")
    }
    Ok(parsed.into())
}

pub fn team_key(names: &Value) -> Option<String> {
    let players = names.as_array()?;
    if !(2..=5).contains(&players.len()) {
        return None;
    }
    let mut normalized = Vec::new();
    for player in players {
        let name = player.as_str()?.trim();
        if !is_name(name) {
            return None;
        }
        normalized.push(name.to_lowercase());
    }
    // JavaScript Array.sort uses UTF-16 code units, including for astral names.
    normalized.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    normalized.dedup();
    if normalized.len() != players.len() {
        return None;
    }
    Some(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&normalized).ok()?)
    ))
}

pub fn discover(url: &str, names: &Value) -> Reply {
    #[cfg(feature = "gpui")]
    check_owner()?;
    let Some(key) = team_key(names) else {
        return Ok(json!({"status":"missing"}));
    };
    let failed = "無法查詢目前隊伍";
    let invalid = "找房回應格式錯誤";
    let mut endpoint = Url::parse(&validate_url(url)?).map_err(|_| failed)?;
    endpoint
        .set_scheme(if endpoint.scheme() == "wss" {
            "https"
        } else {
            "http"
        })
        .map_err(|_| failed)?;
    endpoint.set_path(&format!("{}/lookup", endpoint.path().trim_end_matches('/')));
    let response = reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|_| failed)?
        .post(endpoint)
        .body(key.clone())
        .send()
        .map_err(|_| failed)?;
    if !response.status().is_success() {
        return Err(failed.into());
    }
    let mut raw = Vec::new();
    response
        .take(8193)
        .read_to_end(&mut raw)
        .map_err(|_| failed)?;
    if raw.len() > 8192 {
        return Err(invalid.into());
    }
    let reply: Value = serde_json::from_slice(&raw).map_err(|_| invalid)?;
    match reply["status"].as_str() {
        Some("found") if reply["roomId"].as_str().is_some_and(cloud_id) => {
            let mut out = json!({"status":"found","roomId":reply["roomId"],"teamKey":key});
            if hex_key(&reply["hostTag"]) {
                out["hostTag"] = reply["hostTag"].clone()
            }
            Ok(out)
        }
        Some("missing" | "ambiguous") => Ok(select(&reply, &["status"])),
        _ => Err(invalid.into()),
    }
}

fn command_fields(cmd: &Value) -> Reply {
    let keys: &[&str] = match cmd["type"].as_str() {
        Some("transfer" | "approve") => &["type", "memberId", "revision"],
        Some("remove") => &["type", "memberId"],
        Some("sync-lobby") => &["type", "names"],
        Some("draw-settings") => &["type", "revision", "drawMode", "preferences"],
        Some("draw") => &["type", "revision"],
        Some("report-apply") => &["type", "resultId", "status"],
        Some("leave" | "close") => &["type"],
        _ => return Err("不支援的房間操作".into()),
    };
    Ok(select(cmd, keys))
}

struct Admission {
    base: String,
    endpoint: Url,
    handshake: Value,
    device: Option<Device>,
}

impl Admission {
    fn prepare(options: &Value, device: Option<Device>) -> Result<Self, String> {
        let base = validate_url(options["url"].as_str().unwrap_or_default())?;
        let mut endpoint = Url::parse(&base).map_err(|_| UNREACHABLE)?;
        let action = options["action"].as_str().unwrap_or_default();
        if !matches!(action, "join" | "create") {
            return Err("請選擇建立或加入房間".into());
        }
        let name = options["name"].as_str().unwrap_or_default().trim();
        if !is_name(name) {
            return Err("請輸入完整 Riot ID".into());
        }
        let mut handshake = json!({"type":action,"name":name,"handshakeToken":random_hex::<32>()});
        if !options["teamKey"].is_null() {
            if action != "join" || !hex_key(&options["teamKey"]) {
                return Err("找房資料格式錯誤".into());
            }
            handshake["teamKey"] = options["teamKey"].clone();
        }
        if !options["expectedHost"].is_null() {
            if device.is_none()
                || handshake["teamKey"].is_null()
                || !hex_key(&options["expectedHost"])
            {
                return Err("無法確認主持人裝置".into());
            }
            handshake["expectedHost"] = options["expectedHost"].clone();
        }
        let mut code = options["roomId"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_ascii_uppercase();
        let group = !options["group"].is_null();
        if group {
            let key = &options["group"];
            if !hex_key(key)
                || device.is_none()
                || code != key.as_str().unwrap()[..10].to_ascii_uppercase()
            {
                return Err("同步群組驗證失敗".into());
            }
            handshake["group"] = key.clone();
        }
        if action == "join"
            && (!(6..=16).contains(&code.len()) || !code.bytes().all(|b| b.is_ascii_alphanumeric()))
        {
            return Err("請輸入有效房間代碼".into());
        }
        let cloud = endpoint.path() == "/rooms";
        if cloud {
            if action == "create" && !group {
                code = random_hex::<5>().to_ascii_uppercase()
            }
            if !cloud_id(&code) {
                return Err("雲端房間代碼需為 10 位十六進位字元".into());
            }
            endpoint.set_path(&format!("/rooms/{code}"));
        }
        if cloud || group || action == "join" {
            handshake["roomId"] = json!(code)
        }
        Ok(Self {
            base,
            endpoint,
            handshake,
            device,
        })
    }
}

fn dial(endpoint: &Url, admission: Option<&str>) -> Result<Socket, String> {
    let mut request = endpoint
        .as_str()
        .into_client_request()
        .map_err(|_| UNREACHABLE)?;
    if let Some(token) = admission {
        request.headers_mut().insert(
            "Authorization",
            format!("RoomResume {token}")
                .parse()
                .map_err(|_| UNREACHABLE)?,
        );
    }
    let start = Instant::now();
    let addrs = endpoint.socket_addrs(|| None).map_err(|_| UNREACHABLE)?;
    let tcp = addrs
        .into_iter()
        .find_map(|addr| {
            if endpoint.scheme() == "ws" && !addr.ip().is_loopback() {
                return None;
            }
            TcpStream::connect_timeout(&addr, REQUEST.checked_sub(start.elapsed())?).ok()
        })
        .ok_or(UNREACHABLE)?;
    tcp.set_nodelay(true).map_err(|_| UNREACHABLE)?;
    tcp.set_read_timeout(Some(REQUEST))
        .map_err(|_| UNREACHABLE)?;
    tcp.set_write_timeout(Some(REQUEST))
        .map_err(|_| UNREACHABLE)?;
    let config = WebSocketConfig::default()
        .read_buffer_size(8192)
        .write_buffer_size(8192)
        .max_message_size(Some(65536))
        .max_frame_size(Some(65536));
    // No redirect handling: never forward the cloud resume header to another host.
    let (socket, _) =
        client_tls_with_config(request, tcp, Some(config), None).map_err(|_| UNREACHABLE)?;
    let stream = match socket.get_ref() {
        MaybeTlsStream::Plain(s) => s,
        MaybeTlsStream::NativeTls(s) => s.get_ref(),
        _ => return Err(UNREACHABLE.into()),
    };
    stream.set_nonblocking(true).map_err(|_| UNREACHABLE)?;
    Ok(socket)
}

pub struct Client {
    socket: Option<Socket>,
    endpoint: Option<Url>,
    token: Option<String>,
    expected: Option<String>,
    protocol2: bool,
    admission: bool,
    device: Option<Device>,
    state: Value,
    changes: Vec<Value>,
    removed: bool,
    sequence: u64,
    attempts: u8,
    reconnect: Option<Instant>,
    ping: Instant,
    deadline: Option<Instant>,
}

enum Incoming {
    Idle,
    Event,
    Ack(Value),
}

enum OpenError {
    Network(String),
    Rejected(String),
}

impl From<String> for OpenError {
    fn from(message: String) -> Self {
        Self::Rejected(message)
    }
}
impl From<&str> for OpenError {
    fn from(message: &str) -> Self {
        Self::Rejected(message.into())
    }
}
impl OpenError {
    fn message(self) -> String {
        match self {
            Self::Network(msg) | Self::Rejected(msg) => msg,
        }
    }
}

impl Client {
    pub fn new() -> Self {
        Self {
            socket: None,
            endpoint: None,
            token: None,
            expected: None,
            protocol2: false,
            admission: false,
            device: None,
            state: json!({"connection":"disconnected","room":null,"memberId":null,"serviceUrl":"","error":""}),
            changes: Vec::new(),
            removed: false,
            sequence: 0,
            attempts: 0,
            reconnect: None,
            ping: Instant::now() + PING,
            deadline: None,
        }
    }

    pub fn state(&self) -> Value {
        self.state.clone()
    }
    pub fn take_states(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.changes)
    }
    pub fn take_removed(&mut self) -> bool {
        std::mem::take(&mut self.removed)
    }
    pub fn resume_due(&self) -> bool {
        self.reconnect.is_some_and(|d| Instant::now() >= d)
    }

    pub fn disconnect(&mut self) {
        if let Some(mut socket) = self.socket.take() {
            let _ = socket.close(None);
        }
        let mut fresh = Self::new();
        fresh.state["serviceUrl"] = self.state["serviceUrl"].take();
        *self = fresh;
    }

    fn accept(&mut self, raw: &Value) -> Reply {
        let clean = snapshot::validate(raw).ok_or(INVALID)?;
        if self
            .expected
            .as_ref()
            .is_some_and(|id| clean["roomId"] != *id)
            || self.protocol2 && clean["protocol"] != 2
        {
            return Err("同步服務回傳不同房間，已中止連線".into());
        }
        let old = &mut self.state["room"];
        if old["roomId"] == clean["roomId"] {
            let previous = old["revision"].as_u64().unwrap_or(0);
            let revision = clean["revision"].as_u64().unwrap_or(0);
            if previous > revision {
                return Ok(clean);
            }
            if previous == revision {
                if old["result"].is_null()
                    || old["result"]["archived"] == true
                    || old["result"]["id"] != clean["result"]["id"]
                    || old["applyRevision"].as_u64().unwrap_or(0)
                        >= clean["applyRevision"].as_u64().unwrap_or(0)
                {
                    return Ok(clean);
                }
                old["applyRevision"] = clean["applyRevision"].clone();
                old["applyStatus"] = clean["applyStatus"].clone();
            } else {
                *old = clean.clone()
            }
        } else {
            *old = clean.clone()
        }
        if self.state["connection"] == "connected" {
            if self.changes.len() >= 128 {
                return Err("同步服務更新過於頻繁".into());
            }
            self.changes.push(self.state());
        }
        Ok(clean)
    }

    fn read(&mut self, request: Option<u64>) -> Result<Incoming, String> {
        let data = match self.socket.as_mut().ok_or(NO_LINK)?.read() {
            Ok(Message::Text(s)) => s,
            Ok(Message::Ping(_) | Message::Pong(_)) => return Ok(Incoming::Event),
            Err(tungstenite::Error::Io(e)) if e.kind() == ErrorKind::WouldBlock => {
                return Ok(Incoming::Idle)
            }
            Ok(Message::Binary(_)) => return Err("同步服務訊息格式錯誤".into()),
            _ => return Err(DROPPED.into()),
        };
        let mut reply: Value = serde_json::from_str(&data).map_err(|_| "同步服務訊息格式錯誤")?;
        match reply["type"].as_str() {
            Some("pong") => self.deadline = None,
            Some("state") => {
                self.accept(&reply["room"])?;
            }
            Some("ack") if request.is_some() && reply["requestId"].as_u64() == request => {
                if reply["ok"] == true && !reply["room"].is_null() {
                    reply["room"] = self.accept(&reply["room"])?;
                }
                return Ok(Incoming::Ack(reply));
            }
            Some("ended") => {
                let message = public_error(&reply["message"]);
                self.disconnect();
                self.removed = reply["removed"] == true;
                self.state["error"] = json!(message);
                return Err(message);
            }
            _ => {}
        }
        Ok(Incoming::Event)
    }

    fn send(&mut self, value: &Value) -> Result<(), String> {
        #[cfg(feature = "gpui")]
        check_owner()?;
        self.socket
            .as_mut()
            .ok_or(NO_LINK)?
            .send(Message::Text(value.to_string().into()))
            .map_err(|_| DROPPED.into())
    }

    fn request(&mut self, mut request: Value) -> Reply {
        self.sequence += 1;
        let id = self.sequence;
        request["requestId"] = json!(id);
        self.send(&request)?;
        let deadline = Instant::now() + REQUEST;
        while Instant::now() < deadline {
            match self.read(Some(id))? {
                Incoming::Idle => std::thread::sleep(Duration::from_millis(5)),
                Incoming::Event => {}
                Incoming::Ack(reply) => return Ok(reply),
            }
        }
        Err(TIMEOUT.into())
    }

    fn handshake_request(&mut self, body: Value) -> Result<Value, OpenError> {
        self.request(body).map_err(|msg| {
            if self.endpoint.is_some() && (msg == DROPPED || msg == TIMEOUT) {
                OpenError::Network(msg)
            } else {
                OpenError::Rejected(msg)
            }
        })
    }
    fn open(&mut self, mut handshake: Value) -> Result<(), OpenError> {
        #[cfg(feature = "gpui")]
        check_owner()?;
        let endpoint = self.endpoint.as_ref().ok_or(NO_LINK)?;
        let resume = handshake["type"] == "resume";
        let admission = if resume
            && self.admission
            && endpoint
                .path()
                .strip_prefix("/rooms/")
                .is_some_and(cloud_id)
            && hex_key(&handshake["token"])
        {
            handshake["token"].as_str()
        } else {
            None
        };
        self.socket = Some(dial(endpoint, admission).map_err(OpenError::Network)?);
        if let Some(device) = self.device.clone() {
            let reply = self.handshake_request(json!({"type":"device-challenge"}))?;
            if reply["ok"] != true || !hex_key(&reply["challenge"]) {
                return Err("同步服務不支援裝置驗證".into());
            }
            handshake["device"] = device.sign(reply["challenge"].as_str().unwrap(), &handshake)?;
        }
        let reply = self.handshake_request(handshake)?;
        if reply["ok"] != true {
            return Err(OpenError::Rejected(public_error(&reply["message"])));
        }
        let member = reply["memberId"]
            .as_str()
            .filter(|id| is_id(id))
            .ok_or("房間身分格式錯誤")?;
        let room = &reply["room"];
        if room.is_null()
            || (room["pendingApproval"] != true
                && !room["members"]
                    .as_array()
                    .is_some_and(|ms| ms.iter().any(|m| m["id"] == member)))
            || resume && self.state["memberId"] != member
        {
            return Err("房間身分格式錯誤".into());
        }
        if !resume || reply.get("token").is_some() {
            self.token = Some(
                reply["token"]
                    .as_str()
                    .filter(|s| s.len() >= 32 && is_id(s))
                    .ok_or("房間憑證格式錯誤")?
                    .into(),
            );
        }
        self.expected = room["roomId"].as_str().map(str::to_owned);
        self.admission = reply["resumeAdmission"] == true;
        self.attempts = 0;
        self.reconnect = None;
        self.deadline = None;
        self.ping = Instant::now() + PING;
        self.state["memberId"] = json!(member);
        self.state["connection"] = json!("connected");
        self.state["error"] = json!("");
        Ok(())
    }

    pub fn connect(&mut self, options: &Value, device: Option<Device>) -> Reply {
        let target = Admission::prepare(options, device)
            .inspect_err(|msg| self.state["error"] = json!(msg))?;
        self.disconnect();
        self.endpoint = Some(target.endpoint);
        self.expected = target.handshake["roomId"].as_str().map(str::to_owned);
        self.protocol2 = !target.handshake["group"].is_null();
        self.device = target.device;
        self.state["serviceUrl"] = json!(target.base);
        self.state["connection"] = json!("connecting");
        // Only network failures may retry, never an application-level refusal.
        let first = self.open(target.handshake.clone());
        let result = match first {
            Err(OpenError::Network(_)) => {
                self.socket = None;
                self.state["room"] = Value::Null;
                self.open(target.handshake)
            }
            other => other,
        };
        if let Err(error) = result {
            let message = error.message();
            self.disconnect();
            self.state["error"] = json!(message);
            return Err(message);
        }
        Ok(self.state())
    }

    pub(super) fn lost(&mut self) {
        self.socket = None;
        self.deadline = None;
        if self.token.is_none() {
            return;
        }
        if self.attempts >= 5 {
            self.reconnect = None;
            self.state["connection"] = json!("disconnected");
            self.state["error"] = json!("無法恢復房間連線，請離開後重新加入");
            return;
        }
        self.reconnect = Some(Instant::now() + Duration::from_millis(500 << self.attempts));
        self.attempts += 1;
        self.state["connection"] = json!("reconnecting");
        self.state["error"] = json!("連線中斷，正在重新連線；未確認的操作不會自動重送");
    }

    pub fn poll(&mut self, can_resume: bool) -> bool {
        if self.resume_due() {
            self.reconnect = None;
            if !can_resume
                || self
                    .open(json!({"type":"resume","token":self.token}))
                    .is_err()
            {
                self.lost()
            }
            return true;
        }
        if self.socket.is_none() {
            return false;
        }
        let before = self.changes.len();
        for _ in 0..32 {
            match self.read(None) {
                Ok(Incoming::Idle) => break,
                Ok(_) => {}
                Err(_) => {
                    self.lost();
                    return true;
                }
            }
        }
        let now = Instant::now();
        if self.deadline.is_some_and(|d| now >= d) {
            self.lost();
            return true;
        }
        if now >= self.ping && self.deadline.is_none() {
            if self.send(&json!({"type":"ping"})).is_err() {
                self.lost();
                return true;
            }
            self.deadline = Some(now + PONG);
            self.ping = now + PING;
        }
        before != self.changes.len()
    }

    pub fn command(&mut self, cmd: &Value) -> Reply {
        let request = command_fields(cmd)?;
        if self.state["connection"] != "connected" {
            return Err(NO_LINK.into());
        }
        let reply = match self.request(request) {
            Ok(reply) => reply,
            Err(error) => {
                self.lost();
                return Err(error);
            }
        };
        if reply["ok"] != true {
            let message = public_error(&reply["message"]);
            if cmd["type"] != "report-apply" {
                self.state["error"] = json!(message)
            }
            return Err(message);
        }
        if reply["room"].is_null() {
            self.lost();
            return Err(INVALID.into());
        }
        if matches!(cmd["type"].as_str(), Some("leave" | "close")) {
            self.disconnect()
        } else if cmd["type"] != "report-apply" {
            self.state["error"] = json!("")
        }
        Ok(reply["room"].clone())
    }
}
