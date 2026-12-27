use super::{json, Result, Value, DISCONNECTED, INVALID, UNCERTAIN};
use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::{blocking::Client, redirect::Policy};
use std::{
    io::{ErrorKind, Read},
    net::{Ipv4Addr, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use tungstenite::{client::IntoClientRequest, protocol::WebSocketConfig, Message};

const PHASE: &str = "/lol-gameflow/v1/gameflow-phase";
const LOBBY: &str = "/lol-lobby/v2/lobby";
const ACCOUNT: &str = "/lol-summoner/v1/current-summoner";
const PREFERENCES: &str = "/lol-lobby/v2/lobby/members/localMember/position-preferences";
const AUTH_ERROR: &str = "無法讀取客戶端連線資訊，請確認 LoL 客戶端已登入";
const ABSENT: &str = "找不到可連線的 LoL 客戶端，請先開啟並登入";
const MAX_BYTES: usize = 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(4);

pub(super) enum Endpoint<'a> {
    Phase,
    Lobby,
    Summoner(&'a str),
    Account,
}
impl Endpoint<'_> {
    fn path(&self) -> Result<String> {
        Ok(match self {
            Self::Phase => PHASE.into(),
            Self::Lobby => LOBBY.into(),
            Self::Account => ACCOUNT.into(),
            Self::Summoner(id) if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) => {
                format!("/lol-summoner/v1/summoners/{id}")
            }
            _ => return Err("不支援的客戶端查詢"),
        })
    }
}

pub(super) trait Transport {
    fn get(&mut self, endpoint: Endpoint<'_>) -> Result<Value>;
    fn put(&mut self, first: &str, second: &str) -> Result<()>;
}

// No Debug or Serialize: the connection is local to this module.
#[derive(Clone)]
struct Connection {
    port: u16,
    password: String,
}

fn parse(command: &str) -> Result<Connection> {
    let arg = |prefix: &str| {
        command
            .split_whitespace()
            .find_map(|s| s.trim_matches(['"', '\'']).strip_prefix(prefix))
            .filter(|s| !s.is_empty())
    };
    let port = arg("--app-port=")
        .and_then(|v| v.parse::<u16>().ok())
        .filter(|n| *n > 0)
        .ok_or(AUTH_ERROR)?;
    let password = arg("--remoting-auth-token=").ok_or(AUTH_ERROR)?.to_owned();
    Ok(Connection { port, password })
}

#[cfg(windows)]
fn discover() -> Result<Connection> {
    use std::{
        os::windows::process::CommandExt,
        path::PathBuf,
        process::{Command, Stdio},
    };
    const DENIED: &str = "無法讀取 LoL 客戶端，請確認客戶端已開啟且兩者權限一致";
    // Commands and arguments are fixed. Never invoke the shell with a user-supplied path.
    let system =
        PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
            .join("System32");
    let run = |exe: &str, args: &[&str], seconds| -> Result<String> {
        let mut child = Command::new(system.join(exe))
            .args(args)
            .creation_flags(0x08000000) // CREATE_NO_WINDOW
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|_| DENIED)?;
        let stdout = child.stdout.take().ok_or(DENIED)?;
        let reader = thread::spawn(move || {
            let mut bytes = vec![];
            stdout
                .take(128 * 1024)
                .read_to_end(&mut bytes)
                .map(|_| bytes)
        });
        let start = Instant::now();
        let success = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.success(),
                Ok(None) if start.elapsed() < Duration::from_secs(seconds) => {
                    thread::sleep(Duration::from_millis(20))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break false;
                }
            }
        };
        if !success {
            return Err(DENIED);
        }
        let bytes = reader.join().map_err(|_| DENIED)?.map_err(|_| DENIED)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    };
    if let Ok(list) = run(
        "tasklist.exe",
        &[
            "/FI",
            "IMAGENAME eq LeagueClientUx.exe",
            "/FO",
            "CSV",
            "/NH",
        ],
        3,
    ) {
        if !list.to_ascii_lowercase().contains("leagueclientux.exe") {
            return Err(ABSENT);
        }
    }
    let command = r#"$p = Get-CimInstance Win32_Process -Filter "Name = 'LeagueClientUx.exe'" | Where-Object { $_.CommandLine } | Select-Object -First 1; if ($p) { [Console]::Out.Write($p.CommandLine) }"#;
    let line = run(
        "WindowsPowerShell/v1.0/powershell.exe",
        &["-NoProfile", "-NonInteractive", "-Command", command],
        8,
    )?;
    if line.trim().is_empty() {
        return Err(ABSENT);
    }
    parse(&line)
}

