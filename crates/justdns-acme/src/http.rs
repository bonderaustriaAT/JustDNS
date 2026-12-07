// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Small blocking HTTP helper over ureq.

use std::time::Duration;

use crate::AcmeError;

const TIMEOUT: Duration = Duration::from_secs(30);
const BODY_LIMIT: u64 = 2 * 1024 * 1024;
/// Retries on HTTP 429.
const RATE_RETRIES: u32 = 3;
const RATE_WAIT_MAX: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Head,
    Post,
    Put,
    Patch,
    Delete,
}

pub struct Reply {
    pub status: u16,
    pub location: Option<String>,
    pub nonce: Option<String>,
    pub content_type: String,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn json(&self) -> Result<serde_json::Value, AcmeError> {
        serde_json::from_slice(&self.body)
            .map_err(|_| AcmeError::Protocol(format!("unreadable answer (HTTP {})", self.status)))
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body)
            .chars()
            .take(300)
            .collect()
    }
}

#[derive(Clone)]
pub struct Http {
    agent: ureq::Agent,
}

impl Default for Http {
    fn default() -> Self {
        Self::new()
    }
}

impl Http {
    pub fn new() -> Self {
        Self::with_timeout(TIMEOUT)
    }

    pub fn with_timeout(timeout: std::time::Duration) -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .user_agent(concat!("JustDNS-ACME/", env!("CARGO_PKG_VERSION")))
            .build();
        Self {
            agent: ureq::Agent::new_with_config(config),
        }
    }

    pub fn request(
        &self,
        method: Method,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<(&str, &[u8])>,
    ) -> Result<Reply, AcmeError> {
        // Signed ACME POSTs carry a used nonce: never resend them.
        if body.is_some_and(|(kind, _)| kind == "application/jose+json") {
            return self.once(method, url, headers, body);
        }
        let mut attempt = 0;
        loop {
            let reply = self.once(method, url, headers, body)?;
            if reply.status == 429 && attempt < RATE_RETRIES {
                attempt += 1;
                std::thread::sleep(Duration::from_secs(2u64.pow(attempt)).min(RATE_WAIT_MAX));
                continue;
            }
            return Ok(reply);
        }
    }

    fn once(
        &self,
        method: Method,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<(&str, &[u8])>,
    ) -> Result<Reply, AcmeError> {
        let net = |error: ureq::Error| AcmeError::Network(error.to_string());
        let result = match method {
            Method::Get | Method::Head | Method::Delete => {
                let mut builder = match method {
                    Method::Get => self.agent.get(url),
                    Method::Head => self.agent.head(url),
                    _ => self.agent.delete(url),
                };
                for (name, value) in headers {
                    builder = builder.header(*name, *value);
                }
                builder.call()
            }
            Method::Post | Method::Put | Method::Patch => {
                let mut builder = match method {
                    Method::Post => self.agent.post(url),
                    Method::Put => self.agent.put(url),
                    _ => self.agent.patch(url),
                };
                for (name, value) in headers {
                    builder = builder.header(*name, *value);
                }
                match body {
                    Some((content_type, bytes)) => {
                        builder.header("Content-Type", content_type).send(bytes)
                    }
                    None => builder.send_empty(),
                }
            }
        };
        let mut response = result.map_err(net)?;
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned)
        };
        let location = header("location");
        let nonce = header("replay-nonce");
        let content_type = header("content-type").unwrap_or_default();
        let status = response.status().as_u16();
        let body = if method == Method::Head {
            Vec::new()
        } else {
            response
                .body_mut()
                .with_config()
                .limit(BODY_LIMIT)
                .read_to_vec()
                .map_err(net)?
        };
        Ok(Reply {
            status,
            location,
            nonce,
            content_type,
            body,
        })
    }
}
