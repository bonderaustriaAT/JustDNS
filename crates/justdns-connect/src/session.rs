// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! One SSH shell session, driven by messages from and to the browser.
//!
//! Flow: resolve + allowlist, TCP, host key check (ask if unknown), auth
//! (key, password, or ask), PTY + shell, then pump bytes both ways.

use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use russh::ChannelMsg;
use russh::client::{self, Handle, KeyboardInteractiveAuthResponse};
use russh::keys::{HashAlg, PrivateKey, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, sleep_until, timeout};
use zeroize::Zeroizing;

const RESOLVE_TIMEOUT: Duration = Duration::from_secs(5);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const ANSWER_TIMEOUT: Duration = Duration::from_secs(120);
const SETUP_TIMEOUT: Duration = Duration::from_secs(180);
const IDLE_TIMEOUT: Duration = Duration::from_secs(60 * 60);
const PASSWORD_TRIES: usize = 3;
const MAX_COLS: u16 = 1000;
const MAX_ROWS: u16 = 500;

/// Where to connect.
#[derive(Clone, Debug)]
pub struct Target {
    pub address: String,
    pub port: u16,
    pub username: String,
}

/// How to log in.
pub enum Auth {
    Key(Box<PrivateKey>),
    Password(Zeroizing<String>),
    /// Ask the browser for a password.
    Ask,
}

/// What to do with the server's host key.
#[derive(Clone, Debug)]
pub enum HostKeyPolicy {
    /// Accept only this key (`<alg> SHA256:…`).
    Known(String),
    /// Unknown so far. `may_trust`: the user may accept it.
    Unknown { may_trust: bool },
}

pub struct Params {
    pub target: Target,
    pub auth: Auth,
    pub host_key: HostKeyPolicy,
    pub cols: u16,
    pub rows: u16,
    /// Allowed target addresses.
    pub allow: fn(IpAddr) -> bool,
    /// Request SSH agent forwarding.
    pub agent_forwarding: bool,
    /// Record terminal I/O (asciicast v2 JSONL).
    pub record_session: bool,
}

/// Browser to session.
pub enum ClientMsg {
    Data(Vec<u8>),
    Resize { cols: u16, rows: u16 },
    TrustHostKey(bool),
    Password(Zeroizing<String>),
    /// Answers to a keyboard-interactive challenge.
    ChallengeResponse(Vec<String>),
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    TargetNotAllowed,
    Unreachable,
    HostKeyChanged,
    HostKeyUnknown,
    HostKeyRejected,
    AuthFailed,
    Timeout,
    Failed,
}

/// One prompt in a keyboard-interactive challenge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChallengePrompt {
    pub prompt: String,
    pub echo: bool,
}

/// Session to browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerMsg {
    /// Unknown host key, answer with [`ClientMsg::TrustHostKey`].
    HostKey { key: String },
    /// The user trusted this key: store it.
    HostKeyTrusted { key: String },
    /// Answer with [`ClientMsg::Password`].
    AskPassword { retry: bool },
    /// Keyboard-interactive challenge, answer with [`ClientMsg::ChallengeResponse`].
    Challenge {
        name: String,
        instructions: String,
        prompts: Vec<ChallengePrompt>,
    },
    Ready,
    Data(Vec<u8>),
    Error { code: ErrorCode, message: String },
    Closed { exit_status: Option<u32> },
}

/// `<alg> SHA256:…` of a public key.
pub fn fingerprint(key: &PublicKey) -> String {
    format!("{} {}", key.algorithm().as_str(), key.fingerprint(HashAlg::Sha256))
}

/// Default target rule: private LAN ranges only.
pub fn is_private_target(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_private() || (o[0] == 100 && (o[1] & 0xc0) == 64)
        }
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_private_target(IpAddr::V4(v4)),
            None => (v6.segments()[0] & 0xfe00) == 0xfc00,
        },
    }
}

#[derive(Default)]
struct KeyCheck {
    seen: Option<String>,
    outcome: Option<ErrorCode>,
    trusted: bool,
}

struct Handler {
    policy: HostKeyPolicy,
    ask: mpsc::Sender<(String, oneshot::Sender<bool>)>,
    check: Arc<Mutex<KeyCheck>>,
}

