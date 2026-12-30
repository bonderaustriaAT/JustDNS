// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Real SSH round trips against an in-process russh server.

use std::sync::Arc;

use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::server::{self, Auth as SrvAuth, ChannelOpenHandle, Msg, Session, VerifiedPublicKey};
use russh::{Channel, ChannelId};
use tokio::net::TcpListener;

use super::*;

#[derive(Clone)]
struct EchoServer {
    allowed_key: PublicKey,
}

impl server::Handler for EchoServer {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<SrvAuth, Self::Error> {
        Ok(if user == "root" && password == "richtig" { SrvAuth::Accept } else { SrvAuth::reject() })
    }

    async fn auth_publickey(&mut self, user: &str, key: VerifiedPublicKey<'_>) -> Result<SrvAuth, Self::Error> {
        Ok(if user == "root" && key.public_key.key_data() == self.allowed_key.key_data() {
            SrvAuth::Accept
        } else {
            SrvAuth::reject()
        })
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn shell_request(&mut self, channel: ChannelId, session: &mut Session) -> Result<(), Self::Error> {
        session.data(channel, b"willkommen\r\n".to_vec())?;
        Ok(())
    }

    async fn data(&mut self, channel: ChannelId, data: &[u8], session: &mut Session) -> Result<(), Self::Error> {
        if data == b"exit\r" {
            session.exit_status_request(channel, 7)?;
            session.close(channel)?;
        } else {
            session.data(channel, data.to_vec())?;
        }
        Ok(())
    }
}

fn host_key() -> PrivateKey {
    PrivateKey::from(Ed25519Keypair::from_seed(&[7u8; 32]))
}

/// Server on 127.0.0.1, accepts one connection. Returns its port.
async fn start(client_key: PublicKey) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let config = Arc::new(server::Config {
        keys: vec![host_key()],
        auth_rejection_time: Duration::from_millis(10),
        auth_rejection_time_initial: Some(Duration::ZERO),
        ..Default::default()
    });
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let session = server::run_stream(config, stream, EchoServer { allowed_key: client_key }).await.unwrap();
        let _ = session.await;
    });
    port
}

fn client_key() -> PrivateKey {
    PrivateKey::from(Ed25519Keypair::from_seed(&[9u8; 32]))
}

fn params(port: u16, auth: Auth, host_key: HostKeyPolicy) -> Params {
    Params {
        target: Target { address: "127.0.0.1".into(), port, username: "root".into() },
        auth,
        host_key,
        cols: 80,
        rows: 24,
        allow: |_| true,
        agent_forwarding: false,
        record_session: false,
    }
}

struct Driver {
    to: mpsc::Sender<ClientMsg>,
    from: mpsc::Receiver<ServerMsg>,
}

impl Driver {
    fn spawn(p: Params) -> Self {
        let (to, rx) = mpsc::channel(16);
        let (tx, from) = mpsc::channel(16);
        tokio::spawn(run(p, rx, tx));
        Driver { to, from }
    }

    async fn next(&mut self) -> ServerMsg {
        timeout(Duration::from_secs(10), self.from.recv()).await.expect("timeout").expect("closed")
    }

    /// Collect data until `needle` shows up.
    async fn expect_data(&mut self, needle: &str) {
        let mut seen = Vec::new();
        loop {
            match self.next().await {
                ServerMsg::Data(d) => {
                    seen.extend_from_slice(&d);
                    if String::from_utf8_lossy(&seen).contains(needle) {
                        return;
                    }
                }
                other => panic!("unexpected {other:?}"),
            }
        }
    }
}

fn known() -> HostKeyPolicy {
    HostKeyPolicy::Known(fingerprint(host_key().public_key()))
}

#[tokio::test]
async fn key_login_shell_echo_exit() {
    let port = start(client_key().public_key().clone()).await;
    let mut d = Driver::spawn(params(port, Auth::Key(Box::new(client_key())), known()));
    assert_eq!(d.next().await, ServerMsg::Ready);
    d.expect_data("willkommen").await;
    d.to.send(ClientMsg::Resize { cols: 120, rows: 40 }).await.unwrap();
    d.to.send(ClientMsg::Data(b"hallo".to_vec())).await.unwrap();
    d.expect_data("hallo").await;
    d.to.send(ClientMsg::Data(b"exit\r".to_vec())).await.unwrap();
    assert_eq!(d.next().await, ServerMsg::Closed { exit_status: Some(7) });
}

