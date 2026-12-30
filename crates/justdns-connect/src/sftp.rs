// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! SFTP file operations over an established SSH connection.
//!
//! Reuses the same connection setup as terminal sessions (resolve, host key,
//! auth) but opens an SFTP subsystem channel instead of a PTY.

use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use russh::client::{self, Handle};
use russh::keys::{PrivateKey, PrivateKeyWithHashAlg};
use russh_sftp::client::SftpSession;
use serde::Serialize;
use tokio::time::timeout;


use crate::session::{self, Auth, ErrorCode, Target, fingerprint};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const OP_TIMEOUT: Duration = Duration::from_secs(30);

/// Metadata of one directory entry, sent to the browser as JSON.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    /// Unix permissions (e.g. 0o755).
    pub permissions: u32,
    /// Seconds since epoch.
    pub modified: Option<u64>,
}

/// An open SFTP session. Holds the SSH handle so the connection stays alive.
pub struct SftpHandle {
    sftp: SftpSession,
    _handle: Handle<SimpleHandler>,
}

/// A minimal handler that only checks the host key.
struct SimpleHandler {
    expected: Option<String>,
}

impl client::Handler for SimpleHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        key: &russh::keys::PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let fp = fingerprint(&key.public_key());
        match &self.expected {
            Some(known) => Ok(*known == fp),
            None => Ok(false),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SftpError {
    pub code: ErrorCode,
    pub message: String,
}

impl SftpError {
    fn new(code: ErrorCode, msg: impl Into<String>) -> Self {
        Self { code, message: msg.into() }
    }
}

impl std::fmt::Display for SftpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)
    }
}

/// Open an SFTP session to the target. The host key must already be trusted.
pub async fn open(
    target: &Target,
    auth: &Auth,
    host_key: &str,
    allow: fn(IpAddr) -> bool,
) -> Result<SftpHandle, SftpError> {
    let addr = session::resolve(target, allow)
        .await
        .map_err(|msg| match msg {
            session::ServerMsg::Error { code, message } => SftpError::new(code, message),
            _ => SftpError::new(ErrorCode::Failed, "resolve failed"),
        })?;

    let config = Arc::new(client::Config {
        keepalive_interval: Some(Duration::from_secs(30)),
        keepalive_max: 3,
        ..Default::default()
    });
    let handler = SimpleHandler { expected: Some(host_key.to_owned()) };

    let stream = match timeout(CONNECT_TIMEOUT, tokio::net::TcpStream::connect(addr)).await {
        Ok(Ok(s)) => s,
        _ => return Err(SftpError::new(ErrorCode::Unreachable, format!("{addr} not reachable"))),
    };
    let _ = stream.set_nodelay(true);

    let mut handle = client::connect_stream(config, stream, handler)
        .await
        .map_err(|e| SftpError::new(ErrorCode::Failed, e.to_string()))?;

    do_auth(&mut handle, &target.username, auth)
        .await
        .map_err(|msg| SftpError::new(ErrorCode::AuthFailed, msg))?;

    let channel = handle
        .channel_open_session()
        .await
        .map_err(|e| SftpError::new(ErrorCode::Failed, e.to_string()))?;

    channel
        .request_subsystem(false, "sftp")
        .await
        .map_err(|e| SftpError::new(ErrorCode::Failed, format!("SFTP subsystem: {e}")))?;

    let sftp = SftpSession::new(channel.into_stream())
        .await
        .map_err(|e| SftpError::new(ErrorCode::Failed, format!("SFTP init: {e}")))?;

    Ok(SftpHandle { sftp, _handle: handle })
}

async fn do_auth(
    handle: &mut Handle<SimpleHandler>,
    user: &str,
    auth: &Auth,
) -> Result<(), String> {
    match auth {
        Auth::Key(key) => {
            let hash = if key.algorithm().is_rsa() {
                handle.best_supported_rsa_hash().await.map_err(|e| e.to_string())?.flatten()
            } else {
                None
            };
            let cloned: PrivateKey = (**key).clone();
            let res = handle
                .authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(cloned), hash))
                .await
                .map_err(|e| e.to_string())?;
            if res.success() { Ok(()) } else { Err("key rejected".into()) }
        }
        Auth::Password(pw) => {
            let res = handle
                .authenticate_password(user, pw.as_str())
                .await
                .map_err(|e| e.to_string())?;
            if res.success() { Ok(()) } else { Err("password rejected".into()) }
        }
        Auth::Ask => Err("SFTP requires a stored credential".into()),
    }
}

fn epoch_secs(t: std::io::Result<SystemTime>) -> Option<u64> {
    t.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs())
}

