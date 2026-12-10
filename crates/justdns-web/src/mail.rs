// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! SMTP submission for the notification methods of kind
//! [`MethodKind::Mail`](justdns_config::MethodKind::Mail).
//!
//! One mail method is one submission account plus the people it writes to. The
//! client is blocking, like the webhook client next door, so it runs on the
//! evaluator's own OS thread and never on the async runtime. Messages are plain
//! text: an alert is three lines, HTML would only add weight and spam suspicion.
//!
//! No connection is kept open between alerts. Alerts are rare and a pooled
//! connection to a provider that drops idle sessions is a source of errors
//! rather than a saving.

use std::time::Duration;

use justdns_config::{MailAuth, MailMethod, MailSecurity};
use lettre::message::{Mailbox, MessageBuilder};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{Address, Message, SmtpTransport, Transport};

/// How long a whole submission may take, matching the webhook timeout.
const SMTP_TIMEOUT: Duration = Duration::from_secs(10);

/// Submit one alert through `cfg`. Returns a short error string on any failure,
/// which the caller journals and shows in the dashboard.
pub(crate) fn send(cfg: &MailMethod, title: &str, body: &str) -> Result<(), String> {
    let message = build_message(cfg, title, body)?;
    let transport = build_transport(cfg)?;
    transport.send(&message).map(|_| ()).map_err(describe)
}

/// Turn a lettre error into one line a user can act on. The library's own
/// `Display` is terse about the common case — a refused login — so the two
/// cases worth naming are spelled out.
fn describe(error: lettre::transport::smtp::Error) -> String {
    let text = error.to_string();
    if error.is_permanent() && text.contains("5.7") {
        return format!("the server refused the login: {text}");
    }
    text
}

/// Build the message itself: sender, recipients, subject, plain-text body.
fn build_message(cfg: &MailMethod, title: &str, body: &str) -> Result<Message, String> {
    let sender = {
        let raw = cfg.from.trim();
        let raw = if raw.is_empty() { cfg.user.trim() } else { raw };
        if raw.is_empty() {
            return Err("no sender address set".to_owned());
        }
        mailbox(raw, cfg.from_name.trim())?
    };

    let mut builder: MessageBuilder = Message::builder().from(sender);
    let mut recipients = 0usize;
    for raw in &cfg.to {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        builder = builder.to(mailbox(raw, "")?);
        recipients += 1;
    }
    if recipients == 0 {
        return Err("no recipient address set".to_owned());
    }

    let prefix = cfg.subject_prefix.trim();
    let subject = if prefix.is_empty() {
        title.to_owned()
    } else {
        format!("{prefix} {title}")
    };

    builder
        .subject(subject)
        .body(body.to_owned())
        .map_err(|error| error.to_string())
}

/// Parse one address, optionally with a display name in front of it. The name
/// is passed to lettre as a value, never spliced into a header by hand, so a
/// name holding a quote or a newline cannot shape the header itself.
fn mailbox(address: &str, name: &str) -> Result<Mailbox, String> {
    let address: Address = address
        .parse()
        .map_err(|_| format!("{address} is not a mail address"))?;
    let name = (!name.is_empty()).then(|| name.to_owned());
    Ok(Mailbox::new(name, address))
}

/// Build the transport for one account: host, port, encryption, login.
fn build_transport(cfg: &MailMethod) -> Result<SmtpTransport, String> {
    let host = cfg.host.trim();
    if host.is_empty() {
        return Err("no SMTP server set".to_owned());
    }
    if cfg.port == 0 {
        return Err("no SMTP port set".to_owned());
    }
    // The same destination check as the webhook: a link-local or metadata
    // address is never a mail server, while a private LAN or loopback target —
    // the operator's own relay — stays allowed.
    crate::notify::guard_host(host)?;

    let mut builder = SmtpTransport::builder_dangerous(host)
        .port(cfg.port)
        .timeout(Some(SMTP_TIMEOUT));

    builder = match cfg.security {
        // STARTTLS that must succeed: lettre sends neither credentials nor the
        // message when the upgrade fails, so a stripped-TLS answer cannot turn
        // the login into a plaintext one.
        MailSecurity::Starttls => builder.tls(Tls::Required(tls_params(host)?)),
        MailSecurity::Tls => builder.tls(Tls::Wrapper(tls_params(host)?)),
        MailSecurity::None => builder.tls(Tls::None),
    };

    if cfg.auth == MailAuth::Password {
        let user = cfg.user.trim();
        if user.is_empty() {
            return Err("no SMTP user set".to_owned());
        }
        if cfg.password.is_empty() {
            return Err("no SMTP password set".to_owned());
        }
        builder = builder.credentials(Credentials::new(
            user.to_owned(),
            cfg.password.clone(),
        ));
    }

    Ok(builder.build())
}