#[cfg(not(windows))]
fn discover() -> Result<Connection> {
    Err("目前僅支援 Windows 的 LoL 客戶端")
}

pub(super) struct Live {
    auth: Connection,
    http: Client,
}
impl Live {
    pub(super) fn discover() -> Result<Self> {
        let auth = discover()?;
        // LCU's self-signed certificate is accepted only by this fixed-loopback client.
        let http = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .retry(reqwest::retry::never())
            .http1_only()
            .danger_accept_invalid_certs(true)
            .danger_accept_invalid_hostnames(true)
            .timeout(TIMEOUT)
            .build()
            .map_err(|_| DISCONNECTED)?;
        Ok(Self { auth, http })
    }

    fn request(&self, path: &str, preferences: Option<Value>) -> Result<Value> {
        let url = format!("https://127.0.0.1:{}{path}", self.auth.port);
        let writing = preferences.is_some();
        let interrupted = if writing { UNCERTAIN } else { DISCONNECTED };
        let request = match preferences {
            Some(body) => self.http.put(url).json(&body),
            None => self.http.get(url),
        };
        // A legacy instance may have started during lobby verification.
        #[cfg(feature = "gpui")]
        if writing && !crate::external_allowed() {
            return Err("無法確認舊版已完全結束，已暫停套用分路。");
        }
        let response = request
            .basic_auth("riot", Some(&self.auth.password))
            .send()
            .map_err(|_| interrupted)?;
        let status = response.status();
        if writing && !status.is_success() {
            return Err("客戶端拒絕套用分路，請確認模式支援排隊偏好且尚未開始排隊");
        }
        if !writing && status == 404 {
            return Err("目前沒有可讀取的組隊大廳，請先建立隊伍");
        }
        if !writing && status != 200 {
            return Err(DISCONNECTED);
        }
        let mut body = Vec::new();
        response
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut body)
            .map_err(|_| interrupted)?;
        if body.len() > MAX_BYTES {
            return Err(interrupted);
        }
        if writing && body.iter().all(u8::is_ascii_whitespace) {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&body).map_err(|_| if writing { UNCERTAIN } else { INVALID })
    }
}

impl Transport for Live {
    fn get(&mut self, endpoint: Endpoint<'_>) -> Result<Value> {
        self.request(&endpoint.path()?, None)
    }
    fn put(&mut self, first: &str, second: &str) -> Result<()> {
        if !super::roles::valid_position(first) || !super::roles::valid_position(second) {
            return Err("不支援的客戶端設定");
        }
        self.request(
            PREFERENCES,
            Some(json!({"firstPreference":first, "secondPreference":second})),
        )
        .map(|_| ())
    }
}

fn topic(path: &str) -> String {
    format!("OnJsonApiEvent{}", path.replace('/', "_"))
}
fn invalidates(event: &Value) -> bool {
    event[0] == 8
        && [PHASE, LOBBY, ACCOUNT]
            .iter()
            .any(|&p| event[1] == topic(p) && event[2]["uri"] == p)
}

