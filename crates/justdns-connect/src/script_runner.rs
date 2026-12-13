// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Non-interactive script execution on one or more SSH hosts.

use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use russh::client::{self, Handle};
use russh::keys::{PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::ChannelMsg;
use serde::Serialize;
use tokio::task::JoinSet;
use tokio::time::timeout;

use crate::model::{Script, ScriptParam, ScriptShell};
use crate::session::{self, Target};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Per-host result.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostResult {
    pub host_id: String,
    pub hostname: String,
    pub address: String,
    pub status: RunStatus,
    pub exit_code: Option<u32>,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RunStatus {
    Success,
    Error,
    Timeout,
    Unreachable,
}

/// Everything needed to run a script on one host.
pub struct ScriptTarget {
    pub host_id: String,
    pub hostname: String,
    pub target: Target,
    pub auth: ScriptAuth,
    pub host_key: Option<String>,
    pub allow: fn(IpAddr) -> bool,
}

pub enum ScriptAuth {
    Key(Box<russh::keys::PrivateKey>),
    Password(zeroize::Zeroizing<String>),
}

fn shell_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for ch in s.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

/// Replace `{{key}}` placeholders and built-in variables.
pub fn expand_variables(
    content: &str,
    params: &[ScriptParam],
    user_values: &std::collections::HashMap<String, String>,
    hostname: &str,
    address: &str,
    username: &str,
    port: u16,
) -> String {
    let mut out = content.to_owned();
    out = out.replace("{{hostname}}", hostname);
    out = out.replace("{{ip}}", address);
    out = out.replace("{{user}}", username);
    out = out.replace("{{port}}", &port.to_string());
    for param in params {
        let placeholder = format!("{{{{{}}}}}", param.key);
        let value = user_values
            .get(&param.key)
            .filter(|v| !v.is_empty())
            .map(String::as_str)
            .unwrap_or(&param.default_value);
        out = out.replace(&placeholder, value);
    }
    out
}

/// Run a script on multiple hosts in parallel.
pub async fn run_script(
    script: &Script,
    targets: Vec<ScriptTarget>,
    user_values: &std::collections::HashMap<String, String>,
) -> Vec<HostResult> {
    let script = Arc::new(script.clone());
    let user_values = Arc::new(user_values.clone());
    let mut set = JoinSet::new();

    for t in targets {
        let script = Arc::clone(&script);
        let user_values = Arc::clone(&user_values);
        set.spawn(async move {
            run_on_host(&script, t, &user_values).await
        });
    }

    let mut results = Vec::new();
    while let Some(res) = set.join_next().await {
        if let Ok(r) = res {
            results.push(r);
        }
    }
    results
}

async fn run_on_host(
    script: &Script,
    target: ScriptTarget,
    user_values: &std::collections::HashMap<String, String>,
) -> HostResult {
    let start = std::time::Instant::now();
    let host_id = target.host_id.clone();
    let hostname = target.hostname.clone();
    let address = target.target.address.clone();
    let command_timeout = Duration::from_secs(u64::from(script.timeout_secs));

    let expanded = expand_variables(
        &script.content,
        &script.parameters,
        user_values,
        &hostname,
        &address,
        &target.target.username,
        target.target.port,
    );

    let shell_prefix = match script.shell {
        ScriptShell::Bash => "bash -c",
        ScriptShell::Sh => "sh -c",
    };
    let escaped = shell_quote(&expanded);
    let command = format!("{shell_prefix} {escaped}");

    match timeout(command_timeout, exec_command(target, &command)).await {
        Ok(Ok((exit_code, stdout, stderr))) => {
            let status = if exit_code == Some(0) {
                RunStatus::Success
            } else {
                RunStatus::Error
            };
            HostResult {
                host_id,
                hostname,
                address,
                status,
                exit_code,
                stdout,
                stderr,
                duration_ms: start.elapsed().as_millis() as u64,
            }
        }
        Ok(Err(e)) => HostResult {
            host_id,
            hostname,
            address,
            status: if e.contains("not reachable") || e.contains("not allowed") || e.contains("resolved") {
                RunStatus::Unreachable
            } else {
                RunStatus::Error
            },
            exit_code: None,
            stdout: String::new(),
            stderr: e,
            duration_ms: start.elapsed().as_millis() as u64,
        },
        Err(_) => HostResult {
            host_id,
            hostname,
            address,
            status: RunStatus::Timeout,
            exit_code: None,
            stdout: String::new(),
            stderr: format!("timeout after {}s", script.timeout_secs),
            duration_ms: start.elapsed().as_millis() as u64,
        },
    }
}

struct AcceptAll;

impl client::Handler for AcceptAll {
    type Error = russh::Error;
    async fn check_server_key(&mut self, _key: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        Ok(true)
    }
}

struct KnownOnly(String);

impl client::Handler for KnownOnly {
    type Error = russh::Error;
    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let fp = session::fingerprint(&key.public_key());
        Ok(fp == self.0)
    }
}

/// Open, authenticate, run one command, collect output.
async fn exec_command(
    target: ScriptTarget,
    command: &str,
) -> Result<(Option<u32>, String, String), String> {
    let addr = session::resolve(&target.target, target.allow)
        .await
        .map_err(|e| format!("{e:?}"))?;

    let config = Arc::new(client::Config {
        keepalive_interval: Some(Duration::from_secs(30)),
        keepalive_max: 3,
        ..Default::default()
    });

    let stream = timeout(CONNECT_TIMEOUT, tokio::net::TcpStream::connect(addr))
        .await
        .map_err(|_| format!("{addr} not reachable"))?
        .map_err(|e| format!("{addr} not reachable: {e}"))?;
    let _ = stream.set_nodelay(true);

    match &target.host_key {
        Some(key) => {
            let mut handle = client::connect_stream(config, stream, KnownOnly(key.clone()))
                .await
                .map_err(|e| e.to_string())?;
            authenticate(&mut handle, &target.target.username, target.auth).await?;
            let r = run_channel(&handle, command).await?;
            let _ = handle.disconnect(russh::Disconnect::ByApplication, "", "en").await;
            Ok(r)
        }
        None => {
            let mut handle = client::connect_stream(config, stream, AcceptAll)
                .await
                .map_err(|e| e.to_string())?;
            authenticate(&mut handle, &target.target.username, target.auth).await?;
            let r = run_channel(&handle, command).await?;
            let _ = handle.disconnect(russh::Disconnect::ByApplication, "", "en").await;
            Ok(r)
        }
    }
}

async fn run_channel<H: client::Handler>(
    handle: &Handle<H>,
    command: &str,
) -> Result<(Option<u32>, String, String), String> {
    let channel = handle.channel_open_session().await.map_err(|e| e.to_string())?;
    channel.exec(true, command.as_bytes()).await.map_err(|e| e.to_string())?;

    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let mut exit_code = None;
    let (mut read, _write) = channel.split();

    while let Some(msg) = read.wait().await {
        match msg {
            ChannelMsg::Data { data } => stdout.extend_from_slice(&data),
            ChannelMsg::ExtendedData { data, ext: 1 } => stderr.extend_from_slice(&data),
            ChannelMsg::ExtendedData { data, .. } => stdout.extend_from_slice(&data),
            ChannelMsg::ExitStatus { exit_status } => exit_code = Some(exit_status),
            ChannelMsg::Eof | ChannelMsg::Close => break,
            _ => {}
        }
    }

    const MAX_OUTPUT: usize = 512 * 1024;
    let truncate = |v: Vec<u8>| -> String {
        let s = String::from_utf8_lossy(&v).into_owned();
        if s.len() > MAX_OUTPUT {
            format!("{}... (truncated)", &s[..MAX_OUTPUT])
        } else {
            s
        }
    };

    Ok((exit_code, truncate(stdout), truncate(stderr)))
}

async fn authenticate<H: client::Handler>(
    handle: &mut Handle<H>,
    user: &str,
    auth: ScriptAuth,
) -> Result<(), String> {
    match auth {
        ScriptAuth::Key(key) => {
            let hash = if key.algorithm().is_rsa() {
                handle.best_supported_rsa_hash().await.map_err(|e| e.to_string())?.flatten()
            } else {
                None
            };
            let res = handle
                .authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(*key), hash))
                .await
                .map_err(|e| e.to_string())?;
            if res.success() { Ok(()) } else { Err("auth failed".into()) }
        }
        ScriptAuth::Password(password) => {
            let res = handle
                .authenticate_password(user, password.as_str())
                .await
                .map_err(|e| e.to_string())?;
            if res.success() { Ok(()) } else { Err("auth failed".into()) }
        }
    }
}