#[tokio::test]
async fn unknown_host_key_asked_then_trusted() {
    let port = start(client_key().public_key().clone()).await;
    let mut d = Driver::spawn(params(port, Auth::Password("richtig".to_owned().into()), HostKeyPolicy::Unknown { may_trust: true }));
    let expected = fingerprint(host_key().public_key());
    assert_eq!(d.next().await, ServerMsg::HostKey { key: expected.clone() });
    d.to.send(ClientMsg::TrustHostKey(true)).await.unwrap();
    assert_eq!(d.next().await, ServerMsg::HostKeyTrusted { key: expected });
    assert_eq!(d.next().await, ServerMsg::Ready);
}

#[tokio::test]
async fn unknown_host_key_rejected() {
    let port = start(client_key().public_key().clone()).await;
    let mut d = Driver::spawn(params(port, Auth::Ask, HostKeyPolicy::Unknown { may_trust: true }));
    assert!(matches!(d.next().await, ServerMsg::HostKey { .. }));
    d.to.send(ClientMsg::TrustHostKey(false)).await.unwrap();
    assert!(matches!(d.next().await, ServerMsg::Error { code: ErrorCode::HostKeyRejected, .. }));
}

#[tokio::test]
async fn unknown_host_key_without_right() {
    let port = start(client_key().public_key().clone()).await;
    let mut d = Driver::spawn(params(port, Auth::Ask, HostKeyPolicy::Unknown { may_trust: false }));
    assert!(matches!(d.next().await, ServerMsg::Error { code: ErrorCode::HostKeyUnknown, .. }));
}

#[tokio::test]
async fn changed_host_key_blocked() {
    let port = start(client_key().public_key().clone()).await;
    let other = fingerprint(client_key().public_key());
    let mut d = Driver::spawn(params(port, Auth::Key(Box::new(client_key())), HostKeyPolicy::Known(other)));
    assert!(matches!(d.next().await, ServerMsg::Error { code: ErrorCode::HostKeyChanged, .. }));
}

#[tokio::test]
async fn asked_password_with_retry() {
    let port = start(client_key().public_key().clone()).await;
    let mut d = Driver::spawn(params(port, Auth::Ask, known()));
    assert_eq!(d.next().await, ServerMsg::AskPassword { retry: false });
    d.to.send(ClientMsg::Password("falsch".to_owned().into())).await.unwrap();
    assert_eq!(d.next().await, ServerMsg::AskPassword { retry: true });
    d.to.send(ClientMsg::Password("richtig".to_owned().into())).await.unwrap();
    assert_eq!(d.next().await, ServerMsg::Ready);
}

#[tokio::test]
async fn wrong_key_fails() {
    let port = start(host_key().public_key().clone()).await;
    let mut d = Driver::spawn(params(port, Auth::Key(Box::new(client_key())), known()));
    assert!(matches!(d.next().await, ServerMsg::Error { code: ErrorCode::AuthFailed, .. }));
}

#[tokio::test]
async fn loopback_not_allowed_by_default() {
    let mut p = params(22, Auth::Ask, known());
    p.allow = is_private_target;
    let mut d = Driver::spawn(p);
    assert!(matches!(d.next().await, ServerMsg::Error { code: ErrorCode::TargetNotAllowed, .. }));
}

#[test]
fn private_ranges() {
    let yes = ["10.1.2.3", "172.16.0.1", "172.31.255.1", "192.168.20.10", "100.64.0.1", "100.127.0.1", "fd00::1", "::ffff:192.168.1.1"];
    let no = ["127.0.0.1", "8.8.8.8", "172.32.0.1", "100.128.0.1", "169.254.1.1", "::1", "fe80::1", "2001:db8::1", "0.0.0.0"];
    for ip in yes {
        assert!(is_private_target(ip.parse().unwrap()), "{ip}");
    }
    for ip in no {
        assert!(!is_private_target(ip.parse().unwrap()), "{ip}");
    }
}

#[tokio::test]
async fn probe_states() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let open = listener.local_addr().unwrap().port();
    assert_eq!(probe("127.0.0.1", open, |_| true).await, Reach::Open);
    drop(listener);
    assert_eq!(probe("127.0.0.1", open, |_| true).await, Reach::Closed);
    assert_eq!(probe("127.0.0.1", open, is_private_target).await, Reach::NotAllowed);
    assert_eq!(probe("nichts.invalid", 22, |_| true).await, Reach::Unresolved);
}