// A flag coalesces rapid invalidations while HTTP is resolving the roster.
#[derive(Default)]
struct Signals {
    stop: AtomicBool,
    ready: AtomicBool,
    changed: AtomicBool,
}
fn listen(auth: &Connection, flags: &Signals) -> Result<()> {
    let stream = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, auth.port).into(), TIMEOUT)
        .map_err(|_| DISCONNECTED)?;
    stream
        .set_read_timeout(Some(TIMEOUT))
        .map_err(|_| DISCONNECTED)?;
    stream
        .set_write_timeout(Some(TIMEOUT))
        .map_err(|_| DISCONNECTED)?;
    let tls = native_tls::TlsConnector::builder()
        .danger_accept_invalid_certs(true)
        .danger_accept_invalid_hostnames(true)
        .build()
        .map_err(|_| DISCONNECTED)?
        .connect("127.0.0.1", stream)
        .map_err(|_| DISCONNECTED)?;
    let mut req = format!("wss://127.0.0.1:{}/", auth.port)
        .into_client_request()
        .map_err(|_| DISCONNECTED)?;
    let token = STANDARD.encode(format!("riot:{}", auth.password));
    req.headers_mut().insert(
        "Authorization",
        format!("Basic {token}").parse().map_err(|_| DISCONNECTED)?,
    );
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_BYTES))
        .max_frame_size(Some(MAX_BYTES));
    let (mut ws, _) = tungstenite::client::client_with_config(req, tls, Some(config))
        .map_err(|_| DISCONNECTED)?;
    ws.get_ref()
        .get_ref()
        .set_read_timeout(Some(Duration::from_secs(1)))
        .map_err(|_| DISCONNECTED)?;
    for path in [LOBBY, PHASE, ACCOUNT] {
        ws.send(Message::text(json!([5, topic(path)]).to_string()))
            .map_err(|_| DISCONNECTED)?;
    }
    flags.ready.store(true, Ordering::Release);
    flags.changed.store(true, Ordering::Release);
    let mut last_ping = Instant::now();
    let mut awaiting_pong = false;
    while !flags.stop.load(Ordering::Acquire) {
        if last_ping.elapsed() >= Duration::from_secs(15) {
            if awaiting_pong {
                return Err(DISCONNECTED);
            }
            ws.send(Message::Ping(Default::default()))
                .map_err(|_| DISCONNECTED)?;
            last_ping = Instant::now();
            awaiting_pong = true;
        }
        match ws.read() {
            Ok(Message::Pong(_)) => awaiting_pong = false,
            Ok(Message::Close(_)) => return Err(DISCONNECTED),
            Ok(msg) if msg.is_text() || msg.is_binary() => {
                let event: Value =
                    serde_json::from_slice(&msg.into_data()).map_err(|_| DISCONNECTED)?;
                if event[0] == 4 {
                    return Err(DISCONNECTED);
                }
                if invalidates(&event) {
                    flags.changed.store(true, Ordering::Release);
                }
            }
            Ok(_) => (),
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {}
            Err(_) => return Err(DISCONNECTED),
        }
    }
    Ok(())
}

pub(super) struct Watch {
    flags: Arc<Signals>,
    worker: Option<thread::JoinHandle<()>>,
    retry: Instant,
    failures: u32,
}
impl Watch {
    pub(super) fn new() -> Self {
        Self {
            flags: Arc::default(),
            worker: None,
            retry: Instant::now(),
            failures: 0,
        }
    }
    pub(super) fn ready(&self) -> bool {
        self.flags.ready.load(Ordering::Acquire)
    }
    pub(super) fn changed(&mut self) -> bool {
        if self.worker.as_ref().is_some_and(|job| job.is_finished()) {
            self.worker = None;
            self.retry = Instant::now() + Duration::from_secs((2 << self.failures).min(30));
            self.failures = (self.failures + 1).min(4);
            self.flags.ready.store(false, Ordering::Release);
            self.flags.changed.store(true, Ordering::Release);
        }
        if self.ready() {
            self.failures = 0;
        }
        self.flags.changed.swap(false, Ordering::AcqRel)
    }
    pub(super) fn start(&mut self, client: &Live) {
        if self.worker.is_some() || Instant::now() < self.retry {
            return;
        }
        let flags = self.flags.clone();
        let auth = client.auth.clone();
        self.worker = thread::Builder::new()
            .name("lcu-events".into())
            .spawn(move || {
                let _ = listen(&auth, &flags);
                flags.ready.store(false, Ordering::Release);
            })
            .ok();
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        self.flags.stop.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_endpoints_and_credentials() {
        let auth = parse(r#""client" "--app-port=3333" "--remoting-auth-token=test""#).unwrap();
        assert_eq!(auth.port, 3333);
        assert_eq!(auth.password, "test");
        for invalid in [
            "",
            "--app-port=0 --remoting-auth-token=x",
            "--app-port=65536 --remoting-auth-token=x",
            "--app-port=1",
        ] {
            assert!(parse(invalid).is_err());
        }
        for id in ["", "1?x", "../secret", "https://example.org"] {
            assert!(Endpoint::Summoner(id).path().is_err());
        }
    }
    #[test]
    fn only_matching_topic_and_uri_wake_probe() {
        assert!(invalidates(&json!([8,topic(LOBBY),{"uri":LOBBY}])));
        assert!(!invalidates(&json!([8,topic(PHASE),{"uri":LOBBY}])));
        assert!(!invalidates(&json!([5,topic(ACCOUNT),{"uri":ACCOUNT}])));
    }
}