fn tls_params(host: &str) -> Result<TlsParameters, String> {
    TlsParameters::new(host.to_owned()).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account() -> MailMethod {
        MailMethod {
            host: "smtp.example.net".to_owned(),
            port: 587,
            user: "alarm@example.net".to_owned(),
            password: "secret".to_owned(),
            to: vec!["admin@example.net".to_owned()],
            ..Default::default()
        }
    }

    #[test]
    fn message_carries_prefix_sender_and_every_recipient() {
        let mut cfg = account();
        cfg.to.push("second@example.net".to_owned());
        cfg.to.push("   ".to_owned());
        let message = build_message(&cfg, "Node unreachable", "body").unwrap();
        let text = String::from_utf8(message.formatted()).unwrap();
        assert!(text.contains("Subject: [JustDNS] Node unreachable"), "{text}");
        // No `from` set, so the login address is the sender, under the name.
        assert!(text.contains("From: JustDNS <alarm@example.net>"), "{text}");
        assert!(text.contains("admin@example.net"), "{text}");
        assert!(text.contains("second@example.net"), "{text}");
    }

    #[test]
    fn separate_sender_wins_over_the_login() {
        let mut cfg = account();
        cfg.from = "noreply@example.net".to_owned();
        let message = build_message(&cfg, "t", "b").unwrap();
        let text = String::from_utf8(message.formatted()).unwrap();
        assert!(text.contains("<noreply@example.net>"), "{text}");
    }

    #[test]
    fn empty_prefix_leaves_the_subject_alone() {
        let mut cfg = account();
        cfg.subject_prefix = String::new();
        let message = build_message(&cfg, "Certificate expiring", "b").unwrap();
        let text = String::from_utf8(message.formatted()).unwrap();
        assert!(text.contains("Subject: Certificate expiring"), "{text}");
    }

    #[test]
    fn missing_pieces_are_named_rather_than_sent() {
        let mut no_one = account();
        no_one.to.clear();
        assert_eq!(
            build_message(&no_one, "t", "b").unwrap_err(),
            "no recipient address set"
        );

        let mut no_sender = account();
        no_sender.user = String::new();
        assert_eq!(
            build_message(&no_sender, "t", "b").unwrap_err(),
            "no sender address set"
        );

        let mut bad = account();
        bad.to = vec!["not-an-address".to_owned()];
        assert!(
            build_message(&bad, "t", "b")
                .unwrap_err()
                .contains("not a mail address")
        );

        let mut no_host = account();
        no_host.host = String::new();
        assert_eq!(
            build_transport(&no_host).unwrap_err(),
            "no SMTP server set"
        );

        let mut no_password = account();
        no_password.password = String::new();
        assert_eq!(
            build_transport(&no_password).unwrap_err(),
            "no SMTP password set"
        );
    }

    #[test]
    fn a_relay_without_auth_needs_no_credentials() {
        let mut open = account();
        open.auth = MailAuth::None;
        open.user = String::new();
        open.password = String::new();
        open.from = "justdns@example.net".to_owned();
        assert!(build_transport(&open).is_ok());
        assert!(build_message(&open, "t", "b").is_ok());
    }

    #[test]
    fn the_metadata_endpoint_is_no_mail_server() {
        let mut metadata = account();
        metadata.host = "169.254.169.254".to_owned();
        assert!(build_transport(&metadata).is_err());

        // A relay on the operator's own network stays allowed.
        let mut lan = account();
        lan.host = "192.168.20.5".to_owned();
        lan.security = MailSecurity::None;
        assert!(build_transport(&lan).is_ok());
    }
}