impl SftpHandle {
    /// List a remote directory.
    pub async fn list_dir(&self, path: &str) -> Result<Vec<Entry>, SftpError> {
        let entries = timeout(OP_TIMEOUT, self.sftp.read_dir(path))
            .await
            .map_err(|_| SftpError::new(ErrorCode::Timeout, "list timed out"))?
            .map_err(|e| SftpError::new(ErrorCode::Failed, e.to_string()))?;

        let entries: Vec<_> = entries.collect();
        let mut out = Vec::with_capacity(entries.len());
        for entry in entries {
            let name = entry.file_name();
            if name == "." || name == ".." {
                continue;
            }
            let meta = entry.metadata();
            out.push(Entry {
                name,
                is_dir: entry.file_type().is_dir(),
                size: meta.size.unwrap_or(0),
                permissions: meta.permissions.unwrap_or(0) & 0o7777,
                modified: epoch_secs(meta.modified()),
            });
        }
        out.sort_by(|a, b| {
            b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok(out)
    }

    /// Read a file. Returns the raw bytes.
    pub async fn read_file(&self, path: &str, max_size: u64) -> Result<Vec<u8>, SftpError> {
        let meta = timeout(OP_TIMEOUT, self.sftp.metadata(path))
            .await
            .map_err(|_| SftpError::new(ErrorCode::Timeout, "stat timed out"))?
            .map_err(|e| SftpError::new(ErrorCode::Failed, e.to_string()))?;

        if meta.size.unwrap_or(0) > max_size {
            return Err(SftpError::new(
                ErrorCode::Failed,
                format!("file exceeds the {} MB limit", max_size / (1024 * 1024)),
            ));
        }

        let data = timeout(Duration::from_secs(300), self.sftp.read(path))
            .await
            .map_err(|_| SftpError::new(ErrorCode::Timeout, "download timed out"))?
            .map_err(|e| SftpError::new(ErrorCode::Failed, e.to_string()))?;
        Ok(data)
    }

    /// Write (upload) a file.
    pub async fn write_file(&self, path: &str, data: &[u8]) -> Result<(), SftpError> {
        timeout(Duration::from_secs(300), self.sftp.write(path, data))
            .await
            .map_err(|_| SftpError::new(ErrorCode::Timeout, "upload timed out"))?
            .map_err(|e| SftpError::new(ErrorCode::Failed, e.to_string()))
    }

    /// Delete a file.
    pub async fn remove_file(&self, path: &str) -> Result<(), SftpError> {
        timeout(OP_TIMEOUT, self.sftp.remove_file(path))
            .await
            .map_err(|_| SftpError::new(ErrorCode::Timeout, "delete timed out"))?
            .map_err(|e| SftpError::new(ErrorCode::Failed, e.to_string()))
    }

    /// Delete a directory (must be empty).
    pub async fn remove_dir(&self, path: &str) -> Result<(), SftpError> {
        timeout(OP_TIMEOUT, self.sftp.remove_dir(path))
            .await
            .map_err(|_| SftpError::new(ErrorCode::Timeout, "rmdir timed out"))?
            .map_err(|e| SftpError::new(ErrorCode::Failed, e.to_string()))
    }

    /// Rename a file or directory.
    pub async fn rename(&self, from: &str, to: &str) -> Result<(), SftpError> {
        timeout(OP_TIMEOUT, self.sftp.rename(from, to))
            .await
            .map_err(|_| SftpError::new(ErrorCode::Timeout, "rename timed out"))?
            .map_err(|e| SftpError::new(ErrorCode::Failed, e.to_string()))
    }

    /// Create a directory.
    pub async fn create_dir(&self, path: &str) -> Result<(), SftpError> {
        timeout(OP_TIMEOUT, self.sftp.create_dir(path))
            .await
            .map_err(|_| SftpError::new(ErrorCode::Timeout, "mkdir timed out"))?
            .map_err(|e| SftpError::new(ErrorCode::Failed, e.to_string()))
    }

    /// File/directory metadata.
    pub async fn stat(&self, path: &str) -> Result<Entry, SftpError> {
        let meta = timeout(OP_TIMEOUT, self.sftp.metadata(path))
            .await
            .map_err(|_| SftpError::new(ErrorCode::Timeout, "stat timed out"))?
            .map_err(|e| SftpError::new(ErrorCode::Failed, e.to_string()))?;

        let name = path.rsplit('/').next().unwrap_or(path).to_owned();
        Ok(Entry {
            name,
            is_dir: meta.file_type().is_dir(),
            size: meta.size.unwrap_or(0),
            permissions: meta.permissions.unwrap_or(0) & 0o7777,
            modified: epoch_secs(meta.modified()),
        })
    }
}