impl client::Handler for Handler {
    type Error = russh::Error;

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let fp = fingerprint(&key.public_key());
        let mut outcome = None;
        let ok = match &self.policy {
            HostKeyPolicy::Known(known) if *known == fp => true,
            HostKeyPolicy::Known(_) => {
                outcome = Some(ErrorCode::HostKeyChanged);
                false
            }
            HostKeyPolicy::Unknown { may_trust: false } => {
                outcome = Some(ErrorCode::HostKeyUnknown);
                false
            }
            HostKeyPolicy::Unknown { may_trust: true } => {
                let (tx, rx) = oneshot::channel();
                let answer = if self.ask.send((fp.clone(), tx)).await.is_ok() {
                    timeout(ANSWER_TIMEOUT, rx).await.ok().and_then(Result::ok).unwrap_or(false)
                } else {
                    false
                };
                if !answer {
                    outcome = Some(ErrorCode::HostKeyRejected);
                }
                answer
            }
        };
        let mut check = self.check.lock().unwrap_or_else(PoisonError::into_inner);
        check.seen = Some(fp);
        check.outcome = outcome;
        check.trusted = ok && matches!(self.policy, HostKeyPolicy::Unknown { .. });
        Ok(ok)
    }
}

fn error(code: ErrorCode, message: impl Into<String>) -> ServerMsg {
    ServerMsg::Error { code, message: message.into() }
}

fn clamp(cols: u16, rows: u16) -> (u32, u32) {
    (u32::from(cols.clamp(1, MAX_COLS)), u32::from(rows.clamp(1, MAX_ROWS)))
}

/// TCP reachability of a port. No SSH, no login.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Reach {
    Open,
    Closed,
    NotAllowed,
    Unresolved,
}

const PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// Open and drop a TCP connection to `address:port`.
pub async fn probe(address: &str, port: u16, allow: fn(IpAddr) -> bool) -> Reach {
    let target = Target { address: address.to_owned(), port, username: String::new() };
    let addr = match resolve(&target, allow).await {
        Ok(addr) => addr,
        Err(ServerMsg::Error { code: ErrorCode::TargetNotAllowed, .. }) => return Reach::NotAllowed,
        Err(_) => return Reach::Unresolved,
    };
    match timeout(PROBE_TIMEOUT, tokio::net::TcpStream::connect(addr)).await {
        Ok(Ok(_)) => Reach::Open,
        _ => Reach::Closed,
    }
}

/// First allowed address of the target, after DNS.
pub async fn resolve(target: &Target, allow: fn(IpAddr) -> bool) -> Result<SocketAddr, ServerMsg> {
    let host = target.address.trim_start_matches('[').trim_end_matches(']').to_owned();
    let addrs: Vec<SocketAddr> = match timeout(RESOLVE_TIMEOUT, tokio::net::lookup_host((host, target.port))).await {
        Ok(Ok(addrs)) => addrs.collect(),
        _ => return Err(error(ErrorCode::Unreachable, "address could not be resolved")),
    };
    addrs
        .iter()
        .copied()
        .find(|a| allow(a.ip()))
        .ok_or_else(|| error(ErrorCode::TargetNotAllowed, "target is outside the allowed networks"))
}

/// Wait for a browser message while nothing else runs. `None`: browser gone.
async fn next_client(rx: &mut mpsc::Receiver<ClientMsg>) -> Option<ClientMsg> {
    match rx.recv().await {
        None | Some(ClientMsg::Close) => None,
        other => other,
    }
}

async fn ask_password(
    tx: &mpsc::Sender<ServerMsg>,
    rx: &mut mpsc::Receiver<ClientMsg>,
    retry: bool,
) -> Result<Zeroizing<String>, Option<ServerMsg>> {
    tx.send(ServerMsg::AskPassword { retry }).await.map_err(|_| None)?;
    let deadline = Instant::now() + ANSWER_TIMEOUT;
    loop {
        tokio::select! {
            msg = next_client(rx) => match msg {
                Some(ClientMsg::Password(p)) => return Ok(p),
                Some(_) => {}
                None => return Err(None),
            },
            _ = sleep_until(deadline) => return Err(Some(error(ErrorCode::Timeout, "no password entered"))),
        }
    }
}

async fn ask_challenge(
    tx: &mpsc::Sender<ServerMsg>,
    rx: &mut mpsc::Receiver<ClientMsg>,
    name: String,
    instructions: String,
    prompts: Vec<ChallengePrompt>,
) -> Result<Vec<String>, Option<ServerMsg>> {
    tx.send(ServerMsg::Challenge { name, instructions, prompts })
        .await
        .map_err(|_| None)?;
    let deadline = Instant::now() + ANSWER_TIMEOUT;
    loop {
        tokio::select! {
            msg = next_client(rx) => match msg {
                Some(ClientMsg::ChallengeResponse(r)) => return Ok(r),
                Some(_) => {}
                None => return Err(None),
            },
            _ = sleep_until(deadline) => return Err(Some(error(ErrorCode::Timeout, "no challenge response"))),
        }
    }
}

async fn try_keyboard_interactive(
    handle: &mut Handle<Handler>,
    user: &str,
    tx: &mpsc::Sender<ServerMsg>,
    rx: &mut mpsc::Receiver<ClientMsg>,
) -> Result<bool, Option<ServerMsg>> {
    let broken = |e: russh::Error| Some(error(ErrorCode::Failed, e.to_string()));
    let mut res = handle
        .authenticate_keyboard_interactive_start(user, None)
        .await
        .map_err(broken)?;
    loop {
        match res {
            KeyboardInteractiveAuthResponse::Success => return Ok(true),
            KeyboardInteractiveAuthResponse::Failure { .. } => return Ok(false),
            KeyboardInteractiveAuthResponse::InfoRequest { name, instructions, prompts } => {
                let challenge_prompts: Vec<ChallengePrompt> = prompts
                    .iter()
                    .map(|p| ChallengePrompt {
                        prompt: p.prompt.clone(),
                        echo: p.echo,
                    })
                    .collect();
                let responses = ask_challenge(tx, rx, name, instructions, challenge_prompts).await?;
                res = handle
                    .authenticate_keyboard_interactive_respond(responses)
                    .await
                    .map_err(broken)?;
            }
        }
    }
}

async fn authenticate(
    handle: &mut Handle<Handler>,
    user: &str,
    auth: Auth,
    tx: &mpsc::Sender<ServerMsg>,
    rx: &mut mpsc::Receiver<ClientMsg>,
) -> Result<(), Option<ServerMsg>> {
    let failed = || Some(error(ErrorCode::AuthFailed, "login was refused"));
    let broken = |e: russh::Error| Some(error(ErrorCode::Failed, e.to_string()));
    match auth {
        Auth::Key(key) => {
            let hash = if key.algorithm().is_rsa() {
                handle.best_supported_rsa_hash().await.map_err(broken)?.flatten()
            } else {
                None
            };
            let res = handle
                .authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(*key), hash))
                .await
                .map_err(broken)?;
            if res.success() { Ok(()) } else { Err(failed()) }
        }
        Auth::Password(password) => {
            let res = handle
                .authenticate_password(user, password.as_str())
                .await
                .map_err(broken)?;
            if res.success() {
                return Ok(());
            }
            // Fallback: keyboard-interactive (2FA after password)
            if try_keyboard_interactive(handle, user, tx, rx).await? {
                return Ok(());
            }
            Err(failed())
        }
        Auth::Ask => {
            for attempt in 0..PASSWORD_TRIES {
                let password = ask_password(tx, rx, attempt > 0).await?;
                let res = handle
                    .authenticate_password(user, password.as_str())
                    .await
                    .map_err(broken)?;
                if res.success() {
                    return Ok(());
                }
            }
            // Fallback: keyboard-interactive
            if try_keyboard_interactive(handle, user, tx, rx).await? {
                return Ok(());
            }
            Err(failed())
        }
    }
}

/// One recorded event (asciicast v2 JSONL).
#[derive(Serialize)]
#[serde(untagged)]
pub enum RecordEvent {
    Header {
        version: u8,
        width: u32,
        height: u32,
        timestamp: u64,
    },
    Output(f64, String, String),
}

/// Collects asciicast v2 events.
pub struct Recorder {
    events: Vec<String>,
    start: std::time::Instant,
}

impl Recorder {
    fn new(cols: u32, rows: u32) -> Self {
        let header = serde_json::json!({
            "version": 2,
            "width": cols,
            "height": rows,
            "timestamp": std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        });
        let events = vec![serde_json::to_string(&header).unwrap_or_default()];
        Self { events, start: std::time::Instant::now() }
    }

    fn record_output(&mut self, data: &[u8]) {
        let elapsed = self.start.elapsed().as_secs_f64();
        let text = String::from_utf8_lossy(data);
        let line = serde_json::to_string(&(elapsed, "o", &*text)).unwrap_or_default();
        self.events.push(line);
    }

    fn record_input(&mut self, data: &[u8]) {
        let elapsed = self.start.elapsed().as_secs_f64();
        let text = String::from_utf8_lossy(data);
        let line = serde_json::to_string(&(elapsed, "i", &*text)).unwrap_or_default();
        self.events.push(line);
    }

    /// Finish and return JSONL content.
    pub fn finish(self) -> String {
        self.events.join("\n")
    }
}

/// Run until the shell ends or the browser leaves. Always ends with
/// [`ServerMsg::Error`] or [`ServerMsg::Closed`] (unless the browser is gone).
/// Returns `(exit_status, recording)`.
pub async fn run(
    params: Params,
    mut rx: mpsc::Receiver<ClientMsg>,
    tx: mpsc::Sender<ServerMsg>,
) -> Option<String> {
    let setup = timeout(SETUP_TIMEOUT, open(params, &mut rx, &tx)).await;
    let (handle, channel, recorder) = match setup {
        Ok(Ok(open)) => open,
        Ok(Err(Some(msg))) => {
            let _ = tx.send(msg).await;
            return None;
        }
        Ok(Err(None)) => return None,
        Err(_) => {
            let _ = tx.send(error(ErrorCode::Timeout, "connection setup took too long")).await;
            return None;
        }
    };
    let (exit_status, recorder) = pump(channel, &mut rx, &tx, recorder).await;
    let _ = handle.disconnect(russh::Disconnect::ByApplication, "", "en").await;
    let _ = tx.send(ServerMsg::Closed { exit_status }).await;
    recorder.map(|r| r.finish())
}

type Opened = (Handle<Handler>, russh::Channel<client::Msg>, Option<Recorder>);

async fn open(
    params: Params,
    rx: &mut mpsc::Receiver<ClientMsg>,
    tx: &mpsc::Sender<ServerMsg>,
) -> Result<Opened, Option<ServerMsg>> {
    let Params { target, auth, host_key, cols, rows, allow, agent_forwarding, record_session } = params;
    let addr = resolve(&target, allow).await.map_err(Some)?;

    let config = Arc::new(client::Config {
        keepalive_interval: Some(Duration::from_secs(30)),
        keepalive_max: 3,
        ..Default::default()
    });
    let (ask_tx, mut ask_rx) = mpsc::channel(1);
    let check = Arc::new(Mutex::new(KeyCheck::default()));
    let handler = Handler { policy: host_key, ask: ask_tx, check: check.clone() };

    let stream = match timeout(CONNECT_TIMEOUT, tokio::net::TcpStream::connect(addr)).await {
        Ok(Ok(stream)) => stream,
        _ => return Err(Some(error(ErrorCode::Unreachable, format!("{addr} is not reachable")))),
    };
    let _ = stream.set_nodelay(true);
    let connecting = client::connect_stream(config, stream, handler);
    tokio::pin!(connecting);
    let mut pending: Option<oneshot::Sender<bool>> = None;
    let connected = loop {
        tokio::select! {
            res = &mut connecting => break res,
            Some((key, reply)) = ask_rx.recv() => {
                pending = Some(reply);
                tx.send(ServerMsg::HostKey { key }).await.map_err(|_| None)?;
            }
            msg = next_client(rx) => match msg {
                Some(ClientMsg::TrustHostKey(yes)) => {
                    if let Some(reply) = pending.take() {
                        let _ = reply.send(yes);
                    }
                }
                Some(_) => {}
                None => return Err(None),
            },
        }
    };

    let state = std::mem::take(&mut *check.lock().unwrap_or_else(PoisonError::into_inner));
    let mut handle = match connected {
        Ok(handle) => handle,
        Err(e) => {
            return Err(Some(match state.outcome {
                Some(ErrorCode::HostKeyChanged) => error(
                    ErrorCode::HostKeyChanged,
                    format!("host key changed, now {}", state.seen.unwrap_or_default()),
                ),
                Some(code) => error(code, state.seen.unwrap_or_default()),
                None => error(ErrorCode::Failed, e.to_string()),
            }));
        }
    };
    if state.trusted {
        if let Some(key) = state.seen {
            tx.send(ServerMsg::HostKeyTrusted { key }).await.map_err(|_| None)?;
        }
    }

    authenticate(&mut handle, &target.username, auth, tx, rx).await?;

    let broken = |e: russh::Error| Some(error(ErrorCode::Failed, e.to_string()));
    let channel = handle.channel_open_session().await.map_err(broken)?;
    let (cols, rows) = clamp(cols, rows);

    if agent_forwarding {
        let _ = channel.agent_forward(false).await;
    }

    channel
        .request_pty(false, "xterm-256color", cols, rows, 0, 0, &[])
        .await
        .map_err(broken)?;
    channel.request_shell(false).await.map_err(broken)?;
    tx.send(ServerMsg::Ready).await.map_err(|_| None)?;

    let recorder = if record_session { Some(Recorder::new(cols, rows)) } else { None };
    Ok((handle, channel, recorder))
}

/// Input waiting for the remote window, in chunks. Full = client too fast.
const WRITE_QUEUE: usize = 256;
const MAX_SESSION_OUTPUT: usize = 10 * 1024 * 1024;

enum Write {
    Data(Vec<u8>),
    Resize(u32, u32),
}

/// Reads and writes run apart: a write waiting for window space never blocks
/// reading, so russh can always deliver window adjusts.
async fn pump(
    channel: russh::Channel<client::Msg>,
    rx: &mut mpsc::Receiver<ClientMsg>,
    tx: &mpsc::Sender<ServerMsg>,
    mut recorder: Option<Recorder>,
) -> (Option<u32>, Option<Recorder>) {
    let (mut read, write) = channel.split();
    let (queue, mut writes) = mpsc::channel::<Write>(WRITE_QUEUE);
    let writer = tokio::spawn(async move {
        while let Some(job) = writes.recv().await {
            let ok = match job {
                Write::Data(bytes) => write.data_bytes(bytes).await.is_ok(),
                Write::Resize(cols, rows) => write.window_change(cols, rows, 0, 0).await.is_ok(),
            };
            if !ok {
                break;
            }
        }
        let _ = write.close().await;
    });

    let mut exit_status = None;
    let mut idle_until = Instant::now() + IDLE_TIMEOUT;
    let mut output_bytes: usize = 0;
    loop {
        tokio::select! {
            msg = read.wait() => match msg {
                Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                    output_bytes += data.len();
                    if output_bytes > MAX_SESSION_OUTPUT {
                        let _ = tx.send(error(ErrorCode::Failed, "output limit reached (10 MB)")).await;
                        break;
                    }
                    if tx.send(ServerMsg::Data(data.to_vec())).await.is_err() {
                    let bytes = data.to_vec();
                    if let Some(ref mut rec) = recorder {
                        rec.record_output(&bytes);
                    }
                    if tx.send(ServerMsg::Data(bytes)).await.is_err() {
                        break;
                    }
                }
                Some(ChannelMsg::ExitStatus { exit_status: code }) => exit_status = Some(code),
                Some(ChannelMsg::Eof | ChannelMsg::Close) | None => break,
                Some(_) => {}
            },
            msg = rx.recv() => {
                idle_until = Instant::now() + IDLE_TIMEOUT;
                let job = match msg {
                    Some(ClientMsg::Data(bytes)) => {
                        if let Some(ref mut rec) = recorder {
                            rec.record_input(&bytes);
                        }
                        Write::Data(bytes)
                    }
                    Some(ClientMsg::Resize { cols, rows }) => {
                        let (cols, rows) = clamp(cols, rows);
                        Write::Resize(cols, rows)
                    }
                    Some(ClientMsg::TrustHostKey(_) | ClientMsg::Password(_) | ClientMsg::ChallengeResponse(_)) => continue,
                    Some(ClientMsg::Close) | None => break,
                };
                if queue.try_send(job).is_err() {
                    let _ = tx.send(error(ErrorCode::Failed, "input faster than the device accepts it")).await;
                    break;
                }
            }
            _ = sleep_until(idle_until) => {
                let _ = tx.send(error(ErrorCode::Timeout, "closed after one hour without input")).await;
                break;
            }
        }
    }
    drop(queue);
    // Writer ends with the queue; a stuck write is cut off.
    let mut writer = writer;
    if timeout(Duration::from_millis(500), &mut writer).await.is_err() {
        writer.abort();
    }
    // Let a final exit status arrive.
    let _ = timeout(Duration::from_millis(200), async {
        while let Some(msg) = read.wait().await {
            if let ChannelMsg::ExitStatus { exit_status: code } = msg {
                exit_status = Some(code);
            }
        }
    })
    .await;
    (exit_status, recorder)
}

#[cfg(test)]
mod tests;
